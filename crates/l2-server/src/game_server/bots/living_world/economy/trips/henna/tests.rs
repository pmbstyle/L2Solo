use super::super::tests::{data, new_hunter};
use super::*;
use crate::game_server::tests::TempDirGuard;

const DYE: u32 = 4613;
const MARK: i32 = 169;

fn setup(units: i64) -> (TempDirGuard, Arc<Mutex<WorldStore>>, LivingWorld) {
    let (dir, store, mut l, _) = new_hunter();
    let w = data();
    l.initialized = true;
    l.suppliers.progression_cap = 45;
    assert!(!l.suppliers.symbols.points.is_empty());
    let b = &mut l.bots[0];
    b.adena = 50_000_000;
    b.phase = "cold".into();
    b.party_id = None;
    b.kills = 200;
    b.next_review_ms = i64::MAX;
    let mut db = store.lock().unwrap();
    if units > 0 {
        db.add_item(
            b.id,
            AddItemSpec {
                self_id: DYE,
                name: w.item_wire[&DYE].name.clone(),
                amount: units,
                stackable: true,
                slot: 0,
                enchant: 0,
            },
        )
        .unwrap();
    }
    let mut kit = b.profile.as_ref().unwrap().kit.clone();
    kit.items = db.load_items(b.id).unwrap();
    profile::refresh(b, w, kit, &[], false);
    drop(db);
    (dir, store, l)
}

fn service(l: &mut LivingWorld, from_clan: i64) -> (Visit, i64) {
    let b = &mut l.bots[0];
    let (npc, at) = l.suppliers.symbols.maker(b).unwrap();
    (b.loc_x, b.loc_y, b.loc_z) = (at.0 + 1200, at.1, at.2);
    let v = Visit {
        symbol: MARK,
        dye: DYE,
        npc,
        price: 0,
        clan: b.clan_id,
        from_clan,
    };
    assert!(depart(
        b,
        at,
        Some(Seller::Symbol { visit: v }),
        Route {
            via: None,
            duration: 10000
        },
        1000
    ));
    (v, 11000)
}
fn save(l: &mut LivingWorld, st: &Mutex<WorldStore>, now: i64) {
    let r = l.snapshot_rows(&l.bots, now);
    l.commit_snapshot(&mut st.lock().unwrap(), &r, &[]).unwrap();
    l.atomic_rows.clear();
}

#[test]
fn maker_requires_arrival_and_the_passive_survives_death_and_a_stale_life_mirror() {
    let (_dir, db, mut l) = setup(12);
    let w = data();
    let (v, due) = service(&mut l, 0);
    let before = l.bots[0].adena;
    let id = l.bots[0].id;
    let old = l.bots[0].profile.as_ref().unwrap().stats.p_atk;
    assert!(draw(&mut l, w, &mut db.lock().unwrap(), 0, v, 2000).is_none());
    l.visit_suppliers(w, Some(&db), 5000);
    assert_eq!(l.bots[0].spare(DYE), 12);
    assert_eq!(slots(&l.bots[0]), [None; 3]);
    l.visit_suppliers(w, Some(&db), due);
    assert_eq!(l.work.henna_draws, 1);
    let b = &mut l.bots[0];
    assert_eq!(b.spare(DYE), 2);
    assert_eq!(b.adena, before - w.henna_by_symbol[&MARK].price);
    assert_eq!(slots(b), [Some(MARK), None, None]);
    let atk = b.profile.as_ref().unwrap().stats.p_atk;
    let shown = crate::game_server::bots::bot_visibility::build_bot_view_no_store(b, w);
    assert_eq!(shown.view.combat.p_atk, atk);
    assert_eq!(
        shown.view.combat.p_def,
        b.profile.as_ref().unwrap().stats.p_def
    );
    assert!(atk > old, "STR +4 must change combat attack {old} -> {atk}");
    assert!(!policy::allowed(w, b, &w.henna_by_symbol[&MARK], slots(b)));
    b.buffs.on_death((due + 100) as u64);
    assert!(
        b.buffs
            .active
            .iter()
            .any(|e| e.key == player::HENNA_EFFECT_KEY)
    );
    {
        let st = db.lock().unwrap();
        assert_eq!(st.list_character_hennas(id).unwrap(), [(1, MARK)]);
        assert_eq!(
            st.load_items(id)
                .unwrap()
                .iter()
                .find(|r| r.self_id == DYE)
                .unwrap()
                .amount,
            2
        );
        st.conn_execute_for_test(&format!("UPDATE bot_life_state SET statsJson=json_set(statsJson,'$.hennas',json('[1,2,3]')) WHERE characterId={id}"));
    }
    let mut restored = LivingWorld::default();
    let mut cfg = SimulationConfig::default();
    cfg.bot_population.enabled = true;
    cfg.bot_population.max_bots = 1;
    restored.initialize(w, &cfg, &db, due + 500);
    let bot = &mut restored.bots[0];
    assert_eq!(slots(bot), [Some(MARK), None, None]);
    let st = db.lock().unwrap();
    let kit = Kit {
        items: st.load_items(id).unwrap(),
        skills: st.skills_for_character(id),
    };
    profile::refresh(bot, w, kit, &[], false);
    assert_eq!(bot.profile.as_ref().unwrap().stats.p_atk, atk);
    assert_eq!(
        bot.buffs
            .active
            .iter()
            .filter(|e| e.key == player::HENNA_EFFECT_KEY)
            .count(),
        1
    );
}

