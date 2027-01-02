//! C4 Henna (Symbol / Tattoo) runtime handlers (`0xba..=0xbf` -> `0xe2..=0xe6`).
//!
//! Uses pure rules from `l2_c4_rules_core::henna` and atomic SQLite transactions
//! in `WorldStore::{equip_character_henna, remove_character_henna}`. Equipped hennas
//! apply via a single non-dispellable `EffectKind::ItemPassive` carrier (`HENNA_EFFECT_KEY`)
//! so `UserInfo` base stats and all derived combat stats update immediately and survive
//! death and relogin.

use std::sync::{Arc, Mutex};

use l2_c4_protocol::game_responses::{encode_action_failed, encode_console_text};
use l2_c4_protocol::social_responses::{
    encode_henna_equip_list_with_slots, encode_henna_info_with_slots,
    encode_henna_item_info_with_able, encode_henna_item_remove_info, encode_henna_unequip_list,
};
use l2_c4_rules_core::henna::{
    compute_henna_remove, compute_henna_stat_bonuses, henna_max_slots_for_class_tier,
    validate_henna_equip, BaseStats, HennaError, HennaSymbol, HENNA_EQUIP_DYE_COUNT,
    HENNA_REMOVE_REFUND_DYE_COUNT,
};
use l2_hot_combat_core::effects::EffectKind;
use l2_sim_clock::SimClock;
use l2_world_data::ADENA_ITEM_ID;

use crate::data_loader::LoadedWorldData;
use crate::persistence::WorldStore;

use super::effects::ActiveEffect;
use super::packets::build_items_list_sorted_packet;
use super::{queue_send, ConnPhase, GameRuntime, OutboundCmd, WorldState};

/// Synthetic `EffectKind::ItemPassive` key carrying net Henna base stat deltas.
pub(super) const HENNA_EFFECT_KEY: &str = "__henna_passive__";

const SYS_MSG_SYMBOL_ADDED: i32 = 877;
const SYS_MSG_SYMBOL_DELETED: i32 = 878;
const SYS_MSG_CANT_DRAW_SYMBOL: i32 = 899;
const SYS_MSG_NOT_ENOUGH_ADENA: i32 = 279;

/// Returns max Henna slots for a C4 class ID (0 = starter, 2 = 1st transfer, 3 = 2nd/3rd).
pub(super) fn class_henna_max_slots(world_data: &LoadedWorldData, class_id: i32) -> usize {
    if !world_data.henna_trees_by_class.contains_key(&class_id) {
        return henna_max_slots_for_class_tier(0);
    }
    let tier = match class_id {
        1 | 4 | 7 | 11 | 15 | 19 | 22 | 26 | 29 | 32 | 35 | 39 | 42 | 45 | 47 | 50 | 54 | 56 => 1,
        _ => 2,
    };
    henna_max_slots_for_class_tier(tier)
}

/// Resolves equipped [`HennaSymbol`] references in slot order.
fn equipped_symbols<'a>(
    world_data: &'a LoadedWorldData,
    symbol_ids: &[i32],
) -> Vec<&'a HennaSymbol> {
    symbol_ids
        .iter()
        .filter_map(|sid| world_data.henna_by_symbol.get(sid))
        .collect()
}

