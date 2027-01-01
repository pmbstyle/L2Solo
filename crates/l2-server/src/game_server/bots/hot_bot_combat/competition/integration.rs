use super::*;
use crate::game_server::{
    bots::{
        hunting_spots::HuntingSpots,
        living_world::{BotSpot, Interaction},
    },
    clan::tests::setup_clan_runtime,
    npc_world::NpcCombatState,
};
use l2_bot_travel_core::spot_contest::CompetitionAction as Action;

fn meeting(r: &GameRuntime, s: &mut WorldState) -> (i64, i64, u32, u64) {
    s.sim.manual_now_ms = Some(2000);
    s.sim.config.bot_population.background_party_enabled = true;
    s.sim.config.bot_population.party_max_size = 5;
    s.sim.config.bot_population.pvp_aggression = 0.5;
    let a = fixtures::hunter(r, s, 0, 511);
    let b = fixtures::hunter(r, s, 80, 512);
    let npc = tests::prey(&r.world_data, s);
    let now = s.epoch_now_ms() as u64;
    let mob = s.npc_world.npcs[&npc].template.self_id;
    let l = &mut s.sim.living;
    l.spots = vec![BotSpot {
        habitat: Default::default(),
        key: format!("native_spot_{mob}_0"),
        x: 120000,
        y: 120000,
        z: -3000,
        npc_id: mob,
        npc_name: "prey".into(),
        npc_level: 45.,
        npc_exp: 110.,
        npc_sp: 10.,
        npc_max_hp: 200.,
        spacing: 200.,
    }];
    l.hunt_index = HuntingSpots::build(&l.spots, 78);
    for id in [a, b] {
        let x = &mut l.bots[l.by_id[&id]];
        x.spot_id = l.spots[0].key.clone();
        x.mob_id = mob;
        x.role = if id == a { "healer" } else { "tank" }.into();
        l.bot_visibility
            .pve
            .get_mut(&id)
            .expect("visible bot has PvE state")
            .target_npc_id = Some(npc);
    }
    refresh_claims(&mut l.bot_visibility, &[a, b]);
    // The lower ID reserved first, but the other hunter actually hit.
    accepted(Some(&r.world_data), s, b as u32, npc);
    assert_eq!(owner(s, npc, now).expect("NPC claim in test").owner, b);
    assert!(access::allowed(s, b, npc, now, false));
    assert!(!access::allowed(s, a, npc, now, false));
    assert!(access::allowed(s, a, npc, now, true));
    (a, b, npc, now)
}

fn choose_time(
    w: &LoadedWorldData,
    s: &mut WorldState,
    id: i64,
    peer: i64,
    npc: u32,
    now: u64,
    action: Action,
) -> u64 {
    let d = march::Decision {
        a: march::Team::read(s, id).expect("march team in test"),
        b: march::Team::read(s, peer).expect("march team in test"),
        owner: peer,
        sequence: owner(s, npc, now).expect("NPC claim in test").sequence,
        npc,
        consent: false,
        until: now + REACT_MS,
    };
    (now..now + 5000)
        .find(|&t| {
            let r = runtime::choose(w, s, &d, id, t);
            r.action == action && r.accepted != Some(false)
        })
        .expect("a reproducible vote within this real lease")
}
fn decide(w: &LoadedWorldData, s: &mut WorldState, id: i64, npc: u32, now: u64) -> bool {
    before_attack(
        w,
        s,
        id,
        npc,
        now,
        &mut BotPveBudget::for_tick(),
        &mut vec![],
    )
}

#[test]
fn protest_authorizes_only_that_target_and_admission_creates_the_first_offense() {
    let (_d, r) = setup_clan_runtime("pull-dispute");
    let w = &r.world_data;
    let mut s = r.state.lock().unwrap();
    let (a, b, npc, t) = meeting(&r, &mut s);
    let now = choose_time(w, &mut s, a, b, npc, t, Action::Contest);
    assert!(!decide(w, &mut s, a, npc, now));
    assert!(!decide(w, &mut s, a, npc, now + 1));
    assert!(access::allowed(&s, a, npc, now, false));
    assert_eq!(s.sim.living.work.hot_contests, 1);
    assert_eq!(s.sim.living.work.hot_disputes, 0);

    let next = tests::prey(w, &mut s);
    accepted(Some(w), &mut s, b as u32, next);
    assert!(!access::allowed(&s, a, next, now, false));
    assert!(decide(w, &mut s, a, next, now + 3));
    assert!(tick(&mut s, a, now + 4, &mut vec![]));
    assert_eq!(s.sim.living.work.hot_contests, 1);
    for _ in 0..3 {
        accepted(Some(w), &mut s, a as u32, npc);
    }
    let l = &s.sim.living;
    assert_eq!(l.work.hot_disputes, 1);
    assert_eq!(
        l.bots[l.by_id[&b]].last_interaction(a),
        Some((Interaction::MobContested, t as i64))
    );
    assert!(!l.bots[l.by_id[&b]].recent_attack(a, t as i64));
    // A respawn can reuse both NPC and hunter IDs.
    s.npc_world.hunt_claims.remove(npc);
    accepted(Some(w), &mut s, b as u32, npc);
    assert!(!access::allowed(&s, a, npc, now + 5, false));
}

