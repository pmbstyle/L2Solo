use super::*;
use l2_bot_ai_core::gear_planner as gear;

#[test]
fn js_combat_readiness_and_route_requests_include_real_equipment_and_old_attempts() {
    let tests: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-gear-request.json"
    )))
    .unwrap();
    let mut l = team_at_level(&[9], 45);
    let b = &mut l.bots[0];
    let template = b.profile.as_ref().unwrap().kit.items[0].clone();
    let mut total = 0;
    for case in tests.as_array().unwrap() {
        b.id = 303;
        b.class_id = case["job"].as_u64().unwrap() as u32;
        b.role = case["role"].as_str().unwrap().into();
        let kit = &mut b.profile.as_mut().unwrap().kit.items;
        kit.clear();
        for id in case["worn"].as_array().unwrap() {
            let mut r = template.clone();
            r.self_id = id.as_u64().unwrap() as u32;
            r.slot = world().static_world.get_item(r.self_id).unwrap().slot as i32;
            r.amount = 1;
            r.equipped = true;
            kit.push(r);
        }
        let ready = economy::readiness(world(), b).unwrap();
        let expected = &case["ready"];
        assert_eq!(expected["role"], ready.role);
        assert_eq!(
            expected["hasWeapon"], ready.has_weapon,
            "{:?} class {}",
            case["worn"], b.class_id
        );
        assert_eq!(expected["armorCount"], ready.armor_count);
        assert_eq!(expected["weaponRank"], ready.weapon_rank);
        assert!(
            (expected["effectiveLevel"].as_f64().unwrap() - ready.effective_level).abs() < 1e-8
        );
        for row in case["requests"].as_array().unwrap() {
            let level = row[0].as_f64().unwrap();
            let (need, reason) = gear::party_need_assessment(false, &ready, level);
            assert_eq!(row[1], need);
            assert_eq!(row[2], reason);
            let effort = gear::source_effort(
                0.004,
                false,
                0.,
                None,
                gear::solo_safe_at_level(&ready, level),
            );
            assert!((effort - row[3].as_f64().unwrap()).abs() < 1e-8);
            let plan = json!({"strategy":"direct_drop","status":"active","partyNeed":need,"partyNeedReason":reason,
                "target":{"selfId":2414},"next":{"itemId":2414,"npcId":1009,"spotId":"native_spot_farm"}});
            let ask = |old: Option<&Value>, now| {
                parties::objectives::request::ask(
                    b.id,
                    &plan,
                    old,
                    case["spendable"].as_f64().unwrap() as i64,
                    case["worth"].as_f64().unwrap(),
                    now,
                )
            };
            let mut first = ask(None, 1000);
            if let Some(req) = &mut first {
                req["attempts"] = json!(3);
                req["lastMatchedAt"] = json!(2222);
            }
            assert_eq!(ask(first.as_ref(), 3333).unwrap_or_default(), row[4]);
            total += 1;
        }
    }
    assert_eq!(total, 72);
}

const DROPPER: u32 = 940_106;
const HELM: u32 = 2414;
const GLOVES: u32 = 2462;
const PLAN: &str = "equipmentPlan";
const REQUEST: &str = "partyRequest";

pub(super) fn install(w: &mut LoadedWorldData) {
    let mut npc = (**w.npc_templates.get(&MOB).unwrap()).clone();
    npc.self_id = DROPPER;
    npc.level = 45;
    npc.max_hp = 100.;
    w.npc_templates.insert(DROPPER, Arc::new(npc));
    let drop = |item_id| DropGroup {
        overall: 100.,
        stream_overall: 100.,
        epic: false,
        has_adena: false,
        items: vec![DropItemEntry {
            item_id,
            min: 1,
            max: 1,
            chance: 100.,
        }],
    };
    w.add_test_reward(DROPPER, vec![drop(HELM), drop(GLOVES)], Vec::new());
    for (id, item) in [(waiting::EASY, 1864), (waiting::SUBSTITUTE, HELM)] {
        let mut npc = (**w.npc_templates.get(&DROPPER).unwrap()).clone();
        npc.self_id = id;
        npc.level = 41;
        w.npc_templates.insert(id, Arc::new(npc));
        w.add_test_reward(id, vec![drop(item)], vec![]);
    }
}

