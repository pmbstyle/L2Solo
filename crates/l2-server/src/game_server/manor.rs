//! C4 Castle Manor runtime: sowing (skill 2097 / seed items), harvesting (skill 2098),
//! Manor Manager NPC HTML dialogs & bypasses, and daily turnover/settlement tick.
//!
//! All pure C4 formulas live in `l2_siege_core::manor` (single source of truth).
//! Emits verified C4 `ExShowManorList` (`0xfe:0x1b`), `ExShowSeedInfo` (`0xfe:0x1c`),
//! `ExShowCropInfo` (`0xfe:0x1d`), `ExShowManorDefaultInfo` (`0xfe:0x1e`),
//! `ExShowSeedSetting` (`0xfe:0x1f`), `ExShowCropSetting` (`0xfe:0x20`),
//! `ExShowProcureCropList` (`0xfe:0x21`), `ExShowProcureCropDetail` (`0xfe:0x22`),
//! and `SellSeedList` (`0xe8`) packets alongside `NpcHtml` Manor Manager bypass pages.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use l2_c4_protocol::ex_responses::{
    encode_ex_show_crop_info, encode_ex_show_manor_default_info, encode_ex_show_manor_list,
    encode_ex_show_procure_crop_detail, encode_ex_show_procure_crop_list,
    encode_ex_show_seed_info, CropInfoEntry, ManorDefaultInfoEntry, ManorListEntry,
    ProcureCropDetailEntry, ProcureCropListEntry, SeedInfoEntry,
};
use l2_c4_protocol::game_requests::{
    BuySeedRequest, ManorCropSaleEntry, ManorSetCropEntry, ManorSetSeedEntry,
};
use l2_c4_protocol::game_responses::{encode_action_failed, encode_console_text, encode_speak, ConsoleParam};
use l2_c4_protocol::manor_packets::{
    encode_ex_show_crop_setting, encode_ex_show_seed_setting, CropSettingEntry, SeedSettingEntry,
};
use l2_c4_protocol::s2c_world_responses::{encode_sell_seed_list, SellSeedEntry};
use l2_siege_core::manor::{
    evaluate_manor_tick, harvest_items, harvest_success_chance, is_manor_config_window_open,
    is_manor_lockout_window, manor_price_bounds, manor_price_within_bounds, seed_by_id,
    sow_success_chance,
};

use crate::data_loader::{LoadedWorldData, ManorCastleDef};
use crate::persistence::{next_manor_turnover_ms, ManorStateRow, WorldStore};

use super::combat::enter_npc_combat;
use super::npc_world::SownMobState;
use super::*;

const MANOR_TICK_INTERVAL_MS: i64 = 60_000;
const SOW_CAST_RANGE: f64 = 150.0;
const HARVEST_CAST_RANGE: f64 = 100.0;
pub(super) const HARVESTER_ITEM_ID: u32 = 5125;
pub(super) const HARVESTER_PRICE: i64 = 500;
const MANOR_TALK_RANGE: f64 = 250.0;
const CHAT_SYSTEM: i32 = 10;
const CONSOLE_OBTAINED_ADENA: i32 = 28;
const CONSOLE_OBTAINED_AMOUNT: i32 = 29;
const CONSOLE_OBTAINED_SINGLE: i32 = 30;
const CONSOLE_PARAM_NUMBER: i32 = 1;
const CONSOLE_PARAM_ITEM: i32 = 3;

#[inline]
fn is_session_busy(session: &ConnSession, actor: &PlayerActorView) -> bool {
    actor.private_store_type != 0
        || session.active_trade.is_some()
        || session.active_merchant_trade.is_some()
        || session.active_enchant_item.is_some()
}

#[inline]
fn in_range_2d(state: &WorldState, a_id: u32, b_id: u32, max_range: f64) -> bool {
    let (Some(a), Some(b)) = (state.hot_world.get_entity(a_id), state.hot_world.get_entity(b_id))
    else {
        return false;
    };
    let dx = f64::from(a.x) - f64::from(b.x);
    let dy = f64::from(a.y) - f64::from(b.y);
    dx.hypot(dy) <= max_range
}

#[inline]
fn in_talk_range_3d(state: &WorldState, a_id: u32, b_id: u32, max_range: f64) -> bool {
    let (Some(a), Some(b)) = (state.hot_world.get_entity(a_id), state.hot_world.get_entity(b_id))
    else {
        return false;
    };
    let dx = f64::from(a.x) - f64::from(b.x);
    let dy = f64::from(a.y) - f64::from(b.y);
    let dz = (f64::from(a.z) - f64::from(b.z)).abs();
    dx.hypot(dy) <= max_range && dz <= max_range
}

fn send_system_text(
    sessions: &mut HashMap<u64, ConnSession>,
    conn_id: u64,
    char_id: i64,
    text: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let pkt = encode_speak(char_id as i32, CHAT_SYSTEM, "", text);
    queue_send(sessions, conn_id, &pkt, outbound);
}

fn send_obtained_item_console(
    sessions: &mut HashMap<u64, ConnSession>,
    conn_id: u64,
    item_id: u32,
    amount: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let pkt = if item_id == 57 {
        let params = [ConsoleParam::Int {
            kind: CONSOLE_PARAM_NUMBER,
            value: amount.clamp(0, i64::from(i32::MAX)) as i32,
        }];
        encode_console_text(CONSOLE_OBTAINED_ADENA, &params)
    } else if amount == 1 {
        let params = [ConsoleParam::Int {
            kind: CONSOLE_PARAM_ITEM,
            value: item_id as i32,
        }];
        encode_console_text(CONSOLE_OBTAINED_SINGLE, &params)
    } else {
        let params = [
            ConsoleParam::Int {
                kind: CONSOLE_PARAM_ITEM,
                value: item_id as i32,
            },
            ConsoleParam::Int {
                kind: CONSOLE_PARAM_NUMBER,
                value: amount.clamp(0, i64::from(i32::MAX)) as i32,
            },
        ];
        encode_console_text(CONSOLE_OBTAINED_AMOUNT, &params)
    };
    queue_send(sessions, conn_id, &pkt, outbound);
}

fn resolve_player_seed_id(
    store: &Arc<Mutex<WorldStore>>,
    char_id: i64,
    preferred: Option<i32>,
) -> Option<i32> {
    let Ok(st) = store.lock() else {
        return None;
    };
    let ch = st.character_by_id(char_id)?;
    if let Some(pref) = preferred.filter(|&id| seed_by_id(id).is_some()) {
        if ch
            .items
            .iter()
            .any(|it| it.self_id == pref as u32 && it.amount > 0)
        {
            return Some(pref);
        }
    }
    ch.items
        .iter()
        .find(|it| it.amount > 0 && seed_by_id(it.self_id as i32).is_some())
        .map(|it| it.self_id as i32)
}

/// Whether `npc_id` is a live, attackable, non-raid, non-summon, not-already-sown mob.
pub(super) fn is_sowable_mob(state: &WorldState, npc_id: u32) -> bool {
    let Some(npc) = state.npc_world.npcs.get(&npc_id) else {
        return false;
    };
    !npc.dead
        && npc.template.is_attackable()
        && !npc.template.raid_boss
        && !state.npc_world.is_summon(npc_id)
        && npc.sown.is_none()
}

/// Pre-cast gate for Sowing (skill 2097): checks target eligibility and seed ownership.
pub(super) fn can_sow(
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    conn_id: u64,
    player_id: u32,
    npc_id: u32,
) -> bool {
    if !is_sowable_mob(state, npc_id) {
        return false;
    }
    let preferred = state.sessions.get(&conn_id).and_then(|s| s.active_seed_id);
    resolve_player_seed_id(store, i64::from(player_id), preferred).is_some()
}

/// Pre-cast gate for Harvesting (skill 2098): checks dead, sown, not harvested,
/// and owned by caster (or a member of the same party using loot mode type 2:
/// Random including Spoil).
pub(super) fn validate_harvest_cast_target(
    state: &WorldState,
    player_id: u32,
    npc_id: u32,
) -> bool {
    let Some(npc) = state.npc_world.npcs.get(&npc_id) else {
        return false;
    };
    let Some(sown) = npc.sown else {
        return false;
    };
    if !npc.dead || sown.harvested {
        return false;
    }
    let caster_id = i64::from(player_id);
    if sown.sower_char_id == caster_id {
        return true;
    }
    // Party loot mode 2 (Random incl. Spoil) permits party mates of the sower to harvest.
    state
        .sim
        .parties
        .group_for_char(sown.sower_char_id)
        .is_some_and(|(_, group)| {
            group.roster.distribution() == 2 && group.roster.contains(caster_id)
        })
}

/// Core sowing resolution taking an explicit `roll_pct` in `1..=100` for deterministic testing.
pub(super) fn execute_sow_with_roll(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    npc_id: u32,
    seed_id: i32,
    roll_pct: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let char_id = i64::from(player_id);
    let Some(seed) = seed_by_id(seed_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return false;
    };
    if !is_sowable_mob(state, npc_id) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return false;
    }
    let Some((player_level, player_alive)) = state.sessions.get(&conn_id).and_then(|s| {
        let actor = s.actor.as_ref()?;
        let snap = state.hot_world.get_entity(player_id)?;
        Some((actor.level as i32, (snap.flags & FLAG_ALIVE) != 0))
    }) else {
        return false;
    };
    if !player_alive {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return false;
    }
    let Some(target_level) = state.npc_world.npcs.get(&npc_id).map(|n| n.template.level) else {
        return false;
    };

    // Consume 1 seed atomically before rolling.
    let consumed_ok = {
        let Ok(mut st) = store.lock() else {
            return false;
        };
        let Some(ch) = st.character_by_id(char_id) else {
            return false;
        };
        let Some(item_row_id) = ch
            .items
            .iter()
            .find(|it| it.self_id == seed.seed_id as u32 && it.amount > 0)
            .map(|it| it.id)
        else {
            drop(st);
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return false;
        };
        match st.consume_item(char_id, item_row_id, 1, true) {
            Ok(_) => true,
            Err(err) => {
                eprintln!("l2-server: manor sow failed to consume seed {seed_id}: {err}");
                false
            }
        }
    };
    if !consumed_ok {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return false;
    }

    let chance = sow_success_chance(seed.seed_id, player_level, target_level);
    let succeeded = roll_pct <= chance;
    if succeeded {
        if let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) {
            npc.sown = Some(SownMobState {
                seed_id: seed.seed_id,
                sower_char_id: char_id,
                harvested: false,
            });
        }
        send_system_text(
            &mut state.sessions,
            conn_id,
            char_id,
            "The seed was successfully sown.",
            outbound,
        );
    } else {
        send_system_text(
            &mut state.sessions,
            conn_id,
            char_id,
            "The seed was not sown.",
            outbound,
        );
        let now_ms = state.wall_clock.now_ms();
        enter_npc_combat(state, npc_id, player_id, now_ms, outbound);
    }
    super::items::refresh_actor_equipment_and_stats(
        world_data,
        store,
        state,
        conn_id,
        false,
        false,
        true,
        outbound,
    );
    succeeded
}

/// Lands Sowing (skill 2097) at the end of its cast.
pub(super) fn land_sow(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    npc_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    if !in_range_2d(state, player_id, npc_id, SOW_CAST_RANGE) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let preferred = state.sessions.get(&conn_id).and_then(|s| s.active_seed_id);
    let Some(seed_id) = resolve_player_seed_id(store, i64::from(player_id), preferred) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let roll_pct = ((state.npc_world.rng.next_u64() % 100) as i32) + 1;
    let _ = execute_sow_with_roll(
        world_data, store, state, conn_id, player_id, npc_id, seed_id, roll_pct, outbound,
    );
}

/// Direct seed-item double-click handler (`items.rs::on_use_item`).
/// Validates alive, non-busy, valid seed, target mob, and range, then sows immediately.
pub(super) fn on_use_seed_item(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    seed_self_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((player_id, target_id, busy, alive)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        let snap = state.hot_world.get_entity(actor.char_id as u32)?;
        let busy = s.combat.active_cast.is_some() || is_session_busy(s, actor);
        Some((
            actor.char_id as u32,
            s.target_id,
            busy,
            (snap.flags & FLAG_ALIVE) != 0,
        ))
    }) else {
        return;
    };
    if !alive || busy {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let Some(seed_id) = i32::try_from(seed_self_id)
        .ok()
        .filter(|&id| seed_by_id(id).is_some())
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.active_seed_id = Some(seed_id);
    }
    let Some(npc_id) = target_id.and_then(|id| u32::try_from(id).ok()) else {
        send_system_text(
            &mut state.sessions,
            conn_id,
            i64::from(player_id),
            "Seed selected. Target a monster to sow it.",
            outbound,
        );
        return;
    };
    let (Some(psnap), Some(tsnap)) = (
        state.hot_world.get_entity(player_id),
        state.hot_world.get_entity(npc_id),
    ) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let dist = (f64::from(psnap.x) - f64::from(tsnap.x))
        .hypot(f64::from(psnap.y) - f64::from(tsnap.y));
    if dist > SOW_CAST_RANGE {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let roll_pct = ((state.npc_world.rng.next_u64() % 100) as i32) + 1;
    let _ = execute_sow_with_roll(
        world_data, store, state, conn_id, player_id, npc_id, seed_id, roll_pct, outbound,
    );
}

/// Core harvesting resolution taking an explicit `roll_pct` in `1..=100` for deterministic testing.
pub(super) fn execute_harvest_with_roll(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    npc_id: u32,
    roll_pct: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<(i32, i32)> {
    let char_id = i64::from(player_id);
    if !validate_harvest_cast_target(state, player_id, npc_id) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return None;
    }
    let Some((player_level, player_alive, expand_inv_level, max_load)) =
        state.sessions.get(&conn_id).and_then(|s| {
            let actor = s.actor.as_ref()?;
            let snap = state.hot_world.get_entity(player_id)?;
            Some((
                actor.level as i32,
                (snap.flags & FLAG_ALIVE) != 0,
                actor.expand_inventory_level,
                actor.max_load,
            ))
        })
    else {
        return None;
    };
    if !player_alive {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return None;
    }
    let Some((seed_id, target_level, strong_skills)) = state.npc_world.npcs.get(&npc_id).and_then(|n| {
        let sown = n.sown?;
        Some((
            sown.seed_id,
            n.template.level,
            n.template.strong_type_skill_ids.clone(),
        ))
    }) else {
        return None;
    };

    let chance = harvest_success_chance(player_level, target_level);
    if roll_pct > chance {
        if let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) {
            if let Some(sown) = npc.sown.as_mut() {
                sown.harvested = true;
            }
        }
        send_system_text(
            &mut state.sessions,
            conn_id,
            char_id,
            "The harvest has failed.",
            outbound,
        );
        return None;
    }

    let Some(crop) = harvest_items(seed_id, target_level, &strong_skills) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return None;
    };
    let awarded = {
        let Ok(mut st) = store.lock() else {
            return None;
        };
        st.manor_award_crop(
            char_id,
            crop.self_id as u32,
            i64::from(crop.amount),
            expand_inv_level,
            max_load,
        )
    };
    match awarded {
        Ok(_) => {
            if let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) {
                if let Some(sown) = npc.sown.as_mut() {
                    sown.harvested = true;
                }
            }
            send_obtained_item_console(
                &mut state.sessions,
                conn_id,
                crop.self_id as u32,
                i64::from(crop.amount),
                outbound,
            );
            super::items::refresh_actor_equipment_and_stats(
                world_data,
                store,
                state,
                conn_id,
                true,
                false,
                true,
                outbound,
            );
            Some((crop.self_id, crop.amount))
        }
        Err(err) => {
            eprintln!("l2-server: manor harvest failed to credit crop {}: {err}", crop.self_id);
            send_system_text(
                &mut state.sessions,
                conn_id,
                char_id,
                "Unable to harvest crop: inventory full or overweight.",
                outbound,
            );
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            None
        }
    }
}

/// Lands Harvesting (skill 2098) at the end of its cast.
pub(super) fn land_harvest(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    npc_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    if !in_range_2d(state, player_id, npc_id, HARVEST_CAST_RANGE) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let roll_pct = ((state.npc_world.rng.next_u64() % 100) as i32) + 1;
    let _ = execute_harvest_with_roll(
        world_data, store, state, conn_id, player_id, npc_id, roll_pct, outbound,
    );
}

fn castle_treasury(state: &WorldState, castle_id: u32) -> i64 {
    state
        .sim
        .sieges
        .iter()
        .find(|c| c.id == castle_id)
        .map_or(0, |c| c.treasury)
}

fn castle_owner_clan_id(state: &WorldState, castle_id: u32) -> Option<i64> {
    state
        .sim
        .sieges
        .iter()
        .find(|c| c.id == castle_id)
        .and_then(|c| c.owner_clan_id)
}

pub(crate) fn set_castle_treasury(state: &mut WorldState, castle_id: u32, treasury: i64) {
    if let Some(c) = state.sim.sieges.iter_mut().find(|c| c.id == castle_id) {
        c.treasury = treasury;
    }
}

fn is_castle_lord(
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    char_id: i64,
    castle_id: u32,
) -> bool {
    let Some(owner_clan) = castle_owner_clan_id(state, castle_id) else {
        return false;
    };
    let Ok(st) = store.lock() else {
        return false;
    };
    let Some(ch) = st.character_by_id(char_id) else {
        return false;
    };
    if ch.clan_id != owner_clan || owner_clan <= 0 {
        return false;
    }
    st.clan_by_id(owner_clan)
        .is_some_and(|clan| clan.leader_id == char_id)
}

