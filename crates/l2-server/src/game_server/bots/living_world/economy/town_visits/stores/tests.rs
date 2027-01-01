use super::super::tests::{FIELD, GIRAN, flush, place, shopping};
use super::*;
use crate::game_server::{
    GameRuntime,
    bots::{
        companions::dialogue::tests::gifts::{durable, total},
        living_world::{AfkBotShop, make_bot_with_class},
    },
    clan::tests::{setup_clan_runtime, spawn_clan_player},
    private_store::{PRIVATE_STORE_SELL, PlayerPrivateStore, PrivateStoreSellItem},
};
use crate::persistence::{AddItemSpec, NewAfkTradeLineSpec, NewAfkTradeShopSpec, stalls::Source};
const STAND: Point = (81300, 147900, -3466);
const PRICE: i64 = 55;

fn add(rt: &GameRuntime, seller: i64, item: u32, enchant: i16) -> i64 {
    let wire = &rt.world_data.item_wire[&item];
    rt.store
        .lock()
        .unwrap()
        .add_item(
            seller,
            AddItemSpec {
                self_id: item,
                name: wire.name.clone(),
                amount: 1,
                slot: wire.slot as i32,
                enchant,
                stackable: false,
            },
        )
        .unwrap()
        .pop()
        .unwrap()
        .id
}

fn player(rt: &GameRuntime, s: &mut WorldState, item: u32) -> i64 {
    let seller = spawn_clan_player(rt, s, 2, "playervendor", "PlayerVendor", 5);
    let object = add(rt, seller, item, 3);
    let c = s.sessions.get_mut(&2).unwrap();
    c.actor.as_mut().unwrap().private_store_type = PRIVATE_STORE_SELL;
    c.private_store = Some(PlayerPrivateStore {
        store_type: PRIVATE_STORE_SELL,
        revision: 6,
        items: vec![PrivateStoreSellItem {
            object_id: object,
            self_id: item,
            count: 1,
            price: PRICE,
            enchant: 3,
        }],
        ..Default::default()
    });
    place(s, seller, STAND);
    seller
}
fn gear(rt: &GameRuntime, s: &WorldState, slot: usize) -> u32 {
    let l = &s.sim.living;
    let q = Basket::default()
        .select(&rt.world_data, l, &l.bots[slot], "Giran")
        .unwrap();
    assert!(q.price > PRICE);
    q.id
}
fn follow(rt: &GameRuntime, s: &mut WorldState, now: i64) {
    advance(&rt.world_data, s, Some(&rt.store), now, &mut Vec::new())
}
fn quote(s: &WorldState, id: i64) -> Quote {
    let c = s.sim.living.town_visits.followers[&id].goal.unwrap();
    assert_eq!(c.at, STAND);
    let Task::Market(q) = c.purpose else {
        panic!("market expected")
    };
    q
}
#[test]
fn a_player_receives_real_adena_once_and_the_escort_gets_the_advertised_enchant() {
    let (_d, rt) = setup_clan_runtime("party-live-sale");
    let mut s = rt.state.lock().unwrap();
    let (id, _, slot, money) = shopping(&rt, &mut s);
    let now = s.epoch_now_ms();
    flush(&rt, &mut s, now);
    let item = gear(&rt, &s, slot);
    let seller = player(&rt, &mut s, item);
    let before = total(&rt, seller, 57);
    let old = total(&rt, seller, item);
    let original = total(&rt, id, item);
    follow(&rt, &mut s, now);
    let q = quote(&s, id);
    assert_eq!(q.owner, seller);
    assert_eq!(total(&rt, seller, 57), before);
    place(&mut s, id, STAND);
    follow(&rt, &mut s, now + 1000);
    assert_eq!(total(&rt, seller, 57), before + PRICE);
    assert_eq!(total(&rt, seller, item), old - 1);
    assert_eq!(total(&rt, id, item), original + 1);
    assert_eq!(durable(&rt, id), money - PRICE);
    assert_eq!(s.sim.living.bots[slot].adena, money - PRICE);
    assert_eq!(s.sim.living.work.counter_trades, 1);
    assert!(s.sessions[&2].private_store.is_none());
    flush(&rt, &mut s, now + 2000);
    let received = rt.store.lock().unwrap().load_items(id).unwrap();
    assert_eq!(
        received
            .iter()
            .filter(|i| i.self_id == item && i.enchant == 3 && !i.equipped)
            .count(),
        1
    );
    let object = received
        .iter()
        .find(|i| i.self_id == item && i.enchant == 3 && !i.equipped)
        .unwrap()
        .id;
    let (tx, rx) = std::sync::mpsc::channel();
    s.sim.living.persist_tx = Some(tx);
    follow(&rt, &mut s, now + 3000);
    let PersistCmd::Save(batch) = rx.try_recv().unwrap() else {
        panic!("gear")
    };
    batch.execute(&rt.store);
    let l = &mut s.sim.living;
    l.finish_checkpoint(true);
    l.reload_committed_kits(&rt.world_data, &mut rt.store.lock().unwrap());
    assert!(
        l.bots[slot]
            .profile
            .as_ref()
            .unwrap()
            .kit
            .items
            .iter()
            .any(|r| r.id == object && r.equipped && r.enchant == 3)
    );
    assert_eq!(total(&rt, seller, 57), before + PRICE);
    assert_eq!(durable(&rt, id), money - PRICE);
}

