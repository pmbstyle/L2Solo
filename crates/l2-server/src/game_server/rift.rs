#![forbid(unsafe_code)]
//! C4 Dimensional Rift runtime (`rift.passage_access`).
//!
//! All six brackets (Recruit..Hero), party size/level/Dimensional Fragment (`7079`)
//! entry guards, room selection/rotation, strict 1x `change-room` invariant,
//! Anakazel boss room chance, and expiration/exit rules delegate directly to
//! `l2_siege_core::rift`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_speak, encode_teleport_to_location,
};
use l2_hot_world_core::FLAG_ALIVE;
use l2_siege_core::rift::{
    is_dimension_keeper_npc, is_rift_npc, is_rift_post_npc, validate_rift_entry,
    validate_rift_passage, RiftBracket, RiftChangeRoomError, RiftEntryInput, RiftRoomMove,
    RiftRoomState, RiftTickOutcome, DIMENSION_FRAGMENT_ID, RIFT_MIN_PARTY_SIZE, RIFT_OUTPOST,
};

use crate::persistence::WorldStore;

use super::*;

/// System-channel chat type for party notifications.
const CHAT_SYSTEM: i32 = 10;
/// Throttled Rift timer sweep interval (1 Hz).
const RIFT_TICK_INTERVAL_MS: i64 = 1_000;

/// Runtime Dimensional Rift state stored on `WorldSim`.
#[derive(Default)]
pub(super) struct RiftState {
    pub rooms: BTreeMap<u64, RiftRoomState>,
    pub next_tick_ms: i64,
}

impl RiftState {
    /// Returns the active Rift room for `party_id`, if any.
    pub(super) fn room_for_party(&self, party_id: u64) -> Option<&RiftRoomState> {
        self.rooms.get(&party_id)
    }

    /// Returns `true` when `party_id` is currently inside a Dimensional Rift.
    pub(super) fn is_party_in_rift(&self, party_id: u64) -> bool {
        self.rooms.contains_key(&party_id)
    }
}

fn send_rift_msg(
    state: &mut WorldState,
    conn_id: u64,
    text: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let char_id = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
        .unwrap_or(0);
    let pkt = encode_speak(char_id as i32, CHAT_SYSTEM, "Dimensional Rift", text);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

fn broadcast_party_rift_msg(
    state: &mut WorldState,
    members: &[i64],
    text: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    for &member_char_id in members {
        if let Some(&conn_id) = state.char_to_conn.get(&member_char_id) {
            send_rift_msg(state, conn_id, text, outbound);
        }
    }
}

fn teleport_member_to(
    state: &mut WorldState,
    aoi_radius: f64,
    show_monster_level: bool,
    char_id: i64,
    dest: (i32, i32, i32),
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(&conn_id) = state.char_to_conn.get(&char_id) else {
        return;
    };
    let player_id = char_id as u32;
    let head = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.head))
        .unwrap_or(0);
    let _ = state.hot_world.stop_movement(player_id);
    let _ = state
        .hot_world
        .set_position(player_id, dest.0 as f32, dest.1 as f32, dest.2 as f32);
    state
        .aoi_grid
        .upsert(player_id, f64::from(dest.0), f64::from(dest.1));
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.target_id = None;
        session.player_approach = None;
        session.skill_approach = None;
        session.pickup_approach = None;
        session.combat.reset();
        session.in_rift = dest != RIFT_OUTPOST;
    }
    let tp_pkt = encode_teleport_to_location(player_id as i32, dest.0, dest.1, dest.2, head);
    broadcast_to_player_and_viewers(state, conn_id, &tp_pkt, outbound);
    refresh_all_aoi(state, aoi_radius, show_monster_level, outbound);
}

fn teleport_party_to(
    state: &mut WorldState,
    aoi_radius: f64,
    show_monster_level: bool,
    members: &[i64],
    dest: (i32, i32, i32),
    in_rift: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    for &char_id in members {
        teleport_member_to(state, aoi_radius, show_monster_level, char_id, dest, outbound);
        if let Some(&conn_id) = state.char_to_conn.get(&char_id) {
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.in_rift = in_rift;
            }
        }
    }
}

