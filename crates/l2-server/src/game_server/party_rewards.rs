//! Party-aware monster-kill EXP/SP distribution and party quest-credit helpers.
//!
//! Mirrors the pre-cutover `NpcDied` reward chain for parties:
//! `rewardParticipants` (living online party members within
//! `PARTY_REWARD_RADIUS` of the corpse) -> `MobExperience.rewards` with
//! `rewardLevel = max(participant levels, killer level)` ->
//! `PartyRewardMath.sharesForLevels` (squared-level weights, party bonus,
//! level cutoff) -> per-member `ExperienceReward` (round(share * expRate *
//! expMul), round(share * spRate), progression cap, persistence and packets).
//!
//! A killer without eligible party companions delegates to the solo pipeline
//! (`progression::grant_kill_experience`) so solo overhit/karma behaviour stays
//! in one place.

use l2_c4_protocol::game_responses::{encode_console_text, encode_social_action, ConsoleParam};
use l2_cold_world_core::rewards::{
    calc_acquired_exp, mob_experience_rewards, progression_preset_multiplier,
};
use l2_hot_combat_core::distance_2d;
use l2_hot_world_core::FLAG_ALIVE;
use l2_party_core::{
    scale_share, shares_for_levels, PARTY_QUEST_MAX_HEIGHT_DIFFERENCE, PARTY_REWARD_RADIUS,
};
use l2_progression_verified::resolve_exp_progression;

use super::*;

const CONSOLE_EARNED_EXP_AND_SP: i32 = 95;
const CONSOLE_LEVEL_UP: i32 = 96;
const SOCIAL_ACTION_LEVEL_UP: i32 = 15;

/// Resolves the player character that owns a lethal hit (direct player attack
/// or a summon's owner), plus its live session connection.
fn resolve_killer(state: &WorldState, attacker_id: u32) -> Option<(u64, i64)> {
    let attacker_char_id = i64::from(attacker_id);
    let owner_char_id = if state.char_to_conn.contains_key(&attacker_char_id) {
        attacker_char_id
    } else {
        state
            .npc_world
            .summons
            .get(&attacker_id)
            .map(|summon| summon.owner_char_id)?
    };
    let conn_id = *state.char_to_conn.get(&owner_char_id)?;
    let session = state.sessions.get(&conn_id)?;
    if session.phase != ConnPhase::InWorld {
        return None;
    }
    session.actor.as_ref()?;
    Some((conn_id, owner_char_id))
}

fn is_alive_in_world(state: &WorldState, char_id: i64) -> bool {
    state
        .hot_world
        .get_entity(char_id as u32)
        .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0)
}

/// Living online party members within the C4 kill-reward radius of the corpse.
/// `(conn_id, char_id, level)` in party roster order; a solo killer yields only
/// itself when alive and in range.
fn reward_participants(
    state: &WorldState,
    killer_char: i64,
    npc_id: u32,
) -> Vec<(u64, i64, i32)> {
    let candidate_members: Vec<i64> = match state.sim.parties.group_for_char(killer_char) {
        Some((_, group)) if group.roster.len() > 1 => group.roster.members().to_vec(),
        _ => vec![killer_char],
    };
    let Some(npc_snap) = state.hot_world.get_entity(npc_id) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(candidate_members.len());
    for member in candidate_members {
        let Some(&conn_id) = state.char_to_conn.get(&member) else {
            continue;
        };
        let Some(session) = state.sessions.get(&conn_id) else {
            continue;
        };
        if session.phase != ConnPhase::InWorld {
            continue;
        }
        let Some(actor) = session.actor.as_ref() else {
            continue;
        };
        if actor.char_id != member {
            continue;
        }
        let Some(snap) = state.hot_world.get_entity(member as u32) else {
            continue;
        };
        if (snap.flags & FLAG_ALIVE) == 0 {
            continue;
        }
        let distance = distance_2d(
            f64::from(snap.x),
            f64::from(snap.y),
            f64::from(npc_snap.x),
            f64::from(npc_snap.y),
        );
        if distance > PARTY_REWARD_RADIUS {
            continue;
        }
        out.push((conn_id, member, actor.level.max(1)));
    }
    out
}

