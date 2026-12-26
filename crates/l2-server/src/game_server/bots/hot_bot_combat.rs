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
use l2_bot_party_core::hunt_combat::{target_power_ratio, PowerRatioInput, TargetRole};
use l2_cold_world_core::rewards::mob_experience_rewards;
use l2_party_core::PARTY_REWARD_RADIUS;
use l2_c4_protocol::game_responses::{
    encode_attack, encode_magic_skill_launched, encode_move_to_location, encode_skill_started,
    encode_stop_move,
};
use l2_c4_protocol::wire::js_num_to_wire_i32;
use l2_hot_combat_core::{
    attack_times, calc_skill_hit_time, calc_skill_mp_cost, calc_skill_reuse_ms, distance_2d,
    is_within_range, magic_critical_rate, position_context, resolve_magic_skill_hit,
    resolve_melee_hit, DamageTrait, MagicSkillAttacker, MagicSkillDefender, MeleeAttacker,
    MeleeDefender, PvpDamageKind,
};
use l2_hot_world_core::aggro_rules::is_town_guard;
use l2_hot_world_core::FLAG_ALIVE;

use crate::data_loader::LoadedWorldData;
use crate::persistence::WorldStore;

use super::bot_visibility::{
    bot_store_state, broadcast_bot_packet_in_state, BotPveActorSnap,
};
use crate::game_server::*;

const PVE_SEARCH_RADIUS_PRIMARY: f64 = 1_400.0;
const PVE_SEARCH_RADIUS_FALLBACK: f64 = 2_200.0;
const PVE_MAX_TARGET_DIST: f64 = 2_400.0;
const PVE_MAX_RAYCAST_CANDIDATES: usize = 8;
const PVE_RECHECK_MS: u64 = 500;
const PVE_POST_KILL_DELAY_MS: u64 = 450;
const PVE_PATH_THROTTLE_MS: u64 = 600;
const PVE_STALL_WINDOW_MS: u64 = 2_500;
const PVE_STALL_MIN_DIST: f64 = 24.0;
const PVE_BLACKLIST_MS: u64 = 15_000;
const PVE_BLACKLIST_CAP: usize = 8;
const PVE_DEFAULT_STEP_DT_SEC: f64 = 0.05;
const PVE_MAX_STEP_DT_SEC: f64 = 0.25;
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

#[derive(Clone, Default)]
pub(super) struct BotPveState {
    pub target_npc_id: Option<u32>,
    next_action_ms: u64,
    pending_skill: Option<BotPvePendingSkill>,
    route: Vec<(i32, i32, i32)>,
    next_path_ms: u64,
    last_move_target: Option<(i32, i32, i32)>,
    last_move_step_ms: u64,
    stall_anchor_ms: u64,
    stall_elapsed_ms: u64,
    stall_anchor_xy: (i32, i32),
    pub resting: bool,
    last_regen_ms: u64,
    last_regen_broadcast_ms: u64,
    blacklist: Vec<(u32, u64)>,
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
        self.target_npc_id.is_some() || self.pending_skill.is_some() || self.resting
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