fn item_name_for(world_data: &LoadedWorldData, item_id: i32) -> String {
    world_data
        .item_wire
        .get(&(item_id as u32))
        .map(|w| w.name.clone())
        .unwrap_or_else(|| format!("Item #{item_id}"))
}

pub(crate) fn item_price_for(world_data: &LoadedWorldData, item_id: i32) -> i64 {
    world_data
        .item_wire
        .get(&(item_id as u32))
        .map(|w| w.price.max(1.0) as i64)
        .unwrap_or(1)
}

fn render_main_html(
    castle: &ManorCastleDef,
    npc_self_id: u32,
    state: &WorldState,
    is_lord: bool,
    message: &str,
) -> String {
    let name = super::siege::castle_name(castle.castle_id);
    let treasury = castle_treasury(state, castle.castle_id);
    let mut html = format!("<html><body><center>{name} Manor Manager</center><br>");
    if !message.is_empty() {
        html.push_str(&format!("{}<br><br>", super::npc_dialog::html_esc(message)));
    }
    html.push_str(&format!("Castle treasury: {treasury} Adena<br><br>"));
    html.push_str(r#"<a action="bypass -h manor seed_info">View &amp; Buy Seeds</a><br>"#);
    html.push_str(r#"<a action="bypass -h manor crop_info">View &amp; Sell Crops</a><br>"#);
    html.push_str(r#"<a action="bypass -h manor buy_seed_list">Open Seed Purchase List</a><br>"#);
    html.push_str(r#"<a action="bypass -h manor procure_list">View Procured Crops</a><br>"#);
    html.push_str(r#"<a action="bypass -h manor manor_list">View Manor List</a><br>"#);
    html.push_str(r#"<a action="bypass -h manor default_info">View Default Manor Info</a><br>"#);
    html.push_str(r#"<a action="bypass -h manor buy_harvester">Buy Harvester (500 Adena)</a><br>"#);
    if i32::try_from(npc_self_id)
        .is_ok_and(|i| !l2_items_core::npc_shop_buy_lists::fetch_for_npc(i).is_empty())
    {
        html.push_str(r#"<a action="bypass -h buy-shop npc">Buy supplies</a><br>"#);
    }
    if is_lord {
        html.push_str(r#"<a action="bypass -h manor configure">Configure Next Period</a><br>"#);
    }
    html.push_str("</body></html>");
    html
}

#[inline]
fn clamp_i32(v: i64) -> i32 {
    v.clamp(0, i64::from(i32::MAX)) as i32
}

fn build_seed_setting_packet(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    castle: &ManorCastleDef,
) -> Result<Vec<u8>, String> {
    let st = store
        .lock()
        .map_err(|_| "store lock poisoned".to_string())?;
    let today_rows = st
        .load_manor_production(i64::from(castle.castle_id), 0)
        .map_err(|e| format!("load manor production period 0: {e}"))?;
    let next_rows = st
        .load_manor_production(i64::from(castle.castle_id), 1)
        .map_err(|e| format!("load manor production period 1: {e}"))?;
    drop(st);
    let entries: Vec<SeedSettingEntry> = castle
        .seeds
        .iter()
        .map(|def| {
            let base_price = item_price_for(world_data, def.seed_id);
            let (min_price, max_price) = manor_price_bounds(base_price);
            let today = today_rows.iter().find(|r| r.seed_id == def.seed_id);
            let next = next_rows.iter().find(|r| r.seed_id == def.seed_id);
            SeedSettingEntry {
                seed_id: def.seed_id,
                level: seed_by_id(def.seed_id).map_or(1, |s| s.level),
                reward1_id: def.reward1_id,
                reward2_id: def.reward2_id,
                sales_limit: clamp_i32(def.seed_limit),
                base_price: clamp_i32(base_price),
                min_price: clamp_i32(min_price),
                max_price: clamp_i32(max_price),
                today_sales: today.map_or(0, |r| clamp_i32(r.start_produce)),
                today_price: today.map_or(clamp_i32(base_price), |r| clamp_i32(r.seed_price)),
                next_sales: next.map_or(0, |r| clamp_i32(r.start_produce)),
                next_price: next.map_or(clamp_i32(base_price), |r| clamp_i32(r.seed_price)),
            }
        })
        .collect();
    Ok(encode_ex_show_seed_setting(castle.castle_id as i32, &entries))
}

fn build_crop_setting_packet(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    castle: &ManorCastleDef,
) -> Result<Vec<u8>, String> {
    let st = store
        .lock()
        .map_err(|_| "store lock poisoned".to_string())?;
    let today_rows = st
        .load_manor_procure(i64::from(castle.castle_id), 0)
        .map_err(|e| format!("load manor procure period 0: {e}"))?;
    let next_rows = st
        .load_manor_procure(i64::from(castle.castle_id), 1)
        .map_err(|e| format!("load manor procure period 1: {e}"))?;
    drop(st);
    let entries: Vec<CropSettingEntry> = castle
        .seeds
        .iter()
        .map(|def| {
            let base_price = item_price_for(world_data, def.crop_id);
            let (min_price, max_price) = manor_price_bounds(base_price);
            let today = today_rows.iter().find(|r| r.crop_id == def.crop_id);
            let next = next_rows.iter().find(|r| r.crop_id == def.crop_id);
            CropSettingEntry {
                crop_id: def.crop_id,
                level: seed_by_id(def.seed_id).map_or(1, |s| s.level),
                reward1_id: def.reward1_id,
                reward2_id: def.reward2_id,
                buy_limit: clamp_i32(def.crop_limit),
                base_price: clamp_i32(base_price),
                min_price: clamp_i32(min_price),
                max_price: clamp_i32(max_price),
                today_buy: today.map_or(0, |r| clamp_i32(r.start_buy)),
                today_price: today.map_or(clamp_i32(base_price), |r| clamp_i32(r.price)),
                today_reward_type: today.map_or(1, |r| r.reward_type.clamp(1, 2) as u8),
                next_buy: next.map_or(0, |r| clamp_i32(r.start_buy)),
                next_price: next.map_or(clamp_i32(base_price), |r| clamp_i32(r.price)),
                next_reward_type: next.map_or(1, |r| r.reward_type.clamp(1, 2) as u8),
            }
        })
        .collect();
    Ok(encode_ex_show_crop_setting(castle.castle_id as i32, &entries))
}

fn build_manor_list_packet(world_data: &LoadedWorldData) -> Vec<u8> {
    let entries: Vec<ManorListEntry<'_>> = world_data
        .manor_castles
        .iter()
        .map(|c| ManorListEntry {
            manor_id: c.castle_id as i32,
            name: super::siege::castle_name(c.castle_id),
        })
        .collect();
    encode_ex_show_manor_list(&entries)
}

fn build_seed_info_packet(
    store: &Arc<Mutex<WorldStore>>,
    castle: &ManorCastleDef,
    hide_buttons: bool,
    next_period: i32,
) -> Result<Vec<u8>, String> {
    let rows = store
        .lock()
        .map_err(|_| "store lock poisoned".to_string())?
        .load_manor_production(i64::from(castle.castle_id), i64::from(next_period))
        .map_err(|e| format!("load manor production period {next_period}: {e}"))?;
    let reward_bufs: Vec<([i32; 1], [i32; 1], usize, usize)> = rows
        .iter()
        .map(|r| {
            let def = castle.seed_by_id(r.seed_id);
            let r1 = def.map_or(0, |d| d.reward1_id);
            let r2 = def.map_or(0, |d| d.reward2_id);
            ([r1], [r2], usize::from(r1 > 0), usize::from(r2 > 0))
        })
        .collect();
    let entries: Vec<SeedInfoEntry<'_>> = rows
        .iter()
        .zip(reward_bufs.iter())
        .map(|(r, (r1, r2, n1, n2))| SeedInfoEntry {
            seed_id: r.seed_id,
            can_produce: clamp_i32(r.can_produce),
            start_produce: clamp_i32(r.start_produce),
            price: clamp_i32(r.seed_price),
            level: seed_by_id(r.seed_id).map_or(1, |s| s.level),
            reward1_items: &r1[..*n1],
            reward2_items: &r2[..*n2],
        })
        .collect();
    Ok(encode_ex_show_seed_info(
        hide_buttons,
        castle.castle_id as i32,
        next_period,
        &entries,
    ))
}

fn build_crop_info_packet(
    store: &Arc<Mutex<WorldStore>>,
    castle: &ManorCastleDef,
    hide_buttons: bool,
    next_period: i32,
) -> Result<Vec<u8>, String> {
    let rows = store
        .lock()
        .map_err(|_| "store lock poisoned".to_string())?
        .load_manor_procure(i64::from(castle.castle_id), i64::from(next_period))
        .map_err(|e| format!("load manor procure period {next_period}: {e}"))?;
    let reward_bufs: Vec<([i32; 1], [i32; 1], usize, usize)> = rows
        .iter()
        .map(|r| {
            let def = castle.crop_by_id(r.crop_id);
            let r1 = def.map_or(0, |d| d.reward1_id);
            let r2 = def.map_or(0, |d| d.reward2_id);
            ([r1], [r2], usize::from(r1 > 0), usize::from(r2 > 0))
        })
        .collect();
    let entries: Vec<CropInfoEntry<'_>> = rows
        .iter()
        .zip(reward_bufs.iter())
        .map(|(r, (r1, r2, n1, n2))| {
            let seed_lvl = castle
                .crop_by_id(r.crop_id)
                .and_then(|d| seed_by_id(d.seed_id))
                .map_or(1, |s| s.level);
            CropInfoEntry {
                crop_id: r.crop_id,
                can_purchase: clamp_i32(r.can_buy),
                start_purchase: clamp_i32(r.start_buy),
                price: clamp_i32(r.price),
                reward_type: r.reward_type.clamp(1, 2) as u8,
                level: seed_lvl,
                reward1_items: &r1[..*n1],
                reward2_items: &r2[..*n2],
            }
        })
        .collect();
    Ok(encode_ex_show_crop_info(
        hide_buttons,
        castle.castle_id as i32,
        next_period,
        &entries,
    ))
}

fn build_manor_default_info_packet(
    world_data: &LoadedWorldData,
    castle: &ManorCastleDef,
    hide_buttons: bool,
) -> Vec<u8> {
    let reward_bufs: Vec<([i32; 1], [i32; 1], usize, usize)> = castle
        .seeds
        .iter()
        .map(|d| {
            (
                [d.reward1_id],
                [d.reward2_id],
                usize::from(d.reward1_id > 0),
                usize::from(d.reward2_id > 0),
            )
        })
        .collect();
    let entries: Vec<ManorDefaultInfoEntry<'_>> = castle
        .seeds
        .iter()
        .zip(reward_bufs.iter())
        .map(|(d, (r1, r2, n1, n2))| ManorDefaultInfoEntry {
            crop_id: d.crop_id,
            level: seed_by_id(d.seed_id).map_or(1, |s| s.level),
            seed_price: clamp_i32(item_price_for(world_data, d.seed_id)),
            crop_price: clamp_i32(item_price_for(world_data, d.crop_id)),
            reward1_items: &r1[..*n1],
            reward2_items: &r2[..*n2],
        })
        .collect();
    encode_ex_show_manor_default_info(hide_buttons, &entries)
}

fn build_procure_crop_list_packet(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    char_id: i64,
    castle: &ManorCastleDef,
) -> Result<Vec<u8>, String> {
    let st = store
        .lock()
        .map_err(|_| "store lock poisoned".to_string())?;
    let player_items = st
        .character_by_id(char_id)
        .map(|c| c.items)
        .unwrap_or_default();
    let mut rows_meta: Vec<(i32, i32, i32, [i32; 1], [i32; 1], usize, usize, i32, i32, i32, u8, i32)> =
        Vec::new();
    for target in &world_data.manor_castles {
        let procure_rows = st
            .load_manor_procure(i64::from(target.castle_id), 0)
            .map_err(|e| format!("load manor procure for castle {}: {e}", target.castle_id))?;
        for r in procure_rows {
            if r.can_buy <= 0 {
                continue;
            }
            let Some(def) = target.crop_by_id(r.crop_id) else {
                continue;
            };
            let owned = player_items
                .iter()
                .find(|it| it.self_id == r.crop_id as u32 && it.amount > 0);
            let item_obj_id = owned.map_or(0, |it| clamp_i32(it.id));
            let level = seed_by_id(def.seed_id).map_or(1, |s| s.level);
            rows_meta.push((
                item_obj_id,
                r.crop_id,
                level,
                [def.reward1_id],
                [def.reward2_id],
                usize::from(def.reward1_id > 0),
                usize::from(def.reward2_id > 0),
                target.castle_id as i32,
                clamp_i32(r.can_buy),
                clamp_i32(r.price),
                r.reward_type.clamp(1, 2) as u8,
                def.seed_id,
            ));
        }
    }
    drop(st);
    let entries: Vec<ProcureCropListEntry<'_>> = rows_meta
        .iter()
        .map(
            |(object_id, item_id, level, r1, r2, n1, n2, manor_id, amount, price, reward_type, seed_id)| {
                ProcureCropListEntry {
                    object_id: *object_id,
                    item_id: *item_id,
                    level: *level,
                    reward1_items: &r1[..*n1],
                    reward2_items: &r2[..*n2],
                    manor_id: *manor_id,
                    amount: *amount,
                    price: *price,
                    reward_type: *reward_type,
                    seed_id: *seed_id,
                }
            },
        )
        .collect();
    Ok(encode_ex_show_procure_crop_list(
        castle.castle_id as i32,
        &entries,
    ))
}

fn build_procure_crop_detail_packet(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    crop_id: i32,
) -> Result<Vec<u8>, String> {
    let st = store
        .lock()
        .map_err(|_| "store lock poisoned".to_string())?;
    let mut details = Vec::new();
    for target in &world_data.manor_castles {
        let rows = st
            .load_manor_procure(i64::from(target.castle_id), 0)
            .map_err(|e| format!("load manor procure detail: {e}"))?;
        if let Some(r) = rows.into_iter().find(|r| r.crop_id == crop_id && r.can_buy > 0) {
            details.push(ProcureCropDetailEntry {
                manor_id: target.castle_id as i32,
                amount: clamp_i32(r.can_buy),
                price: clamp_i32(r.price),
                reward_type: r.reward_type.clamp(1, 2) as u8,
            });
        }
    }
    Ok(encode_ex_show_procure_crop_detail(crop_id, &details))
}

fn build_sell_seed_list_packet(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    char_id: i64,
    castle: &ManorCastleDef,
) -> Result<Vec<u8>, String> {
    let st = store
        .lock()
        .map_err(|_| "store lock poisoned".to_string())?;
    let adena = st
        .character_by_id(char_id)
        .map(|c| {
            c.items
                .iter()
                .filter(|it| it.self_id == 57)
                .map(|it| it.amount)
                .sum::<i64>()
        })
        .unwrap_or(0);
    let rows = st
        .load_manor_production(i64::from(castle.castle_id), 0)
        .map_err(|e| format!("load manor production for sell_seed_list: {e}"))?;
    drop(st);
    let entries: Vec<SellSeedEntry> = rows
        .into_iter()
        .filter(|r| r.can_produce > 0)
        .map(|r| {
            let meta = world_data.item_wire.get(&(r.seed_id as u32));
            SellSeedEntry {
                item_type1: meta.map_or(4, |m| m.class1),
                object_id: r.seed_id,
                item_id: r.seed_id,
                count: clamp_i32(r.can_produce),
                item_type2: meta.map_or(5, |m| m.class2),
                custom_type1: 0,
                body_part: meta.map_or(0, |m| m.slot as i32),
                enchant_level: 0,
                custom_type2: 0,
                unknown_flag: 0,
                price: clamp_i32(r.seed_price),
            }
        })
        .collect();
    Ok(encode_sell_seed_list(
        clamp_i32(adena),
        castle.castle_id as i32,
        &entries,
    ))
}

fn manor_session_castle<'a>(
    world_data: &'a LoadedWorldData,
    state: &WorldState,
    conn_id: u64,
) -> Option<(i64, u32, &'a ManorCastleDef, i32, f64)> {
    let (npc_obj, npc_self_id, char_id, expand_inv, max_load, alive, busy) =
        state.sessions.get(&conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let talk = s.active_npc_talk.as_ref()?;
            let actor = s.actor.as_ref()?;
            let snap = state.hot_world.get_entity(actor.char_id as u32)?;
            Some((
                talk.object_id,
                talk.self_id,
                actor.char_id,
                actor.expand_inventory_level,
                actor.max_load,
                (snap.flags & FLAG_ALIVE) != 0,
                is_session_busy(s, actor),
            ))
        })?;
    let npc_alive = state
        .npc_world
        .npcs
        .get(&npc_obj)
        .is_some_and(|n| !n.dead && n.template.self_id == npc_self_id);
    if !alive
        || busy
        || !npc_alive
        || !in_talk_range_3d(state, char_id as u32, npc_obj, MANOR_TALK_RANGE)
    {
        return None;
    }
    let castle = world_data.manor_castle_by_npc(npc_self_id)?;
    Some((char_id, npc_obj, castle, expand_inv, max_load))
}

impl GameRuntime {
    /// Handles `ExRequestManorList` (`0xd0:0x0008`): replies `ExShowManorList` (`0xfe:0x001b`).
    pub(super) fn on_ex_request_manor_list(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if !state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.phase == ConnPhase::InWorld && s.actor.is_some())
        {
            return;
        }
        let pkt = build_manor_list_packet(&self.world_data);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    /// Handles `RequestBuySeed` (`0xc4`): buys one or more seeds from the active manor NPC.
    pub(super) fn on_request_buy_seed(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        req: BuySeedRequest,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, _npc_obj, castle, expand_inv, max_load)) =
            manor_session_castle(&self.world_data, state, conn_id)
        else {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        let now_ms = state.epoch_now_ms();
        if is_manor_lockout_window(now_ms)
            || req.manor_id != castle.castle_id as i32
            || req.entries.is_empty()
        {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
        let mut bought_any = false;
        for (seed_id, count) in req.entries {
            if count <= 0 || castle.seed_by_id(seed_id).is_none() {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                continue;
            }
            let res = self.store.lock().ok().map(|mut st| {
                st.manor_buy_seed(
                    char_id,
                    i64::from(castle.castle_id),
                    seed_id,
                    i64::from(count),
                    expand_inv,
                    max_load,
                )
            });
            match res {
                Some(Ok(outcome)) => {
                    bought_any = true;
                    set_castle_treasury(state, castle.castle_id, outcome.treasury_after);
                    send_obtained_item_console(
                        &mut state.sessions,
                        conn_id,
                        seed_id as u32,
                        i64::from(count),
                        outbound,
                    );
                }
                _ => {
                    queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                }
            }
        }
        if bought_any {
            let _ = super::items::refresh_actor_equipment_and_stats(
                &self.world_data,
                &self.store,
                state,
                conn_id,
                true,
                false,
                true,
                outbound,
            );
        }
    }

    /// Handles `ExProcureCropList` (`0xd0:0x0009`): sells harvested crops to procuring castles.
    pub(super) fn on_ex_procure_crop_list(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        entries: Vec<ManorCropSaleEntry>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, _npc_obj, source_castle, expand_inv, max_load)) =
            manor_session_castle(&self.world_data, state, conn_id)
        else {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        let now_ms = state.epoch_now_ms();
        if is_manor_lockout_window(now_ms) || entries.is_empty() {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
        let mut sold_any = false;
        for entry in entries {
            let Some(target) = self.world_data.manor_castle_by_id(entry.manor_id.max(0) as u32)
            else {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                continue;
            };
            let Some(seed_def) = target.crop_by_id(entry.item_id) else {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                continue;
            };
            if entry.count <= 0 {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                continue;
            }
            let r1_price = item_price_for(&self.world_data, seed_def.reward1_id);
            let r2_price = item_price_for(&self.world_data, seed_def.reward2_id);
            let cross = target.castle_id != source_castle.castle_id;
            let res = self.store.lock().ok().map(|mut st| {
                st.manor_sell_crop(
                    char_id,
                    i64::from(target.castle_id),
                    entry.item_id,
                    i64::from(entry.count),
                    seed_def.reward1_id as u32,
                    r1_price,
                    seed_def.reward2_id as u32,
                    r2_price,
                    cross,
                    expand_inv,
                    max_load,
                    now_ms,
                )
            });
            match res {
                Some(Ok(outcome)) => {
                    sold_any = true;
                    set_castle_treasury(state, target.castle_id, outcome.treasury_after);
                    send_obtained_item_console(
                        &mut state.sessions,
                        conn_id,
                        outcome.reward_item_id,
                        outcome.reward_amount,
                        outbound,
                    );
                }
                _ => {
                    queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                }
            }
        }
        if sold_any {
            let _ = super::items::refresh_actor_equipment_and_stats(
                &self.world_data,
                &self.store,
                state,
                conn_id,
                true,
                false,
                true,
                outbound,
            );
        }
    }

    /// Handles `ExSetSeed` (`0xd0:0x000a`): castle lord sets next-period seed orders.
    pub(super) fn on_ex_set_seed(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        manor_id: i32,
        entries: Vec<ManorSetSeedEntry>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, _npc_obj, castle, _, _)) =
            manor_session_castle(&self.world_data, state, conn_id)
        else {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        let now_ms = state.epoch_now_ms();
        if manor_id != castle.castle_id as i32
            || !is_castle_lord(&self.store, state, char_id, castle.castle_id)
            || is_manor_lockout_window(now_ms)
        {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
        for e in entries {
            let Some(def) = castle.seed_by_id(e.seed_id) else {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                continue;
            };
            let base = item_price_for(&self.world_data, e.seed_id);
            if !manor_price_within_bounds(i64::from(e.price), base) {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                continue;
            }
            match self.store.lock() {
                Ok(mut st) => {
                    if let Err(err) = st.manor_configure_seed(
                        i64::from(castle.castle_id),
                        e.seed_id,
                        i64::from(e.sales),
                        i64::from(e.price),
                        def.seed_limit,
                        now_ms,
                    ) {
                        eprintln!("l2-server: manor set_seed failed: {err}");
                        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                    }
                }
                Err(_) => {
                    eprintln!("l2-server: manor set_seed store lock poisoned");
                    queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                }
            }
        }
    }

    /// Handles `ExSetCrop` (`0xd0:0x000b`): castle lord sets next-period crop orders.
    pub(super) fn on_ex_set_crop(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        manor_id: i32,
        entries: Vec<ManorSetCropEntry>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, _npc_obj, castle, _, _)) =
            manor_session_castle(&self.world_data, state, conn_id)
        else {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        let now_ms = state.epoch_now_ms();
        if manor_id != castle.castle_id as i32
            || !is_castle_lord(&self.store, state, char_id, castle.castle_id)
            || is_manor_lockout_window(now_ms)
        {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
        for e in entries {
            let Some(def) = castle.crop_by_id(e.crop_id) else {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                continue;
            };
            let base = item_price_for(&self.world_data, e.crop_id);
            if !manor_price_within_bounds(i64::from(e.price), base) {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                continue;
            }
            match self.store.lock() {
                Ok(mut st) => {
                    if let Err(err) = st.manor_configure_crop(
                        i64::from(castle.castle_id),
                        e.crop_id,
                        i64::from(e.sales),
                        i64::from(e.price),
                        i64::from(e.crop_type),
                        def.crop_limit,
                        now_ms,
                    ) {
                        eprintln!("l2-server: manor set_crop failed: {err}");
                        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                    }
                }
                Err(_) => {
                    eprintln!("l2-server: manor set_crop store lock poisoned");
                    queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                }
            }
        }
    }
}

fn render_seed_info_html(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    castle: &ManorCastleDef,
    now_ms: i64,
    message: &str,
) -> String {
    let name = super::siege::castle_name(castle.castle_id);
    let mut html = format!("<html><body><center>{name} Seeds</center><br>");
    if !message.is_empty() {
        html.push_str(&format!("{}<br><br>", super::npc_dialog::html_esc(message)));
    }
    let rows = store
        .lock()
        .ok()
        .and_then(|st| match st.load_manor_production(i64::from(castle.castle_id), 0) {
            Ok(rows) => Some(rows),
            Err(err) => {
                eprintln!("l2-server: failed to load manor production: {err}");
                None
            }
        })
        .unwrap_or_default();
    if rows.is_empty() {
        html.push_str("No seeds are currently offered.<br>");
    } else {
        for row in rows {
            let (active, deleted, _) = evaluate_manor_tick(now_ms, now_ms, row.can_produce);
            if !active || deleted {
                continue;
            }
            let sname = item_name_for(world_data, row.seed_id);
            html.push_str(&format!(
                "{} - {} Adena (left {}/{}) <a action=\"bypass -h manor buy_seed {} 1\">Buy 1</a><br>",
                super::npc_dialog::html_esc(&sname),
                row.seed_price,
                row.can_produce,
                row.start_produce,
                row.seed_id
            ));
        }
    }
    html.push_str(r#"<br><a action="bypass -h manor menu">Back</a></body></html>"#);
    html
}

fn render_crop_info_html(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    castle: &ManorCastleDef,
    now_ms: i64,
    message: &str,
) -> String {
    let name = super::siege::castle_name(castle.castle_id);
    let mut html = format!("<html><body><center>{name} Crops</center><br>");
    if !message.is_empty() {
        html.push_str(&format!("{}<br><br>", super::npc_dialog::html_esc(message)));
    }
    let rows = store
        .lock()
        .ok()
        .and_then(|st| match st.load_manor_procure(i64::from(castle.castle_id), 0) {
            Ok(rows) => Some(rows),
            Err(err) => {
                eprintln!("l2-server: failed to load manor procure: {err}");
                None
            }
        })
        .unwrap_or_default();
    if rows.is_empty() {
        html.push_str("No crops are currently procured.<br>");
    } else {
        for row in rows {
            let (active, deleted, _) = evaluate_manor_tick(now_ms, now_ms, row.can_buy);
            if !active || deleted {
                continue;
            }
            let cname = item_name_for(world_data, row.crop_id);
            html.push_str(&format!(
                "{} - {} Adena, Reward {} (left {}/{}) <a action=\"bypass -h manor sell_crop {} 1\">Sell 1</a><br>",
                super::npc_dialog::html_esc(&cname),
                row.price,
                row.reward_type,
                row.can_buy,
                row.start_buy,
                row.crop_id
            ));
        }
    }
    html.push_str(r#"<br><a action="bypass -h manor menu">Back</a></body></html>"#);
    html
}

fn render_configure_html(
    castle: &ManorCastleDef,
    store: &Arc<Mutex<WorldStore>>,
    now_ms: i64,
    message: &str,
) -> String {
    let name = super::siege::castle_name(castle.castle_id);
    let open = is_manor_config_window_open(now_ms);
    let state_row = match store.lock() {
        Ok(st) => match st.load_manor_state(i64::from(castle.castle_id)) {
            Ok(row) => row,
            Err(err) => {
                eprintln!(
                    "l2-server: manor failed to load state for castle {}: {err}",
                    castle.castle_id
                );
                None
            }
        },
        Err(err) => {
            eprintln!("l2-server: manor store lock poisoned: {err}");
            None
        }
    };
    let approved = state_row.is_some_and(|r| r.approved);
    let mut html = format!("<html><body><center>{name} Manor Configuration</center><br>");
    if !message.is_empty() {
        html.push_str(&format!("{}<br><br>", super::npc_dialog::html_esc(message)));
    }
    let lockout = is_manor_lockout_window(now_ms);
    let status = if lockout {
        "LOCKOUT"
    } else if open {
        "OPEN"
    } else {
        "CLOSED"
    };
    html.push_str(&format!(
        "Window (20:00-06:00): {status}<br>Next period approved: {}<br><br>",
        if approved { "YES" } else { "NO" }
    ));
    html.push_str(r#"<a action="bypass -h manor seed_setting">View Seed Settings</a><br>"#);
    html.push_str(r#"<a action="bypass -h manor crop_setting">View Crop Settings</a><br>"#);
    if open {
        html.push_str(r#"<a action="bypass -h manor approve">Approve Next Period</a><br>"#);
    }
    html.push_str(r#"<br><a action="bypass -h manor menu">Back</a></body></html>"#);
    html
}

/// Greets a player talking to a Manor Manager NPC (`npc_dialog.rs::on_npc_talk`).
pub(super) fn on_npc_talk_manor(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    npc_object_id: u32,
    npc_self_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(castle) = world_data.manor_castle_by_npc(npc_self_id) else {
        return false;
    };
    let char_id = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
        .unwrap_or(0);
    let is_lord = is_castle_lord(store, state, char_id, castle.castle_id);
    let html = render_main_html(castle, npc_self_id, state, is_lord, "");
    send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
    true
}

/// Handles `bypass manor ...` commands from Manor Manager dialogs.
pub(super) fn handle_bypass_manor(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let world_data = &runtime.world_data;
    let store = &runtime.store;
    let Some((npc_obj, npc_self_id, char_id, expand_inv, max_load, alive, busy)) =
        state.sessions.get(&conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let talk = s.active_npc_talk.as_ref()?;
            let actor = s.actor.as_ref()?;
            let snap = state.hot_world.get_entity(actor.char_id as u32)?;
            Some((
                talk.object_id,
                talk.self_id,
                actor.char_id,
                actor.expand_inventory_level,
                actor.max_load,
                (snap.flags & FLAG_ALIVE) != 0,
                is_session_busy(s, actor),
            ))
        })
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let npc_alive = state
        .npc_world
        .npcs
        .get(&npc_obj)
        .is_some_and(|n| !n.dead && n.template.self_id == npc_self_id);
    if !alive
        || busy
        || !npc_alive
        || !in_talk_range_3d(state, char_id as u32, npc_obj, MANOR_TALK_RANGE)
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let Some(castle) = world_data.manor_castle_by_npc(npc_self_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let now_ms = state.epoch_now_ms();
    let is_lord = is_castle_lord(store, state, char_id, castle.castle_id);
    let action = parts.get(1).copied().unwrap_or("menu");

    // Live 10-minute maintenance lockout ([19:55, 20:05) / [05:55, 06:05) UTC);
    // manor_configure_allowed_at keeps 20:00 open to match manor.order_and_trade vectors.
    let in_lockout = is_manor_lockout_window(now_ms);
    let html = match action {
        "menu" => render_main_html(castle, npc_self_id, state, is_lord, ""),
        "manor_list" => {
            let pkt = build_manor_list_packet(world_data);
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            render_main_html(castle, npc_self_id, state, is_lord, "Manor list sent.")
        }
        "default_info" => {
            let pkt = build_manor_default_info_packet(world_data, castle, !is_lord);
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            render_main_html(castle, npc_self_id, state, is_lord, "Default manor info sent.")
        }
        "procure_list" => match build_procure_crop_list_packet(world_data, store, char_id, castle) {
            Ok(pkt) => {
                queue_send(&mut state.sessions, conn_id, &pkt, outbound);
                render_crop_info_html(world_data, store, castle, now_ms, "")
            }
            Err(err) => {
                eprintln!("l2-server: manor procure list packet failed: {err}");
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                render_main_html(castle, npc_self_id, state, is_lord, "Manor data unavailable.")
            }
        },
        "crop_detail" => match parts.get(2).and_then(|v| v.parse::<i32>().ok()).filter(|&id| id > 0) {
            Some(crop_id) => match build_procure_crop_detail_packet(world_data, store, crop_id) {
                Ok(pkt) => {
                    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
                    render_crop_info_html(world_data, store, castle, now_ms, "")
                }
                Err(err) => {
                    eprintln!("l2-server: manor crop detail packet failed: {err}");
                    queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                    render_crop_info_html(world_data, store, castle, now_ms, "Manor data unavailable.")
                }
            },
            None => {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                render_crop_info_html(world_data, store, castle, now_ms, "Invalid crop ID.")
            }
        },
        "buy_seed_list" => match build_sell_seed_list_packet(world_data, store, char_id, castle) {
            Ok(pkt) => {
                queue_send(&mut state.sessions, conn_id, &pkt, outbound);
                render_seed_info_html(world_data, store, castle, now_ms, "")
            }
            Err(err) => {
                eprintln!("l2-server: manor sell_seed_list packet failed: {err}");
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                render_seed_info_html(world_data, store, castle, now_ms, "Manor data unavailable.")
            }
        },
        "seed_info" => {
            match build_seed_info_packet(store, castle, !is_lord, 0) {
                Ok(pkt) => queue_send(&mut state.sessions, conn_id, &pkt, outbound),
                Err(err) => {
                    eprintln!("l2-server: manor seed_info packet failed: {err}");
                    queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                }
            }
            render_seed_info_html(world_data, store, castle, now_ms, "")
        }
        "crop_info" => {
            match build_crop_info_packet(store, castle, !is_lord, 0) {
                Ok(pkt) => queue_send(&mut state.sessions, conn_id, &pkt, outbound),
                Err(err) => {
                    eprintln!("l2-server: manor crop_info packet failed: {err}");
                    queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                }
            }
            render_crop_info_html(world_data, store, castle, now_ms, "")
        }
        "seed_setting" if !is_lord => {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            render_main_html(castle, npc_self_id, state, false, "Only the castle lord can view manor settings.")
        }
        "crop_setting" if !is_lord => {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            render_main_html(castle, npc_self_id, state, false, "Only the castle lord can view manor settings.")
        }
        "seed_setting" => match build_seed_setting_packet(world_data, store, castle) {
            Ok(pkt) => {
                queue_send(&mut state.sessions, conn_id, &pkt, outbound);
                render_configure_html(castle, store, now_ms, "")
            }
            Err(err) => {
                eprintln!("l2-server: manor seed setting packet failed: {err}");
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                render_configure_html(castle, store, now_ms, "Manor data unavailable.")
            }
        },
        "crop_setting" => match build_crop_setting_packet(world_data, store, castle) {
            Ok(pkt) => {
                queue_send(&mut state.sessions, conn_id, &pkt, outbound);
                render_configure_html(castle, store, now_ms, "")
            }
            Err(err) => {
                eprintln!("l2-server: manor crop setting packet failed: {err}");
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                render_configure_html(castle, store, now_ms, "Manor data unavailable.")
            }
        },
        "set_seed" | "set_crop" | "approve" if is_lord && in_lockout => render_configure_html(
            castle,
            store,
            now_ms,
            "Manor is in its 10-minute maintenance lockout window.",
        ),
        "buy_harvester" => {
            let res = store.lock().ok().map(|mut st| {
                st.manor_buy_harvester(
                    char_id,
                    i64::from(castle.castle_id),
                    HARVESTER_ITEM_ID,
                    HARVESTER_PRICE,
                    expand_inv,
                    max_load,
                )
            });
            match res {
                Some(Ok((_items, treasury_after))) => {
                    set_castle_treasury(state, castle.castle_id, treasury_after);
                    send_obtained_item_console(
                        &mut state.sessions,
                        conn_id,
                        HARVESTER_ITEM_ID,
                        1,
                        outbound,
                    );
                    super::items::refresh_actor_equipment_and_stats(
                        world_data,
                        store,
                        state,
                        conn_id,
                        true,
                        false,
                        true,
                        outbound,
                    );
                    render_main_html(
                        castle,
                        npc_self_id,
                        state,
                        is_lord,
                        "Purchased Harvester for 500 Adena.",
                    )
                }
                Some(Err(err)) => {
                    eprintln!("l2-server: manor buy_harvester rejected: {err}");
                    render_main_html(
                        castle,
                        npc_self_id,
                        state,
                        is_lord,
                        "Harvester purchase failed (check Adena or bag space).",
                    )
                }
                None => render_main_html(castle, npc_self_id, state, is_lord, "Server store unavailable."),
            }
        }
        "buy_seed" => {
            match (
                parts.get(2).and_then(|v| v.parse::<i32>().ok()),
                parts.get(3).and_then(|v| v.parse::<i64>().ok()),
            ) {
                (Some(seed_id), Some(amount)) => {
                    if castle.seed_by_id(seed_id).is_none() {
                        render_seed_info_html(
                            world_data,
                            store,
                            castle,
                            now_ms,
                            "This castle does not offer that seed.",
                        )
                    } else if in_lockout {
                        render_seed_info_html(
                            world_data,
                            store,
                            castle,
                            now_ms,
                            "Manor is in its 10-minute maintenance lockout window.",
                        )
                    } else {
                        let res = store.lock().ok().map(|mut st| {
                            st.manor_buy_seed(
                                char_id,
                                i64::from(castle.castle_id),
                                seed_id,
                                amount,
                                expand_inv,
                                max_load,
                            )
                        });
                        match res {
                            Some(Ok(outcome)) => {
                                set_castle_treasury(state, castle.castle_id, outcome.treasury_after);
                                send_obtained_item_console(
                                    &mut state.sessions,
                                    conn_id,
                                    seed_id as u32,
                                    amount,
                                    outbound,
                                );
                                super::items::refresh_actor_equipment_and_stats(
                                    world_data,
                                    store,
                                    state,
                                    conn_id,
                                    true,
                                    false,
                                    true,
                                    outbound,
                                );
                                render_seed_info_html(
                                    world_data,
                                    store,
                                    castle,
                                    now_ms,
                                    &format!("Purchased {amount} seed(s) for {} Adena.", outcome.cost),
                                )
                            }
                            Some(Err(err)) => {
                                eprintln!("l2-server: manor buy_seed rejected: {err}");
                                render_seed_info_html(
                                    world_data,
                                    store,
                                    castle,
                                    now_ms,
                                    "Seed purchase failed (check Adena, stock, or bag space).",
                                )
                            }
                            None => render_seed_info_html(
                                world_data,
                                store,
                                castle,
                                now_ms,
                                "Server store unavailable.",
                            ),
                        }
                    }
                }
                _ => render_seed_info_html(world_data, store, castle, now_ms, "Invalid seed purchase."),
            }
        }
        "sell_crop" => {
            match (
                parts.get(2).and_then(|v| v.parse::<i32>().ok()),
                parts.get(3).and_then(|v| v.parse::<i64>().ok()),
            ) {
                (Some(crop_id), Some(amount)) => {
                    // Derive the seller's source territory strictly server-side from the
                    // interacting Manor Manager NPC's castle; optional `parts.get(4)` selects
                    // the target procuring castle (defaulting to the NPC's own castle).
                    let source_castle_id = castle.castle_id;
                    let target_castle = match parts.get(4) {
                        Some(raw) => match raw.parse::<u32>() {
                            Ok(id) => match world_data.manor_castle_by_id(id) {
                                Some(target) => target,
                                None => {
                                    let html = render_crop_info_html(
                                        world_data,
                                        store,
                                        castle,
                                        now_ms,
                                        "Unknown source castle territory.",
                                    );
                                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                                    return;
                                }
                            },
                            Err(_) => {
                                let html = render_crop_info_html(
                                    world_data,
                                    store,
                                    castle,
                                    now_ms,
                                    "Unknown source castle territory.",
                                );
                                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                                return;
                            }
                        },
                        None => castle,
                    };
                    let cross_territory = target_castle.castle_id != source_castle_id;
                    let Some(seed_def) = target_castle.crop_by_id(crop_id) else {
                        let html = render_crop_info_html(
                            world_data,
                            store,
                            castle,
                            now_ms,
                            "This castle does not procure that crop.",
                        );
                        send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                        return;
                    };
                    if in_lockout {
                        let html = render_crop_info_html(
                            world_data,
                            store,
                            castle,
                            now_ms,
                            "Manor is in its 10-minute maintenance lockout window.",
                        );
                        send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                        return;
                    }
                    let reward1_price = item_price_for(world_data, seed_def.reward1_id);
                    let reward2_price = item_price_for(world_data, seed_def.reward2_id);
                    let res = match store.lock() {
                        Ok(mut st) => Some(st.manor_sell_crop(
                            char_id,
                            i64::from(target_castle.castle_id),
                            crop_id,
                            amount,
                            seed_def.reward1_id as u32,
                            reward1_price,
                            seed_def.reward2_id as u32,
                            reward2_price,
                            cross_territory,
                            expand_inv,
                            max_load,
                            now_ms,
                        )),
                        Err(err) => {
                            eprintln!("l2-server: manor store lock poisoned during sell_crop: {err}");
                            None
                        }
                    };
                    match res {
                        Some(Ok(outcome)) => {
                            set_castle_treasury(state, target_castle.castle_id, outcome.treasury_after);
                            send_obtained_item_console(
                                &mut state.sessions,
                                conn_id,
                                outcome.reward_item_id,
                                outcome.reward_amount,
                                outbound,
                            );
                            super::items::refresh_actor_equipment_and_stats(
                                world_data,
                                store,
                                state,
                                conn_id,
                                true,
                                false,
                                true,
                                outbound,
                            );
                            render_crop_info_html(
                                world_data,
                                store,
                                castle,
                                now_ms,
                                &format!(
                                    "Sold {amount} crop(s) for {}x {} (commission {}).",
                                    outcome.reward_amount,
                                    item_name_for(world_data, outcome.reward_item_id as i32),
                                    outcome.commission
                                ),
                            )
                        }
                        Some(Err(err)) => {
                            eprintln!("l2-server: manor sell_crop rejected: {err}");
                            render_crop_info_html(
                                world_data,
                                store,
                                castle,
                                now_ms,
                                "Crop sale failed (check crops, Adena for cross-territory fee, quota, treasury, or bag space).",
                            )
                        }
                        None => render_crop_info_html(
                            world_data,
                            store,
                            castle,
                            now_ms,
                            "Server store unavailable.",
                        ),
                    }
                }
                _ => render_crop_info_html(world_data, store, castle, now_ms, "Invalid crop sale."),
            }
        }
        "configure" => {
            if !is_lord {
                render_main_html(castle, npc_self_id, state, false, "Only the castle lord can configure the manor.")
            } else {
                render_configure_html(castle, store, now_ms, "")
            }
        }
        "set_seed" => {
            if !is_lord {
                render_main_html(castle, npc_self_id, state, false, "Only the castle lord can configure the manor.")
            } else if let (Some(seed_id), Some(qty), Some(price)) = (
                parts.get(2).and_then(|v| v.parse::<i32>().ok()),
                parts.get(3).and_then(|v| v.parse::<i64>().ok()),
                parts.get(4).and_then(|v| v.parse::<i64>().ok()),
            ) {
                let Some(def) = castle.seed_by_id(seed_id) else {
                    let html = render_configure_html(castle, store, now_ms, "Seed not in castle catalog.");
                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                    return;
                };
                let base_price = item_price_for(world_data, seed_id);
                if !manor_price_within_bounds(price, base_price) {
                    let html = render_configure_html(
                        castle,
                        store,
                        now_ms,
                        "Seed price out of C4 bounds (0.6x..10x base price).",
                    );
                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                    return;
                }
                let res = store.lock().ok().map(|mut st| {
                    st.manor_configure_seed(
                        i64::from(castle.castle_id),
                        seed_id,
                        qty,
                        price,
                        def.seed_limit,
                        now_ms,
                    )
                });
                match res {
                    Some(Ok(())) => render_configure_html(castle, store, now_ms, "Seed order saved."),
                    Some(Err(err)) => {
                        eprintln!("l2-server: manor set_seed rejected: {err}");
                        render_configure_html(
                            castle,
                            store,
                            now_ms,
                            "Seed configuration rejected (check window, quota, price, treasury).",
                        )
                    }
                    None => render_configure_html(castle, store, now_ms, "Server store unavailable."),
                }
            } else {
                render_configure_html(castle, store, now_ms, "Invalid seed configuration arguments.")
            }
        }
        "set_crop" => {
            if !is_lord {
                render_main_html(castle, npc_self_id, state, false, "Only the castle lord can configure the manor.")
            } else if let (Some(crop_id), Some(qty), Some(price), Some(reward_type)) = (
                parts.get(2).and_then(|v| v.parse::<i32>().ok()),
                parts.get(3).and_then(|v| v.parse::<i64>().ok()),
                parts.get(4).and_then(|v| v.parse::<i64>().ok()),
                parts.get(5).and_then(|v| v.parse::<i64>().ok()),
            ) {
                let Some(def) = castle.crop_by_id(crop_id) else {
                    let html = render_configure_html(castle, store, now_ms, "Crop not in castle catalog.");
                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                    return;
                };
                let base_price = item_price_for(world_data, crop_id);
                if !manor_price_within_bounds(price, base_price) {
                    let html = render_configure_html(
                        castle,
                        store,
                        now_ms,
                        "Crop price out of C4 bounds (0.6x..10x base price).",
                    );
                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                    return;
                }
                let res = store.lock().ok().map(|mut st| {
                    st.manor_configure_crop(
                        i64::from(castle.castle_id),
                        crop_id,
                        qty,
                        price,
                        reward_type,
                        def.crop_limit,
                        now_ms,
                    )
                });
                match res {
                    Some(Ok(())) => render_configure_html(castle, store, now_ms, "Crop order saved."),
                    Some(Err(err)) => {
                        eprintln!("l2-server: manor set_crop rejected: {err}");
                        render_configure_html(
                            castle,
                            store,
                            now_ms,
                            "Crop configuration rejected (check window, quota, reward type, treasury).",
                        )
                    }
                    None => render_configure_html(castle, store, now_ms, "Server store unavailable."),
                }
            } else {
                render_configure_html(castle, store, now_ms, "Invalid crop configuration arguments.")
            }
        }
        "approve" => {
            if !is_lord {
                render_main_html(castle, npc_self_id, state, false, "Only the castle lord can approve the manor.")
            } else {
                let res = store
                    .lock()
                    .ok()
                    .map(|mut st| st.manor_approve_next_period(i64::from(castle.castle_id), now_ms));
                match res {
                    Some(Ok(())) => {
                        render_configure_html(castle, store, now_ms, "Next period approved.")
                    }
                    Some(Err(err)) => {
                        eprintln!("l2-server: manor approve rejected: {err}");
                        render_configure_html(
                            castle,
                            store,
                            now_ms,
                            "Approval rejected (check window and treasury).",
                        )
                    }
                    None => render_configure_html(castle, store, now_ms, "Server store unavailable."),
                }
            }
        }
        _ => render_main_html(castle, npc_self_id, state, is_lord, ""),
    };

    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
}

/// Throttled daily manor tick (called from the game loop in `mod.rs`).
pub(super) fn tick_manor(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: i64,
) {
    if state.sim.last_manor_tick_ms != 0
        && now_ms.saturating_sub(state.sim.last_manor_tick_ms) < MANOR_TICK_INTERVAL_MS
    {
        return;
    }
    // A rolling population checkpoint can hold the store for several frames.
    // Leave this pass due until we can run it. The persisted turnover boundary
    // and the reserve transaction still decide whether money must move.
    let mut st = match store.try_lock() {
        Ok(st) => st,
        Err(std::sync::TryLockError::WouldBlock) => return,
        Err(err) => {
            eprintln!("l2-server: manor store lock poisoned in tick: {err}");
            return;
        }
    };
    state.sim.last_manor_tick_ms = now_ms;
    run_manor_tick_now(world_data, &mut st, state, now_ms);
}

/// Unthrottled manor reserve + turnover evaluation pass across all castles.
fn run_manor_tick_now(
    world_data: &LoadedWorldData,
    st: &mut WorldStore,
    state: &mut WorldState,
    now_ms: i64,
) {
    let next_boundary = next_manor_turnover_ms(now_ms);
    for castle in &world_data.manor_castles {
        let castle_id = i64::from(castle.castle_id);
        let owner_clan_id = castle_owner_clan_id(state, castle.castle_id);
        let current_state = match st.load_manor_state(castle_id) {
            Ok(Some(row)) => row,
            Ok(None) => {
                let row = ManorStateRow {
                    castle_id,
                    next_turnover_ms: next_boundary,
                    last_turnover_ms: 0,
                    approved: false,
                    reserved_budget: 0,
                    spent_budget: 0,
                };
                if let Err(err) = st.save_manor_state(&row) {
                    eprintln!("l2-server: manor failed to init state for castle {castle_id}: {err}");
                    continue;
                }
                row
            }
            Err(err) => {
                eprintln!("l2-server: manor failed to load state for castle {castle_id}: {err}");
                continue;
            }
        };

        // At 06:00+ (config window closed), reserve projected crop budget from treasury once.
        if !is_manor_config_window_open(now_ms) && current_state.reserved_budget == 0 {
            match st.manor_reserve_budget(castle_id, now_ms) {
                Ok(Some(after)) => set_castle_treasury(state, castle.castle_id, after),
                Ok(None) => {}
                Err(err) => eprintln!("l2-server: manor reserve failed for castle {castle_id}: {err}"),
            }
        }

        // Check active order tick state and daily turnover boundary.
        let (turnover_due, _, _) = evaluate_manor_tick(now_ms, current_state.next_turnover_ms, 1);
        if turnover_due {
            let mature_map: HashMap<i32, i32> = castle
                .seeds
                .iter()
                .map(|s| (s.crop_id, s.mature_id))
                .collect();
            let outcome = st.manor_run_turnover(
                castle_id,
                owner_clan_id,
                now_ms,
                next_boundary.max(now_ms.saturating_add(MANOR_TICK_INTERVAL_MS)),
                &mature_map,
            );
            match outcome {
                Ok(done) if done.ran => set_castle_treasury(state, castle.castle_id, done.treasury_after),
                Ok(_) => {}
                Err(err) => eprintln!("l2-server: manor turnover failed for castle {castle_id}: {err}"),
            }
        }
    }
}

#[cfg(test)]
pub(in crate::game_server) mod tests {
    use super::*;
    use crate::persistence::{AddItemSpec, CastleFinanceUpdate, ManorProcureRow, ManorProductionRow, NewCharacterSpec};
    use l2_hot_world_core::{FLAG_HOSTILE, FLAG_NPC};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    fn load_real_world() -> Arc<LoadedWorldData> {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        Arc::new(LoadedWorldData::load_from_dir(&dir).expect("load real C4 world data"))
    }

    pub(in crate::game_server) fn setup_fixture() -> (Arc<LoadedWorldData>, Arc<Mutex<WorldStore>>, WorldState, u64, u32) {
        let world = load_real_world();
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let db_dir = std::env::temp_dir().join(format!("l2_manor_test_{}_{}", std::process::id(), seq));
        let _ = std::fs::remove_dir_all(&db_dir);
        std::fs::create_dir_all(&db_dir).unwrap();
        let (mut raw_store, _) = WorldStore::open(&db_dir.join("world.sqlite")).expect("open store");
        raw_store.set_world_data(world.clone());
        raw_store.ensure_account("headless_manor", "pw").unwrap();
        let ch = raw_store
            .create_character(NewCharacterSpec {
                username: "headless_manor".into(),
                name: "ManorTester".into(),
                race: 0,
                class_id: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 10,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 100.0,
                max_cp: 100.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: Vec::new(),
                starter_shortcuts: Vec::new(),
                starter_skills: Vec::new(),
            })
            .unwrap();
        let ch_rec = raw_store.character_by_id(ch.id).unwrap();
        let (_, mut view) = build_user_info_and_view(&ch_rec, &world, 0);
        view.level = 10;
        view.max_load = 100_000.0;
        let char_id = ch.id;
        let store = Arc::new(Mutex::new(raw_store));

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
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: 0.0,
                y: 0.0,
                z: 0.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        let conn_id = 1u64;
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.actor = Some(view);
        let mut sessions = HashMap::new();
        sessions.insert(conn_id, session);
        let mut char_to_conn = HashMap::new();
        char_to_conn.insert(char_id, conn_id);
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let state = WorldState {
            sim: WorldSim::default(),
            sessions,
            char_to_conn,
            hot_world,
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(start_ms),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(PathBuf::new()),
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
        (world, store, state, conn_id, char_id as u32)
    }

    fn spawn_mob(
        world: &LoadedWorldData,
        state: &mut WorldState,
        npc_id: u32,
        level: i32,
        raid_boss: bool,
        kind: &str,
        strong_skills: Vec<i32>,
    ) {
        let mut tmpl = (**world.npc_templates.get(&1).expect("gremlin template 1")).clone();
        tmpl.self_id = 1;
        tmpl.level = level;
        tmpl.raid_boss = raid_boss;
        tmpl.kind = kind.into();
        tmpl.strong_type_skill_ids = strong_skills;
        state.npc_world.npcs.insert(
            npc_id,
            NpcInstance {
                id: npc_id,
                template: Arc::new(tmpl),
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 10,
                home_y: 0,
                home_z: 0,
            },
        );
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: npc_id,
                flags: FLAG_ALIVE | FLAG_NPC | FLAG_HOSTILE,
                hp: 100.0,
                max_hp: 100.0,
                mp: 0.0,
                max_mp: 0.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: 10.0,
                y: 0.0,
                z: 0.0,
                move_speed: 80.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
    }

    fn give_item(store: &Arc<Mutex<WorldStore>>, char_id: u32, self_id: u32, amount: i64) {
        let mut st = store.lock().unwrap();
        st.add_item(
            i64::from(char_id),
            AddItemSpec {
                self_id,
                name: String::new(),
                amount,
                enchant: 0,
                slot: 0,
                stackable: true,
            },
        )
        .unwrap();
    }

    fn item_count(store: &Arc<Mutex<WorldStore>>, char_id: u32, self_id: u32) -> i64 {
        let st = store.lock().unwrap();
        st.character_by_id(i64::from(char_id))
            .unwrap()
            .items
            .iter()
            .filter(|i| i.self_id == self_id)
            .map(|i| i.amount)
            .sum()
    }

    #[test]
    fn sow_consumes_seed_and_rejects_invalid_targets_and_low_rolls() {
        let (world, store, mut state, conn_id, player_id) = setup_fixture();
        give_item(&store, player_id, 5016, 5); // Lv10 Dark Coda seed (90% chance at lv10 vs lv10)

        let mut out = Vec::new();
        spawn_mob(&world, &mut state, 1_000_001, 10, false, "Monster", Vec::new());
        spawn_mob(&world, &mut state, 1_000_002, 10, true, "RaidBoss", Vec::new());
        spawn_mob(&world, &mut state, 1_000_003, 10, false, "Npc", Vec::new());
        spawn_mob(&world, &mut state, 1_000_004, 10, false, "Monster", Vec::new());
        state.npc_world.npcs.get_mut(&1_000_004).unwrap().dead = true;

        // Negative controls: unknown seed, raid boss, non-attackable NPC, dead mob
        assert!(!execute_sow_with_roll(&world, &store, &mut state, conn_id, player_id, 1_000_001, 999_999, 1, &mut out));
        assert!(!execute_sow_with_roll(&world, &store, &mut state, conn_id, player_id, 1_000_002, 5016, 1, &mut out));
        assert!(!execute_sow_with_roll(&world, &store, &mut state, conn_id, player_id, 1_000_003, 5016, 1, &mut out));
        assert!(!execute_sow_with_roll(&world, &store, &mut state, conn_id, player_id, 1_000_004, 5016, 1, &mut out));
        assert_eq!(item_count(&store, player_id, 5016), 5, "rejected targets must not consume seeds");

        // Failure roll (91 > 90% chance) consumes 1 seed and leaves mob un-sown
        assert!(!execute_sow_with_roll(&world, &store, &mut state, conn_id, player_id, 1_000_001, 5016, 91, &mut out));
        assert_eq!(item_count(&store, player_id, 5016), 4);
        assert!(state.npc_world.npcs.get(&1_000_001).unwrap().sown.is_none());

        // Positive control: roll 90 succeeds, consumes 1 seed, attaches SownMobState
        assert!(execute_sow_with_roll(&world, &store, &mut state, conn_id, player_id, 1_000_001, 5016, 90, &mut out));
        assert_eq!(item_count(&store, player_id, 5016), 3);
        let sown = state.npc_world.npcs.get(&1_000_001).unwrap().sown.unwrap();
        assert_eq!((sown.seed_id, sown.sower_char_id, sown.harvested), (5016, i64::from(player_id), false));

        // Double sow rejected without consuming another seed
        assert!(!execute_sow_with_roll(&world, &store, &mut state, conn_id, player_id, 1_000_001, 5016, 1, &mut out));
        assert_eq!(item_count(&store, player_id, 5016), 3);
    }

    #[test]
    fn harvest_yields_exact_crops_with_strong_multiplier_and_enforces_guards() {
        let (world, store, mut state, conn_id, player_id) = setup_fixture();
        let mut out = Vec::new();

        // Normal mob lv10 sown with 5016 (seed lv10 -> crop 5073, diff = 10-5 = 5, mult = 1 -> 6 crops)
        spawn_mob(&world, &mut state, 1_000_010, 10, false, "Monster", Vec::new());
        // Strong mob lv10 with skill 4305 (mult=4) sown with 5650 (crop 5818, diff=5 -> 9 crops)
        spawn_mob(&world, &mut state, 1_000_011, 10, false, "Monster", vec![4305]);
        // Un-sown dead mob
        spawn_mob(&world, &mut state, 1_000_012, 10, false, "Monster", Vec::new());
        state.npc_world.npcs.get_mut(&1_000_012).unwrap().dead = true;

        // Negative: un-sown dead mob
        assert_eq!(execute_harvest_with_roll(&world, &store, &mut state, conn_id, player_id, 1_000_012, 1, &mut out), None);

        // Sow both living mobs
        state.npc_world.npcs.get_mut(&1_000_010).unwrap().sown = Some(SownMobState {
            seed_id: 5016,
            sower_char_id: i64::from(player_id),
            harvested: false,
        });
        state.npc_world.npcs.get_mut(&1_000_011).unwrap().sown = Some(SownMobState {
            seed_id: 5650,
            sower_char_id: i64::from(player_id),
            harvested: false,
        });

        // Negative: alive sown mob cannot be harvested
        assert_eq!(execute_harvest_with_roll(&world, &store, &mut state, conn_id, player_id, 1_000_010, 1, &mut out), None);

        // Mark dead
        state.npc_world.npcs.get_mut(&1_000_010).unwrap().dead = true;
        state.npc_world.npcs.get_mut(&1_000_011).unwrap().dead = true;

        // Negative: wrong player cannot harvest
        assert_eq!(execute_harvest_with_roll(&world, &store, &mut state, conn_id, player_id + 99, 1_000_010, 1, &mut out), None);

        // Positive: normal mob harvest
        assert_eq!(
            execute_harvest_with_roll(&world, &store, &mut state, conn_id, player_id, 1_000_010, 100, &mut out),
            Some((5073, 6))
        );
        assert_eq!(item_count(&store, player_id, 5073), 6);

        // Negative: double harvest rejected
        assert_eq!(execute_harvest_with_roll(&world, &store, &mut state, conn_id, player_id, 1_000_010, 1, &mut out), None);

        // Positive: strong mob harvest (4305 => 4 + 5 = 9)
        assert_eq!(
            execute_harvest_with_roll(&world, &store, &mut state, conn_id, player_id, 1_000_011, 100, &mut out),
            Some((5818, 9))
        );
        assert_eq!(item_count(&store, player_id, 5818), 9);
    }

    #[test]
    fn manor_trade_config_window_and_turnover_run_atomically() {
        let (world, store, mut state, _conn_id, player_id) = setup_fixture();
        give_item(&store, player_id, 57, 10_000);
        give_item(&store, player_id, 5073, 20);

        {
            let mut st = store.lock().unwrap();
            st.save_castle_finance(&[CastleFinanceUpdate {
                castle_id: 1,
                tax_percent: 5,
                treasury: 100_000,
            }])
            .unwrap();
            st.upsert_manor_production(&ManorProductionRow {
                castle_id: 1,
                seed_id: 5016,
                can_produce: 10,
                start_produce: 10,
                seed_price: 100,
                period: 0,
            })
            .unwrap();
            st.upsert_manor_procure(&ManorProcureRow {
                castle_id: 1,
                crop_id: 5073,
                can_buy: 20,
                start_buy: 20,
                price: 50,
                reward_type: 1,
                period: 0,
            })
            .unwrap();

            // Buy 5 seeds: costs 500 Adena, credits treasury to 100_500
            let buy = st.manor_buy_seed(i64::from(player_id), 1, 5016, 5, 0, 100_000.0).unwrap();
            assert_eq!((buy.cost, buy.treasury_after, buy.remaining_qty), (500, 100_500, 5));

            // Sell 10 crops cross-territory: cost 500 charged to castle treasury (100_500 -> 100_000),
            // 5% commission (25) debited from seller Adena (9_500 -> 9_475).
            let sell = st
                .manor_sell_crop(
                    i64::from(player_id),
                    1,
                    5073,
                    10,
                    1864,
                    10,
                    1878,
                    25,
                    true,
                    0,
                    100_000.0,
                    72_000_000,
                )
                .unwrap();
            assert_eq!(
                (sell.cost, sell.commission, sell.treasury_after, sell.reward_amount, sell.remaining_qty),
                (500, 25, 100_000, 50, 10)
            );
            assert_eq!(
                st.character_by_id(i64::from(player_id))
                    .unwrap()
                    .items
                    .iter()
                    .filter(|i| i.self_id == 57)
                    .map(|i| i.amount)
                    .sum::<i64>(),
                9_475
            );

            // Config window gating: 19:59 (71_940_000) rejected, 20:00 (72_000_000) accepted
            assert!(st.manor_configure_seed(1, 5016, 10, 100, 8100, 71_940_000).is_err());
            assert!(st.manor_configure_seed(1, 5016, 10, 100, 8100, 72_000_000).is_ok());
            assert!(st.manor_approve_next_period(1, 72_000_000).is_ok());
            // Bad reward_type rejected
            assert!(st.manor_configure_crop(1, 5073, 10, 50, 3, 9000, 72_000_000).is_err());

            // Seed reservedBudget = 1000 so turnover refunds max(0, 1000 - 500) = 500
            st.save_manor_state(&ManorStateRow {
                castle_id: 1,
                next_turnover_ms: 72_300_000,
                last_turnover_ms: 0,
                approved: true,
                reserved_budget: 1_000,
                spent_budget: 500,
            })
            .unwrap();
        }

        // Run manor tick at 20:06 boundary
        // A pending population write must not consume the scheduled pass.
        let writer = store.lock().unwrap();
        state.sim.last_manor_tick_ms = 0;
        tick_manor(&world, &store, &mut state, 72_359_999);
        assert_eq!(state.sim.last_manor_tick_ms, 0);
        drop(writer);
        tick_manor(&world, &store, &mut state, 72_360_000);
        assert_eq!(state.sim.last_manor_tick_ms, 72_360_000);

        let st = store.lock().unwrap();
        let fin = st.load_castle_finance().unwrap();
        let gludio = fin.iter().find(|f| f.castle_id == 1).unwrap();
        assert_eq!(gludio.treasury, 100_000 + 500, "turnover must refund unspent reserve");
        let prod_after = st.load_manor_production(1, 0).unwrap();
        assert_eq!(prod_after.len(), 1);
        assert_eq!((prod_after[0].seed_id, prod_after[0].start_produce), (5016, 10));
        let state_after = st.load_manor_state(1).unwrap().unwrap();
        assert!(!state_after.approved);
        assert_eq!(state_after.reserved_budget, 0);
        assert_eq!(state_after.spent_budget, 0);
    }

    #[test]
    fn manor_reserve_sell_turnover_conserves_treasury_without_double_debit() {
        let (_world, store, _state, _conn_id, player_id) = setup_fixture();
        give_item(&store, player_id, 5073, 10);
        give_item(&store, player_id, 57, 1_000);
        let mut st = store.lock().unwrap();
        let initial_treasury = 100_000i64;
        st.save_castle_finance(&[CastleFinanceUpdate {
            castle_id: 1,
            tax_percent: 5,
            treasury: initial_treasury,
        }])
        .unwrap();
        // Seeds must NOT be reserved against treasury because players pay Adena.
        st.upsert_manor_production(&ManorProductionRow {
            castle_id: 1,
            seed_id: 5016,
            can_produce: 50,
            start_produce: 50,
            seed_price: 200,
            period: 0,
        })
        .unwrap();
        // Crops cost 20 * 50 = 1_000 projected.
        st.upsert_manor_procure(&ManorProcureRow {
            castle_id: 1,
            crop_id: 5073,
            can_buy: 20,
            start_buy: 20,
            price: 50,
            reward_type: 1,
            period: 0,
        })
        .unwrap();

        // 06:00 (21_600_000): reserve crop budget only (1_000, NOT 11_000).
        let after_reserve = st.manor_reserve_budget(1, 21_600_000).unwrap().unwrap();
        assert_eq!(after_reserve, initial_treasury - 1_000);
        let st_row = st.load_manor_state(1).unwrap().unwrap();
        assert_eq!(st_row.reserved_budget, 1_000);
        assert_eq!(st_row.next_turnover_ms, next_manor_turnover_ms(21_600_000));

        // Player buys 2 seeds (+400 Adena to treasury -> 99_400).
        let buy = st.manor_buy_seed(i64::from(player_id), 1, 5016, 2, 0, 100_000.0).unwrap();
        assert_eq!(buy.treasury_after, 99_400);

        // Player sells 10 crops @ 50 = 500 (same territory): drawn from reservedBudget, NOT treasury!
        let sell = st
            .manor_sell_crop(
                i64::from(player_id),
                1,
                5073,
                10,
                1864,
                10,
                1878,
                25,
                false,
                0,
                100_000.0,
                25_000_000,
            )
            .unwrap();
        assert_eq!(sell.treasury_after, 99_400, "reserved sale must not double-debit treasury");

        // 20:05 turnover refunds unspent 500 (1_000 - 500) -> 99_900 == 100_000 + 400 - 500.
        let done = st
            .manor_run_turnover(1, None, 72_300_000, 158_700_000, &HashMap::new())
            .unwrap();
        assert!(done.ran);
        assert_eq!(done.refund, 500);
        assert_eq!(done.treasury_after, initial_treasury + 400 - 500);
        assert!(done.transferred_crops.is_empty(), "must not claim deposit without clan warehouse");
    }

    #[test]
    fn real_world_loads_manor_catalog_npcs_and_strong_type_skills() {
        let world = load_real_world();
        assert_eq!(world.manor_castles.len(), 7);
        let total_seeds: usize = world.manor_castles.iter().map(|c| c.seeds.len()).sum();
        assert_eq!(total_seeds, 190);
        assert!(world.manor_castle_by_npc(7996).is_some_and(|c| c.castle_id == 1));
        assert!(world.manor_castle_by_npc(8402).is_some_and(|c| c.castle_id == 7));
        assert!(!world.manor_npcs.is_empty());
        // Blade Stakato (794) carries Strong Type skill 4303.
        let stakato = world.npc_templates.get(&794).expect("Blade Stakato 794");
        assert!(stakato.strong_type_skill_ids.contains(&4303));
        // Negative control: normal Gremlin (1) has no Strong Type skills.
        let gremlin = world.npc_templates.get(&1).expect("Gremlin 1");
        assert!(gremlin.strong_type_skill_ids.is_empty());
    }

    #[test]
    fn use_seed_item_enforces_range_and_sows_targeted_mob() {
        let (world, store, mut state, conn_id, player_id) = setup_fixture();
        give_item(&store, player_id, 5016, 2);
        spawn_mob(&world, &mut state, 1_000_020, 10, false, "Monster", Vec::new());

        let mut out = Vec::new();
        // Out of range (> 150) must fail without consuming seed
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: 1_000_020,
                flags: FLAG_ALIVE | FLAG_NPC | FLAG_HOSTILE,
                hp: 100.0,
                max_hp: 100.0,
                mp: 0.0,
                max_mp: 0.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: 500.0,
                y: 0.0,
                z: 0.0,
                move_speed: 80.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.sessions.get_mut(&conn_id).unwrap().target_id = Some(1_000_020);
        on_use_seed_item(&world, &store, &mut state, conn_id, 5016, &mut out);
        assert_eq!(item_count(&store, player_id, 5016), 2);
        assert!(state.npc_world.npcs.get(&1_000_020).unwrap().sown.is_none());

        // Move within range (<= 150): seed consumed (either sown or failed roll)
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: 1_000_020,
                flags: FLAG_ALIVE | FLAG_NPC | FLAG_HOSTILE,
                hp: 100.0,
                max_hp: 100.0,
                mp: 0.0,
                max_mp: 0.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: 20.0,
                y: 0.0,
                z: 0.0,
                move_speed: 80.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        on_use_seed_item(&world, &store, &mut state, conn_id, 5016, &mut out);
        assert_eq!(item_count(&store, player_id, 5016), 1);
    }

    #[test]
    fn manor_turnover_deposits_ninety_percent_mature_crops_into_clan_warehouse() {
        let (world, store, mut state, _conn_id, _player_id) = setup_fixture();
        // Ensure clan_warehouse_items table exists in test SQLite DB.
        let clan_id = 42i64;
        {
            let mut st = store.lock().unwrap();
            let raw_dir = std::env::temp_dir().join(format!(
                "l2_manor_wh_test_{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&raw_dir);
            std::fs::create_dir_all(&raw_dir).unwrap();
            let db_path = raw_dir.join("wh.sqlite");
            let (mut wh_store, _) = WorldStore::open(&db_path).unwrap();
            wh_store.set_world_data(world.clone());
            // Insert a real clan row so foreign keys on clan_warehouse_items pass.
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "PRAGMA foreign_keys = ON;
                 INSERT OR IGNORE INTO clans (id, name, leaderId, level) VALUES (42, 'headless_clan_manor', 1, 5);
                 CREATE TABLE IF NOT EXISTS clan_warehouse_items (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    clanId INTEGER NOT NULL REFERENCES clans(id) ON DELETE CASCADE,
                    selfId INTEGER NOT NULL,
                    name TEXT NOT NULL DEFAULT '',
                    kind TEXT NOT NULL DEFAULT '',
                    amount INTEGER NOT NULL DEFAULT 1 CHECK(amount > 0),
                    enchant INTEGER NOT NULL DEFAULT 0 CHECK(enchant >= 0),
                    petData TEXT,
                    reservedAmount INTEGER NOT NULL DEFAULT 0 CHECK(reservedAmount >= 0),
                    createdAt INTEGER NOT NULL DEFAULT 0,
                    updatedAt INTEGER NOT NULL DEFAULT 0
                );",
            )
            .unwrap();
            wh_store
                .save_castle_finance(&[CastleFinanceUpdate {
                    castle_id: 1,
                    tax_percent: 5,
                    treasury: 50_000,
                }])
                .unwrap();
            wh_store
                .upsert_manor_procure(&ManorProcureRow {
                    castle_id: 1,
                    crop_id: 5073,
                    can_buy: 0,
                    start_buy: 100,
                    price: 50,
                    reward_type: 1,
                    period: 0,
                })
                .unwrap();
            wh_store
                .save_manor_state(&ManorStateRow {
                    castle_id: 1,
                    next_turnover_ms: 72_300_000,
                    last_turnover_ms: 0,
                    approved: false,
                    reserved_budget: 6_000,
                    spent_budget: 5_000,
                })
                .unwrap();
            let mut mature_map = HashMap::new();
            mature_map.insert(5073, 5103);
            let done = wh_store
                .manor_run_turnover(1, Some(clan_id), 72_300_000, 158_700_000, &mature_map)
                .unwrap();
            assert!(done.ran);
            assert_eq!(done.refund, 1_000);
            assert_eq!(done.treasury_after, 51_000);
            assert_eq!(done.transferred_crops, vec![(5103, 90)]);
            // Same-day turnover re-run must be a safe idempotent no-op.
            let done2 = wh_store
                .manor_run_turnover(1, Some(clan_id), 72_300_001, 158_700_000, &mature_map)
                .unwrap();
            assert!(!done2.ran);
            assert_eq!(done2.refund, 0);
            assert_eq!(done2.treasury_after, 51_000);
            let wh_amt: i64 = conn
                .query_row(
                    "SELECT amount FROM clan_warehouse_items WHERE clanId = ?1 AND selfId = 5103",
                    rusqlite::params![clan_id],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(wh_amt, 90);
            // Suppress unused warning on store/state in this sub-test.
            let _ = (&mut *st, &mut state);
            let _ = std::fs::remove_dir_all(&raw_dir);
        }
    }

    #[test]
    fn manor_manager_dialog_renders_and_blocks_non_lord_configure() {
        let (world, store, mut state, conn_id, _player_id) = setup_fixture();
        let mut out = Vec::new();
        assert!(on_npc_talk_manor(&world, &store, &mut state, conn_id, 555_001, 7996, &mut out));
        assert!(!out.is_empty());
        // Negative control: non-manor NPC returns false
        assert!(!on_npc_talk_manor(&world, &store, &mut state, conn_id, 555_002, 1, &mut out));
        // Non-lord trying to configure via manor_npc_talk HTML must not get Configure link
        let html = render_main_html(world.manor_castle_by_npc(7996).unwrap(), 7996, &state, false, "");
        assert!(html.contains("seed_info"));
        assert!(html.contains("crop_info"));
        assert!(!html.contains("bypass -h manor configure"));
        // Lord gets Configure link
        let lord_html = render_main_html(world.manor_castle_by_npc(7996).unwrap(), 7996, &state, true, "");
        assert!(lord_html.contains("bypass -h manor configure"));
    }

    #[test]
    fn manor_sell_crop_supports_secondary_reward_and_rejects_missing_crop() {
        let (world, store, _state, _conn_id, player_id) = setup_fixture();
        give_item(&store, player_id, 5073, 5);
        let mut st = store.lock().unwrap();
        st.save_castle_finance(&[CastleFinanceUpdate {
            castle_id: 1,
            tax_percent: 5,
            treasury: 50_000,
        }])
        .unwrap();
        st.upsert_manor_procure(&ManorProcureRow {
            castle_id: 1,
            crop_id: 5073,
            can_buy: 10,
            start_buy: 10,
            price: 100,
            reward_type: 2,
            period: 0,
        })
        .unwrap();
        // Selling more crops than player owns fails atomically without touching treasury
        assert!(st
            .manor_sell_crop(i64::from(player_id), 1, 5073, 6, 1864, 10, 1878, 25, false, 0, 100_000.0, 72_000_000)
            .is_err());
        let treas_before = st.load_castle_finance().unwrap()[0].treasury;
        assert_eq!(treas_before, 50_000);
        // Valid sale of 5 crops @ 100 = 500 cost; reward_type=2 resolved inside tx -> item 1878 @ 25 -> 20 units
        let out = st
            .manor_sell_crop(i64::from(player_id), 1, 5073, 5, 1864, 10, 1878, 25, false, 0, 100_000.0, 72_000_000)
            .unwrap();
        assert_eq!((out.reward_item_id, out.reward_amount, out.commission, out.treasury_after), (1878, 20, 0, 49_500));
        // Actual overweight rejection on manor_sell_crop leaves player crops and treasury intact
        st.add_item(
            i64::from(player_id),
            AddItemSpec {
                self_id: 5073,
                name: String::new(),
                amount: 1,
                enchant: 0,
                slot: 0,
                stackable: true,
            },
        )
        .unwrap();
        let err_ow = st.manor_sell_crop(
            i64::from(player_id),
            1,
            5073,
            1,
            1864,
            10,
            1878,
            25,
            false,
            0,
            1.0,
            72_000_000,
        );
        assert!(err_ow.is_err(), "overweight manor_sell_crop must reject");
        assert_eq!(st.load_castle_finance().unwrap()[0].treasury, 49_500);
        // Awarding a stack exceeding i32::MAX splits cleanly across multiple stacks
        let split = st
            .manor_award_crop(i64::from(player_id), 5818, i64::from(i32::MAX) + 5, 0, 0.0)
            .unwrap();
        assert_eq!(split.len(), 2);
        assert_eq!(split[0].amount, i64::from(i32::MAX));
        assert_eq!(split[1].amount, 5);
        let _ = world;
    }

    #[test]
    fn manor_cross_territory_commission_debits_seller_adena_atomically() {
        let (_world, store, _state, _conn_id, player_id) = setup_fixture();
        give_item(&store, player_id, 5073, 10);
        give_item(&store, player_id, 57, 24);
        let mut st = store.lock().unwrap();
        // Treasury equals exact crop cost (500), less than cost + commission (525).
        st.save_castle_finance(&[CastleFinanceUpdate {
            castle_id: 1,
            tax_percent: 5,
            treasury: 500,
        }])
        .unwrap();
        st.upsert_manor_procure(&ManorProcureRow {
            castle_id: 1,
            crop_id: 5073,
            can_buy: 10,
            start_buy: 10,
            price: 50,
            reward_type: 1,
            period: 0,
        })
        .unwrap();
        // Negative control: seller has 24 Adena < 25 commission -> atomic rollback.
        assert!(st
            .manor_sell_crop(i64::from(player_id), 1, 5073, 10, 1864, 10, 1878, 25, true, 0, 100_000.0, 72_000_000)
            .is_err());
        let ch_after_fail = st.character_by_id(i64::from(player_id)).unwrap();
        assert_eq!(ch_after_fail.items.iter().filter(|i| i.self_id == 57).map(|i| i.amount).sum::<i64>(), 24);
        assert_eq!(ch_after_fail.items.iter().filter(|i| i.self_id == 5073).map(|i| i.amount).sum::<i64>(), 10);
        assert_eq!(st.load_castle_finance().unwrap()[0].treasury, 500);
        assert_eq!(st.load_manor_procure(1, 0).unwrap()[0].can_buy, 10);

        // Positive control: +1 Adena (25 total) succeeds; seller Adena -> 0, treasury -> 0 (cost 500 only).
        st.add_item(
            i64::from(player_id),
            AddItemSpec { self_id: 57, name: "Adena".into(), amount: 1, enchant: 0, slot: 0, stackable: true },
        )
        .unwrap();
        let out = st
            .manor_sell_crop(i64::from(player_id), 1, 5073, 10, 1864, 10, 1878, 25, true, 0, 100_000.0, 72_000_000)
            .unwrap();
        assert_eq!((out.cost, out.commission, out.treasury_after, out.reward_amount, out.remaining_qty), (500, 25, 0, 50, 0));
        let ch_after_ok = st.character_by_id(i64::from(player_id)).unwrap();
        assert_eq!(ch_after_ok.items.iter().filter(|i| i.self_id == 57).map(|i| i.amount).sum::<i64>(), 0);
        assert_eq!(ch_after_ok.items.iter().filter(|i| i.self_id == 1864).map(|i| i.amount).sum::<i64>(), 50);

        // Same-territory sale with 0 seller Adena charges 0 commission.
        st.add_item(
            i64::from(player_id),
            AddItemSpec { self_id: 5073, name: "Crop".into(), amount: 1, enchant: 0, slot: 0, stackable: true },
        )
        .unwrap();
        st.save_castle_finance(&[CastleFinanceUpdate {
            castle_id: 1,
            tax_percent: 5,
            treasury: 50,
        }])
        .unwrap();
        st.upsert_manor_procure(&ManorProcureRow {
            castle_id: 1,
            crop_id: 5073,
            can_buy: 1,
            start_buy: 1,
            price: 50,
            reward_type: 1,
            period: 0,
        })
        .unwrap();
        // Same-territory sale with 0 seller Adena charges 0 commission.
        let same = st
            .manor_sell_crop(i64::from(player_id), 1, 5073, 1, 1864, 10, 1878, 25, false, 0, 100_000.0, 72_000_000)
            .unwrap();
        assert_eq!((same.cost, same.commission, same.treasury_after, same.reward_amount), (50, 0, 0, 5));
    }

    #[test]
    fn handle_bypass_manor_derives_source_castle_from_npc_and_charges_cross_territory_fee() {
        let (world, store, mut state, conn_id, player_id) = setup_fixture();
        // Stand at Dion (castle 2) Manor Manager NPC while selling crop 5073 to Gludio (castle 1).
        let dion_npc_id = world.manor_castle_by_id(2).unwrap().manor_npc_ids[0];
        spawn_mob(&world, &mut state, 2_000_010, 70, false, "Npc", Vec::new());
        Arc::make_mut(&mut state.npc_world.npcs.get_mut(&2_000_010).unwrap().template).self_id =
            dion_npc_id;
        state.sessions.get_mut(&conn_id).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: dion_npc_id,
            object_id: 2_000_010,
            name: "Manor Manager".into(),
            title: String::new(),
        });
        give_item(&store, player_id, 5073, 10);
        give_item(&store, player_id, 57, 100);
        {
            let mut st = store.lock().unwrap();
            st.save_castle_finance(&[
                CastleFinanceUpdate { castle_id: 1, tax_percent: 5, treasury: 500 },
                CastleFinanceUpdate { castle_id: 2, tax_percent: 5, treasury: 500 },
            ])
            .unwrap();
            st.upsert_manor_procure(&ManorProcureRow {
                castle_id: 1,
                crop_id: 5073,
                can_buy: 10,
                start_buy: 10,
                price: 50,
                reward_type: 1,
                period: 0,
            })
            .unwrap();
        }
        let dummy_clock = WallClock::new();
        let dummy_start = dummy_clock.now_ms();
        let dummy_state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(dummy_start),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(dummy_start),
            wall_clock: dummy_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: dummy_start,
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
            world_data: Arc::clone(&world),
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(dummy_state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        let mut out = Vec::new();
        // Forging `parts.get(4)` to Dion ("2") cannot sell against Gludio's order for 5073.
        handle_bypass_manor(
            &runtime,
            &mut state,
            conn_id,
            &["manor", "sell_crop", "5073", "10", "2"],
            &mut out,
        );
        assert_eq!(item_count(&store, player_id, 5073), 10);
        assert_eq!(item_count(&store, player_id, 57), 100);
        assert_eq!(
            store.lock().unwrap().load_castle_finance().unwrap().iter().find(|f| f.castle_id == 1).unwrap().treasury,
            500
        );
        out.clear();

        // Real cross-territory sale to Gludio (1) from Dion (2) NPC debits 5% (25 Adena) from seller
        // and debits crop cost (500) from Gludio's treasury while leaving Dion's treasury untouched.
        handle_bypass_manor(
            &runtime,
            &mut state,
            conn_id,
            &["manor", "sell_crop", "5073", "10", "1"],
            &mut out,
        );
        assert_eq!(item_count(&store, player_id, 5073), 0);
        assert_eq!(item_count(&store, player_id, 57), 75);
        let fin = store.lock().unwrap().load_castle_finance().unwrap();
        assert_eq!(fin.iter().find(|f| f.castle_id == 1).unwrap().treasury, 0);
        assert_eq!(fin.iter().find(|f| f.castle_id == 2).unwrap().treasury, 500);
    }

    #[test]
    fn land_sow_and_harvest_reject_out_of_range_and_busy_seed_use() {
        let (world, store, mut state, conn_id, player_id) = setup_fixture();
        give_item(&store, player_id, 5016, 2);
        spawn_mob(&world, &mut state, 1_000_030, 10, false, "Monster", Vec::new());
        // Move mob far away (> 150)
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: 1_000_030,
                flags: FLAG_ALIVE | FLAG_NPC | FLAG_HOSTILE,
                hp: 100.0,
                max_hp: 100.0,
                mp: 0.0,
                max_mp: 0.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: 400.0,
                y: 0.0,
                z: 0.0,
                move_speed: 80.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        let mut out = Vec::new();
        land_sow(&world, &store, &mut state, conn_id, player_id, 1_000_030, &mut out);
        assert_eq!(item_count(&store, player_id, 5016), 2, "out-of-range land_sow must not consume seed");

        // Sow directly on corpse then test out-of-range land_harvest
        state.npc_world.npcs.get_mut(&1_000_030).unwrap().dead = true;
        state.npc_world.npcs.get_mut(&1_000_030).unwrap().sown = Some(SownMobState {
            seed_id: 5016,
            sower_char_id: i64::from(player_id),
            harvested: false,
        });
        land_harvest(&world, &store, &mut state, conn_id, player_id, 1_000_030, &mut out);
        assert!(!state.npc_world.npcs.get(&1_000_030).unwrap().sown.unwrap().harvested);

        // Busy player (private store active) rejected by on_use_seed_item
        spawn_mob(&world, &mut state, 1_000_031, 10, false, "Monster", Vec::new());
        state.sessions.get_mut(&conn_id).unwrap().target_id = Some(1_000_031);
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().private_store_type = 1;
        on_use_seed_item(&world, &store, &mut state, conn_id, 5016, &mut out);
        assert_eq!(item_count(&store, player_id, 5016), 2, "busy player must not sow");
    }

    #[test]
    fn handle_bypass_manor_rejects_dead_far_busy_and_spoofed_source_castle() {
        let (world, store, mut state, conn_id, player_id) = setup_fixture();
        // Spawn Manor Manager NPC 7996 at (20, 0, 0)
        spawn_mob(&world, &mut state, 2_000_001, 70, false, "Npc", Vec::new());
        Arc::make_mut(&mut state.npc_world.npcs.get_mut(&2_000_001).unwrap().template).self_id = 7996;
        state.sessions.get_mut(&conn_id).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 7996,
            object_id: 2_000_001,
            name: "Manor Manager".into(),
            title: String::new(),
        });
        let dummy_clock = WallClock::new();
        let dummy_start = dummy_clock.now_ms();
        let dummy_state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(dummy_start),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(dummy_start),
            wall_clock: dummy_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: dummy_start,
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
            world_data: Arc::clone(&world),
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(dummy_state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        let mut out = Vec::new();

        // Spoofed source castle 999 returns NpcHtml (0x0f) containing rejection message.
        handle_bypass_manor(&runtime, &mut state, conn_id, &["manor", "sell_crop", "5073", "1", "999"], &mut out);
        let html = out
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, f) => unframe_body(f).ok().map(|b| b.to_vec()),
                _ => None,
            })
            .find(|b| b.first() == Some(&0x0f))
            .map(|body| {
                let utf16: Vec<u16> = body[5..]
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .take_while(|&u| u != 0)
                    .collect();
                String::from_utf16(&utf16).expect("valid UTF-16LE html")
            })
            .expect("expected NpcHtml (0x0f) packet");
        assert!(html.contains("Unknown source castle territory."), "got: {html}");
        out.clear();

        let assert_action_failed = |cmds: &[OutboundCmd], label: &str| {
            assert_eq!(cmds.len(), 1, "{label}: expected 1 packet");
            let frame = match &cmds[0] {
                OutboundCmd::Send(_, f) => f,
                _ => panic!("{label}: expected Send"),
            };
            let body = unframe_body(frame).expect("valid frame");
            assert_eq!(body[0], 0x25, "{label}: expected ActionFailed (0x25)");
        };

        // Dead player rejected with ActionFailed
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: player_id,
                flags: FLAG_REAL_PLAYER, // not alive
                hp: 0.0,
                max_hp: 500.0,
                mp: 0.0,
                max_mp: 200.0,
                cp: 0.0,
                max_cp: 100.0,
                hp_regen: 0.0,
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
        handle_bypass_manor(&runtime, &mut state, conn_id, &["manor", "menu"], &mut out);
        assert_action_failed(&out, "dead player");
        out.clear();

        // Alive but far from Manor Manager (> 250) rejected with ActionFailed
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: player_id,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 100.0,
                max_cp: 100.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: 600.0,
                y: 0.0,
                z: 0.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        handle_bypass_manor(&runtime, &mut state, conn_id, &["manor", "menu"], &mut out);
        assert_action_failed(&out, "far player");
        out.clear();

        // Back in range, but busy (private_store_type != 0) rejected with ActionFailed
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: player_id,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 100.0,
                max_cp: 100.0,
                hp_regen: 0.0,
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
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().private_store_type = 1;
        handle_bypass_manor(&runtime, &mut state, conn_id, &["manor", "menu"], &mut out);
        assert_action_failed(&out, "busy player");
        out.clear();

        // Positive control: alive, in-range, non-busy player gets main menu NpcHtml (0x0f).
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().private_store_type = 0;
        handle_bypass_manor(&runtime, &mut state, conn_id, &["manor", "menu"], &mut out);
        let has_html = out.iter().any(|cmd| match cmd {
            OutboundCmd::Send(_, f) => unframe_body(f).ok().is_some_and(|b| b.first() == Some(&0x0f)),
            _ => false,
        });
        assert!(has_html, "expected NpcHtml (0x0f) for valid menu request");
    }

    #[test]
    fn manor_setting_packets_lockout_and_price_bounds_enforced() {
        let (world, store, mut state, conn_id, player_id) = setup_fixture();
        let castle = world.manor_castle_by_id(7).expect("Goddard manor catalog");
        let seed_pkt = build_seed_setting_packet(&world, &store, castle).expect("seed setting packet");
        assert_eq!(seed_pkt.first().copied(), Some(0xfe));
        assert_eq!(u16::from_le_bytes([seed_pkt[1], seed_pkt[2]]), 0x001f);
        assert_eq!(i32::from_le_bytes([seed_pkt[3], seed_pkt[4], seed_pkt[5], seed_pkt[6]]), 7);
        let seed_count = i32::from_le_bytes([seed_pkt[7], seed_pkt[8], seed_pkt[9], seed_pkt[10]]);
        assert!(seed_count > 0);
        let seed_raw = 11 + (seed_count as usize) * 50;
        let seed_n4 = (seed_raw + 3) & !3;
        assert_eq!(seed_pkt.len(), seed_n4 + 4 + ((seed_n4 + 4) % 8));

        let crop_pkt = build_crop_setting_packet(&world, &store, castle).expect("crop setting packet");
        assert_eq!(crop_pkt.first().copied(), Some(0xfe));
        assert_eq!(u16::from_le_bytes([crop_pkt[1], crop_pkt[2]]), 0x0020);
        assert_eq!(i32::from_le_bytes([crop_pkt[3], crop_pkt[4], crop_pkt[5], crop_pkt[6]]), 7);
        let crop_count = i32::from_le_bytes([crop_pkt[7], crop_pkt[8], crop_pkt[9], crop_pkt[10]]);
        assert_eq!(crop_count, seed_count);
        let crop_raw = 11 + (crop_count as usize) * 52;
        let crop_n4 = (crop_raw + 3) & !3;
        assert_eq!(crop_pkt.len(), crop_n4 + 4 + ((crop_n4 + 4) % 8));

        // Lockout window shows LOCKOUT in configure HTML across [19:55, 20:05), CLOSED before 20:00, OPEN at 20:05.
        assert!(render_configure_html(castle, &store, 71_699_000, "").contains("CLOSED"));
        assert!(render_configure_html(castle, &store, 71_700_000, "").contains("LOCKOUT"));
        let lockout_html = render_configure_html(castle, &store, 72_000_000, "");
        assert!(lockout_html.contains("LOCKOUT"), "20:00 must render LOCKOUT: {lockout_html}");
        assert!(lockout_html.contains("bypass -h manor seed_setting"));
        assert!(lockout_html.contains("bypass -h manor crop_setting"));
        assert!(render_configure_html(castle, &store, 72_299_000, "").contains("LOCKOUT"));
        let open_html = render_configure_html(castle, &store, 72_300_000, "");
        assert!(open_html.contains("OPEN"), "20:05 must render OPEN: {open_html}");
        // Turnover boundary matches lockout end (20:05:00 UTC) with zero open gap.
        assert_eq!(crate::persistence::MANOR_TURNOVER_BOUNDARY_MS, 72_300_000);
        assert!(is_manor_lockout_window(72_299_999));
        assert!(!is_manor_lockout_window(crate::persistence::MANOR_TURNOVER_BOUNDARY_MS));
        assert_eq!(
            crate::persistence::next_manor_turnover_ms(72_299_999),
            72_300_000
        );
        assert_eq!(
            crate::persistence::next_manor_turnover_ms(72_300_000),
            72_300_000 + l2_siege_core::manor::MANOR_DAY_MS
        );

        // Configure period=1 seed order and wire Goddard Manor Manager (8402).
        let npc_id = castle.manor_npc_ids[0];
        let clan_id = {
            let mut st = store.lock().unwrap();
            st.manor_configure_seed(7, castle.seeds[0].seed_id, 55, item_price_for(&world, castle.seeds[0].seed_id), castle.seeds[0].seed_limit, 72_300_000).unwrap();
            let clan = st.create_clan("headless-manor-lord", i64::from(player_id)).unwrap();
            clan.id
        };
        let lord_pkt = build_seed_setting_packet(&world, &store, castle).expect("lord packet");
        let lord_next_sales = i32::from_le_bytes([lord_pkt[53], lord_pkt[54], lord_pkt[55], lord_pkt[56]]);
        assert_eq!(lord_next_sales, 55, "lord seed_setting must include period=1 next_sales");

        spawn_mob(&world, &mut state, 2_000_099, 70, false, "Npc", Vec::new());
        Arc::make_mut(&mut state.npc_world.npcs.get_mut(&2_000_099).unwrap().template).self_id = npc_id;
        state.sessions.get_mut(&conn_id).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: npc_id,
            object_id: 2_000_099,
            name: "Manor Manager".into(),
            title: String::new(),
        });
        let dummy_clock = WallClock::new();
        let dummy_start = dummy_clock.now_ms();
        let dummy_state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(dummy_start),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(dummy_start),
            wall_clock: dummy_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: dummy_start,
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
            world_data: Arc::clone(&world),
            store,
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(dummy_state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        let ex_sub = |cmds: &[OutboundCmd]| -> Vec<u16> {
            cmds.iter()
                .filter_map(|cmd| match cmd {
                    OutboundCmd::Send(_, f) => unframe_body(f).ok().and_then(|b| {
                        (b.len() >= 3 && b[0] == 0xfe).then(|| u16::from_le_bytes([b[1], b[2]]))
                    }),
                    _ => None,
                })
                .collect()
        };
        let first_html = |cmds: &[OutboundCmd]| -> String {
            cmds.iter()
                .filter_map(|cmd| match cmd {
                    OutboundCmd::Send(_, f) => unframe_body(f).ok().map(|b| b.to_vec()),
                    _ => None,
                })
                .find(|b| b.first() == Some(&0x0f))
                .map(|b| {
                    let u: Vec<u16> = b[5..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&x| x != 0).collect();
                    String::from_utf16_lossy(&u)
                })
                .unwrap_or_default()
        };
        let mut out = Vec::new();
        // Non-lord: public info emits 0xfe:0x1c/0x1d but never 0xfe:0x1f/0x20; setting refuses, approve keeps exact legacy message.
        for cmd in ["seed_info", "crop_info", "seed_setting", "crop_setting"] {
            out.clear();
            handle_bypass_manor(&runtime, &mut state, conn_id, &["manor", cmd], &mut out);
            let subs = ex_sub(&out);
            assert!(
                subs.iter().all(|&s| s != 0x1f && s != 0x20),
                "non-lord {cmd} must not emit 0xfe setting packet: {subs:?}"
            );
            if cmd == "seed_info" {
                assert!(subs.contains(&0x1c), "seed_info must emit ExShowSeedInfo (0xfe:0x1c)");
            } else if cmd == "crop_info" {
                assert!(subs.contains(&0x1d), "crop_info must emit ExShowCropInfo (0xfe:0x1d)");
            }
        }
        out.clear();
        handle_bypass_manor(&runtime, &mut state, conn_id, &["manor", "approve"], &mut out);
        assert!(first_html(&out).contains("Only the castle lord can approve the manor."), "got: {}", first_html(&out));

        // Real castle lord: seed_setting emits 0xfe:0x1f with period=1 order; crop_setting emits 0xfe:0x20.
        state.sim.sieges.push(super::super::siege::CastleState {
            id: 7,
            name: "Goddard".to_string(),
            owner_clan_id: Some(clan_id),
            attacker_clan_id: None,
            registrations: Vec::new(),
            active: false,
            starts_at: 0,
            ends_at: 0,
            lead_ms: 0,
            interval_ms: 0,
            duration_ms: 0,
            score: 0.0,
            tax_percent: 0,
            treasury: 0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            route: None,
            route_requested: false,
        });
        out.clear();
        handle_bypass_manor(&runtime, &mut state, conn_id, &["manor", "seed_setting"], &mut out);
        assert_eq!(ex_sub(&out), vec![0x001f]);
        out.clear();
        handle_bypass_manor(&runtime, &mut state, conn_id, &["manor", "crop_setting"], &mut out);
        assert_eq!(ex_sub(&out), vec![0x0020]);
    }

    #[test]
    fn harvester_item_enforces_seated_stun_reuse_and_starts_500ms_cast() {
        let (world, store, mut state, conn_id, player_id) = setup_fixture();
        spawn_mob(&world, &mut state, 1_000_099, 10, false, "Monster", Vec::new());
        state.npc_world.npcs.get_mut(&1_000_099).unwrap().dead = true;
        state.npc_world.npcs.get_mut(&1_000_099).unwrap().sown = Some(SownMobState {
            seed_id: 5016,
            sower_char_id: i64::from(player_id),
            harvested: false,
        });
        state.sessions.get_mut(&conn_id).unwrap().target_id = Some(1_000_099);
        let item_skill = l2_items_core::item_skills::resolve(HARVESTER_ITEM_ID as i32).unwrap();
        let def = world.skill_def(2098).unwrap();
        let lvl = def.resolve_level_def(item_skill.level).unwrap();
        let sem = l2_skills_core::skill_rules::resolve_rule(
            2098,
            lvl.level,
            &def.name,
            lvl.power,
            f64::from(def.buff),
            def.spell,
            f64::from(def.distance),
        );
        let mut out = Vec::new();
        let now_ms = state.wall_clock.now_ms();

        // 1. Seated player rejected with ActionFailed.
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().seated = true;
        super::super::skills::handle_harvester_item_use(&world, &store, &mut state, conn_id, i64::from(player_id), &item_skill, &sem, &mut out);
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(_, f) if unframe_body(f).ok().is_some_and(|b| b.first() == Some(&0x25)))));
        assert!(!out.iter().any(|c| matches!(c, OutboundCmd::Send(_, f) if unframe_body(f).ok().is_some_and(|b| b.first() == Some(&0x48)))));
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().seated = false;
        out.clear();

        // 2. Stunned player rejected with ActionFailed.
        state.sessions.get_mut(&conn_id).unwrap().effects.push(super::super::effects::ActiveEffect {
            key: "stun".to_string(),
            id: 100,
            level: 1,
            name: "Stun".to_string(),
            kind: l2_hot_combat_core::EffectKind::Debuff,
            category: "stun".to_string(),
            stack_family: None,
            stack_order: 1.0,
            dispellable: true,
            toggle: false,
            stats: vec![],
            conditional_stats: vec![],
            bool_stats: vec![],
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: 0,
            source_playable: false,
            expires_at_ms: Some(now_ms + 5_000),
            sequence: 1,
        });
        super::super::skills::handle_harvester_item_use(&world, &store, &mut state, conn_id, i64::from(player_id), &item_skill, &sem, &mut out);
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(_, f) if unframe_body(f).ok().is_some_and(|b| b.first() == Some(&0x25)))));
        assert!(!out.iter().any(|c| matches!(c, OutboundCmd::Send(_, f) if unframe_body(f).ok().is_some_and(|b| b.first() == Some(&0x48)))));
        state.sessions.get_mut(&conn_id).unwrap().effects.clear();
        out.clear();

        // 3. Skill 2098 reuse cooldown active rejected with ActionFailed.
        state.sessions.get_mut(&conn_id).unwrap().skill_reuse_until.insert(2098, now_ms + 8_000);
        super::super::skills::handle_harvester_item_use(&world, &store, &mut state, conn_id, i64::from(player_id), &item_skill, &sem, &mut out);
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(_, f) if unframe_body(f).ok().is_some_and(|b| b.first() == Some(&0x25)))));
        assert!(!out.iter().any(|c| matches!(c, OutboundCmd::Send(_, f) if unframe_body(f).ok().is_some_and(|b| b.first() == Some(&0x48)))));
        state.sessions.get_mut(&conn_id).unwrap().skill_reuse_until.clear();
        out.clear();

        // 4. Positive control: starts 500ms static MagicSkillUse(0x48) cast and arms 8000ms reuse.
        super::super::skills::handle_harvester_item_use(&world, &store, &mut state, conn_id, i64::from(player_id), &item_skill, &sem, &mut out);
        let msu = out.iter().find_map(|c| match c {
            OutboundCmd::Send(_, f) => unframe_body(f).ok().filter(|b| b.first() == Some(&0x48)).map(|b| b.to_vec()),
            _ => None,
        }).expect("expected MagicSkillUse(0x48) for Harvester 2098");
        assert_eq!(i32::from_le_bytes([msu[9], msu[10], msu[11], msu[12]]), 2098);
        assert_eq!(i32::from_le_bytes([msu[17], msu[18], msu[19], msu[20]]), 500);
        assert!(state.sessions[&conn_id].skill_reuse_until.get(&2098).copied().unwrap_or(0) > now_ms);
    }

    #[test]
    fn party_type_2_allows_party_member_harvest_only_with_distribution_2() {
        let (world, _store, mut state, _conn_id, sower_id) = setup_fixture();
        let mob_id = 2_000_250_u32;
        spawn_mob(&world, &mut state, mob_id, 20, false, "Monster", Vec::new());
        {
            let mob = state.npc_world.npcs.get_mut(&mob_id).unwrap();
            mob.dead = true;
            mob.sown = Some(SownMobState {
                seed_id: 5016,
                sower_char_id: i64::from(sower_id),
                harvested: false,
            });
        }
        let mate_id = 99_501_u32;
        let outsider_id = 99_502_u32;
        // Not in party: sower allowed, mate and outsider denied.
        assert!(validate_harvest_cast_target(&state, sower_id, mob_id));
        assert!(!validate_harvest_cast_target(&state, mate_id, mob_id));
        assert!(!validate_harvest_cast_target(&state, outsider_id, mob_id));
        // Party with distribution=0 (Finder's Keepers), 1 (Random), 3 (By Turn), 4 (By Turn incl. Spoil): mate denied.
        let pid = state.sim.parties.insert_test_party(
            i64::from(sower_id),
            0,
            &[(i64::from(sower_id), "HeadlessSower"), (i64::from(mate_id), "HeadlessMate")],
        );
        for mode in [0, 1, 3, 4] {
            state.sim.parties.groups_mut_for_test(pid, mode, 0);
            assert!(
                !validate_harvest_cast_target(&state, mate_id, mob_id),
                "party mode {mode} must not share harvest rights"
            );
        }
        // Party with distribution=2 (Random incl. Spoil): mate allowed, outsider still denied.
        state.sim.parties.groups_mut_for_test(pid, 2, 0);
        assert!(validate_harvest_cast_target(&state, sower_id, mob_id));
        assert!(validate_harvest_cast_target(&state, mate_id, mob_id));
        assert!(!validate_harvest_cast_target(&state, outsider_id, mob_id));
        // Already harvested: denied even for sower and party mate.
        state.npc_world.npcs.get_mut(&mob_id).unwrap().sown.as_mut().unwrap().harvested = true;
        assert!(!validate_harvest_cast_target(&state, sower_id, mob_id));
        assert!(!validate_harvest_cast_target(&state, mate_id, mob_id));
    }

    #[test]
    fn wire_opcodes_manor_list_seed_crop_default_procure_detail_sell_seed_and_guards() {
        use l2_c4_protocol::PacketReader;

        let assert_checksum_pad = |r: &mut PacketReader<'_>| {
            let off = r.offset();
            let aligned4 = (off + 3) & !3;
            let expected_total = aligned4 + 4 + ((aligned4 + 4) % 8);
            assert_eq!(expected_total % 8, 0);
            assert_eq!(off + r.remaining(), expected_total);
            let rem = r.remaining();
            assert!(r.read_b(rem).unwrap().iter().all(|&b| b == 0));
        };
        let extract_for = |cmds: &[OutboundCmd], cid: u64| -> Vec<Vec<u8>> {
            cmds.iter()
                .filter_map(|c| match c {
                    OutboundCmd::Send(id, f) if *id == cid => unframe_body(f).ok().map(|b| b.to_vec()),
                    _ => None,
                })
                .collect()
        };
        let find_ex = |pkts: &[Vec<u8>], sub: u16| -> Option<Vec<u8>> {
            pkts.iter()
                .find(|p| p.len() >= 3 && p[0] == 0xfe && u16::from_le_bytes([p[1], p[2]]) == sub)
                .cloned()
        };

        let (world, store, mut state, conn_id, player_id) = setup_fixture();
        let castle = world.manor_castles.first().expect("at least one manor castle").clone();
        let seed_def = castle.seeds.first().expect("castle has seed").to_owned();
        let npc_self_id = castle.manor_npc_ids[0];
        let npc_obj = 3_000_111_u32;
        spawn_mob(&world, &mut state, npc_obj, 70, false, "Merchant", Vec::new());
        Arc::make_mut(&mut state.npc_world.npcs.get_mut(&npc_obj).unwrap().template).self_id =
            npc_self_id;
        let (px, py, pz) = {
            let p = state.hot_world.get_entity(player_id).unwrap();
            (p.x, p.y, p.z)
        };
        let _ = state.hot_world.set_position(npc_obj, px + 10.0, py, pz);
        state.sessions.get_mut(&conn_id).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            object_id: npc_obj,
            self_id: npc_self_id,
            name: "Manor Manager".into(),
            title: String::new(),
        });
        let now_ms = 1_700_000_400_000_i64; // outside lockout window
        state.sim.epoch_origin_ms = now_ms;
        let dummy_wall = WallClock::new();
        let dummy_start = dummy_wall.now_ms();
        let runtime = GameRuntime {
            opts: GameServerOptions::default(),
            world_data: Arc::clone(&world),
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(WorldState {
                sim: WorldSim::default(),
                sessions: HashMap::new(),
                char_to_conn: HashMap::new(),
                hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
                aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
                npc_world: NpcWorld::new(dummy_start),
                ground_items: GroundItemWorld::new(),
                geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
                arena_duel: None,
                clock: MultiRateClock::new(dummy_start),
                wall_clock: dummy_wall,
                tick_count: 0,
                last_committed_pos: HashMap::new(),
                last_checkpoint_ms: dummy_start,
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

        let base_seed = item_price_for(&world, seed_def.seed_id).max(1);
        let base_crop = item_price_for(&world, seed_def.crop_id).max(1);
        // Seed production & procure period 0 rows + funded castle treasury via real store APIs.
        state.sim.sieges.push(super::super::siege::CastleState {
            id: castle.castle_id,
            name: super::super::siege::castle_name(castle.castle_id).to_string(),
            owner_clan_id: None,
            attacker_clan_id: None,
            registrations: Vec::new(),
            active: false,
            starts_at: 0,
            ends_at: 0,
            lead_ms: 0,
            interval_ms: 0,
            duration_ms: 0,
            score: 0.0,
            tax_percent: 5,
            treasury: 500_000,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            route: None,
            route_requested: false,
        });
        {
            let mut st = store.lock().unwrap();
            st.save_castle_finance(&[CastleFinanceUpdate {
                castle_id: i64::from(castle.castle_id),
                tax_percent: 5,
                treasury: 500_000,
            }])
            .unwrap();
            st.upsert_manor_production(&ManorProductionRow {
                castle_id: i64::from(castle.castle_id),
                seed_id: seed_def.seed_id,
                can_produce: 50,
                start_produce: 50,
                seed_price: base_seed,
                period: 0,
            })
            .unwrap();
            st.upsert_manor_procure(&ManorProcureRow {
                castle_id: i64::from(castle.castle_id),
                crop_id: seed_def.crop_id,
                can_buy: 40,
                start_buy: 40,
                price: base_crop,
                reward_type: 1,
                period: 0,
            })
            .unwrap();
        }
        give_item(&store, player_id, 57, 100_000);
        give_item(&store, player_id, seed_def.crop_id as u32, 10);
        let owned_crop_obj_id = store
            .lock()
            .unwrap()
            .character_by_id(i64::from(player_id))
            .unwrap()
            .items
            .into_iter()
            .find(|it| it.self_id == seed_def.crop_id as u32 && it.amount > 0)
            .expect("owned crop row")
            .id as i32;

        // 1. ExRequestManorList (0xd0:0x08) -> ExShowManorList (0xfe:0x1b) full body decode.
        let mut out = Vec::new();
        runtime.on_ex_request_manor_list(&mut state, conn_id, &mut out);
        let p = find_ex(&extract_for(&out, conn_id), 0x001b).expect("0xfe:0x1b");
        let mut r = PacketReader::new(&p);
        assert_eq!(r.read_h().unwrap(), 0x001b);
        let manor_count = r.read_d().unwrap();
        assert_eq!(manor_count, world.manor_castles.len() as i32);
        for expected in &world.manor_castles {
            assert_eq!(r.read_d().unwrap(), expected.castle_id as i32);
            assert_eq!(
                r.read_s().unwrap(),
                super::super::siege::castle_name(expected.castle_id)
            );
        }
        assert_checksum_pad(&mut r);

        // 2a. seed_info -> ExShowSeedInfo (0xfe:0x1c) full body decode.
        let read_reward_pair = |r: &mut PacketReader<'_>| -> (Vec<i32>, Vec<i32>) {
            let n1 = r.read_c().unwrap() as usize;
            let mut r1 = Vec::with_capacity(n1);
            for _ in 0..n1 {
                r1.push(r.read_d().unwrap());
            }
            let n2 = r.read_c().unwrap() as usize;
            let mut r2 = Vec::with_capacity(n2);
            for _ in 0..n2 {
                r2.push(r.read_d().unwrap());
            }
            (r1, r2)
        };
        out.clear();
        handle_bypass_manor(&runtime, &mut state, conn_id, &["manor", "seed_info"], &mut out);
        let seed_pkt = find_ex(&extract_for(&out, conn_id), 0x001c).expect("0xfe:0x1c");
        let mut r = PacketReader::new(&seed_pkt);
        assert_eq!(r.read_h().unwrap(), 0x001c);
        assert_eq!(r.read_c().unwrap(), 1); // non-lord hides buttons
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()), (castle.castle_id as i32, 0, 1));
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (seed_def.seed_id, 50, 50, clamp_i32(base_seed))
        );
        assert_eq!(r.read_d().unwrap(), seed_by_id(seed_def.seed_id).map_or(1, |s| s.level));
        let (r1, r2) = read_reward_pair(&mut r);
        assert_eq!(r1, vec![seed_def.reward1_id]);
        assert_eq!(r2, vec![seed_def.reward2_id]);
        assert_checksum_pad(&mut r);

        // 2b. crop_info -> ExShowCropInfo (0xfe:0x1d) full body decode.
        out.clear();
        handle_bypass_manor(&runtime, &mut state, conn_id, &["manor", "crop_info"], &mut out);
        let crop_pkt = find_ex(&extract_for(&out, conn_id), 0x001d).expect("0xfe:0x1d");
        let mut r = PacketReader::new(&crop_pkt);
        assert_eq!(r.read_h().unwrap(), 0x001d);
        assert_eq!(r.read_c().unwrap(), 1); // non-lord hides buttons
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()), (castle.castle_id as i32, 0, 1));
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (seed_def.crop_id, 40, 40, clamp_i32(base_crop))
        );
        assert_eq!(r.read_c().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), seed_by_id(seed_def.seed_id).map_or(1, |s| s.level));
        let (r1, r2) = read_reward_pair(&mut r);
        assert_eq!(r1, vec![seed_def.reward1_id]);
        assert_eq!(r2, vec![seed_def.reward2_id]);
        assert_checksum_pad(&mut r);

        // 2c. default_info -> ExShowManorDefaultInfo (0xfe:0x1e) full body decode.
        out.clear();
        handle_bypass_manor(&runtime, &mut state, conn_id, &["manor", "default_info"], &mut out);
        let def_pkt = find_ex(&extract_for(&out, conn_id), 0x001e).expect("0xfe:0x1e");
        let mut r = PacketReader::new(&def_pkt);
        assert_eq!(r.read_h().unwrap(), 0x001e);
        assert_eq!(r.read_c().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), castle.seeds.len() as i32);
        for d in &castle.seeds {
            assert_eq!(r.read_d().unwrap(), d.crop_id);
            assert_eq!(r.read_d().unwrap(), seed_by_id(d.seed_id).map_or(1, |s| s.level));
            assert_eq!(r.read_d().unwrap(), clamp_i32(item_price_for(&world, d.seed_id)));
            assert_eq!(r.read_d().unwrap(), clamp_i32(item_price_for(&world, d.crop_id)));
            let (r1, r2) = read_reward_pair(&mut r);
            assert_eq!(r1, if d.reward1_id > 0 { vec![d.reward1_id] } else { vec![] });
            assert_eq!(r2, if d.reward2_id > 0 { vec![d.reward2_id] } else { vec![] });
        }
        assert_checksum_pad(&mut r);

        // 2d. procure_list -> ExShowProcureCropList (0xfe:0x21): owned object_id FIRST, crop item_id SECOND.
        out.clear();
        handle_bypass_manor(&runtime, &mut state, conn_id, &["manor", "procure_list"], &mut out);
        let proc_pkt = find_ex(&extract_for(&out, conn_id), 0x0021).expect("0xfe:0x21");
        let mut r = PacketReader::new(&proc_pkt);
        assert_eq!(r.read_h().unwrap(), 0x0021);
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (castle.castle_id as i32, 1));
        assert_eq!(r.read_d().unwrap(), owned_crop_obj_id, "object_id must precede item_id");
        assert_eq!(r.read_d().unwrap(), seed_def.crop_id, "item_id (crop template) must be second");
        assert_eq!(r.read_d().unwrap(), seed_by_id(seed_def.seed_id).map_or(1, |s| s.level));
        let (r1, r2) = read_reward_pair(&mut r);
        assert_eq!(r1, vec![seed_def.reward1_id]);
        assert_eq!(r2, vec![seed_def.reward2_id]);
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (castle.castle_id as i32, 40, clamp_i32(base_crop))
        );
        assert_eq!((r.read_c().unwrap(), r.read_d().unwrap()), (1, seed_def.seed_id));
        assert_checksum_pad(&mut r);

        // 3. crop_detail -> 0xfe:0x22; negative control: invalid crop id -> ActionFailed.
        out.clear();
        let crop_s = seed_def.crop_id.to_string();
        handle_bypass_manor(&runtime, &mut state, conn_id, &["manor", "crop_detail", &crop_s], &mut out);
        let detail_pkt = find_ex(&extract_for(&out, conn_id), 0x0022).expect("0xfe:0x22");
        let mut r = PacketReader::new(&detail_pkt);
        assert_eq!(r.read_h().unwrap(), 0x0022);
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (seed_def.crop_id, 1));
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap(), r.read_c().unwrap()),
            (castle.castle_id as i32, 40, clamp_i32(base_crop), 1)
        );
        assert_checksum_pad(&mut r);

        out.clear();
        handle_bypass_manor(&runtime, &mut state, conn_id, &["manor", "crop_detail", "0"], &mut out);
        assert!(extract_for(&out, conn_id).iter().any(|b| b.first() == Some(&0x25)));
        assert!(find_ex(&extract_for(&out, conn_id), 0x0022).is_none());

        // 4. buy_seed_list -> SellSeedList (0xe8) exact compact 7-field row decode for seeds (type2 >= 3).
        out.clear();
        handle_bypass_manor(&runtime, &mut state, conn_id, &["manor", "buy_seed_list"], &mut out);
        let e8 = extract_for(&out, conn_id)
            .into_iter()
            .find(|b| b.first() == Some(&0xe8))
            .expect("expected SellSeedList 0xe8");
        let mut r = PacketReader::new(&e8);
        assert_eq!(r.opcode(), Some(0xe8));
        assert_eq!(r.read_d().unwrap(), 100_000);
        assert_eq!(r.read_d().unwrap(), castle.castle_id as i32);
        assert_eq!(r.read_h().unwrap(), 1);
        let seed_meta = world.item_wire.get(&(seed_def.seed_id as u32));
        let expected_type1 = seed_meta.map_or(4, |m| m.class1);
        let expected_type2 = seed_meta.map_or(5, |m| m.class2);
        assert!(expected_type2 >= 3, "manor seeds must use compact 7-field SellSeedList row");
        assert_eq!(r.read_h().unwrap(), expected_type1);
        assert_eq!(r.read_d().unwrap(), seed_def.seed_id);
        assert_eq!(r.read_d().unwrap(), seed_def.seed_id);
        assert_eq!(r.read_d().unwrap(), 50);
        assert_eq!(r.read_h().unwrap(), expected_type2);
        assert_eq!(r.read_h().unwrap(), 0);
        assert_eq!(r.read_d().unwrap(), clamp_i32(base_seed));
        assert_checksum_pad(&mut r);

        // 5. Negative controls: non-lord rejected from ExSetSeed/ExSetCrop; spoofed manor_id rejected on RequestBuySeed.
        out.clear();
        runtime.on_ex_set_seed(
            &mut state,
            conn_id,
            castle.castle_id as i32,
            vec![ManorSetSeedEntry { seed_id: seed_def.seed_id, sales: 1, price: clamp_i32(base_seed) }],
            &mut out,
        );
        assert!(extract_for(&out, conn_id).iter().any(|b| b.first() == Some(&0x25)));
        out.clear();
        runtime.on_ex_set_crop(
            &mut state,
            conn_id,
            castle.castle_id as i32,
            vec![ManorSetCropEntry { crop_id: seed_def.crop_id, sales: 1, price: clamp_i32(base_crop), crop_type: 1 }],
            &mut out,
        );
        assert!(extract_for(&out, conn_id).iter().any(|b| b.first() == Some(&0x25)));
        out.clear();
        runtime.on_request_buy_seed(
            &mut state,
            conn_id,
            BuySeedRequest { manor_id: castle.castle_id as i32 + 99, entries: vec![(seed_def.seed_id, 1)] },
            &mut out,
        );
        assert!(extract_for(&out, conn_id).iter().any(|b| b.first() == Some(&0x25)));

        // 6. Positive end-to-end RequestBuySeed (0xc4): debits Adena, grants seeds, decrements stock, credits treasury.
        let adena_before = store.lock().unwrap().character_by_id(i64::from(player_id)).unwrap().items.iter().filter(|i| i.self_id == 57).map(|i| i.amount).sum::<i64>();
        out.clear();
        runtime.on_request_buy_seed(
            &mut state,
            conn_id,
            BuySeedRequest { manor_id: castle.castle_id as i32, entries: vec![(seed_def.seed_id, 3)] },
            &mut out,
        );
        assert!(!extract_for(&out, conn_id).iter().any(|b| b.first() == Some(&0x25)));
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(i64::from(player_id)).unwrap();
            let adena_after: i64 = ch.items.iter().filter(|i| i.self_id == 57).map(|i| i.amount).sum();
            let seeds_after: i64 = ch.items.iter().filter(|i| i.self_id == seed_def.seed_id as u32).map(|i| i.amount).sum();
            assert_eq!(adena_after, adena_before - 3 * base_seed);
            assert_eq!(seeds_after, 3);
            let prod = st.load_manor_production(i64::from(castle.castle_id), 0).unwrap();
            assert_eq!(prod.iter().find(|p| p.seed_id == seed_def.seed_id).unwrap().can_produce, 47);
            assert_eq!(castle_treasury(&state, castle.castle_id), 500_000 + 3 * base_seed);
        }

        // 7. Positive end-to-end ExProcureCropList (0xd0:0x09): consumes crops, grants reward, decrements can_buy & treasury.
        let treasury_before_sell = castle_treasury(&state, castle.castle_id);
        out.clear();
        runtime.on_ex_procure_crop_list(
            &mut state,
            conn_id,
            vec![ManorCropSaleEntry {
                object_id: owned_crop_obj_id,
                item_id: seed_def.crop_id,
                manor_id: castle.castle_id as i32,
                count: 5,
            }],
            &mut out,
        );
        assert!(!extract_for(&out, conn_id).iter().any(|b| b.first() == Some(&0x25)));
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(i64::from(player_id)).unwrap();
            let crops_after: i64 = ch.items.iter().filter(|i| i.self_id == seed_def.crop_id as u32).map(|i| i.amount).sum();
            let rewards_after: i64 = ch.items.iter().filter(|i| i.self_id == seed_def.reward1_id as u32).map(|i| i.amount).sum();
            assert_eq!(crops_after, 5);
            assert!(rewards_after > 0);
            let proc_rows = st.load_manor_procure(i64::from(castle.castle_id), 0).unwrap();
            assert_eq!(proc_rows.iter().find(|p| p.crop_id == seed_def.crop_id).unwrap().can_buy, 35);
            assert!(castle_treasury(&state, castle.castle_id) < treasury_before_sell);
        }

        // 8. Positive end-to-end ExSetSeed (0xd0:0x0a) & ExSetCrop (0xd0:0x0b) as real castle lord.
        let lord_clan_id = {
            let mut st = store.lock().unwrap();
            st.create_clan("ManorLordClan", i64::from(player_id)).unwrap().id
        };
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().clan_id = lord_clan_id;
        state
            .sim
            .sieges
            .iter_mut()
            .find(|c| c.id == castle.castle_id)
            .unwrap()
            .owner_clan_id = Some(lord_clan_id);
        // Pick 21:00 UTC (inside 20:00..06:00 config window, outside 19:55..20:05 / 05:55..06:05 lockout).
        let cfg_now_ms = 1_700_082_000_000_i64;
        state.sim.epoch_origin_ms = cfg_now_ms;
        let _ = state.epoch_now_ms();
        out.clear();
        runtime.on_ex_set_seed(
            &mut state,
            conn_id,
            castle.castle_id as i32,
            vec![ManorSetSeedEntry { seed_id: seed_def.seed_id, sales: 12, price: clamp_i32(base_seed) }],
            &mut out,
        );
        assert!(!extract_for(&out, conn_id).iter().any(|b| b.first() == Some(&0x25)));
        out.clear();
        runtime.on_ex_set_crop(
            &mut state,
            conn_id,
            castle.castle_id as i32,
            vec![ManorSetCropEntry { crop_id: seed_def.crop_id, sales: 15, price: clamp_i32(base_crop), crop_type: 2 }],
            &mut out,
        );
        assert!(!extract_for(&out, conn_id).iter().any(|b| b.first() == Some(&0x25)));
        {
            let st = store.lock().unwrap();
            let p1_prod = st.load_manor_production(i64::from(castle.castle_id), 1).unwrap();
            let seed_row = p1_prod.iter().find(|r| r.seed_id == seed_def.seed_id).expect("period 1 seed row");
            assert_eq!((seed_row.start_produce, seed_row.seed_price), (12, base_seed));
            let p1_proc = st.load_manor_procure(i64::from(castle.castle_id), 1).unwrap();
            let crop_row = p1_proc.iter().find(|r| r.crop_id == seed_def.crop_id).expect("period 1 crop row");
            assert_eq!((crop_row.start_buy, crop_row.price, crop_row.reward_type), (15, base_crop, 2));
        }
    }
}
