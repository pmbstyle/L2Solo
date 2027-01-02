use super::*;
use crate::game_server::tests::TempDirGuard;
use l2_world_data::{DropGroup, DropItemEntry};
use std::sync::OnceLock;

const MOB: u32 = 940_100;
const DEADLY: u32 = 940_101;

fn world() -> &'static Arc<LoadedWorldData> {
    static WORLD: OnceLock<Arc<LoadedWorldData>> = OnceLock::new();
    WORLD.get_or_init(|| {
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut data = LoadedWorldData::load_from_dir(&data).unwrap();
        let mut npc = (**data
            .npc_templates
            .values()
            .filter(|n| n.is_attackable() && !n.raid_boss)
            .min_by_key(|n| n.self_id)
            .unwrap())
        .clone();
        npc.self_id = MOB;
        npc.level = 7;
        npc.p_def = 15.;
        npc.m_def = 12.;
        npc.p_atk = 5.;
        npc.p_atk_rnd = 0.;
        npc.atk_spd = 350;
        npc.atk_radius = 40;
        npc.accur = 100.;
        npc.evasion = 0.;
        npc.crit = 0.;
        npc.max_hp = 5_000.;
        npc.strong_type_max_hp_mul = 1.;
        npc.passive_damage_modifiers = Default::default();
        data.npc_templates.insert(MOB, Arc::new(npc.clone()));
        npc.self_id = DEADLY;
        npc.p_atk = 100_000.;
        data.npc_templates.insert(DEADLY, Arc::new(npc));
        let drop = |item_id, count| DropGroup {
            overall: 100.,
            stream_overall: 100.,
            epic: false,
            has_adena: item_id == 57,
            items: vec![DropItemEntry {
                item_id,
                min: count,
                max: count,
                chance: 100.,
            }],
        };
        data.add_test_reward(MOB, vec![drop(57, 5), drop(1864, 1)], Vec::new());
        materials::install(&mut data);
        objectives::install(&mut data);
        Arc::new(data)
    })
}

fn team(classes: &[u32]) -> LivingWorld {
    team_at_level(classes, 7)
}

fn team_at_level(classes: &[u32], level:i32) -> LivingWorld {
    let guard = TempDirGuard::new("native-hunt");
    let mut db = WorldStore::open(&guard.path.join("world.sqlite"))
        .unwrap()
        .0;
    db.set_world_data(Arc::clone(world()));
    let store = Arc::new(Mutex::new(db));
    team_in(&store, classes, level)
}

fn team_in(store: &Arc<Mutex<WorldStore>>, classes: &[u32], level: i32) -> LivingWorld {
    let mut living = LivingWorld::default();
    for (i, &class) in classes.iter().enumerate() {
        let mut bot = make_bot_with_class(
            world(),
            &[],
            store,
            i as u64 + 40,
            "human",
            i as u64 + 40,
            Some(level),
            1000,
            78,
            Some(class),
            None,
            None,
        )
        .unwrap();
        bot.mob_id = MOB;
        bot.mob_level = 7.;
        bot.mob_exp = 100.;
        bot.mob_sp = 20.;
        bot.mob_max_hp = 5_000.;
        bot.spot_id = "native_spot_test".into();
        bot.next_resolve_ms = 6000;
        bot.last_resolved_ms = 1000;
        bot.activity = "hunting".into();
        bot.merchant_title = None;
        bot.phase = "cold".into();
        bot.adena = 0;
        bot.spacing = 0.;
        living.add_bot(bot);
    }
    if classes.len() > 1 {
        let mut party = SimParty {
            id: "native_party_1".into(),
            members: Vec::new(),
        };
        for b in &mut living.bots {
            b.party_id = Some(party.id.clone());
            party.members.push(b.id);
        }
        living.parties.push(party);
    }
    living
}

mod assembly;
mod materials;
mod gear_loot;
mod agreement;
mod objectives;
mod healing;
mod threat;
mod effects;
mod opponents;
mod pulls;
mod blow;
mod charges;
mod crystals;
mod rest;
mod regions;
mod evacuation;
mod unreachable;

