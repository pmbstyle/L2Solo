//! A raid contract reserves a roster and one live NPC object. Combat, death,
//! respawn, XP and items still belong to the ordinary server pipelines.
use super::*;
use crate::game_server::{WorldState, bots::hot_bot_combat::mob_has_human_player_engagement};
use l2_bot_party_core::raid_policy;
use l2_hot_world_core::FLAG_ALIVE;

mod roster;
#[cfg(test)]
pub(super) mod tests;

fn ceiling(template: u32, level: i32, recruiting: bool) -> f64 {
    let grand = l2_world_data::spawn::grand_boss_respawn_hours(template).is_some();
    f64::from(raid_policy::level_ceiling(level, grand, recruiting))
}

const REVIEW: i64 = 30_000;
const STALL: i64 = 8 * 60_000;
const MARCH: i64 = 15 * 60_000;
const PREPARE: i64 = 8_000;
const BUFF_WINDOW: i64 = 30_000;
const RECOVER_WINDOW: i64 = 120_000;
#[derive(Debug, Clone)]
struct Rally {
    since: i64,
    updated: i64,
    check: i64,
}

fn clamped_ms(ms: u64) -> i64 {
    ms.min(i64::MAX as u64) as i64
}
fn assembly_ms(state: &WorldState) -> i64 {
    clamped_ms(
        state
            .sim
            .config
            .bot_population
            .opportunistic_raid_expedition_ms,
    )
    .min(MARCH)
}

#[derive(Debug, Clone)]
#[cfg_attr(test, derive(Default))]
pub(in crate::game_server) struct RaidFight {
    pub party_id: String,
    pub template: u32,
    pub object: u32,
    members: [i64; 9],
    supplies: [economy::Outfitting; 9],
    cooldown: i64,
    started: i64,
    rally: Option<Rally>,
    ready: Option<i64>,
    last_progress: i64,
    low_hp: f32,
    focus: Option<u32>,
    pub(in crate::game_server::bots) killed: bool,
}

impl RaidFight {
    #[cfg(test)]
    pub(in crate::game_server) fn observer_fixture(party_id: &str) -> Self {
        Self {
            party_id: party_id.to_owned(),
            ..Default::default()
        }
    }

    pub(in crate::game_server::bots) fn in_arena(&self) -> bool {
        self.rally.is_some() || self.ready.is_some()
    }
    fn owns(&self, b: &BotState) -> bool {
        b.observing_raid == Some(self.template)
            && b.party_id.as_ref() == Some(&self.party_id)
            && self.members.contains(&b.id)
    }
}

fn snapshot(state: &mut WorldState, now: i64) {
    let wall = state.now_ms();
    let n = &state.npc_world;
    let l = &mut state.sim.living;
    for boss in &mut l.raid_bosses {
        boss.alive = false;
        boss.object_id = None;
        boss.hp = 0.;
        boss.respawn_at_ms = 0;
    }
    for &id in &n.raid_objects {
        let Some(npc) = n.npcs.get(&id) else { continue };
        let t = &npc.template;
        if !t.raid_boss || npc.dead || n.minion_leader_by_npc.contains_key(&id) {
            continue;
        }
        let Some(s) = state
            .hot_world
            .get_entity(id)
            .filter(|s| s.hp > 0. && s.flags & FLAG_ALIVE != 0)
        else {
            continue;
        };
        let boss = match l.raid_bosses.binary_search_by_key(&t.self_id, |b| b.npc_id) {
            Ok(i) => &mut l.raid_bosses[i],
            Err(i) => {
                l.raid_bosses.insert(
                    i,
                    RaidBossSim {
                        npc_id: t.self_id,
                        name: t.name.clone(),
                        level: t.level,
                        max_hp: t.max_hp,
                        hp: 0.,
                        x: npc.home_x,
                        y: npc.home_y,
                        z: npc.home_z,
                        alive: false,
                        object_id: None,
                        respawn_at_ms: 0,
                        respawn_ms: 0,
                    },
                );
                &mut l.raid_bosses[i]
            }
        };
        if boss.object_id.is_some_and(|prior| prior < id) {
            continue;
        }
        boss.object_id = Some(id);
        boss.level = t.level;
        boss.alive = true;
        boss.hp = s.hp as f64;
        boss.max_hp = s.max_hp as f64;
        (boss.x, boss.y, boss.z) = (s.x as i32, s.y as i32, s.z as i32);
        if let Some(bp) = &npc.blueprint {
            boss.respawn_ms = bp.respawn_sec as i64 * 1000;
        }
    }
    for std::cmp::Reverse(entry) in &n.pending_respawns {
        let t = &entry.blueprint.template;
        if !t.raid_boss {
            continue;
        }
        if let Ok(i) = l.raid_bosses.binary_search_by_key(&t.self_id, |b| b.npc_id) {
            let b = &mut l.raid_bosses[i];
            let due =
                now.saturating_add(entry.at_ms.saturating_sub(wall).min(i64::MAX as u64) as i64);
            if !b.alive && (b.respawn_at_ms <= 0 || b.respawn_at_ms > due) {
                b.respawn_at_ms = due;
            }
        }
    }
}

