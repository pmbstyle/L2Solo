//! Hot living-world bot-vs-mob PvE combat loop (`#[cfg(feature = "bots")]`).
//!
//! Strictly bounded to **AoI-visible tracked hunting bots** (`bot_visibility.tracked`):
//! - Acquires real alive spawned monster `NpcInstance`s from `state.npc_world` via
//!   `state.hot_world.query_npcs_in_radius` (never town NPCs, guards, bosses, summons, or peace zones).
//! - Approaches targets using wall-safe geodata pathing (`can_walk_straight` -> throttled `find_path`,
//!   waypoint-by-waypoint stepping, stall detection & blacklist).
//! - Executes real melee/bow `Attack (0x05)` swings and mage `MagicSkillUse (0x48)` /
//!   `MagicSkillLaunched (0x76)` casts via `l2-hot-combat-core` formulas.
//! - Applies real damage to `state.npc_world` mobs through `combat::apply_damage_to_npc_from_bot`
//!   so viewers receive `StatusUpdate (0x0e)` HP drops, mobs retaliate onto the bot, and dead mobs
//!   emit `Die (0x06)` + normal corpse decay/respawn + bot EXP/SP/Adena credit.

use std::sync::{Arc, Mutex};

use l2_bot_ai_core::combat_policy::{rest_below_lines, rest_over};
use l2_bot_ops_core::bot_roles::{infer_role, ActorRoleInput};
use l2_bot_party_core::hot_party_decision::{
    classify_hot_party_role, decide_hot_party_support, should_interrupt_rest_for_party,
    HotPartyBuffSkill, HotPartyHealSkill, HotPartyMemberSnap, HotPartySupportAction,
    HOT_PARTY_DEFAULT_AURA_RADIUS,
};
use l2_bot_party_core::hunt_combat::{target_power_ratio, PowerRatioInput, TargetRole};
use l2_bot_party_core::support_revival::{
    SupportEffectEntry, SupportSkillMeta, PARTY_ACTION_CACHE_MS,
};
use l2_cold_world_core::hit_rules::calc_heal_amount;
use l2_cold_world_core::rewards::{calc_strong_type_kill_rewards, mob_experience_rewards};
use l2_party_core::PARTY_REWARD_RADIUS;
use l2_c4_protocol::game_responses::{
    encode_attack, encode_magic_skill_launched, encode_move_to_location, encode_skill_started,
};
use l2_c4_protocol::wire::js_num_to_wire_i32;
use l2_hot_combat_core::shots::{
    ShotKind, BLESSED_SPIRITSHOT_BY_RANK, SOULSHOT_BY_RANK, SPIRITSHOT_BY_RANK,
};
use l2_hot_combat_core::{
    attack_times, calc_skill_hit_time, calc_skill_mp_cost, calc_skill_reuse_ms, distance_2d,
    is_within_range, magic_critical_rate, position_context, resolve_magic_skill_hit,
    resolve_melee_hit, DamageTrait, MagicSkillAttacker, MagicSkillDefender, MeleeAttacker,
    MeleeDefender, PvpDamageKind,
};
use l2_hot_world_core::aggro_rules::is_town_guard;
use l2_hot_world_core::FLAG_ALIVE;
use l2_skills_core::lifecycle::{calc_heal_clamped, calc_heal_percent, calc_heal_with_gain_mul};

use crate::data_loader::{LoadedWorldData, NpcTemplate};
use crate::persistence::WorldStore;

use super::bot_visibility::{
    bot_store_state, broadcast_bot_packet_in_state, clear_bot_leg_and_stop, BotPveActorSnap,
};
use crate::game_server::*;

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
const PVE_MOVE_RETARGET_MIN_DIST: f64 = 32.0;
const PVE_REST_HP_REGEN_FRAC_PER_S: f64 = 0.08;
const PVE_REST_MP_REGEN_FRAC_PER_S: f64 = 0.08;
const PVE_REST_BROADCAST_INTERVAL_MS: u64 = 1_000;
const COMPANION_TETHER_DIST: f64 = 900.0;
const COMPANION_ASSIST_RADIUS: f64 = 600.0;

#[derive(Clone, Copy)]
pub(super) struct BotPvePendingSkill {
    target_npc_id: u32,
    target_level: i32,
    target_m_def: f64,
    land_at_ms: u64,
    skill_id: u32,
    level: i32,
    trait_kind: DamageTrait,
    power: f64,
    magic_level: f64,
    level_depend: f64,
    rolls_magic: bool,
}

#[derive(Clone)]
struct BotPendingSupport {
    target_id: i64,
    is_heal: bool,
    is_party: bool,
    skill_id: u32,
    level: i32,
    skill_type: String,
    power: f64,
    mana_heal_percent: f64,
    effect: Option<String>,
    effect_type: String,
    stack_family: Option<String>,
    stack_order: f64,
    stat_keys: Vec<String>,
    duration_ms: f64,
    range: f64,
    aura_radius: f64,
    land_at_ms: u64,
}

#[derive(Clone, Default)]
pub(super) struct BotPveState {
    pub target_npc_id: Option<u32>,
    next_action_ms: u64,
    pending_skill: Option<BotPvePendingSkill>,
    pending_support: Option<BotPendingSupport>,
    support_cooldowns: Vec<(u32, u64)>,
    last_support_scan_ms: u64,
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
    last_regen_ms: u64,
    last_regen_broadcast_ms: u64,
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
    pub(super) fn is_controlling(&self) -> bool {
        self.target_npc_id.is_some()
            || self.pending_skill.is_some()
            || self.pending_support.is_some()
            || self.resting
    }

    pub(super) fn clear_target_and_rest(&mut self) {
        self.clear_target();
        self.resting = false;
    }

    pub(super) fn clear_pending_support(&mut self) {
        self.pending_support = None;
    }

