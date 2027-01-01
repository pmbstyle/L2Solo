use super::*;

pub(super) fn roll(id: u32) -> RolledItemSnapshot {
    RolledItemSnapshot {
        self_id: id,
        amount: 1,
        name: format!("loot-{id}"),
        kind: String::new(),
        stackable: id == 1864,
        rank: String::new(),
        source_mob_level: 45.,
    }
}

fn prepare(l: &mut LivingWorld, case: &Value) {
    for (b, input) in l.bots.iter_mut().zip(case["members"].as_array().unwrap()) {
        b.id = input["id"].as_i64().unwrap();
        b.level = input["level"].as_u64().unwrap_or(45) as _;
        b.class_id = input["job"].as_u64().unwrap_or(9) as _;
        b.role = input["role"].as_str().unwrap_or("dps").into();
        b.extra_stats.insert(
            "equipmentPlan".into(),
            json!({"target":{"selfId":input["target"]}}),
        );
        b.extra_stats.insert(
            "partyGearReceived".into(),
            json!(input["received"].as_u64().unwrap_or(0)),
        );
        b.bag = Bag::default();
        let p = b.profile.as_mut().unwrap();
        p.kit.items.clear();
        p.max_load = if input["full"] == true {
            1.
        } else {
            1_000_000.
        };
        for id in input["owns"].as_array().into_iter().flatten() {
            assert_eq!(
                b.collect(world(), vec![roll(id.as_u64().unwrap() as u32)]),
                1
            );
        }
    }
    l.work.party_gear_transfers = 0;
}

#[test]
fn ordinary_party_bags_follow_the_js_allocator_on_both_paths() {
    let cases: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-party-gear.json"
    )))
    .unwrap();
    let mut l = team_at_level(&[9, 9, 9], 45);
    for (index, case) in cases.as_array().unwrap().iter().enumerate() {
        let drops: Vec<_> = case["drops"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| roll(id.as_u64().unwrap() as u32))
            .collect();
        for cold in [false, true] {
            prepare(&mut l, case);
            if cold {
                let mut fighters: Vec<_> = l.bots.iter().map(|b| Fighter::new(b, 6000)).collect();
                rewards::ordinary(
                    world(),
                    &mut fighters,
                    &[0, 1, 2],
                    0,
                    drops.clone(),
                    false,
                    || 0.,
                );
                let deltas: Vec<_> = fighters.into_iter().map(|f| f.delta).collect();
                for (b, d) in l.bots.iter_mut().zip(deltas) {
                    l.work.party_gear_transfers += b
                        .collect_appraised(world(), d.drops, &d.fight.gear_transfers)
                        .2;
                }
            } else {
                for d in &drops {
                    if !l.gear_pickup(world(), &[0, 1, 2], d.self_id, &d.name, 1, 303) {
                        l.bots[0].collect(world(), vec![d.clone()]);
                    }
                }
            }
            let transfers = case["transfers"].as_array().unwrap();
            let mut kept = 0;
            for (i, b) in l.bots.iter().enumerate() {
                let m = &case["members"][i];
                let expected = case["bags"][i].as_array().unwrap();
                let before = m["received"].as_u64().unwrap_or(0);
                let received = transfers
                    .iter()
                    .filter(|v| v.as_i64() == Some(b.id))
                    .count();
                assert_eq!(
                    b.extra_stats["partyGearReceived"],
                    before + received as u64,
                    "case {index}, cold {cold}, member {i}, {case}"
                );
                for d in &drops {
                    let n = m["owns"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|v| **v == d.self_id)
                        .count();
                    let qty = expected.iter().filter(|v| **v == d.self_id).count();
                    assert_eq!(
                        b.spare(d.self_id),
                        (n + qty) as i64,
                        "case {index}, cold {cold}, member {i}, {case}"
                    );
                }
                kept += b.bag.edits.iter().map(|r| r.amount as usize).sum::<usize>()
                    - m["owns"].as_array().map_or(0, Vec::len);
            }
            assert_eq!(
                kept + case["refused"].as_u64().unwrap() as usize,
                drops.len()
            );
            assert_eq!(l.work.party_gear_transfers, transfers.len() as u64);
        }
    }
}

#[test]
fn failed_pickup_never_charges_a_fairness_turn_and_a_dead_member_gets_nothing() {
    let mut l = team_at_level(&[9, 9, 9], 45);
    prepare(
        &mut l,
        &json!({"members":[{"id":303},{"id":202},{"id":101,"target":2414}]}),
    );
    let mut party: Vec<_> = l.bots.iter().map(|b| Fighter::new(b, 6000)).collect();
    rewards::ordinary(
        world(),
        &mut party,
        &[0, 1],
        0,
        vec![roll(1864), roll(2414)],
        false,
        || 0.,
    );
    assert!(party[2].delta.drops.is_empty());
    assert_eq!(party[1].delta.fight.gear_transfers, [0]);
    let d = party.remove(1).delta;
    drop(party);
    let b = &mut l.bots[1];
    b.profile.as_mut().unwrap().max_load = 1.;
    assert_eq!(
        b.collect_appraised(world(), d.drops, &d.fight.gear_transfers),
        (0, 0., 0)
    );
    assert_eq!(b.extra_stats["partyGearReceived"], 0);
    assert_eq!(b.spare(2414), 0);
}
