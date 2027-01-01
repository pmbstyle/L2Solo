use super::*;
use crate::persistence::AddItemSpec;

impl Rig {
    fn shots(&mut self, at: i64) {
        self.l
            .refill_from_clan(&self.w, &mut self.db.lock().unwrap(), at);
    }
    fn hunter(&mut self, index: usize, weapon: u32, magic: bool) {
        let id = self.id(index);
        self.l.chatter.membership(id, 0, self.clan);
        self.item(index, weapon, 7, 0);
        if magic {
            let b = &mut self.l.bots[index];
            b.class_id = 12;
            b.role = infer_role(&ActorRoleInput {
                class_id: Some(i64::from(b.class_id)),
                bot_character_id: None,
                level: None,
            })
            .into();
        }
    }
    fn stack(&self, i: usize, id: u32, amount: i64) {
        self.sql
            .execute(
                "INSERT INTO items(characterId,selfId,name,amount,enchant,equipped,slot)
            VALUES(?,?,?,?,0,0,0)",
                params![self.id(i), id, self.w.item_wire[&id].name, amount],
            )
            .unwrap();
    }
}

#[test]
fn partial_shot_supply_keeps_order_and_stack_reservations_and_applies_pending_swing_once() {
    let mut r = Rig::new(1);
    r.hunter(0, 129, false);
    r.stack(0, 1463, 15);
    r.put(1463, 0, 75, 25);
    r.put(1463, 0, 50, 20);
    r.put(1464, 0, 3000, 0);
    r.put(5789, 0, 5000, 0);
    r.sql.execute("INSERT INTO clan_orders(clanId,kind,itemId,amount,status) VALUES(?,'gather_item',1463,65,'paused')",[r.clan]).unwrap();
    r.refresh();
    let b = &mut r.l.bots[0];
    b.phase = "hot".into();
    b.adena = 0;
    b.bag.push(AddItemSpec {
        self_id: 1463,
        name: "Soulshot D".into(),
        enchant: 0,
        amount: -3,
        slot: 0,
        stackable: true,
    });
    assert_eq!(b.spare(1463), 12);
    r.shots(1000);
    assert_eq!(r.l.work.clan_shot_refills, 1);
    assert_eq!(r.l.work.clan_shots, 60);
    assert_eq!(r.stored(1463), 65);
    assert_eq!(r.stored(1464), 3000);
    assert_eq!(r.stored(5789), 5000);
    assert_eq!(r.l.bots[0].spare(1463), 72);
    assert!(r.l.bots[0].bag.is_empty());
    assert_eq!(
        r.value("SELECT SUM(amount) FROM items WHERE selfId=1463"),
        72
    );
    assert_eq!(
        r.value("SELECT amount FROM clan_warehouse_ledger WHERE operation='withdraw'"),
        60
    );
    r.shots(32_000);
    assert_eq!(r.l.work.clan_shots, 60);
    r.sql
        .execute("UPDATE clan_orders SET status='cancelled'", [])
        .unwrap();
    r.l.wake_clan_supplies();
    r.shots(32_010);
    assert_eq!(r.l.bots[0].spare(1463), 92);
    assert_eq!(r.stored(1463), 45);
    assert_eq!(
        r.value("SELECT COUNT(*) FROM clan_warehouse_items WHERE amount<reservedAmount"),
        0
    );
    assert_eq!(r.l.bots[0].adena, 0);
}

#[test]
fn changes_to_weapon_grade_take_effect_before_the_clan_restock() {
    let mut r = Rig::new(1);
    r.hunter(0, 1, false);
    // An unequipped starter weapon retains its original slot. Reloading
    // the kit marks it for review and must not suppress the supply wake.
    let spare = r.item(0, 10, 7, 0);
    r.sql
        .execute("UPDATE items SET equipped=0 WHERE id=?", [spare])
        .unwrap();
    r.put(129, 1, 1, 0);
    r.put(1835, 0, 700, 0);
    r.put(1463, 0, 450, 0);
    r.refresh();
    r.tick(1000);
    assert_eq!(r.worn(0, 7), (129, 1));
    r.l.reload_committed_kits(&r.w, &mut r.db.lock().unwrap());
    assert!(!r.l.bots[0].clan_kit_ready());
    r.shots(1050);
    assert_eq!(r.l.bots[0].spare(1463), 450);
    assert_eq!(r.stored(1835), 700);
    assert_eq!(r.stored(1463), 0);
    assert_eq!(
        r.value("SELECT COUNT(DISTINCT warehouseRevision) FROM clan_warehouse_ledger"),
        2
    );
}

