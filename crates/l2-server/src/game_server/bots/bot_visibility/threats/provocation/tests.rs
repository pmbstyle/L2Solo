use super::*;
use crate::game_server::{
    bots::{
        companions::dialogue::tests::{gear::party, gifts::setup},
        living_world::Interaction,
    },
    clan::tests::setup_clan_runtime,
};
use policy::{FeelingRaw, PersonaTraits, RelationAssess};

const REFERENCE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/bot-encounters.json"
));

#[test]
fn grievances_wars_karma_and_seeded_player_meetings_match_js() {
    let data: serde_json::Value = serde_json::from_str(REFERENCE).unwrap();
    let traits = PersonaTraits {
        assertiveness: 0.75,
        caution: 0.3,
        empathy: 0.4,
        resilience: 0.45,
        ..Default::default()
    };
    let mut yes = 0;
    let rows = data["meetings"].as_array().unwrap();
    assert_eq!(rows.len(), 126);
    type Row = (
        [f64; 4],
        (f64, f64, bool, bool),
        f64,
        f64,
        String,
        Vec<Option<(String, f64)>>,
    );
    for row in rows {
        let (
            [trust, hostility, affinity, fear],
            (own, target, flag, war),
            aggression,
            chance,
            reason,
            rolls,
        ): Row = serde_json::from_value(row.clone()).unwrap();
        let f = Some(FeelingRaw {
            trust,
            hostility,
            affinity,
            fear,
        });
        let rel = RelationAssess {
            ready: true,
            personal: f,
            effective: f,
            war_mutual: war,
            ..Default::default()
        };
        let d = policy::evaluate_revenge(&rel, &traits, own, target, flag, war, aggression);
        assert_eq!(d.reason, reason, "{row}");
        assert!((d.chance - chance).abs() < 1e-12, "{row}");
        assert_eq!(rolls.len(), 12);
        for (stay, expected) in rolls.into_iter().enumerate() {
            let met = policy::enemy_met_player(
                2000001.,
                2000002.,
                stay as f64,
                d.chance,
                d.reason,
                policy::tendency_roll,
            );
            assert_eq!(met.is_some(), expected.is_some(), "{row} stay {stay}");
            if let Some((kind, roll)) = expected {
                let hit = met.unwrap();
                assert_eq!(hit.reason, kind);
                assert!((hit.roll - roll).abs() < 1e-12);
                yes += 1;
            }
        }
    }
    assert_eq!(yes, 286);
}

#[test]
fn warnings_match_js_for_nearby_speakers_global_bursts_and_cooldowns() {
    let data: serde_json::Value = serde_json::from_str(REFERENCE).unwrap();
    let rows = data["budget"].as_array().unwrap();
    let mut budget = meeting::Budget::default();
    assert_eq!(rows.len(), 180);
    for v in rows {
        let (id, x, y, ts, sent): (i64, f64, f64, i64, bool) =
            serde_json::from_value(v.clone()).unwrap();
        assert_eq!(budget.reserve(id, x, y, ts), sent, "{v}");
    }
}

#[test]
fn meeting_is_judged_only_once_per_stay_with_a_hard_bound() {
    let mut stay = meeting::Seen::default();
    for i in 1..=32 {
        assert!(stay.judge(0, i));
        assert!(!stay.judge(0, i));
    }
    assert!(!stay.judge(0, 33));
    assert!(stay.judge(1, 32));
    assert!(stay.judge(1, 33));
    assert!(!stay.judge(1, 32));
}

fn field(rt: &GameRuntime, s: &mut WorldState) -> (i64, i64, u64) {
    let (id, to, _) = setup(rt, s);
    s.sim.epoch_origin_ms = 100_000;
    s.sim.config.bot_population.pvp_aggression = 1.;
    let i = s.sim.living.by_id[&id];
    let b = &mut s.sim.living.bots[i];
    b.activity = "hunting".into();
    b.party_id = None;
    b.clan_id = 0;
    b.karma = 0;
    b.dead = false;
    b.phase = "hot".into();
    s.sessions.get_mut(&1).unwrap().known_bots.insert(id);
    assert!(s.hot_world.set_position(id as u32, 44000., 99800., -2100.));
    assert!(s.hot_world.set_position(to as u32, 44030., 99800., -2100.));
    let now = s.epoch_now_ms() as u64;
    (id, to, now)
}
fn grudge(s: &mut WorldState, id: i64, to: i64, at: u64) {
    let i = s.sim.living.by_id[&id];
    let b = &mut s.sim.living.bots[i];
    for delta in 1..=4 {
        assert!(b.remember(to, Interaction::Killed, true, at as i64 - 5 + delta));
    }
    assert_eq!(meeting::assess(s, id, to, at).unwrap().chance, 1.);
}

