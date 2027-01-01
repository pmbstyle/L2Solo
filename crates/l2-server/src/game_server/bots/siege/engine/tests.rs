use super::super::tests::{add, assemble, company, shift};
use super::*;
use crate::game_server::{GameRuntime, teleport::tests::setup_runtime};

fn bind(w: &GameRuntime, s: &mut WorldState) -> (i64, usize, u32, Point, Station) {
    let now = s.epoch_now_ms();
    let clan = company(w, s, 70, 4, &[5, 57, 57, 16]);
    for b in &mut s.sim.living.bots[1..3] {
        add(b, 1459, 300);
        add(b, 2131, 70);
    }
    assemble(w, s, clan, now);
    let mut director = std::mem::take(&mut s.sim.living.siege);
    let a = &mut director.armies[0];
    a.departed = true;
    let gate = &a.route.approaches[0];
    let target = goals::door(s, gate.door).unwrap().object_id;
    let post = Station {
        strike: goals::pos(gate.strike.unwrap()),
        bridge: gate.bridge_entry.map(goals::pos),
    };
    let at = goals::pos(gate.golem_deploy.unwrap());
    let crew = Crew::scan(&w.world_data, s, a, now);
    let id = crew
        .controller
        .expect("a qualified engineer with enough MP");
    let idx = s.sim.living.by_id[&id];
    assert!(idx == 1 || idx == 2);
    crew.review(s, a, now);
    assert!(a.march.machine);
    let m = a.members.iter_mut().find(|m| m.id == id).unwrap();
    m.gathered = true;
    shift(s, id, at);
    m.action = fight::Action::Engine(target, post);
    s.sim.living.siege = director;
    s.sim.living.bot_visibility.pve.entry(id).or_default();
    assert!(weapons::may_target(s, id as u32, target));
    (id, idx, target, at, post)
}

fn act(rt: &GameRuntime, s: &mut WorldState, idx: usize, wall: u64) {
    s.sim.manual_now_ms = Some(wall);
    let now = s.epoch_now_ms() as u64;
    assert!(skills::act(
        &rt.world_data,
        &rt.store,
        s,
        idx,
        now,
        &mut vec![]
    ));
}

#[test]
fn one_engineer_casts_pays_once_crosses_the_bridge_and_loses_his_machine_when_fuel_runs_out() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    s.sim.manual_now_ms = Some(10000);
    let (id, idx, target, _, post) = bind(&rt, &mut s);
    let initial_mp = s.sim.living.bots[idx].mp;
    let stock = |s: &WorldState, item| s.sim.living.bots[idx].spare(item);
    let (crystals, fuel) = (stock(&s, 1459), stock(&s, 2131));
    let hp = s.npc_world.siege_runtime.doors[&target].hp;
    act(&rt, &mut s, idx, 12000);
    let cast = s
        .sim
        .living
        .siege
        .member(id)
        .unwrap()
        .cast
        .expect("started");
    assert_eq!(cast.skill, 13);
    assert!((initial_mp - s.sim.living.bots[idx].mp - 530.).abs() < 0.01);
    act(&rt, &mut s, idx, 311999);
    assert_eq!(stock(&s, 1459), crystals);
    assert!(s.npc_world.active_summon_for_owner(id).is_none());
    let crew = Crew::scan(
        &rt.world_data,
        &s,
        &s.sim.living.siege.armies[0],
        s.epoch_now_ms(),
    );
    assert_eq!(crew.controller, Some(id));
    act(&rt, &mut s, idx, 312000);
    let pet = s.npc_world.active_summon_for_owner(id).unwrap();
    assert_eq!(stock(&s, 1459), crystals - 300);
    assert_eq!(stock(&s, 2131), fuel);
    assert!(!s.npc_world.summons[&pet].bot_servitor);
    let mut hit = None;
    for sec in 1..=116 {
        let t = 312000 + sec * 1000;
        s.sim.manual_now_ms = Some(t);
        s.hot_world.step_movement(1., false);
        summon::tick_summons(&rt.world_data, &rt.store, &mut s, t, &mut vec![]);
        if sec < 115 {
            act(&rt, &mut s, idx, t);
        }
        if hit.is_none() && s.npc_world.siege_runtime.doors[&target].hp < hp {
            let p = s.hot_world.get_entity(pet).unwrap();
            assert!(distance((p.x as i32, p.y as i32, p.z as i32), post.strike) <= 60.);
            hit = Some(sec);
        }
        if sec == 57 {
            assert_eq!(stock(&s, 2131), fuel);
        }
        if sec == 58 {
            assert_eq!(stock(&s, 2131), fuel - 70);
        }
    }
    assert!(
        matches!(hit, Some(40..=55)),
        "travel plus 4.8s swing: {hit:?}"
    );
    assert!(s.npc_world.active_summon_for_owner(id).is_none());
    assert!(s.hot_world.get_entity(pet).is_none());
    assert_eq!(stock(&s, 1459), crystals - 300);
}

#[test]
fn moved_maker_never_spends_the_stack_and_an_eight_minute_stall_replans_for_melee() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    s.sim.manual_now_ms = Some(10000);
    let (id, idx, _, at, _) = bind(&rt, &mut s);
    let crystals = s.sim.living.bots[idx].spare(1459);
    act(&rt, &mut s, idx, 12000);
    assert!(s.sim.living.siege.member(id).unwrap().cast.is_some());
    shift(&mut s, id, (at.0 + 60, at.1, at.2));
    act(&rt, &mut s, idx, 13000);
    assert!(s.sim.living.siege.member(id).unwrap().cast.is_none());
    assert_eq!(s.sim.living.bots[idx].spare(1459), crystals);
    assert!(s.npc_world.active_summon_for_owner(id).is_none());
    let now = s.epoch_now_ms();
    let mut d = std::mem::take(&mut s.sim.living.siege);
    let a = &mut d.armies[0];
    let crew = Crew::scan(&rt.world_data, &s, a, now);
    crew.review(&mut s, a, now + 470000);
    assert!(a.march.machine);
    crew.review(&mut s, a, now + 480000);
    assert!(!a.march.machine);
    assert_eq!(a.march.front, 0);
    assert!(!a.breach.withdraw);
}