fn field() -> LivingWorld {
    arrange(team_at_level(&[9, 9, 92], 45))
}

fn arrange(mut l: LivingWorld) -> LivingWorld {
    l.parties.clear();
    l.party_slots.clear();
    l.suppliers = economy::Suppliers::build(world());
    let mut camp = materials::spot(DROPPER, 5, 1);
    camp.npc_level = 45.;
    l.spots = vec![camp];
    l.hunt_index = HuntingSpots::build(&l.spots, 78);
    l.index_order_sources(world(), RateProfile::default());
    l.earning_index = grounds::earning::Index::build(world(), &l.spots, RateProfile::default());
    for (i, b) in l.bots.iter_mut().enumerate() {
        b.party_id = None;
        b.kills = 3;
        b.adena = 0;
        sync_bot_spot_location(b, &l.spots[0], true);
        b.complete_c_kit();
        let missing = if i == 0 { HELM } else { GLOVES };
        let p = b.profile.as_mut().unwrap();
        p.kit
            .items
            .retain(|r| r.self_id != missing && (i == 2 || !matches!(r.slot, 7 | 14)));
        p.ammo.arrow = 0;
    }
    l
}

#[test]
fn different_personal_upgrades_share_one_prey_only_if_their_real_kits_need_a_group() {
    let mut l = field();
    let mut budget = 2;
    for i in 0..2 {
        assert!(l.review_direct(world(), i, 1000, &mut budget), "owner {i}");
        let b = &l.bots[i];
        let target = if i == 0 { HELM } else { GLOVES };
        assert_eq!(b.extra_stats[REQUEST]["itemId"], target);
        assert_eq!(b.extra_stats[PLAN]["next"]["npcId"], DROPPER);
        assert_eq!(b.extra_stats[REQUEST]["priority"], "required");
        assert_eq!(b.extra_stats[REQUEST]["partyNeedReason"], "missing_weapon");
        assert_eq!(b.spare(target), 0);
        assert!(b.extra_stats[REQUEST]["helpDeal"].is_null());
    }
    assert_eq!(
        l.bots[0].extra_stats[REQUEST]["objectiveKey"],
        l.bots[1].extra_stats[REQUEST]["objectiveKey"]
    );
    assert!(!l.review_direct(world(), 2, 1000, &mut budget));
    assert!(l.review_direct(world(), 2, 1000, &mut 1));
    assert_eq!(l.bots[2].extra_stats[PLAN]["partyNeed"], "solo_ok");
    assert!(!l.bots[2].extra_stats.contains_key(REQUEST));
    assert_eq!((l.work.gear_hunt_solo, l.work.gear_hunt_requests), (1, 2));
}

#[test]
fn an_unproductive_route_stops_at_the_js_limit_and_does_not_replace_a_clan_or_craft_goal() {
    let mut l = field();
    for p in [
        json!({"strategy":"craft","status":"blocked","recipeId":392}),
        json!({"strategy":"direct_drop","status":"active","clanGoal":{"clanId":1}}),
    ] {
        l.bots[2].extra_stats.insert(PLAN.into(), p.clone());
        assert!(!l.review_direct(world(), 2, 1000, &mut 1));
        assert_eq!(l.bots[2].extra_stats[PLAN], p);
    }
    l.bots[2].extra_stats.remove(PLAN);
    assert!(l.review_direct(world(), 2, 1000, &mut 1));
    for n in 0..8 {
        assert!(l.bots[2].direct_hunt());
        l.bots[2].gear_progress(&mut l.work, 2000 + n * 5000, MOB, 1, true);
    }
    assert!(!l.bots[2].direct_hunt());
    assert_eq!(
        l.bots[2].extra_stats["nativeGearRecovery"][0]["reason"],
        "combat_unviable"
    );
    assert!(!l.review_direct(world(), 2, 44000, &mut 1));
    l.bots[2].level += 1;
    assert!(l.review_direct(world(), 2, 45000, &mut 1));
    assert_eq!(l.work.gear_hunt_failures, 1);
}

