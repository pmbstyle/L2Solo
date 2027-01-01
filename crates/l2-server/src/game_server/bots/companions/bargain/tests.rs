use super::*;
use crate::{
    game_server::{
        CHAT_TELL, OutboundCmd,
        bots::{bot_visibility::tests::make_test_bot, living_world::bot_life_row},
        clan::tests::{setup_clan_runtime, spawn_clan_player},
        private_store::ActiveMerchantTrade,
    },
    persistence::{NewAfkTradeLineSpec, NewAfkTradeShopSpec, WorldStore},
};
use l2_c4_protocol::{PacketReader, unframe_body};

fn setup(rt: &GameRuntime, s: &mut WorldState, side: u8, price: i64, cash: i64) -> i64 {
    setup_named(rt, s, side, price, cash, "Figaro")
}

pub(in crate::game_server::bots::companions) fn setup_named(
    rt: &GameRuntime,
    s: &mut WorldState,
    side: u8,
    price: i64,
    cash: i64,
    name: &str,
) -> i64 {
    spawn_clan_player(rt, s, 1, "trader", "Trader", 19);
    s.sim.manual_now_ms = Some(1000);
    s.sim.config.bot_population.speech_language = "en".into();
    s.sim.config.general.adena_rate = 50.;
    let mut db = rt.store.lock().unwrap();
    let mut b = make_test_bot(&rt.world_data, 0, 100, 110, 200);
    let owner = db
        .create_bot_character(
            "bot_shop01",
            name,
            0,
            0,
            0,
            19,
            (100, 110, 200),
            500.,
            500.,
            200.,
            200.,
        )
        .unwrap();
    b.account = "bot_shop01".into();
    b.id = owner;
    b.name = name.into();
    b.adena = cash;
    b.phase = "cold".into();
    b.activity = "merchant".into();
    b.merchant_title = Some("Karmian".into());
    b.town = "Dion".into();
    profile::refresh(&mut b, &rt.world_data, Default::default(), &[], true);
    db.upsert_bot_life_states(&[bot_life_row(&b, 1000)])
        .unwrap();
    let opened = db
        .open_bot_afk_trade_shop(
            &NewAfkTradeShopSpec {
                owner_id: owner,
                store_type: side,
                title: "Karmian".into(),
                town: "Dion".into(),
                loc_x: 100,
                loc_y: 110,
                loc_z: 200,
                head: 0,
                package_sale: false,
                escrow_adena: if side == BUY { price * 2 } else { 0 },
                owner_adena_snapshot: Some(cash),
                lines: vec![NewAfkTradeLineSpec {
                    self_id: 1962,
                    name: "Karmian Tunic Pattern".into(),
                    count: 2,
                    price,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                }],
            },
            1000,
        )
        .unwrap();
    let shop = opened.shop;
    b.adena = opened.owner_adena;
    b.afk_shop = Some(AfkBotShop {
        city: None,
        shop_id: shop.id,
        store_type: side,
        title: shop.title,
        package_sale: false,
        escrow_adena: shop.escrow_adena,
        revision: shop.revision,
        lines: shop.lines,
    });
    s.sim.living.add_bot(b);
    owner
}

