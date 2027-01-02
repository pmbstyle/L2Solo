//! Player-to-player escrow trade (`TradeRequest` 0x15, `AddTradeItem` 0x16,
//! `TradeDone` 0x17, `AnswerTradeRequest` 0x44).
//!
//! C4 flow implemented here:
//! * `TradeRequest` -> range/busy/store checks -> `SendTradeRequest` (0x5e) to
//!   the target;
//! * `AnswerTradeRequest(1)` -> `TradeStart` (0x1e) for both with each side's
//!   tradable inventory; `AnswerTradeRequest(0/-1)` -> `TradeDone(0)` to the
//!   requester;
//! * `AddTradeItem` -> validates the offered stack, sends `TradeOwnAdd` (0x20) +
//!   `TradeUpdate` (0x74) to the owner and `TradeOtherAdd` (0x21) to the partner;
//!   duplicate object ids are rejected per the C4 `TradeList.addItem` reference;
//! * `TradeDone(1)` on both sides -> atomic SQLite settlement
//!   (`WorldStore::settle_player_trade`), refreshed `UserInfo`/`ItemsList`/load
//!   status and `TradeDone(1)` to both; any mismatch, range/store/death/logout
//!   cancellation, validation or storage failure rolls the trade back and sends
//!   `TradeDone(0)` to both.
//!
//! Open trades are runtime-only (C4 does not persist them); settled inventory
//! changes are durable, and a crash before commit loses nothing because the
//! whole swap is one `IMMEDIATE` SQLite transaction.

use std::collections::HashSet;

use l2_c4_protocol::economy_responses::{
    encode_trade_other_add, encode_trade_own_add, encode_trade_start, encode_trade_update,
    TRADE_ITEM_F64_STRIDE,
};
use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_console_text, encode_send_trade_request, encode_status_update,
    encode_trade_done, ConsoleParam,
};
use l2_items_core::eligibility::{
    is_tradeable_item as is_tradeable_item_core,
    MAX_TRADE_LINES,
};

use crate::data_loader::LoadedWorldData;
use crate::persistence::{
    CharacterRecord, ItemRecord, PlayerTradeFailure, PlayerTradeLineSpec,
};

use super::*;

#[cfg(feature = "bots")]
pub(super) mod companion;

/// C4 trade interaction range (3-D distance checked on request/confirm/cancel).
const TRADE_RANGE: f64 = 150.0;
/// C4 `REQUEST_TIMEOUT` (15 s) for an unanswered trade request.
const TRADE_REQUEST_TIMEOUT_MS: u64 = 15_000;
const SYSMSG_S1_S2: i32 = 614;

/// One pending trade request tracked on both sessions (incoming on the target,
/// outgoing on the requestor).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PendingTradeRequest {
    pub requestor_char_id: i64,
    pub target_char_id: i64,
    pub expires_ms: u64,
}

/// One item offered in an open trade.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TradeOfferLine {
    pub object_id: i64,
    pub self_id: u32,
    pub count: i64,
    pub enchant: i16,
}

/// Open escrow state attached to each participant's session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ActiveTrade {
    pub partner_char_id: i64,
    pub items: Vec<TradeOfferLine>,
    pub confirmed: bool,
}

#[inline]
fn now_ms(state: &WorldState) -> u64 {
    state.wall_clock.now_ms()
}

fn send_to_char(
    state: &mut WorldState,
    char_id: i64,
    payload: &[u8],
    outbound: &mut Vec<OutboundCmd>,
) {
    if let Some(&conn_id) = state.char_to_conn.get(&char_id) {
        queue_send(&mut state.sessions, conn_id, payload, outbound);
    }
}

fn send_action_failed(state: &mut WorldState, conn_id: u64, outbound: &mut Vec<OutboundCmd>) {
    let fail = encode_action_failed();
    queue_send(&mut state.sessions, conn_id, &fail, outbound);
}

fn send_system_text(
    state: &mut WorldState,
    char_id: i64,
    text: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(&conn_id) = state.char_to_conn.get(&char_id) else {
        return;
    };
    let pkt = encode_console_text(
        SYSMSG_S1_S2,
        &[ConsoleParam::Text(text), ConsoleParam::Text("")],
    );
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

fn in_world_conn(state: &WorldState, char_id: i64) -> Option<u64> {
    let &conn_id = state.char_to_conn.get(&char_id)?;
    let session = state.sessions.get(&conn_id)?;
    if session.phase != ConnPhase::InWorld {
        return None;
    }
    let actor = session.actor.as_ref()?;
    (actor.char_id == char_id).then_some(conn_id)
}

fn char_name(state: &WorldState, char_id: i64) -> String {
    in_world_conn(state, char_id)
        .and_then(|conn| state.sessions.get(&conn))
        .and_then(|s| s.actor.as_ref().map(|a| a.name.clone()))
        .unwrap_or_else(|| format!("character {char_id}"))
}

fn is_alive(state: &WorldState, char_id: i64) -> bool {
    state
        .hot_world
        .get_entity(char_id as u32)
        .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0)
}