#[test]
fn paced_queue_keeps_rosters_whole_and_rechecks_ownership_before_spending_time() {
    let mut l = team(&[0, 0, 0]);
    l.index_parties();
    let mut cfg = SimulationConfig::default();
    cfg.world_time_scale = 1.;
    cfg.bot_population.background_party_enabled = true;
    // Only the leader expires at the cutoff. Later party members must
    // resolve alongside that leader, not fight again next quarter.
    l.bots[0].next_resolve_ms = 5999;
    l.bots[1].next_resolve_ms = 6320;
    l.bots[2].next_resolve_ms = 6690;
    for i in 3..4096 {
        let mut b = l.bots[0].clone();
        b.id = 9_000_000 + i;
        b.party_id = None;
        b.next_resolve_ms = if i < 194 {
            5998
        } else if i < 207 {
            6000
        } else {
            i64::MAX
        };
        l.add_bot(b);
    }
    l.last_tick_ms = 6000;
    l.resolve_hunts(world(), &cfg, 6000, false);
    assert_eq!(l.work.cold_resolves, 194);
    assert_eq!(l.work.group_resolves, 1);
    assert_eq!(l.work.cold_deferred, 13);
    assert!(l.bots[..194].iter().all(|b| b.last_resolved_ms == 6000));
    assert_eq!(l.bots[194].last_resolved_ms, 1000);
    l.bots[194].phase = "hot".into();
    l.bots[195].activity = "trading".into();
    l.bots[196].dead = true;
    l.resolve_hunts(world(), &cfg, 6250, true);
    assert_eq!(l.work.cold_resolves, 204);
    assert!(l.bots[194..197].iter().all(|b| b.last_resolved_ms == 1000));
    assert!(l.bots[197..207].iter().all(|b| b.last_resolved_ms == 6250));
    l.resolve_hunts(world(), &cfg, 6750, true);
    assert_eq!(l.work.cold_resolves, 204);
    // Missing idle frames must not permanently cap coarse simulations.
    for b in &mut l.bots[..400] {
        b.next_resolve_ms = 12_000;
    }
    l.last_tick_ms = 12_000;
    l.resolve_hunts(world(), &cfg, 12_000, false);
    let before = l.work.cold_resolves;
    l.last_tick_ms = 13_000;
    l.resolve_hunts(world(), &cfg, 13_000, false);
    assert!(l.work.cold_resolves - before >= 200);
}

#[test]
fn an_intermediate_hunt_keeps_party_time_and_never_replays_the_same_hits() {
    let mut at_world_update = team(&[10, 0, 0]);
    at_world_update.index_parties();
    at_world_update.bots[1].next_resolve_ms = 6500;
    let mut sliced = LivingWorld::default();
    for bot in at_world_update.bots.iter().cloned() {
        sliced.add_bot(bot);
    }
    sliced.parties = at_world_update.parties.clone();
    sliced.index_parties();
    let mut config = SimulationConfig::default();
    config.bot_population.background_party_enabled = true;
    let totals = |l: &LivingWorld| {
        l.bots.iter().map(|b| (b.level,b.exp,b.sp,b.hp,b.mp,b.adena,b.kills,b.last_resolved_ms,
            b.next_resolve_ms,b.kill_progress,b.spare(5789),b.spare(5790))).collect::<Vec<_>>()
    };
    sliced.resolve_hunts(world(), &config, 5750, true);
    assert_eq!(sliced.work.cold_resolves, 0);
    for n in 0..4 {
        let now = 6000 + n * 5000;
        at_world_update.resolve_hunts(world(), &config, now, false);
        sliced.resolve_hunts(world(), &config, now, true);
        assert_eq!(totals(&sliced), totals(&at_world_update));
        let before = totals(&sliced);
        sliced.resolve_hunts(world(), &config, now, false);
        assert_eq!(totals(&sliced), before);
    }
    assert!(sliced.work.group_resolves > 0 && sliced.work.attacks > 0);
    assert_eq!(sliced.work.attacks, at_world_update.work.attacks);
    assert_eq!(sliced.work.cold_resolves, at_world_update.work.cold_resolves);
    assert_eq!(sliced.work.peak_cold_batch, 3);
    assert_eq!(sliced.work.skill_uses, at_world_update.work.skill_uses);
}

#[test]
fn real_group_rounds_save_only_each_members_share_under_a_sorted_roster() {
    let mut living = team(&[0, 0, 0]);
    living.index_parties();
    let mut ids: Vec<_> = living.bots.iter().map(|b| b.id).collect();
    ids.sort_unstable();
    let roster = ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
    let mut cfg = SimulationConfig::default();
    cfg.bot_population.background_party_enabled = true;
    for b in &mut living.bots {
        b.mob_max_hp = 25.;
    }
    for n in 0..20 {
        living.resolve_hunts(world(), &cfg, 6000 + n * 5000, false);
        if living.work.npc_kills > 0 { break; }
    }
    assert!(living.work.npc_kills > 0);
    for b in &living.bots {
        let saved: Value = serde_json::from_str(&checkpoint::stats::encode(b, 110000)).unwrap();
        let row = &saved["huntEfficiency"][0];
        assert_eq!(row["partyRoster"], roster);
        assert_eq!(row["samples"], 1.);
        assert_eq!(row["adena"], b.adena as f64);
        assert_eq!(row["kills"], b.kills as f64);
        assert_eq!(row["spotId"], b.spot_id);
        assert!(saved.get("stay").is_none());
    }
}

