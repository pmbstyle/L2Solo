//! A quoted basket is a list of possible next errands. Each leg needs a
//! receipt from the previous leg and fresh seller, funding and bag checks.
//! The original counter code remains the only authority that can settle it.
use super::*;
use l2_bot_economy_core::wish_queue::{
    choice::buy_id,
    receipt::{self, Bid},
};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub(super) struct Step {
    key: String,
    pub item: u32,
    npc: u32,
    unit: i64,
    amount: i64,
    reserved: i64,
    limit: f64,
    ratio: f64,
    pub later: bool,
}

impl Step {
    pub(super) fn from_stop(
        stop: Stop,
        pieces: &[Piece],
        supplies: &[stock::Request],
    ) -> Option<Self> {
        let row = stop.row;
        let offer = pieces
            .iter()
            .find(|p| p.key == row.key)
            .map(|p| p.offer)
            .or_else(|| supplies.iter().find(|s| s.key == row.key).map(|s| s.offer))?;
        Some(Self {
            key: row.key,
            item: row.item_id,
            npc: offer.npc,
            unit: offer.price,
            amount: offer.available,
            reserved: row.reserved.round() as i64,
            limit: row.price,
            ratio: row.ratio,
            later: stop.later,
        })
    }

    fn stock(&self) -> bool {
        matches!(self.key.as_str(), "stock:shots" | "stock:potions")
    }

    fn recheck(&self, world: &LoadedWorldData, shops: &Suppliers, b: &BotState) -> Option<Offer> {
        if self.item == 0
            || self.unit <= 0
            || self.amount <= 0
            || self.reserved < 0
            || !self.limit.is_finite()
        {
            return None;
        }
        let mut q = if self.npc == 0 {
            shops.workshops.find(b, self.item, self.amount)?
        } else if self.stock() {
            shops.quote(b, self.item)?
        } else {
            *shops.towns.values().flat_map(|t| &t.gear)
                .filter(|q| q.npc == self.npc && q.id == self.item && q.price == self.unit)
                .min_by_key(|q| q.at)?
        };
        // A better or equivalent seller may replace a vanished market line.
        // A dearer one needs a new valuation.
        if q.npc != self.npc
            || q.price <= 0
            || q.price > self.unit
            || q.available < self.amount
            || quantity(world, b, q.id, q.price, self.amount) != self.amount
        {
            return None;
        }
        if self.stock() {
            let need = Need::current(b)?.into_iter().find(|n| n.id == q.id)?;
            if need.missing < self.amount
                || !b.shot_budget.funds(q.id, q.price)
                || kit::allowed(b, q.id, q.price, self.amount) < self.amount
            {
                return None;
            }
        } else if self.amount != 1
            || self.reserved != 0
            || !self.key.starts_with(&format!("power:{}:", q.id))
            || !gear::worth_next(world, shops, b, q.id, q.price)
        {
            return None;
        }
        q.available = self.amount;
        Some(q)
    }
}

// A partial stock fill needs a fresh quantity. It cannot finish a goal.
pub(super) fn paid(plan: &mut Value, id: u32, money: i64) {
    if plan.get("agenda").is_none() {
        return;
    }
    let full = plan["price"]
        .as_i64()
        .and_then(|price| price.checked_mul(plan["units"].as_i64().unwrap_or(1)));
    if full != Some(money) {
        if let Some(row) = plan.as_object_mut() {
            row.remove("agenda");
        }
        return;
    }
    plan["receipt"] = json!([id, plan["reserved"].as_i64().unwrap_or(0), plan["root"]]);
}

/// Promotion updates only the choice and reservations. Movement still goes
/// through the shared town route, and the seller will recheck stock.
pub(in crate::game_server::bots::living_world::economy) fn next(
    world: &LoadedWorldData,
    shops: &Suppliers,
    b: &mut BotState,
    work: &mut BotWork,
    done: u32,
    now: i64,
) -> Option<(Offer, routes::Route)> {
    let plan = b.extra_stats.get_mut(PLAN)?.as_object_mut()?;
    if plan.contains_key("item") || plan.get("receipt")?[0] != done {
        return None;
    }
    let receipt = plan.remove("receipt")?;
    let value = plan.remove("agenda")?;
    let steps = value.as_array()?;
    if steps.is_empty()
        || steps.len() > 8
        || b.dead
        || b.clan_duty()
        || b.material_team()
        || b.observing_raid.is_some()
        || l2_world_data::restart::closes_towns(b.karma)
    {
        return None;
    }
    let mut buf = [0.; funding::PACKET_CAPACITY];
    let packet = funding::packet(b.extra_stats.get("money")?, &mut buf)?;
    let base = receipt::retire(packet, done, receipt[1].as_f64()?)?;
    let wallet = b.adena as f64 - funding::clan_credit(b);
    let mut seen = [0; 8];
    for (index, raw) in steps.iter().enumerate() {
        let Ok(step) = serde_json::from_value::<Step>(raw.clone()) else {
            continue;
        };
        if step.item == done || seen.contains(&step.item) {
            continue;
        }
        seen[index] = step.item;
        let Some(q) = step.recheck(world, shops, b) else {
            continue;
        };
        let Some(route) = routes::Route::town(
            b,
            (b.loc_x, b.loc_y, b.loc_z),
            q.at,
            b.spare(routes::SCROLL) > 0,
        ) else {
            continue;
        };
        let cost = q.price.checked_mul(step.amount)?;
        if step.reserved > cost
            || step.reserved as f64 > pricing::refill_reserve(&base)?
            || cost as f64 + route.fee() as f64 > step.limit
        {
            continue;
        }
        let bid = Bid {
            key: &step.key,
            item: q.id,
            ratio: step.ratio,
            charge: (cost - step.reserved) as f64 + route.fee() as f64,
            later: step.later,
        };
        let Some(packet) = bid.start(&base, wallet) else {
            continue;
        };
        let mut info = json!({"at":now,"item":q.id,"price":q.price,"npc":q.npc,"root":step.key,"continuation":true});
        if step.stock() {
            info["stock"] = json!(step.key);
            info["units"] = json!(step.amount);
            info["reserved"] = json!(step.reserved);
        }
        if coverage::allowance(&info, &packet).is_none_or(|n| n < route.fee()) {
            continue;
        }
        if index + 1 < steps.len() {
            info["agenda"] = json!(&steps[index + 1..]);
        }
        let prior = activity::mind(b);
        let seq = prior.seq.saturating_add(1);
        let refocus = prior.focus.is_empty() || receipt[2] == prior.focus;
        let stats = &mut b.extra_stats;
        if refocus {
            let hours = b.decisions.progress.played_hours;
            stats.insert("wishFocus".into(), json!([step.key, hours, step.limit]));
        }
        stats.insert("decisionSeq".into(), seq.into());
        stats.insert("activityLeaf".into(), buy_id(&step.key, q.id).into());
        stats.insert("money".into(), json!(packet));
        stats
            .get_mut(PLAN)?
            .as_object_mut()?
            .extend(info.as_object()?.clone());
        thresholds::rebase(b, &packet);
        work.wish_agenda_moves += 1;
        work.wish_agenda_dropped += index as u64;
        return Some((q, route));
    }
    work.wish_agenda_dropped += steps.len() as u64;
    None
}
