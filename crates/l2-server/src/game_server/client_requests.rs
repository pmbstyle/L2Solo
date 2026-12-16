//! Wired simple C4 client requests and explicit guards for request families whose
//! domain features are not implemented in the native server yet.
//!
//! Implemented client-visible handlers:
//! - `Appeared` (0x30): resend computed `UserInfo` + viewer `CharInfo`
//! - `ChangeWaitType` (0x1d): sit / stand with `ChangeWaitType` broadcast
//! - `SocialAction` (0x1b): social/emote broadcast
//! - `TrashItem` (0x59): inventory delete + `ItemsList`/equipment refresh
//! - `ExtendedAutoSoulShot` (0xd0/5): auto-shot toggle state + `ExAutoSoulShot`
//! - `UserCommand` (0xaa): clan-war list commands answer with the C4 system text
//! - `ShowMap` (0xcd): `ShowMap` (0x9d) response
//!
//! Explicit guards: every remaining decoded variant whose full feature is still
//! outside the native domain answers `ActionFailed` (`0x25`) or is a documented
//! no-op, so no client request silently falls through the dispatcher.

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_auto_soul_shot, encode_show_map, encode_social_action, encode_speak,
    encode_walk_and_run,
};
use l2_hot_world_core::{FLAG_ALIVE, FLAG_MOVING};

use crate::persistence::ConsumeItemOutcome;

use super::items::refresh_actor_equipment_and_stats;
use super::skills_list::{armor_set_skill_ids_for_items, build_skills_list_packet};
use super::*;

const SHOW_MAP_ID: i32 = 1665;
const CHAT_SYSTEM: i32 = 10;

const SOULSHOT_BY_RANK: [(&str, i32); 6] = [
    ("none", 1835),
    ("d", 1463),
    ("c", 1464),
    ("b", 1465),
    ("a", 1466),
    ("s", 1467),
];
const SPIRITSHOT_BY_RANK: [(&str, i32); 6] = [
    ("none", 2509),
    ("d", 2510),
    ("c", 2511),
    ("b", 2512),
    ("a", 2513),
    ("s", 2514),
];
const BLESSED_SPIRITSHOT_BY_RANK: [(&str, i32); 6] = [
    ("none", 3947),
    ("d", 3948),
    ("c", 3949),
    ("b", 3950),
    ("a", 3951),
    ("s", 3952),
];
const BEGINNER_SOULSHOT_ID: i32 = 5789;
const BEGINNER_SPIRITSHOT_ID: i32 = 5790;

fn normalize_rank(rank: &str) -> &'static str {
    match rank.trim().to_ascii_lowercase().as_str() {
        "d" => "d",
        "c" => "c",
        "b" => "b",
        "a" => "a",
        "s" => "s",
        _ => "none",
    }
}

fn shot_kind(self_id: i32) -> Option<&'static str> {
    if SOULSHOT_BY_RANK.iter().any(|&(_, id)| id == self_id) || self_id == BEGINNER_SOULSHOT_ID {
        return Some("soulshot");
    }
    if SPIRITSHOT_BY_RANK.iter().any(|&(_, id)| id == self_id)
        || self_id == BEGINNER_SPIRITSHOT_ID
    {
        return Some("spiritshot");
    }
    if BLESSED_SPIRITSHOT_BY_RANK
        .iter()
        .any(|&(_, id)| id == self_id)
    {
        return Some("blessedSpiritshot");
    }
    None
}

fn shot_id_for(kind: &str, rank: &str) -> Option<i32> {
    let rank = normalize_rank(rank);
    let table = match kind {
        "soulshot" => &SOULSHOT_BY_RANK[..],
        "spiritshot" => &SPIRITSHOT_BY_RANK[..],
        "blessedSpiritshot" => &BLESSED_SPIRITSHOT_BY_RANK[..],
        _ => return None,
    };
    table
        .iter()
        .find(|&&(r, _)| r == rank)
        .map(|&(_, id)| id)
}

fn shot_compatible_with_weapon(kind: &str, item_id: i32, rank: &str) -> bool {
    if shot_id_for(kind, rank) == Some(item_id) {
        return true;
    }
    // Beginner shots only load on no-grade weapons.
    normalize_rank(rank) == "none"
        && ((kind == "soulshot" && item_id == BEGINNER_SOULSHOT_ID)
            || (kind == "spiritshot" && item_id == BEGINNER_SPIRITSHOT_ID))
}