fn protected(state: &WorldState, object: u32, members: &[i64]) -> bool {
    if mob_has_human_player_engagement(state, object, 0) {
        return true;
    }
    let outsider = |id: u32| !members.contains(&i64::from(id));
    state
        .npc_world
        .npc_damage_contrib
        .get(&object)
        .is_some_and(|hits| hits.keys().any(|&id| outsider(id)))
        || state
            .npc_world
            .npcs
            .get(&object)
            .and_then(|n| n.combat)
            .is_some_and(|c| outsider(c.target_id))
        || state.npc_world.npc_hate.get(&object).is_some_and(|hate| {
            hate.iter()
                .any(|(id, v)| *v > 0. && id.parse::<u32>().is_ok_and(outsider))
        })
}

pub(in crate::game_server::bots) fn guard_ids(state: &WorldState, object: u32) -> impl Iterator<Item = u32> + '_ {
    state
        .npc_world
        .minions_by_leader
        .get(&object)
        .into_iter()
        .flatten()
        .copied()
        .filter(move |id| {
            state.npc_world.npcs.get(id).is_some_and(|n| !n.dead)
                && state.npc_world.minion_leader_by_npc.get(id) == Some(&object)
        })
}

fn busy(state: &WorldState, object: u32, members: &[i64]) -> bool {
    protected(state, object, members)
        || guard_ids(state, object).any(|g| protected(state, g, members))
}

pub(in crate::game_server::bots) fn controlled(state: &WorldState, id: u32) -> bool {
    state.npc_world.npc_effects.get(&id).is_some_and(|effects| {
        let wall = state.now_ms();
        effects.iter().any(|e| {
            e.expires_at_ms.is_none_or(|t| t > wall)
                && [e.key.as_str(), e.category.as_str()]
                    .iter()
                    .any(|v| matches!(*v, "sleep" | "paralyze" | "fear"))
        })
    })
}

fn focus(world: &LoadedWorldData, state: &WorldState, f: &RaidFight) -> Option<u32> {
    // Never wake a controlled add or chase the passive larva.
    // Healers take priority over other guards.
    let epic = world.grand_bosses.by_id.get(&f.template);
    let mut guards = guard_ids(state, f.object).peekable();
    if guards.peek().is_none() {
        return Some(f.object);
    }
    guards
        .filter(|&id| {
            let t = &state.npc_world.npcs[&id].template;
            t.self_id != 12002 && t.is_attackable() && t.is_killable() && !controlled(state, id)
        })
        .min_by_key(|&id| {
            let t = state.npc_world.npcs[&id].template.self_id;
            let heals = epic.is_some_and(|e| e.guards.iter().any(|g| g.healer && g.template == t))
                || world.npc_combat_skills.get(&t).is_some_and(|skills| {
                    skills
                        .iter()
                        .any(|s| s.category == l2_world_data::SKILL_CAT_HEAL)
                });
            (!heals, id)
        })
        .or(Some(f.object))
}