fn in_trade_range(state: &WorldState, a_char: i64, b_char: i64) -> bool {
    let (Some(a), Some(b)) = (
        state.hot_world.get_entity(a_char as u32),
        state.hot_world.get_entity(b_char as u32),
    ) else {
        return false;
    };
    let dx = f64::from(a.x) - f64::from(b.x);
    let dy = f64::from(a.y) - f64::from(b.y);
    let dz = f64::from(a.z) - f64::from(b.z);
    let range = TRADE_RANGE;
    #[cfg(feature = "bots")]
    let range = if state.sim.living.by_id.contains_key(&a_char)
        || state.sim.living.by_id.contains_key(&b_char) { 1500. } else { range };
    (dx * dx + dy * dy + dz * dz) <= range * range
}

fn in_store_mode(state: &WorldState, conn_id: u64) -> bool {
    state.sessions.get(&conn_id).is_some_and(|session| {
        session.private_store.is_some()
            || session
                .actor
                .as_ref()
                .is_some_and(|actor| actor.private_store_type != 0)
    })
}

fn has_active_enchant(state: &WorldState, conn_id: u64) -> bool {
    state
        .sessions
        .get(&conn_id)
        .is_some_and(|session| session.active_enchant_item.is_some())
}

fn active_partner(state: &WorldState, conn_id: u64, char_id: i64) -> Option<i64> {
    state.sessions.get(&conn_id).and_then(|session| {
        let actor = session.actor.as_ref()?;
        if session.phase != ConnPhase::InWorld || actor.char_id != char_id {
            return None;
        }
        session.active_trade.as_ref().map(|t| t.partner_char_id)
    })
}

#[cfg(feature = "bots")]
pub(super) fn buff_customer_ready(state: &WorldState, conn: u64, player: i64) -> bool {
    in_world_conn(state, player) == Some(conn)
        && is_alive(state, player)
        && !in_store_mode(state, conn)
        && !has_active_enchant(state, conn)
        && !super::olympiad::is_olympiad_locked(state, player)
        && state
            .sessions
            .get(&conn)
            .is_some_and(|s| !super::party::has_pending_transaction(s, now_ms(state)))
}

#[cfg(feature = "bots")]
pub(super) fn offer_buffs(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn: u64,
    offer: super::bots::buff_service::Quote,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if !buff_customer_ready(state, conn, offer.player) {
        return false;
    }
    let Ok(store) = runtime.store.lock() else {
        return false;
    };
    let Ok(items) = store.load_items(offer.player) else {
        return false;
    };
    drop(store);
    // No other item may be accepted by a service order.
    let mut lines = Vec::new();
    for it in items
        .iter()
        .filter(|it| it.self_id == 57 && is_tradeable_item(&runtime.world_data, it))
    {
        lines.extend_from_slice(&trade_item_row(it, it.amount));
    }
    let req = encode_trade_start(offer.seller as i32, &lines);
    let Some(session) = state.sessions.get_mut(&conn) else {
        return false;
    };
    session.active_trade = Some(ActiveTrade {
        partner_char_id: offer.seller,
        ..Default::default()
    });
    session.buff_offer = Some(Box::new(offer));
    queue_send(&mut state.sessions, conn, &req, outbound);
    true
}

fn bot_trade_live(state: &WorldState, conn: u64, player: i64, bot: i64) -> bool {
    if active_partner(state, conn, player) != Some(bot)
        || !super::bots::is_bot_trade_eligible(state, conn, bot)
        || !is_alive(state, player)
        || in_store_mode(state, conn)
        || has_active_enchant(state, conn)
        || super::olympiad::is_olympiad_locked(state, player)
    {
        return false;
    }
    #[cfg(feature = "bots")]
    if let Some(offer) = state.sessions[&conn].buff_offer.as_deref() {
        return offer.player == player && offer.seller == bot && offer.live(state, conn);
    }
    #[cfg(feature = "bots")]
    if !state.sessions[&conn].companion_offer.as_deref().is_some_and(|o| o.live(state, conn, player, bot)) {
        return false;
    }
    in_trade_range(state, player, bot)
}

/// Both sides still have a matching open trade, are alive, not in a store or
/// enchant, and remain within C4 trade range.
fn trade_pair_live(state: &WorldState, a_char: i64, b_char: i64) -> bool {
    if a_char == b_char {
        return false;
    }
    let (a_conn, b_conn) = match (in_world_conn(state, a_char), in_world_conn(state, b_char)) {
        (Some(a), Some(b)) => (a, b),
        (Some(conn), None) => return bot_trade_live(state, conn, a_char, b_char),
        (None, Some(conn)) => return bot_trade_live(state, conn, b_char, a_char),
        (None, None) => return false,
    };
    if active_partner(state, a_conn, a_char) != Some(b_char)
        || active_partner(state, b_conn, b_char) != Some(a_char)
    {
        return false;
    }
    is_alive(state, a_char)
        && is_alive(state, b_char)
        && !in_store_mode(state, a_conn)
        && !in_store_mode(state, b_conn)
        && !has_active_enchant(state, a_conn)
        && !has_active_enchant(state, b_conn)
        && in_trade_range(state, a_char, b_char)
}

