//! ClanHall/Policy and ClanEconomyContext. All prices are in whole Adena.
//! An offer includes an explicit two-week reserve for the desired functions.
use crate::clan_hall::{clan_hall_function_fee, clan_hall_grade_levels};

pub fn magic_user(class: u32) -> bool {
    matches!(class, 10..=18 | 25..=31 | 38..=44 | 49..=52 | 94..=98 | 103..=105 | 110..=112 | 115 | 116)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Functions {
    pub support: i64,
    pub hp: i64,
    pub mp: i64,
    pub exp: i64,
    pub teleport: i64,
    pub item: i64,
}

impl Functions {
    pub fn desired(grade: i64, average: f64, magic: bool) -> Self {
        let step = usize::from(average >= 40.) + usize::from(average >= 60.);
        let pick = |kind| {
            clan_hall_grade_levels(grade, kind)
                .get(step)
                .copied()
                .unwrap_or_default()
        };
        Self {
            support: if grade == 3 && step == 2 {
                8
            } else {
                pick("support")
            },
            hp: pick("hp"),
            mp: if magic { pick("mp") } else { 0 },
            ..Self::default()
        }
    }
    pub fn daily(self) -> i64 {
        [
            ("support", self.support),
            ("hp", self.hp),
            ("mp", self.mp),
            ("exp", self.exp),
            ("teleport", self.teleport),
            ("item", self.item),
        ]
        .iter()
        .filter_map(|&(k, v)| clan_hall_function_fee(k, v))
        .sum()
    }
    pub fn reserve(self, weekly: i64) -> i64 {
        weekly
            .max(0)
            .saturating_mul(2)
            .saturating_add(self.daily() * 14)
    }
    /// The first rent is collected on transfer. Activation charges the
    /// fee difference once, so the whole upgrade chain costs one day.
    /// Neither expense can come out of the post-activation reserve.
    pub fn purchase_reserve(self, weekly: i64) -> i64 {
        self.reserve(weekly)
            .saturating_add(weekly.max(0))
            .saturating_add(self.daily())
    }

    pub fn next(mut self, desired: Self) -> Option<Self> {
        if self.support < desired.support {
            self.support = desired.support;
        } else if self.hp < desired.hp {
            self.hp = desired.hp;
        } else if self.mp < desired.mp {
            self.mp = desired.mp;
        } else {
            return None;
        }
        Some(self)
    }
    pub fn recovery(self) -> f64 {
        let pct = self.hp.max(self.mp).max(0) as f64;
        pct / (100. + pct)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Valuation {
    pub minimum: i64,
    pub reserve: i64,
    pub value_hours: f64,
    pub income_per_hour: f64,
}

impl Valuation {
    pub fn rank(self) -> f64 {
        self.value_hours / self.minimum.saturating_add(self.reserve).max(1) as f64
    }
    pub fn offer(self, free: i64) -> (i64, i64) {
        let purse = free.saturating_sub(self.reserve).max(0);
        let worth = if self.income_per_hour > 0. {
            (self.value_hours * self.income_per_hour).floor() as i64
        } else {
            purse
        };
        let planned = purse.min(worth).max(self.minimum);
        (planned, planned.saturating_add(self.reserve))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grades_rest_and_order_of_installation() {
        let goal = Functions::desired(3, 60., magic_user(103));
        assert_eq!((goal.support, goal.hp, goal.mp), (8, 180, 30));
        let s = Functions::default().next(goal).unwrap();
        assert_eq!(s.daily(), 52_000);
        let h = s.next(goal).unwrap();
        assert_eq!((h.hp, h.mp), (180, 0));
        assert_eq!(h.next(goal), Some(goal));
        let weekly = 500_000;
        let budget = goal.purchase_reserve(weekly);
        assert_eq!(budget - weekly - goal.daily(), goal.reserve(weekly));
        assert_eq!(goal.next(goal), None);
        assert_eq!(
            goal.reserve(100_000),
            200_000 + 14 * (52_000 + 2250 + 13_750)
        );
        assert_eq!(Functions::desired(1, 39., magic_user(45)).mp, 0);
        assert_eq!(Functions::desired(1, 40., false).support, 2);
        assert_eq!(Functions::desired(2, 60., true).hp, 200);
    }

    #[test]
    fn only_the_amount_after_reserve_can_be_bid() {
        let v = Valuation {
            minimum: 100,
            reserve: 41,
            value_hours: 1.26,
            income_per_hour: 100.,
        };
        assert_eq!(v.offer(80), (100, 141));
        assert_eq!(v.offer(147), (106, 147));
        assert_eq!(v.offer(180), (126, 167));
        assert_eq!(
            Valuation {
                income_per_hour: 0.,
                ..v
            }
            .offer(180),
            (139, 180)
        );
    }
}