/// Custom greeting for Rift Post (`8488..=8493`) and Dimension Keeper (`8494..=8507`) NPCs.
pub(super) fn on_npc_talk_rift(
    state: &mut WorldState,
    conn_id: u64,
    npc_object_id: u32,
    npc_self_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if !is_rift_npc(npc_self_id) {
        return false;
    }
    let html = render_rift_html(state, conn_id, npc_self_id, None);
    npc_dialog::send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
    true
}

/// Bypass handler for `"rift"` (`rift enter [bracket] | change-room | exit | status | passage`).
pub(super) fn handle_bypass_rift(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, talk)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        let talk = s.active_npc_talk.clone()?;
        Some((actor.char_id, talk))
    }) else {
        return;
    };
    let sub = parts.get(1).copied().unwrap_or("status");
    let aoi_radius = runtime.opts.aoi_radius;
    let show_monster_level = runtime.opts.show_monster_level;
    let now_ms = state.epoch_now_ms();

    let notice: Option<String> = match sub {
        "passage" => {
            if !is_dimension_keeper_npc(talk.self_id) {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let (level, held) = load_level_and_fragments(&runtime.store, char_id);
            match validate_rift_passage(level, held) {
                Ok(()) => {
                    teleport_member_to(
                        state,
                        aoi_radius,
                        show_monster_level,
                        char_id,
                        RIFT_OUTPOST,
                        outbound,
                    );
                    send_rift_msg(
                        state,
                        conn_id,
                        "You step through to the Dimensional Rift outpost.",
                        outbound,
                    );
                    Some("Teleported to the Dimensional Rift outpost.".to_string())
                }
                Err(msg) => {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    Some(msg.to_string())
                }
            }
        }
        "enter" => {
            let bracket = parts
                .get(2)
                .and_then(|s| RiftBracket::from_slug(s))
                .or_else(|| RiftBracket::from_post_npc(talk.self_id));
            let Some(bracket) = bracket else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            match try_enter_rift(
                &runtime.store,
                state,
                conn_id,
                char_id,
                bracket,
                now_ms,
                aoi_radius,
                show_monster_level,
                outbound,
            ) {
                Ok(room) => Some(format!(
                    "Entered {} Rift (Room {}).",
                    room.bracket.label(),
                    room.room_index + 1
                )),
                Err(msg) => {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    Some(msg)
                }
            }
        }
        "change-room" => match try_change_rift_room(
            state,
            conn_id,
            char_id,
            now_ms,
            aoi_radius,
            show_monster_level,
            outbound,
        ) {
            Ok(mv) => {
                if mv.is_boss_room {
                    Some("Moved to the Anakazel boss chamber!".to_string())
                } else {
                    Some(format!("Moved to Room {}.", mv.room_index + 1))
                }
            }
            Err(msg) => {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                Some(msg.to_string())
            }
        },
        "exit" => {
            if let Some((party_id, _)) = state.sim.parties.group_for_char(char_id) {
                if exit_party_from_rift(
                    state,
                    party_id,
                    aoi_radius,
                    show_monster_level,
                    "Party exited the Dimensional Rift.",
                    outbound,
                ) {
                    Some("Exited the Dimensional Rift.".to_string())
                } else {
                    Some("Your party is not inside the Dimensional Rift.".to_string())
                }
            } else {
                let was_in_rift = state
                    .sessions
                    .get(&conn_id)
                    .is_some_and(|s| s.in_rift);
                if was_in_rift {
                    teleport_member_to(
                        state,
                        aoi_radius,
                        show_monster_level,
                        char_id,
                        RIFT_OUTPOST,
                        outbound,
                    );
                }
                Some("Returned to the Dimensional Rift outpost.".to_string())
            }
        }
        "status" => None,
        _ => Some("Unknown Dimensional Rift command.".to_string()),
    };

    let html = render_rift_html(state, conn_id, talk.self_id, notice.as_deref());
    npc_dialog::send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
}

