use super::policy;
use serde::Deserialize;

#[derive(Deserialize)]
struct Case {
    held: f64,
    collected: f64,
    state: String,
    wins: f64,
    remaining: f64,
    target: f64,
    leave: f64,
    pause: bool,
    pinned: f64,
}
#[test]
fn quotas_suspension_departure_and_target_rotation_match_js() {
    let cases: Vec<Case> = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-material-party.json"
    )))
    .unwrap();
    assert_eq!(cases.len(), 700);
    for (i, c) in cases.into_iter().enumerate() {
        let status = match c.state.as_str() {
            "complete" | "blocked" | "active" | "deferred" => c.state.clone(),
            _ => "blocked".into(),
        };
        let mut goal = policy::CraftRemainingInput {
            has_goal: true,
            plan_target_id: if c.state == "changed" { 42. } else { 2417. },
            goal_target_id: 2417.,
            plan_status: Some(status.clone()),
            goal_target_owned: f64::from(u8::from(c.state == "owned")),
            unseal_source_owned: f64::from(u8::from(c.state == "unseal")),
            required_total: 13.,
            item_owned: c.held,
            stored: 0.,
            has_quota: true,
            quota: 5.,
            collected: c.collected,
        };
        let left = policy::craft_party_remaining(&goal);
        assert_eq!(left, c.remaining, "case {i}");
        let attempts = if left > 0. {
            policy::craft_party_departure_attempts(2.)
        } else {
            0.
        };
        assert_eq!(attempts, c.leave, "case {i}");
        let npcs: &[f64] = if left > 0. { &[700., 701.] } else { &[701.] };
        assert_eq!(
            policy::craft_party_target_npc(false, 0., 700., npcs, c.wins),
            c.target,
            "case {i}"
        );
        assert_eq!(
            policy::craft_party_target_npc(true, 893., 700., npcs, c.wins),
            c.pinned,
            "case {i}"
        );
        // A refill suspends the owner's physical need, independent of how
        // many units this particular party has contracted to supply.
        goal.has_quota = false;
        let eligible = policy::craft_party_supply_pause_eligible(&policy::SupplyPauseCheckInput {
            held_status: Some("open".into()),
            step_root_key: Some("stock:17".into()),
            has_party: false,
            activity: Some("hunting".into()),
            has_recipe: true,
            has_clan_goal: false,
            leveling_recovery: false,
            plan_status: Some(status),
            remaining: policy::craft_party_remaining(&goal),
            incoming: c.wins,
            required_total: 13.,
            owned: c.held,
        });
        assert_eq!(eligible, c.pause, "case {i}");
    }
}
