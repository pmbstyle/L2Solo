#![forbid(unsafe_code)]
//! C4 Fishing minigame runtime (`fishing.rod_and_shot`, `fishing.activity`).
//!
//! All rod/lure/shot classification, shot charge state machine, start validation,
//! fight HP/regen/pump/reel phase resolution, catch item selection, and bag
//! slot/weight capacity checks delegate directly to `l2_items_core::fishing`.
//!
//! Emits C4 extended fishing packets (`ExFishingStart` `0xfe:0x13`,
//! `ExFishingEnd` `0xfe:0x14`, `ExFishingStartCombat` `0xfe:0x15`,
//! `ExFishingHpRegen` `0xfe:0x16`) alongside `Speak` (type 10), `SkillStarted`,
//! `ActionFailed`, and `NpcHtml` feedback.

use std::sync::{Arc, Mutex};

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_ex_fishing_end, encode_ex_fishing_hp_regen,
    encode_ex_fishing_start, encode_ex_fishing_start_combat, encode_skill_started, encode_speak,
};
use l2_hot_world_core::FLAG_ALIVE;
use l2_items_core::fishing::{
    can_award_fish_catch, fishing_rod_grade, fishing_shot_grade, fishing_shot_skill_id,
    is_extractable_fish_item, is_fisherman_npc, is_fishing_active_skill, is_fishing_lure,
    roll_fishing_monster_spawn, try_charge_fishing_shot, validate_fishing_start, FishBehavior,
    FishingActionOutcome, FishingFightState, FishingGrade, FishingPhase, FishingStartInput,
    FishingTickOutcome, SKILL_FISHING, SKILL_FISHING_EXPERTISE, SKILL_PUMPING, SKILL_REELING,
};
use l2_world_data::zones::point_in_water_zones;

use crate::data_loader::LoadedWorldData;
use crate::persistence::{AddItemSpec, NewSkillSpec, WorldStore};

use super::*;

/// System-channel chat type for verified text feedback (same as `party.rs` / `admin.rs`).
const CHAT_SYSTEM: i32 = 10;
/// Fishing fight tick interval in milliseconds (1 Hz).
const FISHING_TICK_MS: u64 = 1_000;
/// Cast probe distance when checking whether a player stands next to a water zone.
const WATER_CAST_PROBE_DIST: f64 = 150.0;
/// Default fish item weight when template metadata is absent from `data/Items/`.
const DEFAULT_FISH_ITEM_MASS: f64 = 10.0;
/// Maximum 3D interaction range for Fisherman Guild NPC bypasses.
const NPC_INTERACT_RANGE_3D: f64 = 250.0;
/// SP cost per rank-1 fishing skill learned at a Fisherman Guild NPC.
const FISHING_SKILL_SP_COST: i64 = 100;
/// Synthetic quest-spawn namespace tag for ambushing fishing monsters (`13245..=13252`).
const FISHING_MONSTER_SPAWN_TAG: i32 = -SKILL_FISHING;
/// Auto-despawn timeout (ms) for an unkilled ambushing fishing monster (2 minutes).
const FISHING_MONSTER_DESPAWN_MS: u64 = 120_000;

/// Spawns the level-matched C4 fishing monster (`13245..=13252`) beside the angler
/// when `roll` triggers `roll_fishing_monster_spawn`, visible publicly to nearby
/// players/party members and immediately engaged in combat with `player_id`.
fn maybe_spawn_fishing_monster(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    player_id: u32,
    fish_level: i32,
    x: i32,
    y: i32,
    z: i32,
    roll: f64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<u32> {
    let monster_template_id = roll_fishing_monster_spawn(fish_level, roll)?;
    let npc_id = super::npc_world::spawn_public_ambush_npc(
        world_data,
        state,
        FISHING_MONSTER_SPAWN_TAG,
        monster_template_id,
        x.saturating_add(40),
        y,
        z,
        FISHING_MONSTER_DESPAWN_MS,
        outbound,
    )?;
    super::combat::enter_npc_combat(state, npc_id, player_id, now_ms, outbound);
    Some(npc_id)
}

/// Active fishing session owned by a single `ConnSession`.
#[derive(Debug, Clone)]
pub(super) struct ActiveFishingSession {
    pub fight: FishingFightState,
    pub rod_grade: FishingGrade,
    pub lure_item_id: u32,
    pub is_beginner_lure: bool,
    pub next_tick_ms: u64,
}

#[inline]
fn fish_behavior_wire(behavior: FishBehavior) -> u8 {
    match behavior {
        FishBehavior::Resting => 0,
        FishBehavior::Pulling => 1,
    }
}

/// Returns `true` for C4 beginner fishing lures (`7807..=7809`).
/// C4 has no night lures (those arrived in C5); `0xfe:0x13` always sends
/// `is_night_lure = false`, while `0xfe:0x15` uses `lure_type = 0` for beginner
/// lures and `1` for normal lures (including Fisherman lures and event bait `6528`).
#[inline]
fn is_beginner_lure_item(lure_id: Option<i32>) -> bool {
    matches!(lure_id, Some(7807..=7809))
}

fn send_fishing_msg(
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
    let pkt = encode_speak(char_id as i32, CHAT_SYSTEM, "Fishing", text);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

#[inline]
fn session_is_busy(session: &ConnSession, actor: &PlayerActorView, now_ms: u64) -> bool {
    session.combat.active_cast.is_some()
        || session.combat.swing_end_ms > now_ms
        || actor.seated
        || actor.private_store_type != 0
        || session.active_trade.is_some()
        || session.active_merchant_trade.is_some()
        || session.active_enchant_item.is_some()
}

/// Consistent item metadata used for both awarded fish and existing bag rows.
fn fish_item_metadata(world_data: &LoadedWorldData, self_id: u32) -> (String, f64, bool) {
    if let Some(w) = world_data.item_wire.get(&self_id) {
        let mass = if w.mass.is_finite() && w.mass > 0.0 {
            w.mass
        } else {
            0.0
        };
        return (w.name.clone(), mass, w.stackable);
    }
    if is_extractable_fish_item(self_id) {
        return (format!("Fish #{self_id}"), DEFAULT_FISH_ITEM_MASS, true);
    }
    (format!("Item #{self_id}"), 0.0, false)
}

/// Verifies `talk.object_id` is alive and within 3D `NPC_INTERACT_RANGE_3D` of `player_id`.
fn is_npc_alive_and_near_3d(
    state: &WorldState,
    player_id: u32,
    npc_object_id: u32,
    npc_self_id: u32,
) -> bool {
    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return false;
    };
    if (psnap.flags & FLAG_ALIVE) == 0 {
        return false;
    }
    let Some(npc) = state.npc_world.npcs.get(&npc_object_id) else {
        return false;
    };
    if npc.dead || npc.template.self_id != npc_self_id {
        return false;
    }
    let Some(nsnap) = state.hot_world.get_entity(npc_object_id) else {
        return false;
    };
    if (nsnap.flags & FLAG_ALIVE) == 0 {
        return false;
    }
    let dx = f64::from(psnap.x) - f64::from(nsnap.x);
    let dy = f64::from(psnap.y) - f64::from(nsnap.y);
    let dz = f64::from(psnap.z) - f64::from(nsnap.z);
    dx * dx + dy * dy + dz * dz <= NPC_INTERACT_RANGE_3D * NPC_INTERACT_RANGE_3D
}

/// Returns the equipped fishing rod `self_id` from paperdoll slot 7 (1H) or 14 (2H).
pub(super) fn equipped_fishing_rod(actor: &PlayerActorView) -> Option<(i32, FishingGrade)> {
    let raw = if actor.paperdoll[7].self_id != 0 {
        actor.paperdoll[7].self_id
    } else {
        actor.paperdoll[14].self_id
    };
    let grade = fishing_rod_grade(raw)?;
    Some((raw, grade))
}

/// Returns the equipped lure `self_id` from paperdoll slot 8 or session toggle state.
pub(super) fn equipped_lure(session: &ConnSession) -> Option<i32> {
    if let Some(actor) = session.actor.as_ref() {
        let lh = actor.paperdoll[8].self_id;
        if is_fishing_lure(lh) {
            return Some(lh);
        }
    }
    session.equipped_lure_item_id.filter(|&id| is_fishing_lure(id))
}

/// Verifies `lure_id` is still owned (`amount > 0`) in SQLite; clears stale session state if gone.
fn owned_lure_id(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    lure_id: Option<i32>,
) -> Option<i32> {
    let lid = lure_id?;
    let Ok(lid_u32) = u32::try_from(lid) else {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            if s.equipped_lure_item_id == Some(lid) {
                s.equipped_lure_item_id = None;
            }
        }
        return None;
    };
    let still_owned = store
        .lock()
        .ok()
        .and_then(|st| st.character_by_id(char_id))
        .is_some_and(|ch| ch.items.iter().any(|it| it.self_id == lid_u32 && it.amount > 0));
    if still_owned {
        Some(lid)
    } else {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            if s.equipped_lure_item_id == Some(lid) {
                s.equipped_lure_item_id = None;
            }
        }
        None
    }
}

/// Checks whether `(x, y, z)` lies inside a C4 water zone or within cast range
/// of one along the player's facing direction or cardinal offsets.
pub(super) fn is_near_water_zone(
    world_data: &LoadedWorldData,
    x: i32,
    y: i32,
    z: i32,
    head: i32,
) -> bool {
    let zones = &world_data.water_zones;
    if point_in_water_zones(zones, x, y, z) {
        return true;
    }
    let angle = (f64::from(head) / 65_536.0) * std::f64::consts::TAU;
    let probes = [
        (
            x + (angle.cos() * WATER_CAST_PROBE_DIST).round() as i32,
            y + (angle.sin() * WATER_CAST_PROBE_DIST).round() as i32,
        ),
        (x + WATER_CAST_PROBE_DIST as i32, y),
        (x - WATER_CAST_PROBE_DIST as i32, y),
        (x, y + WATER_CAST_PROBE_DIST as i32),
        (x, y - WATER_CAST_PROBE_DIST as i32),
    ];
    for (px, py) in probes {
        if point_in_water_zones(zones, px, py, z)
            || point_in_water_zones(zones, px, py, z - 64)
        {
            return true;
        }
    }
    false
}

