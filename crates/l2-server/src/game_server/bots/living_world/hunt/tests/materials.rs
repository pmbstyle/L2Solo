use super::*;

const FIRST: u32 = 940102;
const SECOND: u32 = 940103;
const SPOIL: u32 = 940104;
const DANGER: u32 = 940105;
const PART: u32 = 4089;
const OTHER: u32 = 4088;
const SHARE: &str = "nativeMaterialContract";
const REQUEST: &str = "partyRequest";

pub(super) fn install(w: &mut LoadedWorldData) {
    for (id, item) in [
        (FIRST, PART),
        (SECOND, OTHER),
        (SPOIL, PART),
        (DANGER, OTHER),
    ] {
        let mut npc = (**w.npc_templates.get(&MOB).unwrap()).clone();
        npc.self_id = id;
        npc.level = 55;
        npc.max_hp = if id == DANGER { 100000. } else { 160. };
        if id == DANGER {
            npc.p_atk = 1000000.;
        }
        w.npc_templates.insert(id, Arc::new(npc));
        let drop = DropGroup {
            overall: 100.,
            stream_overall: 100.,
            epic: false,
            has_adena: false,
            items: vec![DropItemEntry {
                item_id: item,
                min: 1,
                max: 1,
                chance: 100.,
            }],
        };
        let (normal, spoil) = if id == SPOIL {
            (vec![], vec![drop])
        } else {
            (vec![drop], vec![])
        };
        w.add_test_reward(id, normal, spoil);
    }
}

pub(super) fn spot(id: u32, field: usize, slot: usize) -> BotSpot {
    BotSpot {
        habitat: Habitat {
            field,
            density: 2,
            species: 1,
            production: 1.,
            ..Default::default()
        },
        key: format!("native_spot_{id}_{slot}"),
        x: 81000 + field as i32 * 2000 + slot as i32 * 50,
        y: 149000,
        z: -3472,
        npc_id: id,
        npc_name: "Crafter's target".into(),
        npc_level: 55.,
        npc_exp: 400.,
        npc_sp: 12.,
        npc_max_hp: world().npc_templates[&id].max_hp,
        spacing: 0.,
    }
}

fn lab() -> LivingWorld {
    let mut l = team_at_level(&[9, 9, 5], 55);
    l.parties.clear();
    l.party_slots.clear();
    l.suppliers = economy::Suppliers::build(world());
    l.spots = vec![
        spot(FIRST, 1, 0),
        spot(SECOND, 1, 1),
        spot(FIRST, 2, 2),
        spot(SECOND, 2, 3),
        spot(SPOIL, 3, 4),
        spot(DANGER, 4, 5),
    ];
    l.hunt_index = HuntingSpots::build(&l.spots, 78);
    l.index_order_sources(world(), RateProfile::default());
    l.earning_index = grounds::earning::Index::build(world(), &l.spots, RateProfile::default());
    for (i, b) in l.bots.iter_mut().enumerate() {
        b.party_id = None;
        sync_bot_spot_location(b, &l.spots[0], true);
        b.kills = 7;
        if i < 2 {
            b.complete_c_kit();
            b.profile
                .as_mut()
                .unwrap()
                .kit
                .items
                .retain(|r| r.self_id != 2414);
            owner(b, i == 1);
        } else {
            b.role = "tank".into();
        }
    }
    l
}

fn owner(b: &mut BotState, other: bool) {
    let (recipe, item, target) = if other {
        (406, OTHER, 2416)
    } else {
        (408, PART, 2417)
    };
    b.extra_stats.insert(
        "equipmentPlan".into(),
        json!({
            "status":"blocked","recipeId":recipe,"strategy":"craft",
            "target":{"selfId":target,"slot":6},"next":{"itemId":item,"amount":13}
        }),
    );
}

