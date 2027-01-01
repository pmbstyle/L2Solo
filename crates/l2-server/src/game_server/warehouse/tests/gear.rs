use super::*;
use crate::game_server::bots::living_world::{deposits, make_bot};
use crate::game_server::trade::ActiveTrade;

#[test]
fn player_deposit_equips_only_its_receipt_and_speaks_once_after_the_trade() {
    let (_tmp, runtime, conn, player, keeper) = setup_wilford_runtime();
    let mut state = runtime.state.lock().unwrap();
    state.sim.config.bot_population.enabled = true;
    state.sim.config.bot_population.clan_chat_enabled = true;
    state.sim.config.clan_simulation.enabled = false;
    let mut b = make_bot(
        &runtime.world_data,
        &[],
        &runtime.store,
        7,
        "human",
        7,
        Some(55),
        1000,
        78,
    )
    .unwrap();
    b.phase = "cold".into();
    b.party_id = None;
    b.activity = "hunting".into();
    b.merchant_title = None;
    let id = b.id;
    let (clan, helmet, old, deposit) = {
        let mut db = runtime.store.lock().unwrap();
        let clan = db.create_clan("HumanClan", player).unwrap().id;
        db.set_clan_level(clan, 1).unwrap();
        db.conn_execute_for_test(&format!("INSERT INTO clan_simulation_clans(clanId,mode,createdAt,updatedAt)
            VALUES({clan},'player_managed',1,1) ON CONFLICT(clanId) DO UPDATE SET mode='player_managed'"));
        assert!(db.add_clan_member(id, clan, 0).unwrap());
        let old = db
            .load_items(id)
            .unwrap()
            .into_iter()
            .find(|r| r.slot == 6 && r.equipped);
        let helmet = old.as_ref().map_or(519, |r| r.self_id);
        db.conn_execute_for_test(&format!("INSERT INTO clan_warehouse_items(clanId,selfId,amount,enchant) VALUES({clan},{helmet},1,10),({clan},57,123456,0)"));
        let deposit = db
            .add_item(
                player,
                AddItemSpec {
                    self_id: helmet,
                    name: runtime.world_data.item_wire[&helmet].name.clone(),
                    amount: 1,
                    enchant: 3,
                    slot: 0,
                    stackable: false,
                },
            )
            .unwrap()
            .into_iter()
            .find(|r| r.self_id == helmet)
            .unwrap()
            .id;
        (clan, helmet, old, deposit)
    };
    b.clan_id = clan;
    state.sim.living.add_bot(b);
    let actor = state
        .sessions
        .get_mut(&conn)
        .unwrap()
        .actor
        .as_mut()
        .unwrap();
    actor.clan_id = clan;
    actor.clan_privileges = l2_clan_core::lifecycle::CLAN_PRIV_ALL;
    let mut out = vec![];
    crate::game_server::npc_dialog::on_npc_talk(
        &runtime.world_data,
        &runtime.store,
        &mut state,
        conn,
        keeper,
        &mut out,
    );
    handle_bypass_warehouse(
        &runtime,
        &mut state,
        conn,
        &["warehouse", "clan-deposit"],
        &mut out,
    );
    assert!(extract_packets(&out).iter().any(|p| p[0] == 0x41));
    // Another session is holding a trade with this member.
    let mut other = ConnSession::new([0; 8]);
    other.active_trade = Some(ActiveTrade {
        partner_char_id: id,
        ..Default::default()
    });
    state.sessions.insert(99, other);
    out.clear();
    runtime.on_warehouse_deposit(&mut state, conn, Some(vec![deposit as i32, 1]), &mut out);
    assert!(extract_packets(&out).iter().all(|p| p[0] != 0x4a));
    let now = state.epoch_now_ms() + 5000;
    {
        let db = runtime.store.lock().unwrap();
        let a = db
            .pending_clan_gear(Some(clan), now)
            .unwrap()
            .expect("durable receipt");
        assert_eq!(a.lot.enchant, 3);
        assert!(
            !db.load_items(player)
                .unwrap()
                .iter()
                .any(|r| r.id == deposit)
        );
        assert!(
            !db.load_items(id)
                .unwrap()
                .iter()
                .any(|r| r.self_id == helmet && r.enchant == 3)
        );
    }
    state.sessions.remove(&99);
    out.clear();
    runtime.store.lock().unwrap().conn_execute_for_test(
        "UPDATE clan_actions SET availableAt=0 WHERE status='pending' AND actionType='warehouse'",
    );
    deposits::deposited(
        &runtime.world_data,
        &runtime.store,
        &mut state,
        clan,
        &mut out,
    );
    {
        let db = runtime.store.lock().unwrap();
        assert!(db.pending_clan_gear(None, now + 120_000).unwrap().is_none());
        let kit = db.load_items(id).unwrap();
        assert!(
            kit.iter()
                .any(|r| r.self_id == helmet && r.enchant == 3 && r.slot == 6 && r.equipped)
        );
        let rows = db.fetch_clan_warehouse_items(player, clan).unwrap();
        assert_eq!(
            rows.iter().find(|r| r.self_id == 57).unwrap().amount,
            123456
        );
        assert!(rows.iter().any(|r| r.self_id == helmet && r.enchant == 10));
        assert!(!rows.iter().any(|r| r.self_id == helmet && r.enchant == 3));
        if let Some(before) = old {
            assert!(
                rows.iter()
                    .any(|r| r.self_id == before.self_id && r.enchant == before.enchant)
            );
        }
        assert!(!db.clan_allows_simulation(clan));
    }
    deposits::announce(&runtime.world_data, &mut state, &mut out);
    deposits::announce(&runtime.world_data, &mut state, &mut out);
    let packets = extract_packets(&out);
    let chat = packets.iter().filter(|p| p[0] == 0x4a).collect::<Vec<_>>();
    assert_eq!(chat.len(), 1);
    assert_eq!(
        i32::from_le_bytes(chat[0][1..5].try_into().unwrap()),
        id as i32
    );
    assert_eq!(i32::from_le_bytes(chat[0][5..9].try_into().unwrap()), 4);
    assert!(chat[0][9..].windows(4).any(|p| p == [b'+', 0, b'3', 0]));
}
