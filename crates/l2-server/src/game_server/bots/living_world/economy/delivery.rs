//! Player-directed supply trip. Jobs exist only for online leaders who
//! explicitly send a companion. Fare, purchases and inventory use the
//! population's usual ordered checkpoints. A dropped connection cancels
//! the handoff, never a real payment or an item the bot already received.
use super::*;
use crate::game_server::{
    GameRuntime, OutboundCmd, WorldState,
    bots::{
        self, aid,
        companions::{gifts, panel},
    },
    trade,
};
pub(super) use catalog::Sources;
use catalog::{Quote, Source};
mod catalog;

pub(in crate::game_server::bots::living_world) const AWAY: &str = "companion_supply";
const TIMEOUT: i64 = 10 * 60_000;
const MAX_RETRY: i64 = 15_000;

#[derive(Default)]
pub(in crate::game_server::bots) struct Queue {
    jobs: HashMap<i64, Job>,
}

impl Queue {
    pub(in crate::game_server::bots) fn active(&self, id: i64) -> bool {
        self.jobs.contains_key(&id)
    }

    pub(in crate::game_server::bots) fn cancel(&mut self, id: i64) {
        self.jobs.remove(&id);
    }
}

struct Job {
    cid: u64,
    leader: i64,
    quote: Quote,
    due: i64,
    expires: i64,
    phase: Stage,
    ru: bool,
}

enum Stage {
    Traveling,
    Pending(Vec<(i64, i64)>),
    Returned(i64),
}

