use l2_bot_ai_core::tools::{Action, Actor, Caller};

#[derive(serde::Deserialize)]
struct Cases {
    actions: Vec<String>,
    plans: Vec<String>,
    rows: Vec<[u64; 5]>,
}

#[test]
fn each_tool_matches_js_menus_permissions_freshness_and_minimum_confidence() {
    let cases: Cases = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-tools.json"
    )))
    .unwrap();
    assert_eq!(cases.rows.len(), 128 * cases.plans.len());
    assert_eq!(
        cases.actions,
        Action::ALL.iter().map(|a| a.key()).collect::<Vec<_>>()
    );
    let leader = Caller {
        online_player: true,
        leader: true,
        owns_negotiation: true,
    };
    let friend = Caller {
        online_player: true,
        ..Default::default()
    };
    for (index, row) in cases.rows.iter().enumerate() {
        let bit = |n: u32| index & (1usize << n) != 0usize;
        let actor = Actor {
            plan: &cases.plans[index / 128],
            buffs: bit(0),
            heals: bit(1),
            companion: bit(2),
            background_party: bit(3),
            trading: bit(4),
            negotiating: bit(5),
            negotiable_store: bit(6),
        };
        for (n, &tool) in Action::ALL.iter().enumerate() {
            let allowed = |caller, fresh, confidence| {
                actor.authorize(tool, caller, fresh, confidence).is_ok()
            };
            let actual = [
                actor.offers(tool),
                allowed(leader, true, 0.45),
                allowed(friend, true, 0.9),
                allowed(leader, true, 0.449),
                allowed(leader, false, 1.),
            ];
            assert_eq!(
                actual,
                row.map(|mask| mask & (1 << n) != 0),
                "{actor:?} {tool:?}"
            );
        }
    }
}
