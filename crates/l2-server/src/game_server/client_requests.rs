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

use l2_c4_protocol::social_responses::encode_show_board;
use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_auto_soul_shot, encode_console_text, encode_show_map,
    encode_social_action, encode_speak, encode_walk_and_run, ConsoleParam,
};
use l2_hot_world_core::{FLAG_ALIVE, FLAG_MOVING};
use l2_hot_combat_core::shots::{self as shot_rules, ShotKind};

use crate::persistence::{PetitionError, RecommendError, MAX_PETITIONS_PER_DAY};

use super::items::refresh_actor_equipment_and_stats;
use super::npc_dialog::html_esc;
use super::*;

const SHOW_MAP_ID: i32 = 1665;
const CHAT_SYSTEM: i32 = 10;
const SOCIAL_ACTION_MIN_PLAYER_ID: i32 = 2;
const SOCIAL_ACTION_MAX_PLAYER_ID: i32 = 14;
const SYSMSG_INVALID_TARGET: i32 = 144;
const SYSMSG_REC_SELF: i32 = 829;
const SYSMSG_REC_GIVEN: i32 = 830;
const SYSMSG_REC_RECEIVED: i32 = 831;
const SYSMSG_REC_DUPLICATE: i32 = 832;
const SYSMSG_REC_EXHAUSTED: i32 = 833;
const SYSMSG_REC_LEVEL: i32 = 898;
const SYSMSG_REC_TARGET_FULL: i32 = 1188;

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

