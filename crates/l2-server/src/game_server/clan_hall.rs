//! C4 Clan Hall auctions, ownership, weekly rent collection, functions, doors,
//! and clan-hall restart coordinates (`clan_hall.auction_and_rent`).
//!
//! All pure decision logic lives in `l2_clan_core::clan_hall`.

use l2_c4_protocol::game_responses::encode_action_failed;
use l2_clan_core::clan_hall::{
    clan_hall_auction_end, clan_hall_auto_sale_triggered, clan_hall_bid_allowed,
    clan_hall_can_toggle_door, clan_hall_cancel_refund, clan_hall_deposit_outcome,
    clan_hall_rent_fail_outcome, clan_hall_sale_cancel_locked, evaluate_clan_hall_function_set,
    evaluate_clan_hall_regen, evaluate_clan_hall_rent, evaluate_clan_hall_reserve,
    settle_clan_hall_auction, ClanHallBid, ClanHallBidInput,
};
use l2_world_data::ADENA_ITEM_ID;

use crate::data_loader::{ClanHallDef, LoadedWorldData};
use crate::persistence::{AddItemSpec, ClanHallRow, WorldStore};

use super::npc_dialog::send_npc_html;
use super::*;

pub(super) const AUCTIONEER_NPC_ID: u32 = 7767;
const WEEK_SEC: i64 = 604_800;
const CH_TICK_INTERVAL_MS: i64 = 60_000;

fn hall_def<'a>(world_data: &'a LoadedWorldData, hall_id: i64) -> Option<&'a ClanHallDef> {
    world_data.clan_halls.iter().find(|h| h.id == hall_id)
}

fn ensure_hall_row(store: &mut WorldStore, def: &ClanHallDef) -> ClanHallRow {
    if let Some(row) = store.clan_hall_by_id(def.id) {
        return row;
    }
    let row = ClanHallRow {
        hall_id: def.id,
        owner_clan_id: 0,
        state: 1,
        auction_end_at: 0,
        minimum_bid: def.minimum_bid,
        deposit: 0,
        rent_due_at: 0,
        cost_fail: 0,
        auto_sell_flag: false,
        auto_sell_at: 0,
        last_cancel_at: 0,
        round: 0,
        door_open: false,
        hp_level: 0,
        mp_level: 0,
        exp_level: 0,
        support_level: 0,
        service_due_at: 0,
    };
    let _ = store.upsert_clan_hall(&row);
    row
}

fn ch_html(state: &mut WorldState, conn_id: u64, body: &str, outbound: &mut Vec<OutboundCmd>) {
    let npc_obj = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.active_npc_talk.as_ref().map(|t| t.object_id))
        .unwrap_or(0);
    let html = format!("<html><body>Clan Hall:<br>{body}</body></html>");
    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
}

fn actor_clan_context(
    store: &WorldStore,
    state: &WorldState,
    conn_id: u64,
) -> Option<(i64, i64, bool, i64, bool)> {
    let actor = state.sessions.get(&conn_id)?.actor.as_ref()?;
    let char_id = actor.char_id;
    let clan_id = actor.clan_id;
    if clan_id == 0 {
        return Some((char_id, 0, false, 0, false));
    }
    let now_ms = state.epoch_now_ms();
    let clan = store.clan_by_id(clan_id)?;
    let is_leader = clan.leader_id == char_id;
    let dissolving = clan.dissolving_expiry_time > now_ms;
    Some((char_id, clan_id, is_leader, i64::from(clan.level), dissolving))
}

fn character_adena(store: &WorldStore, char_id: i64) -> i64 {
    store
        .character_by_id(char_id)
        .map(|c| {
            c.items
                .iter()
                .filter(|it| it.self_id == ADENA_ITEM_ID)
                .map(|it| it.amount)
                .sum()
        })
        .unwrap_or(0)
}

fn spend_character_adena(store: &mut WorldStore, char_id: i64, amount: i64) -> bool {
    if amount <= 0 {
        return true;
    }
    let Some(item_id) = store.character_by_id(char_id).and_then(|c| {
        c.items
            .iter()
            .find(|it| it.self_id == ADENA_ITEM_ID && it.amount >= amount)
            .map(|it| it.id)
    }) else {
        return false;
    };
    store.consume_item(char_id, item_id, amount, true).is_ok()
}

