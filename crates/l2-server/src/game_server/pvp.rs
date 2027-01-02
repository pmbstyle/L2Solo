//! C4 PvP/peace-zone runtime helpers: peace-zone refusal, PvP flag
//! marking/expiry, and bot-kill tally persistence.
//!
//! Pure rule decisions live in `l2_c4_rules_core::pvp` and
//! `l2_world_data::zones`; this module wires them into the hot world.

use std::sync::Arc;

use l2_c4_protocol::game_responses::encode_speak;
use l2_c4_rules_core::pvp::{
    check_peace_zone_red_targetability, flags_attacker, is_auto_attackable, kill_outcome,
    pvp_flag_expiry, pvp_flag_phase, tally_after_kill, AutoAttackableInput, KillOutcome,
    PVP_FLAG_MS,
};

use super::*;

/// C4 refusal text for attacking a player (or playable bot) inside a peace
/// zone (`AttackExec.handleUser` / `SkillExec.handleUser`).
pub(super) const PEACE_ZONE_ATTACK_TEXT: &str = "You cannot attack players in a peace zone.";

fn in_peace_zone(world_data: &LoadedWorldData, x: f64, y: f64, z: f64) -> bool {
    world_data.zones.is_in_peace_zone(x, y, Some(z.round() as i32))
}

