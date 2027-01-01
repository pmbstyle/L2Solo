//! Offline earning bands from the JS hunt table. One shared lookup per price
//! computation, independent of the bot's inventory or its customer's balance.
use super::BotState;
use l2_bot_ops_core::bot_roles::{ActorRoleInput, kit_class_id, role_class_id};
use l2_cold_world_core::rates::RateProfile;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Deserialize)]
struct Calibration {
    profiles: Vec<Profile>,
}

#[derive(Deserialize)]
struct Profile {
    scale: f64,
    rows: HashMap<i64, Vec<u32>>,
    #[cfg(test)]
    examples: Vec<Example>,
}

static TABLE: LazyLock<Calibration> = LazyLock::new(|| {
    serde_json::from_str(include_str!("income.json")).expect("compiled buff income table")
});

#[derive(Clone, Copy)]
pub(super) struct Prices {
    profile: &'static Profile,
    factor: f64,
}

impl Default for Prices {
    fn default() -> Self {
        Self::for_rates(&RateProfile::default())
    }
}
impl Prices {
    pub(super) fn for_rates(rates: &RateProfile) -> Self {
        let scale = rates.adena.max(0.);
        let profile = TABLE
            .profiles
            .iter()
            .min_by(|a, b| (a.scale - scale).abs().total_cmp(&(b.scale - scale).abs()))
            .expect("at least one income profile");
        Self {
            profile,
            factor: scale / profile.scale,
        }
    }

    fn income(self, class: u32, id: i64, level: i32) -> i64 {
        let role = role_class_id(Some(i64::from(class))).unwrap_or(0);
        let kit = kit_class_id(&ActorRoleInput {
            class_id: Some(role),
            level: Some(level as f64),
            bot_character_id: Some(id),
        });
        let key = role * 100 + kit.unwrap_or(0);
        let line = self
            .profile
            .rows
            .get(&key)
            .or_else(|| self.profile.rows.get(&0));
        let value = line
            .and_then(|r| r.get(level.clamp(1, 78) as usize - 1))
            .copied()
            .unwrap_or(0);
        (value as f64 * self.factor).round() as i64
    }

    pub(super) fn ten_minutes(self, b: &BotState, now: i64) -> i64 {
        b.measured_income(now)
            .map(|own| (own.per_hour / 6.).round() as i64)
            .unwrap_or_else(|| self.income(b.class_id, b.id, b.level))
    }

    pub(super) fn affordable(self, price: i64, buyer: &BotState, now: i64) -> bool {
        price <= buyer.adena / 4 && price as f64 <= self.ten_minutes(buyer, now) as f64 * 0.8
    }

    pub(super) fn price(
        self,
        seller: &BotState,
        buyer: Buyer,
        mp: f64,
        count: usize,
        town: bool,
        now: i64,
    ) -> i64 {
        if seller.clan_id > 0 && seller.clan_id == buyer.clan {
            return 0;
        }
        let trust = seller.feelings_for(buyer.id, now).map_or(0., |r| r.trust);
        calculate(
            self.ten_minutes(seller, now),
            seller.max_mp,
            mp,
            count,
            town,
            trust,
        )
    }
}

#[derive(Clone, Copy)]
pub(super) struct Buyer {
    pub id: i64,
    pub clan: i64,
}

fn calculate(ten_minutes: i64, max_mp: f64, mp: f64, count: usize, town: bool, trust: f64) -> i64 {
    let income = ten_minutes as f64;
    let energy = (income * (mp / max_mp.max(1.)).clamp(0., 1.) * 0.22).ceil();
    let local = (income * 1.25 / 2. + energy).ceil();
    let base = if town {
        local
    } else {
        (energy + count as f64 * 8.).max((local * 0.55).ceil())
    };
    let factor = if trust >= 8. {
        0.9
    } else if trust >= 3. {
        0.96
    } else if trust <= -5. {
        1.1
    } else {
        1.
    };
    (base * factor).ceil().max(1.) as i64
}

#[cfg(test)]
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Example {
    class_id: u32,
    level: i32,
    town: bool,
    trust: f64,
    max_mp: f64,
    mp: f64,
    count: usize,
    price: i64,
}

#[test]
fn js_service_prices_by_town_mana_rate_and_relationship() {
    for profile in &TABLE.profiles {
        let prices = Prices::for_rates(&RateProfile {
            adena: profile.scale,
            ..Default::default()
        });
        for e in &profile.examples {
            let income = prices.income(e.class_id, 11, e.level);
            assert_eq!(
                calculate(income, e.max_mp, e.mp, e.count, e.town, e.trust),
                e.price
            );
        }
        for class in 0..=57 {
            for id in 1..=128 {
                let kit = kit_class_id(&ActorRoleInput {
                    class_id: Some(class),
                    bot_character_id: Some(id),
                    level: Some(30.),
                });
                assert_eq!(profile.rows[&(class * 100 + kit.unwrap_or(0))].len(), 78);
            }
        }
    }
}