/// Handles `UseItem` for fishing lures (`6519..=6528`, `7610..=7613`, `7807..=7809`)
/// and fishing shots (`6535..=6540`).
/// Returns `true` only when persisted inventory/equipment state changed (so the
/// caller avoids redundant refreshes on rejected uses or pure lure toggles).
pub(super) fn try_use_fishing_item(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    item_self_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let _ = world_data;
    let Ok(raw_id) = i32::try_from(item_self_id) else {
        return false;
    };
    if !is_fishing_lure(raw_id) && fishing_shot_grade(raw_id).is_none() {
        return false;
    }

    let now_ms = state.wall_clock.now_ms();
    let Some((player_id, is_alive, is_busy, is_fishing, rod_grade, already_charged)) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| {
            let actor = s.actor.as_ref()?;
            let pid = actor.char_id as u32;
            let alive = state
                .hot_world
                .get_entity(pid)
                .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
            let busy = session_is_busy(s, actor, now_ms);
            let fishing = s.fishing.is_some();
            let rod = equipped_fishing_rod(actor).map(|(_, g)| g);
            let charged = s
                .fishing
                .as_ref()
                .map_or(s.fishing_shot_charged, |f| f.fight.shot_charged);
            Some((pid, alive, busy, fishing, rod, charged))
        })
    else {
        return false;
    };

    if !is_alive || is_busy {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return false;
    }

    if is_fishing_lure(raw_id) {
        if is_fishing {
            send_fishing_msg(
                state,
                conn_id,
                "You cannot change lures while fishing.",
                outbound,
            );
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return false;
        }
        let equipped = {
            let Some(session) = state.sessions.get_mut(&conn_id) else {
                return false;
            };
            if session.equipped_lure_item_id == Some(raw_id) {
                session.equipped_lure_item_id = None;
                false
            } else {
                session.equipped_lure_item_id = Some(raw_id);
                true
            }
        };
        if equipped {
            send_fishing_msg(
                state,
                conn_id,
                &format!("Lure #{raw_id} equipped for fishing."),
                outbound,
            );
        } else {
            send_fishing_msg(state, conn_id, "Lure unequipped.", outbound);
        }
        return false;
    }

    let Some(shot_grade) = fishing_shot_grade(raw_id) else {
        return false;
    };
    let outcome = try_charge_fishing_shot(
        rod_grade.is_some(),
        rod_grade,
        shot_grade,
        already_charged,
    );
    if !outcome.consumed {
        let reason = if rod_grade.is_none() {
            "Equip a fishing rod before using fishing shots."
        } else if already_charged {
            "Your fishing rod is already charged."
        } else {
            "Fishing shot grade does not match your equipped rod."
        };
        send_fishing_msg(state, conn_id, reason, outbound);
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return false;
    }

    let debit_res = match store.lock() {
        Ok(mut st) => st.exchange_items(char_id, &[(item_self_id, 1)], &[]),
        Err(_) => {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return false;
        }
    };
    if debit_res.is_err() {
        send_fishing_msg(state, conn_id, "You have no fishing shots remaining.", outbound);
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return false;
    }

    // Never set both flags at once: a shot used mid-fight boosts only that fight.
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        if let Some(active) = session.fishing.as_mut() {
            active.fight.shot_charged = true;
        } else {
            session.fishing_shot_charged = true;
        }
    }
    if outcome.skill_started_broadcast {
        if let Some(skill_id) = fishing_shot_skill_id(raw_id) {
            if let Some(snap) = state.hot_world.get_entity(player_id) {
                let pkt = encode_skill_started(
                    player_id as i32,
                    player_id as i32,
                    skill_id,
                    1,
                    0,
                    0,
                    f64_to_i32(f64::from(snap.x)),
                    f64_to_i32(f64::from(snap.y)),
                    f64_to_i32(f64::from(snap.z)),
                );
                broadcast_to_player_and_viewers(state, conn_id, &pkt, outbound);
            }
        }
    }
    send_fishing_msg(state, conn_id, "Your fishing rod is now charged.", outbound);
    true
}

/// Handles active fishing skills (`1312` Fishing, `1313` Pumping, `1314` Reeling).
/// Returns `true` if `skill_id` was handled by the fishing subsystem.
#[allow(clippy::too_many_arguments)]
pub(super) fn handle_fishing_skill(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    skill_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if !is_fishing_active_skill(skill_id) {
        return false;
    }
    let known_level = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| s.known_skills.get(&skill_id).map(|&(lvl, _)| lvl));
    let Some(skill_level) = known_level.filter(|&lvl| lvl > 0) else {
        send_fishing_msg(
            state,
            conn_id,
            "You have not learned this fishing skill.",
            outbound,
        );
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return true;
    };
    let now_ms = state.wall_clock.now_ms();
    match skill_id {
        SKILL_FISHING => handle_cast_fishing(world_data, store, state, conn_id, now_ms, outbound),
        SKILL_PUMPING | SKILL_REELING => {
            handle_fight_action(world_data, store, state, conn_id, skill_id, skill_level, now_ms, outbound)
        }
        _ => false,
    }
}