fn clear_active_trade(state: &mut WorldState, char_id: i64) {
    if let Some(conn_id) = in_world_conn(state, char_id) {
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.active_trade = None;
            #[cfg(feature = "bots")]
            { session.companion_offer = None; }
            #[cfg(feature = "bots")]
            if let Some(offer) = session.buff_offer.take() {
                state.sim.living.services.release(offer.seller);
            }
        }
    }
}

/// Cancels an open trade on both sides and clears their escrow state.
fn cancel_trade_pair(
    state: &mut WorldState,
    a_char: i64,
    b_char: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    clear_active_trade(state, a_char);
    clear_active_trade(state, b_char);
    let pkt = encode_trade_done(false);
    send_to_char(state, a_char, &pkt, outbound);
    send_to_char(state, b_char, &pkt, outbound);
}

/// Cancels any active P2P trade involving `char_id` (e.g. before a forced teleport).
pub(super) fn cancel_active_trade_for_char(
    state: &mut WorldState,
    char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    #[cfg(feature = "bots")]
    state.sim.living.services.cancel_for(char_id);
    let partner = in_world_conn(state, char_id)
        .and_then(|conn_id| state.sessions.get(&conn_id))
        .and_then(|s| s.active_trade.as_ref())
        .map(|t| t.partner_char_id);
    if let Some(partner_char) = partner {
        cancel_trade_pair(state, char_id, partner_char, outbound);
    }
}

fn clear_trade_requests_for_char(state: &mut WorldState, char_id: i64) {
    let conns: Vec<u64> = state.sessions.keys().copied().collect();
    for conn_id in conns {
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            if matches!(session.pending_trade_request, Some(req) if req.requestor_char_id == char_id || req.target_char_id == char_id)
            {
                session.pending_trade_request = None;
            }
            if matches!(session.outgoing_trade_request, Some(req) if req.requestor_char_id == char_id || req.target_char_id == char_id)
            {
                session.outgoing_trade_request = None;
            }
        }
    }
}

/// Logout/disconnect cleanup: cancels an open trade for both sides and clears
/// pending trade requests. Called from `despawn_session_actor` before the actor
/// is removed.
pub(super) fn on_session_removed(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let (char_id, partner) = match state.sessions.get(&conn_id) {
        Some(session) => (
            session.actor.as_ref().map(|a| a.char_id).or_else(|| {
                state
                    .char_to_conn
                    .iter()
                    .find_map(|(&char_id, &c)| (c == conn_id).then_some(char_id))
            }),
            session.active_trade.as_ref().map(|t| t.partner_char_id),
        ),
        None => return,
    };
    if let Some(char_id) = char_id {
        clear_trade_requests_for_char(state, char_id);
        #[cfg(feature = "bots")]
        state.sim.living.services.cancel_for(char_id);
        if let Some(partner) = partner {
            // Cancel without needing the leaving session's in-world state.
            if let Some(partner_conn) = in_world_conn(state, partner) {
                if let Some(session) = state.sessions.get_mut(&partner_conn) {
                    session.active_trade = None;
                }
            }
            let pkt = encode_trade_done(false);
            send_to_char(state, partner, &pkt, outbound);
            clear_active_trade(state, char_id);
        }
    }
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.pending_trade_request = None;
        session.outgoing_trade_request = None;
        session.active_trade = None;
        #[cfg(feature = "bots")]
        { session.companion_offer = None; }
        #[cfg(feature = "bots")]
        if let Some(offer) = session.buff_offer.take() {
            state.sim.living.services.release(offer.seller);
        }
    }
}

/// C4 item tradeability: inventory item, not equipped, not a quest/pet-collar,
/// not a restricted beginner shot / regalia / ambition seal, positive amount.
fn is_tradeable_item(world_data: &LoadedWorldData, item: &ItemRecord) -> bool {
    let kind = world_data
        .static_world
        .get_item_meta(item.self_id)
        .map(|meta| meta.kind.as_str());
    is_tradeable_item_core(
        item.self_id,
        item.amount,
        item.equipped,
        i32::from(item.class2),
        kind,
        false,
    )
}

fn is_stackable_item(world_data: &LoadedWorldData, self_id: u32) -> bool {
    world_data
        .item_wire
        .get(&self_id)
        .is_some_and(|wire| wire.stackable)
}

/// One C4 trade item row (`TradeItemLine` stride 7):
/// `[class1, object_id, self_id, amount, class2, body_part, enchant]`.
fn trade_item_row(item: &ItemRecord, amount: i64) -> [f64; TRADE_ITEM_F64_STRIDE] {
    [
        f64::from(item.class1),
        item.id as f64,
        f64::from(item.self_id),
        amount as f64,
        f64::from(item.class2),
        super::packets::item_body_part(item),
        f64::from(item.enchant),
    ]
}

/// C4 `TradeStart` inventory rows: every tradable item the owner can offer.
fn trade_start_rows(world_data: &LoadedWorldData, ch: &CharacterRecord) -> Vec<f64> {
    let mut items: Vec<&ItemRecord> = ch
        .items
        .iter()
        .filter(|item| is_tradeable_item(world_data, item))
        .collect();
    items.sort_by_key(|item| (item.self_id, item.id));
    let mut rows = Vec::with_capacity(items.len() * TRADE_ITEM_F64_STRIDE);
    for item in items {
        rows.extend_from_slice(&trade_item_row(item, item.amount));
    }
    rows
}

