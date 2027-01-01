//! Unsolicited public speech. Direct answers and combat orders never
//! compete for the idle chat budget. Nothing here promotes a cold actor.
use super::*;
use l2_bot_ai_core::dialogue_policy::ChatterBudgetEngine;
use l2_bot_ai_planning_core::dialogue_social_memory::ReactionsEngine;
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Channels {
    pub(super) budget: ChatterBudgetEngine,
    pub(super) scenes: ReactionsEngine,
    pub(super) global: global::Broadcast,
    pub(super) local: local::Neighborhood,
    pub(super) market: market::Ads,
    pub(super) revivals: Vec<i64>,
    pub(super) listening: bool,
    pub(super) private: VecDeque<(i64, i64)>,
}

impl Chatter {
    /// The cold resolver already visits these bots. Store only recent
    /// events with an audience, no history proportional to the world size.
    pub(in crate::game_server::bots) fn revived(&mut self, id: i64) {
        if self.public.listening && self.public.revivals.len() < 32 {
            self.public.revivals.push(id);
        }
    }
    pub(in crate::game_server::bots) fn addressed(&mut self, id: i64, now: i64) {
        let q = &mut self.public.private;
        if q.len() >= 128 {
            q.pop_front();
        }
        q.push_back((id, now.saturating_add(20_000)));
    }
}

pub(super) fn bot(s: &WorldState, id: i64) -> Option<&BotState> {
    let l = &s.sim.living;
    l.bots.get(*l.by_id.get(&id)?)
}

impl Channels {
    pub(super) fn tick(
        &mut self,
        world: &crate::game_server::LoadedWorldData,
        s: &mut WorldState,
        now: i64,
        out: &mut Vec<OutboundCmd>,
    ) {
        self.private.retain(|&(_, end)| end > now);
        self.listening = s.char_to_conn.values().any(|&cid| human(s, cid));
        let c = &s.sim.config.bot_population;
        self.scenes
            .prune(now as f64, self.listening && c.chat_reactions_enabled);
        let enabled = c.global_chat_enabled;
        self.neighborhood(world, s, now, out);
        if !self.listening || !enabled {
            self.scenes.clear_global();
        } else {
            self.shout(s, now, out);
        }
        self.revivals.clear();
        if self.listening && s.sim.config.bot_population.market_trade_chat_enabled {
            self.market.flush(world, s, now, out);
        }
    }

    pub(super) fn participant(&self, s: &WorldState, id: i64) -> bool {
        let Some(b) = bot(s, id) else { return false };
        let v = &s.sim.living.bot_visibility;
        if !speaker(s, b, b.clan_id)
            || b.name.is_empty()
            || b.observing_raid.is_some()
            || b.afk_shop.is_some()
            || b.merchant_title.is_some()
            || v.must_finish(id)
            || v.is_retaliating(id)
            || self.private.iter().any(|&(peer, _)| peer == id)
        {
            return false;
        }
        // Activity is authoritative here. The JS cold travel document can
        // still be present as a preserved extension from a previous save.
        match b.phase.as_str() {
            "cold" => matches!(b.activity.as_str(), "hunting" | "resting" | "grouped"),
            "hot" => {
                matches!(b.activity.as_str(), "hunting" | "resting" | "shopping")
                    && !s.sessions.values().any(|x| {
                        x.active_trade
                            .as_ref()
                            .is_some_and(|t| t.partner_char_id == id)
                    })
            }
            _ => false,
        }
    }
}

/// Iterate the connected humans, not the bot population. The audience for
/// local lines also needs the speaker in its current C4 known list.
pub(super) fn broadcast(
    s: &mut WorldState,
    id: i64,
    channel: i32,
    text: &str,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(b) = bot(s, id) else { return false };
    let line: String = text.chars().take(120).collect();
    if line.is_empty() {
        return false;
    }
    let packet = encode_speak(id as i32, channel, &b.name, &line);
    let mut sent = false;
    for &cid in s.char_to_conn.values() {
        if !human(s, cid)
            || (channel == crate::game_server::CHAT_ALL
                && !s.sessions[&cid].known_bots.contains(&id))
        {
            continue;
        }
        queue_send(&mut s.sessions, cid, &packet, out);
        sent = true;
    }
    if sent {
        let work = &mut s.sim.living.work;
        match channel {
            crate::game_server::CHAT_SHOUT => work.global_lines += 1,
            crate::game_server::CHAT_ALL => work.local_lines += 1,
            crate::game_server::CHAT_TRADE => work.trade_lines += 1,
            _ => (),
        }
    }
    sent
}
