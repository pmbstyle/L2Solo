//! Cheap gating comes before the inventory, role coverage and time checks.
//! Rebuild the forecast at the pull, when inventory and equipment can differ.
use super::*;
use economy::{Outfitting, Shortage, SupplyClaims};
use l2_bot_ops_core::bot_roles::is_party_music_fighter;
use l2_bot_party_core::{
    raid_policy::{self as policy, ArmorSlotIn, PullAdmissionMemberIn, RaidMemberMeta, RaidRole},
    tactics_utility::buff_family,
};

mod assessment;

fn criminal(b: &BotState) -> bool {
    policy::is_criminal(
        b.extra_stats
            .get("pkProfile")
            .is_some_and(|v| v.is_object() || v.as_bool() == Some(true)),
        b.extra_stats
            .get("strategy")
            .and_then(Value::as_str)
            .unwrap_or(""),
        b.karma.into(),
        b.tally()[1].into(),
    )
}

fn available(b: &BotState, now: i64) -> bool {
    if b.dead
        || b.party_id.is_some()
        || b.level < 20
        || b.phase != "cold"
        || b.extra_stats
            .get("nativeRaidCooldownUntil")
            .and_then(Value::as_i64)
            .is_some_and(|at| at > now)
        || b.errand.is_some()
        || b.observing_raid.is_some()
        || is_seated_bot(b)
        || b.merchant_title.is_some()
        || b.profile.is_none()
        || b.adena < 0
    {
        return false;
    }
    let st = &b.extra_stats;
    policy::is_available(&policy::AvailableIn {
        has_account_name: !b.account.is_empty(),
        phase: &b.phase,
        level: b.level.into(),
        class_id: b.class_id as i32,
        activity: &b.activity,
        has_party: false,
        hp: b.hp,
        has_siege: st.get("siege").is_some_and(Value::is_object),
        has_held: st.get("raidPreparation").is_some_and(Value::is_object),
        held_matches_prep: false,
        criminal: criminal(b),
        has_blocker: [
            "travel",
            "tradeMeeting",
            "supplyErrand",
            "warehouseWorkflow",
            "pvpEncounter",
            "pveEncounter",
            "clanPartyObjective",
            "playerPartyTakeover",
        ]
        .iter()
        .any(|k| st.get(*k).is_some_and(Value::is_object)),
        strategy: st.get("strategy").and_then(Value::as_str).unwrap_or(""),
        party_request_priority: st
            .get("partyRequest")
            .and_then(|r| r["priority"].as_str())
            .unwrap_or(""),
        wait_until: st
            .get("coldCompetition")
            .and_then(|r| r["wait"]["until"].as_f64())
            .unwrap_or_default(),
        timestamp: now as f64,
    })
}

fn describe(world: &LoadedWorldData, b: &BotState) -> Option<RaidMemberMeta> {
    let p = b.profile.as_ref()?;
    let role = policy::raid_role(
        is_party_music_fighter(Some(b.class_id as i64)),
        &b.role,
        p.tactics.restores.iter().any(|h| !h.self_only && !h.mana),
    )?;
    let aggression = p
        .kit
        .skills
        .iter()
        .any(|&(id, rank, passive)| !passive && rank > 0 && matches!(id, 28 | 18));
    if role == RaidRole::Tank {
        if !aggression {
            return None;
        }
        let armor = p
            .kit
            .items
            .iter()
            .filter(|i| i.equipped && matches!(i.slot, 8 | 10 | 11 | 15))
            .filter_map(|i| {
                let kind = world.static_world.get_item_meta(i.self_id)?.kind.as_str();
                Some(ArmorSlotIn {
                    slot: i.slot,
                    is_chain: kind == "Armor.Chain",
                    is_shield: kind == "Armor.Shield",
                })
            })
            .collect::<Vec<_>>();
        if !policy::tank_armor_missing(&armor).is_empty() {
            return None;
        }
    }
    if role != RaidRole::Healer && p.ammo.soul == 0 {
        return None;
    }
    let mut mask = 0;
    for b in p.tactics.buffs.iter().filter(|b| !b.self_only) {
        let e = &b.template;
        mask |= match buff_family(&e.key, e.stack_family.as_deref()).as_str() {
            "might" => 1,
            "shield" => 2,
            _ => 0,
        };
    }
    Some(RaidMemberMeta {
        id: b.id as f64,
        level: b.level.into(),
        role: Some(role),
        has_aggression: aggression,
        clan_id: b.clan_id as f64,
        buff_mask4: mask,
    })
}

#[derive(Debug)]
enum Refusal {
    Party,
    Time(f64),
    Health,
    Supplies(i64, Shortage),
    Healing,
}