    fn is_blacklisted(&self, npc_id: u32, now_ms: u64) -> bool {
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

    pub(super) fn clear_last_move_target(&mut self) -> bool {
        self.last_move_target.take().is_some()
    }

    pub(super) fn clear_route_and_move_target(&mut self) -> bool {
        self.route.clear();
        self.route_cursor = 0;
        self.last_straight_check_ms = 0;
        self.last_straight_dest = (0, 0, 0);
        self.last_straight_clear = false;
        self.last_move_target.take().is_some()
    }

    #[cfg(test)]
    pub(super) fn set_test_last_move_target(&mut self, target: Option<(i32, i32, i32)>) {
        self.last_move_target = target;
    }

    #[cfg(test)]
    pub(super) fn test_last_move_target(&self) -> Option<(i32, i32, i32)> {
        self.last_move_target
    }

    #[cfg(test)]
    pub(super) fn set_test_route(&mut self, route: Vec<(i32, i32, i32)>, cursor: usize) {
        self.route = route;
        self.route_cursor = cursor;
    }

    #[cfg(test)]
    pub(super) fn test_route_empty(&self) -> bool {
        self.route.is_empty() && self.route_cursor == 0
    }

    #[cfg(test)]
    pub(super) fn set_test_straight_cache(&mut self, check_ms: u64, dest: (i32, i32, i32), clear: bool) {
        self.last_straight_check_ms = check_ms;
        self.last_straight_dest = dest;
        self.last_straight_clear = clear;
    }

    #[cfg(test)]
    pub(super) fn test_straight_cache_cleared(&self) -> bool {
        self.last_straight_check_ms == 0
            && self.last_straight_dest == (0, 0, 0)
            && !self.last_straight_clear
    }

    fn clear_target(&mut self) {
        self.target_npc_id = None;
        self.pending_skill = None;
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
    let (_, group) = state.sim.parties.group_for_char(bot_id)?;
    let leader_id = group.roster.leader();
    if leader_id == bot_id || !state.char_to_conn.contains_key(&leader_id) {
        return None;
    }
    let entity = u32::try_from(leader_id).ok()?;
    let snap = state.hot_world.get_entity(entity)?;
    let alive = (snap.flags & FLAG_ALIVE) != 0;
    Some((
        leader_id,
        f64::from(snap.x),
        f64::from(snap.y),
        f64::from(snap.z),
        alive,
    ))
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
    let (_, group) = state.sim.parties.group_for_char(bot_id)?;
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
        if blacklisted || !is_huntable_mob(world_data, state, bot_entity, tid) {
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
    let Some((_, group)) = state.sim.parties.group_for_char(bot_id) else {
        return false;
    };
    for &member_id in group.roster.members() {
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

fn is_external_human_or_party_companion(state: &WorldState, bot_id: i64, pid: i64) -> bool {
    if pid == bot_id || is_same_party_member(state, bot_id, pid) {
        return false;
    }
    if state.char_to_conn.contains_key(&pid) {
        return true;
    }
    // A bot companion acting for an online human's party shares kill-steal protection.
    state
        .sim
        .parties
        .group_for_char(pid)
        .is_some_and(|(_, group)| {
            group
                .roster
                .members()
                .iter()
                .any(|&member_id| state.char_to_conn.contains_key(&member_id))
        })
}

fn mob_has_human_player_engagement(state: &WorldState, npc_id: u32, bot_entity: u32) -> bool {
    if state.char_to_conn.is_empty() {
        return false;
    }
    let bot_id = i64::from(bot_entity);
    let blocks_bot = |pid: i64| is_external_human_or_party_companion(state, bot_id, pid);
    // Check live human session targets/pending swings/approaches/casts (and their
    // party companions' active PvE targets/casts) so solo bots never swarm and
    // kill-steal before a player's first hit, missed swing, or companion finish lands.
    for (&pid, &conn_id) in &state.char_to_conn {
        if is_same_party_member(state, bot_id, pid) {
            continue;
        }
        if state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| session_engages_npc(s, npc_id))
        {
            return true;
        }
        if let Some((_, group)) = state.sim.parties.group_for_char(pid) {
            for &member_id in group.roster.members() {
                if member_id == pid || member_id == bot_id {
                    continue;
                }
                if state
                    .sim
                    .living
                    .bot_visibility
                    .pve
                    .get(&member_id)
                    .is_some_and(|p| {
                        p.target_npc_id == Some(npc_id)
                            || p.pending_skill
                                .is_some_and(|ps| ps.target_npc_id == npc_id)
                    })
                {
                    return true;
                }
            }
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

fn is_huntable_mob(
    world_data: &LoadedWorldData,
    state: &WorldState,
    bot_entity: u32,
    npc_id: u32,
) -> bool {
    if state.npc_world.summons.contains_key(&npc_id) {
        return false;
    }
    let Some(npc) = state.npc_world.npcs.get(&npc_id) else {
        return false;
    };
    if npc.dead || !npc.template.is_attackable() || !npc.template.is_killable() {
        return false;
    }
    if npc.template.raid_boss {
        return false;
    }
    if matches!(
        npc.template.kind.as_str(),
        "RaidBoss" | "GrandBoss" | "Minion" | "Boss" | "Guard" | "Pet" | "Summon" | "SiegeSummon" | "TownPet" | "Thing"
    ) {
        return false;
    }
    if is_town_guard(&npc.template.kind, &npc.template.name, None) {
        return false;
    }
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
    if world_data
        .zones
        .is_in_peace_zone(f64::from(snap.x), f64::from(snap.y), Some(snap.z.round() as i32))
    {
        return false;
    }
    true
}

fn bot_is_mage_like(cached: &BotPveActorSnap) -> bool {
    cached.skill.is_some_and(|s| s.magic)
}

fn select_mob_target(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    bot_id: i64,
    bot_entity: u32,
    bot: BotPveLocSnap,
    cached: &BotPveActorSnap,
    epoch_now: u64,
    companion_anchor: Option<(i64, f64, f64, f64, bool)>,
) -> Option<u32> {
    let bx = f64::from(bot.loc_x);
    let by = f64::from(bot.loc_y);
    let bz = f64::from(bot.loc_z);
    let is_mage = bot_is_mage_like(cached);
    let role = if is_mage {
        TargetRole::Mage
    } else {
        TargetRole::Other
    };

    for radius in [PVE_SEARCH_RADIUS_PRIMARY, PVE_SEARCH_RADIUS_FALLBACK] {
        let candidates = state.hot_world.query_npcs_in_radius(bx, by, radius);
        let mut scored: Vec<(u32, f64, (i32, i32, i32))> = Vec::new();
        for npc_id in candidates {
            let blacklisted = state
                .sim
                .living
                .bot_visibility
                .pve
                .get(&bot_id)
                .is_some_and(|p| p.is_blacklisted(npc_id, epoch_now));
            if blacklisted {
                continue;
            }
            if !is_huntable_mob(world_data, state, bot_entity, npc_id) {
                continue;
            }
            let Some(npc) = state.npc_world.npcs.get(&npc_id) else {
                continue;
            };
            let Some(nsnap) = state.hot_world.get_entity(npc_id) else {
                continue;
            };
            let nx = f64::from(nsnap.x);
            let ny = f64::from(nsnap.y);
            let nz = f64::from(nsnap.z);
            let dist = distance_2d(bx, by, nx, ny);
            if (bz - nz).abs() > 800.0 {
                continue;
            }
            // Prefer mobs already attacking this bot or engaged by its human party leader.
            let attacking_me = npc
                .combat
                .as_ref()
                .is_some_and(|c| c.target_id == bot_entity);
            let party_engaged = companion_anchor.is_some()
                && mob_engaged_by_party_human(state, npc_id, bot_id);
            if let Some((_, lx, ly, _, leader_alive)) = companion_anchor {
                let leader_dist = distance_2d(lx, ly, nx, ny);
                if (!leader_alive && !attacking_me)
                    || (party_engaged && leader_dist > COMPANION_TETHER_DIST)
                    || (!attacking_me && !party_engaged && leader_dist > COMPANION_ASSIST_RADIUS)
                {
                    continue;
                }
            }
            let level_gap = npc.template.level - bot.level;
            if !attacking_me && !party_engaged && !(-12..=8).contains(&level_gap) {
                continue;
            }
            let power = target_power_ratio(&PowerRatioInput {
                role,
                bot_p_atk: cached.p_atk,
                bot_m_atk: cached.m_atk,
                bot_p_def: cached.p_def,
                bot_max_hp: bot.max_hp.max(1.0),
                npc_p_atk: npc.template.p_atk.max(1.0),
                npc_p_def: npc.template.p_def.max(1.0),
                npc_m_def: npc.template.m_def.max(1.0),
                npc_max_hp: npc.template.effective_max_hp().max(1.0),
                bot_offense_ratio: 0.0,
            })
            .unwrap_or(1.0);
            let base_score = if party_engaged {
                6_000.0 - dist
            } else if attacking_me {
                5_000.0 - dist
            } else {
                1_500.0 - dist - (f64::from(level_gap.abs()) * 90.0) + (power.clamp(0.4, 2.0) * 120.0)
            };
            scored.push((
                npc_id,
                base_score,
                (nx.round() as i32, ny.round() as i32, nz.round() as i32),
            ));
        }
        if scored.is_empty() {
            continue;
        }
        // Sort deterministically by descending score (tie-break by npc_id) and bound
        // geodata raycasts to the top-K candidates so tick cost stays O(1) in dense zones.
        scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        scored.truncate(PVE_MAX_RAYCAST_CANDIDATES);
        let mut best: Option<(u32, f64)> = None;
        for (npc_id, base_score, npos) in scored {
            let mut score = base_score;
            if state.geodata.can_walk_straight((bot.loc_x, bot.loc_y, bot.loc_z), npos) {
                score += 400.0;
            }
            if best.is_none_or(|(best_id, best_score)| {
                score > best_score || (score == best_score && npc_id < best_id)
            }) {
                best = Some((npc_id, score));
            }
        }
        if let Some((npc_id, _)) = best {
            return Some(npc_id);
        }
    }
    None
}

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

/// Applies a party-distributed EXP/SP share computed by `party_rewards.rs`
/// onto a living `party_companion` bot without double-crediting kills or Adena.
pub(super) fn award_bot_party_exp_share(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    bot_id: i64,
    gained_exp: i64,
    gained_sp: i64,
) {
    let Some(&idx) = state.sim.living.by_id.get(&bot_id) else {
        return;
    };
    let cap_level = state.sim.config.effective_max_level().max(1);
    let bot = &mut state.sim.living.bots[idx];
    let requested_exp = gained_exp.max(0) as u64;
    let (new_level, new_exp) = super::living_world::resolve_bot_exp_award(
        world_data,
        bot.level,
        bot.exp,
        requested_exp,
        cap_level,
    );
    bot.exp = new_exp;
    bot.sp = bot.sp.saturating_add(gained_sp.max(0));
    sync_bot_level_up_vitals(world_data, state, bot_id, idx, new_level);
}

fn sync_bot_level_up_vitals(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    bot_id: i64,
    idx: usize,
    new_level: i32,
) {
    let leveled_vitals = {
        let bot = &mut state.sim.living.bots[idx];
        if new_level > bot.level {
            bot.level = new_level;
            let prev_class = bot.class_id;
            let promoted = super::living_world::resolve_profession_class(bot.class_id, new_level, bot.id);
            bot.class_id = promoted;
            if promoted != prev_class {
                bot.role = infer_role(&ActorRoleInput {
                    class_id: Some(i64::from(promoted)),
                    level: None,
                    bot_character_id: Some(bot.id),
                })
                .to_string();
            }
            let (max_hp, max_mp, max_cp) = world_data.vitals_for(bot.class_id, new_level as u32);
            bot.max_hp = max_hp;
            bot.max_mp = max_mp;
            bot.hp = max_hp;
            bot.mp = max_mp;
            Some((max_hp, max_mp, max_cp))
        } else {
            None
        }
    };
    if let Some((max_hp, max_mp, max_cp)) = leveled_vitals {
        state
            .sim
            .living
            .bot_visibility
            .set_tracked_cp(bot_id, max_cp, max_cp);
        // Drop cached BotActorView so combat picks upgraded class skills/passives
        // and sync_visible_bots rebuilds & broadcasts fresh CharInfo.
        state.sim.living.bot_visibility.invalidate_view(bot_id);
        let _ = state.hot_world.set_vitals(
            bot_id as u32,
            max_hp as f32,
            max_hp as f32,
            max_mp as f32,
            max_mp as f32,
            max_cp as f32,
            max_cp as f32,
        );
    }
}

fn bot_shot_skill_id(grade_flag: u8, kind: ShotKind) -> i32 {
    let idx = usize::from(grade_flag).min(5);
    let item_id = match kind {
        ShotKind::Soulshot => SOULSHOT_BY_RANK[idx].1,
        ShotKind::Spiritshot => SPIRITSHOT_BY_RANK[idx].1,
        ShotKind::BlessedSpiritshot => BLESSED_SPIRITSHOT_BY_RANK[idx].1,
    };
    crate::game_server::shots::shot_item_skill_id(item_id, kind)
}

#[allow(clippy::too_many_arguments)]
fn emit_bot_shot_charge(
    state: &mut WorldState,
    bot_id: i64,
    grade_flag: u8,
    kind: ShotKind,
    bx: f64,
    by: f64,
    bz: f64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let skill_id = bot_shot_skill_id(grade_flag, kind);
    let pkt = encode_skill_started(
        bot_id as i32,
        bot_id as i32,
        skill_id,
        1,
        0,
        0,
        f64_to_i32(bx),
        f64_to_i32(by),
        f64_to_i32(bz),
    );
    broadcast_bot_packet_in_state(state, bot_id, &pkt, outbound);
}

fn active_effect_to_support_entry(eff: &crate::game_server::effects::ActiveEffect) -> SupportEffectEntry {
    let effect_type = match eff.kind {
        l2_hot_combat_core::EffectKind::Debuff => "debuff",
        l2_hot_combat_core::EffectKind::ItemPassive => "item_passive",
        l2_hot_combat_core::EffectKind::Buff => "buff",
    };
    SupportEffectEntry {
        id: f64::from(eff.id),
        key: eff.key.clone(),
        category: (!eff.category.is_empty()).then(|| eff.category.clone()),
        effect_type: effect_type.to_string(),
        stack_family: eff.stack_family.clone(),
        stack_order: eff.stack_order,
        level: f64::from(eff.level),
        toggle: eff.toggle,
        expires_at: eff.expires_at_ms.map_or(f64::INFINITY, |ms| ms as f64),
        stat_keys: eff.stats.iter().map(|(k, _)| k.clone()).collect(),
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_bot_pending_support(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    bot_id: i64,
    pending: BotPendingSupport,
    wall_now: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((_, group)) = state.sim.parties.group_for_char(bot_id) else {
        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
            pve.pending_support = None;
        }
        return;
    };
    let members = group.roster.members().to_vec();
    let Some(caster_snap) = state.hot_world.get_entity(bot_id as u32) else {
        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
            pve.pending_support = None;
        }
        return;
    };
    let cx = f64::from(caster_snap.x);
    let cy = f64::from(caster_snap.y);
    let reach = if pending.aura_radius > 0.0 {
        pending.aura_radius
    } else if pending.is_party {
        HOT_PARTY_DEFAULT_AURA_RADIUS
    } else {
        pending.range.max(600.0)
    };
    let targets: Vec<i64> = if pending.is_party {
        members
            .into_iter()
            .filter(|&mid| {
                let Ok(eid) = u32::try_from(mid) else {
                    return false;
                };
                let Some(snap) = state.hot_world.get_entity(eid) else {
                    return false;
                };
                (snap.flags & FLAG_ALIVE) != 0
                    && (mid == bot_id
                        || distance_2d(cx, cy, f64::from(snap.x), f64::from(snap.y)) <= reach)
            })
            .collect()
    } else if members.contains(&pending.target_id)
        && u32::try_from(pending.target_id).ok().is_some_and(|eid| {
            state
                .hot_world
                .get_entity(eid)
                .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0)
        })
    {
        vec![pending.target_id]
    } else {
        Vec::new()
    };
    let wire_targets: Vec<i32> = targets.iter().map(|&id| id as i32).collect();
    if !wire_targets.is_empty() {
        let launched = encode_magic_skill_launched(
            bot_id as i32,
            pending.skill_id as i32,
            pending.level,
            &wire_targets,
        );
        broadcast_bot_packet_in_state(state, bot_id, &launched, outbound);
    }

    if pending.is_heal {
        for tid in targets {
            let Ok(eid) = u32::try_from(tid) else {
                continue;
            };
            let Some(snap) = state.hot_world.get_entity(eid) else {
                continue;
            };
            if (snap.flags & FLAG_ALIVE) == 0 {
                continue;
            }
            let cur_hp = f64::from(snap.hp);
            let max_hp = f64::from(snap.max_hp).max(1.0);
            let raw_heal = match pending.skill_type.as_str() {
                "healPercent" => calc_heal_percent(max_hp, pending.power),
                "healStatic" => calc_heal_amount(pending.power, false, false),
                _ => {
                    let raw = calc_heal_amount(pending.power, false, false);
                    let gain_mul = crate::game_server::skills::target_gain_hp_mul(state, eid, wall_now);
                    calc_heal_with_gain_mul(raw, gain_mul)
                }
            };
            let new_hp = calc_heal_clamped(cur_hp, max_hp, raw_heal) as f32;
            let new_mp = if pending.skill_type == "healPercent" && pending.mana_heal_percent > 0.0 {
                let add = l2_hot_combat_core::mana_heal_percent(
                    f64::from(snap.max_mp),
                    pending.mana_heal_percent,
                );
                (f64::from(snap.mp) + add).clamp(0.0, f64::from(snap.max_mp)) as f32
            } else {
                snap.mp
            };
            if (new_hp - snap.hp).abs() <= f32::EPSILON && (new_mp - snap.mp).abs() <= f32::EPSILON {
                continue;
            }
            let _ = state.hot_world.set_vitals(
                eid,
                new_hp,
                snap.max_hp,
                new_mp,
                snap.max_mp,
                snap.cp,
                snap.max_cp,
            );
            if let Some(&tconn) = state.char_to_conn.get(&tid) {
                let status_pkt = build_vitals_status_update(
                    eid as i32,
                    f64::from(new_hp),
                    max_hp,
                    f64::from(new_mp),
                    f64::from(snap.max_mp),
                    f64::from(snap.cp),
                    f64::from(snap.max_cp),
                );
                broadcast_to_player_and_viewers(state, tconn, &status_pkt, outbound);
                if (new_hp - snap.hp).abs() > f32::EPSILON {
                    crate::game_server::items::refresh_player_conditional_stats_after_hp_change(
                        world_data,
                        store,
                        state,
                        tconn,
                        crate::game_server::items::HpRefreshChange {
                            old_hp: cur_hp,
                            new_hp: f64::from(new_hp),
                            send_status_update: false,
                        },
                        outbound,
                    );
                }
            } else if let Some(&bidx) = state.sim.living.by_id.get(&tid) {
                if let Some(bot) = state.sim.living.bots.get_mut(bidx) {
                    bot.hp = f64::from(new_hp).min(bot.max_hp);
                    bot.mp = f64::from(new_mp).min(bot.max_mp);
                }
                let status_pkt = build_vitals_status_update(
                    eid as i32,
                    f64::from(new_hp),
                    max_hp,
                    f64::from(new_mp),
                    f64::from(snap.max_mp),
                    f64::from(snap.cp),
                    f64::from(snap.max_cp),
                );
                broadcast_bot_packet_in_state(state, tid, &status_pkt, outbound);
            }
        }
    } else {
        let expires_at = (wall_now.saturating_add(pending.duration_ms.round().max(1_000.0) as u64)) as f64;
        for tid in targets {
            let Ok(eid) = u32::try_from(tid) else {
                continue;
            };
            if state.char_to_conn.contains_key(&tid) {
                // Non-fatal if the human target rejects the buff (e.g. dead,
                // buff-cap full, or stronger same-family effect already active).
                let _ = crate::game_server::effects::apply_landed_skill_effect_to_target(
                    world_data,
                    store,
                    state,
                    bot_id as u32,
                    eid,
                    pending.skill_id,
                    pending.level,
                    wall_now,
                    false,
                    outbound,
                );
            } else if state.sim.living.by_id.contains_key(&tid) {
                let key = pending.effect.clone().unwrap_or_else(|| format!("skill_{}", pending.skill_id));
                let entry = SupportEffectEntry {
                    id: f64::from(pending.skill_id),
                    key: key.clone(),
                    category: Some(key),
                    effect_type: pending.effect_type.clone(),
                    stack_family: pending.stack_family.clone(),
                    stack_order: pending.stack_order,
                    level: f64::from(pending.level),
                    toggle: false,
                    expires_at,
                    stat_keys: pending.stat_keys.clone(),
                };
                let list = state
                    .sim
                    .living
                    .bot_visibility
                    .companion_buffs
                    .entry(tid)
                    .or_default();
                let _ = upsert_companion_buff_entry(list, entry, wall_now as f64);
            }
        }
    }
    if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
        pve.pending_support = None;
    }
}

/// Purges expired companion buffs and inserts `incoming` only when no live
/// entry in the same `stack_family` has strictly higher `stack_order` (or equal
/// `stack_order` and strictly longer remaining duration). Returns `true` if
/// `incoming` was blocked.
fn upsert_companion_buff_entry(
    list: &mut Vec<SupportEffectEntry>,
    incoming: SupportEffectEntry,
    wall_now: f64,
) -> bool {
    list.retain(|e| e.expires_at > wall_now);
    let blocked = list.iter().any(|e| {
        let same_family = incoming.stack_family.is_some() && e.stack_family == incoming.stack_family;
        let same_skill = e.id == incoming.id;
        if !same_family && !same_skill {
            return false;
        }
        e.stack_order > incoming.stack_order
            || (e.stack_order == incoming.stack_order && e.expires_at > incoming.expires_at)
    });
    if blocked {
        return true;
    }
    list.retain(|e| {
        e.id != incoming.id
            && !(incoming.stack_family.is_some() && e.stack_family == incoming.stack_family)
    });
    list.push(incoming);
    false
}

#[allow(clippy::too_many_arguments)]
fn tick_party_companion_support(
    state: &mut WorldState,
    bot_id: i64,
    idx: usize,
    cached: &BotPveActorSnap,
    bot_snap: l2_hot_world_core::EntitySnapshot,
    epoch_now: u64,
    wall_now: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(support_skills) = state
        .sim
        .living
        .bot_visibility
        .view_support_skills(bot_id)
        .cloned()
    else {
        return false;
    };
    if support_skills.heals.is_empty() && support_skills.buffs.is_empty() {
        return false;
    }
    let last_scan_ms = state
        .sim
        .living
        .bot_visibility
        .pve
        .get(&bot_id)
        .map_or(0, |p| p.last_support_scan_ms);
    let next_action_ms = state
        .sim
        .living
        .bot_visibility
        .pve
        .get(&bot_id)
        .map_or(0, |p| p.next_action_ms);
    if epoch_now < next_action_ms {
        return false;
    }
    if last_scan_ms > 0
        && epoch_now.saturating_sub(last_scan_ms) < PARTY_ACTION_CACHE_MS as u64
    {
        return false;
    }
    let Some((_, group)) = state.sim.parties.group_for_char(bot_id) else {
        return false;
    };
    let leader_id = group.roster.leader();
    let member_ids = group.roster.members().to_vec();
    if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
        pve.last_support_scan_ms = epoch_now;
        pve.support_cooldowns.retain(|&(_, until)| epoch_now < until);
    }
    let cooldowns = state
        .sim
        .living
        .bot_visibility
        .pve
        .get(&bot_id)
        .map(|p| p.support_cooldowns.clone())
        .unwrap_or_default();
    let is_ready = |skill_id: u32| -> bool {
        !cooldowns
            .iter()
            .any(|&(id, until)| id == skill_id && epoch_now < until)
    };
    let mut member_effects: Vec<Vec<SupportEffectEntry>> = Vec::with_capacity(member_ids.len());
    let mut member_meta: Vec<(i64, bool, bool, u32, bool, f64, f64, f64, f64)> =
        Vec::with_capacity(member_ids.len());
    for mid in member_ids {
        let Ok(eid) = u32::try_from(mid) else {
            continue;
        };
        let Some(snap) = state.hot_world.get_entity(eid) else {
            continue;
        };
        let alive = (snap.flags & FLAG_ALIVE) != 0;
        let (is_human, class_id, effs) = if let Some(&conn_id) = state.char_to_conn.get(&mid) {
            let Some(session) = state.sessions.get(&conn_id) else {
                continue;
            };
            let Some(actor) = session.actor.as_ref() else {
                continue;
            };
            let effs: Vec<SupportEffectEntry> = session
                .effects
                .iter()
                .filter(|e| e.expires_at_ms.is_none_or(|ms| ms > wall_now))
                .map(active_effect_to_support_entry)
                .collect();
            (true, u32::try_from(actor.class_id).unwrap_or(0), effs)
        } else if let Some(&bidx) = state.sim.living.by_id.get(&mid) {
            let cid = state.sim.living.bots[bidx].class_id;
            let effs: Vec<SupportEffectEntry> = state
                .sim
                .living
                .bot_visibility
                .companion_buffs
                .get(&mid)
                .map(|list| {
                    list.iter()
                        .filter(|e| e.expires_at > wall_now as f64)
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            (false, cid, effs)
        } else {
            continue;
        };
        member_effects.push(effs);
        member_meta.push((
            mid,
            mid == leader_id,
            is_human,
            class_id,
            alive,
            f64::from(snap.hp),
            f64::from(snap.max_hp).max(1.0),
            f64::from(snap.x),
            f64::from(snap.y),
        ));
    }
    let members: Vec<HotPartyMemberSnap<'_>> = member_meta
        .iter()
        .zip(member_effects.iter())
        .map(|(&(id, is_leader, is_human, cid, alive, hp, max_hp, x, y), effs)| {
            HotPartyMemberSnap {
                id,
                is_leader,
                is_human,
                role: classify_hot_party_role(cid),
                alive,
                hp,
                max_hp,
                x,
                y,
                effects: effs,
            }
        })
        .collect();
    let heals: Vec<HotPartyHealSkill> = support_skills
        .heals
        .iter()
        .map(|h| HotPartyHealSkill {
            skill_id: h.skill_id,
            mp_cost: h.mp_cost,
            range: h.range,
            power: h.power,
            is_party: h.is_party,
            ready: is_ready(h.skill_id),
        })
        .collect();
    let buffs: Vec<HotPartyBuffSkill> = support_skills
        .buffs
        .iter()
        .map(|b| HotPartyBuffSkill {
            meta: SupportSkillMeta {
                self_id: f64::from(b.skill_id),
                level: f64::from(b.level),
                duration_ms: b.duration_ms,
                effect: b.effect.clone(),
                stack_family: b.stack_family.clone(),
                stack_order: b.stack_order,
                is_dance: b.is_dance,
                stat_keys: b.stat_keys.clone(),
            },
            effect_type: b.effect_type.clone(),
            toggle: false,
            mp_cost: b.mp_cost,
            range: b.range,
            aura_radius: b.aura_radius,
            is_party: b.is_party,
            ready: is_ready(b.skill_id),
        })
        .collect();
    let caster_role = classify_hot_party_role(cached.class_id);
    let decision = decide_hot_party_support(
        bot_id,
        caster_role,
        f64::from(bot_snap.x),
        f64::from(bot_snap.y),
        f64::from(bot_snap.mp),
        f64::from(bot_snap.max_mp).max(1.0),
        false,
        &members,
        &heals,
        &buffs,
        wall_now as f64,
    );
    let Some(action) = decision else {
        return false;
    };
    let (target_id, is_heal, is_party, sk) = match action {
        HotPartySupportAction::Heal {
            target_id,
            skill_idx,
            is_party,
        } => (target_id, true, is_party, &support_skills.heals[skill_idx]),
        HotPartySupportAction::Buff {
            target_id,
            skill_idx,
            is_party,
        } => (target_id, false, is_party, &support_skills.buffs[skill_idx]),
    };
    let bx = f64::from(bot_snap.x);
    let by = f64::from(bot_snap.y);
    let bz = f64::from(bot_snap.z);
    emit_stop_move_if_moving(
        state,
        bot_id,
        f64_to_i32(bx),
        f64_to_i32(by),
        f64_to_i32(bz),
        0,
        epoch_now,
        outbound,
    );
    let speed = f64::from(cached.cast_spd.max(150));
    let hit_time = calc_skill_hit_time(
        sk.base_hit_time,
        speed,
        true,
        false,
        sk.static_hit_time,
    );
    let reuse_ms = calc_skill_reuse_ms(sk.base_reuse, speed, sk.static_reuse, 1.0, 1.0);
    let started_pkt = encode_skill_started(
        bot_id as i32,
        target_id as i32,
        sk.skill_id as i32,
        sk.level,
        js_num_to_wire_i32(hit_time),
        reuse_ms.min(i32::MAX as u64) as i32,
        f64_to_i32(bx),
        f64_to_i32(by),
        f64_to_i32(bz),
    );
    broadcast_bot_packet_in_state(state, bot_id, &started_pkt, outbound);
    let new_mp = (f64::from(bot_snap.mp) - calc_skill_mp_cost(sk.mp_cost, 1.0, 1.0)).max(0.0);
    if let Some(bot) = state.sim.living.bots.get_mut(idx) {
        bot.mp = new_mp.min(bot.max_mp);
    }
    let _ = state.hot_world.set_vitals(
        bot_id as u32,
        bot_snap.hp,
        bot_snap.max_hp,
        new_mp as f32,
        bot_snap.max_mp,
        bot_snap.cp,
        bot_snap.max_cp,
    );
    let status_pkt = build_vitals_status_update(
        bot_id as i32,
        f64::from(bot_snap.hp),
        f64::from(bot_snap.max_hp),
        new_mp,
        f64::from(bot_snap.max_mp),
        f64::from(bot_snap.cp),
        f64::from(bot_snap.max_cp),
    );
    broadcast_bot_packet_in_state(state, bot_id, &status_pkt, outbound);
    let land_at_ms = epoch_now.saturating_add(hit_time.round().max(1.0) as u64);
    let pve = state
        .sim
        .living
        .bot_visibility
        .pve
        .entry(bot_id)
        .or_default();
    pve.pending_support = Some(BotPendingSupport {
        target_id,
        is_heal,
        is_party,
        skill_id: sk.skill_id,
        level: sk.level,
        skill_type: sk.skill_type.clone(),
        power: sk.power,
        mana_heal_percent: sk.mana_heal_percent,
        effect: sk.effect.clone(),
        effect_type: sk.effect_type.clone(),
        stack_family: sk.stack_family.clone(),
        stack_order: sk.stack_order,
        stat_keys: sk.stat_keys.clone(),
        duration_ms: sk.duration_ms,
        range: sk.range,
        aura_radius: sk.aura_radius,
        land_at_ms,
    });
    pve.support_cooldowns
        .retain(|&(id, _)| id != sk.skill_id);
    pve.support_cooldowns
        .push((sk.skill_id, epoch_now.saturating_add(reuse_ms.max(1_000))));
    pve.next_action_ms = land_at_ms;
    pve.resting = false;
    true
}

fn award_bot_mob_kill(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    bot_id: i64,
    npc_self_id: u32,
    mob_exp: f64,
    mob_sp: i64,
    mob_level: i32,
    epoch_now: u64,
) {
    let Some(&idx) = state.sim.living.by_id.get(&bot_id) else {
        return;
    };
    let cap_level = state.sim.config.effective_max_level().max(1);
    let preset = super::living_world::preset_multiplier(&state.sim.config.general.progression_preset);
    let exp_mult = (preset * state.sim.config.general.exp_rate).max(0.0);
    let sp_mult = (preset * state.sim.config.general.sp_rate).max(0.0);
    let adena_mult = (preset * state.sim.config.general.adena_rate).max(0.0);
    let bot_level_now = state.sim.living.bots[idx].level.max(1);
    let (gap_exp, gap_sp) = mob_experience_rewards(
        mob_exp.max(1.0),
        mob_sp.max(0) as f64,
        f64::from(bot_level_now),
        f64::from(mob_level.max(1)),
    );
    let gained_exp = (gap_exp * exp_mult).round() as i64;
    let gained_sp = (gap_sp * sp_mult).round() as i64;
    let gained_adena = ((mob_level.max(1) as f64 * 12.0) * adena_mult).round() as i64;

    let bot = &mut state.sim.living.bots[idx];
    bot.kills = bot.kills.saturating_add(1);
    let requested_exp = gained_exp.max(0) as u64;
    let (new_level, new_exp) = super::living_world::resolve_bot_exp_award(
        world_data,
        bot.level,
        bot.exp,
        requested_exp,
        cap_level,
    );
    bot.exp = new_exp;
    bot.sp = bot.sp.saturating_add(gained_sp.max(0));
    bot.adena = bot.adena.saturating_add(gained_adena.max(0));
    let _ = npc_self_id;
    let _ = epoch_now;
    sync_bot_level_up_vitals(world_data, state, bot_id, idx, new_level);
}

#[allow(clippy::too_many_arguments)]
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
    clear_bot_leg_and_stop(state, bot_id, x, y, z, head, epoch_now, true, outbound);
}

fn resolve_bot_pve_pending_skill(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    bot_id: i64,
    entity: u32,
    pending: BotPvePendingSkill,
    cached: &BotPveActorSnap,
    epoch_now: u64,
    wall_now: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if mob_has_human_player_engagement(state, pending.target_npc_id, entity) {
        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
            pve.clear_target();
            pve.next_action_ms = epoch_now.saturating_add(PVE_RECHECK_MS);
        }
        return;
    }
    let mob_info = state.npc_world.npcs.get(&pending.target_npc_id).and_then(|n| {
        if n.dead {
            return None;
        }
        let s = state.hot_world.get_entity(pending.target_npc_id)?;
        if (s.flags & FLAG_ALIVE) == 0 || s.hp <= 0.0 {
            return None;
        }
        let (base_exp, base_sp, _) = npc_strong_type_rewards_and_max_hp(&n.template);
        Some((n.template.self_id, n.template.level, base_exp, base_sp))
    });
    let Some((mob_self_id, mob_level, mob_exp, mob_sp)) = mob_info else {
        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
            pve.clear_target();
            pve.next_action_ms = epoch_now.saturating_add(PVE_RECHECK_MS);
        }
        return;
    };

    let modifier = if let (Some(mods), Some(target_terms)) = (
        state.sim.living.bot_visibility.view_damage_modifiers(bot_id),
        crate::game_server::damage_modifiers::target_hit_terms(state, pending.target_npc_id, wall_now),
    ) {
        crate::game_server::damage_modifiers::combined_damage_modifier(
            true,
            true,
            pending.trait_kind,
            cached.weapon_kind,
            false,
            PvpDamageKind::Magic,
            mods,
            &target_terms,
        )
    } else {
        1.0
    };
    let m_crit_rate = magic_critical_rate(
        cached.m_crit_rate_mul,
        cached.m_crit_rate_add,
        cached.wit,
        cached.weapon_kind.is_armed(),
    );
    // Layer 2 living-world cold-credit shortcut: armed hot-combat bots use spiritshots (blessed at Lv20+) without tracking ammo inventory.
    let use_spiritshot = cached.weapon_kind.is_armed();
    let use_blessed_sps = use_spiritshot && cached.level >= 20;
    let outcome = resolve_magic_skill_hit(
        &MagicSkillAttacker {
            level: cached.level,
            m_atk: cached.m_atk,
            m_crit_rate,
            spiritshot: use_spiritshot,
            blessed_spiritshot: use_blessed_sps,
        },
        &MagicSkillDefender {
            level: pending.target_level,
            m_def: pending.target_m_def,
        },
        pending.power,
        pending.magic_level,
        pending.level_depend,
        pending.rolls_magic,
        modifier,
        &mut state.npc_world.rng,
    );
    let launched_pkt = encode_magic_skill_launched(
        bot_id as i32,
        pending.skill_id as i32,
        pending.level,
        &[pending.target_npc_id as i32],
    );
    broadcast_bot_packet_in_state(state, bot_id, &launched_pkt, outbound);

    if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
        pve.pending_skill = None;
    }

    let dmg = outcome.damage.max(1);
    let is_companion = state
        .sim
        .living
        .by_id
        .get(&bot_id)
        .and_then(|&i| state.sim.living.bots.get(i))
        .is_some_and(|b| b.activity == "party_companion");
    let reward_owner = if is_companion {
        let owner = companion_reward_owner(state, bot_id, pending.target_npc_id);
        crate::game_server::combat::apply_damage_to_npc_from_party_companion(
            world_data,
            store,
            state,
            entity,
            pending.target_npc_id,
            dmg,
            wall_now,
            outbound,
            owner,
        );
        owner
    } else {
        crate::game_server::combat::apply_damage_to_npc_from_bot(
            world_data,
            store,
            state,
            entity,
            pending.target_npc_id,
            dmg,
            wall_now,
            outbound,
        );
        None
    };
    let mob_died = state
        .npc_world
        .npcs
        .get(&pending.target_npc_id)
        .is_none_or(|n| n.dead);
    if mob_died {
        if is_companion && reward_owner.is_some() {
            if let Some(&bidx) = state.sim.living.by_id.get(&bot_id) {
                state.sim.living.bots[bidx].kills =
                    state.sim.living.bots[bidx].kills.saturating_add(1);
            }
        } else {
            award_bot_mob_kill(world_data, state, bot_id, mob_self_id, mob_exp, mob_sp, mob_level, epoch_now);
        }
        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
            pve.clear_target();
            pve.next_action_ms = epoch_now.saturating_add(PVE_POST_KILL_DELAY_MS);
        }
    }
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
    if state.char_to_conn.is_empty() || state.sim.living.bot_visibility.tracked_is_empty() {
        return;
    }

    let bot_ids = state.sim.living.bot_visibility.take_sorted_tracked_ids_buf();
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
    if state.char_to_conn.contains_key(&bot_id) {
        state.sim.living.bot_visibility.pve.remove(&bot_id);
        return;
    }
    if state.sim.living.bot_visibility.is_retaliating(bot_id) {
        let owns_move_leg = state
            .sim
            .living
            .bot_visibility
            .pve
            .get(&bot_id)
            .is_some_and(|p| p.last_move_target.is_some());
        if owns_move_leg {
            if let Some(&idx) = state.sim.living.by_id.get(&bot_id) {
                let (bx, by, bz, bot_dead) = {
                    let bot = &state.sim.living.bots[idx];
                    (bot.loc_x, bot.loc_y, bot.loc_z, bot.dead)
                };
                let head = state.sim.living.bot_visibility.tracked_head(bot_id);
                let alive = !bot_dead
                    && u32::try_from(bot_id)
                        .ok()
                        .and_then(|e| state.hot_world.get_entity(e))
                        .is_none_or(|e| (e.flags & FLAG_ALIVE) != 0);
                clear_bot_leg_and_stop(state, bot_id, bx, by, bz, head, epoch_now, alive, outbound);
            } else {
                state.sim.living.bot_visibility.take_tracked_target(bot_id);
            }
        }
        state.sim.living.bot_visibility.pve.remove(&bot_id);
        return;
    }
    let Some(&idx) = state.sim.living.by_id.get(&bot_id) else {
        state.sim.living.bot_visibility.pve.remove(&bot_id);
        return;
    };
    let (bot_loc, bot_dead, is_eligible, is_companion) = {
        let bot = &state.sim.living.bots[idx];
        let companion = bot.activity == "party_companion";
        let eligible = !bot.dead
            && (bot.activity == "hunting" || companion)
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
            bot.dead,
            eligible,
            companion,
        )
    };
    if !is_eligible {
        let owns_move_leg = state
            .sim
            .living
            .bot_visibility
            .pve
            .get(&bot_id)
            .is_some_and(|p| p.last_move_target.is_some());
        if owns_move_leg {
            let head = state.sim.living.bot_visibility.tracked_head(bot_id);
            let alive = !bot_dead
                && u32::try_from(bot_id)
                    .ok()
                    .and_then(|e| state.hot_world.get_entity(e))
                    .is_none_or(|e| (e.flags & FLAG_ALIVE) != 0);
            clear_bot_leg_and_stop(
                state,
                bot_id,
                bot_loc.loc_x,
                bot_loc.loc_y,
                bot_loc.loc_z,
                head,
                epoch_now,
                alive,
                outbound,
            );
        }
        state.sim.living.bot_visibility.pve.remove(&bot_id);
        return;
    }
    let Some(entity) = u32::try_from(bot_id).ok() else {
        return;
    };
    let Some(bot_snap) = state.hot_world.get_entity(entity) else {
        return;
    };
    if (bot_snap.flags & FLAG_ALIVE) == 0 {
        let head = state.sim.living.bot_visibility.tracked_head(bot_id);
        clear_bot_leg_and_stop(
            state,
            bot_id,
            bot_loc.loc_x,
            bot_loc.loc_y,
            bot_loc.loc_z,
            head,
            epoch_now,
            false,
            outbound,
        );
        state.sim.living.bot_visibility.pve.remove(&bot_id);
        return;
    }
    let Some(cached) = state.sim.living.bot_visibility.view_pve_snapshot(bot_id) else {
        return;
    };

