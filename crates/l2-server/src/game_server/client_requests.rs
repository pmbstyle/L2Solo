//! Wired simple C4 client requests and explicit guards for request families whose
//! domain features are not implemented in the native server yet.
//!
//! Implemented client-visible handlers:
//! - `Appeared` (0x30): resend computed `UserInfo` + viewer `CharInfo`
//! - `ChangeWaitType` (0x1d): sit / stand with `ChangeWaitType` broadcast
//! - `SocialAction` (0x1b): social/emote broadcast
//! - `TrashItem` (0x59): inventory delete + `ItemsList`/equipment refresh
//! - `ExtendedAutoSoulShot` (0xd0/5): auto-shot toggle state + `ExAutoSoulShot`
//! - `UserCommand` (0xaa): C4 slash commands (`0, 52, 61, 62, 77, 81, 88..=90, 93, 96, 97, 99, 100, 102, 109`)
//! - `ShowMap` (0xcd): `ShowMap` (0x9d) response
//!
//! Explicit guards: every remaining decoded variant whose full feature is still
//! outside the native domain answers `ActionFailed` (`0x25`) or is a documented
//! no-op, so no client request silently falls through the dispatcher.

use l2_c4_protocol::ex_responses::{
    encode_ex_mail_arrived, encode_ex_show_quest_info, encode_ex_show_quest_mark,
};
use l2_c4_protocol::s2c_world_responses::encode_net_ping;
use l2_c4_protocol::social_responses::encode_show_board;
use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_auto_soul_shot, encode_console_text, encode_show_map_with_period,
    encode_social_action, encode_speak, encode_walk_and_run, ConsoleParam,
};
use l2_hot_world_core::{FLAG_ALIVE, FLAG_MOVING};
use l2_hot_combat_core::shots::{self as shot_rules, ShotKind};

use crate::persistence::{PetitionError, RecommendError, MAX_PETITIONS_PER_DAY};

use super::items::refresh_actor_equipment_and_stats;
use super::npc_dialog::html_esc;
use super::*;

const SYSMSG_NOT_IN_CLAN: i32 = 238;
const SYSMSG_LINE_SEPARATOR: i32 = 490;
const SYSMSG_WAR_SEPARATOR: i32 = 501;
const SYSMSG_NO_SERVITORS_OR_PETS: i32 = 574;
const SYSMSG_LOC_NEAR_TI: i32 = 910;
const SYSMSG_TIME_DAY: i32 = 927;
const SYSMSG_TIME_NIGHT: i32 = 928;
const SYSMSG_PARTY_INFO_HEADER: i32 = 1030;
const SYSMSG_WAR_CLAN_WITH_ALLY: i32 = 1200;
const SYSMSG_WAR_CLAN_NO_ALLY: i32 = 1202;
const SYSMSG_WAR_ATTACK_HEADER: i32 = 1571;
const SYSMSG_WAR_UNDER_ATTACK_HEADER: i32 = 1572;
const SYSMSG_WAR_NO_ATTACK_CLAN: i32 = 1573;
const SYSMSG_WAR_NO_UNDER_ATTACK_CLAN: i32 = 1574;
const SYSMSG_CC_INFO_HEADER: i32 = 1590;
const SYSMSG_WAR_LIST_HEADER: i32 = 1612;
const SYSMSG_WAR_LIST_EMPTY: i32 = 1613;
const SYSMSG_FATIGUE_NONE: i32 = 1644;
const SYSMSG_OLYMPIAD_STAT: i32 = 1673;
const SYSMSG_OLYMPIAD_NOBLESSE_ONLY: i32 = 1674;
const SYSMSG_CC_NO_PERMISSION: i32 = 1679;
const SYSMSG_CC_DISMISS_CREATOR_ONLY: i32 = 1682;
const SYSMSG_CC_LEAVE_LEADER_ONLY: i32 = 1683;
const SYSMSG_SIEGE_STATUS_NOBLESSE_LEADER_ONLY: i32 = 1694;

fn town_key_to_loc_sysmsg(key: &str) -> i32 {
    match key {
        "ti_village" => 910,
        "gludin_village" => 911,
        "gludio_town" => 912,
        "elven_village" => 914,
        "de_village" => 915,
        "dion_town" => 916,
        "floran_village" => 917,
        "giran_town" => 918,
        "orc_village" => 920,
        "dwarven_village" => 921,
        "oren_town" => 922,
        "hunters_village" => 923,
        "aden_town" => 924,
        "innadril_town" => 926,
        "rune_town" => 1537,
        "goddard_town" => 1538,
        _ => SYSMSG_LOC_NEAR_TI,
    }
}

fn format_remaining_penalty(expiry_ms: i64, now_ms: i64) -> Option<String> {
    let remaining_ms = expiry_ms.saturating_sub(now_ms);
    if remaining_ms <= 0 {
        return None;
    }
    let total_mins = (remaining_ms + 59_999) / 60_000;
    let hours = total_mins / 60;
    let mins = total_mins % 60;
    Some(format!("{hours}h {mins:02}m remaining"))
}

