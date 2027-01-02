use super::*;
use crate::game_server::{
    GameRuntime,
    bots::{buffs::Book, living_world::make_bot_with_class},
    teleport,
};

pub(in crate::game_server::bots) fn actor(r: &GameRuntime, i: u64, class: u32) -> BotState {
    let mut b = make_bot_with_class(
        &r.world_data,
        &[],
        &r.store,
        i,
        "human",
        i,
        Some(60),
        1000,
        78,
        Some(class),
        None,
        None,
    )
    .unwrap();
    b.activity = "hunting".into();
    b.spot_id = "nearby".into();
    b.phase = "cold".into();
    b.merchant_title = None;
    b.mp = b.max_mp;
    b.adena = 1_000_000;
    b.clan_id = 0;
    b.party_id = None;
    b
}

#[test]
fn same_spot_income_budget_mana_and_ownership_survive_save() {
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut l = LivingWorld::default();
    l.initialized = true;
    let s = actor(&r, 332, 17);
    let b = actor(&r, 333, 2);
    assert!(provider(&s));
    let (seller, buyer) = (s.id, b.id);
    let mana = s.mp;
    l.add_bot(s);
    l.add_bot(b);
    l.trade_field_buffs(&r.world_data, 10000);
    assert_eq!(l.work.cold_buff_sales, 1);
    assert!(l.work.buff_service_casts > 0 && l.work.buff_service_casts <= 12);
    let s = &l.bots[0];
    let b = &l.bots[1];
    assert_eq!(s.adena + b.adena, 2_000_000);
    assert!(s.adena > 1_000_000);
    assert!(s.mp < mana && s.mp >= mana * 0.2);
    assert!(b.buffs.active.iter().all(|e| e.source_id == seller as u32));
    assert_eq!(b.buffs.active.len(), l.work.buff_service_casts as usize);
    assert!(s.feelings_for(buyer, 10000).unwrap().trust > 0.);
    let paid = s.adena;
    let mp = s.mp;
    let snapshot = b.buffs.snapshot(10000);
    l.trade_field_buffs(&r.world_data, 74000);
    assert_eq!(l.work.cold_buff_sales, 1);
    l.save_on_close(&r.world_data, &r.store, 75000);
    let rows = r.store.lock().unwrap().load_bot_life_states();
    let row = rows.iter().find(|v| v.character_id == seller).unwrap();
    assert_eq!(row.adena, paid);
    assert!((row.mp - mp).abs() < 0.01);
    let recipient = rows.iter().find(|v| v.character_id == buyer).unwrap();
    assert_eq!(recipient.adena + row.adena, 2_000_000);
    let stats: serde_json::Value = serde_json::from_str(&recipient.stats_json).unwrap();
    let restored = Book::restore(&r.world_data, stats.get("nativeBuffs"), 75000, 0);
    assert_eq!(restored.snapshot(75000), snapshot);
}

#[test]
fn membership_combat_and_wallet_are_gates_not_discounts() {
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut l = LivingWorld::default();
    let mut s = actor(&r, 335, 17);
    let mut b = actor(&r, 336, 2);
    b.adena = 0;
    s.clan_id = 41;
    l.add_bot(s);
    l.add_bot(b);
    l.trade_field_buffs(&r.world_data, 10000);
    assert_eq!(l.work.cold_buff_sales, 0);
    assert!(l.bots[1].buffs.declined);
    // A new arrival in town wakes the held answer.
    l.bots[1].clan_id = 41;
    l.bots[1].buffs.declined = false;
    l.bots[0].party_id = Some("group".into());
    l.trade_field_buffs(&r.world_data, 14000);
    assert_eq!(l.work.cold_buff_sales, 0);
    l.bots[0].party_id = None;
    l.bots[1].activity = "pvp".into();
    l.trade_field_buffs(&r.world_data, 18000);
    assert_eq!(l.work.cold_buff_sales, 0);
    l.bots[1].activity = "hunting".into();
    l.bots[0].mp = l.bots[0].max_mp * 0.2;
    l.trade_field_buffs(&r.world_data, 22000);
    assert_eq!(l.work.cold_buff_sales, 0);
    l.bots[0].mp = l.bots[0].max_mp;
    l.trade_field_buffs(&r.world_data, 26000);
    assert_eq!(l.work.cold_buff_sales, 0);
    assert!(
        l.bots[1].buffs.declined,
        "a failed attempt is held until a fresh trigger"
    );
    l.bots[1].buffs.declined = false;
    l.trade_field_buffs(&r.world_data, 30000);
    assert_eq!(l.work.cold_buff_sales, 1);
    assert_eq!(l.work.buff_revenue, 0);
    assert_eq!(l.bots[1].adena, 0);
}

