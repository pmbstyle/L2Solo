//! Five grade bands per progression preset, projected by
//! scripts/bot-price-reference.js from the pinned offline spot table.
//! The Rust server needs no JS runtime, reward table scan or per-bot cache.
use super::*;
use l2_bot_economy_core::price_anchor::{
    Grade, HuntBand, HuntBands, KitPrices, compute_shot_anchor,
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Sample {
    hours: f64,
    income: f64,
    adena: f64,
    shot_cost: f64,
}
#[derive(Deserialize)]
struct Preset {
    scale: f64,
    bands: [Sample; 5],
    #[cfg(test)]
    expected: [i64; 15],
}
#[derive(Deserialize)]
struct Table {
    kit: [f64; 4],
    profiles: [Preset; 3],
    #[cfg(test)]
    ids: [u32; 15],
}
fn table() -> Table {
    serde_json::from_str(include_str!("prices.json")).expect("compiled bot price calibration")
}

#[derive(Default)]
pub(super) struct Prices {
    hunts: HuntBands,
    pub(super) kits: KitPrices,
}

impl Prices {
    pub(super) fn load(rates: &RateProfile) -> Self {
        let calibration = table();
        let [c, b, a, s] = calibration.kit;
        let mut hunts = HuntBands::default();
        // For custom rates, use the closest measured loot profile. Preserve
        // its median mix, rescale the coin and loot components separately.
        let profile = calibration
            .profiles
            .iter()
            .min_by(|left, right| {
                let diff = |p: &Preset| (p.scale - rates.drop).abs();
                diff(left).total_cmp(&diff(right))
            })
            .expect("loot profiles are nonempty");
        for (grade, sample) in Grade::ALL.into_iter().skip(1).zip(&profile.bands) {
            let coins = sample.adena * rates.adena / profile.scale;
            let other = (sample.income - sample.adena) * rates.drop / profile.scale;
            hunts.set(
                grade,
                HuntBand {
                    hours: if rates.exp > 0. {
                        sample.hours * profile.scale / rates.exp
                    } else {
                        0.
                    },
                    shot_cost: sample.shot_cost,
                    income: coins + other,
                },
            );
        }
        Self {
            hunts,
            kits: KitPrices { c, b, a, s },
        }
    }
    pub(super) fn shot(&self, id: u32, price: f64) -> f64 {
        compute_shot_anchor(id.into(), Some(price), &self.hunts)
    }

    pub(super) fn equipment(&self, rank: &str, price: f64, crystals: f64) -> f64 {
        l2_bot_economy_core::price_anchor::compute_anchor_with_tables(
            rank,
            Some(price),
            crystals,
            &self.hunts,
            &self.kits,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_graded_charges_match_js_in_each_preset() {
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let w = LoadedWorldData::load_from_dir(&data).unwrap();
        let reference = table();
        assert_eq!(
            reference.ids,
            l2_bot_economy_core::merchant_stock::GRADED_SHOTS
        );
        for profile in reference.profiles {
            let rates = RateProfile {
                exp: profile.scale,
                adena: profile.scale,
                drop: profile.scale,
                spoil: profile.scale,
                ..Default::default()
            };
            let prices = Prices::load(&rates);
            for (id, expected) in reference.ids.into_iter().zip(profile.expected) {
                assert_eq!(
                    prices.shot(id, w.item_wire[&id].price) as i64,
                    expected,
                    "shot {id} at x{}",
                    profile.scale
                );
            }
            assert!(prices.equipment("b", 500_000., 0.) >= 500_000.);
        }
        let prices = Prices::load(&RateProfile {
            adena: 0.,
            drop: 0.,
            exp: 0.,
            ..Default::default()
        });
        assert_eq!(prices.shot(1463, 10.), 10.);
        assert_eq!(prices.shot(1835, 10.), 0.);
    }
}