/// A raid member never falls back to selecting unrelated normal monsters.
pub(in crate::game_server::bots) fn objective(
    state: &WorldState,
    b: &BotState,
    now: u64,
) -> Option<u32> {
    let template = b.observing_raid?;
    let f = state
        .sim
        .living
        .raid_fights
        .iter()
        .find(|f| f.template == template && f.owns(b))?;
    if f.killed || f.ready? > now as i64 {
        return None;
    }
    let focus = f.focus?;
    if busy(state, f.object, &f.members) {
        return None;
    }
    let npc = state.npc_world.npcs.get(&f.object)?;
    if npc.dead
        || npc.template.self_id != template
        || !raid_policy::level_allowed(
            b.level.into(),
            npc.template.level.into(),
            ceiling(npc.template.self_id, npc.template.level, false),
        )
        || (focus != f.object
            && state.npc_world.minion_leader_by_npc.get(&focus) != Some(&f.object))
    {
        return None;
    }
    // The tank holds the boss. Damage and healing start after the pull
    // establishes threat. A linked minion does not need a separate tank hit.
    if b.id == f.members[0] {
        return Some(f.object);
    }
    let tank = f.members[0] as u32;
    let pulled = npc.combat.is_some_and(|c| c.target_id == tank)
        || state
            .npc_world
            .npc_damage_contrib
            .get(&f.object)
            .is_some_and(|hits| hits.contains_key(&tank));
    (pulled && (focus == f.object || !controlled(state, focus))).then_some(focus)
}

pub(in crate::game_server::bots) fn mark_kill(l: &mut LivingWorld, object: u32, killer: i64) {
    if let Some(f) = l
        .raid_fights
        .iter_mut()
        .find(|f| f.object == object && f.members.contains(&killer))
    {
        f.killed = true;
        if let Some(entry) = l
            .raid_bosses
            .iter_mut()
            .find(|b| b.object_id == Some(object))
        {
            entry.hp = 0.;
            entry.alive = false;
        }
    }
}

/// Stage real actors even without an observer. Casts, MP and cooldowns are
/// owned by hot combat. Stop starting new buffs before the final check.
pub(in crate::game_server::bots) fn can_prepare(
    state: &WorldState,
    b: &BotState,
    now: u64,
) -> bool {
    if b.observing_raid.is_none() {
        return true;
    }
    state
        .sim
        .living
        .raid_fights
        .iter()
        .find(|f| f.owns(b))
        .and_then(|f| f.rally.as_ref())
        .is_some_and(|r| (now as i64).saturating_sub(r.since) < BUFF_WINDOW)
}

fn muster(
    world: &LoadedWorldData,
    state: &mut WorldState,
    f: &mut RaidFight,
    now: i64,
) -> Result<bool, &'static str> {
    let l = &mut state.sim.living;
    let rally = f.rally.get_or_insert_with(|| {
        l.work.raid_rallies += 1;
        Rally {
            since: now,
            updated: now,
            check: now + PREPARE,
        }
    });
    // The mirrored entity has no passive regeneration of its own. Use the
    // standing rate while casting and recovering. Sync publishes the bars.
    let elapsed = now.saturating_sub(rally.updated).max(0);
    let mut casting = false;
    for id in f.members {
        let b = &mut l.bots[l.by_id[&id]];
        let p = b.profile.as_ref().ok_or("missing profile")?;
        if elapsed > 0 {
            let amount =
                elapsed as f64 / 1000. * l2_stat_core::regen_state_multiplier(false, false);
            b.mp = (b.mp + p.mp_regen * amount).min(b.max_mp);
            b.hp = (b.hp + p.hp_regen * amount).min(b.max_hp);
        }
        casting |= l.bot_visibility.pve.get(&id).is_some_and(|s| s.casting());
    }
    rally.updated = rally.updated.max(now);
    let waited = now.saturating_sub(rally.since);
    if now < rally.check || (casting && waited < BUFF_WINDOW) {
        return Ok(false);
    }
    rally.check = now.saturating_add(3000);
    match roster::admit(world, state, f) {
        Ok(()) => Ok(true),
        Err(reason)
            if waited < BUFF_WINDOW
                || (reason == "healing shortfall" && waited < RECOVER_WINDOW) =>
        {
            Ok(false)
        }
        Err(reason) => Err(reason),
    }
}