#[test]
fn one_party_one_corpse_one_drop_including_the_remainder() {
    let living = team(&[0, 0]);
    let mut fighters: Vec<_> = living.bots.iter().map(|b| Fighter::new(b, 6000)).collect();
    let mut rng = FastRng::from_seed(1);
    rewards::kill(
        &mut fighters,
        world(),
        &RateProfile::default(),
        78,
        Default::default(),
        &mut rng,
        (6000,3000),
    );
    assert_eq!(fighters[0].delta.fight.shared.len(),1);
    assert!(fighters[1].delta.fight.shared.is_empty());
    assert_eq!((fighters[0].delta.adena, fighters[1].delta.adena), (3, 2));
    assert_eq!(fighters.iter().map(|f| f.delta.fight.kills).sum::<u64>(), 1);
    let drops: Vec<_> = fighters.iter().flat_map(|f| &f.delta.drops).collect();
    assert_eq!(drops.len(), 1);
    assert_eq!(drops[0].self_id, 1864);
    for f in &fighters {
        assert_eq!((f.delta.exp - f.bot.exp, f.delta.sp - f.bot.sp), (65, 13));
    }
}

#[test]
fn deadline_and_checkpoint_preserve_target_random_stream_mana_and_kit() {
    let mut living = team(&[10]);
    let job = Job::solo(0);
    let run = |bots: &[BotState], now| {
        job.resolve(bots, world(), now, &RateProfile::default(), 78)
            .pop()
            .unwrap()
            .1
    };
    let full = run(&living.bots, 11000);
    let half = run(&living.bots, 6000);
    assert!(half.fight.skills > 0 && half.fight.incoming > 0);
    let b = &mut living.bots[0];
    assert!(half.progress > 0. && half.mp < b.mp && half.hp < b.hp);
    b.hp = half.hp;
    b.mp = half.mp;
    b.hunt = half.fight.memory;
    b.spend_bag(half.fight.expenses);
    b.last_resolved_ms = half.last_resolved_ms;
    let saved: Value = serde_json::from_str(&bot_life_row(b, 6000).stats_json).unwrap();
    b.hunt = serde_json::from_value(saved["nativeHunt"].clone()).unwrap();
    let end = run(&living.bots, 11000);
    assert_eq!(full.fight.skills, half.fight.skills + end.fight.skills);
    assert_eq!(
        full.fight.incoming,
        half.fight.incoming + end.fight.incoming
    );
    assert!((end.progress - full.progress).abs() < 1e-10);
    assert!((end.hp - full.hp).abs() < 1e-8 && (end.mp - full.mp).abs() < 1e-8);
    assert_eq!(
        full.fight.expenses.amount(5790),
        living.bots[0].bag.amount(5790) + end.fight.expenses.amount(5790)
    );
}

#[test]
fn a_clan_buyer_finishes_the_paid_fight_and_stops_before_the_next_pull() {
    let mut living = team(&[10]);
    let job = Job::solo(0);
    let run = |bots: &[BotState], now| {
        job.resolve(bots, world(), now, &RateProfile::default(), 78).pop().unwrap().1
    };
    let half = run(&living.bots, 6000);
    let b = &mut living.bots[0];
    b.hp = half.hp;
    b.mp = half.mp;
    b.hunt = half.fight.memory;
    b.spend_bag(half.fight.expenses);
    b.last_resolved_ms = half.last_resolved_ms;
    let t = b.hunt.as_mut().unwrap().target.as_mut().unwrap();
    t.hp = 1.;
    assert!(b.wait_for_order(6000));
    let end = run(&living.bots, 26000);
    assert_eq!(end.fight.kills, 1);
    assert_eq!(end.progress, 0.);
    assert!(!end.fight.memory.unwrap().engaged());
    assert!(end.last_resolved_ms < 26000);
}

#[test]
fn no_double_charge_on_last_stack_and_no_wrong_grade() {
    let mut living = team(&[0, 10]);
    {
        let (bot, id, magic) = (&mut living.bots[0], 5789, false);
        let profile = bot.profile.as_mut().unwrap();
        assert!(profile.ammo.soul > 0);
        let cost = profile.ammo.soul as i64;
        profile
            .kit
            .items
            .iter_mut()
            .find(|it| it.self_id == id)
            .unwrap()
            .amount = cost;
        assert!(bot.charge_attack(magic).soulshot);
        assert!(!bot.charge_attack(magic).soulshot);
        assert_eq!(bot.spare(id), 0);
    }
    let mage = &mut living.bots[1];
    assert!(mage.charge_attack(true).spiritshot);
    mage.profile.as_mut().unwrap().ammo.rank = "d";
    assert!(!mage.charge_attack(true).spiritshot);
}

