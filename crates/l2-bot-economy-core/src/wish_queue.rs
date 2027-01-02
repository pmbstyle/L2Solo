//! Cash allocation shared by the runtime and the public stats packet.
//! Mirrors WishNetwork.moneyQueue. The first viable unfunded wish stops
//! smaller ones spending its savings. An unavailable offer never holds cash.
use crate::price_belief::{PacketWish, packet_from_rows};

pub mod choice;
pub mod receipt;

#[derive(Clone, Debug)]
pub struct Wish {
    pub key: String,
    pub item_id: u32,
    pub price: f64,
    pub value_hours: f64,
    /// Already paid by the survival reserve.
    pub reserved: f64,
    pub progression_priority: f64,
    /// A required piece can reach the floor only up to its own worth.
    pub worth: Option<f64>,
    pub supported: bool,
    pub resolved: bool,
}

impl Wish {
    pub fn new(key: String, item_id: u32, price: f64, value_hours: f64) -> Self {
        Self {
            key,
            item_id,
            price,
            value_hours,
            reserved: 0.,
            progression_priority: 0.,
            worth: None,
            supported: true,
            resolved: true,
        }
    }
}

#[derive(Debug)]
pub struct Allocation {
    pub queue: Vec<PacketWish>,
    pub available: f64,
    pub money_price: f64,
    gap: Option<usize>,
}

impl Allocation {
    pub fn gap(&self) -> Option<&PacketWish> {
        self.gap.and_then(|i| self.queue.get(i))
    }
    pub fn packet(&self, hour_adena: f64, reserve: f64) -> Vec<f64> {
        // Only money_queue sets the cutoff. A reserve-paid offer can
        // sort first but fail the value floor. Unlike a cash shortfall,
        // that does not stop a later, profitable purchase being funded.
        packet_from_rows(
            self.money_price,
            self.gap(),
            self.queue.iter(),
            hour_adena,
            reserve,
        )
    }
}

struct Ranked {
    priority: f64,
    pays: bool,
    row: PacketWish,
}

