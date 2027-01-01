//! JS stockAllowance. The operating reserve backs an outing even if
//! another wish owns all free money. Excess drinks and recall scrolls
//! need their own allocation. A store may reprice before delivery.
use super::*;
use l2_bot_economy_core::price_belief::{
    self as funding_math, SpendableInput, SpendableOptions, payable_core, quote_scale,
};

/// Applies only to a personal refill. Clan and raid procurement have
/// their own buyer and custody checks.
pub(in crate::game_server::bots::living_world::economy) fn allowed(
    b: &BotState,
    id: u32,
    price: i64,
    want: i64,
) -> i64 {
    if price <= 0 || want <= 0 {
        return 0;
    }
    let Some(plan) = b.provisions.as_ref() else {
        return want;
    };
    let (estimate, i) = if id == plan.rates.shots {
        (plan.context.prices[5], 0)
    } else if id == plan.rates.potion {
        (plan.context.prices[3], 1)
    } else if id == routes::SCROLL {
        (plan.context.prices[4], 2)
    } else {
        return want;
    };
    let Some(kit) = read(b) else {
        return want;
    };
    let line = [kit.shots, kit.potions, kit.scrolls][i];
    let quote = price as f64;
    let mut buf = [0.; funding_math::MONEY_QUEUE + 4 * funding_math::MONEY_ROWS + 2];
    fn money<'a>(b: &BotState, reserve: f64, buf: &'a mut [f64]) -> Option<&'a [f64]> {
        let a = b.extra_stats.get("money")?.as_array()?;
        let dest = buf.get_mut(..a.len())?;
        for (y, x) in dest.iter_mut().zip(a) {
            *y = x.as_f64()?;
        }
        if !funding_math::has_money(dest) {
            return None;
        }
        // A new weapon can raise the kit floor before the gear review.
        dest[2] = dest[2].max(reserve);
        Some(dest)
    }
    let packet = money(b, kit.reserve, &mut buf);
    let options = SpendableOptions {
        item_id: id,
        survival_cost: line.kit_cost(Some(quote)),
        survival_share: Some(line.kit_cost(None)),
        quote_scale: Some(quote_scale(estimate, quote)),
        side: (id == routes::SCROLL).then_some(line.benefit / quote),
        ..Default::default()
    };
    let spend = payable_core(
        &SpendableInput {
            adena: b.adena as f64,
            escrow: 0.,
            clan_credit: funding::clan_credit(b),
            operating_reserve: kit.reserve,
            money_packet: packet,
            raid_budget: None,
            options,
        },
        0.,
    );
    want.min(line.missing()).min(spend as i64 / price).max(0)
}