#[test]
fn hot_away_and_dead_members_never_get_another_members_fight() {
    let mut living = team(&[0, 10, 0, 10, 0]);
    living.bots[2].phase = "hot".into();
    living.bots[3].spot_id = "elsewhere".into();
    living.bots[4].dead = true;
    let jobs = plan(&living, &[0, 1, 3], 6000, true);
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs[0].slots(), &[0, 1]);
    assert_eq!(jobs[1].slots(), &[3]);
    let solo = plan(&living, &[0, 1, 3], 6000, false);
    assert!(solo.iter().all(|j| j.count == 1));
    living.bots[0].hp *= 0.5;
    let results = jobs[0].resolve(&living.bots, world(), 6000, &RateProfile::default(), 78);
    assert_eq!(results.len(), 2);
    assert!(
        results[1].1.fight.heals > 0,
        "Human Mystic should heal its ally"
    );
    assert!(results[1].1.mp < living.bots[1].mp);
    assert!(results[0].1.hp > living.bots[0].hp);
    // A charged heal finishes in this window. The uncharged cast is
    // still in flight and may only pay after its own release deadline.
    let healer = &mut living.bots[1];
    healer
        .profile
        .as_mut()
        .unwrap()
        .kit
        .items
        .retain(|i| i.equipped);
    healer.bag = Default::default();
    let windup = jobs[0].resolve(&living.bots, world(), 6000, &RateProfile::default(), 78);
    let pending = windup[1].1.fight.memory.as_ref().unwrap();
    assert_eq!(pending.cast.unwrap().recipient, living.bots[0].id);
    assert!(pending.ready > 0);
    assert!(windup[0].1.hp < results[0].1.hp);
    let landed = jobs[0].resolve(
        &living.bots,
        world(),
        6000 + pending.ready + 1,
        &RateProfile::default(),
        78,
    );
    assert!(landed[0].1.hp > living.bots[0].hp);
}

#[test]
fn real_retaliation_can_kill_but_rest_does_not_pay_phantom_kills() {
    let mut living = team(&[0]);
    let bot = &mut living.bots[0];
    bot.hp = 1.;
    let job = Job::solo(0);
    let run = |b: &[BotState]| {
        job.resolve(b, world(), 11000, &RateProfile::default(), 78)
            .pop()
            .unwrap()
            .1
    };
    let rest = run(&living.bots);
    assert!(rest.hp > 1. && rest.fight.rested_ms > 0);
    assert_eq!(
        (rest.kills, rest.fight.hits, rest.fight.incoming),
        (0, 0, 0)
    );
    let bot = &mut living.bots[0];
    bot.hp = bot.max_hp;
    bot.mob_id = DEADLY;
    let loss = run(&living.bots);
    assert!(loss.fight.died && loss.fight.incoming > 0);
    assert_eq!((loss.hp, loss.kills, loss.adena), (0., 0, 0));
    assert!(loss.fight.memory.is_none());
    assert!(loss.exp < living.bots[0].exp);
}

#[test]
fn sparse_opening_refresh_matches_a_serial_pass_and_leaves_neighbors_untouched() {
    let mut lab = team_at_level(&[2, 15], 60);
    let mut kit = lab.bots[0].profile.take().unwrap().kit;
    kit.skills = vec![(1068, 3, false)];
    crate::game_server::bots::profile::refresh(&mut lab.bots[0], world(), kit, &[], true);
    let spell = lab.bots[0].profile.as_ref().unwrap().tactics.buffs[0].clone();
    let mut actors: Vec<_> = (0..97)
        .map(|i| {
            let mut b = lab.bots[i % 2].clone();
            b.id = i as _;
            b.buffs.land(&spell, 10, 1001);
            b.max_hp = 1.;
            b
        })
        .collect();
    let mut changed = [
        96, 0, 4, 1, 8, 16, 70, 46, 22, 69, 64, 27, 25, 80, 82, 72, 29, 11, 10,
    ];
    let mut serial = actors.clone();
    for &slot in &changed {
        crate::game_server::bots::buffs::recompute(&mut serial[slot], world());
    }
    super::super::pacing::refresh_openings(&mut actors, world(), &mut changed);
    for (i, (a, b)) in actors.iter().zip(&serial).enumerate() {
        assert_eq!(a.max_hp > 1., changed.contains(&i), "slot {i}");
        let stats = |x: &BotState| {
            (
                x.max_hp,
                x.max_mp,
                x.hp,
                x.mp,
                x.profile.as_ref().unwrap().stats.p_atk,
            )
        };
        assert_eq!(stats(a), stats(b), "slot {i}");
    }
}