/// C4 `TradeUpdate` rows for the owner's offered items: each row carries the
/// remaining inventory count (`kind` 3 for a stackable remainder, else 2).
///
/// The C4 reference (`L2JLisvus TradeUpdate.writeImpl`) writes `count =`
/// `tradeList.items.length` followed by one row per offered item; aCis/Interlude
/// instead writes `count = 1` with only the just-added row. Both are accepted by
/// a count-looping client; this server follows the C4 protocol 656 layout and
/// emits the full offered list on every `TradeOwnAdd` + `TradeUpdate` pair.
fn trade_update_rows(
    world_data: &LoadedWorldData,
    ch: &CharacterRecord,
    trade: &ActiveTrade,
) -> Vec<f64> {
    const STRIDE: usize = 8;
    let mut rows = Vec::with_capacity(trade.items.len() * STRIDE);
    for line in &trade.items {
        let Some(item) = ch.items.iter().find(|item| item.id == line.object_id) else {
            continue;
        };
        let stackable = is_stackable_item(world_data, item.self_id);
        let remaining = item.amount.saturating_sub(line.count).max(0);
        let (kind, available) = if remaining > 0 {
            (if stackable { 3.0 } else { 2.0 }, remaining)
        } else {
            (2.0, 1)
        };
        rows.push(kind);
        rows.extend_from_slice(&trade_item_row(item, available));
    }
    rows
}

fn failure_text(failure: PlayerTradeFailure) -> &'static str {
    match failure {
        PlayerTradeFailure::WeightLimit => "Weight limit exceeded.",
        PlayerTradeFailure::SlotsFull => "Inventory is full.",
        PlayerTradeFailure::StackOverflow => "Item stack limit exceeded.",
        PlayerTradeFailure::ItemChanged => "The trade could not be completed: items changed.",
        PlayerTradeFailure::InvalidTrade => "The trade could not be completed.",
        PlayerTradeFailure::Storage => "The trade could not be completed.",
    }
}

/// Refreshes `UserInfo`/`ItemsList`/load status for one trade participant after
/// settlement so weight, stats and inventory match the new items.
fn refresh_after_trade(
    runtime: &GameRuntime,
    state: &mut WorldState,
    char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(conn_id) = in_world_conn(state, char_id) else {
        return;
    };
    if let Some((ch, view)) = super::items::refresh_actor_equipment_and_stats(
        &runtime.world_data,
        &runtime.store,
        state,
        conn_id,
        true,
        false,
        true,
        outbound,
    ) {
        // C4 sends StatusUpdate(CUR_LOAD = 0x0e) after the inventory update.
        let pkt = encode_status_update(ch.id as i32, &[0x0e], &[view.cur_load]);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }
}

fn trade_specs(
    world_data: &LoadedWorldData,
    trade: &ActiveTrade,
) -> Vec<PlayerTradeLineSpec> {
    trade
        .items
        .iter()
        .map(|line| PlayerTradeLineSpec {
            object_id: line.object_id,
            self_id: line.self_id,
            amount: line.count,
            expected_enchant: line.enchant,
            stackable: is_stackable_item(world_data, line.self_id),
        })
        .collect()
}

/// Periodic trade sweep: expire unanswered trade requests and cancel open
/// trades whose partner vanished, died, entered a store, or moved out of range.
pub(super) fn tick_trades(state: &mut WorldState, now: u64, outbound: &mut Vec<OutboundCmd>) {
    let conns: Vec<u64> = state.sessions.keys().copied().collect();
    for conn_id in conns {
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            if session.pending_trade_request.is_some_and(|req| req.expires_ms <= now) {
                session.pending_trade_request = None;
            }
            if session.outgoing_trade_request.is_some_and(|req| req.expires_ms <= now) {
                session.outgoing_trade_request = None;
            }
        }
    }
    let mut pairs: Vec<(i64, i64)> = Vec::new();
    let mut seen: HashSet<(i64, i64)> = HashSet::new();
    for session in state.sessions.values() {
        if session.phase != ConnPhase::InWorld {
            continue;
        }
        let Some(actor) = session.actor.as_ref() else {
            continue;
        };
        let Some(trade) = session.active_trade.as_ref() else {
            continue;
        };
        let key = (
            actor.char_id.min(trade.partner_char_id),
            actor.char_id.max(trade.partner_char_id),
        );
        if seen.insert(key) {
            pairs.push((actor.char_id, trade.partner_char_id));
        }
    }
    for (a, b) in pairs {
        if !trade_pair_live(state, a, b) {
            cancel_trade_pair(state, a, b, outbound);
        }
    }
}

