//! BotGlobalChat. The cost of an open channel is capped per wall second,
//! even with thousands of eligible cold speakers.
use super::{
    public::{Channels, bot, broadcast},
    *,
};
use crate::game_server::CHAT_SHOUT;
use l2_bot_ai_core::dialogue_policy as js;
use l2_bot_ai_planning_core::dialogue_social_memory::ReactionScene;
use std::collections::VecDeque;

const SPEAKER: i64 = 600_000;
const DEATH: i64 = 900_000;
const TOPICS: [&str; 4] = ["break", "roads", "patience", "company"];
const PROBES: usize = 24;

#[derive(Default)]
pub(super) struct Broadcast {
    pub(super) next: i64,
    cursor: usize,
    recent: VecDeque<(i64, &'static str, i64)>,
    last: HashMap<&'static str, String>,
}

impl Broadcast {
    fn remember(&mut self, id: i64, topic: &'static str, now: i64) {
        if self.recent.len() >= 128 {
            self.recent.pop_front();
        }
        self.recent.push_back((id, topic, now));
    }
    fn probe(&mut self, s: &WorldState) -> i64 {
        let bots = &s.sim.living.bots;
        let i = self.cursor % bots.len();
        self.cursor = i + 1;
        bots[i].id
    }
    pub(super) fn ready(&self, id: i64, now: i64) -> bool {
        !self
            .recent
            .iter()
            .any(|&(speaker, _, at)| id == speaker && now - at < SPEAKER)
    }
    pub(super) fn available(&self, s: &WorldState, topic: &str, now: i64) -> bool {
        let interval = if topic == "death" {
            DEATH
        } else {
            s.sim
                .config
                .bot_population
                .global_chat_topic_interval_ms
                .min(DEATH as u64) as i64
        };
        !self
            .recent
            .iter()
            .any(|&(_, t, at)| topic == t && now - at < interval)
    }
    fn topic(&self, s: &WorldState, b: &BotState, now: i64, seed: u64) -> Option<&'static str> {
        let (traits, drive) = voice::profile(b);
        let weights = TOPICS.map(|t| {
            if self.available(s, t, now) {
                js::voice_topic_weight(traits, drive, t)
            } else {
                0.
            }
        });
        let mut choice = weights.iter().sum::<f64>() * roll(seed);
        for (t, w) in TOPICS.into_iter().zip(weights) {
            if choice < w {
                return Some(t);
            }
            choice -= w;
        }
        None
    }
}

fn interval(s: &WorldState) -> i64 {
    s.sim
        .config
        .bot_population
        .global_chat_min_interval_ms
        .min(i64::MAX as u64) as i64
}

impl Channels {
    pub(super) fn shout(&mut self, s: &mut WorldState, now: i64, out: &mut Vec<OutboundCmd>) {
        let count = s.sim.living.bots.len().min(PROBES);
        if count == 0 {
            return;
        }
        if let (Some(sc), _) = self.scenes.peek_global(now as f64, true) {
            self.respond(s, &sc, now, count, out);
            return;
        }
        if now < self.global.next {
            return;
        }
        while self
            .global
            .recent
            .front()
            .is_some_and(|&(_, _, at)| now - at >= DEATH)
        {
            self.global.recent.pop_front();
        }
        if self.global.available(s, "death", now) {
            for i in 0..self.revivals.len() {
                let id = self.revivals[i];
                if self.announce(s, id, now, true, out) {
                    return;
                }
            }
        }
        if s.sim.config.bot_population.global_chat_chance <= 0.
            || !TOPICS.iter().any(|t| self.global.available(s, t, now))
        {
            return;
        }
        for _ in 0..count {
            let id = self.global.probe(s);
            if self.announce(s, id, now, false, out) {
                return;
            }
        }
    }

    fn announce(
        &mut self,
        s: &mut WorldState,
        id: i64,
        now: i64,
        death: bool,
        out: &mut Vec<OutboundCmd>,
    ) -> bool {
        if !self.global.ready(id, now) || !self.participant(s, id) || self.busy(id, now, None) {
            return false;
        }
        let b = bot(s, id).expect("speaker was selected from live bots");
        if !death && b.activity == "shopping" {
            return false;
        }
        let c = &s.sim.config.bot_population;
        let chance = if death {
            c.global_chat_important_chance
        } else {
            c.global_chat_chance
        };
        let seed = (now as u64).wrapping_mul(17) ^ (id as u64).rotate_left(31);
        if roll(seed) >= chance * js::voice_initiation(voice::profile(b).0)
            || !self.budget.can_reply(&id.to_string(), now as f64)
        {
            return false;
        }
        let topic = if death {
            "death"
        } else if let Some(t) = self.global.topic(s, b, now, seed ^ 2) {
            t
        } else {
            return false;
        };
        let exclude = self
            .global
            .last
            .get(topic)
            .map_or(&[][..], std::slice::from_ref);
        let Some(line) = voice::line(s, id, &format!("global.{topic}"), &[], exclude, seed ^ 5)
        else {
            return false;
        };
        if !broadcast(s, id, CHAT_SHOUT, &line, out) {
            return false;
        }
        self.global.last.insert(topic, line);
        self.register(s, id, topic, now, seed);
        self.open(s, "global", topic, id, now, seed);
        true
    }

    pub(super) fn register(
        &mut self,
        s: &WorldState,
        id: i64,
        topic: &'static str,
        now: i64,
        seed: u64,
    ) {
        self.global.next =
            now.saturating_add((interval(s) as f64 * (1. + 0.75 * roll(seed ^ 8))) as i64);
        self.global.remember(id, topic, now);
        self.budget.record_speaker(&id.to_string(), now as f64);
    }

    fn respond(
        &mut self,
        s: &mut WorldState,
        sc: &ReactionScene,
        now: i64,
        count: usize,
        out: &mut Vec<OutboundCmd>,
    ) {
        let opener = sc.opener_id as i64;
        if !self.participant(s, opener)
            || sc
                .responder_id
                .is_some_and(|id| !self.participant(s, id as i64))
        {
            self.scenes.clear_global();
            return;
        }
        if (now as f64) < sc.due_at {
            return;
        }
        if let Some(close) = sc.close_text.as_deref() {
            self.scenes.clear_global();
            self.say_reply(s, opener, close, now, out);
            return;
        }
        for _ in 0..count {
            let id = self.global.probe(s);
            if !self.global.ready(id, now) {
                continue;
            }
            let Some(turn) = self.exchange(s, sc, id, now) else {
                continue;
            };
            if self.say_reply(s, id, &turn.reply, now, out) {
                self.scenes.commit_global_reply(
                    sc.scene_id,
                    id as f64,
                    turn.hot,
                    turn.close,
                    now as f64,
                    turn.keep,
                    roll(now as u64 ^ 183),
                );
            }
            return;
        }
    }

    fn say_reply(
        &mut self,
        s: &mut WorldState,
        id: i64,
        text: &str,
        now: i64,
        out: &mut Vec<OutboundCmd>,
    ) -> bool {
        if !broadcast(s, id, CHAT_SHOUT, text, out) {
            return false;
        }
        self.global.next = self.global.next.max(now).saturating_add(interval(s));
        self.global.remember(id, "reply", now);
        self.budget.record_speaker(&id.to_string(), now as f64);
        true
    }
}