#[test]
fn global_six_per_minute_cap_and_distinct_spots() {
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut l = LivingWorld::default();
    for i in 0..7 {
        for class in [17, 2] {
            let mut b = actor(&r, 341 + 2 * i + u64::from(class == 2), class);
            b.spot_id = format!("pair{i}");
            b.clan_id = 42;
            l.add_bot(b);
        }
    }
    l.trade_field_buffs(&r.world_data, 10000);
    assert_eq!(l.work.cold_buff_sales, 6);
    l.trade_field_buffs(&r.world_data, 69999);
    assert_eq!(l.work.cold_buff_sales, 6);
    l.trade_field_buffs(&r.world_data, 70000);
    assert_eq!(l.work.cold_buff_sales, 7);
    for pair in l.bots.chunks_exact(2) {
        assert!(!pair[1].buffs.active.is_empty());
        assert!(
            pair[1]
                .buffs
                .active
                .iter()
                .all(|e| e.source_id == pair[0].id as u32)
        );
    }
}

use crate::game_server::bots::bot_visibility::build_bot_view_no_store;
use crate::game_server::{CHAT_ALL, OutboundCmd, WorldState, clan, trade};
use l2_hot_world_core::{EntitySpec, FLAG_ALIVE};

const CASH: i64 = 1_000_000;
fn setup(r: &GameRuntime, s: &mut WorldState, clanmate: bool) -> (i64, i64, i32) {
    let cid = clan::tests::spawn_clan_player(r, s, 1, "service_test", "Buyer", 60);
    let stack = r
        .store
        .lock()
        .unwrap()
        .add_item(
            cid,
            crate::persistence::AddItemSpec {
                self_id: 57,
                name: "Adena".into(),
                amount: CASH,
                enchant: 0,
                slot: 0,
                stackable: true,
            },
        )
        .unwrap()[0]
        .id as i32;
    let mut b = actor(r, 332, 17);
    if clanmate {
        b.clan_id = 41;
        s.sessions
            .get_mut(&1)
            .unwrap()
            .actor
            .as_mut()
            .unwrap()
            .clan_id = 41;
    }
    s.sim.manual_now_ms = Some(10000);
    let seller = b.id;
    spawn(r, s, b, 120000);
    s.hot_world
        .set_position(cid as u32, 120300., 120000., -3000.);
    s.sessions.get_mut(&1).unwrap().target_id = Some(seller as i32);
    let l = &mut s.sim.living;
    l.save_on_close(&r.world_data, &r.store, 1000);
    (cid, seller, stack)
}

pub(in crate::game_server::bots) fn spawn(
    r: &GameRuntime,
    s: &mut WorldState,
    mut b: BotState,
    x: i32,
) {
    let seller = b.id;
    b.phase = "hot".into();
    (b.loc_x, b.loc_y, b.loc_z) = (x, 120_000, -3000);
    b.activity = "idle".into();
    s.hot_world
        .upsert_entity(EntitySpec {
            entity_id: seller as u32,
            flags: FLAG_ALIVE,
            hp: b.hp as f32,
            max_hp: b.max_hp as f32,
            mp: b.mp as f32,
            max_mp: b.max_mp as f32,
            cp: 0.,
            max_cp: 0.,
            hp_regen: 0.,
            mp_regen: 0.,
            cp_regen: 0.,
            x: x as f32,
            y: 120000.,
            z: -3000.,
            move_speed: 120.,
            aggro_radius: 0.,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        })
        .unwrap();
    s.aoi_grid.upsert(seller as u32, x as f64, 120000.);
    let view = build_bot_view_no_store(&b, &r.world_data);
    let session = s.sessions.get_mut(&1).unwrap();
    session.known_bots.insert(seller);
    let l = &mut s.sim.living;
    l.initialized = true;
    l.add_bot(b);
    l.bot_visibility.insert_test_tracked(seller);
    l.bot_visibility.insert_test_view(seller, view);
}