#[test]
fn a_known_grievance_requires_a_visible_warning_and_allows_one_enemy_only() {
    let (_tmp, rt) = setup_clan_runtime("player-seen-warning");
    let mut s = rt.state.lock().unwrap();
    let (id, to, now) = field(&rt, &mut s);
    let w = &rt.world_data;
    grudge(&mut s, id, to, now);
    assert!(available(&s, id, now));
    seen(&mut s, id, to);
    assert_eq!(state(&s).waiting.len(), 1);
    assert!(!s.sim.living.bot_visibility.is_retaliating(id));
    let mut out = vec![];
    flush(w, &mut s, now, &mut out);
    assert_eq!(s.sim.living.work.pvp_warnings, 1);
    assert!(!out.is_empty());
    assert_eq!(s.sim.living.work.pvp_challenges, 1);
    assert!(!s.sim.living.bot_visibility.defense.members[&id].contains(to, now));
    assert_eq!(select(Some(w), &mut s, id, now, 10, to), Some(to));
    assert!(can_release(Some(w), &s, id, to, now, 10));
    assert!(!can_release(Some(w), &s, id, to + 1, now, 10));
    assert_eq!(s.sim.living.work.pvp_assists, 0);
    assert!(s.hot_world.set_position(to as u32, 83400., 147943., -3404.));
    assert!(!can_release(Some(w), &s, id, to, now + 10, 20));
    assert_eq!(select(Some(w), &mut s, id, now + 10, 20, to), None);
    assert!(!s.sim.living.bot_visibility.is_retaliating(id));
    assert!(s.hot_world.set_position(to as u32, 44030., 99800., -2100.));
    seen(&mut s, id, to);
    assert!(
        state(&s).waiting.is_empty(),
        "entering view twice cannot roll again"
    );
}

#[test]
fn no_roll_on_reentry_even_if_the_player_has_since_created_a_grievance() {
    let (_tmp, rt) = setup_clan_runtime("player-seen-once");
    let mut s = rt.state.lock().unwrap();
    let (id, to, at) = field(&rt, &mut s);
    seen(&mut s, id, to);
    grudge(&mut s, id, to, at);
    seen(&mut s, id, to);
    assert!(state(&s).waiting.is_empty());
    assert_eq!(s.sim.living.work.pvp_notices, 0);
}

#[test]
fn a_pending_warning_stays_silent_on_a_real_hit_or_a_change_of_side() {
    for joins in [true, false] {
        let (_tmp, rt) = setup_clan_runtime("player-seen-silence");
        let mut s = rt.state.lock().unwrap();
        let (id, to, at) = field(&rt, &mut s);
        grudge(&mut s, id, to, at);
        assert!(update(&mut s).budget.reserve(id + 10, 44000., 99800., 0));
        seen(&mut s, id, to);
        let mut out = vec![];
        flush(&rt.world_data, &mut s, at, &mut out);
        assert!(out.is_empty());
        assert_eq!(state(&s).waiting.len(), 1);
        assert!(!s.sim.living.bot_visibility.is_retaliating(id));
        if joins {
            party(&mut s, id, to);
        } else {
            assert!(hit(None, &mut s, id, to, at + 10));
        }
        flush(&rt.world_data, &mut s, at + 30, &mut out);
        assert!(state(&s).waiting.is_empty());
        assert_eq!(s.sim.living.work.pvp_warnings, 0);
        assert!(state(&s).grants.is_empty());
    }
}

#[test]
fn expiry_or_joining_a_player_revokes_a_first_strike() {
    let (_tmp, rt) = setup_clan_runtime("player-seen-revoke");
    let mut s = rt.state.lock().unwrap();
    let (id, to, at) = field(&rt, &mut s);
    grudge(&mut s, id, to, at);
    seen(&mut s, id, to);
    let mut out = vec![];
    flush(&rt.world_data, &mut s, at, &mut out);
    assert!(can_release(Some(&rt.world_data), &s, id, to, at + 20, 20));
    assert!(!can_release(
        Some(&rt.world_data),
        &s,
        id,
        to,
        at + WINDOW,
        20
    ));
    party(&mut s, id, to);
    assert!(!can_release(Some(&rt.world_data), &s, id, to, at + 50, 50));
}