fn ask(l: &mut LivingWorld, slot: usize, site: usize, target: u32) {
    let b = &mut l.bots[slot];
    let goal = economy::Project::read(world(), b).unwrap();
    b.extra_stats.insert(
        REQUEST.into(),
        json!({
            "materialParty":true,"status":"open","spotId":l.spots[site].key,
            "itemId":goal.item,"targetId":goal.target,"requiredTotal":13,"amount":13,
            "npcId":target,"sourceKind":"drop","attempts":0
        }),
    );
    l.material_index.track(b.id);
}
fn sign(l: &mut LivingWorld) {
    ask(l, 0, 0, FIRST);
    ask(l, 1, 0, SECOND);
    l.assemble_materials(world(), 5, 2000);
    assert_eq!(
        l.work.material_parties,
        1,
        "misses {} owners {:?} {:?}",
        l.work.material_misses,
        l.bots[0].extra_stats.get(REQUEST),
        l.bots[1].extra_stats.get(REQUEST)
    );
    assert_eq!(l.parties[0].members.len(), 3);
    assert!(l.bots.iter().all(BotState::material_team));
}

#[test]
fn sources_page_without_legacy_duplicates_and_spoil_requires_the_learned_skill() {
    let mut l = lab();
    assert_eq!(l.sources.species(PART).count(), 2);
    let (plain, done) = l.sources.camps(world(), &l.spots, PART, 55, false);
    assert!(done);
    assert_eq!(plain.len(), 2);
    assert!(plain.iter().all(|c| c.source_kind == "drop"));
    let (all, _) = l.sources.camps(world(), &l.spots, PART, 55, true);
    assert_eq!(all.len(), 3);
    assert!(all.iter().any(|c| c.source_kind == "spoil"));
    assert!(l.sources.camps(world(), &l.spots, PART, 51, false).0.len() > 0);
    assert!(
        l.sources
            .camps(world(), &l.spots, PART, 50, false)
            .0
            .is_empty()
    );
    assert!(
        l.sources
            .camps(world(), &l.spots, PART, 71, false)
            .0
            .is_empty()
    );
    let mut spots: Vec<_> = (0..80).map(|i| spot(FIRST, i + 1, i)).collect();
    spots[79].habitat.species = 2;
    let mut sites = grounds::sources::Sites::build(world(), &spots, RateProfile::default());
    for done in [false, false, true, true] {
        let (rows, complete) = sites.camps(world(), &spots, PART, 55, false);
        assert_eq!(complete, done);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].spot_id == spots[79].key, done);
    }
    for i in 0..100 {
        spots.push(spot(FIRST, 80, i + 80));
    }
    let mut sites = grounds::sources::Sites::build(world(), &spots, RateProfile::default());
    for done in [false, false, true] {
        assert_eq!(sites.camps(world(), &spots, PART, 55, false).1, done);
    }
}

#[test]
fn a_safe_source_is_hunted_alone_and_supply_park_does_not_override_clan_orders() {
    let mut l = lab();
    let mut room = 3;
    ask(&mut l, 0, 0, FIRST);
    l.bots[0]
        .extra_stats
        .insert("nativePurchase".into(), json!({"stock":"stock:17"}));
    assert!(!l.review_material(world(), 0, 2000, true, &mut room));
    assert_eq!(l.bots[0].extra_stats[REQUEST]["status"], "closed");
    assert_eq!(l.bots[0].extra_stats[REQUEST]["suspendedFor"], "stock:17");
    l.bots[0].extra_stats.remove("nativePurchase");
    assert!(l.review_material(world(), 0, 3000, false, &mut room));
    assert!(!l.bots[0].material_request());
    assert_eq!(l.bots[0].mob_id, FIRST);
    l.bots[1].extra_stats.insert(
        REQUEST.into(),
        json!({"materialParty":true,"clanGoalKey":"order:7"}),
    );
    assert!(!l.review_material(world(), 1, 3000, false, &mut room));
    assert_eq!(l.bots[1].extra_stats[REQUEST]["clanGoalKey"], "order:7");
    assert_eq!(room, 1);
}

