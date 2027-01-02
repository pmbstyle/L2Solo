use super::*;
use crate::game_server::bots::living_world::AfkBotShop;
use crate::persistence::{
    AddItemSpec, NewAfkTradeLineSpec, NewAfkTradeShopSpec,
    stalls::{Recall, Source},
};

fn shop(rt: &GameRuntime, s: &mut WorldState, id: i64, kind: u8) -> AfkBotShop {
    s.sim.living.initialized = true;
    s.sim.living.save_on_close(&rt.world_data, &rt.store, 1000);
    let mut db = rt.store.lock().unwrap();
    let mut lines = Vec::new();
    let mut stock = Vec::new();
    for self_id in [1864, 1869] {
        lines.push(NewAfkTradeLineSpec {
            self_id,
            name: format!("Item {self_id}"),
            count: 3,
            price: 50,
            enchant: 0,
            slot: 0,
            stackable: true,
        });
        if kind == 1 {
            let row = db
                .add_item(
                    id,
                    AddItemSpec {
                        self_id,
                        name: "Goods".into(),
                        amount: 8,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap()
                .pop()
                .unwrap();
            stock.push(Source::Bag(row.id));
        }
    }
    let spec = NewAfkTradeShopSpec {
        owner_id: id,
        store_type: kind,
        title: "Clan goods".into(),
        town: "Giran".into(),
        loc_x: 81300,
        loc_y: 147900,
        loc_z: -3466,
        head: 0,
        package_sale: false,
        escrow_adena: if kind == 3 { 300 } else { 0 },
        owner_adena_snapshot: Some(800),
        lines,
    };
    let opened = db
        .open_bot_store_with_stock(&spec, (kind == 1).then_some(stock.as_slice()), 1001)
        .unwrap();
    let row = opened.shop;
    let store = AfkBotShop {
        city: None,
        shop_id: row.id,
        store_type: kind,
        title: row.title,
        package_sale: false,
        escrow_adena: row.escrow_adena,
        revision: row.revision,
        lines: row.lines,
    };
    let l = &mut s.sim.living;
    let b = &mut l.bots[l.by_id[&id]];
    b.merchant_title = Some(store.title.clone());
    b.adena = opened.owner_adena;
    b.activity = "merchant".into();
    b.afk_shop = Some(store.clone());
    store
}
fn goods(db: &WorldStore, id: i64) -> Vec<i64> {
    db.load_items(id)
        .unwrap()
        .into_iter()
        .filter(|i| matches!(i.self_id, 1864 | 1869))
        .map(|i| i.amount)
        .collect()
}

#[test]
fn leader_takes_unsold_goods_and_releases_buy_escrow_once_but_preview_never_closes_a_shop() {
    for kind in [1, 3] {
        let (_dir, rt) = setup_clan_runtime("clan-recall");
        let mut s = rt.state.lock().unwrap();
        let (owner, ids) = seed(&rt, &mut s, 2);
        let id = ids[1];
        let old = shop(&rt, &mut s, id, kind);
        assert!(companions::invite::check(&s, id, None).is_err());
        assert!(companions::invite::check(&s, id, Some(owner.clan)).is_ok());
        assert_eq!(
            rt.store
                .lock()
                .unwrap()
                .load_active_afk_trade_shops()
                .unwrap()
                .len(),
            1
        );
        if kind == 1 {
            assert_eq!(goods(&rt.store.lock().unwrap(), id), vec![5, 5]);
            control::recruit(&rt, &mut s, owner, None, id, &mut vec![]).unwrap();
        } else {
            assert_eq!(s.sim.living.bots[1].adena, 500);
            control::add_main(&rt, &mut s, owner, id, 3, &mut vec![]).unwrap();
        }
        let b = &s.sim.living.bots[1];
        assert!(b.afk_shop.is_none() && b.merchant_title.is_none());
        assert_eq!(b.activity, "party_companion");
        assert_eq!(b.adena, 800);
        let mut db = rt.store.lock().unwrap();
        assert!(db.load_active_afk_trade_shops().unwrap().is_empty());
        assert!(
            db.recall_private_store(
                Recall {
                    owner: id,
                    clan: owner.clan,
                    commander: owner.id,
                    wallet: 800,
                    kind,
                    shop: old.shop_id,
                    revision: old.revision,
                    escrow: old.escrow_adena,
                    lines: &old.lines
                },
                2000
            )
            .is_err()
        );
        if kind == 1 {
            assert_eq!(goods(&db, id), vec![8, 8]);
        } else {
            assert!(goods(&db, id).is_empty());
        }
        assert_eq!(
            db.load_bot_life_states()
                .iter()
                .find(|b| b.character_id == id)
                .unwrap()
                .adena,
            800
        );
    }
}

#[test]
fn unrelated_commander_station_and_stale_last_line_leave_the_shop_intact() {
    let (_dir, rt) = setup_clan_runtime("claim-fence");
    let mut s = rt.state.lock().unwrap();
    let (owner, ids) = seed(&rt, &mut s, 2);
    let id = ids[1];
    let old = shop(&rt, &mut s, id, 1);
    s.sim.living.bots[1]
        .extra_stats
        .insert("stationTrader".into(), serde_json::json!({}));
    assert!(control::recruit(&rt, &mut s, owner, None, id, &mut vec![]).is_err());
    s.sim.living.bots[1].extra_stats.remove("stationTrader");
    {
        let mut db = rt.store.lock().unwrap();
        assert!(
            db.recall_private_store(
                Recall {
                    owner: id,
                    clan: owner.clan,
                    commander: ids[0],
                    wallet: 800,
                    kind: 1,
                    shop: old.shop_id,
                    revision: old.revision,
                    escrow: 0,
                    lines: &old.lines
                },
                2000
            )
            .is_err()
        );
        db.conn_execute_for_test(&format!(
            "UPDATE afk_trade_lines SET count=1 WHERE id={}",
            old.lines[1].id
        ));
    }
    assert!(control::recruit(&rt, &mut s, owner, None, id, &mut vec![]).is_err());
    assert!(s.sim.parties.group_for_char(id).is_none());
    assert_eq!(s.sim.living.bots[1].activity, "merchant");
    let db = rt.store.lock().unwrap();
    assert_eq!(goods(&db, id), vec![5, 5]);
    let live = db.load_active_afk_trade_shops().unwrap();
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].revision, old.revision);
    assert_eq!(live[0].lines[0].count, 3);
}