/// Sends the C4 chat message `Response.speak(actor, {kind: 0, text})` (Say2
/// 0x4a) refusing an attack inside a peace zone.
fn send_peace_zone_refusal(
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let actor_name = state
        .sessions
        .get(&conn_id)
        .and_then(|session| session.actor.as_ref().map(|actor| actor.name.clone()))
        .unwrap_or_default();
    let pkt = encode_speak(
        player_id as i32,
        0,
        &actor_name,
        PEACE_ZONE_ATTACK_TEXT,
    );
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

#[inline]
fn pos_in_any_arena(x: f64, y: f64, z: f64) -> bool {
    l2_world_data::zones::is_in_giran_arena(x, y, z)
        || l2_world_data::zones::is_in_other_arena(x, y, z)
}

/// Returns `true` when either position stands inside a peace zone unless both
/// positions are inside one of the 4 C4 combat arenas.
pub(super) fn is_peace_zone_blocked(
    world_data: &LoadedWorldData,
    attacker_pos: (f64, f64, f64),
    target_pos: (f64, f64, f64),
) -> bool {
    if pos_in_any_arena(attacker_pos.0, attacker_pos.1, attacker_pos.2)
        && pos_in_any_arena(target_pos.0, target_pos.1, target_pos.2)
    {
        return false;
    }
    in_peace_zone(world_data, attacker_pos.0, attacker_pos.1, attacker_pos.2)
        || in_peace_zone(world_data, target_pos.0, target_pos.1, target_pos.2)
}

/// Returns the live C4 wire PvP flag phase for `session`:
/// `0` = inactive, `1` = active (first 15 s), `2` = blink (last 5 s).
pub(super) fn session_pvp_flag_wire(session: &ConnSession, now_ms: u64) -> i32 {
    if session.pvp_flag_until_ms == 0 {
        return 0;
    }
    let (mark_at, duration) = if session.pvp_flag_started_ms != 0
        && session.pvp_flag_until_ms >= session.pvp_flag_started_ms
    {
        (
            session.pvp_flag_started_ms,
            session.pvp_flag_until_ms - session.pvp_flag_started_ms,
        )
    } else {
        (0, session.pvp_flag_until_ms)
    };
    let (phase, _, _) = pvp_flag_phase(now_ms, mark_at, duration, true);
    match phase {
        "active" => 1,
        "blink" => 2,
        _ => 0,
    }
}

/// Evaluates whether a live player on `attacker_conn` may auto-attack (no Ctrl)
/// a live player on `target_conn` via `l2_c4_rules_core::pvp::is_auto_attackable`.
pub(super) fn is_player_auto_attackable(
    world_data: &LoadedWorldData,
    state: &WorldState,
    attacker_conn: u64,
    target_conn: u64,
    now_ms: u64,
) -> bool {
    is_player_auto_attackable_inner(Some(world_data), state, attacker_conn, target_conn, now_ms)
}

/// Relation-only variant (for `skills::target_is_valid`, where peace-zone
/// refusal with a chat message runs immediately after target validation).
pub(super) fn is_player_auto_attackable_no_peace(
    state: &WorldState,
    attacker_conn: u64,
    target_conn: u64,
    now_ms: u64,
) -> bool {
    is_player_auto_attackable_inner(None, state, attacker_conn, target_conn, now_ms)
}

fn is_player_auto_attackable_inner(
    world_data: Option<&LoadedWorldData>,
    state: &WorldState,
    attacker_conn: u64,
    target_conn: u64,
    now_ms: u64,
) -> bool {
    let Some(attacker_session) = state.sessions.get(&attacker_conn) else {
        return false;
    };
    let Some(target_session) = state.sessions.get(&target_conn) else {
        return false;
    };
    let (Some(attacker), Some(target)) = (
        attacker_session.actor.as_ref(),
        target_session.actor.as_ref(),
    ) else {
        return false;
    };
    let attacker_id = attacker.char_id as u32;
    let target_id = target.char_id as u32;
    if attacker_id != target_id {
        if let Some((can_interact, _)) =
            super::olympiad::check_olympiad_interaction(state, attacker_id, target_id)
        {
            return can_interact;
        }
    }
    let attacker_pos = state
        .hot_world
        .get_entity(attacker_id)
        .map(|s| (f64::from(s.x), f64::from(s.y), f64::from(s.z)))
        .unwrap_or((0.0, 0.0, 0.0));
    let target_pos = state
        .hot_world
        .get_entity(target_id)
        .map(|s| (f64::from(s.x), f64::from(s.y), f64::from(s.z)))
        .unwrap_or((0.0, 0.0, 0.0));
    let same_party = state
        .sim
        .parties
        .group_for_char(attacker.char_id)
        .zip(state.sim.parties.group_for_char(target.char_id))
        .is_some_and(|((a, _), (b, _))| a == b);
    let same_cc = actors_in_same_command_channel(state, attacker.char_id, target.char_id);
    let both_in_arena = pos_in_any_arena(attacker_pos.0, attacker_pos.1, attacker_pos.2)
        && pos_in_any_arena(target_pos.0, target_pos.1, target_pos.2);
    let peace_zone = world_data
        .is_some_and(|wd| is_peace_zone_blocked(wd, attacker_pos, target_pos));
    let same_clan = attacker.clan_id != 0 && attacker.clan_id == target.clan_id;
    let same_ally = attacker.clan_ally_id != 0 && attacker.clan_ally_id == target.clan_ally_id;
    let (out_war, in_war) =
        super::death::clan_war_between(state, attacker.clan_id, target.clan_id);
    let same_siege_side = super::siege::active_siege_participant(
        state,
        attacker.clan_id,
        attacker_pos.0,
        attacker_pos.1,
        attacker_pos.2,
    )
    .zip(super::siege::active_siege_participant(
        state,
        target.clan_id,
        target_pos.0,
        target_pos.1,
        target_pos.2,
    ))
    .is_some_and(|((ca, sa), (cb, sb))| ca == cb && sa == sb);
    let target_pvp_flag = session_pvp_flag_wire(target_session, now_ms);
    is_auto_attackable(AutoAttackableInput {
        attacker_null: false,
        attacker_self: attacker_conn == target_conn,
        attacker_own_pet: false,
        attacker_monster: false,
        same_party,
        same_command_channel: same_cc,
        same_event: false,
        same_event_team: false,
        peace_zone,
        same_siege_side,
        both_pvp_zone: both_in_arena,
        same_clan,
        same_ally,
        mutual_war: out_war && in_war,
        karma: target.karma,
        pvp_flag: target_pvp_flag,
    })
}

/// Returns `true` (and sends the C4 refusal) when the attacker or playable
/// target stands inside a peace zone (including red targets under C4 default
/// `AltKarmaPlayerCanBeKilledInPeaceZone = false`).
#[allow(clippy::too_many_arguments)]
pub(super) fn refuse_peace_zone_attack(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    target_karma: i32,
    attacker_pos: (f64, f64, f64),
    target_pos: (f64, f64, f64),
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let attacker_karma = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.karma))
        .unwrap_or(0);
    let peace_zone_blocked = is_peace_zone_blocked(world_data, attacker_pos, target_pos);
    let (blocked, _) =
        check_peace_zone_red_targetability(attacker_karma, target_karma, peace_zone_blocked);
    if blocked {
        send_peace_zone_refusal(state, conn_id, player_id, outbound);
        true
    } else {
        false
    }
}

