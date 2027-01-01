use super::super::fixtures::{CORPSE, hunter};
use super::*;
use crate::game_server::bots::{bot_visibility, hunting_spots, profile};
use crate::game_server::teleport::tests::{setup_runtime, spawn_npc_in_world};

fn summon_owner(r: &GameRuntime, s: &mut WorldState, class_id: u32) -> i64 {
    s.sim.epoch_origin_ms = 0;
    s.sim.manual_now_ms = Some(2_000);
    let owner = hunter(r, s, 0, 182);
    let b = &mut s.sim.living.bots[0];
    b.class_id = class_id;
    b.level = 45;
    b.role = "mage".into();
    let mut kit = b.profile.take().unwrap().kit;
    kit.skills = vec![(1276, 1, false), (1129, 1, false), (1127, 3, false)];
    profile::refresh(b, &r.world_data, kit, &[], true);
    b.hp = b.max_hp;
    b.mp = b.max_mp;
    b.buffs.review = u64::MAX;
    let _ = s.hot_world.set_vitals(
        owner as u32,
        b.hp as f32,
        b.hp as f32,
        b.mp as f32,
        b.mp as f32,
        0.,
        0.,
    );
    let view = bot_visibility::build_bot_view_no_store(b, &r.world_data);
    let vis = &mut s.sim.living.bot_visibility;
    vis.insert_test_view(owner, view);
    owner
}
fn begin(r: &GameRuntime, s: &mut WorldState, owner: i64) -> (u64, u32) {
    let before = s.sim.living.bots[0].mp;
    let w = &r.world_data;
    assert!(tend(w, &r.store, s, 0, 2_000, &mut vec![]));
    assert!(s.sim.living.bots[0].mp < before);
    let paid = s.sim.living.bots[0].mp;
    let now = s.sim.living.bots[0].servitor.as_ref().unwrap().arrives as u64;
    assert!(now > 2000);
    show(w, s, 0, now - 1, now - 1, &mut vec![]);
    assert!(active(s, owner).is_none());
    s.sim.manual_now_ms = Some(now);
    show(w, s, 0, now, now, &mut vec![]);
    let id = active(s, owner).unwrap();
    assert_eq!(s.npc_world.summons[&id].next_item_consume_time_ms, -1);
    assert_eq!(s.sim.living.bots[0].mp, paid);
    assert!(s.sessions.is_empty());
    s.sim
        .living
        .bot_visibility
        .pve
        .get_mut(&owner)
        .unwrap()
        .servitor_cast = false;
    (now, id)
}
fn mob(r: &GameRuntime, s: &mut WorldState) -> u32 {
    let n = r
        .world_data
        .npc_templates
        .values()
        .filter(|t| t.level == 45 && t.exp > 0. && hunting_spots::huntable(t, ""))
        .min_by_key(|n| n.self_id)
        .unwrap();
    spawn_npc_in_world(
        &r.world_data,
        s,
        n.self_id,
        CORPSE.0 + 40,
        CORPSE.1,
        CORPSE.2,
    )
}
#[test]
fn visible_pet_follows_and_returns_with_damage_lifetime_and_attack_lock() {
    let (_dir, r) = setup_runtime();
    let mut s = r.state.lock().unwrap();
    let owner = summon_owner(&r, &mut s, 14);
    let (now, id) = begin(&r, &mut s, owner);
    let w = &r.world_data;
    let paid = s.sim.living.bots[0].mp;
    let live = s.hot_world.get_entity(id).unwrap();
    let hp = live.max_hp * 0.35;
    assert!(
        s.hot_world
            .set_vitals(id, hp, live.max_hp, live.mp, live.max_mp, 0., 0.)
    );
    let _ = s
        .hot_world
        .set_position(owner as u32, live.x + 500., live.y, live.z);
    let left = s.npc_world.summons[&id].time_remaining_ms;
    let later = now + 1500;
    s.sim.manual_now_ms = Some(later);
    s.npc_world.summons.get_mut(&id).unwrap().next_attack_ms = later + 3000;
    summon::tick_summons(w, &r.store, &mut s, later, &mut vec![]);
    assert_ne!(
        s.hot_world.get_entity(id).unwrap().flags & l2_hot_world_core::FLAG_MOVING,
        0
    );
    let durable = s.sim.living.bots[0].servitor.as_ref().unwrap();
    assert!(durable.left < left);
    assert_eq!(durable.hp, hp as f64);
    let retained = durable.left;
    hide(w, &mut s, owner, &mut vec![]);
    assert!(s.hot_world.get_entity(id).is_none());
    assert!(!s.npc_world.npcs.contains_key(&id));
    assert!(s.npc_world.summons.is_empty() && s.npc_world.owner_to_summon.is_empty());
    for _ in 0..2 {
        show(w, &mut s, 0, later, later, &mut vec![]);
    }
    let new = active(&s, owner).unwrap();
    assert_ne!(new, id);
    assert_eq!(s.npc_world.summons.len(), 1);
    assert_eq!(s.npc_world.summons[&new].time_remaining_ms, retained);
    assert_eq!(s.npc_world.summons[&new].next_attack_ms, later + 3000);
    assert_eq!(s.hot_world.get_entity(new).unwrap().hp, hp);
    assert_eq!(s.sim.living.bots[0].mp, paid);
    assert_eq!(s.sim.living.work.servitor_casts, 1);
}
#[test]
fn hate_belongs_to_pet_and_one_kill_to_the_owner() {
    let (_dir, r) = setup_runtime();
    let mut s = r.state.lock().unwrap();
    let owner = summon_owner(&r, &mut s, 14);
    let (now, id) = begin(&r, &mut s, owner);
    let t = mob(&r, &mut s);
    let w = &r.world_data;
    s.sim
        .living
        .bot_visibility
        .pve
        .get_mut(&owner)
        .unwrap()
        .target_npc_id = Some(t);
    let start = now + 5000;
    assert!(engage(&mut s, 0, t, None, start, start, 40.));
    assert_eq!(s.npc_world.summons[&id].attack_target_id, Some(t));
    let old = s.sim.living.bots[0].exp;
    s.sim.manual_now_ms = Some(start);
    summon::tick_summons(w, &r.store, &mut s, start, &mut vec![]);
    assert!(s.npc_world.get_npc_hate(t, id) > 0.);
    assert_eq!(s.npc_world.get_npc_hate(t, owner as u32), 0.);
    assert!(s.npc_world.npc_damage_contrib[&t].contains_key(&(owner as u32)));
    let hp = s.hot_world.get_entity(t).unwrap().hp;
    assert!(s.hot_world.set_vitals(t, 1., hp, 1., 1., 0., 0.));
    let end = start + 6000;
    s.sim.manual_now_ms = Some(end);
    summon::tick_summons(w, &r.store, &mut s, end, &mut vec![]);
    assert!(s.npc_world.npcs[&t].dead);
    assert!(s.sim.living.bots[0].exp > old);
    let paid = s.sim.living.bots[0].exp;
    assert_eq!(s.sim.living.work.hot_npc_kills, 1);
    summon::tick_summons(w, &r.store, &mut s, end + 8000, &mut vec![]);
    assert_eq!(s.sim.living.bots[0].exp, paid);
    assert_eq!(s.sim.living.work.hot_npc_kills, 1);
    assert_eq!(s.npc_world.summons[&id].control_mode, Mode::Follow);
}

