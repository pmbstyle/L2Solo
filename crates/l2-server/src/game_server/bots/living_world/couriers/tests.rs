use super::*;
use crate::game_server::{
    GameRuntime,
    alliance::tests::command,
    bots::{self, aid, hot_bot_combat},
    clan::tests::{setup_clan_runtime, spawn_clan_player},
    teleport::tests::spawn_npc_in_world,
};

const X: i32 = 102250;
const Y: i32 = 103300;
const Z: i32 = -3500;

struct Team {
    leader: i64,
    clan: i64,
    ids: [i64; 3],
    now: i64,
}
fn team(rt: &GameRuntime, s: &mut WorldState) -> Team {
    let w = &rt.world_data;
    let db = &rt.store;
    let now = s.epoch_now_ms();
    let leader = spawn_clan_player(rt, s, 1, "lord", "Kaiser", 64);
    let clan = {
        let mut st = db.lock().unwrap();
        let clan = st.create_clan("Banner", leader).unwrap().id;
        st.set_clan_level(clan, 3).unwrap();
        clan
    };
    s.sim.config.bot_population.enabled = true;
    s.sim.living.initialized = true;
    s.sessions
        .get_mut(&1)
        .unwrap()
        .actor
        .as_mut()
        .unwrap()
        .clan_id = clan;
    s.hot_world
        .set_position(leader as u32, X as f32, Y as f32, Z as f32);
    s.aoi_grid.upsert(leader as u32, X.into(), Y.into());
    for npc in [7756, 7759, 7757, 7758] {
        spawn_npc_in_world(w, s, npc, X + 30, Y, Z);
    }
    let ids = [101, 102, 103].map(|n| {
        let mut b = make_bot_with_class(
            w,
            &[],
            db,
            n,
            "human",
            n,
            Some(68),
            now,
            78,
            Some(2),
            None,
            None,
        )
        .unwrap();
        b.activity = "hunting".into();
        b.phase = "cold".into();
        b.hp = b.max_hp;
        b.mp = b.max_mp;
        b.party_id = None;
        b.route.clear();
        b.clan_id = clan;
        b.adena = 50_000;
        (b.loc_x, b.loc_y, b.loc_z) = (X, Y, Z);
        (b.spot_x, b.spot_y, b.spot_z) = (X + 3000, Y, Z);
        let id = b.id;
        assert!(db.lock().unwrap().add_clan_member(id, clan, 0).unwrap());
        s.sim.living.add_bot(b);
        id
    });
    s.sim.living.save_on_close(w, db, now);
    let party =
        s.sim
            .parties
            .insert_test_party(leader, 0, &[(leader, "Kaiser"), (ids[1], "Friend")]);
    s.sessions.get_mut(&1).unwrap().party_id = Some(party);
    bots::activate_party_companion(&mut s.sim.living, ids[1], now);
    command(rt, s, 1, 7756, "accept");
    for (i, id) in ids.iter().enumerate() {
        command(rt, s, 1, 7759, &format!("assign_{i}_{id}"))
    }
    command(rt, s, 1, 7759, &format!("choose_blood_{}", ids[0]));
    command(rt, s, 1, 7759, "ritual");
    assert_eq!(s.sim.alliance.trials[&clan].stage, Stage::Loyalty);
    assert!(s.sim.living.bots.iter().all(|b| b.dispatched()));
    bot_visibility::sync_visible_bots(w, db, s, now as u64, 2500., &mut vec![]);
    Team {
        leader,
        clan,
        ids,
        now,
    }
}

