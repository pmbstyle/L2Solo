use super::gear::{ask, setup_gear};
use super::*;
use l2_hot_world_core::{EntitySpec, FLAG_ALIVE};

fn candidate(
    rt: &GameRuntime,
    s: &mut WorldState,
    player: i64,
    k: i64,
    name: &str,
    level: i32,
    dx: f32,
) -> i64 {
    let p = s.hot_world.get_entity(player as u32).unwrap();
    let id = 2_030_000 + k;
    let mut b = make_test_bot(&rt.world_data, 0, (p.x + dx) as i32, p.y as i32, p.z as i32);
    b.id = id;
    b.activity = "hunting".into();
    b.phase = "hot".into();
    b.name = name.into();
    b.party_id = None;
    b.clan_id = 0;
    b.merchant_title = None;
    b.level = level;
    s.hot_world
        .upsert_entity(EntitySpec {
            entity_id: id as u32,
            flags: FLAG_ALIVE,
            x: p.x + dx,
            y: p.y,
            z: p.z,
            hp: 80.,
            max_hp: 80.,
            mp: 80.,
            max_mp: 80.,
            cp: 0.,
            max_cp: 0.,
            hp_regen: 0.,
            mp_regen: 0.,
            cp_regen: 0.,
            move_speed: 120.,
            aggro_radius: 0.,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        })
        .unwrap();
    s.sim.living.add_bot(b);
    s.sim.living.bot_visibility.insert_test_tracked(id);
    id
}

#[test]
fn five_candidates_use_real_party_availability_then_distance_with_stable_ties() {
    let (_dir, rt) = setup_clan_runtime("companion-candidates");
    let mut s = rt.state.lock().unwrap();
    let (polaris, player, _) = setup_gear(&rt, &mut s);
    s.sim.living.bot_visibility.insert_test_tracked(polaris);
    let own = candidate(&rt, &mut s, player, 10, "Present", 5, 1.);
    gear::party(&mut s, own, player);
    let service = candidate(&rt, &mut s, player, 11, "Shop", 5, 2.);
    let slot = s.sim.living.by_id[&service];
    s.sim.living.bots[slot]
        .extra_stats
        .insert("staticService".into(), serde_json::json!(true));
    candidate(&rt, &mut s, player, 5, "Overlevel", 70, 10.);
    candidate(&rt, &mut s, player, 4, "Far", 5, 700.);
    candidate(&rt, &mut s, player, 3, "Beta", 5, 500.);
    candidate(&rt, &mut s, player, 2, "Alpha", 5, 500.);
    candidate(&rt, &mut s, player, 1, "Near", 5, 220.);
    candidate(&rt, &mut s, player, 6, "Distant", 60, 800.);
    let list = ask(&rt, &mut s, CHAT_TELL, polaris, "Who can join my party?");
    let names = ["Near", "Alpha", "Beta", "Far", "Overlevel"];
    let order = names.map(|name| {
        list.find(name)
            .unwrap_or_else(|| panic!("{name} absent in {list}"))
    });
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{list}");
    assert!(list.contains("level gap") && list.contains("220"), "{list}");
    assert!(
        ["Polaris", "Present", "Shop", "Distant"]
            .iter()
            .all(|&name| !list.contains(name))
    );
    let ru = ask(&rt, &mut s, CHAT_TELL, polaris, "Кто свободен?");
    assert!(
        ru.contains("свободен") && ru.contains("разница уровней"),
        "{ru}"
    );
    assert!(s.sim.parties.group_for_char(own).is_some());
    assert!(s.sim.parties.group_for_char(polaris).is_none());
}
