//! One live, privately negotiated backpack item. Quote, agree and open
//! are distinct steps. Only the player's final C4 TradeDone can settle.
use super::super::gifts;
use super::*;
use crate::game_server::{
    OutboundCmd,
    trade::companion::{self, Sale},
};
use crate::persistence::{COMPANION_TRADE_RESERVE, ItemRecord};
use l2_bot_economy_core::negotiation::LIMIT;
use parse::Request;
pub(in crate::game_server::bots::companions) mod model;
pub(super) mod parse;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::game_server::bots::companions) struct Reservation {
    bot: i64,
    player: i64,
    quote: Sale,
    terms: Terms,
    round: u8,
    accepted: bool,
}

impl Reservation {
    pub(in crate::game_server::bots::companions) fn reserved(&self, now: i64) -> Option<i64> {
        (self.quote.expires > now).then_some(self.bot)
    }
    pub(in crate::game_server::bots::companions) fn live(&self, s: &WorldState, cid: u64) -> bool {
        s.sessions.get(&cid).is_some_and(|session| {
            session.party_id == Some(self.quote.party)
                && session.known_bots.contains(&self.bot)
                && session.active_trade.is_none()
                && session.buff_offer.is_none()
        }) && self.quote.expires > gifts::now(s)
            && gifts::authorized(s, cid, self.player, self.bot)
            && in_range(s, self.bot, self.player)
            && gifts::available(
                s,
                self.bot,
                self.quote.object,
                self.quote.item,
                self.quote.count,
            )
    }
    fn price(&self, ru: bool) -> String {
        let q = &self.quote;
        let (n, item, object, total) = (q.count, q.item, q.object, q.total);
        match (ru, self.accepted) {
            (true, true) => {
                format!("Договорились. #{object} ×{n} за {total} аден. Напиши «открой сделку».")
            }
            (true, false) => format!(
                "{item} (#{object}) ×{n} за {total} аден. Напиши «принимаю цену» или «предлагаю <сумма>»."
            ),
            (false, true) => format!("Agreed. #{object} x{n} for {total} adena. Say 'open deal'."),
            (false, false) => format!(
                "{item} (#{object}) x{n} for {total} adena. Say 'accept price' or 'counter <total>'."
            ),
        }
    }
}

fn in_range(s: &WorldState, id: i64, player: i64) -> bool {
    let (Some(p), Some(b)) = (
        s.hot_world.get_entity(player as u32),
        s.hot_world.get_entity(id as u32),
    ) else {
        return false;
    };
    (p.x - b.x).hypot(p.y - b.y).hypot(p.z - b.z) <= 1500. && p.hp > 0. && b.hp > 0.
}

fn select(rows: &[ItemRecord], key: i64, exact: bool) -> Option<&ItemRecord> {
    if let Some(one) = rows.iter().find(|r| r.id == key) {
        return Some(one);
    }
    if exact {
        return None;
    }
    let mut candidates = rows.iter().filter(|r| i64::from(r.self_id) == key);
    let one = candidates.next()?;
    candidates.next().is_none().then_some(one)
}

fn terms_for(
    rt: &GameRuntime,
    s: &WorldState,
    b: &BotState,
    item: u32,
    player: i64,
) -> Option<Terms> {
    let base = rt.world_data.item_wire.get(&item)?.price as f64;
    let rate = reward_rate_profile(&s.sim.config.general).adena;
    let (trust, familiarity, _) = b.friendship(player, s.epoch_now_ms());
    let (drive, traits) = b.persona.map_or(("", [0.5; 3]), |p| {
        let t = p.traits.to_array();
        (p.drive, [t[2], t[3], t[4]])
    });
    let terms = Terms::companion(base, rate, drive, traits, trust, familiarity);
    (terms.min <= terms.desired && terms.desired <= terms.max).then_some(terms)
}

pub(in crate::game_server::bots::companions) fn command(
    rt: &GameRuntime,
    s: &mut WorldState,
    cid: u64,
    id: i64,
    text: &str,
    ru: bool,
    out: &mut Vec<OutboundCmd>,
) -> Option<String> {
    let req = parse::read(text)?;
    let b = s.sim.living.bots.get(*s.sim.living.by_id.get(&id)?)?;
    if b.activity != "party_companion" {
        return None;
    }
    run(rt, s, cid, id, req, ru, out)
}

