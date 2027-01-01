use super::*;
use crate::persistence::AddItemSpec;

impl Rig {
    fn field(&mut self, source: u32, legacy: bool) {
        let field = |id: u32, x| BotSpot {
            habitat: Default::default(),
            key: format!("native_spot_test_{id}"),
            npc_id: id,
            x,
            y: 120000,
            z: -3000,
            npc_name: "field".into(),
            npc_level: 52.,
            npc_exp: 100.,
            npc_sp: 10.,
            npc_max_hp: 2500.,
            spacing: 250.,
        };
        self.l.spots = vec![field(1, 120000), field(source, 125000)];
        self.l.hunt_index = HuntingSpots::build(&self.l.spots, 78);
        self.l.index_order_sources(&self.w, RateProfile::default());
        for (i, b) in self.l.bots.iter_mut().enumerate() {
            b.role = ["mage", "buffer", "healer", "tank"][i].into();
            b.activity = "hunting".into();
            b.party_id = legacy.then(|| "legacy-clan-party".to_owned());
            b.merchant_title = None;
            b.hunt = None;
            b.kill_progress = 0.;
            b.bag = Bag::default();
            sync_bot_spot_location(b, &self.l.spots[0], false);
            (b.loc_x, b.loc_y, b.loc_z) = (120000, 120000, -3000);
        }
        self.db
            .lock()
            .unwrap()
            .upsert_bot_life_states(&self.l.snapshot_rows(&self.l.bots, self.now))
            .unwrap();
        if legacy {
            let members = self.l.bots.iter().map(|b| b.id).collect::<Vec<_>>();
            self.sql.execute("INSERT INTO bot_background_parties(partyId,leaderId,memberIdsJson,status,statsJson)
                VALUES('legacy-clan-party',?,?,'active',?)",params![self.id(0),json!(members).to_string(),json!({"objective":{"clanId":self.clan}}).to_string()]).unwrap();
        }
    }
    fn drop_at(&mut self, i: usize, id: u32, n: i64) {
        let w = &self.w.item_wire[&id];
        self.l.bots[i].bag.push(AddItemSpec {
            self_id: id,
            name: w.name.clone(),
            amount: n,
            slot: 0,
            enchant: 0,
            stackable: w.stackable,
        });
    }
    fn start_field(&mut self, item: u32, amount: i64) -> Order {
        let created = self.create(json!({"itemId":item,"amount":amount,"strategy":"farm"}));
        assert_eq!(created["goal"]["plan"]["kind"], "farm", "{created}");
        let o = self.open();
        self.review();
        assert_eq!(self.l.work.clan_order_expeditions, 1);
        o
    }
    fn return_party(&mut self) {
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = true;
        cfg.bot_population.background_party_enabled = true;
        self.now += 2000;
        self.l.advance_campaigns(&self.w, &cfg, &self.db, self.now);
        self.arrive();
        self.l.advance_campaigns(&self.w, &cfg, &self.db, self.now);
    }
}

#[test]
fn real_escrowed_roster_and_field_loot_survive_hydration_and_never_take_personal_stock() {
    let mut r = Rig::new();
    r.field(622, true);
    r.drop_at(2, 1872, 9);
    let order = r.start_field(1872, 5);
    assert!(
        r.l.bots
            .iter()
            .all(|b| b.clan_duty() && b.activity == "traveling")
    );
    assert_eq!(
        r.l.hunting_party(r.id(1)).unwrap(),
        [r.id(3), r.id(2), r.id(1), r.id(0)]
    );
    assert_eq!(
        r.n("SELECT count(*) FROM bot_background_parties WHERE status='dissolved'"),
        1
    );
    assert_eq!(
        r.n("SELECT count(*) FROM bot_life_state WHERE partyId='legacy-clan-party'"),
        0
    );
    assert_eq!(
        r.n("SELECT count(*) FROM clan_operation_members WHERE status='active'"),
        4
    );
    assert_eq!(
        r.n("SELECT COUNT(*) FROM clan_operations WHERE status='active' AND targetNpcId=622"),
        1
    );
    r.l.restore_campaigns(r.now);
    r.l.parties.clear();
    r.l.restore_hunting_parties();
    r.review();
    assert_eq!(r.open().revision, order.revision);
    r.arrive();
    assert!(
        r.l.bots
            .iter()
            .all(|b| b.activity == "hunting" && b.mob_id == 622)
    );
    r.review();
    assert_eq!(r.held(1872), 0);
    r.drop_at(2, 1872, 3);
    r.review();
    assert_eq!(r.held(1872), 0, "no kill inferred from a timer");
    r.l.bots[3].kills += 1;
    r.review();
    assert_eq!(r.held(1872), 3);
    assert_eq!(r.l.bots[2].spare(1872), 9);
    assert_eq!(r.n("SELECT COUNT(*) FROM clan_operations"), 1);
    r.review();
    assert_eq!(r.held(1872), 3);
    r.drop_at(0, 1872, 1);
    r.drop_at(1, 1872, 4);
    r.l.bots[0].kills += 1;
    r.review();
    assert_eq!(r.held(1872), 5);
    assert_eq!(r.l.bots[0].spare(1872) + r.l.bots[1].spare(1872), 3);
    assert_eq!(
        r.n("SELECT SUM(amount) FROM clan_warehouse_ledger WHERE operation='deposit'"),
        5
    );
    assert_eq!(r.n("SELECT json_extract(rewardJson,'$[0].amount') FROM clan_operations WHERE status='succeeded'"),5);
    assert_eq!(
        r.n("SELECT count(*) FROM clan_operation_members WHERE status='released'"),
        4
    );
    assert_eq!(
        r.n("SELECT count(*) FROM clan_orders WHERE status='completed'"),
        1
    );
    r.return_party();
    assert!(
        r.l.bots
            .iter()
            .all(|b| !b.clan_duty() && b.party_id.is_none() && b.mob_id == 1)
    );
    assert!(r.l.parties.is_empty());
}

#[test]
fn pausing_releases_reservations_and_rollback_cannot_sink_a_drop() {
    let mut r = Rig::new();
    r.field(622, false);
    let o = r.start_field(1872, 4);
    r.arrive();
    r.l.bots[1].kills += 1;
    r.drop_at(1, 1872, 3);
    r.sql.execute_batch("CREATE TRIGGER no_farm_receipt BEFORE INSERT ON clan_warehouse_ledger BEGIN SELECT RAISE(ABORT,'reject harvest'); END;").unwrap();
    r.now += 100;
    assert!(
        r.l.review_order(&r.w, &mut r.db.lock().unwrap(), r.clan, r.now)
            .is_err()
    );
    assert_eq!(r.l.bots[1].spare(1872), 3);
    assert_eq!(r.held(1872), 0);
    assert_eq!(r.n("SELECT COUNT(*) FROM items WHERE selfId=1872"), 0);
    r.sql
        .execute_batch("DROP TRIGGER no_farm_receipt;")
        .unwrap();
    assert_eq!(
        r.command(Change::Pause, o.id, json!({"revision":o.revision}))["ok"],
        true
    );
    assert_eq!(
        r.n("SELECT count(*) FROM clan_operation_members WHERE status='active'"),
        0
    );
    assert_eq!(
        r.n("SELECT count(*) FROM clan_operations WHERE status='cancelled'"),
        1
    );
    r.l.restore_campaigns(r.now);
    r.review();
    r.return_party();
    assert_eq!(r.held(1872), 0);
    assert_eq!(r.l.bots[1].spare(1872), 3);
    assert!(r.l.bots.iter().all(|b| !b.clan_duty()));
}

#[test]
fn reservations_are_exclusive_and_an_aborted_dispatch_does_not_tear_down_the_previous_roster() {
    let mut r = Rig::new();
    r.field(622, true);
    let two = [r.id(0), r.id(2)];
    let order = r.create(json!({"itemId":1872,"amount":4,"strategy":"farm","memberIds":two}));
    r.review();
    assert_eq!(r.l.work.clan_order_expeditions, 0);
    let members = [r.id(0), r.id(2), r.id(3)];
    assert_eq!(
        r.command(
            Change::Edit,
            order["order"]["id"].as_i64().unwrap(),
            json!({"revision":r.open().revision,"memberIds":members})
        )["ok"],
        true
    );
    r.sql.execute_batch("CREATE TRIGGER refuse_roster BEFORE INSERT ON clan_operation_members BEGIN SELECT RAISE(ABORT,'no more'); END;").unwrap();
    assert!(
        r.l.review_order(&r.w, &mut r.db.lock().unwrap(), r.clan, r.now)
            .is_err()
    );
    assert_eq!(r.n("SELECT count(*) FROM clan_operations"), 0);
    assert_eq!(
        r.n("SELECT count(*) FROM bot_life_state WHERE partyId='legacy-clan-party'"),
        4
    );
    assert!(
        r.l.bots
            .iter()
            .all(|b| !b.clan_duty() && b.activity == "hunting")
    );
    r.sql.execute_batch("DROP TRIGGER refuse_roster;").unwrap();
    r.review();
    assert_eq!(r.l.work.clan_order_expeditions, 1);
    assert_eq!(
        r.n("SELECT count(*) FROM clan_operation_members WHERE status='active'"),
        3
    );
    assert!(r.l.bots[1].party_id.is_none());
    r.l.bots[3].dead = true;
    r.review();
    assert_eq!(
        r.n("SELECT count(*) FROM clan_operations WHERE status='failed' AND deaths=1"),
        1
    );
    assert_eq!(
        r.n("SELECT count(*) FROM clan_operation_members WHERE status='active'"),
        0
    );
    assert_eq!(r.held(1872), 0);
}

#[test]
fn archer_of_greed_tunic_is_reserved_until_the_recipient_returns_then_equipped_once() {
    let mut r = Rig::new();
    r.field(660, false);
    r.l.bots[1].class_id = 40;
    r.l.bots[1].role = "mage".into();
    r.refresh();
    let o = r.start_field(439, 1);
    assert_eq!(o.plan["delivery"]["kind"], "best_upgrade");
    r.arrive();
    r.l.bots[2].kills += 1;
    r.drop_at(2, 439, 1);
    r.review();
    assert_eq!(r.held(439), 1);
    let order = r.open();
    assert_eq!(
        order.plan["delivery"]["status"], "waiting_member",
        "{order:?}"
    );
    let target = order.plan["delivery"]["nextRecipient"]["memberId"]
        .as_i64()
        .unwrap();
    r.return_party();
    r.l.save_on_close(&r.w, &r.db, r.now);
    r.review();
    r.review();
    assert_eq!(
        r.n("SELECT COUNT(*) FROM clan_orders WHERE status='completed'"),
        1
    );
    assert_eq!(r.held(439), 0);
    assert_eq!(
        r.n("SELECT characterId FROM items WHERE selfId=439 AND equipped=1"),
        target
    );
    assert_eq!(
        r.n("SELECT COUNT(*) FROM clan_warehouse_ledger WHERE selfId=439 AND operation='withdraw'"),
        1
    );
}

#[test]
fn steel_uses_only_the_missing_ore_from_the_expedition_and_keeps_the_reserve() {
    let mut r = Rig::new();
    r.field(754, false);
    let smith = r.smith();
    r.l.bots[smith].activity = "crafting".into();
    r.stock(2137, 1, 0);
    r.stock(1865, 5, 0);
    r.stock(1869, 4, 2);
    let created = r.create(json!({"itemId":1880,"amount":1,"strategy":"craft"}));
    assert_eq!(created["goal"]["plan"]["kind"], "farm", "{created}");
    assert_eq!(created["goal"]["plan"]["craft"]["nextItemId"], 1869);
    r.review();
    assert!(!r.l.bots[smith].clan_duty());
    assert_eq!(
        r.n("SELECT COUNT(*) FROM clan_operation_members WHERE status='active'"),
        3
    );
    r.arrive();
    r.l.bots[3].kills += 1;
    r.drop_at(3, 1869, 5);
    r.review();
    assert_eq!(r.l.bots[3].spare(1869), 2);
    assert_eq!(r.held(1869), 2);
    assert_eq!(r.held(1880), 1);
    assert_eq!(r.n("SELECT json_extract(rewardJson,'$[0].amount') FROM clan_operations WHERE status='succeeded'"),3);
    assert_eq!(
        r.n("SELECT COUNT(*) FROM clan_orders WHERE status='completed'"),
        1
    );
}

#[test]
fn invalid_party_and_existing_player_companion_are_never_reclaimed() {
    let mut r = Rig::new();
    r.field(622, false);
    let ids = [r.id(0), r.id(1), r.id(3)];
    r.l.bots[3].activity = "party_companion".into();
    let o = r.create(json!({"itemId":1872,"amount":1,"strategy":"farm","memberIds":ids}));
    assert_eq!(o["ok"], true);
    r.review();
    assert_eq!(r.l.work.clan_order_expeditions, 0);
    r.l.bots[3].activity = "hunting".into();
    r.l.bots[3].party_id = Some("player-7".into());
    r.now += 100;
    assert!(
        r.l.review_order(&r.w, &mut r.db.lock().unwrap(), r.clan, r.now)
            .is_err()
    );
    assert_eq!(r.l.bots[3].party_id.as_deref(), Some("player-7"));
    assert_eq!(r.n("SELECT count(*) FROM clan_operations"), 0);
}

#[test]
fn a_spoil_only_part_requires_a_real_skill_and_reserves_its_provider_even_at_party_cap() {
    let mut r = Rig::new();
    r.field(754, false);
    let mut cfg = SimulationConfig::default();
    cfg.bot_population.party_max_size = 3;
    cfg.bot_population.background_party_enabled = true;
    r.l.configure_fields(&cfg);
    let mut rates = RateProfile::default();
    rates.drop = 0.;
    rates.spoil = 5.;
    r.l.index_order_sources(&r.w, rates);
    let item = 1967;
    let c = r.create(json!({"itemId":item,"amount":1,"strategy":"farm"}));
    assert_eq!(c["order"]["status"], "blocked", "{c}");
    r.l.bots[0].profile.as_mut().unwrap().kit.skills = vec![(254, 7, false)];
    r.l.bots[0].role = "spoiler".into();
    r.review();
    let o = r.open();
    assert_eq!(o.plan["spoilMemberId"], r.id(0), "{o:?}");
    let party = r.l.hunting_party(r.id(0)).unwrap();
    assert_eq!(party.len(), 3);
    assert!(party.contains(&r.id(0)));
    assert!(party.contains(&r.id(3)));
}