#[test]
fn a_local_add_breaks_a_pause_even_before_its_first_blow_and_without_a_third_vote() {
    let (_d, r) = setup_clan_runtime("pull-pause");
    let w = &r.world_data;
    let mut s = r.state.lock().unwrap();
    let (a, b, npc, t) = meeting(&r, &mut s);
    let now = choose_time(w, &mut s, a, b, npc, t, Action::Yield);
    assert!(decide(w, &mut s, a, npc, now));
    assert!(tick(&mut s, a, now + 100, &mut vec![]));
    assert_eq!(s.sim.living.bot_visibility.pve[&a].target_npc_id, None);
    assert!(!access::allowed(&s, a, npc, now + 500, true));
    let add = tests::prey(w, &mut s);
    s.npc_world.npcs.get_mut(&add).unwrap().combat = Some(NpcCombatState {
        target_id: a as u32,
        combat_start_at_ms: 5000,
        combat_active_at_ms: 5000,
        swing_end_ms: 7000,
        pending_hit: None,
        unreachable_since_ms: None,
    });
    s.npc_world.register_combat_npc(add);
    mark_incoming(&mut s);
    assert!(!tick(&mut s, a, now + 501, &mut vec![]));
    assert!(access::allowed(&s, a, add, now + 501, false));
    assert!(!access::allowed(&s, a, npc, now + 501, true));
    assert_eq!(s.sim.living.work.hot_yields, 1);
}

#[test]
fn accepted_offer_reuses_leader_and_indexed_recruitment_is_all_or_nothing() {
    let (_d, r) = setup_clan_runtime("pull-union");
    let w = &r.world_data;
    let mut s = r.state.lock().unwrap();
    let (a, b, npc, t) = meeting(&r, &mut s);
    let now = choose_time(w, &mut s, a, b, npc, t, Action::OfferParty);
    assert!(decide(w, &mut s, a, npc, now));
    let l = &s.sim.living;
    assert_eq!(l.hunting_party(a), Some(&[b, a][..]));
    assert_eq!(l.hunting_party(b), l.hunting_party(a));
    assert!(access::allowed(&s, a, npc, now, false));
    assert_eq!(l.work.hot_party_created, 1);
    accepted(Some(w), &mut s, a as u32, npc);
    assert_eq!(s.sim.living.work.hot_disputes, 0);

    let c = fixtures::hunter(&r, &mut s, 30, 513);
    let l = &mut s.sim.living;
    let i = l.by_id[&c];
    l.bots[i].spot_id = l.spots[0].key.clone();
    l.bots[i].mob_id = l.spots[0].npc_id;
    let team = march::Team::read(&s, b).unwrap();
    let l = &mut s.sim.living;
    let now = now as i64;
    assert!(!l.join_at_mob(&[a, b], &[c], 5, now));
    assert!(!l.join_at_mob(&[b, a], &[c], 2, now));
    l.bots[i].extra_stats.insert(
        "partyRequest".into(),
        serde_json::json!({"materialParty":true}),
    );
    assert!(!l.join_at_mob(&[b, a], &[c], 5, now));
    l.bots[i].extra_stats.remove("partyRequest");
    assert!(l.hunting_party(c).is_none());
    assert!(l.join_at_mob(&[c], &[b, a], 5, now));
    assert_eq!(l.hunting_party(c), Some(&[b, a, c][..]));
    assert!(l.same_hunt(c, a));
    assert_eq!(l.work.hot_party_recruited, 1);
    assert!(!team.current(&s));
}

#[test]
fn a_player_party_or_a_paid_cast_must_not_be_interrupted_by_hunting_negotiations() {
    let (_d, r) = setup_clan_runtime("pull-guard");
    let w = &r.world_data;
    let mut s = r.state.lock().unwrap();
    let (a, b, npc, t) = meeting(&r, &mut s);
    s.sim
        .living
        .bot_visibility
        .pve
        .get_mut(&a)
        .unwrap()
        .servitor_cast = true;
    assert!(!decide(w, &mut s, a, npc, t));
    assert!(s.sim.living.bot_visibility.pve[&a].servitor_cast);
    assert!(s.sim.living.bot_visibility.pve[&b].dispute.is_none());
    s.sim
        .parties
        .insert_test_party(111, 0, &[(111, "Player"), (a, "Hunter")]);
    assert!(!access::allowed(&s, a, npc, t, true));
    assert!(s.sim.living.bot_visibility.pve[&a].dispute.is_none());
}

