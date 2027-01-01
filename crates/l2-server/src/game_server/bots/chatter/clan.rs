//! BotClanChat. Idle clans have neither polling nor event queues.
//! Keep only the active clan's last counters and references by character id.
use super::*;
use crate::game_server::LoadedWorldData;
use l2_bot_ai_planning_core::dialogue_social_memory as js;
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Events {
    queue: js::ClanChatEngine,
    help: crate::game_server::bots::living_world::ClanHelp,
    seen: HashMap<i64, Watch>,
}

#[derive(Clone, Copy)]
struct Watch {
    clan: i64,
    deaths: u64,
    pending: Option<i64>,
    purchase: Option<u32>,
}

fn member(state: &WorldState, clan: i64, id: i64) -> Option<&BotState> {
    let l = &state.sim.living;
    let b = &l.bots[*l.by_id.get(&id)?];
    speaker(state, b, clan).then_some(b)
}

fn heard(state: &WorldState, clan: i64) -> bool {
    state
        .char_to_conn
        .values()
        .any(|&cid| listener(state, cid, clan))
}

/// Called only after the player invitation was committed. Loading an old
/// roster must not replay a greeting for every existing clan member.
pub(in crate::game_server) fn joined(
    state: &mut WorldState,
    clan: i64,
    id: i64,
    out: &mut Vec<OutboundCmd>,
) {
    if !state.sim.config.bot_population.clan_chat_enabled || !heard(state, clan) {
        return;
    }
    let Some(b) = member(state, clan, id) else {
        return;
    };
    let now = clock(state);
    let seed = now as u64 ^ id as u64;
    let pool: Vec<_> = state
        .sim
        .living
        .chatter
        .members(clan)
        .iter()
        .filter(|&&peer| peer != id)
        .filter_map(|&peer| member(state, clan, peer))
        .collect();
    let weights: Vec<_> = pool
        .iter()
        .map(|peer| voice::welcome_weight(peer))
        .collect();
    let draws: [f64; 5] = std::array::from_fn(|i| roll(seed.wrapping_add(1 + i as u64)));
    let replies = js::clan_pick_weighted_indices(&weights, roll(seed), &draws)
        .into_iter()
        .map(|i| pool[i as usize].id as f64)
        .collect();
    let join = js::ClanJoinState {
        newcomer_id: id as f64,
        name: b.name.clone(),
        replies,
        texts: vec![],
    };
    let mut events = std::mem::take(&mut state.sim.living.chatter.events);
    if events
        .queue
        .enqueue(
            clan,
            id as f64,
            "joined".into(),
            None,
            None,
            None,
            "joined",
            now as f64,
            None,
            Some(join),
            None,
            None,
        )
        .0
        .is_some()
    {
        events.flush(state, now, true, out);
    }
    state.sim.living.chatter.events = events;
}

fn goal(world: &LoadedWorldData, b: &BotState) -> Option<(u32, String)> {
    let id = b.errand.as_ref()?.purchase_item()?;
    let w = world.item_wire.get(&id)?;
    if w.stackable || w.slot == 0 {
        return None;
    }
    let name = js::clan_sanitize_item_name(
        Some(&w.name),
        l2_bot_ai_core::dialogue_policy::mentions_routine_supply(&w.name),
    );
    (!name.is_empty()).then_some((id, name))
}