impl Team {
    fn step(&mut self, rt: &GameRuntime, s: &mut WorldState) {
        self.now += 1000;
        tick(
            &rt.world_data,
            &rt.store,
            s,
            self.clan,
            self.now,
            &mut vec![],
        );
        bot_visibility::sync_visible_bots(
            &rt.world_data,
            &rt.store,
            s,
            self.now as u64,
            2500.,
            &mut vec![],
        );
    }
    fn gather(&mut self, rt: &GameRuntime, s: &mut WorldState) {
        self.step(rt, s);
        assert!(s.sim.alliance.trials[&self.clan].all_pledged());
        let w = &rt.world_data;
        self.now += 90_000;
        s.sim.living.restart_due(w, self.now, 78);
        assert!(
            s.sim
                .living
                .bots
                .iter()
                .all(|b| b.dead && b.awaiting_altar_revive() && b.spare(3837) == 1)
        );
        for &id in &self.ids {
            let b = &mut s.sim.living.bots[s.sim.living.by_id[&id]];
            assert!(b.can_revive(self.now));
            b.respawn_at_ms = 0;
            assert!(aid::corpse_in_range(s, self.leader as u32, id as u32, 600.));
            assert!(revival::revive(
                w,
                s,
                self.leader as u32,
                id as u32,
                50.,
                &mut vec![]
            ));
            assert!(!revival::revive(
                w,
                s,
                self.leader as u32,
                id as u32,
                50.,
                &mut vec![]
            ));
        }
        s.sim.living.save_on_close(w, &rt.store, self.now);
        self.step(rt, s);
        assert!(
            s.sim.alliance.trials[&self.clan]
                .members
                .iter()
                .all(|m| m.loyalty_delivered)
        );
        assert_eq!(s.sim.living.bots[1].activity, "party_companion");
        assert!(s.sim.living.bots.iter().all(|b| b.spare(3837) == 0));
        command(rt, s, 1, 7759, "poison");
        assert_eq!(s.sim.alliance.trials[&self.clan].stage, Stage::Gathering);
    }
}

#[test]
fn three_assigned_bots_sacrifice_revive_and_deliver_their_own_drops_and_blood() {
    let (_temp, rt) = setup_clan_runtime("alliance-couriers");
    let mut s = rt.state.lock().unwrap();
    let mut team = team(&rt, &mut s);
    let clan = team.clan;
    let w = &rt.world_data;
    team.gather(&rt, &mut s);
    s.npc_world.rng = l2_hot_combat_core::CombatRng::new(501);
    for _ in 0..70 {
        for (i, h) in ALLIANCE_HERBS.iter().enumerate() {
            if s.sim.alliance.trials[&clan].members[i].herb {
                continue;
            }
            let id = team.ids[i];
            let object = spawn_npc_in_world(w, &mut s, h.npc_id, X + 40, Y, Z);
            team.step(&rt, &mut s);
            let b = &s.sim.living.bots[i];
            assert_eq!(
                objective(&s, b, team.now),
                Some(object),
                "herb {i} {:?}",
                b.courier
            );
            assert!(bots::test_hit(
                w,
                &rt.store,
                &mut s,
                id,
                object,
                i32::MAX,
                false,
                team.now as u64,
                team.now as u64,
                &mut vec![]
            ));
            assert!(!bots::test_hit(
                w,
                &rt.store,
                &mut s,
                id,
                object,
                i32::MAX,
                false,
                team.now as u64,
                team.now as u64,
                &mut vec![]
            ));
            team.step(&rt, &mut s);
        }
        if s.sim.alliance.trials[&clan].members.iter().all(|m| m.herb) {
            break;
        }
    }
    assert!(s.sim.alliance.trials[&clan].members.iter().all(|m| m.herb));
    s.sim.living.save_on_close(w, &rt.store, team.now);
    let mut config = s.sim.config.clone();
    config.clan_simulation.enabled = false;
    config.sieges.enabled = false;
    config.bot_population.max_playing_population = 3;
    s.sim.living.wave = None;
    let players = [(team.leader, X.into(), Y.into())];
    for _ in 0..76 {
        s.sim.living.tick(w, &config, &rt.store, team.now, &players);
        team.step(&rt, &mut s);
        if s.sim.alliance.trials[&clan]
            .members
            .iter()
            .all(|m| m.done())
        {
            break;
        }
        if let Some(object) = objective(&s, &s.sim.living.bots[0], team.now) {
            assert!(chest_target(&s, &s.sim.living.bots[0], object, team.now));
            assert!(!hot_bot_combat::is_huntable_mob(
                w,
                &s,
                team.ids[2] as u32,
                object,
                team.now as u64
            ));
            assert!(hot_bot_combat::is_huntable_mob(
                w,
                &s,
                team.ids[0] as u32,
                object,
                team.now as u64
            ));
        }
        // Let the live combat loop approach and attack. No injected hits,
        // knowledge of winning chest types, or respawn between attempts.
        for pulse in 0..10 {
            let at = (team.now + pulse * 100) as u64;
            hot_bot_combat::tick_bot_pve_combat(w, &rt.store, &mut s, at, at, &mut vec![]);
        }
    }
    let q = &s.sim.alliance.trials[&clan];
    assert!(
        q.members.iter().all(|m| m.done()) && q.blood_obtained,
        "{q:?} {:?} {} {:?}",
        s.sim.living.bots[0].courier,
        s.sim.living.bots[0].activity,
        s.sim.living.bots[0].errand
    );
    assert_eq!(q.chest_attempts, 1);
    assert!(s.sim.alliance.chests.is_empty());
    command(&rt, &mut s, 1, 7759, "cure");
    assert_eq!(s.sim.alliance.trials[&clan].stage, Stage::Cured);
    assert!(
        s.sim
            .living
            .bots
            .iter()
            .all(|b| b.courier.is_none() && b.spare(3835) == 0)
    );
    assert_eq!(s.sim.living.bots[1].activity, "party_companion");
    assert_eq!(s.sim.living.bots[0].activity, "traveling");
}

