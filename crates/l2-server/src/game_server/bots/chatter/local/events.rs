use super::*;

impl Event {
    fn key(self) -> (&'static str, &'static str) {
        match self {
            Event::Rest => ("rest", "local.rest"),
            Event::Rested => ("rested", "local.rested"),
            Event::Victory => ("victory", "local.victory"),
            Event::Revived => ("revived", "local.revived"),
            Event::Attacked(_) => ("pvp_attack", "local.pvp"),
            Event::Bought(..) => ("npc-gear-purchased", "town.gear"),
            Event::TooExpensive(_) => ("shots-too-expensive", "town.price"),
        }
    }

    fn values(self, w: &LoadedWorldData, s: &WorldState) -> Option<Vec<(String, String)>> {
        let mut values = vec![];
        match self {
            Event::Bought(item, seller) => {
                values.push(("item".into(), w.item_wire.get(&item)?.name.clone()));
                values.push(("seller".into(), w.npc_templates.get(&seller)?.name.clone()));
            }
            Event::TooExpensive(item) => {
                values.push(("item".into(), w.item_wire.get(&item)?.name.clone()))
            }
            Event::Attacked(player) => {
                let session = s.sessions.get(s.char_to_conn.get(&player)?)?;
                let name = &session.actor.as_ref()?.name;
                values.push((
                    "name".into(),
                    name.split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .chars()
                        .take(24)
                        .collect(),
                ));
            }
            _ => (),
        }
        Some(values)
    }
}

impl Channels {
    pub(super) fn local_event(
        &mut self,
        w: &LoadedWorldData,
        s: &mut WorldState,
        id: i64,
        event: Event,
        now: i64,
        out: &mut Vec<OutboundCmd>,
    ) {
        let seed = (now as u64) ^ (id as u64).rotate_left(31);
        if !hot(s, id)
            || matches!(event, Event::Victory) && roll(seed ^ 297) >= 0.2
            || self.busy(id, now, None)
            || self.private.iter().any(|&(who, _)| who == id)
        {
            return;
        }
        let b = bot(s, id).expect("speaker was selected from live bots");
        if b.afk_shop.is_some()
            || b.merchant_title.is_some()
            || (!matches!(event, Event::Attacked(_))
                && (b.activity == "party_companion" || b.observing_raid.is_some()))
        {
            return;
        }
        let (key, template) = event.key();
        if matches!(event, Event::Attacked(_))
            && s.sim.config.bot_population.global_chat_enabled
            && roll(seed ^ 341) < 0.3
            && self.global.next <= now
            && self.global.ready(id, now)
            && self.global.available(s, key, now)
            && self.budget.can_reply(&id.to_string(), now as f64)
            && self.scenes.peek_global(now as f64, true).0.is_none()
            && let Some(values) = event.values(w, s)
            && let Some(line) = voice::line(s, id, "global.pvp", &values, &[], seed)
            && broadcast(s, id, CHAT_SHOUT, &line, out)
        {
            self.register(s, id, key, now, seed);
            return;
        }
        let b = bot(s, id).expect("speaker was selected from live bots");
        if !self.budget.can_send(
            &id.to_string(),
            true,
            b.loc_x.into(),
            b.loc_y.into(),
            key,
            now as f64,
        ) || !s.char_to_conn.values().any(|&cid| heard(s, cid, id))
        {
            return;
        }
        if let Some(values) = event.values(w, s)
            && let Some(line) = voice::line(s, id, template, &values, &[], seed)
            && self.say_near(s, id, &line, key, now, out)
            && self.participant(s, id)
            && let Some(scene) = self.open(s, "local", key, id, now, seed)
        {
            self.snapshot(s, id, scene);
        }
    }
}
