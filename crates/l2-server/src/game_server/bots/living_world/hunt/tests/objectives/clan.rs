use super::*;
use l2_bot_population_core::clan_party_rules::{
    EqPartyHuntBackoff, EqPartyMemberIn, clan_eq_pty_allowed,
};
use l2_clan_core::{equipment::equipment_roster, goal::OperationMemberInput};

#[test]
fn clan_equipment_rosters_match_js_except_when_the_last_seat_would_remove_the_owner() {
    let input: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-clan-hunt.json"
    )))
    .unwrap();
    let roster = input["roster"].as_array().unwrap();
    let mut repairs = 0;
    for case in input["cases"].as_array().unwrap() {
        let height = case[0].as_f64().unwrap();
        let spoil = case[1] == "spoil";
        let cap = case[2].as_u64().unwrap() as usize;
        let owner = case[3].as_f64().unwrap();
        let members = roster
            .iter()
            .filter_map(|m| {
                let stats = &m["stats"];
                let facts = EqPartyMemberIn {
                    level: m["level"].as_f64()?,
                    step_count: stats["stepCount"].as_f64()?,
                    hunt_backoffs: stats["clanHuntBackoffs"]
                        .as_array()?
                        .iter()
                        .map(|h| EqPartyHuntBackoff {
                            spot_id: h["spotId"].as_str().unwrap().into(),
                            until_step: h["untilStep"].as_f64().unwrap(),
                            started_at: 0.,
                        })
                        .collect(),
                };
                clan_eq_pty_allowed(
                    &facts,
                    "ground",
                    Some("equipment"),
                    7.,
                    false,
                    height,
                    0.,
                    5.,
                )
                .then(|| OperationMemberInput {
                    id: m["characterId"].as_f64().unwrap(),
                    level: facts.level,
                    role: m["role"].as_str().unwrap().into(),
                    available: true,
                })
            })
            .collect::<Vec<_>>();
        assert_eq!(
            json!(members.iter().map(|m| m.id as i64).collect::<Vec<_>>()),
            case[4]
        );
        let provider = |id: f64| {
            let m = roster
                .iter()
                .find(|m| m["characterId"] == id as i64)
                .unwrap();
            [42, 254].iter().all(|n| {
                m["skills"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|s| s["selfId"] == *n && s["level"].as_i64() > Some(0))
            })
        };
        let actual = equipment_roster(&members, owner, cap, spoil, provider);
        let expected = case[5]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_f64().unwrap())
            .collect::<Vec<_>>();
        if actual != expected {
            assert!(spoil && expected.len() == cap && !expected.contains(&owner));
            assert_eq!(actual.len(), cap);
            assert!(actual.contains(&owner) && actual.into_iter().any(provider));
            repairs += 1;
        }
    }
    assert_eq!(input["fixed"], repairs);
    assert_eq!(repairs, 8);
}

fn callout() -> (LivingWorld, SimulationConfig) {
    let mut l = arrange(team_at_level(&[2, 2, 92], 45));
    l.bots[2].activity = "town".into();
    assert!(l.review_direct(world(), 0, 1000, &mut 1));
    let mut l = contract_in(l, 1001);
    l.party_seq = 4;
    l.bots[0].persona = None;
    let members = l
        .bots
        .iter_mut()
        .map(|b| {
            b.clan_id = 7;
            b.id
        })
        .collect::<Vec<_>>();
    l.clans.push(SimClan {
        id: 7,
        name: "Smiths".into(),
        level: 3,
        leader_id: members[0],
        members,
        founded_at: 1,
        at_war_with: Vec::new(),
    });
    let guard = TempDirGuard::new("clan-gear");
    let mut db = WorldStore::open(&guard.path.join("world.sqlite"))
        .unwrap()
        .0;
    let mut cfg = SimulationConfig::default();
    cfg.bot_population.background_party_enabled = true;
    cfg.clan_simulation.enabled = true;
    cfg.bot_population.party_max_size = 3;
    l.process_orders(world(), &mut db, &cfg, 1000);
    l.last_tick_ms = 2000;
    (l, cfg)
}

