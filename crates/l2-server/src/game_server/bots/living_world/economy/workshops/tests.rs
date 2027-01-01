use super::*;
use crate::game_server::bots::living_world::economy::trips::tests::{data, new_hunter};
use serde::Deserialize;

type Entry = (i32, i64, i64, i64, i64);

#[derive(Deserialize)]
struct Cases {
    rows: Vec<Sample>,
}

#[derive(Deserialize)]
struct Sample {
    scale: f64,
    rank: f64,
    book: Vec<i32>,
    previous: Vec<Entry>,
    expected: Vec<Entry>,
    changed: bool,
    rivals: Vec<(i32, Vec<f64>)>,
}

#[test]
fn packed_books_rivals_receipts_and_unchanged_listings_match_javascript() {
    let Cases { rows } = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-workshop.json"
    )))
    .unwrap();
    let mut l = LivingWorld::default();
    l.suppliers = Suppliers::build(data());
    l.prepare_price_data(data(), RateProfile::default(), 100);
    assert!(rows.len() >= 200);
    for (i, sample) in rows.into_iter().enumerate() {
        let known = sample.book.into_iter().collect();
        let recipes = book(
            &l.suppliers.stations.recipes,
            &known,
            l.board.unlisted_products(),
        );
        let prior = sample
            .previous
            .into_iter()
            .map(
                |(recipe_id, price, first_price, earned, fills)| WorkshopEntry {
                    recipe_id,
                    price,
                    first_price,
                    earned: earned as f64,
                    fills: fills as f64,
                },
            )
            .collect::<Vec<_>>();
        let mut state = CraftShopState {
            name: "Ivy".into(),
            craft_level: Some(sample.rank),
            workshop: (!prior.is_empty()).then_some(WorkshopListing {
                title: String::new(),
                entries: prior,
                town: None,
                loc: None,
            }),
            ..Default::default()
        };
        let rivals = sample.rivals.into_iter().collect();
        let result = craft::listing(&state, &recipes, &[], &rivals, sample.scale);
        assert_eq!(
            sample.changed,
            matches!(result, ListingOutcome::Updated(_)),
            "changed at {i}"
        );
        if let ListingOutcome::Updated(value) = result {
            state.workshop = Some(value);
        }
        let rows = state
            .workshop
            .iter()
            .flat_map(|v| v.entries.iter())
            .map(|v| {
                (
                    v.recipe_id,
                    v.price,
                    v.first_price,
                    v.earned as i64,
                    v.fills as i64,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            rows, sample.expected,
            "case {i} x{} rank {}",
            sample.scale, sample.rank
        );
        assert_eq!(
            craft::listing(&state, &recipes, &[], &rivals, sample.scale),
            ListingOutcome::Unchanged
        );
    }
}

#[test]
fn capacity_is_conservative_but_settlement_uses_the_live_meter() {
    for (n, bucket) in [
        (0, 0),
        (1, 1),
        (2, 2),
        (3, 2),
        (7, 4),
        (12, 8),
        (31, 16),
        (63, 32),
        (64, 64),
        (100, 64),
    ] {
        assert_eq!(capacity(f64::from(n) * 10. + 0.1, 10), bucket);
    }
    assert_eq!(capacity(f64::NAN, 1), 0);
    assert_eq!(capacity(-20., 10), 0);
    assert_eq!(capacity(3., 0), 2);
}

#[test]
fn an_ordinary_warsmith_prices_only_known_recipes_and_keeps_the_last_answer() {
    let (_tmp, db, mut l, _) = new_hunter();
    let mut maker = make_bot_with_class(
        data(),
        &[],
        &db,
        132,
        "dwarf",
        132,
        Some(70),
        1000,
        78,
        Some(57),
        None,
        None,
    )
    .unwrap();
    maker.phase = "cold".into();
    maker.activity = "resting".into();
    maker.party_id = None;
    maker.extra_stats.clear();
    maker.mp = 500.;
    maker.decisions = Default::default();
    let id = maker.id;
    let i = l.bots.len();
    l.add_bot(maker);
    l.suppliers.production.loaded = true;
    l.suppliers.production.remember(id, 40);
    l.review_workshops();
    assert_eq!(l.work.workshop_changes, 1);
    let entries = offers(data(), &l.bots[i]).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].recipe_id, 40);
    assert!(workshop::entries(data(), &l.bots[i]).is_none());
    let price = entries[0].price;
    paid(&mut l.bots[i], 40, 3, price * 6, 2500);
    let saved = bot_life_row(&l.bots[i], 2600);
    assert!(saved.stats_json.contains("\"fills\":3"));
    assert_eq!(l.bots[i].extra_stats["production"]["revenue"], price * 6);
    l.review_workshops();
    assert_eq!(l.work.workshop_changes, 1);
    assert_eq!(offers(data(), &l.bots[i]).unwrap()[0].price, price);
    l.suppliers.production.remember(id, 28);
    l.bots[i].signal(&mut l.trace, situations::Event::RecipeLearned, 2700);
    l.bots[i].hear_stop(&mut l.trace, situations::Place::Visit, 2800);
    l.review_workshops();
    let renewed = offers(data(), &l.bots[i]).unwrap();
    assert_eq!(
        renewed.iter().map(|v| v.recipe_id).collect::<Vec<_>>(),
        vec![28, 40]
    );
    assert!(renewed[1].price > price);
    assert_eq!(l.bots[i].extra_stats[KEY]["entries"][1]["fills"], 3);
    assert_eq!(l.bots[i].decisions.mind.woken & WORKSHOP, 0);
    l.bots[i].party_id = Some("group".into());
    assert!(offers(data(), &l.bots[i]).is_none());
    l.bots[i].party_id = None;
    l.bots[i].phase = "hot".into();
    assert!(offers(data(), &l.bots[i]).is_none());
    l.bots[i].phase = "cold".into();
    l.bots[i].activity = "traveling".into();
    assert!(offers(data(), &l.bots[i]).is_none());
}