#[test]
fn leader_disconnect_pauses_the_altar_and_abort_releases_all_three_corpses() {
    let (_temp, rt) = setup_clan_runtime("alliance-abort");
    let mut s = rt.state.lock().unwrap();
    let mut t = team(&rt, &mut s);
    s.char_to_conn.remove(&t.leader);
    t.step(&rt, &mut s);
    assert!(
        s.sim
            .living
            .bots
            .iter()
            .all(|b| !b.dead && b.errand.is_none())
    );
    s.char_to_conn.insert(t.leader, 1);
    t.step(&rt, &mut s);
    assert!(s.sim.living.bots.iter().all(|b| b.dead));
    command(&rt, &mut s, 1, 7759, "fail");
    s.sim
        .living
        .restart_due(&rt.world_data, t.now + 120_000, 78);
    assert!(
        s.sim
            .living
            .bots
            .iter()
            .all(|b| !b.dead && b.courier.is_none() && b.spare(3837) == 0)
    );
}

#[test]
fn companion_spends_mana_on_a_poisoned_leader_at_eighty_percent_and_recovers_between_casts() {
    let (_temp, rt) = setup_clan_runtime("alliance-healer");
    let mut s = rt.state.lock().unwrap();
    let mut t = team(&rt, &mut s);
    t.gather(&rt, &mut s);
    let w = &rt.world_data;
    let mut healer = make_bot_with_class(
        w,
        &[],
        &rt.store,
        120,
        "human",
        120,
        Some(68),
        t.now,
        78,
        Some(16),
        None,
        None,
    )
    .unwrap();
    healer.phase = "hot".into();
    healer.activity = "party_companion".into();
    healer.merchant_title = None;
    healer.hp = healer.max_hp;
    healer.mp = healer.max_mp * 0.6;
    let mana = healer.mp;
    let id = healer.id;
    (healer.loc_x, healer.loc_y, healer.loc_z) = (X + 60, Y, Z);
    s.sim.living.add_bot(healer);
    let i = s.sim.living.by_id[&id];
    s.sim.parties = Default::default();
    let party =
        s.sim
            .parties
            .insert_test_party(t.leader, 0, &[(t.leader, "Kaiser"), (id, "Healer")]);
    s.sessions.get_mut(&1).unwrap().party_id = Some(party);
    let mut out = Vec::new();
    let leader = t.leader as u32;
    bot_visibility::sync_visible_bots(w, &rt.store, &mut s, t.now as u64, 2500., &mut out);
    s.hot_world
        .set_vitals(leader, 160., 200., 80., 100., 50., 50.);
    let drive = |s: &mut WorldState, ms: i64| {
        let at = (t.now + ms) as u64;
        hot_bot_combat::tick_bot_pve_combat(w, &rt.store, s, at, at, &mut vec![]);
    };
    drive(&mut s, 0);
    let b = &s.sim.living.bots[i];
    assert!(
        s.sim.living.bot_visibility.pve[&id].protecting_leader(),
        "{}",
        b.role
    );
    assert!(b.mp < mana, "did not pay for the heal");
    assert_eq!(s.hot_world.get_entity(leader).unwrap().hp, 160.);
    let paid = b.mp;
    let mut landed = None;
    let mut sat = None;
    let mut gained = None;
    for step in 1..=40 {
        let at = step * 250;
        drive(&mut s, at);
        let snap = s.hot_world.get_entity(id as u32).unwrap();
        if s.hot_world.get_entity(leader).unwrap().hp > 160. {
            landed.get_or_insert(at);
        }
        if snap.flags & l2_hot_world_core::FLAG_SEATED != 0 {
            sat.get_or_insert(at);
        }
        if s.sim.living.bots[i].mp > paid {
            gained = Some(at);
            break;
        }
    }
    let (heal, sit, regen) = (landed.unwrap(), sat.unwrap(), gained.unwrap());
    assert!(heal < sit && sit < regen);
    assert_eq!(s.sim.living.work.hot_heals, 1);
    command(&rt, &mut s, 1, 7759, "fail");
    drive(&mut s, regen + 100);
    assert!(!s.sim.living.bot_visibility.pve[&id].protecting_leader());
    assert_eq!(
        s.hot_world.get_entity(id as u32).unwrap().flags & l2_hot_world_core::FLAG_SEATED,
        0
    );
}