fn two_requests() -> LivingWorld {
    request_both(field())
}

fn request_both(mut l: LivingWorld) -> LivingWorld {
    for i in 0..2 {
        assert!(l.review_direct(world(), i, 1000, &mut 1));
    }
    l.last_tick_ms = 2000;
    l
}

#[test]
fn the_real_admission_pass_unites_owners_and_the_first_kill_satisfies_both_goals() {
    let mut l = two_requests();
    // TendencyRoll for this id and neutral traits selects need.
    l.party_seq = 10;
    l.bots[0].persona = None;
    l.form_hunts(2, Some(world()));
    let [a, b] = [l.bots[0].id, l.bots[1].id];
    assert!(
        l.same_hunt(a, b),
        "groups {:?} checks {} waits {}",
        l.parties
            .iter()
            .map(|p| p.members.clone())
            .collect::<Vec<_>>(),
        l.work.party_recruit_checks,
        l.work.party_recruit_deferred
    );
    assert_eq!(l.work.gear_hunt_teams, 1);
    assert_eq!(l.bots[0].extra_stats[REQUEST]["lastMatchedAt"], 2000);
    assert_eq!(l.bots[1].extra_stats[REQUEST]["lastMatchedAt"], 2000);
    assert!(l.bots[2].party_id.is_none());
    let mut cfg = SimulationConfig::default();
    cfg.bot_population.background_party_enabled = true;
    for n in 0..20 {
        l.resolve_hunts(world(), &cfg, 6000 + n * 5000, false);
        if l.work.npc_kills > 0 {
            break;
        }
    }
    assert!(l.work.npc_kills > 0);
    for (i, id) in [HELM, GLOVES].into_iter().enumerate() {
        let b = &l.bots[i];
        assert_eq!(b.spare(id), 1);
        assert_eq!(b.extra_stats[PLAN]["status"], "complete");
        assert!(!b.extra_stats.contains_key(REQUEST));
        assert_eq!(
            b.extra_stats["partyNeedEnded"],
            b.party_id.as_deref().unwrap()
        );
    }
    assert_eq!(l.work.gear_hunt_received, 2);
}

#[test]
fn a_forged_drop_route_cannot_claim_a_team_and_a_lone_owner_has_a_bounded_wait() {
    let mut l = two_requests();
    for key in [PLAN, REQUEST] {
        let data = l.bots[0].extra_stats.get_mut(key).unwrap();
        if key == PLAN {
            data["next"]["npcId"] = json!(MOB);
        } else {
            data["npcId"] = json!(MOB);
        }
    }
    l.form_hunts(2, Some(world()));
    assert_eq!(l.work.gear_hunt_teams, 0);
    assert!(!l.bots[0].direct_hunt());
    assert_eq!(l.bots[1].extra_stats[REQUEST]["attempts"], 1);
    assert!(l.bots[1].party_id.is_none());
    l.last_tick_ms += 15_000;
    l.form_hunts(2, Some(world()));
    assert!(!l.bots[1].direct_hunt());
    assert_eq!(
        l.bots[1].extra_stats["nativeGearRecovery"][0]["reason"],
        "party_route_unavailable"
    );
}

fn contract(fee: i64) -> LivingWorld {
    contract_in(two_requests(), fee)
}

fn contract_in(mut l: LivingWorld, fee: i64) -> LivingWorld {
    let b = &mut l.bots[0];
    b.adena = 3001;
    let id = b.id;
    b.extra_stats.get_mut(REQUEST).unwrap()["helpDeal"] =
        json!({"payerId":id,"itemId":HELM,"count":1,"fee":fee});
    l
}