impl GameRuntime {
    /// Handles `ActionUse` (`0x45`): C4 basic-action ids (0x00 sit/stand toggle,
    /// 0x01 walk/run toggle), documented guards for pet/mount/manufacture/recommend
    /// actions, and the summon control actions in `summon::on_action_use`.
    pub(super) fn on_action_use_request(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        action_id: i32,
        ctrl: bool,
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
            0x13 => {
                // Pet unsummon to control item: native summons have no control item.
                send_action_failed_in_world(state, conn_id, outbound);
            }
            0x26 => {
                if !super::siege::try_dismount_wyvern_with_refresh(
                    Some((&self.world_data, &self.store)),
                    state,
                    conn_id,
                    now_ms,
                    outbound,
                ) {
                    super::summon::toggle_mount_strider(
                        &self.world_data,
                        &self.store,
                        state,
                        conn_id,
                        now_ms,
                        outbound,
                    );
                }
            }
            0x25 => {
                // Dwarven manufacture opens RecipeShopManageList in dwarven mode.
                self.on_recipe_shop_manage_list(state, conn_id, Some(true), outbound);
            }
            0x33 => {
                // General/common manufacture opens RecipeShopManageList in common mode.
                self.on_recipe_shop_manage_list(state, conn_id, Some(false), outbound);
            }
            0x28 => {
                // Recommend currently selected target (falls back to ActionFailed when none selected).
                let target_id = state
                    .sessions
                    .get(&conn_id)
                    .and_then(|s| s.target_id)
                    .unwrap_or(0);
                self.on_recommend(state, conn_id, target_id, outbound);
            }
            _ => super::summon::on_action_use_with_store(
                &self.world_data,
                state,
                conn_id,
                action_id,
                ctrl,
                Some(&self.store),
                outbound,
            ),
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

    /// Handles `SocialAction` (`0x1b`): validates player emote ID (`2..=14`) and
    /// posture/store/fishing restrictions, then broadcasts `SocialAction` (`0x2d`)
    /// to the actor and its viewers. Dead, moving or mid-action actors silently ignore it.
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
        if !(SOCIAL_ACTION_MIN_PLAYER_ID..=SOCIAL_ACTION_MAX_PLAYER_ID).contains(&action_id) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        // SocialAction.js rejects control-impaired, fake-dead, seated, store, and fishing actors.
        let now_ms = state.wall_clock.now_ms();
        let posture_or_effect_blocked = state.sessions.get(&conn_id).is_some_and(|s| {
            super::effects::basic_action_blocked(s, now_ms)
                || s.fishing.is_some()
                || s.actor
                    .as_ref()
                    .is_some_and(|a| a.seated || a.private_store_type != 0)
        });
        if posture_or_effect_blocked {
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

    /// Handles `TrashItem` (`0x59`): enforces C4 actor/item destroy guards
    /// (dead, private store, enchant, merchant/P2P trade, warehouse, manufacture
    /// shop, equipped, pet-locked, hero weapons, castle regalia), deletes
    /// `count` units atomically, and refreshes `ItemsList` + load `StatusUpdate`.
    pub(super) fn on_trash_item(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        id: i32,
        count: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let fail = encode_action_failed();
        let Some((char_id, blocked)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|session| {
                let actor = session.actor.as_ref()?;
                let snap = state.hot_world.get_entity(actor.char_id as u32)?;
                let blocked = l2_items_core::eligibility::is_destroy_actor_blocked(
                    (snap.flags & FLAG_ALIVE) == 0,
                    actor.private_store_type != 0,
                    session.active_enchant_item.is_some(),
                    session.active_merchant_trade.is_some(),
                    session.active_trade.is_some(),
                    session.active_warehouse.is_some(),
                    session.manufacture_shop.is_some(),
                );
                Some((actor.char_id, blocked))
            })
        else {
            return;
        };
        if blocked || count < 1 || id <= 0 {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let item_id = i64::from(id);
        let destroyed = {
            let Ok(mut store) = self.store.lock() else {
                return;
            };
            let pet_locked =
                super::summon::is_pet_control_item_locked(state, &store, char_id, item_id);
            match store
                .character_by_id(char_id)
                .and_then(|ch| ch.items.into_iter().find(|it| it.id == item_id && it.amount > 0))
            {
                None => false,
                Some(item) => {
                    let hero_indestructible =
                        super::olympiad::is_hero_weapon_indestructible(item.self_id)
                            || super::olympiad::is_noblesse_tiara(item.self_id);
                    if !l2_items_core::eligibility::is_destroyable_item(
                        item.self_id,
                        item.amount,
                        item.equipped,
                        pet_locked,
                        hero_indestructible,
                    ) {
                        false
                    } else {
                        let stackable = self
                            .world_data
                            .item_wire
                            .get(&item.self_id)
                            .is_some_and(|wire| wire.stackable);
                        store
                            .consume_item_taking_pet_data(
                                char_id,
                                item_id,
                                i64::from(count),
                                stackable,
                            )
                            .is_ok()
                    }
                }
            }
        };
        if !destroyed {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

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

    /// Handles `ExtendedAutoSoulShot` (`0xd0` sub-opcode 5): toggles auto-shot state
    /// for an owned soulshot/spiritshot compatible with the equipped weapon's grade.
    ///
    /// Enabling also performs the JS `chargeFirstShot`: when the matching loaded flag
    /// is clear it consumes the weapon per-action count, sets the loaded flag and
    /// broadcasts the shot item's 0x48 charge animation. Disabling only removes the
    /// auto flag and never unloads an already-loaded shot.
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
                let rank = super::shots::actor_weapon_rank(&self.world_data, actor);
                Some((actor.char_id, (snap.flags & FLAG_ALIVE) != 0, rank))
            })
        else {
            return;
        };
        if !alive || (enabled != 0 && enabled != 1) || item_id <= 0 {
            return;
        }
        let is_beast_shot = ShotKind::from_beast_item_id(item_id).is_some();
        if is_beast_shot {
            if enabled == 1 && state.npc_world.active_summon_for_owner(char_id).is_none() {
                return;
            }
        } else {
            let Some(kind) = ShotKind::from_item_id(item_id) else {
                return;
            };
            if !shot_rules::is_compatible(kind, item_id, weapon_rank.as_str()) {
                return;
            }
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
        if enabled == 1 {
            if is_beast_shot {
                super::shots::charge_first_beast_shot(
                    &self.world_data,
                    &self.store,
                    state,
                    conn_id,
                    item_id,
                    outbound,
                );
            } else {
                super::shots::charge_first_shot(
                    &self.world_data,
                    &self.store,
                    state,
                    conn_id,
                    item_id,
                    outbound,
                );
            }
        }
    }

    /// Handles `ExtendedRequest` (`0xd0`) sub-opcodes other than AutoSoulShot (`5`):
    /// the reference server ignores them, so this is an explicit no-op.
    pub(super) fn on_extended_other(&self) {}

    /// Handles `UserCommand` (`0xaa`): C4 `/unstuck` (`52`) starts recall skill
    /// `2099` (`Escape: 5 minutes`), clan-war list commands `88/89/90` answer
    /// with the system line; other commands are ignored.
    pub(super) fn on_user_command(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        command: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if command == 52 {
            let started = super::skills::start_recall_cast(
                &self.world_data,
                &self.store,
                state,
                conn_id,
                2099,
                1,
                || true,
                outbound,
            );
            if !started {
                send_action_failed_in_world(state, conn_id, outbound);
            }
            return;
        }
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

    /// Handles `ShowBoard` (`0x57`): emits C4 `ShowBoard` (`0x6e`) with the home page.
    pub(super) fn on_show_board(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if actor_in_world(state, conn_id).is_none() {
            return;
        }
        let html = render_bbs_home(self, state, conn_id);
        send_show_board(state, conn_id, &html, outbound);
    }

    /// Handles `RequestPetition` (`0x7f`): validates & persists the petition in the GM queue.
    pub(super) fn on_petition_submit(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        content: &str,
        kind: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, char_name)) = actor_in_world(state, conn_id) else {
            return;
        };
        let trimmed = content.trim();
        if !(1..=9).contains(&kind) || trimmed.is_empty() || utf16_count(trimmed) > MAX_PETITION_UTF16 {
            send_action_failed_in_world(state, conn_id, outbound);
            return;
        }
        let epoch_now_ms = state.epoch_now_ms();
        let outcome = {
            let Ok(mut st) = self.store.lock() else {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            };
            st.submit_petition_atomic(char_id, &char_name, kind, trimmed, epoch_now_ms)
        };
        match outcome {
            Ok(res) => {
                let msg = encode_console_text(
                    SYSMSG_PETITION_ACCEPTED,
                    &[ConsoleParam::Int { kind: 1, value: res.petition_id }],
                );
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
                let gm_conns: Vec<u64> = state
                    .sessions
                    .iter()
                    .filter_map(|(&cid, s)| {
                        (s.phase == ConnPhase::InWorld && s.actor.is_some() && s.gm_duty).then_some(cid)
                    })
                    .collect();
                let alert = encode_speak(
                    char_id as i32,
                    CHAT_SYSTEM,
                    &char_name,
                    &format!("New petition #{} from {char_name} (type {kind}): {trimmed}", res.petition_id),
                );
                for gm_conn in gm_conns {
                    queue_send(&mut state.sessions, gm_conn, &alert, outbound);
                }
            }
            Err(PetitionError::AlreadyActive) => {
                let fail = encode_action_failed();
                let msg = encode_console_text(SYSMSG_PETITION_ALREADY_SUBMITTED, &[]);
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
            }
            Err(PetitionError::DailyLimitReached) => {
                let fail = encode_action_failed();
                let msg = encode_console_text(
                    SYSMSG_PETITION_DAILY_LIMIT,
                    &[ConsoleParam::Int { kind: 1, value: MAX_PETITIONS_PER_DAY }],
                );
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
            }
            Err(_) => send_action_failed_in_world(state, conn_id, outbound),
        }
    }

    /// Handles `RequestPetitionCancel` (`0x80`): cancels the caller's active petition.
    pub(super) fn on_petition_cancel(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, _)) = actor_in_world(state, conn_id) else {
            return;
        };
        let epoch_now_ms = state.epoch_now_ms();
        let outcome = {
            let Ok(mut st) = self.store.lock() else {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            };
            st.cancel_petition_atomic(char_id, epoch_now_ms)
        };
        match outcome {
            Ok((_pid, remaining)) => {
                let msg = encode_console_text(
                    SYSMSG_PETITION_CANCELLED,
                    &[ConsoleParam::Int { kind: 1, value: remaining }],
                );
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
            }
            Err(PetitionError::NotFound) => {
                let fail = encode_action_failed();
                let msg = encode_console_text(SYSMSG_PETITION_NOT_SUBMITTED, &[]);
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
            }
            Err(_) => send_action_failed_in_world(state, conn_id, outbound),
        }
    }

    /// Handles `RequestGMList` (`0x81`): emits C4 `702` when empty or `703` + `704` per GM.
    pub(super) fn on_gm_list(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if actor_in_world(state, conn_id).is_none() {
            return;
        }
        let mut gms: Vec<String> = state
            .sessions
            .values()
            .filter(|s| s.phase == ConnPhase::InWorld && s.gm_duty)
            .filter_map(|s| s.actor.as_ref().map(|a| a.name.clone()))
            .collect();
        gms.sort();
        if gms.is_empty() {
            let msg = encode_console_text(SYSMSG_GM_LIST_EMPTY, &[]);
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
            return;
        }
        let header = encode_console_text(SYSMSG_GM_LIST_HEADER, &[]);
        queue_send(&mut state.sessions, conn_id, &header, outbound);
        for name in gms {
            let entry = encode_console_text(SYSMSG_GM_LIST_ENTRY, &[ConsoleParam::Text(&name)]);
            queue_send(&mut state.sessions, conn_id, &entry, outbound);
        }
    }

