//! SpotEconomics.create. Expected income is deliberately kept separate
//! from a hunter's belief, which influences the decision but not the
//! subsequent test of whether the stay was productive.
use crate::{improvements::Valuation, price_belief::tendency_roll};

#[derive(Default, Clone, Copy, Debug)]
pub struct Hour {
    pub exp: f64,
    pub adena: f64,
    pub loot: f64,
    pub kills: f64,
    pub deaths: f64,
    pub shots: f64,
    pub potions: f64,
    pub production: f64,
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Sample {
    pub ms: f64,
    pub exp: f64,
    pub adena: f64,
    pub loot: f64,
    pub costs: f64,
    pub kills: f64,
}
impl Sample {
    pub fn calibration(self, table_exp: f64) -> Option<f64> {
        let multiple = self.exp.max(0.) / self.ms * 3_600_000. / table_exp;
        (self.ms > 0. && table_exp > 0. && multiple.is_finite()).then_some(multiple)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Reader<'a> {
    pub owner: &'a str,
    pub terms: Valuation,
    pub exp_hour: f64,
    pub money_price: f64,
    pub error: f64,
    pub calibration: f64,
    pub shot_price: f64,
    pub potion_price: f64,
    pub hunters: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct Evaluation {
    pub income: f64,
    pub expected: f64,
    pub exp: f64,
    pub kills: f64,
    pub deaths: f64,
    pub risk_hours: f64,
    pub costs: f64,
    pub shot_units: f64,
    pub potion_units: f64,
    pub value_hours: f64,
}

impl Evaluation {
    /// EquipmentIncomeRoute.search amortizes the walk over a half hour.
    pub fn score(&self, travel_ms: i64) -> Option<f64> {
        let value = self.value_hours / (1. + travel_ms.max(0) as f64 / 1_800_000.);
        (self.income > 0. && value > 0. && value.is_finite()).then_some(value)
    }
}

impl Reader<'_> {
    pub fn money_weight(&self) -> f64 {
        let money = (self.money_price * self.terms.hourly).max(1.);
        money / (money + self.terms.power_weight())
    }

    /// Pass a sample only for this spot under the same combat policy.
    /// Samples already reflect real competition and actual consumption.
    pub fn value(
        &self,
        spot: &str,
        hour: Hour,
        sample: Option<Sample>,
        death_fraction: Option<f64>,
    ) -> Evaluation {
        let k = self.calibration;
        let production = hour.production;
        let crowd = if production > 0. && self.hunters > 0 && hour.kills * k > 0. {
            (production / self.hunters as f64 / (hour.kills * k)).min(1.)
        } else {
            1.
        };
        let (xp, adena, loot, kills, shot_units, potion_units, costs) =
            if let Some(obs) = sample.filter(|x| x.ms > 0.) {
                let rate = 3_600_000. / obs.ms;
                (
                    obs.exp * rate,
                    obs.adena * rate,
                    obs.loot * rate,
                    obs.kills * rate,
                    0.,
                    0.,
                    obs.costs * rate,
                )
            } else {
                let shot = hour.shots * crowd;
                let potion = hour.potions * crowd;
                (
                    hour.exp * k * crowd,
                    hour.adena * k * crowd,
                    hour.loot * k * crowd,
                    hour.kills * k * crowd,
                    shot * k,
                    potion * k,
                    (shot * self.shot_price + potion * self.potion_price) * k,
                )
            };
        let bias = |kind| {
            1. + self.error * (2. * tendency_roll(&[Some(kind), Some(self.owner), Some(spot)]) - 1.)
        };
        let factor = bias("spot-income");
        let deaths =
            death_fraction.map_or(hour.deaths * crowd, |r| kills * r.max(0.)) * bias("spot-danger");
        let risk_hours = deaths * self.terms.death_hours * self.terms.risk_weight();
        let exp = xp * factor;
        let income = adena * factor + loot * factor - costs;
        let expected = adena + loot - costs;
        let money = self.money_weight();
        let value_hours = exp / self.exp_hour.max(1.) * (1. - money)
            + income / self.terms.hourly.max(1.) * money
            - risk_hours;
        Evaluation {
            income,
            expected,
            exp,
            kills,
            deaths,
            risk_hours,
            costs,
            shot_units,
            potion_units,
            value_hours,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_extra_half_hour_of_walking_halves_a_profitable_score() {
        let terms = Valuation {
            hourly: 1.,
            horizon: 2.,
            death_hours: 0.,
            caution: 0.5,
            resilience: 0.5,
            frustration: 0.,
            progression: false,
        };
        let r = Reader {
            owner: "2",
            terms,
            exp_hour: 1.,
            money_price: 0.,
            error: 0.,
            calibration: 1.,
            shot_price: 0.,
            potion_price: 1.,
            hunters: 1,
        };
        let mut hour = Hour {
            adena: 1.,
            exp: 1.,
            ..Hour::default()
        };
        let row = r.value("5", hour, None, None);
        assert_eq!(row.score(0), Some(1.));
        assert_eq!(row.score(1_800_000), Some(0.5));
        hour.potions = 2.;
        assert_eq!(r.value("5", hour, None, None).score(0), None);
    }
}
