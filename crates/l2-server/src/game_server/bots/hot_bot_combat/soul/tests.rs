use super::*;
use crate::game_server::teleport::tests::{setup_runtime, spawn_npc_in_world};
use crate::persistence::ItemRecord;

fn scene(r: &GameRuntime, s: &mut WorldState) -> (i64, u32, u32) {
    let w = &r.world_data;
    let id = fixtures::hunter(r, s, 0, 851);
    let b = &mut s.sim.living.bots[0];
    b.buffs.review = u64::MAX;
    b.extra_stats
        .insert("soulCrystalQuest".into(), serde_json::json!(true));
    b.apply_receipt(ItemRecord {
        id: 5555,
        self_id: 4629,
        name: "Soul Crystal".into(),
        amount: 1,
        enchant: 0,
        equipped: false,
        slot: 0,
        class1: 0,
        class2: 0,
    });
    let npc = w
        .souls
        .sources
        .values()
        .filter(|q| {
            q.cap == 10
                && w.npc_templates
                    .get(&q.npc)
                    .is_some_and(|t| crate::game_server::bots::hunting_spots::huntable(t, ""))
        })
        .map(|q| q.npc)
        .min()
        .unwrap();
    let (x, y, z) = fixtures::CORPSE;
    let target = spawn_npc_in_world(w, s, npc, x + 20, y, z);
    s.sim
        .living
        .bot_visibility
        .pve
        .get_mut(&id)
        .unwrap()
        .target_npc_id = Some(target);
    let n = s.hot_world.get_entity(target).unwrap();
    assert!(
        s.hot_world
            .set_vitals(target, 1., n.max_hp, n.mp, n.max_mp, 0., 0.)
    );
    (id, target, npc)
}
fn tick(r: &GameRuntime, s: &mut WorldState, id: i64, at: u64) {
    tick_single_bot_pve(
        &r.world_data,
        &r.store,
        s,
        id,
        at,
        at,
        &mut Vec::new(),
        &mut BotPveBudget::unlimited(),
    );
}

#[test]
fn pays_the_real_item_skill_cost_and_rolls_only_on_a_marked_kill() {
    let (_dir, r) = setup_runtime();
    let mut s = r.state.lock().unwrap();
    let (id, target, npc) = scene(&r, &mut s);
    let now = 1_200_000;
    let before = s.hot_world.get_entity(id as u32).unwrap().mp;
    tick(&r, &mut s, id, now);
    assert_eq!(s.sim.living.work.soul_casts, 1);
    assert!(s.sim.living.bot_visibility.pve[&id].casting());
    assert!(!s.sim.living.bots[0].buffs.available(ABSORB, now + 1299));
    let paid = s.hot_world.get_entity(id as u32).unwrap().mp;
    assert!((before - paid - 26.).abs() < 0.01);
    tick(&r, &mut s, id, now + 1199);
    assert_eq!(s.hot_world.get_entity(id as u32).unwrap().mp, paid);
    assert_eq!(s.hot_world.get_entity(target).unwrap().hp, 1.);
    tick(&r, &mut s, id, now + 1200);
    assert!(!s.sim.living.bot_visibility.pve[&id].casting());
    assert_eq!(s.sim.living.work.soul_rolls, 0);
    assert!(rewards::apply_hit(
        &r.world_data,
        &r.store,
        &mut s,
        id,
        target,
        500,
        false,
        now + 1400,
        now + 1400,
        &mut Vec::new()
    ));
    assert_eq!(s.sim.living.work.soul_rolls, 1);
    killed(&r.world_data, &mut s, id, target, npc, now + 1401);
    assert_eq!(s.sim.living.work.soul_rolls, 1);
    let b = &s.sim.living.bots[0];
    assert!(
        b.profile
            .as_ref()
            .unwrap()
            .kit
            .items
            .iter()
            .any(|i| i.id == 5555 && matches!(i.self_id, 4629 | 4630 | 4662))
    );
}