fn cancel_or_advance(
    world: &LoadedWorldData,
    state: &mut WorldState,
    f: &mut RaidFight,
    now: i64,
) -> Option<&'static str> {
    if f.killed {
        return Some("defeated");
    }
    if !state.sim.config.bot_population.opportunistic_raids_enabled {
        return Some("disabled");
    }
    let cfg = &state.sim.config.bot_population;
    if now.saturating_sub(f.started) > clamped_ms(cfg.opportunistic_raid_expedition_ms) {
        return Some("expedition timeout");
    }
    let Some(npc) = state
        .npc_world
        .npcs
        .get(&f.object)
        .filter(|n| !n.dead && n.template.self_id == f.template && n.template.raid_boss)
    else {
        return Some("spawn changed");
    };
    let Some(s) = state
        .hot_world
        .get_entity(f.object)
        .filter(|s| s.flags & FLAG_ALIVE != 0 && s.hp > 0.)
    else {
        return Some("spawn unavailable");
    };
    if busy(state, f.object, &f.members) {
        return Some("contested");
    }
    let mut waiting = None;
    for (index, id) in f.members.into_iter().enumerate() {
        let l = &mut state.sim.living;
        let Some(&slot) = l.by_id.get(&id) else {
            return Some("roster changed");
        };
        let b = &mut l.bots[slot];
        if !f.owns(b) {
            return Some("roster changed");
        };
        if b.dead || b.hp <= 0. {
            return Some("casualty");
        }
        if b.karma > 0 || state.char_to_conn.contains_key(&id) {
            return Some("member unavailable");
        }
        if !raid_policy::level_allowed(
            b.level.into(),
            npc.template.level.into(),
            ceiling(npc.template.self_id, npc.template.level, false),
        ) {
            return Some("member level changed");
        }
        if f.ready.is_none() {
            if let Err(reason) = f.supplies[index].advance(b, now) {
                return Some(reason);
            }
            if b.activity != "raid" {
                waiting = Some(match b.activity.as_str() {
                    "resting" => "recovery timeout",
                    "traveling" => "travel timeout",
                    "hunting" => "field combat timeout",
                    _ => "assembly timeout",
                });
                continue;
            }
        }
        if b.activity != "raid" {
            return Some("member left arena");
        }
        if b.loc_z.abs_diff(s.z as i32) > 400 {
            return Some("different floor");
        }
        if (b.loc_x as f64 - s.x as f64).hypot(b.loc_y as f64 - s.y as f64) > 2_300. {
            return Some("outside the arena");
        }
    }
    if let Some(reason) = waiting {
        return (now - f.started > assembly_ms(state)).then_some(reason);
    }
    if f.ready.is_none() {
        match muster(world, state, f, now) {
            Err(reason) => return Some(reason),
            Ok(false) => return None,
            Ok(true) => {}
        }
        f.rally = None;
        f.ready = Some(now);
        f.last_progress = now;
        state.sim.living.work.raid_pulls += 1;
    }
    let next = focus(world, state, f);
    if let Some(hp) = next
        .and_then(|id| state.hot_world.get_entity(id))
        .map(|v| v.hp)
        && (f.focus != next || hp < f.low_hp)
    {
        f.low_hp = hp;
        f.last_progress = now;
    }
    f.focus = next;
    if now - f.last_progress > STALL {
        return Some(
            if state
                .npc_world
                .npc_damage_contrib
                .get(&f.object)
                .is_some_and(|map| f.members.iter().any(|&id| map.contains_key(&(id as u32))))
            {
                "damage stalled"
            } else {
                "tank could not engage"
            },
        );
    }
    if now - f.ready.expect("formation is ready")
        > (state
            .sim
            .config
            .bot_population
            .opportunistic_raid_max_fight_seconds
            * 1000.) as i64
    {
        return Some("fight timeout");
    }
    None
}