#[test]
fn a_clan_call_supersedes_a_personal_fee_and_reserves_only_the_promised_item_across_restore() {
    let (mut l, _) = callout();
    l.form_hunts(3, Some(world()));
    assert_eq!(
        l.work.clan_hunt_teams, 1,
        "reviews {} checked {} deferred {}",
        l.work.clan_hunt_reviews, l.work.party_recruit_checks, l.work.party_recruit_deferred
    );
    assert_eq!(l.work.gear_hunt_funded, 0);
    assert_eq!(l.bots[0].adena, 3001);
    assert!(l.bots[0].rotating_loot());
    let helper = l.bots[1].id;
    assert_eq!(
        l.agreed_pickup(world(), &[0, 1], 1864, "Stem", 1, true, helper, false),
        Some(true)
    );
    for b in &mut l.bots[..2] {
        assert!(b.on_equipment_call());
        let row = bot_life_row(b, 2500);
        let stats: Value = serde_json::from_str(&row.stats_json).unwrap();
        b.agreement = serde_json::from_value(stats["nativePartyAgreement"].clone()).unwrap();
        assert!(b.on_equipment_call());
    }
    l.parties.clear();
    l.party_slots.clear();
    l.restore_hunting_parties();
    assert_eq!(l.work.clan_hunt_restored, 1);
    l.form_hunts(3, Some(world()));
    assert!(l.bots[1].on_equipment_call());
    assert_eq!(
        l.agreed_pickup(world(), &[0, 1], HELM, "Helmet", 1, false, helper, false),
        Some(true)
    );
    assert_eq!(l.bots[0].spare(HELM), 1);
    assert_eq!(l.bots[1].spare(HELM), 0);
    assert_eq!(
        l.agreed_pickup(world(), &[0, 1], 1864, "Stem", 1, true, helper, false),
        Some(true)
    );
    assert_eq!(l.bots[1].spare(1864), 1);
    l.form_hunts(3, Some(world()));
    assert_eq!(l.work.clan_hunt_completed, 1);
    assert!(!l.bots.iter().any(BotState::on_equipment_call));
    assert!(l.same_hunt(l.bots[0].id, helper));
    assert_eq!((l.work.gear_hunt_paid, l.work.gear_hunt_refunds), (0, 0));
}

#[test]
fn a_clan_cannot_take_a_busy_or_ineligible_helper_or_overrule_an_order() {
    for case in 0..7 {
        let (mut l, _) = callout();
        match case {
            0 => l.wake_order(7),
            1 => l.clans[0].at_war_with.push(8),
            2 => l.clans[0].leader_id = 999999,
            3 => {
                l.clans[0].members.remove(1);
            }
            4 => {
                l.bots[1].extra_stats.insert(
                    "clanHuntBackoffs".into(),
                    json!([{"spotId":l.spots[0].key,"untilStep":10000}]),
                );
            }
            5 => l.bots[1].clan_id = 8,
            _ => l.protect_trades(std::iter::once(l.bots[1].id)),
        }
        l.form_hunts(3, Some(world()));
        assert_eq!(l.work.clan_hunt_teams, 0, "case {case}");
        assert!(!l.bots.iter().any(BotState::on_equipment_call));
    }
}

#[test]
fn the_real_clan_cold_pull_delivers_an_upgrade_without_a_paid_helper() {
    let (mut l, cfg) = callout();
    l.form_hunts(3, Some(world()));
    assert!(l.bots[0].on_equipment_call());
    l.resolve_hunts(world(), &cfg, 121000, false);
    assert_eq!(l.work.npc_kills, 1);
    assert_eq!(l.bots[0].spare(HELM), 1);
    assert_eq!(l.work.gear_hunt_received, 1);
    assert_eq!((l.work.gear_hunt_paid, l.work.gear_hunt_funded), (0, 0));
}