#[test]
fn old_revisions_price_switches_packs_and_uncommitted_wallets_cannot_settle() {
    let (_d, rt) = setup_clan_runtime("party-swap-guard");
    let mut s = rt.state.lock().unwrap();
    let (id, _, slot, money) = shopping(&rt, &mut s);
    let now = s.epoch_now_ms();
    flush(&rt, &mut s, now);
    let item = gear(&rt, &s, slot);
    let seller = player(&rt, &mut s, item);
    let before = total(&rt, seller, 57);
    let old = total(&rt, seller, item);
    let mut t = now;
    for mode in 0..6 {
        let store = s
            .sessions
            .get_mut(&2)
            .unwrap()
            .private_store
            .as_mut()
            .unwrap();
        store.package_sale = false;
        store.items[0].price = PRICE;
        place(&mut s, id, GIRAN);
        place(&mut s, seller, STAND);
        s.sim.living.bots[slot].adena = money;
        follow(&rt, &mut s, t);
        quote(&s, id);
        place(&mut s, id, STAND);
        let store = s
            .sessions
            .get_mut(&2)
            .unwrap()
            .private_store
            .as_mut()
            .unwrap();
        match mode {
            0 => store.revision += 1,
            1 => store.items[0].price += 1,
            2 => store.package_sale = true,
            3 => place(&mut s, seller, FIELD),
            4 => s.sim.living.bots[slot].adena -= 10,
            _ => {
                rt.store
                    .lock()
                    .unwrap()
                    .set_item_enchant(seller, store.items[0].object_id, 4)
                    .unwrap();
            }
        }
        follow(&rt, &mut s, t + 1000);
        assert_eq!(s.sim.living.work.counter_trades, 0, "case {mode}");
        assert_eq!(total(&rt, seller, 57), before);
        assert_eq!(total(&rt, seller, item), old);
        assert_eq!(durable(&rt, id), money);
        t += 63000;
    }
}

#[test]
fn a_visible_bot_stall_consumes_the_escrowed_line_and_closes_once() {
    let (_d, rt) = setup_clan_runtime("party-stall-sale");
    let mut s = rt.state.lock().unwrap();
    let (id, _, slot, money) = shopping(&rt, &mut s);
    let now = s.epoch_now_ms();
    let item = gear(&rt, &s, slot);
    let w = &rt.world_data;
    let mut b = make_bot_with_class(
        w,
        &[],
        &rt.store,
        51,
        "human",
        50,
        Some(32),
        1000,
        78,
        Some(1),
        None,
        None,
    )
    .unwrap();
    let seller = b.id;
    b.phase = "hot".into();
    b.activity = "merchant".into();
    b.karma = 0;
    b.adena = 800;
    b.dead = false;
    b.hp = b.max_hp;
    b.errand = None;
    bot_visibility::seed_bot_with_tracked_cp_for_test(
        w,
        &mut s,
        seller as u32,
        50,
        100.,
        100.,
        0.,
        0.,
    );
    let i = s.sim.living.by_id[&seller];
    s.sim.living.bots[i] = b;
    place(&mut s, seller, STAND);
    flush(&rt, &mut s, now);
    let object = add(&rt, seller, item, 0);
    let wire = &w.item_wire[&item];
    let spec = NewAfkTradeShopSpec {
        owner_id: seller,
        store_type: 1,
        title: "Gear".into(),
        town: "Giran".into(),
        loc_x: STAND.0,
        loc_y: STAND.1,
        loc_z: STAND.2,
        head: 0,
        package_sale: false,
        escrow_adena: 0,
        owner_adena_snapshot: Some(800),
        lines: vec![NewAfkTradeLineSpec {
            self_id: item,
            name: wire.name.clone(),
            count: 1,
            price: PRICE,
            enchant: 0,
            slot: wire.slot as i32,
            stackable: false,
        }],
    };
    let opened = rt
        .store
        .lock()
        .unwrap()
        .open_bot_store_with_stock(&spec, Some(&[Source::Bag(object)]), now)
        .unwrap();
    let row = opened.shop;
    let b = &mut s.sim.living.bots[i];
    b.merchant_title = Some(row.title.clone());
    b.adena = opened.owner_adena;
    b.afk_shop = Some(AfkBotShop {
        city: None,
        shop_id: row.id,
        store_type: 1,
        title: row.title,
        package_sale: false,
        escrow_adena: 0,
        revision: row.revision,
        lines: row.lines,
    });
    let original = total(&rt, id, item);
    follow(&rt, &mut s, now);
    assert_eq!(quote(&s, id).owner, seller);
    place(&mut s, id, STAND);
    follow(&rt, &mut s, now + 1000);
    assert_eq!(s.sim.living.work.counter_trades, 1);
    assert_eq!(durable(&rt, id), money - PRICE);
    assert_eq!(durable(&rt, seller), 800 + PRICE);
    assert_eq!(total(&rt, id, item), original + 1);
    assert!(s.sim.living.bots[i].afk_shop.is_none());
    assert!(
        rt.store
            .lock()
            .unwrap()
            .load_active_afk_trade_shops()
            .unwrap()
            .is_empty()
    );
    flush(&rt, &mut s, now + 2000);
    assert_eq!(durable(&rt, seller), 800 + PRICE);
    assert_eq!(total(&rt, id, item), original + 1);
}
