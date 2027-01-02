mod recall;
use super::*;
use crate::game_server::{
    bots::bot_visibility::tests::make_test_bot,
    clan::tests::{setup_clan_runtime, spawn_clan_player},
};
use crate::persistence::NewCharacterSpec;
use companions::orders::Motion;

pub(super) fn seed(
    rt: &GameRuntime,
    state: &mut WorldState,
    n: usize,
) -> (control::Owner, Vec<i64>) {
    let id = spawn_clan_player(rt, state, 1, "captain", "Captain", 30);
    let clan = rt
        .store
        .lock()
        .unwrap()
        .create_clan("Hawks", id)
        .unwrap()
        .id;
    state
        .sessions
        .get_mut(&1)
        .unwrap()
        .actor
        .as_mut()
        .unwrap()
        .clan_id = clan;
    let owner = control::player(state, 1).unwrap();
    assert!(owner.authorized(rt));
    let mut bots = vec![];
    for index in 0..n {
        let name = format!("Hawk{index}");
        let username = format!("bot_hawk{index}");
        let mut db = rt.store.lock().unwrap();
        db.ensure_account(&username, "pw").unwrap();
        let member = db
            .create_character(NewCharacterSpec {
                username,
                name: name.clone(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 30,
                hp: 300.,
                max_hp: 300.,
                mp: 100.,
                max_mp: 100.,
                cp: 50.,
                max_cp: 50.,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap()
            .id;
        assert!(db.add_clan_member(member, clan, 0).unwrap());
        drop(db);
        let mut b = make_test_bot(&rt.world_data, 0, 8100, 9000, 0);
        b.id = member;
        b.name = name;
        b.level = 30;
        b.clan_id = clan;
        b.phase = "cold".into();
        state.sim.living.add_bot(b);
        bots.push(member);
    }
    control::add_main(rt, state, owner, bots[0], 3, &mut vec![]).unwrap();
    (owner, bots)
}
fn cmd(rt: &GameRuntime, s: &mut WorldState, line: &str) {
    let mut out = vec![];
    // Each command models a separate UI action outside the chat flood window.
    s.sessions.get_mut(&1).unwrap().recent_chat_ms.clear();
    rt.on_speak(s, 1, 0, line.into(), None, &mut out);
    assert!(!out.is_empty(), "{line}");
}

#[test]
fn numbered_parties_keep_own_rosters_and_session_lifetime() {
    let (_dir, rt) = setup_clan_runtime("aux-roster");
    let mut s = rt.state.lock().unwrap();
    let (owner, b) = seed(&rt, &mut s, 14);
    let main = owner.main(&s).unwrap();
    cmd(&rt, &mut s, ".createparty Hawk1");
    let p = s.sim.parties.number(owner.id, 1).unwrap();
    for i in 2..=10 {
        cmd(&rt, &mut s, &format!(".invite-p1 Hawk{i}"))
    }
    assert_eq!(s.sim.parties.members_of(p).unwrap(), &b[1..10]);
    assert_eq!(s.sim.parties.groups[&p].roster.distribution(), 3);
    assert_eq!(
        s.sim.living.bots[10].phase, "cold",
        "failed invite has no side effects"
    );
    cmd(&rt, &mut s, ".createparty Hawk10");
    cmd(&rt, &mut s, ".createparty Hawk11");
    cmd(&rt, &mut s, ".invite-p2 Hawk1");
    cmd(&rt, &mut s, ".invite-p2 Hawk0");
    assert_eq!(s.sim.parties.auxiliary(owner.id).len(), 3);
    assert!(s.sim.parties.same_command(b[1], b[11]));
    assert!(s.sim.parties.in_same_command_channel(owner.id, b[11]));
    assert!(s.sim.parties.command_channel_for_char(b[11]).is_none());
    cmd(&rt, &mut s, ".leader-p1 Hawk2");
    assert_eq!(s.sim.parties.groups[&p].roster.leader(), b[2]);
    cmd(&rt, &mut s, ".dismiss-p1");
    assert_eq!(s.sim.parties.members_of(p), None);
    let p2 = s.sim.parties.number(owner.id, 2).unwrap();
    assert_eq!(s.sim.parties.members_of(p2), Some(&b[10..11]));
    cmd(&rt, &mut s, ".invite-p2 Hawk2");
    cmd(&rt, &mut s, ".kick-p2 Hawk10");
    assert_eq!(s.sim.parties.groups[&p2].roster.leader(), b[2]);
    assert_eq!(s.sim.parties.members_of(main).unwrap(), &[owner.id, b[0]]);
    s.sim.living.bots[2].dead = true;
    tick_party(&mut s, 100, &mut vec![]);
    assert!(s.sim.parties.squad(p2).is_some());
    remove_member_from_party(
        &mut s,
        main,
        b[0],
        PartyRemovalReason::Expelled,
        &mut vec![],
    );
    assert!(s.sim.parties.groups.is_empty());
    assert!(
        s.sim
            .living
            .bots
            .iter()
            .all(|b| b.activity != "party_companion")
    );
}

#[test]
fn scoped_movement_has_offsets_and_recovers_previous_hold() {
    let (_dir, rt) = setup_clan_runtime("aux-move");
    let mut s = rt.state.lock().unwrap();
    let (owner, b) = seed(&rt, &mut s, 4);
    cmd(&rt, &mut s, ".createparty Hawk1");
    cmd(&rt, &mut s, ".createparty Hawk2");
    let p1 = s.sim.parties.number(owner.id, 1).unwrap();
    let p2 = s.sim.parties.number(owner.id, 2).unwrap();
    tick_party(&mut s, 100, &mut vec![]);
    let orders = &s.sim.living.bot_visibility.orders;
    assert!(orders.destination(b[1]).unwrap().1 > 0.);
    assert!(orders.destination(b[2]).unwrap().1 < 0.);
    cmd(&rt, &mut s, ".p1 hold");
    cmd(&rt, &mut s, ".p1 regroup");
    assert!(matches!(
        s.sim.parties.squad(p1).unwrap().movement.motion,
        Motion::Regroup { .. }
    ));
    assert_eq!(
        s.sim.parties.squad(p2).unwrap().movement.motion,
        Motion::Follow
    );
    position(&mut s, p1, &[b[1]], (0., 0., 0.), i64::MAX);
    assert_eq!(
        s.sim.parties.squad(p1).unwrap().movement.motion,
        Motion::Hold
    );
    cmd(&rt, &mut s, ".all hold");
    for &id in &b[..3] {
        assert_eq!(
            s.sim.living.bot_visibility.orders.motion(id, 0),
            Motion::Hold
        )
    }
    cmd(&rt, &mut s, ".main follow");
    assert_eq!(
        s.sim.living.bot_visibility.orders.motion(b[0], 0),
        Motion::Follow
    );
    assert_eq!(
        s.sim.living.bot_visibility.orders.motion(b[2], 0),
        Motion::Hold
    );
    on_session_removed(&mut s, 1, &mut vec![]);
    assert!(s.sim.parties.command.next.is_empty());
    assert!(s.sim.parties.groups.is_empty());
}

#[test]
fn save_reopen_restore_renamed_and_missing_leader_then_retry_without_duplicates() {
    let (_dir, rt) = setup_clan_runtime("aux-save");
    let mut s = rt.state.lock().unwrap();
    let (owner, b) = seed(&rt, &mut s, 6);
    cmd(&rt, &mut s, ".createparty Hawk1");
    cmd(&rt, &mut s, ".invite-p1 Hawk2");
    cmd(&rt, &mut s, ".createparty Hawk3");
    cmd(&rt, &mut s, ".partysave");
    let path = rt.store.lock().unwrap().db_path().to_owned();
    let reopened = rusqlite::Connection::open(&path).unwrap();
    let row: String = reopened
        .query_row(
            "SELECT rosterJson FROM character_party_presets WHERE characterId=?",
            [owner.id],
            |r| r.get(0),
        )
        .unwrap();
    let value: serde_json::Value = serde_json::from_str(&row).unwrap();
    assert_eq!(value["additional"][0]["leaderId"], b[1]);
    assert_eq!(value["main"][0]["id"], b[0]);
    rt.on_request_dismiss_party(&mut s, 1, &mut vec![]);
    assert!(s.sim.parties.groups.is_empty());
    s.sim.living.bots[1].dead = true;
    s.sim.living.bots[2].name = "NewHawk".into();
    let result = preset::restore(&rt, &mut s, owner, &mut vec![]).unwrap();
    assert!(
        result.contains("Hawk1") && result.contains("NewHawk"),
        "{result}"
    );
    assert_eq!(s.sim.parties.groups.len(), 2);
    let (p3, _) = s.sim.parties.group_for_char(b[3]).unwrap();
    cmd(&rt, &mut s, ".p3 hold");
    s.sim.living.bots[1].dead = false;
    cmd(&rt, &mut s, ".partyrestore");
    cmd(&rt, &mut s, ".partyrestore");
    assert_eq!(s.sim.parties.groups.len(), 3);
    assert_eq!(
        s.sim.parties.squad(p3).unwrap().movement.motion,
        Motion::Hold
    );
    assert_eq!(
        s.sim.parties.group_for_char(b[2]).unwrap().1.names[&b[2]],
        "NewHawk"
    );
    cmd(&rt, &mut s, ".invite-p3 Hawk4");
    cmd(&rt, &mut s, ".kick-p4 NewHawk");
    assert!(preset::restore(&rt, &mut s, owner, &mut vec![]).is_err());
    assert!(s.sim.parties.group_for_char(b[2]).is_none());
    assert!(s.sim.parties.group_for_char(b[4]).is_some());
}

#[test]
fn delegated_privileges_and_stale_clan_links_do_not_authorize_recruitment() {
    let (_dir, rt) = setup_clan_runtime("aux-scope");
    let mut s = rt.state.lock().unwrap();
    let (owner, b) = seed(&rt, &mut s, 5);
    cmd(&rt, &mut s, ".createparty Hawk1");
    s.sim.living.bots[2].clan_id = 0;
    s.sim.living.bots[3].activity = "raid".into();
    for i in 2..=3 {
        cmd(&rt, &mut s, &format!(".invite-p1 Hawk{i}"));
        assert!(s.sim.parties.group_for_char(b[i]).is_none())
    }
    let actor = s.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap();
    actor.clan_privileges = i32::MAX;
    actor.clan_id = owner.clan + 10;
    cmd(&rt, &mut s, ".createparty Hawk4");
    assert!(s.sim.parties.command.groups.is_empty());
    s.sessions
        .get_mut(&1)
        .unwrap()
        .actor
        .as_mut()
        .unwrap()
        .clan_id = owner.clan;
    cmd(&rt, &mut s, ".createparty Hawk4");
    assert_eq!(s.sim.parties.command.groups.len(), 1);
    assert!(
        rt.store
            .lock()
            .unwrap()
            .remove_clan_member(b[4], 0)
            .unwrap()
    );
    verify_clans(&mut s, &rt.store, 1);
    assert!(s.sim.parties.command.groups.is_empty());
    assert!(owner.main(&s).is_some());
    cmd(&rt, &mut s, ".createparty Hawk4");
    assert!(s.sim.parties.command.groups.is_empty());
}

pub(super) fn hunting_team(
    rt: &GameRuntime,
    s: &mut WorldState,
    count: usize,
) -> (control::Owner, Vec<i64>) {
    let (owner, ids) = seed(rt, s, count + 1);
    rt.on_request_dismiss_party(s, 1, &mut vec![]);
    assert_eq!(s.sessions[&1].party_id, None);
    let l = &mut s.sim.living;
    let members = ids[1..].to_vec();
    for &id in &members {
        let b = &mut l.bots[l.by_id[&id]];
        b.party_id = Some("native_party_50".into());
        b.activity = "hunting".into();
    }
    l.parties
        .push(crate::game_server::bots::living_world::SimParty {
            id: "native_party_50".into(),
            members: members.clone(),
        });
    l.index_parties();
    (owner, members)
}

#[test]
fn takeover_refuses_any_changed_busy_or_socially_incompatible_member_before_claiming_the_first() {
    let (_dir, rt) = setup_clan_runtime("hand-off");
    let mut state = rt.state.lock().unwrap();
    let s = &mut *state;
    let (who, ids) = hunting_team(&rt, s, 4);
    let last = s.sim.living.by_id[&ids[3]];
    s.sim.living.bots[last].phase = "hot".into();
    for activity in [
        "traveling",
        "pk_hunting",
        "raid",
        "siege",
        "crafting",
        "merchant",
        "pvp",
    ] {
        s.sim.living.bots[last].activity = activity.into();
        cmd(&rt, s, ".joinparty Hawk1");
        assert!(s.sessions[&1].party_id.is_none());
        assert_eq!(s.sim.living.hunting_party(ids[0]).unwrap(), &ids);
    }
    s.sim.living.bots[last].activity = "hunting".into();
    s.sim.living.bots[last].dead = true;
    cmd(&rt, s, ".joinparty Hawk1");
    assert!(who.main(s).is_none());
    assert_eq!(s.sim.living.hunting_party(ids[0]).unwrap(), &ids);
    s.sim.living.bots[last].dead = false;
    s.sim.living.bots[last].party_id = None;
    cmd(&rt, s, ".joinparty Hawk1");
    assert!(who.main(s).is_none());
    s.sim.living.bots[last].party_id = Some("native_party_50".into());
    s.sim.living.bots[last].clan_id = 0;
    s.sim.living.bots[last].level = 1;
    cmd(&rt, s, ".joinparty Hawk1");
    assert!(who.main(s).is_none());
    s.sim.living.bots[last].level = 30;
    companions::record(s, ids[3], who.id, Interaction::Killed);
    cmd(&rt, s, ".joinparty Hawk1");
    assert!(who.main(s).is_none());
    assert_eq!(s.sim.living.hunting_party(ids[0]).unwrap(), &ids);
    // The whole party really is in the player's clan. Membership is checked in SQLite.
    s.sim.living.bots[last].clan_id = who.clan;
    s.sim.living.bots[last].level = 1;
    cmd(&rt, s, ".joinparty hAWK2");
    let p = who.main(s).unwrap();
    assert_eq!(
        &s.sim.parties.groups[&p].roster.members()[1..],
        ids.as_slice()
    );
    assert!(s.sim.living.parties.is_empty());
    for &id in &ids {
        let l = &s.sim.living;
        let bot = &l.bots[l.by_id[&id]];
        assert_eq!(bot.activity, "party_companion");
        assert!(bot.party_id.is_none() && l.hunting_party(id).is_none());
        assert_eq!(bot.phase, "hot");
    }
    cmd(&rt, s, ".joinparty Hawk1");
    assert_eq!(s.sim.parties.groups.len(), 1);
    assert_eq!(s.sim.parties.groups[&p].roster.len(), 5);
}

#[test]
fn takeover_by_direct_message_reaches_cold_party_and_limits_the_roster_to_eight() {
    let (_dir, rt) = setup_clan_runtime("hand-off-chat");
    let mut state = rt.state.lock().unwrap();
    let s = &mut *state;
    let (who, ids) = hunting_team(&rt, s, 9);
    s.sessions
        .get_mut(&1)
        .unwrap()
        .actor
        .as_mut()
        .unwrap()
        .clan_id = 0;
    cmd(&rt, s, ".tell Hawk1 Can I join?");
    assert!(who.main(s).is_none());
    let extra = s.sim.living.parties[0].members.pop().unwrap();
    let last = s.sim.living.by_id[&extra];
    s.sim.living.bots[last].party_id = None;
    s.sim.living.index_parties();
    cmd(&rt, s, "/w hAwK8 Можно к вам в пати?");
    let p = who.main(s).unwrap();
    assert_eq!(&s.sim.parties.groups[&p].roster.members()[1..], &ids[..8]);
    assert_eq!(s.sim.living.bots[last].activity, "hunting");
    rt.on_request_dismiss_party(s, 1, &mut vec![]);
    assert_eq!(s.sim.living.hunting_party(ids[1]).unwrap(), &ids[..8]);
    assert!(s.sim.parties.groups.is_empty());
    assert!(
        s.sim
            .living
            .bots
            .iter()
            .all(|bot| bot.activity != "party_companion")
    );
}

#[test]
fn takeover_with_a_replacement_does_not_reclaim_a_departed_hunter() {
    let (_dir, rt) = setup_clan_runtime("takeover-changed");
    let mut state = rt.state.lock().unwrap();
    let s = &mut *state;
    let (who, ids) = hunting_team(&rt, s, 3);
    cmd(&rt, s, ".joinparty Hawk2");
    let p = who.main(s).unwrap();
    remove_member_from_party(s, p, ids[2], PartyRemovalReason::Expelled, &mut vec![]);
    cmd(&rt, s, ".invite Hawk0");
    assert_eq!(preset::main_bots(s, who).len(), 3);
    rt.on_request_dismiss_party(s, 1, &mut vec![]);
    assert!(s.sim.living.parties.is_empty());
    assert!(s.sim.living.bots.iter().all(|b| b.activity == "hunting"
        && b.party_id.is_none()
        && !b.extra_stats.contains_key("nativeConstParty")));
}

#[test]
fn clan_takeover_requires_one_speaker_and_reuses_the_full_roster_guards() {
    use crate::game_server::CHAT_CLAN;
    let (_dir, rt) = setup_clan_runtime("clan-chat-handoff");
    let mut s = rt.state.lock().unwrap();
    let (who, ids) = hunting_team(&rt, &mut s, 3);
    let speak = |s: &mut WorldState, text: &str| {
        s.sessions.get_mut(&1).unwrap().recent_chat_ms.clear();
        rt.on_speak(s, 1, CHAT_CLAN, text.into(), None, &mut vec![]);
    };
    speak(&mut s, "Hawk, can I join?");
    assert!(who.main(&s).is_none());
    s.sim.living.bots[2].dead = true;
    speak(&mut s, "Hawk1, can I join?");
    assert!(who.main(&s).is_none());
    assert_eq!(s.sim.living.hunting_party(ids[0]), Some(ids.as_slice()));
    s.sim.living.bots[2].dead = false;
    speak(&mut s, "Hawk1, can I join?");
    let (_, g) = s.sim.parties.group_for_char(who.id).unwrap();
    assert_eq!(g.roster.leader(), who.id);
    assert_eq!(g.roster.len(), 4);
    assert!(ids.iter().all(|&id| g.roster.contains(id)));
}
