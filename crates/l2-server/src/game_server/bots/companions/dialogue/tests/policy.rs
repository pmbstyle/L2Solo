use super::gear::{ask, party, setup_gear};
use super::*;
use crate::game_server::bots::{
    companions::{
        died,
        orders::{Motion, Overlay, Pull},
    },
    living_world::make_bot_with_class,
};

#[test]
fn combat_orders_require_the_real_leader_and_expire_or_clear_on_death() {
    let (_dir, rt) = setup_clan_runtime("dialogue-orders");
    let mut state = rt.state.lock().unwrap();
    let (id, owner, _) = setup_gear(&rt, &mut state);
    assert!(ask(&rt, &mut state, CHAT_TELL, id, "stance ranged").contains("leader"));
    party(&mut state, id, owner);
    let i = state.sim.living.by_id[&id];
    let attack = state.sim.living.bots[i]
        .profile
        .as_ref()
        .unwrap()
        .tactics
        .attacks
        .first()
        .expect("sword warrior attack")
        .skill
        .skill_id;
    let list = ask(&rt, &mut state, CHAT_TELL, id, "combat skills");
    assert!(list.contains(&format!("#{attack} ")), "{list}");
    let wrong = ask(&rt, &mut state, CHAT_TELL, id, "priority 999999 50");
    assert!(wrong.contains("learned"), "{wrong}");
    let failed = ask(
        &rt,
        &mut state,
        CHAT_TELL,
        id,
        &format!("priority {attack} 51"),
    );
    assert!(failed.contains("learned"), "{failed}");
    assert!(state.sim.living.bot_visibility.orders.overlay(id).is_none());
    let msg = ask(
        &rt,
        &mut state,
        party::CHAT_PARTY,
        id,
        "Polaris, стойка дальняя на 60с",
    );
    assert!(msg.contains("ranged"), "{msg}");
    let set = ask(
        &rt,
        &mut state,
        CHAT_TELL,
        id,
        &format!("priority {attack} -35"),
    );
    assert!(set.contains("-35"), "{set}");
    let desc = ask(&rt, &mut state, CHAT_TELL, id, "combat orders");
    assert!(desc.contains("ranged") && desc.contains("-35"), "{desc}");
    let p = state.sim.living.bot_visibility.orders.overlay(id).unwrap();
    let expiry = p.until;
    assert!(
        (59_000..=60_000).contains(&(expiry - crate::game_server::bots::chatter::clock(&state)))
    );
    assert_eq!(p.priorities, vec![(attack, -35.)]);
    ask(
        &rt,
        &mut state,
        CHAT_TELL,
        id,
        &format!("clear priority {attack}"),
    );
    assert!(
        state
            .sim
            .living
            .bot_visibility
            .orders
            .overlay(id)
            .unwrap()
            .priorities
            .is_empty()
    );
    assert!(ask(&rt, &mut state, CHAT_TELL, id, "assign puller").contains("bot"));
    assert_eq!(
        state.sim.living.bot_visibility.orders.rules(id).pull,
        Pull::Member(id)
    );
    ask(&rt, &mut state, CHAT_TELL, id, "unassign puller");
    assert_eq!(
        state.sim.living.bot_visibility.orders.rules(id).pull,
        Pull::Auto
    );
    ask(&rt, &mut state, CHAT_TELL, id, "stop pulling and return");
    assert_eq!(
        state.sim.living.bot_visibility.orders.rules(id).pull,
        Pull::Off
    );
    assert_eq!(
        state.sim.living.bot_visibility.orders.motion(id, 0),
        Motion::Follow
    );
    state
        .sim
        .living
        .bot_visibility
        .orders
        .expire_policies(expiry);
    assert_eq!(
        state.sim.living.bot_visibility.orders.rules(id).pull,
        Pull::Auto
    );
    assert!(state.sim.living.bot_visibility.orders.overlay(id).is_none());
    ask(&rt, &mut state, CHAT_TELL, id, "stance aggressive");
    died(&mut state, id);
    assert!(state.sim.living.bot_visibility.orders.overlay(id).is_none());
}
#[test]
fn a_priority_only_ranks_eligible_actions_and_never_unlocks_a_cooling_spell() {
    let (_dir, rt) = setup_clan_runtime("dialogue-eligible");
    let mut s = rt.state.lock().unwrap();
    let (id, _, _) = setup_gear(&rt, &mut s);
    let b = &s.sim.living.bots[s.sim.living.by_id[&id]];
    let mut t = b.profile.as_ref().unwrap().tactics.clone();
    let mut first = t.attacks[0];
    first.skill.range = 80.;
    first.skill.power = 200.;
    first.hp = 0.;
    first.skill.mp_cost = 15.;
    first.skill.magic = true;
    let mut second = first;
    second.skill.skill_id += 500;
    second.skill.range = 600.;
    t.attacks = vec![first, second];
    let preferred = second.skill.skill_id;
    let mut overlay = Overlay::default();
    assert!(overlay.weight(preferred, 50.));
    let choose = |mp, silenced, allowed| {
        t.choose_attack(
            b,
            b.hp,
            mp,
            0.,
            silenced,
            |n| allowed || n != preferred,
            crate::game_server::bots::tactics::Aim { policy: Some(&overlay), distance: 40., ..Default::default() },
        )
        .map(|a| a.skill.skill_id)
    };
    assert_eq!(choose(100., false, true), Some(preferred));
    assert_eq!(choose(100., false, false), Some(first.skill.skill_id));
    assert_eq!(choose(10., false, true), None);
    assert_eq!(choose(100., true, true), None);
    assert_eq!(
        t.attack(b, b.hp, 100., 0., false, |_| true)
            .unwrap()
            .skill
            .skill_id,
        first.skill.skill_id
    );
}

