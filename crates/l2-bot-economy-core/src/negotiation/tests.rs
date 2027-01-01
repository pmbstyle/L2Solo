use super::*;
fn read(t: &str, q: Option<i64>) -> Option<Action> {
    parse(
        t,
        false,
        q,
        ["Karmian Tunic Pattern", "Dye of STR"]
            .into_iter()
            .enumerate(),
    )
}
#[test]
fn js_afk_market_grouped_prices_and_casual_acceptance() {
    for text in [
        "1,234,567",
        "1.234.567",
        "1 234 567",
        "1\u{202f}234\u{202f}567",
        "1\u{a0}234\u{a0}567",
    ] {
        assert_eq!(
            read(&format!("Karmian: {text} Adena?"), None),
            Some(Action::Offer {
                index: 0,
                count: 1,
                total: 1234567
            })
        );
    }
    for text in [
        "72.86",
        "72,86",
        "1.23.456",
        "0",
        "9..000",
        "-7",
        "1,400.200",
        "65000000000",
        "2.0001k",
        "1  000",
        "1.2m 3k",
    ] {
        assert_eq!(
            read(&format!("offer {text} Adena for Karmian"), None),
            Some(Action::Help),
            "{text}"
        );
    }
    for text in [
        "47k for karmian?",
        "karmian tunic pattern for 47k?",
        "куплю Karmian за 47к",
        "Куплю Karmian за 47 000 аден",
    ] {
        assert_eq!(
            read(text, None),
            Some(Action::Offer {
                index: 0,
                count: 1,
                total: 47000
            }),
            "{text}"
        );
    }
    assert_eq!(read("yes, for one", Some(1)), Some(Action::Accept));
    assert_eq!(read("yes, for one", Some(2)), Some(Action::Help));
    assert_eq!(read("да", None), None);
    assert_eq!(read("да, но немного позже", Some(3)), None);
    assert_eq!(read("No deal right now", Some(2)), None);
    assert_eq!(read("update the shop", None), Some(Action::Status));
}
#[test]
fn trade_cues_quantity_and_ambiguous_items() {
    assert_eq!(read("I might buy something for my friend", None), None);
    assert_eq!(
        read("Куплю Dye of STR х2 за 1,5кк", None),
        Some(Action::Offer {
            index: 1,
            count: 2,
            total: 1_500_000
        })
    );
    for text in [
        "Karmian x3 for 800 Adena",
        "offer 800 Adena for Karmian x3",
        "Karmian × 3 for 800",
    ] {
        assert_eq!(
            read(text, None),
            Some(Action::Offer {
                index: 0,
                count: 3,
                total: 800
            })
        );
    }
    for text in [
        "Karmian x0 for 2k",
        "buy Karmian x4 x2 for 1m",
        "buy Karmian x101 for 1m",
        "buy Karmian",
    ] {
        assert_eq!(read(text, None), Some(Action::Help));
    }
    assert_eq!(
        parse(
            "offer 4k for Karmian",
            false,
            None,
            ["Karmian Gloves", "Karmian Tunic"].into_iter().enumerate()
        ),
        Some(Action::Help)
    );
    assert_eq!(
        parse(
            "sell Xylitol x5 for 300 Adena",
            true,
            None,
            ["Xylitol"].into_iter().enumerate()
        ),
        Some(Action::Offer {
            index: 0,
            count: 5,
            total: 300
        })
    );
}
#[test]
fn bounds_use_the_opening_price_and_never_compound() {
    let seller = Terms::seller(1000, 1000, "wealth", 0.5, 0., 0.);
    assert_eq!(seller.min, 860);
    assert_eq!(seller.quote(200, 2, false, false), Some(1000));
    assert_eq!(seller.quote(201, 2, false, true), None);
    assert_eq!(seller.quote(500, 2, false, true), None);
    assert_eq!(seller.quote(1750, 2, false, true), Some(875));
    let trusted = Terms::seller(1000, 870, "social", 0.5, 8., 15.);
    assert_eq!(trusted.min, 670);
    assert_eq!(trusted.desired, 783);
    assert_eq!(
        Terms::seller(1000, 670, "social", 0.5, 8., 15.).quote(580, 1, false, false),
        Some(670)
    );
    assert_eq!(
        Terms::buyer(1000, 1090, 2500.).quote(4500, 3, true, false),
        Some(1120)
    );
    assert_eq!(
        Terms::buyer(1000, 1000, 1100.).quote(2400, 2, true, false),
        Some(1045)
    );
}
