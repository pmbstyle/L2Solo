use super::*;
use crate::persistence::{NewAfkTradeLineSpec, NewAfkTradeShopSpec};

impl Rig {
    fn counter(&mut self, escrow: bool) -> (u32, i64) {
        let seller = self.id(3);
        self.sql
            .execute("UPDATE characters SET clanId=0 WHERE id=?", [seller])
            .unwrap();
        self.l.chatter.membership(seller, self.clan, 0);
        for (i, b) in self.l.bots.iter_mut().enumerate() {
            b.town = "Giran".into();
            b.current_region = "Giran".into();
            (b.loc_x, b.loc_y, b.loc_z) = (81_000 + (i * 250) as i32, 148_000, -3460);
            (b.spot_x, b.spot_y, b.spot_z) = (b.loc_x, b.loc_y, b.loc_z);
            b.bag = Bag::default();
        }
        let b = &mut self.l.bots[3];
        b.clan_id = 0;
        b.activity = "merchant".into();
        b.merchant_title = Some("Supplies".into());
        b.market_stock = Some(5);
        let mut st = self.db.lock().unwrap();
        st.upsert_bot_life_states(&self.l.snapshot_rows(&self.l.bots, 1500))
            .unwrap();
        if escrow {
            let shop = st
                .open_bot_afk_trade_shop(
                    &NewAfkTradeShopSpec {
                        owner_id: seller,
                        store_type: 1,
                        title: "Supplies".into(),
                        town: "Giran".into(),
                        loc_x: 81750,
                        loc_y: 148000,
                        loc_z: -3460,
                        head: 0,
                        package_sale: false,
                        escrow_adena: 0,
                        owner_adena_snapshot: None,
                        lines: [1864, 1872]
                            .into_iter()
                            .map(|id| NewAfkTradeLineSpec {
                                self_id: id,
                                name: self.w.item_wire[&id].name.clone(),
                                count: 5,
                                price: 150,
                                enchant: 0,
                                slot: 0,
                                stackable: true,
                            })
                            .collect(),
                    },
                    1500,
                )
                .unwrap()
                .shop;
            self.l.bots[3].afk_shop = Some(AfkBotShop {
                city: None,
                shop_id: shop.id,
                store_type: 1,
                title: shop.title,
                package_sale: false,
                escrow_adena: 0,
                revision: shop.revision,
                lines: shop.lines,
            });
        }
        drop(st);
        self.l.rebuild_counters(&self.w, &self.db, self.now);
        let row = market_listing_for_bot(&self.w, &self.l.bots[3]).unwrap();
        if escrow {
            (1872, 150)
        } else {
            (row.self_id, row.price)
        }
    }
    fn dispatch(&mut self, escrow: bool, amount: i64, budget: i64) -> (u32, i64, Order) {
        let (id, price) = self.counter(escrow);
        let created = self.create(json!({"itemId":id,"amount":amount,"strategy":"market",
              "memberIds":[self.id(0)],"budget":budget,"maxUnitPrice":price}));
        assert_eq!(created["order"]["status"], "active", "{created}");
        let o = self.open();
        self.review();
        assert!(
            self.l.bots[0].on_order_trip(&o),
            "{id} {price} {:?}",
            self.l.bots[0].errand
        );
        assert_eq!(self.l.bots[0].adena, 1_000_000);
        assert_eq!(self.l.bots[3].adena, 1_000_000);
        assert_eq!(self.l.work.clan_order_trips, 1);
        self.review();
        assert_eq!(self.open().revision, o.revision);
        assert_eq!(self.l.work.clan_order_trips, 1);
        (id, price, o)
    }
    pub(super) fn arrive(&mut self) {
        self.now += 120_000;
        self.l.visit_suppliers(&self.w, Some(&self.db), self.now);
    }
    pub(super) fn held(&self, id: u32) -> i64 {
        self.n(&format!(
            "SELECT COALESCE(SUM(amount),0) FROM clan_warehouse_items WHERE selfId={id}"
        ))
    }
    fn unspent(&self, id: u32) {
        assert_eq!(self.l.work.clan_order_purchases, 0);
        assert_eq!(self.l.bots[0].adena, 1_000_000);
        assert_eq!(self.l.bots[3].adena, 1_000_000);
        assert_eq!(self.n("SELECT SUM(adena) FROM bot_life_state"), 4_000_000);
        assert_eq!(self.n("SELECT spent FROM clan_orders"), 0);
        assert_eq!(self.held(id), 0);
        assert_eq!(self.n("SELECT count(*) FROM clan_warehouse_ledger"), 0);
    }
}

