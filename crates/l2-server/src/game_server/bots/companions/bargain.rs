//! Negotiations are private, the agreed price is public. One transient
//! offer belongs to the player connection, never to a cold bot snapshot.
use super::{WorldState, dialogue::Language};
use crate::game_server::{
    GameRuntime,
    bots::{
        chatter,
        living_world::{AfkBotShop, BotState},
        profile,
    },
    kill_rewards::reward_rate_profile,
};
use crate::persistence::{AfkTradeLineRow, negotiation::Change};
use l2_bot_economy_core::{
    negotiation::{Action, COUNTERS, TTL_MS, Terms, parse},
    trade_chat::{BUY, SELL},
};
pub(super) mod model;
pub(super) mod sale;
mod wording;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Quote {
    player: i64,
    bot: i64,
    shop: i64,
    line: i64,
    revision: u64,
    count: i64,
    unit: i64,
    opening: i64,
    terms: Terms,
    expires: i64,
    round: u8,
}
impl Quote {
    fn current(self, shop: &AfkBotShop, now: i64) -> bool {
        self.shop == shop.shop_id
            && self.revision == shop.revision
            && self.expires > now
            && shop
                .lines
                .iter()
                .any(|l| l.id == self.line && l.count >= self.count)
    }
}

fn store(b: &BotState) -> Option<&AfkBotShop> {
    let shop = b.afk_shop.as_ref()?;
    (chatter::adventurer(b)
        && b.activity == "merchant"
        && !b.dead
        && b.hp > 0.
        && matches!(b.phase.as_str(), "hot" | "cold")
        && matches!(shop.store_type, SELL | BUY)
        && shop.city.is_none()
        && !shop.package_sale)
        .then_some(shop)
}

fn terms(
    rt: &GameRuntime,
    s: &WorldState,
    b: &BotState,
    player: i64,
    line: &AfkTradeLineRow,
    buy: bool,
    opening: i64,
) -> Terms {
    if buy {
        let base = rt
            .world_data
            .item_wire
            .get(&line.self_id)
            .map_or(line.price as f64, |w| w.price as f64);
        let rate = reward_rate_profile(&s.sim.config.general).adena;
        let mut reference = l2_bot_economy_core::merchant_stock::scale_price(base, rate, 1.);
        if line.enchant == 0 {
            reference = reference.min(s.sim.living.npc_price_limit(line.self_id));
        }
        Terms::buyer(opening, line.price, reference)
    } else {
        let (trust, familiarity, _) = b.friendship(player, s.epoch_now_ms());
        let (drive, caution) = b
            .persona
            .map_or(("", 0.5), |p| (p.drive, p.traits.to_array()[2]));
        Terms::seller(opening, line.price, drive, caution, trust, familiarity)
    }
}

pub(super) fn handle(
    rt: &GameRuntime,
    s: &mut WorldState,
    cid: u64,
    id: i64,
    text: &str,
) -> Option<String> {
    let session = s.sessions.get(&cid)?;
    let player = session.actor.as_ref()?.char_id;
    let current = session
        .bot_dialogue
        .quote
        .filter(|q| q.player == player && q.bot == id);
    let l = &s.sim.living;
    let b = l.bots.get(*l.by_id.get(&id)?)?;
    let Some(shop) = store(b).filter(|_| !s.char_to_conn.contains_key(&id)) else {
        if current.is_some() {
            s.sessions.get_mut(&cid)?.bot_dialogue.quote = None;
            if matches!(
                parse(text, false, current.map(|q| q.count), std::iter::empty()),
                Some(Action::Accept | Action::Decline)
            ) {
                return Some(wording::expired(Language::new(
                    &s.sim.config.bot_population.speech_language,
                    text,
                )));
            }
        }
        return None;
    };
    let buy = shop.store_type == BUY;
    let action = model::direct(
        shop,
        current.filter(|q| q.current(shop, chatter::clock(s))),
        text,
    )
    .or_else(|| {
        parse(
            text,
            buy,
            current.map(|q| q.count),
            shop.lines
                .iter()
                .enumerate()
                .filter(|(_, line)| line.count > 0)
                .map(|(i, line)| (i, line.name.as_str())),
        )
    })?;
    process(rt, s, cid, id, text, action)
}

