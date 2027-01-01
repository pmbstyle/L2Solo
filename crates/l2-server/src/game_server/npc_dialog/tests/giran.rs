use super::*;
use crate::persistence::{
    AddItemSpec,
    giran_mammon::{Exchange, options},
};

#[test]
fn all_unseal_options_are_real_single_item_upgrades_and_preserve_the_slot() {
    let (_temp, r, _, _) = test_runtime_with_real_data();
    let w = &r.world_data;
    let mut pairs = std::collections::HashSet::new();
    for (&id, source) in &w.item_wire {
        for recipe in options(id) {
            let product = recipe.product_id;
            let to = &w.item_wire[&product];
            assert!(pairs.insert((id, product)));
            assert_eq!(source.slot, to.slot, "{id} -> {product}");
            assert!(!source.stackable && !to.stackable);
            assert!(matches!(
                recipe.style.as_deref(),
                None | Some("heavy" | "robe" | "light")
            ));
            assert!(options(product).is_empty());
        }
    }
    assert_eq!(pairs.len(), 92);
}

#[test]
fn no_remote_exchange_no_replays_and_no_access_through_the_event_forge() {
    let (_temp, r, cid, npc) = test_runtime_with_real_data();
    let mut s = r.state.lock().unwrap();
    let w = &r.world_data;
    let owner = s.sessions[&cid].actor.as_ref().unwrap().char_id;
    let items = r
        .store
        .lock()
        .unwrap()
        .add_item(
            owner,
            AddItemSpec {
                self_id: 612,
                amount: 3,
                slot: w.item_wire[&612].slot as i32,
                stackable: false,
                enchant: 7,
                name: w.item_wire[&612].name.clone(),
            },
        )
        .unwrap();
    let obj = items[0].id;
    let send = |s: &mut WorldState, link: &str| {
        let mut out = Vec::new();
        r.on_html_link(s, cid, link, &mut out);
        out
    };
    let load = || {
        r.store
            .lock()
            .unwrap()
            .load_items(owner)
            .unwrap()
            .into_iter()
            .find(|row| row.id == obj)
            .unwrap()
    };
    let link = format!("mammon-unseal exchange {obj} 5711");
    send(&mut s, &link);
    assert_eq!(load().self_id, 612);
    s.npc_world.npcs.get_mut(&npc).unwrap().template =
        std::sync::Arc::clone(&w.npc_templates[&8126]);
    on_npc_talk(w, &r.store, &mut s, cid, npc, &mut vec![]);
    send(&mut s, &link);
    assert_eq!(load().self_id, 612);
    s.npc_world.npcs.get_mut(&npc).unwrap().template =
        std::sync::Arc::clone(&w.npc_templates[&90003]);
    let mut out = Vec::new();
    on_npc_talk(w, &r.store, &mut s, cid, npc, &mut out);
    let pkts = extract_packets(&out);
    let html = decode_npc_html(pkts.iter().find(|p| p[0] == 0x0f).unwrap()).1;
    assert!(
        html.contains(&link) && html.contains("mammon-unseal page 1"),
        "{html}"
    );
    send(&mut s, &format!("mammon-unseal exchange {obj} 57"));
    assert_eq!(load().self_id, 612);
    let stale = Exchange::prepare(w, &load(), 5710).unwrap();
    let _ = send(&mut s, &link);
    let item = load();
    assert_eq!(item.self_id, 5711);
    assert_eq!(item.name, w.item_wire[&5711].name);
    assert_eq!(item.enchant, 7);
    assert_eq!(item.amount, 1);
    send(&mut s, &link);
    assert!(
        r.store
            .lock()
            .unwrap()
            .unseal_in_giran(owner, stale)
            .is_err()
    );
    assert_eq!(load(), item);
    let remaining = r.store.lock().unwrap().load_items(owner).unwrap();
    assert_eq!(remaining.iter().filter(|r| r.self_id == 612).count(), 2);
    assert_eq!(remaining.iter().filter(|r| r.self_id == 5711).count(), 1);
}
