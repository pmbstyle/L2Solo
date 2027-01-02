//! Personal purchases. The solver sees a snapshot of real counters, paths
//! and funds. A proposal never creates inventory or transfers money.
//! Sellers revalidate their stock and the buyer at settlement.
use super::*;
use l2_bot_economy_core::{
    improvements::Valuation,
    price_belief::{self as pricing, SpendableOptions},
    wish_queue::{
        Wish,
        choice::{Mind, Stop},
    },
};
use l2_items_core::paperdoll::{
    SLOT_CHEST, SLOT_DUAL, SLOT_FULL_ARMOR, SLOT_PANTS, SLOT_SHIELD, SLOT_WEAPON,
};

mod activity;
mod agenda;
pub(super) use agenda::next;
mod admission;
mod coverage;
pub(in crate::game_server::bots::living_world) use coverage::restore_choice;
pub(super) use coverage::trip_debit;
mod stock;
mod thresholds;

#[derive(Clone, Copy)]
pub(super) struct Terms {
    pub hour: f64,
    pub horizon: f64,
    pub wallet: i64,
    pub reserve: i64,
}

pub(super) struct Piece {
    pub key: String,
    pub offer: Offer,
    pub ms: i64,
    pub fee: i64,
    pub hours: f64,
    pub family: i32,
    pub slot: i32,
    pub first: bool,
    pub priority: f64,
    pub exit: f64,
}
impl Piece {
    fn slots(&self) -> u32 {
        match self.slot {
            SLOT_DUAL => (1 << SLOT_WEAPON) | (1 << SLOT_SHIELD),
            SLOT_FULL_ARMOR => (1 << SLOT_CHEST) | (1 << SLOT_PANTS),
            n => 1u32 << n,
        }
    }
}

pub(super) struct Decision {
    pub offer: Option<Offer>,
    packet: Vec<f64>,
    progress: activity::Progress,
    root: Option<String>,
    agenda: Vec<agenda::Step>,
    baseline: l2_bot_economy_core::decision_sections::MoneyBaseline,
    needs: Vec<(u32, i64, f64)>,
    gap: u32,
    stock: Option<stock::Request>,
    stock_rows: usize,
    parked: usize,
    horizon: f64,
}

#[cfg(test)]
pub(super) fn allocate(terms: Terms, pieces: &[Piece]) -> Result<Decision, &'static str> {
    with_stock(terms, pieces, &[], 0.)
}
#[cfg(test)]
fn with_stock(
    terms: Terms,
    pieces: &[Piece],
    supplies: &[stock::Request],
    bag_hours: f64,
) -> Result<Decision, &'static str> {
    solve(
        terms,
        pieces,
        supplies,
        bag_hours,
        thresholds::Goals::default(),
        Mind {
            id: 1,
            commitment: 0.5,
            focus: "",
            seq: 0,
            leaf: 0,
            reconsider: true,
            offered: 0,
        },
    )
}
fn solve(
    terms: Terms,
    pieces: &[Piece],
    supplies: &[stock::Request],
    bag_hours: f64,
    goals: thresholds::Goals,
    prior: Mind<'_>,
) -> Result<Decision, &'static str> {
    let mut roots = Vec::with_capacity(4 + supplies.len());
    admission::select(terms, pieces, &mut roots)?;
    // Required stock shares the best available equipment tier. The
    // JS queue breaks ties in favour of a fully reserved refill.
    let tier = roots
        .iter()
        .map(|r| r.progression_priority)
        .fold(0., f64::max);
    roots.extend(supplies.iter().map(|r| r.wish(tier)));
    let choice = activity::select(terms, roots, pieces, supplies, prior);
    let plan = choice.allocation;
    let selected = choice.purchase.as_deref();
    let stock = supplies
        .iter()
        .find(|q| q.travel && selected == Some(q.key))
        .copied();
    let offer = stock.map(|s| s.offer).or_else(|| {
        pieces
            .iter()
            .find(|p| Some(p.key.as_str()) == selected)
            .map(|p| p.offer)
    });
    let progress = activity::Progress {
        focus: choice.focus,
        price: choice.focus_price,
        leaf: choice.leaf,
        seq: choice.seq,
        queue: plan.queue.iter().map(|x| x.key.clone()).collect(),
    };
    let horizon = plan.gap().or_else(|| plan.queue.first()).map_or(0., |w| {
        if w.key.starts_with("stock:") {
            bag_hours
        } else {
            terms.horizon
        }
    });
    // Keep unit hours for actual gear/stock roots, including wants still
    // waiting for cash. A profitable drop can replace the planned purchase.
    let needs = plan
        .queue
        .iter()
        .filter(|r| r.item_id > 0 && r.ratio > 0.)
        .take(40)
        .map(|r| {
            let units = supplies
                .iter()
                .find(|s| s.key == r.key)
                .map_or(1, |s| s.offer.available.max(1));
            (r.item_id, units, r.ratio * r.price / units as f64)
        })
        .collect();
    let packet = plan.packet(terms.hour, terms.reserve as f64);
    Ok(Decision {
        offer,
        progress,
        root: choice.purchase,
        agenda: choice
            .agenda
            .into_iter()
            .filter_map(|s| agenda::Step::from_stop(s, pieces, supplies))
            .collect(),
        packet,
        baseline: goals.baseline(terms, &plan, offer),
        needs,
        gap: plan.gap().map_or(0, |w| w.item_id),
        stock,
        stock_rows: supplies.len(),
        parked: supplies.iter().filter(|q| !q.travel).count(),
        horizon,
    })
}