fn actor_in_world(state: &WorldState, conn_id: u64) -> Option<(i64, String)> {
    let session = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)?;
    let actor = session.actor.as_ref()?;
    Some((actor.char_id, actor.name.clone()))
}

fn actor_alive_and_moving(state: &WorldState, char_id: i64) -> Option<(bool, bool)> {
    let snap = state.hot_world.get_entity(char_id as u32)?;
    Some((
        (snap.flags & FLAG_ALIVE) != 0,
        (snap.flags & FLAG_MOVING) != 0,
    ))
}

fn actor_is_busy_for_posture(state: &WorldState, conn_id: u64, char_id: i64) -> bool {
    let now_ms = state.wall_clock.now_ms();
    let (_, moving) = actor_alive_and_moving(state, char_id).unwrap_or((false, false));
    let session_busy = state.sessions.get(&conn_id).is_some_and(|s| {
        s.combat.active_cast.is_some()
            || s.combat.swing_end_ms > now_ms
            || s.skill_approach.is_some()
    });
    moving || session_busy
}

/// Sends `ActionFailed` only to an in-world session (matching JS guards that return
/// silently before the actor exists).
fn send_action_failed_in_world(state: &mut WorldState, conn_id: u64, outbound: &mut Vec<OutboundCmd>) {
    if state
        .sessions
        .get(&conn_id)
        .is_some_and(|s| s.phase == ConnPhase::InWorld && s.actor.is_some())
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
    }
}

/// Sends the self load `StatusUpdate` (`0x0e`) JS `Backpack.deleteItem` emits after
/// `ItemsList` via `syncActorLoad` for non-equipped removals.
pub(super) fn send_self_load_status_update(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let pkt = state.sessions.get(&conn_id).and_then(|session| {
        let actor = session.actor.as_ref()?;
        let snap = state.hot_world.get_entity(actor.char_id as u32)?;
        Some(build_self_vitals_and_load_status_update(
            actor.char_id as i32,
            f64::from(snap.hp),
            f64::from(snap.max_hp),
            f64::from(snap.mp),
            f64::from(snap.max_mp),
            f64::from(snap.cp),
            f64::from(snap.max_cp),
            actor.cur_load,
            actor.max_load,
        ))
    });
    if let Some(pkt) = pkt {
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }
}

enum TrashOutcome {
    Done {
        outcome: ConsumeItemOutcome,
        before_armor_set_ids: Vec<i32>,
        after_items: Vec<crate::persistence::ItemRecord>,
        learned_skills: Vec<(i32, i32, bool)>,
    },
    Failed,
}