fn forecast(
    world: &LoadedWorldData,
    state: &WorldState,
    object: u32,
    roster: &[i64; 9],
    planning: bool,
    preview: Option<&[BotState]>,
) -> Result<[Outfitting; 9], Refusal> {
    let cfg = &state.sim.config.bot_population;
    let boss = &state.npc_world.npcs[&object].template;
    let l = &state.sim.living;
    let party = roster.map(|id| &l.bots[l.by_id[&id]]);
    let mut checks = Vec::with_capacity(9);
    for b in party {
        let Some(meta) = describe(world, b) else {
            return Err(Refusal::Party);
        };
        checks.push(PullAdmissionMemberIn {
            meta,
            is_criminal: criminal(b),
            level_allowed: policy::level_allowed(
                meta.level,
                boss.level.into(),
                ceiling(boss.self_id, boss.level, planning),
            ),
            kit_matches: (planning || b.hp >= b.max_hp * 0.55) && !b.dead,
            shot_matches_and_stocked: true,
        });
    }
    if policy::pull_admission(&checks).is_some() {
        return Err(Refusal::Party);
    }
    // Travel and all debits use the current group, never its projection.
    let predicted = preview.map_or(party, |p| std::array::from_fn(|i| &p[i]));
    let seconds = assessment::duration(
        world,
        state,
        object,
        &predicted,
        &checks,
        planning && preview.is_none(),
    )?;
    let mut plans = [Outfitting::default(); 9];
    let mut claims = SupplyClaims::default();
    let arena = state.hot_world.get_entity(object).ok_or(Refusal::Party)?;
    let point = (arena.x as i32, arena.y as i32, arena.z as i32);
    let deadline = if planning {
        assembly_ms(state)
    } else {
        i64::MAX
    };
    for (i, (b, row)) in party.iter().zip(&checks).enumerate() {
        // Healers make the same trip even though they do not order shots.
        // Account for their actual recovery before promising a rendezvous.
        let deadline = if planning {
            Outfitting::travel_budget(b, point, deadline)
                .ok_or(Refusal::Supplies(b.id, Shortage::Travel))?
        } else {
            deadline
        };
        if row.meta.role == Some(RaidRole::Healer) {
            continue;
        }
        let p = predicted[i].loaded_profile();
        let hits = (seconds * 1000. / p.swing_ms.max(1) as f64
            * cfg.opportunistic_raid_shot_reserve)
            .ceil()
            .max(1.) as i64;
        plans[i] = claims
            .plan(world, l, b, hits, planning, point, deadline)
            .map_err(|why| Refusal::Supplies(b.id, why))?;
    }
    Ok(plans)
}

pub(super) fn admit(
    world: &LoadedWorldData,
    state: &WorldState,
    f: &RaidFight,
) -> Result<(), &'static str> {
    forecast(world, state, f.object, &f.members, false, None)
        .map(|_| ())
        .map_err(|e| match e {
            Refusal::Party => "party no longer eligible",
            Refusal::Time(_) => "insufficient damage",
            Refusal::Health => "unsafe pull",
            Refusal::Supplies(..) => "insufficient ammunition",
            Refusal::Healing => "healing shortfall",
        })
}

#[derive(Default)]
pub(super) struct Search {
    candidates: u64,
    tanks: u64,
    healers: u64,
    assessments: u64,
    projections: u64,
    projected_starts: u64,
    stock: u64,
    funds: u64,
    capacity: u64,
    travel: u64,
    horizon: u64,
    health: u64,
    healing: u64,
    composition: u64,
}
impl Search {
    pub(super) fn record(self, work: &mut BotWork) {
        work.raid_searches += 1;
        work.raid_candidates += self.candidates;
        work.raid_tanks += self.tanks;
        work.raid_healers += self.healers;
        work.raid_assessments += self.assessments;
        work.raid_projections += self.projections;
        work.raid_projected_starts += self.projected_starts;
        work.raid_supply_refusals += self.stock + self.funds + self.capacity + self.travel;
        work.raid_stock_shortages += self.stock;
        work.raid_funds_shortages += self.funds;
        work.raid_capacity_shortages += self.capacity;
        work.raid_travel_shortages += self.travel;
        work.raid_time_refusals += self.horizon;
        work.raid_survival_refusals += self.health;
        work.raid_healing_refusals += self.healing;
        work.raid_composition_refusals += self.composition;
    }
}

// The C4 overlay owns the public grand encounters. A respawn schedule
// alone grants no right to enter a separate quest or sealed lair.
pub(super) fn public_target(world: &LoadedWorldData, id: u32) -> bool {
    l2_world_data::spawn::grand_boss_respawn_hours(id).is_none()
        || world.grand_bosses.by_id.contains_key(&id)
}