#[test]
fn a_lost_signature_changed_roster_or_new_manual_order_ends_the_clan_reservation() {
    for reason in 0..5 {
        let (mut l, _) = callout();
        l.form_hunts(3, Some(world()));
        assert!(l.bots[1].on_equipment_call());
        match reason {
            0 => l.bots[0].agreement = None,
            1 => l.bots[1].clan_id = 0,
            2 => {
                l.clans[0].members.remove(0);
            }
            3 => l.wake_order(7),
            _ => l.clans[0].at_war_with.push(10),
        }
        l.form_hunts(3, Some(world()));
        assert_eq!(l.work.clan_hunt_released, 1, "case {reason}");
        assert_eq!(l.work.clan_hunt_roster_lost, u64::from(reason == 0));
        assert_eq!(
            l.work.clan_hunt_membership_lost,
            u64::from(matches!(reason, 1 | 2))
        );
        assert_eq!(l.work.clan_hunt_superseded, u64::from(reason >= 3));
        assert_eq!(l.work.clan_hunt_completed, 0);
        assert!(l.bots.iter().all(|b| !b.on_equipment_call()));
        assert_eq!(l.work.gear_hunt_funded, 0);
        assert_eq!(l.bots[0].adena, 3001);
        assert!(l.bots[0].direct_hunt());
    }
}

#[test]
fn a_clan_escort_can_move_to_the_owners_field_but_does_not_attack_en_route() {
    let (mut l, cfg) = callout();
    let other = materials::spot(MOB, 20, 1);
    sync_bot_spot_location(&mut l.bots[1], &other, true);
    let old = [l.bots[1].loc_x, l.bots[1].loc_y];
    l.form_hunts(3, Some(world()));
    assert!(l.bots[1].on_equipment_call());
    assert_eq!(l.bots[1].activity, "traveling");
    assert_eq!(l.bots[1].mob_id, DROPPER);
    assert_eq!([l.bots[1].loc_x, l.bots[1].loc_y], old);
    l.form_hunts(3, Some(world()));
    assert!(l.bots[1].on_equipment_call());
    l.resolve_hunts(world(), &cfg, 7000, false);
    assert_eq!(l.work.attacks, 0);
    assert_eq!(l.work.npc_kills, 0);
    assert_eq!(l.work.gear_hunt_received, 0);
}

#[test]
fn a_disband_before_review_still_counts_once_and_a_new_group_keeps_its_terms() {
    let (mut l, _) = callout();
    l.form_hunts(3, Some(world()));
    let old = l.bots[0].party_id.clone().unwrap();
    l.detach_bot_from_party(1);
    assert!(l.parties.is_empty());
    l.form_hunts(3, Some(world()));
    assert_eq!(l.work.clan_hunt_roster_lost, 1);
    assert_eq!(l.work.clan_hunt_teams, 2);
    let new = l.bots[0].party_id.clone().unwrap();
    assert_ne!(old, new);
    l.form_hunts(3, Some(world()));
    assert_eq!(l.work.clan_hunt_released, 1);
    assert_eq!(l.clan_hunts.len(), 1);
    assert!(l.bots[1].on_equipment_call());
    assert_eq!(l.bots[1].party_id, Some(new));
}

#[test]
fn a_changed_plan_or_a_redirect_ends_an_assignment_without_a_fictional_delivery() {
    for redirect in [false, true] {
        let (mut l, _) = callout();
        l.form_hunts(3, Some(world()));
        if redirect {
            for b in &mut l.bots[..2] {
                b.mob_id = MOB;
            }
        } else {
            l.bots[0].extra_stats.remove(PLAN);
        }
        l.form_hunts(3, Some(world()));
        assert_eq!(l.work.clan_hunt_completed, 0);
        assert_eq!(l.work.clan_hunt_released, 1);
        assert_eq!(l.work.clan_hunt_moved, u64::from(redirect));
        assert_eq!(l.work.clan_hunt_plan_changed, u64::from(!redirect));
        assert_eq!(l.bots[0].spare(HELM), 0);
        assert!(l.clan_hunts.is_empty());
    }
}
