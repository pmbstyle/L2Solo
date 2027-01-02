use super::*;
use l2_clan_core::alliance::{Action::*, BLOOD, CHEST_MS, LOYALTY, RECIPE};
use l2_clan_core::clan_rules_ext::{ALLIANCE_HERBS, ALLIANCE_POISON_DURATION_MS};

const START: i64 = 100;

struct Trial {
    db: WorldStore,
    clan: i64,
    ids: [i64; 4],
}
impl Trial {
    fn new() -> Self {
        let mut db = WorldStore::open(Path::new(":memory:")).unwrap().0;
        let ids = ["Lord", "First", "Second", "Third"].map(|name| {
            db.create_bot_character(name, name, 0, 0, 0, 1, (1, 1, 1), 80., 80., 30., 30.)
                .unwrap()
        });
        let clan = db.create_clan("QClan", ids[0]).unwrap().id;
        db.set_clan_level(clan, 3).unwrap();
        for &id in &ids[1..] {
            assert!(db.add_clan_member(id, clan, 0).unwrap());
        }
        let mut t = Self { db, clan, ids };
        assert!(t.start(1).is_err());
        t.start(0).unwrap();
        let [_, a, b, c] = ids;
        for (slot, id) in [a, b, c].into_iter().enumerate() {
            t.do_it(0, Assign { slot, id });
        }
        t.do_it(0, Ritual);
        t
    }
    fn start(&mut self, i: usize) -> Result<Receipt, &'static str> {
        self.db
            .alliance_step(
                Request {
                    clan: self.clan,
                    actor: self.ids[i],
                    now: START,
                    rate: 1.,
                    action: None,
                    started_at: None,
                },
                None,
            )
            .unwrap()
    }
    fn request<'a>(&self, i: usize, op: Action<'a>, now: i64) -> Request<'a> {
        Request {
            clan: self.clan,
            actor: self.ids[i],
            now,
            rate: 1.25,
            action: Some(op),
            started_at: Some(START),
        }
    }
    fn step(&mut self, i: usize, op: Action<'_>, now: i64) -> Result<Receipt, &'static str> {
        let r = self.request(i, op, now);
        self.db.alliance_step(r, None).unwrap()
    }
    fn do_it(&mut self, i: usize, op: Action<'_>) -> Receipt {
        self.step(i, op, 200).unwrap()
    }
    fn amount(&self, i: usize, id: u32) -> i64 {
        self.db
            .load_items(self.ids[i])
            .unwrap()
            .iter()
            .filter(|r| r.self_id == id)
            .map(|r| r.amount)
            .sum()
    }
    fn journal(&self) -> Quest {
        self.db.player_trials().unwrap().remove(0).1
    }
    fn poison(&mut self) {
        for i in 1..=3 {
            let receipt = self.do_it(i, Pledge);
            assert!(receipt.sacrifice);
            assert_eq!(receipt.changed, [self.ids[i]]);
        }
        for i in 1..=3 {
            self.do_it(i, Deliver);
            assert_eq!(self.amount(i, LOYALTY), 0);
        }
        assert_eq!(self.amount(0, LOYALTY), 3);
        self.do_it(0, Poison);
        assert_eq!(self.amount(0, LOYALTY), 0);
        assert_eq!(self.amount(0, RECIPE), 1);
        let log = self.db.quests_for_character(self.ids[0]).unwrap();
        assert_eq!(log[0].variables["cond"], "3");
    }
    fn chests(&mut self) {
        let q = self.do_it(3, Chests { rolls: [0.3; 5] }).state;
        let round = q.chests.unwrap();
        let npc = round.winning_types.unwrap()[0];
        let hit = |object| Chest {
            object,
            npc,
            roll: 1.,
            token: &round.token,
        };
        for object in 1..=4 {
            assert!(self.step(1, hit(object), 200).is_err());
            self.do_it(3, hit(object));
            assert!(self.step(3, hit(object), 200).is_err());
        }
        self.do_it(3, Blood);
    }
}
#[test]
fn physical_delivery_rollback_expiry_duplicate_rewards_and_clan_level() {
    let mut t = Trial::new();
    t.poison();
    t.chests();
    for (i, h) in ALLIANCE_HERBS.iter().enumerate() {
        t.do_it(
            i + 1,
            Kill {
                npc: h.npc_id,
                roll: 0.1,
            },
        );
        if i < 2 {
            t.do_it(i + 1, Deliver);
        }
    }
    let [leader, _, _, courier] = t.ids;
    assert_eq!(t.amount(3, BLOOD), 1);
    let moved =
        t.db.conn
            .execute(
                "UPDATE items SET characterId=? WHERE characterId=? AND selfId=3835",
                params![leader, courier],
            )
            .unwrap();
    assert_eq!(moved, 1);
    assert_eq!(t.step(3, Deliver, 200).unwrap_err(), "missing_item");
    assert_eq!(t.amount(3, 3834), 1);
    assert_eq!(t.amount(0, 3834), 0);
    assert!(!t.journal().members[2].delivered);
    t.db.conn
        .execute(
            "UPDATE items SET characterId=? WHERE characterId=? AND selfId=3835",
            params![courier, leader],
        )
        .unwrap();
    t.do_it(3, Deliver);
    let saved = t.journal();
    assert!(saved.members[2].blood_delivered);
    assert!(t.step(3, Deliver, 200).is_err());
    assert!(!proof_allowed(&t.db.conn, t.clan, leader).unwrap());
    t.do_it(0, Cure);
    t.do_it(0, Drink);
    assert!(t.step(0, Drink, 200).is_err());
    let sp = t.db.character_by_id(leader).unwrap().sp;
    assert_eq!(t.do_it(0, Finish).sp, Some(sp + 150000));
    assert!(t.step(0, Finish, 200).is_err());
    assert!(t.start(0).is_err());
    assert_eq!(t.amount(0, PROOF), 1);
    assert!(t.db.player_trials().unwrap().is_empty());
    assert!(proof_allowed(&t.db.conn, t.clan, leader).unwrap());
    assert!(
        t.db.level_up_clan_atomic(t.clan, leader, 3, 4, 150000, 0, Some(PROOF), 220)
            .unwrap()
            .is_ok()
    );
    assert_eq!(t.amount(0, PROOF), 0);
    assert_eq!(t.db.character_by_id(leader).unwrap().sp, sp);
}

