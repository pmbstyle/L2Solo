use l2_bot_economy_core::wish_queue::{
    Wish,
    choice::{Goal, Mind, decide},
};
use serde_json::{Value, json};

#[test]
fn held_goals_offers_and_shopping_steps_match_the_js_network() {
    let data: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-focus.json"
    )))
    .unwrap();
    let cases = data["builds"].as_array().unwrap();
    assert_eq!(cases.len(), 520);
    let mut different = 0;
    for c in cases {
        let mut goals = vec![];
        for (i, hours) in [2., 3., 0.7].into_iter().enumerate() {
            let id = 201 + i as u32;
            let equipment = !(c[18] == true && i == 2);
            let mut w = Wish::new(
                if equipment {
                    format!("power:{id}:{}", 6 + i)
                } else {
                    "status:203".into()
                },
                id,
                c[2][i].as_f64().unwrap(),
                hours,
            );
            w.progression_priority = if i == 2 { c[7].as_f64().unwrap() } else { 2. };
            goals.push(Goal {
                wish: w,
                equipment,
                road_hours: 0.,
                travel: true,
            });
        }
        if c[4] == true {
            let mut w = Wish::new("stock:shots".into(), 1463, 30., 0.3);
            w.reserved = 30.;
            goals.push(Goal {
                wish: w,
                equipment: false,
                road_hours: 0.,
                travel: true,
            });
        }
        let x = decide(
            goals,
            c[3].as_f64().unwrap(),
            30.,
            100.,
            Mind {
                id: c[0].as_i64().unwrap(),
                commitment: c[1].as_f64().unwrap(),
                reconsider: c[6].as_bool().unwrap(),
                offered: c[5].as_u64().unwrap() as u32,
                focus: c[8].as_str().unwrap(),
                seq: c[9].as_u64().unwrap(),
                leaf: c[10].as_u64().unwrap() as u32,
            },
        );
        let chosen = x
            .purchase
            .as_deref()
            .and_then(|key| x.allocation.queue.iter().find(|q| q.key == key))
            .map_or(0, |q| q.item_id);
        let funded = x
            .allocation
            .queue
            .iter()
            .filter(|p| p.funded)
            .map(|p| p.key.as_str())
            .collect::<Vec<_>>();
        let got = json!([
            x.focus.unwrap_or_default(),
            x.seq,
            x.leaf,
            chosen,
            x.allocation.gap().map_or("", |g| &g.key),
            funded,
            x.agenda
                .iter()
                .map(|s| (&s.row.key, s.later))
                .collect::<Vec<_>>()
        ]);
        if got.as_array().unwrap() != &c.as_array().unwrap()[11..18] {
            if different < 7 {
                eprintln!("input {c} -> {got}");
            }
            different += 1;
        }
    }
    assert_eq!(different, 0);
}
