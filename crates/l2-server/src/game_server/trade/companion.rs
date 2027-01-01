//! A visible companion can offer real items in a regular C4 trade window.
//! The leader confirms the final window through TradeDone. No chat command
//! can confirm it or take ownership of an item by itself.
use super::super::bots::companions::gifts;
use super::*;
use crate::persistence::{CompanionWallet, WorldStore};
use l2_items_core::enchant_rules::resolve_enchant_scroll;

const TTL: i64 = 120_000;
pub(super) const LINES: usize = 8;
pub(super) const MAX_COUNT: i64 = 10_000;
const COIN_ROW: i64 = i32::MAX as i64;

/// Frozen terms for one sale, as opposed to a freely editable exchange.
/// Verify the object again after older inventory writes settle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::game_server) struct Sale {
    pub party: u64,
    pub object: i64,
    pub item: u32,
    pub enchant: i16,
    pub count: i64,
    pub total: i64,
    pub expires: i64,
}

impl Sale {
    fn matches(self, rows: &[TradeOfferLine]) -> bool {
        matches!(rows,[one] if one.object_id == self.object && one.self_id == self.item
            && one.enchant == self.enchant && one.count == self.count)
    }
}

enum Source {
    Gift,
    Delivery,
    Sale(Sale),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::game_server) struct Offer {
    sale: Option<Sale>,
    window: u64,
    player: i64,
    bot: i64,
    until: i64,
    commanded: bool,
    coins: i64,
    items: Vec<TradeOfferLine>,
}

impl Offer {
    pub(super) fn incoming(player: i64, bot: i64, now: i64) -> Self {
        // A player can close and reopen an identical empty offer during
        // an asynchronous reply, even on the same simulation tick.
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            window: NEXT.fetch_add(1, Ordering::Relaxed),
            sale: None,
            player,
            bot,
            until: now.saturating_add(TTL),
            commanded: false,
            coins: 0,
            items: Vec::new(),
        }
    }

    pub(super) fn live(&self, s: &WorldState, cid: u64, player: i64, bot: i64) -> bool {
        self.player == player
            && self.bot == bot
            && gifts::now(s) < self.until
            && self.sale.is_none_or(|q| {
                s.sessions.get(&cid).is_some_and(|session| {
                    session.party_id == Some(q.party) && session.known_bots.contains(&bot)
                })
            })
            && (!self.commanded || gifts::authorized(s, cid, player, bot))
    }

    pub(super) fn price(&self) -> Option<i64> {
        self.sale.map(|deal| deal.total)
    }

    fn matches_payment(&self, payment: &[TradeOfferLine]) -> bool {
        self.sale.is_none_or(|deal| {
            self.coins == 0
                && deal.matches(&self.items)
                && matches!(payment, [one] if one.self_id == 57 && one.count == deal.total)
        })
    }

    fn count(&self) -> usize {
        self.items.len() + usize::from(self.coins > 0)
    }

    fn update(&mut self, item: &ItemRecord, count: i64) -> Result<i64, Refusal> {
        let key = item.id;
        if item.self_id == 57 {
            if self.coins == 0 && self.count() >= LINES {
                return Err(Refusal::Limit);
            }
            let old = std::mem::replace(&mut self.coins, count);
            return Ok((count - old).max(0));
        }
        let line = TradeOfferLine {
            object_id: key,
            self_id: item.self_id,
            count,
            enchant: item.enchant,
        };
        if let Some(current) = self.items.iter_mut().find(|x| x.object_id == key) {
            if current.self_id != item.self_id || current.enchant != item.enchant {
                return Err(Refusal::Stock);
            }
            let old = std::mem::replace(current, line);
            return Ok((count - old.count).max(0));
        }
        if self.count() >= LINES {
            return Err(Refusal::Limit);
        }
        self.items.push(line);
        Ok(count)
    }

    fn validate(
        &self,
        s: &WorldState,
        w: &LoadedWorldData,
        store: &WorldStore,
        inventory: &[ItemRecord],
    ) -> bool {
        if self.count() > LINES
            || (self.coins > 0 && !gifts::available(s, self.bot, COIN_ROW, 57, self.coins))
        {
            return false;
        }
        self.items.iter().all(|line| {
            inventory.iter().any(|it| {
                it.id == line.object_id
                    && it.self_id == line.self_id
                    && it.enchant == line.enchant
                    && safe(s, w, store, self.bot, it, line.count)
            })
        })
    }
}