fn release(l: &mut LivingWorld, f: &RaidFight, now: i64, reason: &str) {
    l.trace.record(f.members[0], "raid", || json!({"phase":"outcome","party":f.party_id,
        "outcome":if f.killed {"killed"}else{"retreat"},"reason":reason,"npcId":f.template}));
    l.trace.dissolved(&f.party_id, f.members[0], "raid");
    if f.killed {
        l.work.raid_kills += 1;
    } else {
        l.work.raid_retreats += 1;
        *l.work
            .raid_exit_reasons
            .entry(reason.to_owned())
            .or_default() += 1;
    }
    for id in f.members {
        let Some(&i) = l.by_id.get(&id) else { continue };
        let b = &mut l.bots[i];
        let assigned = b.party_id.as_ref() == Some(&f.party_id);
        if !assigned && b.observing_raid != Some(f.template) {
            continue;
        }
        l.bot_visibility.pve.remove(&id);
        b.observing_raid = None;
        b.extra_stats.insert(
            "nativeRaidCooldownUntil".into(),
            json!(now.saturating_add(f.cooldown)),
        );
        if assigned {
            b.party_id = None;
            b.leave_group(&mut l.trace, now);
        }
        if b.party_id.is_some() {
            // A new leader owns their movement now. A pending raid trip is obsolete.
            b.errand = None;
            if matches!(
                b.activity.as_str(),
                "raid" | "traveling" | "preparing" | "resting"
            ) {
                "hunting".clone_into(&mut b.activity);
            }
            continue;
        }
        if !b.dead
            && matches!(
                b.activity.as_str(),
                "raid" | "traveling" | "preparing" | "resting"
            )
        {
            economy::march(b, (b.spot_x, b.spot_y, b.spot_z), now);
        }
    }
    l.parties.retain(|p| p.id != f.party_id);
    l.index_parties();
    l.push_event(
        "raid",
        format!("Raid {} {} ({reason})", f.template, f.party_id),
        now,
        4,
    );
}

#[cfg(test)]
fn start(state: &mut WorldState, now: i64, object: u32, members: [i64; 9]) {
    form(
        state,
        now,
        object,
        members,
        [economy::Outfitting::default(); 9],
    );
}

// Prefer a viable approach from the tank's side. Never materialize the
// party inside a wall or on the floor above its target. Without geodata
// the first approach preserves the ordinary travel/range checks.
fn formation(
    geo: &mut crate::game_server::geodata::NativeGeodata,
    center: (i32, i32, i32),
    angle: f64,
) -> Option<[(i32, i32, i32); 9]> {
    for radius in [720., 560.] {
        for sector in [0, 1, -1, 2, -2, 3, -3, 4, -4, 5, -5, 6] {
            let a = angle + f64::from(sector) * std::f64::consts::PI / 6.;
            let mut points = [center; 9];
            let mut valid = true;
            for (n, point) in points.iter_mut().enumerate() {
                let r = radius + (n % 3) as f64 * 50.;
                let alpha = a + (n as i32 / 3 - 1) as f64 * 0.08;
                let x = center.0 + (alpha.cos() * r).round() as i32;
                let y = center.1 + (alpha.sin() * r).round() as i32;
                let z = geo.floor_z(x, y, center.2).unwrap_or(center.2);
                *point = (x, y, z);
                if z.abs_diff(center.2) > 240
                    || !geo.is_walkable_stand_point(x, y, z)
                    || !geo.has_line_of_sight(*point, center)
                    || (n == 0 && !geo.can_walk_straight(*point, center))
                {
                    valid = false;
                    break;
                }
            }
            if valid {
                return Some(points);
            }
        }
    }
    None
}