    /// Handles `Recommend` (`0xb9`): atomically increments the selected visible
    /// player's `evalScore`, decrements the recommender's daily `recRemain`,
    /// refreshes `UserInfo`/`CharInfo`, and emits C4 system messages (`829..=833`,
    /// `898`, `1188`, `144`). Failures emit `ActionFailed (0x25)` before the message.
    pub(super) fn on_recommend(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        target_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let fail_with_msg =
            |state: &mut WorldState, outbound: &mut Vec<OutboundCmd>, sys_msg_id: i32| {
                let fail = encode_action_failed();
                let msg = encode_console_text(sys_msg_id, &[]);
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
            };
        let Some((source_char_id, selected_target, knows_target)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let actor = s.actor.as_ref()?;
                let target_i64 = i64::from(target_id);
                Some((
                    actor.char_id,
                    s.target_id,
                    s.known_actors.contains(&target_i64),
                ))
            })
        else {
            return;
        };
        let target_char_id = i64::from(target_id);
        if target_char_id <= 0 {
            fail_with_msg(state, outbound, SYSMSG_INVALID_TARGET);
            return;
        }
        if target_char_id == source_char_id {
            fail_with_msg(state, outbound, SYSMSG_REC_SELF);
            return;
        }
        let Some(target_conn) = state.char_to_conn.get(&target_char_id).copied() else {
            fail_with_msg(state, outbound, SYSMSG_INVALID_TARGET);
            return;
        };
        let target_in_world = state
            .sessions
            .get(&target_conn)
            .is_some_and(|s| s.phase == ConnPhase::InWorld && s.actor.is_some());
        if !target_in_world || selected_target != Some(target_id) || !knows_target {
            fail_with_msg(state, outbound, SYSMSG_INVALID_TARGET);
            return;
        }
        let epoch_now_ms = state.epoch_now_ms();
        let outcome = {
            let Ok(mut st) = self.store.lock() else {
                return;
            };
            st.give_recommendation(source_char_id, target_char_id, epoch_now_ms)
        };
        match outcome {
            Ok(res) => {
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
                let _ = refresh_actor_equipment_and_stats(
                    &self.world_data,
                    &self.store,
                    state,
                    target_conn,
                    true,
                    true,
                    false,
                    outbound,
                );
                let sender_msg = encode_console_text(
                    SYSMSG_REC_GIVEN,
                    &[
                        ConsoleParam::Text(&res.target_name),
                        ConsoleParam::Int {
                            kind: 1,
                            value: res.source_rec_remain,
                        },
                    ],
                );
                let target_msg = encode_console_text(
                    SYSMSG_REC_RECEIVED,
                    &[ConsoleParam::Text(&res.source_name)],
                );
                queue_send(&mut state.sessions, conn_id, &sender_msg, outbound);
                queue_send(&mut state.sessions, target_conn, &target_msg, outbound);
            }
            Err(RecommendError::SelfEval) => fail_with_msg(state, outbound, SYSMSG_REC_SELF),
            Err(RecommendError::LevelTooLow) => fail_with_msg(state, outbound, SYSMSG_REC_LEVEL),
            Err(RecommendError::Duplicate) => fail_with_msg(state, outbound, SYSMSG_REC_DUPLICATE),
            Err(RecommendError::Exhausted) => fail_with_msg(state, outbound, SYSMSG_REC_EXHAUSTED),
            Err(RecommendError::TargetFull) => fail_with_msg(state, outbound, SYSMSG_REC_TARGET_FULL),
            Err(RecommendError::InvalidTarget | RecommendError::Io(_)) => {
                fail_with_msg(state, outbound, SYSMSG_INVALID_TARGET)
            }
        }
    }

    /// Handles `CrystallizeItem` (`0x72`).
    pub(super) fn on_crystallize_item(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        object_id: i32,
        count: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        super::items::handle_crystallize_item(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            object_id,
            count,
            outbound,
        );
    }

    /// Handles `PetRename` (`0x89`).
    pub(super) fn on_pet_rename(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        name: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        super::summon::on_pet_rename(&self.world_data, &self.store, state, conn_id, name, outbound);
    }

    /// Handles `PetUseItem` (`0x8a`).
    pub(super) fn on_pet_use_item(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        object_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        super::summon::on_pet_use_item(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            object_id,
            outbound,
        );
    }

    /// Handles `PetDepositItem` (`0x8b`).
    pub(super) fn on_pet_deposit_item(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        object_id: i32,
        amount: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        super::summon::on_pet_deposit_item(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            object_id,
            amount,
            outbound,
        );
    }

    /// Handles `PetWithdrawItem` (`0x8c`).
    pub(super) fn on_pet_withdraw_item(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        object_id: i32,
        amount: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        super::summon::on_pet_withdraw_item(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            object_id,
            amount,
            outbound,
        );
    }

    /// Handles `HennaList` (`0xba`).
    pub(super) fn on_henna_list(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        super::henna::send_henna_equip_list(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            outbound,
        );
    }

    /// Handles `HennaItemInfo` (`0xbb`).
    pub(super) fn on_henna_item_info(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        symbol_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        super::henna::send_henna_item_info(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            symbol_id,
            outbound,
        );
    }

    /// Handles `HennaEquip` (`0xbc`).
    pub(super) fn on_henna_equip(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        symbol_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        super::henna::equip_henna(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            symbol_id,
            outbound,
        );
    }

    /// Handles `HennaRemoveList` (`0xbd`).
    pub(super) fn on_henna_remove_list(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        super::henna::send_henna_remove_list(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            outbound,
        );
    }

    /// Handles `HennaItemRemoveInfo` (`0xbe`).
    pub(super) fn on_henna_item_remove_info(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        symbol_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        super::henna::send_henna_item_remove_info(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            symbol_id,
            outbound,
        );
    }

    /// Handles `HennaRemove` (`0xbf`).
    pub(super) fn on_henna_remove(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        symbol_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        super::henna::remove_henna(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            symbol_id,
            outbound,
        );
    }

    /// Handles `DlgAnswer` (`0xc5`).
    pub(super) fn on_dlg_answer(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        message_id: i32,
        answer: i32,
        requester_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        super::skills::on_dlg_answer(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            message_id,
            answer,
            requester_id,
            outbound,
        );
    }
}