    fn clear_target(&mut self) {
        self.target_npc_id = None;
        self.pending_skill = None;
        self.route.clear();
        self.last_move_target = None;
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

fn party_human_leader_pos(state: &WorldState, bot_id: i64) -> Option<(i64, f64, f64, f64)> {
    let (_, group) = state.sim.parties.group_for_char(bot_id)?;
    let leader_id = group.roster.leader();
    if leader_id == bot_id || !state.char_to_conn.contains_key(&leader_id) {
        return None;
    }
    let entity = u32::try_from(leader_id).ok()?;
    let snap = state.hot_world.get_entity(entity)?;
    if (snap.flags & FLAG_ALIVE) == 0 {
        return None;
    }
    Some((leader_id, f64::from(snap.x), f64::from(snap.y), f64::from(snap.z)))
}

fn companion_reward_owner(state: &WorldState, bot_id: i64, npc_id: u32) -> Option<u32> {
    let (leader_id, lx, ly, lz) = party_human_leader_pos(state, bot_id)?;
    let npc_snap = state.hot_world.get_entity(npc_id)?;
    let dx = lx - f64::from(npc_snap.x);
    let dy = ly - f64::from(npc_snap.y);
    let dz = lz - f64::from(npc_snap.z);
    let dist_sq = dx * dx + dy * dy + dz * dz;
    if dist_sq.is_finite() && dist_sq < PARTY_REWARD_RADIUS * PARTY_REWARD_RADIUS {
        u32::try_from(leader_id).ok()
    } else {
        None
    }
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

fn mob_has_human_player_engagement(state: &WorldState, npc_id: u32, bot_entity: u32) -> bool {
    let bot_id = i64::from(bot_entity);
    let blocks_bot = |pid: i64| {
        pid != bot_id
            && state.char_to_conn.contains_key(&pid)
            && !is_same_party_member(state, bot_id, pid)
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
    companion_leader: Option<(i64, f64, f64, f64)>,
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
            let party_engaged = companion_leader.is_some()
                && mob_engaged_by_party_human(state, npc_id, bot_id);
            if let Some((_, lx, ly, _)) = companion_leader {
                let leader_dist = distance_2d(lx, ly, nx, ny);
                if !attacking_me && !party_engaged && leader_dist > COMPANION_ASSIST_RADIUS {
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
                npc_max_hp: npc.template.max_hp.max(1.0),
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

    let leveled_vitals = if new_level > bot.level {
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

fn emit_stop_move_if_moving(
    state: &mut WorldState,
    bot_id: i64,
    x: i32,
    y: i32,
    z: i32,
    head: i32,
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
    if should_emit {
        let pkt = encode_stop_move(bot_id as i32, x, y, z, head);
        broadcast_bot_packet_in_state(state, bot_id, &pkt, outbound);
    }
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
        Some((n.template.self_id, n.template.level, n.template.exp, n.template.sp))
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
    if is_companion {
        let reward_owner = companion_reward_owner(state, bot_id, pending.target_npc_id);
        crate::game_server::combat::apply_damage_to_npc_from_party_companion(
            world_data,
            store,
            state,
            entity,
            pending.target_npc_id,
            dmg,
            wall_now,
            outbound,
            reward_owner,
        );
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
    }
    let mob_died = state
        .npc_world
        .npcs
        .get(&pending.target_npc_id)
        .is_none_or(|n| n.dead);
    if mob_died {
        award_bot_mob_kill(world_data, state, bot_id, mob_self_id, mob_exp, mob_sp, mob_level, epoch_now);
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

    let bot_ids = state.sim.living.bot_visibility.tracked_bot_ids();
    for bot_id in bot_ids {
        tick_single_bot_pve(world_data, store, state, bot_id, epoch_now, wall_now, outbound);
    }
}

fn tick_single_bot_pve(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    bot_id: i64,
    epoch_now: u64,
    wall_now: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if state.char_to_conn.contains_key(&bot_id)
        || state.sim.living.bot_visibility.is_retaliating(bot_id)
    {
        state.sim.living.bot_visibility.pve.remove(&bot_id);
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
            eligible,
            companion,
        )
    };
    if !is_eligible {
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
        state.sim.living.bot_visibility.pve.remove(&bot_id);
        return;
    }
    let Some(cached) = state.sim.living.bot_visibility.view_pve_snapshot(bot_id) else {
        return;
    };

    // Never initiate PvE inside peace zones.
    if world_data.zones.is_in_peace_zone(
        f64::from(bot_snap.x),
        f64::from(bot_snap.y),
        Some(bot_snap.z.round() as i32),
    ) {
        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
            pve.clear_target();
        }
        return;
    }

    // Party companions stay tethered to their human leader so follow logic brings them back.
    let companion_leader = is_companion.then(|| party_human_leader_pos(state, bot_id)).flatten();
    if let Some((_, lx, ly, _)) = companion_leader {
        if distance_2d(f64::from(bot_snap.x), f64::from(bot_snap.y), lx, ly) > COMPANION_TETHER_DIST
        {
            if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                pve.clear_target();
            }
            return;
        }
    }

    // Copy only small scalar fields out of BotPveState (never clone route/blacklist Vecs).
    let (
        pve_pending,
        pve_resting,
        pve_last_regen_ms,
        pve_last_regen_broadcast_ms,
        pve_target_npc_id,
        pve_next_action_ms,
        pve_stall_anchor_ms,
        pve_stall_elapsed_ms,
        pve_stall_anchor_xy,
        pve_route_empty,
        pve_next_path_ms,
        pve_last_move_step_ms,
        pve_last_move_target,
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
            pve.route.is_empty(),
            pve.next_path_ms,
            pve.last_move_step_ms,
            pve.last_move_target,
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
    if pve_resting && !attacked_now {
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
    let current_target_ok = pve_target_npc_id.filter(|&tid| {
        let ok = is_huntable_mob(world_data, state, entity, tid)
            && state.hot_world.get_entity(tid).is_some_and(|s| {
                distance_2d(bx, by, f64::from(s.x), f64::from(s.y)) <= PVE_MAX_TARGET_DIST
            });
        if !ok {
            return false;
        }
        // If a companion is fighting a random mob while its leader engages a different mob, pivot to assist.
        if companion_leader.is_some() && !mob_engaged_by_party_human(state, tid, bot_id) {
            let leader_fighting_elsewhere = state.sessions.values().any(|s| {
                s.actor
                    .as_ref()
                    .is_some_and(|a| companion_leader.is_some_and(|(lid, _, _, _)| a.char_id == lid))
                    && (s.combat.auto_target_id.is_some_and(|t| t != tid)
                        || s.combat.repeat_target_id.is_some_and(|t| t != tid))
            });
            if leader_fighting_elsewhere {
                return false;
            }
        }
        true
    });
    let target_npc_id = match current_target_ok {
        Some(tid) => tid,
        None => {
            if epoch_now < pve_next_action_ms {
                return;
            }
            let Some(picked) = select_mob_target(
                world_data,
                state,
                bot_id,
                entity,
                bot_loc,
                &cached,
                epoch_now,
                companion_leader,
            ) else {
                if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                    pve.clear_target();
                    pve.next_action_ms = epoch_now.saturating_add(PVE_RECHECK_MS);
                }
                return;
            };
            if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                pve.clear_target();
                pve.target_npc_id = Some(picked);
                pve.stall_anchor_ms = epoch_now;
                pve.stall_elapsed_ms = 0;
                pve.stall_anchor_xy = (bot_loc.loc_x, bot_loc.loc_y);
                pve.last_move_step_ms = epoch_now;
            }
            picked
        }
    };

    let Some(mob_snap) = state.hot_world.get_entity(target_npc_id) else {
        return;
    };
    let Some((mob_self_id, mob_level, mob_exp, mob_sp, mob_p_def, mob_m_def, mob_evasion, mob_dex, mob_radius, mob_max_hp, mob_head)) =
        state.npc_world.npcs.get(&target_npc_id).map(|n| {
            (
                n.template.self_id,
                n.template.level,
                n.template.exp,
                n.template.sp,
                n.template.p_def,
                n.template.m_def,
                n.template.evasion,
                n.template.base_dex,
                n.template.radius,
                n.template.max_hp,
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

        let straight_clear = state.geodata.can_walk_straight(
            (bx.round() as i32, by.round() as i32, bz.round() as i32),
            (dest_x, dest_y, dest_z),
        );
        let waypoint = if straight_clear {
            if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                pve.route.clear();
            }
            (dest_x, dest_y, dest_z)
        } else {
            let need_repath = pve_route_empty && epoch_now >= pve_next_path_ms;
            if need_repath {
                let path = state.geodata.find_path(
                    (bot_loc.loc_x, bot_loc.loc_y, bot_loc.loc_z),
                    (dest_x, dest_y, dest_z),
                );
                match path {
                    Some(pts) if !pts.is_empty() => {
                        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                            pve.route = pts;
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
                            outbound,
                        );
                        if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                            pve.blacklist_npc(target_npc_id, epoch_now);
                            pve.clear_target();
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
                .and_then(|p| p.route.first().copied());
            match next_wp {
                Some(wp) => wp,
                None => return,
            }
        };

        let wp_dist = distance_2d(bx, by, f64::from(waypoint.0), f64::from(waypoint.1));
        if wp_dist <= 24.0 && !straight_clear {
            if let Some(pve) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                if !pve.route.is_empty() {
                    pve.route.remove(0);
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
        let speed = f64::from(cached.run_speed.max(90));
        let step = (speed * dt_sec).min(wp_dist);
        let nx = if wp_dist > 0.0 {
            (bx + (f64::from(waypoint.0) - bx) / wp_dist * step).round() as i32
        } else {
            bot_loc.loc_x
        };
        let ny = if wp_dist > 0.0 {
            (by + (f64::from(waypoint.1) - by) / wp_dist * step).round() as i32
        } else {
            bot_loc.loc_y
        };
        let nz = state
            .geodata
            .floor_z(nx, ny, bot_loc.loc_z)
            .unwrap_or(waypoint.2);
        let prev_move = pve_last_move_target;
        let head = compute_l2_heading(f64::from(waypoint.0) - bx, f64::from(waypoint.1) - by, 0);

        if let Some(bot) = state.sim.living.bots.get_mut(idx) {
            bot.loc_x = nx;
            bot.loc_y = ny;
            bot.loc_z = nz;
            bot.target_x = waypoint.0;
            bot.target_y = waypoint.1;
            bot.target_z = waypoint.2;
            bot.move_from = (nx, ny, nz);
            bot.move_started_ms = epoch_now as i64;
            bot.move_ends_ms = epoch_now as i64;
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
            pve.last_move_target = Some(waypoint);
        }
        if prev_move != Some(waypoint) {
            let move_pkt = encode_move_to_location(
                bot_id as i32,
                waypoint.0,
                waypoint.1,
                waypoint.2,
                f64_to_i32(bx),
                f64_to_i32(by),
                f64_to_i32(bz),
            );
            broadcast_bot_packet_in_state(state, bot_id, &move_pkt, outbound);
        }
        state
            .sim
            .living
            .bot_visibility
            .set_tracked_pos_and_target(bot_id, (nx, ny, nz), Some(waypoint), head);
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

    if outcome.landed && outcome.damage > 0 {
        if is_companion {
            let reward_owner = companion_reward_owner(state, bot_id, target_npc_id);
            crate::game_server::combat::apply_damage_to_npc_from_party_companion(
                world_data,
                store,
                state,
                entity,
                target_npc_id,
                outcome.damage,
                wall_now,
                outbound,
                reward_owner,
            );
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
        }
    }

    let mob_died = state
        .npc_world
        .npcs
        .get(&target_npc_id)
        .is_none_or(|n| n.dead);
    let cycle_ms = timing.cycle_ms.round().max(300.0) as u64;
    if mob_died {
        award_bot_mob_kill(world_data, state, bot_id, mob_self_id, mob_exp, mob_sp, mob_level, epoch_now);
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
            tick_single_bot_pve(&runtime.world_data, &runtime.store, &mut state, bot_id, t, t, &mut out);
        }
        assert!(out.is_empty(), "resting bot must not broadcast StatusUpdate at 20Hz inside 1s window");
        assert_eq!(
            state.sim.living.bot_visibility.pve[&bot_id].last_regen_broadcast_ms,
            10_000,
            "resting bot must not advance broadcast timestamp inside 1s window"
        );
        assert!(state.sim.living.bot_visibility.pve[&bot_id].resting);

        // Positive control: once >= 1s has elapsed and vitals changed, StatusUpdate (0x0e) is emitted to the viewer.
        tick_single_bot_pve(&runtime.world_data, &runtime.store, &mut state, bot_id, 11_100, 11_100, &mut out);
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
}