pub(super) fn choose(
    w: &LoadedWorldData,
    shops: &Suppliers,
    b: &BotState,
    v: Valuation,
) -> Result<Option<Decision>, &'static str> {
    let Some(free) = gear::budget(shops, b) else {
        return Ok(None);
    };
    if !(v.hourly.is_finite() && v.hourly > 0. && v.horizon.is_finite() && v.horizon > 0.) {
        return Ok(None);
    }
    let terms = Terms {
        hour: v.hourly,
        horizon: v.horizon,
        wallet: b
            .adena
            .saturating_sub(funding::clan_credit(b).ceil() as i64)
            .max(0),
        reserve: b.adena.saturating_sub(free).max(0),
    };
    let pieces = gear::counter::proposals(w, shops, b, terms, v);
    let stock = stock::collect(w, shops, b, terms, v.power_weight());
    let hours = b.provisions.as_ref().map_or(0., |p| p.bag_hours());
    solve(
        terms,
        &pieces,
        &stock,
        hours,
        thresholds::Goals::read(b),
        activity::mind(b),
    )
    .map(Some)
}

const PLAN: &str = "nativePurchase";
impl Decision {
    pub(super) fn publish(self, b: &mut BotState, work: &mut BotWork, now: i64) {
        work.wish_reviews += 1;
        self.progress.apply(b);
        work.wish_stock += self.stock_rows as u64;
        work.wish_stock_parked += self.parked as u64;
        work.wish_stock_picked += u64::from(self.stock.is_some());
        if let Some(p) = &mut b.provisions {
            p.set_horizon(self.horizon);
        }
        work.wish_choices += u64::from(self.offer.is_some());
        work.wish_gaps += u64::from(self.gap > 0);
        let mut info = json!({"at":now,"gap":self.gap});
        if !self.needs.is_empty() {
            info["usefulness"] = Value::Array(
                self.needs
                    .into_iter()
                    .map(|(item, units, hours)| {
                        let held = super::super::parties::objectives::owns(b, item);
                        json!([item, held.saturating_add(units), hours])
                    })
                    .collect(),
            );
        }
        if let Some(q) = self.offer {
            if !self.agenda.is_empty() {
                info["root"] = json!(self.root);
                info["agenda"] = json!(self.agenda);
                work.wish_agendas += 1;
            }
            info["item"] = json!(q.id);
            info["price"] = json!(q.price);
            info["npc"] = json!(q.npc);
            if let Some(req) = self.stock {
                info["stock"] = json!(req.key);
                info["units"] = json!(q.available);
                info["reserved"] = json!(req.reserved.round() as i64);
            }
        }
        b.arm_money(self.baseline, Some(now));
        b.extra_stats.insert(PLAN.into(), info);
        b.extra_stats.insert("money".into(), json!(self.packet));
    }
}