const MAX_BBS_MEMO_TITLE_UTF16: usize = 64;
const MAX_BBS_MEMO_BODY_UTF16: usize = 512;
const MAX_BBS_NOTICE_UTF16: usize = 512;
const MAX_BBS_FAV_TITLE_UTF16: usize = 48;
const MAX_BBS_FAV_BYPASS_UTF16: usize = 96;
const MAX_PETITION_UTF16: usize = 255;

const SYSMSG_PETITION_ACCEPTED: i32 = 389;
const SYSMSG_PETITION_ALREADY_SUBMITTED: i32 = 390;
const SYSMSG_GM_LIST_EMPTY: i32 = 702;
const SYSMSG_GM_LIST_HEADER: i32 = 703;
const SYSMSG_GM_LIST_ENTRY: i32 = 704;
const SYSMSG_PETITION_DAILY_LIMIT: i32 = 733;
const SYSMSG_PETITION_CANCELLED: i32 = 736;
const SYSMSG_PETITION_NOT_SUBMITTED: i32 = 738;

fn utf16_count(s: &str) -> usize {
    s.encode_utf16().count()
}

fn region_name_for_xy(x: f64, y: f64) -> &'static str {
    if x < -55_000.0 && y > 200_000.0 {
        "Talking Island"
    } else if x > 20_000.0 && x < 70_000.0 && y > 20_000.0 && y < 75_000.0 {
        "Elven Village"
    } else if x > -10_000.0 && x < 35_000.0 && y < 30_000.0 && y > -10_000.0 {
        "Dark Elven Village"
    } else if x < -25_000.0 && y < -90_000.0 {
        "Orc Village"
    } else if x > 100_000.0 && y < -160_000.0 {
        "Dwarven Village"
    } else if x < -60_000.0 && y > 130_000.0 {
        "Gludin"
    } else if x < 0.0 && y > 100_000.0 {
        "Gludio"
    } else if x < 45_000.0 && y > 110_000.0 {
        "Dion"
    } else if x > 60_000.0 && x < 110_000.0 && y > 120_000.0 && y < 180_000.0 {
        "Giran"
    } else if x > 80_000.0 && y > 180_000.0 {
        "Heine"
    } else if x > 55_000.0 && x < 110_000.0 && y > 20_000.0 && y < 90_000.0 {
        "Oren"
    } else if x > 105_000.0 && y > 60_000.0 && y < 110_000.0 {
        "Hunters Village"
    } else if x > 120_000.0 && y < -10_000.0 {
        "Goddard"
    } else if x > 20_000.0 && x < 65_000.0 && y < -20_000.0 {
        "Rune"
    } else if x > 115_000.0 && y >= -10_000.0 && y <= 60_000.0 {
        "Aden"
    } else {
        "Other Territory"
    }
}