fn entity_in_any_arena(state: &WorldState, entity_id: u32) -> bool {
    state.hot_world.get_entity(entity_id).is_some_and(|snap| {
        pos_in_any_arena(f64::from(snap.x), f64::from(snap.y), f64::from(snap.z))
    })
}

#[cfg(all(test, feature = "bots"))]
fn bot_clan_at_war_from(
    clans: &[super::bots::living_world::SimClan],
    player_clan_wars: &std::collections::HashSet<(i64, i64)>,
    viewer_clan: i64,
    bot_clan_id: i64,
) -> bool {
    let (out_war, in_war) = super::bots::bot_visibility::bot_clan_war_directions(
        clans,
        player_clan_wars,
        viewer_clan,
        bot_clan_id,
    );
    out_war && in_war
}

#[cfg_attr(not(feature = "bots"), allow(dead_code))]
pub(super) fn bot_clan_at_war(state: &WorldState, viewer_clan: i64, bot_clan_id: i64) -> bool {
    let (out_war, in_war) =
        super::bots::bot_clan_war_directions(state, viewer_clan, bot_clan_id);
    out_war && in_war
}

/// Shared player/summon-owner hostility gate for hostile AoE skills and polearm cleave.
/// Checks arena and Olympiad isolation first, enforces peace-zone blocking, unconditionally
/// protects party members (session `party_id` or `PartyRegistry`) and command-channel mates
/// outside arena duels and active Olympiad `Fighting` matches (even when `force` targets an
/// explicit primary), and delegates open Giran Arena, clan/ally, mutual clan war, siege side,
/// karma, and PvP flag rules to `is_player_auto_attackable_no_peace`.
#[allow(clippy::too_many_arguments)]
pub(super) fn is_aoe_player_target_hostile(
    world_data: &LoadedWorldData,
    state: &WorldState,
    caster_id: u32,
    caster_conn: Option<u64>,
    caster_party_id: Option<u64>,
    target_owner_id: u32,
    target_owner_conn: u64,
    attacker_pos: (f64, f64, f64),
    target_pos: (f64, f64, f64),
    force_explicit_primary: bool,
    now_ms: u64,
) -> bool {
    let (arena_ok, arena_suppress) =
        super::arena::check_arena_interaction(state, caster_id, target_owner_id);
    let oly_interaction =
        super::olympiad::check_olympiad_interaction(state, caster_id, target_owner_id);
    if !arena_ok
        || oly_interaction.is_some_and(|(can_interact, _)| !can_interact)
        || is_peace_zone_blocked(world_data, attacker_pos, target_pos)
    {
        return false;
    }
    let oly_fighting = oly_interaction.is_some_and(|(can_interact, _)| can_interact);
    let Some(target_sess) = state.sessions.get(&target_owner_conn) else {
        return false;
    };
    let Some(target_actor) = target_sess.actor.as_ref() else {
        return false;
    };
    if !arena_suppress && !oly_fighting {
        let same_party = (caster_party_id.is_some() && target_sess.party_id == caster_party_id)
            || state
                .sim
                .parties
                .group_for_char(i64::from(caster_id))
                .zip(state.sim.parties.group_for_char(target_actor.char_id))
                .is_some_and(|((cg, _), (tg, _))| cg == tg);
        let same_cc =
            actors_in_same_command_channel(state, i64::from(caster_id), target_actor.char_id);
        if same_party || same_cc {
            return false;
        }
    }
    let npc_hostile_caster = caster_conn.is_none()
        && !state.npc_world.summons.contains_key(&caster_id)
        && state.npc_world.npcs.get(&caster_id).is_some_and(|n| {
            n.template.is_attackable()
                || matches!(n.template.kind.as_str(), "RaidBoss" | "GrandBoss" | "Minion")
        });
    let hostile = arena_suppress
        || oly_fighting
        || npc_hostile_caster
        || caster_conn.is_some_and(|ac| {
            is_player_auto_attackable_no_peace(state, ac, target_owner_conn, now_ms)
        });
    hostile || force_explicit_primary
}