fn cash(r: &GameRuntime, customer: i64) -> i64 {
    r.store
        .lock()
        .unwrap()
        .load_items(customer)
        .unwrap()
        .iter()
        .filter(|it| it.self_id == 57)
        .map(|it| it.amount)
        .sum()
}
fn bid(r: &GameRuntime, s: &mut WorldState, out: &mut Vec<OutboundCmd>) -> i32 {
    r.on_speak(s, 1, CHAT_ALL, ".buff".into(), None, out);
    assert!(s.sessions[&1].active_trade.is_some());
    let offer = s.sessions[&1].buff_offer.as_ref().unwrap();
    assert!(offer.spells.len() > 1);
    assert!(offer.price > 0);
    offer.price as i32
}
fn advance(r: &GameRuntime, s: &mut WorldState, wall: u64, out: &mut Vec<OutboundCmd>) {
    s.sim.manual_now_ms = Some(wall);
    let now = s.epoch_now_ms().max(0) as u64;
    tick(&r.world_data, &r.store, s, now, wall, out);
}

#[test]
fn normal_chat_trade_exact_payment_releases_sequential_spells_once() {
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut s = r.state.lock().unwrap();
    let (player, seller, object) = setup(&r, &mut s, false);
    let mut out = Vec::new();
    let price = bid(&r, &mut s, &mut out);
    let skills = s.sessions[&1].buff_offer.as_ref().unwrap().spells.clone();
    assert!(s.sim.living.services.booked(seller));
    // 300 units is outside the gift range but inside friendly spell reach.
    trade::tick_trades(&mut s, 10000, &mut out);
    for amount in [price - 1, price + 1] {
        r.on_add_trade_item(&mut s, 1, 0, object, amount, &mut out);
        assert!(
            s.sessions[&1]
                .active_trade
                .as_ref()
                .unwrap()
                .items
                .is_empty()
        );
    }
    r.on_add_trade_item(&mut s, 1, 0, object, price, &mut out);
    r.on_trade_done(&mut s, 1, 1, &mut out);
    r.on_trade_done(&mut s, 1, 1, &mut out);
    assert!(s.sessions[&1].active_trade.is_none());
    assert_eq!(s.sim.living.services.orders.len(), 1);
    let mana = s.hot_world.get_entity(seller as u32).unwrap().mp;
    advance(&r, &mut s, 10001, &mut out);
    assert_eq!(cash(&r, player), CASH);
    assert!(s.sessions[&1].effects.is_empty());
    assert_eq!(s.hot_world.get_entity(seller as u32).unwrap().mp, mana);
    for i in 1..=1200 {
        advance(&r, &mut s, 10001 + i * 100, &mut out);
        if !s.sim.living.services.booked(seller) {
            break;
        }
    }
    let fee = i64::from(price);
    let landed: Vec<_> = s.sessions[&1]
        .effects
        .iter()
        .map(|e| (e.id, e.level))
        .collect();
    assert_eq!(
        s.sim.living.work.buff_service_casts,
        skills.len() as u64,
        "wanted {skills:?} landed {landed:?} active {}",
        s.sim.living.services.booked(seller)
    );
    assert_eq!(cash(&r, player), CASH - fee);
    assert_eq!(s.sim.living.bots[0].adena, CASH + fee);
    assert!(!s.sim.living.services.booked(seller));
    assert!(s.hot_world.get_entity(seller as u32).unwrap().mp < mana);
    let db = r.store.lock().unwrap();
    assert_eq!(
        db.load_bot_life_states()
            .iter()
            .find(|b| b.character_id == seller)
            .unwrap()
            .adena,
        CASH + fee
    );
    assert!(!db.fetch_character_effects(player).is_empty());
    for (id, level) in &skills {
        assert!(
            s.sessions[&1]
                .effects
                .iter()
                .any(|e| e.id == *id && e.level == *level && e.source_id == seller as u32)
        );
    }
    let packets = |op: u8| {
        out.iter()
            .filter(|c| matches!(c,OutboundCmd::Send(1,p) if p[2]==op))
            .count()
    };
    assert_eq!(packets(0x48), skills.len());
    assert_eq!(packets(0x76), skills.len());
}

