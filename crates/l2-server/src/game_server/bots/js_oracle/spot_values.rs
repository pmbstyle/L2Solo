//! The expected values come from the JS reader, including learning stages,
//! two independent persona rolls and the shot and potion accounting.
use l2_bot_economy_core::{
    decision_sections::income_error,
    improvements::Valuation,
    spot_economics::{Hour, Reader, Sample},
};
use serde_json::Value;

pub(super) fn reference() -> Value {
    serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-spot-values.json"
    )))
    .expect("valid spot values fixture")
}

#[test]
fn compare_36_earning_scenarios_with_spot_economics() {
    let fixtures = reference();
    let checks = fixtures["checks"].as_array().unwrap();
    assert_eq!(checks.len(), 36);
    let raw = Hour {
        exp: 28000.,
        adena: 3600.,
        loot: 1100.,
        kills: 400.,
        shots: 1900.,
        potions: 17.,
        deaths: 1.3,
        production: 820.,
    };
    let sample = Sample {
        ms: 18000.,
        exp: 280.,
        adena: 31.,
        loot: 8.,
        costs: 7.,
        kills: 3.,
    };
    let terms = Valuation {
        hourly: 4000.,
        horizon: 1.,
        death_hours: 0.125,
        caution: 0.35,
        resilience: 0.8,
        frustration: 0.13,
        progression: true,
    };
    for check in checks {
        let level = check[0].as_u64().unwrap();
        let mode = check[1].as_str().unwrap();
        let stage = fixtures["stages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| {
                s["minLevel"].as_u64().unwrap() <= level && s["maxLevel"].as_u64().unwrap() >= level
            })
            .unwrap();
        let error = income_error(
            true,
            Some(0.62),
            Some(817.),
            None,
            stage["halfLife"].as_f64().unwrap(),
        )
        .unwrap();
        let owner = (2_000_107 + level * 7).to_string();
        let reader = Reader {
            owner: &owner,
            terms,
            exp_hour: 35000.,
            money_price: if mode == "poor" { 0.0009 } else { 0.00025 },
            error,
            calibration: if matches!(mode, "sample" | "uncharged") {
                sample.calibration(raw.exp).unwrap()
            } else {
                1.
            },
            shot_price: 1.,
            potion_price: 12.,
            hunters: if mode == "group" { 3 } else { 1 },
        };
        let row = reader.value(
            "15_-2",
            raw,
            (mode == "sample").then_some(sample),
            (mode == "danger").then_some(3. / 57.),
        );
        let actual = [
            error,
            row.income,
            row.expected,
            row.exp,
            row.kills,
            row.deaths,
            row.risk_hours,
            row.costs,
            row.shot_units,
            row.potion_units,
            row.value_hours,
        ];
        for (i, n) in actual.iter().enumerate() {
            let js = check[i + 2].as_f64().unwrap();
            assert!(
                (n - js).abs() < 1e-10 * js.abs().max(1.),
                "lvl {level} mode {mode} column {i}: {n} vs {js}"
            );
        }
    }
}