impl GameRuntime {
    /// Handles `TradeRequest` (`0x15`): validates the target and opens a
    /// pending trade request (`SendTradeRequest` 0x5e to the target).
    pub(super) fn on_trade_request(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        target_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let now = now_ms(state);
        let Some(requester_char) = state.sessions.get(&conn_id).and_then(|session| {
            if session.phase != ConnPhase::InWorld {
                return None;
            }
            session.actor.as_ref().map(|actor| actor.char_id)
        }) else {
            return;
        };
        let target_char = i64::from(target_id);
        let fail = |state: &mut WorldState, outbound: &mut Vec<OutboundCmd>| {
            send_action_failed(state, conn_id, outbound);
        };
        if target_char <= 0 || target_char == requester_char {
            fail(state, outbound);
            return;
        }
        let Some(target_conn) = in_world_conn(state, target_char) else {
            // A negotiated purchase must open on the frozen terms. A
            // generic incoming trade would instead be an unpriced gift.
            #[cfg(feature = "bots")]
            if state.sessions[&conn_id].bot_dialogue.reserved(super::bots::companions::gifts::now(state)) == Some(target_char) {
                fail(state,outbound);
                return;
            }
            // Player-to-bot gift/supply trade: open immediately for eligible visible hot bots.
            if !super::bots::is_bot_trade_eligible(state, conn_id, target_char)
                || state.sessions.get(&conn_id).is_some_and(|session| {
                    session.active_trade.is_some()
                        || super::party::has_pending_transaction(session, now)
                })
                || !is_alive(state, requester_char)
                || in_store_mode(state, conn_id)
                || has_active_enchant(state, conn_id)
                || super::olympiad::is_olympiad_locked(state, requester_char)
                || !in_trade_range(state, requester_char, target_char)
            {
                fail(state, outbound);
                return;
            }
            let req_ch = {
                let Ok(store) = self.store.lock() else {
                    fail(state, outbound);
                    return;
                };
                store.character_by_id(requester_char)
            };
            let Some(req_ch) = req_ch else {
                fail(state, outbound);
                return;
            };
            #[cfg(feature = "bots")]
            let started = super::bots::companions::gifts::now(state);
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                #[cfg(feature = "bots")]
                {
                    session.companion_offer = Some(Box::new(companion::Offer::incoming(
                        requester_char, target_char, started,
                    )));
                }
                session.active_trade = Some(ActiveTrade {
                    partner_char_id: target_char,
                    items: Vec::new(),
                    confirmed: false,
                });
            }
            let req_rows = trade_start_rows(&self.world_data, &req_ch);
            let req_pkt = encode_trade_start(target_char as i32, &req_rows);
            queue_send(&mut state.sessions, conn_id, &req_pkt, outbound);
            return;
        };
        // Neither side may have pending party/trade transactions or an open trade.
        let requester_busy = state.sessions.get(&conn_id).is_some_and(|session| {
            !session.known_actors.contains(&target_char)
                || session.active_trade.is_some()
                || super::party::has_pending_transaction(session, now)
        });
        let target_busy = state.sessions.get(&target_conn).is_some_and(|session| {
            session.active_trade.is_some()
                || super::party::has_pending_transaction(session, now)
                || super::interaction::is_blocked_from(session, requester_char)
        });
        if requester_busy
            || target_busy
            || !is_alive(state, requester_char)
            || !is_alive(state, target_char)
            || in_store_mode(state, conn_id)
            || in_store_mode(state, target_conn)
            || has_active_enchant(state, conn_id)
            || has_active_enchant(state, target_conn)
            || super::olympiad::is_olympiad_locked(state, requester_char)
            || super::olympiad::is_olympiad_locked(state, target_char)
            || !in_trade_range(state, requester_char, target_char)
        {
            fail(state, outbound);
            return;
        }
        let pending = PendingTradeRequest {
            requestor_char_id: requester_char,
            target_char_id: target_char,
            expires_ms: now.saturating_add(TRADE_REQUEST_TIMEOUT_MS),
        };
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.outgoing_trade_request = Some(pending);
        }
        if let Some(session) = state.sessions.get_mut(&target_conn) {
            session.pending_trade_request = Some(pending);
        }
        let pkt = encode_send_trade_request(requester_char as i32);
        queue_send(&mut state.sessions, target_conn, &pkt, outbound);
    }

    /// Handles `AnswerTradeRequest` (`0x44`): accept opens the C4 trade window
    /// on both sides (`TradeStart` 0x1e); decline cancels the request.
    pub(super) fn on_answer_trade_request(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        response: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let now = now_ms(state);
        let (responder_char, pending) = {
            let Some(session) = state.sessions.get_mut(&conn_id) else {
                return;
            };
            if session.phase != ConnPhase::InWorld {
                return;
            }
            let Some(actor) = session.actor.as_ref() else {
                return;
            };
            (actor.char_id, session.pending_trade_request.take())
        };
        let Some(pending) = pending else {
            // C4 answers an answer without a pending request with TradeDone(0).
            let pkt = encode_trade_done(false);
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            return;
        };
        let Some(requester_conn) = in_world_conn(state, pending.requestor_char_id) else {
            let pkt = encode_trade_done(false);
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            return;
        };
        if let Some(session) = state.sessions.get_mut(&requester_conn) {
            if session
                .outgoing_trade_request
                .is_some_and(|req| req.target_char_id == responder_char)
            {
                session.outgoing_trade_request = None;
            }
        }
        if pending.target_char_id != responder_char || pending.expires_ms <= now {
            let pkt = encode_trade_done(false);
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            return;
        }
        if response != 1 {
            // The inviter's waiting state is cleared; no trade window opens.
            let pkt = encode_trade_done(false);
            queue_send(&mut state.sessions, requester_conn, &pkt, outbound);
            return;
        }
        let requestor_char = pending.requestor_char_id;
        let live = state.sessions.get(&requester_conn).is_some_and(|session| {
            session.phase == ConnPhase::InWorld
                && session
                    .actor
                    .as_ref()
                    .is_some_and(|a| a.char_id == requestor_char)
                && session.known_actors.contains(&responder_char)
                && session.active_trade.is_none()
        }) && state.sessions.get(&conn_id).is_some_and(|session| {
            session.active_trade.is_none()
                && session.actor.as_ref().is_some_and(|a| a.char_id == responder_char)
        }) && is_alive(state, requestor_char)
            && is_alive(state, responder_char)
            && !in_store_mode(state, requester_conn)
            && !in_store_mode(state, conn_id)
            && !has_active_enchant(state, requester_conn)
            && !has_active_enchant(state, conn_id)
            && in_trade_range(state, requestor_char, responder_char);
        if !live {
            let pkt = encode_trade_done(false);
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            queue_send(&mut state.sessions, requester_conn, &pkt, outbound);
            return;
        }
        let trade_state = |partner_char_id: i64| ActiveTrade {
            partner_char_id,
            items: Vec::new(),
            confirmed: false,
        };
        if let Some(session) = state.sessions.get_mut(&requester_conn) {
            session.active_trade = Some(trade_state(responder_char));
        }
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.active_trade = Some(trade_state(requestor_char));
        }
        let (req_ch, resp_ch) = {
            let Ok(store) = self.store.lock() else {
                cancel_trade_pair(state, requestor_char, responder_char, outbound);
                return;
            };
            (
                store.character_by_id(requestor_char),
                store.character_by_id(responder_char),
            )
        };
        let (Some(req_ch), Some(resp_ch)) = (req_ch, resp_ch) else {
            cancel_trade_pair(state, requestor_char, responder_char, outbound);
            return;
        };
        let req_rows = trade_start_rows(&self.world_data, &req_ch);
        let resp_rows = trade_start_rows(&self.world_data, &resp_ch);
        let req_pkt = encode_trade_start(responder_char as i32, &req_rows);
        let resp_pkt = encode_trade_start(requestor_char as i32, &resp_rows);
        queue_send(&mut state.sessions, requester_conn, &req_pkt, outbound);
        queue_send(&mut state.sessions, conn_id, &resp_pkt, outbound);
    }

    /// Handles `AddTradeItem` (`0x16`): validates and reserves an offered item
    /// in the escrow list; `TradeOwnAdd` + `TradeUpdate` to the owner and
    /// `TradeOtherAdd` to the partner.
    pub(super) fn on_add_trade_item(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        _trade_id: i32,
        object_id: i32,
        count: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, trade)) = state.sessions.get(&conn_id).and_then(|session| {
            if session.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = session.actor.as_ref()?;
            Some((actor.char_id, session.active_trade.clone()?))
        }) else {
            send_action_failed(state, conn_id, outbound);
            return;
        };
        let partner_char = trade.partner_char_id;
        #[cfg(feature = "bots")]
        if (state.sessions[&conn_id].buff_offer.is_some() || state.sessions[&conn_id].companion_offer.is_some())
            && !trade_pair_live(state, char_id, partner_char)
        {
            cancel_trade_pair(state, char_id, partner_char, outbound);
            return;
        }
        let is_bot_partner = in_world_conn(state, partner_char).is_none()
            && super::bots::is_bot_trade_eligible(state, conn_id, partner_char);
        let partner_conn_opt = in_world_conn(state, partner_char);
        if !is_bot_partner {
            let Some(partner_conn) = partner_conn_opt else {
                cancel_trade_pair(state, char_id, partner_char, outbound);
                send_action_failed(state, conn_id, outbound);
                return;
            };
            let partner_trade = state.sessions.get(&partner_conn).and_then(|session| {
                session
                    .active_trade
                    .clone()
                    .filter(|t| t.partner_char_id == char_id)
            });
            let Some(partner_trade) = partner_trade else {
                cancel_trade_pair(state, char_id, partner_char, outbound);
                send_action_failed(state, conn_id, outbound);
                return;
            };
            if partner_trade.confirmed {
                send_action_failed(state, conn_id, outbound);
                return;
            }
        }
        // Once either side confirmed, the offer list is locked (C4 system message 122).
        if trade.confirmed {
            send_action_failed(state, conn_id, outbound);
            return;
        }
        if object_id <= 0 || count <= 0 || trade.items.len() >= MAX_TRADE_LINES {
            send_action_failed(state, conn_id, outbound);
            return;
        }
        let object_id = i64::from(object_id);
        let count = i64::from(count);
        let (ch, pet_locked) = {
            let Ok(store) = self.store.lock() else {
                send_action_failed(state, conn_id, outbound);
                return;
            };
            let locked = super::summon::is_pet_control_item_locked(state, &store, char_id, object_id);
            match store.character_by_id(char_id) {
                Some(ch) => (ch, locked),
                None => {
                    send_action_failed(state, conn_id, outbound);
                    return;
                }
            }
        };
        let Some(item) = ch.items.iter().find(|item| item.id == object_id) else {
            send_action_failed(state, conn_id, outbound);
            return;
        };
        #[cfg(feature = "bots")]
        if let Some(price) = state.sessions[&conn_id].buff_offer.as_deref().map(|o|o.price)
            .or_else(||state.sessions[&conn_id].companion_offer.as_deref().and_then(|o|o.price()))
            && (item.self_id != 57 || count != price || !trade.items.is_empty()) {
            send_action_failed(state, conn_id, outbound);
            return;
        }
        if !is_tradeable_item(&self.world_data, item)
            || pet_locked
            || super::olympiad::is_hero_weapon_untradeable(item.self_id)
            || super::olympiad::is_hero_circlet(item.self_id)
            || super::olympiad::is_noblesse_tiara(item.self_id)
        {
            send_action_failed(state, conn_id, outbound);
            return;
        }
        // Only the bot protocol accumulates the caller's repeated additions.
        // Direct player trades still reject duplicate objects.
        let previous = trade.items.iter().position(|l| l.object_id == object_id);
        if previous.is_some() && !is_bot_partner {
            send_action_failed(state, conn_id, outbound);
            return;
        }
        #[cfg(feature = "bots")]
        let count = if state.sessions[&conn_id].companion_offer.is_some() {
            let total = previous.map_or(count, |i| trade.items[i].count.saturating_add(count));
            if previous.is_none() && trade.items.len() >= companion::LINES
                || previous.is_some_and(|i| trade.items[i].self_id != item.self_id || trade.items[i].enchant != item.enchant)
                || item.self_id != 57 && total > companion::MAX_COUNT
                || item.self_id == 57 && (total > i64::from(i32::MAX) || item.amount - total < crate::persistence::COMPANION_TRADE_RESERVE)
            {
                send_action_failed(state, conn_id, outbound);
                return;
            }
            total
        } else { count };
        let stackable = is_stackable_item(&self.world_data, item.self_id);
        if !stackable && count != 1 {
            send_action_failed(state, conn_id, outbound);
            return;
        }
        if count > item.amount {
            send_action_failed(state, conn_id, outbound);
            return;
        }
        let line = TradeOfferLine {
            object_id,
            self_id: item.self_id,
            count,
            enchant: item.enchant,
        };
        let row = trade_item_row(item, count);
        let mut updated = trade.clone();
        if let Some(i) = previous {
            updated.items[i] = line;
        } else {
            updated.items.push(line);
        }
        // Commit the reservation to the session before queueing packets.
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.active_trade = Some(updated.clone());
        }
        let update_rows = trade_update_rows(&self.world_data, &ch, &updated);
        let own_pkt = encode_trade_own_add(&row);
        let update_pkt = encode_trade_update(&update_rows);
        let other_pkt = encode_trade_other_add(&row);
        queue_send(&mut state.sessions, conn_id, &own_pkt, outbound);
        queue_send(&mut state.sessions, conn_id, &update_pkt, outbound);
        if let Some(partner_conn) = partner_conn_opt {
            queue_send(&mut state.sessions, partner_conn, &other_pkt, outbound);
        }
    }

    /// Handles `TradeDone` (`0x17`): `1` confirms (settles when both confirmed),
    /// anything else cancels the trade for both sides.
    pub(super) fn on_trade_done(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        response: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, active)) = state.sessions.get(&conn_id).and_then(|session| {
            if session.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = session.actor.as_ref()?;
            Some((actor.char_id, session.active_trade.clone()?))
        }) else {
            // C4 ignores TradeDone without an active trade list.
            return;
        };
        let partner_char = active.partner_char_id;
        if response != 1 {
            cancel_trade_pair(state, char_id, partner_char, outbound);
            return;
        }
        // Idempotent double-confirm: the second one already settled/cancelled.
        if active.confirmed {
            return;
        }
        #[cfg(feature = "bots")]
        if let Some(offer) = state.sessions[&conn_id].buff_offer.as_deref() {
            // Handle this before the general bot gift path, even when the
            // reservation has expired or the bot disappeared mid-trade.
            let ok = trade_pair_live(state, char_id, partner_char)
                && offer.matches_payment(&active.items)
                && offer.unchanged(&self.world_data, state, conn_id);
            if !ok {
                cancel_trade_pair(state, char_id, partner_char, outbound);
                return;
            }
            let session = state
                .sessions
                .get_mut(&conn_id)
                .expect("active connection has a session");
            let order = session
                .buff_offer
                .take()
                .expect("accepted offer is pending");
            session.active_trade = None;
            let done = encode_trade_done(true);
            queue_send(&mut state.sessions, conn_id, &done, outbound);
            state.sim.living.services.confirm(*order, conn_id, Some(active.items[0].object_id));
            return;
        }
        let Some(partner_conn) = in_world_conn(state, partner_char) else {
            if !trade_pair_live(state, char_id, partner_char) {
                cancel_trade_pair(state, char_id, partner_char, outbound);
                return;
            }
            #[cfg(feature = "bots")]
            let outcome = companion::settle(self, state, conn_id, char_id, &active);
            #[cfg(not(feature = "bots"))]
            let outcome: Result<(), PlayerTradeFailure> = Err(PlayerTradeFailure::InvalidTrade);
            match outcome {
                Ok(()) => {
                    clear_active_trade(state, char_id);
                    refresh_after_trade(self, state, char_id, outbound);
                    let done = encode_trade_done(true);
                    send_to_char(state, char_id, &done, outbound);
                    let player_name = char_name(state, char_id);
                    let tell = l2_c4_protocol::game_responses::encode_speak(
                        partner_char as i32,
                        CHAT_TELL,
                        &format!("->{player_name}"),
                        "Thanks for the trade!",
                    );
                    send_to_char(state, char_id, &tell, outbound);
                }
                Err(failure) => {
                    send_system_text(state, char_id, failure_text(failure), outbound);
                    cancel_trade_pair(state, char_id, partner_char, outbound);
                }
            }
            return;
        };
        let Some(partner_trade) = state.sessions.get(&partner_conn).and_then(|session| {
            session
                .active_trade
                .clone()
                .filter(|t| t.partner_char_id == char_id)
        }) else {
            cancel_trade_pair(state, char_id, partner_char, outbound);
            return;
        };
        if !trade_pair_live(state, char_id, partner_char) {
            cancel_trade_pair(state, char_id, partner_char, outbound);
            return;
        }
        if !partner_trade.confirmed {
            // First confirmation: mark it and notify the partner (C4 onTradeConfirm).
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                if let Some(trade) = session.active_trade.as_mut() {
                    trade.confirmed = true;
                }
            }
            let text = format!("{} confirmed the trade.", char_name(state, char_id));
            send_system_text(state, partner_char, &text, outbound);
            return;
        }
        // Reject settlement if either side summoned a pet whose control item is offered.
        let own_has_summoned = active
            .items
            .iter()
            .any(|l| super::summon::is_summoned_pet_control_item(state, char_id, l.object_id));
        let partner_has_summoned = partner_trade.items.iter().any(|l| {
            super::summon::is_summoned_pet_control_item(state, partner_char, l.object_id)
        });
        let own_has_hero_weapon = active.items.iter().any(|l| {
            super::olympiad::is_hero_weapon_untradeable(l.self_id)
                || super::olympiad::is_hero_circlet(l.self_id)
                || super::olympiad::is_noblesse_tiara(l.self_id)
        });
        let partner_has_hero_weapon = partner_trade.items.iter().any(|l| {
            super::olympiad::is_hero_weapon_untradeable(l.self_id)
                || super::olympiad::is_hero_circlet(l.self_id)
                || super::olympiad::is_noblesse_tiara(l.self_id)
        });
        if own_has_summoned
            || partner_has_summoned
            || own_has_hero_weapon
            || partner_has_hero_weapon
        {
            cancel_trade_pair(state, char_id, partner_char, outbound);
            return;
        }
        // Both sides confirmed: settle atomically.
        let own_specs = trade_specs(&self.world_data, &active);
        let partner_specs = trade_specs(&self.world_data, &partner_trade);
        let (own_max_load, partner_max_load) = (
            state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.actor.as_ref().map(|a| a.max_load))
                .unwrap_or(0.0),
            state
                .sessions
                .get(&partner_conn)
                .and_then(|s| s.actor.as_ref().map(|a| a.max_load))
                .unwrap_or(0.0),
        );
        let outcome = {
            let Ok(mut store) = self.store.lock() else {
                cancel_trade_pair(state, char_id, partner_char, outbound);
                return;
            };
            let own_dead_or_summoned = active.items.iter().any(|l| {
                super::summon::is_pet_control_item_locked(state, &store, char_id, l.object_id)
            });
            let partner_dead_or_summoned = partner_trade.items.iter().any(|l| {
                super::summon::is_pet_control_item_locked(state, &store, partner_char, l.object_id)
            });
            if own_dead_or_summoned || partner_dead_or_summoned {
                drop(store);
                cancel_trade_pair(state, char_id, partner_char, outbound);
                return;
            }
            store.settle_player_trade(
                char_id,
                partner_char,
                &own_specs,
                &partner_specs,
                own_max_load,
                partner_max_load,
            )
        };
        match outcome {
            Ok(()) => {
                clear_active_trade(state, char_id);
                clear_active_trade(state, partner_char);
                refresh_after_trade(self, state, char_id, outbound);
                refresh_after_trade(self, state, partner_char, outbound);
                let done = encode_trade_done(true);
                send_to_char(state, char_id, &done, outbound);
                send_to_char(state, partner_char, &done, outbound);
            }
            Err(failure) => {
                let text = failure_text(failure);
                send_system_text(state, char_id, text, outbound);
                send_system_text(state, partner_char, text, outbound);
                cancel_trade_pair(state, char_id, partner_char, outbound);
            }
        }
    }
}
