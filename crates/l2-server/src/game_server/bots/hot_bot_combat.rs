//! Hot living-world bot-vs-mob PvE combat loop (`#[cfg(feature = "bots")]`).
//!
//! Strictly bounded to **AoI-visible tracked hunting bots** (`bot_visibility.tracked`):
//! - Acquires real alive spawned monster `NpcInstance`s from `state.npc_world` via
//!   `state.hot_world.query_npcs_in_radius` (never shopkeepers, guards or summons).
//! - Approaches targets using wall-safe geodata pathing (`can_walk_straight` -> throttled `find_path`,
//!   waypoint-by-waypoint stepping, stall detection & blacklist).
//! - Executes real melee/bow `Attack (0x05)` swings and physical / magic `MagicSkillUse (0x48)` /
//!   `MagicSkillLaunched (0x76)` casts via `l2-hot-combat-core` formulas.
//! - Applies real damage to `state.npc_world` mobs through `combat::apply_damage_to_npc_from_bot`
//!   so viewers receive `StatusUpdate (0x0e)` HP drops, mobs retaliate onto the bot, and dead mobs
//!   emit `Die (0x06)` + normal corpse decay/respawn + bot EXP/SP/Adena credit.

use std::sync::{Arc, Mutex};

use l2_bot_ai_core::combat_policy::{rest_below_lines, rest_over};
use l2_bot_ops_core::bot_roles::{infer_role, ActorRoleInput};
use l2_bot_party_core::hunt_combat::{target_power_ratio, PowerRatioInput, TargetRole};
#[cfg(test)]
use l2_cold_world_core::rewards::calc_strong_type_kill_rewards;
use l2_party_core::PARTY_REWARD_RADIUS;
use l2_c4_protocol::game_responses::{
    encode_attack, encode_magic_skill_launched, encode_move_to_location, encode_skill_started,
    encode_stop_move,
};
use l2_hot_combat_core::{
    attack_times, distance_2d, is_within_range, position_context, resolve_melee_hit,
    DamageTrait, MeleeAttacker, PvpDamageKind,
};
use l2_hot_world_core::FLAG_ALIVE;

use crate::data_loader::LoadedWorldData;
#[cfg(test)]
use crate::data_loader::NpcTemplate;
use crate::persistence::WorldStore;

use super::bot_visibility::{
    bot_store_state, broadcast_bot_packet_in_state, BotPveActorSnap,
};
use crate::game_server::*;

pub(in crate::game_server) mod visible_servitors;
mod support;
pub(super) use support::nearby as nearby_healer;
pub(super) mod arrival;
pub(super) mod rest;
pub(super) use support::set_vitals as set_actor_vitals;
mod offense;
pub(in crate::game_server) mod party_raid;
mod soul;
pub(in crate::game_server) use soul::raid::raid_crystals;
use offense::BotPvePendingSkill;
mod scan;
pub(in crate::game_server) mod competition;
pub(super) mod field;
#[cfg(test)]
mod fixtures;
use scan::select_mob_target;
mod rewards;
mod motion;
mod formation;
pub(super) mod defense;
pub(super) mod pickup;
pub(in crate::game_server) mod companion_loot;
#[cfg(test)]
pub(in crate::game_server) use rewards::apply_hit as test_hit;
pub(in crate::game_server) use rewards::award_bot_share;
#[cfg(test)]
use rewards::award_bot_mob_kill;

// The economy has already debited this charge. Never synthesize a
// flash from the weapon alone when the bot has no compatible shots.
fn emit_bot_shot_charge(
    state: &mut WorldState,
    slot: usize,
    loaded: l2_hot_combat_core::shots::LoadedShots,
    out: &mut Vec<OutboundCmd>,
) {
    use l2_hot_combat_core::shots::ShotKind;
    let kind = if loaded.soulshot {
        ShotKind::Soulshot
    } else if loaded.blessed_spiritshot {
        ShotKind::BlessedSpiritshot
    } else if loaded.spiritshot {
        ShotKind::Spiritshot
    } else {
        return;
    };
    let bot = &state.sim.living.bots[slot];
    let Some(profile) = &bot.profile else { return };
    let id = bot.id;
    let Some(actor) = state.hot_world.get_entity(id as u32) else { return };
    let item = kind.self_id_for(profile.ammo.rank);
    let skill = crate::game_server::shots::shot_item_skill_id(item, kind);
    let (x, y, z) = support::point(&actor);
    let packet = encode_skill_started(id as i32, id as i32, skill, 1, 0, 0, x, y, z);
    broadcast_bot_packet_in_state(state, id, &packet, out);
}

const PVE_SEARCH_RADIUS_PRIMARY: f64 = 1_400.0;
const PVE_SEARCH_RADIUS_FALLBACK: f64 = 2_200.0;
const PVE_MAX_TARGET_DIST: f64 = 2_400.0;
const PVE_MAX_RAYCAST_CANDIDATES: usize = 8;
const PVE_RECHECK_MS: u64 = 500;
const PVE_POST_KILL_DELAY_MS: u64 = 450;
const PVE_PATH_THROTTLE_MS: u64 = 600;
const PVE_PATH_FAILURE_BACKOFF_MS: u64 = 2_000;
const PVE_FIND_PATH_MAX_NODES: u32 = 1_500;
const PVE_MAX_PATHS_PER_TICK: usize = 4;
const PVE_MAX_TARGET_SCANS_PER_TICK: usize = 24;
const PVE_MOVE_STEP_INTERVAL_MS: u64 = 100;
const PVE_STRAIGHT_RECHECK_MS: u64 = 250;
const PVE_ENGAGE_RECHECK_MS: u64 = 250;
const PVE_STALL_WINDOW_MS: u64 = 2_500;
const PVE_STALL_MIN_DIST: f64 = 24.0;
const PVE_BLACKLIST_MS: u64 = 15_000;
const PVE_BLACKLIST_CAP: usize = 8;
const PVE_DEFAULT_STEP_DT_SEC: f64 = 0.05;
const PVE_MAX_STEP_DT_SEC: f64 = 0.25;
const PVE_REST_BROADCAST_INTERVAL_MS: u64 = 1_000;
const COMPANION_TETHER_DIST: f64 = 900.0;
const COMPANION_ASSIST_RADIUS: f64 = 600.0;

#[derive(Clone, Default)]
pub(super) struct BotPveState {
    pub target_npc_id: Option<u32>,
    pub(super) last_attacker: Option<u32>,
    next_complaint: u64,
    dispute: Option<Box<competition::Pause>>,
    under_attack: bool,
    last_corpse_candidate: Option<(u32,u64)>,
    finish_without_pet: Option<(u32,u64)>,
    servitor_cast:bool,
    journey: Option<Box<field::Journey>>,
    opening: Option<formation::Opening>,
    pub(super) next_action_ms: u64,
    next_scan_ms: u64,
    pub(super) empty_scans: u8,
    pending_skill: Option<BotPvePendingSkill>,
    drain: Option<Box<soul::Drain>>,
    care: support::Care,
    route: Vec<(i32, i32, i32)>,
    route_cursor: usize,
    next_path_ms: u64,
    last_move_target: Option<(i32, i32, i32)>,
    last_move_step_ms: u64,
    last_straight_check_ms: u64,
    last_straight_dest: (i32, i32, i32),
    last_straight_clear: bool,
    last_engage_check_ms: u64,
    stall_anchor_ms: u64,
    stall_elapsed_ms: u64,
    stall_anchor_xy: (i32, i32),
    pub resting: bool,
    pub(super) rest_leader: Option<i64>,
    chat: Option<Box<arrival::Order>>,
    last_regen_ms: u64,
    last_regen_broadcast_ms: u64,
    last_rest_status: Option<(i32, i32)>,
    blacklist: Vec<(u32, u64)>,
}

struct BotPveBudget {
    paths_remaining: usize,
    scans_remaining: usize,
    deferred: bool,
}

impl BotPveBudget {
    fn for_tick() -> Self {
        Self {
            paths_remaining: PVE_MAX_PATHS_PER_TICK,
            scans_remaining: PVE_MAX_TARGET_SCANS_PER_TICK,
            deferred: false,
        }
    }

    #[cfg(test)]
    fn unlimited() -> Self {
        Self {
            paths_remaining: usize::MAX,
            scans_remaining: usize::MAX,
            deferred: false,
        }
    }
}

#[derive(Clone, Copy)]
struct BotPveLocSnap {
    loc_x: i32,
    loc_y: i32,
    loc_z: i32,
    level: i32,
    max_hp: f64,
}

impl BotPveState {
    pub(super) fn moving_to(&self, waypoint: (i32, i32, i32)) -> bool {
        self.last_move_target == Some(waypoint)
    }

    pub(super) fn raising(&self, id: i64, deaths: u64) -> Option<u64> {
        self.care.raising(id, deaths)
    }

    pub(super) fn steps(&self) -> (usize, bool) {
        (self.route.len().saturating_sub(self.route_cursor), self.last_move_target.is_some())
    }

    pub(super) fn protecting_leader(&self) -> bool {
        self.care.ward.is_some()
    }

    pub(super) fn casting(&self) -> bool {
        self.servitor_cast || self.pending_skill.is_some() || self.care.casting()
            || self.drain.as_ref().is_some_and(|d|d.casting())
    }

    pub(super) fn waiting_for_speaker(&self) -> bool {
        self.chat.is_some() || self.under_attack || self.engaged()
    }

    pub(super) fn engaged(&self) -> bool {
        self.target_npc_id.is_some() || self.casting()
    }

    pub(super) fn is_controlling(&self) -> bool {
        self.engaged() || self.resting || self.chat.is_some() || self.journey.as_ref().is_some_and(|j|j.moving())
    }

    pub(super) fn is_blacklisted(&self, npc_id: u32, now_ms: u64) -> bool {
        self.blacklist
            .iter()
            .any(|&(id, until)| id == npc_id && now_ms < until)
    }

    fn blacklist_npc(&mut self, npc_id: u32, now_ms: u64) {
        self.blacklist.retain(|&(_, until)| now_ms < until);
        if self.blacklist.len() >= PVE_BLACKLIST_CAP {
            self.blacklist.remove(0);
        }
        self.blacklist
            .push((npc_id, now_ms.saturating_add(PVE_BLACKLIST_MS)));
    }

    fn clear_target(&mut self) {
        self.target_npc_id = None;
        self.opening = None;
        self.care.pace = None;
        self.pending_skill = None;
        self.drain = None;
        self.route.clear();
        self.route_cursor = 0;
        self.last_move_target = None;
        self.last_straight_check_ms = 0;
        self.last_straight_dest = (0, 0, 0);
        self.last_straight_clear = false;
        self.last_engage_check_ms = 0;
        self.stall_anchor_ms = 0;
        self.stall_elapsed_ms = 0;
    }
}

fn is_same_party_member(state: &WorldState, bot_id: i64, other_char_id: i64) -> bool {
    state
        .sim
        .parties
        .group_for_char(bot_id)
        .is_some_and(|(_, group)| group.roster.contains(other_char_id))
}

/// Returns the human party leader's `(leader_id, x, y, z, alive)` anchor even
/// while the leader is dead so companion tethering never silently disables.
fn party_human_anchor_pos(state: &WorldState, bot_id: i64) -> Option<(i64, f64, f64, f64, bool)> {
    let group = state.sim.parties.combat_party(bot_id)?;
    let leader_id = group.roster.leader();
    if leader_id == bot_id || !state.char_to_conn.contains_key(&leader_id) {
        return None;
    }
    let entity = u32::try_from(leader_id).ok()?;
    let snap = state.hot_world.get_entity(entity)?;
    let alive = (snap.flags & FLAG_ALIVE) != 0;
    let orders=&state.sim.living.bot_visibility.orders;
    let (x,y,z)=orders.held_at(bot_id).or_else(||
        state.sim.parties.auxiliary_member(bot_id).then(||orders.destination(bot_id)).flatten()
    ).unwrap_or((snap.x,snap.y,snap.z));
    Some((leader_id, x.into(), y.into(), z.into(), alive))
}

fn human_engaged_npc(state: &WorldState, member_id: i64, npc_id: u32) -> bool {
    if let Some(&conn_id) = state.char_to_conn.get(&member_id) {
        if state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| session_engages_npc(s, npc_id))
        {
            return true;
        }
    }
    if let Some(npc) = state.npc_world.npcs.get(&npc_id) {
        if npc
            .combat
            .as_ref()
            .is_some_and(|c| i64::from(c.target_id) == member_id)
        {
            return true;
        }
    }
    if let Ok(eid) = u32::try_from(member_id) {
        if state
            .npc_world
            .npc_damage_contrib
            .get(&npc_id)
            .is_some_and(|m| m.contains_key(&eid))
        {
            return true;
        }
    }
    state.npc_world.npc_hate.get(&npc_id).is_some_and(|entries| {
        entries
            .iter()
            .any(|(key, _)| key.parse::<i64>().is_ok_and(|p| p == member_id))
    })
}

/// Resolves the living, online human party member strictly within 3D
/// `PARTY_REWARD_RADIUS` of `npc_id` who owns loot/party-EXP dispatch when a
/// companion lands a killing blow. Prefers the party leader, then an engaged
/// human party member, then any living human party member in range.
fn companion_reward_owner(state: &WorldState, bot_id: i64, npc_id: u32) -> Option<u32> {
    let (_, group) = state.sim.parties.group_for_char(bot_id)?;
    let npc_snap = state.hot_world.get_entity(npc_id)?;
    let nx = f64::from(npc_snap.x);
    let ny = f64::from(npc_snap.y);
    let nz = f64::from(npc_snap.z);
    let max_sq = PARTY_REWARD_RADIUS * PARTY_REWARD_RADIUS;
    let eligible = |member_id: i64| -> Option<u32> {
        if member_id == bot_id || !state.char_to_conn.contains_key(&member_id) {
            return None;
        }
        let eid = u32::try_from(member_id).ok()?;
        let snap = state.hot_world.get_entity(eid)?;
        if (snap.flags & FLAG_ALIVE) == 0 {
            return None;
        }
        let dx = f64::from(snap.x) - nx;
        let dy = f64::from(snap.y) - ny;
        let dz = f64::from(snap.z) - nz;
        let dist_sq = dx * dx + dy * dy + dz * dz;
        (dist_sq.is_finite() && dist_sq < max_sq).then_some(eid)
    };
    let leader_id = group.roster.leader();
    if let Some(eid) = eligible(leader_id) {
        return Some(eid);
    }
    let mut fallback: Option<u32> = None;
    for &member_id in group.roster.members() {
        if member_id == leader_id {
            continue;
        }
        if let Some(eid) = eligible(member_id) {
            if human_engaged_npc(state, member_id, npc_id) {
                return Some(eid);
            }
            if fallback.is_none() {
                fallback = Some(eid);
            }
        }
    }
    fallback
}

