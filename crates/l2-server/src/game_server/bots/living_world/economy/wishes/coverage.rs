//! The money packet holds *cumulative* allocations. Only this row's
//! contribution may pay for the item's trip, and only stock can also
//! draw on the separately protected refill reserve.
use super::*;

pub(super) fn allowance(plan: &Value, packet: &[f64]) -> Option<i64> {
    let id = u32::try_from(plan["item"].as_u64()?)
        .ok()
        .filter(|&n| n > 0)?;
    let price = plan["price"].as_i64().filter(|&n| n > 0)?;
    let row = pricing::item_row(packet, id)?;
    let before = if row == 0 {
        0.
    } else {
        pricing::funded_cumulative(packet, row - 1)?
    };
    let own = pricing::funded_cumulative(packet, row)? - before;
    if before < 0. || own < 0. || own.fract() != 0. {
        return None;
    }
    let mut cost = price;
    if let Some(key) = plan.get("stock") {
        if !matches!(key.as_str()?, "stock:shots" | "stock:potions") {
            return None;
        }
        let units = plan["units"].as_i64().filter(|&n| n > 0)?;
        let reserve = plan["reserved"].as_i64().filter(|&n| n >= 0)?;
        cost = price.checked_mul(units)?;
        if reserve > cost || reserve as f64 > pricing::refill_reserve(packet)? {
            return None;
        }
        cost -= reserve;
    }
    let spare = (own as i64) - cost;
    (spare >= 0).then_some(spare)
}

/// A stale offer may still have a row, but a previous trip or a helper
/// payment could have used it. Preserve the savings goal and any other rows.
pub(in crate::game_server::bots::living_world) fn restore_choice(
    stats: &mut serde_json::Map<String, Value>,
) {
    let Some(plan) = stats.get(PLAN).filter(|r| r.get("item").is_some()) else {
        return;
    };
    let mut buf = [0.; funding::PACKET_CAPACITY];
    let funded = stats
        .get("money")
        .and_then(|p| funding::packet(p, &mut buf))
        .and_then(|p| allowance(plan, p));
    if funded.is_none()
        && let Some(row) = stats.get_mut(PLAN).and_then(Value::as_object_mut)
    {
        clear_choice(row);
    }
}

/// A second journey to the same offer needs fresh funds for any extra
/// fare. Only return the part to charge to the plan after departure.
pub(in crate::game_server::bots::living_world::economy) fn trip_debit(
    shops: &Suppliers,
    b: &BotState,
    fee: i64,
) -> Option<i64> {
    let mut buf = [0.; funding::PACKET_CAPACITY];
    let packet = funding::packet(b.extra_stats.get("money")?, &mut buf)?;
    let debit = allowance(b.extra_stats.get(PLAN)?, packet)?.min(fee);
    (debit == fee || shops.order_budget(b)? >= fee - debit).then_some(debit)
}

pub(super) fn after_debit(b: &mut BotState, id: u32, packet: &[f64]) {
    if let Some(plan) = b.extra_stats.get_mut(PLAN)
        && plan["item"].as_u64() == Some(u64::from(id))
        && allowance(plan, packet).is_none()
        && let Some(row) = plan.as_object_mut()
    {
        clear_choice(row);
    }
}