fn send_show_board(state: &mut WorldState, conn_id: u64, html: &str, outbound: &mut Vec<OutboundCmd>) {
    let pkt = encode_show_board(true, html);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

fn render_bbs_home(runtime: &GameRuntime, state: &WorldState, conn_id: u64) -> String {
    let (char_name, level) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .map(|a| (a.name.as_str(), a.level))
        .unwrap_or(("Adventurer", 1));
    let online_players = state
        .sessions
        .values()
        .filter(|s| s.phase == ConnPhase::InWorld && s.actor.is_some())
        .count();
    let clan_count = runtime
        .store
        .lock()
        .map(|st| st.fetch_clans().len())
        .unwrap_or(0);
    format!(
        "<html><body><center><font color=\"LEVEL\">Community Board</font></center><br>\
         Welcome, {} (Lv.{}).<br>\
         Online players: {}<br>\
         Registered clans: {}<br><br>\
         <a action=\"bypass _bbsloc\">Region List</a><br>\
         <a action=\"bypass _bbsclan\">Clan Board</a><br>\
         <a action=\"bypass _bbsmemo\">Memo Board</a><br>\
         <a action=\"bypass _bbsfriends\">Friends &amp; Blocks</a><br>\
         <a action=\"bypass _bbsgetfav\">Favorites</a><br>\
         <a action=\"bypass _bbsmail\">Mail</a>\
         </body></html>",
        html_esc(char_name),
        level,
        online_players,
        clan_count,
    )
}

fn render_bbs_region(state: &WorldState) -> String {
    let mut players: Vec<(String, i32, &'static str)> = Vec::new();
    let mut counts: std::collections::BTreeMap<&'static str, usize> = std::collections::BTreeMap::new();
    for s in state.sessions.values() {
        if s.phase != ConnPhase::InWorld {
            continue;
        }
        let Some(actor) = s.actor.as_ref() else {
            continue;
        };
        let region = state
            .hot_world
            .get_entity(actor.char_id as u32)
            .map_or("Other Territory", |snap| region_name_for_xy(f64::from(snap.x), f64::from(snap.y)));
        *counts.entry(region).or_insert(0) += 1;
        players.push((actor.name.clone(), actor.level, region));
    }
    players.sort_by(|a, b| a.0.cmp(&b.0));
    let mut html = format!(
        "<html><body><center><font color=\"LEVEL\">Region List</font></center><br>\
         Total online: {}<br><br>",
        players.len()
    );
    for (region, count) in &counts {
        html.push_str(&format!("{}: {}<br>", html_esc(region), count));
    }
    html.push_str("<br><font color=\"LEVEL\">Online Adventurers</font><br>");
    for (name, level, region) in players.iter().take(40) {
        html.push_str(&format!(
            "{} (Lv.{}) - {}<br>",
            html_esc(name),
            level,
            html_esc(region)
        ));
    }
    html.push_str("</body></html>");
    html
}

fn render_bbs_favorites(runtime: &GameRuntime, char_id: i64) -> String {
    let favs = runtime
        .store
        .lock()
        .ok()
        .and_then(|st| st.fetch_bbs_favorites(char_id).ok())
        .unwrap_or_default();
    let mut html = String::from(
        "<html><body><center><font color=\"LEVEL\">Favorites</font></center><br>",
    );
    if favs.is_empty() {
        html.push_str("No favorites saved.<br>");
    } else {
        for fav in &favs {
            html.push_str(&format!(
                "<a action=\"bypass {}\">{}</a><br>",
                html_esc(&fav.bypass),
                html_esc(&fav.title)
            ));
        }
    }
    html.push_str("</body></html>");
    html
}

fn render_bbs_clan(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let sub = parts.get(1).copied().unwrap_or("");
    let now_ms = state.epoch_now_ms();
    match sub {
        "" => {
            let (clans, my_clan_id) = {
                let Ok(st) = runtime.store.lock() else {
                    send_action_failed_in_world(state, conn_id, outbound);
                    return;
                };
                let mine = st.character_by_id(char_id).map_or(0, |c| c.clan_id);
                let rows: Vec<(i64, String, i32, usize)> = st
                    .fetch_clans()
                    .into_iter()
                    .map(|c| {
                        let members = st.fetch_clan_members(c.id).len();
                        (c.id, c.name, c.level, members)
                    })
                    .collect();
                (rows, mine)
            };
            let mut html = String::from(
                "<html><body><center><font color=\"LEVEL\">Clan Board</font></center><br>",
            );
            if my_clan_id > 0 {
                html.push_str("<a action=\"bypass _bbsclan notice\">My Clan Notice</a><br><br>");
            }
            if clans.is_empty() {
                html.push_str("No clans registered.<br>");
            } else {
                for (cid, cname, level, members) in clans.iter().take(40) {
                    html.push_str(&format!(
                        "<a action=\"bypass _bbsclan view {cid}\">{}</a> (Lv.{level}, {members} members)<br>",
                        html_esc(cname)
                    ));
                }
            }
            html.push_str("</body></html>");
            send_show_board(state, conn_id, &html, outbound);
        }
        "view" => {
            let Some(clan_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()).filter(|&id| id > 0) else {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            };
            let info = {
                let Ok(st) = runtime.store.lock() else {
                    send_action_failed_in_world(state, conn_id, outbound);
                    return;
                };
                st.clan_by_id(clan_id).map(|clan| {
                    let members = st.fetch_clan_members(clan_id).len();
                    let notice = st.get_clan_notice(clan_id).ok().flatten();
                    let is_member = st.character_by_id(char_id).is_some_and(|c| c.clan_id == clan_id);
                    (clan, members, notice, is_member)
                })
            };
            let Some((clan, members, notice, is_member)) = info else {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            };
            let mut html = format!(
                "<html><body><center><font color=\"LEVEL\">{}</font></center><br>\
                 Level: {} | Members: {}<br><br>",
                html_esc(&clan.name),
                clan.level,
                members
            );
            if let Some(n) = notice.filter(|n| n.enabled || is_member) {
                html.push_str(&format!(
                    "<font color=\"LEVEL\">Clan Notice ({}):</font><br>{}<br>",
                    if n.enabled { "enabled" } else { "disabled" },
                    html_esc(&n.notice)
                ));
            } else {
                html.push_str("No clan notice set.<br>");
            }
            if clan.leader_id == char_id {
                html.push_str("<br><a action=\"bypass _bbsclan notice\">Edit Notice</a><br>");
            }
            html.push_str("<br><a action=\"bypass _bbsclan\">Back to Clan List</a></body></html>");
            send_show_board(state, conn_id, &html, outbound);
        }
        "notice" => {
            let info = {
                let Ok(st) = runtime.store.lock() else {
                    send_action_failed_in_world(state, conn_id, outbound);
                    return;
                };
                let clan_id = st.character_by_id(char_id).map_or(0, |c| c.clan_id);
                if clan_id <= 0 {
                    None
                } else {
                    st.clan_by_id(clan_id).map(|c| {
                        let notice = st.get_clan_notice(clan_id).ok().flatten();
                        (c, notice)
                    })
                }
            };
            let Some((clan, notice)) = info else {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            };
            let current_text = notice.as_ref().map(|n| n.notice.as_str()).unwrap_or("");
            let enabled = notice.as_ref().is_some_and(|n| n.enabled);
            let edit_controls = if clan.leader_id == char_id {
                "<br><edit var=\"notice\" width=240 height=16 length=512><br>\
                 <a action=\"bypass _bbsclan setnotice 1 $notice\">Save &amp; Enable</a> | \
                 <a action=\"bypass _bbsclan setnotice 0 $notice\">Save &amp; Disable</a><br>"
            } else {
                ""
            };
            let html = format!(
                "<html><body><center><font color=\"LEVEL\">Clan Notice - {}</font></center><br>\
                 Status: {}<br>Notice: {}<br>{}\
                 <a action=\"bypass _bbsclan view {}\">View Clan Page</a><br>\
                 <a action=\"bypass _bbsclan\">Back to Clan List</a></body></html>",
                html_esc(&clan.name),
                if enabled { "enabled" } else { "disabled" },
                html_esc(current_text),
                edit_controls,
                clan.id
            );
            send_show_board(state, conn_id, &html, outbound);
        }
        "setnotice" => {
            let Some(enabled) = parts.get(2).and_then(|flag| match *flag {
                "1" | "on" => Some(true),
                "0" | "off" => Some(false),
                _ => None,
            }) else {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            };
            let notice_text = parts.get(3..).map(|rest| rest.join(" ")).unwrap_or_default();
            let notice_trimmed = notice_text.trim();
            if utf16_count(notice_trimmed) > MAX_BBS_NOTICE_UTF16 || (enabled && notice_trimmed.is_empty()) {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            }
            let saved_clan_id = {
                let Ok(mut st) = runtime.store.lock() else {
                    send_action_failed_in_world(state, conn_id, outbound);
                    return;
                };
                let clan_id = st.character_by_id(char_id).map_or(0, |c| c.clan_id);
                let is_leader = clan_id > 0
                    && st.clan_by_id(clan_id).is_some_and(|c| c.leader_id == char_id);
                if !is_leader {
                    None
                } else if st
                    .set_clan_notice(clan_id, notice_trimmed, enabled, now_ms)
                    .is_ok()
                {
                    Some(clan_id)
                } else {
                    None
                }
            };
            let Some(clan_id) = saved_clan_id else {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            };
            let html = format!(
                "<html><body><center><font color=\"LEVEL\">Clan Notice Updated</font></center><br>\
                 Status: {}<br>Notice: {}<br>\
                 <a action=\"bypass _bbsclan view {clan_id}\">View Clan Page</a></body></html>",
                if enabled { "enabled" } else { "disabled" },
                html_esc(notice_trimmed)
            );
            send_show_board(state, conn_id, &html, outbound);
        }
        _ => send_action_failed_in_world(state, conn_id, outbound),
    }
}

fn render_bbs_memo(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let sub = parts.get(1).copied().unwrap_or("");
    let now_ms = state.epoch_now_ms();
    match sub {
        "" => {
            let memos = runtime
                .store
                .lock()
                .ok()
                .and_then(|st| st.fetch_bbs_memos(char_id).ok())
                .unwrap_or_default();
            let mut html = String::from(
                "<html><body><center><font color=\"LEVEL\">Memo Board</font></center><br>",
            );
            if memos.is_empty() {
                html.push_str("No memos saved.<br>");
            } else {
                for m in &memos {
                    html.push_str(&format!(
                        "<a action=\"bypass _bbsmemo view {}\">{}</a> [<a action=\"bypass _bbsmemo del {}\">Delete</a>]<br>",
                        m.id,
                        html_esc(&m.title),
                        m.id
                    ));
                }
            }
            html.push_str("</body></html>");
            send_show_board(state, conn_id, &html, outbound);
        }
        "add" => {
            let joined = parts.get(2..).map(|r| r.join(" ")).unwrap_or_default();
            let Some((raw_title, raw_body)) = joined.split_once('|') else {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            };
            let title = raw_title.trim();
            let body = raw_body.trim();
            let title_len = utf16_count(title);
            let body_len = utf16_count(body);
            if title_len == 0
                || title_len > MAX_BBS_MEMO_TITLE_UTF16
                || body_len == 0
                || body_len > MAX_BBS_MEMO_BODY_UTF16
            {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            }
            let created = runtime
                .store
                .lock()
                .ok()
                .and_then(|mut st| st.create_bbs_memo(char_id, title, body, now_ms).ok())
                .flatten();
            let Some(memo_id) = created else {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            };
            let html = format!(
                "<html><body><center><font color=\"LEVEL\">Memo Saved</font></center><br>\
                 Memo #{memo_id}: {}<br>{}<br>\
                 <a action=\"bypass _bbsmemo\">Back to Memos</a></body></html>",
                html_esc(title),
                html_esc(body)
            );
            send_show_board(state, conn_id, &html, outbound);
        }
        "view" => {
            let Some(memo_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()).filter(|&id| id > 0) else {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            };
            let memo = runtime
                .store
                .lock()
                .ok()
                .and_then(|st| st.get_bbs_memo(char_id, memo_id).ok())
                .flatten();
            let Some(m) = memo else {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            };
            let html = format!(
                "<html><body><center><font color=\"LEVEL\">{}</font></center><br>\
                 Memo #{}<br>{}<br><br>\
                 <a action=\"bypass _bbsmemo del {}\">Delete</a> | \
                 <a action=\"bypass _bbsmemo\">Back to Memos</a></body></html>",
                html_esc(&m.title),
                m.id,
                html_esc(&m.body),
                m.id
            );
            send_show_board(state, conn_id, &html, outbound);
        }
        "del" => {
            let Some(memo_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()).filter(|&id| id > 0) else {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            };
            let deleted = runtime
                .store
                .lock()
                .ok()
                .and_then(|mut st| st.delete_bbs_memo(char_id, memo_id).ok())
                .unwrap_or(false);
            if !deleted {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            }
            let html = String::from(
                "<html><body><center><font color=\"LEVEL\">Memo Deleted</font></center><br>\
                 <a action=\"bypass _bbsmemo\">Back to Memos</a></body></html>",
            );
            send_show_board(state, conn_id, &html, outbound);
        }
        _ => send_action_failed_in_world(state, conn_id, outbound),
    }
}

fn render_bbs_friends(runtime: &GameRuntime, state: &WorldState, char_id: i64) -> String {
    let (friends, blocks, all_block) = {
        let Ok(st) = runtime.store.lock() else {
            return "<html><body>Friends list unavailable.</body></html>".to_string();
        };
        let f = st.list_friends(char_id).unwrap_or_default();
        let (b, all) = st.load_blocks(char_id).unwrap_or_default();
        (f, b, all)
    };
    let mut html = String::from(
        "<html><body><center><font color=\"LEVEL\">Friends &amp; Blocks</font></center><br>",
    );
    html.push_str(&format!("Block all whispers: {}<br><br>", if all_block { "ON" } else { "OFF" }));
    html.push_str("<font color=\"LEVEL\">Friends</font><br>");
    if friends.is_empty() {
        html.push_str("No friends added.<br>");
    } else {
        for (fid, fname) in &friends {
            let online = state.char_to_conn.contains_key(fid);
            html.push_str(&format!(
                "{} - {}<br>",
                html_esc(fname),
                if online { "Online" } else { "Offline" }
            ));
        }
    }
    html.push_str("<br><font color=\"LEVEL\">Blocked</font><br>");
    if blocks.is_empty() {
        html.push_str("No blocked characters.<br>");
    } else {
        for (_, bname) in &blocks {
            html.push_str(&format!("{}<br>", html_esc(bname)));
        }
    }
    html.push_str("</body></html>");
    html
}


const MAX_BBS_MAIL_TITLE_UTF16: usize = 64;
const MAX_BBS_MAIL_BODY_UTF16: usize = 512;
const MAX_PETITION_PREVIEW_CHARS: usize = 80;
const MAX_PETITION_QUEUE_FETCH: usize = 200;

fn render_bbs_mail(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    char_name: &str,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let sub = parts.get(1).copied().unwrap_or("");
    let now_ms = state.epoch_now_ms();
    match sub {
        "" => {
            let inbox = runtime
                .store
                .lock()
                .ok()
                .and_then(|st| st.fetch_bbs_mail_inbox(char_id).ok())
                .unwrap_or_default();
            let mut html = String::from(
                "<html><body><center><font color=\"LEVEL\">Mail Inbox</font></center><br>",
            );
            if inbox.is_empty() {
                html.push_str("Your mailbox is empty.<br>");
            } else {
                for m in &inbox {
                    let tag = if m.is_read { "[Read]" } else { "[New]" };
                    html.push_str(&format!(
                        "{tag} <a action=\"bypass _bbsmail view {}\">{}</a> from {} [<a action=\"bypass _bbsmail del {}\">Delete</a>]<br>",
                        m.id,
                        html_esc(&m.title),
                        html_esc(&m.sender_name),
                        m.id
                    ));
                }
            }
            html.push_str("</body></html>");
            send_show_board(state, conn_id, &html, outbound);
        }
        "send" => {
            let Some(recipient_name) = parts.get(2).copied().map(str::trim).filter(|s| !s.is_empty()) else {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            };
            let joined = parts.get(3..).map(|r| r.join(" ")).unwrap_or_default();
            let Some((raw_title, raw_body)) = joined.split_once('|') else {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            };
            let title = raw_title.trim();
            let body = raw_body.trim();
            let tlen = utf16_count(title);
            let blen = utf16_count(body);
            if tlen == 0 || tlen > MAX_BBS_MAIL_TITLE_UTF16 || blen == 0 || blen > MAX_BBS_MAIL_BODY_UTF16 {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            }
            let sent = {
                let Ok(mut st) = runtime.store.lock() else {
                    send_action_failed_in_world(state, conn_id, outbound);
                    return;
                };
                st.send_bbs_mail_atomic(char_id, char_name, recipient_name, title, body, now_ms)
            };
            let Ok((mail_id, recipient_id, canonical_name)) = sent else {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            };
            let html = format!(
                "<html><body><center><font color=\"LEVEL\">Mail Sent</font></center><br>\
                 Mail #{mail_id} sent to {}: {}<br>{}<br>\
                 <a action=\"bypass _bbsmail\">Back to Inbox</a></body></html>",
                html_esc(&canonical_name),
                html_esc(title),
                html_esc(body)
            );
            send_show_board(state, conn_id, &html, outbound);
            if let Some(&target_conn) = state.char_to_conn.get(&recipient_id)
                && recipient_id != char_id
            {
                let note = encode_speak(
                    char_id as i32,
                    CHAT_SYSTEM,
                    char_name,
                    &format!("You received new Community Board mail from {char_name}."),
                );
                queue_send(&mut state.sessions, target_conn, &note, outbound);
            }
        }
        "view" => {
            let Some(mail_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()).filter(|&id| id > 0) else {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            };
            let mail = runtime
                .store
                .lock()
                .ok()
                .and_then(|mut st| st.get_bbs_mail_and_mark_read(char_id, mail_id).ok())
                .flatten();
            let Some(m) = mail else {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            };
            let del_link = if m.recipient_id == char_id {
                format!("<a action=\"bypass _bbsmail del {}\">Delete</a> | ", m.id)
            } else {
                String::new()
            };
            let html = format!(
                "<html><body><center><font color=\"LEVEL\">{}</font></center><br>\
                 Mail #{} | From: {} | To: {}<br>{}<br><br>\
                 {del_link}<a action=\"bypass _bbsmail\">Back to Inbox</a></body></html>",
                html_esc(&m.title),
                m.id,
                html_esc(&m.sender_name),
                html_esc(&m.recipient_name),
                html_esc(&m.body)
            );
            send_show_board(state, conn_id, &html, outbound);
        }
        "del" => {
            let Some(mail_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()).filter(|&id| id > 0) else {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            };
            let deleted = runtime
                .store
                .lock()
                .ok()
                .and_then(|mut st| st.delete_bbs_mail(char_id, mail_id).ok())
                .unwrap_or(false);
            if !deleted {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            }
            let html = String::from(
                "<html><body><center><font color=\"LEVEL\">Mail Deleted</font></center><br>\
                 <a action=\"bypass _bbsmail\">Back to Inbox</a></body></html>",
            );
            send_show_board(state, conn_id, &html, outbound);
        }
        _ => send_action_failed_in_world(state, conn_id, outbound),
    }
}

fn petition_preview(content: &str) -> String {
    let mut chars = content.chars();
    let snippet: String = chars.by_ref().take(MAX_PETITION_PREVIEW_CHARS).collect();
    if chars.next().is_some() {
        format!("{snippet}...")
    } else {
        snippet
    }
}

fn render_petition_queue_page(
    rows: &[crate::persistence::PetitionRecord],
    requested_page: usize,
) -> String {
    let page_budget = super::npc_dialog::MAX_NPC_HTML_CHARS.saturating_sub(256);
    if rows.is_empty() {
        return "<html><body><center><font color=\"LEVEL\">GM Petition Queue (0)</font></center><br>No active petitions.<br></body></html>".to_string();
    }
    let formatted: Vec<String> = rows
        .iter()
        .map(|p| {
            let preview = petition_preview(&p.content);
            format!(
                "#{} [{}] {} (type {}): {} \
                 <a action=\"bypass petition-gm accept {}\">Accept</a> \
                 <a action=\"bypass petition-gm close {}\">Close</a><br>",
                p.id,
                html_esc(&p.status),
                html_esc(&p.char_name),
                p.kind,
                html_esc(&preview),
                p.id,
                p.id
            )
        })
        .collect();
    let mut pages: Vec<Vec<&str>> = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    let mut cur_units: usize = 128;
    for row in &formatted {
        let row_units = utf16_count(row);
        if !cur.is_empty() && cur_units.saturating_add(row_units) > page_budget {
            pages.push(cur);
            cur = Vec::new();
            cur_units = 128;
        }
        cur.push(row.as_str());
        cur_units = cur_units.saturating_add(row_units);
    }
    if !cur.is_empty() {
        pages.push(cur);
    }
    let total_pages = pages.len();
    let page_idx = requested_page.min(total_pages.saturating_sub(1));
    let mut html = format!(
        "<html><body><center><font color=\"LEVEL\">GM Petition Queue ({}) - Page {}/{total_pages}</font></center><br>",
        rows.len(),
        page_idx + 1,
    );
    for row in &pages[page_idx] {
        html.push_str(row);
    }
    if total_pages > 1 {
        html.push_str("<br>");
        if page_idx > 0 {
            html.push_str(&format!(
                "<a action=\"bypass petition-gm list {}\">Previous</a> ",
                page_idx - 1
            ));
        }
        if page_idx + 1 < total_pages {
            html.push_str(&format!(
                "<a action=\"bypass petition-gm list {}\">Next</a>",
                page_idx + 1
            ));
        }
        html.push_str("<br>");
    }
    html.push_str("</body></html>");
    html
}

/// Handles Community Board bypass tabs (`_bbshome`, `_bbsgetfav`, `_bbsaddfav`,
/// `_bbsloc`, `_bbsclan`, `_bbsmemo`, `_bbsmail`, `_bbsfriends`).
pub(super) fn handle_bypass_bbs(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, char_name)) = actor_in_world(state, conn_id) else {
        return;
    };
    let cmd = parts.first().copied().unwrap_or("");
    match cmd {
        "_bbshome" => {
            let html = render_bbs_home(runtime, state, conn_id);
            send_show_board(state, conn_id, &html, outbound);
        }
        "_bbsgetfav" => {
            let html = render_bbs_favorites(runtime, char_id);
            send_show_board(state, conn_id, &html, outbound);
        }
        "_bbsaddfav" => {
            let title = parts.get(1).copied().unwrap_or("Home").trim();
            let target = parts.get(2).copied().unwrap_or("_bbshome").trim();
            let safe_target = target.starts_with("_bbs")
                && target
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
            let title_len = utf16_count(title);
            let target_len = utf16_count(target);
            if !safe_target
                || title_len == 0
                || title_len > MAX_BBS_FAV_TITLE_UTF16
                || target_len > MAX_BBS_FAV_BYPASS_UTF16
            {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            }
            let added = runtime
                .store
                .lock()
                .ok()
                .and_then(|mut st| st.add_bbs_favorite(char_id, title, target).ok())
                .flatten();
            if added.is_none() {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            }
            let html = render_bbs_favorites(runtime, char_id);
            send_show_board(state, conn_id, &html, outbound);
        }
        "_bbsloc" => {
            let html = render_bbs_region(state);
            send_show_board(state, conn_id, &html, outbound);
        }
        "_bbsclan" => render_bbs_clan(runtime, state, conn_id, char_id, parts, outbound),
        "_bbsmemo" => render_bbs_memo(runtime, state, conn_id, char_id, parts, outbound),
        "_bbsmail" => render_bbs_mail(runtime, state, conn_id, char_id, &char_name, parts, outbound),
        "_bbsfriends" => {
            let html = render_bbs_friends(runtime, state, char_id);
            send_show_board(state, conn_id, &html, outbound);
        }
        _ => send_action_failed_in_world(state, conn_id, outbound),
    }
}