fn load_level_and_fragments(store: &Arc<Mutex<WorldStore>>, char_id: i64) -> (i32, i64) {
    let Ok(st) = store.lock() else {
        return (0, 0);
    };
    let Some(ch) = st.character_by_id(char_id) else {
        return (0, 0);
    };
    let held: i64 = ch
        .items
        .iter()
        .filter(|it| it.self_id == DIMENSION_FRAGMENT_ID && !it.equipped && it.amount > 0)
        .map(|it| it.amount)
        .fold(0i64, i64::saturating_add);
    (ch.level, held)
}

#[allow(clippy::too_many_arguments)]
fn try_enter_rift(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    bracket: RiftBracket,
    now_ms: i64,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> Result<RiftRoomState, String> {
    let party_info = state
        .sim
        .parties
        .group_for_char(char_id)
        .map(|(pid, group)| (pid, group.roster.leader(), group.roster.members().to_vec()));
    let (is_in_party, party_id, is_leader, members) = match party_info {
        Some((pid, leader, members)) => (true, pid, leader == char_id, members),
        None => (false, 0, false, Vec::new()),
    };
    let already_in_rift = is_in_party && state.sim.rift.is_party_in_rift(party_id);

    let mut member_levels = Vec::with_capacity(members.len());
    let mut all_alive = true;
    for &mid in &members {
        let lvl = state
            .char_to_conn
            .get(&mid)
            .and_then(|c| state.sessions.get(c))
            .and_then(|s| s.actor.as_ref().map(|a| a.level))
            .unwrap_or_else(|| load_level_and_fragments(store, mid).0);
        member_levels.push(lvl);
        let alive = state
            .hot_world
            .get_entity(mid as u32)
            .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
        if !alive {
            all_alive = false;
        }
    }

    let (_, fragments_held) = load_level_and_fragments(store, char_id);
    let required = validate_rift_entry(RiftEntryInput {
        bracket,
        is_in_party,
        is_leader,
        already_in_rift,
        member_levels: &member_levels,
        all_alive,
        fragments_held,
    })
    .map_err(|err| err.message().to_string())?;

    // Atomic IMMEDIATE tx debit of Dimensional Fragments (7079); split-stack safe.
    let debit_result = {
        let mut st = store
            .lock()
            .map_err(|_| "Storage unavailable while debiting Fragments of Dimension.".to_string())?;
        st.exchange_items(char_id, &[(DIMENSION_FRAGMENT_ID, required)], &[])
    };
    if debit_result.is_err() {
        return Err("Insufficient Fragments of Dimension.".to_string());
    }

    let room_rng = state.npc_world.rng.next_f64();
    let room = RiftRoomState::new_entry(bracket, party_id, now_ms, room_rng);
    let dest = room.current_coords();
    state.sim.rift.rooms.insert(party_id, room.clone());

    teleport_party_to(state, aoi_radius, show_monster_level, &members, dest, true, outbound);
    broadcast_party_rift_msg(
        state,
        &members,
        &format!(
            "Entered the {} Dimensional Rift (Room {}). Consumed {required} Fragments of Dimension.",
            bracket.label(),
            room.room_index + 1
        ),
        outbound,
    );
    let _ = conn_id;
    Ok(room)
}

#[allow(clippy::too_many_arguments)]
fn try_change_rift_room(
    state: &mut WorldState,
    _conn_id: u64,
    char_id: i64,
    now_ms: i64,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> Result<RiftRoomMove, &'static str> {
    let Some((party_id, leader, members)) = state
        .sim
        .parties
        .group_for_char(char_id)
        .map(|(pid, g)| (pid, g.roster.leader(), g.roster.members().to_vec()))
    else {
        return Err(RiftChangeRoomError::NotInRift.message());
    };
    if leader != char_id {
        return Err(RiftChangeRoomError::NotPartyLeader.message());
    }
    let room_rng = state.npc_world.rng.next_f64();
    let boss_rng = state.npc_world.rng.next_f64();
    let mv = {
        let Some(room) = state.sim.rift.rooms.get_mut(&party_id) else {
            return Err(RiftChangeRoomError::NotInRift.message());
        };
        room.try_change_room(now_ms, room_rng, boss_rng)
            .map_err(|err| err.message())?
    };

    teleport_party_to(
        state,
        aoi_radius,
        show_monster_level,
        &members,
        mv.coords,
        true,
        outbound,
    );
    let msg = if mv.is_boss_room {
        "The rift shifts... you have entered Anakazel's chamber!"
    } else {
        "Your party has changed to a new Rift room."
    };
    broadcast_party_rift_msg(state, &members, msg, outbound);
    Ok(mv)
}

/// Exits a party from its active Dimensional Rift room and returns all members to the outpost.
pub(super) fn exit_party_from_rift(
    state: &mut WorldState,
    party_id: u64,
    aoi_radius: f64,
    show_monster_level: bool,
    reason: &str,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if state.sim.rift.rooms.remove(&party_id).is_none() {
        return false;
    }
    let members: Vec<i64> = state
        .sim
        .parties
        .members_of(party_id)
        .map(|m| m.to_vec())
        .unwrap_or_default();
    if !members.is_empty() {
        teleport_party_to(
            state,
            aoi_radius,
            show_monster_level,
            &members,
            RIFT_OUTPOST,
            false,
            outbound,
        );
        if !reason.is_empty() {
            broadcast_party_rift_msg(state, &members, reason, outbound);
        }
    }
    true
}

/// Called from `party.rs` when a member leaves or disconnects from a party.
pub(super) fn on_party_member_removed(
    state: &mut WorldState,
    party_id: u64,
    removed_char_id: i64,
    remaining_members: &[i64],
    disbanded: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    if !state.sim.rift.is_party_in_rift(party_id) {
        return;
    }
    let aoi_radius = state.npc_world.aoi_radius;
    if disbanded || remaining_members.len() < RIFT_MIN_PARTY_SIZE {
        let mut all_to_exit = remaining_members.to_vec();
        all_to_exit.push(removed_char_id);
        state.sim.rift.rooms.remove(&party_id);
        teleport_party_to(state, aoi_radius, false, &all_to_exit, RIFT_OUTPOST, false, outbound);
        broadcast_party_rift_msg(
            state,
            remaining_members,
            "Your party dropped below 2 members and was returned from the Dimensional Rift.",
            outbound,
        );
    } else {
        teleport_member_to(state, aoi_radius, false, removed_char_id, RIFT_OUTPOST, outbound);
        if let Some(&conn_id) = state.char_to_conn.get(&removed_char_id) {
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.in_rift = false;
            }
        }
    }
}