#[test]
fn buff_policy_only_changes_the_requested_learned_effect() {
    let (_dir, rt) = setup_clan_runtime("dialogue-buff");
    let mut state = rt.state.lock().unwrap();
    let actor = spawn_clan_player(&rt, &mut state, 1, "listener", "Listener", 40);
    let mut b = make_bot_with_class(
        &rt.world_data,
        &[],
        &rt.store,
        55,
        "human",
        55,
        Some(62),
        1000,
        78,
        Some(17),
        None,
        None,
    )
    .unwrap();
    b.name = "Polaris".into();
    b.activity = "party_companion".into();
    b.phase = "hot".into();
    b.errand = None;
    let id = b.id;
    let spells = b
        .profile
        .as_ref()
        .unwrap()
        .tactics
        .buffs
        .iter()
        .filter(|v| !v.self_only)
        .take(2)
        .map(|v| std::sync::Arc::clone(&v.template))
        .collect::<Vec<_>>();
    assert_eq!(spells.len(), 2);
    state.sim.living.add_bot(b);
    state.sessions.get_mut(&1).unwrap().known_bots.insert(id);
    party(&mut state, id, actor);
    for sp in &spells {
        let reply = ask(
            &rt,
            &mut state,
            CHAT_TELL,
            id,
            &format!("buff deny {}", sp.id),
        );
        assert!(reply.contains(&sp.name), "{reply}");
    }
    ask(
        &rt,
        &mut state,
        CHAT_TELL,
        id,
        &format!("buff allow {}", spells[0].name),
    );
    let row = state.sim.living.bot_visibility.orders.overlay(id).unwrap();
    assert_eq!(row.excluded, vec![spells[1].key.clone()]);
    let wrong = ask(
        &rt,
        &mut state,
        CHAT_TELL,
        id,
        "buff deny a totally unknown effect",
    );
    assert!(wrong.contains("don't know"));
    ask(&rt, &mut state, CHAT_TELL, id, "reset combat orders");
    assert!(state.sim.living.bot_visibility.orders.overlay(id).is_none());
}
