use super::super::gear::ask;
use super::orders::offer;
use super::*;
use crate::game_server::bots::companions::bargain::tests::{reopened, setup_named as merchant};
use l2_bot_economy_core::trade_chat::SELL;

#[test]
fn cold_shop_pricing_preserves_stock_and_never_commits_a_replaced_listing() {
    let (_dir, rt) = setup_clan_runtime("dialogue-store");
    let mut s = rt.state.lock().unwrap();
    let id = merchant(&rt, &mut s, SELL, 50_000, 70, "Polaris");
    let m = model(&rt, &mut s, 4);
    let initial = reopened(&rt, id);
    for (n, (line, action, part)) in [
        ("Could you quote 1962 1 for 47000?", "quote_item", "47000"),
        ("Please counter 48000", "counter_offer", "48000"),
        ("Please accept price", "accept_price", "48000"),
        ("Please accept price", "accept_price", "48000"),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(ask(&rt, &mut s, CHAT_TELL, id, line), "", "{line}");
        assert!(
            s.sim.inference.as_ref().unwrap().active().next().is_some(),
            "no pending inference at {n}: {line}"
        );
        let reply = offer(&m.sent(), action, part);
        if n == 2 {
            s.sim.living.bots[0].afk_shop.as_mut().unwrap().lines[0].count = 1;
        }
        m.output.send(reply).unwrap();
        let events = poll(&rt, &mut s, None).0;
        assert!(!events.iter().any(|(_, l)| l.contains("Invented")));
        if n == 2 {
            s.sim.living.bots[0].afk_shop.as_mut().unwrap().lines[0].count = 2;
        } else {
            assert!(events.iter().any(|(_, l)| l.contains(part)), "{events:?}");
        }
        if n < 3 {
            assert_eq!(reopened(&rt, id), initial);
        }
        assert!(s.sessions[&1].known_bots.is_empty());
        assert_eq!(s.sim.living.bots[0].phase, "cold");
    }
    assert_eq!(reopened(&rt, id), (2, 48000, 1, 1, 70, 0));
    m.server.join().unwrap();
}