/// Called from `death.rs` when a player dies; exits the party on a full wipe.
pub(super) fn on_player_died(
    state: &mut WorldState,
    char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((party_id, members)) = state
        .sim
        .parties
        .group_for_char(char_id)
        .map(|(pid, g)| (pid, g.roster.members().to_vec()))
    else {
        return;
    };
    if !state.sim.rift.is_party_in_rift(party_id) {
        return;
    }
    let any_alive = members.iter().any(|&mid| {
        state
            .hot_world
            .get_entity(mid as u32)
            .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0)
    });
    if !any_alive {
        let aoi_radius = state.npc_world.aoi_radius;
        exit_party_from_rift(
            state,
            party_id,
            aoi_radius,
            false,
            "Your entire party fell in the Dimensional Rift and was returned to the outpost.",
            outbound,
        );
    }
}

/// Called from `session.rs::despawn_session_actor` to ensure the disconnecting
/// session's Rift flag is cleared cleanly.
pub(super) fn on_session_removed(state: &mut WorldState, conn_id: u64) {
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.in_rift = false;
    }
}

/// Throttled 1 Hz timer sweep rotating or expiring active Dimensional Rift rooms.
/// Zero cost when no parties are inside the Rift.
pub(super) fn tick_rift(
    state: &mut WorldState,
    now_ms: i64,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    if state.sim.rift.rooms.is_empty() {
        return;
    }
    if now_ms < state.sim.rift.next_tick_ms {
        return;
    }
    state.sim.rift.next_tick_ms = now_ms.saturating_add(RIFT_TICK_INTERVAL_MS);

    let party_ids: Vec<u64> = state.sim.rift.rooms.keys().copied().collect();
    for party_id in party_ids {
        let room_rng = state.npc_world.rng.next_f64();
        let boss_rng = state.npc_world.rng.next_f64();
        let outcome = match state.sim.rift.rooms.get_mut(&party_id) {
            Some(room) => room.tick_timer(now_ms, room_rng, boss_rng),
            None => continue,
        };
        match outcome {
            RiftTickOutcome::Unchanged => {}
            RiftTickOutcome::Rotated(mv) => {
                let members: Vec<i64> = state
                    .sim
                    .parties
                    .members_of(party_id)
                    .map(|m| m.to_vec())
                    .unwrap_or_default();
                teleport_party_to(
                    state,
                    aoi_radius,
                    show_monster_level,
                    &members,
                    mv.coords,
                    true,
                    outbound,
                );
                let msg = if mv.is_boss_room {
                    "The Rift shifts... Anakazel awaits in this chamber!"
                } else {
                    "Time expired in the current room. Rotating to a new Rift room."
                };
                broadcast_party_rift_msg(state, &members, msg, outbound);
            }
            RiftTickOutcome::Expired => {
                exit_party_from_rift(
                    state,
                    party_id,
                    aoi_radius,
                    show_monster_level,
                    "Your time in the Dimensional Rift has expired.",
                    outbound,
                );
            }
        }
    }
}

