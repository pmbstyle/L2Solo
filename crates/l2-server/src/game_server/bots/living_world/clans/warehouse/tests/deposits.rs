use super::*;
use crate::persistence::WarehouseLineSpec;

impl Rig {
    fn deposit(&mut self, item: u32, bonus: i16, enabled: bool) {
        let object = self.item(0, item, 0, bonus);
        self.db
            .lock()
            .unwrap()
            .clan_warehouse_deposit_for_game(
                self.id(0),
                self.clan,
                &[WarehouseLineSpec {
                    item_id: object,
                    self_id: item,
                    amount: 1,
                    stackable: false,
                }],
                200,
                0,
                100,
                enabled,
            )
            .unwrap();
    }
    fn human_mode(&mut self) {
        self.l.clans.clear();
        self.sql
            .execute(
                "INSERT INTO clan_simulation_clans(clanId,mode,createdAt,updatedAt)
            VALUES(?,'player_managed',1,1) ON CONFLICT(clanId) DO UPDATE SET mode='player_managed'",
                [self.clan],
            )
            .unwrap();
        self.l.bots[0].activity = "merchant".into();
        self.l.chatter.membership(self.id(1), 0, self.clan);
        self.refresh();
    }
    fn check_deposit(&mut self, now: i64) -> bool {
        let mut db = self.db.lock().unwrap();
        let checked = self.l.deposit_step(&self.w, &mut db, None, now).unwrap();
        self.l.reload_committed_kits(&self.w, &mut db);
        checked
    }
}

#[test]
fn a_deposit_with_disabled_bots_is_never_replayed_and_returned_gear_is_not_a_new_order() {
    let mut r = Rig::new(2);
    r.item(1, 44, 6, 2);
    r.human_mode();
    r.deposit(46, 7, false);
    assert!(!r.check_deposit(1000));
    assert_eq!(r.value("SELECT COUNT(*) FROM clan_actions"), 0);
    r.deposit(45, 3, true);
    assert!(r.check_deposit(1010));
    assert_eq!(r.worn(1, 6), (45, 3));
    assert_eq!(r.stored(46), 1);
    assert_eq!(r.stored(44), 1);
    assert_eq!(
        r.value("SELECT COUNT(*) FROM clan_actions WHERE status='succeeded'"),
        1
    );
    assert!(!r.check_deposit(100_000));
    assert_eq!(
        r.l.bots[1]
            .profile
            .as_ref()
            .unwrap()
            .kit
            .items
            .iter()
            .find(|i| i.slot == 6 && i.equipped)
            .unwrap()
            .self_id,
        45
    );
}

#[test]
fn a_returned_player_item_or_a_member_leaving_invalidates_exactly_that_receipt() {
    let mut r = Rig::new(2);
    r.human_mode();
    r.deposit(45, 3, true);
    r.sql
        .execute("DELETE FROM clan_warehouse_items", [])
        .unwrap();
    r.put(45, 3, 1, 0);
    assert!(r.check_deposit(1000));
    assert_eq!(r.stored(45), 1);
    assert_eq!(r.value("SELECT COUNT(*) FROM clan_actions WHERE reasonCode='stock_changed' AND status='cancelled'"),1);
    r.deposit(46, 3, true);
    r.sql
        .execute("UPDATE characters SET clanId=0 WHERE id=?", [r.id(1)])
        .unwrap();
    assert!(r.check_deposit(2000));
    assert_eq!(r.stored(46), 1);
    assert_eq!(r.value("SELECT COUNT(*) FROM clan_warehouse_ledger"), 0);
    r.l.set_membership(1, 0);
    assert!(r.check_deposit(10_000));
    assert_eq!(
        r.value("SELECT COUNT(*) FROM clan_actions WHERE status='cancelled'"),
        2
    );
}

#[test]
fn a_paused_order_keeps_the_gear_through_reopen_until_explicit_release() {
    let mut r = Rig::new(2);
    r.human_mode();
    r.deposit(45, 2, true);
    r.sql.execute("INSERT INTO clan_orders(clanId,kind,itemId,amount,status) VALUES(?,'gather_item',45,1,'paused')",[r.clan]).unwrap();
    assert!(r.check_deposit(2000));
    assert_eq!(r.stored(45), 1);
    let mut reopened = WorldStore::open(&r.db.lock().unwrap().db_path()).unwrap().0;
    reopened.set_world_data(std::sync::Arc::clone(&r.w));
    r.db = Arc::new(Mutex::new(reopened));
    r.sql
        .execute("UPDATE clan_orders SET status='cancelled'", [])
        .unwrap();
    assert!(r.check_deposit(10_000));
    assert_eq!(r.worn(1, 6), (45, 2));
    assert_eq!(
        r.value("SELECT COUNT(*) FROM clan_actions WHERE attempt=2 AND status='succeeded'"),
        1
    );
    assert_eq!(
        r.value("SELECT COUNT(*) FROM clan_simulation_clans WHERE mode='player_managed'"),
        1
    );
}