fn send_console_msg(
    state: &mut WorldState,
    conn_id: u64,
    msg_id: i32,
    params: &[ConsoleParam<'_>],
    outbound: &mut Vec<OutboundCmd>,
) {
    let pkt = encode_console_text(msg_id, params);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}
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
        if let Some(snap) = state.hot_world.get_entity(char_id as u32) {
            let next_flags = if walking {
                snap.flags | l2_hot_world_core::FLAG_WALKING
            } else {
                snap.flags & !l2_hot_world_core::FLAG_WALKING
            };
            let _ = state.hot_world.set_flags(char_id as u32, next_flags);
        }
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

    /// Handles `Appearing` (`0x30`): ignores unsolicited packets and only flushes
    /// when a teleport arrival (`pending_appear` / `teleport_pending_until_ms`) or
    /// initial `EnterWorld` appearance (`awaiting_initial_appear`) is pending.
    pub(super) fn on_appeared(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let (has_pending_appear, has_pending_ttl, awaiting_initial) = {
            let Some(session) = state
                .sessions
                .get_mut(&conn_id)
                .filter(|s| s.phase == ConnPhase::InWorld && s.actor.is_some())
            else {
                return;
            };
            let pending_appear = session.pending_appear.is_some();
            let pending_ttl = session.teleport_pending_until_ms > 0;
            let initial = session.awaiting_initial_appear;
            if !pending_appear && !pending_ttl && !initial {
                return;
            }
            session.awaiting_initial_appear = false;
            (pending_appear, pending_ttl, initial)
        };
        if has_pending_appear {
            let _ = super::teleport::complete_pending_teleport(
                &self.world_data,
                &self.store,
                state,
                conn_id,
                self.opts.aoi_radius,
                self.opts.show_monster_level,
                outbound,
            );
            return;
        }
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.teleport_pending_until_ms = 0;
        }
        let _ = (has_pending_ttl, awaiting_initial);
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

    /// Handles `ShowMap` (`0xcd`): replies `ShowMiniMap` (`0x9d`, `cdc`) with map id and Seven Signs period.
    pub(super) fn on_show_map(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if actor_in_world(state, conn_id).is_none() {
            return;
        }
        let period = state.sim.seven_signs.period;
        let pkt = encode_show_map_with_period(SHOW_MAP_ID, period);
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
        let destroyed_self_id = {
            let Ok(mut store) = self.store.lock() else {
                return;
            };
            let pet_locked =
                super::summon::is_pet_control_item_locked(state, &store, char_id, item_id);
            match store
                .character_by_id(char_id)
                .and_then(|ch| ch.items.into_iter().find(|it| it.id == item_id && it.amount > 0))
            {
                None => None,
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
                        None
                    } else {
                        let stackable = self
                            .world_data
                            .item_wire
                            .get(&item.self_id)
                            .is_some_and(|wire| wire.stackable);
                        let self_id = item.self_id;
                        store
                            .consume_item_taking_pet_data(
                                char_id,
                                item_id,
                                i64::from(count),
                                stackable,
                            )
                            .ok()
                            .map(|_| self_id)
                    }
                }
            }
        };
        let Some(destroyed_self_id) = destroyed_self_id else {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        if destroyed_self_id == super::sepulchers::ITEM_CHAPEL_KEY
            && let Some(wing_idx) = state.sim.sepulchers.wing_for_char(char_id)
        {
            super::sepulchers::ensure_chapel_key_box_after_key_loss(
                &self.world_data,
                &self.store,
                state,
                wing_idx,
                outbound,
            );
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

    /// Handles `RequestNetPing` (`0xa8`): echoes `ping_id` via C4 `NetPing` (`0xd3`, `cd`).
    pub(super) fn on_net_ping(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        ping_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if actor_in_world(state, conn_id).is_none() {
            return;
        }
        let pkt = encode_net_ping(ping_id);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    /// Emits C4 `ExShowQuestInfo` (`0xfe:0x0019`, `ch`) to an in-world session.
    pub(super) fn send_ex_show_quest_info(
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if actor_in_world(state, conn_id).is_none() {
            return;
        }
        let pkt = encode_ex_show_quest_info();
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    /// Emits C4 `ExShowQuestMark` (`0xfe:0x001a`, `chd`) to an in-world session.
    pub(super) fn send_ex_show_quest_mark(
        state: &mut WorldState,
        conn_id: u64,
        quest_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if quest_id <= 0 || actor_in_world(state, conn_id).is_none() {
            return;
        }
        let pkt = encode_ex_show_quest_mark(quest_id);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    /// Handles `UserCommand` (`0xaa`): implements the 16 C4 656 slash commands using
    /// live world, party, clan, siege, mount, and Olympiad state.
    pub(super) fn on_user_command(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        command: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, _)) = actor_in_world(state, conn_id) else {
            return;
        };
        let now_ms = state.wall_clock.now_ms();
        match command {
            // /loc
            0 => {
                let Some(snap) = state.hot_world.get_entity(char_id as u32) else {
                    send_action_failed_in_world(state, conn_id, outbound);
                    return;
                };
                let x = f64_to_i32(f64::from(snap.x));
                let y = f64_to_i32(f64::from(snap.y));
                let z = f64_to_i32(f64::from(snap.z));
                let town = l2_world_data::restart::closest_town(x, y, Some(z));
                let msg_id = town_key_to_loc_sysmsg(town.key);
                send_console_msg(
                    state,
                    conn_id,
                    msg_id,
                    &[
                        ConsoleParam::Int { kind: 1, value: x },
                        ConsoleParam::Int { kind: 1, value: y },
                        ConsoleParam::Int { kind: 1, value: z },
                    ],
                    outbound,
                );
            }
            // /unstuck
            52 => {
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
            }
            // /mount
            61 => {
                if !actor_alive_and_moving(state, char_id).is_some_and(|(alive, _)| alive) {
                    send_action_failed_in_world(state, conn_id, outbound);
                    return;
                }
                let mounted = state
                    .sessions
                    .get(&conn_id)
                    .is_some_and(|s| s.mount_npc_id != 0);
                if mounted {
                    return;
                }
                if !state.npc_world.owner_to_summon.contains_key(&char_id) {
                    send_console_msg(state, conn_id, SYSMSG_NO_SERVITORS_OR_PETS, &[], outbound);
                    return;
                }
                super::summon::toggle_mount_strider(
                    &self.world_data,
                    &self.store,
                    state,
                    conn_id,
                    now_ms,
                    outbound,
                );
            }
            // /dismount
            62 => {
                let mounted = state
                    .sessions
                    .get(&conn_id)
                    .is_some_and(|s| s.mount_npc_id != 0);
                if !mounted {
                    return;
                }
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
            // /time
            77 => {
                let (hour, min, is_night) =
                    super::world_time::game_clock_hm_and_night(state.epoch_now_ms());
                let hh = format!("{hour:02}");
                let mm = format!("{min:02}");
                let msg_id = if is_night {
                    SYSMSG_TIME_NIGHT
                } else {
                    SYSMSG_TIME_DAY
                };
                send_console_msg(
                    state,
                    conn_id,
                    msg_id,
                    &[ConsoleParam::Text(&hh), ConsoleParam::Text(&mm)],
                    outbound,
                );
            }
            // /partyinfo
            81 => {
                send_console_msg(state, conn_id, SYSMSG_PARTY_INFO_HEADER, &[], outbound);
                if let Some((_, group)) = state.sim.parties.group_for_char(char_id) {
                    let dist_msg = 1031 + group.roster.distribution().clamp(0, 4);
                    send_console_msg(state, conn_id, dist_msg, &[], outbound);
                }
                send_console_msg(state, conn_id, SYSMSG_LINE_SEPARATOR, &[], outbound);
            }
            // /enemylist (88), /attackerlist (89), /clanwarlist (90)
            88..=90 => {
                let clan_id = state
                    .sessions
                    .get(&conn_id)
                    .and_then(|s| s.actor.as_ref().map(|a| a.clan_id))
                    .unwrap_or(0);
                if clan_id <= 0 {
                    send_console_msg(state, conn_id, SYSMSG_NOT_IN_CLAN, &[], outbound);
                    return;
                }
                let entries: Vec<(String, String)> = {
                    let Ok(st) = self.store.lock() else {
                        send_action_failed_in_world(state, conn_id, outbound);
                        return;
                    };
                    let wars = st.fetch_all_clan_wars().unwrap_or_default();
                    let outgoing: HashSet<i64> = wars
                        .iter()
                        .filter_map(|&(atk, def)| (atk == clan_id).then_some(def))
                        .collect();
                    let incoming: HashSet<i64> = wars
                        .iter()
                        .filter_map(|&(atk, def)| (def == clan_id).then_some(atk))
                        .collect();
                    let mut ids: Vec<i64> = match command {
                        88 => outgoing.difference(&incoming).copied().collect(),
                        89 => incoming.difference(&outgoing).copied().collect(),
                        _ => outgoing.intersection(&incoming).copied().collect(),
                    };
                    ids.sort_unstable();
                    ids.into_iter()
                        .filter_map(|oid| {
                            let c = st.clan_by_id(oid)?;
                            Some((c.name, c.ally_name))
                        })
                        .collect()
                };
                let (header_id, empty_id) = match command {
                    88 => (SYSMSG_WAR_ATTACK_HEADER, SYSMSG_WAR_NO_ATTACK_CLAN),
                    89 => (
                        SYSMSG_WAR_UNDER_ATTACK_HEADER,
                        SYSMSG_WAR_NO_UNDER_ATTACK_CLAN,
                    ),
                    _ => (SYSMSG_WAR_LIST_HEADER, SYSMSG_WAR_LIST_EMPTY),
                };
                if entries.is_empty() {
                    send_console_msg(state, conn_id, empty_id, &[], outbound);
                } else {
                    send_console_msg(state, conn_id, header_id, &[], outbound);
                    for (clan_name, ally_name) in entries {
                        if ally_name.is_empty() {
                            send_console_msg(
                                state,
                                conn_id,
                                SYSMSG_WAR_CLAN_NO_ALLY,
                                &[ConsoleParam::Text(&clan_name)],
                                outbound,
                            );
                        } else {
                            send_console_msg(
                                state,
                                conn_id,
                                SYSMSG_WAR_CLAN_WITH_ALLY,
                                &[
                                    ConsoleParam::Text(&clan_name),
                                    ConsoleParam::Text(&ally_name),
                                ],
                                outbound,
                            );
                        }
                    }
                    send_console_msg(state, conn_id, SYSMSG_WAR_SEPARATOR, &[], outbound);
                }
            }
            // /channeldelete
            93 => {
                let is_cc_leader = state
                    .sim
                    .parties
                    .command_channel_for_char(char_id)
                    .is_some_and(|cc| cc.leader_char_id == char_id);
                if !is_cc_leader {
                    send_console_msg(
                        state,
                        conn_id,
                        SYSMSG_CC_DISMISS_CREATOR_ONLY,
                        &[],
                        outbound,
                    );
                    return;
                }
                self.on_command_channel_command(state, conn_id, "leave", outbound);
            }
            // /channelleave
            96 => {
                let is_party_leader_in_cc = state
                    .sim
                    .parties
                    .group_for_char(char_id)
                    .is_some_and(|(pid, g)| {
                        g.roster.is_leader(char_id)
                            && state
                                .sim
                                .parties
                                .command_channel_for_party(pid)
                                .is_some()
                    });
                if !is_party_leader_in_cc {
                    send_console_msg(state, conn_id, SYSMSG_CC_LEAVE_LEADER_ONLY, &[], outbound);
                    return;
                }
                self.on_command_channel_command(state, conn_id, "leave", outbound);
            }
            // /channelinfo
            97 => {
                let party_count = state
                    .sim
                    .parties
                    .command_channel_for_char(char_id)
                    .map(|cc| cc.party_ids.len() as i32);
                let Some(total) = party_count else {
                    send_console_msg(state, conn_id, SYSMSG_CC_NO_PERMISSION, &[], outbound);
                    return;
                };
                send_console_msg(
                    state,
                    conn_id,
                    SYSMSG_CC_INFO_HEADER,
                    &[ConsoleParam::Int {
                        kind: 1,
                        value: total,
                    }],
                    outbound,
                );
                send_console_msg(state, conn_id, SYSMSG_WAR_SEPARATOR, &[], outbound);
            }
            // /siegestatus
            99 => {
                let clan_id = state
                    .sessions
                    .get(&conn_id)
                    .and_then(|s| s.actor.as_ref().map(|a| a.clan_id))
                    .unwrap_or(0);
                let is_noble = super::olympiad::is_noblesse(state, char_id);
                let is_leader = clan_id > 0
                    && self
                        .store
                        .lock()
                        .ok()
                        .and_then(|st| st.clan_by_id(clan_id))
                        .is_some_and(|c| c.leader_id == char_id);
                let active_entry = if is_noble && is_leader {
                    state.sim.sieges.iter().find_map(|castle| {
                        if !castle.active {
                            return None;
                        }
                        let side = if castle.owner_clan_id == Some(clan_id) {
                            Some("Defender")
                        } else {
                            castle
                                .registrations
                                .iter()
                                .find(|(cid, _)| *cid == clan_id)
                                .map(|(_, s)| {
                                    if s.eq_ignore_ascii_case("defender") {
                                        "Defender"
                                    } else {
                                        "Attacker"
                                    }
                                })
                        }?;
                        Some((super::siege::castle_name(castle.id), side))
                    })
                } else {
                    None
                };
                let Some((castle_name, side)) = active_entry else {
                    send_console_msg(
                        state,
                        conn_id,
                        SYSMSG_SIEGE_STATUS_NOBLESSE_LEADER_ONLY,
                        &[],
                        outbound,
                    );
                    return;
                };
                let html = format!(
                    "<html><body>Siege Status<br><br>\
                     Castle: {}<br1>\
                     Side: {side}<br1>\
                     Kills: 0<br1>\
                     Deaths: 0<br></body></html>",
                    html_esc(castle_name),
                );
                send_npc_html(&mut state.sessions, conn_id, char_id as u32, &html, outbound);
            }
            // /clanpenalty
            100 => {
                let epoch_now = state.epoch_now_ms();
                let clan_id = state
                    .sessions
                    .get(&conn_id)
                    .and_then(|s| s.actor.as_ref().map(|a| a.clan_id))
                    .unwrap_or(0);
                let mut rows: Vec<(&str, String)> = Vec::new();
                if let Ok(st) = self.store.lock() {
                    if let Some(ch) = st.character_by_id(char_id) {
                        if let Some(rem) =
                            format_remaining_penalty(ch.clan_join_expiry_time, epoch_now)
                        {
                            rows.push(("Unable to join a clan", rem));
                        }
                        if let Some(rem) =
                            format_remaining_penalty(ch.clan_create_expiry_time, epoch_now)
                        {
                            rows.push(("Unable to create a clan", rem));
                        }
                    }
                    if clan_id > 0 {
                        if let Some(clan) = st.clan_by_id(clan_id) {
                            if let Some(rem) =
                                format_remaining_penalty(clan.char_penalty_expiry_time, epoch_now)
                            {
                                rows.push(("Unable to accept new clan members", rem));
                            }
                            if let Some(rem) =
                                format_remaining_penalty(clan.dissolving_expiry_time, epoch_now)
                            {
                                rows.push(("Clan dissolution in progress", rem));
                            }
                            if clan.ally_id > 0 {
                                if let Some(ally) = st.alliance_by_id(clan.ally_id) {
                                    if let Some(rem) =
                                        format_remaining_penalty(ally.oust_penalty_expiry, epoch_now)
                                    {
                                        rows.push(("Alliance invite penalty", rem));
                                    }
                                }
                            }
                        }
                    }
                }
                let body = if rows.is_empty() {
                    "No penalty is imposed.".to_string()
                } else {
                    rows.into_iter()
                        .map(|(label, rem)| format!("{label}: {}", html_esc(&rem)))
                        .collect::<Vec<_>>()
                        .join("<br1>")
                };
                let html = format!("<html><body>Clan Penalty<br><br>{body}</body></html>");
                send_npc_html(&mut state.sessions, conn_id, char_id as u32, &html, outbound);
            }
            // /fatiguetime (disabled on NA C4 -> system message 1644 "none")
            102 => {
                send_console_msg(state, conn_id, SYSMSG_FATIGUE_NONE, &[], outbound);
            }
            // /olympiadstat
            109 => {
                let stats = self
                    .store
                    .lock()
                    .ok()
                    .and_then(|st| st.olympiad_noble(char_id).ok().flatten())
                    .filter(|row| row.is_noblesse)
                    .map(|row| {
                        (
                            row.competitions_won.clamp(0, i64::from(i32::MAX)) as i32,
                            row.competitions_lost.clamp(0, i64::from(i32::MAX)) as i32,
                            row.olympiad_points.clamp(0, i64::from(i32::MAX)) as i32,
                        )
                    });
                match stats {
                    Some((wins, defeats, points)) => {
                        send_console_msg(
                            state,
                            conn_id,
                            SYSMSG_OLYMPIAD_STAT,
                            &[
                                ConsoleParam::Int {
                                    kind: 1,
                                    value: wins,
                                },
                                ConsoleParam::Int {
                                    kind: 1,
                                    value: defeats,
                                },
                                ConsoleParam::Int {
                                    kind: 1,
                                    value: points,
                                },
                            ],
                            outbound,
                        );
                    }
                    None => {
                        send_console_msg(
                            state,
                            conn_id,
                            SYSMSG_OLYMPIAD_NOBLESSE_ONLY,
                            &[],
                            outbound,
                        );
                    }
                }
            }
            _ => send_action_failed_in_world(state, conn_id, outbound),
        }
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

fn require_clan_leader_for_bbs(
    runtime: &GameRuntime,
    char_id: i64,
) -> Option<(i64, String, Option<crate::persistence::BbsClanNoticeRecord>)> {
    let st = runtime.store.lock().ok()?;
    let clan_id = st.character_by_id(char_id).map_or(0, |c| c.clan_id);
    if clan_id <= 0 {
        return None;
    }
    let clan = st.clan_by_id(clan_id)?;
    if clan.leader_id != char_id {
        return None;
    }
    let notice = st.get_clan_notice(clan_id).ok().flatten();
    Some((clan.id, clan.name, notice))
}

fn render_bbs_clan_announce_write_form(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((clan_id, clan_name, notice)) = require_clan_leader_for_bbs(runtime, char_id) else {
        send_action_failed_in_world(state, conn_id, outbound);
        return;
    };
    let current_text = notice.as_ref().map_or("", |n| n.notice.as_str());
    let enabled = notice.as_ref().is_some_and(|n| n.enabled);
    let html = format!(
        "<html><body><center><font color=\"LEVEL\">Clan Notice Write Form - {}</font></center><br>\
         Current Status: {}<br>Current Notice: {}<br><br>\
         <edit var=\"notice\" width=240 height=16 length=512><br>\
         <a action=\"bypass _bbsclan setnotice 1 $notice\">Save &amp; Enable</a> | \
         <a action=\"bypass _bbsclan setnotice 0 $notice\">Save &amp; Disable</a><br><br>\
         <a action=\"bypass _clbbsadmi\">Back to Clan Admin</a> | \
         <a action=\"bypass _bbsclan view {clan_id}\">View Clan Page</a></body></html>",
        html_esc(&clan_name),
        if enabled { "enabled" } else { "disabled" },
        html_esc(current_text),
    );
    send_show_board(state, conn_id, &html, outbound);
}

fn render_bbs_clan_admin(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((clan_id, clan_name, notice)) = require_clan_leader_for_bbs(runtime, char_id) else {
        send_action_failed_in_world(state, conn_id, outbound);
        return;
    };
    let member_count = runtime
        .store
        .lock()
        .map(|st| st.fetch_clan_members(clan_id).len())
        .unwrap_or(0);
    let enabled = notice.as_ref().is_some_and(|n| n.enabled);
    let html = format!(
        "<html><body><center><font color=\"LEVEL\">Clan Board Administration - {}</font></center><br>\
         Members: {member_count} | Notice: {}<br><br>\
         <a action=\"bypass _announcepledgewriteform_\">Write Clan Announcement / Notice</a><br>\
         <a action=\"bypass _mailwritepledgeform_\">Write Clan Mail</a><br>\
         <a action=\"bypass _bbsclan view {clan_id}\">View Clan Page</a><br>\
         <a action=\"bypass _bbsclan\">Back to Clan List</a></body></html>",
        html_esc(&clan_name),
        if enabled { "enabled" } else { "disabled" },
    );
    send_show_board(state, conn_id, &html, outbound);
}

fn render_bbs_clan_mail_write_form(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    char_name: &str,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((clan_id, clan_name, _)) = require_clan_leader_for_bbs(runtime, char_id) else {
        send_action_failed_in_world(state, conn_id, outbound);
        return;
    };
    let sub = parts.get(1).copied().unwrap_or("");
    if sub.is_empty() {
        let html = format!(
            "<html><body><center><font color=\"LEVEL\">Clan Mail - {}</font></center><br>\
             Send a Community Board mail to all other members of your clan.<br><br>\
             Title: <edit var=\"title\" width=200 height=16 length=64><br>\
             Body: <edit var=\"body\" width=240 height=32 length=512><br>\
             <a action=\"bypass _mailwritepledgeform_ send $title|$body\">Send Clan Mail</a><br><br>\
             <a action=\"bypass _clbbsadmi\">Back to Clan Admin</a> | \
             <a action=\"bypass _bbsclan view {clan_id}\">View Clan Page</a></body></html>",
            html_esc(&clan_name),
        );
        send_show_board(state, conn_id, &html, outbound);
        return;
    }
    if sub != "send" {
        send_action_failed_in_world(state, conn_id, outbound);
        return;
    }
    let joined = parts.get(2..).map(|r| r.join(" ")).unwrap_or_default();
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
    let now_ms = state.epoch_now_ms();
    let batch = {
        let Ok(mut st) = runtime.store.lock() else {
            send_action_failed_in_world(state, conn_id, outbound);
            return;
        };
        let recipients: Vec<(i64, String)> = st
            .fetch_clan_members(clan_id)
            .into_iter()
            .filter(|m| m.id != char_id)
            .map(|m| (m.id, m.name))
            .collect();
        st.send_bbs_mail_batch_atomic(char_id, char_name, &recipients, title, body, now_ms)
    };
    let Ok((delivered_ids, skipped_full, skipped_other)) = batch else {
        send_action_failed_in_world(state, conn_id, outbound);
        return;
    };
    let skip_summary = if skipped_full > 0 || skipped_other > 0 {
        format!(
            "<br>Skipped: {skipped_full} (inbox full), {skipped_other} (error)."
        )
    } else {
        String::new()
    };
    let html = format!(
        "<html><body><center><font color=\"LEVEL\">Clan Mail Sent</font></center><br>\
         Delivered to {} member(s) of {}.{skip_summary}<br>Title: {}<br><br>\
         <a action=\"bypass _clbbsadmi\">Back to Clan Admin</a> | \
         <a action=\"bypass _bbsclan view {clan_id}\">View Clan Page</a></body></html>",
        delivered_ids.len(),
        html_esc(&clan_name),
        html_esc(title),
    );
    send_show_board(state, conn_id, &html, outbound);
    let mail_arrived_pkt = encode_ex_mail_arrived();
    for recipient_id in delivered_ids {
        if let Some(&target_conn) = state.char_to_conn.get(&recipient_id)
            && recipient_id != char_id
        {
            queue_send(&mut state.sessions, target_conn, &mail_arrived_pkt, outbound);
            let note = encode_speak(
                char_id as i32,
                CHAT_SYSTEM,
                char_name,
                &format!("You received new clan mail from {char_name}."),
            );
            queue_send(&mut state.sessions, target_conn, &note, outbound);
        }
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
                let mail_arrived_pkt = encode_ex_mail_arrived();
                queue_send(&mut state.sessions, target_conn, &mail_arrived_pkt, outbound);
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
        "_announcepledgewriteform_" => {
            render_bbs_clan_announce_write_form(runtime, state, conn_id, char_id, outbound);
        }
        "_clbbsadmi" => {
            render_bbs_clan_admin(runtime, state, conn_id, char_id, outbound);
        }
        "_mailwritepledgeform_" => {
            render_bbs_clan_mail_write_form(runtime, state, conn_id, char_id, &char_name, parts, outbound);
        }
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

    #[test]
    fn on_basic_walk_run_toggles_flag_walking_and_step_vitals_regen_multiplier() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let dir = std::env::temp_dir().join(format!("l2_walk_run_regen_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (mut store, _) = WorldStore::open(&dir.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "test").unwrap();
        let ch = store
            .create_character(crate::persistence::NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "WalkRegen".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 20,
                hp: 500.0,
                max_hp: 1000.0,
                mp: 200.0,
                max_mp: 500.0,
                cp: 200.0,
                max_cp: 500.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap();
        let (_, view) = build_user_info_and_view_with_stats(&ch, &world_data, 0, true);
        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: ch.id as u32,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 500.0,
                max_hp: 1000.0,
                mp: 200.0,
                max_mp: 500.0,
                cp: 200.0,
                max_cp: 500.0,
                hp_regen: 100.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: 0.0,
                y: 0.0,
                z: 0.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        assert!(hot_world.set_destination(ch.id as u32, 5000.0, 0.0, 0.0, 120.0));
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.username = Some("headless_1".to_string());
        session.selected_char_id = Some(ch.id);
        session.actor = Some(view);
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::from([(1, session)]),
            char_to_conn: HashMap::from([(ch.id, 1)]),
            hot_world,
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(start_ms),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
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
        let state_wall = WallClock::new();
        let state_start = state_wall.now_ms();
        let runtime = GameRuntime {
            opts: GameServerOptions::default(),
            world_data,
            store,
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(WorldState {
                sim: WorldSim::default(),
                sessions: HashMap::new(),
                char_to_conn: HashMap::new(),
                hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
                aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
                npc_world: NpcWorld::new(state_start),
                ground_items: GroundItemWorld::new(),
                geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
                arena_duel: None,
                clock: MultiRateClock::new(state_start),
                wall_clock: state_wall,
                tick_count: 0,
                last_committed_pos: HashMap::new(),
                last_checkpoint_ms: state_start,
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
            }),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        // Toggle off -> walking (FLAG_WALKING set, step_vitals uses x1.0).
        let mut out = Vec::new();
        runtime.on_basic_walk_run(&mut state, 1, &mut out);
        let snap_walk = state.hot_world.get_entity(ch.id as u32).unwrap();
        assert_ne!(snap_walk.flags & l2_hot_world_core::FLAG_WALKING, 0);
        let _ = state.hot_world.set_vitals(ch.id as u32, 500.0, 1000.0, 200.0, 500.0, 200.0, 500.0);
        // Set explicit regen after refresh_actor_equipment_and_stats recomputed it.
        let _ = state.hot_world.set_regen(ch.id as u32, 100.0, 0.0, 0.0);
        let _ = state.hot_world.step_vitals(1.0, false);
        assert_eq!(state.hot_world.get_entity(ch.id as u32).unwrap().hp, 600.0, "walking regen x1.0");

        // Toggle back -> running (FLAG_WALKING cleared, step_vitals uses x0.7).
        out.clear();
        runtime.on_basic_walk_run(&mut state, 1, &mut out);
        let snap_run = state.hot_world.get_entity(ch.id as u32).unwrap();
        assert_eq!(snap_run.flags & l2_hot_world_core::FLAG_WALKING, 0);
        let _ = state.hot_world.set_vitals(ch.id as u32, 500.0, 1000.0, 200.0, 500.0, 200.0, 500.0);
        let _ = state.hot_world.set_regen(ch.id as u32, 100.0, 0.0, 0.0);
        let _ = state.hot_world.step_vitals(1.0, false);
        assert_eq!(state.hot_world.get_entity(ch.id as u32).unwrap().hp, 570.0, "running regen x0.7");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bbs_mail_and_clan_mail_emit_ex_mail_arrived_to_online_recipients_only() {
        let dir = std::env::temp_dir().join(format!(
            "l2_solo_mail_arrived_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let db_path = dir.join("test.sqlite");
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let (mut store_inner, _) = WorldStore::open(&db_path).unwrap();
        store_inner.set_world_data(Arc::clone(&world_data));
        let mk_char = |st: &mut WorldStore, acc: &str, name: &str| {
            st.ensure_account(acc, "test").unwrap();
            st.create_character(crate::persistence::NewCharacterSpec {
                username: acc.to_string(),
                name: name.to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 20,
                hp: 500.0,
                max_hp: 1000.0,
                mp: 200.0,
                max_mp: 500.0,
                cp: 200.0,
                max_cp: 500.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap()
        };
        let ch1 = mk_char(&mut store_inner, "headless_ml1", "MailSender");
        let ch2 = mk_char(&mut store_inner, "headless_ml2", "MailOnline");
        let ch3 = mk_char(&mut store_inner, "headless_ml3", "MailOffline");
        let clan = store_inner.create_clan("MailClan", ch1.id).unwrap();
        store_inner.add_clan_member(ch2.id, clan.id, 0).unwrap();
        store_inner.add_clan_member(ch3.id, clan.id, 0).unwrap();
        let store = Arc::new(Mutex::new(store_inner));
        let wall = WallClock::new();
        let now = wall.now_ms();
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(now),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(now),
            wall_clock: wall,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: now,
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
        for (conn, ch) in [(1_u64, &ch1), (2_u64, &ch2)] {
            let mut s = ConnSession::new([0; 8]);
            s.phase = ConnPhase::InWorld;
            s.actor = Some(build_user_info_and_view_with_stats(ch, &world_data, 0, true).1);
            state.sessions.insert(conn, s);
            state.char_to_conn.insert(ch.id, conn);
        }
        let runtime = GameRuntime {
            opts: GameServerOptions::default(),
            world_data,
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(WorldState {
                sim: WorldSim::default(),
                sessions: HashMap::new(),
                char_to_conn: HashMap::new(),
                hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
                aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
                npc_world: NpcWorld::new(now),
                ground_items: GroundItemWorld::new(),
                geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
                arena_duel: None,
                clock: MultiRateClock::new(now),
                wall_clock: WallClock::new(),
                tick_count: 0,
                last_committed_pos: HashMap::new(),
                last_checkpoint_ms: now,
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
            }),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        let has_mail_arrived = |cmds: &[OutboundCmd], cid: u64| -> bool {
            cmds.iter().any(|c| match c {
                OutboundCmd::Send(id, f) if *id == cid => {
                    l2_c4_protocol::unframe_body(f).ok().is_some_and(|b| {
                        b.len() >= 3
                            && b[0] == 0xfe
                            && u16::from_le_bytes([b[1], b[2]]) == 0x002d
                            && b.len() % 8 == 0
                    })
                }
                _ => false,
            })
        };

        // Direct BBS mail: online recipient receives 0xfe:0x2d; sender does not.
        let mut out = Vec::new();
        render_bbs_mail(
            &runtime,
            &mut state,
            1,
            ch1.id,
            "MailSender",
            &["_bbsmail", "send", "MailOnline", "Hello|World"],
            &mut out,
        );
        assert!(has_mail_arrived(&out, 2), "online recipient must receive ExMailArrived");
        assert!(!has_mail_arrived(&out, 1), "sender must not receive ExMailArrived");

        // Clan mass mail: online member receives 0xfe:0x2d; sender does not.
        out.clear();
        render_bbs_clan_mail_write_form(
            &runtime,
            &mut state,
            1,
            ch1.id,
            "MailSender",
            &["_mailwritepledgeform_", "send", "Notice|Raid tonight"],
            &mut out,
        );
        assert!(has_mail_arrived(&out, 2), "online clan member must receive ExMailArrived");
        assert!(!has_mail_arrived(&out, 1), "clan mail sender must not receive ExMailArrived");
        assert!(
            !out.iter().any(|c| matches!(c, OutboundCmd::Send(id, _) if *id != 1 && *id != 2)),
            "offline clan member ch3 must not receive any outbound packet"
        );
        let ch3_inbox = store.lock().unwrap().fetch_bbs_mail_inbox(ch3.id).unwrap();
        assert_eq!(ch3_inbox.len(), 1, "offline clan member mail must still persist in DB");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn net_ping_and_ex_quest_emitters_use_checksum_padded_c4_frames() {
        use l2_c4_protocol::PacketReader;

        let dir = std::env::temp_dir().join(format!(
            "l2_net_ping_ex_quest_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let (mut st, _) = WorldStore::open(&dir.join("world.sqlite")).unwrap();
        st.set_world_data(Arc::clone(&world_data));
        st.ensure_account("headless_np1", "test").unwrap();
        let ch = st
            .create_character(crate::persistence::NewCharacterSpec {
                username: "headless_np1".to_string(),
                name: "PingTester".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 1,
                hp: 100.0,
                max_hp: 100.0,
                mp: 50.0,
                max_mp: 50.0,
                cp: 40.0,
                max_cp: 40.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap();
        let store = Arc::new(Mutex::new(st));
        let wall = WallClock::new();
        let now = wall.now_ms();
        let make_state = |w: WallClock| WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(now),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(now),
            wall_clock: w,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: now,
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
        let mut state = make_state(wall);
        let mut s = ConnSession::new([0; 8]);
        s.phase = ConnPhase::InWorld;
        s.username = Some(ch.username.clone());
        s.selected_char_id = Some(ch.id);
        s.actor = Some(build_user_info_and_view_with_stats(&ch, &world_data, 0, true).1);
        state.char_to_conn.insert(ch.id, 1);
        state.sessions.insert(1, s);

        let runtime = GameRuntime {
            opts: GameServerOptions::default(),
            world_data,
            store,
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(make_state(WallClock::new())),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        let mut out = Vec::new();

        runtime.on_net_ping(&mut state, 1, 777, &mut out);
        assert_eq!(out.len(), 1);
        let OutboundCmd::Send(1, ref frame) = out[0] else {
            panic!("expected Send to conn 1");
        };
        let body = l2_c4_protocol::unframe_body(frame).unwrap();
        assert_eq!(body.len(), 16, "NetPing (0xd3) must be 16B finish(true)");
        assert_eq!(body[0], 0xd3);
        let mut r = PacketReader::new(&body);
        assert_eq!(r.read_d().unwrap(), 777);
        assert!(body[5..].iter().all(|&b| b == 0));

        out.clear();
        GameRuntime::send_ex_show_quest_info(&mut state, 1, &mut out);
        let OutboundCmd::Send(1, ref frame) = out[0] else {
            panic!("expected Send to conn 1");
        };
        let body = l2_c4_protocol::unframe_body(frame).unwrap();
        assert_eq!(body.len(), 8, "ExShowQuestInfo (0xfe:0x19) must be 8B finish(true)");
        let mut r = PacketReader::new(&body);
        assert_eq!(r.opcode(), Some(0xfe));
        assert_eq!(r.read_h().unwrap(), 0x0019);
        assert!(body[3..].iter().all(|&b| b == 0));

        out.clear();
        GameRuntime::send_ex_show_quest_mark(&mut state, 1, 258, &mut out);
        let OutboundCmd::Send(1, ref frame) = out[0] else {
            panic!("expected Send to conn 1");
        };
        let body = l2_c4_protocol::unframe_body(frame).unwrap();
        assert_eq!(body.len(), 16, "ExShowQuestMark (0xfe:0x1a) must be 16B finish(true)");
        let mut r = PacketReader::new(&body);
        assert_eq!(r.opcode(), Some(0xfe));
        assert_eq!(r.read_h().unwrap(), 0x001a);
        assert_eq!(r.read_d().unwrap(), 258);
        assert!(body[7..].iter().all(|&b| b == 0));

        // Guard: quest_id <= 0 and non-world sessions emit nothing.
        out.clear();
        GameRuntime::send_ex_show_quest_mark(&mut state, 1, 0, &mut out);
        runtime.on_net_ping(&mut state, 99, 1, &mut out);
        assert!(out.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn user_commands_emit_native_c4_system_messages_and_html() {
        use l2_c4_protocol::wire::PacketReader;

        let dir = std::env::temp_dir().join(format!("l2_user_cmds_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).unwrap());
        let (mut st, _) = WorldStore::open(&dir.join("w.sqlite")).unwrap();
        let mk_char = |st: &mut WorldStore, acc: &str, name: &str| {
            st.ensure_account(acc, "").unwrap();
            st.create_character(NewCharacterSpec {
                username: acc.to_string(),
                name: name.to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 40,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 100.0,
                max_cp: 100.0,
                loc_x: 83400,
                loc_y: 147943,
                loc_z: -3404,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap()
        };
        let ch = mk_char(&mut st, "uc_acc1", "UcHero");
        let ch2 = mk_char(&mut st, "uc_acc2", "UcBeta");
        let ch3 = mk_char(&mut st, "uc_acc3", "UcGamma");
        let store = Arc::new(Mutex::new(st));
        let wall = WallClock::new();
        let now = wall.now_ms();
        let make_state = |w: WallClock| WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(now),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(now),
            wall_clock: w,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: now,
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
        let mut state = make_state(wall);
        state
            .hot_world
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
                x: 83400.0,
                y: 147943.0,
                z: -3404.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        let mut s = ConnSession::new([0; 8]);
        s.phase = ConnPhase::InWorld;
        s.username = Some(ch.username.clone());
        s.selected_char_id = Some(ch.id);
        s.actor = Some(build_user_info_and_view_with_stats(&ch, &world_data, 0, true).1);
        state.char_to_conn.insert(ch.id, 1);
        state.sessions.insert(1, s);

        let runtime = GameRuntime {
            opts: GameServerOptions::default(),
            world_data,
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(make_state(WallClock::new())),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };

        let bodies_of = |out: &[OutboundCmd]| -> Vec<Vec<u8>> {
            out.iter()
                .filter_map(|cmd| match cmd {
                    OutboundCmd::Send(1, frame) => l2_c4_protocol::unframe_body(frame).ok().map(|b| b.to_vec()),
                    _ => None,
                })
                .collect()
        };
        let sysmsg_ids = |out: &[OutboundCmd]| -> Vec<i32> {
            bodies_of(out)
                .into_iter()
                .filter(|b| b.first() == Some(&0x64))
                .map(|b| PacketReader::new(&b).read_d().unwrap())
                .collect()
        };

        // /loc (0) near Giran -> 918 with 3 int params.
        let mut out = Vec::new();
        runtime.on_user_command(&mut state, 1, 0, &mut out);
        let loc_body = bodies_of(&out).into_iter().find(|b| b[0] == 0x64).unwrap();
        let mut lr = PacketReader::new(&loc_body);
        assert_eq!(lr.read_d().unwrap(), 918);
        assert_eq!(lr.read_d().unwrap(), 3);
        assert_eq!(lr.read_d().unwrap(), 1);
        assert_eq!(lr.read_d().unwrap(), 83400);

        // /time (77) -> 927 (day) or 928 (night) with 2 text params.
        out.clear();
        runtime.on_user_command(&mut state, 1, 77, &mut out);
        let ids = sysmsg_ids(&out);
        assert_eq!(ids.len(), 1);
        assert!(matches!(ids[0], 927 | 928));

        // /partyinfo (81) -> 1030, 1031..=1035 (when in party), 490.
        out.clear();
        runtime.on_user_command(&mut state, 1, 81, &mut out);
        assert_eq!(sysmsg_ids(&out), vec![1030, 490]);
        state
            .sim
            .parties
            .insert_test_party(ch.id, 2, &[(ch.id, "UcHero")]);
        out.clear();
        runtime.on_user_command(&mut state, 1, 81, &mut out);
        assert_eq!(sysmsg_ids(&out), vec![1030, 1033, 490]);

        // /mount (61) without pet -> 574; /dismount (62) while unmounted -> silent.
        out.clear();
        runtime.on_user_command(&mut state, 1, 61, &mut out);
        assert_eq!(sysmsg_ids(&out), vec![574]);
        out.clear();
        runtime.on_user_command(&mut state, 1, 62, &mut out);
        assert!(out.is_empty());

        // /enemylist (88), /attackerlist (89), /clanwarlist (90) without clan -> 238 (no Say2 stub!).
        for cmd in [88, 89, 90] {
            out.clear();
            runtime.on_user_command(&mut state, 1, cmd, &mut out);
            assert_eq!(sysmsg_ids(&out), vec![238]);
            assert!(!bodies_of(&out).iter().any(|b| b[0] == 0x4a));
        }

        // /enemylist (88) with outgoing war, /attackerlist (89) empty -> 1574, /clanwarlist (90) mutual.
        let c1_id = {
            let mut st = store.lock().unwrap();
            let c1 = st.create_clan("Alpha", ch.id).unwrap();
            let c2 = st.create_clan("Beta", ch2.id).unwrap();
            let c3 = st.create_clan("Gamma", ch3.id).unwrap();
            st.declare_clan_war(c1.id, c2.id, 1000).unwrap();
            st.declare_clan_war_pair(c1.id, c3.id, 1000).unwrap();
            c1.id
        };
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = c1_id;
        out.clear();
        runtime.on_user_command(&mut state, 1, 88, &mut out);
        assert_eq!(sysmsg_ids(&out), vec![1571, 1202, 501]);
        out.clear();
        runtime.on_user_command(&mut state, 1, 89, &mut out);
        assert_eq!(sysmsg_ids(&out), vec![1574]);
        out.clear();
        runtime.on_user_command(&mut state, 1, 90, &mut out);
        assert_eq!(sysmsg_ids(&out), vec![1612, 1202, 501]);

        // /channeldelete (93), /channelleave (96), /channelinfo (97) outside CC -> C4 SystemMessages.
        out.clear();
        runtime.on_user_command(&mut state, 1, 93, &mut out);
        assert_eq!(sysmsg_ids(&out), vec![1682]);
        out.clear();
        runtime.on_user_command(&mut state, 1, 96, &mut out);
        assert_eq!(sysmsg_ids(&out), vec![1683]);
        out.clear();
        runtime.on_user_command(&mut state, 1, 97, &mut out);
        assert_eq!(sysmsg_ids(&out), vec![1679]);

        // /siegestatus (99) non-noble -> 1694; /clanpenalty (100) -> NpcHtmlMessage (0x0f).
        out.clear();
        runtime.on_user_command(&mut state, 1, 99, &mut out);
        assert_eq!(sysmsg_ids(&out), vec![1694]);
        out.clear();
        runtime.on_user_command(&mut state, 1, 100, &mut out);
        let penalty_html = bodies_of(&out)
            .into_iter()
            .find(|b| b[0] == 0x0f)
            .map(|b| {
                let mut r = PacketReader::new(&b);
                let _ = r.read_d().unwrap();
                r.read_s().unwrap()
            })
            .unwrap();
        assert!(penalty_html.contains("No penalty is imposed."));

        // Character-level clan join/create penalties appear even when clanless.
        {
            let mut st = store.lock().unwrap();
            let now_epoch = state.epoch_now_ms();
            let future_expiry = now_epoch + 3_600_000;
            st.schedule_clan_dissolve(c1_id, ch.id, now_epoch, now_epoch - 1, future_expiry)
                .unwrap()
                .unwrap();
            st.finalize_expired_dissolving_clans(now_epoch).unwrap();
        }
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = 0;
        out.clear();
        runtime.on_user_command(&mut state, 1, 100, &mut out);
        let create_pen_html = bodies_of(&out)
            .into_iter()
            .find(|b| b[0] == 0x0f)
            .map(|b| {
                let mut r = PacketReader::new(&b);
                let _ = r.read_d().unwrap();
                r.read_s().unwrap()
            })
            .unwrap();
        assert!(
            create_pen_html.contains("Unable to create a clan"),
            "expected clan create penalty on clanless leader: {create_pen_html}"
        );
        // Also verify clan_join_expiry_time on a clanless character.
        {
            let mut st = store.lock().unwrap();
            let beta_id = st.character_by_id(ch2.id).unwrap().clan_id;
            st.remove_clan_member(ch2.id, state.epoch_now_ms() + 3_600_000).unwrap();
            let _ = beta_id;
        }
        state.sessions.get_mut(&1).unwrap().selected_char_id = Some(ch2.id);
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().char_id = ch2.id;
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = 0;
        out.clear();
        runtime.on_user_command(&mut state, 1, 100, &mut out);
        let join_pen_html = bodies_of(&out)
            .into_iter()
            .find(|b| b[0] == 0x0f)
            .map(|b| {
                let mut r = PacketReader::new(&b);
                let _ = r.read_d().unwrap();
                r.read_s().unwrap()
            })
            .unwrap();
        assert!(
            join_pen_html.contains("Unable to join a clan"),
            "expected clan join penalty on clanless member: {join_pen_html}"
        );
        // Restore ch on session 1 for subsequent assertions.
        state.sessions.get_mut(&1).unwrap().selected_char_id = Some(ch.id);
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().char_id = ch.id;

        // /fatiguetime (102) -> 1644; /olympiadstat (109) non-noble -> 1674.
        out.clear();
        runtime.on_user_command(&mut state, 1, 102, &mut out);
        assert_eq!(sysmsg_ids(&out), vec![1644]);
        out.clear();
        runtime.on_user_command(&mut state, 1, 109, &mut out);
        assert_eq!(sysmsg_ids(&out), vec![1674]);

        // Negative control: unknown command -> ActionFailed (0x25).
        out.clear();
        runtime.on_user_command(&mut state, 1, 999, &mut out);
        assert_eq!(bodies_of(&out).into_iter().map(|b| b[0]).collect::<Vec<_>>(), vec![0x25]);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
