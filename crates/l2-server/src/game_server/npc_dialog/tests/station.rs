use super::*;
use crate::persistence::AddItemSpec;

fn html(out: &[OutboundCmd]) -> String {
    let packets = extract_packets(out);
    let body = packets.iter().find(|p| p[0] == 0x0f).unwrap();
    decode_npc_html(body).1
}

#[test]
fn player_can_confirm_one_quoted_object_with_fee_but_not_replay_or_swap_it() {
    let (_temp, r, conn, npc) = test_runtime_with_real_data();
    let mut s = r.state.lock().unwrap();
    s.npc_world.npcs.get_mut(&npc).unwrap().template =
        std::sync::Arc::clone(&r.world_data.npc_templates[&90001]);
    let owner = s.sessions[&conn].actor.as_ref().unwrap().char_id;
    let add = |n| {
        r.store
            .lock()
            .unwrap()
            .add_item(
                owner,
                AddItemSpec {
                    self_id: 129,
                    name: "Sword of Revolution".into(),
                    stackable: false,
                    enchant: 0,
                    slot: 7,
                    amount: n,
                },
            )
            .unwrap()
    };
    let rows = add(7);
    let object = rows[0].id;
    let preview = format!("crystallization-station preview {object}");
    let mut out = Vec::new();
    r.on_html_link(&mut s, conn, &preview, &mut out);
    assert!(s.sessions[&conn].crystal_offer.is_none());
    out.clear();
    on_npc_talk(&r.world_data, &r.store, &mut s, conn, npc, &mut out);
    let menu = html(&out);
    assert_eq!(menu.matches("crystallization-station preview").count(), 6);
    assert!(menu.contains("crystallization-station page 1"));
    let send = |state: &mut WorldState, link: &str| {
        let mut out = Vec::new();
        r.on_html_link(state, conn, link, &mut out);
        out
    };
    let page = html(&send(&mut s, "crystallization-station page 1"));
    assert_eq!(page.matches("crystallization-station preview").count(), 1);
    let offer = |state: &mut WorldState| {
        let h = html(&send(state, &preview));
        assert!(h.contains("You receive 2163"));
        let link = h
            .split("bypass -h ")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        assert!(link.starts_with("crystallization-station apply "));
        link.to_owned()
    };
    let cancelled = offer(&mut s);
    send(&mut s, "crystallization-station");
    send(&mut s, &cancelled);
    let token = offer(&mut s);
    assert_ne!(cancelled, token);
    let pos = s.hot_world.get_entity(owner as u32).unwrap();
    let (x, y, z) = (pos.x, pos.y, pos.z);
    s.hot_world.set_position(owner as u32, x + 210., y, z);
    send(&mut s, &token);
    assert!(s.sessions[&conn].crystal_offer.is_none());
    s.hot_world.set_position(owner as u32, x, y, z);
    let stale = offer(&mut s);
    r.store
        .lock()
        .unwrap()
        .set_item_enchant(owner, object, 1)
        .unwrap();
    send(&mut s, &stale);
    let rows = r.store.lock().unwrap().load_items(owner).unwrap();
    assert_eq!(rows.iter().filter(|r| r.self_id == 129).count(), 7);
    assert!(!rows.iter().any(|r| r.self_id == 1458));
    r.store
        .lock()
        .unwrap()
        .set_item_enchant(owner, object, 0)
        .unwrap();
    let token = offer(&mut s);
    let reply = html(&send(&mut s, &token));
    assert!(reply.contains("You received 2163"));
    send(&mut s, &token);
    let rows = r.store.lock().unwrap().load_items(owner).unwrap();
    assert_eq!(rows.iter().filter(|r| r.self_id == 129).count(), 6);
    assert!(!rows.iter().any(|r| r.id == object));
    assert_eq!(
        rows.iter().find(|r| r.self_id == 1458).unwrap().amount,
        2163
    );
}