#[test]
fn only_a_mutual_war_permits_a_chaotic_initiator_and_a_truce_blocks_impact() {
    let (_tmp, rt) = setup_clan_runtime("war-seen-revoke");
    let mut s = rt.state.lock().unwrap();
    let (id, to, at) = field(&rt, &mut s);
    let i = s.sim.living.by_id[&id];
    s.sim.config.clan_wars.enabled = true;
    s.sim.living.bots[i].clan_id = 11;
    s.sim.living.bots[i].karma = 100;
    s.sessions
        .get_mut(&1)
        .unwrap()
        .actor
        .as_mut()
        .unwrap()
        .clan_id = 20;
    s.sim.player_clan_wars.insert((11, 20));
    assert!(meeting::assess(&s, id, to, at).is_none());
    s.sim.player_clan_wars.insert((20, 11));
    assert_eq!(meeting::assess(&s, id, to, at).unwrap().reason, "clan_war");
    seen(&mut s, id, to);
    let mut out = vec![];
    flush(&rt.world_data, &mut s, at, &mut out);
    assert_eq!(s.sim.living.work.pvp_warnings, 1);
    assert!(can_release(Some(&rt.world_data), &s, id, to, at + 20, 20));
    committed(&mut s, id, to, at + 21);
    s.sim.player_clan_wars.remove(&(11, 20));
    assert!(!can_release(Some(&rt.world_data), &s, id, to, at + 50, 50));
}

#[test]
fn the_consent_record_cannot_be_transferred_to_another_party() {
    let (_tmp, rt) = setup_clan_runtime("player-seen-change");
    let mut s = rt.state.lock().unwrap();
    let (id, to, at) = field(&rt, &mut s);
    grudge(&mut s, id, to, at);
    seen(&mut s, id, to);
    let mut out = vec![];
    flush(&rt.world_data, &mut s, at, &mut out);
    assert_eq!(state(&s).grants.len(), 1);
    let i = s.sim.living.by_id[&id];
    s.sim.living.bots[i].party_id = Some("new-roster".into());
    assert!(!can_release(Some(&rt.world_data), &s, id, to, at + 1, 1));
    assert_eq!(
        select(Some(&rt.world_data), &mut s, id, at + 2, 2, to),
        None
    );
    assert!(state(&s).grants.is_empty());
}

#[test]
fn a_mob_complaint_without_consent_to_fight_is_spoken_once_per_cooldown() {
    use crate::game_server::{bots::competition, teleport::tests::spawn_npc_in_world};
    let (_d, rt) = setup_clan_runtime("mob-complaint");
    let mut s = rt.state.lock().unwrap();
    s.sim.manual_now_ms = Some(1000);
    let (id, to, now) = field(&rt, &mut s);
    s.sim.config.bot_population.pvp_aggression = 0.;
    let w = &rt.world_data;
    let t = w
        .npc_templates
        .values()
        .filter(|t| t.level < 10 && crate::game_server::bots::hunting_spots::huntable(t, ""))
        .min_by_key(|t| t.self_id)
        .unwrap();
    let mut out = vec![];
    for elapsed in [0, 1, 119999, 120000] {
        s.sim.manual_now_ms = Some(1000 + elapsed);
        let target = spawn_npc_in_world(w, &mut s, t.self_id, 44012, 99800, -2100);
        s.sim
            .living
            .bot_visibility
            .pve
            .entry(id)
            .or_default()
            .target_npc_id = Some(target);
        competition::accepted(Some(w), &mut s, id as u32, target);
        for _ in 0..3 {
            competition::accepted(Some(w), &mut s, to as u32, target);
        }
        flush(w, &mut s, now + elapsed, &mut out);
        assert_eq!(
            s.sim.living.work.hot_complaints,
            if elapsed < 120000 { 1 } else { 2 }
        );
        assert_eq!(
            s.sim.living.work.pvp_warnings,
            if elapsed < 120000 { 1 } else { 2 }
        );
        assert_eq!(s.sim.living.work.pvp_challenges, 0);
        assert_eq!(allowed(Some(w), &s, id, now + elapsed), None);
    }
    assert!(!out.is_empty());
}