fn refund_character_adena(store: &mut WorldStore, char_id: i64, amount: i64) {
    if amount <= 0 {
        return;
    }
    let _ = store.add_item(
        char_id,
        AddItemSpec {
            self_id: ADENA_ITEM_ID,
            name: "Adena".to_string(),
            amount,
            enchant: 0,
            slot: 0,
            stackable: true,
        },
    );
}

/// Returns the clan hall owned by `clan_id`, if any.
pub(super) fn clan_hall_id_for_clan(store: &WorldStore, clan_id: i64) -> i32 {
    store
        .clan_hall_for_clan(clan_id)
        .map(|h| h.hall_id as i32)
        .unwrap_or(0)
}

/// Returns restart coordinates inside `clan_id`'s owned clan hall, if any.
pub(super) fn clan_hall_restart_coords(
    world_data: &LoadedWorldData,
    store: &WorldStore,
    clan_id: i64,
) -> Option<(i32, i32, i32)> {
    let row = store.clan_hall_for_clan(clan_id)?;
    let def = hall_def(world_data, row.hall_id)?;
    Some(def.spawn)
}

/// Handles `on_npc_talk` for Auctioneers (`7767`), Clan Hall Managers, and Doormen.
pub(super) fn on_npc_talk_clan_hall(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    npc_object_id: u32,
    npc_self_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if npc_self_id == AUCTIONEER_NPC_ID {
        let html = render_auction_list_html(world_data, store);
        send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
        return true;
    }
    let Some(def) = world_data
        .clan_halls
        .iter()
        .find(|h| h.manager_ids.contains(&npc_self_id) || h.doorman_ids.contains(&npc_self_id))
    else {
        return false;
    };
    let is_doorman = def.doorman_ids.contains(&npc_self_id);
    let body = if let Ok(st) = store.lock() {
        let row = st.clan_hall_by_id(def.id).unwrap_or(ClanHallRow {
            hall_id: def.id,
            ..Default::default()
        });
        let (_fee, hp_mult, _) = evaluate_clan_hall_regen("hp", row.hp_level);
        if is_doorman {
            format!(
                "{} ({})<br>Door: {}<br><a action=\"bypass -h clan-hall door {}\">Toggle Door</a>",
                def.name,
                def.town,
                if row.door_open { "open" } else { "closed" },
                def.id
            )
        } else {
            format!(
                "{} ({}, Grade {})<br>Owner Clan ID: {}<br>HP Regen x{:.2} (Lv {}) | MP Lv {} | EXP Lv {} | Support Lv {}<br>\
                 <a action=\"bypass -h clan-hall door {}\">Toggle Door</a><br>\
                 <a action=\"bypass -h clan-hall sell {} {} 7\">List Hall for Sale</a>",
                def.name,
                def.town,
                def.grade,
                row.owner_clan_id,
                hp_mult,
                row.hp_level,
                row.mp_level,
                row.exp_level,
                row.support_level,
                def.id,
                def.id,
                def.minimum_bid
            )
        }
    } else {
        def.name.clone()
    };
    let html = format!("<html><body>{body}</body></html>");
    send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
    true
}

fn render_auction_list_html(world_data: &LoadedWorldData, store: &Arc<Mutex<WorldStore>>) -> String {
    let mut lines = String::from("<html><body>Clan Hall Auctions:<br>");
    let rows = store.lock().map(|s| s.fetch_clan_halls()).unwrap_or_default();
    for def in world_data.clan_halls.iter().take(20) {
        let row = rows.iter().find(|r| r.hall_id == def.id);
        let status = match row {
            Some(r) if r.owner_clan_id != 0 => format!("Owned (#{})", r.owner_clan_id),
            Some(r) if r.state == 1 => format!("Auction (min {})", r.minimum_bid.max(def.minimum_bid)),
            _ => format!("Available (min {})", def.minimum_bid),
        };
        lines.push_str(&format!(
            "<a action=\"bypass -h clan-hall info {}\">{} ({}) - {}</a><br>",
            def.id, def.name, def.town, status
        ));
    }
    lines.push_str("</body></html>");
    lines
}