impl Events {
    pub(super) fn tick(
        &mut self,
        world: &LoadedWorldData,
        state: &mut WorldState,
        now: i64,
        out: &mut Vec<OutboundCmd>,
    ) {
        if !state.sim.config.bot_population.clan_chat_enabled || state.char_to_conn.is_empty() {
            self.help = Default::default();
            if !self.seen.is_empty() || self.queue.snapshot().0 != 0 {
                self.seen.clear();
                self.queue.should_flush(now as f64, true, false);
            }
            return;
        }
        let listeners: HashSet<i64> = state
            .char_to_conn
            .values()
            .filter_map(|&cid| {
                let clan = state.sessions.get(&cid)?.actor.as_ref()?.clan_id;
                (listener(state, cid, clan) && !state.sim.living.chatter.members(clan).is_empty())
                    .then_some(clan)
            })
            .collect();
        let l = &state.sim.living;
        self.seen.retain(|&id, w| {
            listeners.contains(&w.clan)
                && l.by_id
                    .get(&id)
                    .is_some_and(|&i| l.bots[i].clan_id == w.clan)
        });
        for &clan in &listeners {
            for &id in l.chatter.members(clan) {
                let Some(&i) = l.by_id.get(&id) else {
                    continue;
                };
                let b = &l.bots[i];
                if b.clan_id != clan || !adventurer(b) || state.char_to_conn.contains_key(&id) {
                    continue;
                }
                let purchase = b.errand.as_ref().and_then(|e| e.purchase_item());
                let prev = self.seen.entry(id).or_insert(Watch {
                    clan,
                    deaths: b.deaths,
                    pending: None,
                    purchase,
                });
                if b.deaths > prev.deaths {
                    let token = format!("{}:{}", clan, b.deaths);
                    if self.queue.record_death(id, &token, now as f64) {
                        prev.pending = Some(now.saturating_add(js::CLAN_QUEUE_TTL_MS as i64));
                    }
                }
                prev.deaths = b.deaths;
                if b.dead || b.hp <= 0. {
                    continue;
                }
                let grouped = b.party_id.is_some() || b.activity == "party_companion";
                if prev.pending.take().is_some_and(|until| now < until) {
                    let topic = if grouped {
                        "struggling_group"
                    } else {
                        "struggling_solo"
                    };
                    self.queue.enqueue(
                        clan,
                        id as f64,
                        topic.into(),
                        None,
                        None,
                        None,
                        "struggling",
                        now as f64,
                        None,
                        None,
                        None,
                        None,
                    );
                }
                if prev.purchase != purchase
                    && let Some((item, name)) = goal(world, b)
                {
                    let key = js::clan_goal_key(
                        Some("upgrade_gear"),
                        Some(item.into()),
                        None,
                        None,
                        false,
                    );
                    self.queue.enqueue(
                        clan,
                        id as f64,
                        "goal_gear".into(),
                        Some(name),
                        None,
                        None,
                        &format!("goal:{key}"),
                        now as f64,
                        Some(key),
                        None,
                        None,
                        None,
                    );
                }
                prev.purchase = purchase;
            }
        }
        let at = state.epoch_now_ms();
        let cfg = &state.sim.config.bot_population;
        if cfg.background_party_enabled
            && cfg.party_max_size >= 2
            && let Some((helper, requester)) = self.help.process(
                &mut state.sim.living,
                &listeners,
                &state.char_to_conn,
                cfg.party_max_size.min(9),
                now,
                at,
            )
        {
            let l = &mut state.sim.living;
            l.work.clan_help_parties += 1;
            let b = &l.bots[l.by_id[&helper]];
            let help = js::ClanHelpState {
                helper_id: helper as f64,
                requester_id: requester as f64,
                party_id: b.party_id.clone().expect("clan party member has a party"),
                clan_id: b.clan_id as f64,
            };
            let name = l.bots[l.by_id[&requester]].name.clone();
            self.queue.enqueue(
                b.clan_id,
                helper as f64,
                "party_help".into(),
                None,
                None,
                Some(name),
                &format!("party_help:{requester}"),
                now as f64,
                None,
                None,
                Some(help),
                None,
            );
        }
        self.flush(state, now, false, out);
    }

    fn flush(
        &mut self,
        state: &mut WorldState,
        now: i64,
        immediate: bool,
        out: &mut Vec<OutboundCmd>,
    ) {
        let (_, clans, _) = self.queue.should_flush(
            now as f64,
            immediate,
            state.sim.config.bot_population.clan_chat_enabled,
        );
        for clan in clans {
            while let (Some(mut e), _) = self.queue.pop_entry(clan, now as f64) {
                // We own this entry, including the remaining welcome list.
                self.queue.drop_in_flight(e.seq);
                let seed = now as u64 ^ u64::from(e.seq);
                let Some((id, line)) = render(state, clan, &mut e, seed) else {
                    continue;
                };
                if !send(state, clan, id, std::slice::from_ref(&line), out) {
                    continue;
                }
                if matches!(e.topic.as_str(), "struggling_solo" | "struggling_group") {
                    self.help.request(clan, id, now);
                }
                let interval = state.sim.config.bot_population.clan_chat_min_interval_ms;
                self.queue.finish_entry(
                    clan,
                    e,
                    true,
                    Some(line),
                    interval as f64,
                    roll(seed),
                    now as f64,
                );
                break;
            }
            self.queue.prune_queue(clan, now as f64);
        }
    }
}

fn render(
    state: &mut WorldState,
    clan: i64,
    e: &mut js::ClanQueueEntry,
    seed: u64,
) -> Option<(i64, String)> {
    if !heard(state, clan) {
        return None;
    }
    let mut id = e.source_id as i64;
    if let Some(join) = &mut e.join {
        let newcomer = member(state, clan, join.newcomer_id as i64)?;
        if newcomer.name != join.name {
            return None;
        }
        if e.topic == "welcome" {
            id = loop {
                let peer = join.replies.pop_front()? as i64;
                if member(state, clan, peer).is_some() {
                    break peer;
                }
            };
        }
    }
    let b = member(state, clan, id)?;
    if let Some(help) = &e.help {
        let peer = member(state, clan, help.requester_id as i64)?;
        if b.party_id.as_ref() != Some(&help.party_id)
            || peer.party_id != b.party_id
            || !state.sim.living.same_hunt(b.id, peer.id)
        {
            return None;
        }
    }
    if let Some(key) = &e.goal {
        let item = b.errand.as_ref()?.purchase_item()?;
        if key != &js::clan_goal_key(Some("upgrade_gear"), Some(item.into()), None, None, false) {
            return None;
        }
    }
    let mut values = Vec::new();
    if let Some(item) = &e.values_item {
        values.push(("item".into(), item.clone()));
    }
    if let Some(name) = &e.values_name {
        values.push(("name".into(), name.clone()));
    }
    if let Some(level) = e.values_level {
        values.push(("level".into(), level.to_string()));
    }
    let excluded = e.join.as_ref().map_or(&[][..], |j| j.texts.as_slice());
    let text = voice::line(
        state,
        id,
        &format!("clan.{}", e.topic),
        &values,
        excluded,
        seed,
    )?;
    Some((id, text))
}
