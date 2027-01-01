use super::*;

#[derive(Deserialize)]
struct Reference {
    checks: Vec<ProfilePrices>,
    counters: Vec<(u32, String)>,
}
#[derive(Deserialize)]
struct ProfilePrices {
    scale: f64,
    values: Vec<(u32, f64, String, Option<f64>)>,
}

#[test]
fn first_price_tracks_js_across_drops_spoils_crafts_crystals_and_buyback() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let world = LoadedWorldData::load_from_dir(&root.join("../../data")).unwrap();
    let f: Reference = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-origin.json"
    )))
    .unwrap();
    let mut differences = Vec::new();
    for p in f.checks {
        let k = p.scale;
        let rates = RateProfile {
            drop: k,
            spoil: k,
            exp: k,
            sp: k,
            adena: k,
            ..Default::default()
        };
        let shops = Suppliers::for_rates(&world, &rates);
        let mut counters = MarketCountersEngine::default();
        let (c, _) = catalog(&world, rates, &shops, &mut counters);
        let mut engine = FirstPriceEngine::with_catalog(c);
        let mut checked = 0;
        assert!(p.values.len() >= 2200);
        let start = std::time::Instant::now();
        for (id, price, source, vendor) in p.values {
            let cached = engine.cached_first_price(id);
            let actual = engine.first_price(id);
            let kind = actual
                .as_ref()
                .map(|r| format!("{:?}", r.source).to_ascii_lowercase());
            let observed = actual.as_ref().map(|r| r.price);
            let npc = shops.workshops.catalog.npc_price_of(id);
            if cached != observed
                || observed != Some(price)
                || kind.as_deref() != Some(source.as_str())
            {
                differences.push((k, id, price, source, observed, kind, vendor, npc));
            }
            checked += 1;
        }
        eprintln!(
            "x{k} {checked} prices in {:?}, {} cumulative differences",
            start.elapsed(),
            differences.len()
        );
    }
    assert!(
        differences.is_empty(),
        "{} differing prices: {:?}",
        differences.len(),
        &differences[..differences.len().min(60)]
    );
}

#[test]
fn every_admitted_item_has_the_original_market_category_and_grade() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let world = LoadedWorldData::load_from_dir(&root.join("../../data")).unwrap();
    let f: Reference = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-origin.json"
    )))
    .unwrap();
    let mut counters = MarketCountersEngine::default();
    classify(&world, &mut counters, &tables().unlisted_products);
    let mut different = Vec::new();
    assert!(f.counters.len() >= 2200);
    for (id, expected) in f.counters {
        let actual = counters.counter_of(id).as_str();
        if actual != expected {
            different.push((id, expected, actual));
        }
    }
    assert!(different.is_empty(), "{:?}", different);
}
