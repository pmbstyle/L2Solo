//! Conversation state is per world, not per bot. The clan index also
//! covers human-run clans which cannot be managed by the bot simulation.
use super::living_world::{BotState, LivingWorld};
use crate::game_server::{CHAT_CLAN, ConnPhase, OutboundCmd, WorldState, queue_send};
use l2_c4_protocol::game_responses::encode_speak;
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Chatter {
    voices: l2_bot_ai_core::dialogue_policy::VoiceEngine,
    events: clan::Events,
    public: public::Channels,
    next: i64,
    roster: HashMap<i64, Vec<i64>>,
    pub(super) market_owners: Vec<i64>,
    pub(super) buyers: l2_bot_economy_core::trade_chat::Demand,
}

impl Chatter {
    pub(super) fn membership(&mut self, id: i64, old: i64, new: i64) {
        if old == new {
            return;
        }
        if old > 0
            && let Some(row) = self.roster.get_mut(&old)
        {
            row.retain(|&member| member != id);
            if row.is_empty() {
                self.roster.remove(&old);
            }
        }
        if new > 0 {
            let members = self.roster.entry(new).or_default();
            if !members.contains(&id) {
                members.push(id);
            }
        }
    }
    pub(super) fn members(&self, clan: i64) -> &[i64] {
        self.roster.get(&clan).map_or(&[], Vec::as_slice)
    }
}

impl LivingWorld {
    pub(super) fn set_membership(&mut self, index: usize, clan: i64) {
        let b = &mut self.bots[index];
        if b.clan_id != clan {
            self.bot_visibility.remember_title(b.id, 0, "");
        }
        self.chatter.membership(b.id, b.clan_id, clan);
        b.clan_id = clan;
    }
}

pub(super) fn adventurer(b: &BotState) -> bool {
    b.account.starts_with("bot_")
        && !b.account.starts_with("bot_craft_")
        && !b.account.starts_with("bot_merchant_")
        && !["craftStationId", "stationTrader", "craftShop"]
            .iter()
            .any(|k| {
                b.extra_stats
                    .get(*k)
                    .is_some_and(|v| !v.is_null() && v.as_bool() != Some(false))
            })
}

pub(super) fn listener(state: &WorldState, cid: u64, clan: i64) -> bool {
    clan > 0
        && human(state, cid)
        && state.sessions[&cid]
            .actor
            .as_ref()
            .is_some_and(|a| a.clan_id == clan)
}

fn human(state: &WorldState, cid: u64) -> bool {
    state.sessions.get(&cid).is_some_and(|s| {
        s.phase == ConnPhase::InWorld
            && s.username
                .as_ref()
                .is_some_and(|n| !n.is_empty() && !n.starts_with("bot_"))
            && s.actor
                .as_ref()
                .is_some_and(|a| state.char_to_conn.get(&a.char_id) == Some(&cid))
    })
}

pub(super) fn speaker(state: &WorldState, b: &BotState, clan: i64) -> bool {
    b.clan_id == clan
        && !b.dead
        && b.hp > 0.
        && adventurer(b)
        && matches!(b.phase.as_str(), "hot" | "cold")
        && !state.char_to_conn.contains_key(&b.id)
}

/// Recheck both sides at delivery. A failed broadcast never falls back to
/// private messages, and no member is activated solely to speak.
pub(super) fn send(
    state: &mut WorldState,
    clan: i64,
    id: i64,
    lines: &[String],
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let l = &state.sim.living;
    let Some(&i) = l.by_id.get(&id) else {
        return false;
    };
    let b = &l.bots[i];
    if !speaker(state, b, clan) || lines.is_empty() {
        return false;
    }
    let audience: Vec<_> = state
        .char_to_conn
        .values()
        .copied()
        .filter(|&cid| listener(state, cid, clan))
        .collect();
    if audience.is_empty() {
        return false;
    }
    for line in lines {
        let msg = encode_speak(id as i32, CHAT_CLAN, &b.name, line);
        for &cid in &audience {
            queue_send(&mut state.sessions, cid, &msg, out);
        }
    }
    state.sim.living.work.clan_lines += lines.len() as u64;
    true
}

mod clan;
mod global;
mod local;
mod market;
pub(super) use local::Event;
mod public;
mod reactions;
mod voice;
pub(super) use voice::line as party_line;
pub(in crate::game_server) use clan::joined;

fn roll(seed: u64) -> f64 {
    (super::living_world::hash64(seed) >> 11) as f64 / (1u64 << 53) as f64
}

// Public chat cooldowns keep real-player time even when a local world is
// accelerated. Travel, effects and combat still use simulation time.
pub(super) fn clock(s: &WorldState) -> i64 {
    (s.now_ms() as f64 / s.wall_clock.scale()) as i64
}

pub(in crate::game_server) fn tick(
    world: &crate::game_server::LoadedWorldData,
    state: &mut WorldState,
    out: &mut Vec<OutboundCmd>,
) {
    let now = clock(state);
    let c = &mut state.sim.living.chatter;
    if now < c.next {
        return;
    }
    c.next = now.saturating_add(1_000);
    let mut channels = std::mem::take(&mut c.public);
    let mut events = std::mem::take(&mut c.events);
    channels.tick(world, state, now, out);
    state.sim.living.chatter.public = channels;
    events.tick(world, state, now, out);
    state.sim.living.chatter.events = events;
}

#[cfg(test)]
mod tests;