pub(in crate::game_server) fn safe(
    s: &WorldState,
    w: &LoadedWorldData,
    store: &WorldStore,
    id: i64,
    it: &ItemRecord,
    n: i64,
) -> bool {
    (1..COIN_ROW).contains(&it.id)
        && it.self_id != 57
        && (1..=MAX_COUNT).contains(&n)
        && it.amount >= n
        && w.item_wire.contains_key(&it.self_id)
        && (n == 1 || is_stackable_item(w, it.self_id))
        && is_tradeable_item(w, it)
        && !w
            .static_world
            .get_item_meta(it.self_id)
            .is_some_and(|m| m.kind.ends_with(".Quest"))
        && !crate::game_server::olympiad::is_hero_weapon_untradeable(it.self_id)
        && !crate::game_server::olympiad::is_hero_circlet(it.self_id)
        && !crate::game_server::olympiad::is_noblesse_tiara(it.self_id)
        && gifts::available(s, id, it.id, it.self_id, n)
        && !crate::game_server::summon::is_pet_control_item_locked(s, store, id, it.id)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::game_server) enum Request {
    Propose,
    Cancel,
    Give {
        key: i64,
        exact: bool,
        count: i64,
        existing: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refusal {
    Syntax,
    Leader,
    Busy,
    Stock,
    Limit,
    Missing,
    Budget,
    Ambiguous,
}

fn parse(text: &str) -> Option<Result<Request, Refusal>> {
    let text = text.trim().trim_start_matches('.').trim().to_lowercase();
    let mut parts = text.split_whitespace();
    let head = parts.next()?;
    let existing = match head {
        "trade" | "обмен" | "propose_trade" => {
            return match (parts.next(), parts.next()) {
                (None, None) => Some(Ok(Request::Propose)),
                (Some("cancel" | "отмена"), None) => Some(Ok(Request::Cancel)),
                _ => None,
            };
        }
        "cancel_trade" | "отмени" | "cancel" => {
            return match (head, parts.next(), parts.next()) {
                ("cancel_trade", None, None) | (_, Some("обмен" | "trade"), None) => {
                    Some(Ok(Request::Cancel))
                }
                _ => None,
            };
        }
        "give" | "дай" | "передай" | "give_resources" => false,
        "offer" | "add" | "предложи" | "добавь" | "обнови" | "offer_resources"
        | "update_trade_offer" => true,
        _ => return None,
    };
    let raw = match parts.next()? {
        "me" | "мне" => parts.next()?,
        v => v,
    };
    let exact = raw.starts_with('#');
    let key = match raw {
        "adena" | "адена" | "адены" | "адену" | "аден" => 57,
        _ => raw.strip_prefix('#').unwrap_or(raw).parse::<i64>().ok()?,
    };
    let count = parts.next().unwrap_or("1").parse::<i64>().unwrap_or(0);
    Some(
        if parts.next().is_some()
            || !(1..COIN_ROW).contains(&key)
            || !(1..=MAX_COUNT).contains(&count)
        {
            Err(Refusal::Syntax)
        } else {
            Ok(Request::Give {
                key,
                exact,
                count,
                existing,
            })
        },
    )
}

fn lines(
    s: &WorldState,
    w: &LoadedWorldData,
    db: &WorldStore,
    id: i64,
    inv: &[ItemRecord],
    req: Request,
) -> Result<Vec<(ItemRecord, i64)>, Refusal> {
    let Request::Give {
        key,
        exact,
        count,
        existing,
    } = req
    else {
        return Ok(Vec::new());
    };
    if key == 57 && !exact {
        if !gifts::available(s, id, COIN_ROW, 57, count) {
            return Err(Refusal::Stock);
        }
        let m = w.item_wire.get(&57).ok_or(Refusal::Stock)?;
        return Ok(vec![(
            ItemRecord {
                id: COIN_ROW,
                self_id: 57,
                name: m.name.clone(),
                amount: count,
                enchant: 0,
                equipped: false,
                slot: 0,
                class1: m.class1,
                class2: m.class2,
            },
            count,
        )]);
    }
    let item = if let Some(it) = inv.iter().find(|r| r.id == key) {
        it
    } else if !exact {
        let mut by_type = inv.iter().filter(|it| i64::from(it.self_id) == key);
        let Some(first) = by_type.next() else {
            return Err(Refusal::Stock);
        };
        if by_type.next().is_some() {
            return Err(Refusal::Ambiguous);
        }
        first
    } else {
        return Err(Refusal::Stock);
    };
    let individual =
        !is_stackable_item(w, item.self_id) && resolve_enchant_scroll(item.self_id).is_some();
    if !individual || count == 1 {
        if !safe(s, w, db, id, item, count) {
            return Err(Refusal::Stock);
        }
        return Ok(vec![(item.clone(), count)]);
    }
    if count > LINES as i64 {
        return Err(Refusal::Limit);
    }
    if existing || !safe(s, w, db, id, item, 1) {
        return Err(Refusal::Stock);
    }
    let copies: Vec<_> = std::iter::once(item)
        .chain(inv.iter().filter(|it| {
            it.id != item.id
                && it.self_id == item.self_id
                && it.enchant == item.enchant
                && safe(s, w, db, id, it, 1)
        }))
        .take(count as usize)
        .map(|it| (it.clone(), 1))
        .collect();
    if copies.len() != count as usize {
        return Err(Refusal::Stock);
    }
    Ok(copies)
}

fn present(
    rt: &GameRuntime,
    s: &mut WorldState,
    cid: u64,
    id: i64,
    req: Request,
    source: Source,
    out: &mut Vec<OutboundCmd>,
) -> Result<(), Refusal> {
    let session = s.sessions.get(&cid).ok_or(Refusal::Busy)?;
    let player = session.actor.as_ref().ok_or(Refusal::Busy)?.char_id;
    if !gifts::authorized(s, cid, player, id) {
        return Err(Refusal::Leader);
    }
    if session.buff_offer.is_some() {
        return Err(Refusal::Busy);
    }
    let open = session.active_trade.as_ref();
    if open.is_some_and(|t| t.partner_char_id != id || t.confirmed) {
        return Err(Refusal::Busy);
    }
    if req == Request::Cancel {
        if open.is_none() {
            return Err(Refusal::Missing);
        }
        cancel_trade_pair(s, player, id, out);
        return Ok(());
    }
    if session
        .companion_offer
        .as_deref()
        .is_some_and(|o| o.sale.is_some())
        || !matches!(source, Source::Sale(_))
            && session.bot_dialogue.reserved(gifts::now(s)) == Some(id)
    {
        return Err(Refusal::Busy);
    }
    let editing = matches!(req, Request::Give { existing: true, .. });
    if editing && open.is_none() {
        return Err(Refusal::Missing);
    }
    if !editing && open.is_some() {
        return Err(Refusal::Busy);
    }
    if !super::super::bots::is_bot_trade_eligible(s, cid, id) || !in_trade_range(s, player, id) {
        return Err(Refusal::Busy);
    }
    if editing && !trade_pair_live(s, player, id) {
        cancel_trade_pair(s, player, id, out);
        return Err(Refusal::Busy);
    }
    let mut proposed = if editing {
        session
            .companion_offer
            .as_deref()
            .cloned()
            .ok_or(Refusal::Missing)?
    } else {
        if !buff_customer_ready(s, cid, player) {
            return Err(Refusal::Busy);
        }
        Offer::incoming(player, id, gifts::now(s))
    };
    proposed.commanded = true;
    let w = &rt.world_data;
    let (rows, start) = {
        let db = if !matches!(source, Source::Gift) {
            rt.store.try_lock().map_err(|_| Refusal::Busy)?
        } else {
            rt.store.lock().map_err(|_| Refusal::Busy)?
        };
        let stock = db.load_items(id).map_err(|_| Refusal::Stock)?;
        let rows = lines(s, w, &db, id, &stock, req)?;
        let start = if editing {
            None
        } else {
            let customer = db.character_by_id(player).ok_or(Refusal::Busy)?;
            Some(encode_trade_start(
                id as i32,
                &trade_start_rows(w, &customer),
            ))
        };
        (rows, start)
    };
    // Stage on a copy. A refused scroll batch or budget change must not
    // partially overwrite the player's last confirmed view.
    let mut delta = 0;
    for (item, n) in &rows {
        delta += proposed.update(item, *n)?;
    }
    match source {
        Source::Sale(deal) => {
            if !(1..=COIN_ROW).contains(&deal.total)
                || gifts::now(s) >= deal.expires
                || !deal.matches(&proposed.items)
                || proposed.coins != 0
            {
                return Err(Refusal::Stock);
            }
            proposed.until = proposed.until.min(deal.expires);
            proposed.sale = Some(deal);
        }
        Source::Gift if !gifts::reserve(s, id, delta) => return Err(Refusal::Budget),
        _ => {}
    }
    let session = s.sessions.get_mut(&cid).expect("active connection has a session");
    let trade = session.active_trade.get_or_insert_with(|| ActiveTrade {
        partner_char_id: id,
        ..Default::default()
    });
    trade.confirmed = false;
    session.companion_offer = Some(Box::new(proposed));
    if let Some(packet) = start {
        queue_send(&mut s.sessions, cid, &packet, out);
    }
    for (item, n) in &rows {
        let packet = encode_trade_other_add(&trade_item_row(item, *n));
        queue_send(&mut s.sessions, cid, &packet, out);
    }
    Ok(())
}

pub(in crate::game_server) fn open_sale(
    rt: &GameRuntime,
    s: &mut WorldState,
    cid: u64,
    id: i64,
    deal: Sale,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let req = Request::Give {
        key: deal.object,
        exact: true,
        count: deal.count,
        existing: false,
    };
    present(rt, s, cid, id, req, Source::Sale(deal), out).is_ok()
}

/// The delivery workflow waives the gift limit for the exact object
/// and quantity in its receipt. Edits from chat pay the usual delta.
pub(in crate::game_server) fn deliver(
    rt: &GameRuntime,
    s: &mut WorldState,
    cid: u64,
    id: i64,
    object: i64,
    count: i64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let req = Request::Give {
        key: object,
        exact: true,
        count,
        existing: false,
    };
    present(rt, s, cid, id, req, Source::Delivery, out).is_ok()
}

pub(in crate::game_server) fn command(
    rt: &GameRuntime,
    s: &mut WorldState,
    cid: u64,
    id: i64,
    text: &str,
    ru: bool,
    out: &mut Vec<OutboundCmd>,
) -> Option<String> {
    answer(rt, s, cid, id, parse(text)?, ru, out)
}

pub(in crate::game_server) fn prepare(text: &str) -> Option<Request> {
    parse(text)?.ok()
}

pub(in crate::game_server) fn apply(
    rt: &GameRuntime,
    s: &mut WorldState,
    cid: u64,
    id: i64,
    req: Request,
    ru: bool,
    out: &mut Vec<OutboundCmd>,
) -> Option<String> {
    answer(rt, s, cid, id, Ok(req), ru, out)
}

fn answer(
    rt: &GameRuntime,
    s: &mut WorldState,
    cid: u64,
    id: i64,
    req: Result<Request, Refusal>,
    ru: bool,
    out: &mut Vec<OutboundCmd>,
) -> Option<String> {
    let result = req.and_then(|r| present(rt, s, cid, id, r, Source::Gift, out).map(|()| r));
    let (en, russian) = match result {
        Ok(Request::Cancel) => ("Trade cancelled.", "Обмен отменён."),
        Ok(Request::Propose) => (
            "What should I add? Try 'offer adena 100'.",
            "Что добавить? Например, «добавь адену 100».",
        ),
        Ok(Request::Give { .. }) => (
            "Check my offer in the trade window.",
            "Проверь моё предложение в окне обмена.",
        ),
        Err(Refusal::Syntax) => (
            "Try 'give 1060 5' or 'give #12345 1'.",
            "Напиши «дай 1060 5» или «дай #12345 1».",
        ),
        Err(Refusal::Leader) => (
            "Only my party leader can request supplies.",
            "Запросить припасы может только лидер моей группы.",
        ),
        Err(Refusal::Busy) => (
            "Come closer and finish any open trade.",
            "Подойди поближе и закончи текущий обмен.",
        ),
        Err(Refusal::Stock) => (
            "I don't have that much to spare.",
            "У меня нет столько свободных запасов.",
        ),
        Err(Refusal::Limit) => (
            "Up to eight items at a time.",
            "За раз можно передать до восьми предметов.",
        ),
        Err(Refusal::Missing) => (
            "Open a trade with me first.",
            "Сначала открой со мной обмен.",
        ),
        Err(Refusal::Budget) => (
            "I've hit my hourly gift limit.",
            "Лимит подарков на этот час исчерпан.",
        ),
        Err(Refusal::Ambiguous) => (
            "I have several. Specify the object with # and its number.",
            "Таких несколько. Укажи # и номер конкретной вещи.",
        ),
    };
    Some(if ru { russian } else { en }.to_owned())
}

/// A bot wallet has no backing item. Reconcile older paid actions first,
/// then transfer both inventories and the wallet in one SQLite transaction.
pub(super) fn settle(
    rt: &GameRuntime,
    s: &mut WorldState,
    cid: u64,
    player: i64,
    active: &ActiveTrade,
) -> Result<(), PlayerTradeFailure> {
    let bot = active.partner_char_id;
    let session = &s.sessions[&cid];
    let offer = session
        .companion_offer
        .as_deref()
        .cloned()
        .ok_or(PlayerTradeFailure::InvalidTrade)?;
    if !offer.live(s, cid, player, bot)
        || !offer.matches_payment(&active.items)
        || active.items.len() > LINES
        || active.items.is_empty() && offer.count() == 0
    {
        return Err(PlayerTradeFailure::InvalidTrade);
    }
    let max_load = session
        .actor
        .as_ref()
        .ok_or(PlayerTradeFailure::InvalidTrade)?
        .max_load;
    let now = s.epoch_now_ms();
    let balance = s
        .sim
        .living
        .prepare_trade(&rt.store, bot, now)
        .ok_or(PlayerTradeFailure::Storage)?;
    let w = &rt.world_data;
    let payment = trade_specs(w, active);
    let mut store = rt.store.lock().map_err(|_| PlayerTradeFailure::Storage)?;
    let stock = if offer.items.is_empty() {
        Vec::new()
    } else {
        store
            .load_items(bot)
            .map_err(|_| PlayerTradeFailure::Storage)?
    };
    if !offer.validate(s, w, &store, &stock)
        || active.items.iter().any(|line| {
            crate::game_server::summon::is_pet_control_item_locked(
                s,
                &store,
                player,
                line.object_id,
            ) || crate::game_server::olympiad::is_hero_weapon_untradeable(line.self_id)
                || crate::game_server::olympiad::is_hero_circlet(line.self_id)
                || crate::game_server::olympiad::is_noblesse_tiara(line.self_id)
        })
    {
        return Err(PlayerTradeFailure::ItemChanged);
    }
    let goods = offer
        .items
        .iter()
        .map(|line| PlayerTradeLineSpec {
            object_id: line.object_id,
            self_id: line.self_id,
            amount: line.count,
            expected_enchant: line.enchant,
            stackable: is_stackable_item(w, line.self_id),
        })
        .collect::<Vec<_>>();
    let after = store.settle_companion_trade(
        player,
        bot,
        &payment,
        &goods,
        max_load,
        CompanionWallet {
            balance,
            offered: offer.coins,
        },
    )?;
    let l = &mut s.sim.living;
    l.bots[l.by_id[&bot]].adena = after;
    let changed = !goods.is_empty() || payment.iter().any(|item| item.self_id != 57);
    if changed {
        store.invalidate_combat_kit(bot)
    }
    super::super::bots::companions::received(s, &store, bot, player, changed);
    Ok(())
}