#[test]
fn background_buffs_pay_time_and_mana_and_restore_only_unexpired_ranks() {
    use crate::game_server::bots::{buffs::Book, profile};
    let mut l = team(&[0, 0]);
    let b = &mut l.bots[0];
    b.level = 60;
    b.class_id = 2;
    b.role = "dps".into();
    let mut kit = b.profile.take().unwrap().kit;
    kit.skills = vec![(363, 1, false), (1068, 3, false), (1073, 1, false)];
    profile::refresh(b, world(), kit, &[], true);
    let p = b.profile.as_ref().unwrap();
    let ids: Vec<_> = p.tactics.buffs.iter().map(|s| s.template.id).collect();
    assert_eq!(ids, [1068]);
    let stronger = p.tactics.buffs[0].clone();
    assert!(!stronger.useful("mage", false, false, &[], 0));
    assert!(stronger.useful("dps", false, false, &[], 0));
    let mp = b.mp;
    let patk = p.stats.p_atk;
    let mut job = Job::solo(0);
    job.members[1] = 1;
    job.count = 2;
    let end = 1000 + stronger.ms;
    let mut changed = Vec::new();
    assert_eq!(job.plan_opening(&mut l, world(), 1001, &mut changed), 0);
    let paid = l.bots[0].mp;
    assert!(paid < mp);
    assert!(
        job.resolve(&l.bots, world(), 1001, &RateProfile::default(), 78)
            .is_empty()
    );
    let saved = serde_json::to_vec(&l.bots[0].hunt).unwrap();
    l.bots[0].hunt = serde_json::from_slice(&saved).unwrap();
    assert_eq!(
        job.plan_opening(&mut l, world(), end as i64 - 1, &mut changed),
        0
    );
    assert!(l.bots[0].buffs.active.is_empty());
    assert!(changed.is_empty());
    assert_eq!(
        job.plan_opening(&mut l, world(), end as i64, &mut changed),
        1
    );
    assert_eq!(changed.len(), 1);
    super::super::pacing::refresh_openings(&mut l.bots, world(), &mut changed);
    let b = &mut l.bots[0];
    assert_eq!(b.mp, paid);
    assert_eq!(b.last_resolved_ms, end as i64);
    assert!(b.profile.as_ref().unwrap().stats.p_atk > patk);
    let data = b.buffs.snapshot(end);
    let deadline = end + stronger.duration;
    assert_eq!(
        Book::restore(world(), data.as_ref(), end + 1, 0)
            .active
            .len(),
        1
    );
    assert!(
        Book::restore(world(), data.as_ref(), deadline, 0)
            .active
            .is_empty()
    );
    let mut kit = b.profile.take().unwrap().kit;
    kit.skills = vec![(1068, 1, false)];
    profile::refresh(b, world(), kit, &[], false);
    let weaker = &b.profile.as_ref().unwrap().tactics.buffs[0];
    assert!(!weaker.useful("dps", false, false, &b.buffs.active, deadline - 1));
    assert!(!stronger.useful("dps", false, false, &b.buffs.active, end + 1));
    assert!(stronger.useful("dps", false, false, &b.buffs.active, deadline - 1));
    assert!(!b.buffs.expire(deadline - 1));
    assert!(b.buffs.expire(deadline));
    assert_eq!(l.bots[1].last_resolved_ms, end as i64);
}

#[test]
fn a_background_rescue_survives_checkpoint_and_cannot_drag_a_departed_target_back() {
    use crate::game_server::bots::{profile, revival};
    for leave in [false, true] {
        let mut l = team(&[0, 0]);
        l.restore_hunting_parties();
        let b = &mut l.bots[0];
        b.level = 60;
        b.class_id = 16;
        let mut kit = b.profile.take().unwrap().kit;
        kit.skills = vec![(1016, 5, false)];
        profile::refresh(b, world(), kit, &[], true);
        let sp = b.profile.as_ref().unwrap().tactics.rescue.unwrap();
        let mp = b.mp;
        let loc = (b.loc_x, b.loc_y, b.loc_z);
        let t = &mut l.bots[1];
        (t.loc_x, t.loc_y, t.loc_z) = loc;
        revival::record_death(t, world(), 7, 100, Default::default(), 1000);
        let old = t.exp;
        let job = Job::solo(0);
        assert!(job.rescue(&mut l, world(), 1001, 78));
        assert_eq!(l.bots[0].mp, mp - sp.mp);
        assert!(l.bots[1].dead);
        let saved = serde_json::to_vec(&l.bots[0].hunt).unwrap();
        l.bots[0].hunt = serde_json::from_slice(&saved).unwrap();
        let release = 1000 + sp.ms as i64;
        assert!(job.rescue(&mut l, world(), release - 1, 78));
        assert!(
            job.resolve(&l.bots, world(), release - 1, &RateProfile::default(), 78)
                .is_empty()
        );
        if leave {
            l.bots[1].party_id = None;
        }
        assert_eq!(job.rescue(&mut l, world(), release, 78), !leave);
        assert_eq!(l.bots[0].mp, mp - sp.mp);
        assert_eq!(l.bots[1].dead, leave);
        assert_eq!(l.bots[1].kills, 0);
        assert_eq!(
            l.bots[1].exp,
            old + if leave { 0 } else { sp.percent.round() as i64 }
        );
        assert_eq!(l.work.resurrections, u64::from(!leave));
        assert_eq!(l.work.aid_memories, u64::from(!leave));
        assert_eq!(l.bots[1].last_interaction(l.bots[0].id).map(|e|e.0), (!leave).then_some(Interaction::Resurrected));
        assert!(!job.waiting_on_support(&l.bots));
    }
}

