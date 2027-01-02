use super::*;
use crate::persistence::AddItemSpec;

impl Rig {
    pub(super) fn smith(&mut self) -> usize {
        let smith = 2;
        for b in &mut self.l.bots {
            b.class_id = 5;
            b.profile.as_mut().unwrap().kit.skills.clear();
        }
        self.sql.execute("INSERT OR REPLACE INTO skills(characterId,selfId,name,passive,level) VALUES(?,172,'Create Item',1,9)",[self.id(smith)]).unwrap();
        let b = &mut self.l.bots[smith];
        b.class_id = 57;
        b.profile.as_mut().unwrap().kit.skills.push((172, 9, true));
        b.mp = 1000.;
        b.max_mp = 1000.;
        smith
    }
    fn qty(&self, item: u32) -> i64 {
        self.n(&format!(
            "SELECT COALESCE(SUM(amount),0) FROM clan_warehouse_items WHERE selfId={item}"
        ))
    }
    fn attempt(&mut self, o: &Order, roll: f64) -> io::Result<bool> {
        let mut db = self.db.lock().unwrap();
        let owner = db.order_owner(self.clan)?.unwrap();
        self.now += 100;
        self.l
            .make_order_batch(&self.w, &mut db, owner, o, self.now, roll)
    }
}

#[test]
fn funded_steel_combines_pending_items_and_clan_stock_without_using_personal_storage() {
    let mut r = Rig::new();
    let smith = r.smith();
    let dwarf = r.id(smith);
    r.stock(2137, 1, 0);
    r.stock(1865, 7, 2);
    r.stock(1869, 3, 0);
    r.l.bots[smith].bag.push(AddItemSpec {
        self_id: 1869,
        name: "Iron Ore".into(),
        amount: 2,
        slot: 0,
        enchant: 0,
        stackable: true,
    });
    r.sql.execute("INSERT INTO warehouse_items(characterId,selfId,amount,name) VALUES(?,1865,5,'Varnish')",[dwarf]).unwrap();
    let c = r.create(json!({"itemId":1880,"amount":1,"strategy":"craft"}));
    assert_eq!(c["goal"]["plan"]["kind"], "craft", "{c}");
    let o = r.open();
    r.l.protect_trades([dwarf].into_iter());
    r.review();
    assert_eq!(r.qty(2137), 1);
    r.l.protect_trades(std::iter::empty());
    r.sql
        .execute_batch(
            "CREATE TRIGGER deny_craft BEFORE INSERT ON clan_warehouse_items WHEN NEW.selfId=1880
        BEGIN SELECT RAISE(ABORT,'stop after ingredients');END;",
        )
        .unwrap();
    assert!(r.attempt(&o, 0.).is_err());
    assert_eq!(r.qty(2137), 1);
    assert_eq!(r.qty(1865), 7);
    assert_eq!(r.n("SELECT COUNT(*) FROM clan_warehouse_ledger"), 0);
    assert_eq!(r.l.bots[smith].mp, 1000.);
    assert_eq!(r.l.bots[smith].spare(1869), 2);
    assert_eq!(
        r.n("SELECT COUNT(*) FROM character_recipes WHERE recipeId=30"),
        0
    );
    r.sql.execute_batch("DROP TRIGGER deny_craft;").unwrap();
    r.review();
    assert_eq!(r.qty(2137), 0);
    assert_eq!(r.qty(1865), 2);
    assert_eq!(r.qty(1869), 0);
    assert_eq!(r.qty(1880), 1);
    assert_eq!(
        r.n("SELECT SUM(amount) FROM warehouse_items WHERE selfId=1865"),
        5
    );
    assert_eq!(
        r.n("SELECT COUNT(*) FROM character_recipes WHERE recipeId=30"),
        1
    );
    assert_eq!(
        r.n("SELECT COUNT(*) FROM clan_orders WHERE status='completed'"),
        1
    );
    assert_eq!(
        r.n("SELECT COUNT(DISTINCT warehouseRevision) FROM clan_warehouse_ledger"),
        1
    );
    assert_eq!(r.l.bots[smith].spare(1869), 0);
    assert_eq!(r.n("SELECT COUNT(*) FROM items WHERE selfId=1869"), 0);
    let saved = r.n(&format!(
        "SELECT CAST(mp AS INTEGER) FROM bot_life_state WHERE characterId={dwarf}"
    ));
    assert_eq!(saved, 990);
    r.review();
    assert_eq!(r.qty(1880), 1);
}