#[test]
fn quotas_change_only_at_acceptance_rotate_after_a_kill_and_outlast_a_restart() {
    let mut l = lab();
    sign(&mut l);
    let ids = l.parties[0].members.clone();
    let first = l.bots[0].loc_x;
    l.material_target(world(), &[0, 1, 2], 2000);
    assert_eq!(l.bots[0].mob_id, FIRST);
    l.bots[0].kills += 3; // leader plus minions
    l.won_material_fight(0);
    assert_eq!(l.preferred_prey(world(), &l.bots[2]), SECOND);
    l.material_target(world(), &[0, 1, 2], 3000);
    assert!(l.bots.iter().all(|b| b.mob_id == SECOND));
    assert_eq!(l.bots[0].loc_x, first);
    assert!(!l.material_pickup(world(), &[2, 2], OTHER, "part", 2, true, Some(0)));
    assert!(!l.material_pickup(
        world(),
        &[0, 1, 2],
        OTHER,
        "part",
        i32::MAX as i64,
        true,
        Some(2)
    ));
    assert_eq!(l.bots[1].material_balance(world()), 13);
    assert!(l.material_pickup(world(), &[0, 1, 2], OTHER, "part", 16, true, Some(2)));
    assert_eq!((l.bots[1].spare(OTHER), l.bots[2].spare(OTHER)), (13, 3));
    assert_eq!(l.bots[1].material_balance(world()), 0);
    assert_eq!(l.work.material_units, 13);
    assert!(l.material_pickup(world(), &[0, 1, 2], PART, "part", 4, true, None));
    assert_eq!(l.bots[0].material_balance(world()), 9);
    for b in &mut l.bots {
        b.extra_stats =
            serde_json::from_slice(&serde_json::to_vec(&b.extra_stats).unwrap()).unwrap();
    }
    l.material_index = Default::default();
    l.parties.clear();
    l.restore_hunting_parties();
    assert_eq!(l.hunting_party(ids[0]), Some(ids.as_slice()));
    l.assemble_materials(world(), 5, 16000);
    assert!(l.bots.iter().all(|b| b.mob_id == FIRST));
    assert!(l.material_pickup(world(), &[0, 1, 2], PART, "part", 9, true, None));
    l.assemble_materials(world(), 5, 31000);
    assert_eq!(l.work.material_completed, 1);
    assert_eq!(l.work.material_units, 26);
    assert!(l.bots.iter().all(|b| b.party_id.is_none()
        && !b.extra_stats.contains_key(SHARE)
        && !b.material_request()));
    assert_eq!(l.bots[0].next_review_ms, 31000);
}

#[test]
fn unsafe_pulls_are_refused_and_all_goals_move_or_none_do() {
    let mut l = lab();
    ask(&mut l, 1, 5, DANGER);
    l.assemble_materials(world(), 5, 2000);
    assert!(l.parties.is_empty());
    assert_eq!(l.work.material_misses, 1);
    assert_eq!(l.bots[1].extra_stats[REQUEST]["attempts"], 1);
    sign(&mut l);
    assert!(l.material_pickup(world(), &[0, 1, 2], PART, "part", 2, true, None));
    let old = l.bots[0].loc_x;
    assert!(l.reroute_materials(world(), &[0, 1, 2], 4000));
    assert!(l.bots.iter().all(|b| b.spot_id == l.spots[2].key
        && b.errand.is_some()
        && b.extra_stats[SHARE]["spotId"] == l.spots[2].key));
    assert_eq!(l.bots[0].loc_x, old);
    assert_eq!(l.bots[0].material_balance(world()), 11);
    assert_eq!(l.bots[0].extra_stats[SHARE]["collected"], 2);
}

#[test]
fn projected_cold_rewards_respect_multiple_owners_and_pending_stacks() {
    let mut l = lab();
    owner(&mut l.bots[1], false);
    ask(&mut l, 0, 0, FIRST);
    ask(&mut l, 1, 0, FIRST);
    l.assemble_materials(world(), 5, 2000);
    assert_eq!(l.work.material_parties, 1);
    let pending = [RolledItemSnapshot {
        self_id: PART,
        amount: 11,
        name: "pattern".into(),
        kind: "Other.Material".into(),
        stackable: true,
        rank: String::new(),
        source_mob_level: 55.,
    }];
    let actors = [
        (&l.bots[0], &pending[..]),
        (&l.bots[1], &[][..]),
        (&l.bots[2], &[][..]),
    ];
    let plan = parties::materials::distribute(world(), &actors, PART, 23, true, None, 2).unwrap();
    assert_eq!(plan.amounts, [2, 13, 8, 0, 0]);
    assert_eq!(plan.cursor, 3);
    assert_eq!(l.bots[0].material_balance(world()), 13);
    assert!(l.material_pickup(world(), &[0, 1, 2], PART, "part", 17, true, None));
    assert_eq!((l.bots[0].spare(PART), l.bots[1].spare(PART)), (13, 4));
    assert_eq!(l.work.material_units, 17);
    assert!(l.material_pickup(world(), &[0, 1, 2], 1864, "stem", 3, true, None));
    assert!(l.material_pickup(world(), &[0, 1, 2], 1864, "stem", 1, true, None));
    assert_eq!((l.bots[0].spare(1864), l.bots[1].spare(1864)), (3, 1));
}