/// Leave the configured fraction of each ten-level band for the players.
/// Compute this once per review, never once per candidate or per tick.
fn reserved(world: &LoadedWorldData, l: &LivingWorld, fraction: f64) -> HashSet<i32> {
    let mut bands = HashMap::<i32, (usize, usize)>::new();
    for b in &l.raid_bosses {
        if !public_target(world, b.npc_id) {
            continue;
        }
        let entry = bands.entry(b.level.div_euclid(10)).or_default();
        entry.0 += 1;
        if b.alive && !l.raid_fights.iter().any(|f| f.template == b.npc_id) {
            entry.1 += 1;
        }
    }
    bands
        .into_iter()
        .filter_map(|(band, (total, free))| {
            (free <= (total as f64 * fraction).ceil() as usize).then_some(band)
        })
        .collect()
}

#[derive(Clone, Copy)]
struct Candidate {
    i: usize,
    meta: RaidMemberMeta,
    score: f64,
}

pub(super) fn select(
    world: &LoadedWorldData,
    state: &WorldState,
    players: &[(i64, f64, f64)],
    now: i64,
    report: &mut Search,
) -> Option<(u32, [i64; 9], [Outfitting; 9])> {
    let l = &state.sim.living;
    if l.bots.len() < 9 || l.raid_bosses.is_empty() {
        return None;
    }
    let mut pool = Vec::new();
    for (i, b) in l.bots.iter().enumerate() {
        if !available(b, now)
            || state.char_to_conn.contains_key(&b.id)
            || l.bot_visibility.is_tracked(b.id)
        {
            continue;
        }
        let Some(meta) = describe(world, b) else {
            continue;
        };
        let p = b.profile.as_ref()?;
        let score = policy::candidate_power(
            meta.role == Some(RaidRole::Damage),
            meta.level,
            meta.level,
            p.stats.p_atk,
            p.swing_ms as f64,
        );
        report.candidates += 1;
        report.tanks += u64::from(meta.role == Some(RaidRole::Tank));
        report.healers += u64::from(meta.role == Some(RaidRole::Healer));
        let score = match meta.role {
            Some(RaidRole::Tank) => b.max_hp * p.stats.p_def,
            Some(RaidRole::Healer) => p
                .tactics
                .restores
                .iter()
                .filter(|s| !s.mana && !s.self_only && !s.clan_only && s.cost > 0.)
                .map(|s| s.amount(1000.) * f64::from(s.ticks.max(1)) * b.max_mp / s.cost)
                .fold(0., f64::max),
            _ => score,
        };
        pool.push(Candidate { i, meta, score });
    }
    if pool.len() < 9 || !pool.iter().any(|c| c.meta.role == Some(RaidRole::Tank)) {
        return None;
    }
    pool.sort_unstable_by_key(|c| l.bots[c.i].level);
    let offset = (now.div_euclid(REVIEW) as usize) % l.raid_bosses.len();
    let hostile = |a: i64, b: i64| {
        a != 0
            && b != 0
            && a != b
            && l.clans.iter().any(|c| {
                c.id == a && c.at_war_with.contains(&b) || c.id == b && c.at_war_with.contains(&a)
            })
    };
    let reserved = reserved(
        world,
        l,
        state
            .sim
            .config
            .bot_population
            .opportunistic_raid_alive_fraction,
    );
    let max_walk = assembly_ms(state);
    let mut tries = 0;
    let mut close = Vec::with_capacity(16);
    let mut picks = Vec::new();
    let mut targets = Vec::new();
    for boss in l.raid_bosses[offset..]
        .iter()
        .chain(&l.raid_bosses[..offset])
    {
        let Some(object) = boss.object_id else {
            continue;
        };
        if !boss.alive
            || boss.hp < boss.max_hp * 0.999
            || boss.level < 13
            || l.raid_unreachable_until
                .get(&boss.npc_id)
                .is_some_and(|&until| now < until)
            || reserved.contains(&boss.level.div_euclid(10))
            || !public_target(world, boss.npc_id)
            || l.raid_fights.iter().any(|f| f.template == boss.npc_id)
            || players
                .iter()
                .any(|&(_, x, y)| (x - boss.x as f64).hypot(y - boss.y as f64) < 2500.)
        {
            continue;
        }
        let min = pool.partition_point(|c| c.meta.level < (boss.level - 2).max(20) as f64);
        let cap = ceiling(boss.npc_id, boss.level, true);
        let max = pool.partition_point(|c| c.meta.level <= cap);
        if max.saturating_sub(min) < 9 || busy(state, object, &[]) {
            continue;
        }
        targets.push((assessment::priority(state, object), boss, object, min, max));
    }
    // Rotate the tie-break order on equal difficulty. Spend most of the
    // bounded forecast budget on the least expensive available encounters.
    targets.sort_by(|a, b| a.0.total_cmp(&b.0));
    if targets.len() > 6 {
        let next = 6 + offset % (targets.len() - 6);
        targets.swap(6, next);
    }
    for (_, boss, object, min, max) in targets {
        picks.clear();
        for &c in &pool[min..max] {
            let b = &l.bots[c.i];
            let dist = (b.loc_x as f64 - boss.x as f64).hypot(b.loc_y as f64 - boss.y as f64);
            if dist > b.profile.as_ref()?.run_speed * (max_walk as f64 / 1000.) {
                continue;
            }
            let mut c = c;
            if c.meta.role == Some(RaidRole::Damage) {
                // Compare effective offense for this actual level and evasion,
                // including bows, accuracy and critical chance.
                c.score = b
                    .profile
                    .as_ref()?
                    .charged_dps(&state.npc_world.npcs[&object].template);
            }
            picks.push((c, dist));
        }
        if picks.len() < 9 {
            continue;
        }
        // Replacing one unfunded actor can salvage a complete roster.
        // Each failed attempt consumes the same global budget.
        for _ in 0..3 {
            let mut members = [0; 9];
            let mut count = 0;
            let mut coverage = 0u8;
            for role in [
                RaidRole::Tank,
                RaidRole::Healer,
                RaidRole::Healer,
                RaidRole::Damage,
                RaidRole::Damage,
                RaidRole::Damage,
                RaidRole::Damage,
                RaidRole::Damage,
                RaidRole::Damage,
            ] {
                // Pay for each required family once. Selecting two healers
                // with identical coverage must not displace the stronger one.
                let gain = |c: &Candidate| {
                    if role == RaidRole::Healer {
                        (c.meta.buff_mask4 & !coverage).count_ones()
                    } else {
                        0
                    }
                };
                let best = picks
                    .iter()
                    .filter(|(c, _)| {
                        let b = &l.bots[c.i];
                        c.meta.role == Some(role)
                            && !members[..count].iter().any(|id| {
                                *id == b.id || hostile(l.bots[l.by_id[id]].clan_id, b.clan_id)
                            })
                    })
                    .max_by(|(a, d1), (b, d2)| {
                        gain(a)
                            .cmp(&gain(b))
                            .then_with(|| a.score.total_cmp(&b.score))
                            .then_with(|| d2.total_cmp(d1))
                            .then(b.i.cmp(&a.i))
                    });
                let Some((chosen, _)) = best else { break };
                coverage |= chosen.meta.buff_mask4;
                members[count] = l.bots[chosen.i].id;
                count += 1;
            }
            if count != 9 {
                break;
            }
            report.assessments += 1;
            tries += 1;
            match forecast(world, state, object, &members, true, None) {
                Ok(plans) => return Some((object, members, plans)),
                Err(Refusal::Time(ratio)) => {
                    report.horizon += 1;
                    close.push((ratio, object, members));
                }
                Err(Refusal::Health) => {
                    report.health += 1;
                    close.push((1., object, members));
                }
                Err(Refusal::Party) => report.composition += 1,
                Err(Refusal::Healing) => {
                    report.healing += 1;
                    close.push((1., object, members));
                }
                Err(Refusal::Supplies(rejected, why)) => {
                    match why {
                        Shortage::Stock => report.stock += 1,
                        Shortage::Funds => report.funds += 1,
                        Shortage::Capacity => report.capacity += 1,
                        Shortage::Travel => report.travel += 1,
                    }
                    if tries < 16 {
                        picks.retain(|(c, _)| l.bots[c.i].id != rejected);
                        continue;
                    }
                }
            }
            break;
        }
        if tries >= 16 {
            break;
        }
    }
    // Most encounters fail cheaply. Bound the expensive full profile
    // recomputation to the closest misses and reuse identical rosters.
    close.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut cache = HashMap::new();
    for (_, object, members) in close {
        let boss = &state.npc_world.npcs[&object].template;
        if cache.len() >= 2 && !cache.contains_key(&(members, boss.undead)) {
            continue;
        }
        let actors = cache.entry((members, boss.undead)).or_insert_with(|| {
            report.projections += 1;
            let party = members.map(|id| &l.bots[l.by_id[&id]]);
            hunt::preview_raid(
                world,
                party,
                boss.self_id,
                now.max(0) as u64,
                BUFF_WINDOW as u64,
            )
        });
        if let Some(projected) = actors.as_ref()
            && let Ok(plans) = forecast(world, state, object, &members, true, Some(projected))
        {
            report.projected_starts += 1;
            return Some((object, members, plans));
        }
    }
    None
}
