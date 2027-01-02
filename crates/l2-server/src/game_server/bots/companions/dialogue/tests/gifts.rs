use super::gear::{ask, party as gather, setup_gear};
use super::*;
use crate::game_server::{bots::bot_visibility, trade};
use l2_hot_world_core::{EntitySpec, FLAG_ALIVE};

pub(in crate::game_server::bots) fn setup(rt: &GameRuntime, s: &mut WorldState) -> (i64, i64, i64) {
    let (id, player, object) = setup_gear(rt, s);
    let p = s.hot_world.get_entity(player as u32).unwrap();
    let l = &mut s.sim.living;
    l.initialized = true;
    let b = &mut l.bots[l.by_id[&id]];
    b.merchant_title = None;
    b.adena = 8000;
    b.hp = b.max_hp;
    b.mp = b.max_mp;
    b.dead = false;
    (b.loc_x, b.loc_y, b.loc_z) = (p.x as i32 + 300, p.y as i32, p.z as i32);
    let view = bot_visibility::build_bot_view_no_store(b, &rt.world_data);
    s.hot_world
        .upsert_entity(EntitySpec {
            entity_id: id as u32,
            flags: FLAG_ALIVE,
            x: b.loc_x as f32,
            y: p.y,
            z: p.z,
            hp: b.hp as f32,
            max_hp: b.max_hp as f32,
            mp: b.mp as f32,
            max_mp: b.max_mp as f32,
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
    l.bot_visibility.insert_test_tracked(id);
    l.bot_visibility.insert_test_view(id, view);
    l.bot_visibility.pve.insert(id, Default::default());
    (id, player, object)
}

fn rows(rt: &GameRuntime, id: i64) -> Vec<ItemRecord> {
    rt.store.lock().unwrap().load_items(id).unwrap()
}
pub(in crate::game_server::bots) fn total(rt: &GameRuntime, id: i64, item: u32) -> i64 {
    rows(rt, id)
        .iter()
        .filter(|it| it.self_id == item)
        .map(|it| it.amount)
        .sum()
}
pub(in crate::game_server::bots) fn durable(rt: &GameRuntime, id: i64) -> i64 {
    rt.store
        .lock()
        .unwrap()
        .load_bot_life_states()
        .into_iter()
        .find(|r| r.character_id == id)
        .unwrap()
        .adena
}
pub(in crate::game_server::bots) fn add(
    rt: &GameRuntime,
    s: &mut WorldState,
    id: i64,
    item: u32,
    n: i64,
    stackable: bool,
) -> i64 {
    let mut db = rt.store.lock().unwrap();
    let before = db.load_items(id).unwrap();
    let items = db
        .add_item(
            id,
            AddItemSpec {
                self_id: item,
                name: rt.world_data.item_wire[&item].name.clone(),
                amount: n,
                enchant: 0,
                slot: 0,
                stackable,
            },
        )
        .unwrap();
    let obj = items
        .iter()
        .find(|r| r.self_id == item && (stackable || !before.iter().any(|x| x.id == r.id)))
        .unwrap();
    if let Some(&i) = s.sim.living.by_id.get(&id) {
        s.sim.living.bots[i].apply_receipt(obj.clone());
    }
    obj.id
}
fn active(s: &WorldState) -> bool {
    s.sessions[&1].active_trade.is_some()
}
pub(in crate::game_server::bots) fn packets(out: &[OutboundCmd]) -> Vec<u8> {
    out.iter()
        .filter_map(|cmd| match cmd {
            OutboundCmd::Send(1, data) => Some(unframe_body(data).unwrap()[0]),
            _ => None,
        })
        .collect()
}
fn tell(rt: &GameRuntime, s: &mut WorldState, text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    s.sessions.get_mut(&1).unwrap().recent_chat_ms.clear();
    rt.on_speak(
        s,
        1,
        CHAT_TELL,
        text.into(),
        Some("Polaris".into()),
        &mut out,
    );
    packets(&out)
}

#[test]
fn addressed_offer_is_a_real_c4_trade_and_the_leader_must_confirm_the_last_quantity() {
    let (_dir, rt) = setup_clan_runtime("give-and-update");
    let mut s = rt.state.lock().unwrap();
    let (id, player, object) = setup(&rt, &mut s);
    let before = total(&rt, player, 57);
    let refused = ask(&rt, &mut s, CHAT_TELL, id, "give adena 200");
    assert!(refused.contains("leader"), "{refused}");
    assert!(!active(&s));
    gather(&mut s, id, player);
    let frames = tell(&rt, &mut s, "дай адену 150");
    assert!(
        frames.contains(&0x1e) && frames.contains(&0x21),
        "{frames:?}"
    );
    assert_eq!(total(&rt, player, 57), before);
    let frames = tell(&rt, &mut s, "offer 57 300");
    assert!(!frames.contains(&0x1e) && frames.contains(&0x21));
    let reply = ask(
        &rt,
        &mut s,
        party::CHAT_PARTY,
        id,
        &format!("Polaris, offer #{object} 1"),
    );
    assert!(reply.contains("trade window"), "{reply}");
    let mut out = Vec::new();
    rt.on_trade_done(&mut s, 1, 1, &mut out);
    assert!(!active(&s));
    assert!(s.sessions[&1].companion_offer.is_none());
    assert_eq!(total(&rt, player, 57), before + 300);
    assert!(rows(&rt, player).iter().any(|r| r.enchant == 3));
    assert!(rows(&rt, id).iter().all(|r| r.id != object));
    assert_eq!(durable(&rt, id), 7700);
    assert_eq!(total(&rt, id, 57), 0);
    assert_eq!(s.sim.living.bots[s.sim.living.by_id[&id]].adena, 7700);
    let mut repeated = Vec::new();
    rt.on_trade_done(&mut s, 1, 1, &mut repeated);
    assert!(repeated.is_empty());
    assert_eq!(total(&rt, player, 57), before + 300);
}

#[test]
fn native_player_payment_accumulates_and_cannot_leave_a_second_bot_wallet() {
    let (_dir, rt) = setup_clan_runtime("gift-incoming");
    let mut s = rt.state.lock().unwrap();
    let (id, player, _) = setup(&rt, &mut s);
    let money = add(&rt, &mut s, player, 57, 5000, true);
    let old = total(&rt, player, 57);
    let mut out = Vec::new();
    rt.on_trade_request(&mut s, 1, id as i32, &mut out);
    assert!(active(&s));
    rt.on_add_trade_item(&mut s, 1, 0, money as i32, 250, &mut out);
    rt.on_add_trade_item(&mut s, 1, 0, money as i32, 75, &mut out);
    assert_eq!(
        s.sessions[&1].active_trade.as_ref().unwrap().items[0].count,
        325
    );
    rt.on_trade_done(&mut s, 1, 1, &mut out);
    assert_eq!(total(&rt, player, 57), old - 325);
    assert_eq!(total(&rt, id, 57), 0);
    assert_eq!(durable(&rt, id), 8325);
    assert_eq!(s.sim.living.bots[s.sim.living.by_id[&id]].adena, 8325);
}

#[test]
fn expired_or_revoked_trade_cannot_be_completed_or_leak_into_the_next_window() {
    let (_dir, rt) = setup_clan_runtime("gift-ownership");
    let mut s = rt.state.lock().unwrap();
    let (id, player, _) = setup(&rt, &mut s);
    let before = total(&rt, player, 57);
    gather(&mut s, id, player);
    tell(&rt, &mut s, "trade");
    assert!(active(&s));
    assert!(tell(&rt, &mut s, "offer adena 10").contains(&0x21));
    s.sim.parties = Default::default();
    s.sessions.get_mut(&1).unwrap().party_id = None;
    rt.on_trade_done(&mut s, 1, 1, &mut Vec::new());
    assert!(!active(&s));
    assert_eq!(total(&rt, player, 57), before);
    gather(&mut s, id, player);
    assert!(tell(&rt, &mut s, "give adena 5").contains(&0x21));
    let later = s.now_ms() + ((120_001.0 * s.wall_clock.scale()).ceil() as u64);
    s.sim.manual_now_ms = Some(later);
    trade::tick_trades(&mut s, later, &mut Vec::new());
    assert!(!active(&s));
    assert!(tell(&rt, &mut s, "give adena 40").contains(&0x21));
    tell(&rt, &mut s, "отмени обмен");
    assert!(!active(&s));
    assert!(tell(&rt, &mut s, "give adena 50").contains(&0x21));
    let hero = s.hot_world.get_entity(player as u32).unwrap();
    s.hot_world
        .set_position(id as u32, hero.x + 1501., hero.y, hero.z);
    rt.on_trade_done(&mut s, 1, 1, &mut Vec::new());
    assert!(!active(&s));
    assert_eq!(total(&rt, player, 57), before);
    assert_eq!(s.sim.living.bots[s.sim.living.by_id[&id]].adena, 8000);
}

#[test]
fn reserve_only_positive_increments_and_reject_equipped_pledged_or_spent_stock() {
    let (_dir, rt) = setup_clan_runtime("gift-reserved");
    let mut s = rt.state.lock().unwrap();
    let (id, player, _) = setup(&rt, &mut s);
    gather(&mut s, id, player);
    let worn = rows(&rt, id).into_iter().find(|it| it.equipped).unwrap();
    assert!(!tell(&rt, &mut s, &format!("give #{} 1", worn.id)).contains(&0x21));
    let i = s.sim.living.by_id[&id];
    let coal = add(&rt, &mut s, id, 1870, 13, true);
    s.sim.living.bots[i].extra_stats.insert(
        "inventory".into(),
        serde_json::json!({"1870":{"protected":true}}),
    );
    assert!(!tell(&rt, &mut s, &format!("give #{coal} 2")).contains(&0x21));
    s.sim.living.bots[i].extra_stats.remove("inventory");
    assert!(tell(&rt, &mut s, &format!("give #{coal} 2")).contains(&0x21));
    let before = total(&rt, player, 1870);
    s.sim.living.bots[i].extra_stats.insert(
        "inventory".into(),
        serde_json::json!({"1870":{"reservedAmount":1}}),
    );
    rt.on_trade_done(&mut s, 1, 1, &mut Vec::new());
    assert_eq!(total(&rt, player, 1870), before);
    assert!(!active(&s));
    assert!(!tell(&rt, &mut s, "give adena 7001").contains(&0x21));
    assert!(tell(&rt, &mut s, "give adena 4000").contains(&0x21));
    assert!(tell(&rt, &mut s, "offer adena 4998").contains(&0x21));
    assert!(!tell(&rt, &mut s, "offer adena 4999").contains(&0x21));
    let old = total(&rt, player, 57);
    rt.on_trade_done(&mut s, 1, 1, &mut Vec::new());
    assert_eq!(total(&rt, player, 57), old + 4998);
    assert_eq!(durable(&rt, id), 3002);
    assert!(!tell(&rt, &mut s, "give adena 1").contains(&0x21));
    let later = s.now_ms() + ((3_600_001. * s.wall_clock.scale()).ceil() as u64);
    s.sim.manual_now_ms = Some(later);
    assert!(tell(&rt, &mut s, "give adena 20").contains(&0x21));
}

#[test]
fn a_batch_of_individual_scrolls_is_all_or_nothing_and_uses_distinct_objects() {
    let (_dir, rt) = setup_clan_runtime("gift-scrolls");
    let mut s = rt.state.lock().unwrap();
    let (id, player, _) = setup(&rt, &mut s);
    gather(&mut s, id, player);
    let old = total(&rt, player, 955);
    let first = add(&rt, &mut s, id, 955, 1, false);
    add(&rt, &mut s, id, 955, 1, false);
    let count = total(&rt, id, 955);
    assert!(!tell(&rt, &mut s, &format!("give #{first} 9")).contains(&0x21));
    let frames = tell(&rt, &mut s, &format!("give #{first} 2"));
    assert_eq!(frames.iter().filter(|&&op| op == 0x21).count(), 2);
    assert_eq!(total(&rt, id, 955), count);
    rt.on_trade_done(&mut s, 1, 1, &mut Vec::new());
    assert_eq!(total(&rt, id, 955), count - 2);
    assert_eq!(total(&rt, player, 955), old + 2);
    assert!(
        rows(&rt, player)
            .iter()
            .filter(|r| r.self_id == 955)
            .all(|r| r.amount == 1)
    );
}