impl BotState {
    pub(in crate::game_server::bots) fn fetching(&self) -> bool {
        self.activity == AWAY
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    Syntax,
    Leader,
    Busy,
    Combat,
    Unknown,
    Count,
    Full,
    Money,
}

fn parse(
    text: &str,
    resolve: impl FnOnce(&str) -> Option<u32>,
) -> Option<Result<(u32, i64), Failure>> {
    let mut args = text
        .trim()
        .trim_end_matches(['.', '!', '?'])
        .split_whitespace();
    if !matches!(
        args.next()?.to_lowercase().as_str(),
        "fetch" | "bring" | "fetch_resources" | "принеси" | "купи"
    ) {
        return None;
    }
    let first = args.next()?;
    if let Ok(item) = first.parse::<u32>() {
        let count = args.next().map_or(Some(1), |s| s.parse::<i64>().ok());
        return Some(if args.next().is_some() {
            Err(Failure::Syntax)
        } else if let Some(n @ 1..=5000) = count {
            Ok((item, n))
        } else {
            Err(Failure::Count)
        });
    }
    let mut words = vec![first];
    words.extend(args);
    let n = if let Some(n) = words.last().and_then(|s| s.parse::<i64>().ok()) {
        words.pop();
        if !(1..=5000).contains(&n) {
            return Some(Err(Failure::Count));
        }
        n
    } else {
        1
    };
    Some(
        resolve(&words.join(" "))
            .map(|item| (item, n))
            .ok_or(Failure::Unknown),
    )
}

pub(in crate::game_server) fn command(
    rt: &GameRuntime,
    s: &mut WorldState,
    cid: u64,
    id: i64,
    text: &str,
    ru: bool,
) -> Option<String> {
    let req = parse(text, |name| {
        s.sim.living.suppliers.named_supply(&rt.world_data, name)
    })?;
    answer(rt, s, cid, id, req, ru)
}

pub(in crate::game_server::bots) fn prepare(
    world: &LoadedWorldData,
    s: &WorldState,
    text: &str,
) -> Option<(u32, i64)> {
    parse(text, |name| {
        s.sim.living.suppliers.named_supply(world, name)
    })?
    .ok()
}

pub(in crate::game_server::bots) fn apply(
    rt: &GameRuntime,
    s: &mut WorldState,
    cid: u64,
    id: i64,
    req: (u32, i64),
    ru: bool,
) -> Option<String> {
    answer(rt, s, cid, id, Ok(req), ru)
}

fn answer(
    rt: &GameRuntime,
    s: &mut WorldState,
    cid: u64,
    id: i64,
    req: Result<(u32, i64), Failure>,
    ru: bool,
) -> Option<String> {
    let response = req.and_then(|(item, n)| depart(rt, s, cid, id, item, n, ru));
    let (en, ru_line) = match response {
        Ok(q) => {
            let n = q.count;
            let name = &rt.world_data.item_wire[&q.line.id].name;
            let cost = q.cost();
            let fee = q.route.fee();
            return Some(if ru {
                format!("Иду за {name} ×{n}. Покупка за {cost} аден, дорога за {fee}.")
            } else {
                format!("Fetching {name} ×{n} for {cost} adena plus {fee} in fares.")
            });
        }
        Err(Failure::Syntax) => ("Try 'fetch 1060 5'.", "Напиши «принеси 1060 5»."),
        Err(Failure::Leader) => (
            "Only my party leader can send me shopping.",
            "За покупками меня может отправить только лидер моей группы.",
        ),
        Err(Failure::Combat) => ("I'm still in combat.", "Я ещё в бою."),
        Err(Failure::Busy) => ("I can't leave right now.", "Сейчас не могу уйти."),
        Err(Failure::Unknown) => (
            "I can't buy this item in that quantity.",
            "Не могу купить столько этого товара.",
        ),
        Err(Failure::Count) => (
            "Ask for 1–5000 units, or one non-stackable item.",
            "От 1 до 5000 штук. Если предметы не складываются, только один.",
        ),
        Err(Failure::Full) => ("I can't carry that much.", "Не смогу столько унести."),
        Err(Failure::Money) => (
            "I can't afford the goods and the trip.",
            "Мне не хватает адены на покупку и дорогу.",
        ),
    };
    Some(if ru { ru_line } else { en }.into())
}

fn depart(
    rt: &GameRuntime,
    s: &mut WorldState,
    cid: u64,
    id: i64,
    item: u32,
    count: i64,
    ru: bool,
) -> Result<Quote, Failure> {
    let l = &s.sim.living;
    if l.deliveries.jobs.contains_key(&id) {
        return Err(Failure::Busy);
    }
    let player = s
        .sessions
        .get(&cid)
        .and_then(|c| c.actor.as_ref())
        .ok_or(Failure::Leader)?
        .char_id;
    if !gifts::authorized(s, cid, player, id) {
        return Err(Failure::Leader);
    }
    let now = s.epoch_now_ms();
    let slot = l.by_id[&id];
    let b = &l.bots[slot];
    if aid::memory::in_combat(s, id, now) || l.bot_visibility.must_finish(id) {
        return Err(Failure::Combat);
    }
    if !trade::buff_customer_ready(s, cid, player)
        || s.sessions[&cid].bot_dialogue.reserved(gifts::now(s)) == Some(id)
        || l.services.booked(id)
        || s.sessions.values().any(|c| {
            c.active_trade
                .as_ref()
                .is_some_and(|t| t.partner_char_id == id)
        })
        || b.clan_duty()
        || b.observing_raid.is_some()
        || b.errand.is_some()
        || !b.buffs.can_move(now.max(0) as u64)
        || b.afk_shop.is_some()
        || is_seated_bot(b)
    {
        return Err(Failure::Busy);
    }
    let q = l.suppliers.shop_for(&rt.world_data, b, item, count)?;
    let mut debit = Bag::default();
    if q.route.scroll() && !debit.spend(b, routes::SCROLL, 1) {
        return Err(Failure::Busy);
    }
    let l = &mut s.sim.living;
    let b = &mut l.bots[slot];
    b.spend_bag(debit);
    b.adena -= q.route.fee();
    stop_bot_movement(b, now);
    "cold".clone_into(&mut b.phase);
    AWAY.clone_into(&mut b.activity);
    b.activity_started_ms = now;
    l.bot_visibility
        .orders
        .order(id, player, bots::companions::orders::Motion::Follow);
    l.bot_visibility.companion_next_path_ms.remove(&id);
    l.deliveries.jobs.insert(
        id,
        Job {
            cid,
            leader: player,
            quote: q,
            due: now.saturating_add(q.route.duration),
            expires: now.saturating_add(TIMEOUT),
            phase: Stage::Traveling,
            ru,
        },
    );
    l.link_snapshot(id);
    Ok(q)
}

impl Job {
    fn inform(&self, s: &mut WorldState, id: i64, en: &str, ru: &str, out: &mut Vec<OutboundCmd>) {
        use crate::game_server::{CHAT_TELL, queue_send};
        use l2_c4_protocol::game_responses::encode_speak;
        let l = &s.sim.living;
        let name = &l.bots[l.by_id[&id]].name;
        let packet = encode_speak(id as i32, CHAT_TELL, name, if self.ru { ru } else { en });
        queue_send(&mut s.sessions, self.cid, &packet, out)
    }

    fn restore(s: &mut WorldState, id: i64, leader: i64, now: i64, out: &mut Vec<OutboundCmd>) {
        let l = &mut s.sim.living;
        let b = &mut l.bots[l.by_id[&id]];
        if b.fetching() && !b.dead {
            "party_companion".clone_into(&mut b.activity);
            bots::activate_party_companion(l, id, now);
            panel::summon(s, id, leader, 60, out);
        }
    }