fn run(
    rt: &GameRuntime,
    s: &mut WorldState,
    cid: u64,
    id: i64,
    req: Request,
    ru: bool,
    out: &mut Vec<OutboundCmd>,
) -> Option<String> {
    let say = |en: &str, rus: &str| Some(if ru { rus } else { en }.to_owned());
    let now = gifts::now(s);
    let session = s.sessions.get(&cid)?;
    let player = session.actor.as_ref()?.char_id;
    if !gifts::authorized(s, cid, player, id) {
        return say(
            "Only my party leader can negotiate.",
            "Торгуюсь только с лидером моей группы.",
        );
    }
    let party = session.party_id?;
    let active = session
        .bot_dialogue
        .sale
        .as_deref()
        .copied()
        .filter(|q| q.player == player && q.bot == id && q.quote.party == party);
    if req == Request::Decline && active.is_some() {
        s.sessions.get_mut(&cid)?.bot_dialogue.sale = None;
        return say("Deal cancelled.", "Сделка отменена.");
    }
    if session.active_trade.is_some()
        || session.buff_offer.is_some()
        || !session.known_bots.contains(&id)
        || !in_range(s, id, player)
    {
        return say(
            "Come closer and finish any open trade.",
            "Подойди ближе и заверши текущий обмен.",
        );
    }
    let busy = || say("Give me a moment.", "Секунду.");
    let changed = || {
        say(
            "Stock or price changed. Ask again.",
            "Предмет или цена изменились. Спроси ещё раз.",
        )
    };
    let invalid = || {
        say(
            "I need a fair, whole price per unit.",
            "Нужна приемлемая целая цена за штуку.",
        )
    };
    let Some(b) = s.sim.living.by_id.get(&id).map(|&i| &s.sim.living.bots[i]) else {
        return None;
    };
    let active = active.filter(|q| q.live(s, cid));
    if let Request::Quote {
        key,
        exact,
        count,
        offer,
    } = req
    {
        if let Some(q) = active {
            return Some(q.price(ru));
        }
        if session
            .bot_dialogue
            .reserved(now)
            .is_some_and(|who| who != id)
            || s.sessions.iter().any(|(&other, v)| {
                other != cid
                    && v.bot_dialogue
                        .sale
                        .as_deref()
                        .is_some_and(|q| q.bot == id && q.live(s, other))
            })
        {
            return busy();
        }
        let Ok(db) = rt.store.try_lock() else {
            return busy();
        };
        let Ok(rows) = db.load_items(id) else {
            return busy();
        };
        let Some(row) = select(&rows, key, exact)
            .filter(|row| companion::safe(s, &rt.world_data, &db, id, row, count))
        else {
            return say(
                "No spare item. For identical items use # and its object number.",
                "Нет свободного предмета. Для одинаковых укажи # и номер вещи.",
            );
        };
        let Some(terms) = terms_for(rt, s, b, row.self_id, player) else {
            return invalid();
        };
        let unit = match offer {
            None => terms.desired,
            Some(p) => {
                let Some(unit) = terms.quote(p, count, false, false) else {
                    return invalid();
                };
                unit
            }
        };
        let Some(total) = unit.checked_mul(count).filter(|n| (1..=LIMIT).contains(n)) else {
            return invalid();
        };
        let quote = Sale {
            party,
            object: row.id,
            item: row.self_id,
            enchant: row.enchant,
            count,
            total,
            expires: now.saturating_add(TTL_MS),
        };
        let deal = Reservation {
            bot: id,
            player,
            quote,
            terms,
            round: 0,
            accepted: false,
        };
        s.sessions.get_mut(&cid)?.bot_dialogue.sale = Some(Box::new(deal));
        return Some(deal.price(ru));
    }
    let Some(mut q) = active else {
        if session
            .bot_dialogue
            .sale
            .as_deref()
            .is_some_and(|v| v.bot == id)
        {
            s.sessions.get_mut(&cid)?.bot_dialogue.sale = None;
        }
        return changed();
    };
    let Ok(db) = rt.store.try_lock() else {
        return busy();
    };
    let Ok(stock) = db.load_items(id) else {
        return busy();
    };
    let deal = q.quote;
    if !stock.iter().any(|it| {
        it.id == deal.object
            && it.self_id == deal.item
            && it.enchant == deal.enchant
            && companion::safe(s, &rt.world_data, &db, id, it, deal.count)
    }) {
        s.sessions.get_mut(&cid)?.bot_dialogue.sale = None;
        return changed();
    }
    match req {
        Request::Status => return Some(q.price(ru)),
        Request::Open => {
            if !q.accepted {
                return say("Agree on the price first.", "Сначала договоримся о цене.");
            }
            let Ok(coins) = db.load_items(player) else {
                return busy();
            };
            if !coins
                .iter()
                .any(|r| r.self_id == 57 && r.amount >= deal.total + COMPANION_TRADE_RESERVE)
            {
                return say(
                    "Keep at least 1000 adena after payment.",
                    "После оплаты оставь себе хотя бы 1000 аден.",
                );
            }
            drop(db);
            if !companion::open_sale(rt, s, cid, id, deal, out) {
                return say(
                    "Move closer and try again.",
                    "Подойди поближе и попробуй ещё раз.",
                );
            }
            s.sessions.get_mut(&cid)?.bot_dialogue.sale = None;
            return Some(if ru {
                format!("Добавь ровно {} аден и подтверди обмен.", deal.total)
            } else {
                format!("Add exactly {} adena and confirm the trade.", deal.total)
            });
        }
        Request::Counter(_) | Request::Accept(_) if q.accepted => return Some(q.price(ru)),
        Request::Counter(_) if q.round >= COUNTERS => {
            return say("That's my final price.", "Это последняя цена.");
        }
        Request::Counter(total) | Request::Accept(Some(total)) => {
            if q.terms.quote(total, deal.count, false, true).is_none() {
                return invalid();
            }
            q.quote.total = total;
            if matches!(req, Request::Counter(_)) {
                q.round += 1;
            } else {
                q.accepted = true;
            }
        }
        Request::Accept(None) => q.accepted = true,
        Request::Quote { .. } | Request::Decline => return changed(),
    }
    s.sessions.get_mut(&cid)?.bot_dialogue.sale = Some(Box::new(q));
    Some(q.price(ru))
}