pub fn money_queue(
    wishes: impl IntoIterator<Item = Wish>,
    wallet: f64,
    refill_reserve: f64,
    floor: f64,
) -> Allocation {
    let mut available = (wallet.max(0.) - refill_reserve.max(0.)).max(0.);
    let floor = floor.max(0.);
    let mut ranked: Vec<_> = wishes
        .into_iter()
        .filter(|w| {
            w.value_hours > 0. && w.price > 0. && w.value_hours.is_finite() && w.price.is_finite()
        })
        .map(|w| {
            let required = w.progression_priority > 0.;
            let value = if required {
                w.value_hours
                    .max(w.price.min(w.worth.unwrap_or(f64::INFINITY)) * floor)
            } else {
                w.value_hours
            };
            let ratio = value / w.price;
            Ranked {
                priority: w.progression_priority.max(0.),
                pays: ratio >= floor || (required && value >= w.price * floor),
                row: PacketWish {
                    key: w.key,
                    item_id: w.item_id,
                    price: w.price,
                    reserved: w.reserved,
                    supported: w.supported,
                    resolved: w.resolved,
                    funded: false,
                    ratio,
                },
            }
        })
        .collect();
    // Native root keys contain lower-case ASCII, decimal IDs and colons.
    // Stable order also keeps the caller's order for identical keys.
    ranked.sort_by(|a, b| {
        b.priority
            .total_cmp(&a.priority)
            .then_with(|| (b.row.cash_charge() == 0.).cmp(&(a.row.cash_charge() == 0.)))
            .then_with(|| b.row.ratio.total_cmp(&a.row.ratio))
            .then_with(|| a.row.key.cmp(&b.row.key))
    });
    let mut gap = None;
    let mut waiting = None;
    let mut money_price = floor;
    let mut queue: Vec<PacketWish> = Vec::with_capacity(ranked.len());
    for Ranked {
        priority,
        pays,
        mut row,
    } in ranked
    {
        if !row.fundable() || !pays {
            if pays
                && priority > 0.
                && waiting.is_none_or(|i: usize| {
                    queue[i].key.starts_with("stock:") && !row.key.starts_with("stock:")
                })
            {
                waiting = Some(queue.len());
            }
        } else if gap.is_none() {
            let charge = row.cash_charge();
            if charge <= available {
                row.funded = true;
                available -= charge;
            } else {
                money_price = money_price.max(row.ratio);
                gap = Some(queue.len());
            }
        }
        queue.push(row);
    }
    Allocation {
        queue,
        money_price,
        available,
        gap: gap.or(waiting),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::price_belief::{decode_money_packet, root_id};
    fn wish(key: &str, cost: f64, payoff: f64) -> Wish {
        Wish::new(key.into(), 1, cost, payoff)
    }

    #[test]
    fn first_unfunded_purchase_holds_the_rest_of_the_wallet() {
        let decide = |wallet| {
            money_queue(
                [
                    wish("sword", 100., 10.),
                    wish("armor", 200., 15.),
                    wish("gift", 10., 0.5),
                ],
                wallet,
                50.,
                0.,
            )
        };
        let result = decide(250.);
        assert_eq!(
            result.queue.iter().map(|r| r.funded).collect::<Vec<_>>(),
            [true, false, false]
        );
        assert_eq!((result.available, result.money_price), (100., 15. / 200.));
        assert_eq!(result.gap().unwrap().key, "armor");
        assert_eq!(decide(1000.).money_price, 0.);
    }

    #[test]
    fn unsupported_interest_never_truncates_a_funded_packet() {
        let mut dream = wish("dream", 10., 100.);
        dream.supported = false;
        let result = money_queue(
            [dream, wish("bread", 4., 5.), wish("boots", 6., 3.)],
            8.,
            0.,
            0.01,
        );
        assert_eq!(
            (result.available, result.gap().unwrap().key.as_str()),
            (4., "boots")
        );
        let (header, funded) = decode_money_packet(&result.packet(100., 0.)).unwrap();
        assert_eq!(header.first_unfunded_price, 6.);
        assert_eq!(funded.len(), 1);
        assert_eq!(funded[0].root_id, root_id("bread"));
        assert_eq!(funded[0].cumulative, 4.);
    }

    #[test]
    fn protected_refill_precedes_an_unfunded_milestone_and_never_costs_twice() {
        let mut refill = wish("stock:shots", 80., 0.01);
        refill.reserved = 80.;
        refill.progression_priority = 1.;
        let mut sword = wish("power:123:7", 800., 4.);
        sword.progression_priority = 1.;
        let result = money_queue([sword.clone(), refill.clone()], 820., 80., 0.001);
        assert_eq!(result.queue[0].key, "stock:shots");
        assert!(result.queue[0].funded);
        assert_eq!(result.available, 740.);
        assert_eq!(result.gap().unwrap().key, "power:123:7");
        let result = money_queue([sword, refill], 880., 80., 0.001);
        assert_eq!(result.available, 0.);
        assert!(result.gap().is_none());
        let (_, rows) = decode_money_packet(&result.packet(1000., 80.)).unwrap();
        assert_eq!((rows[0].cumulative, rows[1].cumulative), (0., 800.));
    }

    #[test]
    fn an_unavailable_mandatory_kit_can_be_the_saving_goal_but_not_an_overpriced_exchange() {
        let mut sword = wish("power:15:7", 80., 0.01);
        sword.progression_priority = 1.;
        sword.resolved = false;
        let mut stock = wish("stock:shots", 1., 4.);
        stock.progression_priority = 2.;
        stock.supported = false;
        let mut exchange = wish("power:20:7", 300., 0.1);
        exchange.worth = Some(100.);
        exchange.progression_priority = 3.;
        let result = money_queue(
            [exchange, stock, sword, wish("boots", 10., 3.)],
            10.,
            0.,
            0.1,
        );
        assert_eq!(result.gap().unwrap().key, "power:15:7");
        assert!(!result.queue[0].funded);
        assert_eq!(result.available, 0.);
        assert_eq!(result.money_price, 0.1);
        assert!(result.queue[3].funded);
    }

    #[test]
    fn zero_value_and_invalid_inputs_cannot_hold_money() {
        let result = money_queue(
            [
                wish("zero", 30., 0.),
                wish("free", 0., 1.),
                wish("bad", f64::NAN, 1.),
                wish("low", 1000., 0.5),
            ],
            50000.,
            0.,
            0.001,
        );
        assert_eq!(result.queue.len(), 1);
        assert_eq!(result.available, 50000.);
        assert!(result.gap().is_none());
    }
}