#[test]
fn fee_is_held_once_and_reopened_before_delivery_or_refund() {
    for cancel in [false, true] {
        let mut l = contract(1001);
        l.assemble_direct(world(), 2, 2000, &[0, 1]);
        assert_eq!(l.work.gear_hunt_funded, 1001);
        assert_eq!(l.bots[0].adena, 2000);
        assert_eq!(l.bots[1].adena, 0);
        assert_eq!(l.atomic_rows.len(), 2);
        let row = bot_life_row(&l.bots[0], 2500);
        let stats: Value = serde_json::from_str(&row.stats_json).unwrap();
        l.bots[0].agreement =
            serde_json::from_value(stats["nativePartyAgreement"].clone()).unwrap();
        l.parties.clear();
        l.party_slots.clear();
        l.gear_sponsors.clear();
        l.atomic_rows.clear();
        l.restore_hunting_parties();
        l.settle_help();
        assert_eq!(l.gear_sponsors.len(), 1);
        assert_eq!(l.bots[0].adena, 2000);
        if cancel {
            l.detach_bot_from_party(1);
        } else {
            assert_eq!(
                l.agreed_pickup(
                    world(),
                    &[0, 1],
                    HELM,
                    "helmet",
                    1,
                    false,
                    l.bots[1].id,
                    false
                ),
                Some(true)
            );
        }
        for _ in 0..3 {
            l.settle_help();
        }
        assert!(l.gear_sponsors.is_empty());
        assert!(!l.bots[0].has_escrow());
        assert_eq!(l.bots[0].adena, if cancel { 3001 } else { 2000 });
        assert_eq!(l.bots[1].adena, if cancel { 0 } else { 1001 });
        assert_eq!(l.bots[0].spare(HELM), i64::from(!cancel));
        assert_eq!(l.work.gear_hunt_refunds + l.work.gear_hunt_paid, 1001);
        if !cancel {
            assert_eq!(l.atomic_rows.len(), 2);
        }
        l.parties.clear();
        l.party_slots.clear();
        l.restore_hunting_parties();
        l.settle_help();
        assert_eq!(l.bots[0].adena + l.bots[1].adena, 3001);
    }
}

#[test]
fn stale_or_unaffordable_deals_leave_all_wallets_and_memberships_alone() {
    for fee in [0, 3002, i64::MAX] {
        let mut l = contract(fee);
        l.assemble_direct(world(), 2, 2000, &[0, 1]);
        assert_eq!(l.work.gear_hunt_funded, 0);
        assert!(l.gear_sponsors.is_empty());
        assert!(l.parties.is_empty());
        assert_eq!(l.bots[0].adena, 3001);
    }
}

#[test]
fn only_original_helpers_still_present_share_the_price_in_roster_order() {
    for leaves in [false, true] {
        let mut l = contract(1001);
        let helper = &mut l.bots[2];
        helper.role = "healer".into();
        l.assemble_direct(world(), 3, 2000, &[0, 1]);
        assert_eq!(l.parties[0].members.len(), 3);
        if leaves {
            l.detach_bot_from_party(1);
        }
        l.settle_help();
        assert_eq!(l.bots[0].adena, 2000);
        let b = &mut l.bots[0];
        b.bag.push(crate::persistence::AddItemSpec {
            self_id: HELM,
            name: "helmet".into(),
            amount: 1,
            enchant: 0,
            slot: 6,
            stackable: false,
        });
        l.settle_help();
        assert_eq!(l.bots[1].adena, if leaves { 0 } else { 501 });
        assert_eq!(l.bots[2].adena, if leaves { 1001 } else { 500 });
        assert_eq!(l.bots.iter().map(|b| b.adena).sum::<i64>(), 3001);
    }
}

