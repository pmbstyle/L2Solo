use super::*;
use crate::game_server::bots::tactics::Area;
const X: i32 = 120000;
const Y: i32 = 120000;
const Z: i32 = -3000;

#[test]
fn burst_shot_splashes_living_neighbours_once_but_never_another_players_mob_or_another_floor() {
    let (_d, rt) = setup_runtime();
    let w = &rt.world_data;
    let mut s = rt.state.lock().unwrap();
    let mut bot = make_bot_with_class(
        w,
        &[],
        &rt.store,
        48,
        "human",
        48,
        Some(64),
        1000,
        78,
        Some(9),
        None,
        None,
    )
    .unwrap();
    let id = bot.id;
    let p = bot.profile.as_ref().unwrap();
    let shot = *p
        .tactics
        .attacks
        .iter()
        .find(|k| k.skill.skill_id == 24)
        .unwrap();
    assert_eq!(shot.conditions.area, Some(Area::Target(150.)));
    let arrow = p.ammo.arrow;
    bot.bag.push(crate::persistence::AddItemSpec {
        self_id: arrow,
        amount: 2,
        slot: 0,
        name: String::new(),
        stackable: true,
        enchant: 0,
    });
    let before = bot.spare(arrow);
    let mp = bot.mp;
    let (slot, focus) = put(w, &mut s, bot);
    let template = s.npc_world.npcs[&focus].template.self_id;
    s.hot_world
        .set_position(focus, (X + 400) as f32, Y as f32, Z as f32);
    s.aoi_grid.upsert(focus, (X + 400) as f64, Y as f64);
    let near = spawn_npc_in_world(w, &mut s, template, X + 460, Y, Z);
    let edge = spawn_npc_in_world(w, &mut s, template, X + 550, Y, Z);
    let above = spawn_npc_in_world(w, &mut s, template, X + 520, Y, Z + 100);
    let distant = spawn_npc_in_world(w, &mut s, template, X + 50, Y, Z);
    let other = spawn_npc_in_world(w, &mut s, template, X + 430, Y, Z);
    let reserved = spawn_npc_in_world(w, &mut s, template, X + 420, Y, Z);
    let snap = s.hot_world.get_entity(id as u32).unwrap();
    begin(
        w,
        &rt.store,
        &mut s,
        slot,
        focus,
        shot,
        &snap,
        1000,
        &mut vec![],
    );
    let cast = s.sim.living.bot_visibility.pve[&id].pending_skill.unwrap();
    // Another player tags the neighbour while the wind-up is in progress.
    s.char_to_conn.insert(42, 1);
    s.npc_world
        .npc_damage_contrib
        .entry(other)
        .or_default()
        .insert(42, (10., 11.));
    s.sim
        .living
        .bot_visibility
        .npc_claims
        .insert(reserved, 900000006);
    for _ in 0..2 {
        land(
            w,
            &rt.store,
            &mut s,
            id,
            id as u32,
            cast,
            64,
            cast.land_at_ms,
            cast.land_at_ms,
            &mut vec![],
        );
    }
    assert_eq!(s.sim.living.work.area_casts, 1);
    assert_eq!(s.sim.living.work.area_targets, 3);
    assert_eq!(s.sim.living.work.hot_spells, 1);
    assert_eq!(s.sim.living.work.hot_npc_kills, 3);
    assert_eq!(s.sim.living.work.arrows_used, 1);
    assert_eq!(s.sim.living.bots[slot].spare(arrow), before - 1);
    assert!((mp - s.sim.living.bots[slot].mp - shot.skill.mp_cost).abs() < 0.001);
    for killed in [focus, near, edge] {
        assert!(s.npc_world.npcs[&killed].dead);
    }
    for live in [above, distant, other, reserved] {
        let v = s.hot_world.get_entity(live).unwrap();
        assert_eq!(v.hp, v.max_hp);
    }
}

#[test]
fn cone_is_120_degrees_and_aura_is_omnidirectional_from_the_actor() {
    let (_d, rt) = setup_runtime();
    let w = &rt.world_data;
    let mut s = rt.state.lock().unwrap();
    let b = make_bot_with_class(
        w,
        &[],
        &rt.store,
        100,
        "human",
        100,
        Some(64),
        1000,
        78,
        Some(2),
        None,
        None,
    )
    .unwrap();
    let id = b.id;
    let cone = *b
        .profile
        .as_ref()
        .unwrap()
        .tactics
        .attacks
        .iter()
        .find(|k| k.skill.skill_id == 9)
        .unwrap();
    let area = cone.conditions.area.unwrap();
    assert_eq!(area, Area::Front(200.));
    let (slot, target) = put(w, &mut s, b);
    let template = s.npc_world.npcs[&target].template.self_id;
    let a = spawn_npc_in_world(w, &mut s, template, X + 100, Y + 120, Z);
    let b = spawn_npc_in_world(w, &mut s, template, X + 25, Y + 120, Z);
    let c = spawn_npc_in_world(w, &mut s, template, X - 90, Y, Z);
    spawn_npc_in_world(w, &mut s, template, X + 210, Y, Z);
    let actor = s.hot_world.get_entity(id as u32).unwrap();
    let victim = s.hot_world.get_entity(target).unwrap();
    let list =
        |s: &mut WorldState, t| super::super::area::victims(w, s, &actor, &victim, t, false, 1500);
    assert_eq!(list(&mut s, area), vec![target as i32, a as i32]);
    assert_eq!(
        list(&mut s, Area::Aura(200.)),
        vec![target as i32, a as i32, b as i32, c as i32]
    );
    s.sim.living.bot_visibility.set_tracked_head(id, 32768);
    assert!(list(&mut s, area).is_empty());
    s.sim.living.bot_visibility.set_tracked_head(id, 0);
    let prep = **s.sim.living.bots[slot]
        .profile
        .as_ref()
        .unwrap()
        .tactics
        .focus
        .as_ref()
        .unwrap();
    let mut now = 1500;
    for attack in [prep, cone] {
        let from = s.hot_world.get_entity(id as u32).unwrap();
        begin(
            w,
            &rt.store,
            &mut s,
            slot,
            target,
            attack,
            &from,
            now,
            &mut vec![],
        );
        let cast = s.sim.living.bot_visibility.pve[&id].pending_skill.unwrap();
        now = cast.land_at_ms;
        land(
            w,
            &rt.store,
            &mut s,
            id,
            id as u32,
            cast,
            64,
            now,
            now,
            &mut vec![],
        );
    }
    assert_eq!(s.sim.living.work.charge_spenders, 1);
    assert_eq!(s.sim.living.work.area_targets, 2);
    assert!(s.sim.living.bots[slot].buffs.charges.empty());
}