fn clear_choice(row: &mut serde_json::Map<String, Value>) {
    for k in [
        "item",
        "price",
        "npc",
        "stock",
        "units",
        "reserved",
        "root",
        "continuation",
    ] {
        row.remove(k);
    }
}

pub(super) fn preferred_item(b: &BotState) -> Option<u32> {
    u32::try_from(b.extra_stats.get(PLAN)?["item"].as_u64()?)
        .ok()
        .filter(|&id| id > 0)
}

pub(super) fn has_plan(b: &BotState) -> bool {
    b.extra_stats.contains_key(PLAN)
}

/// A visit for a refill must not silently buy a different high-score item
/// with the savings for the selected upgrade.
pub(super) fn at_counter(
    world: &LoadedWorldData,
    shops: &Suppliers,
    b: &BotState,
    npc: u32,
    at: Point,
) -> Option<Offer> {
    let Some(plan) = b.extra_stats.get(PLAN) else {
        return gear::upgrade(world, shops, b, Some(npc));
    };
    if plan.get("stock").is_some() || plan["npc"].as_u64()? != u64::from(npc) {
        return None;
    }
    let item = u32::try_from(plan["item"].as_u64()?).ok()?;
    let price = plan["price"].as_i64()?;
    let q = *shops
        .towns
        .get(b.current_region.as_str())?
        .gear
        .iter()
        .find(|q| {
            q.id == item && q.npc == npc && q.at == at && q.available > 0 && q.price == price
        })?;
    if plan["continuation"] == true {
        trip_debit(shops, b, 0)?;
        gear::worth_next(world, shops, b, q.id, q.price).then_some(q)
    } else {
        gear::worth_buying(world, shops, b, q.id, q.price).then_some(q)
    }
}

/// Consume the allocation only after a committed purchase, irrespective
/// of whether its counter was an NPC, a workshop or a live private store.
pub(super) fn paid(b: &mut BotState, work: &mut BotWork, id: u32, money: i64) {
    if money <= 0 {
        return;
    }
    let Some(plan) = b.extra_stats.get_mut(PLAN) else {
        return;
    };
    if plan["item"].as_u64() != Some(u64::from(id)) {
        return;
    }
    if plan["npc"].as_u64().is_some_and(|npc| npc > 0) {
        work.wish_npc_sales += 1;
    } else {
        work.wish_store_sales += 1;
    }
    agenda::paid(plan, id, money);
    if let Some(row) = plan.as_object_mut() {
        work.wish_stock_paid += u64::from(row.contains_key("stock"));
        clear_choice(row);
    }
    b.rebase_funding(None);
    b.post(situations::Event::GoalDone);
    work.wish_spent += 1;
    consume(b, id, money);
}

pub(super) fn consume(b: &mut BotState, id: u32, money: i64) {
    let mut buf = [0.; funding::PACKET_CAPACITY];
    if money > 0
        && let Some(packet) = b
            .extra_stats
            .get("money")
            .and_then(|p| funding::packet(p, &mut buf))
    {
        let after = pricing::packet_after_purchase(
            packet,
            money as f64,
            &SpendableOptions {
                item_id: id,
                ..Default::default()
            },
        );
        if after != packet {
            coverage::after_debit(b, id, &after);
            thresholds::rebase(b, &after);
            // The rooted IDs, ratios, and all unaffected balances stay intact.
            if let Some(Value::Array(rows)) = b.extra_stats.get_mut("money") {
                for (i, (old, new)) in packet.iter().zip(after).enumerate() {
                    if *old != new {
                        rows[i] = Value::from(new);
                    }
                }
            }
        }
    }
}

/// Fund refinements only with the remainder after the working kit.
pub(super) fn spare(shops: &Suppliers, b: &BotState) -> Option<i64> {
    if has_plan(b) {
        shops.order_budget(b)
    } else {
        gear::budget(shops, b)
    }
}