/// Returns a huntable, non-blacklisted, in-range mob currently targeted,
/// approached, cast on, or hit by a human party member (O(party_size) via
/// `char_to_conn`), optionally excluding `exclude_tid`.
#[allow(clippy::too_many_arguments)]
fn party_huntable_target(
    world_data: &LoadedWorldData,
    state: &WorldState,
    bot_id: i64,
    bot_entity: u32,
    bx: f64,
    by: f64,
    bz: f64,
    leader_anchor_xy: Option<(f64, f64)>,
    exclude_tid: Option<u32>,
    epoch_now: u64,
) -> Option<u32> {
    let group = state.sim.parties.combat_party(bot_id)?;
    if !state.sim.living.bot_visibility.orders.rules(bot_id).assists() {return None}
    let check_candidate = |tid: u32| -> Option<u32> {
        if exclude_tid == Some(tid) {
            return None;
        }
        let blacklisted = state
            .sim
            .living
            .bot_visibility
            .pve
            .get(&bot_id)
            .is_some_and(|p| p.is_blacklisted(tid, epoch_now));
        if blacklisted || !is_huntable_mob(world_data, state, bot_entity, tid, epoch_now) {
            return None;
        }
        let snap = state.hot_world.get_entity(tid)?;
        let mx = f64::from(snap.x);
        let my = f64::from(snap.y);
        let mz = f64::from(snap.z);
        let dist = distance_2d(bx, by, mx, my);
        if dist > PVE_SEARCH_RADIUS_FALLBACK || (bz - mz).abs() > 800.0 {
            return None;
        }
        // Keep party-engaged targets inside COMPANION_TETHER_DIST of the leader anchor
        // so the companion never ping-pongs across the 900u tether boundary.
        if let Some((lx, ly)) = leader_anchor_xy {
            if distance_2d(lx, ly, mx, my) > COMPANION_TETHER_DIST {
                return None;
            }
        }
        Some(tid)
    };
    let leader_id = group.roster.leader();
    let ordered = std::iter::once(leader_id).chain(
        group
            .roster
            .members()
            .iter()
            .copied()
            .filter(|&m| m != leader_id),
    );
    for member_id in ordered {
        if member_id == bot_id {
            continue;
        }
        let Some(&conn_id) = state.char_to_conn.get(&member_id) else {
            if state.sim.parties.auxiliary_member(bot_id)
                && let Some(tid)=state.sim.living.bot_visibility.pve.get(&member_id).and_then(|p|p.target_npc_id)
                && let Some(valid)=check_candidate(tid) {return Some(valid)}
            continue;
        };
        let Some(session) = state.sessions.get(&conn_id) else {
            continue;
        };
        let candidates = [
            session.combat.active_cast.as_ref().map(|c| c.target_id),
            session.combat.pending_hit.map(|h| h.target_id),
            session.combat.auto_target_id,
            session.combat.repeat_target_id,
            session.player_approach.map(|a| a.target_id),
            session.skill_approach.map(|a| a.target_id),
        ];
        for cand in candidates.into_iter().flatten() {
            if let Some(valid) = check_candidate(cand) {
                return Some(valid);
            }
        }
        for hit in &session.combat.extra_hits {
            if let Some(valid) = check_candidate(hit.target_id) {
                return Some(valid);
            }
        }
    }
    None
}

fn session_engages_npc(session: &ConnSession, npc_id: u32) -> bool {
    session.combat.auto_target_id == Some(npc_id)
        || session.combat.repeat_target_id == Some(npc_id)
        || session.combat.pending_hit.is_some_and(|h| h.target_id == npc_id)
        || session.combat.extra_hits.iter().any(|h| h.target_id == npc_id)
        || session
            .combat
            .active_cast
            .as_ref()
            .is_some_and(|c| c.target_id == npc_id)
        || session.player_approach.is_some_and(|a| a.target_id == npc_id)
        || session.skill_approach.is_some_and(|a| a.target_id == npc_id)
}

fn mob_engaged_by_party_human(state: &WorldState, npc_id: u32, bot_id: i64) -> bool {
    let Some(group) = state.sim.parties.combat_party(bot_id) else {
        return false;
    };
    let auxiliary = state.sim.parties.auxiliary_member(bot_id);
    for &member_id in group.roster.members() {
        if auxiliary && state.sim.living.bot_visibility.pve.get(&member_id).is_some_and(|v|v.target_npc_id==Some(npc_id)) {
            return true;
        }
        if member_id == bot_id {
            continue;
        }
        if let Some(&conn_id) = state.char_to_conn.get(&member_id) {
            if state
                .sessions
                .get(&conn_id)
                .is_some_and(|s| session_engages_npc(s, npc_id))
            {
                return true;
            }
        }
    }
    if let Some(npc) = state.npc_world.npcs.get(&npc_id) {
        if let Some(combat) = npc.combat.as_ref() {
            let tid = i64::from(combat.target_id);
            if tid != 0
                && tid != bot_id
                && state.char_to_conn.contains_key(&tid)
                && group.roster.contains(tid)
            {
                return true;
            }
        }
    }
    if state.npc_world.npc_damage_contrib.get(&npc_id).is_some_and(|m| {
        m.keys().any(|&pid| {
            let p = i64::from(pid);
            p != bot_id && state.char_to_conn.contains_key(&p) && group.roster.contains(p)
        })
    }) {
        return true;
    }
    state.npc_world.npc_hate.get(&npc_id).is_some_and(|entries| {
        entries.iter().any(|(key, _)| {
            key.parse::<i64>().is_ok_and(|p| {
                p != bot_id && state.char_to_conn.contains_key(&p) && group.roster.contains(p)
            })
        })
    })
}

pub(super) fn mob_has_human_player_engagement(state: &WorldState, npc_id: u32, bot_entity: u32) -> bool {
    let bot_id = i64::from(bot_entity);
    let blocks_bot = |pid: i64| {
        pid != bot_id
            && state.char_to_conn.contains_key(&pid)
            && !is_same_party_member(state, bot_id, pid)
            && !state.sim.parties.same_command(bot_id, pid)
    };
    // Check live human session targets/pending swings/approaches/casts so solo bots
    // never swarm and kill-steal before a player's first hit or missed swing lands.
    for (&pid, &conn_id) in &state.char_to_conn {
        if blocks_bot(pid)
            && state
                .sessions
                .get(&conn_id)
                .is_some_and(|s| session_engages_npc(s, npc_id))
        {
            return true;
        }
    }
    if let Some(npc) = state.npc_world.npcs.get(&npc_id) {
        if let Some(combat) = npc.combat.as_ref() {
            let tid = i64::from(combat.target_id);
            if tid != 0 && blocks_bot(tid) {
                return true;
            }
        }
    }
    if state.npc_world.npc_damage_contrib.get(&npc_id).is_some_and(|m| {
        m.keys().any(|&pid| blocks_bot(i64::from(pid)))
    }) {
        return true;
    }
    state.npc_world.npc_hate.get(&npc_id).is_some_and(|entries| {
        entries.iter().any(|(key, _)| {
            key.parse::<i64>().is_ok_and(blocks_bot)
        })
    })
}

/// A private hunt may assist its own party, never another bot's pull.
/// Human party focus is authoritative even if a bot claimed the mob earlier.
fn may_assist(state: &WorldState, bot_id: i64, owner: i64) -> bool {
    if bot_id == owner || is_same_party_member(state, bot_id, owner) || state.sim.parties.same_command(bot_id,owner) {
        return true;
    }
    state.sim.living.same_hunt(bot_id, owner)
        || state.sim.living.siege.group(bot_id).is_some_and(|g|g.contains(&owner))
}

fn refresh_claims(visibility: &mut super::bot_visibility::BotVisibility, ids: &[i64]) {
    visibility.npc_claims.clear();
    for &id in ids {
        let Some(pve)=visibility.pve.get_mut(&id) else {continue};
        pve.under_attack=false;
        if let Some(target) = pve.target_npc_id {
            visibility.npc_claims.entry(target).or_insert(id);
        }
    }
}

pub(super) fn is_huntable_mob(
    world_data: &LoadedWorldData,
    state: &WorldState,
    bot_entity: u32,
    npc_id: u32,
    epoch_now: u64,
) -> bool {
    huntable(world_data, state, bot_entity, npc_id, epoch_now, false)
}

fn huntable(
    world_data: &LoadedWorldData,
    state: &WorldState,
    bot_entity: u32,
    npc_id: u32,
    epoch_now: u64,
    selecting: bool,
) -> bool {
    if state.npc_world.summons.contains_key(&npc_id) {
        return false;
    }
    let Some(npc) = state.npc_world.npcs.get(&npc_id) else {
        return false;
    };
    if npc.dead { return false; }
    let l = &state.sim.living;
    let actor = l.by_id.get(&i64::from(bot_entity)).and_then(|&i| l.bots.get(i));
    if let Some(b)=actor.filter(|b|b.activity=="siege") {
        return npc.template.is_attackable() && npc.template.is_killable()
            && super::siege::target_allowed(state,b,npc_id);
    }
    if crate::game_server::siege::is_passive_siege_structure(state, npc_id) {
        return false;
    }
    if state.npc_world.quest_spawns.contains_key(&npc_id) || npc.template.self_id == 5181 {
        if !actor.is_some_and(|b| super::living_world::ambition::quest_target(state,b,npc_id)
            || super::living_world::couriers::chest_target(state,b,npc_id,epoch_now as i64))
            || !npc.template.is_attackable() || !npc.template.is_killable() {return false}
    } else if let Some(raider) = actor.filter(|a|a.observing_raid.is_some()) {
        if super::living_world::raids::objective(state, raider, epoch_now) != Some(npc_id) {
            return false;
        }
    } else if let Some((boss_id, boss)) = state.npc_world.minion_leader_by_npc.get(&npc_id)
        .and_then(|&id| state.npc_world.npcs.get(&id).map(|leader| (id,leader)))
        .filter(|(_, n)| n.template.raid_boss)
        .or_else(|| npc.template.raid_boss.then_some((npc_id,npc)))
    {
        // Use the actual order again at release. Old contribution/hate
        // entries alone never authorize another raid pull.
        let Some(b) = actor.filter(|b| b.activity == "party_companion") else { return false };
        if boss.dead || !npc.template.is_attackable() || !npc.template.is_killable()
            || state.npc_world.quest_spawns.contains_key(&boss_id)
            || (l2_world_data::spawn::grand_boss_respawn_hours(boss.template.self_id).is_none()
                && l2_c4_rules_core::raid_curse_applies(b.level, boss.template.level))
            || !party_raid::may_attack(state, b.id, boss_id, npc_id)
            || (boss_id != npc_id
                && (mob_has_human_player_engagement(state, boss_id, bot_entity)
                    || super::living_world::raids::controlled(state, npc_id)))
        {
            return false;
        }
    } else if !super::hunting_spots::huntable(&npc.template,
            npc.blueprint.as_ref().map_or("", |b| b.clan_name.as_ref())) {
        return false;
    }
    if !competition::allowed(state, i64::from(bot_entity), npc_id, epoch_now, selecting) { return false; }
    // Never kill-steal or suppress rewards on mobs touched by a real human player.
    if mob_has_human_player_engagement(state, npc_id, bot_entity) {
        return false;
    }
    let Some(snap) = state.hot_world.get_entity(npc_id) else {
        return false;
    };
    if (snap.flags & FLAG_ALIVE) == 0 || snap.hp <= 0.0 {
        return false;
    }
    // C4 starter camps can be entirely inside a peace zone. AttackExec
    // protects players there. A naturally spawned ordinary monster can
    // still be trained on, but do not pull one across a town boundary.
    let x = f64::from(snap.x);
    let y = f64::from(snap.y);
    let z = Some(snap.z.round() as i32);
    let zones = &world_data.zones;
    let origin = state.hot_world.get_entity(bot_entity);
    if let Some(zone) = zones.town_zone_at(x, y, z).filter(|t| t.peace)
        .or_else(|| zones.peace_zone_at(x, y, z))
    {
        return npc.blueprint.is_some() && npc.template.kind == "Monster" && !npc.template.raid_boss
            && !state.npc_world.quest_spawns.contains_key(&npc_id)
            && !state.npc_world.minion_leader_by_npc.contains_key(&npc_id)
            && zone.contains(npc.home_x.into(), npc.home_y.into(), Some(npc.home_z))
            && origin.is_some_and(|p| zone.contains(p.x.into(), p.y.into(), Some(p.z.round() as i32)));
    }
    !origin.is_some_and(|p| zones.is_in_peace_zone(p.x.into(), p.y.into(), Some(p.z.round() as i32)))
}

fn bot_is_mage_like(cached: &BotPveActorSnap) -> bool {
    cached.skill.is_some_and(|s| s.magic)
}

#[allow(clippy::too_many_arguments)]
/// Interrupt only the forbidden channel. Keep paid MP, items, cursor
/// deadlines, reuse and hate. A root can stop a chase without cancelling
/// a stationary cast. Released crystals and existing pet buffs survive.
pub(super) fn interrupt(
    state: &mut WorldState,
    id: i64,
    control: l2_hot_combat_core::EffectImpairments,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) {
    use l2_hot_combat_core::{can_move, can_cast};
    let l = &mut state.sim.living;
    let Some(&slot) = l.by_id.get(&id) else { return; };
    let vis = &mut l.bot_visibility;
    let mut cancelled = vis.interrupt_retaliation(id, &control);
    if let Some(p) = vis.pve.get_mut(&id) {
        if p.pending_skill.is_some_and(|c| !can_cast(&control, c.magic())) {
            p.pending_skill = None;
            cancelled = true;
        }
        cancelled |= p.care.interrupt(&control);
        if !can_cast(&control, true) {
            if p.drain.as_ref().is_some_and(|d| d.casting()) {
                p.drain = None;
                cancelled = true;
            }
            if p.servitor_cast {
                p.servitor_cast = false;
                let b = &mut l.bots[slot];
                if b.servitor.as_ref().is_some_and(|life| life.arrives > now as i64) {
                    b.servitor = None;
                    cancelled = true;
                } else if let Some(life) = &mut b.servitor {
                    if life.heal_at > now as i64 {
                        life.heal_at = 0;
                        life.heal = 0.;
                        cancelled = true;
                    }
                    let n = life.enchantments.len();
                    life.enchantments.retain(|e| e.release <= now as i64);
                    cancelled |= life.enchantments.len() != n;
                }
            }
        }
        if !can_move(&control) {
            p.route.clear();
            p.route_cursor = 0;
        }
    }
    let head = vis.tracked_head(id);
    if cancelled {
        state.sim.living.work.hot_cast_interrupts += 1;
        let packet = l2_c4_protocol::game_responses::encode_magic_skill_canceld(id as i32);
        broadcast_bot_packet_in_state(state, id, &packet, out);
    }
    if !can_move(&control) && let Some(s) = state.hot_world.get_entity(id as u32) {
        emit_stop_move_if_moving(state, id, s.x.round() as i32, s.y.round() as i32,
            s.z.round() as i32, head, now, out);
    }
}

#[cfg(test)]
/// Returns Strong Type scaled `(base_exp, base_sp, effective_max_hp)` for a
/// hot-bot PvE NPC target, matching `progression.rs` / `party_rewards.rs` and
/// `npc_world.rs`.
#[inline]
fn npc_strong_type_rewards_and_max_hp(tmpl: &NpcTemplate) -> (f64, i64, f64) {
    let (base_exp, base_sp) = calc_strong_type_kill_rewards(
        tmpl.level,
        tmpl.exp,
        tmpl.sp,
        tmpl.strong_type_max_hp_mul,
    );
    (base_exp, base_sp.round() as i64, tmpl.effective_max_hp())
}

/// Forced displacement cancels an outgoing action and its old path.
/// Keep one position in the simulation, combat world and visibility index.
pub(in crate::game_server) fn pull_to_boss(
    state: &mut WorldState,
    target: u32,
    to: crate::data_loader::NpcSpawnCoord,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let id = i64::from(target);
    let Some(&idx) = state.sim.living.by_id.get(&id) else { return false; };
    if state.sim.living.bots[idx].dead || !state.sim.living.bot_visibility.is_tracked(id) {
        return false;
    }
    interrupt(state, id, l2_hot_combat_core::EffectImpairments {
        disabled: true, ..Default::default()
    }, now, out);
    let (x, y, z) = (to.loc_x, to.loc_y, to.loc_z);
    let b = &mut state.sim.living.bots[idx];
    (b.loc_x, b.loc_y, b.loc_z) = (x, y, z);
    (b.target_x, b.target_y, b.target_z) = (x, y, z);
    b.move_from = (x, y, z);
    b.move_started_ms = now as i64;
    b.move_ends_ms = now as i64;
    b.route.clear();
    state.sim.living.bot_visibility.set_tracked_pos_and_target(id, (x, y, z), None, to.head);
    let _ = state.hot_world.stop_movement(target);
    let _ = state.hot_world.set_position(target, x as f32, y as f32, z as f32);
    state.aoi_grid.upsert(target, f64::from(x), f64::from(y));
    let pkt = l2_c4_protocol::game_responses::encode_teleport_to_location(
        target as i32, x, y, z, false,
    );
    broadcast_bot_packet_in_state(state, id, &pkt, out);
    true
}

fn emit_stop_move_if_moving(
    state: &mut WorldState,
    bot_id: i64,
    x: i32,
    y: i32,
    z: i32,
    head: i32,
    epoch_now: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let mut should_emit = false;
    if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
        if pve.last_move_target.take().is_some() {
            should_emit = true;
        }
    }
    if state.sim.living.bot_visibility.take_tracked_target(bot_id) {
        should_emit = true;
    }
    // Always snap bot target and move timestamps to current position so
    // sync_visible_bots never re-broadcasts a stale MoveToLocation (20 Hz oscillation).
    if let Some(&idx) = state.sim.living.by_id.get(&bot_id) {
        if let Some(bot) = state.sim.living.bots.get_mut(idx) {
            if (bot.target_x, bot.target_y, bot.target_z) != (x, y, z)
                || bot.move_ends_ms > bot.move_started_ms
            {
                bot.target_x = x;
                bot.target_y = y;
                bot.target_z = z;
                bot.move_from = (x, y, z);
                bot.move_started_ms = epoch_now as i64;
                bot.move_ends_ms = epoch_now as i64;
                bot.route.clear();
            }
        }
    }
    if should_emit {
        let pkt = encode_stop_move(bot_id as i32, x, y, z, head);
        broadcast_bot_packet_in_state(state, bot_id, &pkt, outbound);
    }
}