#[test]
fn death_during_heal_clears_both_representations_and_never_resurrects() {
    let (_dir, r) = setup_runtime();
    let mut s = r.state.lock().unwrap();
    let owner = summon_owner(&r, &mut s, 14);
    let (now, id) = begin(&r, &mut s, owner);
    let w = &r.world_data;
    let snap = s.hot_world.get_entity(id).unwrap();
    assert!(
        s.hot_world
            .set_vitals(id, 1., snap.max_hp, 1., snap.max_mp, 0., 0.)
    );
    assert!(tend(w, &r.store, &mut s, 0, now + 100, &mut vec![]));
    let death = now + 101;
    let mob = mob(&r, &mut s);
    combat::apply_damage_with_pre_attack(
        w,
        &r.store,
        &mut s,
        mob,
        id,
        1_000_000,
        death,
        false,
        false,
        None,
        &mut vec![],
    );
    assert!(s.sim.living.bots[0].servitor.is_none());
    assert_eq!(s.sim.living.work.servitor_deaths, 1);
    show(w, &mut s, 0, death + 30_000, death + 30_000, &mut vec![]);
    assert!(active(&s, owner).is_none());
}

#[test]
fn buff_between_pulls_keeps_its_expiry_and_will_not_clobber_a_stronger_party_spell() {
    let (_dir, r) = setup_runtime();
    let mut s = r.state.lock().unwrap();
    let owner = summon_owner(&r, &mut s, 14);
    let b = &mut s.sim.living.bots[0];
    let w = &r.world_data;
    let mut kit = b.profile.take().unwrap().kit;
    kit.skills.push((1140, 1, false));
    profile::refresh(b, w, kit, &[], true);
    let spell = b
        .profile
        .as_ref()
        .unwrap()
        .tactics
        .servitors
        .as_ref()
        .unwrap()
        .enchants[0]
        .clone();
    assert_eq!(spell.spell.id, 1140);
    let (now, id) = begin(&r, &mut s, owner);
    let monster = mob(&r, &mut s);
    let pve = s.sim.living.bot_visibility.pve.get_mut(&owner).unwrap();
    pve.empty_scans = 2;
    pve.target_npc_id = Some(monster);
    assert!(!tend(w, &r.store, &mut s, 0, now + 1, &mut vec![]));
    s.sim
        .living
        .bot_visibility
        .pve
        .get_mut(&owner)
        .unwrap()
        .target_npc_id = None;
    let mut stronger = (*spell.effect).clone();
    stronger.id = 1007;
    stronger.key = "party_shield".into();
    stronger.stack_order += 1.;
    stronger.expires_at_ms = Some(now + 600_000);
    assert!(stronger.stack_family.is_some());
    s.npc_world.npc_effects.insert(id, vec![stronger]);
    let before = s.sim.living.bots[0].mp;
    assert!(!tend(w, &r.store, &mut s, 0, now + 2, &mut vec![]));
    assert_eq!(before, s.sim.living.bots[0].mp);
    s.npc_world.npc_effects.remove(&id);
    assert!(tend(w, &r.store, &mut s, 0, now + 3, &mut vec![]));
    let paid = s.sim.living.bots[0].mp;
    assert!(paid < before);
    let cast = &s.sim.living.bots[0].servitor.as_ref().unwrap().enchantments[0];
    let (release, expiry) = (cast.release as u64, cast.until as u64);
    assert!(observe(w, &mut s, owner, id, release - 1, &mut vec![]));
    assert!(!s.npc_world.npc_effects.contains_key(&id));
    assert!(observe(w, &mut s, owner, id, release, &mut vec![]));
    let fx = &s.npc_world.npc_effects[&id][0];
    assert_eq!(fx.expires_at_ms, Some(expiry));
    assert_eq!(fx.id, 1140);
    s.sim.manual_now_ms = Some(release + 10);
    hide(w, &mut s, owner, &mut vec![]);
    let saved = serde_json::to_value(&s.sim.living.bots[0].servitor).unwrap();
    let pet = Life::restore(Some(saved), w, 0, false).unwrap();
    let n = &w.npc_templates[&pet.npc];
    assert!(pet.adjusted(n, release as i64 + 1500).0.p_def > n.p_def);
    s.sim.living.bots[0].servitor = Some(pet);
    show(w, &mut s, 0, release + 2000, release + 2000, &mut vec![]);
    let new = active(&s, owner).unwrap();
    assert_eq!(s.npc_world.npc_effects[&new][0].expires_at_ms, Some(expiry));
    assert_eq!(s.sim.living.bots[0].mp, paid);
    s.npc_world.npc_effects.remove(&new);
    assert!(observe(w, &mut s, owner, new, release + 3000, &mut vec![]));
    assert!(
        s.sim.living.bots[0]
            .servitor
            .as_ref()
            .unwrap()
            .enchantments
            .is_empty()
    );
}
