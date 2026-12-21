#![forbid(unsafe_code)]
//! C4 Fishing minigame runtime (`fishing.rod_and_shot`, `fishing.activity`).
//!
//! All rod/lure/shot classification, shot charge state machine, start validation,
//! fight HP/regen/pump/reel phase resolution, catch item selection, and bag
//! slot/weight capacity checks delegate directly to `l2_items_core::fishing`.
//!
//! Note on wire protocol: `l2-c4-protocol` does not define verified `ExFishing*`
//! opcodes/wire layouts yet, so this runtime emits verified `SystemMessage`-style
//! `Speak` (type 10), `SkillStarted`, `ActionFailed`, and `NpcHtml` packets without
//! guessing any opcodes.

use std::sync::{Arc, Mutex};

use l2_c4_protocol::game_responses::{encode_action_failed, encode_skill_started, encode_speak};
use l2_hot_world_core::FLAG_ALIVE;
use l2_items_core::fishing::{
    can_award_fish_catch, fishing_rod_grade, fishing_shot_grade, fishing_shot_skill_id,
    is_fisherman_npc, is_fishing_active_skill, is_fishing_lure, try_charge_fishing_shot,
    validate_fishing_start, FishingActionOutcome, FishingFightState, FishingGrade,
    FishingPhase, FishingStartInput, FishingTickOutcome, SKILL_FISHING,
    SKILL_FISHING_EXPERTISE, SKILL_PUMPING, SKILL_REELING,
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

/// Active fishing session owned by a single `ConnSession`.
#[derive(Debug, Clone)]
pub(super) struct ActiveFishingSession {
    pub fight: FishingFightState,
    pub rod_grade: FishingGrade,
    pub next_tick_ms: u64,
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
/// and fishing shots (`6535..=6540`). Returns `true` if the item was handled.
pub(super) fn try_use_fishing_item(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    item_self_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Ok(raw_id) = i32::try_from(item_self_id) else {
        return false;
    };
    let _ = world_data;

    if is_fishing_lure(raw_id) {
        let Some(session) = state.sessions.get_mut(&conn_id) else {
            return true;
        };
        if session.equipped_lure_item_id == Some(raw_id) {
            session.equipped_lure_item_id = None;
            send_fishing_msg(state, conn_id, "Lure unequipped.", outbound);
        } else {
            session.equipped_lure_item_id = Some(raw_id);
            send_fishing_msg(
                state,
                conn_id,
                &format!("Lure #{raw_id} equipped for fishing."),
                outbound,
            );
        }
        return true;
    }

    let Some(shot_grade) = fishing_shot_grade(raw_id) else {
        return false;
    };
    let Some((player_id, rod_grade, already_charged)) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| {
            let actor = s.actor.as_ref()?;
            let rod = equipped_fishing_rod(actor).map(|(_, g)| g);
            let charged = s
                .fishing
                .as_ref()
                .map_or(s.fishing_shot_charged, |f| f.fight.shot_charged);
            Some((actor.char_id as u32, rod, charged))
        })
    else {
        return true;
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
        return true;
    }

    let debit_res = match store.lock() {
        Ok(mut st) => st.exchange_items(char_id, &[(item_self_id, 1)], &[]),
        Err(_) => {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return true;
        }
    };
    if debit_res.is_err() {
        send_fishing_msg(state, conn_id, "You have no fishing shots remaining.", outbound);
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return true;
    }

    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.fishing_shot_charged = true;
        if let Some(active) = session.fishing.as_mut() {
            active.fight.shot_charged = true;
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
    let now_ms = state.wall_clock.now_ms();
    match skill_id {
        SKILL_FISHING => handle_cast_fishing(world_data, state, conn_id, now_ms, outbound),
        SKILL_PUMPING | SKILL_REELING => {
            handle_fight_action(world_data, store, state, conn_id, skill_id, outbound)
        }
        _ => false,
    }
}

fn handle_cast_fishing(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    conn_id: u64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    // Re-casting Fishing while already fishing cancels the active cast cleanly.
    let already_fishing = state
        .sessions
        .get(&conn_id)
        .is_some_and(|s| s.fishing.is_some());
    if already_fishing {
        cancel_fishing(state, conn_id, "Fishing cancelled.", outbound);
        return true;
    }

    let Some((player_id, head, is_alive, is_busy, rod_id, lure_id, fish_lvl, shot_charged)) =
        state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let actor = s.actor.as_ref()?;
                let pid = actor.char_id as u32;
                let snap = state.hot_world.get_entity(pid)?;
                let alive = (snap.flags & FLAG_ALIVE) != 0;
                let busy = s.combat.active_cast.is_some()
                    || s.combat.swing_end_ms > now_ms
                    || actor.seated
                    || actor.private_store_type != 0
                    || s.active_trade.is_some()
                    || s.active_merchant_trade.is_some()
                    || s.active_enchant_item.is_some();
                let rod_id = equipped_fishing_rod(actor).map(|(id, _)| id);
                let lure_id = equipped_lure(s);
                let exp_lvl = s
                    .known_skills
                    .get(&SKILL_FISHING_EXPERTISE)
                    .map(|&(lvl, _)| lvl)
                    .unwrap_or(1)
                    .max(1);
                let target_lvl = (actor.level.max(1)).min(exp_lvl * 3 + 10);
                Some((
                    pid,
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

    let _ = state.hot_world.stop_movement(player_id);
    let rng = state.npc_world.rng.next_f64();
    let fight = FishingFightState::new_waiting(fish_lvl, shot_charged, rng);
    let wait_sec = fight.wait_remaining_sec;
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.fishing_shot_charged = false;
        session.fishing = Some(ActiveFishingSession {
            fight,
            rod_grade,
            next_tick_ms: now_ms.saturating_add(FISHING_TICK_MS),
        });
    }
    send_fishing_msg(
        state,
        conn_id,
        &format!("You cast your line into the water. Waiting for a bite ({wait_sec}s)..."),
        outbound,
    );
    true
}

fn handle_fight_action(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    skill_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((char_id, skill_level)) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| {
            let actor = s.actor.as_ref()?;
            let lvl = s
                .known_skills
                .get(&skill_id)
                .map(|&(l, _)| l)
                .unwrap_or(1)
                .max(1);
            Some((actor.char_id, lvl))
        })
    else {
        return true;
    };

    let rng = state.npc_world.rng.next_f64();
    let action_outcome = {
        let Some(session) = state.sessions.get_mut(&conn_id) else {
            return true;
        };
        let Some(active) = session.fishing.as_mut() else {
            send_fishing_msg(state, conn_id, "You are not currently fishing.", outbound);
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return true;
        };
        if skill_id == SKILL_PUMPING {
            active.fight.apply_pump(skill_level, active.rod_grade, rng)
        } else {
            active.fight.apply_reel(skill_level, active.rod_grade, rng)
        }
    };

    match action_outcome {
        FishingActionOutcome::NotFighting => {
            send_fishing_msg(state, conn_id, "Wait until a fish takes the bait.", outbound);
        }
        FishingActionOutcome::Hit { damage, fish_hp, shot_used } => {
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
            if line_broke {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.fishing = None;
                }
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
            let shot_note = if shot_used { " (shot bonus!)" } else { "" };
            match award_caught_fish(world_data, store, state, conn_id, char_id, fish_item_id) {
                Ok(fish_name) => {
                    send_fishing_msg(
                        state,
                        conn_id,
                        &format!(
                            "Landed Lv.{fish_level} fish for {damage}{shot_note}! Caught: {fish_name}."
                        ),
                        outbound,
                    );
                    super::items::refresh_actor_equipment_and_stats(
                        world_data, store, state, conn_id, false, false, true, outbound,
                    );
                }
                Err(reason) => {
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
    let wire = world_data.item_wire.get(&fish_item_id);
    let fish_name = wire
        .map(|w| w.name.clone())
        .unwrap_or_else(|| format!("Fish #{fish_item_id}"));
    let fish_mass = wire
        .map(|w| if w.mass.is_finite() && w.mass > 0.0 { w.mass } else { DEFAULT_FISH_ITEM_MASS })
        .unwrap_or(DEFAULT_FISH_ITEM_MASS);
    let fish_stackable = wire.is_none_or(|w| w.stackable);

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
        let w = world_data.item_wire.get(&it.self_id);
        let stackable = w.is_some_and(|m| m.stackable);
        if let Some(m) = w {
            if m.mass.is_finite() && m.mass > 0.0 {
                current_load += (it.amount as f64) * m.mass;
            }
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

/// Cancels any active fishing session on move, death, disconnect, or re-cast.
pub(super) fn cancel_fishing(
    state: &mut WorldState,
    conn_id: u64,
    reason: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let had_fishing = state
        .sessions
        .get_mut(&conn_id)
        .and_then(|s| s.fishing.take())
        .is_some();
    if had_fishing && !reason.is_empty() {
        send_fishing_msg(state, conn_id, reason, outbound);
    }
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
        let outcome = {
            let Some(session) = state.sessions.get_mut(&conn_id) else {
                continue;
            };
            let Some(active) = session.fishing.as_mut() else {
                continue;
            };
            active.next_tick_ms = now_ms.saturating_add(FISHING_TICK_MS);
            active.fight.tick_second(rng)
        };
        match outcome {
            FishingTickOutcome::StillWaiting | FishingTickOutcome::AlreadyResolved => {}
            FishingTickOutcome::FishHooked { behavior, fish_hp } => {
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
                send_fishing_msg(state, conn_id, "Time ran out and the fish escaped.", outbound);
            }
            FishingTickOutcome::EscapedLineBreak => {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    session.fishing = None;
                }
                send_fishing_msg(state, conn_id, "The line snapped and the fish escaped.", outbound);
            }
        }
        // Defensive cleanup if somehow resolved without clearing.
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
    if !is_fisherman_npc(talk.self_id) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let sub = parts.get(1).copied().unwrap_or("info");
    let notice = match sub {
        "learn" => {
            let new_skills = [
                NewSkillSpec { self_id: SKILL_FISHING as u32, name: "Fishing".to_string(), passive: false, level: 1 },
                NewSkillSpec { self_id: SKILL_PUMPING as u32, name: "Pumping".to_string(), passive: false, level: 1 },
                NewSkillSpec { self_id: SKILL_REELING as u32, name: "Reeling".to_string(), passive: false, level: 1 },
                NewSkillSpec { self_id: SKILL_FISHING_EXPERTISE as u32, name: "Fishing Expertise".to_string(), passive: true, level: 1 },
            ];
            let res = match runtime.store.lock() {
                Ok(mut st) => st.upsert_skills(char_id, &new_skills),
                Err(_) => Err(std::io::Error::other("store lock")),
            };
            match res {
                Ok(()) => {
                    if let Some(session) = state.sessions.get_mut(&conn_id) {
                        for sk in &new_skills {
                            session
                                .known_skills
                                .entry(sk.self_id as i32)
                                .or_insert((sk.level, sk.passive));
                        }
                    }
                    Some("Learned Fishing, Pumping, Reeling, and Fishing Expertise.")
                }
                Err(_) => Some("Failed to learn fishing skills."),
            }
        }
        "info" | "skills" => None,
        _ => Some("Unknown fishing guild action."),
    };
    let html = render_fisherman_html(state, conn_id, talk.self_id, notice);
    npc_dialog::send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
}

fn render_fisherman_html(
    state: &WorldState,
    conn_id: u64,
    _npc_self_id: u32,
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
    html.push_str("<a action=\"bypass -h fisherman learn\">Learn fishing skills (1312-1315)</a><br>");
    html.push_str("<a action=\"bypass -h fisherman info\">Refresh status</a><br>");
    html.push_str("</body></html>");
    html
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn fishing_full_cycle_positive_and_negative_controls() {
        let (dir, runtime, conn_id, char_id) = setup_fishing_runtime("full_cycle");
        let mut out = Vec::new();

        // 1. Blocked on dry land without rod/lure.
        {
            let mut state = runtime.state.lock().unwrap();
            assert!(handle_fishing_skill(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                conn_id,
                SKILL_FISHING,
                &mut out,
            ));
            assert!(state.sessions[&conn_id].fishing.is_none());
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

        // 3. Move to water zone; test shot consumption (positive control) and grade mismatch (negative control).
        move_to_water(&runtime, char_id);
        {
            let mut st = runtime.store.lock().unwrap();
            st.add_item(
                char_id,
                AddItemSpec {
                    self_id: 6536, // D-grade fishing shot
                    name: "Fishing Shot: D".to_string(),
                    amount: 2,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            st.add_item(
                char_id,
                AddItemSpec {
                    self_id: 6537, // C-grade fishing shot (mismatch)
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
            assert!(try_use_fishing_item(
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
        {
            let st = runtime.store.lock().unwrap();
            let d_count: i64 = st
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .filter(|i| i.self_id == 6536)
                .map(|i| i.amount)
                .sum();
            assert_eq!(d_count, 1, "one D-grade fishing shot must be consumed");
        }

        // 4. Cast succeeds in water with rod + lure and absorbs charged shot.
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
            let active = state.sessions[&conn_id]
                .fishing
                .as_ref()
                .expect("fishing session should start");
            assert!(active.fight.shot_charged);
        }

        // 5. Advance to fighting, force Resting behavior, pump until caught!
        {
            let mut state = runtime.state.lock().unwrap();
            let active = state.sessions.get_mut(&conn_id).unwrap().fishing.as_mut().unwrap();
            active.fight.phase = FishingPhase::Fighting;
            active.fight.behavior = l2_items_core::fishing::FishBehavior::Resting;
            active.fight.hp = 80;
            handle_fishing_skill(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                conn_id,
                SKILL_PUMPING,
                &mut out,
            );
            assert!(
                state.sessions[&conn_id].fishing.is_none(),
                "catching fish must clear fishing session"
            );
        }
        {
            let st = runtime.store.lock().unwrap();
            let ch = st.character_by_id(char_id).unwrap();
            let caught: Vec<_> = ch
                .items
                .iter()
                .filter(|i| (6411..=6482).contains(&i.self_id) || i.self_id == 7757)
                .collect();
            assert_eq!(caught.len(), 1, "exactly one extractable fish item awarded");
            assert!(
                runtime
                    .world_data
                    .extractable_by_item_id(caught[0].self_id)
                    .is_some(),
                "caught fish {} must be a valid extractable item",
                caught[0].self_id
            );
        }

        // 6. Move / disconnect cancels an active fishing session cleanly.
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
            assert!(state.sessions[&conn_id].fishing.is_some());
            cancel_fishing(&mut state, conn_id, "Moved.", &mut out);
            assert!(state.sessions[&conn_id].fishing.is_none());
        }

        // 7. Full-bag negative control blocks awarding catch without crashing.
        {
            let mut state = runtime.state.lock().unwrap();
            if let Some(a) = state.sessions.get_mut(&conn_id).unwrap().actor.as_mut() {
                a.max_load = 1.0; // too heavy to carry default fish mass
            }
            let res = award_caught_fish(
                &runtime.world_data,
                &runtime.store,
                &state,
                conn_id,
                char_id,
                6412,
            );
            assert!(res.is_err());
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