fn render_rift_html(
    state: &WorldState,
    conn_id: u64,
    npc_self_id: u32,
    notice: Option<&str>,
) -> String {
    let mut html = String::from("<html><body><font color=\"LEVEL\">Dimensional Rift</font><br>");
    if let Some(msg) = notice {
        html.push_str(&format!(
            "<font color=\"FFCC66\">{}</font><br><br>",
            npc_dialog::html_esc(msg)
        ));
    }
    let char_id = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
        .unwrap_or(0);
    let active_room = state
        .sim
        .parties
        .group_for_char(char_id)
        .and_then(|(pid, _)| state.sim.rift.room_for_party(pid));

    if let Some(room) = active_room {
        let (min, max) = room.bracket.level_range();
        html.push_str(&format!(
            "Active Rift: {} (Lv {min}-{max}), Room {} {}<br>",
            room.bracket.label(),
            room.room_index + 1,
            if room.in_boss_room { "(Anakazel)" } else { "" }
        ));
        if !room.changed_room_once {
            html.push_str("<a action=\"bypass -h rift change-room\">Change room (once)</a><br>");
        }
        html.push_str("<a action=\"bypass -h rift exit\">Exit Dimensional Rift</a><br>");
    } else if let Some(bracket) = RiftBracket::from_post_npc(npc_self_id) {
        let (min, max) = bracket.level_range();
        html.push_str(&format!(
            "{} Rift (Lv {min}-{max}) — Cost: {} Fragments of Dimension.<br>",
            bracket.label(),
            bracket.fragment_cost()
        ));
        html.push_str(&format!(
            "<a action=\"bypass -h rift enter {}\">Enter {} Rift</a><br>",
            bracket.slug(),
            bracket.label()
        ));
    } else if is_dimension_keeper_npc(npc_self_id) {
        html.push_str(
            "Dimension Keeper: Level 20+ with at least 1 Fragment of Dimension required.<br>",
        );
        html.push_str(
            "<a action=\"bypass -h rift passage\">Enter the Dimensional Rift outpost</a><br>",
        );
    } else if is_rift_post_npc(npc_self_id) {
        html.push_str("Select a Rift Post bracket to enter.<br>");
    }
    html.push_str("</body></html>");
    html
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::AddItemSpec;
    use l2_siege_core::rift::RIFT_ROOM_DURATION_MS;

    fn setup_rift_runtime(tag: &str) -> (std::path::PathBuf, GameRuntime, (u64, i64), (u64, i64), u64) {
        let dir = std::env::temp_dir().join(format!(
            "l2solo_rift_test_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("world.sqlite");
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).unwrap());
        let (mut store, _) = WorldStore::open(&db).unwrap();
        store.set_world_data(world_data.clone());
        store.ensure_account("headless-account-rift1", "test").unwrap();
        store.ensure_account("headless-account-rift2", "test").unwrap();
        let leader = store
            .create_character(NewCharacterSpec {
                username: "headless-account-rift1".to_string(),
                name: "HeadlessRiftOne".to_string(),
                sex: 0,
                race: 0,
                class_id: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 30,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 100.0,
                max_cp: 100.0,
                loc_x: RIFT_OUTPOST.0,
                loc_y: RIFT_OUTPOST.1,
                loc_z: RIFT_OUTPOST.2,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let member = store
            .create_character(NewCharacterSpec {
                username: "headless-account-rift2".to_string(),
                name: "HeadlessRiftTwo".to_string(),
                sex: 0,
                race: 0,
                class_id: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 30,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 100.0,
                max_cp: 100.0,
                loc_x: RIFT_OUTPOST.0,
                loc_y: RIFT_OUTPOST.1,
                loc_z: RIFT_OUTPOST.2,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let store_arc = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut sessions = HashMap::new();
        let mut char_to_conn = HashMap::new();
        let mut sim = WorldSim::new(SimulationConfig::default(), start_ms);
        let party_id = sim.parties.insert_test_party(
            leader.id,
            0,
            &[(leader.id, &leader.name), (member.id, &member.name)],
        );
        for (conn_id, ch) in [(1u64, &leader), (2u64, &member)] {
            let (_, view) = build_user_info_and_view(ch, &world_data, 0);
            let mut s = ConnSession::new([0; 8]);
            s.phase = ConnPhase::InWorld;
            s.username = Some(ch.username.clone());
            s.actor = Some(view);
            s.party_id = Some(party_id);
            hot_world
                .upsert_entity(EntitySpec {
                    entity_id: ch.id as u32,
                    flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                    hp: 500.0,
                    max_hp: 500.0,
                    mp: 200.0,
                    max_mp: 200.0,
                    cp: 100.0,
                    max_cp: 100.0,
                    hp_regen: 2.0,
                    mp_regen: 1.0,
                    cp_regen: 1.0,
                    x: RIFT_OUTPOST.0 as f32,
                    y: RIFT_OUTPOST.1 as f32,
                    z: RIFT_OUTPOST.2 as f32,
                    move_speed: 120.0,
                    aggro_radius: 0.0,
                    aggro_eligible_at_ms: 0,
                    lod_tier: 0,
                })
                .unwrap();
            char_to_conn.insert(ch.id, conn_id);
            sessions.insert(conn_id, s);
        }
        let initial_world = WorldState {
            sim,
            sessions,
            char_to_conn,
            hot_world,
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(1),
            geodata: super::geodata::NativeGeodata::new(std::path::PathBuf::new()),
            ground_items: GroundItemWorld::new(),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let runtime = GameRuntime {
            opts: GameServerOptions::default(),
            world_data,
            store: store_arc,
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(initial_world),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
        };
        (dir, runtime, (1, leader.id), (2, member.id), party_id)
    }

    fn give_fragments(runtime: &GameRuntime, char_id: i64, amount: i64) {
        let mut st = runtime.store.lock().unwrap();
        st.add_item(
            char_id,
            AddItemSpec {
                self_id: DIMENSION_FRAGMENT_ID,
                name: "Fragment of Dimension".to_string(),
                amount,
                enchant: 0,
                slot: 0,
                stackable: true,
            },
        )
        .unwrap();
    }

    fn fragment_count(runtime: &GameRuntime, char_id: i64) -> i64 {
        let st = runtime.store.lock().unwrap();
        st.character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .filter(|i| i.self_id == DIMENSION_FRAGMENT_ID)
            .map(|i| i.amount)
            .sum()
    }

    #[test]
    fn rift_entry_atomic_debit_change_room_once_timer_and_exit_contract() {
        let (dir, runtime, (c1, leader_id), (c2, member_id), party_id) =
            setup_rift_runtime("full_cycle");
        let mut out = Vec::new();

        // 1. Blocked without fragments (negative control).
        {
            let mut state = runtime.state.lock().unwrap();
            let res = try_enter_rift(
                &runtime.store,
                &mut state,
                c1,
                leader_id,
                RiftBracket::Recruit,
                1_000,
                DEFAULT_AOI_RADIUS,
                false,
                &mut out,
            );
            assert!(res.is_err());
            assert!(!state.sim.rift.is_party_in_rift(party_id));
        }

        // 2. Blocked for non-leader even with fragments.
        give_fragments(&runtime, leader_id, 20);
        give_fragments(&runtime, member_id, 20);
        {
            let mut state = runtime.state.lock().unwrap();
            let res = try_enter_rift(
                &runtime.store,
                &mut state,
                c2,
                member_id,
                RiftBracket::Recruit,
                1_000,
                DEFAULT_AOI_RADIUS,
                false,
                &mut out,
            );
            assert!(res.is_err());
            assert_eq!(fragment_count(&runtime, member_id), 20);
        }

        // 3. Blocked for wrong bracket level range.
        {
            let mut state = runtime.state.lock().unwrap();
            let res = try_enter_rift(
                &runtime.store,
                &mut state,
                c1,
                leader_id,
                RiftBracket::Hero,
                1_000,
                DEFAULT_AOI_RADIUS,
                false,
                &mut out,
            );
            assert!(res.is_err());
            assert_eq!(fragment_count(&runtime, leader_id), 20);
        }

        // 4. Valid party enters Recruit bracket, debiting 18 fragments atomically.
        {
            let mut state = runtime.state.lock().unwrap();
            let room = try_enter_rift(
                &runtime.store,
                &mut state,
                c1,
                leader_id,
                RiftBracket::Recruit,
                1_000,
                DEFAULT_AOI_RADIUS,
                false,
                &mut out,
            )
            .expect("valid entry must succeed");
            assert_eq!(room.bracket, RiftBracket::Recruit);
            assert!(state.sessions[&c1].in_rift);
            assert!(state.sessions[&c2].in_rift);
        }
        assert_eq!(fragment_count(&runtime, leader_id), 2);

        // 5. change-room succeeds once then is rejected.
        {
            let mut state = runtime.state.lock().unwrap();
            let mv = try_change_rift_room(
                &mut state,
                c1,
                leader_id,
                2_000,
                DEFAULT_AOI_RADIUS,
                false,
                &mut out,
            );
            assert!(mv.is_ok());
            let second = try_change_rift_room(
                &mut state,
                c1,
                leader_id,
                3_000,
                DEFAULT_AOI_RADIUS,
                false,
                &mut out,
            );
            assert!(second.is_err());
        }

        // 6. Timer rotates rooms and expires back to outpost cleanly.
        {
            let mut state = runtime.state.lock().unwrap();
            let mut now = 2_000i64;
            for _ in 0..=l2_siege_core::rift::RIFT_MAX_ROTATIONS {
                now += RIFT_ROOM_DURATION_MS + 1;
                state.sim.rift.next_tick_ms = 0;
                tick_rift(&mut state, now, DEFAULT_AOI_RADIUS, false, &mut out);
            }
            assert!(!state.sim.rift.is_party_in_rift(party_id));
            assert!(!state.sessions[&c1].in_rift);
            assert!(!state.sessions[&c2].in_rift);
        }

        // 7. Full party wipe exits rift cleanly.
        give_fragments(&runtime, leader_id, 20);
        {
            let mut state = runtime.state.lock().unwrap();
            try_enter_rift(
                &runtime.store,
                &mut state,
                c1,
                leader_id,
                RiftBracket::Recruit,
                100_000,
                DEFAULT_AOI_RADIUS,
                false,
                &mut out,
            )
            .unwrap();
            let lsnap = state.hot_world.get_entity(leader_id as u32).unwrap();
            state.hot_world.set_flags(leader_id as u32, lsnap.flags & !FLAG_ALIVE);
            let msnap = state.hot_world.get_entity(member_id as u32).unwrap();
            state.hot_world.set_flags(member_id as u32, msnap.flags & !FLAG_ALIVE);
            on_player_died(&mut state, member_id, &mut out);
            assert!(!state.sim.rift.is_party_in_rift(party_id));
            assert!(!state.sessions[&c1].in_rift);
            assert!(!state.sessions[&c2].in_rift);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