fn handle_cast_fishing(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let already_fishing = state
        .sessions
        .get(&conn_id)
        .is_some_and(|s| s.fishing.is_some());
    if already_fishing {
        cancel_fishing(state, conn_id, "Fishing cancelled.", outbound);
        return true;
    }

    let Some((player_id, char_id, head, is_alive, is_busy, rod_id, lure_id, fish_lvl, shot_charged)) =
        state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let actor = s.actor.as_ref()?;
                let pid = actor.char_id as u32;
                let snap = state.hot_world.get_entity(pid)?;
                let alive = (snap.flags & FLAG_ALIVE) != 0;
                let busy = session_is_busy(s, actor, now_ms);
                let rod_id = equipped_fishing_rod(actor).map(|(id, _)| id);
                let lure_id = equipped_lure(s);
                let exp_lvl = s
                    .known_skills
                    .get(&SKILL_FISHING_EXPERTISE)
                    .map(|&(lvl, _)| lvl)
                    .unwrap_or(0);
                let target_lvl = (actor.level.max(1))
                    .min(l2_skills_core::lifecycle::fishing_mastery_level_cap(exp_lvl));
                Some((
                    pid,
                    actor.char_id,
                    actor.head,
                    alive,
                    busy,
                    rod_id,
                    lure_id,
                    target_lvl,
                    s.fishing_shot_charged,
                ))
            })
    else {
        return true;
    };
    let lure_id = owned_lure_id(store, state, conn_id, char_id, lure_id);

    let (x, y, z) = state
        .hot_world
        .get_entity(player_id)
        .map(|snap| {
            (
                f64_to_i32(f64::from(snap.x)),
                f64_to_i32(f64::from(snap.y)),
                f64_to_i32(f64::from(snap.z)),
            )
        })
        .unwrap_or((0, 0, 0));
    let in_water = is_near_water_zone(world_data, x, y, z, head);

    let rod_grade = match validate_fishing_start(FishingStartInput {
        is_alive,
        is_busy,
        already_fishing: false,
        in_water,
        rod_item_id: rod_id,
        lure_item_id: lure_id,
    }) {
        Ok(g) => g,
        Err(err) => {
            send_fishing_msg(state, conn_id, err.message(), outbound);
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return true;
        }
    };

    let Some(lure_raw) = lure_id else {
        send_fishing_msg(state, conn_id, "You need to equip a lure before you can fish.", outbound);
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return true;
    };
    let Ok(lure_u32) = u32::try_from(lure_raw) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return true;
    };
    let remaining_lure = match store.lock() {
        Ok(mut st) => match st.exchange_items(char_id, &[(lure_u32, 1)], &[]) {
            Ok(_) => st
                .character_by_id(char_id)
                .map(|ch| {
                    ch.items
                        .iter()
                        .filter(|it| it.self_id == lure_u32 && it.amount > 0)
                        .map(|it| it.amount)
                        .fold(0i64, i64::saturating_add)
                })
                .unwrap_or(0),
            Err(_) => {
                drop(st);
                if let Some(session) = state.sessions.get_mut(&conn_id)
                    && session.equipped_lure_item_id == Some(lure_raw)
                {
                    session.equipped_lure_item_id = None;
                }
                send_fishing_msg(
                    state,
                    conn_id,
                    "You need to equip a lure before you can fish.",
                    outbound,
                );
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return true;
            }
        },
        Err(_) => {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return true;
        }
    };

    let _ = state.hot_world.stop_movement(player_id);
    let rng = state.npc_world.rng.next_f64();
    let fight = FishingFightState::new_waiting(fish_lvl, shot_charged, rng);
    let wait_sec = fight.wait_remaining_sec;
    let is_beginner_lure = is_beginner_lure_item(Some(lure_raw));
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        if remaining_lure <= 0 && session.equipped_lure_item_id == Some(lure_raw) {
            session.equipped_lure_item_id = None;
        }
        session.fishing_shot_charged = false;
        session.fishing = Some(ActiveFishingSession {
            fight,
            rod_grade,
            lure_item_id: lure_u32,
            is_beginner_lure,
            next_tick_ms: now_ms.saturating_add(FISHING_TICK_MS),
        });
    }
    super::items::refresh_actor_equipment_and_stats(
        world_data, store, state, conn_id, true, false, true, outbound,
    );
    let start_pkt = encode_ex_fishing_start(player_id as i32, 0, x, y, z);
    broadcast_to_player_and_viewers(state, conn_id, &start_pkt, outbound);
    send_fishing_msg(
        state,
        conn_id,
        &format!("You cast your line into the water. Waiting for a bite ({wait_sec}s)..."),
        outbound,
    );
    true
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_fight_action(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    skill_id: i32,
    skill_level: i32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((player_id, char_id, head, is_alive, is_busy, rod_id, active_lure_id)) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| {
            let actor = s.actor.as_ref()?;
            let pid = actor.char_id as u32;
            let alive = state
                .hot_world
                .get_entity(pid)
                .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
            let busy = session_is_busy(s, actor, now_ms);
            // The lure was consumed when casting; active fights stay valid even on the last lure.
            let active_lure = s
                .fishing
                .as_ref()
                .and_then(|f| i32::try_from(f.lure_item_id).ok());
            Some((
                pid,
                actor.char_id,
                actor.head,
                alive,
                busy,
                equipped_fishing_rod(actor).map(|(id, _)| id),
                active_lure,
            ))
        })
    else {
        return true;
    };

    let Some(lure_id) = active_lure_id.map(Some) else {
        send_fishing_msg(state, conn_id, "You are not currently fishing.", outbound);
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return true;
    };
    let (x, y, z) = state
        .hot_world
        .get_entity(player_id)
        .map(|snap| {
            (
                f64_to_i32(f64::from(snap.x)),
                f64_to_i32(f64::from(snap.y)),
                f64_to_i32(f64::from(snap.z)),
            )
        })
        .unwrap_or((0, 0, 0));
    let in_water = is_near_water_zone(world_data, x, y, z, head);
    if let Err(err) = validate_fishing_start(FishingStartInput {
        is_alive,
        is_busy,
        already_fishing: false,
        in_water,
        rod_item_id: rod_id,
        lure_item_id: lure_id,
    }) {
        cancel_fishing(state, conn_id, err.message(), outbound);
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return true;
    }

    let rng = state.npc_world.rng.next_f64();
    let (action_outcome, time_left_sec, behavior_wire) = {
        let Some(session) = state.sessions.get_mut(&conn_id) else {
            return true;
        };
        let expertise_level = session
            .known_skills
            .get(&SKILL_FISHING_EXPERTISE)
            .map(|&(lvl, _)| lvl)
            .unwrap_or(0);
        let Some(active) = session.fishing.as_mut() else {
            return true;
        };
        let outcome = if skill_id == SKILL_PUMPING {
            active
                .fight
                .apply_pump_with_mastery(skill_level, active.rod_grade, expertise_level, rng)
        } else {
            active
                .fight
                .apply_reel_with_mastery(skill_level, active.rod_grade, expertise_level, rng)
        };
        (
            outcome,
            active.fight.time_remaining_sec,
            fish_behavior_wire(active.fight.behavior),
        )
    };
    let anim = if skill_id == SKILL_PUMPING { 1u8 } else { 2u8 };

    match action_outcome {
        FishingActionOutcome::NotFighting => {
            send_fishing_msg(state, conn_id, "Wait until a fish takes the bait.", outbound);
        }
        FishingActionOutcome::Hit { damage, fish_hp, shot_used } => {
            let regen_pkt = encode_ex_fishing_hp_regen(
                player_id as i32,
                time_left_sec as i32,
                fish_hp,
                behavior_wire,
                1,
                anim,
                0,
            );
            broadcast_to_player_and_viewers(state, conn_id, &regen_pkt, outbound);
            let shot_note = if shot_used { " (shot bonus!)" } else { "" };
            let verb = if skill_id == SKILL_PUMPING { "Pump" } else { "Reel" };
            send_fishing_msg(
                state,
                conn_id,
                &format!("{verb} hit for {damage}{shot_note}! Fish HP: {fish_hp}."),
                outbound,
            );
        }
        FishingActionOutcome::WrongPhasePenalty { regen, fish_hp, penalty, line_broke } => {
            let regen_pkt = encode_ex_fishing_hp_regen(
                player_id as i32,
                time_left_sec as i32,
                fish_hp,
                behavior_wire,
                2,
                anim,
                0,
            );
            broadcast_to_player_and_viewers(state, conn_id, &regen_pkt, outbound);
            if line_broke {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.fishing = None;
                }
                let end_pkt = encode_ex_fishing_end(player_id as i32, false);
                broadcast_to_player_and_viewers(state, conn_id, &end_pkt, outbound);
                send_fishing_msg(
                    state,
                    conn_id,
                    "Wrong move! The line snapped and the fish escaped.",
                    outbound,
                );
            } else {
                send_fishing_msg(
                    state,
                    conn_id,
                    &format!(
                        "Wrong move! Fish regained {regen} HP (HP: {fish_hp}, strikes: {penalty}/3)."
                    ),
                    outbound,
                );
            }
        }
        FishingActionOutcome::Caught { fish_level, fish_item_id, damage, shot_used } => {
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.fishing = None;
            }
            let special_chest_id = active_lure_id
                .and_then(|id| u32::try_from(id).ok())
                .and_then(l2_items_core::fishing::special_lure_chest_item);
            if special_chest_id.is_none() {
                let monster_roll = state.npc_world.rng.next_f64();
                if let Some(_npc_id) = maybe_spawn_fishing_monster(
                    world_data,
                    state,
                    player_id,
                    fish_level,
                    x,
                    y,
                    z,
                    monster_roll,
                    now_ms,
                    outbound,
                ) {
                    let regen_pkt = encode_ex_fishing_hp_regen(
                        player_id as i32,
                        time_left_sec as i32,
                        0,
                        behavior_wire,
                        1,
                        anim,
                        0,
                    );
                    broadcast_to_player_and_viewers(state, conn_id, &regen_pkt, outbound);
                    let end_pkt = encode_ex_fishing_end(player_id as i32, false);
                    broadcast_to_player_and_viewers(state, conn_id, &end_pkt, outbound);
                    send_fishing_msg(
                        state,
                        conn_id,
                        "You have reeled in a monster instead of a peaceful catch!",
                        outbound,
                    );
                    return true;
                }
            }
            let shot_note = if shot_used { " (shot bonus!)" } else { "" };
            let caught_item_id = special_chest_id.unwrap_or(fish_item_id);
            match award_caught_fish(world_data, store, state, conn_id, char_id, caught_item_id) {
                Ok(fish_name) => {
                    let regen_pkt = encode_ex_fishing_hp_regen(
                        player_id as i32,
                        time_left_sec as i32,
                        0,
                        behavior_wire,
                        1,
                        anim,
                        0,
                    );
                    broadcast_to_player_and_viewers(state, conn_id, &regen_pkt, outbound);
                    let end_pkt = encode_ex_fishing_end(player_id as i32, true);
                    broadcast_to_player_and_viewers(state, conn_id, &end_pkt, outbound);
                    send_fishing_msg(
                        state,
                        conn_id,
                        &format!(
                            "Landed Lv.{fish_level} fish for {damage}{shot_note}! Caught: {fish_name}."
                        ),
                        outbound,
                    );
                    super::items::refresh_actor_equipment_and_stats(
                        world_data, store, state, conn_id, true, false, true, outbound,
                    );
                }
                Err(reason) => {
                    let end_pkt = encode_ex_fishing_end(player_id as i32, false);
                    broadcast_to_player_and_viewers(state, conn_id, &end_pkt, outbound);
                    send_fishing_msg(state, conn_id, reason, outbound);
                }
            }
        }
    }
    true
}

fn award_caught_fish(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    conn_id: u64,
    char_id: i64,
    fish_item_id: u32,
) -> Result<String, &'static str> {
    let (expand_inv_level, max_load) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| (a.expand_inventory_level, a.max_load)))
        .unwrap_or((0, 0.0));
    let (fish_name, fish_mass, fish_stackable) = fish_item_metadata(world_data, fish_item_id);

    let mut st = store.lock().map_err(|_| "Storage unavailable while awarding catch.")?;
    let ch = st
        .character_by_id(char_id)
        .ok_or("Character record unavailable.")?;

    let slot_limit = inventory_limit(ch.race, expand_inv_level).max(0) as usize;
    let mut current_load = 0.0f64;
    let mut slot_rows = Vec::with_capacity(ch.items.len());
    let mut has_existing_stack = false;
    for it in &ch.items {
        if it.amount <= 0 {
            continue;
        }
        let (_, mass, stackable) = fish_item_metadata(world_data, it.self_id);
        if mass > 0.0 {
            current_load += (it.amount as f64) * mass;
        }
        if fish_stackable && it.self_id == fish_item_id && it.enchant == 0 {
            has_existing_stack = true;
        }
        slot_rows.push(l2_items_core::shop_rules::InventorySlotItem {
            self_id: it.self_id,
            stackable,
            amount: it.amount,
            equipped: it.equipped,
        });
    }
    let summary = l2_items_core::shop_rules::account_inventory_slots(&slot_rows);
    let used_slots = summary.stack_kinds.saturating_add(summary.non_stack_slots);

    if !can_award_fish_catch(
        used_slots,
        slot_limit,
        has_existing_stack,
        current_load,
        fish_mass,
        max_load,
    ) {
        return Err("Your inventory is too full or heavy to keep the caught fish.");
    }

    st.add_item(
        char_id,
        AddItemSpec {
            self_id: fish_item_id,
            name: fish_name.clone(),
            amount: 1,
            enchant: 0,
            slot: 0,
            stackable: fish_stackable,
        },
    )
    .map_err(|_| "Failed to store the caught fish.")?;
    Ok(fish_name)
}

/// Cancels any active fishing session on move, disconnect, or re-cast.
pub(super) fn cancel_fishing(
    state: &mut WorldState,
    conn_id: u64,
    reason: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let char_id = state.sessions.get_mut(&conn_id).and_then(|s| {
        if s.fishing.take().is_some() {
            s.actor.as_ref().map(|a| a.char_id)
        } else {
            None
        }
    });
    if let Some(cid) = char_id {
        let end_pkt = encode_ex_fishing_end(i32::try_from(cid).unwrap_or(0), false);
        broadcast_to_player_and_viewers(state, conn_id, &end_pkt, outbound);
        if !reason.is_empty() {
            send_fishing_msg(state, conn_id, reason, outbound);
        }
    }
}

/// Cancels any active fishing session and drops a charged fishing shot on death.
pub(super) fn on_player_died(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.fishing_shot_charged = false;
    }
    cancel_fishing(state, conn_id, "", outbound);
}