#[test]
fn an_intervening_sale_blocks_stale_recall_then_only_unfilled_stock_or_escrow_returns() {
    use crate::persistence::{ColdAfkSellSettlement, stalls::Delivery};
    for kind in [1, 3] {
        let (_dir, rt) = setup_clan_runtime("recall-race");
        let mut s = rt.state.lock().unwrap();
        let (owner, ids) = seed(&rt, &mut s, 2);
        let (peer, id) = (ids[0], ids[1]);
        let old = shop(&rt, &mut s, id, kind);
        let line = &old.lines[0];
        let live = {
            let mut db = rt.store.lock().unwrap();
            if kind == 1 {
                let changed = db
                    .settle_cold_bot_afk_sell_line(&ColdAfkSellSettlement {
                        shop_id: old.shop_id,
                        owner_id: id,
                        buyer_id: peer,
                        line_id: line.id,
                        new_count: 1,
                        adena: 100,
                        expected_revision: old.revision,
                        buyer_adena_snapshot: Some(500),
                        seller_adena_snapshot: Some(800),
                        now_ms: 1002,
                    })
                    .unwrap();
                assert_eq!(changed, Some((old.revision + 1, false)));
            } else {
                let item = db
                    .add_item(
                        peer,
                        AddItemSpec {
                            self_id: line.self_id,
                            name: line.name.clone(),
                            amount: 2,
                            enchant: 0,
                            slot: 0,
                            stackable: true,
                        },
                    )
                    .unwrap()
                    .pop()
                    .unwrap();
                let rev = db
                    .deliver_to_buy_shop(
                        Delivery {
                            seller: peer,
                            wallet: 500,
                            buyer: id,
                            shop: old.shop_id,
                            revision: old.revision,
                            line: line.id,
                            id: line.self_id,
                            object: item.id,
                            count: 2,
                            price: line.price,
                            filled: false,
                        },
                        1002,
                    )
                    .unwrap();
                assert_eq!(rev, old.revision + 1);
            }
            db.load_active_afk_trade_shops().unwrap().pop().unwrap()
        };
        assert!(control::recruit(&rt, &mut s, owner, None, id, &mut vec![]).is_err());
        let b = &mut s.sim.living.bots[1];
        let w = b.afk_shop.as_mut().unwrap();
        assert_eq!(w.revision, old.revision);
        w.lines = live.lines;
        w.revision = live.revision;
        w.escrow_adena = live.escrow_adena;
        if kind == 1 {
            b.adena += 100;
        }
        control::recruit(&rt, &mut s, owner, None, id, &mut vec![]).unwrap();
        let db = rt.store.lock().unwrap();
        let mut stock = goods(&db, id);
        stock.sort_unstable();
        assert_eq!(stock, if kind == 1 { vec![6, 8] } else { vec![2] });
        assert_eq!(goods(&db, peer), if kind == 1 { vec![2] } else { vec![] });
        assert_eq!(
            s.sim.living.bots[1].adena,
            if kind == 1 { 900 } else { 700 }
        );
        assert!(db.load_active_afk_trade_shops().unwrap().is_empty());
    }
}
