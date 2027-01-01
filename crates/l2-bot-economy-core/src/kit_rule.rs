//! Pure stock and load decisions shared by field planning and town counters.
//! Keep the metered use separate from the nine values in stats.kitRates.
//! A price quote changes what we spend, never the number of hours we can carry.

const RESERVE: f64 = 0.1;

fn positive(v: f64) -> f64 {
    if v.is_finite() { v.max(0.) } else { 0. }
}

/// StatsPacket.roundRate uses toPrecision(3), with exact ties taken up.
/// Rust's decimal formatter rounds to even. A binary tie at the requested
/// precision can occur only if the denominator divides 2^(places+1).
pub fn round_rate(n: f64) -> f64 {
    let n = positive(n);
    if n == 0. {
        return n;
    }
    let places = 2 - n.log10().floor() as i32;
    if (0..=4).contains(&places) && (n * (2u32 << places) as f64).fract() == 0. {
        let scale = 10u32.pow(places as u32) as f64;
        return (n * scale).round() / scale;
    }
    if (-15..0).contains(&places) {
        let unit = 10u64.pow((-places) as u32) as f64;
        if n % unit == unit * 0.5 {
            return (n / unit).round() * unit;
        }
    }
    format!("{n:.2e}").parse().unwrap_or(n)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    #[default]
    Bare,
    Owned,
    Refill,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rates {
    pub shots: u32,
    pub shot_benefit: f64,
    pub verdict: Verdict,
    pub potion: u32,
    pub rest_use: f64,
    pub potion_benefit: f64,
    pub scroll_hours: Option<f64>,
    pub bag_hours: f64,
    pub gap_hours: f64,
}

impl Rates {
    pub fn rounded(self) -> Self {
        Self {
            shot_benefit: round_rate(self.shot_benefit),
            rest_use: round_rate(self.rest_use),
            potion_benefit: round_rate(self.potion_benefit),
            scroll_hours: self.scroll_hours.map(round_rate),
            bag_hours: (positive(self.bag_hours) * 10. + 1e-9).floor() / 10.,
            gap_hours: round_rate(self.gap_hours),
            ..self
        }
    }

    pub fn packet(self) -> [f64; 9] {
        self.rounded().as_row()
    }

    /// No conversion or formatting needed when publishing a reviewed row.
    pub fn as_row(&self) -> [f64; 9] {
        let r = self;
        [
            r.shots.into(),
            r.shot_benefit,
            r.verdict as u8 as f64,
            r.potion.into(),
            r.rest_use,
            r.potion_benefit,
            r.scroll_hours.unwrap_or(-1.),
            r.bag_hours,
            r.gap_hours,
        ]
    }

    pub fn decode(p: &[f64]) -> Option<Self> {
        let &[
            shots,
            shot_benefit,
            verdict,
            potion,
            rest_use,
            potion_benefit,
            scroll,
            bag_hours,
            gap_hours,
        ] = p
        else {
            return None;
        };
        if p.iter().any(|n| !n.is_finite())
            || shots != shots as u32 as f64
            || potion != potion as u32 as f64
            || [shot_benefit, rest_use, potion_benefit, bag_hours, gap_hours]
                .iter()
                .any(|v| *v < 0.)
            || scroll < 0. && scroll != -1.
        {
            return None;
        }
        Some(Self {
            shots: shots as u32,
            shot_benefit,
            verdict: match verdict {
                0. => Verdict::Bare,
                1. => Verdict::Owned,
                2. => Verdict::Refill,
                _ => return None,
            },
            potion: potion as u32,
            rest_use,
            potion_benefit,
            scroll_hours: (scroll >= 0.).then_some(scroll),
            bag_hours,
            gap_hours,
        })
    }
}

/// Supply the free slots after sales and new stock stacks. The free load
/// excludes the two stacks being sized. Keep room for rounding up each one.
#[derive(Clone, Copy, Debug)]
pub struct Outing {
    pub free_slots: i64,
    pub stacks_per_hour: f64,
    pub free_load: f64,
    pub drop_load_per_hour: f64,
}

impl Outing {
    pub fn hours(&self, stock: [(f64, f64); 2]) -> f64 {
        if self.free_slots <= 0 {
            return 0.;
        }
        let slots = if self.stacks_per_hour > 0. {
            self.free_slots as f64 / self.stacks_per_hour
        } else {
            f64::INFINITY
        };
        let mut weight = positive(self.drop_load_per_hour);
        let mut room = self.free_load;
        for (rate, mass) in stock {
            let mass = positive(mass);
            weight += positive(rate) * mass * (1. + RESERVE);
            if rate > 0. {
                room -= mass;
            }
        }
        if !(room > 0.) {
            0.
        } else if weight > 0. {
            slots.min(room / weight)
        } else {
            slots
        }
    }
}

pub fn target(rate: f64, hours: f64) -> i64 {
    (positive(rate) * positive(hours) * (1. + RESERVE) - 1e-9).ceil() as i64
}

/// One physical stock. The shot count includes compatible beginner units.
/// A missing list price falls back to the supplied market estimate.
#[derive(Debug, Default, Clone, Copy)]
pub struct Counter {
    pub held: i64,
    pub estimate: f64,
    pub list: f64,
}

impl Counter {
    fn unit(self) -> f64 {
        if self.list.is_finite() && self.list > 0. {
            self.list
        } else {
            positive(self.estimate)
        }
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Bag {
    pub shots: Counter,
    pub potions: Counter,
    pub scrolls: Counter,
    pub hour: f64,
    pub wallet: f64,
    pub closed: bool,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Usage {
    pub shots: f64,
    pub potions: f64,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Stock {
    pub current: i64,
    /// The one-hour survival line. Only going below this can start a trip.
    pub line: i64,
    pub survival_target: i64,
    /// The survival stock for the whole outing, paid from the reserve.
    pub refill: i64,
    /// Includes extra drinks to shorten rests when affordable.
    pub target: i64,
    pub list: f64,
    pub benefit: f64,
    pub rate: f64,
}

impl Stock {
    pub fn below_line(self) -> i64 {
        (self.survival_target - self.current).max(0)
    }
    pub fn optional(self) -> i64 {
        (self.target - self.current.max(self.survival_target)).max(0)
    }
    pub fn missing(self) -> i64 {
        (self.target - self.current).max(0)
    }
    pub fn kit_cost(self, quote: Option<f64>) -> f64 {
        (self.refill - self.current).max(0) as f64
            * quote
                .filter(|p| p.is_finite() && *p > 0.)
                .unwrap_or(self.list)
    }
    fn new(
        item: Counter,
        rated: bool,
        rate: f64,
        can_refill: bool,
        hours: f64,
        benefit: f64,
    ) -> Self {
        let current = item.held.max(0);
        let line = positive(rate).ceil() as i64;
        let desired = line.max(target(rate, hours));
        Self {
            current,
            line,
            rate,
            survival_target: if !rated {
                current
            } else if can_refill {
                line
            } else {
                line.min(current)
            },
            refill: if can_refill { desired } else { 0 },
            target: if !rated {
                current
            } else if can_refill {
                desired
            } else {
                desired.min(current)
            },
            list: item.unit(),
            benefit: positive(benefit),
        }
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Kit {
    pub shots: Stock,
    pub potions: Stock,
    pub scrolls: Stock,
    pub reserve: f64,
}

pub fn read(rates: Option<Rates>, usage: Usage, bag: Bag) -> Kit {
    let rated = rates.is_some();
    let r = rates.unwrap_or_default();
    let charge = r.verdict == Verdict::Refill || r.verdict == Verdict::Owned && bag.shots.held > 0;
    let fire = if charge { positive(usage.shots) } else { 0. };
    let drink = if rated { positive(usage.potions) } else { 0. };
    let rest = positive(r.rest_use);
    let shots = Stock::new(
        bag.shots,
        rated,
        fire,
        r.verdict == Verdict::Refill,
        r.bag_hours,
        if fire > 0. { r.shot_benefit } else { 0. },
    );
    let mut potions = Stock::new(
        bag.potions,
        rated,
        drink,
        rated,
        r.bag_hours,
        if drink + rest > 0. {
            r.potion_benefit
        } else {
            0.
        },
    );
    let reserve = shots.list * shots.refill as f64 + potions.list * potions.refill as f64;
    if rest > 0. {
        let cap = potions.current.saturating_add(
            ((positive(bag.wallet) - reserve).max(0.) / positive(bag.potions.estimate).max(1.))
                .floor() as i64,
        );
        potions.target = potions
            .target
            .max(cap.min(target(drink + rest, r.bag_hours)));
    }
    let current = bag.scrolls.held.max(0);
    let saved = positive(r.scroll_hours.unwrap_or_default());
    let target = if rated {
        i64::from(
            !bag.closed
                && (current >= 1 || saved * positive(bag.hour) > positive(bag.scrolls.estimate)),
        )
    } else {
        current
    };
    let scrolls = Stock {
        current,
        target,
        list: bag.scrolls.unit(),
        benefit: if current < target { saved } else { 0. },
        ..Stock::default()
    };
    Kit {
        shots,
        potions,
        scrolls,
        reserve,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packet_rounds_like_positive_to_precision_and_never_up_to_the_next_tenth() {
        for (input, want) in [
            (1.125, 1.13),
            (0.0625, 0.0625),
            (0.03125, 0.0313),
            (1.005, 1.),
            (0.001225, 0.00122),
            (1925., 1930.),
            (999.5, 1000.),
            (10.15, 10.2),
        ] {
            assert_eq!(round_rate(input), want, "{input}");
        }
        let rates = Rates {
            shots: 1463,
            potion: 1061,
            verdict: Verdict::Owned,
            shot_benefit: 0.00012681,
            bag_hours: 2.39999,
            ..Rates::default()
        };
        assert_eq!(rates.rounded().bag_hours, 2.3);
        assert_eq!(Rates::decode(&rates.packet()), Some(rates.rounded()));
        for (i, x) in [(3, 1.5), (6, -2.), (1, -1.), (2, 3.), (8, f64::INFINITY)] {
            let mut bad = rates.packet();
            bad[i] = x;
            assert_eq!(Rates::decode(&bad), None);
        }
    }
    #[test]
    fn both_caps_and_whole_units_are_respected() {
        let o = Outing {
            free_slots: 15,
            stacks_per_hour: 4.,
            free_load: 5000.,
            drop_load_per_hour: 65.,
        };
        for rate in [0., 0.02, 1., 19.25, 255., 2800.] {
            let hours = o.hours([(rate, 2.), (5.1, 5.)]);
            assert!(hours <= 3.75);
            let load = (target(rate, hours) * 2 + target(5.1, hours) * 5) as f64;
            assert!(load + hours * 65. <= 5000.);
        }
        assert_eq!(target(100., 1.), 110);
        assert_eq!(Outing { free_slots: 0, ..o }.hours([(0., 0.); 2]), 0.);
        assert_eq!(
            Outing { free_load: 5., ..o }.hours([(30., 6.), (0., 0.)]),
            0.
        );
    }
    #[test]
    fn list_reserve_survives_owned_stock_and_only_missing_units_get_quoted() {
        let input = Bag {
            shots: Counter {
                held: 78,
                estimate: 5.,
                list: 4.,
            },
            potions: Counter {
                held: 0,
                estimate: 12.,
                list: 10.,
            },
            wallet: 921.,
            ..Bag::default()
        };
        let usage = Usage {
            shots: 100.,
            potions: 1.1,
        };
        let rates = Rates {
            shots: 1463,
            potion: 1061,
            verdict: Verdict::Refill,
            rest_use: 40.,
            bag_hours: 2.,
            ..Rates::default()
        };
        let k = read(Some(rates), usage, input);
        assert_eq!(k.reserve, 910.);
        assert_eq!(k.shots.below_line(), 22);
        assert_eq!(k.shots.kit_cost(None), 142. * 4.);
        assert_eq!(k.shots.kit_cost(Some(5.)), 142. * 5.);
        assert_eq!(k.potions.target, 3);
        let rest = read(
            Some(rates),
            usage,
            Bag {
                wallet: 980.,
                ..input
            },
        );
        assert_eq!(rest.potions.target, 5);
        assert_eq!(rest.potions.refill, 3);
        assert_eq!(rest.potions.below_line(), 2);
        assert_eq!(rest.potions.optional(), 3);
        assert_eq!(rest.reserve, k.reserve);
    }
}