/// Returns `true` when both actors share a command channel (non-hostile).
pub(super) fn actors_in_same_command_channel(
    state: &WorldState,
    attacker_char_id: i64,
    target_char_id: i64,
) -> bool {
    state
        .sim
        .parties
        .in_same_command_channel(attacker_char_id, target_char_id)
}

/// Returns `true` (and sends a system refusal) when attacker and target share a command channel.
pub(super) fn refuse_same_cc_attack(
    state: &mut WorldState,
    conn_id: u64,
    attacker_char_id: i64,
    target_char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if actors_in_same_command_channel(state, attacker_char_id, target_char_id) {
        let name = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref().map(|a| a.name.clone()))
            .unwrap_or_default();
        let pkt = encode_speak(
            attacker_char_id as i32,
            10,
            &name,
            "You cannot attack a member of your command channel.",
        );
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        true
    } else {
        false
    }
}

/// `PvpFlag.attack` gate for a bot target: the attacker is flagged when the
/// bot has no karma (hunting a PK is free). Pre-cutover `PvpFlag.attack` only
/// suppresses Siege.Runtime enemies and arena restrictions, not clan-war
/// targets; native has no hot-bot siege-enemy classification, so declarations
/// of clan war do not suppress the flag.
fn bot_attack_flags_attacker(state: &WorldState, _viewer_clan: i64, bot_id: i64) -> bool {
    flags_attacker(super::bots::bot_view_karma(state, bot_id))
}

/// Arena and Olympiad duels never feed grudge memory or open-world flags.
#[cfg(feature = "bots")]
pub(super) fn open_world_incident(state:&WorldState,from:u32,to:u32)->bool {
    let (allowed,suppressed)=super::arena::check_arena_interaction(state,from,to);
    allowed && !suppressed &&
        !super::olympiad::check_olympiad_interaction(state,from,to).is_some_and(|(ok,sup)|!ok || sup) &&
        !(entity_in_any_arena(state,from) && entity_in_any_arena(state,to))
}

#[cfg(feature = "bots")]
pub(super) fn mark_bot_attack(state:&mut WorldState,bot:i64,player:u32) {
    if !open_world_incident(state,bot as u32,player){return}
    let now = state.epoch_now_ms().max(0) as u64;
    super::bots::bot_visibility::threats::provocation::committed(state, bot, player.into(), now);
    state.sim.living.bot_visibility.renew_threat(bot, player.into(), now);
    if state.sim.config.bot_population.knowledge_errors_enabled {
        state.sim.living.study_player(bot, player.into(), now as i64);
    }
    let Some(target)=state.char_to_conn.get(&i64::from(player))
        .and_then(|id| state.sessions.get(id)).and_then(|s|s.actor.as_ref()) else{return};
    if !flags_attacker(target.karma){return}
    let until=state.epoch_now_ms().saturating_add(PVP_FLAG_MS as i64);
    let living=&mut state.sim.living;
    if let Some(&slot)=living.by_id.get(&bot){
        living.bots[slot].flag_for_attack(until);
    }
}