#[test]
fn personal_beginner_stock_pending_orders_and_open_trades_prevent_duplicate_refills() {
    let mut r = Rig::new(3);
    for i in 0..3 {
        r.hunter(i, 1, false)
    }
    r.stack(0, 5789, 120);
    r.put(1835, 0, 500, 0);
    r.refresh();
    r.l.bots[1]
        .extra_stats
        .insert("acceptedIncoming".into(), serde_json::json!({"1835":120}));
    r.l.bots[2]
        .warehouse
        .get_or_insert_with(Default::default)
        .stacks
        .insert(1835, 1000);
    r.shots(1000);
    assert_eq!(r.l.work.clan_shots, 0);
    r.l.bots[1].extra_stats.remove("acceptedIncoming");
    r.l.protect_trades([r.id(1)].into_iter());
    r.shots(32_000);
    assert_eq!(r.l.work.clan_shots, 0);
    r.l.protect_trades(std::iter::empty());
    r.shots(65_000);
    assert_eq!(r.l.bots[1].spare(1835), 500);
    assert_eq!(r.stored(1835), 0);
}

#[test]
fn caster_finishes_a_usable_stack_before_switching_to_the_earning_choice() {
    let mut r = Rig::new(2);
    for i in 0..2 {
        r.hunter(i, 7, true);
        r.l.bots[i].extra_stats.insert(
            "earning".into(),
            serde_json::json!({"shotKind":"blessedSpiritshot"}),
        );
    }
    r.stack(1, 2509, 2);
    r.put(1835, 0, 300, 0);
    r.put(3947, 0, 400, 0);
    r.put(2509, 0, 500, 0);
    r.refresh();
    // The work budget may yield after skipping the unusable soulshots.
    // Three stock lines need at most three ticks even under a slow build.
    for tick in 1..=3 {
        let before = r.l.work.clan_shot_refills;
        r.shots(tick * 1000);
        assert!(r.l.work.clan_shot_refills <= before + 1);
    }
    assert_eq!(r.l.work.clan_shot_refills, 2);
    assert_eq!(r.l.bots[0].spare(3947), 400);
    assert_eq!(r.l.bots[0].spare(2509), 0);
    assert_eq!(r.l.bots[1].spare(2509), 502);
    assert_eq!(r.l.bots[1].spare(3947), 0);
    assert_eq!(r.stored(1835), 300);
}

#[test]
fn stale_order_or_failed_inventory_insert_leaves_the_clan_stock_untouched() {
    let mut r = Rig::new(1);
    r.hunter(0, 129, false);
    r.put(1463, 0, 100, 0);
    r.refresh();
    r.sql
        .execute_batch(
            "CREATE TRIGGER no_shots BEFORE INSERT ON items WHEN NEW.selfId=1463
        BEGIN SELECT RAISE(ABORT,'injected shot failure'); END;",
        )
        .unwrap();
    r.shots(1000);
    assert_eq!(r.l.work.clan_write_failures, 1);
    assert_eq!(r.l.bots[0].spare(1463), 0);
    assert_eq!(r.stored(1463), 100);
    assert_eq!(r.value("SELECT COUNT(*) FROM clan_warehouse_ledger"), 0);
    r.sql.execute_batch("DROP TRIGGER no_shots;").unwrap();
    let id = r.id(0);
    r.sql
        .execute("UPDATE characters SET clanId=0 WHERE id=?", [id])
        .unwrap();
    r.shots(40_000);
    assert_eq!(r.l.bots[0].spare(1463), 0);
    assert_eq!(r.stored(1463), 100);
    // One injected SQL failure and one stale membership.
    assert_eq!(r.l.work.clan_refusals, 2);
    assert_eq!(r.l.work.clan_write_failures, 1);
}

#[test]
fn finite_stock_is_shared_by_lowest_holdings_and_cannot_cross_clans_or_burden_limit() {
    let mut r = Rig::new(4);
    for i in 0..4 {
        r.hunter(i, 129, false)
    }
    r.stack(0, 1463, 10);
    r.stack(1, 1463, 2);
    r.put(1463, 0, 3100, 0);
    r.refresh();
    r.l.bots[2].clan_id = r.clan + 1;
    r.l.bots[3].profile.as_mut().unwrap().max_load = 1.;
    r.shots(1000);
    assert_eq!(r.l.bots[1].spare(1463), 3000);
    r.shots(2000);
    assert_eq!(r.l.bots[0].spare(1463), 112);
    assert_eq!(r.l.bots[2].spare(1463), 0);
    assert_eq!(r.l.bots[3].spare(1463), 0);
    assert_eq!(r.stored(1463), 0);
}