#[test]
fn an_early_or_out_of_range_death_cannot_release_a_mark_on_the_next_spawn() {
    let (_dir, r) = setup_runtime();
    let mut s = r.state.lock().unwrap();
    let (id, target, npc) = scene(&r, &mut s);
    let now = 1_200_000;
    tick(&r, &mut s, id, now);
    assert_eq!(s.sim.living.work.soul_casts, 1);
    let (x, y, z) = fixtures::CORPSE;
    let other = spawn_npc_in_world(&r.world_data, &mut s, npc, x + 25, y, z);
    killed(&r.world_data, &mut s, id, other, npc, now + 1201);
    assert!(s.sim.living.bot_visibility.pve[&id].casting());
    killed(&r.world_data, &mut s, id, target, npc, now + 500);
    assert_eq!(s.sim.living.work.soul_rolls, 0);
    assert!(s.sim.living.bot_visibility.pve[&id].drain.is_none());
    tick(&r, &mut s, id, now + 3000);
    assert_eq!(s.sim.living.work.soul_casts, 2);
    s.hot_world.set_position(target, 124000., 120000., -3000.);
    tick(&r, &mut s, id, now + 4200);
    assert!(s.sim.living.bot_visibility.pve[&id].drain.is_none());
    assert_eq!(s.sim.living.work.soul_rolls, 0);
    s.hot_world.set_position(target, 120020., 120000., -3000.);
    tick(&r, &mut s, id, now + 6000);
    assert_eq!(s.sim.living.work.soul_casts, 3);
    s.sim
        .living
        .bot_visibility
        .pve
        .get_mut(&id)
        .unwrap()
        .clear_target();
    killed(&r.world_data, &mut s, id, target, npc, now + 6000);
    assert_eq!(s.sim.living.work.soul_rolls, 0);
}

#[test]
fn raid_drain_is_shared_by_nearby_members_and_persists_each_stage_on_its_original_object() {
    use crate::game_server::bots::living_world::{SimParty, bot_life_row};
    use crate::persistence::AddItemSpec;
    let (_dir, r) = setup_runtime();
    let w = &r.world_data;
    let mut s = r.state.lock().unwrap();
    let (x, y, z) = fixtures::CORPSE;
    let npc = w
        .souls
        .sources
        .values()
        .filter(|v| {
            v.cap == 12 && !matches!(v.npc, 10319 | 10338) && w.npc_templates.contains_key(&v.npc)
        })
        .map(|v| v.npc)
        .min()
        .unwrap();
    let target = spawn_npc_in_world(w, &mut s, npc, x, y, z);
    let mut rows = Vec::new();
    for (k, dx) in [0, 2500, 2501, 10, 50].into_iter().enumerate() {
        let id = fixtures::hunter(&r, &mut s, dx, 860 + k as u64);
        let b = s.sim.living.bots.last_mut().unwrap();
        b.party_id = Some("native_party_5".into());
        let mut db = r.store.lock().unwrap();
        let item = db
            .add_item(
                id,
                AddItemSpec {
                    self_id: 4639,
                    name: w.item_wire[&4639].name.clone(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: false,
                },
            )
            .unwrap()
            .pop()
            .unwrap();
        rows.push((id, item.id));
        b.apply_receipt(item);
        if k != 3 {
            db.conn_execute_for_test(&format!(
                "INSERT INTO character_quests(characterId,questId,state) VALUES({id},350,'started')"
            ));
            b.extra_stats
                .insert("soulCrystalQuest".into(), serde_json::json!(true));
        }
        if k == 4 {
            b.dead = true;
        }
    }
    let l = &mut s.sim.living;
    l.parties.push(SimParty {
        id: "native_party_5".into(),
        members: rows.iter().map(|v| v.0).collect(),
    });
    l.index_parties();
    raid_crystals(w, &mut s, rows[0].0, target, npc);
    let l = &mut s.sim.living;
    assert_eq!(l.work.soul_rolls, 2);
    assert_eq!(l.work.soul_growth, 2);
    let mut db = r.store.lock().unwrap();
    let snapshots = l
        .bots
        .iter()
        .map(|b| bot_life_row(b, 2500))
        .collect::<Vec<_>>();
    let bags = l
        .bots
        .iter()
        .map(|b| b.bag.changes(b.id))
        .collect::<Vec<_>>();
    db.commit_bot_batch(&snapshots, &[], &bags).unwrap();
    let next = w.souls.crystals[&4639].next.unwrap();
    for (i, (id, object)) in rows.into_iter().enumerate() {
        let db_item = db
            .load_items(id)
            .unwrap()
            .into_iter()
            .find(|r| r.id == object)
            .unwrap();
        assert_eq!(db_item.self_id, if i < 2 { next } else { 4639 });
    }
}