/// Rebuilds and broadcasts the actor's `UserInfo` (self), `CharInfo` (viewers)
/// and per-viewer `RelationChanged` after a PvP-flag or karma change.
pub(super) fn refresh_flag_packets(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(clan_id) = state
        .sessions
        .get(&conn_id)
        .and_then(|session| session.actor.as_ref().map(|actor| actor.clan_id))
    else {
        return;
    };
    let clan_leader = if clan_id != 0 {
        store
            .lock()
            .ok()
            .and_then(|st| st.clan_by_id(clan_id).map(|clan| clan.leader_id))
    } else {
        None
    };
    let _ = mut_refresh(world_data, store, state, conn_id, outbound);
    super::clan::broadcast_relation_changed_for(
        state,
        conn_id,
        clan_id,
        if clan_id != 0 { clan_leader } else { None },
        outbound,
    );
}

fn mut_refresh(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<()> {
    super::items::refresh_actor_equipment_and_stats(
        world_data, store, state, conn_id, true, true, false, outbound,
    )
    .map(|_| ())
}

/// Marks the 20 s C4 PvP flag (15 s active + 5 s blink) on a player who
/// attacks a live playable character or bot (`PvpFlag.attack`).
#[allow(clippy::too_many_arguments)]
pub(super) fn mark_attack_on_playable(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    target_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if target_id == player_id {
        return;
    }
    let target_i64 = i64::from(target_id);
    let target_player_conn = state.char_to_conn.get(&target_i64).copied();
    let target_is_bot = target_player_conn.is_none() && super::bots::is_bot_id(state, target_id);
    if target_player_conn.is_none() && !target_is_bot {
        return;
    }
    let (can_interact, suppress) = super::arena::check_arena_interaction(state, player_id, target_id);
    if !can_interact || suppress {
        return;
    }
    if super::olympiad::check_olympiad_interaction(state, player_id, target_id)
        .is_some_and(|(ok, sup)| !ok || sup)
    {
        return;
    }
    if entity_in_any_arena(state, player_id) && entity_in_any_arena(state, target_id) {
        return;
    }
    let target_flags_attacker = if let Some(tconn) = target_player_conn {
        let Some(target_karma) = state
            .sessions
            .get(&tconn)
            .and_then(|s| s.actor.as_ref().map(|a| a.karma))
        else {
            return;
        };
        flags_attacker(target_karma)
    } else {
        let Some(viewer_clan) = state
            .sessions
            .get(&conn_id)
            .and_then(|session| session.actor.as_ref().map(|actor| actor.clan_id))
        else {
            return;
        };
        #[cfg(feature="bots")]
        {
            let at=state.epoch_now_ms();
            state.sim.living.player_incident(target_i64,i64::from(player_id),viewer_clan,&state.sim.player_clan_wars,false,at);
        }
        bot_attack_flags_attacker(state, viewer_clan, target_i64)
    };
    if !target_flags_attacker {
        return;
    }
    let Some(session) = state.sessions.get_mut(&conn_id) else {
        return;
    };
    let prev_wire = session.pvp_flag_wire;
    session.pvp_flag_started_ms = now_ms;
    session.pvp_flag_until_ms = pvp_flag_expiry(now_ms, PVP_FLAG_MS);
    let new_wire = session_pvp_flag_wire(session, now_ms);
    session.pvp_flag_wire = new_wire;
    if prev_wire != new_wire {
        refresh_flag_packets(world_data, store, state, conn_id, outbound);
    }
}

/// Advances PvP flag phase transitions (`1 -> 2` blink at 15 s, `2 -> 0`
/// clear at 20 s) and broadcasts the updated flag packets.
pub(super) fn tick_pvp_flag_expiries(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let transitions: Vec<(u64, i32)> = state
        .sessions
        .iter()
        .filter_map(|(&conn_id, session)| {
            if session.phase == ConnPhase::InWorld
                && (session.pvp_flag_until_ms != 0 || session.pvp_flag_wire != 0)
            {
                let next_wire = session_pvp_flag_wire(session, now_ms);
                (next_wire != session.pvp_flag_wire).then_some((conn_id, next_wire))
            } else {
                None
            }
        })
        .collect();
    for (conn_id, next_wire) in transitions {
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            if next_wire == 0 {
                let (_, restored_until) =
                    l2_c4_rules_core::pvp::restore_pvp_flag(session.pvp_flag_until_ms, now_ms);
                session.pvp_flag_until_ms = restored_until;
                if restored_until == 0 {
                    session.pvp_flag_started_ms = 0;
                }
            }
            session.pvp_flag_wire = next_wire;
        }
        refresh_flag_packets(world_data, store, state, conn_id, outbound);
    }
}