#[test]
fn one_real_cold_encounter_applies_a_single_receipt_before_the_next_pull() {
    let mut l = lab();
    sign(&mut l);
    for b in &mut l.bots {
        b.last_resolved_ms = 1000;
        b.next_resolve_ms = 6000;
        b.spacing = 0.;
        b.loc_x = b.spot_x;
        b.loc_y = b.spot_y;
        b.loc_z = b.spot_z;
    }
    let mut fight = Job::solo(0);
    fight.members[..3].copy_from_slice(&[0, 1, 2]);
    fight.count = 3;
    let results = fight.resolve(&l.bots, world(), 61_000, &RateProfile::default(), 78);
    assert_eq!(results.len(), 3);
    assert_eq!(results.iter().map(|(_, d)| d.fight.kills).sum::<u64>(), 1);
    assert_eq!(
        results
            .iter()
            .flat_map(|(_, d)| &d.drops)
            .map(|r| r.self_id)
            .collect::<Vec<_>>(),
        [PART]
    );
    assert_eq!(results[0].1.drops[0].amount, 1);
    assert_eq!(l.bots[0].material_balance(world()), 13);
    for (i, d) in results {
        l.bots[i].collect(world(), d.drops);
    }
    assert_eq!(l.bots[0].spare(PART), 1);
    assert_eq!(l.bots[0].material_balance(world()), 12);
    assert_eq!(l.bots[1].material_balance(world()), 13);
    l.detach_bot_from_party(0);
    l.assemble_materials(world(), 5, 80_000);
    assert!(l.bots.iter().all(|b| !b.material_team()));
    for (i, left) in [12, 13].into_iter().enumerate() {
        let request = &l.bots[i].extra_stats[REQUEST];
        assert_eq!(request["amount"], left);
        assert_eq!(request["attempts"], 1);
        assert_eq!(request["status"], "closed");
    }
}

#[test]
fn a_party_only_camp_is_checked_against_the_proposed_roster() {
    use crate::game_server::bots::hunting_spots::Ground;
    let mut l = lab();
    for s in &mut l.spots {
        s.habitat.ground = Ground::for_area("antharas_lair", 50, 70);
    }
    let mut room = 3;
    for i in 0..2 {
        assert!(!l.spots[0].habitat.ground.allows(&l.bots[i]));
        assert!(l.review_material(world(), i, 3000, false, &mut room));
        assert!(l.bots[i].material_request());
    }
    l.assemble_materials(world(), 5, 4000);
    assert!(l.bots.iter().all(BotState::material_team));
    assert!(l.spots[0].habitat.ground.allows(&l.bots[0]));
}

#[test]
fn restore_announces_new_requests_and_disabling_parties_returns_all_owners_to_solo() {
    let mut l = lab();
    ask(&mut l, 0, 0, FIRST);
    ask(&mut l, 1, 0, SECOND);
    l.material_index = Default::default();
    l.restore_hunting_parties();
    assert!(l.material_index.pending());
    l.assemble_materials(world(), 5, 3000);
    assert!(l.bots.iter().all(BotState::material_team));
    assert!(!l.material_index.pending());
    l.material_mode(false);
    assert!(l.parties.is_empty() && l.party_slots.is_empty());
    assert!(l.bots.iter().all(|b| b.party_id.is_none()
        && !b.material_request()
        && !b.extra_stats.contains_key(SHARE)));
    assert_eq!(l.work.material_completed, 0);
    assert_eq!(l.bots[0].extra_stats["equipmentPlan"]["status"], "blocked");
    l.material_mode(true);
    assert!(!l.material_index.pending());
}

