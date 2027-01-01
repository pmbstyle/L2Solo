use super::*;

impl Channels {
    /// Intersect only hot actors with the original witnesses' C4 known lists.
    /// A late arrival cannot reply or keep a departed conversation alive.
    pub(super) fn snapshot(&mut self, s: &WorldState, id: i64, scene: u32) {
        let mut witnesses = vec![];
        let mut candidates = vec![];
        for &cid in s.char_to_conn.values() {
            if !heard(s, cid, id) {
                continue;
            }
            witnesses.push(cid);
            for &peer in &s.sessions[&cid].known_bots {
                if candidates.len() >= 32 {
                    break;
                }
                if peer != id
                    && hot(s, peer)
                    && nearby(s, id, peer)
                    && self.participant(s, peer)
                    && !candidates.contains(&peer)
                {
                    candidates.push(peer)
                }
            }
        }
        if candidates.is_empty() {
            self.scenes.remove_local(scene);
        } else {
            candidates.sort_unstable();
            self.local.heard.insert(
                scene,
                Audience {
                    candidates,
                    witnesses,
                },
            );
        }
    }

    fn paired(&self, s: &WorldState, sc: &js::ReactionScene, peer: i64) -> bool {
        let id = sc.opener_id as i64;
        hot(s, peer)
            && self.participant(s, peer)
            && nearby(s, id, peer)
            && self.local.heard.get(&sc.scene_id).is_some_and(|w| {
                w.witnesses
                    .iter()
                    .any(|&cid| heard(s, cid, id) && heard(s, cid, peer))
            })
    }

    pub(super) fn replies(&mut self, s: &mut WorldState, now: i64, out: &mut Vec<OutboundCmd>) {
        let (scenes, _) = self.scenes.list_local(
            now as f64,
            s.sim.config.bot_population.chat_reactions_enabled,
        );
        self.local
            .heard
            .retain(|id, _| scenes.iter().any(|sc| sc.scene_id == *id));
        for sc in scenes {
            let id = sc.opener_id as i64;
            if !hot(s, id)
                || !self.participant(s, id)
                || sc
                    .responder_id
                    .is_some_and(|r| !self.paired(s, &sc, r as i64))
            {
                self.scenes.remove_local(sc.scene_id);
                self.local.heard.remove(&sc.scene_id);
                continue;
            }
            if (now as f64) < sc.due_at {
                continue;
            }
            if let Some(line) = sc.close_text.as_deref() {
                self.scenes.remove_local(sc.scene_id);
                self.local.heard.remove(&sc.scene_id);
                self.say_near(s, id, line, "conversation", now, out);
                continue;
            }
            let Some(n) = self
                .local
                .heard
                .get(&sc.scene_id)
                .map(|w| w.candidates.len())
            else {
                continue;
            };
            for i in 0..n {
                let who = self.local.heard[&sc.scene_id].candidates[i];
                if !self.paired(s, &sc, who) {
                    continue;
                }
                let Some(turn) = self.exchange(s, &sc, who, now) else {
                    continue;
                };
                if self.say_near(s, who, &turn.reply, "conversation", now, out)
                    && self.scenes.commit_local_reply(
                        sc.scene_id,
                        who as f64,
                        turn.close,
                        now as f64,
                        turn.keep,
                        roll(now as u64 ^ 345),
                    )
                {
                    self.local.heard.remove(&sc.scene_id);
                }
                break;
            }
        }
    }
}