/// 1 Hz per-active-fisher simulation tick. Zero overhead when nobody is fishing.
pub(super) fn tick_fishing(
    state: &mut WorldState,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let due_conns: Vec<u64> = state
        .sessions
        .iter()
        .filter_map(|(&conn_id, s)| {
            let active = s.fishing.as_ref()?;
            (now_ms >= active.next_tick_ms).then_some(conn_id)
        })
        .collect();
    if due_conns.is_empty() {
        return;
    }

    for conn_id in due_conns {
        let rng = state.npc_world.rng.next_f64();
        let (player_id, is_beginner_lure, time_left_sec, outcome) = {
            let Some(session) = state.sessions.get_mut(&conn_id) else {
                continue;
            };
            let Some(cid) = session.actor.as_ref().map(|a| a.char_id) else {
                session.fishing = None;
                continue;
            };
            let Some(active) = session.fishing.as_mut() else {
                continue;
            };
            active.next_tick_ms = now_ms.saturating_add(FISHING_TICK_MS);
            let outcome = active.fight.tick_second(rng);
            (
                i32::try_from(cid).unwrap_or(0),
                active.is_beginner_lure,
                active.fight.time_remaining_sec,
                outcome,
            )
        };
        match outcome {
            FishingTickOutcome::StillWaiting | FishingTickOutcome::AlreadyResolved => {}
            FishingTickOutcome::FishHooked { behavior, fish_hp } => {
                let mode = fish_behavior_wire(behavior);
                let combat_pkt = encode_ex_fishing_start_combat(
                    player_id,
                    time_left_sec as i32,
                    fish_hp,
                    mode,
                    u8::from(!is_beginner_lure),
                );
                broadcast_to_player_and_viewers(state, conn_id, &combat_pkt, outbound);
                send_fishing_msg(
                    state,
                    conn_id,
                    &format!(
                        "A fish is on the hook! HP: {fish_hp}, state: {}. Use Pump (resting) or Reel (pulling).",
                        behavior.as_str()
                    ),
                    outbound,
                );
            }
            FishingTickOutcome::Fighting { behavior, fish_hp, time_left_sec } => {
                let mode = fish_behavior_wire(behavior);
                let regen_pkt = encode_ex_fishing_hp_regen(
                    player_id,
                    time_left_sec as i32,
                    fish_hp,
                    mode,
                    0,
                    0,
                    0,
                );
                broadcast_to_player_and_viewers(state, conn_id, &regen_pkt, outbound);
                if time_left_sec % 10 == 0 || time_left_sec <= 5 {
                    send_fishing_msg(
                        state,
                        conn_id,
                        &format!(
                            "Fish is {} (HP: {fish_hp}, {time_left_sec}s left).",
                            behavior.as_str()
                        ),
                        outbound,
                    );
                }
            }
            FishingTickOutcome::EscapedTimeout => {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.fishing = None;
                }
                let end_pkt = encode_ex_fishing_end(player_id, false);
                broadcast_to_player_and_viewers(state, conn_id, &end_pkt, outbound);
                send_fishing_msg(state, conn_id, "Time ran out and the fish escaped.", outbound);
            }
            FishingTickOutcome::EscapedLineBreak => {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.fishing = None;
                }
                let end_pkt = encode_ex_fishing_end(player_id, false);
                broadcast_to_player_and_viewers(state, conn_id, &end_pkt, outbound);
                send_fishing_msg(state, conn_id, "The line snapped and the fish escaped.", outbound);
            }
        }
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            if session
                .fishing
                .as_ref()
                .is_some_and(|a| a.fight.phase == FishingPhase::Resolved)
            {
                session.fishing = None;
            }
        }
    }
}

/// Custom greeting for Fisherman Guild Member NPCs (`8562..=8579`).
pub(super) fn on_npc_talk_fisherman(
    state: &mut WorldState,
    conn_id: u64,
    npc_object_id: u32,
    npc_self_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if !is_fisherman_npc(npc_self_id) {
        return false;
    }
    let html = render_fisherman_html(state, conn_id, npc_self_id, None);
    npc_dialog::send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
    true
}

/// Bypass handler for `"fisherman"` (`fisherman info | skills | learn`).
pub(super) fn handle_bypass_fisherman(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let now_ms = state.wall_clock.now_ms();
    let Some((player_id, char_id, talk, is_alive, is_busy)) =
        state.sessions.get(&conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = s.actor.as_ref()?;
            let pid = actor.char_id as u32;
            let alive = state
                .hot_world
                .get_entity(pid)
                .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
            let busy = session_is_busy(s, actor, now_ms);
            Some((pid, actor.char_id, s.active_npc_talk.clone(), alive, busy))
        })
    else {
        return;
    };
    let Some(talk) = talk else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if !is_fisherman_npc(talk.self_id)
        || !is_alive
        || is_busy
        || !is_npc_alive_and_near_3d(state, player_id, talk.object_id, talk.self_id)
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    if super::teleport::refuse_karma_town_service(
        &runtime.world_data,
        state,
        conn_id,
        talk.object_id,
        outbound,
    ) {
        return;
    }

    let sub = parts.get(1).copied().unwrap_or("info");
    let notice = match sub {
        "learn" => {
            let candidates = [
                NewSkillSpec { self_id: SKILL_FISHING as u32, name: "Fishing".to_string(), passive: false, level: 1 },
                NewSkillSpec { self_id: SKILL_PUMPING as u32, name: "Pumping".to_string(), passive: false, level: 1 },
                NewSkillSpec { self_id: SKILL_REELING as u32, name: "Reeling".to_string(), passive: false, level: 1 },
                NewSkillSpec { self_id: SKILL_FISHING_EXPERTISE as u32, name: "Fishing Expertise".to_string(), passive: true, level: 1 },
            ];
            let missing: Vec<NewSkillSpec> = state
                .sessions
                .get(&conn_id)
                .map(|s| {
                    candidates
                        .into_iter()
                        .filter(|sk| {
                            s.known_skills
                                .get(&(sk.self_id as i32))
                                .map(|&(lvl, _)| lvl)
                                .unwrap_or(0)
                                <= 0
                        })
                        .collect()
                })
                .unwrap_or_default();
            if missing.is_empty() {
                Some("You have already learned all rank 1 fishing skills.".to_string())
            } else {
                let sp_cost = missing.len() as i64 * FISHING_SKILL_SP_COST;
                let learn_res = match runtime.store.lock() {
                    Ok(mut st) => match st.upsert_skills_with_sp_debit(char_id, sp_cost, &missing) {
                        Ok(new_sp) => Ok(new_sp),
                        Err(err) if err.kind() == std::io::ErrorKind::InvalidInput => {
                            let have_sp = st
                                .character_by_id(char_id)
                                .map(|c| c.sp)
                                .unwrap_or(0);
                            Err(format!(
                                "You need {sp_cost} SP to learn these fishing skills (have {have_sp})."
                            ))
                        }
                        Err(_) => Err("Failed to learn fishing skills.".to_string()),
                    },
                    Err(_) => Err("Storage unavailable.".to_string()),
                };
                match learn_res {
                    Ok(_new_sp) => {
                        if let Some(session) = state.sessions.get_mut(&conn_id) {
                            for sk in &missing {
                                session
                                    .known_skills
                                    .insert(sk.self_id as i32, (sk.level, sk.passive));
                            }
                        }
                        // Refresh UserInfo (updated SP) and SkillsList so client state matches DB.
                        if let Some((ch, _)) = super::items::refresh_actor_equipment_and_stats(
                            &runtime.world_data,
                            &runtime.store,
                            state,
                            conn_id,
                            true,
                            false,
                            false,
                            outbound,
                        ) {
                            let learned: Vec<(i32, i32, bool)> = runtime
                                .store
                                .lock()
                                .map(|st| st.skills_for_character(char_id))
                                .unwrap_or_default();
                            let armor_set_ids =
                                super::skills_list::armor_set_skill_ids_for_items(&ch.items);
                            let sl_pkt = super::skills_list::build_skills_list_packet(
                                &learned,
                                &armor_set_ids,
                            );
                            queue_send(&mut state.sessions, conn_id, &sl_pkt, outbound);
                        }
                        Some(format!(
                            "Learned {} fishing skill(s) for {sp_cost} SP.",
                            missing.len()
                        ))
                    }
                    Err(msg) => Some(msg),
                }
            }
        }
        "info" | "skills" => None,
        _ => Some("Unknown fishing guild action.".to_string()),
    };
    let html = render_fisherman_html(state, conn_id, talk.self_id, notice.as_deref());
    npc_dialog::send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
}

