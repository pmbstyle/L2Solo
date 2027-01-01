use super::*;
use crate::game_server::bots::hunting_spots::{HuntingSpots, build_spots};
pub(super) fn scene(r: &GameRuntime, s: &mut WorldState) -> i64 {
    let player = setup(r, s);
    let l = &mut s.sim.living;
    let b = &mut l.bots[l.by_id[&ID]];
    b.phase = "hot".into();
    b.level = 25;
    b.extra_stats.insert("earning".into(),serde_json::json!({"shots":false,"shotKind":"soulshot","income":12,"expected":88,"earning":451,"error":0.4}));
    l.spots = build_spots(&r.world_data);
    l.hunt_index = HuntingSpots::build(&l.spots, 78);
    s.sessions.get_mut(&1).unwrap().known_bots.insert(ID);
    player
}
#[test]
fn the_selected_offer_survives_a_paid_journey_and_is_owned_by_its_sender() {
    let (_d, r) = setup_clan_runtime("hunt-order");
    let mut s = r.state.lock().unwrap();
    let player = scene(&r, &mut s);
    let _busy = r.store.lock().unwrap();
    assert!(!speak(&r, &mut s, CHAT_TELL, "места охоты").is_empty());
    let menu = s.sessions[&1].bot_dialogue.fields.as_ref().unwrap();
    assert_eq!(menu.places.len(), 6);
    assert!(
        menu.places
            .windows(2)
            .all(|pair| pair[0].distance <= pair[1].distance)
    );
    let mut seen = std::collections::HashSet::new();
    for item in &menu.places {
        let l = &s.sim.living;
        let dest = l.hunt_index.saved(&l.spots, &item.key).unwrap();
        assert!(seen.insert(dest.habitat.field));
        assert!(dest.habitat.density >= 3);
    }
    let entry = menu.places[1].clone();
    let b = &s.sim.living.bots[0];
    let origin = (b.loc_x, b.loc_y, b.loc_z, b.kills, b.adena);
    let lines = speak(&r, &mut s, CHAT_TELL, "охота 2");
    assert!(
        lines
            .iter()
            .any(|(k, v)| *k == CHAT_TELL && v.contains(&entry.mob)),
        "{lines:?}"
    );
    let b = &s.sim.living.bots[0];
    assert_eq!(b.activity, "traveling");
    assert_eq!(b.spot_id, entry.key);
    assert!(b.errand.is_some());
    assert_eq!((b.loc_x, b.loc_y, b.loc_z, b.kills, b.adena), origin);
    let e = &b.extra_stats["earning"];
    assert_eq!(e["by"], player);
    assert_eq!(e["command"], true);
    assert_eq!(e["shots"], false);
    assert_eq!(e["shotKind"], "soulshot");
    assert_eq!(e["expected"], 0);
    assert_eq!(e["income"], 0);
    assert_eq!(e["earning"], 451);
    let at = e["at"].clone();
    speak(&r, &mut s, CHAT_TELL, "охота 1");
    assert_eq!(s.sim.living.bots[0].extra_stats["earning"]["at"], at);
    assert!(!s.sim.living.release_hunt_order(ID, player + 1));
    // Release does not reverse a trip or require the actor to stay visible.
    s.sessions.get_mut(&1).unwrap().known_bots.clear();
    let lines = speak(&r, &mut s, CHAT_TELL, "отмена охоты");
    assert!(
        lines.iter().any(|(_, v)| v.contains("сам выберу")),
        "{lines:?}"
    );
    let b = &s.sim.living.bots[0];
    assert!(b.extra_stats["earning"].get("command").is_none());
    assert_eq!(b.spot_id, entry.key);
    assert!(b.errand.is_some());
}
#[test]
fn an_unseen_cold_actor_or_a_stale_or_group_order_cannot_start_a_trip() {
    let (_d, r) = setup_clan_runtime("hunt-order-stale");
    let mut s = r.state.lock().unwrap();
    let player = scene(&r, &mut s);
    s.sessions.get_mut(&1).unwrap().known_bots.clear();
    speak(&r, &mut s, CHAT_TELL, "hunt spots");
    assert!(s.sessions[&1].bot_dialogue.fields.is_none());
    s.sessions.get_mut(&1).unwrap().known_bots.insert(ID);
    speak(&r, &mut s, 0, "Polaris, hunt spots");
    let menu = s
        .sessions
        .get_mut(&1)
        .unwrap()
        .bot_dialogue
        .fields
        .take()
        .unwrap();
    let l = &mut s.sim.living;
    let now = menu.at;
    assert!(l.order_field(&menu, 6, player, ID, now).is_none());
    assert!(l.order_field(&menu, 0, player + 1, ID, now).is_none());
    assert!(l.order_field(&menu, 0, player, ID, now + 120001).is_none());
    l.bots[0].phase = "cold".into();
    assert!(l.order_field(&menu, 0, player, ID, now).is_none());
    l.bots[0].phase = "hot".into();
    l.bots[0].party_id = Some("already_grouped".into());
    assert!(l.order_field(&menu, 0, player, ID, now).is_none());
    l.bots[0].party_id = None;
    l.bots[0].kill_progress = 0.25;
    assert!(l.order_field(&menu, 0, player, ID, now).is_none());
    assert_eq!(l.bots[0].activity, "hunting");
    assert!(l.bots[0].errand.is_none());
    assert!(l.bots[0].extra_stats["earning"].get("command").is_none());
}