#[test]
fn a_courier_restarts_in_town_with_the_same_herb_and_resumes_only_after_the_delay() {
    let (_tmp, rt) = setup_clan_runtime("alliance-courier-restart");
    let mut s = rt.state.lock().unwrap();
    let mut t = team(&rt, &mut s);
    t.gather(&rt, &mut s);
    let w = &rt.world_data;
    let who = t.ids[0];
    let dest = l2_world_data::restart::respawn_coords(X, Y, Some(Z));
    assert!(action::submit(
        w,
        &rt.store,
        &mut s,
        0,
        Action::Kill {
            npc: ALLIANCE_HERBS[0].npc_id,
            roll: 0.01
        },
        t.now,
        t.now,
        &mut vec![]
    ));
    assert_eq!(s.sim.living.bots[0].spare(3833), 1);
    let enemy = spawn_npc_in_world(w, &mut s, 685, X + 20, Y, Z);
    let hp = s.sim.living.bots[0].hp as i32;
    assert!(
        bots::apply_damage_to_bot(
            &mut s,
            enemy,
            who as u32,
            i32::MAX,
            t.now as u64,
            &mut vec![],
            Some((w, &rt.store)),
            None
        ) >= hp
    );
    assert!(s.sim.living.bots[0].dead);
    t.step(&rt, &mut s);
    let b = &s.sim.living.bots[0];
    assert!(!b.dead && b.errand.is_none());
    assert_eq!(
        (b.loc_x, b.loc_y, b.loc_z),
        (dest.loc_x, dest.loc_y, dest.loc_z)
    );
    assert_eq!(b.courier.as_ref().unwrap().duty, Duty::StartChests);
    assert_eq!(b.spare(3833), 1);
    t.step(&rt, &mut s);
    assert!(s.sim.living.bots[0].errand.is_none());
    t.step(&rt, &mut s);
    assert_eq!(s.sim.living.bots[0].activity, "traveling");
    assert_eq!(s.sim.living.bots[0].spare(3833), 1);
}
