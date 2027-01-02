use super::super::tests::setup;
use super::*;
use crate::game_server::tests::TempDirGuard;
use crate::observer::orders::Request;
use rusqlite::{Connection, params};
use std::sync::OnceLock;

struct Rig {
    l: LivingWorld,
    db: Arc<Mutex<WorldStore>>,
    sql: Connection,
    w: Arc<LoadedWorldData>,
    clan: i64,
    now: i64,
    _guard: TempDirGuard,
}
impl Rig {
    fn new() -> Self {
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
        let (guard, db, _, mut l) = setup(3, 4);
        let clan = l.clans[0].id;
        let sql = Connection::open(db.lock().unwrap().db_path()).unwrap();
        db.lock().unwrap().set_world_data(std::sync::Arc::clone(&w));
        assert!(db.lock().unwrap().order_owner(clan).unwrap().is_none());
        sql.execute_batch(&format!("DELETE FROM items;
            DELETE FROM clan_simulation_clans WHERE clanId={clan};
            INSERT INTO accounts VALUES('manual','*');
            INSERT INTO characters(username,name,classId,race,maxHp,maxMp,sex,face,hair,hairColor,locX,locY,locZ,clanId)
                VALUES('manual','HumanLeader',0,0,500,100,0,0,0,0,0,0,0,{clan});
            UPDATE clans SET leaderId=last_insert_rowid() WHERE id={clan};")).unwrap();
        l.clans.clear();
        for b in &mut l.bots {
            b.class_id = 5;
            b.level = 52;
            b.hp = 100.;
            b.max_hp = 100.;
            b.role = "tank".into();
            l.chatter.membership(b.id, 0, clan);
        }
        l.index_order_sources(&w, RateProfile::default());
        let mut r = Self {
            l,
            db,
            sql,
            w,
            clan,
            now: 2000,
            _guard: guard,
        };
        r.refresh();
        r
    }
    fn id(&self, i: usize) -> i64 {
        self.l.bots[i].id
    }
    fn refresh(&mut self) {
        let mut db = self.db.lock().unwrap();
        db.take_changed_combat_kits();
        for b in &mut self.l.bots {
            let kit = Kit {
                items: db.load_items(b.id).unwrap(),
                skills: db.skills_for_character(b.id),
            };
            profile::refresh(b, &self.w, kit, &[], false);
            b.profile.as_mut().unwrap().gear_reviewed = true;
        }
    }
    fn stock(&self, id: u32, n: i64, reserved: i64) -> i64 {
        self.sql.execute("INSERT INTO clan_warehouse_items(clanId,selfId,name,amount,enchant,reservedAmount) VALUES(?,?,?,?,0,?)",
            params![self.clan,id,self.w.item_wire[&id].name,n,reserved]).unwrap();
        self.sql.last_insert_rowid()
    }
    fn call(&mut self, change: Option<Change>, id: Option<i64>, body: Value) -> Value {
        self.now += 100;
        self.l
            .handle_order(
                &self.w,
                &mut self.db.lock().unwrap(),
                Request {
                    clan: self.clan,
                    id,
                    change,
                    body,
                },
                self.now,
            )
            .unwrap()
    }
    fn create(&mut self, body: Value) -> Value {
        self.call(Some(Change::Create), None, body)
    }
    fn command(&mut self, action: Change, id: i64, body: Value) -> Value {
        self.call(Some(action), Some(id), body)
    }
    fn review(&mut self) {
        self.now += 100;
        self.l
            .review_order(&self.w, &mut self.db.lock().unwrap(), self.clan, self.now)
            .unwrap();
    }
    fn open(&self) -> Order {
        self.db
            .lock()
            .unwrap()
            .current_order(self.clan)
            .unwrap()
            .unwrap()
    }
    fn n(&self, sql: &str) -> i64 {
        self.sql.query_row(sql, [], |r| r.get(0)).unwrap()
    }
}

#[test]
fn observer_market_edit_progress_pause_and_control_return_follow_js() {
    let mut r = Rig::new();
    let a = r.id(0);
    let b = r.id(1);
    let created=r.create(json!({"itemId":1419,"amount":3,"strategy":"market","memberIds":[b,a,b],"budget":900000,"maxUnitPrice":500000}));
    assert_eq!(created["order"]["itemName"], "Blood Mark");
    assert_eq!(created["goal"]["controlledBy"], "player");
    assert_eq!(created["goal"]["assignedMemberIds"], json!([a, b]));
    assert_eq!(created["goal"]["plan"]["kind"], "market");
    let o = r.open();
    let id = o.id;
    assert_eq!(o.revision, 1);
    assert_eq!(
        r.n("SELECT amount FROM clan_market_demands WHERE status='open'"),
        3
    );
    assert_eq!(
        r.n("SELECT COUNT(*) FROM clan_actions WHERE status='pending' AND actionType='market'"),
        1
    );
    assert!(!r.db.lock().unwrap().autonomous_clan_ids().contains(&r.clan));
    r.review();
    assert_eq!(r.open().revision, 1);
    let bad = r.create(json!({"itemId":1419,"amount":2,"memberIds":[99]}));
    assert_eq!(bad["code"], "invalid_clan_order_members");
    assert_eq!(r.open().revision, 1);
    let paused = r.command(Change::Pause, id, json!({"revision":1}));
    assert_eq!(paused["order"]["status"], "paused");
    assert_eq!(
        r.n("SELECT COUNT(*) FROM clan_market_demands WHERE status='open'"),
        0
    );
    assert_eq!(
        r.command(Change::Pause, id, json!({"revision":2}))["idempotent"],
        true
    );
    assert_eq!(
        r.command(Change::Resume, id, json!({"revision":1}))["code"],
        "clan_order_revision_conflict"
    );
    r.stock(1419, 1, 0);
    r.review();
    assert_eq!(r.open().revision, 2);
    let edit = r.command(
        Change::Edit,
        id,
        json!({"revision":2,"amount":4,"maxUnitPrice":700000}),
    );
    assert_eq!(edit["order"]["status"], "paused");
    assert_eq!(edit["goal"]["progress"], 1);
    assert_eq!(
        r.command(Change::Resume, id, json!({"revision":3}))["order"]["status"],
        "active"
    );
    assert_eq!(
        r.n("SELECT amount FROM clan_market_demands WHERE status='open' AND maxPrice=700000"),
        3
    );
    let settings = r.open().settings;
    r.stock(1419, 1, 0);
    r.review();
    assert_eq!(r.open().revision, 5);
    let edit = r.command(
        Change::Edit,
        id,
        json!({"revision":4,"expectedSettings":settings,"amount":3}),
    );
    assert_eq!(edit["order"]["revision"], 6);
    let stale = r.command(
        Change::Edit,
        id,
        json!({"revision":4,"expectedSettings":settings,"amount":4}),
    );
    assert_eq!(stale["code"], "clan_order_revision_conflict");
    r.stock(1419, 1, 0);
    r.review();
    assert_eq!(
        r.n("SELECT COUNT(*) FROM clan_orders WHERE status='completed'"),
        1
    );
    assert_eq!(
        r.n("SELECT COUNT(*) FROM clan_market_demands WHERE status='fulfilled'"),
        1
    );
    assert_eq!(r.n("SELECT COUNT(*) FROM clan_actions WHERE status='pending' AND reasonCode='player_order_completed'"),1);
    let replacement = r.create(json!({"itemId":1419,"amount":9,"strategy":"market"}));
    assert_eq!(replacement["order"]["revision"], 8);
    let other = r.open().id;
    assert_eq!(
        r.command(Change::Cancel, id, json!({}))["code"],
        "clan_order_not_active"
    );
    assert!(r.command(Change::Cancel, other, json!({"revision":8}))["goal"].is_null());
    assert_eq!(r.n("SELECT COUNT(*) FROM clan_actions WHERE status='pending' AND reasonCode='player_order_cancelled'"),1);
    assert_eq!(
        r.n("SELECT COUNT(*) FROM clan_orders WHERE status='cancelled'"),
        1
    );
}

#[test]
fn warehouse_delivery_waits_for_best_member_and_counts_the_physical_copy_once() {
    let mut r = Rig::new();
    let a = r.id(0);
    let b = r.id(1);
    for i in 0..4 {
        r.sql.execute("INSERT INTO items(characterId,selfId,name,amount,equipped,slot) VALUES(?,1,'Sword',1,1,7)",[r.id(i)]).unwrap();
    }
    r.refresh();
    let object = r.stock(129, 1, 0);
    r.sql
        .execute(
            "UPDATE clan_warehouse_items SET enchant=3 WHERE id=?",
            [object],
        )
        .unwrap();
    r.sql
        .execute(
            "INSERT INTO clan_actions(clanId,actionKey,actionType) VALUES(?,?,'warehouse')",
            params![r.clan, format!("gear-deposit:{object}")],
        )
        .unwrap();
    r.l.protect_trades([a].into_iter());
    let c = r.create(json!({"itemId":129,"amount":2,"strategy":"market","memberIds":[b]}));
    assert_eq!(c["goal"]["progress"], 0);
    assert_eq!(c["goal"]["plan"]["delivery"]["status"], "waiting_member");
    assert_eq!(c["goal"]["target"]["memberId"], a);
    r.review();
    assert_eq!(r.n("SELECT COUNT(*) FROM clan_warehouse_ledger"), 0);
    assert_eq!(
        r.n("SELECT amount FROM clan_market_demands WHERE status='open'"),
        1
    );
    r.l.protect_trades(std::iter::empty());
    r.review();
    let o = r.open();
    assert_eq!(o.plan["delivery"]["recipients"][0]["memberId"], a);
    assert_eq!(
        r.n("SELECT characterId FROM items WHERE selfId=129 AND enchant=3 AND equipped=1"),
        a
    );
    assert_eq!(
        r.n(
            "SELECT COUNT(*) FROM clan_actions WHERE actionType='warehouse' AND status='succeeded'"
        ),
        1
    );
    r.review();
    let edited = r.command(
        Change::Edit,
        o.id,
        json!({"revision":o.revision,"amount":1}),
    );
    assert_eq!(edited["order"]["status"], "completed");
    assert_eq!(edited["goal"]["progress"], 1);
    assert_eq!(r.n("SELECT COUNT(*) FROM clan_warehouse_ledger WHERE operation='withdraw' AND resolveKey GLOB 'player-order:*:delivery:*'"),1);
    assert_eq!(
        r.n("SELECT COUNT(*) FROM clan_warehouse_items WHERE selfId=1"),
        1
    );
}

#[test]
fn preview_uses_create_item_rank_and_only_unreserved_learning_scrolls() {
    let mut r = Rig::new();
    let q = json!({"itemId":1880,"amount":1,"strategy":"craft"});
    assert_eq!(
        r.create(json!({"itemId":1419,"amount":1,"strategy":"craft"}))["code"],
        "clan_craft_recipe_unavailable"
    );
    for b in &mut r.l.bots {
        b.profile.as_mut().unwrap().kit.skills.clear();
    }
    let missing = r.call(None, None, q.clone());
    assert_eq!(
        missing["plan"]["reasonCode"],
        "clan_craft_crafter_unavailable"
    );
    assert_eq!(r.n("SELECT COUNT(*) FROM clan_orders"), 0);
    let recipe = craft::recipes(&r.w, 1880).next().unwrap().clone();
    r.l.bots[2]
        .profile
        .as_mut()
        .unwrap()
        .kit
        .skills
        .push((172, recipe.level, false));
    for it in &recipe.materials {
        r.stock(it.self_id as u32, i64::from(it.amount), 0);
    }
    let scroll = r.stock(recipe.recipe_item_id as u32, 1, 1);
    let reserved = r.call(None, None, q.clone());
    assert_ne!(reserved["plan"]["kind"], "craft");
    assert_ne!(reserved["plan"]["craft"]["customerId"], r.id(2));
    r.sql
        .execute(
            "UPDATE clan_warehouse_items SET reservedAmount=0 WHERE id=?",
            [scroll],
        )
        .unwrap();
    let ready = r.call(None, None, q.clone());
    assert_eq!(ready["plan"]["reasonCode"], "clan_craft_ready", "{ready}");
    assert_eq!(ready["plan"]["craft"]["customerId"], r.id(2));
    assert_eq!(r.n("SELECT COUNT(*) FROM clan_orders"), 0);
    let order = r.create(q);
    assert_eq!(order["goal"]["plan"]["craft"]["learned"], false);
    assert_eq!(
        order["goal"]["goalKey"],
        format!("player-order:{}:craft", r.open().id)
    );
}

#[test]
fn observer_reads_one_wal_snapshot_and_failed_transition_cannot_cancel_deposits() {
    let mut r = Rig::new();
    r.stock(1419, 2, 0);
    let id = r.create(json!({"itemId":1419,"amount":5,"strategy":"market"}))["order"]["id"]
        .as_i64()
        .unwrap();
    r.sql.execute("INSERT INTO clan_actions(clanId,actionKey,actionType) VALUES(?,'gear-deposit:99','warehouse')",[r.clan]).unwrap();
    let mut view = r.db.lock().unwrap().inventory_reader().unwrap();
    r.sql
        .execute_batch("BEGIN IMMEDIATE; UPDATE clan_orders SET amount=22;")
        .unwrap();
    let snapshot = view.clan_panel(r.clan).unwrap().unwrap();
    assert_eq!(snapshot["order"]["amount"], 5);
    assert_eq!(snapshot["orderHistory"][0]["id"], id);
    assert_eq!(snapshot["clan"]["playerManaged"], true);
    assert_eq!(snapshot["clan"]["goal"]["progress"], 2);
    assert_eq!(snapshot["members"].as_array().unwrap().len(), 5);
    assert_eq!(snapshot["demands"][0]["amount"], 3);
    assert_eq!(snapshot["warehouse"][0]["selfId"], 1419);
    assert_eq!(snapshot["events"][0]["type"], "player_order_created");
    r.sql
        .execute_batch(
            "ROLLBACK; CREATE TRIGGER reject_cancel BEFORE INSERT ON clan_goal_events
        BEGIN SELECT RAISE(ABORT,'rollback test'); END;",
        )
        .unwrap();
    let cmd = Request {
        clan: r.clan,
        change: Some(Change::Cancel),
        id: Some(id),
        body: json!({"revision":1}),
    };
    assert!(
        r.l.handle_order(&r.w, &mut r.db.lock().unwrap(), cmd, 5000)
            .is_err()
    );
    assert_eq!(r.open().revision, 1);
    assert_eq!(
        r.n("SELECT COUNT(*) FROM clan_actions WHERE status='pending'"),
        2
    );
    assert_eq!(
        r.n("SELECT COUNT(*) FROM clan_market_demands WHERE status='open'"),
        1
    );
    r.sql.execute_batch("DROP TRIGGER reject_cancel;").unwrap();
    let next = r.create(json!({"itemId":1419,"amount":4,"strategy":"market"}));
    assert_eq!(next["order"]["revision"], 2);
    assert_eq!(
        r.n("SELECT COUNT(*) FROM clan_actions WHERE status='pending' AND actionType='warehouse'"),
        1
    );
    assert_eq!(r.n("SELECT COUNT(*) FROM clan_orders WHERE status='cancelled' AND reasonCode='player_order_replaced'"),1);
}

mod market;
mod operation;
mod smith;
