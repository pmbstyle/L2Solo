//! Player trade requests (`TradeRequest` 0x15 / `TradeDone` 0x17).
//!
//! Native player-to-player escrow is not implemented yet; invalid targets and
//! cancellations answer with the same packets as the JS server.

use l2_c4_protocol::game_responses::{encode_action_failed, encode_trade_done};

use super::*;

impl GameRuntime {
    pub(super) fn on_trade_request(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        target_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let fail = encode_action_failed();
        if target_id <= 0 {
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        // Without a live bot trade session the native server has no partner to
        // open an escrow window with, so every request is rejected cleanly.
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
    }

    pub(super) fn on_trade_done(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        response: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if response == 1 {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        }
        let done = encode_trade_done(false);
        queue_send(&mut state.sessions, conn_id, &done, outbound);
    }
}