#[test]
fn handoff_keeps_one_bottle_and_only_unelapsed_action_and_reuse_time() {
    let mut living = team(&[0]);
    let b = &mut living.bots[0];
    b.last_resolved_ms = 1500;
    b.hunt = Some(Box::new(Memory {
        ready: 1300,
        reuse: vec![(3, 4000), (0, 1000)],
        potion: Some(Periodic {
            at: 1700,
            interval: 3000,
            remaining: 5,
            amount: 8.,
        }),
        ..Default::default()
    }));
    reset_bot_resolve_window(b, 2000);
    assert!(b.hunt.is_none());
    assert_eq!(b.buffs.potion.as_ref().unwrap().at, 3200);
    assert!(!b.buffs.available(3, 5499));
    assert!(b.buffs.available(3, 5500));
    assert!(!b.buffs.available(recovery::ACTION_LOCK, 2799));
    let snapshot: serde_json::Value =
        serde_json::from_str(&bot_life_row(b, 2000).stats_json).unwrap();
    let earlier = Periodic::from_snapshot(snapshot.get("nativePotion"), 1000, 1000);
    assert_eq!(earlier.unwrap().at, 2200);
    b.buffs.potion = Periodic::from_snapshot(snapshot.get("nativePotion"), 2000, 0);
    reset_bot_resolve_window(b, 2600);
    Memory::import_timers(b);
    assert!(b.buffs.potion.is_none());
    let m = b.hunt.as_mut().unwrap();
    assert_eq!(m.ready, 200);
    assert_eq!(cooldown(&m.reuse, 3), 2900);
    assert_eq!(cooldown(&m.reuse, 0), 0);
    assert_eq!(Periodic::tick(&mut m.potion, 599), 0.);
    assert_eq!(Periodic::tick(&mut m.potion, 600), 8.);
    assert_eq!(Periodic::tick(&mut m.potion, 12600), 32.);
    assert_eq!(Periodic::tick(&mut m.potion, 20000), 0.);
}

#[test]
fn healing_bottle_selection_cannot_reuse_pending_stock_or_stack_regeneration() {
    let mut living = team(&[0]);
    let b = &mut living.bots[0];
    b.profile.as_mut().unwrap().kit.items.retain(|i| {
        !l2_bot_party_core::gear_potions::POTIONS
            .iter()
            .any(|p| p.self_id as u32 == i.self_id)
    });
    b.bag.push(crate::persistence::AddItemSpec {
        self_id: 1060,
        amount: 1,
        stackable: true,
        enchant: 0,
        slot: 0,
        name: String::new(),
    });
    let mut ledger = Bag::default();
    assert!(recovery::drink(b, &mut ledger, 50., 500., 1000, true, false).is_none());
    let dose = recovery::drink(b, &mut ledger, 50., 500., 1000, false, false).unwrap();
    assert_eq!(dose.heal, 0.);
    let mut pulse = dose.hot;
    assert_eq!(Periodic::tick(&mut pulse, 3999), 0.);
    assert_eq!(Periodic::tick(&mut pulse, 4000), 8.);
    assert_eq!(Periodic::tick(&mut pulse, 16000), 32.);
    assert!(pulse.is_none());
    assert!(recovery::drink(b, &mut ledger, 50., 500., 20000, false, false).is_none());
    assert_eq!(ledger.amount(1060), -1);
}