/// Handles `bypass admin-gm-duty on|off` (gated behind `.admin` panel or active GM duty).
pub(super) fn handle_bypass_admin_gm_duty(
    _runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, char_name, authorized)) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| {
            let actor = s.actor.as_ref()?;
            Some((actor.char_id, actor.name.clone(), s.active_admin_panel || s.gm_duty))
        })
    else {
        return;
    };
    if !authorized {
        send_action_failed_in_world(state, conn_id, outbound);
        return;
    }
    let Some(enabled) = parts.get(1).and_then(|v| match *v {
        "on" | "1" => Some(true),
        "off" | "0" => Some(false),
        _ => None,
    }) else {
        send_action_failed_in_world(state, conn_id, outbound);
        return;
    };
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.gm_duty = enabled;
    }
    let msg = encode_speak(
        char_id as i32,
        CHAT_SYSTEM,
        &char_name,
        if enabled { "GM duty enabled." } else { "GM duty disabled." },
    );
    queue_send(&mut state.sessions, conn_id, &msg, outbound);
}

/// Handles `bypass petition-gm [list|accept <id>|close <id>]` for on-duty GMs / `.admin`.
pub(super) fn handle_bypass_petition_gm(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((handler_id, handler_name, authorized)) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| {
            let actor = s.actor.as_ref()?;
            Some((actor.char_id, actor.name.clone(), s.active_admin_panel || s.gm_duty))
        })
    else {
        return;
    };
    if !authorized {
        send_action_failed_in_world(state, conn_id, outbound);
        return;
    }
    let action = parts.get(1).copied().unwrap_or("list");
    let now_ms = state.epoch_now_ms();
    match action {
        "list" => {
            let page = match parts.get(2) {
                None => 0,
                Some(raw) => match raw.parse::<usize>() {
                    Ok(v) => v,
                    Err(_) => {
                        send_action_failed_in_world(state, conn_id, outbound);
                        return;
                    }
                },
            };
            let rows = runtime
                .store
                .lock()
                .ok()
                .and_then(|st| st.list_active_petitions(MAX_PETITION_QUEUE_FETCH).ok())
                .unwrap_or_default();
            let html = render_petition_queue_page(&rows, page);
            super::npc_dialog::send_npc_html(
                &mut state.sessions,
                conn_id,
                handler_id as u32,
                &html,
                outbound,
            );
        }
        "accept" | "close" => {
            let Some(petition_id) = parts.get(2).and_then(|s| s.parse::<i32>().ok()).filter(|&id| id > 0) else {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            };
            let target_status = if action == "accept" { "in_progress" } else { "closed" };
            let res = {
                let Ok(mut st) = runtime.store.lock() else {
                    send_action_failed_in_world(state, conn_id, outbound);
                    return;
                };
                st.transition_petition_status(petition_id, handler_id, target_status, now_ms)
            };
            let Ok((petitioner_id, petitioner_name)) = res else {
                send_action_failed_in_world(state, conn_id, outbound);
                return;
            };
            let gm_note = encode_speak(
                handler_id as i32,
                CHAT_SYSTEM,
                &handler_name,
                &format!("Petition #{petition_id} ({petitioner_name}) -> {target_status}."),
            );
            queue_send(&mut state.sessions, conn_id, &gm_note, outbound);
            if let Some(&target_conn) = state.char_to_conn.get(&petitioner_id) {
                let text = if action == "accept" {
                    format!("GM {handler_name} has accepted petition #{petition_id}.")
                } else {
                    format!("GM {handler_name} has closed petition #{petition_id}.")
                };
                let player_note = encode_speak(handler_id as i32, CHAT_SYSTEM, &handler_name, &text);
                queue_send(&mut state.sessions, target_conn, &player_note, outbound);
            }
        }
        _ => send_action_failed_in_world(state, conn_id, outbound),
    }
}