/// An approach, target selection, or pre-cast is not a raid pull. A
/// secondary party joins only when the main roster actually has aggro or
/// inflicted damage. After a tank dies its surviving peers still count.
fn main_opened_raid(state:&WorldState,id:i64,boss:u32)->bool{
    let Some(group)=state.sim.parties.combat_party(id) else{return false};
    let world=&state.npc_world;
    world.npcs.get(&boss).and_then(|n|n.combat).is_some_and(|c|group.roster.contains(c.target_id.into()))
        || world.npc_damage_contrib.get(&boss).is_some_and(|entries|
            entries.keys().any(|&id|group.roster.contains(id.into())))
        || world.npc_hate.get(&boss).is_some_and(|entries|entries.iter().any(|(k,_)|
            k.parse::<i64>().is_ok_and(|id|group.roster.contains(id))))
}

/// Apply the leader's current rules to both retained and new targets.
/// Never evaluate unrelated world actors when a companion can only defend.
fn companion_engages(state:&WorldState, id:i64, npc:u32, party_engaged:bool)->bool {
    let Some((pid,group))=state.sim.parties.group_for_char(id) else {return false};
    let victim=state.npc_world.npcs.get(&npc).and_then(|n|n.combat)
        .map(|c|i64::from(c.target_id)).filter(|v|state.sim.parties.command_contains(pid,*v));
    let l=&state.sim.living;
    let rules=l.bot_visibility.orders.rules(id);
    let hold=l.bot_visibility.orders.held_at(id);
    if let Some((x,y,z))=hold
        && state.hot_world.get_entity(npc).is_none_or(|t|(x-t.x).hypot(y-t.y).hypot(z-t.z)>900.){return false}
    if state.sim.parties.squad(pid).is_some() || hold.is_some() {
        return rules.engages(id,victim,party_engaged,false);
    }
    let available=||group.roster.members().iter().all(|&other| {
        if other==id {return true}
        let Some(&slot)=l.by_id.get(&other) else{return true};
        let peer=&l.bots[slot];
        if peer.dead || peer.hp < peer.max_hp*0.35 {return false}
        !l.bot_visibility.pve.get(&other).is_some_and(|p|p.target_npc_id.is_some_and(|t|t!=npc))
    });
    rules.engages(id,victim,party_engaged,
        rules.pull==super::companions::orders::Pull::Member(id) && available()
        || rules.pull==super::companions::orders::Pull::Auto)
}

/// Advances hot PvE combat for every tracked visible hunting bot.
/// Strictly `O(visible_bots)` — zero cost when no real players are online.
pub(super) fn tick_bot_pve_combat(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    epoch_now: u64,
    wall_now: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let clock = super::chatter::clock(state);
    state.sim.living.bot_visibility.orders.expire_policies(clock);
    if state.sim.living.bot_visibility.tracked_is_empty()
        || state.char_to_conn.is_empty() && !state.sim.living.interest.running
            && state.sim.living.ambition.idle()
            && !state.sim.living.siege.fielding()
            && !state.sim.living.raid_fights.iter().any(|f|f.in_arena()) {
        return;
    }

    if !state.sim.living.bot_visibility.collections.is_empty() {
        let l = &mut state.sim.living;
        l.bot_visibility.collections.retain(|id,t| {
            if epoch_now >= t.expires {
                l.work.ground_timeouts += 1;
                return false;
            }
            l.by_id.get(id).is_some_and(|&i| {
                let b = &l.bots[i];
                !b.dead && b.activity == "hunting"
            })
        });
    }
    party_raid::prepare(world_data, state, epoch_now, outbound);
    companion_loot::prepare(state, epoch_now);
    let bot_ids = state.sim.living.bot_visibility.take_sorted_tracked_ids_buf();
    refresh_claims(&mut state.sim.living.bot_visibility, &bot_ids);
    competition::mark_incoming(state);
    super::buff_service::nearby::find(world_data, state, &bot_ids, epoch_now);
    field::prepare(world_data,state,&bot_ids,epoch_now);
    let len = bot_ids.len();
    let start = if len > 0 {
        state.sim.living.bot_visibility.pve_cursor % len
    } else {
        0
    };
    let mut budget = BotPveBudget::for_tick();
    let mut first_deferred: Option<usize> = None;
    for offset in 0..len {
        let idx = (start + offset) % len;
        let bot_id = bot_ids[idx];
        budget.deferred = false;
        if let Some(&slot) = state.sim.living.by_id.get(&bot_id) {
            super::recovery::visible(state, slot, epoch_now, outbound);
            let l = &mut state.sim.living;
            let b = &mut l.bots[slot];
            if let Some(stats) = b.buffs.expire_changes(epoch_now) {
                if stats {
                    super::buffs::recompute_visible(b, world_data, &mut l.bot_visibility);
                    let (hp, mp) = (b.hp, b.mp);
                    let cp = state.hot_world.get_entity(bot_id as u32).map_or(0., |s| f64::from(s.cp));
                    super::aid::write_vitals(state, bot_id as u32, hp, mp, cp, outbound);
                }
                state.sim.living.work.buff_expiries += 1;
            }
            if state.sim.living.bots[slot].servitor.is_some(){
                visible_servitors::show(world_data,state,slot,epoch_now,wall_now,outbound);
            }
        }
        if state.sim.living.services.booked(bot_id) { continue; }
        tick_single_bot_pve(
            world_data,
            store,
            state,
            bot_id,
            epoch_now,
            wall_now,
            outbound,
            &mut budget,
        );
        if !state.npc_world.owner_to_summon.is_empty() {
            visible_servitors::sync_order(state,bot_id,wall_now,outbound);
        }
        if budget.deferred && first_deferred.is_none() {
            first_deferred = Some(idx);
        }
    }
    state.sim.living.bot_visibility.pve_cursor = first_deferred.unwrap_or(0);
    state.sim.living.bot_visibility.restore_sorted_tracked_ids_buf(bot_ids);
}