#[test]
fn paid_cast_survives_a_boundary_but_cannot_hit_the_next_spawn_or_land_when_silenced() {
    let mut l = team(&[10]);
    let b = &mut l.bots[0];
    let job = Job::solo(0);
    // First approach takes 450 ms. The spell is now in flight.
    let initial = job
        .resolve(
            std::slice::from_ref(b),
            world(),
            1500,
            &RateProfile::default(),
            78,
        )
        .pop()
        .unwrap()
        .1;
    assert_eq!(initial.fight.skills, 1);
    assert!(initial.mp < b.mp);
    assert_eq!((initial.kills, initial.progress), (0, 0.));
    b.mp = initial.mp;
    b.hp = initial.hp;
    b.spend_bag(initial.fight.expenses);
    b.last_resolved_ms = initial.last_resolved_ms;
    b.hunt = serde_json::from_value(serde_json::to_value(&initial.fight.memory).unwrap()).unwrap();
    let m = b.hunt.as_mut().unwrap();
    assert!(m.cast.is_some());
    let delay = m.ready;
    assert!(delay > 0);
    let t = m.target.as_mut().unwrap();
    t.ready = delay + 30000;
    m.silenced = delay + 2;
    let mut fighters = vec![Fighter::new(b, 1500 + delay)];
    let mut target = fighters[0].clock.target.take().unwrap();
    let foe = actions::Opponent::new(&world().npc_templates[&MOB], world(), &target);
    let mut rng = FastRng::from_seed(3);
    let before = target.hp;
    actions::act(
        &mut fighters,
        0,
        delay,
        &foe,
        &mut target,
        world(),
        &mut rng,
    );
    assert_eq!(target.hp, before);
    assert!(fighters[0].clock.cast.is_none());
    assert_eq!(fighters[0].delta.mp, b.mp);
    let m = b.hunt.as_mut().unwrap();
    m.target = None;
    let d = job
        .resolve(
            std::slice::from_ref(b),
            world(),
            1501,
            &RateProfile::default(),
            78,
        )
        .pop()
        .unwrap()
        .1;
    assert_eq!(d.fight.hits, 0);
    assert!(d.fight.memory.unwrap().cast.is_none());
}
#[test]
fn cold_chant_is_periodic_and_does_not_refresh_over_a_paid_interval() {
    let mut l = team(&[0, 10]);
    let b = &mut l.bots[1];
    b.level = 60;
    b.class_id = 52;
    b.role = "buffer".into();
    let mut kit = b.profile.take().unwrap().kit;
    kit.skills = vec![(1229, 1, false)];
    crate::game_server::bots::profile::refresh(b, world(), kit, &[], true);
    l.bots[0].hp = l.bots[0].max_hp * 0.4;
    let mut fighters: Vec<_> = l.bots.iter().map(|b| Fighter::new(b, 10000)).collect();
    let mut target = Target {
        npc: MOB,
        hp: 5000.,
        ..Default::default()
    };
    let foe = actions::Opponent::new(&world().npc_templates[&MOB], world(), &target);
    let mut rng = FastRng::from_seed(20);
    let before = fighters[0].delta.hp;
    actions::act(&mut fighters, 1, 0, &foe, &mut target, world(), &mut rng);
    let cast = fighters[1].clock.cast.unwrap();
    assert_eq!(cast.id, 1229);
    assert!(fighters[0].delta.fight.effects.is_none());
    let release = fighters[1].clock.ready;
    actions::act(
        &mut fighters,
        1,
        release,
        &foe,
        &mut target,
        world(),
        &mut rng,
    );
    let f = &mut fighters[0];
    assert_eq!(f.delta.hp, before);
    let book = f.delta.fight.effects.as_mut().unwrap();
    assert_eq!(book.pulse(1000 + release as u64 + 999), (0., 0.));
    assert_eq!(book.pulse(1000 + release as u64 + 1000), (12., 0.));
    fighters[1].clock.reuse.clear();
    actions::act(
        &mut fighters,
        1,
        release + 1001,
        &foe,
        &mut target,
        world(),
        &mut rng,
    );
    assert_eq!(fighters[1].delta.fight.heals, 1);
}

#[test]
fn reservation_finishes_only_the_current_pull_and_keeps_its_drop() {
    let mut l = team(&[0]);
    let job = Job::solo(0);
    let b = &mut l.bots[0];
    b.mob_max_hp = 1_000.;
    let mut first = job
        .resolve(&l.bots, world(), 2400, &RateProfile::default(), 78)
        .pop()
        .unwrap()
        .1;
    let b = &mut l.bots[0];
    let current = first
        .fight
        .memory
        .as_mut()
        .unwrap()
        .target
        .as_mut()
        .unwrap();
    current.hp = 1.;
    b.hunt = first.fight.memory;
    b.observing_raid = Some(42);
    b.last_resolved_ms = 2400;
    let done = job
        .resolve(&l.bots, world(), 32_400, &RateProfile::default(), 78)
        .pop()
        .unwrap()
        .1;
    assert_eq!(done.fight.kills, 1);
    assert_eq!(done.drops[0].self_id, 1864);
    assert!(!done.fight.memory.unwrap().engaged());
}