impl GameRuntime {
    /// Handles `ActionUse` (`0x45`): C4 basic-action ids (0x00 sit/stand toggle,
    /// 0x01 walk/run toggle), documented guards for pet/mount/manufacture/recommend
    /// actions, and the summon control actions in `summon::on_action_use`.
    pub(super) fn on_action_use_request(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        action_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        // JS `actor.isDead()` emits `ActionFailed` before `BasicAction` returns,
        // so every dead-actor basic action answers `ActionFailed`.
        let Some((char_id, _)) = actor_in_world(state, conn_id) else {
            return;
        };
        if !actor_alive_and_moving(state, char_id).is_some_and(|(alive, _)| alive) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        // BasicAction.js rejects when `EffectRestrictions.canUseBasicAction` is
        // false (control impairments or Fake Death).
        let now_ms = state.wall_clock.now_ms();
        if state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| super::effects::basic_action_blocked(s, now_ms))
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        match action_id {
            0x00 => self.on_basic_sit_stand(state, conn_id, outbound),
            0x01 => self.on_basic_walk_run(state, conn_id, outbound),
            0x10 | 0x16 => {
                // Pet attack (legacy 0x10 / modern 0x16): no native pet attack
                // command exists; answer like a missing pet.
                send_action_failed_in_world(state, conn_id, outbound);
            }
            0x13 => {
                // Pet unsummon to control item: native summons have no control item.
                send_action_failed_in_world(state, conn_id, outbound);
            }
            0x26 => {
                // Strider mount/dismount: no native mount state yet.
                send_action_failed_in_world(state, conn_id, outbound);
            }
            0x25 | 0x33 => {
                // Dwarven/general manufacture opens RecipeShopManageList; the
                // manufacture-shop domain is not implemented natively yet.
                send_action_failed_in_world(state, conn_id, outbound);
            }
            0x28 => {
                // Recommend without selection: recommendations are not persisted yet.
                send_action_failed_in_world(state, conn_id, outbound);
            }
            _ => super::summon::on_action_use(state, conn_id, action_id, outbound),
        }
    }

    /// ActionUse 0x00: toggle sit/stand like JS `BasicAction.sitAndStand`.
    fn on_basic_sit_stand(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, seated_now)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|session| {
                let actor = session.actor.as_ref()?;
                Some((actor.char_id, actor.seated))
            })
        else {
            return;
        };
        let Some((alive, moving)) = actor_alive_and_moving(state, char_id) else {
            return;
        };
        if !alive {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if moving || actor_is_busy_for_posture(state, conn_id, char_id) {
            // Reference queues the posture request while hits/casts/motion play;
            // the native hot world rejects it cleanly instead of mutating mid-action.
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if super::private_store::set_posture(state, conn_id, !seated_now, outbound) {
            // Seated/standing passives (148, 1297) and the hot-world regen state
            // multiplier change with posture; rebuild the actor stats/UserInfo.
            let _ = refresh_actor_equipment_and_stats(
                &self.world_data,
                &self.store,
                state,
                conn_id,
                true,
                true,
                false,
                outbound,
            );
        }
    }

    /// ActionUse 0x01: toggle walk/run, broadcast `WalkAndRun` (0x2e) to self and
    /// viewers, then refresh self `UserInfo` and viewer `CharInfo`.
    fn on_basic_walk_run(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, _)) = actor_in_world(state, conn_id) else {
            return;
        };
        let Some((alive, _)) = actor_alive_and_moving(state, char_id) else {
            return;
        };
        if !alive {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let walking = match state.sessions.get_mut(&conn_id) {
            Some(session) => {
                session.walking = !session.walking;
                session.walking
            }
            None => return,
        };
        // C4 WalkAndRun movement: 0 = walking, 1 = running (sent after the toggle).
        let walk_pkt = encode_walk_and_run(char_id as i32, i32::from(!walking));
        broadcast_to_player_and_viewers(state, conn_id, &walk_pkt, outbound);
        let refreshed = refresh_actor_equipment_and_stats(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            true,
            true,
            false,
            outbound,
        );
        // A buff refresh already updates a mid-leg destination speed; the
        // WalkAndRun toggle must do the same so the active leg continues at
        // the newly selected gait's collective speed without resetting its path.
        if let Some((_, view)) = refreshed {
            if let Some(snap) = state.hot_world.get_entity(char_id as u32) {
                if (snap.flags & FLAG_MOVING) != 0 {
                    let active_speed = if walking {
                        view.walk_speed
                    } else {
                        view.run_speed
                    };
                    let _ = state.hot_world.set_destination(
                        char_id as u32,
                        snap.dest_x,
                        snap.dest_y,
                        snap.dest_z,
                        active_speed as f32,
                    );
                }
            }
        }
    }

    /// Handles `Appeared` (`0x30`): recomputes the local actor and broadcasts the
    /// viewer-visible `CharInfo` (`UserInfo` to self, `CharInfo` to known actors).
    pub(super) fn on_appeared(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let in_world = state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.phase == ConnPhase::InWorld && s.actor.is_some());
        if !in_world {
            return;
        }
        let _ = refresh_actor_equipment_and_stats(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            true,
            true,
            false,
            outbound,
        );
    }

    /// Handles `SocialAction` (`0x1b`): broadcasts `SocialAction` (`0x2d`) to the
    /// actor and its viewers. Dead, moving or mid-action actors silently ignore it.
    pub(super) fn on_social_action(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        action_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, _)) = actor_in_world(state, conn_id) else {
            return;
        };
        // SocialAction.js rejects control-impaired and fake-dead actors with ActionFailed.
        let now_ms = state.wall_clock.now_ms();
        if state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| super::effects::basic_action_blocked(s, now_ms))
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let Some((alive, moving)) = actor_alive_and_moving(state, char_id) else {
            return;
        };
        if !alive || moving || actor_is_busy_for_posture(state, conn_id, char_id) {
            return;
        }
        let pkt = encode_social_action(char_id as i32, action_id);
        broadcast_to_player_and_viewers(state, conn_id, &pkt, outbound);
    }

    /// Handles `ChangeWaitType` (`0x1d`): C4 wait type 0 = sit, 1 = stand.
    /// Rejects already-matching posture and busy actors with `ActionFailed`.
    pub(super) fn on_change_wait_type(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        wait_type: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if wait_type != 0 && wait_type != 1 {
            return;
        }
        let Some((char_id, seated_now)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|session| {
                let actor = session.actor.as_ref()?;
                Some((actor.char_id, actor.seated))
            })
        else {
            return;
        };
        let Some((alive, moving)) = actor_alive_and_moving(state, char_id) else {
            return;
        };
        if !alive {
            return;
        }
        // ChangeWaitType is the explicit sit/stand request; reject it under the
        // same BasicAction impairment / Fake Death gate.
        let now_ms = state.wall_clock.now_ms();
        if state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| super::effects::basic_action_blocked(s, now_ms))
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let target_seated = wait_type == 0;
        if target_seated == seated_now {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if moving || actor_is_busy_for_posture(state, conn_id, char_id) {
            // The reference server queues sit/stand while a cast, swing or movement
            // plays; the native hot world does not implement that queue yet, so it
            // rejects cleanly instead of mutating posture mid-action.
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if super::private_store::set_posture(state, conn_id, target_seated, outbound) {
            let _ = refresh_actor_equipment_and_stats(
                &self.world_data,
                &self.store,
                state,
                conn_id,
                true,
                true,
                false,
                outbound,
            );
        }
    }

    /// Handles `StartRotating` (`0x4a`): the reference server ignores rotation start
    /// requests (no server-side rotation state), so this is an explicit no-op.
    pub(super) fn on_start_rotating(&self) {}

    /// Handles `FinishRotating` (`0x4b`): explicit no-op matching the reference server.
    pub(super) fn on_finish_rotating(&self) {}

    /// Handles `ShowMap` (`0xcd`): replies `ShowMap` (`0x9d`) with the C4 map id.
    pub(super) fn on_show_map(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if actor_in_world(state, conn_id).is_none() {
            return;
        }
        let pkt = encode_show_map(SHOW_MAP_ID);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    /// Handles `TrashItem` (`0x59`): deletes `count` units from item `id`, refreshes
    /// stats/equipment when a worn item disappears, and always refreshes `ItemsList`.
    pub(super) fn on_trash_item(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        id: i32,
        count: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let fail = encode_action_failed();
        let Some((char_id, is_alive, blocked)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|session| {
                let actor = session.actor.as_ref()?;
                let snap = state.hot_world.get_entity(actor.char_id as u32)?;
                let blocked = actor.private_store_type != 0
                    || session.active_enchant_item.is_some()
                    || session.active_merchant_trade.is_some();
                Some((actor.char_id, (snap.flags & FLAG_ALIVE) != 0, blocked))
            })
        else {
            return;
        };
        if !is_alive || blocked || count < 1 || id <= 0 {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let item_id = i64::from(id);
        let outcome = {
            let Ok(mut store) = self.store.lock() else {
                return;
            };
            if let Some(character) = store.character_by_id(char_id) {
                let before_armor_set_ids = armor_set_skill_ids_for_items(&character.items);
                match character.items.iter().find(|it| it.id == item_id && it.amount > 0) {
                    None => TrashOutcome::Failed,
                    Some(item) => {
                        let stackable = self
                            .world_data
                            .item_wire
                            .get(&item.self_id)
                            .is_some_and(|wire| wire.stackable);
                        match store.consume_item(char_id, item_id, i64::from(count), stackable) {
                            Ok(consume_outcome) => {
                                let after_items = store
                                    .character_by_id(char_id)
                                    .map(|ch| ch.items)
                                    .unwrap_or_default();
                                let learned_skills = store.skills_for_character(char_id);
                                TrashOutcome::Done {
                                    outcome: consume_outcome,
                                    before_armor_set_ids,
                                    after_items,
                                    learned_skills,
                                }
                            }
                            Err(_) => TrashOutcome::Failed,
                        }
                    }
                }
            } else {
                TrashOutcome::Failed
            }
        };
        let TrashOutcome::Done {
            outcome,
            before_armor_set_ids,
            after_items,
            learned_skills,
        } = outcome
        else {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        match outcome {
            ConsumeItemOutcome::Deleted { was_equipped, .. } => {
                if was_equipped {
                    let after_armor_set_ids = armor_set_skill_ids_for_items(&after_items);
                    if after_armor_set_ids != before_armor_set_ids {
                        let skills_pkt =
                            build_skills_list_packet(&learned_skills, &after_armor_set_ids);
                        queue_send(&mut state.sessions, conn_id, &skills_pkt, outbound);
                    }
                }
                let _ = refresh_actor_equipment_and_stats(
                    &self.world_data,
                    &self.store,
                    state,
                    conn_id,
                    was_equipped,
                    was_equipped,
                    true,
                    outbound,
                );
                if !was_equipped {
                    // JS deleteItem: ItemsList then syncActorLoad -> StatusUpdate.
                    send_self_load_status_update(state, conn_id, outbound);
                }
            }
            ConsumeItemOutcome::Updated(_) => {
                let _ = refresh_actor_equipment_and_stats(
                    &self.world_data,
                    &self.store,
                    state,
                    conn_id,
                    false,
                    false,
                    true,
                    outbound,
                );
                send_self_load_status_update(state, conn_id, outbound);
            }
        }
    }

    /// Handles `ExtendedAutoSoulShot` (`0xd0` sub-opcode 5): toggles auto-shot state
    /// for an owned soulshot/spiritshot compatible with the equipped weapon's grade.
    ///
    /// Native combat does not consume shot charges yet, so this wires the C4 protocol
    /// toggle and `ExAutoSoulShot` (`0xfe/0x12`) reply without charging the first shot.
    pub(super) fn on_auto_soul_shot(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        item_id: i32,
        enabled: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, alive, weapon_rank)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|session| {
                let actor = session.actor.as_ref()?;
                let snap = state.hot_world.get_entity(actor.char_id as u32)?;
                let weapon_self_id = if actor.paperdoll[7].self_id != 0 {
                    actor.paperdoll[7].self_id
                } else {
                    actor.paperdoll[14].self_id
                };
                let rank = u32::try_from(weapon_self_id)
                    .ok()
                    .and_then(|wid| self.world_data.static_world.get_item_meta(wid))
                    .map(|meta| normalize_rank(&meta.rank))
                    .unwrap_or("none");
                Some((actor.char_id, (snap.flags & FLAG_ALIVE) != 0, rank))
            })
        else {
            return;
        };
        if !alive || (enabled != 0 && enabled != 1) || item_id <= 0 {
            return;
        }
        let Some(kind) = shot_kind(item_id) else {
            return;
        };
        if !shot_compatible_with_weapon(kind, item_id, weapon_rank) {
            return;
        }
        let owns = {
            let Ok(store) = self.store.lock() else {
                return;
            };
            store.character_by_id(char_id).is_some_and(|character| {
                character
                    .items
                    .iter()
                    .any(|item| i32::try_from(item.self_id).ok() == Some(item_id) && item.amount > 0)
            })
        };
        if !owns {
            return;
        }

        if let Some(session) = state.sessions.get_mut(&conn_id) {
            if enabled == 1 {
                session.auto_soulshots.insert(item_id);
            } else {
                session.auto_soulshots.remove(&item_id);
            }
        }
        let pkt = encode_auto_soul_shot(item_id, enabled == 1);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    /// Handles `ExtendedRequest` (`0xd0`) sub-opcodes other than AutoSoulShot (`5`):
    /// the reference server ignores them, so this is an explicit no-op.
    pub(super) fn on_extended_other(&self) {}

    /// Handles `UserCommand` (`0xaa`): C4 clan-war list commands `88/89/90` answer
    /// with the system line; other commands are ignored like the reference handler.
    pub(super) fn on_user_command(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        command: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if !matches!(command, 88..=90) {
            return;
        }
        let Some((char_id, name)) = actor_in_world(state, conn_id) else {
            return;
        };
        let pkt = encode_speak(
            char_id as i32,
            CHAT_SYSTEM,
            &name,
            "No clans on this war list.",
        );
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    /// Handles `ShowBoard` (`0x57`): the native server does not expose a player
    /// community board yet, so an in-world request fails visibly.
    pub(super) fn on_show_board(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `Recommend` (`0xb9`): recommendation state is not persisted in the
    /// native schema yet, so an in-world request fails visibly.
    pub(super) fn on_recommend(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        _target_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `CrystallizeItem` (`0x72`): crystallize has no native domain yet.
    pub(super) fn on_crystallize_item(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        _object_id: i32,
        _count: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `MultiSellChoose` (`0xa7`): luxury-shop multi-sell has no native domain yet.
    pub(super) fn on_multi_sell_choose(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        _list_id: i32,
        _entry_id: i32,
        _amount: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `AddTradeItem` (`0x16`): native player-to-player escrow trade is not
    /// implemented (see `on_trade_request`), so the request fails visibly.
    pub(super) fn on_add_trade_item(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        _trade_id: i32,
        _object_id: i32,
        _count: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `DismissParty` (`0x2b`): no native party companions exist yet.
    pub(super) fn on_dismiss_party(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `OustPartyMember` (`0x2c`): no native party companions exist yet.
    pub(super) fn on_oust_party_member(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        _name: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `PetRename` (`0x89`): pet inventory/rename has no native domain yet.
    pub(super) fn on_pet_rename(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        _name: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `PetUseItem` (`0x8a`): pet item use has no native domain yet.
    pub(super) fn on_pet_use_item(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        _object_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `PetDepositItem` (`0x8b`): pet inventory transfer has no native domain yet.
    pub(super) fn on_pet_deposit_item(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        _object_id: i32,
        _amount: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `PetWithdrawItem` (`0x8c`): pet inventory transfer has no native domain yet.
    pub(super) fn on_pet_withdraw_item(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        _object_id: i32,
        _amount: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `PrivateStoreManageBuy` (`0x90`): only player sell stores exist natively.
    pub(super) fn on_private_store_manage_buy(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `PrivateStoreListBuy` (`0x91`): a malformed/short publish packet is
    /// ignored like the reference handler; a well-formed publish fails because the
    /// native server has no buy-store domain.
    pub(super) fn on_private_store_list_buy(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        rows_flat: Option<Vec<i32>>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if rows_flat.is_none() {
            return;
        }
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `PrivateStoreQuitBuy` (`0x93`): no buy-store manages state.
    pub(super) fn on_private_store_quit_buy(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `PrivateStoreSell` (`0x96`): selling into another player's buy store
    /// has no native domain yet.
    pub(super) fn on_private_store_sell(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        _parsed: Option<(i32, Vec<i32>)>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `RecipeShopManageList` (`0xb0`): manufacture shop has no native domain yet.
    pub(super) fn on_recipe_shop_manage_list(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `RecipeShopMessageSet` (`0xb1`): manufacture shop has no native domain yet.
    pub(super) fn on_recipe_shop_message_set(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        _title: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `RecipeShopListSet` (`0xb2`): malformed packets are ignored; a valid
    /// publish fails because the manufacture shop is not implemented natively.
    pub(super) fn on_recipe_shop_list_set(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        pairs_flat: Option<Vec<i32>>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if pairs_flat.is_none() {
            return;
        }
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `RecipeShopManageQuit` (`0xb3`): the reference handler is silent when
    /// the actor is not in manufacture-manage mode, which is always true natively.
    pub(super) fn on_recipe_shop_manage_quit(&self) {}

    /// Handles `RecipeShopMakeInfo` (`0xb5`): manufacture shop has no native domain yet.
    pub(super) fn on_recipe_shop_make_info(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        _crafter_id: i32,
        _recipe_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `RecipeShopMakeItem` (`0xb6`): manufacture shop has no native domain yet.
    pub(super) fn on_recipe_shop_make_item(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        _crafter_id: i32,
        _recipe_id: i32,
        _unknown: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `RecipeShopManagePrev` (`0xb7`): a player with no viewed manufacture
    /// crafter gets `ActionFailed` (the native server has no manufacture window).
    pub(super) fn on_recipe_shop_manage_prev(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `HennaList` (`0xba`): henna has no native domain yet.
    pub(super) fn on_henna_list(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `HennaItemInfo` (`0xbb`): henna has no native domain yet.
    pub(super) fn on_henna_item_info(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        _symbol_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `HennaEquip` (`0xbc`): henna has no native domain yet.
    pub(super) fn on_henna_equip(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        _symbol_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        send_action_failed_in_world(state, conn_id, outbound);
    }

    /// Handles `RequestStartPledgeWar` (`0x4d`) / `RequestStopPledgeWar` (`0x4f`):
    /// clan-war runtime actions are not implemented natively; answer with the C4
    /// clan-war system line and `ActionFailed` like a rejected war request.
    pub(super) fn on_clan_war_request(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        name: Option<&str>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, actor_name)) = actor_in_world(state, conn_id) else {
            return;
        };
        let text = if name.is_some() {
            "Clan war: war failed."
        } else {
            "Clan war: invalid clan name."
        };
        let pkt = encode_speak(char_id as i32, CHAT_SYSTEM, &actor_name, text);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
    }
}