/// Replaces or removes the single `__henna_passive__` `ItemPassive` effect in `effects`.
pub(super) fn sync_henna_passive_effect(
    world_data: &LoadedWorldData,
    effects: &mut Vec<ActiveEffect>,
    symbol_ids: &[i32],
) {
    effects.retain(|e| !(e.kind == EffectKind::ItemPassive && e.key == HENNA_EFFECT_KEY));
    let syms = equipped_symbols(world_data, symbol_ids);
    if syms.is_empty() {
        return;
    }
    let totals = compute_henna_stat_bonuses(&syms);
    let mut stats = Vec::with_capacity(6);
    if totals.str_ != 0 {
        stats.push(("STR".to_string(), f64::from(totals.str_)));
    }
    if totals.dex != 0 {
        stats.push(("DEX".to_string(), f64::from(totals.dex)));
    }
    if totals.con != 0 {
        stats.push(("CON".to_string(), f64::from(totals.con)));
    }
    if totals.int != 0 {
        stats.push(("INT".to_string(), f64::from(totals.int)));
    }
    if totals.wit != 0 {
        stats.push(("WIT".to_string(), f64::from(totals.wit)));
    }
    if totals.men != 0 {
        stats.push(("MEN".to_string(), f64::from(totals.men)));
    }
    if stats.is_empty() {
        return;
    }
    effects.push(ActiveEffect {
        key: HENNA_EFFECT_KEY.to_string(),
        id: 0,
        level: 1,
        name: "Henna".to_string(),
        kind: EffectKind::ItemPassive,
        category: "henna".to_string(),
        stack_family: None,
        stack_order: 0.0,
        dispellable: false,
        toggle: false,
        stats,
        conditional_stats: Vec::new(),
        bool_stats: Vec::new(),
        dot: None,
        hot: None,
        mana_dot: None,
        mana_hot: None,
        source_id: 0,
        source_playable: false,
        expires_at_ms: None,
        sequence: 0,
    });
}

/// Builds `HennaInfo (0xe4)` with capped `[INT, STR, CON, MEN, DEX, WIT]` deltas.
pub(super) fn build_henna_info_packet(
    world_data: &LoadedWorldData,
    _class_id: i32,
    symbol_ids: &[i32],
) -> Vec<u8> {
    let syms = equipped_symbols(world_data, symbol_ids);
    let totals = compute_henna_stat_bonuses(&syms);
    let stats = [
        totals.int as i8 as u8,
        totals.str_ as i8 as u8,
        totals.con as i8 as u8,
        totals.men as i8 as u8,
        totals.dex as i8 as u8,
        totals.wit as i8 as u8,
    ];
    // C4 HennaInfo (0xe4) always advertises the 3-slot client UI capacity;
    // class-tier slot enforcement runs inside `validate_henna_equip`.
    encode_henna_info_with_slots(stats, 3, symbol_ids)
}

pub(super) fn class_base_stats(world_data: &LoadedWorldData, class_id: i32) -> BaseStats {
    let Some(tpl) = world_data.static_world.get_class_template(class_id as u32) else {
        return BaseStats {
            int: 20,
            str_: 20,
            con: 20,
            men: 20,
            dex: 20,
            wit: 20,
        };
    };
    BaseStats {
        int: tpl.base_int.round() as i32,
        str_: tpl.base_str.round() as i32,
        con: tpl.base_con.round() as i32,
        men: tpl.base_men.round() as i32,
        dex: tpl.base_dex.round() as i32,
        wit: tpl.base_wit.round() as i32,
    }
}

fn item_count_of(items: &[crate::persistence::ItemRecord], self_id: u32) -> i64 {
    items
        .iter()
        .filter(|it| !it.equipped && it.self_id == self_id)
        .map(|it| it.amount.max(0))
        .sum()
}

fn player_in_world(state: &WorldState, conn_id: u64) -> Option<(i64, i32, Vec<i32>)> {
    let s = state.sessions.get(&conn_id)?;
    if s.phase != ConnPhase::InWorld {
        return None;
    }
    let actor = s.actor.as_ref()?;
    Some((actor.char_id, actor.class_id, s.henna_symbols.clone()))
}

fn clamp_adena_i32(amount: i64) -> i32 {
    amount.clamp(0, i64::from(i32::MAX)) as i32
}

fn refuse_karma_symbol_maker(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    // Pass 0 (never Floran-exempt): no Symbol Maker exists in Floran Village, so
    // talking to a Floran NPC must never bypass the Symbol Maker karma refusal.
    super::teleport::refuse_karma_town_service(world_data, state, conn_id, 0, outbound)
}