fn form(
    state: &mut WorldState,
    now: i64,
    object: u32,
    members: [i64; 9],
    mut supplies: [economy::Outfitting; 9],
) {
    let npc = &state.npc_world.npcs[&object];
    let template = npc.template.self_id;
    let Some(pos) = state.hot_world.get_entity(object) else {
        return;
    };
    let l = &mut state.sim.living;
    let cfg = &state.sim.config.bot_population;
    let angle = (l.bots[l.by_id[&members[0]]].loc_y as f64 - pos.y as f64)
        .atan2(l.bots[l.by_id[&members[0]]].loc_x as f64 - pos.x as f64);
    let Some(places) = formation(
        &mut state.geodata,
        (pos.x as i32, pos.y as i32, pos.z as i32),
        angle,
    ) else {
        l.work.raid_terrain_refusals += 1;
        l.raid_unreachable_until
            .insert(template, now.saturating_add(10 * 60_000));
        return;
    };
    let cooldown = clamped_ms(cfg.opportunistic_raid_member_cooldown_ms);
    l.next_raid_start_ms = now.saturating_add(clamped_ms(cfg.opportunistic_raid_interval_ms));
    if supplies.iter().any(economy::Outfitting::shopping) {
        l.work.raid_preparations += 1;
    }
    let party_id = format!("native_raid_{object}_{now}");
    for (n, &id) in members.iter().enumerate() {
        let b = &mut l.bots[l.by_id[&id]];
        b.party_id = Some(party_id.clone());
        b.observing_raid = Some(template);
        let point = places[n];
        b.extra_stats
            .insert("nativeRaidPacingAt".into(), json!(l.next_raid_start_ms));
        b.extra_stats.insert(
            "nativeRaidCooldownUntil".into(),
            json!(now.saturating_add(cooldown)),
        );
        supplies[n].begin(b, point, now);
    }
    l.party_slots.reserve(9);
    for id in members {
        l.party_slots.insert(id, l.parties.len());
    }
    l.parties.push(SimParty {
        id: party_id.clone(),
        members: members.to_vec(),
    });
    l.trace.formed(&party_id, &members, "raid");
    l.trace.record(members[0], "raid", || json!({"phase":"forming","members":members.len(),
        "party":party_id,"npcId":template}));
    l.raid_fights.push(RaidFight {
        template,
        object,
        party_id,
        members,
        supplies,
        cooldown,
        started: now,
        rally: None,
        ready: None,
        last_progress: now,
        low_hp: pos.hp,
        focus: None,
        killed: false,
    });
    l.work.raid_assemblies += 1;
    l.push_event(
        "raid",
        format!(
            "Party led by {} is assembling for {}",
            members[0], npc.template.name
        ),
        now,
        2,
    );
}

pub(in crate::game_server) fn tick(
    world: &LoadedWorldData,
    state: &mut WorldState,
    now: i64,
    players: &[(i64, f64, f64)],
) {
    if !state.sim.living.initialized {
        return;
    }
    let mut active = std::mem::take(&mut state.sim.living.raid_fights);
    active.retain_mut(|f| {
        if let Some(reason) = cancel_or_advance(world, state, f, now) {
            release(&mut state.sim.living, f, now, reason);
            false
        } else {
            true
        }
    });
    state.sim.living.raid_fights = active;
    let l = &state.sim.living;
    if l.next_raid_review_ms > now && l.raid_catalog_ready {
        return;
    }
    let due = now >= l.next_raid_review_ms;
    snapshot(state, now);
    state.sim.living.raid_catalog_ready = true;
    if !due {
        return;
    }
    state.sim.living.next_raid_review_ms = now + REVIEW;
    if !state.sim.config.bot_population.opportunistic_raids_enabled
        || now < state.sim.living.next_raid_start_ms
        || state.sim.living.raid_fights.len()
            >= state
                .sim
                .config
                .bot_population
                .opportunistic_raid_max_parties as usize
    {
        return;
    }
    let mut report = roster::Search::default();
    let selected = roster::select(world, state, players, now, &mut report);
    state.sim.living.trace.record(0, "raid", || json!({"phase":"search",
        "outcome":if selected.is_some() {"found"}else{"unavailable"}}));
    if let Some((object, members, plans)) = selected {
        form(state, now, object, members, plans);
    }
    report.record(&mut state.sim.living.work);
}