fn process(
    rt: &GameRuntime,
    s: &mut WorldState,
    cid: u64,
    id: i64,
    text: &str,
    action: Action,
) -> Option<String> {
    let session = s.sessions.get(&cid)?;
    let player = session.actor.as_ref()?.char_id;
    let current = session
        .bot_dialogue
        .quote
        .filter(|q| q.player == player && q.bot == id);
    let l = &s.sim.living;
    let b = l.bots.get(*l.by_id.get(&id)?)?;
    let shop = store(b).filter(|_| !s.char_to_conn.contains_key(&id))?;
    let buy = shop.store_type == BUY;
    let lang = Language::new(&s.sim.config.bot_population.speech_language, text);
    let now = chatter::clock(s);
    let active = current.filter(|q| q.current(shop, now));
    match action {
        Action::Help => Some(wording::help(lang, buy)),
        Action::Status => Some(wording::status(lang, shop)),
        Action::Decline => {
            s.sessions.get_mut(&cid)?.bot_dialogue.quote = None;
            Some(wording::declined(lang))
        }
        Action::Accept => {
            let result = if let Some(q) = active {
                accept(rt, s, q, lang)
            } else {
                Err(Failure::Changed)
            };
            if !matches!(result, Err(Failure::Busy)) {
                s.sessions.get_mut(&cid)?.bot_dialogue.quote = None;
            }
            Some(match result {
                Ok(line) => line,
                Err(Failure::Changed) => wording::expired(lang),
                Err(Failure::Busy) => wording::busy(lang),
                Err(Failure::Funds) => wording::funds(lang),
            })
        }
        Action::Offer {
            index,
            count,
            total,
        } => {
            let line = shop.lines.get(index)?;
            if line.count < count
                || line.price <= 0
                || line.shop_id != shop.shop_id
                || matches!(line.self_id, 0 | 57)
            {
                return Some(wording::expired(lang));
            }
            if !buy
                && s.sessions.iter().any(|(&other, x)| {
                    other != cid
                        && x.bot_dialogue
                            .quote
                            .is_some_and(|q| q.bot == id && q.current(shop, now))
                })
            {
                return Some(wording::busy(lang));
            }
            let mut q = if let Some(mut q) = active {
                if q.line != line.id || q.count != count || q.round >= COUNTERS {
                    return Some(wording::fixed(lang));
                }
                q.round += 1;
                q
            } else {
                let Ok(db) = rt.store.try_lock() else {
                    return Some(wording::busy(lang));
                };
                let Ok(opening) = db.shop_opening_price(line) else {
                    return Some(wording::expired(lang));
                };
                let terms = terms(rt, s, b, player, line, buy, opening);
                Quote {
                    player,
                    bot: id,
                    shop: shop.shop_id,
                    line: line.id,
                    revision: shop.revision,
                    count,
                    unit: 0,
                    opening,
                    terms,
                    expires: now.saturating_add(TTL_MS),
                    round: 0,
                }
            };
            let Some(unit) = q.terms.quote(total, count, buy, active.is_some()) else {
                return Some(wording::invalid(lang));
            };
            q.unit = unit;
            let reply = wording::offer(lang, buy, line.name.as_str(), q, false);
            s.sessions.get_mut(&cid)?.bot_dialogue.quote = Some(q);
            Some(reply)
        }
    }
}

enum Failure {
    Changed,
    Busy,
    Funds,
}

fn accept(
    rt: &GameRuntime,
    s: &mut WorldState,
    q: Quote,
    lang: Language,
) -> Result<String, Failure> {
    let now = s.epoch_now_ms();
    let mut db = rt.store.try_lock().map_err(|_| Failure::Busy)?;
    let l = &mut s.sim.living;
    if !l.inventory_ready() {
        return Err(Failure::Busy);
    }
    let idx = *l.by_id.get(&q.bot).ok_or(Failure::Changed)?;
    let b = &l.bots[idx];
    let shop = store(b).ok_or(Failure::Changed)?;
    let pos = shop
        .lines
        .iter()
        .position(|line| line.id == q.line)
        .ok_or(Failure::Changed)?;
    let line = &shop.lines[pos];
    let buy = shop.store_type == BUY;
    let returned = line.count - q.count;
    if buy
        && (shop.escrow_adena < line.price.saturating_mul(line.count)
            || q.unit * q.count
                > b.adena
                    .saturating_add(line.price.saturating_mul(line.count)))
        || !buy
            && returned > 0
            && !b.can_receive(&rt.world_data, line.self_id, returned, line.stackable)
    {
        return Err(Failure::Funds);
    }
    let changed = db
        .reprice_bot_line(
            Change {
                owner: q.bot,
                side: shop.store_type,
                revision: q.revision,
                line,
                opening: q.opening,
                count: q.count,
                unit: q.unit,
                wallet: b.adena,
                escrow: shop.escrow_adena,
            },
            now,
        )
        .map_err(|_| Failure::Changed)?;
    drop(db);
    let result = wording::offer(lang, buy, &line.name, q, true);
    let b = &mut l.bots[idx];
    b.adena = changed.wallet;
    let shop = b.afk_shop.as_mut().expect("bot has an active shop");
    shop.revision = changed.revision;
    shop.escrow_adena = changed.escrow;
    shop.lines[pos].price = q.unit;
    shop.lines[pos].count = q.count;
    if let Some(items) = changed.restored {
        let mut kit = b
            .profile
            .as_ref()
            .map(|p| p.kit.clone())
            .unwrap_or_default();
        kit.items = items;
        profile::refresh(b, &rt.world_data, kit, &[], false);
    }
    // The next board rebuild now sees the new price. Invalidate every
    // existing C4 window and reject cold reservations on the old revision.
    for c in s.sessions.values_mut() {
        if c.active_merchant_trade
            .is_some_and(|t| t.merchant_char_id == q.bot)
        {
            c.active_merchant_trade = None;
        }
    }
    l.link_snapshot(q.bot);
    Ok(result)
}

#[cfg(test)]
pub(super) mod tests;
