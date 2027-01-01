//! Nearby public lines arise from a real combat or shopping transition.
//! Resolve names and gather listeners only when a line can actually be heard.
use super::{
    public::{Channels, bot, broadcast},
    *,
};
use crate::game_server::{CHAT_ALL, CHAT_SHOUT, LoadedWorldData};
use l2_bot_ai_planning_core::dialogue_social_memory as js;
mod events;
mod scenes;

#[derive(Clone, Copy, Debug)]
pub(in crate::game_server::bots) enum Event {
    Rest,
    Rested,
    Victory,
    Revived,
    Attacked(i64),
    Bought(u32, u32),
    TooExpensive(u32),
}

#[derive(Default)]
pub(super) struct Neighborhood {
    queued: Vec<(i64, Event)>,
    heard: HashMap<u32, Audience>,
}

struct Audience {
    candidates: Vec<i64>,
    witnesses: Vec<u64>,
}

impl Chatter {
    pub(in crate::game_server::bots) fn local(&mut self, id: i64, event: Event) {
        // A crowded town cannot grow this queue or force a population scan.
        if self.public.listening && self.public.local.queued.len() < 64 {
            self.public.local.queued.push((id, event));
        }
    }
}

fn hot(s: &WorldState, id: i64) -> bool {
    bot(s, id).is_some_and(|b| b.phase == "hot" && speaker(s, b, b.clan_id))
}

fn nearby(s: &WorldState, id: i64, other: i64) -> bool {
    let (Some(a), Some(b)) = (bot(s, id), bot(s, other)) else {
        return false;
    };
    js::reaction_nearby(
        a.loc_x.into(),
        a.loc_y.into(),
        a.loc_z.into(),
        b.loc_x.into(),
        b.loc_y.into(),
        b.loc_z.into(),
    )
}

fn heard(s: &WorldState, cid: u64, id: i64) -> bool {
    human(s, cid) && s.sessions[&cid].known_bots.contains(&id)
}

impl Channels {
    pub(super) fn neighborhood(
        &mut self,
        w: &LoadedWorldData,
        s: &mut WorldState,
        now: i64,
        out: &mut Vec<OutboundCmd>,
    ) {
        if !self.listening {
            self.local.queued.clear();
            self.local.heard.clear();
            return;
        }
        if !self.local.heard.is_empty() {
            self.replies(s, now, out);
        }
        for i in 0..self.local.queued.len() {
            let (id, event) = self.local.queued[i];
            self.local_event(w, s, id, event, now, out);
        }
        self.local.queued.clear();
        for i in 0..self.revivals.len() {
            let id = self.revivals[i];
            if hot(s, id) {
                self.local_event(w, s, id, Event::Revived, now, out);
            }
        }
    }

    fn say_near(
        &mut self,
        s: &mut WorldState,
        id: i64,
        line: &str,
        key: &str,
        now: i64,
        out: &mut Vec<OutboundCmd>,
    ) -> bool {
        if !broadcast(s, id, CHAT_ALL, line, out) {
            return false;
        }
        let b = bot(s, id).expect("speaker was selected from live bots");
        self.budget.record(
            &id.to_string(),
            true,
            b.loc_x.into(),
            b.loc_y.into(),
            key,
            now as f64,
            key == "conversation",
        );
        true
    }
}
