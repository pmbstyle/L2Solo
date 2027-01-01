//! WishProviders adds a stock root only below a one-hour line. The
//! survival reserve may pay its full cost. A small or partial purchase
//! that cannot carry the trip can still ride on another town visit.
use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Request {
    pub key: &'static str,
    pub offer: Offer,
    pub reserved: f64,
    pub hours: f64,
    pub cost: f64,
    pub travel: bool,
    pub ms: i64,
}

fn carried(cost: f64, fees: f64, hours: f64, money: f64, benefit: f64, share: f64) -> bool {
    let road = fees * money + hours;
    road <= cost * money && (share >= 1. || benefit > (1. - share) * road)
}

pub(super) fn collect(
    w: &LoadedWorldData,
    shops: &Suppliers,
    b: &BotState,
    t: Terms,
    weight: f64,
) -> Vec<Request> {
    let mut out = Vec::new();
    let Some(kit) = kit::read(b) else {
        return out;
    };
    if b.clan_duty() || b.observing_raid.is_some() || b.ordinary_party() {
        return out;
    }
    let Some([_, sh, po, _]) = Need::current(b) else {
        return out;
    };
    for (key, n, s) in [
        ("stock:shots", sh, kit.shots),
        ("stock:potions", po, kit.potions),
    ] {
        if s.below_line() == 0 || n.id == 0 || s.benefit <= 0. || n.missing <= 0 {
            continue;
        }
        let Some(mut q) = shops
            .quote(b, n.id)
            .into_iter()
            .chain(
                shops
                    .workshops
                    .find(b, n.id, n.minimum)
                    .or_else(|| shops.workshops.quote(b, n.id)),
            )
            .filter(|q| q.available > 0 && q.price > 0 && b.shot_budget.funds(q.id, q.price))
            .min_by_key(|q| (q.price, distance(b, q.at) as i64))
        else {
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
        let fee = route.fee();
        let amount = ammo::capacity(w, b, n.id, n.missing.min(q.available));
        if amount <= 0 {
            continue;
        }
        let cost = q.price as f64 * amount as f64;
        let hours = amount as f64 * s.benefit * weight;
        let reserved = cost.min(s.kit_cost(None)).min(t.wallet.max(0) as f64);
        let affordable = amount.min(t.wallet.saturating_sub(fee).max(0) / q.price);
        let travel = affordable > 0
            && carried(
                affordable as f64 * q.price as f64,
                fee as f64,
                route.duration as f64 / 3_600_000.,
                t.hour.recip(),
                hours * affordable as f64 / n.missing as f64,
                affordable as f64 / n.missing as f64,
            );
        q.available = amount;
        out.push(Request {
            key,
            offer: q,
            reserved,
            hours,
            cost: cost + fee as f64,
            travel,
            ms: route.duration,
        });
    }
    out
}

impl Request {
    pub(super) fn wish(self, tier: f64) -> Wish {
        let mut wish = Wish::new(self.key.into(), self.offer.id, self.cost, self.hours);
        wish.reserved = self.reserved;
        wish.progression_priority = tier;
        wish
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_side_purchase_cannot_pay_for_its_own_outing() {
        assert!(!carried(150., 0., 0.01, 0.00001, 1., 1.));
        assert!(carried(1000., 100., 0.003, 0.00001, 1., 1.));
        assert!(!carried(1000., 100., 0.003, 0.00001, 0.001, 0.5));
        assert!(carried(1000., 100., 0.003, 0.00001, 0.003, 0.5));
    }
}
