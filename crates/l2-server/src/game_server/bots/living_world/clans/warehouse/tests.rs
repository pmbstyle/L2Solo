use super::super::tests::setup;
use super::*;
use crate::game_server::tests::TempDirGuard;
use rusqlite::{Connection, params};
use std::sync::OnceLock;

struct Rig {
    l: LivingWorld,
    db: Arc<Mutex<WorldStore>>,
    sql: Connection,
    w: Arc<LoadedWorldData>,
    clan: i64,
    _guard: TempDirGuard,
}
impl Rig {
    fn new(n: usize) -> Self {
        static W: OnceLock<Arc<LoadedWorldData>> = OnceLock::new();
        let w = std::sync::Arc::clone(W
            .get_or_init(|| {
                Arc::new(
                    LoadedWorldData::load_from_dir(
                        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data"),
                    )
                    .unwrap(),
                )
            }));
        let (_guard, db, _, mut l) = setup(2, n);
        let clan = l.clans[0].id;
        let sql = Connection::open(db.lock().unwrap().db_path()).unwrap();
        db.lock().unwrap().set_world_data(std::sync::Arc::clone(&w));
        sql.execute_batch("DELETE FROM items;").unwrap();
        for b in &mut l.bots {
            b.class_id = 5;
            b.level = 52;
            b.role = "tank".into();
            b.hp = 100.;
            b.max_hp = 100.;
        }
        Self {
            l,
            db,
            sql,
            w,
            clan,
            _guard,
        }
    }
    fn id(&self, i: usize) -> i64 {
        self.l.bots[i].id
    }
    fn item(&self, i: usize, id: u32, slot: i32, enchant: i16) -> i64 {
        self.sql
            .execute(
                "INSERT INTO items(characterId,selfId,name,amount,enchant,equipped,slot)
            VALUES(?,?,?,1,?,?,?)",
                params![
                    self.id(i),
                    id,
                    self.w.item_wire[&id].name,
                    enchant,
                    slot > 0,
                    slot
                ],
            )
            .unwrap();
        self.sql.last_insert_rowid()
    }
    fn put(&self, id: u32, enchant: i16, amount: i64, reserved: i64) -> i64 {
        self.sql
            .execute(
                "INSERT INTO clan_warehouse_items(clanId,selfId,name,amount,enchant,reservedAmount)
            VALUES(?,?,?,?,?,?)",
                params![
                    self.clan,
                    id,
                    self.w.item_wire[&id].name,
                    amount,
                    enchant,
                    reserved
                ],
            )
            .unwrap();
        self.sql.last_insert_rowid()
    }
    fn value(&self, sql: &str) -> i64 {
        self.sql.query_row(sql, [], |r| r.get(0)).unwrap()
    }
    fn stored(&self, id: u32) -> i64 {
        self.sql
            .query_row(
                "SELECT COALESCE(SUM(amount),0) FROM clan_warehouse_items WHERE selfId=?",
                [id],
                |r| r.get(0),
            )
            .unwrap()
    }
    fn worn(&self, index: usize, slot: i32) -> (u32, i16) {
        self.sql
            .query_row(
                "SELECT selfId,enchant FROM items WHERE characterId=? AND slot=? AND equipped=1",
                params![self.id(index), slot],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
    }
    fn refresh(&mut self) {
        let mut db = self.db.lock().unwrap();
        db.take_changed_combat_kits();
        for b in &mut self.l.bots {
            let kit = Kit {
                items: db.load_items(b.id).unwrap(),
                skills: Vec::new(),
            };
            profile::refresh(b, &self.w, kit, &[], false);
            b.profile.as_mut().unwrap().gear_reviewed = true;
        }
    }
    fn tick(&mut self, at: i64) {
        self.l
            .exchange_clan_gear(&self.w, &mut self.db.lock().unwrap(), at);
    }
    fn offer(&mut self) {
        self.put(57, 0, 100_000, 1_000);
        self.item(0, 46, 6, 0);
        self.item(0, 45, 0, 0);
        self.item(1, 44, 6, 1);
        self.refresh();
    }
}

#[test]
fn full_plate_returns_both_pieces_with_enchants_and_honors_partial_reservations() {
    let mut r = Rig::new(1);
    r.l.bots[0].party_id = Some("native_party_7".into());
    r.item(0, 354, 10, 1);
    r.item(0, 34, 11, 2);
    r.put(356, 3, 2, 1);
    r.refresh();
    r.tick(1000);
    assert_eq!(r.l.work.clan_gear_exchanges, 1);
    assert_eq!(r.l.work.clan_gear_returns, 2);
    assert_eq!(r.worn(0, 15), (356, 3));
    assert_eq!(r.stored(356), 1);
    assert_eq!(
        r.value("SELECT reservedAmount FROM clan_warehouse_items WHERE selfId=356"),
        1
    );
    assert_eq!(r.value("SELECT COUNT(*) FROM clan_warehouse_items WHERE (selfId=354 AND enchant=1) OR (selfId=34 AND enchant=2)"),2);
    assert_eq!(
        r.value("SELECT COUNT(*) FROM clan_warehouse_ledger WHERE warehouseRevision=1"),
        3
    );
    assert_eq!(r.value("SELECT COUNT(*) FROM bot_life_state WHERE partyId='native_party_7' AND json_extract(statsJson,'$.lastClanWarehouseTransfer.selfId')=356"),1);
    assert!(
        r.db.lock()
            .unwrap()
            .take_changed_combat_kits()
            .contains(&r.id(0))
    );
    r.refresh();
    r.tick(100000);
    assert_eq!(r.l.work.clan_gear_exchanges, 1);
}

#[test]
fn idle_hot_member_can_upgrade_its_weaker_ring_after_leaving_a_trade() {
    let mut r = Rig::new(1);
    r.item(0, 882, 4, 2);
    r.item(0, 875, 5, 0);
    r.put(881, 1, 1, 0);
    r.l.bots[0].phase = "hot".into();
    r.refresh();
    let id = r.id(0);
    r.l.protect_trades([id].into_iter());
    r.tick(10);
    assert_eq!(r.stored(881), 1);
    r.l.protect_trades(std::iter::empty());
    r.tick(30_010);
    assert_eq!(r.worn(0, 4), (882, 2));
    assert_eq!(r.worn(0, 5), (881, 1));
    assert_eq!(r.stored(875), 1);
    assert_eq!(r.stored(881), 0);
}

#[test]
fn hot_or_party_giver_keeps_its_bag_but_a_free_member_can_be_compensated_once() {
    let mut r = Rig::new(2);
    r.offer();
    r.l.bots[0].phase = "hot".into();
    r.tick(5000);
    r.l.bots[0].phase = "cold".into();
    r.l.bots[0].party_id = Some("shared".into());
    r.tick(70_000);
    assert_eq!(r.l.work.clan_gear_offered, 0);
    r.l.bots[0].party_id = None;
    r.tick(145_000);
    assert_eq!(r.l.work.clan_gear_offered, 1);
    assert_eq!(r.worn(1, 6), (45, 0));
    let paid = r.l.work.clan_gear_paid as i64;
    assert!(paid > 0 && paid <= 31_300 / 4);
    assert_eq!(r.l.bots[0].adena, 1_000_000 + paid);
    assert_eq!(r.stored(57), 100_000 - paid);
    assert_eq!(
        r.value("SELECT SUM(adena) FROM bot_life_state") + r.stored(57),
        2_100_000
    );
    assert_eq!(r.value("SELECT COUNT(*) FROM items WHERE selfId=45"), 1);
    assert_eq!(
        r.value("SELECT COUNT(*) FROM clan_warehouse_items WHERE selfId=44 AND enchant=1"),
        1
    );
    r.refresh();
    r.tick(250_000);
    assert_eq!(r.l.work.clan_gear_offered, 1);
    assert_eq!(r.stored(57), 100_000 - paid);
    assert_eq!(
        r.value(
            "SELECT COUNT(*) FROM clan_warehouse_ledger WHERE operation='clan_gear_compensation'"
        ),
        1
    );
}

#[test]
fn hostility_prevents_a_transfer_and_a_friend_receives_it_free() {
    let mut r = Rig::new(3);
    r.offer();
    let (enemy, friend) = (r.id(2), r.id(1));
    r.l.bots[0].remember(enemy, Interaction::Killed, false, 1000);
    r.l.bots[0].remember(friend, Interaction::Resurrected, false, 1000);
    r.tick(1000);
    assert_eq!(
        r.worn(1, 6),
        (45, 0),
        "the enemy's empty slot was a bigger gain"
    );
    assert_eq!(r.stored(57), 100_000);
    assert_eq!(r.l.work.clan_gear_paid, 0);
}

#[test]
fn failed_last_ledger_entry_rolls_back_gear_money_and_pending_loot_then_can_retry() {
    let mut r = Rig::new(2);
    r.offer();
    r.l.bots[0].bag.push(crate::persistence::AddItemSpec {
        self_id: 1864,
        amount: 7,
        name: "Stem".into(),
        stackable: true,
        slot: 0,
        enchant: 0,
    });
    r.sql.execute_batch("CREATE TRIGGER reject_withdraw BEFORE INSERT ON clan_warehouse_ledger
        WHEN NEW.operation='withdraw' BEGIN SELECT RAISE(ABORT,'injected failure after payment'); END;").unwrap();
    r.tick(2000);
    assert_eq!(r.l.work.clan_write_failures, 1);
    assert_eq!(r.value("SELECT COUNT(*) FROM clan_warehouse_ledger"), 0);
    assert_eq!(r.value("SELECT COUNT(*) FROM items WHERE selfId=1864"), 0);
    assert_eq!(r.stored(57), 100_000);
    assert_eq!(r.l.bots[0].adena, 1_000_000);
    assert_eq!(r.l.bots[0].spare(45), 1);
    assert_eq!(r.l.bots[0].spare(1864), 7);
    assert_eq!(r.worn(1, 6), (44, 1));
    assert!(r.db.lock().unwrap().take_changed_combat_kits().is_empty());
    r.sql
        .execute_batch("DROP TRIGGER reject_withdraw;")
        .unwrap();
    r.tick(65_000);
    r.tick(130_000);
    assert_eq!(r.worn(1, 6), (45, 0));
    assert_eq!(
        r.value("SELECT SUM(amount) FROM items WHERE selfId=1864"),
        7
    );
    assert!(r.l.bots[0].bag.is_empty());
    assert_eq!(r.l.work.clan_gear_offered, 1);
}

#[test]
fn live_reservations_orders_wrong_grade_and_stale_paperdolls_are_never_overwritten() {
    let mut r = Rig::new(1);
    r.put(848, 0, 1, 1);
    r.put(858, 0, 1, 0);
    r.put(913, 0, 1, 0);
    let stock = r.put(881, 0, 1, 0);
    r.sql.execute("INSERT INTO clan_orders(clanId,kind,itemId,amount,status) VALUES(?,'gather_item',913,1,'paused')",[r.clan]).unwrap();
    r.refresh();
    let select = |r: &Rig| {
        r.l.review_stock(
            &r.w,
            &r.db.lock().unwrap(),
            &r.l.clans[0],
            &mut Cursor::default(),
            1000,
        )
        .unwrap()
        .unwrap()
    };
    let plan = select(&r);
    assert_eq!(plan.lot.object, stock);
    let owner = r.l.clans[0].account();
    r.sql
        .execute(
            "UPDATE clan_warehouse_items SET reservedAmount=1 WHERE id=?",
            [stock],
        )
        .unwrap();
    assert!(
        r.l.settle_gear(&mut r.db.lock().unwrap(), owner, plan, 2000)
            .is_err()
    );
    r.sql
        .execute(
            "UPDATE clan_warehouse_items SET reservedAmount=0 WHERE id=?",
            [stock],
        )
        .unwrap();
    r.item(0, 875, 4, 0);
    assert!(
        r.l.settle_gear(&mut r.db.lock().unwrap(), owner, plan, 3000)
            .is_err()
    );
    assert_eq!(r.value("SELECT COUNT(*) FROM clan_warehouse_ledger"), 0);
    assert_eq!(r.value("SELECT COUNT(*) FROM clan_warehouse_items"), 4);
}

#[test]
fn no_payment_from_committed_treasury_or_a_reserved_piece() {
    let mut r = Rig::new(2);
    r.offer();
    r.sql
        .execute(
            "UPDATE clan_warehouse_items SET reservedAmount=amount WHERE selfId=57",
            [],
        )
        .unwrap();
    r.l.bots[0].extra_stats.insert(
        "inventory".into(),
        serde_json::json!({"45":{"protected":true}}),
    );
    r.tick(1000);
    assert_eq!(r.l.work.clan_gear_offered, 0);
    r.l.bots[0].extra_stats.remove("inventory");
    r.tick(70_000);
    assert_eq!(r.worn(1, 6), (45, 0));
    assert_eq!(r.stored(57), 100_000);
    assert_eq!(r.l.work.clan_gear_paid, 0);
}

mod deposits;
mod supplies;
mod writer;