/// Party members (excluding the killer) that should receive quest kill credit:
/// online, in world, alive, within the reward radius and within the C4 party
/// quest height difference (`|z - npc.z| <= 400`).
pub(super) fn party_quest_recipients(
    state: &WorldState,
    killer_char: i64,
    npc_id: u32,
) -> Vec<(u64, i64)> {
    let Some((_, group)) = state.sim.parties.group_for_char(killer_char) else {
        return Vec::new();
    };
    if group.roster.len() < 2 {
        return Vec::new();
    }
    let Some(npc_snap) = state.hot_world.get_entity(npc_id) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for &member in group.roster.members() {
        if member == killer_char {
            continue;
        }
        let Some(&conn_id) = state.char_to_conn.get(&member) else {
            continue;
        };
        let Some(session) = state.sessions.get(&conn_id) else {
            continue;
        };
        if session.phase != ConnPhase::InWorld {
            continue;
        }
        let Some(actor) = session.actor.as_ref() else {
            continue;
        };
        if actor.char_id != member {
            continue;
        }
        let Some(snap) = state.hot_world.get_entity(member as u32) else {
            continue;
        };
        if (snap.flags & FLAG_ALIVE) == 0 {
            continue;
        }
        let distance = distance_2d(
            f64::from(snap.x),
            f64::from(snap.y),
            f64::from(npc_snap.x),
            f64::from(npc_snap.y),
        );
        if distance > PARTY_REWARD_RADIUS {
            continue;
        }
        if (f64::from(snap.z) - f64::from(npc_snap.z)).abs()
            > PARTY_QUEST_MAX_HEIGHT_DIFFERENCE
        {
            continue;
        }
        out.push((conn_id, member));
    }
    out
}