#[test]
fn orders_and_reservations_are_rechecked_in_the_clan_withdrawal_transaction() {
    for stale in [false, true] {
        let (_dir, db, mut l) = setup(4);
        let w = data();
        let id = l.bots[0].id;
        let clan = {
            let mut st = db.lock().unwrap();
            let clan = st.create_clan("Colour", id).unwrap().id;
            st.set_clan_level(clan, 2).unwrap();
            st.conn_execute_for_test(&format!("INSERT INTO clan_warehouse_items(clanId,selfId,amount,reservedAmount) VALUES({clan},{DYE},5,2),({clan},{DYE},6,1)"));
            st.conn_execute_for_test(&format!("INSERT INTO clan_orders(clanId,kind,status,itemId,amount) VALUES({clan},'gather_item','paused',{DYE},5)"));
            l.suppliers.refresh_dyes(&st, 1000);
            clan
        };
        l.bots[0].clan_id = clan;
        assert_eq!(l.suppliers.symbols.free(&l.bots[0], DYE), 6);
        let (_, due) = service(&mut l, 6);
        save(&mut l, &db, 1000);
        let wallet = l.bots[0].adena;
        if stale {
            db.lock().unwrap().conn_execute_for_test(&format!(
                "UPDATE clan_orders SET amount=6,status='blocked' WHERE clanId={clan}"
            ));
        }
        l.visit_suppliers(w, Some(&db), due);
        let st = db.lock().unwrap();
        let expected = if stale { 0 } else { 1 };
        assert_eq!(l.work.henna_draws, expected);
        assert_eq!(l.work.clan_dyes, expected * 6);
        assert_eq!(l.bots[0].spare(DYE), if stale { 4 } else { 0 });
        assert_eq!(
            l.bots[0].adena,
            wallet
                - if stale {
                    0
                } else {
                    w.henna_by_symbol[&MARK].price
                }
        );
        assert_eq!(
            st.list_character_hennas(id).unwrap().len(),
            expected as usize
        );
        let free = st.fetch_clan_warehouse_items(id, clan).unwrap();
        assert_eq!(
            free.iter()
                .filter(|r| r.self_id == DYE)
                .map(|r| r.amount)
                .sum::<i64>(),
            if stale { 8 } else { 2 }
        );
        assert_eq!(
            st.load_items(id)
                .unwrap()
                .iter()
                .filter(|r| r.self_id == DYE)
                .map(|r| r.amount)
                .sum::<i64>(),
            if stale { 4 } else { 0 }
        );
    }
}

#[test]
fn planning_checks_class_affordability_and_each_npc_before_using_bought_dyes() {
    let (_dir, db, mut l) = setup(0);
    let w = data();
    l.bots[0].class_id = 0;
    assert!(policy::choose(&l, w, &l.bots[0]).is_none());
    l.bots[0].class_id = 9;
    let wallet = l.bots[0].adena;
    l.bots[0].adena = 1;
    assert!(policy::choose(&l, w, &l.bots[0]).is_none());
    l.bots[0].adena = wallet;
    assert!(start(&mut l, w, 0, 1000));
    let e = l.bots[0].errand.as_ref().unwrap();
    let Some(Seller::Symbol { visit: v }) = e.seller else {
        panic!()
    };
    assert!(v.price > 0);
    let first = e.due;
    assert!(purchase_dyes(&mut l, w, 0, v, 1001).is_none());
    l.visit_suppliers(w, Some(&db), first);
    assert_eq!(l.work.dye_purchases, 10);
    assert_eq!(l.bots[0].spare(v.dye), 10);
    assert_eq!(l.work.henna_draws, 0);
    save(&mut l, &db, first);
    let second = l.bots[0].errand.as_ref().unwrap().due;
    let bill = w.henna_by_symbol[&v.symbol].price;
    let cash = l.bots[0].adena;
    l.visit_suppliers(w, Some(&db), second.max(first + 500));
    assert_eq!(l.work.henna_draws, 1);
    assert_eq!(l.bots[0].spare(v.dye), 0);
    assert!(slots(&l.bots[0]).contains(&Some(v.symbol)));
    assert_eq!(l.work.henna_fees, bill as u64);
    assert!(l.bots[0].adena <= cash - bill);
}