/// Dispatches `bypass -h clan-hall <action> ...`.
pub(super) fn handle_bypass_clan_hall(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(action) = parts.get(1).copied() else {
        return;
    };
    let now_sec = state.epoch_now_ms() / 1000;
    match action {
        "list" => {
            let html = render_auction_list_html(&runtime.world_data, &runtime.store);
            let npc_obj = state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.active_npc_talk.as_ref().map(|t| t.object_id))
                .unwrap_or(0);
            send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
        }
        "info" => {
            let Some(hall_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()) else {
                return;
            };
            show_hall_info(runtime, state, conn_id, hall_id, outbound);
        }
        "bid" => {
            let (Some(hall_id), Some(amount)) = (
                parts.get(2).and_then(|s| s.parse::<i64>().ok()),
                parts.get(3).and_then(|s| s.parse::<i64>().ok()),
            ) else {
                return;
            };
            place_bid(runtime, state, conn_id, hall_id, amount, now_sec, outbound);
        }
        "cancel-bid" => {
            let Some(hall_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()) else {
                return;
            };
            cancel_bid(runtime, state, conn_id, hall_id, outbound);
        }
        "open" => {
            let Some(hall_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()) else {
                return;
            };
            let days = parts.get(3).and_then(|s| s.parse::<i64>().ok()).unwrap_or(7);
            open_auction(runtime, state, conn_id, hall_id, days, now_sec, outbound);
        }
        "sell" => {
            let (Some(hall_id), Some(min_bid), Some(days)) = (
                parts.get(2).and_then(|s| s.parse::<i64>().ok()),
                parts.get(3).and_then(|s| s.parse::<i64>().ok()),
                parts.get(4).and_then(|s| s.parse::<i64>().ok()),
            ) else {
                return;
            };
            list_for_sale(runtime, state, conn_id, hall_id, min_bid, days, now_sec, outbound);
        }
        "cancel-sale" => {
            let Some(hall_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()) else {
                return;
            };
            cancel_sale(runtime, state, conn_id, hall_id, now_sec, outbound);
        }
        "door" => {
            let Some(hall_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()) else {
                return;
            };
            toggle_door(runtime, state, conn_id, hall_id, outbound);
        }
        "func" => {
            let (Some(hall_id), Some(kind), Some(level)) = (
                parts.get(2).and_then(|s| s.parse::<i64>().ok()),
                parts.get(3).copied(),
                parts.get(4).and_then(|s| s.parse::<i64>().ok()),
            ) else {
                return;
            };
            set_function(runtime, state, conn_id, hall_id, kind, level, now_sec, outbound);
        }
        _ => {}
    }
}

fn show_hall_info(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(def) = hall_def(&runtime.world_data, hall_id) else {
        ch_html(state, conn_id, "Unknown clan hall.", outbound);
        return;
    };
    let body = if let Ok(mut st) = runtime.store.lock() {
        let row = ensure_hall_row(&mut st, def);
        let bids = st.clan_hall_bids(hall_id);
        let top = bids.first().map(|b| b.amount).unwrap_or(0);
        format!(
            "{} ({}, Grade {})<br>Min Bid: {}<br>Top Bid: {} ({} bids)<br>Weekly Rent: {}<br>Owner Clan: {}<br>Door: {}",
            def.name,
            def.town,
            def.grade,
            row.minimum_bid.max(def.minimum_bid),
            top,
            bids.len(),
            def.weekly_rent,
            row.owner_clan_id,
            if row.door_open { "open" } else { "closed" }
        )
    } else {
        return;
    };
    ch_html(state, conn_id, &body, outbound);
}