/// Grants kill EXP/SP to the killer and its eligible party, or delegates to the
/// solo pipeline for a solo kill.
#[allow(clippy::too_many_arguments)]
pub(super) fn grant_party_kill_experience(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    attacker_id: u32,
    npc_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((killer_conn, killer_char)) = resolve_killer(state, attacker_id) else {
        return;
    };
    // A dead killer earns nothing for the whole party (JS `NpcDied` early return).
    if !is_alive_in_world(state, killer_char) {
        return;
    }
    let Some((npc_level, npc_exp, npc_sp, attackable)) = state.npc_world.npcs.get(&npc_id).map(|npc| {
        (
            npc.template.level,
            npc.template.exp,
            npc.template.sp,
            npc.template.is_attackable(),
        )
    }) else {
        return;
    };
    if !attackable {
        return;
    }
    let participants = reward_participants(state, killer_char, npc_id);
    if participants.is_empty() {
        return;
    }
    // Solo kill (no eligible party companions): delegate so the solo pipeline
    // (including overhit/karma hooks) stays the single source of truth.
    if participants.len() == 1 && participants[0].1 == killer_char {
        super::progression::grant_kill_experience(
            world_data,
            store,
            state,
            killer_char as u32,
            npc_id,
            now_ms,
            outbound,
        );
        return;
    }
    let killer_level = f64::from(
        state
            .sessions
            .get(&killer_conn)
            .and_then(|session| session.actor.as_ref().map(|actor| actor.level.max(1)))
            .unwrap_or(1),
    );
    let levels: Vec<f64> = participants
        .iter()
        .map(|(_, _, level)| f64::from(*level))
        .collect();
    let reward_level = levels
        .iter()
        .copied()
        .fold(killer_level, f64::max);
    let base_exp = calc_acquired_exp(npc_level, npc_exp);
    let base_sp = npc_sp as f64;
    let (gap_exp, gap_sp) = mob_experience_rewards(
        base_exp,
        base_sp,
        reward_level,
        f64::from(npc_level),
    );
    let shares = shares_for_levels(&levels, gap_exp, gap_sp);
    if shares.is_empty() {
        return;
    }
    let general = &state.sim.config.general;
    let preset = progression_preset_multiplier(&general.progression_preset);
    let exp_rate = preset * general.exp_rate;
    let sp_rate = preset * general.sp_rate;
    let cap = state.sim.config.effective_max_level().max(1);
    let thresholds = &world_data.static_world.experience().levels;

    for share in shares {
        let Some(&(member_conn, member_char, _member_level)) = participants.get(share.index) else {
            continue;
        };
        let Some(ch_before) =
            super::progression::load_actor_record_for_refresh(store, state, member_conn, member_char)
        else {
            continue;
        };
        let exp_mul = {
            let base_mods = state
                .sessions
                .get(&member_conn)
                .map(|session| super::effects::compute_modifiers(&session.effects, now_ms))
                .unwrap_or_default();
            let seated = state
                .sessions
                .get(&member_conn)
                .and_then(|session| session.actor.as_ref().map(|actor| actor.seated))
                .unwrap_or(false);
            super::stat_sources::resolve_stat_additions(world_data, &ch_before, &base_mods, seated)
                .additions
                .mods
                .exp_mul
        };
        let (granted_exp, granted_sp) = scale_share(
            share.exp,
            share.sp,
            exp_rate,
            sp_rate,
            exp_mul,
        );
        let progression = resolve_exp_progression(
            ch_before.exp.max(0) as u64,
            granted_exp.max(0) as u64,
            ch_before.level.max(1) as u32,
            cap,
            thresholds,
        );
        let total_exp = ch_before
            .exp
            .max(0)
            .max(i64::try_from(progression.total_exp).unwrap_or(i64::MAX));
        let total_sp = ch_before.sp.saturating_add(granted_sp);
        let new_level = ch_before
            .level
            .max(i32::try_from(progression.level).unwrap_or(ch_before.level));
        let level_up = new_level > ch_before.level;
        {
            let Ok(mut st) = store.lock() else {
                continue;
            };
            if st
                .record_experience(member_char, new_level, total_exp, total_sp, true)
                .is_err()
            {
                continue;
            }
        }
        let accepted_exp = total_exp.saturating_sub(ch_before.exp.max(0));
        let earned_pkt = encode_console_text(
            CONSOLE_EARNED_EXP_AND_SP,
            &[
                ConsoleParam::Int {
                    kind: 1,
                    value: bounded_i64_to_i32(accepted_exp),
                },
                ConsoleParam::Int {
                    kind: 1,
                    value: bounded_i64_to_i32(granted_sp),
                },
            ],
        );
        queue_send(&mut state.sessions, member_conn, &earned_pkt, outbound);

        if level_up {
            let skills = {
                let Ok(mut st) = store.lock() else {
                    continue;
                };
                super::progression::award_skills_for_class_and_level(
                    &mut st,
                    world_data,
                    member_char,
                    ch_before.class_id,
                    new_level,
                )
            };
            if let Some(session) = state.sessions.get_mut(&member_conn) {
                session.known_skills.clear();
                for &(self_id, level, passive) in &skills {
                    session.known_skills.insert(self_id, (level, passive));
                }
            }
            let Some(ch_after) =
                super::progression::load_actor_record_for_refresh(store, state, member_conn, member_char)
            else {
                continue;
            };
            let Some((ch_after, view, user_info_pkt, max_hp, max_mp, max_cp)) =
                super::progression::refresh_actor_after_progression_change(
                    world_data,
                    store,
                    state,
                    member_conn,
                    ch_after,
                    outbound,
                )
            else {
                continue;
            };
            let social = encode_social_action(member_char as i32, SOCIAL_ACTION_LEVEL_UP);
            broadcast_to_player_and_viewers(state, member_conn, &social, outbound);
            let level_up_pkt = encode_console_text(CONSOLE_LEVEL_UP, &[]);
            queue_send(&mut state.sessions, member_conn, &level_up_pkt, outbound);
            queue_send(&mut state.sessions, member_conn, &user_info_pkt, outbound);
            if let Ok(st) = store.lock() {
                super::progression::send_skills_and_shortcut_refresh(
                    &st,
                    state,
                    member_conn,
                    member_char,
                    &skills,
                    outbound,
                );
            }
            super::private_store::send_ex_storage_max_count(state, member_conn, outbound);
            super::progression::send_full_status_update(
                state,
                member_conn,
                &ch_after,
                &view,
                max_hp,
                max_hp,
                max_mp,
                max_mp,
                max_cp,
                max_cp,
                true,
                outbound,
            );
            continue;
        }

        // Non-level-up kill: same refresh order as the solo pipeline (95 ->
        // UserInfo -> full StatusUpdate).
        let Some(mut ch_after) =
            super::progression::load_actor_record_for_refresh(store, state, member_conn, member_char)
        else {
            continue;
        };
        if let Some(snap) = state.hot_world.get_entity(member_char as u32) {
            ch_after.hp = f64::from(snap.hp);
            ch_after.max_hp = f64::from(snap.max_hp);
            ch_after.mp = f64::from(snap.mp);
            ch_after.max_mp = f64::from(snap.max_mp);
            ch_after.cp = f64::from(snap.cp);
            ch_after.max_cp = f64::from(snap.max_cp);
        }
        let Some((user_info_pkt, view, max_hp, max_mp, max_cp)) =
            super::progression::build_actor_user_info_with_effects(
                state,
                member_conn,
                world_data,
                &ch_after,
                now_ms,
            )
        else {
            continue;
        };
        queue_send(&mut state.sessions, member_conn, &user_info_pkt, outbound);
        if let Some(session) = state.sessions.get_mut(&member_conn) {
            session.actor = Some(view.clone());
        }
        super::progression::send_full_status_update(
            state,
            member_conn,
            &ch_after,
            &view,
            ch_after.hp,
            max_hp,
            ch_after.mp,
            max_mp,
            ch_after.cp,
            max_cp,
            true,
            outbound,
        );
    }
}