/// Clears the victim's PvP flag on death only for credited playable kills
/// (`should_clear_pvp_flag_on_death`); NPC deaths leave the flag timer running.
pub(super) fn clear_pvp_flag_on_death(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    credited_playable_kill: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    if !l2_c4_rules_core::pvp::should_clear_pvp_flag_on_death(credited_playable_kill) {
        return;
    }
    let active = state.sessions.get(&conn_id).is_some_and(|session| {
        session.pvp_flag_until_ms != 0 || session.pvp_flag_wire != 0
    });
    if !active {
        return;
    }
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.pvp_flag_started_ms = 0;
        session.pvp_flag_until_ms = 0;
        session.pvp_flag_wire = 0;
    }
    refresh_flag_packets(world_data, store, state, conn_id, outbound);
}

/// Applies `PvpRules.killOutcome` / `tallyAfterKill` when a live player kills
/// another live player. Must be called BEFORE `clear_pvp_flag_on_death` so the
/// victim's active PvP flag is read accurately.
#[allow(clippy::too_many_arguments)]
pub(super) fn on_player_killed_by_player(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    attacker_id: u32,
    victim_conn: u64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let effective_attacker_id = state
        .npc_world
        .summons
        .get(&attacker_id)
        .map(|s| s.owner_char_id as u32)
        .unwrap_or(attacker_id);
    let attacker_char_id = i64::from(effective_attacker_id);
    let attacker_conn = state.char_to_conn.get(&attacker_char_id).copied();
    if attacker_conn == Some(victim_conn) ||
        (attacker_conn.is_none() && !super::bots::is_bot_id(state,effective_attacker_id)) {
        return;
    }
    let Some((victim_id, victim_level, victim_karma, victim_clan, victim_flagged)) = state
        .sessions
        .get(&victim_conn)
        .and_then(|session| {
            let actor = session.actor.as_ref()?;
            let flagged = session_pvp_flag_wire(session, now_ms) > 0;
            Some((
                actor.char_id as u32,
                actor.level,
                actor.karma,
                actor.clan_id,
                flagged,
            ))
        })
    else {
        return;
    };
    let (can_interact, suppress) =
        super::arena::check_arena_interaction(state, effective_attacker_id, victim_id);
    if !can_interact || suppress {
        return;
    }
    if super::olympiad::check_olympiad_interaction(state, effective_attacker_id, victim_id)
        .is_some_and(|(ok, sup)| !ok || sup)
    {
        return;
    }
    if entity_in_any_arena(state, effective_attacker_id)
        && entity_in_any_arena(state, victim_id)
    {
        return;
    }
    let Some(attacker_conn) = attacker_conn else {
        #[cfg(feature = "bots")]
        if let Some(clan) = super::bots::bot_clan_id(&state.sim.living,attacker_char_id) {
            let war=bot_clan_at_war(state,victim_clan,clan);
            let living=&mut state.sim.living;
            let slot=living.by_id[&attacker_char_id];
            living.bots[slot].credit_pvp(victim_level,victim_karma,victim_flagged,war);
            living.link_snapshot(attacker_char_id);
        }
        return;
    };
    let Some((killer_level, killer_karma, killer_clan)) = state
        .sessions
        .get(&attacker_conn)
        .and_then(|session| {
            session
                .actor
                .as_ref()
                .map(|actor| (actor.level, actor.karma, actor.clan_id))
        })
    else {
        return;
    };
    let (out_war, in_war) = super::death::clan_war_between(state, killer_clan, victim_clan);
    let mutual_war = out_war && in_war;
    let outcome = kill_outcome(killer_karma, victim_karma, victim_flagged, mutual_war, true);
    if outcome == KillOutcome::None {
        return;
    }
    let new_karma = {
        let Ok(mut st) = store.lock() else {
            return;
        };
        let Some(ch) = st.character_by_id(attacker_char_id) else {
            return;
        };
        let tally = tally_after_kill(
            ch.pvp,
            ch.pk,
            ch.karma,
            killer_level,
            outcome,
            victim_level,
        );
        if st
            .update_character_pvp_pk_karma(
                attacker_char_id,
                tally.pvp,
                tally.pk,
                tally.karma,
            )
            .is_err()
        {
            return;
        }
        tally.karma
    };
    if let Some(session) = state.sessions.get_mut(&attacker_conn) {
        if let Some(actor) = session.actor.as_mut() {
            actor.karma = new_karma;
        }
    }
    refresh_flag_packets(world_data, store, state, attacker_conn, outbound);
}