#[test]
fn walking_to_escrow_respects_stock_changes_and_pays_only_the_requested_line() {
    let mut r = Rig::new();
    let (id, price, o) = r.dispatch(true, 5, 2500);
    let serialized = serde_json::to_string(&r.l.bots[0].errand).unwrap();
    r.l.bots[0].errand = serde_json::from_str(&serialized).unwrap();
    assert!(r.l.bots[0].on_order_trip(&o));
    let db = std::sync::Arc::clone(&r.db);
    let busy = db.lock().unwrap();
    r.arrive();
    assert!(r.l.bots[0].on_order_trip(&o));
    assert_eq!(r.l.work.clan_order_misses, 0);
    drop(busy);
    r.stock(id, 2, 1);
    r.arrive();
    assert_eq!(r.l.work.clan_order_purchases, 1);
    assert_eq!(r.held(id), 5);
    assert_eq!(
        r.n("SELECT count FROM afk_trade_lines WHERE selfId=1864"),
        5
    );
    assert_eq!(
        r.n("SELECT count FROM afk_trade_lines WHERE selfId=1872"),
        2
    );
    assert_eq!(
        r.n("SELECT sum(amount) FROM clan_warehouse_ledger WHERE operation='deposit'"),
        3
    );
    assert_eq!(r.open().spent, price * 3);
    assert_eq!(r.l.bots[0].adena, 1_000_000 - price * 3);
    assert_eq!(r.l.bots[3].adena, 1_000_000 + price * 3);
    assert_eq!(r.n("SELECT SUM(adena) FROM bot_life_state"), 4_000_000);
    r.review();
    assert_eq!(
        r.n("SELECT count(*) FROM clan_orders WHERE status='completed'"),
        1
    );
    assert_eq!(
        r.n("SELECT count(*) FROM clan_market_demands WHERE status='open'"),
        0
    );
    r.arrive();
    assert_eq!(r.held(id), 5);
}
#[test]
fn walking_never_reserves_a_vendor_or_lets_a_replaced_order_pay() {
    for attempt in 0..5 {
        let mut r = Rig::new();
        let (id, _, o) = r.dispatch(true, 4, 750);
        match attempt {
            0 => {
                r.l.bots[3].afk_shop.as_mut().unwrap().lines[1].price += 1;
            }
            1 => {
                r.sql
                    .execute("UPDATE afk_trade_shops SET revision=revision+1", [])
                    .unwrap();
            }
            2 => {
                r.sql.execute_batch("CREATE TRIGGER late_error BEFORE INSERT ON clan_warehouse_ledger BEGIN SELECT RAISE(ABORT,'late'); END;").unwrap();
            }
            3 => {
                assert_eq!(
                    r.command(Change::Pause, o.id, json!({"revision":o.revision}))["ok"],
                    true
                );
                assert!(!r.l.bots[0].on_order_trip(&o));
            }
            _ => {
                r.l.bots[3].loc_x += 3000;
            }
        }
        r.arrive();
        r.unspent(id);
        assert_eq!(
            r.n("SELECT count FROM afk_trade_lines WHERE selfId=1872"),
            5
        );
        assert_eq!(r.l.bots[3].afk_shop.as_ref().unwrap().lines[1].count, 5);
    }
}
#[test]
fn clan_purchase_charges_only_the_remaining_budget() {
    let mut r = Rig::new();
    let (id, price, _) = r.dispatch(true, 4, 350);
    r.arrive();
    assert_eq!(r.open().spent, 2 * price);
    assert_eq!(r.held(id), 2);
    r.review();
    assert_eq!(
        r.n("SELECT count FROM afk_trade_lines WHERE selfId=1872"),
        3
    );
    assert_eq!(r.l.work.clan_order_trips, 1);
}
#[test]
fn finite_legacy_counter_and_member_snapshot_share_the_same_transaction() {
    let mut r = Rig::new();
    let (id, price, _) = r.dispatch(false, 1, 0);
    r.arrive();
    assert_eq!(r.open().spent, price);
    assert_eq!(r.held(id), 1);
    assert_eq!(r.l.bots[3].market_stock, Some(4));
    assert_eq!(r.n(&format!("SELECT json_extract(statsJson,'$.nativeMarketStock') FROM bot_life_state WHERE characterId={}",r.id(3))),4);
}

#[test]
fn imported_wishes_and_borrowed_clan_money_are_not_spendable() {
    let mut r = Rig::new();
    let b = &mut r.l.bots[0];
    b.adena = 900_000;
    let funds = |b: &BotState| r.l.suppliers.order_budget(b).unwrap();
    b.extra_stats.insert(
        "money".into(),
        json!([77000, 2e-5, 15000, 1200000, 4e-5, 20000, 1463]),
    );
    assert_eq!(funds(b), 0);
    b.extra_stats.get_mut("money").unwrap()[3] = json!(0);
    assert_eq!(funds(b), 865000);
    let row = json!({"selfId":1864,"amount":1,"purpose":"clan","town":"Giran","at":1000,"tag":{"clanPart":60000}});
    b.extra_stats.insert("marketErrand".into(), row.clone());
    b.extra_stats.insert("marketErrands".into(), json!([row]));
    assert_eq!(funds(b), 805000);
    b.last_resolved_ms = 1801000;
    assert_eq!(funds(b), 865000);
}
