//! FixedShotOffers: the private restocking reserve is only for spoilers.
//! The board itself contains ordinary, paid, non-stackable scrolls.
use super::*;
use l2_bot_economy_core::{
    craft_shop_enchant::{RESTOCK_HELD, RESTOCK_WALLET_COSTS},
    merchant_stock::BuyerContext,
};

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::game_server::bots::living_world::economy::trips) struct Restock {
    pub id: u32,
    cost: i64,
}

fn quote(
    l: &LivingWorld,
    w: &LoadedWorldData,
    b: &BotState,
    id: u32,
    fee: i64,
    now: i64,
) -> Option<(Restock, i64)> {
    let shops = &l.suppliers;
    let venue = shops.scrolls.venue(id)?;
    if b.level < venue.level || shops.shots_disabled || b.dead || b.karma > 0 {
        return None;
    }
    let role = match b.class_id {
        117 => 55,
        c => c,
    };
    let actor = BuyerContext {
        raw_class_id: Some(b.class_id),
        role_class_id: Some(role),
        is_station_trader: false,
    };
    let catalog = &shops.workshops.catalog;
    if catalog
        .stock_entry(id)
        .is_some_and(|s| s.units < 1. && (now as f64) < s.at + 3_600_000.)
    {
        return None;
    }
    let held = b.spare(id);
    if held >= RESTOCK_HELD {
        return None;
    }
    let fixed = catalog
        .offers(
            id,
            Some(actor),
            false,
            l.market_counters
                .item_price_evidence_readonly(id)
                .log_median,
        )
        .into_iter()
        .find(|q| q.reserve && q.town == venue.town)?;
    let cost = fixed.price.round() as i64;
    if cost <= 0 {
        return None;
    }
    let money = b.adena.checked_sub(fee)?;
    let units = (RESTOCK_HELD - held).min(money / ((1 + RESTOCK_WALLET_COSTS) * cost));
    let n = quantity(w, b, id, cost, units);
    (n > 0).then_some((Restock { id, cost }, n))
}

pub(in crate::game_server::bots::living_world::economy::trips) fn start(
    l: &mut LivingWorld,
    w: &LoadedWorldData,
    idx: usize,
    now: i64,
) -> bool {
    let b = &l.bots[idx];
    if !matches!(b.class_id, 54 | 55 | 117) || !available(l, b) {
        return false;
    }
    let mut choice = None;
    for v in &l.suppliers.scrolls.venues {
        if b.level < v.level || b.spare(v.id) >= RESTOCK_HELD {
            continue;
        }
        let Some(route) = Route::town(b, here(b), v.at, b.spare(SCROLL) > 0) else {
            continue;
        };
        if let Some((restock, _)) = quote(l, w, b, v.id, route.fee(), now)
            && choice
                .as_ref()
                .is_none_or(|&(_, _, r): &(_, _, Route)| r.duration > route.duration)
        {
            choice = Some((restock, v.at, route));
        }
    }
    let Some((restock, at, route)) = choice else {
        return false;
    };
    depart(
        &mut l.bots[idx],
        at,
        Some(Seller::Restock { restock }),
        route,
        now,
    )
}

pub(in crate::game_server::bots::living_world::economy::trips) fn collect(
    l: &mut LivingWorld,
    w: &LoadedWorldData,
    idx: usize,
    r: Restock,
    now: i64,
) -> Option<()> {
    let b = &l.bots[idx];
    let v = l.suppliers.scrolls.venue(r.id)?;
    if !eligible(l, b) || !near(b, v.at) {
        return None;
    }
    let (current, want) = quote(l, w, b, r.id, 0, now)?;
    if current.cost > r.cost {
        return None;
    }
    let granted = l
        .suppliers
        .workshops
        .catalog
        .take(r.id, want as f64, now as f64)
        .granted as i64;
    if granted <= 0 {
        return None;
    }
    let b = &mut l.bots[idx];
    let paid = granted * current.cost;
    b.adena -= paid;
    consignment::receive(w, b, r.id, granted);
    l.work.scroll_restocked += granted as u64;
    l.work.scroll_paid += paid as u64;
    let town = v.town.clone();
    l.fixed_receipt(r.id, granted, &town, now);
    Some(())
}
