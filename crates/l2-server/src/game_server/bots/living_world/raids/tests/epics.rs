use super::*;

#[test]
fn public_boss_candidates_and_guard_waves_match_c4_raid_assessment() {
    use l2_bot_party_core::raid_policy::{GuardOffenseIn, damage_estimate_eval, level_allowed};
    let (_dir, runtime) = setup_runtime();
    let world = &runtime.world_data;
    let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-raid.json"
    )))
    .unwrap();
    assert_eq!(cases.len(), 4);
    for sample in cases {
        let id = sample["id"].as_u64().unwrap() as u32;
        let level = sample["level"].as_i64().unwrap() as i32;
        assert_eq!(world.npc_templates[&id].level, level);
        assert!(roster::public_target(world, id));
        let epic = world.grand_bosses.by_id.get(&id);
        let levels = sample["levels"].as_str().unwrap();
        assert_eq!(levels.len(), 80);
        for (idx, code) in levels.bytes().enumerate() {
            for recruit in [false, true] {
                let eligible =
                    level_allowed((idx + 1) as f64, level.into(), ceiling(id, level, recruit));
                assert_eq!(
                    eligible,
                    (code - b'0') & if recruit { 2 } else { 1 } != 0,
                    "id={id}, level={}, recruitment={recruit}",
                    idx + 1
                );
            }
        }
        let packs = sample["packs"].as_array().unwrap();
        if let Some(data) = epic {
            assert_eq!(data.guards.len(), packs.len());
            for (expected, actual) in packs.iter().zip(&data.guards) {
                assert_eq!(expected[0], actual.template);
                assert_eq!(expected[2], actual.count);
                assert_eq!(
                    expected[3].as_f64().unwrap(),
                    actual.respawn_ms as f64 / 1000.
                );
            }
        }
        for row in sample["rows"].as_array().unwrap() {
            let guards = packs
                .iter()
                .enumerate()
                .map(|(i, g)| GuardOffenseIn {
                    max_hp: g[1].as_f64().unwrap(),
                    count: g[2].as_f64().unwrap(),
                    respawn_seconds: g[3].as_f64().unwrap(),
                    has_profile: true,
                    total_weighted_dps: row[1][i].as_f64().unwrap(),
                })
                .collect::<Vec<_>>();
            let value = damage_estimate_eval(
                sample["hp"].as_f64().unwrap(),
                sample["regen"].as_f64().unwrap(),
                epic.is_some(),
                row[0].as_f64().unwrap(),
                &guards,
            );
            if let Some(expected) = row[2].as_f64() {
                assert!(
                    (value.seconds - expected).abs() < 1e-9 * expected.max(1.),
                    "{id}: {} vs {expected}",
                    value.seconds
                );
            } else {
                assert_eq!(value.seconds, f64::INFINITY);
            }
        }
    }
    for id in [12211, 12372, 12374, 12899] {
        assert!(
            !roster::public_target(world, id),
            "schedule alone must not admit {id}"
        );
    }
    let queen = &world.grand_bosses.by_id[&12001];
    assert!(!queen.guards.iter().any(|v| v.template == 12002));
    assert!(
        queen
            .guards
            .iter()
            .any(|v| v.template == 12004 && v.ambient && v.count == 25)
    );
    assert!(
        queen
            .guards
            .iter()
            .any(|v| v.template == 12003 && v.healer && v.respawn_ms == 10_000)
    );
    assert!(
        !world.minion_groups[&12001]
            .iter()
            .any(|g| g.minion_id == 12004)
    );
}

#[test]
fn ordinary_recruits_keep_one_level_in_reserve_until_the_pull() {
    let (_dir, runtime) = setup_runtime();
    let mut s = runtime.state.lock().unwrap();
    let w = &runtime.world_data;
    group(w, &runtime.store, &mut s);
    let object = boss(w, &mut s, 25);
    let t = Arc::make_mut(&mut s.npc_world.npcs.get_mut(&object).unwrap().template);
    t.p_atk = 1.;
    t.max_hp = 500.;
    t.rev_hp = 0.;
    t.level = 20;
    assert!(
        s.hot_world
            .set_vitals(object, 500., 500., 500., 500., 0., 0.)
    );
    let now = s.epoch_now_ms();
    tick(w, &mut s, now, &[]);
    assert!(s.sim.living.raid_fights.is_empty());
    Arc::make_mut(&mut s.npc_world.npcs.get_mut(&object).unwrap().template).level = 21;
    tick(w, &mut s, now + REVIEW, &[]);
    assert_eq!(s.sim.living.raid_fights.len(), 1);
    s.sim.living.bots[0].level = 29;
    tick(w, &mut s, now + REVIEW + 500, &[]);
    assert_eq!(s.sim.living.raid_fights.len(), 1);
    s.sim.living.bots[0].level = 30;
    tick(w, &mut s, now + REVIEW + 1000, &[]);
    assert!(s.sim.living.raid_fights.is_empty());
}

#[test]
fn four_remote_hunters_cannot_kill_queen_ant_by_waiting() {
    let (_dir, runtime) = setup_runtime();
    let mut s = runtime.state.lock().unwrap();
    let w = &runtime.world_data;
    let ids = group(w, &runtime.store, &mut s);
    let queen = spawn_npc_in_world(w, &mut s, 12001, -21610, 181594, -5734);
    let hp = s.hot_world.get_entity(queen).unwrap().hp;
    assert!(hp > 200_000.);
    let l = &mut s.sim.living;
    l.bots.truncate(4);
    l.by_id.retain(|_, slot| *slot < 4);
    for bot in &mut l.bots {
        bot.level = 40;
        bot.party_id = Some("native_party_974".into());
    }
    l.restore_hunting_parties();
    assert_eq!(l.hunting_party(ids[0]).unwrap().len(), 4);
    let now = s.epoch_now_ms();
    for elapsed in [0, 30_000, 660_000, 3_600_000] {
        tick(w, &mut s, now + elapsed, &[]);
        bots::tick_cold_q348(w, &runtime.store, &mut s, now + elapsed);
        assert!(s.sim.living.raid_fights.is_empty());
        assert_eq!(s.hot_world.get_entity(queen).unwrap().hp, hp);
        assert!(!s.npc_world.npcs[&queen].dead);
    }
}