#[test]
fn a_paid_hunt_survives_reload_but_waiting_does_not_add_combat_time() {
    let mut living=team(&[0,0,0]);
    let (a,b,c)=(living.bots[0].id,living.bots[1].id,living.bots[2].id);
    let mut fighters:Vec<_>=living.bots.iter().map(|b|Fighter::new(b,6000)).collect();
    fighters[2].delta.hp=0.;
    rewards::kill(&mut fighters,world(),&RateProfile::default(),78,Default::default(),
        &mut FastRng::from_seed(1),(6000,3000));
    let receipt=fighters[0].delta.fight.shared.pop().unwrap();
    drop(fighters);
    receipt.clone().settle(&mut living);
    receipt.settle(&mut living);
    assert_eq!(living.work.hunt_memories,2);
    assert!(living.bots[2].feelings_for(a,6000).is_none());
    let bot=&mut living.bots[0];
    assert!(bot.feelings_for(c,6000).is_none());
    assert_eq!(bot.feelings_for(b,6000).unwrap().affinity,2.);
    assert!(!bot.record_hunt(b,false,7000,5000));
    let mut saved:Value=serde_json::from_str(&bot_life_row(bot,7000).stats_json).unwrap();
    bot.relations=relations::Journal::restore(saved.get_mut("nativeRelations").map(Value::take),1000);
    let progress=|b:&BotState| {
        let v=serde_json::to_value(&b.relations).unwrap();
        v["rows"][0]["hunt"].clone()
    };
    assert_eq!(progress(bot),json!({"last":6000,"earned":3000,"pending":1000}));
    assert!(bot.record_hunt(b,false,1_805_000,900));
    assert_eq!(progress(bot)["earned"],4900);
    assert!(bot.record_hunt(b,false,5_000_000,50));
    assert_eq!(progress(bot)["earned"],50);
}

mod servitors;

#[test]
fn paced_horizon_rechecks_ownership_and_keeps_non_due_teammates_with_their_leader(){
    let mut l=team(&[10,0,0]);
    l.index_parties();
    let mut config=SimulationConfig::default();
    config.bot_population.background_party_enabled=true;
    config.world_time_scale=1.;
    while l.bots.len()<4096 {
        let mut b=l.bots[0].clone();
        b.id=9_000_000 + l.bots.len() as i64;
        b.party_id=None;b.next_resolve_ms=i64::MAX;l.add_bot(b);
    }
    l.bots[1].next_resolve_ms=10_000;
    l.bots[2].next_resolve_ms=10_000;
    l.bots[3].next_resolve_ms=6000;
    l.last_tick_ms=5500;
    l.resolve_hunts(world(), &config,5500,false);
    // An accepted invitation invalidates this candidate even if its
    // background timer would otherwise have fired in the same interval.
    l.bots[3].phase="hot".into();
    l.resolve_hunts(world(),&config,5750,true);
    assert_eq!(l.work.cold_resolves,0);
    l.resolve_hunts(world(),&config,6000,true);
    assert_eq!(l.work.cold_resolves,3);
    assert_eq!(l.work.group_resolves,1);
    l.resolve_hunts(world(),&config,6250,true);
    assert_eq!(l.work.cold_resolves,3);
    assert!(l.bots[..3].iter().all(|b|b.last_resolved_ms==6000));
    assert_eq!(l.bots[3].last_resolved_ms,1000);
}

#[test]
fn a_supplier_recheck_wakes_on_the_first_free_boundary_without_losing_the_kill() {
    let mut l = team(&[0]);
    let cfg = SimulationConfig::default();
    let b = &mut l.bots[0];
    b.mob_max_hp = 1000.;
    let mut d = Job::solo(0).resolve(&l.bots, world(), 2400, &RateProfile::default(), 78).pop().unwrap().1;
    d.fight.memory.as_mut().unwrap().target.as_mut().unwrap().hp = 1.;
    let b = &mut l.bots[0];
    b.hunt = d.fight.memory;
    b.last_resolved_ms = 2400;
    b.recruit_review = Some(RecruitCheck::AfterPull);
    b.next_review_ms = 92000;
    l.resolve_hunts(world(), &cfg, 32_400, false);
    let b = &l.bots[0];
    assert_eq!(l.work.npc_kills, 1);
    assert_eq!(b.spare(1864), 1);
    assert_eq!(b.recruit_review, Some(RecruitCheck::Queued));
    assert_eq!(b.next_review_ms, 32_400);
    assert!(b.last_resolved_ms < 32_400);
    assert!(!b.hunt.as_ref().unwrap().engaged());
}