fn has_nearby_symbol_maker(state: &WorldState, conn_id: u64) -> bool {
    let Some((npc_obj_id, _)) = super::teleport::has_nearby_talk_npc(state, conn_id) else {
        return false;
    };
    state.npc_world.npcs.get(&npc_obj_id).is_some_and(|npc| {
        npc.template.title.eq_ignore_ascii_case("Symbol Maker")
            || npc.template.kind.eq_ignore_ascii_case("SymbolMaker")
    })
}

/// Sends `HennaEquipList (0xe2)` for `0xba` or Symbol Maker `henna` bypass.
pub(super) fn send_henna_equip_list(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, class_id, _)) = player_in_world(state, conn_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if refuse_karma_symbol_maker(world_data, state, conn_id, outbound) {
        return;
    }
    if !has_nearby_symbol_maker(state, conn_id) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let (adena, items) = {
        let Ok(st) = store.lock() else {
            return;
        };
        let Some(ch) = st.character_by_id(char_id) else {
            return;
        };
        (item_count_of(&ch.items, ADENA_ITEM_ID), ch.items)
    };
    let slots = class_henna_max_slots(world_data, class_id) as i32;
    let mut rows = Vec::new();
    if let Some(tree) = world_data.henna_trees_by_class.get(&class_id) {
        for &sid in tree {
            let Some(sym) = world_data.henna_by_symbol.get(&sid) else {
                continue;
            };
            let owned = item_count_of(&items, sym.dye_item_id as u32);
            if owned > 0 {
                rows.extend_from_slice(&[
                    1,
                    sym.symbol_id,
                    sym.dye_item_id,
                    HENNA_EQUIP_DYE_COUNT,
                    clamp_adena_i32(sym.price),
                ]);
            }
        }
    }
    let pkt = encode_henna_equip_list_with_slots(clamp_adena_i32(adena), slots, &rows);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

/// Sends `HennaItemInfo (0xe3)` for `0xbb`.
pub(super) fn send_henna_item_info(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    symbol_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, class_id, equipped_ids)) = player_in_world(state, conn_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if refuse_karma_symbol_maker(world_data, state, conn_id, outbound) {
        return;
    }
    if !has_nearby_symbol_maker(state, conn_id) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let Some(sym) = world_data.henna_by_symbol.get(&symbol_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let (adena, dye_count) = {
        let Ok(st) = store.lock() else {
            return;
        };
        let Some(ch) = st.character_by_id(char_id) else {
            return;
        };
        (
            item_count_of(&ch.items, ADENA_ITEM_ID),
            item_count_of(&ch.items, sym.dye_item_id as u32),
        )
    };
    let base = class_base_stats(world_data, class_id);
    let eq_syms = equipped_symbols(world_data, &equipped_ids);
    let cur = compute_henna_stat_bonuses(&eq_syms);
    let mut after_syms = eq_syms.clone();
    after_syms.push(sym);
    let proj = compute_henna_stat_bonuses(&after_syms);
    let class_allowed = world_data
        .henna_trees_by_class
        .get(&class_id)
        .is_some_and(|t| t.contains(&symbol_id));
    let max_slots = class_henna_max_slots(world_data, class_id);
    let able = i32::from(
        validate_henna_equip(sym, &eq_syms, max_slots, class_allowed, base, dye_count, adena)
            .is_ok(),
    );
    let current_stats = [
        base.int + cur.int,
        base.str_ + cur.str_,
        base.con + cur.con,
        base.men + cur.men,
        base.dex + cur.dex,
        base.wit + cur.wit,
    ];
    let projected_bytes = [
        (base.int + proj.int).clamp(0, 127) as u8,
        (base.str_ + proj.str_).clamp(0, 127) as u8,
        (base.con + proj.con).clamp(0, 127) as u8,
        (base.men + proj.men).clamp(0, 127) as u8,
        (base.dex + proj.dex).clamp(0, 127) as u8,
        (base.wit + proj.wit).clamp(0, 127) as u8,
    ];
    let pkt = encode_henna_item_info_with_able(
        sym.symbol_id,
        sym.dye_item_id,
        HENNA_EQUIP_DYE_COUNT,
        clamp_adena_i32(sym.price),
        able,
        clamp_adena_i32(adena),
        current_stats,
        projected_bytes,
    );
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

/// Handles `HennaEquip (0xbc)`: validates all C4 guards, commits atomically, updates stats & client.
pub(super) fn equip_henna(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    symbol_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, class_id, equipped_ids)) = player_in_world(state, conn_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if refuse_karma_symbol_maker(world_data, state, conn_id, outbound) {
        return;
    }
    if !has_nearby_symbol_maker(state, conn_id) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let Some(sym) = world_data.henna_by_symbol.get(&symbol_id) else {
        let msg = encode_console_text(SYS_MSG_CANT_DRAW_SYMBOL, &[]);
        queue_send(&mut state.sessions, conn_id, &msg, outbound);
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let base = class_base_stats(world_data, class_id);
    let class_allowed = world_data
        .henna_trees_by_class
        .get(&class_id)
        .is_some_and(|t| t.contains(&symbol_id));
    let max_slots = class_henna_max_slots(world_data, class_id);
    let updated_items = {
        let Ok(mut st) = store.lock() else {
            return;
        };
        let Some(ch) = st.character_by_id(char_id) else {
            return;
        };
        let adena = item_count_of(&ch.items, ADENA_ITEM_ID);
        let dye_count = item_count_of(&ch.items, sym.dye_item_id as u32);
        let db_rows = match st.list_character_hennas(char_id) {
            Ok(rows) => rows,
            Err(_) => {
                let msg = encode_console_text(SYS_MSG_CANT_DRAW_SYMBOL, &[]);
                drop(st);
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
        };
        let db_ids: Vec<i32> = db_rows.iter().map(|&(_, s)| s).collect();
        let eq_syms = equipped_symbols(world_data, &db_ids);
        if let Err(err) = validate_henna_equip(
            sym,
            &eq_syms,
            max_slots,
            class_allowed,
            base,
            dye_count,
            adena,
        ) {
            let sys_id = match err {
                HennaError::InsufficientAdena => SYS_MSG_NOT_ENOUGH_ADENA,
                _ => SYS_MSG_CANT_DRAW_SYMBOL,
            };
            let msg = encode_console_text(sys_id, &[]);
            drop(st);
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let next_slot = (1..=max_slots as i32)
            .find(|slot| !db_rows.iter().any(|&(used, _)| used == *slot))
            .unwrap_or((db_rows.len() + 1) as i32);
        if st
            .equip_character_henna(
                char_id,
                next_slot,
                sym.symbol_id,
                sym.dye_item_id as u32,
                i64::from(HENNA_EQUIP_DYE_COUNT),
                sym.price,
            )
            .is_err()
        {
            let msg = encode_console_text(SYS_MSG_CANT_DRAW_SYMBOL, &[]);
            drop(st);
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let refreshed_ids: Vec<i32> = match st.list_character_hennas(char_id) {
            Ok(rows) => rows.into_iter().map(|(_, s)| s).collect(),
            Err(_) => {
                let mut ids = db_ids;
                if !ids.contains(&sym.symbol_id) {
                    ids.push(sym.symbol_id);
                }
                ids
            }
        };
        let refreshed_items = st.character_by_id(char_id).map(|c| c.items);
        (refreshed_ids, refreshed_items)
    };
    let _ = equipped_ids;
    let (new_symbol_ids, new_items_opt) = updated_items;
    let now_ms = state.wall_clock.now_ms();
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.henna_symbols = new_symbol_ids.clone();
        sync_henna_passive_effect(world_data, &mut session.effects, &new_symbol_ids);
    }
    super::effects::refresh_player_after_effect_change(
        world_data, store, state, conn_id, now_ms, true, outbound,
    );
    let henna_pkt = build_henna_info_packet(world_data, class_id, &new_symbol_ids);
    let msg = encode_console_text(SYS_MSG_SYMBOL_ADDED, &[]);
    queue_send(&mut state.sessions, conn_id, &henna_pkt, outbound);
    if let Some(new_items) = new_items_opt {
        let items_pkt = build_items_list_sorted_packet(false, &new_items);
        queue_send(&mut state.sessions, conn_id, &items_pkt, outbound);
    }
    queue_send(&mut state.sessions, conn_id, &msg, outbound);
}

/// Sends `HennaUnequipList (0xe5)` for `0xbd` or Symbol Maker `henna-remove` bypass.
pub(super) fn send_henna_remove_list(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, class_id, equipped_ids)) = player_in_world(state, conn_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if refuse_karma_symbol_maker(world_data, state, conn_id, outbound) {
        return;
    }
    if !has_nearby_symbol_maker(state, conn_id) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let adena = {
        let Ok(st) = store.lock() else {
            return;
        };
        let Some(ch) = st.character_by_id(char_id) else {
            return;
        };
        item_count_of(&ch.items, ADENA_ITEM_ID)
    };
    let slots = class_henna_max_slots(world_data, class_id) as i32;
    let mut rows = Vec::new();
    for &sid in &equipped_ids {
        let Some(sym) = world_data.henna_by_symbol.get(&sid) else {
            continue;
        };
        let cancel_fee = compute_henna_remove(sym, i64::MAX)
            .map(|r| r.cancel_fee)
            .unwrap_or(0);
        rows.extend_from_slice(&[
            1,
            sym.symbol_id,
            sym.dye_item_id,
            HENNA_REMOVE_REFUND_DYE_COUNT,
            clamp_adena_i32(cancel_fee),
        ]);
    }
    let pkt = encode_henna_unequip_list(clamp_adena_i32(adena), slots, &rows);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

/// Sends `HennaItemRemoveInfo (0xe6)` for `0xbe`.
pub(super) fn send_henna_item_remove_info(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    symbol_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, class_id, equipped_ids)) = player_in_world(state, conn_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if refuse_karma_symbol_maker(world_data, state, conn_id, outbound) {
        return;
    }
    if !has_nearby_symbol_maker(state, conn_id) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let Some(sym) = world_data.henna_by_symbol.get(&symbol_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let Some(pos) = equipped_ids.iter().position(|&id| id == symbol_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let adena = {
        let Ok(st) = store.lock() else {
            return;
        };
        let Some(ch) = st.character_by_id(char_id) else {
            return;
        };
        item_count_of(&ch.items, ADENA_ITEM_ID)
    };
    let base = class_base_stats(world_data, class_id);
    let eq_syms = equipped_symbols(world_data, &equipped_ids);
    let cur = compute_henna_stat_bonuses(&eq_syms);
    let mut after_ids = equipped_ids.clone();
    after_ids.remove(pos);
    let after_syms = equipped_symbols(world_data, &after_ids);
    let proj = compute_henna_stat_bonuses(&after_syms);
    let remove_res = compute_henna_remove(sym, adena);
    let cancel_fee = remove_res
        .as_ref()
        .map(|r| r.cancel_fee)
        .unwrap_or_else(|_| compute_henna_remove(sym, i64::MAX).map(|r| r.cancel_fee).unwrap_or(0));
    let able = i32::from(remove_res.is_ok());
    let current_stats = [
        base.int + cur.int,
        base.str_ + cur.str_,
        base.con + cur.con,
        base.men + cur.men,
        base.dex + cur.dex,
        base.wit + cur.wit,
    ];
    let projected_bytes = [
        (base.int + proj.int).clamp(0, 127) as u8,
        (base.str_ + proj.str_).clamp(0, 127) as u8,
        (base.con + proj.con).clamp(0, 127) as u8,
        (base.men + proj.men).clamp(0, 127) as u8,
        (base.dex + proj.dex).clamp(0, 127) as u8,
        (base.wit + proj.wit).clamp(0, 127) as u8,
    ];
    let pkt = encode_henna_item_remove_info(
        sym.symbol_id,
        sym.dye_item_id,
        HENNA_REMOVE_REFUND_DYE_COUNT,
        clamp_adena_i32(cancel_fee),
        able,
        clamp_adena_i32(adena),
        current_stats,
        projected_bytes,
    );
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

/// Handles `HennaRemove (0xbf)`: debits `price / 5` fee, deletes symbol, refunds 5 dyes, refreshes stats.
pub(super) fn remove_henna(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    symbol_id: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, class_id, _)) = player_in_world(state, conn_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if refuse_karma_symbol_maker(world_data, state, conn_id, outbound) {
        return;
    }
    if !has_nearby_symbol_maker(state, conn_id) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let Some(sym) = world_data.henna_by_symbol.get(&symbol_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let dye_name = world_data
        .item_wire
        .get(&(sym.dye_item_id as u32))
        .map(|m| m.name.clone())
        .unwrap_or_else(|| format!("Dye {}", sym.dye_item_id));
    let updated = {
        let Ok(mut st) = store.lock() else {
            return;
        };
        let Some(ch) = st.character_by_id(char_id) else {
            return;
        };
        let adena = item_count_of(&ch.items, ADENA_ITEM_ID);
        let Ok(plan) = compute_henna_remove(sym, adena) else {
            let msg = encode_console_text(SYS_MSG_NOT_ENOUGH_ADENA, &[]);
            drop(st);
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        if st
            .remove_character_henna(
                char_id,
                sym.symbol_id,
                plan.refund_item_id as u32,
                &dye_name,
                i64::from(plan.refund_count),
                plan.cancel_fee,
            )
            .is_err()
        {
            let fail = encode_action_failed();
            drop(st);
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let refreshed_ids: Option<Vec<i32>> = st
            .list_character_hennas(char_id)
            .ok()
            .map(|rows| rows.into_iter().map(|(_, s)| s).collect());
        let refreshed_items = st.character_by_id(char_id).map(|c| c.items);
        (refreshed_ids, refreshed_items)
    };
    let (new_symbol_ids_opt, new_items_opt) = updated;
    let new_symbol_ids = new_symbol_ids_opt.unwrap_or_else(|| {
        state
            .sessions
            .get(&conn_id)
            .map(|s| {
                s.henna_symbols
                    .iter()
                    .copied()
                    .filter(|&id| id != sym.symbol_id)
                    .collect()
            })
            .unwrap_or_default()
    });
    let now_ms = state.wall_clock.now_ms();
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.henna_symbols = new_symbol_ids.clone();
        sync_henna_passive_effect(world_data, &mut session.effects, &new_symbol_ids);
    }
    super::effects::refresh_player_after_effect_change(
        world_data, store, state, conn_id, now_ms, true, outbound,
    );
    let henna_pkt = build_henna_info_packet(world_data, class_id, &new_symbol_ids);
    let msg = encode_console_text(SYS_MSG_SYMBOL_DELETED, &[]);
    queue_send(&mut state.sessions, conn_id, &henna_pkt, outbound);
    if let Some(new_items) = new_items_opt {
        let items_pkt = build_items_list_sorted_packet(false, &new_items);
        queue_send(&mut state.sessions, conn_id, &items_pkt, outbound);
    }
    queue_send(&mut state.sessions, conn_id, &msg, outbound);
}

/// Thin runtime wrapper methods called from `mod.rs` packet dispatch.
pub(super) fn dispatch_henna_list(runtime: &GameRuntime, state: &mut WorldState, conn_id: u64, outbound: &mut Vec<OutboundCmd>) {
    send_henna_equip_list(&runtime.world_data, &runtime.store, state, conn_id, outbound);
}

pub(super) fn dispatch_henna_remove_list(runtime: &GameRuntime, state: &mut WorldState, conn_id: u64, outbound: &mut Vec<OutboundCmd>) {
    send_henna_remove_list(&runtime.world_data, &runtime.store, state, conn_id, outbound);
}