#[test]
fn cancelled_expired_and_changed_quotes_cannot_become_gifts() {
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut s = r.state.lock().unwrap();
    let (player, seller, object) = setup(&r, &mut s, false);
    let mut out = Vec::new();
    for mode in 0..3 {
        let price = bid(&r, &mut s, &mut out);
        r.on_add_trade_item(&mut s, 1, 0, object, price, &mut out);
        match mode {
            0 => r.on_trade_done(&mut s, 1, 0, &mut out),
            1 => {
                s.sim.manual_now_ms = Some(130001);
                trade::tick_trades(&mut s, 130001, &mut out);
            }
            _ => {
                s.sim.living.bots[0].clan_id = 14;
                s.sessions
                    .get_mut(&1)
                    .unwrap()
                    .actor
                    .as_mut()
                    .unwrap()
                    .clan_id = 14;
                r.on_trade_done(&mut s, 1, 1, &mut out);
            }
        }
        assert!(!s.sim.living.services.booked(seller));
        assert!(s.sessions[&1].buff_offer.is_none() && s.sessions[&1].active_trade.is_none());
        r.on_trade_done(&mut s, 1, 1, &mut out);
        assert_eq!(cash(&r, player), CASH);
    }
}

#[test]
fn interrupted_second_cast_pays_only_the_first_remainder_share() {
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut s = r.state.lock().unwrap();
    let (player, seller, object) = setup(&r, &mut s, false);
    let mut out = Vec::new();
    let price = bid(&r, &mut s, &mut out);
    let n = s.sessions[&1].buff_offer.as_ref().unwrap().spells.len() as i64;
    r.on_add_trade_item(&mut s, 1, 0, object, price, &mut out);
    r.on_trade_done(&mut s, 1, 1, &mut out);
    let first = (i64::from(price) + n - 1) / n;
    for i in 0..100 {
        advance(&r, &mut s, 10010 + i * 100, &mut out);
        if s.sim.living.work.buff_service_casts == 1 {
            advance(&r, &mut s, 10020 + i * 100, &mut out);
            break;
        }
    }
    s.hot_world
        .set_position(player as u32, 125000., 120000., -3000.);
    advance(&r, &mut s, 22000, &mut out);
    assert!(!s.sim.living.services.booked(seller));
    assert_eq!(cash(&r, player), CASH - first);
    assert_eq!(s.sim.living.bots[0].adena, CASH + first);
    assert_eq!(s.sim.living.work.buff_service_interruptions, 1);
    assert_eq!(s.sessions[&1].effects.len(), 1);
}

#[test]
fn clanmate_skips_trade_and_disconnecting_discards_the_remaining_spells() {
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut s = r.state.lock().unwrap();
    let (player, seller, _) = setup(&r, &mut s, true);
    let mut out = Vec::new();
    r.on_speak(&mut s, 1, CHAT_ALL, ".buff".into(), None, &mut out);
    assert!(s.sessions[&1].active_trade.is_none());
    assert!(s.sim.living.services.booked(seller));
    advance(&r, &mut s, 10001, &mut out);
    advance(&r, &mut s, 14500, &mut out);
    assert_eq!(s.sessions[&1].effects.len(), 1);
    trade::on_session_removed(&mut s, 1, &mut out);
    advance(&r, &mut s, 16500, &mut out);
    assert!(!s.sim.living.services.booked(seller));
    assert_eq!(cash(&r, player), CASH);
    assert_eq!(s.sim.living.bots[0].adena, CASH);
}

#[test]
fn missing_quoted_stack_rolls_back_spell_mp_and_bot_credit() {
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut s = r.state.lock().unwrap();
    let (player, seller, object) = setup(&r, &mut s, false);
    let mut out = Vec::new();
    let price = bid(&r, &mut s, &mut out);
    r.on_add_trade_item(&mut s, 1, 0, object, price, &mut out);
    r.on_trade_done(&mut s, 1, 1, &mut out);
    let mana = s.hot_world.get_entity(seller as u32).unwrap().mp;
    advance(&r, &mut s, 10000, &mut out);
    r.store
        .lock()
        .unwrap()
        .consume_item(player, object as i64, CASH, true)
        .unwrap();
    advance(&r, &mut s, 14500, &mut out);
    assert!(s.sessions[&1].effects.is_empty());
    assert_eq!(s.hot_world.get_entity(seller as u32).unwrap().mp, mana);
    assert!(!s.sim.living.services.booked(seller));
    assert_eq!(s.sim.living.bots[0].adena, CASH);
}