#[test]
fn real_quarter_chance_spends_mp_and_inputs_on_failure_and_stale_work_spends_nothing() {
    let mut r = Rig::new();
    let i = r.smith();
    r.stock(3838, 1, 0);
    r.stock(3845, 2, 0);
    let c = r.create(json!({"itemId":3846,"amount":2,"strategy":"craft"}));
    assert_eq!(c["goal"]["plan"]["craft"]["successRate"], 25, "{c}");
    let first = r.open();
    assert!(r.attempt(&first, 0.99).unwrap());
    assert_eq!(r.qty(3846), 0);
    assert_eq!(r.qty(3845), 1);
    assert_eq!(r.qty(3838), 0);
    assert_eq!(r.l.bots[i].mp, 900.);
    assert_eq!(
        r.n("SELECT COUNT(*) FROM clan_goal_events WHERE reasonCode='craft_failed'"),
        1
    );
    let edit = r.command(
        Change::Edit,
        first.id,
        json!({"revision":first.revision,"amount":3}),
    );
    assert_eq!(edit["goal"]["progress"], 0);
    assert_eq!(edit["goal"]["plan"]["craft"]["learned"], true);
    assert!(r.attempt(&first, 0.).is_err());
    assert_eq!(r.l.bots[i].mp, 900.);
    let next = r.open();
    assert!(r.attempt(&next, 0.).unwrap());
    assert_eq!(r.l.bots[i].mp, 800.);
    assert_eq!(r.qty(3846), 1);
    assert_eq!(r.qty(3845), 0);
    r.review();
    assert_eq!(r.open().plan["delivery"]["deliveredAmount"], 1);
    assert_eq!(
        r.n("SELECT COUNT(*) FROM character_recipes WHERE recipeId=322"),
        1
    );
}

#[test]
fn recursive_composite_armor_order_learns_three_recipes_and_equips_one_winner() {
    let mut r = Rig::new();
    r.smith();
    for (id, n) in [
        (1977, 10),
        (1890, 21),
        (1887, 27),
        (1459, 95),
        (2131, 48),
        (1876, 40),
        (1878, 22),
        (1879, 20),
        (1873, 40),
        (2222, 1),
        (2147, 1),
        (2141, 1),
    ] {
        r.stock(id, n, 0);
    }
    let c = r.create(json!({"itemId":60,"amount":1,"strategy":"craft"}));
    assert_eq!(
        c["goal"]["plan"]["reasonCode"], "clan_craft_component_ready",
        "{c}"
    );
    let next = &c["goal"]["plan"]["craft"];
    assert_eq!(next["nextItemName"], "Silver Mold");
    let mold = next["materials"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["selfId"] == 1886)
        .unwrap();
    assert_eq!(mold["missing"], 4);
    for _ in 0..9 {
        r.review();
    }
    assert_eq!(r.qty(60), 1);
    assert_eq!(r.qty(1886), 0);
    assert_eq!(r.qty(1892), 0);
    assert_eq!(r.qty(1878), 2);
    assert_eq!(
        r.n("SELECT COUNT(*) FROM character_recipes WHERE recipeId IN (34,40,115)"),
        3
    );
    assert_eq!(
        r.n("SELECT COUNT(*) FROM clan_warehouse_ledger WHERE operation='deposit' AND selfId=1886"),
        4
    );
    assert_eq!(
        r.n("SELECT COUNT(*) FROM clan_warehouse_ledger WHERE operation='deposit' AND selfId=1892"),
        4
    );
    assert_eq!(r.open().plan["delivery"]["deliveredAmount"], 0);
    r.review();
    assert_eq!(r.qty(60), 0);
    assert_eq!(
        r.n("SELECT COUNT(*) FROM items WHERE selfId=60 AND equipped=1"),
        1
    );
    assert_eq!(
        r.n("SELECT COUNT(*) FROM clan_orders WHERE status='completed'"),
        1
    );
    assert_eq!(r.l.work.clan_order_crafts, 9);
}

#[test]
fn only_the_assigned_smith_can_craft_with_the_customers_materials_in_reach() {
    for moved in [false, true] {
        let mut r = Rig::new();
        let smith = r.smith();
        r.stock(2137, 1, 0);
        r.stock(1865, 5, 0);
        r.stock(1869, 3, 0);
        let b = &mut r.l.bots[smith];
        (b.loc_x, b.loc_y, b.loc_z) = (81750, 148000, -3460);
        b.activity = "crafting".into();
        let b = &mut r.l.bots[0];
        (b.loc_x, b.loc_y, b.loc_z) = (81000, 148000, -3460);
        (b.spot_x, b.spot_y, b.spot_z) = (81000, 148000, -3460);
        b.bag.push(AddItemSpec {
            self_id: 1869,
            name: "Iron Ore".into(),
            amount: 2,
            slot: 0,
            enchant: 0,
            stackable: true,
        });
        let result = r.create(
            json!({"itemId":1880,"amount":1,"strategy":"craft","memberIds":[r.id(0),r.id(smith)]}),
        );
        assert_eq!(
            result["goal"]["plan"]["craft"]["customerId"],
            r.id(0),
            "{result}"
        );
        let o = r.open();
        r.review();
        assert!(r.l.bots[0].on_order_trip(&o));
        assert_eq!(r.l.bots[0].spare(1869), 2);
        assert_eq!(r.l.bots[smith].mp, 1000.);
        if moved {
            r.l.bots[smith].loc_x += 5000;
        }
        r.arrive();
        assert_eq!(r.l.work.clan_order_trips, 1);
        assert_eq!(r.l.work.clan_order_misses, u64::from(moved));
        assert_eq!(r.qty(1880), i64::from(!moved));
        assert_eq!(r.qty(2137), i64::from(moved));
        assert_eq!(r.l.bots[0].spare(1869), if moved { 2 } else { 0 });
        assert_eq!(r.l.bots[smith].mp < 1000., !moved);
    }
}