fn provoke(r: &GameRuntime, s: &mut WorldState) -> (i64, i64, u64) {
    use l2_bot_travel_core::spot_contest::{RollPart::*, tendency_roll, tendency_stream};
    let (a, b, npc, t) = meeting(r, s);
    s.sim.config.bot_population.pvp_aggression = 1.;
    let delay = (0..14_000)
        .find(|d| {
            let at = t + d;
            tendency_stream(&format!("mob_competition:{b}:{a}:{npc}:{at}"))() < 0.05
                && tendency_roll(&[
                    Str("mob_competition"),
                    Num(b as f64),
                    Num(a as f64),
                    Num(at as f64),
                ]) < 0.05
        })
        .expect("seed satisfying test roll");
    s.sim.manual_now_ms = Some(2000 + delay);
    assert_eq!(s.epoch_now_ms() as u64, t + delay);
    accepted(Some(&r.world_data), s, a as u32, npc);
    assert_eq!(s.sim.living.work.hot_complaints, 1);
    assert_eq!(s.sim.living.work.rival_fights, 0);
    (b, a, t + delay)
}

#[test]
fn a_visible_brawl_waits_for_a_paid_cast_and_keeps_both_real_bodies() {
    let (_d, r) = setup_clan_runtime("pull-brawl");
    let w = &r.world_data;
    let mut s = r.state.lock().unwrap();
    let (b, a, t) = provoke(&r, &mut s);
    let p = s.sim.living.bot_visibility.pve.get_mut(&a).unwrap();
    p.servitor_cast = true;
    let mut out = vec![];
    provocation::flush(w, &mut s, t, &mut out);
    assert!(s.sim.living.bot_visibility.pve[&a].servitor_cast);
    assert_eq!(s.sim.living.work.rival_warnings, 0);
    s.sim
        .living
        .bot_visibility
        .pve
        .get_mut(&a)
        .unwrap()
        .servitor_cast = false;
    s.sim
        .living
        .bot_visibility
        .pve
        .get_mut(&b)
        .unwrap()
        .next_action_ms = t + 1200;
    provocation::flush(w, &mut s, t + 1, &mut out);
    let l = &s.sim.living;
    assert_eq!(l.work.rival_warnings, 1);
    assert_eq!(l.work.rival_fights, 1);
    for id in [b, a] {
        assert!(l.bot_visibility.is_tracked(id));
        assert_eq!(l.bots[l.by_id[&id]].activity, "pvp");
        assert!(!l.bot_visibility.is_retaliating(id));
        assert!(!l.bot_visibility.pve.contains_key(&id));
        assert!(s.hot_world.get_entity(id as u32).is_some());
    }
    let saved = &l.bots[l.by_id[&b]].extra_stats["nativeEncounter"];
    assert_eq!(saved["principals"], serde_json::json!([b, a]));
    let ready = |id: i64| {
        saved["roster"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id)
            .unwrap()["ready"]
            .as_u64()
            .unwrap()
    };
    assert!(ready(b) >= t + 1200);
    assert!(ready(a) > ready(b));
}

#[test]
fn a_changed_hunt_or_a_real_player_attack_cancels_a_queued_brawl() {
    use crate::game_server::{bots::bot_visibility::threats, clan::tests::spawn_clan_player};
    for player in [false, true] {
        let (_d, r) = setup_clan_runtime("pull-override");
        let w = &r.world_data;
        let mut s = r.state.lock().unwrap();
        let (b, a, t) = provoke(&r, &mut s);
        if player {
            let p = spawn_clan_player(&r, &mut s, 1, "outside", "Outside", 45);
            assert!(s.hot_world.set_position(p as u32, 120020., 120000., -3000.));
            assert!(threats::hit(Some(w), &mut s, b, p, t));
            assert!(s.sim.living.bot_visibility.is_retaliating(b));
        } else {
            let l = &mut s.sim.living;
            let i = l.by_id[&a];
            l.bots[i].party_id = Some("invitation".into());
        }
        provocation::flush(w, &mut s, t + 1, &mut vec![]);
        assert_eq!(s.sim.living.work.rival_fights, 0);
        assert_eq!(s.sim.living.work.rival_warnings, 0);
        assert!(s.sim.living.bot_visibility.pve.contains_key(&a));
    }
}