    fn advance(
        &mut self,
        rt: &GameRuntime,
        s: &mut WorldState,
        id: i64,
        now: i64,
        out: &mut Vec<OutboundCmd>,
    ) -> bool {
        let Some(&slot) = s.sim.living.by_id.get(&id) else {
            return false;
        };
        let owner = s
            .sim
            .parties
            .group_for_char(id)
            .map(|(pid, g)| (pid, g.roster.leader()));
        let b = &s.sim.living.bots[slot];
        if b.dead || s.char_to_conn.contains_key(&id) {
            return false;
        }
        if s.char_to_conn.get(&self.leader) != Some(&self.cid)
            || !owner.is_some_and(|(pid, leader)| {
                leader == self.leader
                    && s.sessions.get(&self.cid).is_some_and(|c| {
                        c.party_id == Some(pid)
                            && c.actor.as_ref().is_some_and(|a| a.char_id == leader)
                    })
            })
        {
            if b.fetching() {
                if let Some((_, leader)) = owner.filter(|(_, p)| s.char_to_conn.contains_key(p)) {
                    Self::restore(s, id, leader, now, out);
                } else {
                    bots::release_party_companion(&mut s.sim.living, id, now);
                }
            }
            return false;
        }
        if now >= self.expires {
            Self::restore(s, id, self.leader, now, out);
            self.inform(
                s,
                id,
                "The errand expired. Nothing was transferred.",
                "Время вышло. Я ничего не передал.",
                out,
            );
            return false;
        }
        if self.due > now {
            return true;
        }
        if let Stage::Returned(object) = self.phase {
            if !gifts::authorized(s, self.cid, self.leader, id) {
                return false;
            }
            if bots::is_bot_trade_eligible(s, self.cid, id)
                && trade::buff_customer_ready(s, self.cid, self.leader)
                && !aid::memory::in_combat(s, id, now)
                && trade::companion::deliver(rt, s, self.cid, id, object, self.quote.count, out)
            {
                self.inform(
                    s,
                    id,
                    "Here you go. Check the trade window.",
                    "Принёс. Проверь окно обмена.",
                    out,
                );
                return false;
            }
            self.due = now.saturating_add(250);
            return true;
        }
        if !b.fetching() {
            return false;
        }
        let q = self.quote;
        let l = &mut s.sim.living;
        l.finish_checkpoint(false);
        if l.atomic_rows.contains_key(&id) || !l.bots[slot].bag.is_empty() {
            return true;
        }
        let b = &mut l.bots[slot];
        match &self.phase {
            Stage::Traveling => {
                if q.source == Source::Counter
                    && (l.receipt.is_some()
                        || q.line
                            .supplier
                            .is_some_and(|vendor| l.atomic_rows.contains_key(&vendor)))
                {
                    return true;
                }
                (b.loc_x, b.loc_y, b.loc_z) = q.line.at;
                stop_bot_movement(b, now);
                let prior = b
                    .profile
                    .iter()
                    .flat_map(|p| &p.kit.items)
                    .filter(|it| it.self_id == q.line.id)
                    .map(|it| (it.id, it.amount))
                    .collect();
                if l.buy_requested(&rt.world_data, &rt.store, slot, q, now) {
                    self.phase = Stage::Pending(prior);
                    self.due = now.saturating_add(1000);
                    return true;
                }
                Self::restore(s, id, self.leader, now, out);
                self.inform(
                    s,
                    id,
                    "I couldn't buy that order. I'm back.",
                    "Купить не получилось. Я вернулся.",
                    out,
                );
                false
            }
            Stage::Pending(prior) => {
                // A stack can be merged into an old object. Require the
                // requested increment, never substitute old personal stock.
                let receipt = b
                    .profile
                    .iter()
                    .flat_map(|p| &p.kit.items)
                    .find(|it| {
                        it.self_id == q.line.id
                            && !it.equipped
                            && it.amount.saturating_sub(
                                prior
                                    .iter()
                                    .find(|(oid, _)| *oid == it.id)
                                    .map_or(0, |(_, v)| *v),
                            ) >= q.count
                    })
                    .map(|it| it.id);
                Self::restore(s, id, self.leader, now, out);
                let Some(object) = receipt else {
                    self.inform(
                        s,
                        id,
                        "I couldn't verify my purchase.",
                        "Не удалось проверить покупку.",
                        out,
                    );
                    return false;
                };
                self.phase = Stage::Returned(object);
                self.expires = now.saturating_add(MAX_RETRY);
                self.due = now;
                true
            }
            Stage::Returned(_) => unreachable!(),
        }
    }
}

pub(in crate::game_server) fn tick(
    rt: &GameRuntime,
    s: &mut WorldState,
    now: i64,
    out: &mut Vec<OutboundCmd>,
) {
    if s.sim.living.deliveries.jobs.is_empty() {
        return;
    }
    let mut jobs = std::mem::take(&mut s.sim.living.deliveries.jobs);
    jobs.retain(|&id, job| job.advance(rt, s, id, now, out));
    s.sim.living.deliveries.jobs = jobs;
}

#[cfg(test)]
mod tests;