#[test]
fn a_reopened_recipe_precedes_generic_grouping_without_an_imported_request() {
    use crate::game_server::bots::hunting_spots::Ground;
    let mut l = lab();
    for site in &mut l.spots {
        site.habitat.ground = Ground::for_area("antharas_lair", 50, 70);
    }
    for b in &mut l.bots[..2] {
        assert!(b.extra_stats.get(REQUEST).is_none());
        b.profile.as_mut().unwrap().ammo.arrow = 0;
        b.adena = 0;
    }
    l.restore_hunting_parties();
    assert!(l.material_index.pending());
    l.form_parties(5);
    assert!(
        l.parties.is_empty(),
        "unreviewed owners cannot enter a competing hunt"
    );
    l.assemble_materials(world(), 5, 3000);
    assert_eq!(
        (
            l.work.material_reviews,
            l.work.material_requests,
            l.work.material_parties
        ),
        (2, 2, 1)
    );
    assert!(l.bots.iter().all(BotState::material_team));
    l.assemble_materials(world(), 5, 4000);
    assert_eq!(l.work.material_requests, 2);
    assert!(!l.material_index.pending());
}

#[test]
fn a_freed_hunter_cannot_schedule_a_second_goal_over_goods_in_transit_or_clan_work() {
    let mut l = lab();
    l.bots[0].extra_stats.insert(
        "nativePurchase".into(),
        json!({"item":17,"stock":"stock:17"}),
    );
    l.bots[1].extra_stats.get_mut("equipmentPlan").unwrap()["clanGoal"] = json!(true);
    l.restore_hunting_parties();
    assert!(l.material_index.searching(l.bots[0].id));
    assert!(!l.material_index.searching(l.bots[1].id));
    l.assemble_materials(world(), 5, 3000);
    assert!(!l.material_index.pending());
    assert_eq!(l.work.material_reviews, 0);
    assert!(l.bots.iter().all(|b| !b.material_request()));
}

#[test]
fn support_with_a_full_bag_cannot_be_claimed_as_a_free_helper() {
    let mut l = lab();
    l.bots[2].profile.as_mut().unwrap().max_load = 1.;
    assert!(!l.suppliers.would_stay(world(), &l.bots[2]));
    ask(&mut l, 0, 0, FIRST);
    ask(&mut l, 1, 0, SECOND);
    l.assemble_materials(world(), 5, 3000);
    assert!(!l.bots[2].material_team());
    assert!(l.bots[2].party_id.is_none());
    assert!(l.bots[..2].iter().all(BotState::material_team));
}

#[test]
fn a_rolling_window_across_a_contract_cannot_commit_a_partial_fight() {
    let mut l = lab();
    sign(&mut l);
    l.atomic_rows.clear();
    l.won_material_fight(0);
    assert!(
        l.atomic_rows.is_empty(),
        "a kill alone must not schedule a write"
    );
    let mut slots = vec![1];
    let last = l.bots[2].id;
    l.pending_training.insert(last);
    use crate::game_server::bots::living_world::checkpoint::RosterWait;
    assert_eq!(
        l.include_loot_rosters(&mut slots),
        Err(RosterWait::Training)
    );
    assert_eq!(slots.len(), 1);
    l.pending_training.remove(&last);
    let missing = l.by_id.remove(&last).unwrap();
    assert_eq!(
        l.include_loot_rosters(&mut slots),
        Err(RosterWait::MissingMember)
    );
    assert_eq!(slots, [1]);
    l.by_id.insert(last, missing);
    l.include_loot_rosters(&mut slots).unwrap();
    l.include_loot_rosters(&mut slots).unwrap();
    assert_eq!(slots, [1, 0, 2]);
    let rows = LivingWorld::encode_rows(&l.bots, &slots, 4000);
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows.iter()
            .map(|r| r.character_id)
            .collect::<HashSet<_>>()
            .len(),
        3
    );
    for row in rows {
        let v: Value = serde_json::from_str(&row.stats_json).unwrap();
        assert_eq!(v[SHARE]["fightsWon"], 1);
    }
}