    // Resolve in-flight party support cast (heal / buff / song / dance) even inside peace zones.
    let pending_support = state
        .sim
        .living
        .bot_visibility
        .pve
        .get(&bot_id)
        .and_then(|p| p.pending_support.clone());
    if let Some(pending) = pending_support {
        if epoch_now < pending.land_at_ms {
            return;
        }
        resolve_bot_pending_support(world_data, store, state, bot_id, pending, wall_now, outbound);
        return;
    }

    // Party companions heal, buff, dance, and sing even inside peace zones
    // (before offensive PvE gating and before resting).
    if is_companion
        && tick_party_companion_support(
            state, bot_id, idx, &cached, bot_snap, epoch_now, wall_now, outbound,
        )
    {
        return;
    }

    // Never initiate PvE inside peace zones.
    if world_data.zones.is_in_peace_zone(
        f64::from(bot_snap.x),
        f64::from(bot_snap.y),
        Some(bot_snap.z.round() as i32),
    ) {
        let owns_move_leg = state
            .sim
            .living
            .bot_visibility
            .pve
            .get(&bot_id)
            .is_some_and(|p| p.last_move_target.is_some());
        if owns_move_leg {
            let head = state.sim.living.bot_visibility.tracked_head(bot_id);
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
        }
        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
            pve.clear_target_and_rest();
        }
        return;
    }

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
                pve.clear_target_and_rest();
            }
            return;
        };
        if distance_2d(f64::from(bot_snap.x), f64::from(bot_snap.y), anchor.1, anchor.2)
            > COMPANION_TETHER_DIST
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
                pve.clear_target_and_rest();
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
        pve_resting,
        pve_last_regen_ms,
        pve_last_regen_broadcast_ms,
        pve_target_npc_id,
        pve_next_action_ms,
        mut pve_stall_anchor_ms,
        mut pve_stall_elapsed_ms,
        mut pve_stall_anchor_xy,
        mut pve_route_empty,
        mut pve_next_path_ms,
        pve_last_move_step_ms,
        mut pve_last_move_target,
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
        (
            pve.pending_skill,
            pve.resting,
            pve.last_regen_ms,
            pve.last_regen_broadcast_ms,
            pve.target_npc_id,
            pve.next_action_ms,
            pve.stall_anchor_ms,
            pve.stall_elapsed_ms,
            pve.stall_anchor_xy,
            pve.route_cursor >= pve.route.len(),
            pve.next_path_ms,
            pve.last_move_step_ms,
            pve.last_move_target,
            pve.last_straight_check_ms,
            pve.last_straight_dest,
            pve.last_straight_clear,
            pve.last_engage_check_ms,
        )
    };

    // 1. Resolve in-flight magic skill launch if due.
    if let Some(pending) = pve_pending {
        if epoch_now < pending.land_at_ms {
            return;
        }
        resolve_bot_pve_pending_skill(
            world_data,
            store,
            state,
            bot_id,
            entity,
            pending,
            &cached,
            epoch_now,
            wall_now,
            outbound,
        );
        return;
    }

    // 2. Rest / recovery check using `l2-bot-ai-core::combat_policy`.
    let is_mage = bot_is_mage_like(&cached);
    let hp_now = f64::from(bot_snap.hp);
    let max_hp = f64::from(bot_snap.max_hp).max(1.0);
    let mp_now = f64::from(bot_snap.mp);
    let max_mp = f64::from(bot_snap.max_mp).max(1.0);
    let attacked_now = pve_target_npc_id.is_some_and(|tid| {
        state
            .npc_world
            .npcs
            .get(&tid)
            .is_some_and(|n| !n.dead && n.combat.is_some_and(|c| c.target_id == entity))
    });
    let interrupt_rest_for_party = if let Some((_, lx, ly, _, _)) = companion_anchor {
        let dist_to_leader = distance_2d(f64::from(bot_snap.x), f64::from(bot_snap.y), lx, ly);
        let has_party_mob = pve_resting
            && party_huntable_target(
                world_data,
                state,
                bot_id,
                entity,
                f64::from(bot_snap.x),
                f64::from(bot_snap.y),
                f64::from(bot_snap.z),
                Some((lx, ly)),
                None,
                epoch_now,
            )
            .is_some();
        should_interrupt_rest_for_party(dist_to_leader, COMPANION_TETHER_DIST, has_party_mob, false)
    } else {
        false
    };
    if pve_resting && interrupt_rest_for_party {
        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
            pve.resting = false;
        }
    } else if pve_resting && !attacked_now {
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
        let new_hp = (hp_now + max_hp * PVE_REST_HP_REGEN_FRAC_PER_S * dt_sec).min(max_hp);
        let new_mp = (mp_now + max_mp * PVE_REST_MP_REGEN_FRAC_PER_S * dt_sec).min(max_mp);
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
        let done = rest_over(
            new_hp, new_mp, max_hp, max_mp, is_mage, false, false, 1.0, false, 0.5, false, false, 0.0,
            0.0,
        );
        let vitals_changed = new_hp.round() as i32 != hp_now.round() as i32
            || new_mp.round() as i32 != mp_now.round() as i32;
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
                pve.last_regen_broadcast_ms = epoch_now;
            }
            if done {
                pve.resting = false;
            }
        }
        return;
    }
    if !attacked_now
        && !interrupt_rest_for_party
        && rest_below_lines(
            hp_now / max_hp,
            mp_now / max_mp,
            false,
            false,
            is_mage,
            false,
            false,
            1.0,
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
        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
            pve.clear_target();
            pve.resting = true;
            pve.last_regen_ms = epoch_now;
            pve.last_regen_broadcast_ms = epoch_now;
        }
        return;
    }

    // 3. Validate current target or acquire a real spawned monster nearby.
    let bx = f64::from(bot_snap.x);
    let by = f64::from(bot_snap.y);
    let bz = f64::from(bot_snap.z);
    let mut pivot_target: Option<u32> = None;
    let reuse_engage_check = companion_anchor.is_none()
        && epoch_now < pve_next_action_ms
        && pve_last_engage_check_ms > 0
        && epoch_now.saturating_sub(pve_last_engage_check_ms) < PVE_ENGAGE_RECHECK_MS;
    let current_target_ok = pve_target_npc_id.filter(|&tid| {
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
        let ok = is_huntable_mob(world_data, state, entity, tid)
            && state.hot_world.get_entity(tid).is_some_and(|s| {
                distance_2d(bx, by, f64::from(s.x), f64::from(s.y)) <= PVE_MAX_TARGET_DIST
            });
        if !ok {
            return false;
        }
        // Only pivot away from a valid current target when a human party member
        // actively engages another huntable, non-blacklisted, in-range mob.
        if let Some((_, lx, ly, _, _)) = companion_anchor {
            if !mob_engaged_by_party_human(state, tid, bot_id) {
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
            let picked = match pivot_target {
                Some(better) => Some(better),
                None => {
                    if epoch_now < pve_next_action_ms {
                        return;
                    }
                    if budget.scans_remaining == 0 {
                        budget.deferred = true;
                        return;
                    }
                    budget.scans_remaining -= 1;
                    select_mob_target(
                        world_data,
                        state,
                        bot_id,
                        entity,
                        bot_loc,
                        &cached,
                        epoch_now,
                        companion_anchor,
                    )
                }
            };
            let Some(picked) = picked else {
                if pve_last_move_target.is_some() {
                    let head = state.sim.living.bot_visibility.tracked_head(bot_id);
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
                }
                if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                    pve.clear_target();
                    pve.next_action_ms = epoch_now.saturating_add(PVE_RECHECK_MS);
                }
                return;
            };
            // Preserve route, last_move_target, and stall timers when re-picking
            // the same mob; refresh local snapshots atomically on a real switch.
            if pve_target_npc_id != Some(picked) {
                if pve_last_move_target.is_some() {
                    let head = state.sim.living.bot_visibility.tracked_head(bot_id);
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
                }
                if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                    pve.clear_target();
                    pve.target_npc_id = Some(picked);
                    pve.next_path_ms = 0;
                    pve.stall_anchor_ms = epoch_now;
                    pve.stall_elapsed_ms = 0;
                    pve.stall_anchor_xy = (bot_loc.loc_x, bot_loc.loc_y);
                    pve.last_move_step_ms = epoch_now;
                }
                pve_route_empty = true;
                pve_next_path_ms = 0;
                pve_last_move_target = None;
                pve_stall_anchor_ms = epoch_now;
                pve_stall_elapsed_ms = 0;
                pve_stall_anchor_xy = (bot_loc.loc_x, bot_loc.loc_y);
            }
            picked
        }
    };

    let Some(mob_snap) = state.hot_world.get_entity(target_npc_id) else {
        return;
    };
    let Some((mob_self_id, mob_level, mob_exp, mob_sp, mob_p_def, mob_m_def, mob_evasion, mob_dex, mob_radius, mob_max_hp, mob_head)) =
        state.npc_world.npcs.get(&target_npc_id).map(|n| {
            let (base_exp, base_sp, effective_max_hp) =
                npc_strong_type_rewards_and_max_hp(&n.template);
            (
                n.template.self_id,
                n.template.level,
                base_exp,
                base_sp,
                n.template.p_def,
                n.template.m_def,
                n.template.evasion,
                n.template.base_dex,
                n.template.radius,
                effective_max_hp,
                n.head,
            )
        })
    else {
        return;
    };
    let tx = f64::from(mob_snap.x);
    let ty = f64::from(mob_snap.y);
    let tz = f64::from(mob_snap.z);
    let dist = distance_2d(bx, by, tx, ty);

    // Determine effective engage range (magic / bow / melee).
    let usable_magic_skill = cached.skill.filter(|s| s.magic && mp_now >= s.mp_cost);
    let is_bow = cached.weapon_kind.is_bow();
    let engage_range = if let Some(skill) = usable_magic_skill {
        skill.range.clamp(350.0, 600.0)
    } else if is_bow {
        cached.attack_range.clamp(350.0, 500.0)
    } else {
        cached.radius + mob_radius + cached.attack_range.max(40.0)
    };
    let in_range = if usable_magic_skill.is_some() || is_bow {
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
    if !in_range {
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

        let stop_gap = (engage_range * 0.75).max(32.0);
        let dir_len = dist.max(1.0);
        let dest_x = (tx - (tx - bx) / dir_len * stop_gap).round() as i32;
        let dest_y = (ty - (ty - by) / dir_len * stop_gap).round() as i32;
        let dest_z = tz.round() as i32;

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
        let dt_sec = if pve_last_move_step_ms > 0 {
            ((epoch_now.saturating_sub(pve_last_move_step_ms)) as f64 / 1_000.0)
                .clamp(0.01, PVE_MAX_STEP_DT_SEC)
        } else {
            PVE_DEFAULT_STEP_DT_SEC
        };
        if cached.run_speed <= 0 {
            let head = state.sim.living.bot_visibility.tracked_head(bot_id);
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
            return;
        }
        let speed = f64::from(cached.run_speed);
        let prev_move = pve_last_move_target;
        let dist_to_prev = prev_move
            .map(|prev| distance_2d(bx, by, f64::from(prev.0), f64::from(prev.1)))
            .unwrap_or(f64::INFINITY);
        let reached_prev = prev_move.is_some_and(|prev| {
            prev != waypoint && dist_to_prev <= (speed * dt_sec).max(16.0)
        });
        let should_emit_move = match prev_move {
            None => true,
            Some(prev) => {
                (!straight_clear && prev != waypoint)
                    || reached_prev
                    || distance_2d(
                        f64::from(prev.0),
                        f64::from(prev.1),
                        f64::from(waypoint.0),
                        f64::from(waypoint.1),
                    ) >= PVE_MOVE_RETARGET_MIN_DIST
                    || (i64::from(waypoint.2) - i64::from(prev.2)).abs() >= 32
            }
        };
        let active_target = if should_emit_move {
            waypoint
        } else {
            prev_move.unwrap_or(waypoint)
        };
        let step_dist = distance_2d(bx, by, f64::from(active_target.0), f64::from(active_target.1));
        let step = (speed * dt_sec).min(step_dist);
        let nx = if step_dist > 0.0 {
            (bx + (f64::from(active_target.0) - bx) / step_dist * step).round() as i32
        } else {
            bot_loc.loc_x
        };
        let ny = if step_dist > 0.0 {
            (by + (f64::from(active_target.1) - by) / step_dist * step).round() as i32
        } else {
            bot_loc.loc_y
        };
        let nz = state
            .geodata
            .floor_z(nx, ny, bot_loc.loc_z)
            .unwrap_or(active_target.2);
        let rem_dist = distance_2d(
            f64::from(nx),
            f64::from(ny),
            f64::from(active_target.0),
            f64::from(active_target.1),
        );
        let run_ms = (rem_dist / speed * 1_000.0).ceil().clamp(1.0, i64::MAX as f64) as i64;
        let head = compute_l2_heading(
            f64::from(active_target.0) - bx,
            f64::from(active_target.1) - by,
            0,
        );

        if let Some(bot) = state.sim.living.bots.get_mut(idx) {
            bot.loc_x = nx;
            bot.loc_y = ny;
            bot.loc_z = nz;
            bot.target_x = active_target.0;
            bot.target_y = active_target.1;
            bot.target_z = active_target.2;
            bot.move_from = (nx, ny, nz);
            bot.move_started_ms = epoch_now as i64;
            bot.move_ends_ms = (epoch_now as i64).saturating_add(run_ms);
        }
        // Returns false only if entity despawned concurrently; bot state remains authoritative.
        let _ = state
            .hot_world
            .set_position(entity, nx as f32, ny as f32, nz as f32);
        state
            .aoi_grid
            .upsert(entity, f64::from(nx), f64::from(ny));
        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
            pve.last_move_step_ms = epoch_now;
            pve.last_move_target = Some(active_target);
        }
        if should_emit_move {
            // While already moving on the client, use the post-step server position
            // so retargeting never snaps backward by one step interval (`dt_sec * speed`).
            let (orig_x, orig_y, orig_z) = if prev_move.is_some() && dist_to_prev > 1.0 {
                (nx, ny, nz)
            } else {
                (f64_to_i32(bx), f64_to_i32(by), f64_to_i32(bz))
            };
            let move_pkt = encode_move_to_location(
                bot_id as i32,
                active_target.0,
                active_target.1,
                active_target.2,
                orig_x,
                orig_y,
                orig_z,
            );
            broadcast_bot_packet_in_state(state, bot_id, &move_pkt, outbound);
            state.sim.living.bot_visibility.set_tracked_pos_and_target(
                bot_id,
                (nx, ny, nz),
                Some(active_target),
                head,
            );
        } else {
            state
                .sim
                .living
                .bot_visibility
                .set_tracked_pos_and_head(bot_id, (nx, ny, nz), head);
        }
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
    if mob_has_human_player_engagement(state, target_npc_id, entity) {
        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
            pve.clear_target();
            pve.next_action_ms = epoch_now.saturating_add(PVE_RECHECK_MS);
        }
        return;
    }

    // Magic skill cast path (mages).
    if let Some(skill) = usable_magic_skill {
        if cached.weapon_kind.is_armed() {
            let shot_kind = if cached.level >= 20 {
                ShotKind::BlessedSpiritshot
            } else {
                ShotKind::Spiritshot
            };
            emit_bot_shot_charge(
                state,
                bot_id,
                cached.weapon_grade_flag,
                shot_kind,
                bx,
                by,
                bz,
                outbound,
            );
        }
        let speed = f64::from(cached.cast_spd.max(150));
        let hit_time = calc_skill_hit_time(
            skill.base_hit_time,
            speed,
            true,
            cached.weapon_kind.is_armed(),
            skill.static_hit_time,
        );
        let reuse_ms =
            calc_skill_reuse_ms(skill.base_reuse, speed, skill.static_reuse, 1.0, 1.0);
        let hit_time_wire = js_num_to_wire_i32(hit_time);
        let reuse_wire = reuse_ms.min(i32::MAX as u64) as i32;
        let started_pkt = encode_skill_started(
            bot_id as i32,
            target_npc_id as i32,
            skill.skill_id as i32,
            skill.level,
            hit_time_wire,
            reuse_wire,
            f64_to_i32(bx),
            f64_to_i32(by),
            f64_to_i32(bz),
        );
        broadcast_bot_packet_in_state(state, bot_id, &started_pkt, outbound);
        let new_mp = (mp_now - calc_skill_mp_cost(skill.mp_cost, 1.0, 1.0)).max(0.0);
        if let Some(bot) = state.sim.living.bots.get_mut(idx) {
            bot.mp = new_mp.min(bot.max_mp);
        }
        // Returns false only if entity despawned concurrently; bot state remains authoritative.
        let _ = state.hot_world.set_vitals(
            entity,
            bot_snap.hp,
            bot_snap.max_hp,
            new_mp as f32,
            bot_snap.max_mp,
            bot_snap.cp,
            bot_snap.max_cp,
        );
        let status_pkt = build_vitals_status_update(
            entity as i32,
            hp_now,
            max_hp,
            new_mp,
            max_mp,
            f64::from(bot_snap.cp),
            f64::from(bot_snap.max_cp),
        );
        broadcast_bot_packet_in_state(state, bot_id, &status_pkt, outbound);
        let hit_time_ms = hit_time.round().max(1.0) as u64;
        let land_at_ms = epoch_now.saturating_add(hit_time_ms);
        let next_action_ms = land_at_ms.max(epoch_now.saturating_add(reuse_ms));
        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
            pve.pending_skill = Some(BotPvePendingSkill {
                target_npc_id,
                target_level: mob_level,
                target_m_def: mob_m_def,
                land_at_ms,
                skill_id: skill.skill_id,
                level: skill.level,
                trait_kind: skill.trait_kind,
                power: skill.power,
                magic_level: skill.magic_level,
                level_depend: skill.level_depend,
                rolls_magic: skill.rolls_magic,
            });
            pve.next_action_ms = next_action_ms;
        }
        return;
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
    // Layer 2 living-world cold-credit shortcut: armed hot-combat bots use soulshots without tracking ammo inventory.
    let use_soulshot = cached.weapon_kind.is_armed();
    if use_soulshot {
        emit_bot_shot_charge(
            state,
            bot_id,
            cached.weapon_grade_flag,
            ShotKind::Soulshot,
            bx,
            by,
            bz,
            outbound,
        );
    }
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
    let defender = MeleeDefender {
        p_def: mob_p_def.max(1.0),
        evasion: mob_evasion,
        shield_p_def: 0.0,
        shield_rate: 0.0,
        dex: mob_dex,
        max_hp: mob_max_hp.max(1.0),
        reflect_pct: 0.0,
    };
    let outcome = resolve_melee_hit(
        &attacker,
        &defender,
        pos_ctx,
        bz - tz,
        false,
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
    broadcast_bot_packet_in_state(state, bot_id, &atk_pkt, outbound);

    let reward_owner = if outcome.landed && outcome.damage > 0 {
        if is_companion {
            let owner = companion_reward_owner(state, bot_id, target_npc_id);
            crate::game_server::combat::apply_damage_to_npc_from_party_companion(
                world_data,
                store,
                state,
                entity,
                target_npc_id,
                outcome.damage,
                wall_now,
                outbound,
                owner,
            );
            owner
        } else {
            crate::game_server::combat::apply_damage_to_npc_from_bot(
                world_data,
                store,
                state,
                entity,
                target_npc_id,
                outcome.damage,
                wall_now,
                outbound,
            );
            None
        }
    } else {
        None
    };

    let mob_died = state
        .npc_world
        .npcs
        .get(&target_npc_id)
        .is_none_or(|n| n.dead);
    let cycle_ms = timing.cycle_ms.round().max(300.0) as u64;
    if mob_died {
        if is_companion && reward_owner.is_some() {
            if let Some(&bidx) = state.sim.living.by_id.get(&bot_id) {
                state.sim.living.bots[bidx].kills =
                    state.sim.living.bots[bidx].kills.saturating_add(1);
            }
        } else {
            award_bot_mob_kill(world_data, state, bot_id, mob_self_id, mob_exp, mob_sp, mob_level, epoch_now);
        }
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
        bot.max_mp = 200.0;
        bot.mp = 100.0;
        let view = super::super::bot_visibility::build_bot_view_no_store(&bot, &runtime.world_data);
        let idx = state.sim.living.bots.len();
        state.sim.living.by_id.insert(bot_id, idx);
        state.sim.living.bots.push(bot);
        let _ = state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: entity,
            flags: FLAG_ALIVE,
            hp: 100.0,
            max_hp: 500.0,
            mp: 100.0,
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

        award_bot_mob_kill(&runtime.world_data, &mut state, bot_id, 0, 1_000_000.0, 100, 1, 10_000);

        let bot_after = &state.sim.living.bots[idx];
        assert!(bot_after.level > old_level, "huge EXP kill must level up bot");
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

        award_bot_mob_kill(&runtime.world_data, &mut state, bot_id, 0, needed_exp, 500, 19, 10_000);

        let bot_after = state.sim.living.bots[idx].clone();
        assert_eq!(bot_after.level, 20, "bot must level from 19 to 20");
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
    fn solo_bot_yields_to_external_human_party_companion() {
        let (_temp, runtime) = super::super::super::teleport::tests::setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let human_id = 601i64;
        let companion_a = 2_000_601i64;
        let companion_b = 2_000_602i64;
        let solo_bot = 2_000_699i64;
        let bot_only_a = 2_000_701i64;
        let bot_only_b = 2_000_702i64;
        let mob_id = 1_000_610u32;

        state.char_to_conn.insert(human_id, 1);
        state.sim.parties.insert_test_party(
            human_id,
            0,
            &[
                (human_id, "Human"),
                (companion_a, "CompA"),
                (companion_b, "CompB"),
            ],
        );
        state.sim.parties.insert_test_party(
            bot_only_a,
            0,
            &[(bot_only_a, "BotOnlyA"), (bot_only_b, "BotOnlyB")],
        );

        // 1. Companion's active PvE target blocks external solo bot, not itself or party mate.
        state
            .sim
            .living
            .bot_visibility
            .pve
            .entry(companion_a)
            .or_default()
            .target_npc_id = Some(mob_id);
        assert!(mob_has_human_player_engagement(&state, mob_id, solo_bot as u32));
        assert!(!mob_has_human_player_engagement(&state, mob_id, companion_a as u32));
        assert!(!mob_has_human_player_engagement(&state, mob_id, companion_b as u32));

        // 2. Pending magic cast from companion also blocks external solo bot.
        state
            .sim
            .living
            .bot_visibility
            .pve
            .get_mut(&companion_a)
            .unwrap()
            .target_npc_id = None;
        assert!(!mob_has_human_player_engagement(&state, mob_id, solo_bot as u32));
        state
            .sim
            .living
            .bot_visibility
            .pve
            .get_mut(&companion_a)
            .unwrap()
            .pending_skill = Some(BotPvePendingSkill {
            target_npc_id: mob_id,
            target_level: 10,
            target_m_def: 50.0,
            land_at_ms: 2_000,
            skill_id: 1177,
            level: 1,
            trait_kind: DamageTrait::None,
            power: 10.0,
            magic_level: 10.0,
            level_depend: 0.0,
            rolls_magic: false,
        });
        assert!(mob_has_human_player_engagement(&state, mob_id, solo_bot as u32));
        assert!(!mob_has_human_player_engagement(&state, mob_id, companion_b as u32));
        state
            .sim
            .living
            .bot_visibility
            .pve
            .get_mut(&companion_a)
            .unwrap()
            .pending_skill = None;
        assert!(!mob_has_human_player_engagement(&state, mob_id, solo_bot as u32));

        // 3. Companion's damage contrib, hate, and mob aggro target block external solo bot.
        state
            .npc_world
            .npc_damage_contrib
            .entry(mob_id)
            .or_default()
            .insert(companion_a as u32, (25.0, 100.0));
        assert!(mob_has_human_player_engagement(&state, mob_id, solo_bot as u32));
        assert!(!mob_has_human_player_engagement(&state, mob_id, companion_b as u32));
        // Positive control: once the human goes offline, the companion no longer blocks solo bots.
        state.char_to_conn.remove(&human_id);
        assert!(!mob_has_human_player_engagement(&state, mob_id, solo_bot as u32));
        state.char_to_conn.insert(human_id, 1);
        state.npc_world.npc_damage_contrib.remove(&mob_id);
        assert!(!mob_has_human_player_engagement(&state, mob_id, solo_bot as u32));

        state
            .npc_world
            .npc_hate
            .entry(mob_id)
            .or_default()
            .push((companion_a.to_string(), 50.0));
        assert!(mob_has_human_player_engagement(&state, mob_id, solo_bot as u32));
        state.npc_world.npc_hate.remove(&mob_id);
        assert!(!mob_has_human_player_engagement(&state, mob_id, solo_bot as u32));

        // 4. Bot-only party member damage contrib does NOT block solo bots.
        state
            .npc_world
            .npc_damage_contrib
            .entry(mob_id)
            .or_default()
            .insert(bot_only_a as u32, (25.0, 100.0));
        assert!(!mob_has_human_player_engagement(&state, mob_id, solo_bot as u32));
        state.npc_world.npc_damage_contrib.remove(&mob_id);

        // 5. Mob actively targeting a human's party companion blocks external solo bot.
        let world_data = &runtime.world_data;
        let tmpl = Arc::clone(world_data.npc_templates.values().next().expect("npc template"));
        state.npc_world.npcs.insert(
            mob_id,
            crate::game_server::npc_world::NpcInstance {
                id: mob_id,
                template: tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: true,
                state_attack: true,
                show_summon_animation: false,
                combat: Some(crate::game_server::npc_world::NpcCombatState {
                    target_id: companion_a as u32,
                    combat_start_at_ms: 0,
                    combat_active_at_ms: 0,
                    swing_end_ms: 0,
                    pending_hit: None,
                    unreachable_since_ms: None,
                }),
                spoil: None,
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );
        assert!(mob_has_human_player_engagement(&state, mob_id, solo_bot as u32));
        assert!(!mob_has_human_player_engagement(&state, mob_id, companion_b as u32));
        state.npc_world.npcs.remove(&mob_id);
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
        award_bot_mob_kill(&runtime.world_data, &mut state, bot_id, 0, 1000.0, 100, 1, 10_000);
        let gain_low = state.sim.living.bots[idx].exp - exp_before_low;
        assert!(gain_low < 1000, "C4 level-gap penalty must reduce EXP from Lv1 mob vs Lv19 bot (got {gain_low})");

        // Promoting from Lv19 -> Lv20 updates bot.role to the inferred role for the new classId.
        let needed = (levels[19].saturating_sub(state.sim.living.bots[idx].exp as u64) + 500) as f64;
        award_bot_mob_kill(&runtime.world_data, &mut state, bot_id, 0, needed, 500, 19, 10_500);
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
        award_bot_mob_kill(&runtime.world_data, &mut state, bot_id, 0, exp_1x, sp_1x, tmpl_1x.level, 10_000);
        let gain_exp_1x = state.sim.living.bots[idx].exp - exp_before_1x;
        let gain_sp_1x = state.sim.living.bots[idx].sp - sp_before_1x;

        let exp_before_6x = state.sim.living.bots[idx].exp;
        let sp_before_6x = state.sim.living.bots[idx].sp;
        award_bot_mob_kill(&runtime.world_data, &mut state, bot_id, 0, exp_6x, sp_6x, tmpl_6x.level, 10_500);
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

        // Spawn a real huntable monster template from world_data outside peace zones.
        let monster_tmpl = runtime
            .world_data
            .npc_templates
            .values()
            .find(|t| {
                t.kind == "Monster"
                    && t.is_attackable()
                    && t.is_killable()
                    && !t.raid_boss
                    && !is_town_guard(&t.kind, &t.name, None)
            })
            .cloned()
            .expect("real Monster template in world_data");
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
        state.npc_world.npcs.insert(mob_id, mk_npc(mob_id, monster_tmpl));
        state.npc_world.npcs.insert(guard_id, mk_npc(guard_id, guard_tmpl));
        let _ = state.hot_world.upsert_entity(mk_spec(mob_id, bx as f32 + 120.0, by as f32, bz as f32));
        let _ = state.hot_world.upsert_entity(mk_spec(guard_id, bx as f32 + 100.0, by as f32, bz as f32));
        let leader_xy = Some((bx, by));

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
            class_id: 0,
            level: 1,
            radius: 8.0,
            run_speed: 120,
            cast_spd: 300,
            p_atk: 20.0,
            p_atk_rnd: 0.1,
            m_atk: 20.0,
            p_def: 20.0,
            atk_spd: 300,
            accur: 30.0,
            crit_rate: 40.0,
            crit_damage_mul: 2.0,
            crit_damage_add: 0.0,
            m_crit_rate_mul: 1.0,
            m_crit_rate_add: 0.0,
            wit: 20,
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
    fn companion_healer_and_buffer_cast_once_and_never_spam_active_buffs() {
        let (_temp, runtime) = super::super::super::teleport::tests::setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let leader_char = {
            let mut st = runtime.store.lock().unwrap();
            st.ensure_account("headless_support_lead", "test").unwrap();
            st.create_character(crate::persistence::NewCharacterSpec {
                username: "headless_support_lead".to_string(),
                name: "HumanLead".to_string(),
                class_id: 1, // Human Fighter
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 40,
                hp: 300.0,
                max_hp: 1000.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 0.0,
                max_cp: 0.0,
                loc_x: 81_920,
                loc_y: 148_000,
                loc_z: -3_464,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .expect("create HumanLead")
        };
        let leader_id = leader_char.id;
        let mut leader_session = ConnSession::new([0u8; 8]);
        leader_session.phase = ConnPhase::InWorld;
        let (_, leader_view) = build_user_info_and_view_with_stats(&leader_char, &runtime.world_data, 0, true);
        leader_session.actor = Some(leader_view);
        state.char_to_conn.insert(leader_id, 1);
        state.sessions.insert(1, leader_session);

        // Spawn a Lv 40 Prophet (17) companion with real class-tree heals & buffs.
        let mut bot = super::super::living_world::make_bot(
            &runtime.world_data,
            &[],
            &runtime.store,
            802,
            "Giran",
            0,
            Some(17),
            10_000,
            803,
        )
        .expect("make_bot");
        let bot_id = bot.id;
        let bot_name = bot.name.clone();
        bot.class_id = 17;
        bot.level = 40;
        bot.activity = "party_companion".to_string();
        bot.phase = "hot".to_string();
        bot.dead = false;
        let (b_hp, b_mp, b_cp) = runtime.world_data.vitals_for(17, 40);
        bot.max_hp = b_hp;
        bot.hp = b_hp;
        bot.max_mp = b_mp;
        bot.mp = b_mp;
        bot.loc_x = 81_920;
        bot.loc_y = 148_000;
        bot.loc_z = -3_464;
        let view = super::super::bot_visibility::build_bot_view_no_store(&bot, &runtime.world_data);
        assert!(
            !view.support_skills.heals.is_empty(),
            "Lv40 Prophet must discover real heal skills from class lineage"
        );
        assert!(
            !view.support_skills.buffs.is_empty(),
            "Lv40 Prophet must discover real buff skills from class lineage"
        );
        let idx = state.sim.living.bots.len();
        state.sim.living.by_id.insert(bot_id, idx);
        state.sim.living.bots.push(bot);
        state.sim.living.bot_visibility.insert_test_tracked(bot_id);
        state.sim.living.bot_visibility.insert_test_view(bot_id, view);
        state.sessions.get_mut(&1).unwrap().known_bots.insert(bot_id);

        let pid = state.sim.parties.insert_test_party(
            leader_id,
            0,
            &[(leader_id, "HumanLead"), (bot_id, &bot_name)],
        );
        state.sessions.get_mut(&1).unwrap().party_id = Some(pid);

        let spec = |id: u32, hp: f32, max_hp: f32, mp: f32, max_mp: f32, cp: f32| {
            l2_hot_world_core::EntitySpec {
                entity_id: id,
                flags: FLAG_ALIVE,
                hp,
                max_hp,
                mp,
                max_mp,
                cp,
                max_cp: cp,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: 81_920.0,
                y: 148_000.0,
                z: -3_464.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            }
        };
        let _ = state.hot_world.upsert_entity(spec(leader_id as u32, 300.0, 1000.0, 200.0, 200.0, 0.0));
        let _ = state.hot_world.upsert_entity(spec(bot_id as u32, b_hp as f32, b_hp as f32, b_mp as f32, b_mp as f32, b_cp as f32));

        // 1. Resting healer must wake up and heal the injured human leader (30% HP) even inside peace zone.
        let mut pve = BotPveState::default();
        pve.resting = true;
        state.sim.living.bot_visibility.pve.insert(bot_id, pve);
        let mut out = Vec::new();
        let mut budget = BotPveBudget::unlimited();
        tick_single_bot_pve(&runtime.world_data, &runtime.store, &mut state, bot_id, 50_000, 50_000, &mut out, &mut budget);
        assert!(
            !state.sim.living.bot_visibility.pve[&bot_id].resting,
            "Prophet companion must break resting to heal injured leader"
        );
        assert!(
            out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x48)),
            "heal cast must emit MagicSkillUse (0x48)"
        );
        let land_at = state.sim.living.bot_visibility.pve[&bot_id]
            .pending_support
            .as_ref()
            .expect("pending heal cast")
            .land_at_ms;
        out.clear();
        tick_single_bot_pve(&runtime.world_data, &runtime.store, &mut state, bot_id, land_at, land_at, &mut out, &mut budget);
        let healed_hp = state.hot_world.get_entity(leader_id as u32).unwrap().hp;
        assert!(healed_hp > 300.0, "leader HP must increase after heal lands ({healed_hp})");
        assert!(
            out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x76)),
            "heal landing must emit MagicSkillLaunched (0x76)"
        );
        assert!(
            out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x0e)),
            "heal landing must emit StatusUpdate (0x0e)"
        );

        // 2. Restore leader to full HP -> Prophet casts a real buff via effects.rs and emits AbnormalStatusUpdate.
        let _ = state.hot_world.set_vitals(leader_id as u32, 1000.0, 1000.0, 200.0, 200.0, 0.0, 0.0);
        out.clear();
        tick_single_bot_pve(&runtime.world_data, &runtime.store, &mut state, bot_id, land_at + 1_000, land_at + 1_000, &mut out, &mut budget);
        let buff_land = state.sim.living.bot_visibility.pve[&bot_id]
            .pending_support
            .as_ref()
            .expect("pending buff cast")
            .land_at_ms;
        let first_buff_id = state.sim.living.bot_visibility.pve[&bot_id]
            .pending_support
            .as_ref()
            .unwrap()
            .skill_id;
        out.clear();
        tick_single_bot_pve(&runtime.world_data, &runtime.store, &mut state, bot_id, buff_land, buff_land, &mut out, &mut budget);
        assert!(
            state.sessions[&1].effects.iter().any(|e| e.id == first_buff_id),
            "buff skill {first_buff_id} must apply real ActiveEffect onto human player"
        );
        assert!(
            out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x7f)),
            "buff landing must emit AbnormalStatusUpdate (0x7f)"
        );

        // 3. Negative control: once buffed, the same buff must NOT be re-cast while active (no spam).
        let mp_after_first = state.hot_world.get_entity(bot_id as u32).unwrap().mp;
        let mut recasts = 0usize;
        for step in 1..=25u64 {
            let t = buff_land + step * 1_000;
            out.clear();
            tick_single_bot_pve(&runtime.world_data, &runtime.store, &mut state, bot_id, t, t, &mut out, &mut budget);
            if let Some(p) = state.sim.living.bot_visibility.pve[&bot_id].pending_support.as_ref() {
                if p.target_id == leader_id && p.skill_id == first_buff_id {
                    recasts += 1;
                }
            }
        }
        assert_eq!(recasts, 0, "Prophet must never spam-recast an already active buff onto the player");
        assert!(mp_after_first > 0.0);
    }

    #[test]
    fn clear_target_and_rest_breaks_companion_tether_deadlock() {
        let mut pve = BotPveState {
            target_npc_id: Some(77),
            resting: true,
            ..BotPveState::default()
        };
        assert!(pve.is_controlling());
        pve.clear_target();
        assert!(pve.resting, "clear_target alone leaves resting intact");
        pve.clear_target_and_rest();
        assert!(!pve.resting);
        assert!(!pve.is_controlling(), "clear_target_and_rest must release companion follow control");
    }

    #[test]
    fn activate_party_companion_preserves_errand_prompt_once() {
        let (_temp, runtime) = super::super::super::teleport::tests::setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let mut bot = super::super::living_world::make_bot(
            &runtime.world_data,
            &[],
            &runtime.store,
            855,
            "Giran",
            0,
            Some(0),
            10_000,
            856,
        )
        .expect("make_bot");
        let bot_id = bot.id;
        bot.activity = "shopping".to_string();
        bot.phase = "hot".to_string();
        let idx = state.sim.living.bots.len();
        state.sim.living.by_id.insert(bot_id, idx);
        state.sim.living.bots.push(bot);

        super::super::activate_party_companion(&mut state.sim.living, bot_id, 5_000);
        assert_eq!(state.sim.living.bots[idx].activity, "party_companion");
        let ws: &mut WorldState = &mut state;
        let first = super::super::tick_party_companion_follow(
            &mut ws.sim.living,
            &mut ws.geodata,
            bot_id,
            5_100,
            100,
            0.0,
            0.0,
            0.0,
            20.0,
        )
        .expect("first follow outcome");
        assert!(
            first.prompt_errand,
            "shopping bot invited into player party must trigger one-time errand prompt"
        );
        let second = super::super::tick_party_companion_follow(
            &mut ws.sim.living,
            &mut ws.geodata,
            bot_id,
            5_200,
            100,
            0.0,
            0.0,
            0.0,
            20.0,
        )
        .expect("second follow outcome");
        assert!(
            !second.prompt_errand,
            "errand prompt must fire only once per join/errand transition"
        );
    }

    #[test]
    fn party_companion_shares_exp_without_double_solo_award() {
        let (_temp, runtime) = super::super::super::teleport::tests::setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let leader_char = {
            let mut st = runtime.store.lock().unwrap();
            st.ensure_account("headless_split_lead", "test").unwrap();
            st.create_character(crate::persistence::NewCharacterSpec {
                username: "headless_split_lead".to_string(),
                name: "SplitLead".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 10,
                hp: 300.0,
                max_hp: 300.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 0.0,
                max_cp: 0.0,
                loc_x: 120_000,
                loc_y: 120_000,
                loc_z: -3_000,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .expect("create SplitLead")
        };
        let leader_id = leader_char.id;
        let levels = &runtime.world_data.static_world.experience().levels;
        let start_exp = levels[9] as i64;
        {
            let mut st = runtime.store.lock().unwrap();
            st.record_experience(leader_id, 10, start_exp, 0, true).unwrap();
        }
        let leader_char = runtime.store.lock().unwrap().character_by_id(leader_id).unwrap();
        let mut leader_session = ConnSession::new([0u8; 8]);
        leader_session.phase = ConnPhase::InWorld;
        let (_, leader_view) = build_user_info_and_view_with_stats(&leader_char, &runtime.world_data, 0, true);
        leader_session.actor = Some(leader_view);
        state.char_to_conn.insert(leader_id, 1);
        state.sessions.insert(1, leader_session);

        let mut bot = super::super::living_world::make_bot(
            &runtime.world_data,
            &[],
            &runtime.store,
            902,
            "Giran",
            0,
            Some(0),
            10_000,
            903,
        )
        .expect("make_bot");
        let bot_id = bot.id;
        let bot_name = bot.name.clone();
        bot.level = 10;
        bot.exp = start_exp;
        bot.sp = 0;
        bot.activity = "party_companion".to_string();
        bot.phase = "hot".to_string();
        bot.dead = false;
        let idx = state.sim.living.bots.len();
        state.sim.living.by_id.insert(bot_id, idx);
        state.sim.living.bots.push(bot);
        state.sim.config.general.progression_preset = "x1".to_string();
        state.sim.config.general.exp_rate = 1.0;
        state.sim.config.general.sp_rate = 1.0;

        let pid = state.sim.parties.insert_test_party(
            leader_id,
            0,
            &[(leader_id, "SplitLead"), (bot_id, &bot_name)],
        );
        state.sessions.get_mut(&1).unwrap().party_id = Some(pid);

        let mob_tmpl = runtime
            .world_data
            .npc_templates
            .values()
            .find(|t| t.kind == "Monster" && t.is_attackable() && t.is_killable() && t.level == 10 && t.exp > 0.0)
            .cloned()
            .expect("Lv 10 Monster");
        let mut tmpl = mob_tmpl.as_ref().clone();
        tmpl.max_hp = 100.0;
        tmpl.exp = 10.0; // base_exp = 1000
        tmpl.sp = 100;
        tmpl.strong_type_max_hp_mul = 1.0;
        let mob_id = 1_000_910u32;
        let spec = |id: u32, flags: u32| l2_hot_world_core::EntitySpec {
            entity_id: id,
            flags,
            hp: 100.0,
            max_hp: 100.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: 120_000.0,
            y: 120_000.0,
            z: -3_000.0,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        };
        let _ = state.hot_world.upsert_entity(spec(leader_id as u32, FLAG_ALIVE));
        let _ = state.hot_world.upsert_entity(spec(bot_id as u32, FLAG_ALIVE | l2_hot_world_core::FLAG_BOT));
        let _ = state.hot_world.upsert_entity(spec(mob_id, FLAG_ALIVE | l2_hot_world_core::FLAG_NPC));
        state.npc_world.npcs.insert(
            mob_id,
            crate::game_server::npc_world::NpcInstance {
                id: mob_id,
                template: std::sync::Arc::new(tmpl),
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 120_000,
                home_y: 120_000,
                home_z: -3_000,
            },
        );
        let human_exp_before = runtime.store.lock().unwrap().character_by_id(leader_id).unwrap().exp;

        // Kill via party_companion pipeline -> party_rewards splits 1000 * 1.30 = 1300 evenly (650 each!).
        let mut out = Vec::new();
        let owner = companion_reward_owner(&state, bot_id, mob_id);
        assert_eq!(owner, Some(leader_id as u32));
        crate::game_server::combat::apply_damage_to_npc_from_party_companion(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            bot_id as u32,
            mob_id,
            500,
            10_000,
            &mut out,
            owner,
        );
        let human_exp_after = runtime.store.lock().unwrap().character_by_id(leader_id).unwrap().exp;
        let human_gain = human_exp_after - human_exp_before;
        let bot_gain = state.sim.living.bots[idx].exp - start_exp;
        let expected_each = 650i64; // 1000 base * 1.30 two-member bonus / 2
        assert_eq!(
            human_gain, expected_each,
            "human must receive exact 2-member party EXP share ({expected_each}), got {human_gain}"
        );
        assert_eq!(
            bot_gain, expected_each,
            "companion bot must receive exact 2-member party EXP share ({expected_each}), got {bot_gain}"
        );
        assert_eq!(
            state.sim.living.bots[idx].sp, 65,
            "companion bot must receive exact 2-member party SP share (65)"
        );
    }

    #[test]
    fn single_target_support_buff_drops_when_target_dies_mid_cast() {
        let (_temp, runtime) = super::super::super::teleport::tests::setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let leader_char = {
            let mut st = runtime.store.lock().unwrap();
            st.ensure_account("headless_dead_midcast", "test").unwrap();
            st.create_character(crate::persistence::NewCharacterSpec {
                username: "headless_dead_midcast".to_string(),
                name: "DeadMidcast".to_string(),
                class_id: 1,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 20,
                hp: 500.0,
                max_hp: 500.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 0.0,
                max_cp: 0.0,
                loc_x: 81_920,
                loc_y: 148_000,
                loc_z: -3_464,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .expect("create DeadMidcast")
        };
        let leader_id = leader_char.id;
        let mut leader_session = ConnSession::new([0u8; 8]);
        leader_session.phase = ConnPhase::InWorld;
        let (_, leader_view) = build_user_info_and_view_with_stats(&leader_char, &runtime.world_data, 0, true);
        leader_session.actor = Some(leader_view);
        state.char_to_conn.insert(leader_id, 1);
        state.sessions.insert(1, leader_session);

        let mut caster = super::super::living_world::make_bot(
            &runtime.world_data,
            &[],
            &runtime.store,
            871,
            "Giran",
            0,
            Some(17),
            10_000,
            872,
        )
        .expect("make caster");
        let caster_id = caster.id;
        let caster_name = caster.name.clone();
        caster.activity = "party_companion".to_string();
        caster.phase = "hot".to_string();
        caster.dead = false;
        let mut ally = super::super::living_world::make_bot(
            &runtime.world_data,
            &[],
            &runtime.store,
            873,
            "Giran",
            0,
            Some(0),
            10_000,
            874,
        )
        .expect("make ally");
        let ally_id = ally.id;
        let ally_name = ally.name.clone();
        ally.activity = "party_companion".to_string();
        ally.phase = "hot".to_string();
        ally.dead = true;
        let c_idx = state.sim.living.bots.len();
        state.sim.living.by_id.insert(caster_id, c_idx);
        state.sim.living.bots.push(caster);
        let a_idx = state.sim.living.bots.len();
        state.sim.living.by_id.insert(ally_id, a_idx);
        state.sim.living.bots.push(ally);
        state.sim.living.bot_visibility.insert_test_tracked(caster_id);
        state.sessions.get_mut(&1).unwrap().known_bots.insert(caster_id);

        let pid = state.sim.parties.insert_test_party(
            leader_id,
            0,
            &[
                (leader_id, "DeadMidcast"),
                (caster_id, &caster_name),
                (ally_id, &ally_name),
            ],
        );
        state.sessions.get_mut(&1).unwrap().party_id = Some(pid);

        let spec = |id: u32, flags: u32| l2_hot_world_core::EntitySpec {
            entity_id: id,
            flags,
            hp: if (flags & FLAG_ALIVE) != 0 { 500.0 } else { 0.0 },
            max_hp: 500.0,
            mp: 200.0,
            max_mp: 200.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: 81_920.0,
            y: 148_000.0,
            z: -3_464.0,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        };
        let _ = state.hot_world.upsert_entity(spec(caster_id as u32, FLAG_ALIVE | l2_hot_world_core::FLAG_BOT));
        // Human leader and bot ally are both dead when the buff lands.
        let _ = state.hot_world.upsert_entity(spec(leader_id as u32, 0));
        let _ = state.hot_world.upsert_entity(spec(ally_id as u32, l2_hot_world_core::FLAG_BOT));

        let mk_pending = |target_id: i64| BotPendingSupport {
            target_id,
            is_heal: false,
            is_party: false,
            skill_id: 1068,
            level: 1,
            skill_type: "effect".to_string(),
            power: 0.0,
            mana_heal_percent: 0.0,
            effect: Some("might".to_string()),
            effect_type: "buff".to_string(),
            stack_family: Some("pAtk".to_string()),
            stack_order: 1.0,
            stat_keys: vec!["pAtkMul".to_string()],
            duration_ms: 1_200_000.0,
            range: 400.0,
            aura_radius: 0.0,
            land_at_ms: 10_000,
        };

        // Human target dead mid-cast: no 0x76, no 0x7f, no ActiveEffect.
        let mut out = Vec::new();
        resolve_bot_pending_support(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            caster_id,
            mk_pending(leader_id),
            10_000,
            &mut out,
        );
        assert!(
            state.sessions[&1].effects.is_empty(),
            "dead human player must not receive a buff landing mid-cast"
        );
        assert!(
            !out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && matches!(f[2], 0x76 | 0x7f))),
            "dead human target must not emit MagicSkillLaunched (0x76) or AbnormalStatusUpdate (0x7f)"
        );

        // Bot ally dead mid-cast: no 0x76 and companion_buffs must stay empty.
        out.clear();
        resolve_bot_pending_support(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            caster_id,
            mk_pending(ally_id),
            10_000,
            &mut out,
        );
        assert!(
            state.sim.living.bot_visibility.companion_buffs.get(&ally_id).is_none(),
            "dead bot ally must not repopulate companion_buffs"
        );
        assert!(
            !out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x76)),
            "dead bot target must not emit MagicSkillLaunched (0x76)"
        );
    }

    #[test]
    fn companion_buff_upsert_respects_stack_order_and_remaining_duration() {
        let mk = |id: f64, family: &str, order: f64, expires_at: f64| SupportEffectEntry {
            id,
            key: format!("skill_{id}"),
            category: Some(format!("skill_{id}")),
            effect_type: "buff".to_string(),
            stack_family: Some(family.to_string()),
            stack_order: order,
            level: order,
            toggle: false,
            expires_at,
            stat_keys: vec!["pAtkMul".to_string()],
        };

        let mut list = vec![mk(1068.0, "pAtk", 3.0, 20_000.0)];
        // Lower stack_order in same family is blocked and preserves existing buff.
        assert!(upsert_companion_buff_entry(&mut list, mk(1068.0, "pAtk", 1.0, 99_000.0), 10_000.0));
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].stack_order, 3.0);

        // Equal stack_order with shorter duration is blocked.
        assert!(upsert_companion_buff_entry(&mut list, mk(1388.0, "pAtk", 3.0, 15_000.0), 10_000.0));
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, 1068.0);

        // Equal stack_order with longer duration replaces.
        assert!(!upsert_companion_buff_entry(&mut list, mk(1388.0, "pAtk", 3.0, 30_000.0), 10_000.0));
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, 1388.0);
        assert_eq!(list[0].expires_at, 30_000.0);

        // Higher stack_order replaces even with shorter duration.
        assert!(!upsert_companion_buff_entry(&mut list, mk(1389.0, "pAtk", 4.0, 12_000.0), 10_000.0));
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, 1389.0);
    }

    #[test]
    fn release_party_companion_clears_pending_support() {
        let mut living = crate::game_server::bots::BotsRuntime::default();
        let bot_id = 9201;
        let mut pve = BotPveState::default();
        pve.pending_support = Some(BotPendingSupport {
            target_id: 1,
            is_heal: false,
            is_party: false,
            skill_id: 1068,
            level: 1,
            skill_type: "effect".to_string(),
            power: 0.0,
            mana_heal_percent: 0.0,
            effect: Some("might".to_string()),
            effect_type: "buff".to_string(),
            stack_family: Some("pAtk".to_string()),
            stack_order: 1.0,
            stat_keys: vec!["pAtkMul".to_string()],
            duration_ms: 1_200_000.0,
            range: 400.0,
            aura_radius: 0.0,
            land_at_ms: 10_000,
        });
        living.bot_visibility.pve.insert(bot_id, pve);
        crate::game_server::bots::release_party_companion(&mut living, bot_id, 1_000);
        assert!(
            living
                .bot_visibility
                .pve
                .get(&bot_id)
                .is_some_and(|p| p.pending_support.is_none()),
            "releasing a party companion must clear queued pending_support"
        );
    }

    #[test]
    fn target_switch_with_deferred_path_stops_old_leg_before_exit() {
        let (_temp, runtime) = super::super::super::teleport::tests::setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let (bx, by, bz) = (120_000, 120_000, -3_000);
        assert!(
            !runtime
                .world_data
                .zones
                .is_in_peace_zone(f64::from(bx), f64::from(by), Some(bz)),
            "precondition: test coordinates must be outside peace zone"
        );

        let rx = l2_geodata_core::region_x_of(bx);
        let ry = l2_geodata_core::region_y_of(by);
        assert_eq!(rx, l2_geodata_core::region_x_of(bx + 400));
        assert_eq!(ry, l2_geodata_core::region_y_of(by));
        let (geo_idx, geo_bytes) =
            crate::game_server::geodata::NativeGeodata::test_region_with_wall_block(
                bz as i16,
                (bz + 500) as i16,
                bx + 200,
                by,
            );
        state
            .geodata
            .register_test_region(rx, ry, geo_idx, geo_bytes)
            .expect("register wall region");
        let mob_b_pos = (bx + 400, by, bz);
        assert!(
            !state.geodata.can_walk_straight((bx, by, bz), mob_b_pos),
            "precondition: wall block must block straight-line approach to mob B"
        );

        let mut bot = super::super::living_world::make_bot(
            &runtime.world_data,
            &[],
            &runtime.store,
            89,
            "Giran",
            0,
            Some(20),
            10_000,
            78,
        )
        .expect("make_bot");
        let bot_id = bot.id;
        let entity = bot_id as u32;
        let mob_a_id = 1_000_991u32;
        let mob_a_dest = (bx - 600, by, bz);
        let mob_b_id = 1_000_992u32;
        let tracked_heading = 12_345i32;

        bot.dead = false;
        bot.phase = "hot".to_string();
        bot.activity = "hunting".to_string();
        bot.loc_x = bx;
        bot.loc_y = by;
        bot.loc_z = bz;
        bot.target_x = mob_a_dest.0;
        bot.target_y = mob_a_dest.1;
        bot.target_z = mob_a_dest.2;
        bot.route = vec![mob_a_dest];
        bot.move_from = (bx, by, bz);
        bot.move_started_ms = 20_000;
        bot.move_ends_ms = 25_000;
        bot.max_hp = 500.0;
        bot.hp = 500.0;
        bot.max_mp = 200.0;
        bot.mp = 200.0;
        let mut view =
            super::super::bot_visibility::build_bot_view_no_store(&bot, &runtime.world_data);
        view.view.run_speed = 120;
        let bot_idx = state.sim.living.bots.len();
        state.sim.living.by_id.insert(bot_id, bot_idx);
        state.sim.living.bots.push(bot);
        let _ = state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: entity,
            flags: FLAG_ALIVE | l2_hot_world_core::FLAG_BOT,
            hp: 500.0,
            max_hp: 500.0,
            mp: 200.0,
            max_mp: 200.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: bx as f32,
            y: by as f32,
            z: bz as f32,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.sim.living.bot_visibility.insert_test_view(bot_id, view);
        state.sim.living.bot_visibility.insert_test_tracked(bot_id);
        state.sim.living.bot_visibility.set_tracked_pos_and_target(
            bot_id,
            (bx, by, bz),
            Some(mob_a_dest),
            tracked_heading,
        );
        let mut pve = BotPveState::default();
        pve.target_npc_id = Some(mob_a_id);
        pve.last_move_target = Some(mob_a_dest);
        pve.route = vec![mob_a_dest];
        pve.route_cursor = 0;
        state.sim.living.bot_visibility.pve.insert(bot_id, pve);

        let monster_tmpl = runtime
            .world_data
            .npc_templates
            .values()
            .find(|t| {
                t.kind == "Monster"
                    && t.level >= 15
                    && t.level <= 25
                    && t.is_attackable()
                    && t.is_killable()
                    && !t.raid_boss
                    && !is_town_guard(&t.kind, &t.name, None)
            })
            .cloned()
            .expect("real Lv15-25 Monster template");
        state.npc_world.npcs.insert(
            mob_b_id,
            crate::game_server::npc_world::NpcInstance {
                id: mob_b_id,
                template: monster_tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: mob_b_pos.0,
                home_y: mob_b_pos.1,
                home_z: mob_b_pos.2,
            },
        );
        let _ = state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: mob_b_id,
            flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: 500.0,
            max_hp: 500.0,
            mp: 50.0,
            max_mp: 50.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: mob_b_pos.0 as f32,
            y: mob_b_pos.1 as f32,
            z: mob_b_pos.2 as f32,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state
            .aoi_grid
            .upsert(mob_b_id, f64::from(mob_b_pos.0), f64::from(mob_b_pos.1));

        let mut viewer = ConnSession::new([0u8; 8]);
        viewer.phase = ConnPhase::InWorld;
        viewer.known_bots.insert(bot_id);
        state.sessions.insert(1, viewer);

        // Tick 1: mob A is missing, bot switches to mob B, hits deferred path budget.
        let mut out_switch = Vec::new();
        let mut budget = BotPveBudget {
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
            &mut out_switch,
            &mut budget,
        );
        assert!(
            budget.deferred,
            "precondition: switch to walled mob B with paths_remaining=0 must defer"
        );
        assert_eq!(
            state.sim.living.bot_visibility.pve[&bot_id].target_npc_id,
            Some(mob_b_id),
            "precondition: bot must have switched from mob A to mob B"
        );

        let stop_pkts: Vec<Vec<u8>> = out_switch
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => {
                    let body = crate::game_server::unframe_body(frame).ok()?;
                    (body.first().copied() == Some(0x47)).then(|| body.to_vec())
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            stop_pkts.len(),
            1,
            "target switch A->B must emit StopMove (0x47) for mob A before clearing pve target"
        );
        assert_eq!(stop_pkts[0].len(), 32);
        assert_eq!(
            i32::from_le_bytes(stop_pkts[0][1..5].try_into().unwrap()),
            bot_id as i32
        );
        assert_eq!(
            i32::from_le_bytes(stop_pkts[0][5..9].try_into().unwrap()),
            bx
        );
        assert_eq!(
            i32::from_le_bytes(stop_pkts[0][9..13].try_into().unwrap()),
            by
        );
        assert_eq!(
            i32::from_le_bytes(stop_pkts[0][13..17].try_into().unwrap()),
            bz
        );
        assert_eq!(
            i32::from_le_bytes(stop_pkts[0][17..21].try_into().unwrap()),
            tracked_heading,
            "StopMove (0x47) must preserve tracked heading"
        );
        assert!(stop_pkts[0][21..].iter().all(|&b| b == 0));
        assert_eq!(
            state
                .sim
                .living
                .bot_visibility
                .tracked_last_target(bot_id),
            None,
            "target switch A->B must clear tracked.last_target"
        );
        {
            let bot = &state.sim.living.bots[bot_idx];
            assert_eq!(
                (bot.target_x, bot.target_y, bot.target_z),
                (bx, by, bz),
                "target switch A->B must reset bot.target to bot.loc"
            );
            assert!(bot.route.is_empty());
            assert!(bot.move_ends_ms <= bot.move_started_ms);
        }

        // Tick 2: mob B vanishes; exit leaves bot stationary with no stale mob-A leg.
        state.npc_world.npcs.remove(&mob_b_id);
        state.hot_world.remove_entity(mob_b_id);
        state.aoi_grid.remove(mob_b_id);
        let mut out_exit = Vec::new();
        let mut budget_exit = BotPveBudget {
            paths_remaining: 0,
            scans_remaining: 1,
            deferred: false,
        };
        tick_single_bot_pve(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            bot_id,
            21_000,
            21_000,
            &mut out_exit,
            &mut budget_exit,
        );
        assert_eq!(
            state.sim.living.bot_visibility.pve[&bot_id].target_npc_id,
            None
        );
        assert_eq!(
            state
                .sim
                .living
                .bot_visibility
                .tracked_last_target(bot_id),
            None
        );
        let bot = &state.sim.living.bots[bot_idx];
        assert_eq!((bot.target_x, bot.target_y, bot.target_z), (bx, by, bz));
        let move_after = out_exit
            .iter()
            .filter(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => crate::game_server::unframe_body(frame)
                    .ok()
                    .and_then(|b| b.first().copied())
                    == Some(0x01),
                _ => false,
            })
            .count();
        assert_eq!(move_after, 0);
    }
}
