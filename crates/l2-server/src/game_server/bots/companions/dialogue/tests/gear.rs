use super::*;
use crate::game_server::bots::living_world::make_bot_with_class;

pub(super) fn setup_gear(rt: &GameRuntime, s: &mut WorldState) -> (i64, i64, i64) {
    let player = spawn_clan_player(rt, s, 1, "listener", "Listener", 5);
    let mut b = make_bot_with_class(
        &rt.world_data,
        &[],
        &rt.store,
        50,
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
    let id = b.id;
    let mut db = rt.store.lock().unwrap();
    let sword = db
        .load_items(id)
        .unwrap()
        .into_iter()
        .find(|i| i.equipped && matches!(i.slot, 7 | 14))
        .unwrap();
    let spare = db
        .add_item(
            id,
            AddItemSpec {
                self_id: sword.self_id,
                name: sword.name,
                amount: 1,
                enchant: 3,
                slot: 0,
                stackable: false,
            },
        )
        .unwrap();
    let object = spare
        .iter()
        .find(|i| i.self_id == sword.self_id && !i.equipped && i.enchant == 3)
        .unwrap()
        .id;
    profile::refresh(
        &mut b,
        &rt.world_data,
        profile::Kit {
            items: db.load_items(id).unwrap(),
            skills: db.skills_for_character(id),
        },
        &[],
        true,
    );
    b.phase = "hot".into();
    b.activity = "party_companion".into();
    b.name = "Polaris".into();
    b.errand = None;
    s.sim.living.add_bot(b);
    s.sessions.get_mut(&1).unwrap().known_bots.insert(id);
    (id, player, object)
}
pub(in crate::game_server::bots) fn party(s: &mut WorldState, id: i64, player: i64) {
    let pid = s
        .sim
        .parties
        .insert_test_party(player, 0, &[(player, "Listener"), (id, "Polaris")]);
    s.sessions.get_mut(&1).unwrap().party_id = Some(pid);
}
pub(in crate::game_server::bots) fn ask(
    rt: &GameRuntime,
    s: &mut WorldState,
    kind: i32,
    id: i64,
    text: &str,
) -> String {
    let mut out = vec![];
    s.sessions.get_mut(&1).unwrap().recent_chat_ms.clear();
    rt.on_speak(
        s,
        1,
        kind,
        text.into(),
        (kind == CHAT_TELL).then(|| "polaris".into()),
        &mut out,
    );
    out.iter()
        .filter_map(|cmd| {
            let OutboundCmd::Send(1, frame) = cmd else {
                return None;
            };
            let body = unframe_body(frame).unwrap();
            if body[0] != 0x4a {
                return None;
            }
            let mut r = PacketReader::new(&body);
            if r.read_d().unwrap() != id as i32 {
                return None;
            }
            assert_eq!(r.read_d().unwrap(), kind);
            assert_eq!(r.read_s().unwrap(), "Polaris");
            Some(r.read_s().unwrap())
        })
        .collect::<Vec<_>>()
        .join(" ")
}
#[test]
fn only_the_leader_can_choose_and_the_committed_object_updates_the_party_kit() {
    let (_dir, rt) = setup_clan_runtime("dialogue-gear");
    let mut s = rt.state.lock().unwrap();
    let (id, player, item) = setup_gear(&rt, &mut s);
    let denied = ask(&rt, &mut s, CHAT_TELL, id, "equip best");
    assert!(denied.contains("leader"), "{denied}");
    party(&mut s, id, player);
    // A menu is a bounded, read-only operation, even while the writer is locked.
    let db = rt.store.lock().unwrap();
    let menu = ask(&rt, &mut s, party::CHAT_PARTY, id, "Polaris, что надеть?");
    assert!(menu.contains("надень 1") && menu.contains("+3"), "{menu}");
    let busy = ask(&rt, &mut s, CHAT_TELL, id, "equip 1");
    assert!(busy.contains("can't change"), "{busy}");
    assert!(
        !db.load_items(id)
            .unwrap()
            .iter()
            .find(|i| i.id == item)
            .unwrap()
            .equipped
    );
    drop(db);
    let equipped = ask(&rt, &mut s, CHAT_TELL, id, "надень 1");
    assert!(
        equipped.contains("Надеваю") && equipped.contains("+3"),
        "{equipped}"
    );
    let rows = rt.store.lock().unwrap().load_items(id).unwrap();
    assert!(rows.iter().any(|r| r.id == item && r.equipped));
    assert_eq!(
        rows.iter()
            .filter(|r| r.equipped && matches!(r.slot, 7 | 14))
            .count(),
        1
    );
    let b = &s.sim.living.bots[s.sim.living.by_id[&id]];
    assert_eq!(b.profile.as_ref().unwrap().kit.items, rows);
    assert!(ask(&rt, &mut s, CHAT_TELL, id, "equip 1").contains("again"));
    assert!(ask(&rt, &mut s, CHAT_TELL, id, "equip best").contains("can't change"));
}
#[test]
fn changed_enchantment_rolls_back_the_whole_choice_and_optimization_replans() {
    let (_dir, rt) = setup_clan_runtime("dialogue-gear-stale");
    let mut s = rt.state.lock().unwrap();
    let (id, player, item) = setup_gear(&rt, &mut s);
    party(&mut s, id, player);
    let menu = ask(&rt, &mut s, CHAT_TELL, id, "gear upgrades");
    assert!(menu.contains("+3"), "{menu}");
    let before = {
        let mut db = rt.store.lock().unwrap();
        db.set_item_enchant(id, item, 2).unwrap();
        db.load_items(id).unwrap()
    };
    let busy = ask(&rt, &mut s, CHAT_TELL, id, "equip 1");
    assert!(busy.contains("can't change"), "{busy}");
    assert_eq!(rt.store.lock().unwrap().load_items(id).unwrap(), before);
    let i = s.sim.living.by_id[&id];
    {
        let db = rt.store.lock().unwrap();
        profile::refresh(
            &mut s.sim.living.bots[i],
            &rt.world_data,
            profile::Kit {
                items: before,
                skills: db.skills_for_character(id),
            },
            &[],
            false,
        );
    }
    s.sim.living.bots[i].dead = true;
    assert!(ask(&rt, &mut s, CHAT_TELL, id, "equip best").contains("can't change"));
    s.sim.living.bots[i].dead = false;
    let changed = ask(&rt, &mut s, CHAT_TELL, id, "optimize equipment");
    assert!(changed.contains("Changed 1"), "{changed}");
    assert!(
        rt.store
            .lock()
            .unwrap()
            .load_items(id)
            .unwrap()
            .iter()
            .any(|i| i.id == item && i.equipped && i.enchant == 2)
    );
}
#[test]
fn long_names_do_not_create_invisible_options() {
    let mut line = String::new();
    let mut visible = 0;
    for i in 0..16 {
        let before = line.clone();
        if !super::super::append_choice(
            &mut line,
            format_args!("{}. длинное название доспехов 🛡️ ", i + 1),
        ) {
            assert_eq!(line, before);
            break;
        }
        visible += 1;
    }
    assert!((1..16).contains(&visible));
    assert!(
        !chat_text_split_for_tell(&line, None, None)
            .last()
            .unwrap()
            .ends_with("...")
    );
}
