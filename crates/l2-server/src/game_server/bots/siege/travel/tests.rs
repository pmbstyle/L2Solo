use super::super::tests::{add, company};
use super::*;
use crate::game_server::teleport::tests::{setup_runtime, spawn_npc_in_world};
use l2_bot_travel_core::travel_ways::{GATEKEEPER_TOWNS, town_idx_by_key};

#[test]
fn all_seven_castles_avoid_the_siege_gates_and_replan_when_dion_closes() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    s.sim.living.teleports = rt.world_data.teleports.clone();
    company(&rt, &mut s, 65, 1, &[5]);
    for cid in 1..=7 {
        let mut map = Map::new(campaign(cid).unwrap());
        map.refresh(&s);
        let town = transport::town(cid).unwrap();
        assert!(!map.edges.is_empty());
        assert!(
            !map.edges
                .iter()
                .any(|e| e.from_town == town || e.dest_town.as_deref() == Some(town))
        );
        assert!(map.roads.iter().any(|r| r.key == town));
        let ti = town_idx_by_key("ti_village").unwrap();
        assert!(
            map.from_town(ti, city(ti), &s.sim.living.bots[0]).is_some(),
            "no route to {cid}"
        );
    }
    let mut map = Map::new(campaign(1).unwrap());
    map.refresh(&s);
    let from_dion = |m: &Map| m.edges.iter().any(|e| e.from_town == "dion_town");
    assert!(from_dion(&map));
    let n = s.sim.sieges.iter().position(|c| c.id == 2).unwrap();
    s.sim.sieges[n].active = true;
    map.refresh(&s);
    assert!(!from_dion(&map));
    s.sim.sieges[n].active = false;
    map.refresh(&s);
    assert!(from_dion(&map));
}

#[test]
fn walking_to_roxxy_pays_only_at_the_live_gate_and_continues_on_the_gludin_road() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    s.sim.living.teleports = rt.world_data.teleports.clone();
    let now = s.epoch_now_ms();
    company(&rt, &mut s, 65, 1, &[5]);
    let mut j = Journey::default();
    let mut roads = Roads::default();
    let route = campaign(1).unwrap();
    let (x, y, z) = city(town_idx_by_key("ti_village").unwrap());
    let gate = (x + 350, y, z);
    spawn_npc_in_world(&rt.world_data, &mut s, 7006, gate.0, gate.1, z);
    restart::teleport(&mut s.sim.living, 0, (x, y, z), now);
    let cash = s.sim.living.bots[0].adena;
    let want = j.march(&mut s, 0, route, &mut roads, false, now);
    assert!(matches!(want,Order::Move(p) if p==gate), "{want:?}");
    let Some(Step::Gate(npc, dest)) = j.plan else {
        panic!()
    };
    assert_eq!(npc, 7006);
    let d = gatekeeper_destination(&rt.world_data.teleports, npc, dest).unwrap();
    assert_eq!(s.sim.living.bots[0].adena, cash);
    restart::teleport(&mut s.sim.living, 0, gate, now + 3000);
    s.sim.living.bots[0].adena = d.price - 1;
    j.march(&mut s, 0, route, &mut roads, false, now + 3000);
    assert_eq!(location(&s.sim.living.bots[0]), gate);
    assert_eq!(s.sim.living.bots[0].adena, d.price - 1);
    s.sim.living.bots[0].adena = cash;
    j.march(&mut s, 0, route, &mut roads, false, now + 4000);
    assert_eq!(location(&s.sim.living.bots[0]), (d.loc_x, d.loc_y, d.loc_z));
    assert_eq!(s.sim.living.bots[0].adena, cash - d.price);
    assert!(matches!(
        j.march(&mut s, 0, route, &mut roads, false, now + 5000),
        Order::Move(_)
    ));
    assert!(matches!(j.plan, Some(Step::Road(..))));
    assert_eq!(s.sim.living.bots[0].adena, cash - d.price);
}

#[test]
fn gate_closure_during_approach_cancels_the_purchase() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    s.sim.living.teleports = rt.world_data.teleports.clone();
    let now = s.epoch_now_ms();
    company(&rt, &mut s, 65, 1, &[5]);
    let route = campaign(1).unwrap();
    let npc = GATEKEEPER_TOWNS
        .iter()
        .find(|t| t.1 == "dion_town")
        .unwrap()
        .0;
    let p = city(town_idx_by_key("dion_town").unwrap());
    spawn_npc_in_world(&rt.world_data, &mut s, npc, p.0, p.1, p.2);
    let mut j = Journey {
        plan: Some(Step::Gate(npc, 18)),
        ..Default::default()
    };
    assert!(gatekeeper_destination(&rt.world_data.teleports, npc, 18).unwrap().price > 0);
    let cash = s.sim.living.bots[0].adena;
    restart::teleport(&mut s.sim.living, 0, p, now);
    s.sim.sieges.iter_mut().find(|c| c.id == 2).unwrap().active = true;
    j.march(&mut s, 0, route, &mut Roads::default(), false, now);
    assert_eq!(s.sim.living.bots[0].adena, cash);
    assert_eq!(location(&s.sim.living.bots[0]), p);
    assert!(j.plan.is_none());
}

#[test]
fn interrupted_escape_spends_nothing_and_rally_avoids_piling_up() {
    let (_dir, rt) = setup_runtime();
    let mut s = rt.state.lock().unwrap();
    s.sim.living.teleports = rt.world_data.teleports.clone();
    let now = s.epoch_now_ms();
    company(&rt, &mut s, 65, 2, &[5, 57]);
    let mut roads = Roads::default();
    let route = campaign(1).unwrap();
    let mut j = Journey::default();
    let p = (-90000, 235000, -3450);
    restart::teleport(&mut s.sim.living, 0, p, now);
    add(&mut s.sim.living.bots[0], 736, 1);
    let before = s.sim.living.bots[0].spare(736);
    j.march(&mut s, 0, route, &mut roads, false, now);
    let Some(Step::Escape(_, dest, _)) = j.plan else {
        panic!("no escape")
    };
    j.interrupt();
    j.march(&mut s, 0, route, &mut roads, false, now + 19_000);
    j.march(&mut s, 0, route, &mut roads, false, now + 20_000);
    assert_eq!(s.sim.living.bots[0].spare(736), before);
    assert_eq!(location(&s.sim.living.bots[0]), p);
    j.march(&mut s, 0, route, &mut roads, false, now + 39_000);
    assert_eq!(s.sim.living.bots[0].spare(736), before - 1);
    assert_eq!(location(&s.sim.living.bots[0]), dest);
    for i in 0..2 {
        restart::teleport(&mut s.sim.living, i, p, now + 41_000);
        let mut j = Journey::default();
        j.march(&mut s, i, route, &mut roads, true, now + 41_000);
        let landing = location(&s.sim.living.bots[i]);
        assert!(transport::safe_rally(1, landing));
        assert!(distance(landing, pos(route.camp)) <= 1400.);
    }
    assert!(
        distance(
            location(&s.sim.living.bots[0]),
            location(&s.sim.living.bots[1])
        ) >= 48.
    );
}