fn render_fisherman_html(
    state: &WorldState,
    conn_id: u64,
    npc_self_id: u32,
    notice: Option<&str>,
) -> String {
    let mut html = String::from("<html><body><font color=\"LEVEL\">Fishermen's Guild</font><br>");
    if let Some(msg) = notice {
        html.push_str(&format!(
            "<font color=\"FFCC66\">{}</font><br><br>",
            npc_dialog::html_esc(msg)
        ));
    }
    let status = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.fishing.as_ref())
        .map(|a| match a.fight.phase {
            FishingPhase::WaitingForBite => format!("Waiting for a bite ({}s).", a.fight.wait_remaining_sec),
            FishingPhase::Fighting => format!(
                "Fighting ({}, HP {}, {}s left).",
                a.fight.behavior.as_str(),
                a.fight.hp,
                a.fight.time_remaining_sec
            ),
            FishingPhase::Resolved => "Idle.".to_string(),
        })
        .unwrap_or_else(|| "Idle.".to_string());
    html.push_str(&format!("Status: {status}<br><br>"));
    html.push_str(&format!(
        "<a action=\"bypass -h fisherman learn\">Learn fishing skills (1312-1315, {FISHING_SKILL_SP_COST} SP each)</a><br>"
    ));
    html.push_str("<a action=\"bypass -h buy-shop npc\">Buy fishing supplies</a><br>");
    html.push_str("<a action=\"bypass -h sell-shop\">Sell items</a><br>");
    html.push_str(&format!(
        "<a action=\"bypass -h html {npc_self_id}-quest\">Quest</a><br>"
    ));
    html.push_str("<a action=\"bypass -h fisherman info\">Refresh status</a><br>");
    html.push_str("</body></html>");
    html
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spawn_test_npc(
        world_data: &LoadedWorldData,
        state: &mut WorldState,
        obj_id: u32,
        self_id: u32,
        x: f32,
        y: f32,
        z: f32,
    ) {
        let tmpl = world_data
            .npc_templates
            .get(&self_id)
            .cloned()
            .unwrap_or_else(|| {
                let mut t = (**world_data.npc_templates.values().next().unwrap()).clone();
                t.self_id = self_id;
                t.name = "Fisherman".to_string();
                Arc::new(t)
            });
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: obj_id,
                flags: FLAG_ALIVE,
                hp: 100.0,
                max_hp: 100.0,
                mp: 50.0,
                max_mp: 50.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 0.0,
                x,
                y,
                z,
                move_speed: 0.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.npc_world.npcs.insert(
            obj_id,
            NpcInstance {
                id: obj_id,
                template: tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: x as i32,
                home_y: y as i32,
                home_z: z as i32,
            },
        );
    }

    fn setup_fishing_runtime(tag: &str) -> (std::path::PathBuf, GameRuntime, u64, i64) {
        let dir = std::env::temp_dir().join(format!(
            "l2solo_fishing_test_{tag}_{}_{}",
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
        store.ensure_account("headless-account-fish", "test").unwrap();
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless-account-fish".to_string(),
                name: "HeadlessFisher".to_string(),
                sex: 0,
                race: 0,
                class_id: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 25,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 100.0,
                max_cp: 100.0,
                loc_x: 83_400,
                loc_y: 147_943,
                loc_z: -3_400,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let char_id = ch.id;
        let (_, mut view) = build_user_info_and_view(&ch, &world_data, 0);
        view.max_load = 50_000.0;
        let store_arc = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: char_id as u32,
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
                x: 83_400.0,
                y: 147_943.0,
                z: -3_400.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        let conn_id = 1u64;
        let mut session = ConnSession::new([0; 8]);
        session.phase = ConnPhase::InWorld;
        session.username = Some("headless-account-fish".to_string());
        session.actor = Some(view);
        session.known_skills.insert(SKILL_FISHING, (1, false));
        session.known_skills.insert(SKILL_PUMPING, (5, false));
        session.known_skills.insert(SKILL_REELING, (5, false));
        session.known_skills.insert(SKILL_FISHING_EXPERTISE, (5, true));
        let mut sessions = HashMap::new();
        sessions.insert(conn_id, session);
        let mut char_to_conn = HashMap::new();
        char_to_conn.insert(char_id, conn_id);
        let initial_world = WorldState {
            sim: WorldSim::new(SimulationConfig::default(), start_ms),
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
            perf: Default::default(),
        };
        (dir, runtime, conn_id, char_id)
    }

    fn equip_rod_and_lure(
        runtime: &GameRuntime,
        conn_id: u64,
        char_id: i64,
        rod_id: i32,
        lure_id: i32,
    ) {
        {
            let mut st = runtime.store.lock().unwrap();
            let created = st
                .add_item(
                    char_id,
                    AddItemSpec {
                        self_id: rod_id as u32,
                        name: "Albatross Rod".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 7,
                        stackable: false,
                    },
                )
                .unwrap();
            st.set_item_equip_state(char_id, created[0].id, true, 7)
                .unwrap();
            st.add_item(
                char_id,
                AddItemSpec {
                    self_id: lure_id as u32,
                    name: "Green Colored Lure".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        }
        let mut state = runtime.state.lock().unwrap();
        let s = state.sessions.get_mut(&conn_id).unwrap();
        if let Some(a) = s.actor.as_mut() {
            a.paperdoll[7] = PaperdollSlot {
                id: 900_001,
                self_id: rod_id,
                enchant: 0,
            };
        }
        s.equipped_lure_item_id = Some(lure_id);
    }

    fn move_to_water(runtime: &GameRuntime, char_id: i64) -> (i32, i32, i32) {
        let z = runtime.world_data.water_zones[0];
        let (x, y, zz) = (
            (z.min_x + z.max_x) / 2,
            (z.min_y + z.max_y) / 2,
            (z.min_z + z.max_z) / 2,
        );
        let mut state = runtime.state.lock().unwrap();
        let _ = state
            .hot_world
            .set_position(char_id as u32, x as f32, y as f32, zz as f32);
        (x, y, zz)
    }

    fn item_sum(runtime: &GameRuntime, char_id: i64, self_id: u32) -> i64 {
        let st = runtime.store.lock().unwrap();
        st.character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .filter(|i| i.self_id == self_id)
            .map(|i| i.amount)
            .sum()
    }

    #[test]
    fn fishing_full_cycle_positive_and_negative_controls() {
        let (dir, runtime, conn_id, char_id) = setup_fishing_runtime("full_cycle");
        let mut out = Vec::new();

        // 1. Unlearned skill 1312 is rejected.
        {
            let mut state = runtime.state.lock().unwrap();
            let saved = state.sessions.get_mut(&conn_id).unwrap().known_skills.remove(&SKILL_FISHING);
            assert!(handle_fishing_skill(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                conn_id,
                SKILL_FISHING,
                &mut out,
            ));
            assert!(state.sessions[&conn_id].fishing.is_none());
            state.sessions.get_mut(&conn_id).unwrap().known_skills.insert(SKILL_FISHING, saved.unwrap());
        }

        // 2. Equip rod+lure, still blocked on dry land (Giran square).
        equip_rod_and_lure(&runtime, conn_id, char_id, 6530, 6519);
        {
            let mut state = runtime.state.lock().unwrap();
            handle_fishing_skill(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                conn_id,
                SKILL_FISHING,
                &mut out,
            );
            assert!(state.sessions[&conn_id].fishing.is_none());
        }

        // 3. Move to water; mismatched C-grade shot retained, matching D-grade shot consumed.
        move_to_water(&runtime, char_id);
        {
            let mut st = runtime.store.lock().unwrap();
            st.add_item(
                char_id,
                AddItemSpec {
                    self_id: 6536,
                    name: "Fishing Shot: D".to_string(),
                    amount: 3,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            st.add_item(
                char_id,
                AddItemSpec {
                    self_id: 6537,
                    name: "Fishing Shot: C".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        }
        {
            let mut state = runtime.state.lock().unwrap();
            assert!(!try_use_fishing_item(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                conn_id,
                char_id,
                6537,
                &mut out,
            ));
            assert!(!state.sessions[&conn_id].fishing_shot_charged);
            assert!(try_use_fishing_item(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                conn_id,
                char_id,
                6536,
                &mut out,
            ));
            assert!(state.sessions[&conn_id].fishing_shot_charged);
        }
        assert_eq!(item_sum(&runtime, char_id, 6537), 1, "mismatched shot must be retained");
        assert_eq!(item_sum(&runtime, char_id, 6536), 2, "one matching shot consumed");

        // 4. Cast consumes 1 lure & absorbs charged shot; lure toggle is blocked while fishing;
        //    mid-fight shot must NOT also set session.fishing_shot_charged (no 2x dupe!).
        assert_eq!(item_sum(&runtime, char_id, 6519), 1);
        {
            let mut state = runtime.state.lock().unwrap();
            handle_fishing_skill(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                conn_id,
                SKILL_FISHING,
                &mut out,
            );
            assert!(state.sessions[&conn_id].fishing.as_ref().unwrap().fight.shot_charged);
            assert!(!state.sessions[&conn_id].fishing_shot_charged);
            assert_eq!(
                state.sessions[&conn_id].equipped_lure_item_id, None,
                "consuming the last lure on cast clears equipped_lure_item_id"
            );

            // Lure toggle blocked during active cast.
            assert!(!try_use_fishing_item(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                conn_id,
                char_id,
                6519,
                &mut out,
            ));
            assert_eq!(state.sessions[&conn_id].equipped_lure_item_id, None);

            // Consume the active fight shot, then charge a new one mid-fight.
            let active = state.sessions.get_mut(&conn_id).unwrap().fishing.as_mut().unwrap();
            active.fight.phase = FishingPhase::Fighting;
            active.fight.behavior = l2_items_core::fishing::FishBehavior::Resting;
            active.fight.shot_charged = false;
            assert!(try_use_fishing_item(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                conn_id,
                char_id,
                6536,
                &mut out,
            ));
            assert!(state.sessions[&conn_id].fishing.as_ref().unwrap().fight.shot_charged);
            assert!(
                !state.sessions[&conn_id].fishing_shot_charged,
                "mid-fight shot must never carry over to the next cast"
            );
        }

        // 5. Pump until caught; verify extractable fish awarded and death clears shot.
        {
            let mut state = runtime.state.lock().unwrap();
            let active = state.sessions.get_mut(&conn_id).unwrap().fishing.as_mut().unwrap();
            active.fight.hp = 80;
            handle_fishing_skill(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                conn_id,
                SKILL_PUMPING,
                &mut out,
            );
            assert!(state.sessions[&conn_id].fishing.is_none());
            assert!(!state.sessions[&conn_id].fishing_shot_charged);
        }
        {
            let st = runtime.store.lock().unwrap();
            let ch = st.character_by_id(char_id).unwrap();
            let caught: Vec<_> = ch
                .items
                .iter()
                .filter(|i| is_extractable_fish_item(i.self_id))
                .collect();
            assert_eq!(caught.len(), 1);
            assert!(runtime.world_data.extractable_by_item_id(caught[0].self_id).is_some());
        }

        assert_eq!(item_sum(&runtime, char_id, 6519), 0, "lure must be consumed on cast");

        // 6. Death clears both active fishing and stored shot charge.
        {
            runtime
                .store
                .lock()
                .unwrap()
                .add_item(
                    char_id,
                    AddItemSpec {
                        self_id: 6519,
                        name: "Green Colored Lure".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
            let mut state = runtime.state.lock().unwrap();
            state.sessions.get_mut(&conn_id).unwrap().equipped_lure_item_id = Some(6519);
            state.sessions.get_mut(&conn_id).unwrap().fishing_shot_charged = true;
            handle_fishing_skill(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                conn_id,
                SKILL_FISHING,
                &mut out,
            );
            on_player_died(&mut state, conn_id, &mut out);
            assert!(state.sessions[&conn_id].fishing.is_none());
            assert!(!state.sessions[&conn_id].fishing_shot_charged);
        }

        // 7. Full-weight negative control uses consistent metadata.
        {
            let mut state = runtime.state.lock().unwrap();
            if let Some(a) = state.sessions.get_mut(&conn_id).unwrap().actor.as_mut() {
                a.max_load = 1.0;
            }
            assert!(award_caught_fish(
                &runtime.world_data,
                &runtime.store,
                &state,
                conn_id,
                char_id,
                6412,
            )
            .is_err());
        }

        // 8. Fisherman bypass guards: wrong NPC, out of range, insufficient SP, valid learn.
        {
            let mut state = runtime.state.lock().unwrap();
            let pos = state.hot_world.get_entity(char_id as u32).unwrap();
            spawn_test_npc(&runtime.world_data, &mut state, 77_001, 8562, pos.x, pos.y, pos.z);
            spawn_test_npc(&runtime.world_data, &mut state, 77_002, 8488, pos.x, pos.y, pos.z); // wrong NPC type
            state.sessions.get_mut(&conn_id).unwrap().known_skills.clear();
            state.sessions.get_mut(&conn_id).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                self_id: 8488,
                object_id: 77_002,
                name: "Wrong".to_string(),
                title: String::new(),
            });
            handle_bypass_fisherman(&runtime, &mut state, conn_id, &["fisherman", "learn"], &mut out);
            assert!(state.sessions[&conn_id].known_skills.is_empty(), "non-fisherman NPC rejected");

            // Valid NPC, out of range.
            let _ = state.hot_world.set_position(77_001, pos.x + 500.0, pos.y, pos.z);
            state.sessions.get_mut(&conn_id).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                self_id: 8562,
                object_id: 77_001,
                name: "Fisherman".to_string(),
                title: String::new(),
            });
            handle_bypass_fisherman(&runtime, &mut state, conn_id, &["fisherman", "learn"], &mut out);
            assert!(state.sessions[&conn_id].known_skills.is_empty(), "out-of-range fisherman rejected");

            // In range, insufficient SP (0 SP).
            let _ = state.hot_world.set_position(77_001, pos.x, pos.y, pos.z);
            handle_bypass_fisherman(&runtime, &mut state, conn_id, &["fisherman", "learn"], &mut out);
            assert!(state.sessions[&conn_id].known_skills.is_empty(), "0 SP cannot learn fishing skills");

            // Grant SP and learn succeeds; verify SkillsList packet emitted.
            runtime.store.lock().unwrap().record_experience(char_id, 25, 0, 1_000, true).unwrap();
            let out_before = out.len();
            handle_bypass_fisherman(&runtime, &mut state, conn_id, &["fisherman", "learn"], &mut out);
            assert_eq!(state.sessions[&conn_id].known_skills.len(), 4);
            let sp_after = runtime.store.lock().unwrap().character_by_id(char_id).unwrap().sp;
            assert_eq!(sp_after, 600, "4 fishing skills debit 400 SP atomically");
            assert!(
                out.len() >= out_before + 3,
                "learn must emit UserInfo, SkillsList, and NpcHtml"
            );

            // Already learned: does not charge SP again.
            handle_bypass_fisherman(&runtime, &mut state, conn_id, &["fisherman", "learn"], &mut out);
            let sp_repeat = runtime.store.lock().unwrap().character_by_id(char_id).unwrap().sp;
            assert_eq!(sp_repeat, 600, "repeat learn must not debit SP");

            // Partial learn (only 1 missing skill charges 100 SP, treats level 0 as unlearned).
            state.sessions.get_mut(&conn_id).unwrap().known_skills.insert(SKILL_REELING, (0, false));
            handle_bypass_fisherman(&runtime, &mut state, conn_id, &["fisherman", "learn"], &mut out);
            assert_eq!(state.sessions[&conn_id].known_skills[&SKILL_REELING].0, 1);
            let sp_partial = runtime.store.lock().unwrap().character_by_id(char_id).unwrap().sp;
            assert_eq!(sp_partial, 500, "partial learn charges exactly 100 SP");

            // Insufficient SP rollback leaves skills untouched and DB SP unchanged.
            {
                let mut st = runtime.store.lock().unwrap();
                let res = st.upsert_skills_with_sp_debit(
                    char_id,
                    9_999,
                    &[NewSkillSpec {
                        self_id: 9999,
                        name: "Test".to_string(),
                        passive: false,
                        level: 1,
                    }],
                );
                assert!(res.is_err());
                assert_eq!(st.character_by_id(char_id).unwrap().sp, 500);
                assert!(st.skills_for_character(char_id).iter().all(|&(id, _, _)| id != 9999));
            }
        }

        // 9. Fight-action guards: unlearned, dead, busy, and rodless (clears active fishing!).
        {
            let mut state = runtime.state.lock().unwrap();
            let pos = state.hot_world.get_entity(char_id as u32).unwrap();
            let z = runtime.world_data.water_zones[0];
            let _ = state.hot_world.set_position(
                char_id as u32,
                ((z.min_x + z.max_x) / 2) as f32,
                ((z.min_y + z.max_y) / 2) as f32,
                ((z.min_z + z.max_z) / 2) as f32,
            );
            let _ = pos;
            runtime
                .store
                .lock()
                .unwrap()
                .add_item(
                    char_id,
                    AddItemSpec {
                        self_id: 6519,
                        name: "Green Colored Lure".to_string(),
                        amount: 4,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
            state.sessions.get_mut(&conn_id).unwrap().equipped_lure_item_id = Some(6519);
            if let Some(a) = state.sessions.get_mut(&conn_id).unwrap().actor.as_mut() {
                a.paperdoll[7] = PaperdollSlot { id: 900_001, self_id: 6530, enchant: 0 };
            }
            // Start cast, switch to Fighting, then remove rod -> must abort & clear session.
            handle_fishing_skill(&runtime.world_data, &runtime.store, &mut state, conn_id, SKILL_FISHING, &mut out);
            state.sessions.get_mut(&conn_id).unwrap().fishing.as_mut().unwrap().fight.phase = FishingPhase::Fighting;
            state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().paperdoll[7] = PaperdollSlot::default();
            handle_fishing_skill(&runtime.world_data, &runtime.store, &mut state, conn_id, SKILL_PUMPING, &mut out);
            assert!(
                state.sessions[&conn_id].fishing.is_none(),
                "unequipping rod mid-fight must abort and clear fishing session"
            );

            // Dead player rejected.
            state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().paperdoll[7] = PaperdollSlot { id: 900_001, self_id: 6530, enchant: 0 };
            handle_fishing_skill(&runtime.world_data, &runtime.store, &mut state, conn_id, SKILL_FISHING, &mut out);
            let snap = state.hot_world.get_entity(char_id as u32).unwrap();
            state.hot_world.set_flags(char_id as u32, snap.flags & !FLAG_ALIVE);
            handle_fishing_skill(&runtime.world_data, &runtime.store, &mut state, conn_id, SKILL_PUMPING, &mut out);
            assert!(state.sessions[&conn_id].fishing.is_none());
            state.hot_world.set_flags(char_id as u32, snap.flags | FLAG_ALIVE);

            // Busy player (seated) rejected & cleared.
            handle_fishing_skill(&runtime.world_data, &runtime.store, &mut state, conn_id, SKILL_FISHING, &mut out);
            state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().seated = true;
            handle_fishing_skill(&runtime.world_data, &runtime.store, &mut state, conn_id, SKILL_PUMPING, &mut out);
            assert!(state.sessions[&conn_id].fishing.is_none());
            state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().seated = false;

            // Unlearned Pumping rejected without clearing.
            state.sessions.get_mut(&conn_id).unwrap().known_skills.remove(&SKILL_PUMPING);
            handle_fishing_skill(&runtime.world_data, &runtime.store, &mut state, conn_id, SKILL_FISHING, &mut out);
            handle_fishing_skill(&runtime.world_data, &runtime.store, &mut state, conn_id, SKILL_PUMPING, &mut out);
            assert!(state.sessions[&conn_id].fishing.is_some());

            // After consuming the last lure on cast, active fight keeps working,
            // while a subsequent cast with 0 lures rejects and clears the ghost toggle.
            state.sessions.get_mut(&conn_id).unwrap().known_skills.insert(SKILL_PUMPING, (1, false));
            assert_eq!(item_sum(&runtime, char_id, 6519), 0);
            assert_eq!(state.sessions[&conn_id].equipped_lure_item_id, None);
            state.sessions.get_mut(&conn_id).unwrap().fishing.as_mut().unwrap().fight.phase = FishingPhase::Fighting;
            state.sessions.get_mut(&conn_id).unwrap().fishing.as_mut().unwrap().fight.behavior = FishBehavior::Resting;
            handle_fishing_skill(&runtime.world_data, &runtime.store, &mut state, conn_id, SKILL_PUMPING, &mut out);
            assert!(
                state.sessions[&conn_id].fishing.is_some(),
                "active fight must continue after consuming the final lure on cast"
            );
            cancel_fishing(&mut state, conn_id, "", &mut out);
            state.sessions.get_mut(&conn_id).unwrap().equipped_lure_item_id = Some(6519);
            handle_fishing_skill(&runtime.world_data, &runtime.store, &mut state, conn_id, SKILL_FISHING, &mut out);
            assert!(
                state.sessions[&conn_id].fishing.is_none(),
                "ghost lure absent from inventory must not allow casting"
            );
            assert_eq!(state.sessions[&conn_id].equipped_lure_item_id, None);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn post_learn_dry_land_fishing_1312_emits_speak_and_action_failed() {
        let (dir, runtime, conn_id, char_id) = setup_fishing_runtime("dry_land_1312");
        let mut out = Vec::new();
        {
            let mut state = runtime.state.lock().unwrap();
            let pos = state.hot_world.get_entity(char_id as u32).unwrap();
            spawn_test_npc(&runtime.world_data, &mut state, 77_100, 8579, pos.x, pos.y, pos.z);
            state.sessions.get_mut(&conn_id).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                self_id: 8579,
                object_id: 77_100,
                name: "Klaus".to_string(),
                title: String::new(),
            });
            runtime.store.lock().unwrap().record_experience(char_id, 25, 0, 1_000, true).unwrap();
            handle_bypass_fisherman(&runtime, &mut state, conn_id, &["fisherman", "learn"], &mut out);
            assert!(state.sessions[&conn_id].known_skills.contains_key(&SKILL_FISHING));
            out.clear();
            super::skills::handle_skill_use_request(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                conn_id,
                SKILL_FISHING,
                false,
                &mut out,
            );
            let ops: Vec<u8> = out.iter().filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, f) => Some(l2_c4_protocol::framing::unframe_body(f).unwrap()[0]),
                _ => None,
            }).collect();
            assert_eq!(ops, vec![0x4a, 0x25], "dry-land SkillUse(1312) must emit Speak(0x4a) then ActionFailed(0x25), got {ops:?}");
            out.clear();
            state.sessions.get_mut(&conn_id).unwrap().active_npc_talk = None;
            handle_bypass_fisherman(&runtime, &mut state, conn_id, &["fisherman", "learn"], &mut out);
            let no_talk_ops: Vec<u8> = out.iter().filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, f) => Some(l2_c4_protocol::framing::unframe_body(f).unwrap()[0]),
                _ => None,
            }).collect();
            assert_eq!(no_talk_ops, vec![0x25], "fisherman bypass without active dialog must emit ActionFailed(0x25)");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn ex_packets_with_sub(out: &[OutboundCmd], target_sub: u16) -> Vec<Vec<u8>> {
        out.iter()
            .filter_map(|cmd| {
                let framed = match cmd {
                    OutboundCmd::Send(_, bytes) => bytes.as_slice(),
                    _ => return None,
                };
                if framed.len() < 2 {
                    return None;
                }
                let bytes = &framed[2..];
                if bytes.len() >= 3 && bytes[0] == 0xfe {
                    let sub = u16::from_le_bytes([bytes[1], bytes[2]]);
                    if sub == target_sub {
                        return Some(bytes.to_vec());
                    }
                }
                None
            })
            .collect()
    }

    #[test]
    fn fishing_wire_fields_match_c4_656_semantics() {
        use l2_c4_protocol::wire::PacketReader;

        let (dir, runtime, conn_id, char_id) = setup_fishing_runtime("wire_656");
        move_to_water(&runtime, char_id);

        // Normal lure (6519), Event bait (6528), and Beginner lures (7807..=7809):
        // ExFishingStart.is_night_lure is always 0 in C4; ExFishingStartCombat.lure_type
        // is 0 for beginner lures and 1 for normal/event lures, with is_deceptive = 0.
        for (lure_id, want_lure_type) in [(6519, 1u8), (6528, 1u8), (7807, 0u8), (7809, 0u8)] {
            let mut out = Vec::new();
            equip_rod_and_lure(&runtime, conn_id, char_id, 6530, lure_id);
            let mut state = runtime.state.lock().unwrap();
            handle_fishing_skill(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                conn_id,
                SKILL_FISHING,
                &mut out,
            );
            let starts = ex_packets_with_sub(&out, 0x13);
            assert_eq!(starts.len(), 1, "lure {lure_id} must emit ExFishingStart");
            assert_eq!(starts[0].len(), 32, "ExFishingStart must be 24-byte (ch)dddddc payload + finish(true) checksum/align = 32 bytes");
            let mut sr = PacketReader::new(&starts[0]);
            assert_eq!(sr.read_h().unwrap(), 0x13);
            let _ = (sr.read_d().unwrap(), sr.read_d().unwrap(), sr.read_d().unwrap(), sr.read_d().unwrap(), sr.read_d().unwrap());
            assert_eq!(sr.read_c().unwrap(), 0, "C4 lure {lure_id} must emit is_night_lure=0");

            out.clear();
            {
                let active = state.sessions.get_mut(&conn_id).unwrap().fishing.as_mut().unwrap();
                active.fight.wait_remaining_sec = 1;
                active.next_tick_ms = 0;
            }
            tick_fishing(&mut state, 1_000_000, &mut out);
            let combats = ex_packets_with_sub(&out, 0x15);
            assert_eq!(combats.len(), 1, "lure {lure_id} must emit ExFishingStartCombat");
            let mut cr = PacketReader::new(&combats[0]);
            assert_eq!(cr.read_h().unwrap(), 0x15);
            let _ = (cr.read_d().unwrap(), cr.read_d().unwrap(), cr.read_d().unwrap(), cr.read_c().unwrap());
            assert_eq!(cr.read_c().unwrap(), want_lure_type, "lure {lure_id} lure_type mismatch");
            assert_eq!(cr.read_c().unwrap(), 0, "is_deceptive must be 0");

            // Check Fighting tick, Hit, WrongPhasePenalty, and Caught on lure 6519.
            if lure_id == 6519 {
                out.clear();
                {
                    let active = state.sessions.get_mut(&conn_id).unwrap().fishing.as_mut().unwrap();
                    active.fight.behavior = FishBehavior::Pulling;
                    active.next_tick_ms = 0;
                }
                tick_fishing(&mut state, 2_000_000, &mut out);
                let tick_regens = ex_packets_with_sub(&out, 0x16);
                assert_eq!(tick_regens.len(), 1);
                let mut tr = PacketReader::new(&tick_regens[0]);
                assert_eq!(tr.read_h().unwrap(), 0x16);
                let _ = (tr.read_d().unwrap(), tr.read_d().unwrap(), tr.read_d().unwrap());
                let _hp_mode = tr.read_c().unwrap();
                assert_eq!(tr.read_c().unwrap(), 0, "tick good_use");
                assert_eq!(tr.read_c().unwrap(), 0, "tick anim");
                assert_eq!(tr.read_d().unwrap(), 0, "tick penalty");
                assert_eq!(tr.read_c().unwrap(), 0, "non-deceptive hp_bar_color must be 0");

                // Hit (Pulling + Reel) -> penalty=0, hp_bar_color=0, good_use=1, anim=2.
                out.clear();
                state.sessions.get_mut(&conn_id).unwrap().fishing.as_mut().unwrap().fight.behavior =
                    FishBehavior::Pulling;
                state.sessions.get_mut(&conn_id).unwrap().fishing.as_mut().unwrap().fight.hp = 300;
                handle_fishing_skill(
                    &runtime.world_data,
                    &runtime.store,
                    &mut state,
                    conn_id,
                    SKILL_REELING,
                    &mut out,
                );
                let hit_regens = ex_packets_with_sub(&out, 0x16);
                assert_eq!(hit_regens.len(), 1);
                let mut hr = PacketReader::new(&hit_regens[0]);
                assert_eq!(hr.read_h().unwrap(), 0x16);
                let _ = (hr.read_d().unwrap(), hr.read_d().unwrap());
                assert!(hr.read_d().unwrap() < 300, "Hit must reduce fish HP");
                assert_eq!(hr.read_c().unwrap(), 1, "Hit hp_mode=Pulling");
                assert_eq!(hr.read_c().unwrap(), 1, "Hit good_use=1");
                assert_eq!(hr.read_c().unwrap(), 2, "Reel anim=2");
                assert_eq!(hr.read_d().unwrap(), 0, "Hit penalty must be 0");
                assert_eq!(hr.read_c().unwrap(), 0, "Hit hp_bar_color must be 0");

                // WrongPhasePenalty (Pulling + Pump) -> penalty=0, hp_bar_color=0, good_use=2, anim=1.
                out.clear();
                state.sessions.get_mut(&conn_id).unwrap().fishing.as_mut().unwrap().fight.behavior =
                    FishBehavior::Pulling;
                state.sessions.get_mut(&conn_id).unwrap().fishing.as_mut().unwrap().fight.hp = 200;
                handle_fishing_skill(
                    &runtime.world_data,
                    &runtime.store,
                    &mut state,
                    conn_id,
                    SKILL_PUMPING,
                    &mut out,
                );
                let bad_regens = ex_packets_with_sub(&out, 0x16);
                assert_eq!(bad_regens.len(), 1);
                let mut br = PacketReader::new(&bad_regens[0]);
                assert_eq!(br.read_h().unwrap(), 0x16);
                let _ = (br.read_d().unwrap(), br.read_d().unwrap());
                assert!(br.read_d().unwrap() > 200, "WrongPhasePenalty must regen fish HP");
                assert_eq!(br.read_c().unwrap(), 1, "Bad hp_mode=Pulling");
                assert_eq!(br.read_c().unwrap(), 2, "Bad good_use=2");
                assert_eq!(br.read_c().unwrap(), 1, "Pump anim=1");
                assert_eq!(br.read_d().unwrap(), 0, "Bad penalty must be 0");
                assert_eq!(br.read_c().unwrap(), 0, "Bad hp_bar_color must be 0");

                // Caught (1-hit kill) -> ExFishingHpRegen(fish_hp=0, good_use=1, anim=1, penalty=0, hp_bar_color=0) BEFORE ExFishingEnd(is_win=1).
                out.clear();
                let active = state.sessions.get_mut(&conn_id).unwrap().fishing.as_mut().unwrap();
                active.fight.behavior = FishBehavior::Resting;
                active.fight.hp = 10;
                handle_fishing_skill(
                    &runtime.world_data,
                    &runtime.store,
                    &mut state,
                    conn_id,
                    SKILL_PUMPING,
                    &mut out,
                );
                let ex_seq: Vec<u16> = out
                    .iter()
                    .filter_map(|cmd| {
                        let framed = match cmd {
                            OutboundCmd::Send(_, bytes) => bytes.as_slice(),
                            _ => return None,
                        };
                        let b = framed.get(2..)?;
                        (b.len() >= 3 && b[0] == 0xfe).then(|| u16::from_le_bytes([b[1], b[2]]))
                    })
                    .collect();
                assert_eq!(ex_seq, vec![0x16, 0x14], "Caught must emit 0x16 before 0x14");
                let caught_regen = ex_packets_with_sub(&out, 0x16);
                let mut kr = PacketReader::new(&caught_regen[0]);
                assert_eq!(kr.read_h().unwrap(), 0x16);
                let _ = (kr.read_d().unwrap(), kr.read_d().unwrap());
                assert_eq!(kr.read_d().unwrap(), 0, "Caught fish_hp must be 0");
                assert_eq!(kr.read_c().unwrap(), 0, "Caught hp_mode=Resting");
                assert_eq!(kr.read_c().unwrap(), 1, "Caught good_use=1");
                assert_eq!(kr.read_c().unwrap(), 1, "Caught Pump anim=1");
                assert_eq!(kr.read_d().unwrap(), 0, "Caught penalty must be 0");
                assert_eq!(kr.read_c().unwrap(), 0, "Caught hp_bar_color must be 0");
                let caught_end = ex_packets_with_sub(&out, 0x14);
                let mut er = PacketReader::new(&caught_end[0]);
                assert_eq!(er.read_h().unwrap(), 0x14);
                let _ = er.read_d().unwrap();
                assert_eq!(er.read_c().unwrap(), 1, "Caught is_win must be 1");
            } else {
                cancel_fishing(&mut state, conn_id, "", &mut out);
            }
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fishing_monster_ambush_spawns_level_matched_template() {
        use l2_c4_protocol::wire::PacketReader;
        let find_seed = |want_ambush: bool| -> u64 {
            for seed in 1_u64..10_000 {
                let mut rng = l2_hot_combat_core::CombatRng::new(seed);
                let _catch_roll = rng.next_f64();
                let ambush_roll = rng.next_f64();
                let hit = ambush_roll < l2_items_core::fishing::FISHING_MONSTER_SPAWN_CHANCE;
                if hit == want_ambush {
                    return seed;
                }
            }
            panic!("failed to locate CombatRng seed for want_ambush={want_ambush}");
        };
        let contains_utf16 = |out: &[OutboundCmd], needle: &str| -> bool {
            let pat: Vec<u8> = needle.encode_utf16().flat_map(u16::to_le_bytes).collect();
            out.iter().any(|cmd| match cmd {
                OutboundCmd::Send(_, bytes) => bytes.windows(pat.len()).any(|w| w == pat.as_slice()),
                _ => false,
            })
        };

        // Positive control: drive real handle_fight_action with a seed that triggers ambush.
        let (dir, runtime, conn_id, char_id) = setup_fishing_runtime("monster-ambush-pos");
        let (wx, wy, wz) = move_to_water(&runtime, char_id);
        equip_rod_and_lure(&runtime, conn_id, char_id, 6530, 6519);
        {
            let mut state = runtime.state.lock().unwrap();
            let player_id = char_id as u32;
            let now_ms = state.wall_clock.now_ms();
            let mut fight = FishingFightState::new_waiting(40, false, 0.0);
            fight.phase = FishingPhase::Fighting;
            fight.behavior = FishBehavior::Resting;
            fight.hp = 1;
            {
                let sess = state.sessions.get_mut(&conn_id).unwrap();
                sess.known_skills.insert(SKILL_PUMPING, (1, false));
                sess.fishing = Some(ActiveFishingSession {
                    fight,
                    rod_grade: FishingGrade::D,
                    lure_item_id: 6519,
                    is_beginner_lure: false,
                    next_tick_ms: u64::MAX,
                });
            }
            let fish_before: i64 = (6411_u32..=6431)
                .map(|id| item_sum(&runtime, char_id, id))
                .sum();
            let despawns_before = state.npc_world.pending_quest_despawns.len();
            state.npc_world.rng = l2_hot_combat_core::CombatRng::new(find_seed(true));
            let mut out = Vec::new();
            assert!(handle_fight_action(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                conn_id,
                SKILL_PUMPING,
                1,
                now_ms,
                &mut out,
            ));

            let (&npc_id, meta) = state
                .npc_world
                .quest_spawns
                .iter()
                .find(|(_, m)| m.quest_id == FISHING_MONSTER_SPAWN_TAG)
                .expect("ambushing fishing monster must be recorded in quest_spawns");
            assert_eq!(meta.owner_char_id, super::npc_world::PUBLIC_TEMP_SPAWN_OWNER);
            assert!(
                state.npc_world.is_quest_spawn_visible_to(npc_id, char_id + 999, now_ms),
                "fishing monster must be visible to other players and party members"
            );
            assert_eq!(
                state.npc_world.pending_quest_despawns.len(),
                despawns_before + 1,
                "2-minute despawn timer must be scheduled"
            );
            let npc = state.npc_world.npcs.get(&npc_id).expect("spawned npc exists");
            assert_eq!(npc.template.self_id, 13248, "Lv40 fish must spawn fishing monster 13248");
            assert_eq!(npc.home_x, wx + 40);
            assert_eq!(npc.home_y, wy);
            assert_eq!(npc.home_z, wz);
            assert_eq!(
                npc.combat.as_ref().map(|c| c.target_id),
                Some(player_id),
                "fishing monster must immediately engage the angler in combat"
            );
            assert!(
                out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(_, bytes) if bytes.get(2) == Some(&0x16))),
                "NpcInfo (0x16) must be broadcast for the ambushing fishing monster"
            );
            let ends = ex_packets_with_sub(&out, 0x14);
            assert_eq!(ends.len(), 1);
            let mut er = PacketReader::new(&ends[0]);
            assert_eq!(er.read_h().unwrap(), 0x14);
            let _ = er.read_d().unwrap();
            assert_eq!(er.read_c().unwrap(), 0, "ambush must end fishing with is_win=0");
            assert!(
                contains_utf16(&out, "You have reeled in a monster instead of a peaceful catch!"),
                "ambush message must be sent"
            );
            assert!(
                !contains_utf16(&out, "Caught:"),
                "ambush must not emit contradictory Caught: message"
            );
            let fish_after: i64 = (6411_u32..=6431)
                .map(|id| item_sum(&runtime, char_id, id))
                .sum();
            assert_eq!(fish_after, fish_before, "ambush must not award a peaceful fish");
        }
        let _ = std::fs::remove_dir_all(&dir);

        // Negative control: non-ambush roll spawns 0 monsters and awards the caught fish.
        let (dir2, runtime2, conn2, char2) = setup_fishing_runtime("monster-ambush-neg");
        let _ = move_to_water(&runtime2, char2);
        equip_rod_and_lure(&runtime2, conn2, char2, 6530, 6519);
        {
            let mut state = runtime2.state.lock().unwrap();
            let mut fight = FishingFightState::new_waiting(40, false, 0.0);
            fight.phase = FishingPhase::Fighting;
            fight.behavior = FishBehavior::Resting;
            fight.hp = 1;
            {
                let sess = state.sessions.get_mut(&conn2).unwrap();
                sess.known_skills.insert(SKILL_PUMPING, (1, false));
                sess.fishing = Some(ActiveFishingSession {
                    fight,
                    rod_grade: FishingGrade::D,
                    lure_item_id: 6519,
                    is_beginner_lure: false,
                    next_tick_ms: u64::MAX,
                });
            }
            let fish_before: i64 = (6411_u32..=6431)
                .map(|id| item_sum(&runtime2, char2, id))
                .sum();
            state.npc_world.rng = l2_hot_combat_core::CombatRng::new(find_seed(false));
            let now_ms = state.wall_clock.now_ms();
            let mut out = Vec::new();
            assert!(handle_fight_action(
                &runtime2.world_data,
                &runtime2.store,
                &mut state,
                conn2,
                SKILL_PUMPING,
                1,
                now_ms,
                &mut out,
            ));
            assert!(
                state
                    .npc_world
                    .quest_spawns
                    .values()
                    .all(|m| m.quest_id != FISHING_MONSTER_SPAWN_TAG),
                "non-ambush roll must not spawn any fishing monster"
            );
            let ends = ex_packets_with_sub(&out, 0x14);
            assert_eq!(ends.len(), 1);
            let mut er = PacketReader::new(&ends[0]);
            assert_eq!(er.read_h().unwrap(), 0x14);
            let _ = er.read_d().unwrap();
            assert_eq!(er.read_c().unwrap(), 1, "peaceful catch must end fishing with is_win=1");
            assert!(contains_utf16(&out, "Caught:"), "peaceful catch must emit Caught: message");
            let fish_after: i64 = (6411_u32..=6431)
                .map(|id| item_sum(&runtime2, char2, id))
                .sum();
            assert_eq!(fish_after, fish_before + 1, "peaceful catch must award 1 fish");
        }
        let _ = std::fs::remove_dir_all(&dir2);

        // Special bait lure (7610) must suppress monster ambush even on an ambush RNG seed.
        let (dir3, runtime3, conn3, char3) = setup_fishing_runtime("special-lure-no-ambush");
        let _ = move_to_water(&runtime3, char3);
        equip_rod_and_lure(&runtime3, conn3, char3, 6530, 7610);
        {
            let mut state = runtime3.state.lock().unwrap();
            let mut fight = FishingFightState::new_waiting(40, false, 0.0);
            fight.phase = FishingPhase::Fighting;
            fight.behavior = FishBehavior::Resting;
            fight.hp = 1;
            {
                let sess = state.sessions.get_mut(&conn3).unwrap();
                sess.known_skills.insert(SKILL_PUMPING, (1, false));
                sess.fishing = Some(ActiveFishingSession {
                    fight,
                    rod_grade: FishingGrade::D,
                    lure_item_id: 7610,
                    is_beginner_lure: false,
                    next_tick_ms: u64::MAX,
                });
            }
            state.npc_world.rng = l2_hot_combat_core::CombatRng::new(find_seed(true));
            let now_ms = state.wall_clock.now_ms();
            let mut out = Vec::new();
            assert!(handle_fight_action(
                &runtime3.world_data,
                &runtime3.store,
                &mut state,
                conn3,
                SKILL_PUMPING,
                1,
                now_ms,
                &mut out,
            ));
            assert!(
                state
                    .npc_world
                    .quest_spawns
                    .values()
                    .all(|m| m.quest_id != FISHING_MONSTER_SPAWN_TAG),
                "special bait lure must suppress random fishing monster ambush"
            );
            assert_eq!(item_sum(&runtime3, char3, 7614), 1, "special bait lure 7610 must award chest 7614");
        }
        let _ = std::fs::remove_dir_all(&dir3);
    }
}