#[allow(clippy::too_many_arguments)]
fn tick_single_bot_pve(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    bot_id: i64,
    epoch_now: u64,
    wall_now: u64,
    outbound: &mut Vec<OutboundCmd>,
    budget: &mut BotPveBudget,
) {
    let interrupted = rest::interrupt(world_data, state, bot_id, epoch_now, outbound);
    let v = &state.sim.living.bot_visibility;
    let defending = v.defending(bot_id);
    if state.char_to_conn.contains_key(&bot_id)
        || (!defending && v.is_retaliating(bot_id))
    {
        state.sim.living.bot_visibility.pve.remove(&bot_id);
        return;
    }
    // A hostile hit hands the next decision to PvP, not an already
    // paid heal, summon, drain or shot waiting for its release time.
    if defending && !v.pve.get(&bot_id).is_some_and(|p| p.casting()) {
        return;
    }
    let Some(&idx) = state.sim.living.by_id.get(&bot_id) else {
        state.sim.living.bot_visibility.pve.remove(&bot_id);
        return;
    };
    let (bot_loc, is_eligible, is_companion) = {
        let bot = &state.sim.living.bots[idx];
        let companion = bot.activity == "party_companion";
        let eligible = !bot.dead
            && !bot.war_patrol()
            && (matches!(bot.activity.as_str(), "hunting" | "raid" | "ambition" | "alliance" | "siege") || companion
                || matches!(bot.activity.as_str(), "idle" | "town")
                    && v.pve.get(&bot_id).is_some_and(|p| p.care.serving_player()))
            && bot.afk_shop.is_none()
            && bot_store_state(bot).is_none();
        (
            BotPveLocSnap {
                loc_x: bot.loc_x,
                loc_y: bot.loc_y,
                loc_z: bot.loc_z,
                level: bot.level,
                max_hp: bot.max_hp,
            },
            eligible,
            companion,
        )
    };
    if !is_eligible {
        state.sim.living.bot_visibility.pve.remove(&bot_id);
        return;
    }
    let in_siege = state.sim.living.bots[idx].activity == "siege";
    let Some(entity) = u32::try_from(bot_id).ok() else {
        return;
    };
    let Some(bot_snap) = state.hot_world.get_entity(entity) else {
        return;
    };
    if (bot_snap.flags & FLAG_ALIVE) == 0 {
        state.sim.living.bot_visibility.pve.remove(&bot_id);
        return;
    }
    if !state.sim.living.bots[idx].buffs.can_attack(epoch_now) {
        return;
    }
    let Some(cached) = state.sim.living.bot_visibility.view_pve_snapshot(bot_id) else {
        return;
    };

    if (is_companion || state.sim.living.bot_visibility.pve.get(&bot_id).is_some_and(|p| p.protecting_leader()))
        && support::alliance::protect(world_data, store, state, idx, epoch_now, wall_now, outbound)
    {
        return;
    }
    let raid = state
        .sim
        .living
        .bot_visibility
        .party_raids
        .order(bot_id)
        .filter(|_| is_companion);
    // Party companions stay tethered to their human leader (alive or dead) and
    // never silently fall back to unrestricted 2200u solo roaming.
    let companion_anchor = if is_companion {
        let Some(anchor) = party_human_anchor_pos(state, bot_id) else {
            emit_stop_move_if_moving(
                state,
                bot_id,
                bot_loc.loc_x,
                bot_loc.loc_y,
                bot_loc.loc_z,
                0,
                epoch_now,
                outbound,
            );
            if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                pve.clear_target();
            }
            return;
        };
        if distance_2d(
            f64::from(bot_snap.x),
            f64::from(bot_snap.y),
            anchor.1,
            anchor.2,
        ) > COMPANION_TETHER_DIST
            && raid.is_none()
            && !state.sim.living.bot_visibility.party_loot.walking(bot_id)
        {
            emit_stop_move_if_moving(
                state,
                bot_id,
                bot_loc.loc_x,
                bot_loc.loc_y,
                bot_loc.loc_z,
                0,
                epoch_now,
                outbound,
            );
            if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                pve.clear_target();
            }
            return;
        }
        Some(anchor)
    } else {
        None
    };

    // Copy only small scalar fields out of BotPveState (never clone route/blacklist Vecs).
    let (
        pve_pending,
        has_chat,
        mut pve_resting,
        pve_last_regen_ms,
        pve_last_regen_broadcast_ms,
        last_rest_status,
        pve_target_npc_id,
        pve_next_action_ms,
        mut pve_stall_anchor_ms,
        mut pve_stall_elapsed_ms,
        mut pve_stall_anchor_xy,
        mut pve_route_empty,
        mut pve_next_path_ms,
        pve_last_move_step_ms,
        pve_last_straight_check_ms,
        pve_last_straight_dest,
        pve_last_straight_clear,
        pve_last_engage_check_ms,
    ) = {
        let pve = state
            .sim
            .living
            .bot_visibility
            .pve
            .entry(bot_id)
            .or_default();
        if in_siege || raid.is_some_and(|order| !order.recovering()) {
            pve.resting = false;
        }
        (
            pve.pending_skill,
            pve.chat.is_some(),
            pve.resting,
            pve.last_regen_ms,
            pve.last_regen_broadcast_ms,
            pve.last_rest_status,
            pve.target_npc_id,
            pve.next_action_ms,
            pve.stall_anchor_ms,
            pve.stall_elapsed_ms,
            pve.stall_anchor_xy,
            pve.route_cursor >= pve.route.len(),
            pve.next_path_ms,
            pve.last_move_step_ms,
            pve.last_straight_check_ms,
            pve.last_straight_dest,
            pve.last_straight_clear,
            pve.last_engage_check_ms,
        )
    };

    if let Some(pve)=state.sim.living.bot_visibility.pve.get_mut(&bot_id) && pve.servitor_cast {
        if epoch_now<pve.next_action_ms {return}
        pve.servitor_cast=false;
    }
    if soul::pending(world_data, state, bot_id, &bot_snap, epoch_now, outbound) {
        return;
    }
    // 1. Resolve the paid skill before considering the next action.
    if let Some(pending) = pve_pending {
        if epoch_now < pending.land_at_ms {
            return;
        }
        offense::land(
            world_data,
            store,
            state,
            bot_id,
            entity,
            pending,
            cached.level,
            epoch_now,
            wall_now,
            outbound,
        );
        return;
    }

    if defending {
        if state.sim.living.bot_visibility.pve[&bot_id].care.casting() {
            support::tick(world_data,store,state,idx,epoch_now,wall_now,outbound);
        }
        return;
    }
    if !state.sim.living.bots[idx].buffs.available(super::recovery::ACTION_LOCK, epoch_now)
        || (in_siege && !state.sim.living.bot_visibility.pve[&bot_id].casting()
            && super::siege::act(world_data,store,state,idx,epoch_now,outbound))
        || support::tick(world_data,store,state,idx,epoch_now,wall_now,outbound) {
        return;
    }

    // A move order never cancels an already paid cast. Suppress pursuit
    // after release and keep support available while regrouping or on hold.
    if is_companion && matches!(state.sim.living.bot_visibility.orders.motion(bot_id, epoch_now as i64),
        super::companions::orders::Motion::Regroup{..}) {
        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
            pve.clear_target();
        }
        return;
    }

    if state.sim.living.bot_visibility.pve.get(&bot_id).is_some_and(|p|p.dispute.is_some())
        && competition::tick(state,bot_id,epoch_now,outbound) {return;}

    // 2. Rest / recovery check using `l2-bot-ai-core::combat_policy`.
    let is_mage = bot_is_mage_like(&cached);
    // Hot snapshots round both ways to f32. Regenerate against the exact
    // persistent caps so a full bar cannot exceed its limit on handoff.
    let max_hp = state.sim.living.bots[idx].max_hp;
    let max_mp = state.sim.living.bots[idx].max_mp;
    let hp_now = f64::from(bot_snap.hp).min(max_hp);
    let mp_now = f64::from(bot_snap.mp).min(max_mp);
    let order = state.sim.living.bot_visibility.field_orders.get(&bot_id).copied();
    let rest_mana = if order.is_some() {
        field::mana(&state.sim.living.bots[idx])
    } else {
        state.sim.living.bots[idx].profile.as_ref().map_or(is_mage, |p| {
            if is_companion || in_siege || raid.is_some() {
                p.tactics.rest_mana
            } else {
                p.tactics.sits_for_mana(false)
            }
        })
    };
    let field_order = order.or_else(|| field::solo(world_data, state, idx, support::point(&bot_snap), epoch_now));
    let actor = &state.sim.living.bots[idx];
    let quest_rest = raid
        .map(|order| order.recovering())
        .or_else(|| actor.ambition_recovery())
        .or_else(|| actor.courier_recovery())
        .or_else(|| in_siege.then_some(false));
    let attacked_now = field_order.is_some_and(|o| o.incoming.is_some())
        || pve_target_npc_id.is_some_and(|tid| {
            state
                .npc_world
                .npcs
                .get(&tid)
                .is_some_and(|n| !n.dead && n.combat.is_some_and(|c| c.target_id == entity))
        });
    if has_chat {
        if arrival::tick(state,bot_id,&cached,epoch_now,attacked_now,budget,outbound) { return; }
        pve_resting = state.sim.living.bot_visibility.pve.get(&bot_id).is_some_and(|p| p.resting);
    }
    let mobile = state.sim.living.bots[idx].buffs.can_move(epoch_now);
    if !attacked_now
        && mobile
        && is_companion
        && raid.is_none()
        && companion_loot::tick(
            world_data, store, state, bot_id, &cached, epoch_now, budget, outbound,
        )
    {
        return;
    }
    if !attacked_now
        && mobile
        && !is_companion
        && quest_rest.is_none()
        && state.sim.living.bots[idx].observing_raid.is_none()
        && pickup::tick(
            world_data, state, bot_id, &cached, epoch_now, budget, outbound,
        )
    {
        return;
    }
    let pet = visible_servitors::rest(world_data, state, idx, epoch_now);
    let (healable, pet_hp) = pet.map_or((false, 1.), |p| (p.healable, p.ratio));
    if !pve_resting
        && epoch_now >= pve_next_action_ms
        && raid.is_none_or(|r| r.target().is_some())
        && state.sim.living.bots[idx]
            .profile
            .as_ref()
            .is_some_and(|p| p.tactics.servitors.is_some())
        && visible_servitors::tend(world_data, store, state, idx, epoch_now, outbound)
    {
        return;
    }
    if pve_resting && !attacked_now {
        if pve_last_regen_ms > 0
            && epoch_now.saturating_sub(pve_last_regen_ms) < PVE_MOVE_STEP_INTERVAL_MS
        {
            return;
        }
        let dt_sec = if pve_last_regen_ms > 0 {
            ((epoch_now.saturating_sub(pve_last_regen_ms)) as f64 / 1_000.0).clamp(0.0, 1.0)
        } else {
            PVE_DEFAULT_STEP_DT_SEC
        };
        // Keep the same C4 rates on both sides of the visibility handoff.
        // natural_regen skips a bot while this rest clock owns its vitals.
        let (hp_gain, mp_gain) = super::recovery::seated_gain(state, idx, dt_sec);
        let new_hp = (hp_now + hp_gain).min(max_hp);
        let new_mp = (mp_now + mp_gain).min(max_mp);
        if let Some(bot) = state.sim.living.bots.get_mut(idx) {
            bot.hp = new_hp;
            bot.mp = new_mp;
        }
        // Returns false only if entity despawned concurrently; bot state remains authoritative.
        let _ = state.hot_world.set_vitals(
            entity,
            new_hp as f32,
            bot_snap.max_hp,
            new_mp as f32,
            bot_snap.max_mp,
            bot_snap.cp,
            bot_snap.max_cp,
        );
        let done = quest_rest.map_or_else(|| rest_over(
            new_hp, new_mp, max_hp, max_mp, rest_mana, pet.is_some(), healable, pet_hp, is_companion || order.is_some(), 0.5, false, false, 0.0,
            0.0,
        ), |recovering| !recovering);
        if !done && !is_companion && order.is_none() && quest_rest.is_none()
            && l2_bot_ai_core::combat_policy::rest_pet_rested(pet.is_some(),healable,pet_hp) {
            super::recovery::seated(state,idx,new_hp,new_mp,epoch_now,outbound);
        }
        // Small gains can cross an integer during the throttle window.
        // Compare to the last packet, not just the preceding simulation step.
        let status = (new_hp.round() as i32, new_mp.round() as i32);
        let vitals_changed = last_rest_status != Some(status);
        let should_broadcast = done
            || (epoch_now.saturating_sub(pve_last_regen_broadcast_ms) >= PVE_REST_BROADCAST_INTERVAL_MS
                && vitals_changed);
        if should_broadcast {
            let status_pkt = build_vitals_status_update(
                entity as i32,
                new_hp,
                max_hp,
                new_mp,
                max_mp,
                f64::from(bot_snap.cp),
                f64::from(bot_snap.max_cp),
            );
            broadcast_bot_packet_in_state(state, bot_id, &status_pkt, outbound);
        }
        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
            pve.last_regen_ms = epoch_now;
            if should_broadcast {
                pve.last_rest_status = Some(status);
                pve.last_regen_broadcast_ms = epoch_now;
            }
            if done {
                pve.resting = false;
                if pve.rest_leader.take().is_some() || arrival::finish_rest(pve) {
                    rest::posture(state,bot_id,false,outbound);
                }
                state.sim.living.chatter.local(bot_id,super::chatter::Event::Rested);
            }
        }
        return;
    }
    if !attacked_now && !interrupted && state.sim.living.bots[idx].observing_raid.is_none()
        && quest_rest.unwrap_or_else(|| order.map_or_else(|| rest_below_lines(
            hp_now / max_hp,
            mp_now / max_mp,
            false,
            false,
            rest_mana,
            pet.is_some(),
            healable,
            pet_hp,
        ),|o|o.recovering))
        && !support::healing::instead_of_rest(state, idx, epoch_now)
    {
        emit_stop_move_if_moving(
            state,
            bot_id,
            bot_loc.loc_x,
            bot_loc.loc_y,
            bot_loc.loc_z,
            0,
            epoch_now,
            outbound,
        );
        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
            pve.clear_target();
            pve.resting = true;
            pve.last_rest_status = Some((hp_now.round() as i32, mp_now.round() as i32));
            pve.last_regen_ms = epoch_now;
            pve.last_regen_broadcast_ms = epoch_now;
            state.sim.living.bots[idx].rest_event(&mut state.sim.living.trace,epoch_now as i64);
            state.sim.living.chatter.local(bot_id,super::chatter::Event::Rest);
        }
        return;
    }

    // Leave a forbidden field only at a pull boundary. A paid cast, a
    // supporter, an aggro response or an active fight always goes first.
    if !attacked_now && raid.is_none() && !is_companion && !in_siege
        && field_order.is_some() && order.is_none()
        && pve_target_npc_id.is_none_or(|id| state.npc_world.npcs.get(&id).is_none_or(|m|m.dead))
    {
        let b = &state.sim.living.bots[idx];
        if b.party_id.is_none() && !b.clan_duty() && b.must_leave_ground() && !b.waiting_for_hunt() {
            let l = &mut state.sim.living;
            if let Some(pve) = l.bot_visibility.pve.get_mut(&bot_id) {
                if pve.next_scan_ms > epoch_now {return}
                pve.clear_target();
                pve.next_scan_ms = epoch_now.saturating_add(5000);
            }
            l.leave_ground(world_data,idx,epoch_now as i64);
            return;
        }
    }

    // 3. Validate current target or acquire a real spawned monster nearby.
    let bx = f64::from(bot_snap.x);
    let by = f64::from(bot_snap.y);
    let bz = f64::from(bot_snap.z);
    let mut pivot_target: Option<u32> = None;
    if let Some(order) = raid {
        let Some(target) = order.target().filter(|&t| {
            is_huntable_mob(world_data, state, entity, t, epoch_now)
                && !state
                    .sim
                    .living
                    .bot_visibility
                    .pve
                    .get(&bot_id)
                    .is_some_and(|p| p.is_blacklisted(t, epoch_now))
                && state.hot_world.get_entity(t).is_some_and(|v| {
                    distance_2d(bx, by, v.x as f64, v.y as f64) <= PVE_MAX_TARGET_DIST
                })
        }) else {
            party_raid::guide(state, bot_id, &cached, order, epoch_now, budget, outbound);
            return;
        };
        pivot_target = Some(target);
    } else if let Some(b) = state.sim.living.bots.get(idx).filter(|b| {
        b.observing_raid.is_some() || matches!(b.activity.as_str(), "ambition" | "alliance" | "siege")
    }) {
        let next = match b.activity.as_str() {
            "siege" => state.sim.living.siege.target(b.id),
            "ambition" => super::living_world::ambition::objective(b),
            "alliance" => super::living_world::couriers::objective(state, b, epoch_now as i64),
            _ => super::living_world::raids::objective(state, b, epoch_now),
        };
        if next.is_none() || next.is_some_and(|id| !is_huntable_mob(world_data,state,entity,id, epoch_now)
            || state.sim.living.bot_visibility.pve.get(&bot_id).is_some_and(|p|p.is_blacklisted(id,epoch_now))) {
            if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) { pve.clear_target(); }
            return;
        }
        pivot_target = next;
    } else if mobile && let Some(order)=field_order {
        match field::guide(world_data,state,bot_id,&cached,order,epoch_now,budget,outbound) {
            field::Next::Pull => {}
            field::Next::Hold => return,
            field::Next::Assist(tid) => pivot_target=Some(tid),
        }
    }
    let reuse_engage_check = companion_anchor.is_none()
        && epoch_now < pve_next_action_ms
        && pve_last_engage_check_ms > 0
        && epoch_now.saturating_sub(pve_last_engage_check_ms) < PVE_ENGAGE_RECHECK_MS;
    let current_target_ok = pve_target_npc_id.filter(|&tid| {
        if pivot_target.is_some_and(|id|id!=tid) {return false;}
        if reuse_engage_check {
            return state
                .npc_world
                .npcs
                .get(&tid)
                .is_some_and(|n| !n.dead)
                && state
                    .hot_world
                    .get_entity(tid)
                    .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0 && s.hp > 0.0);
        }
        let ok = huntable(world_data, state, entity, tid, epoch_now, true)
            && state.hot_world.get_entity(tid).is_some_and(|s| {
                distance_2d(bx, by, f64::from(s.x), f64::from(s.y)) <= PVE_MAX_TARGET_DIST
            });
        if !ok {
            return false;
        }
        // Only pivot away from a valid current target when a human party member
        // actively engages another huntable, non-blacklisted, in-range mob.
        if raid.is_some() {
            return true;
        }
        if let Some((_, lx, ly, _, _)) = companion_anchor {
            let party_engaged = mob_engaged_by_party_human(state, tid, bot_id);
            if !companion_engages(state, bot_id, tid, party_engaged) {return false;}
            if !party_engaged {
                if let Some(better) = party_huntable_target(
                    world_data,
                    state,
                    bot_id,
                    entity,
                    bx,
                    by,
                    bz,
                    Some((lx, ly)),
                    Some(tid),
                    epoch_now,
                ) {
                    pivot_target = Some(better);
                    return false;
                }
            }
        }
        true
    });
    if current_target_ok.is_some() && !reuse_engage_check {
        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
            pve.last_engage_check_ms = epoch_now;
        }
    }
    let target_npc_id = match current_target_ok {
        Some(tid) => tid,
        None => {
            if state.sim.living.interest.finishing(idx) && pivot_target.is_none() {
                if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                    pve.clear_target();
                }
                return;
            }
            let picked = match pivot_target {
                Some(better) => Some(better),
                None => {
                    if epoch_now < pve_next_action_ms ||
                        state.sim.living.bot_visibility.pve.get(&bot_id).is_some_and(|p|p.next_scan_ms>epoch_now)
                    {
                        return;
                    }
                    if budget.scans_remaining == 0 {
                        budget.deferred = true;
                        return;
                    }
                    budget.scans_remaining -= 1;
                    // Use the same pull boundary as cold hunts. Existing combat,
                    // incoming aggression and ordered parties have precedence.
                    if !attacked_now && raid.is_none() && !is_companion && !in_siege
                        && field_order.is_some() && order.is_none()
                        && state.sim.living.bots[idx].waiting_for_hunt()
                        && !state.sim.living.bots[idx].clan_duty()
                        && state.sim.living.route_waiter(world_data, idx, epoch_now as i64)
                    {
                        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                            pve.clear_target();
                            pve.next_scan_ms = epoch_now.saturating_add(5000);
                        }
                        return;
                    }
                    select_mob_target(
                        world_data,
                        state,
                        bot_id,
                        entity,
                        bot_loc,
                        &cached,
                        epoch_now,
                        companion_anchor,
                        field_order,
                    )
                }
            };
            let Some(picked) = picked else {
                state.sim.living.work.empty_scans += 1;
                if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                    pve.clear_target();
                    pve.defer_scan(bot_id, epoch_now, is_companion);
                }
                if mobile && field_order.is_some_and(|o|o.leader==bot_id) {
                    field::explore(state,bot_id,&cached,epoch_now,budget,outbound);
                }
                return;
            };
            // Preserve route, last_move_target, and stall timers when re-picking
            // the same mob; refresh local snapshots atomically on a real switch.
            if pve_target_npc_id != Some(picked) {
                if is_companion
                    && let Some(victim)=state.npc_world.npcs.get(&picked).and_then(|n|n.combat).map(|c|i64::from(c.target_id))
                {
                    use super::companions::dialogue::{Notice,announce};
                    announce(state,bot_id,victim,Notice::Add(picked),outbound);
                }
                state.sim.living.bot_visibility.npc_claims.entry(picked).or_insert(bot_id);
                if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                    pve.clear_target();
                    pve.wake_for_defence();
                    if let Some(route) = &mut pve.journey { route.stop(); }
                    pve.target_npc_id = Some(picked);
                    if let Some(team) = order.filter(|o| o.slot != 0 && raid.is_none()) {
                        pve.opening = Some(formation::Opening::new(team, bot_id, picked, epoch_now));
                    }
                    pve.next_path_ms = 0;
                    pve.stall_anchor_ms = epoch_now;
                    pve.stall_elapsed_ms = 0;
                    pve.stall_anchor_xy = (bot_loc.loc_x, bot_loc.loc_y);
                    pve.last_move_step_ms = epoch_now;
                }
                pve_route_empty = true;
                pve_next_path_ms = 0;
                pve_stall_anchor_ms = epoch_now;
                pve_stall_elapsed_ms = 0;
                pve_stall_anchor_xy = (bot_loc.loc_x, bot_loc.loc_y);
            }
            picked
        }
    };

    if order.is_some() && let Some(p) = state.sim.living.bot_visibility.pve.get_mut(&bot_id)
        && let Some(opening) = &mut p.opening
    {
        if attacked_now {
            opening.ready = epoch_now;
        } else if epoch_now < opening.ready {
            // Waiting to react is not time spent running towards the mob.
            p.last_move_step_ms = epoch_now;
            if pve_target_npc_id != Some(target_npc_id) {
                emit_stop_move_if_moving(state, bot_id, bot_loc.loc_x, bot_loc.loc_y,
                    bot_loc.loc_z, 0, epoch_now, outbound);
            }
            return;
        }
    }
    if competition::before_attack(world_data, state, bot_id, target_npc_id, epoch_now, budget, outbound) {return;}
    let Some(mob_snap) = state.hot_world.get_entity(target_npc_id) else {
        return;
    };
    let Some(npc) = state.npc_world.npcs.get(&target_npc_id) else {
        return;
    };
    let mob_head = npc.head;
    let mob_radius = npc.template.radius;
    let undead = npc.template.undead;
    let boss = npc.template.raid_boss;
    let defense = damage_modifiers::npc_defense(
        world_data, state, target_npc_id, &npc.template, mob_snap.max_hp.into(), wall_now,
    );
    let tx = f64::from(mob_snap.x);
    let ty = f64::from(mob_snap.y);
    let tz = f64::from(mob_snap.z);
    let dist = distance_2d(bx, by, tx, ty);

    if epoch_now >= pve_next_action_ms && !in_siege
        && support::stances::pve(world_data,store,state,idx,&bot_snap,&mob_snap,
            boss && (raid.is_some() || state.sim.living.bots[idx].observing_raid.is_some()),
            is_within_range(bx,by,cached.radius,tx,ty,mob_radius,cached.attack_range.max(40.0)),
            epoch_now,outbound)
    {
        return;
    }

    // A self-centred hate pulse can protect the party while its current
    // focus is out of melee range. Do not approach the pulse's old target.
    if epoch_now >= pve_next_action_ms
        && let Some(aura) = offense::hate_aura(world_data, state, idx, &bot_snap, epoch_now)
    {
        offense::begin(world_data, store, state, idx, target_npc_id, aura,
            &bot_snap, epoch_now, outbound);
        return;
    }

    // Determine effective engage range (magic / bow / melee).
    let actor = &state.sim.living.bots[idx];
    // One-HP quest chests are opened with an ordinary weapon hit.
    let chest =
        actor.courier.is_some() && state.npc_world.quest_spawns.contains_key(&target_npc_id);
    let offense = actor
        .profile
        .as_ref()
        .filter(|_| !chest)
        .and_then(|profile| {
            profile
                .tactics
                .aggression
                .as_deref()
                .filter(|a| {
                    raid.map_or(actor.role == "tank", |o| o.taunt)
                        && a.hp < hp_now
                        && a.skill.mp_cost + actor.max_mp * 0.08 <= mp_now
                        && actor.buffs.can_cast(epoch_now, a.skill.magic)
                        && actor.buffs.available(a.skill.skill_id, epoch_now)
                        && offense::protect_party(state, actor, target_npc_id)
                })
                .or_else(|| {
                    if profile.tactics.attacks.is_empty() { return None; }
                    let terms = damage_modifiers::target_hit_terms(state, target_npc_id, wall_now);
                    profile
                        .tactics
                        .choose_attack(
                            actor, hp_now, mp_now, cached.p_atk, false,
                            |id| actor.buffs.available(id, epoch_now),
                            super::tactics::Aim {
                                party_attack_seed: order.filter(|_| !boss && raid.is_none())
                                    .map(|_| (bot_id as u64).rotate_left(32) ^ u64::from(target_npc_id)),
                                distance: dist,
                                behind: cached.weapon_kind == l2_hot_combat_core::WeaponKind::Knife
                                    && position_context(bx, by, tx, ty, mob_head, false).behind,
                                charges: actor.buffs.charges.current(epoch_now),
                                control: actor.buffs.control(epoch_now),
                                undead,
                                opponent: Some((mob_snap.hp.into(), defense.melee.p_def, defense.m_def)),
                                terms: terms.as_ref(),
                                raid: boss || raid.is_some() || actor.observing_raid.is_some(),
                                avoid_area: (boss || raid.is_some() || actor.observing_raid.is_some())
                                    && offense::controlled_guard(state, target_npc_id),
                                policy: if actor.activity == "party_companion" {
                                    state.sim.living.bot_visibility.orders.overlay(actor.id)
                                } else { None },
                                ..Default::default()
                            },
                        )
                })
        })
        .copied();
    if !chest
        && actor
            .profile
            .as_ref()
            .is_some_and(|p| p.tactics.servitors.is_some())
        && visible_servitors::engage(
            state,
            idx,
            target_npc_id,
            offense.as_ref(),
            epoch_now,
            wall_now,
            dist,
        )
    {
        emit_stop_move_if_moving(
            state,
            bot_id,
            bot_loc.loc_x,
            bot_loc.loc_y,
            bot_loc.loc_z,
            0,
            epoch_now,
            outbound,
        );
        return;
    }
    let is_bow = cached.weapon_kind.is_bow();
    let drain = if chest || in_siege { None } else {
        soul::select(world_data, state, idx, target_npc_id, &mob_snap, mp_now, epoch_now)
    };
    let engage_range = if let Some(cast) = drain {
        cast.range
    } else if let Some(a) = offense {
        a.skill.range
    } else if is_bow {
        if in_siege { cached.attack_range } else { cached.attack_range.clamp(350.0, 500.0) }
    } else {
        cached.radius + mob_radius + cached.attack_range.max(40.0)
    };
    let in_range = if drain.is_some() || offense.is_some() || is_bow {
        dist <= engage_range + 1.0
    } else {
        is_within_range(
            bx,
            by,
            cached.radius,
            tx,
            ty,
            mob_radius,
            cached.attack_range.max(40.0),
        )
    };

    // 4. Approach mob along wall-safe geodata path when out of engage range.
    // A blocked ranged attack must approach the actual target. Stopping
    // at the usual ranged gap would send us back to the same wall.
    let blocked = in_range && epoch_now >= pve_next_action_ms
        && !state.geodata.has_line_of_sight(support::point(&bot_snap), support::point(&mob_snap));
    // A post on the rampart is a counterfire target, never a walkable
    // approach. Re-evaluate next second if the shot became unavailable.
    if in_siege && (tz - bz).abs() > 140.
        && state.npc_world.siege_runtime.guard_by_object_id.contains_key(&target_npc_id)
        && (blocked || (!is_bow && offense.is_none()) || dist.hypot(tz - bz) > engage_range + 1.)
    {
        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
            pve.clear_target();
        }
        return;
    }
    let flank = if mobile && order.is_some() && !blocked && raid.is_none() && !boss {
        formation::approach(state, bot_id, support::point(&bot_snap), support::point(&mob_snap),
            engage_range, in_range, epoch_now)
    } else { None };
    if !in_range || blocked || flank.is_some() {
        if !mobile { return; }
        // Throttle approach updates to 10 Hz; client smoothly interpolates MoveToLocation legs.
        if pve_last_move_step_ms > 0
            && epoch_now.saturating_sub(pve_last_move_step_ms) < PVE_MOVE_STEP_INTERVAL_MS
        {
            return;
        }
        // Stall check: accumulate capped step elapsed time so high worldTimeScale
        // never falsely blacklists reachable mobs after a single waypoint pop.
        let stall_dt_ms = if pve_last_move_step_ms > 0 {
            epoch_now
                .saturating_sub(pve_last_move_step_ms)
                .min((PVE_MAX_STEP_DT_SEC * 1_000.0) as u64)
        } else {
            (PVE_DEFAULT_STEP_DT_SEC * 1_000.0) as u64
        };
        let next_stall_elapsed = pve_stall_elapsed_ms.saturating_add(stall_dt_ms);
        if pve_stall_anchor_ms > 0 && next_stall_elapsed >= PVE_STALL_WINDOW_MS {
            let moved = distance_2d(
                f64::from(pve_stall_anchor_xy.0),
                f64::from(pve_stall_anchor_xy.1),
                bx,
                by,
            );
            if moved < PVE_STALL_MIN_DIST {
                emit_stop_move_if_moving(
                    state,
                    bot_id,
                    bot_loc.loc_x,
                    bot_loc.loc_y,
                    bot_loc.loc_z,
                    0,
                    epoch_now,
                    outbound,
                );
                if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                    pve.blacklist_npc(target_npc_id, epoch_now);
                    pve.clear_target();
                    pve.next_action_ms = epoch_now.saturating_add(PVE_RECHECK_MS);
                }
                return;
            }
            if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                pve.stall_anchor_ms = epoch_now;
                pve.stall_elapsed_ms = 0;
                pve.stall_anchor_xy = (bot_loc.loc_x, bot_loc.loc_y);
            }
        } else if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
            pve.stall_elapsed_ms = next_stall_elapsed;
        }

        if let Some(waypoint) = flank {
            motion::stride(state, bot_id, waypoint, cached.run_speed, epoch_now, outbound);
            return;
        }
        let stop_gap = if blocked { 0. } else { (engage_range * 0.75).max(16.) };
        let dir_len = dist.max(1.0);
        let dest_x = (tx - (tx - bx) / dir_len * stop_gap).round() as i32;
        let dest_y = (ty - (ty - by) / dir_len * stop_gap).round() as i32;
        // The actor walks on terrain, even if the NPC's spawn Z is approximate.
        let npc_z = tz.round() as i32;
        let dest_z = state.geodata.floor_z(dest_x, dest_y, npc_z).unwrap_or(npc_z);

        let dest_moved_sq = {
            let ddx = f64::from(dest_x - pve_last_straight_dest.0);
            let ddy = f64::from(dest_y - pve_last_straight_dest.1);
            ddx * ddx + ddy * ddy
        };
        let reuse_straight = pve_last_straight_check_ms > 0
            && epoch_now.saturating_sub(pve_last_straight_check_ms) < PVE_STRAIGHT_RECHECK_MS
            && dest_moved_sq <= (64.0 * 64.0);
        let straight_clear = if reuse_straight {
            pve_last_straight_clear
        } else {
            let clear = state.geodata.can_walk_straight(
                (f64_to_i32(bx), f64_to_i32(by), f64_to_i32(bz)),
                (dest_x, dest_y, dest_z),
            );
            if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                pve.last_straight_check_ms = epoch_now;
                pve.last_straight_dest = (dest_x, dest_y, dest_z);
                pve.last_straight_clear = clear;
            }
            clear
        };
        let waypoint = if straight_clear {
            if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                pve.route.clear();
                pve.route_cursor = 0;
            }
            (dest_x, dest_y, dest_z)
        } else {
            let need_repath = pve_route_empty && epoch_now >= pve_next_path_ms;
            if need_repath {
                if budget.paths_remaining == 0 {
                    budget.deferred = true;
                    return;
                }
                budget.paths_remaining -= 1;
                let path = state.geodata.find_path_with_options(
                    (bot_loc.loc_x, bot_loc.loc_y, bot_loc.loc_z),
                    (dest_x, dest_y, dest_z),
                    PVE_FIND_PATH_MAX_NODES,
                    48.0,
                    128.0,
                );
                match path {
                    Some(pts) if !pts.is_empty() => {
                        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                            pve.route = pts;
                            pve.route_cursor = 0;
                            pve.next_path_ms = epoch_now.saturating_add(PVE_PATH_THROTTLE_MS);
                        }
                    }
                    _ => {
                        emit_stop_move_if_moving(
                            state,
                            bot_id,
                            bot_loc.loc_x,
                            bot_loc.loc_y,
                            bot_loc.loc_z,
                            0,
                            epoch_now,
                            outbound,
                        );
                        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                            pve.blacklist_npc(target_npc_id, epoch_now);
                            pve.clear_target();
                            pve.next_path_ms =
                                epoch_now.saturating_add(PVE_PATH_FAILURE_BACKOFF_MS);
                            pve.next_action_ms = epoch_now.saturating_add(PVE_RECHECK_MS);
                        }
                        return;
                    }
                }
            }
            let next_wp = state
                .sim
                .living
                .bot_visibility
                .pve
                .get(&bot_id)
                .and_then(|p| p.route.get(p.route_cursor).copied());
            match next_wp {
                Some(wp) => wp,
                None => return,
            }
        };

        let wp_dist = distance_2d(bx, by, f64::from(waypoint.0), f64::from(waypoint.1));
        if wp_dist <= 24.0 && !straight_clear {
            if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                if pve.route_cursor < pve.route.len() {
                    pve.route_cursor += 1;
                    if pve.route_cursor >= pve.route.len() {
                        pve.route.clear();
                        pve.route_cursor = 0;
                    }
                }
            }
            return;
        }
        motion::stride(state,bot_id,waypoint,cached.run_speed,epoch_now,outbound);
        return;
    }

    // 5. In engage range: stop moving and execute real combat swing or cast.
    let head = compute_l2_heading(tx - bx, ty - by, 0);
    emit_stop_move_if_moving(
        state,
        bot_id,
        bot_loc.loc_x,
        bot_loc.loc_y,
        bot_loc.loc_z,
        head,
        epoch_now,
        outbound,
    );
    state
        .sim
        .living
        .bot_visibility
        .set_tracked_head(bot_id, head);

    if epoch_now < pve_next_action_ms {
        return;
    }

    // Re-check human engagement right before initiating an attack or cast.
    if !in_siege && mob_has_human_player_engagement(state, target_npc_id, entity) {
        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
            pve.clear_target();
            pve.next_action_ms = epoch_now.saturating_add(PVE_RECHECK_MS);
        }
        return;
    }

    if let Some(cast) = drain {
        soul::begin(world_data, store, state, idx, target_npc_id, cast, &bot_snap, epoch_now, outbound);
        return;
    }
    if let Some(attack) = offense {
        offense::begin(world_data, store, state, idx, target_npc_id, attack,
            &bot_snap, epoch_now, outbound);
        return;
    }

    // Arrows and MP are due even on a miss. Do not consume a shot when
    // the bow cannot fire or keep an unfireable target reserved.
    if is_bow {
        if !state.sim.living.bots[idx].draw_arrow() {
            if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                pve.clear_target();
                pve.next_action_ms = epoch_now.saturating_add(PVE_RECHECK_MS);
            }
            return;
        }
        state.sim.living.work.arrows_used += 1;
        state.sim.living.work.supplies_used += 1;
    }
    // Melee / Bow swing path.
    let timing = attack_times(
        f64::from(cached.atk_spd.max(150)),
        is_bow,
        cached.reuse_delay,
        1.0,
    );
    let pos_ctx = position_context(
        bx,
        by,
        tx,
        ty,
        mob_head,
        crate::game_server::stat_sources::is_game_night_now(),
    );
    let modifier = if let (Some(mods), Some(target_terms)) = (
        state.sim.living.bot_visibility.view_damage_modifiers(bot_id),
        crate::game_server::damage_modifiers::target_hit_terms(state, target_npc_id, wall_now),
    ) {
        crate::game_server::damage_modifiers::combined_damage_modifier(
            false,
            false,
            DamageTrait::None,
            cached.weapon_kind,
            false,
            PvpDamageKind::Melee,
            mods,
            &target_terms,
        )
    } else {
        1.0
    };
    let loaded = state.sim.living.bots[idx].charge_visible_hunt(false);
    emit_bot_shot_charge(state, idx, loaded, outbound);
    let use_soulshot = loaded.soulshot;
    let attacker = MeleeAttacker {
        p_atk: cached.p_atk.max(1.0),
        p_atk_rnd: cached.p_atk_rnd,
        accur: cached.accur,
        crit_rate: cached.crit_rate,
        crit_damage_mul: cached.crit_damage_mul,
        crit_damage_add: cached.crit_damage_add,
        critical_anger: 0.0,
        bow: is_bow,
        soulshot: use_soulshot,
        soulshot_grade_flag: if use_soulshot { cached.weapon_grade_flag } else { 0 },
    };
    let facing = l2_hot_combat_core::is_facing(
        tx, ty, mob_head, bx, by, l2_hot_combat_core::DEFAULT_SHIELD_DEFENCE_ANGLE,
    );
    let outcome = resolve_melee_hit(
        &attacker,
        &defense.melee,
        pos_ctx,
        bz - tz,
        facing,
        modifier,
        &mut state.npc_world.rng,
    );
    let atk_pkt = encode_attack(
        bot_id as i32,
        target_npc_id as i32,
        outcome.damage,
        outcome.flags,
        f64_to_i32(bx),
        f64_to_i32(by),
        f64_to_i32(bz),
        &[],
    );
    competition::accepted(Some(world_data),state,entity,target_npc_id);
    state.sim.living.work.hot_swings += 1;
    broadcast_bot_packet_in_state(state, bot_id, &atk_pkt, outbound);

    let absorb = state.sim.living.bots[idx].profile.as_ref()
        .filter(|_| !is_bow).map_or(0., |p| p.absorb);
    let (dealt, mob_died) = if outcome.landed && outcome.damage > 0 {
        rewards::apply_source(
            world_data, store, state, bot_id, bot_id as u32, target_npc_id, outcome.damage,
            false, epoch_now, wall_now, None, outbound,
        )
    } else {
        (0, false)
    };
    // Reflection may kill the attacker. Never let absorption resurrect
    // it, and never use the overkill portion of the hit to fund healing.
    if dealt > 0 && outcome.reflected > 0 {
        combat::apply_damage_with_stats(
            world_data, store, state, target_npc_id, bot_id as u32,
            outcome.reflected, wall_now, outbound,
        );
    }
    if dealt > 0 && absorb > 0.
        && let Some(after) = state.hot_world.get_entity(bot_id as u32)
        && after.hp > 0. && after.flags & FLAG_ALIVE != 0
    {
        let gain = l2_cold_world_core::hit_rules::absorbed_hp(
            absorb, f64::from(dealt), after.hp.into(), after.max_hp.into(),
        );
        if gain > 0. {
            support::set_vitals(
                world_data, store, state, bot_id, f64::from(after.hp) + gain, after.mp.into(), outbound,
            );
        }
    }
    let cycle_ms = timing.cycle_ms.round().max(300.0) as u64;
    if mob_died {
        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
            pve.clear_target();
            pve.next_action_ms = epoch_now.saturating_add(PVE_POST_KILL_DELAY_MS);
        }
    } else if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
        pve.next_action_ms = epoch_now.saturating_add(cycle_ms);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracked_bot_ids_are_sorted_deterministically() {
        let mut vis = super::super::bot_visibility::BotVisibility::default();
        for id in [300i64, 100, 200, 50, 250] {
            vis.insert_test_tracked(id);
        }
        assert_eq!(vis.tracked_bot_ids(), vec![50, 100, 200, 250, 300]);
        let buf = vis.take_sorted_tracked_ids_buf();
        assert_eq!(buf, vec![50, 100, 200, 250, 300]);
        vis.restore_sorted_tracked_ids_buf(buf);
        let buf2 = vis.take_sorted_tracked_ids_buf();
        assert_eq!(buf2, vec![50, 100, 200, 250, 300]);
    }

    #[test]
    fn clear_target_resets_path_and_cache_cursors() {
        let mut pve = BotPveState {
            target_npc_id: Some(123),
            route: vec![(1, 2, 3), (4, 5, 6)],
            route_cursor: 1,
            last_straight_check_ms: 5_000,
            last_straight_dest: (10, 20, 30),
            last_straight_clear: true,
            last_engage_check_ms: 4_000,
            stall_anchor_ms: 3_000,
            ..BotPveState::default()
        };
        pve.clear_target();
        assert_eq!(pve.target_npc_id, None);
        assert!(pve.route.is_empty());
        assert_eq!(pve.route_cursor, 0);
        assert_eq!(pve.last_straight_check_ms, 0);
        assert_eq!(pve.last_straight_dest, (0, 0, 0));
        assert!(!pve.last_straight_clear);
        assert_eq!(pve.last_engage_check_ms, 0);
        assert_eq!(pve.stall_anchor_ms, 0);
    }

    #[test]
    fn pve_budget_defers_target_scan_without_blacklisting() {
        let (_temp, runtime) = super::super::super::teleport::tests::setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let bot = super::super::living_world::make_bot(
            &runtime.world_data,
            &[],
            &runtime.store,
            88,
            "Giran",
            0,
            Some(20),
            10_000,
            78,
        )
        .expect("make_bot");
        let bot_id = bot.id;
        let entity = bot_id as u32;
        let view = super::super::bot_visibility::build_bot_view_no_store(&bot, &runtime.world_data);
        let idx = state.sim.living.bots.len();
        state.sim.living.by_id.insert(bot_id, idx);
        state.sim.living.bots.push(bot);
        let _ = state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: entity,
            flags: FLAG_ALIVE,
            hp: 500.0,
            max_hp: 500.0,
            mp: 200.0,
            max_mp: 200.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: 120_000.0,
            y: 120_000.0,
            z: -3_000.0,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.sim.living.bot_visibility.insert_test_tracked(bot_id);
        state.sim.living.bot_visibility.insert_test_view(bot_id, view);

        // This scenario starts after opening support, with no pending cast.
        // Otherwise a learned self buff legitimately runs before any scan.
        state.sim.living.bots[idx].buffs.review = 21_000;
        // Negative control: exhausted scan budget marks deferred without setting recheck backoff.
        let mut out = Vec::new();
        let mut exhausted = BotPveBudget {
            paths_remaining: 0,
            scans_remaining: 0,
            deferred: false,
        };
        tick_single_bot_pve(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            bot_id,
            20_000,
            20_000,
            &mut out,
            &mut exhausted,
        );
        assert!(exhausted.deferred, "exhausted budget must defer scan");
        assert_eq!(
            state.sim.living.bot_visibility.pve[&bot_id].next_action_ms, 0,
            "deferred scan must not push recheck backoff"
        );

        // Positive control: available scan budget consumes 1 scan and is not deferred.
        let mut available = BotPveBudget {
            paths_remaining: 0,
            scans_remaining: 1,
            deferred: false,
        };
        tick_single_bot_pve(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            bot_id,
            20_000,
            20_000,
            &mut out,
            &mut available,
        );
        assert!(!available.deferred, "available budget must run scan immediately");
        assert_eq!(available.scans_remaining, 0, "scan budget must decrement by 1");
    }

    #[test]
    fn mob_has_human_player_engagement_detects_contrib_and_hate() {
        let (_temp, runtime) = super::super::super::teleport::tests::setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let human_id = 42u32;
        let bot_entity = 2_000_001u32;
        let npc_id = 1_000_100u32;
        state.char_to_conn.insert(i64::from(human_id), 1);

        assert!(!mob_has_human_player_engagement(&state, npc_id, bot_entity));

        state
            .npc_world
            .npc_damage_contrib
            .entry(npc_id)
            .or_default()
            .insert(human_id, (15.0, 100.0));
        assert!(mob_has_human_player_engagement(&state, npc_id, bot_entity));

        state.npc_world.npc_damage_contrib.remove(&npc_id);
        assert!(!mob_has_human_player_engagement(&state, npc_id, bot_entity));

        state
            .npc_world
            .npc_hate
            .entry(npc_id)
            .or_default()
            .push((human_id.to_string(), 100.0));
        assert!(mob_has_human_player_engagement(&state, npc_id, bot_entity));
    }

    #[test]
    fn resting_status_update_is_throttled_to_interval() {
        let (_temp, runtime) = super::super::super::teleport::tests::setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let mut bot = super::super::living_world::make_bot(
            &runtime.world_data,
            &[],
            &runtime.store,
            77,
            "Giran",
            0,
            Some(20),
            10_000,
            78,
        )
        .expect("make_bot");
        let bot_id = bot.id;
        let entity = bot_id as u32;
        bot.dead = false;
        bot.activity = "hunting".to_string();
        bot.loc_x = 120_000;
        bot.loc_y = 120_000;
        bot.loc_z = -3_000;
        bot.max_hp = 500.0;
        bot.hp = 100.0;
        bot.max_mp = 111.744;
        bot.mp = 111.7;
        let view = super::super::bot_visibility::build_bot_view_no_store(&bot, &runtime.world_data);
        let idx = state.sim.living.bots.len();
        state.sim.living.by_id.insert(bot_id, idx);
        state.sim.living.bots.push(bot);
        let _ = state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: entity,
            flags: FLAG_ALIVE,
            hp: 100.0,
            max_hp: 500.0,
            mp: 111.7,
            max_mp: 111.744,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: 120_000.0,
            y: 120_000.0,
            z: -3_000.0,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.sim.living.bot_visibility.insert_test_tracked(bot_id);
        state.sim.living.bot_visibility.insert_test_view(bot_id, view);
        let mut pve = BotPveState::default();
        pve.resting = true;
        pve.last_regen_ms = 10_000;
        pve.last_regen_broadcast_ms = 10_000;
        state.sim.living.bot_visibility.pve.insert(bot_id, pve);

        // Attach an in-world viewer session tracking this bot so broadcast_bot_packet actually delivers.
        let mut viewer = ConnSession::new([0u8; 8]);
        viewer.phase = ConnPhase::InWorld;
        viewer.known_bots.insert(bot_id);
        state.sessions.insert(1, viewer);

        // Negative control: 20Hz ticks inside the 1s window must not broadcast StatusUpdate (0x0e).
        let mut out = Vec::new();
        for t in [10_050u64, 10_100, 10_200, 10_500] {
            let mut budget = BotPveBudget::unlimited();
            tick_single_bot_pve(&runtime.world_data, &runtime.store, &mut state, bot_id, t, t, &mut out, &mut budget);
        }
        assert!(out.is_empty(), "resting bot must not broadcast StatusUpdate at 20Hz inside 1s window");
        assert_eq!(
            state.sim.living.bot_visibility.pve[&bot_id].last_regen_broadcast_ms,
            10_000,
            "resting bot must not advance broadcast timestamp inside 1s window"
        );
        assert!(state.sim.living.bot_visibility.pve[&bot_id].resting);

        // Positive control: once >= 1s has elapsed and vitals changed, StatusUpdate (0x0e) is emitted to the viewer.
        let mut budget = BotPveBudget::unlimited();
        tick_single_bot_pve(&runtime.world_data, &runtime.store, &mut state, bot_id, 11_100, 11_100, &mut out, &mut budget);
        let bot_hp_after = state.hot_world.get_entity(entity).unwrap().hp;
        assert_eq!(state.sim.living.bots[idx].mp, 111.744);
        assert!(bot_hp_after > 100.0, "resting bot should regenerate HP");
        assert_eq!(
            state.sim.living.bot_visibility.pve[&bot_id].last_regen_broadcast_ms,
            11_100,
            "resting bot should mark broadcast timestamp after 1s elapsed"
        );
        assert!(
            out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x0e)),
            "resting bot must emit StatusUpdate (0x0e) to subscribed viewer once 1s elapsed"
        );
    }

    #[test]
    fn award_bot_mob_kill_level_up_syncs_hot_world_vitals_immediately() {
        let (_temp, runtime) = super::super::super::teleport::tests::setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let mut bot = super::super::living_world::make_bot(
            &runtime.world_data,
            &[],
            &runtime.store,
            88,
            "Giran",
            0,
            Some(1),
            10_000,
            89,
        )
        .expect("make_bot");
        let bot_id = bot.id;
        let entity = bot_id as u32;
        let old_level = bot.level;
        bot.dead = false;
        bot.hp = 10.0;
        bot.mp = 5.0;
        let old_max_hp = bot.max_hp;
        let idx = state.sim.living.bots.len();
        state.sim.living.by_id.insert(bot_id, idx);
        state.sim.living.bots.push(bot);
        let _ = state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: entity,
            flags: FLAG_ALIVE,
            hp: 10.0,
            max_hp: old_max_hp as f32,
            mp: 5.0,
            max_mp: 50.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: 120_000.0,
            y: 120_000.0,
            z: -3_000.0,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.sim.living.bot_visibility.insert_test_tracked(bot_id);

        award_bot_mob_kill(&runtime.world_data, &mut state, bot_id, None, 0, 1_000_000.0, 100., 1, 10_000, &mut Vec::new());

        let bot_after = &state.sim.living.bots[idx];
        assert!(bot_after.level > old_level, "huge EXP kill must level up bot");
        let persisted = super::super::living_world::bot_life_row(bot_after, 10_000);
        let life: serde_json::Value = serde_json::from_str(&persisted.stats_json).unwrap();
        assert_eq!(life["lifelongKills"], 1);
        assert!(life["economyClock"].as_i64().is_some_and(|n| n > 0 && n <= state.epoch_now_ms()));
        let (exp_hp, exp_mp, exp_cp) =
            runtime.world_data.vitals_for(bot_after.class_id, bot_after.level as u32);
        let hw = state.hot_world.get_entity(entity).expect("hot_world entity");
        assert!((f64::from(hw.max_hp) - exp_hp).abs() < 0.5, "hot_world max_hp must sync on level-up");
        assert!((f64::from(hw.hp) - exp_hp).abs() < 0.5, "hot_world hp must refill on level-up");
        assert!((f64::from(hw.max_mp) - exp_mp).abs() < 0.5, "hot_world max_mp must sync on level-up");
        assert!((f64::from(hw.mp) - exp_mp).abs() < 0.5, "hot_world mp must refill on level-up");
        assert!((f64::from(hw.max_cp) - exp_cp).abs() < 0.5, "hot_world max_cp must sync on level-up");
        assert!((f64::from(hw.cp) - exp_cp).abs() < 0.5, "hot_world cp must refill on level-up");
        let (track_cp, track_max_cp) = state
            .sim
            .living
            .bot_visibility
            .tracked_cp(bot_id)
            .expect("tracked");
        assert!((track_max_cp - exp_cp).abs() < 0.5 && (track_cp - exp_cp).abs() < 0.5);
    }

    #[test]
    fn award_bot_mob_kill_lv19_to_20_auto_promotes_class_and_upgrades_skills() {
        let (_temp, runtime) = super::super::super::teleport::tests::setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let mut bot = super::super::living_world::make_bot(
            &runtime.world_data,
            &[],
            &runtime.store,
            191,
            "Talking Island",
            0,
            Some(10), // Human Mystic
            10_000,
            192,
        )
        .expect("make_bot");
        let bot_id = bot.id;
        let entity = bot_id as u32;
        let levels = &runtime.world_data.static_world.experience().levels;
        let lv19_threshold = levels[18];
        let lv20_threshold = levels[19];
        bot.class_id = 10;
        bot.level = 19;
        bot.exp = lv19_threshold as i64;
        bot.dead = false;
        let (hp19, mp19, cp19) = runtime.world_data.vitals_for(10, 19);
        bot.max_hp = hp19;
        bot.hp = hp19;
        bot.max_mp = mp19;
        bot.mp = mp19;
        let idx = state.sim.living.bots.len();
        state.sim.living.by_id.insert(bot_id, idx);
        state.sim.living.bots.push(bot);
        let _ = state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: entity,
            flags: FLAG_ALIVE,
            hp: hp19 as f32,
            max_hp: hp19 as f32,
            mp: mp19 as f32,
            max_mp: mp19 as f32,
            cp: cp19 as f32,
            max_cp: cp19 as f32,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: 120_000.0,
            y: 120_000.0,
            z: -3_000.0,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.sim.living.bot_visibility.insert_test_tracked(bot_id);
        let needed_exp = (lv20_threshold.saturating_sub(lv19_threshold) + 100) as f64;
        // Temporarily ensure x1 rate so bot lands cleanly at Lv 20.
        state.sim.config.general.progression_preset = "x1".to_string();
        state.sim.config.general.exp_rate = 1.0;

        award_bot_mob_kill(&runtime.world_data, &mut state, bot_id, None, 0, needed_exp, 500., 19, 10_000, &mut Vec::new());

        let bot_after = state.sim.living.bots[idx].clone();
        assert_eq!(bot_after.level, 20, "bot must level from 19 to 20");
        assert!(state.sim.living.pending_training.contains(&bot_id));
        assert!(
            matches!(bot_after.class_id, 11 | 15),
            "Human Mystic at Lv20 must auto-promote to Wizard (11) or Cleric (15), got {}",
            bot_after.class_id
        );
        let (exp_hp, exp_mp, exp_cp) = runtime.world_data.vitals_for(bot_after.class_id, 20);
        let hw = state.hot_world.get_entity(entity).expect("hot_world entity");
        assert!((f64::from(hw.max_hp) - exp_hp).abs() < 0.5);
        assert!((f64::from(hw.max_mp) - exp_mp).abs() < 0.5);
        assert!((f64::from(hw.max_cp) - exp_cp).abs() < 0.5);
        assert!(
            state.sim.living.bot_visibility.view_pve_snapshot(bot_id).is_none(),
            "cached BotActorView must be invalidated on level-up/class promotion"
        );
        let rebuilt = super::super::bot_visibility::build_bot_view_no_store(&bot_after, &runtime.world_data);
        let skill = rebuilt.skill.expect("promoted mystic must have offensive magic skill");
        assert!(skill.magic, "promoted mystic should cast magic");
        assert!(
            !(skill.skill_id == 1177 && skill.level == 1),
            "Lv20 promoted mystic must upgrade beyond Lv1 Wind Strike (got {}:{})",
            skill.skill_id,
            skill.level
        );
        // Verify passives from BOTH starter class 10 and promoted class up to Lv20 boosted M.Atk / P.Def vs base Lv1.
        let mut lv1_bot = bot_after;
        lv1_bot.class_id = 10;
        lv1_bot.level = 1;
        let lv1_view = super::super::bot_visibility::build_bot_view_no_store(&lv1_bot, &runtime.world_data);
        assert!(
            rebuilt.view.combat.m_atk > lv1_view.view.combat.m_atk,
            "Lv20 promoted mystic with class-lineage passives must have higher M.Atk ({} vs {})",
            rebuilt.view.combat.m_atk,
            lv1_view.view.combat.m_atk
        );
    }

    #[test]
    fn party_companion_assists_own_leader_but_respects_external_humans() {
        let (_temp, runtime) = super::super::super::teleport::tests::setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let leader_id = 501i64;
        let outsider_id = 502i64;
        let bot_id = 2_000_501i64;
        let bot_entity = bot_id as u32;
        let mob_leader = 1_000_510u32;
        let mob_outsider = 1_000_511u32;
        state.char_to_conn.insert(leader_id, 1);
        state.char_to_conn.insert(outsider_id, 2);

        state
            .sim
            .parties
            .insert_test_party(leader_id, 0, &[(leader_id, "Leader"), (bot_id, "Companion")]);

        state
            .npc_world
            .npc_damage_contrib
            .entry(mob_leader)
            .or_default()
            .insert(leader_id as u32, (20.0, 100.0));
        state
            .npc_world
            .npc_damage_contrib
            .entry(mob_outsider)
            .or_default()
            .insert(outsider_id as u32, (20.0, 100.0));

        // Positive control: companion may assist its own party leader's mob.
        assert!(!mob_has_human_player_engagement(&state, mob_leader, bot_entity));
        assert!(mob_engaged_by_party_human(&state, mob_leader, bot_id));

        // Negative control: companion must still NOT kill-steal an outsider human's mob.
        assert!(mob_has_human_player_engagement(&state, mob_outsider, bot_entity));
        assert!(!mob_engaged_by_party_human(&state, mob_outsider, bot_id));

        // Negative control: if an outsider ALSO hits the leader's mob, anti-kill-steal holds.
        state
            .npc_world
            .npc_damage_contrib
            .entry(mob_leader)
            .or_default()
            .insert(outsider_id as u32, (5.0, 100.0));
        assert!(mob_has_human_player_engagement(&state, mob_leader, bot_entity));

        // Negative control: solo bot yields immediately when a human has an active
        // target/swing even before any damage contribution lands.
        let mob_swing = 1_000_512u32;
        assert!(!mob_has_human_player_engagement(&state, mob_swing, bot_entity));
        let mut s = ConnSession::new([0u8; 8]);
        s.combat.auto_target_id = Some(mob_swing);
        state.sessions.insert(2, s);
        assert!(mob_has_human_player_engagement(&state, mob_swing, bot_entity));
        // Positive control: clearing the target releases the mob back to bots.
        state.sessions.get_mut(&2).unwrap().combat.auto_target_id = None;
        assert!(!mob_has_human_player_engagement(&state, mob_swing, bot_entity));
    }

    #[test]
    fn award_bot_mob_kill_applies_level_gap_and_updates_role() {
        let (_temp, runtime) = super::super::super::teleport::tests::setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let mut bot = super::super::living_world::make_bot(
            &runtime.world_data,
            &[],
            &runtime.store,
            291,
            "Talking Island",
            0,
            Some(10),
            10_000,
            292,
        )
        .expect("make_bot");
        let bot_id = bot.id;
        let levels = &runtime.world_data.static_world.experience().levels;
        bot.level = 19;
        bot.exp = levels[18] as i64;
        bot.role = "unknown".to_string();
        let idx = state.sim.living.bots.len();
        state.sim.living.by_id.insert(bot_id, idx);
        state.sim.living.bots.push(bot);
        state.sim.config.general.progression_preset = "x1".to_string();
        state.sim.config.general.exp_rate = 1.0;

        // Low-level mob (Lv 1 vs bot Lv 19) yields strictly less EXP than same-level mob.
        let exp_before_low = state.sim.living.bots[idx].exp;
        award_bot_mob_kill(&runtime.world_data, &mut state, bot_id, None, 0, 1000.0, 100., 1, 10_000, &mut Vec::new());
        let gain_low = state.sim.living.bots[idx].exp - exp_before_low;
        assert!(gain_low < 1000, "C4 level-gap penalty must reduce EXP from Lv1 mob vs Lv19 bot (got {gain_low})");

        // Promoting from Lv19 -> Lv20 updates bot.role to the inferred role for the new classId.
        let needed = (levels[19].saturating_sub(state.sim.living.bots[idx].exp as u64) + 500) as f64;
        award_bot_mob_kill(&runtime.world_data, &mut state, bot_id, None, 0, needed, 500., 19, 10_500, &mut Vec::new());
        let promoted = &state.sim.living.bots[idx];
        assert_eq!(promoted.level, 20);
        let expected_role = infer_role(&ActorRoleInput {
            class_id: Some(i64::from(promoted.class_id)),
            level: None,
            bot_character_id: Some(promoted.id),
        });
        assert_eq!(promoted.role, expected_role);
    }

    #[test]
    fn strong_type_npc_scales_hot_bot_rewards_and_max_hp() {
        let (_temp, runtime) = super::super::super::teleport::tests::setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let mut bot = super::super::living_world::make_bot(
            &runtime.world_data,
            &[],
            &runtime.store,
            293,
            "Talking Island",
            0,
            Some(40),
            10_000,
            294,
        )
        .expect("make_bot");
        let bot_id = bot.id;
        bot.level = 40;
        let idx = state.sim.living.bots.len();
        state.sim.living.by_id.insert(bot_id, idx);
        state.sim.living.bots.push(bot);
        state.sim.config.general.progression_preset = "x1".to_string();
        state.sim.config.general.exp_rate = 1.0;
        state.sim.config.general.sp_rate = 1.0;

        let base_tmpl = runtime
            .world_data
            .npc_templates
            .values()
            .find(|t| t.is_attackable() && t.strong_type_max_hp_mul == 1.0 && t.exp > 0.0 && t.sp > 0)
            .expect("1x monster template")
            .as_ref()
            .clone();
        let mut tmpl_1x = base_tmpl;
        tmpl_1x.level = 40;
        tmpl_1x.max_hp = 1000.0;
        tmpl_1x.exp = 1.5;
        tmpl_1x.sp = 100;
        tmpl_1x.strong_type_max_hp_mul = 1.0;

        let mut tmpl_6x = tmpl_1x.clone();
        tmpl_6x.strong_type_max_hp_mul = 6.0;

        let (exp_1x, sp_1x, hp_1x) = npc_strong_type_rewards_and_max_hp(&tmpl_1x);
        let (exp_6x, sp_6x, hp_6x) = npc_strong_type_rewards_and_max_hp(&tmpl_6x);

        assert_eq!(exp_1x, 40.0 * 40.0 * 1.5);
        assert_eq!(sp_1x, 100);
        assert_eq!(hp_1x, 1000.0);
        assert_eq!(exp_6x, exp_1x * 6.0);
        assert_eq!(sp_6x, sp_1x * 6);
        assert_eq!(hp_6x, tmpl_6x.effective_max_hp());
        assert_eq!(hp_6x, 6000.0);

        let exp_before_1x = state.sim.living.bots[idx].exp;
        let sp_before_1x = state.sim.living.bots[idx].sp;
        award_bot_mob_kill(&runtime.world_data, &mut state, bot_id, None, 0, exp_1x, sp_1x as f64, tmpl_1x.level, 10_000, &mut Vec::new());
        let gain_exp_1x = state.sim.living.bots[idx].exp - exp_before_1x;
        let gain_sp_1x = state.sim.living.bots[idx].sp - sp_before_1x;

        let exp_before_6x = state.sim.living.bots[idx].exp;
        let sp_before_6x = state.sim.living.bots[idx].sp;
        award_bot_mob_kill(&runtime.world_data, &mut state, bot_id, None, 0, exp_6x, sp_6x as f64, tmpl_6x.level, 10_500, &mut Vec::new());
        let gain_exp_6x = state.sim.living.bots[idx].exp - exp_before_6x;
        let gain_sp_6x = state.sim.living.bots[idx].sp - sp_before_6x;

        assert_eq!(gain_exp_6x, gain_exp_1x * 6, "6x Strong Type mob must award 6x EXP");
        assert_eq!(gain_sp_6x, gain_sp_1x * 6, "6x Strong Type mob must award 6x SP");
    }

    #[test]
    fn companion_multi_human_reward_owner_and_dead_leader_anchor() {
        let (_temp, runtime) = super::super::super::teleport::tests::setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let leader_id = 601i64;
        let member_b = 602i64;
        let bot_id = 2_000_601i64;
        let mob_id = 1_000_610u32;
        state.char_to_conn.insert(leader_id, 1);
        state.char_to_conn.insert(member_b, 2);
        state.sim.parties.insert_test_party(
            leader_id,
            0,
            &[(leader_id, "Leader"), (member_b, "MemberB"), (bot_id, "Companion")],
        );
        let spec = |id: u32, flags: u32, x: f32, y: f32, z: f32| l2_hot_world_core::EntitySpec {
            entity_id: id,
            flags,
            hp: if (flags & FLAG_ALIVE) != 0 { 100.0 } else { 0.0 },
            max_hp: 100.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x,
            y,
            z,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        };
        let _ = state.hot_world.upsert_entity(spec(mob_id, FLAG_ALIVE, 1000.0, 1000.0, 0.0));
        // Positive control: living leader in range owns reward.
        let _ = state.hot_world.upsert_entity(spec(leader_id as u32, FLAG_ALIVE, 1050.0, 1000.0, 0.0));
        let _ = state.hot_world.upsert_entity(spec(member_b as u32, FLAG_ALIVE, 1060.0, 1000.0, 0.0));
        assert_eq!(companion_reward_owner(&state, bot_id, mob_id), Some(leader_id as u32));
        assert_eq!(party_human_anchor_pos(&state, bot_id), Some((leader_id, 1050.0, 1000.0, 0.0, true)));

        // Dead leader: anchor stays active (alive=false) AND living member_b receives reward owner.
        let _ = state.hot_world.upsert_entity(spec(leader_id as u32, 0, 1050.0, 1000.0, 0.0));
        assert_eq!(party_human_anchor_pos(&state, bot_id), Some((leader_id, 1050.0, 1000.0, 0.0, false)));
        assert_eq!(companion_reward_owner(&state, bot_id, mob_id), Some(member_b as u32));

        // Leader alive but >= PARTY_REWARD_RADIUS away: living member_b in range owns reward.
        let _ = state.hot_world.upsert_entity(spec(leader_id as u32, FLAG_ALIVE, 5000.0, 5000.0, 0.0));
        assert_eq!(companion_reward_owner(&state, bot_id, mob_id), Some(member_b as u32));

        // Negative control: both leader and member_b out of range -> None.
        let _ = state.hot_world.upsert_entity(spec(member_b as u32, FLAG_ALIVE, 5000.0, 5000.0, 0.0));
        assert_eq!(companion_reward_owner(&state, bot_id, mob_id), None);
    }

    #[test]
    fn party_huntable_target_rejects_non_huntable_and_blacklisted_mobs() {
        let (_temp, runtime) = super::super::super::teleport::tests::setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let leader_id = 701i64;
        let bot_id = 2_000_701i64;
        let bot_entity = bot_id as u32;
        state.char_to_conn.insert(leader_id, 1);
        state
            .sim
            .parties
            .insert_test_party(leader_id, 0, &[(leader_id, "Leader"), (bot_id, "Companion")]);

        // A random Monster from the template map can also be a quest chest
        // or a castle prop. Always use the same ordinary field mob for claims.
        let monster_tmpl = std::sync::Arc::clone(&runtime.world_data.npc_templates[&1]); // Gremlin
        let guard_tmpl = runtime
            .world_data
            .npc_templates
            .values()
            .find(|t| t.kind == "Guard")
            .cloned()
            .expect("real Guard template in world_data");
        let mob_id = 1_000_710u32;
        let guard_id = 1_000_711u32;
        let (bx, by, bz) = (120_000.0_f64, 120_000.0_f64, -3_000.0_f64);
        assert!(
            !runtime.world_data.zones.is_in_peace_zone(bx, by, Some(bz as i32)),
            "fixture coordinates must be outside peace zone"
        );
        let mk_npc = |id: u32, template: std::sync::Arc<crate::data_loader::NpcTemplate>| {
            crate::game_server::npc_world::NpcInstance {
                id,
                template,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: bx as i32,
                home_y: by as i32,
                home_z: bz as i32,
            }
        };
        let mk_spec = |id: u32, x: f32, y: f32, z: f32| l2_hot_world_core::EntitySpec {
            entity_id: id,
            flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: 100.0,
            max_hp: 100.0,
            mp: 50.0,
            max_mp: 50.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x,
            y,
            z,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        };
        // The default Gremlin camp south of Orc Village overlaps a
        // protected area. The same actors cannot fight across its edge.
        {
            use crate::data_loader::SpawnPeriod;
            use crate::game_server::npc_world::SpawnBlueprint;
            let visitor = 2_000_704;
            let training = 1_000_713;
            let (x, y, z) = (-56238, -113606, -516);
            let template = std::sync::Arc::clone(&runtime.world_data.npc_templates[&5198]);
            let mut npc = mk_npc(training, Arc::clone(&template));
            let valid = |state: &WorldState| {
                is_huntable_mob(&runtime.world_data, state, visitor, training, 1000)
            };
            let spot = |id| mk_spec(id, x as f32, y as f32, z as f32);
            state.hot_world.upsert_entity(spot(visitor)).unwrap();
            state.hot_world.upsert_entity(spot(training)).unwrap();
            npc.home_x = x;
            npc.home_y = y;
            npc.home_z = z;
            state.npc_world.npcs.insert(training, npc);
            assert!(!valid(&state)); // no natural spawn
            state.npc_world.npcs.get_mut(&training).unwrap().blueprint = Some(Arc::new(SpawnBlueprint {
                template, fixed_coord: None, bounds: Arc::from([]),
                respawn_sec: 20, bias_sec: 0, period: SpawnPeriod::Always,
                aggro_radius: 0., clan_name: Arc::from(""), help_radius: 0., has_spoils: false,
            }));
            assert!(valid(&state));
            state.npc_world.npcs.get_mut(&training).unwrap().home_x = bx as i32;
            assert!(!valid(&state)); // monster lured in
            state.npc_world.npcs.get_mut(&training).unwrap().home_x = x;
            let outside = |id| mk_spec(id, bx as f32, by as f32, bz as f32);
            state.hot_world.upsert_entity(outside(visitor)).unwrap();
            assert!(!valid(&state));
            state.hot_world.upsert_entity(spot(visitor)).unwrap();
            state.hot_world.upsert_entity(outside(training)).unwrap();
            assert!(!valid(&state));
            state.hot_world.remove_entity(training);
            state.hot_world.remove_entity(visitor);
            state.npc_world.npcs.remove(&training);
        }
        let mut quest = (*monster_tmpl).clone();
        quest.title = "Quest Monster".into();
        state.npc_world.npcs.insert(mob_id, mk_npc(mob_id, Arc::new(quest)));
        assert!(!is_huntable_mob(&runtime.world_data, &state, bot_entity, mob_id, 1000));
        state.npc_world.npcs.insert(mob_id, mk_npc(mob_id, monster_tmpl));
        state.npc_world.npcs.insert(guard_id, mk_npc(guard_id, guard_tmpl));
        let _ = state.hot_world.upsert_entity(mk_spec(mob_id, bx as f32 + 120.0, by as f32, bz as f32));
        let _ = state.hot_world.upsert_entity(mk_spec(guard_id, bx as f32 + 100.0, by as f32, bz as f32));
        let leader_xy = Some((bx, by));

        // An independent pull is exclusive to one roster. No timers or lingering
        // reservations when the owner loses its target or leaves the AoI.
        let other = 2_000_702;
        let vis = &mut state.sim.living.bot_visibility;
        vis.pve.entry(other).or_default().target_npc_id = Some(mob_id);
        refresh_claims(vis, &[other]);
        assert!(!is_huntable_mob(&runtime.world_data, &state, bot_entity, mob_id, 1000));
        assert!(is_huntable_mob(&runtime.world_data, &state, other as u32, mob_id, 1000));
        refresh_claims(&mut state.sim.living.bot_visibility, &[]);
        assert!(is_huntable_mob(&runtime.world_data, &state, bot_entity, mob_id, 1000));
        refresh_claims(&mut state.sim.living.bot_visibility, &[other]);

        // Positive control: real huntable, non-blacklisted mob inside tether returns Some(mob_id).
        let mut s = ConnSession::new([0u8; 8]);
        s.combat.auto_target_id = Some(mob_id);
        state.sessions.insert(1, s);
        assert_eq!(
            party_huntable_target(&runtime.world_data, &state, bot_id, bot_entity, bx, by, bz, leader_xy, None, 1_000),
            Some(mob_id),
            "valid huntable leader target must be selected"
        );

        // Negative control: exclude_tid filters out the current mob.
        assert_eq!(
            party_huntable_target(&runtime.world_data, &state, bot_id, bot_entity, bx, by, bz, leader_xy, Some(mob_id), 1_000),
            None
        );

        // Negative control: blacklisted mob is rejected until blacklist expires.
        state
            .sim
            .living
            .bot_visibility
            .pve
            .entry(bot_id)
            .or_default()
            .blacklist_npc(mob_id, 1_000);
        assert_eq!(
            party_huntable_target(&runtime.world_data, &state, bot_id, bot_entity, bx, by, bz, leader_xy, None, 1_000),
            None,
            "blacklisted mob must be rejected"
        );
        // Positive recovery after blacklist expiry.
        let after_expiry = 1_000 + PVE_BLACKLIST_MS + 1;
        assert_eq!(
            party_huntable_target(
                &runtime.world_data,
                &state,
                bot_id,
                bot_entity,
                bx,
                by,
                bz,
                leader_xy,
                None,
                after_expiry,
            ),
            Some(mob_id)
        );

        let dummy_bot = BotPveLocSnap {
            loc_x: bx as i32,
            loc_y: by as i32,
            loc_z: bz as i32,
            level: 1,
            max_hp: 200.0,
        };
        let dummy_cached = BotPveActorSnap {
            level: 1,
            radius: 8.0,
            run_speed: 120,
            p_atk: 20.0,
            p_atk_rnd: 0.1,
            m_atk: 20.0,
            p_def: 20.0,
            atk_spd: 300,
            accur: 30.0,
            crit_rate: 40.0,
            crit_damage_mul: 2.0,
            crit_damage_add: 0.0,
            attack_range: 40.0,
            reuse_delay: 0.0,
            weapon_kind: l2_hot_combat_core::WeaponKind::Sword,
            weapon_grade_flag: 0,
            skill: None,
        };
        state
            .npc_world
            .npc_damage_contrib
            .entry(mob_id)
            .or_default()
            .insert(leader_id as u32, (20.0, 100.0));
        // Positive control: select_mob_target finds the party-engaged mob inside tether
        // (while skipping the nearby Guard NPC registered in npc_grid).
        assert_eq!(
            select_mob_target(
                &runtime.world_data,
                &mut state,
                bot_id,
                bot_entity,
                dummy_bot,
                &dummy_cached,
                after_expiry,
                Some((leader_id, bx, by, bz, true)),
                None,
            ),
            Some(mob_id),
            "select_mob_target must acquire a party-engaged mob inside COMPANION_TETHER_DIST"
        );

        // Negative control: party-engaged mob beyond COMPANION_TETHER_DIST from leader
        // is rejected by BOTH party_huntable_target and select_mob_target (no tether ping-pong),
        // even when still within PVE_SEARCH_RADIUS_FALLBACK of the bot.
        let far_x = (bx + COMPANION_TETHER_DIST + 120.0) as f32;
        let _ = state.hot_world.set_position(mob_id, far_x, by as f32, bz as f32);
        assert_eq!(
            party_huntable_target(&runtime.world_data, &state, bot_id, bot_entity, bx, by, bz, leader_xy, None, after_expiry),
            None,
            "mob beyond COMPANION_TETHER_DIST of leader must be rejected"
        );
        assert_eq!(
            select_mob_target(
                &runtime.world_data,
                &mut state,
                bot_id,
                bot_entity,
                dummy_bot,
                &dummy_cached,
                after_expiry,
                Some((leader_id, bx, by, bz, true)),
                None,
            ),
            None,
            "select_mob_target must not re-acquire a party-engaged mob beyond COMPANION_TETHER_DIST"
        );

        // Negative control: mob beyond PVE_SEARCH_RADIUS_FALLBACK of bot is rejected.
        let too_far_x = (bx + PVE_SEARCH_RADIUS_FALLBACK + 100.0) as f32;
        let _ = state.hot_world.set_position(mob_id, too_far_x, by as f32, bz as f32);
        assert_eq!(
            party_huntable_target(
                &runtime.world_data,
                &state,
                bot_id,
                bot_entity,
                bx,
                by,
                bz,
                Some((f64::from(too_far_x), by)),
                None,
                after_expiry,
            ),
            None
        );

        // Negative control: Guard NPC and nonexistent entity are rejected.
        state.sessions.get_mut(&1).unwrap().combat.auto_target_id = Some(guard_id);
        assert_eq!(
            party_huntable_target(&runtime.world_data, &state, bot_id, bot_entity, bx, by, bz, leader_xy, None, after_expiry),
            None
        );
        state.sessions.get_mut(&1).unwrap().combat.auto_target_id = Some(9_999_999);
        assert_eq!(
            party_huntable_target(&runtime.world_data, &state, bot_id, bot_entity, bx, by, bz, leader_xy, None, after_expiry),
            None
        );
    }

    #[test]
    fn bot_movement_pve_stride_survives_visibility_sync_until_actual_stop() {
        use super::super::bot_visibility::{
            queue_bot_arrival, sync_visible_bots, tests::{add_tracked_bot, empty_state, packets},
        };
        let (_temp, runtime) = super::super::super::teleport::tests::setup_runtime();
        let world = &runtime.world_data;
        let mut state = empty_state(world);
        let (x, y, z) = (-71318, 258271, -3104);
        add_tracked_bot(&mut state, world, x, y, z, None);
        let id = state.sim.living.bots[0].id;
        state.sim.living.bot_visibility.pve.entry(id).or_default().target_npc_id = Some(42);
        let target = (x + 500, y, z);
        let mut out = Vec::new();
        let movement = |out: &[OutboundCmd]| {
            packets(out).iter().map(|p| p[0]).filter(|op| matches!(op, 0x01 | 0x47)).collect::<Vec<_>>()
        };
        // The combat pass runs before the visibility pass in the same world tick.
        motion::stride(&mut state, id, target, 120, 1000, &mut out);
        sync_visible_bots(world, &runtime.store, &mut state, 1000, 3200.0, &mut out);
        assert_eq!(movement(&out), [0x01], "one move, no premature StopMove");

        out.clear();
        queue_bot_arrival(&mut state, 1, id, &mut out);
        assert_eq!(movement(&out), [0x01], "a new viewer sees the ongoing run");
        out.clear();
        motion::stride(&mut state, id, target, 120, 1100, &mut out);
        sync_visible_bots(world, &runtime.store, &mut state, 1100, 3200.0, &mut out);
        assert!(movement(&out).is_empty(), "no repeated move for the same waypoint");
        let here = state.hot_world.get_entity(id as u32).unwrap();
        emit_stop_move_if_moving(&mut state, id, here.x as i32, here.y as i32, here.z as i32, 0, 1200, &mut out);
        sync_visible_bots(world, &runtime.store, &mut state, 1200, 3200.0, &mut out);
        assert_eq!(movement(&out), [0x47], "stop once at the engagement point");

        out.clear();
        let above = (here.x as i32, here.y as i32, here.z as i32 + 325);
        for now in [2200, 3200, 4200] {
            motion::stride(&mut state, id, above, 120, now, &mut out);
            sync_visible_bots(world, &runtime.store, &mut state, now, 3200.0, &mut out);
        }
        assert!(movement(&out).is_empty(), "a stationary bot stays silent");
    }

    #[test]
    fn emit_stop_move_snaps_target_and_prevents_companion_oscillation() {
        let (_temp, runtime) = super::super::super::teleport::tests::setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let mut bot = super::super::living_world::make_bot(
            &runtime.world_data,
            &[],
            &runtime.store,
            391,
            "Giran",
            0,
            Some(0),
            10_000,
            392,
        )
        .expect("make_bot");
        let bot_id = bot.id;
        bot.activity = "party_companion".to_string();
        bot.phase = "hot".to_string();
        bot.loc_x = 1000;
        bot.loc_y = 1000;
        bot.loc_z = 0;
        bot.target_x = 1300;
        bot.target_y = 1000;
        bot.target_z = 0;
        bot.move_started_ms = 100;
        bot.move_ends_ms = 1000;
        let idx = state.sim.living.bots.len();
        state.sim.living.by_id.insert(bot_id, idx);
        state.sim.living.bots.push(bot);
        state.sim.living.bot_visibility.insert_test_tracked(bot_id);
        let mut out = Vec::new();
        emit_stop_move_if_moving(&mut state, bot_id, 1000, 1000, 0, 0, 500, &mut out);
        let after = &state.sim.living.bots[idx];
        assert_eq!((after.target_x, after.target_y, after.target_z), (1000, 1000, 0));
        assert_eq!(after.move_started_ms, 500);
        assert_eq!(after.move_ends_ms, 500);
    }

    #[test]
    fn companion_follow_stops_cleanly_at_radius_and_blocked_obstacle() {
        let (_temp, runtime) = super::super::super::teleport::tests::setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let mut bot = super::super::living_world::make_bot(
            &runtime.world_data,
            &[],
            &runtime.store,
            491,
            "Giran",
            0,
            Some(0),
            10_000,
            492,
        )
        .expect("make_bot");
        let bot_id = bot.id;
        bot.activity = "party_companion".to_string();
        bot.phase = "hot".to_string();
        bot.loc_x = 1000;
        bot.loc_y = 1000;
        bot.loc_z = 0;
        bot.target_x = 1150;
        bot.target_y = 1000;
        bot.target_z = 0;
        let idx = state.sim.living.bots.len();
        state.sim.living.by_id.insert(bot_id, idx);
        state.sim.living.bots.push(bot);

        // Positive control: within stop radius (150 <= 220) resets stale target to current loc.
        let ws: &mut WorldState = &mut state;
        let outcome = super::super::tick_party_companion_follow(
            &mut ws.sim.living,
            &mut ws.geodata,
            bot_id,
            2_000,
            100,
            1150.0,
            1000.0,
            0.0,
            20.0,
        )
        .expect("outcome");
        assert!(outcome.moved_to.is_none());
        let after = &state.sim.living.bots[idx];
        assert_eq!((after.target_x, after.target_y, after.target_z), (1000, 1000, 0));
        assert_eq!(after.move_started_ms, 2_000);
        assert_eq!(after.move_ends_ms, 2_000);

        // Negative control: blocked straight line against Talking Island obelisk virtual
        // obstacle never clips through and resets stale leader target to current position.
        // Always exercise a synthetic flat 17_25 region (geodata-free CI parity), and also
        // run against real 17_25.l2j when present on disk.
        let real_geo_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(std::path::Path::parent)
            .expect("repo root")
            .join("data")
            .join("Geodata");
        let mut geo_cases = vec![("synthetic", None)];
        if real_geo_dir.join("17_25.l2j").is_file() {
            geo_cases.push(("real-17_25", Some(real_geo_dir)));
        }
        for (label, maybe_dir) in geo_cases {
            state.geodata = match maybe_dir {
                Some(dir) => crate::game_server::geodata::NativeGeodata::new(dir),
                None => {
                    let mut geo = crate::game_server::geodata::NativeGeodata::new(
                        std::path::PathBuf::from("/nonexistent-geodata-dir"),
                    );
                    let zb = (-3_720i16).to_le_bytes();
                    geo.register_test_region(
                        17,
                        25,
                        vec![0i32; l2_geodata_core::L2J_REGION_BLOCKS],
                        vec![0u8, zb[0], zb[1]],
                    )
                    .expect("register synthetic 17_25 region");
                    geo
                }
            };
            {
                let bot = &mut state.sim.living.bots[idx];
                bot.loc_x = -84_250;
                bot.loc_y = 242_700;
                bot.loc_z = -3_720;
                bot.target_x = -84_250;
                bot.target_y = 243_300;
                bot.target_z = -3_720;
                bot.route.clear();
                state
                    .sim
                    .living
                    .bot_visibility
                    .companion_next_path_ms
                    .remove(&bot_id);
            }
            assert!(
                !state
                    .geodata
                    .can_walk_straight((-84_250, 242_700, -3_720), (-84_250, 242_900, -3_720)),
                "{label}: obelisk virtual obstacle must block straight step"
            );
            let ws: &mut WorldState = &mut state;
            let blocked = super::super::tick_party_companion_follow(
                &mut ws.sim.living,
                &mut ws.geodata,
                bot_id,
                2_200,
                100,
                -84_250.0,
                243_300.0,
                -3_720.0,
                200.0,
            )
            .expect("blocked outcome");
            // Positive control: A* fallback routes around the obelisk along a walkable segment.
            let (wx, wy, wz) = blocked
                .moved_to
                .unwrap_or_else(|| panic!("{label}: companion must fall back to geodata A* detour around obelisk"));
            assert!(
                state
                    .geodata
                    .can_walk_straight((-84_250, 242_700, -3_720), (wx, wy, wz.round() as i32)),
                "{label}: detour step must remain strictly walkable"
            );
            assert!(
                state.sim.living.bots[idx].target_x != -84_250
                    || state.sim.living.bots[idx].target_y != 243_300,
                "{label}: detour must target the A* waypoint, not the stale leader coordinate behind the obstacle"
            );

            // Negative control: when blocked with no route available (e.g. pathfinding throttled),
            // companion holds position and resets stale target to current loc so StopMove is emitted.
            {
                let bot = &mut state.sim.living.bots[idx];
                bot.loc_x = -84_250;
                bot.loc_y = 242_700;
                bot.loc_z = -3_720;
                bot.target_x = -84_250;
                bot.target_y = 243_300;
                bot.target_z = -3_720;
                bot.route.clear();
                state
                    .sim
                    .living
                    .bot_visibility
                    .companion_next_path_ms
                    .insert(bot_id, 10_000);
            }
            let ws: &mut WorldState = &mut state;
            let held = super::super::tick_party_companion_follow(
                &mut ws.sim.living,
                &mut ws.geodata,
                bot_id,
                2_300,
                100,
                -84_250.0,
                243_300.0,
                -3_720.0,
                200.0,
            )
            .expect("held outcome");
            assert!(
                held.moved_to.is_none(),
                "{label}: blocked companion without route must hold position"
            );
            let after_blk = &state.sim.living.bots[idx];
            assert_eq!(
                (after_blk.target_x, after_blk.target_y, after_blk.target_z),
                (after_blk.loc_x, after_blk.loc_y, after_blk.loc_z),
                "{label}: blocked companion must reset stale target to current location so StopMove is emitted"
            );
            assert_eq!(after_blk.move_started_ms, 2_300);
            assert_eq!(after_blk.move_ends_ms, 2_300);
        }
    }

    #[test]
    fn huntable_mob_excludes_passive_siege_structures() {
        let (_temp, runtime) = super::super::super::teleport::tests::setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let monster_tmpl = runtime
            .world_data
            .npc_templates
            .values()
            .find(|t| t.is_attackable() && t.is_killable() && super::super::hunting_spots::huntable(t, ""))
            .map(Arc::clone)
            .expect("attackable killable Monster template");
        let (x, y, z) = (116_500.0f32, 145_000.0f32, -2500.0f32);
        assert!(
            !runtime
                .world_data
                .zones
                .is_in_peace_zone(f64::from(x), f64::from(y), Some(z.round() as i32)),
            "test coords must be outside peace zone"
        );
        let spawn_same_template = |state: &mut WorldState, oid: u32| {
            state.npc_world.npcs.insert(
                oid,
                crate::game_server::npc_world::NpcInstance {
                    id: oid,
                    template: Arc::clone(&monster_tmpl),
                    blueprint: None,
                    head: 0,
                    dead: false,
                    state_run: false,
                    state_attack: false,
                    show_summon_animation: false,
                    combat: None,
                    spoil: None,
                    sown: None,
                    home_x: x as i32,
                    home_y: y as i32,
                    home_z: z as i32,
                },
            );
            state
                .hot_world
                .upsert_entity(l2_hot_world_core::EntitySpec {
                    entity_id: oid,
                    flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
                    hp: 1000.0,
                    max_hp: 1000.0,
                    mp: 100.0,
                    max_mp: 100.0,
                    cp: 0.0,
                    max_cp: 0.0,
                    hp_regen: 1.0,
                    mp_regen: 1.0,
                    cp_regen: 0.0,
                    x,
                    y,
                    z,
                    move_speed: 100.0,
                    aggro_radius: 0.0,
                    aggro_eligible_at_ms: 0,
                    lod_tier: 0,
                })
                .unwrap();
        };

        let bot_entity = 990_001u32;
        let normal_mob_oid = 990_010u32;
        let hq_oid = 990_011u32;
        let tower_oid = 990_012u32;
        let artifact_oid = 990_013u32;
        for oid in [normal_mob_oid, hq_oid, tower_oid, artifact_oid] {
            spawn_same_template(&mut state, oid);
        }
        state.npc_world.siege_runtime.hqs.insert(
            (1, 8001),
            crate::game_server::siege::SiegeHqState {
                #[cfg(feature = "bots")]
                fallen_at: None,
                #[cfg(feature = "bots")]
                hit_at: None,
                x: f64::from(x),
                y: f64::from(y),
                z: f64::from(z),
                alive: true,
                clan_name: "HeadlessHq".to_string(),
            },
        );
        state
            .npc_world
            .siege_runtime
            .hq_by_object_id
            .insert(hq_oid, (1, 8001));
        state.npc_world.siege_runtime.towers.insert(
            tower_oid,
            crate::game_server::siege::CastleTowerState {
                object_id: tower_oid,
                tower_id: 1,
                castle_id: 1,
                is_life_tower: true,
                alive: true,
            },
        );
        state
            .npc_world
            .siege_runtime
            .artifact_by_object_id
            .insert(artifact_oid, 1);

        assert!(
            is_huntable_mob(&runtime.world_data, &state, bot_entity, normal_mob_oid, 0),
            "normal attackable killable monster outside peace zone must remain huntable"
        );
        assert!(
            !is_huntable_mob(&runtime.world_data, &state, bot_entity, hq_oid, 0),
            "Siege HQ flag must not be huntable even with an attackable Monster template"
        );
        assert!(
            !is_huntable_mob(&runtime.world_data, &state, bot_entity, tower_oid, 0),
            "Control Tower must not be huntable even with an attackable Monster template"
        );
        assert!(
            !is_huntable_mob(&runtime.world_data, &state, bot_entity, artifact_oid, 0),
            "Holy Artifact must not be huntable even with an attackable Monster template"
        );
    }
}
