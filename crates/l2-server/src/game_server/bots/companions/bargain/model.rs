//! The speaker can refer to a published line by item id. Keep a copy
//! of the selected terms, never an inferred id, price or customer name.
use super::sale::parse::{Request, read};
use super::*;
use l2_bot_ai_core::tools::Action as Tool;

#[derive(Debug, PartialEq, Eq)]
struct Listing {
    shop: i64,
    revision: u64,
    side: u8,
    line: i64,
    item: u32,
    enchant: i32,
    units: i64,
    price: i64,
}

pub(in crate::game_server::bots::companions) struct Plan {
    listing: Listing,
    previous: Option<Quote>,
    action: Action,
}

fn pending(s: &WorldState, cid: u64, id: i64, shop: &AfkBotShop) -> Option<Quote> {
    let session = s.sessions.get(&cid)?;
    let player = session.actor.as_ref()?.char_id;
    session
        .bot_dialogue
        .quote
        .filter(|q| q.bot == id && q.player == player && q.current(shop, chatter::clock(s)))
}
pub(in crate::game_server::bots::companions) fn access(
    s: &WorldState,
    cid: u64,
    b: &BotState,
) -> Option<bool> {
    Some(pending(s, cid, b.id, store(b)?).is_some())
}

fn listing(shop: &AfkBotShop, index: usize) -> Option<Listing> {
    let line = shop.lines.get(index)?;
    if line.shop_id != shop.shop_id
        || line.count <= 0
        || line.price <= 0
        || matches!(line.self_id, 0 | 57)
    {
        return None;
    }
    Some(Listing {
        shop: shop.shop_id,
        revision: shop.revision,
        side: shop.store_type,
        line: line.id,
        item: line.self_id,
        enchant: line.enchant,
        units: line.count,
        price: line.price,
    })
}

fn selected(
    shop: &AfkBotShop,
    previous: Option<Quote>,
    req: Request,
) -> Option<(Tool, String, Plan)> {
    let (index, action, tool, meaning) = match req {
        Request::Quote {
            key,
            exact,
            count,
            offer,
        } if previous.is_none() => {
            let mut matches = shop.lines.iter().enumerate().filter(|(_, l)| {
                l.count > 0
                    && if exact {
                        l.id == key
                    } else {
                        i64::from(l.self_id) == key
                    }
            });
            let (index, line) = matches.next()?;
            if matches.next().is_some() || line.count < count {
                return None;
            }
            let total = offer.or_else(|| line.price.checked_mul(count))?;
            (
                index,
                Action::Offer {
                    index,
                    count,
                    total,
                },
                Tool::QuoteItem,
                format!(
                    "Quote {count} x {} at a proposed total of {total} adena",
                    line.self_id
                ),
            )
        }
        Request::Counter(total) => {
            let q = previous?;
            let index = shop.lines.iter().position(|l| l.id == q.line)?;
            (
                index,
                Action::Offer {
                    index,
                    count: q.count,
                    total,
                },
                Tool::CounterOffer,
                format!("Counter on the same shop line at {total} adena total"),
            )
        }
        Request::Accept(total) => {
            let q = previous?;
            let index = shop.lines.iter().position(|l| l.id == q.line)?;
            let agreed = q.unit.checked_mul(q.count)?;
            if total.is_some_and(|p| p != agreed) {
                return None;
            }
            (
                index,
                Action::Accept,
                Tool::AcceptPrice,
                format!(
                    "Publish the agreed store price for {} at {agreed} adena total",
                    q.count
                ),
            )
        }
        Request::Decline => {
            let q = previous?;
            let index = shop.lines.iter().position(|l| l.id == q.line)?;
            (
                index,
                Action::Decline,
                Tool::DeclinePrice,
                "Decline the shop price without changing the listing".to_string(),
            )
        }
        _ => return None,
    };
    Some((
        tool,
        meaning,
        Plan {
            listing: listing(shop, index)?,
            previous,
            action,
        },
    ))
}

pub(super) fn direct(shop: &AfkBotShop, current: Option<Quote>, text: &str) -> Option<Action> {
    let req = read(text)?;
    if req == Request::Status {
        return Some(Action::Status);
    }
    selected(shop, current, req).map(|(_, _, p)| p.action)
}

pub(in crate::game_server::bots::companions) fn plan(
    s: &WorldState,
    cid: u64,
    b: &BotState,
    line: &str,
) -> Option<(Tool, String, Plan)> {
    let shop = store(b)?;
    selected(shop, pending(s, cid, b.id, shop), read(line)?)
}

impl Plan {
    pub(in crate::game_server::bots::companions) fn apply(
        self,
        rt: &GameRuntime,
        s: &mut WorldState,
        cid: u64,
        id: i64,
        text: &str,
    ) -> Result<Option<String>, &'static str> {
        let l = &s.sim.living;
        let b = l
            .by_id
            .get(&id)
            .and_then(|&i| l.bots.get(i))
            .ok_or("actor_changed")?;
        let shop = store(b).ok_or("shop_closed")?;
        let index = match self.action {
            Action::Offer { index, .. } => index,
            _ => shop
                .lines
                .iter()
                .position(|l| l.id == self.listing.line)
                .ok_or("shop_changed")?,
        };
        if listing(shop, index).as_ref() != Some(&self.listing)
            || pending(s, cid, id, shop) != self.previous
        {
            return Err("shop_changed");
        }
        Ok(process(rt, s, cid, id, text, self.action))
    }
}