fn open_auction(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    days: i64,
    now_sec: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(def) = hall_def(&runtime.world_data, hall_id) else {
        ch_html(state, conn_id, "Unknown clan hall.", outbound);
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    let end_at = clan_hall_auction_end(now_sec, days);
    if let Ok(mut st) = runtime.store.lock() {
        let mut row = ensure_hall_row(&mut st, def);
        if row.owner_clan_id != 0 {
            drop(st);
            ch_html(state, conn_id, "Clan hall is already owned.", outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
        row.state = 1;
        row.auction_end_at = end_at;
        row.minimum_bid = def.minimum_bid;
        let _ = st.upsert_clan_hall(&row);
    }
    ch_html(state, conn_id, &format!("Auction opened for {} (ends at {end_at}).", def.name), outbound);
}

pub(super) fn place_bid(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    amount: i64,
    now_sec: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(def) = hall_def(&runtime.world_data, hall_id) else {
        ch_html(state, conn_id, "Unknown clan hall.", outbound);
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    let result = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some((char_id, clan_id, is_leader, level, dissolving)) =
            actor_clan_context(&st, state, conn_id)
        else {
            return;
        };
        let row = ensure_hall_row(&mut st, def);
        let already_owns = clan_id > 0 && st.clan_hall_for_clan(clan_id).is_some();
        let previous = if clan_id > 0 {
            st.clan_hall_bid_for_clan(hall_id, clan_id)
                .map(|b| b.amount)
                .unwrap_or(0)
        } else {
            0
        };
        let auction_open = row.state == 1 && (row.auction_end_at == 0 || now_sec < row.auction_end_at);
        let minimum = row.minimum_bid.max(def.minimum_bid);
        let allowed = clan_hall_bid_allowed(&ClanHallBidInput {
            level,
            has_clan: clan_id > 0,
            is_leader,
            dissolving,
            already_owns,
            auction_open,
            amount,
            minimum,
            previous,
        });
        if !allowed {
            Err("Bid rejected (requires clan leader Lv2+, open auction, no owned hall, and bid >= min and > previous).")
        } else {
            let delta = amount.saturating_sub(previous);
            let adena = character_adena(&st, char_id);
            if adena < delta || !spend_character_adena(&mut st, char_id, delta) {
                Err("Not enough Adena to cover the bid.")
            } else {
                let mut updated_row = row.clone();
                if updated_row.auction_end_at == 0 {
                    updated_row.auction_end_at = clan_hall_auction_end(now_sec, 7);
                }
                let _ = st.upsert_clan_hall(&updated_row);
                let _ = st.upsert_clan_hall_bid(hall_id, clan_id, amount, now_sec);
                Ok(amount)
            }
        }
    };
    match result {
        Ok(bid_amount) => {
            ch_html(
                state,
                conn_id,
                &format!("Placed bid of {bid_amount} Adena on {}.", def.name),
                outbound,
            );
        }
        Err(msg) => {
            ch_html(state, conn_id, msg, outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        }
    }
}

pub(super) fn cancel_bid(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let result = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some((char_id, clan_id, is_leader, _level, _dissolving)) =
            actor_clan_context(&st, state, conn_id)
        else {
            return;
        };
        if clan_id == 0 || !is_leader {
            Err("Only the clan leader may cancel a bid.")
        } else {
            match st.delete_clan_hall_bid(hall_id, clan_id) {
                Ok(Some(bid)) => {
                    let (refund, fee) = clan_hall_cancel_refund(bid.amount);
                    if refund > 0 {
                        refund_character_adena(&mut st, char_id, refund);
                    }
                    Ok((refund, fee))
                }
                _ => Err("No active bid found for your clan."),
            }
        }
    };
    match result {
        Ok((refund, fee)) => {
            ch_html(
                state,
                conn_id,
                &format!("Bid cancelled. Refunded {refund} Adena (cancellation fee {fee})."),
                outbound,
            );
        }
        Err(msg) => {
            ch_html(state, conn_id, msg, outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn list_for_sale(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    min_bid: i64,
    days: i64,
    now_sec: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(def) = hall_def(&runtime.world_data, hall_id) else {
        ch_html(state, conn_id, "Unknown clan hall.", outbound);
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    let result = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some((_char_id, clan_id, is_leader, _level, _dissolving)) =
            actor_clan_context(&st, state, conn_id)
        else {
            return;
        };
        let mut row = ensure_hall_row(&mut st, def);
        if clan_id == 0 || !is_leader || row.owner_clan_id != clan_id {
            Err("Only the owning clan leader may list this clan hall for sale.")
        } else if row.last_cancel_at > 0 && clan_hall_sale_cancel_locked(row.last_cancel_at, now_sec) {
            Err("Cannot re-list this clan hall during the 7-day cancellation lockout.")
        } else {
            row.state = 1;
            row.minimum_bid = min_bid.max(def.minimum_bid);
            row.auction_end_at = clan_hall_auction_end(now_sec, days);
            row.deposit = def.weekly_rent;
            let _ = st.upsert_clan_hall(&row);
            Ok(row.auction_end_at)
        }
    };
    match result {
        Ok(end_at) => {
            ch_html(
                state,
                conn_id,
                &format!("{} listed for auction (ends at {end_at}).", def.name),
                outbound,
            );
        }
        Err(msg) => {
            ch_html(state, conn_id, msg, outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        }
    }
}

pub(super) fn cancel_sale(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    now_sec: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(def) = hall_def(&runtime.world_data, hall_id) else {
        return;
    };
    let result = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some((_char_id, clan_id, is_leader, _level, _dissolving)) =
            actor_clan_context(&st, state, conn_id)
        else {
            return;
        };
        let mut row = ensure_hall_row(&mut st, def);
        if clan_id == 0 || !is_leader || row.owner_clan_id != clan_id {
            Err("Only the owning clan leader may cancel the sale.")
        } else {
            let outcome = clan_hall_deposit_outcome(false, true);
            row.state = 0;
            row.auction_end_at = 0;
            row.deposit = 0;
            row.last_cancel_at = now_sec;
            let _ = st.upsert_clan_hall(&row);
            let _ = st.clear_clan_hall_bids(hall_id);
            Ok(outcome)
        }
    };
    match result {
        Ok(outcome) => {
            ch_html(
                state,
                conn_id,
                &format!("Sale cancelled (deposit {outcome}; 7-day re-list lockout active)."),
                outbound,
            );
        }
        Err(msg) => {
            ch_html(state, conn_id, msg, outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        }
    }
}

pub(super) fn toggle_door(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(def) = hall_def(&runtime.world_data, hall_id) else {
        return;
    };
    let result = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some((_char_id, clan_id, _is_leader, _level, _dissolving)) =
            actor_clan_context(&st, state, conn_id)
        else {
            return;
        };
        let mut row = ensure_hall_row(&mut st, def);
        let is_owner = clan_id > 0 && row.owner_clan_id == clan_id;
        if !clan_hall_can_toggle_door(is_owner) {
            Err("Only members of the owning clan may toggle clan hall doors.")
        } else {
            row.door_open = !row.door_open;
            let _ = st.upsert_clan_hall(&row);
            Ok(row.door_open)
        }
    };
    match result {
        Ok(open) => {
            ch_html(
                state,
                conn_id,
                &format!("Clan hall door is now {}.", if open { "open" } else { "closed" }),
                outbound,
            );
        }
        Err(msg) => {
            ch_html(state, conn_id, msg, outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn set_function(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    kind: &str,
    level: i64,
    now_sec: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(def) = hall_def(&runtime.world_data, hall_id) else {
        return;
    };
    let result = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some((_char_id, clan_id, is_leader, _level, _dissolving)) =
            actor_clan_context(&st, state, conn_id)
        else {
            return;
        };
        let manager_npc = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.active_npc_talk.as_ref())
            .is_some_and(|t| def.manager_ids.contains(&t.self_id));
        let mut row = ensure_hall_row(&mut st, def);
        let owner_clan = clan_id > 0 && row.owner_clan_id == clan_id;
        let service_due = row.service_due_at == 0 || now_sec >= row.service_due_at;
        let out = evaluate_clan_hall_function_set(
            manager_npc,
            owner_clan,
            is_leader,
            service_due,
            def.grade,
            kind,
            level,
        );
        if !out.ok {
            Err(out.error.unwrap_or("function_rejected"))
        } else {
            match kind {
                "hp" => row.hp_level = level,
                "mp" => row.mp_level = level,
                "exp" => row.exp_level = level,
                "support" => row.support_level = level,
                _ => return,
            }
            let _ = st.upsert_clan_hall(&row);
            Ok(out.fee.unwrap_or(0))
        }
    };
    match result {
        Ok(fee) => {
            ch_html(
                state,
                conn_id,
                &format!("Function {kind} set to level {level} (weekly fee {fee})."),
                outbound,
            );
        }
        Err(msg) => {
            ch_html(state, conn_id, &format!("Function update rejected: {msg}."), outbound);
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        }
    }
}

/// Periodic clan-hall tick: triggers unowned auto-sales, settles expired auctions,
/// and collects weekly rent (disabling functions if below two-week reserve or
/// repossessing on failure).
pub(super) fn tick_clan_halls(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: i64,
) {
    if now_ms < state.sim.next_clan_hall_tick_ms {
        return;
    }
    state.sim.next_clan_hall_tick_ms = now_ms.saturating_add(CH_TICK_INTERVAL_MS);
    let now_sec = now_ms / 1000;
    let Ok(mut st) = store.lock() else {
        return;
    };
    for def in &world_data.clan_halls {
        let mut row = ensure_hall_row(&mut st, def);

        // 1. Unowned auto-sale trigger.
        if clan_hall_auto_sale_triggered(
            row.owner_clan_id,
            row.state,
            row.auto_sell_flag,
            row.auto_sell_at,
            now_sec,
        ) && row.auction_end_at == 0
        {
            row.state = 1;
            row.auction_end_at = clan_hall_auction_end(now_sec, 7);
            row.minimum_bid = def.minimum_bid;
            let _ = st.upsert_clan_hall(&row);
        }

        // 2. Auction settlement when expired.
        if row.state == 1 && row.auction_end_at > 0 && now_sec >= row.auction_end_at {
            let db_bids = st.clan_hall_bids(row.hall_id);
            let core_bids: Vec<ClanHallBid> = db_bids
                .iter()
                .map(|b| ClanHallBid {
                    clan_id: b.clan_id,
                    amount: b.amount,
                    placed_at: b.placed_at,
                })
                .collect();
            let (winner, _win_amt, no_sale) = settle_clan_hall_auction(&core_bids);
            let _deposit_outcome = clan_hall_deposit_outcome(!no_sale, false);
            if let Some(winner_clan_id) = winner {
                row.owner_clan_id = winner_clan_id;
                row.state = 0;
                row.auction_end_at = 0;
                row.deposit = 0;
                row.cost_fail = 0;
                row.rent_due_at = now_sec.saturating_add(WEEK_SEC);
                row.service_due_at = now_sec.saturating_add(WEEK_SEC);
                let _ = st.clear_clan_hall_bids(row.hall_id);
            } else {
                row.state = 1;
                row.auction_end_at = clan_hall_auction_end(now_sec, 7);
            }
            let _ = st.upsert_clan_hall(&row);
            continue;
        }

        // 3. Weekly rent collection and two-week reserve check for owned halls.
        if row.owner_clan_id > 0 && row.rent_due_at > 0 && now_sec >= row.rent_due_at {
            let leader_id = st
                .clan_by_id(row.owner_clan_id)
                .map(|c| c.leader_id)
                .unwrap_or(0);
            let spendable = if leader_id > 0 {
                character_adena(&st, leader_id)
            } else {
                0
            };
            let (payable, repossessed, owner_cleared, round_bump) = evaluate_clan_hall_rent(
                spendable,
                def.weekly_rent,
                1,
                row.rent_due_at,
                now_sec,
                WEEK_SEC,
            );
            if payable {
                if leader_id > 0 && def.weekly_rent > 0 {
                    let _ = spend_character_adena(&mut st, leader_id, def.weekly_rent);
                }
                row.cost_fail = 0;
                row.rent_due_at = row.rent_due_at.saturating_add(WEEK_SEC);
                let (disable_funcs, _reserve) =
                    evaluate_clan_hall_reserve(spendable.saturating_sub(def.weekly_rent), def.weekly_rent, def.weekly_rent);
                if disable_funcs {
                    row.hp_level = 0;
                    row.mp_level = 0;
                    row.exp_level = 0;
                    row.support_level = 0;
                }
            } else {
                row.cost_fail = row.cost_fail.saturating_add(1);
                let (next_cost_active, auto_sale) = clan_hall_rent_fail_outcome(row.cost_fail);
                if repossessed || owner_cleared || auto_sale || !next_cost_active {
                    row.owner_clan_id = 0;
                    row.state = 1;
                    row.auction_end_at = clan_hall_auction_end(now_sec, 7);
                    row.round = row.round.saturating_add(round_bump.max(1));
                    row.cost_fail = 0;
                    row.hp_level = 0;
                    row.mp_level = 0;
                    row.exp_level = 0;
                    row.support_level = 0;
                }
            }
            let _ = st.upsert_clan_hall(&row);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clan_hall_auction_bid_refund_settle_dissolve_guard_door_func_and_rent() {
        let (_temp, runtime) = super::super::clan::tests::setup_clan_runtime("clan_hall_contract");
        assert!(
            runtime.world_data.clan_halls.len() >= 20,
            "expected catalog.json clan halls loaded, got {}",
            runtime.world_data.clan_halls.len()
        );
        let def = runtime.world_data.clan_halls[0].clone();
        let mut state = runtime.state.lock().unwrap();
        let leader_a = super::super::clan::tests::spawn_clan_player(
            &runtime,
            &mut state,
            1,
            "headless-account-1",
            "HeadlessHallA",
            50,
        );
        let leader_b = super::super::clan::tests::spawn_clan_player(
            &runtime,
            &mut state,
            2,
            "headless-account-2",
            "HeadlessHallB",
            50,
        );
        let (clan_a, clan_b) = {
            let mut st = runtime.store.lock().unwrap();
            let a = st.create_clan("HallClanA", leader_a).unwrap();
            let b = st.create_clan("HallClanB", leader_b).unwrap();
            st.set_clan_level(a.id, 1).unwrap();
            st.set_clan_level(b.id, 3).unwrap();
            refund_character_adena(&mut st, leader_a, def.minimum_bid * 3);
            refund_character_adena(&mut st, leader_b, def.minimum_bid * 3);
            (a.id, b.id)
        };
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = clan_a;
        state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap().clan_id = clan_b;

        state.sim.epoch_origin_ms = 1_700_000_000_000;
        let now_sec = state.epoch_now_ms() / 1000;
        let mut out = Vec::new();
        handle_bypass_clan_hall(
            &runtime,
            &mut state,
            1,
            &["clan-hall", "open", &def.id.to_string(), "7"],
            &mut out,
        );

        // Negative control: Lv1 clan cannot bid.
        out.clear();
        place_bid(&runtime, &mut state, 1, def.id, def.minimum_bid, now_sec, &mut out);
        assert!(runtime.store.lock().unwrap().clan_hall_bids(def.id).is_empty());

        // Raise clan_a to Lv2; positive control: bid accepted and Adena deducted.
        runtime.store.lock().unwrap().set_clan_level(clan_a, 2).unwrap();
        let bid_a = def.minimum_bid;
        out.clear();
        place_bid(&runtime, &mut state, 1, def.id, bid_a, now_sec, &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_hall_bids(def.id).len(), 1);
        assert_eq!(character_adena(&runtime.store.lock().unwrap(), leader_a), def.minimum_bid * 2);

        // Cancel bid refunds 90% and keeps 10% fee.
        out.clear();
        cancel_bid(&runtime, &mut state, 1, def.id, &mut out);
        let (expected_refund, _) = clan_hall_cancel_refund(bid_a);
        assert_eq!(
            character_adena(&runtime.store.lock().unwrap(), leader_a),
            def.minimum_bid * 2 + expected_refund
        );

        // Place competing bids; clan_b wins higher bid.
        place_bid(&runtime, &mut state, 1, def.id, def.minimum_bid, now_sec, &mut out);
        place_bid(&runtime, &mut state, 2, def.id, def.minimum_bid + 100, now_sec + 1, &mut out);

        // Bidding clan cannot dissolve.
        out.clear();
        super::super::clan::handle_bypass_clan(&runtime, &mut state, 2, &["clan", "dissolve"], &mut out);
        assert!(runtime.store.lock().unwrap().clan_by_id(clan_b).is_some());

        // Force auction expiry and tick settlement -> clan_b owns hall.
        let end_ms = {
            let mut st = runtime.store.lock().unwrap();
            let mut row = st.clan_hall_by_id(def.id).unwrap();
            row.auction_end_at = now_sec - 10;
            st.upsert_clan_hall(&row).unwrap();
            (now_sec + 5) * 1000
        };
        state.sim.next_clan_hall_tick_ms = 0;
        tick_clan_halls(&runtime.world_data, &runtime.store, &mut state, end_ms);
        {
            let st = runtime.store.lock().unwrap();
            assert_eq!(st.clan_hall_by_id(def.id).unwrap().owner_clan_id, clan_b);
            assert_eq!(clan_hall_restart_coords(&runtime.world_data, &st, clan_b), Some(def.spawn));
            assert_eq!(clan_hall_restart_coords(&runtime.world_data, &st, clan_a), None);
        }

        // Door toggle: non-owner rejected, owner allowed.
        toggle_door(&runtime, &mut state, 1, def.id, &mut out);
        assert!(!runtime.store.lock().unwrap().clan_hall_by_id(def.id).unwrap().door_open);
        toggle_door(&runtime, &mut state, 2, def.id, &mut out);
        assert!(runtime.store.lock().unwrap().clan_hall_by_id(def.id).unwrap().door_open);

        // Function set: without manager NPC rejected, with manager NPC allowed.
        set_function(&runtime, &mut state, 2, def.id, "hp", 80, now_sec + WEEK_SEC + 1, &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_hall_by_id(def.id).unwrap().hp_level, 0);
        state.sessions.get_mut(&2).unwrap().active_npc_talk = Some(super::super::npc_dialog::ActiveNpcTalk {
            self_id: def.manager_ids[0],
            object_id: 999,
            name: "Manager".to_string(),
            title: String::new(),
        });
        let valid_hp = l2_clan_core::clan_hall::clan_hall_grade_levels(def.grade, "hp")[0];
        set_function(&runtime, &mut state, 2, def.id, "hp", valid_hp, now_sec + WEEK_SEC + 1, &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_hall_by_id(def.id).unwrap().hp_level, 0);
        set_function(&runtime, &mut state, 2, def.id, "hp", valid_hp, now_sec + WEEK_SEC + 10, &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_hall_by_id(def.id).unwrap().hp_level, valid_hp);

        // Cancel sale triggers 7-day re-list lockout.
        list_for_sale(&runtime, &mut state, 2, def.id, def.minimum_bid, 7, now_sec, &mut out);
        cancel_sale(&runtime, &mut state, 2, def.id, now_sec, &mut out);
        list_for_sale(&runtime, &mut state, 2, def.id, def.minimum_bid, 7, now_sec + 100, &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_hall_by_id(def.id).unwrap().state, 0);

        // Rent failure past grace week repossesses hall and clears functions.
        {
            let mut st = runtime.store.lock().unwrap();
            let adena = character_adena(&st, leader_b);
            spend_character_adena(&mut st, leader_b, adena);
            let mut row = st.clan_hall_by_id(def.id).unwrap();
            row.rent_due_at = now_sec - WEEK_SEC * 2;
            st.upsert_clan_hall(&row).unwrap();
        }
        state.sim.next_clan_hall_tick_ms = 0;
        tick_clan_halls(&runtime.world_data, &runtime.store, &mut state, (now_sec + 10) * 1000);
        let after = runtime.store.lock().unwrap().clan_hall_by_id(def.id).unwrap();
        assert_eq!(after.owner_clan_id, 0);
        assert_eq!(after.hp_level, 0);
    }
}