fn ask(rt: &GameRuntime, s: &mut WorldState, who: u64, input: &str) -> String {
    let mut out = vec![];
    s.sessions.get_mut(&who).unwrap().recent_chat_ms.clear();
    rt.on_speak(
        s,
        who,
        CHAT_TELL,
        input.into(),
        Some("Figaro".to_owned()),
        &mut out,
    );
    out.into_iter()
        .filter_map(|cmd| {
            let OutboundCmd::Send(cid, f) = cmd else {
                return None;
            };
            let bytes = unframe_body(&f).unwrap();
            if bytes[0] != 0x4a {
                return None;
            }
            assert_eq!(cid, who);
            let mut r = PacketReader::new(&bytes);
            r.read_d().unwrap();
            assert_eq!(r.read_d().unwrap(), CHAT_TELL);
            if r.read_s().unwrap() != "Figaro" {
                return None;
            }
            Some(r.read_s().unwrap())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub(in crate::game_server::bots::companions) fn reopened(
    rt: &GameRuntime,
    id: i64,
) -> (u64, i64, i64, i64, i64, i64) {
    let path = rt.store.lock().unwrap().db_path().to_owned();
    let (db, _) = WorldStore::open(&path).unwrap();
    let shop = db
        .load_active_afk_trade_shops()
        .unwrap()
        .into_iter()
        .find(|s| s.owner_id == id)
        .unwrap();
    let line = &shop.lines[0];
    let amount = db
        .load_items(id)
        .unwrap()
        .into_iter()
        .filter(|i| i.self_id == 1962)
        .map(|i| i.amount)
        .sum();
    let wallet = db
        .load_bot_life_states()
        .into_iter()
        .find(|b| b.character_id == id)
        .unwrap()
        .adena;
    (
        shop.revision,
        line.price,
        line.count,
        amount,
        wallet,
        shop.escrow_adena,
    )
}

#[test]
fn tells_reprice_an_actual_distant_shop_return_the_remainder_once_and_invalidate_viewers() {
    let (_dir, rt) = setup_clan_runtime("tell-sell");
    let mut s = rt.state.lock().unwrap();
    let id = setup(&rt, &mut s, SELL, 50_000, 70);
    let before = reopened(&rt, id);
    assert!(ask(&rt, &mut s, 1, "47k for karmian?").contains("47000"));
    assert!(ask(&rt, &mut s, 1, "karmian tunic pattern for 47k?").contains("47000"));
    assert_eq!(reopened(&rt, id), before);
    s.sessions.get_mut(&1).unwrap().active_merchant_trade = Some(ActiveMerchantTrade {
        merchant_char_id: id,
        revision: 1,
        package_sale: false,
    });
    let ans = ask(&rt, &mut s, 1, "yes, for one");
    assert!(ans.contains("Deal."), "{ans}");
    assert!(s.sessions[&1].active_merchant_trade.is_none());
    assert_eq!(reopened(&rt, id), (2, 47000, 1, 1, 70, 0));
    assert_eq!(s.sim.living.bots[0].spare(1962), 1);
    assert_eq!(s.sim.living.bots[0].phase, "cold");
    assert!(ask(&rt, &mut s, 1, "update the shop").contains("47000"));
    let _ = ask(&rt, &mut s, 1, "accept");
    assert_eq!(reopened(&rt, id), (2, 47000, 1, 1, 70, 0));
    let line = &s.sim.living.bots[0].afk_shop.as_ref().unwrap().lines[0];
    assert_eq!(
        rt.store.lock().unwrap().shop_opening_price(line).unwrap(),
        50_000
    );
}

#[test]
fn another_character_and_expired_or_aborted_offers_cannot_reprice_stock() {
    let (_dir, rt) = setup_clan_runtime("tell-timeout");
    let mut s = rt.state.lock().unwrap();
    let id = setup(&rt, &mut s, SELL, 50_000, 70);
    spawn_clan_player(&rt, &mut s, 2, "visitor", "Visitor", 21);
    let before = reopened(&rt, id);
    assert!(ask(&rt, &mut s, 1, "куплю Karmian за 47к").contains("47000"));
    assert!(ask(&rt, &mut s, 2, "47k for karmian").contains("busy"));
    let _ = ask(&rt, &mut s, 2, "accept");
    let _ = ask(&rt, &mut s, 1, "yes for 2");
    assert_eq!(reopened(&rt, id), before);
    s.sim.manual_now_ms = Some(92000);
    assert!(ask(&rt, &mut s, 1, "accept").contains("changed"));
    assert!(ask(&rt, &mut s, 2, "47k for karmian").contains("47000"));
    assert!(ask(&rt, &mut s, 2, "cancel").contains("No deal"));
    let _ = ask(&rt, &mut s, 2, "yes");
    assert_eq!(reopened(&rt, id), before);
}

#[test]
fn bid_escrow_refunds_unused_amount_and_rejects_an_unfunded_increase() {
    let (_dir, rt) = setup_clan_runtime("tell-buy");
    let mut s = rt.state.lock().unwrap();
    let id = setup(&rt, &mut s, BUY, 10, 20);
    let before = reopened(&rt, id);
    assert_eq!(before, (1, 10, 2, 0, 0, 20));
    let ans = ask(&rt, &mut s, 1, "sell Karmian x2 for 22 Adena");
    assert!(ans.contains("22 Adena"), "{ans}");
    assert!(ask(&rt, &mut s, 1, "accept").contains("cannot fund"));
    assert_eq!(reopened(&rt, id), before);
    let reply = ask(&rt, &mut s, 1, "sell Karmian x1 for 11 Adena");
    assert!(reply.contains("11 Adena"), "{reply}");
    assert!(ask(&rt, &mut s, 1, "deal").contains("Deal."));
    assert_eq!(reopened(&rt, id), (2, 11, 1, 0, 9, 11));
    assert_eq!(s.sim.living.bots[0].adena, 9);
}

#[test]
fn a_split_lot_losing_stock_after_quote_rolls_back_revision_wallet_and_grant() {
    let (_dir, rt) = setup_clan_runtime("tell-race");
    let mut s = rt.state.lock().unwrap();
    let id = setup(&rt, &mut s, SELL, 50_000, 70);
    assert!(ask(&rt, &mut s, 1, "47k for karmian").contains("47000"));
    let path = rt.store.lock().unwrap().db_path().to_owned();
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute("UPDATE afk_trade_lines SET count=1 WHERE selfId=1962", [])
        .unwrap();
    assert!(ask(&rt, &mut s, 1, "accept").contains("changed"));
    assert_eq!(reopened(&rt, id), (1, 50000, 1, 0, 70, 0));
    assert_eq!(s.sim.living.bots[0].afk_shop.as_ref().unwrap().revision, 1);
}