#[test]
fn a_funded_hunt_and_its_receipt_survive_two_real_sqlite_reopens() {
    let mut cfg = SimulationConfig::default();
    cfg.bot_population.enabled = true;
    cfg.bot_population.max_bots = 32;
    cfg.bot_population.max_playing_population = 32;
    cfg.seven_signs.enabled = false;
    let camp = build_spots(world())
        .into_iter()
        .find(|s| s.npc_level == 45. && s.habitat.field > 0)
        .unwrap();
    for cancel in [false, true] {
        let guard = TempDirGuard::new("gear-escrow");
        let open = || {
            let mut db = WorldStore::open(&guard.path.join("world.sqlite"))
                .unwrap()
                .0;
            db.set_world_data(std::sync::Arc::clone(world()));
            Arc::new(Mutex::new(db))
        };
        let store = open();
        let mut l = contract_in(
            request_both(arrange(team_in(&store, &[9, 9, 92], 45))),
            1001,
        );
        // JS agreement:native_party_5 with neutral traits selects turn.
        l.party_seq = 4;
        l.bots[0].persona = None;
        l.assemble_direct(world(), 2, 2000, &[0, 1]);
        assert_eq!(l.work.gear_hunt_funded, 1001);
        assert!(l.bots[0].rotating_loot());
        assert_eq!(
            l.agreed_pickup(world(), &[0, 1], 1864, "Stem", 1, true, l.bots[1].id, false),
            Some(true)
        );
        for b in &mut l.bots {
            sync_bot_spot_location(b, &camp, true);
        }
        let [payer, helper] = [l.bots[0].id, l.bots[1].id];
        // Match the physical store to the missing piece in arrange(). The
        // generated C-grade character can already own this helmet.
        {
            let mut db = store.lock().unwrap();
            for row in db
                .load_items(payer)
                .unwrap()
                .into_iter()
                .filter(|i| i.self_id == HELM)
            {
                assert!(matches!(
                    db.consume_item(payer, row.id, 1, false).unwrap(),
                    crate::persistence::ConsumeItemOutcome::Deleted { .. }
                ));
            }
        }
        l.initialized = true;
        l.save_on_close(world(), &store, 2500);
        drop(l);
        drop(store);

        let store = open();
        let mut l = LivingWorld::default();
        l.initialize(world(), &cfg, &store, 5000);
        let (a, b) = (l.by_id[&payer], l.by_id[&helper]);
        assert_eq!(l.hunting_party(payer).unwrap(), [payer, helper]);
        assert!(l.bots[a].promised(HELM));
        let held = l.bots[b].spare(1864);
        assert_eq!(
            l.agreed_pickup(world(), &[a, b], 1864, "Stem", 1, true, payer, false),
            Some(true)
        );
        assert_eq!(l.bots[b].spare(1864), held + 1);
        assert_eq!(
            store
                .lock()
                .unwrap()
                .load_items(payer)
                .unwrap()
                .iter()
                .filter(|i| i.self_id == HELM)
                .count(),
            0
        );
        assert_eq!((l.bots[a].adena, l.bots[b].adena), (2000, 0));
        if cancel {
            l.detach_bot_from_party(b);
        } else {
            let load = l.bots[a].profile.as_ref().unwrap().max_load;
            l.bots[a].profile.as_mut().unwrap().max_load = 1.;
            assert_eq!(
                l.agreed_pickup(world(), &[a, b], HELM, "helmet", 1, false, helper, false),
                Some(false)
            );
            assert_eq!(l.bots[b].spare(HELM), 0);
            assert_eq!(l.bots[b].adena, 0);
            assert!(l.bots[a].has_escrow());
            l.bots[a].profile.as_mut().unwrap().max_load = load;
            assert_eq!(
                l.agreed_pickup(world(), &[a, b], HELM, "helmet", 1, false, helper, true),
                Some(true)
            );
        }
        l.settle_help();
        assert_eq!(l.work.gear_hunt_refunds + l.work.gear_hunt_paid, 1001);
        l.save_on_close(world(), &store, 6000);
        drop(l);
        drop(store);

        let store = open();
        let mut l = LivingWorld::default();
        l.initialize(world(), &cfg, &store, 10000);
        l.settle_help();
        let (a, b) = (l.by_id[&payer], l.by_id[&helper]);
        assert_eq!(
            (l.bots[a].adena, l.bots[b].adena),
            if cancel { (3001, 0) } else { (2000, 1001) }
        );
        assert!(l.gear_sponsors.is_empty());
        assert!(!l.bots[a].has_escrow());
        let n = store
            .lock()
            .unwrap()
            .load_items(payer)
            .unwrap()
            .into_iter()
            .filter(|i| i.self_id == HELM)
            .map(|i| i.amount)
            .sum::<i64>();
        assert_eq!(n, i64::from(!cancel));
    }
}

