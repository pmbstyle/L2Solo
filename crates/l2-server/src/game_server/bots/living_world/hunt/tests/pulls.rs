use super::*;
use crate::game_server::bots::hunting_spots::Pulls;

fn triple() -> Arc<Pulls> {
    Arc::new(Pulls {
        weights: vec![(3., 1.)],
        mean: 3.,
    })
}

#[test]
fn solo_archer_with_no_arrows_reviews_supplies_instead_of_pulling() {
    let mut l = team_at_level(&[9], 45);
    let b = &mut l.bots[0];
    b.adena = 2_000;
    b.next_review_ms = 90_000;
    assert!(b.empty_quiver());
    l.resolve_hunts(world(), &SimulationConfig::default(), 6000, false);
    let b = &l.bots[0];
    assert_eq!(b.next_review_ms, 6000);
    assert_eq!(b.last_resolved_ms, 6000);
    assert!(b.hunt.is_none());
    assert_eq!((l.work.attacks, b.deaths, b.kills), (0, 0, 0));
}

#[test]
fn pressure_and_remainders_match_the_js_group_view() {
    let mut t = Target {
        hp: 1220.,
        pull: Some(super::super::pulls::Pull::new(3, 0.)),
        ..Default::default()
    };
    assert_eq!(t.pressure(), 2.);
    assert_eq!(t.one_hp(500.), 220.);
    t.hp = 1000.;
    assert_eq!(t.one_hp(500.), 500.);
    t.pull = Some(super::super::pulls::Pull::new(3, 0.35));
    assert!((t.pressure() - 2.35).abs() < 1e-12);
    t.pull = Some(super::super::pulls::Pull::new(3, 1.));
    assert_eq!(t.pressure(), 3.);
    let old: Target = serde_json::from_str(r#"{"hp":2500,"npc":940100}"#).unwrap();
    assert_eq!(
        (old.count(), old.pressure(), old.one_hp(5000.)),
        (1, 1., 2500.)
    );
}

#[test]
fn group_rewards_three_corpses_once_and_an_unsafe_pack_never_funds_a_kill() {
    let mut living = team(&[0]);
    let b = &mut living.bots[0];
    b.pulls = Some(triple());
    let p = b.profile.as_mut().unwrap();
    p.tactics.attacks.clear();
    p.stats.p_atk = 1e6;
    p.stats.p_atk_rnd = 0.;
    p.accuracy = 1e5;
    let run = |bots: &[BotState]| {
        Job::solo(0)
            .resolve(bots, world(), 1500, &RateProfile::default(), 78)
            .pop()
            .unwrap()
            .1
    };
    let d = run(&living.bots);
    assert_eq!(d.fight.hits, 1);
    assert_eq!((d.fight.group_pulls, d.fight.group_members), (1, 3));
    assert_eq!(
        (d.fight.kills, d.kills, d.adena, d.drops.len()),
        (3, 3, 15, 3)
    );
    assert!(d.drops.iter().all(|d| d.self_id == 1864));
    let b = &mut living.bots[0];
    b.mob_id = DEADLY;
    b.profile.as_mut().unwrap().stats.p_atk = 1.;
    let failed = run(&living.bots);
    assert_eq!(
        (failed.fight.kills, failed.fight.hits, failed.adena),
        (0, 0, 0)
    );
    assert!(failed.fight.no_prey);
    assert!(!failed.fight.retreated);
    assert_eq!(failed.fight.declined_groups, 1);
}

#[test]
fn background_area_damage_and_stock_do_not_scale_the_same_way() {
    let mut l = team_at_level(&[9], 64);
    let b = &mut l.bots[0];
    let p = b.profile.as_ref().unwrap();
    let shot = *p
        .tactics
        .attacks
        .iter()
        .find(|a| a.skill.skill_id == 24)
        .unwrap();
    let arrow = p.ammo.arrow;
    b.bag.push(crate::persistence::AddItemSpec {
        self_id: arrow,
        amount: 1,
        stackable: true,
        slot: 0,
        name: "Arrow".into(),
        enchant: 0,
    });
    let mut damage = vec![];
    for count in [1, 3] {
        let mut f = vec![Fighter::new(b, 1000)];
        let mut t = Target {
            npc: MOB,
            hp: 1e6,
            pull: Some(super::super::pulls::Pull::new(count, 1.)),
            ..Default::default()
        };
        let foe = actions::Opponent::new(&world().npc_templates[&MOB], world(), &t);
        let mut rng = FastRng::from_seed(99);
        f[0].clock.cast = Some(casts::Paid::new(
            24,
            shot.skill.level,
            0,
            Default::default(),
        ));
        actions::act(&mut f, 0, 0, &foe, &mut t, world(), &mut rng);
        let stats = &f[0].delta.fight;
        assert_eq!(stats.expenses.amount(arrow), -1);
        assert_eq!((stats.area_casts, stats.area_targets), (1, count as u32));
        damage.push(1e6 - t.hp);
    }
    assert!(damage[0] > 0.);
    assert_eq!(damage[1], 3. * damage[0]);
}

#[test]
fn an_in_flight_pack_keeps_its_pressure_health_and_rng_across_saves() {
    let mut l = team_at_level(&[8], 64);
    l.bots[0].pulls = Some(triple());
    l.bots[0].mob_max_hp = 5e6;
    let run = |bots: &[BotState], at| {
        Job::solo(0)
            .resolve(bots, world(), at, &RateProfile::default(), 78)
            .pop()
            .unwrap()
            .1
    };
    let full = run(&l.bots, 11000);
    let mut half = run(&l.bots, 6000);
    let b = &mut l.bots[0];
    b.hp = half.hp;
    b.mp = half.mp;
    b.hunt = half.fight.memory.take();
    b.spend_bag(half.fight.expenses);
    b.last_resolved_ms = half.last_resolved_ms;
    let saved: Value = serde_json::from_str(&bot_life_row(b, 6000).stats_json).unwrap();
    b.hunt = serde_json::from_value(saved["nativeHunt"].clone()).unwrap();
    let t = b.hunt.as_ref().unwrap().target.as_ref().unwrap();
    assert_eq!(t.count(), 3);
    assert!(t.hp > b.mob_max_hp && t.hp < 3. * b.mob_max_hp);
    assert_eq!(t.pressure(), 2.);
    b.pulls = None;
    let end = run(&l.bots, 11000);
    assert_eq!(end.fight.group_pulls, 0);
    assert_eq!(full.fight.hits, half.fight.hits + end.fight.hits);
    assert_eq!(
        full.fight.incoming,
        half.fight.incoming + end.fight.incoming
    );
    assert!((end.progress - full.progress).abs() < 1e-10);
    assert!((end.hp - full.hp).abs() < 1e-8 && (end.mp - full.mp).abs() < 1e-8);
}

#[test]
fn resting_for_mana_does_not_erase_bow_or_healer_swings() {
    use crate::game_server::bots::matchup;
    let mut team = team_at_level(&[9, 16, 12], 55);
    for b in &mut team.bots {
        b.mp = 0.;
    }
    let [bow, priest, wizard] = &team.bots[..] else {
        unreachable!()
    };
    let build = |b: &BotState| matchup::profile(b, b.hp, 0.).unwrap();
    assert!(bow.profile.as_ref().unwrap().tactics.sits_for_mana(false));
    let archer = build(bow);
    assert!(archer.is_bow && !archer.is_mage && archer.sits_for_mana_normal_only);
    let healer = build(priest);
    assert!(!healer.is_mage && !healer.sits_for_mana_normal_only);
    let mage = build(wizard);
    assert!(mage.is_mage && !mage.sits_for_mana_normal_only);
    let npc = matchup::npc(world(), &world().npc_templates[&MOB]);
    let can_fight = |i: usize| {
        let b = &team.bots[i];
        super::super::pulls::Roster::new(world(), std::iter::once(b), 1000)
            .unwrap()
            .allows(&npc, None)
    };
    assert!(can_fight(0));
    assert!(can_fight(1));
    assert!(!can_fight(2));
}
