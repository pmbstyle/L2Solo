use l2_bot_ai_core::arrival::{Approach, Step};
type Frame = (bool, u64, f64, String, bool, bool, bool, bool);

#[test]
fn chat_arrival_holds_only_the_selected_character_and_repaths_on_the_js_clock() {
    let cases: Vec<Frame> = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-chat-arrival.json"
    )))
    .unwrap();
    assert_eq!(cases.len(), 540);
    for (persistent, age, distance, mode, busy, active, moved, stopped) in cases {
        let now = 100000;
        let mut approach = if persistent {
            Approach::visible()
        } else {
            Approach::remote(now)
        };
        assert_eq!(approach.advance(now, true, false, 750.), Step::Retarget);
        let next = approach.advance(
            now + age,
            matches!(mode.as_str(), "same" | "dead"),
            mode == "dead",
            distance,
        );
        let holds = !matches!(next, Step::Arrived | Step::Expired);
        assert_eq!(
            (
                holds,
                holds,
                next == Step::Retarget,
                matches!(next, Step::Arrived | Step::Hold)
            ),
            (busy, active, moved, stopped),
            "{persistent} {age} {distance} {mode}"
        );
    }
}