#[cfg(test)]
mod d9_social_tests {
    use super::*;
    use crate::persistence::PetitionRecord;

    #[test]
    fn petition_queue_html_stays_within_npc_html_limit_with_escaped_max_rows() {
        let rows: Vec<PetitionRecord> = (1..=32)
            .map(|id| PetitionRecord {
                id,
                char_id: i64::from(id),
                char_name: format!("Player{id}"),
                kind: 3,
                content: "\"".repeat(MAX_PETITION_UTF16),
                status: "pending".to_string(),
                day: 1,
                handler_char_id: None,
                created_at: 1,
                updated_at: 1,
            })
            .collect();
        let page0 = render_petition_queue_page(&rows, 0);
        assert!(utf16_count(&page0) <= super::super::npc_dialog::MAX_NPC_HTML_CHARS);
        assert!(page0.contains("#1 [pending]"));
        assert!(!page0.contains("Page is too large"));
        let mut seen_32 = false;
        for p in 0..8 {
            let html = render_petition_queue_page(&rows, p);
            assert!(
                utf16_count(&html) <= super::super::npc_dialog::MAX_NPC_HTML_CHARS,
                "page {p} overflowed MAX_NPC_HTML_CHARS: {}",
                utf16_count(&html)
            );
            if html.contains("#32 [pending]") {
                seen_32 = true;
            }
        }
        assert!(seen_32, "pagination must expose petition #32");
        assert!(page0.contains("petition-gm list 1"), "page 0 must link to Next page");
    }
}
