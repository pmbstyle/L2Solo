use l2_bot_economy_core::negotiation::{COUNTERS, MAX_QTY, TTL_MS, Terms};

type Price = (f64, String, f64, f64, f64, f64, f64, f64, i64, i64, i64);

#[derive(serde::Deserialize)]
struct Cases {
    ttl: i64,
    rounds: u8,
    max: i64,
    rows: Vec<Price>,
}

#[test]
fn personal_stock_uses_js_price_policy_including_relationships_and_server_rates() {
    let cases: Cases = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-negotiation.json"
    )))
    .unwrap();
    assert_eq!(
        (cases.ttl, cases.rounds, cases.max),
        (TTL_MS, COUNTERS, MAX_QTY)
    );
    assert_eq!(cases.rows.len(), 1080);
    for (
        rate,
        drive,
        trust,
        familiarity,
        caution,
        ambition,
        assertiveness,
        base,
        min,
        desired,
        max,
    ) in cases.rows
    {
        let actual = Terms::companion(
            base,
            rate,
            &drive,
            [caution, ambition, assertiveness],
            trust,
            familiarity,
        );
        assert_eq!(
            actual,
            Terms { min, desired, max },
            "{drive} base={base} rate={rate} trust={trust} familiarity={familiarity}"
        );
    }
}
