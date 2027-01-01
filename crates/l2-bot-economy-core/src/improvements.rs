//! BotImprovementPolicy and EconomicValuation. Pure decisions use a stable
//! tendency roll. The outcome of a paid attempt is a separate game roll.
use crate::price_belief::tendency_roll;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cost {
    pub count: f64,
    pub reach: f64,
    pub loss_chance: f64,
}

/// Expected expenditure for the entire goal, including every return to
/// zero on a blessed miss. No per-level vector for uncapped enchant configs.
pub fn enchant_cost(from: i32, to: i32, safe: i32, chance: f64, blessed: bool) -> Option<Cost> {
    if from < 0 || to <= from || to > i32::from(i16::MAX) || !chance.is_finite() {
        return None;
    }
    let safe = safe.max(0);
    let floor = from.max(safe).min(to);
    let p = (chance / 100.).clamp(0., 1.);
    let mut count = f64::from(floor - from);
    let mut reach = 1.;
    if floor < to {
        if p == 1. {
            count += f64::from(to - floor);
        } else if blessed {
            if p == 0. {
                return None;
            }
            // T(n) is the mean number to reach n from zero. Then
            // T(n+1)=(1+T(n))/p, and each marginal cost grows by 1/p.
            let first = (1. + f64::from(safe) * (1. - p)) / p;
            let first_needed = first / p.powi(floor - safe);
            let n = f64::from(to - floor);
            count += first_needed * (-n * p.ln()).exp_m1() / (-p.ln()).exp_m1();
        } else {
            reach = p.powi(to - floor);
            count += if p == 0. {
                1.
            } else {
                -(f64::from(to - floor) * p.ln()).exp_m1() / (1. - p)
            };
        }
    }
    count.is_finite().then_some(Cost {
        count,
        reach,
        loss_chance: 1. - reach,
    })
}

pub fn stuck_cost(replacement: f64, retained_income: f64) -> f64 {
    if retained_income >= 1. || replacement <= 0. {
        return 0.;
    }
    if retained_income <= 0. {
        return f64::INFINITY;
    }
    replacement / retained_income
}

#[derive(Clone, Copy, Debug)]
pub struct Valuation {
    pub hourly: f64,
    pub horizon: f64,
    pub death_hours: f64,
    pub caution: f64,
    pub resilience: f64,
    pub frustration: f64,
    pub progression: bool,
}
impl Valuation {
    pub fn power_weight(&self) -> f64 {
        (if self.progression { 1. } else { 0.5 }) + self.caution
    }
    pub fn risk_weight(&self) -> f64 {
        (1. + self.caution) / (0.5 + self.resilience) * (1. + self.frustration.max(0.))
    }
    pub fn gain(&self, attack: f64, defence: f64) -> f64 {
        let power = self.power_weight();
        (attack.max(0.) + defence.max(0.) * self.death_hours) * self.horizon * power
    }
    pub fn weight(&self, benefit: f64, cost: Cost, price: f64, loss: f64) -> Option<f64> {
        if self.hourly <= 0. || benefit <= 0. || price <= 0. || cost.reach <= 0. {
            return None;
        }
        let risk = self.risk_weight();
        let hours = (price * cost.count + loss * risk) / self.hourly;
        let score = benefit * cost.reach / hours.max(1. / 3600.);
        (score.is_finite() && hours.is_finite()).then_some(score.max(0.001))
    }
}

/// The final option, with weight one, is to stop. Re-evaluating the same
/// goal while walking or after a reload cannot reroll that choice.
pub fn choose(owner: i64, object: i64, from: i32, to: i32, weights: &[f64]) -> Option<usize> {
    if weights.is_empty() || weights.iter().any(|v| !v.is_finite() || *v <= 0.) {
        return None;
    }
    let total = 1. + weights.iter().sum::<f64>();
    let mut draw = tendency_roll(&[
        Some(&owner.to_string()),
        Some(&object.to_string()),
        Some(&from.to_string()),
        Some(&to.to_string()),
        Some("enchant"),
    ]);
    weights.iter().position(|&w| {
        draw -= 0.02 / (weights.len() + 1) as f64 + 0.98 * w / total;
        draw < 0.
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_failures_end_the_chain_and_blessed_failures_restart_it() {
        let c = enchant_cost(2, 5, 3, 50., false).unwrap();
        assert_eq!((c.count, c.reach, c.loss_chance), (2.5, 0.25, 0.75));
        let c = enchant_cost(3, 5, 3, 50., true).unwrap();
        assert!((c.count - 15.).abs() < 1e-10);
        assert_eq!((c.reach, c.loss_chance), (1., 0.));
        assert!((enchant_cost(4, 5, 3, 50., true).unwrap().count - 10.).abs() < 1e-10);
        assert_eq!(stuck_cost(150., 0.25), 600.);
        assert_eq!(stuck_cost(150., 1.), 0.);
        assert!(!stuck_cost(80., 0.).is_finite());
    }

    #[test]
    fn matches_js_affine_recurrence_for_all_three_attempt_goals() {
        for safe in [0, 3, 4] {
            for chance in [0.4, 0.52, 0.54, 0.66, 0.75, 0.95, 1.] {
                for from in 0..=12 {
                    for to in from + 1..=from + 3 {
                        let (mut a, mut b) = (0., 0.);
                        let mut start = (0., 0.);
                        for n in (0..to).rev() {
                            let p = if n < safe { 1. } else { chance };
                            a = 1. + p * a;
                            b = 1. - p + p * b;
                            if n == from {
                                start = (a, b);
                            }
                        }
                        let expected = start.0 + start.1 * (a / (1. - b));
                        let c = enchant_cost(from, to, safe, chance * 100., true).unwrap();
                        assert!(
                            (c.count / expected - 1.).abs() < 1e-9,
                            "{from} {to} {safe} {chance} {expected} {}",
                            c.count
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn refuses_unreachable_renewals_and_handles_zero_chance_safe_steps() {
        assert_eq!(enchant_cost(2, 4, 4, 0., true).unwrap().count, 2.);
        assert_eq!(enchant_cost(3, 4, 3, 0., false).unwrap().reach, 0.);
        for p in [0., f64::NAN, f64::INFINITY] {
            assert!(enchant_cost(3, 4, 3, p, true).is_none());
        }
        assert!(enchant_cost(32000, 32001, 3, 40., true).is_none());
        assert_eq!(enchant_cost(32000, 32001, 3, 100., true).unwrap().count, 1.);
        assert!(enchant_cost(2, 2, 3, 50., true).is_none());
    }
    #[test]
    fn js_tendency_gives_every_scroll_and_stopping_a_share() {
        let choose_one = |owner| choose(owner, 4578, 3, 5, &[1., 4.]);
        assert_eq!(choose_one(197), Some(0)); // JS 0.00970651
        assert_eq!(choose_one(611), Some(1)); // JS 0.69991114
        assert_eq!(choose_one(2000012), None); // JS 0.9843593
        assert_eq!(choose_one(2000013), None); // JS 0.8642836
        assert!(choose(197, 4578, 3, 5, &[]).is_none());
    }
}