#[test]
fn a_same_grade_weapon_keeps_the_route_asleep_and_only_the_last_four_failures_survive() {
    let mut l = field();
    let b = &mut l.bots[2];
    let change = |b: &mut BotState, id: u32, enchant: i16| {
        let mut kit = b.profile.as_ref().unwrap().kit.clone();
        let weapon = kit
            .items
            .iter_mut()
            .find(|r| r.equipped && matches!(r.slot, 7 | 14))
            .unwrap();
        weapon.self_id = id;
        weapon.enchant = enchant;
        weapon.slot = 14;
        crate::game_server::bots::profile::refresh(b, world(), kit, &[], false);
    };
    change(b, 286, 0);
    let mut failed = |b: &mut BotState, item: u32, now: i64| {
        b.extra_stats.insert(
            PLAN.into(),
            json!({
                "nativeDirect":true,"status":"active","strategy":"direct_drop",
                "plannedForLevel":b.level,"plannedForClass":b.class_id,"target":{"selfId":item},
                "next":{"npcId":DROPPER},"targetProgress":{"resolves":7,"targetKills":0}
            }),
        );
        b.gear_progress(&mut l.work, now, MOB, 1, true);
        assert!(!b.direct_hunt());
    };
    for n in 1..=5 {
        failed(b, 900000 + n, i64::from(n) * 1000);
    }
    let key = "nativeGearRecovery";
    let ids = |b: &BotState| {
        b.extra_stats[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["itemId"].as_u64().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(b), [900005, 900004, 900003, 900002]);
    assert_eq!(b.extra_stats[key][0]["wake"], json!([45, 2, 0]));
    change(b, 285, 4);
    failed(b, 900003, 10000);
    assert_eq!(ids(b), [900003, 900005, 900004, 900002]);
    change(b, 287, 0);
    failed(b, 900006, 15000);
    assert_eq!(ids(b), [900006]);
    b.party_id = Some("new-party".into());
    failed(b, 900007, 20000);
    assert_eq!(ids(b), [900007]);
    assert_eq!(b.extra_stats[key][0]["wake"], json!([45, 3, 1]));
}

#[test]
fn timed_legacy_recovery_expires_but_a_matching_weapon_wake_has_no_deadline() {
    let mut l = field();
    let b = &mut l.bots[2];
    let weapon = b
        .profile
        .as_ref()
        .unwrap()
        .kit
        .items
        .iter()
        .find(|r| r.slot == 7 || r.slot == 14)
        .unwrap()
        .self_id;
    b.extra_stats.insert("nativeGearRecovery".into(),json!([
        {"itemId":GLOVES,"level":45,"weapon":weapon,"classId":b.class_id,"grouped":false,"at":1000},
        {"itemId":900001,"until":1500}
    ]));
    assert!(!l.review_direct(world(), 2, 50000, &mut 1));
    assert_eq!(
        l.bots[2].extra_stats["nativeGearRecovery"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    l.bots[2].level += 1;
    assert!(l.review_direct(world(), 2, 51000, &mut 1));
    assert!(!l.bots[2].extra_stats.contains_key("nativeGearRecovery"));
}

#[test]
fn a_saved_request_checks_the_real_drop_even_outside_the_four_recommended_camps() {
    let mut l = two_requests();
    let old = l.spots[0].key.clone();
    for i in 2..=6 {
        let mut better = materials::spot(DROPPER, i + 5, i);
        better.npc_level = 45.;
        better.habitat.species = 2;
        l.spots.push(better);
    }
    l.hunt_index = HuntingSpots::build(&l.spots, 78);
    l.index_order_sources(world(), RateProfile::default());
    let (page, complete) = l
        .sources
        .camps_above(world(), &l.spots, HELM, 45, false, -7);
    assert!(complete);
    assert_eq!(page.len(), 4);
    assert!(page.iter().all(|c| c.spot_id != old));
    assert!(
        !l.sources
            .direct_source(world(), &l.spots[0], &l.bots[0], HELM, "spoil")
    );
    assert!(
        !l.sources
            .direct_source(world(), &l.spots[0], &l.bots[0], 57, "drop")
    );
    l.assemble_direct(world(), 2, 2000, &[0, 1]);
    assert_eq!(l.work.gear_hunt_teams, 1);
    assert_eq!(l.work.gear_hunt_failures, 0);
    assert!(l.bots[..2].iter().all(|b| b.spot_id == old));
}

#[test]
fn a_request_cannot_change_the_acquisition_method_or_substitute_an_unrelated_item() {
    for (k, value) in [("itemId", json!(57)), ("sourceKind", json!("spoil"))] {
        let mut l = two_requests();
        l.bots[0].extra_stats.get_mut(PLAN).unwrap()["next"][k] = value;
        l.assemble_direct(world(), 2, 2000, &[0, 1]);
        assert!(!l.bots[0].direct_hunt());
        assert_eq!(
            l.bots[0].extra_stats["nativeGearRecovery"][0]["reason"],
            "source_lost"
        );
        assert_eq!(l.work.gear_hunt_funded, 0);
    }
}

#[test]
fn a_long_window_pays_for_the_first_promised_pull_before_starting_a_second() {
    let mut l = contract_in(request_both(arrange(team_at_level(&[2, 2, 92], 45))), 1001);
    l.assemble_direct(world(), 2, 2000, &[0, 1]);
    l.bots[2].activity = "town".into();
    let mut cfg = SimulationConfig::default();
    cfg.bot_population.background_party_enabled = true;
    // Give the opening buffs their own windows. Once a fight actually
    // settles, both fighters must still have time for a second pull.
    let mut now = 121000;
    for _ in 0..16 {
        l.resolve_hunts(world(), &cfg, now, false);
        if l.work.npc_kills > 0 {
            break;
        }
        now += 60000;
    }
    assert_eq!(l.work.npc_kills, 1);
    assert_eq!(l.bots[0].spare(HELM), 1);
    assert_eq!(l.work.gear_hunt_paid, 1001);
    assert_eq!(l.work.gear_hunt_refunds, 0);
    assert!(!l.bots[0].has_escrow());
    assert!(l.bots[0].last_resolved_ms < now);
    l.resolve_hunts(world(), &cfg, now + 100, false);
    assert_eq!(l.work.gear_hunt_paid, 1001);
}

#[test]
fn a_pending_trade_does_not_use_up_route_attempts_and_a_bad_quote_is_personal() {
    let mut l = contract(3002);
    let id = l.bots[1].id;
    l.protect_trades(std::iter::once(id));
    for now in [2000, 17000] {
        l.assemble_direct(world(), 2, now, &[0, 1]);
    }
    assert_eq!(l.work.gear_hunt_busy, 2);
    assert!(
        l.bots
            .iter()
            .take(2)
            .all(|b| b.direct_hunt() && b.extra_stats[REQUEST]["attempts"] == 0)
    );
    l.protect_trades(std::iter::empty());
    for now in [32000, 47000] {
        l.assemble_direct(world(), 2, now, &[0, 1]);
    }
    assert_eq!(l.work.gear_hunt_terms_refused, 2);
    assert_eq!(l.work.gear_hunt_failures, 1);
    assert_eq!(
        l.bots[0].extra_stats["nativeGearRecovery"][0]["lastRefusal"],
        "invalid_terms"
    );
    assert_eq!(l.bots[1].extra_stats[REQUEST]["attempts"], 0);
    assert!(l.bots[1].direct_hunt());
    assert!(l.parties.is_empty());
}

mod clan;
mod waiting;