/// A forge or crystal exchange can finish a higher-priority piece now.
/// A cheaper *unrelated* piece still needs its own unallocated cash.
pub(super) fn competes(
    w: &LoadedWorldData,
    shops: &Suppliers,
    b: &BotState,
    target: u32,
    cost: i64,
) -> bool {
    let Some(plan) = b.extra_stats.get(PLAN) else {
        return true;
    };
    let held = plan
        .get("item")
        .or_else(|| plan.get("gap"))
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(0);
    if held == 0 || held == target || cost <= 0 || shops.order_budget(b).is_some_and(|n| n >= cost)
    {
        return true;
    }
    let Some(fit) = gear::Fitting::new(w, b) else {
        return false;
    };
    let Some(next) = fit.comparison(target) else {
        return false;
    };
    fit.comparison(held).is_none_or(|current| next > current)
}

pub(super) fn selected(b: &BotState, q: Offer) -> bool {
    b.extra_stats.get(PLAN).is_some_and(|plan| {
        plan["item"].as_u64() == Some(u64::from(q.id))
            && plan["price"].as_i64() == Some(q.price)
            && plan["npc"].as_u64() == Some(u64::from(q.npc))
    })
}
pub(super) fn fare(b: &mut BotState, q: Offer, fee: i64) {
    if fee > 0 && selected(b, q) {
        consume(b, q.id, fee);
    }
}

#[cfg(test)]
mod tests;

/// A still-valid step is useful between decisions, including on the
/// first pass after a restart. Never reuse an old stock quantity. The
/// caller has already checked arrows, cleanup and immediate refills.
pub(super) fn held(
    world: &LoadedWorldData,
    shops: &Suppliers,
    b: &BotState,
    now: i64,
) -> Option<Option<Offer>> {
    if b.decisions.mind.woken & situations::BUILD != 0 {
        return None;
    }
    let plan = b.extra_stats.get(PLAN)?;
    let age = now.checked_sub(plan["at"].as_i64()?)?;
    // Preserve a periodic full review for changing travel and NPC terms
    // which carry no board event. Old saves don't have these thresholds.
    if !(0..600_000).contains(&age) || plan.get("stock").is_some() {
        return None;
    }
    let section = b.extra_stats.get("wishSections")?;
    let mut buf = [0.; funding::PACKET_CAPACITY];
    let money = funding::packet(b.extra_stats.get("money")?, &mut buf)?;
    if !pricing::has_money(money) || pricing::money_price(money)? <= 0. {
        return None;
    }
    let wallet = b.adena as f64 - funding::clan_credit(b);
    let Some(id) = preferred_item(b) else {
        let gap = plan["gap"].as_u64()?;
        let at = section["affordAt"]["at"].as_f64();
        if gap > 0 {
            return (at? > wallet).then_some(None);
        }
        // No admitted wish and no fee-free refill. The caller already
        // checked urgent supplies. Reprice once either reserve frees up.
        if pricing::funded_rows(money) != 0
            || plan.get("usefulness").is_some()
            || at.is_some_and(|edge| edge <= wallet)
            || wallet >= pricing::refill_reserve(money)?
        {
            return None;
        }
        let free = gear::budget(shops, b)?;
        return (wallet < b.adena.saturating_sub(free) as f64).then_some(None);
    };
    if section["fundedAt"].as_f64()? > wallet {
        return None;
    }
    let price = plan["price"].as_i64()?;
    let npc = u32::try_from(plan["npc"].as_u64()?).ok()?;
    let mut q = if npc == 0 {
        shops.workshops.quote(b, id)?
    } else {
        *shops.towns.values().flat_map(|t| &t.gear)
            .filter(|q| q.id == id && q.npc == npc && q.price == price)
            .min_by_key(|q| q.at)?
    };
    if q.price != price
        || q.available <= 0
        || !b.can_receive(world, id, 1, false)
        || !gear::worth_buying(world, shops, b, id, price)
    {
        return None;
    }
    let route = routes::Route::town(
        b,
        (b.loc_x, b.loc_y, b.loc_z),
        q.at,
        b.spare(routes::SCROLL) > 0,
    )?;
    trip_debit(shops, b, route.fee())?;
    q.available = 1;
    Some(Some(q))
}