#[test]
fn nearby_solos_use_the_cheapest_available_buffer_and_pay_only_on_release() {
    for free in [true, false] {
        let (_dir, r) = teleport::tests::setup_runtime();
        let mut s = r.state.lock().unwrap();
        let (_, seller, _) = setup(&r, &mut s, false);
        let mut b = actor(&r, 343, 2);
        let buyer = b.id;
        b.clan_id = 41;
        spawn(&r, &mut s, b, 120200);
        let chosen = if free {
            let mut other = actor(&r, 344, 17);
            other.clan_id = 41;
            let id = other.id;
            spawn(&r, &mut s, other, 120500);
            id
        } else {
            seller
        };
        let ids = vec![buyer, seller, chosen];
        let now = s.epoch_now_ms().max(0) as u64;
        nearby::find(&r.world_data, &mut s, &ids, now);
        let book = &s.sim.living.services.bookings;
        assert_eq!(book.get(&buyer), Some(&chosen));
        assert_eq!(book.get(&chosen), Some(&buyer));
        let mut out = Vec::new();
        advance(&r, &mut s, 10_001, &mut out);
        assert!(s.sim.living.bots[1].buffs.active.is_empty());
        assert_eq!(s.sim.living.bots[1].adena, CASH);
        for n in 1..=1200 {
            advance(&r, &mut s, 10_001 + n * 100, &mut out);
            if !s.sim.living.services.booked(buyer) {
                break;
            }
        }
        let end = s.epoch_now_ms().max(0) as u64;
        let l = &mut s.sim.living;
        assert!(l.services.bookings.is_empty());
        let received = &l.bots[1];
        assert!(received.buffs.active.len() > 1);
        assert!(
            received
                .buffs
                .active
                .iter()
                .all(|e| e.source_id == chosen as u32)
        );
        assert_eq!(l.work.hot_buff_sales, 1);
        assert_eq!(l.work.buff_customers, 0);
        assert_eq!(l.work.buff_revenue == 0, free);
        let paid = CASH - received.adena;
        assert_eq!(paid as u64, l.work.buff_revenue);
        assert_eq!(l.bots[l.by_id[&chosen]].adena, CASH + paid);
        assert!(!received.buffs.wants_rebuff(end));
        let effects = received.buffs.snapshot(end);
        l.save_on_close(&r.world_data, &r.store, end as i64);
        let rows = r.store.lock().unwrap().load_bot_life_states();
        let recipient = rows.iter().find(|b| b.character_id == buyer).unwrap();
        assert_eq!(recipient.adena, CASH - paid);
        let buff_json: serde_json::Value = serde_json::from_str(&recipient.stats_json).unwrap();
        assert_eq!(
            Book::restore(&r.world_data, buff_json.get("nativeBuffs"), end, 0).snapshot(end),
            effects
        );
        nearby::find(&r.world_data, &mut s, &[buyer, seller], end + 1001);
        assert!(!s.sim.living.services.booked(buyer));
    }
}
#[test]
fn hot_buyer_walking_out_during_cast_unlocks_both_sides() {
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut s = r.state.lock().unwrap();
    let (_, seller, _) = setup(&r, &mut s, false);
    let b = actor(&r, 343, 2);
    let buyer = b.id;
    spawn(&r, &mut s, b, 120200);
    let now = s.epoch_now_ms().max(0) as u64;
    nearby::find(&r.world_data, &mut s, &[buyer, seller], now);
    let mut out = Vec::new();
    advance(&r, &mut s, 10001, &mut out);
    assert!(s.sim.living.services.booked(buyer));
    s.hot_world
        .set_position(buyer as u32, 122000., 120000., -3000.);
    advance(&r, &mut s, 10200, &mut out);
    let l = &s.sim.living;
    assert!(l.services.bookings.is_empty() && l.services.orders.is_empty());
    assert_eq!(l.work.buff_service_interruptions, 1);
    assert!(
        l.bots
            .iter()
            .all(|b| b.adena == CASH && b.buffs.active.is_empty())
    );
}

