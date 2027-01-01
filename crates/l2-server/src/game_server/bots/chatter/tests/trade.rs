use super::public_chat::{lines, prepare};
use super::*;
use crate::game_server::{CHAT_TRADE, bots::living_world::AfkBotShop};
use crate::persistence::AfkTradeLineRow;
fn item(id: u32, title: &str, unit: i64) -> AfkTradeLineRow {
    AfkTradeLineRow {
        id: id.into(),
        shop_id: 1,
        source_object_id: None,
        self_id: id,
        name: title.into(),
        count: 5,
        initial_count: 5,
        price: unit,
        enchant: 2,
        slot: 0,
        stackable: true,
    }
}
fn stalls(rt: &GameRuntime, s: &mut WorldState) {
    prepare(rt, s, 3);
    s.sim.config.bot_population.global_chat_enabled = false;
    s.sim.config.general.adena_rate = 1.;
    s.sim.config.bot_population.speech_language = "en".into();
    let l = &mut s.sim.living;
    for (i, b) in l.bots.iter_mut().enumerate() {
        l.chatter.market_owners.push(b.id);
        b.activity = "merchant".into();
        b.merchant_title = Some("Deals".into());
        b.town = "Giran".into();
        b.afk_shop = Some(AfkBotShop {
            city: None,
            shop_id: 1,
            store_type: if i == 2 { 3 } else { 1 },
            title: "Deals".into(),
            package_sale: false,
            revision: 1,
            escrow_adena: 0,
            lines: vec![
                item(736, "Scroll of Escape", 10000),
                item(461, "Healing Potions", 11001),
                item(1301 + i as u32, "Moonstone", 2000),
            ],
        });
    }
}
#[test]
fn bids_and_asks_use_real_stock_and_pause_between_witnessed_packets() {
    let (_dir, rt) = setup_clan_runtime("trade-live");
    let mut s = rt.state.lock().unwrap();
    stalls(&rt, &mut s);
    s.sim.living.bots[2].afk_shop.as_mut().unwrap().escrow_adena = 5999;
    let first = lines(&rt, &mut s, 1000, CHAT_TRADE);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].1, NEW);
    assert_eq!(
        first[0].2,
        "WTS +2 Moonstone x5 — 2,000 Adena ea, Giran. PM me."
    );
    assert!(lines(&rt, &mut s, 100000, CHAT_TRADE).is_empty());
    assert_eq!(s.sim.living.work.ad_scans, 1);
    assert_eq!(lines(&rt, &mut s, 101000, CHAT_TRADE)[0].1, NEW + 1);
    s.sim.config.bot_population.speech_language = "ru".into();
    let bid = lines(&rt, &mut s, 201000, CHAT_TRADE);
    assert_eq!(bid[0].1, NEW + 2);
    assert!(bid[0].2.starts_with("Куплю +2 Moonstone x2 по 2 000 аден"));
    assert!(lines(&rt, &mut s, 551000, CHAT_TRADE).is_empty());
    assert_eq!(s.sim.living.work.trade_lines, 3);
    assert_eq!(s.sim.living.work.ad_candidates, 12);
    assert!(s.sim.living.bots.iter().all(|b| b.phase == "cold"));
}
#[test]
fn unavailable_towns_stale_lines_and_service_roles_never_advertise() {
    let (_dir, rt) = setup_clan_runtime("trade-recheck");
    let mut s = rt.state.lock().unwrap();
    stalls(&rt, &mut s);
    s.sessions.get_mut(&1).unwrap().username = None;
    assert!(lines(&rt, &mut s, 1000, CHAT_TRADE).is_empty());
    assert_eq!(s.sim.living.work.ad_scans, 0);
    s.sessions.get_mut(&1).unwrap().username = Some("captain".into());
    s.sim.living.bots[0].afk_shop.as_mut().unwrap().lines[2].count = 0;
    s.sim.living.bots[1].account = "bot_merchant_01".into();
    assert!(lines(&rt, &mut s, 5000, CHAT_TRADE).is_empty());
    let shop = s.sim.living.bots[2].afk_shop.as_mut().unwrap();
    shop.escrow_adena = 30000;
    shop.package_sale = true;
    assert!(lines(&rt, &mut s, 35000, CHAT_TRADE).is_empty());
    s.sim.living.bots[2].afk_shop.as_mut().unwrap().package_sale = false;
    s.sim.config.general.adena_rate = 50.;
    assert!(lines(&rt, &mut s, 65000, CHAT_TRADE).is_empty());
    s.sim.config.general.adena_rate = 1.;
    s.sim.living.bots[2].afk_shop = None;
    assert!(lines(&rt, &mut s, 95000, CHAT_TRADE).is_empty());
}