#[test]
fn losing_a_member_or_expiring_only_cleans_attempt_objects_even_if_moved() {
    for time_limit in [true, false] {
        let mut t = Trial::new();
        t.poison();
        let id = t
            .do_it(1, Kill { npc: 685, roll: 0. })
            .state
            .item_object_ids
            .pop()
            .unwrap();
        t.db.conn
            .execute(
                "UPDATE items SET characterId=? WHERE id=?",
                params![t.ids[2], id],
            )
            .unwrap();
        t.db.add_item(
            t.ids[2],
            AddItemSpec {
                self_id: 3833,
                name: "Unrelated".into(),
                amount: 1,
                enchant: 0,
                slot: 0,
                stackable: false,
            },
        )
        .unwrap();
        if !time_limit {
            t.db.conn
                .execute("UPDATE characters SET clanId=0 WHERE id=?", [t.ids[1]])
                .unwrap();
        }
        let now = if time_limit {
            200 + i64::from(ALLIANCE_POISON_DURATION_MS)
        } else {
            201
        };
        let result = t.db.check_player_trial(t.clan, now).unwrap().unwrap();
        assert_eq!(result.state.stage, Stage::Failed);
        assert_eq!(t.amount(0, RECIPE), 0);
        assert_eq!(t.amount(2, 3833), 1);
        assert!(
            t.db.load_items(t.ids[2])
                .unwrap()
                .iter()
                .any(|it| it.name == "Unrelated")
        );
        assert!(t.db.check_player_trial(t.clan, now).unwrap().is_none());
    }
}

#[test]
fn a_failed_payment_leaves_the_same_attempt_and_unrelated_wallet_intact() {
    let mut t = Trial::new();
    t.poison();
    let start = Chests { rolls: [0.05; 5] };
    let saved = t.do_it(3, start).state;
    let retry = 200 + CHEST_MS;
    let mut r = t.request(3, start, retry);
    r.started_at = Some(0);
    assert_eq!(
        t.db.alliance_step(r, None).unwrap().unwrap_err(),
        "attempt_changed"
    );
    assert_eq!(
        t.step(3, start, retry).unwrap_err(),
        "chest_retry_costs_10000_adena"
    );
    assert_eq!(t.journal(), saved);
    t.db.insert_adena_stack_for_test(t.ids[3], 10500);
    let paid = t.step(3, start, retry).unwrap();
    assert_eq!(paid.state.chest_attempts, 2);
    assert_eq!(t.amount(3, 57), 500);
    assert!(t.step(3, start, retry).is_err());
    assert_eq!(t.amount(3, 57), 500);
}

#[test]
fn a_bot_retry_debits_the_life_wallet_and_persists_the_attempt_in_the_same_commit() {
    let mut t = Trial::new();
    t.poison();
    let start = Chests { rolls: [0.1; 5] };
    t.do_it(3, start);
    let id = t.ids[3];
    let row = BotLifeRow {
        pvp: 0,
        character_id: id,
        account_name: "bot_courier".into(),
        character_name: "Third".into(),
        class_id: 0,
        level: 1,
        exp: 0,
        sp: 0,
        adena: 12000,
        home_region: None,
        current_region: None,
        spot_id: None,
        activity: "quest".into(),
        phase: "hot".into(),
        loc_x: 0,
        loc_y: 0,
        loc_z: 0,
        hp: 80.,
        max_hp: 80.,
        mp: 30.,
        max_mp: 30.,
        party_id: None,
        stats_json: "{}".into(),
        activity_started_at: None,
        next_resolve_at: None,
        last_resolved_at: None,
        updated_at: 60000,
    };
    t.db.upsert_bot_life_states(&[row.clone()]).unwrap();
    let ask = t.request(3, start, 200 + CHEST_MS);
    assert_eq!(
        t.db.alliance_step(ask, Some(row.clone()))
            .unwrap()
            .unwrap_err(),
        "invalid_courier"
    );
    t.db.conn
        .execute(
            "INSERT INTO accounts(username,password) VALUES('bot_courier','')",
            [],
        )
        .unwrap();
    t.db.conn
        .execute(
            "UPDATE characters SET username='bot_courier' WHERE id=?",
            [id],
        )
        .unwrap();
    let mut short = row.clone();
    short.adena = 9999;
    let ask = t.request(3, start, 200 + CHEST_MS);
    assert_eq!(
        t.db.alliance_step(ask, Some(short)).unwrap().unwrap_err(),
        "chest_retry_costs_10000_adena"
    );
    assert_eq!(t.journal().chest_attempts, 1);
    let ask = t.request(3, start, 200 + CHEST_MS);
    let result = t.db.alliance_step(ask, Some(row)).unwrap().unwrap();
    assert_eq!(result.wallet, Some(2000));
    assert_eq!(t.db.load_bot_life_states()[0].adena, 2000);
    assert_eq!(t.amount(3, 57), 0);
    assert_eq!(t.journal().chest_attempts, 2);
}
