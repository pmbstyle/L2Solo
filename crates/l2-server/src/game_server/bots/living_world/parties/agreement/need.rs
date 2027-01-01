//! A party reads the last personal wish projection; looking at loot must
//! never launch a fresh counter search or replace the hunter's saved plan.
use super::*;
use l2_bot_population_core::cold_economy_ops::personal_usefulness;
use l2_bot_travel_core::persona_pk::understanding;

pub(super) fn score(world: &LoadedWorldData, (b, pending): Recipient<'_>, item: u32) -> f64 {
    let direct = b
        .extra_stats
        .get("equipmentPlan")
        .filter(|p| p["status"] == "active" && p["target"]["selfId"] == item);
    let wishes = b
        .extra_stats
        .get("nativePurchase")
        .and_then(|p| p.get("usefulness"))
        .and_then(Value::as_array);
    if direct.is_none() && wishes.is_none() {
        return 0.;
    }
    let mut projected = None;
    let mut held = || {
        *projected.get_or_insert_with(|| {
            pending
                .iter()
                .filter(|r| r.self_id == item)
                .fold(objectives::owns(b, item), |n, r| {
                    n.saturating_add(i64::try_from(r.amount).unwrap_or(i64::MAX))
                })
        })
    };
    let mut hours = 0f64;
    for row in wishes.into_iter().flatten().take(40) {
        if row[0] == item && held() < row[1].as_i64().unwrap_or_default() {
            hours = hours.max(row[2].as_f64().unwrap_or_default());
        }
    }
    if let Some(p) = direct
        && held() <= p["heldAtStart"].as_i64().unwrap_or_default()
    {
        hours = hours.max(p["valueHours"].as_f64().unwrap_or_default());
        // A newly generated hunter may have no learned income rate yet.
        // Use the published equipment need only while the slot still improves.
        if hours <= 0.
            && let Some(piece) = economy::gear_item(world, item)
            && gear_loot::candidate(world, b, pending, &piece).is_some()
        {
            let price = b
                .extra_stats
                .get("money")
                .and_then(|v| v[1].as_f64())
                .filter(|v| *v > 0.)
                .unwrap_or(1.);
            hours = piece.price.max(0.) * price;
        }
    }
    if hours <= 0. || !hours.is_finite() {
        return 0.;
    }
    let Some(p) = b.persona else {
        return hours;
    };
    let skill = understanding(
        p.drive,
        p.traits.caution,
        p.inclinations.speculation,
        b.id as f64,
    );
    personal_usefulness(hours, &b.id.to_string(), &item.to_string(), skill, true).max(0.)
}
