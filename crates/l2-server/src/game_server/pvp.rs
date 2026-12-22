//! C4 PvP/peace-zone runtime helpers: peace-zone refusal, PvP flag
//! marking/expiry, and bot-kill tally persistence.
//!
//! Pure rule decisions live in `l2_c4_rules_core::pvp` and
//! `l2_world_data::zones`; this module wires them into the hot world.

use std::sync::Arc;

use l2_c4_protocol::game_responses::encode_speak;
use l2_c4_rules_core::pvp::{
    flags_attacker, is_pvp_flag_active, kill_outcome, pvp_flag_expiry, tally_after_kill,
    KillOutcome, PVP_FLAG_MS,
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

/// Returns `true` when either position stands inside a peace zone unless both
/// positions are inside the Giran Arena PvP override.
pub(super) fn is_peace_zone_blocked(
    world_data: &LoadedWorldData,
    attacker_pos: (f64, f64, f64),
    target_pos: (f64, f64, f64),
) -> bool {
    if l2_world_data::zones::is_in_giran_arena(attacker_pos.0, attacker_pos.1, attacker_pos.2)
        && l2_world_data::zones::is_in_giran_arena(target_pos.0, target_pos.1, target_pos.2)
    {
        return false;
    }
    in_peace_zone(world_data, attacker_pos.0, attacker_pos.1, attacker_pos.2)
        || in_peace_zone(world_data, target_pos.0, target_pos.1, target_pos.2)
}

/// Returns `true` (and sends the C4 refusal) when the attacker or the bot
/// target stands inside a peace zone; callers must already have passed the
/// Ctrl/hostile-relation permission gate, matching `AttackExec.handleUser`.
#[allow(clippy::too_many_arguments)]
pub(super) fn refuse_peace_zone_attack(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    attacker_pos: (f64, f64, f64),
    target_pos: (f64, f64, f64),
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if is_peace_zone_blocked(world_data, attacker_pos, target_pos) {
        send_peace_zone_refusal(state, conn_id, player_id, outbound);
        true
    } else {
        false
    }
}

fn entity_in_giran_arena(state: &WorldState, entity_id: u32) -> bool {
    state.hot_world.get_entity(entity_id).is_some_and(|snap| {
        l2_world_data::zones::is_in_giran_arena(
            f64::from(snap.x),
            f64::from(snap.y),
            f64::from(snap.z),
        )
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
fn bot_clan_at_war(state: &WorldState, viewer_clan: i64, bot_clan_id: i64) -> bool {
    let (out_war, in_war) =
        super::bots::bot_clan_war_directions(state, viewer_clan, bot_clan_id);
    out_war && in_war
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

/// Marks the 15 s C4 PvP flag on a player who attacks a playable bot
/// (`PvpFlag.attack` at a melee swing or offensive-skill landing).
#[allow(clippy::too_many_arguments)]
pub(super) fn mark_attack_on_bot(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    target_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let target_i64 = i64::from(target_id);
    if !super::bots::is_bot_id(state, target_id) {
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
    if entity_in_giran_arena(state, player_id) && entity_in_giran_arena(state, target_id) {
        return;
    }
    let Some(viewer_clan) = state
        .sessions
        .get(&conn_id)
        .and_then(|session| session.actor.as_ref().map(|actor| actor.clan_id))
    else {
        return;
    };
    if !bot_attack_flags_attacker(state, viewer_clan, target_i64) {
        return;
    }
    let Some(session) = state.sessions.get_mut(&conn_id) else {
        return;
    };
    let already_flagged = is_pvp_flag_active(now_ms, session.pvp_flag_until_ms);
    session.pvp_flag_until_ms = pvp_flag_expiry(now_ms, PVP_FLAG_MS);
    if !already_flagged {
        refresh_flag_packets(world_data, store, state, conn_id, outbound);
    }
    let _ = player_id;
}

/// Clears expired 15 s PvP flags and sends the C4 flag-off packet set.
pub(super) fn tick_pvp_flag_expiries(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let expired: Vec<u64> = state
        .sessions
        .iter()
        .filter_map(|(&conn_id, session)| {
            if session.phase == ConnPhase::InWorld && session.pvp_flag_until_ms != 0 {
                let (active, _) =
                    l2_c4_rules_core::pvp::restore_pvp_flag(session.pvp_flag_until_ms, now_ms);
                (!active).then_some(conn_id)
            } else {
                None
            }
        })
        .collect();
    for conn_id in expired {
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.pvp_flag_until_ms =
                l2_c4_rules_core::pvp::restore_pvp_flag(session.pvp_flag_until_ms, now_ms).1;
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
    let active = state
        .sessions
        .get(&conn_id)
        .is_some_and(|session| session.pvp_flag_until_ms != 0);
    if !active {
        return;
    }
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.pvp_flag_until_ms = 0;
    }
    refresh_flag_packets(world_data, store, state, conn_id, outbound);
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
    if entity_in_giran_arena(state, attacker_id) && entity_in_giran_arena(state, bot_id) {
        return;
    }
    let Some((bot_level, bot_clan_id)) =
        super::bots::bot_level_and_clan(&state.sim.living, bot_i64)
    else {
        return;
    };
    let bot_karma = super::bots::bot_view_karma(state, bot_i64);
    let mutual_war = bot_clan_at_war(state, viewer_clan, bot_clan_id);
    let outcome = kill_outcome(actor_karma, bot_karma, false, mutual_war, true);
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
}