/// Applies `PvpRules.killOutcome` / `tallyAfterKill` when a player kills a
/// bot: PvP/PK count and karma are persisted and broadcast to viewers.
#[cfg_attr(not(feature = "bots"), allow(dead_code))]
pub(super) fn on_bot_killed(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    attacker_id: u32,
    bot_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let attacker_char_id = i64::from(attacker_id);
    let Some(&conn_id) = state.char_to_conn.get(&attacker_char_id) else {
        return;
    };
    let Some((actor_level, actor_karma, viewer_clan)) = state
        .sessions
        .get(&conn_id)
        .and_then(|session| {
            session
                .actor
                .as_ref()
                .map(|actor| (actor.level, actor.karma, actor.clan_id))
        })
    else {
        return;
    };
    let bot_i64 = i64::from(bot_id);
    let (can_interact, suppress) = super::arena::check_arena_interaction(state, attacker_id, bot_id);
    if !can_interact || suppress {
        return;
    }
    if super::olympiad::check_olympiad_interaction(state, attacker_id, bot_id)
        .is_some_and(|(ok, sup)| !ok || sup)
    {
        return;
    }
    if entity_in_any_arena(state, attacker_id) && entity_in_any_arena(state, bot_id) {
        return;
    }
    let Some((bot_level, bot_clan_id)) =
        super::bots::bot_level_and_clan(&state.sim.living, bot_i64)
    else {
        return;
    };
    let bot_karma = super::bots::bot_view_karma(state, bot_i64);
    let mutual_war = bot_clan_at_war(state, viewer_clan, bot_clan_id);
    #[cfg(feature = "bots")]
    let flagged = state.sim.living.by_id.get(&bot_i64)
        .is_some_and(|&i| state.sim.living.bots[i].flag_until() > state.epoch_now_ms());
    #[cfg(not(feature = "bots"))]
    let flagged = false;
    let outcome = kill_outcome(actor_karma, bot_karma, flagged, mutual_war, true);
    if outcome == KillOutcome::None {
        return;
    }
    let Some(ch) = store
        .lock()
        .ok()
        .and_then(|st| st.character_by_id(attacker_char_id))
    else {
        // Test fixtures without a persisted character still update the view.
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            if let Some(actor) = session.actor.as_mut() {
                let tally = tally_after_kill(
                    0,
                    0,
                    actor.karma,
                    actor_level,
                    outcome,
                    bot_level,
                );
                actor.karma = tally.karma;
            }
        }
        refresh_flag_packets(world_data, store, state, conn_id, outbound);
        return;
    };
    let tally = tally_after_kill(ch.pvp, ch.pk, ch.karma, actor_level, outcome, bot_level);
    if let Ok(mut st) = store.lock() {
        if st
            .update_character_pvp_pk_karma(
                attacker_char_id,
                tally.pvp,
                tally.pk,
                tally.karma,
            )
            .is_err()
        {
            return;
        }
    }
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        if let Some(actor) = session.actor.as_mut() {
            actor.karma = tally.karma;
        }
    }
    refresh_flag_packets(world_data, store, state, conn_id, outbound);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peace_zone_refusal_text_matches_c4_reference() {
        assert_eq!(
            PEACE_ZONE_ATTACK_TEXT,
            "You cannot attack players in a peace zone."
        );
    }

    #[cfg(feature = "bots")]
    #[test]
    fn bot_clan_at_war_requires_mutual_war_including_player_clan_wars() {
        let mut clans = vec![super::bots::living_world::SimClan {
            id: 20,
            name: "headless-clan-bot".to_string(),
            level: 3,
            leader_id: 2,
            members: vec![2],
            founded_at: 0,
            at_war_with: vec![10],
        }];
        let mut player_clan_wars = std::collections::HashSet::new();

        // Negative control: one-way incoming bot war declaration is NOT mutual war.
        assert!(!bot_clan_at_war_from(&clans, &player_clan_wars, 10, 20));
        // Positive control: adding player outgoing declaration makes it mutual.
        player_clan_wars.insert((10, 20));
        assert!(bot_clan_at_war_from(&clans, &player_clan_wars, 10, 20));

        // Symmetric check for purely player_clan_wars-tracked mutual war.
        clans.clear();
        player_clan_wars.clear();
        player_clan_wars.insert((10, 30));
        assert!(!bot_clan_at_war_from(&clans, &player_clan_wars, 10, 30));
        player_clan_wars.insert((30, 10));
        assert!(bot_clan_at_war_from(&clans, &player_clan_wars, 10, 30));
        // Same clan or zero clan is never at war.
        assert!(!bot_clan_at_war_from(&clans, &player_clan_wars, 0, 30));
        assert!(!bot_clan_at_war_from(&clans, &player_clan_wars, 30, 30));
    }

    #[test]
    fn d5_pvp_flag_on_death_only_clears_for_credited_playable_kill() {
        let (_temp, runtime) = super::clan::tests::setup_clan_runtime("d5_pvp_flag_death");
        let mut state = runtime.state.lock().unwrap();
        let _c1 = super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 1, "headless-account-1", "HeadlessPvp1", 50,
        );
        state.sessions.get_mut(&1).unwrap().pvp_flag_until_ms = u64::MAX / 2;
        let mut out = Vec::new();

        // Negative control: non-playable (NPC) death leaves pvp_flag_until_ms running.
        clear_pvp_flag_on_death(&runtime.world_data, &runtime.store, &mut state, 1, false, &mut out);
        assert_eq!(state.sessions[&1].pvp_flag_until_ms, u64::MAX / 2);

        // Positive control: credited playable kill clears pvp_flag_until_ms.
        clear_pvp_flag_on_death(&runtime.world_data, &runtime.store, &mut state, 1, true, &mut out);
        assert_eq!(state.sessions[&1].pvp_flag_until_ms, 0);
    }

    #[test]
    fn despawn_clears_pvp_flag_for_restart_reuse() {
        let (_temp, runtime) = super::clan::tests::setup_clan_runtime("pvp_flag_restart");
        let mut state = runtime.state.lock().unwrap();
        let _c1 = super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 1, "headless-account-1", "HeadlessPvp1", 50,
        );
        {
            let sess = state.sessions.get_mut(&1).unwrap();
            sess.pvp_flag_started_ms = 1_000;
            sess.pvp_flag_until_ms = 21_000;
            sess.pvp_flag_wire = 1;
        }
        let mut out = Vec::new();
        despawn_session_actor(&mut state, &runtime.store, 1, &mut out);
        let sess = &state.sessions[&1];
        assert_eq!(sess.pvp_flag_started_ms, 0);
        assert_eq!(sess.pvp_flag_until_ms, 0);
        assert_eq!(sess.pvp_flag_wire, 0);
    }
}