#[test]
fn summoning_a_clanmate_finishes_only_the_paid_spells_and_unlocks_both_sides() {
    use crate::game_server::bots::companions::invite;
    for claim_seller in [true, false] {
        let (_dir, r) = teleport::tests::setup_runtime();
        let mut s = r.state.lock().unwrap();
        let (leader, seller, _) = setup(&r, &mut s, false);
        let b = actor(&r, 343, 2);
        let buyer = b.id;
        spawn(&r, &mut s, b, 120200);
        let now = s.epoch_now_ms() as u64;
        nearby::find(&r.world_data, &mut s, &[buyer, seller], now);
        let mut out = Vec::new();
        advance(&r, &mut s, 10001, &mut out);
        let id = if claim_seller { seller } else { buyer };
        assert!(s.sim.living.services.background_pair(id));
        if !claim_seller {
            for n in 1..=150 {
                advance(&r, &mut s, 10001 + 100 * n, &mut out);
                if s.sim.living.bots[1].adena < CASH {
                    advance(&r, &mut s, 10002 + 100 * n, &mut out);
                    break;
                }
            }
            assert!(s.sim.living.bots[1].adena < CASH && s.sim.living.services.booked(id));
        }
        let cid = {
            let mut db = r.store.lock().unwrap();
            let cid = db.create_clan("Owls", leader).unwrap().id;
            assert!(db.add_clan_member(id, cid, 0).unwrap());
            cid
        };
        let i = s.sim.living.by_id[&id];
        s.sim.living.bots[i].clan_id = cid;
        assert!(invite::eligible(&r, &s, 1, id, None).is_err());
        assert!(invite::eligible(&r, &s, 1, id, Some(cid)).is_err());
        s.sessions
            .get_mut(&1)
            .unwrap()
            .actor
            .as_mut()
            .unwrap()
            .clan_id = cid;
        assert!(invite::eligible(&r, &s, 1, id, Some(cid)).is_ok());
        let amounts = |s: &WorldState| {
            s.sim
                .living
                .bots
                .iter()
                .map(|b| (b.adena, b.mp, b.buffs.active.len()))
                .collect::<Vec<_>>()
        };
        let before = amounts(&s);
        assert_eq!(before[0].0 + before[1].0, CASH * 2);
        invite::activate(&mut s, id, &mut out);
        advance(&r, &mut s, 48000, &mut out);
        assert_eq!(amounts(&s), before);
        let l = &s.sim.living;
        assert!(l.services.bookings.is_empty() && l.services.orders.is_empty());
        assert_eq!(l.work.buff_service_interruptions, 1);
        assert_eq!(l.bots[i].activity, "party_companion");
    }
}

#[test]
fn human_booking_survives_an_attempt_to_claim_the_buffer() {
    use crate::game_server::bots::companions::invite;
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut s = r.state.lock().unwrap();
    let (player, seller, object) = setup(&r, &mut s, false);
    let mut out = vec![];
    let price = bid(&r, &mut s, &mut out);
    r.on_add_trade_item(&mut s, 1, 0, object, price, &mut out);
    r.on_trade_done(&mut s, 1, 1, &mut out);
    advance(&r, &mut s, 10000, &mut out);
    s.sim.living.bots[0].clan_id = 41;
    assert!(invite::check(&s, seller, Some(41)).is_err());
    interrupt_background(&mut s, seller, &mut out);
    let service = &s.sim.living.services;
    assert!(!service.background_pair(seller));
    assert_eq!(service.bookings.get(&seller), Some(&player));
    assert_eq!(service.orders.len(), 1);
}

#[test]
fn whispered_buff_quote_preserves_target_and_cannot_charge_without_the_offer() {
    use crate::game_server::CHAT_TELL;
    let (_dir, r) = teleport::tests::setup_runtime();
    let mut s = r.state.lock().unwrap();
    let (player, seller, _) = setup(&r, &mut s, false);
    let name = s.sim.living.bots[0].name.clone();
    s.sessions.get_mut(&1).unwrap().target_id = Some(709);
    let mut out = vec![];
    r.on_speak(
        &mut s,
        1,
        CHAT_TELL,
        "Don't buff me".into(),
        Some(name.clone()),
        &mut out,
    );
    assert!(s.sessions[&1].buff_offer.is_none());
    r.on_speak(&mut s, 1, CHAT_TELL, "buff me".into(), Some(name), &mut out);
    let row = &s.sessions[&1];
    assert_eq!(row.target_id, Some(709));
    let quote = row.buff_offer.as_ref().unwrap();
    assert_eq!(quote.seller, seller);
    assert_eq!(quote.player, player);
    assert!(quote.price > 0 && !quote.spells.is_empty());
    assert_eq!(row.active_trade.as_ref().unwrap().partner_char_id, seller);
    assert_eq!(cash(&r, player), CASH);
    assert!(s.sim.parties.group_for_char(seller).is_none());
}
