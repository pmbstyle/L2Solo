use super::super::tests::seed;
mod siege;
use super::*;
use crate::game_server::clan::tests::setup_clan_runtime;
use l2_c4_protocol::PacketReader;

fn bypass(rt: &GameRuntime, s: &mut WorldState, link: &str) -> Option<String> {
    let mut out = vec![];
    if link.starts_with('.') {
        s.sessions.get_mut(&1).unwrap().recent_chat_ms.clear();
        rt.on_speak(s, 1, 0, link.into(), None, &mut out);
    } else {
        rt.on_html_link(s, 1, link, &mut out);
    }
    out.iter().find_map(|cmd| {
        let OutboundCmd::Send(1, frame) = cmd else {
            return None;
        };
        let body = unframe_body(frame).ok()?;
        if body[0] != 0x0f {
            return None;
        }
        let mut r = PacketReader::new(&body);
        r.read_d().ok()?;
        r.read_s().ok()
    })
}
fn page(s: &WorldState) -> &Snapshot {
    s.sessions[&1].party_hub.page.as_deref().unwrap()
}
fn request(s: &WorldState, op: &str, args: &str) -> String {
    let p = page(s);
    format!("native-party-hub {op} {} {} {args}", p.epoch, p.revision)
        .trim_end()
        .to_string()
}
fn act(rt: &GameRuntime, s: &mut WorldState, op: &str, args: &str) {
    let link = request(s, op, args);
    assert!(
        bypass(rt, s, &link)
            .unwrap_or_default()
            .starts_with("L2SOLO_PARTY_HUB_V"),
        "{link}"
    )
}

#[test]
fn party_hub_guards_epochs_visible_rows_and_privileges_and_reopens_after_logout() {
    let (_dir, rt) = setup_clan_runtime("hub-scope");
    let mut s = rt.state.lock().unwrap();
    let (who, b) = seed(&rt, &mut s, 14);
    let text = bypass(&rt, &mut s, "native-party-hub open 2 party").unwrap();
    assert!(text.starts_with("L2SOLO_PARTY_HUB_V2\nstate\t1\t1\t1\t1\tparty\tmain"));
    assert_eq!(page(&s).rows[0].id, b[0]);
    act(&rt, &mut s, "scope", "new");
    assert_eq!(page(&s).source, "clan");
    assert_eq!(page(&s).rows.len(), 8);
    let hidden = b
        .iter()
        .find(|&&id| !page(&s).rows.iter().any(|r| r.id == id))
        .unwrap()
        .to_string();
    act(&rt, &mut s, "invite", &hidden);
    assert_eq!(s.sim.parties.groups.len(), 1);
    let invite = request(&s, "invite", &b[1].to_string());
    act(&rt, &mut s, "filter", "Hawk1 all all name_desc");
    assert_eq!(page(&s).rows.len(), 5);
    assert_eq!(page(&s).rows[0].id, b[13]);
    bypass(&rt, &mut s, &invite).unwrap();
    assert_eq!(s.sim.parties.groups.len(), 1, "old revision cannot invite");
    act(&rt, &mut s, "invite", &b[1].to_string());
    assert_eq!(page(&s).scope, "p1");
    let p = s.sim.parties.number(who.id, 1).unwrap();
    act(&rt, &mut s, "tab", "party");
    let kick = request(&s, "kick", &b[1].to_string());
    act(&rt, &mut s, "order", "move hold");
    assert_eq!(page(&s).movement, "hold");
    bypass(&rt, &mut s, "native-party distribution 4");
    assert_eq!(s.sim.parties.groups[&p].roster.distribution(), 4);
    bypass(&rt, &mut s, "native-party-hub open 1 party").unwrap();
    assert!(bypass(&rt, &mut s, &kick).is_none(), "old epoch");
    assert!(s.sim.parties.groups.contains_key(&p));
    act(&rt, &mut s, "tab", "saved");
    act(&rt, &mut s, "save", "");
    assert_eq!(page(&s).rows.len(), 2);
    assert_eq!(page(&s).rows[0].count, 2);
    let restore = request(&s, "restore", "");
    s.sessions
        .get_mut(&1)
        .unwrap()
        .actor
        .as_mut()
        .unwrap()
        .clan_id = 0;
    bypass(&rt, &mut s, &restore).unwrap();
    assert!(!page(&s).leader && page(&s).groups.is_empty());
    assert_eq!(page(&s).tab, "party");
    assert_eq!(s.sim.parties.groups.len(), 1);
    on_session_removed(&mut s, 1, &mut vec![]);
    assert!(s.sessions[&1].party_hub.page.is_none());
    assert!(bypass(&rt, &mut s, &restore).is_none());
}

#[test]
fn standard_html_and_old_windows_route_actions_through_the_same_live_roster() {
    let (_dir, rt) = setup_clan_runtime("hub-legacy");
    let mut s = rt.state.lock().unwrap();
    let (_, bots) = seed(&rt, &mut s, 3);
    let html = bypass(&rt, &mut s, "native-party-hub open 0").unwrap();
    assert!(
        html.starts_with("<html>")
            && html.contains("native-party-hub tab")
            && html.contains("Hawk0")
    );
    let legacy = bypass(&rt, &mut s, "native-party open 3").unwrap();
    assert!(legacy.starts_with("L2SOLO_PARTY_V3\nstate"));
    bypass(
        &rt,
        &mut s,
        &format!("native-party member {} stay", bots[0]),
    );
    assert_eq!(
        s.sim.living.bot_visibility.orders.motion(bots[0], 0),
        Motion::Hold
    );
    bypass(&rt, &mut s, "native-party close");
    assert!(
        bypass(
            &rt,
            &mut s,
            &format!("native-party member {} follow", bots[0])
        )
        .is_none()
    );
    assert_eq!(
        s.sim.living.bot_visibility.orders.motion(bots[0], 0),
        Motion::Hold
    );
    rt.on_speak(&mut s, 1, 0, ".bp".into(), None, &mut vec![]);
    assert_eq!(page(&s).source, "finder");
    assert_eq!(page(&s).version, 0);
}

#[test]
fn friends_use_live_trust_and_atomic_const_limit_then_drop_selection_when_removed() {
    use crate::persistence::bot_friends::Selection;
    let (_dir, rt) = setup_clan_runtime("hub-friends");
    let mut s = rt.state.lock().unwrap();
    let (who, b) = seed(&rt, &mut s, 11);
    for &id in &b[1..] {
        for cause in [
            Interaction::HelpedInCombat,
            Interaction::Resurrected,
            Interaction::Gift,
        ] {
            companions::record(&mut s, id, who.id, cause)
        }
    }
    companions::record(&mut s, b[10], who.id, Interaction::Insulted);
    bypass(&rt, &mut s, "native-party-hub open 2 add").unwrap();
    assert_eq!(page(&s).rows.len(), 8);
    act(&rt, &mut s, "page", "1");
    assert_eq!(
        page(&s)
            .rows
            .iter()
            .find(|r| r.id == b[10])
            .unwrap()
            .actions,
        0
    );
    act(&rt, &mut s, "add", &b[10].to_string());
    assert!(!rt.store.lock().unwrap().bot_friend(who.id, b[10]).unwrap());
    act(&rt, &mut s, "page", "0");
    let chosen = page(&s).rows[0].id;
    act(&rt, &mut s, "add", &chosen.to_string());
    act(&rt, &mut s, "source", "friends");
    assert_eq!(page(&s).rows.len(), 1);
    let toggle = request(&s, "const", &chosen.to_string());
    bypass(&rt, &mut s, &toggle);
    bypass(&rt, &mut s, &toggle);
    assert!(page(&s).rows[0].selected);
    {
        let mut db = rt.store.lock().unwrap();
        let mut i = 1;
        for &id in &b[1..10] {
            if id == chosen {
                continue;
            }
            assert!(db.request_bot_friend(who.id, id, true, i).unwrap());
            let toggle = db.toggle_const(who.id, id, i).unwrap();
            assert_eq!(
                toggle,
                if i < 8 {
                    Selection::Selected
                } else {
                    Selection::Full
                }
            );
            i += 1;
        }
        assert!(db.remove_bot_friend(who.id, chosen).unwrap());
        assert_eq!(
            db.toggle_const(who.id, chosen, 10).unwrap(),
            Selection::NotFriend
        );
        assert_eq!(
            db.bot_friends(who.id)
                .unwrap()
                .iter()
                .filter(|(_, on)| *on)
                .count(),
            7
        );
    }
    act(&rt, &mut s, "form", "");
    let main = preset::main_bots(&s, who);
    assert_eq!(
        main.len(),
        7,
        "replace the old roster with selected friends"
    );
    assert!(!main.contains(&b[0]));
    for id in main {
        assert!(rt.store.lock().unwrap().bot_friend(who.id, id).unwrap());
    }
    assert!(s.sim.parties.group_for_char(chosen).is_none());
}

#[test]
fn support_rejects_stale_party_and_restores_only_learned_assignments() {
    let (_dir, rt) = setup_clan_runtime("hub-care");
    let mut s = rt.state.lock().unwrap();
    let (who, b) = seed(&rt, &mut s, 3);
    companions::support_plan::test_healer(&rt, &mut s, b[0]);
    bypass(&rt, &mut s, "native-party-hub open 2 party").unwrap();
    act(&rt, &mut s, "tab", "support");
    let index = page(&s)
        .plan
        .iter()
        .position(|e| e.kind == 'h' && e.allowed & 1 != 0)
        .unwrap();
    let skill = page(&s).plan[index].id;
    act(&rt, &mut s, "support-set", &format!("{index} 0 0"));
    assert_eq!(
        s.sim
            .living
            .bot_visibility
            .orders
            .preference(b[0], who.id, skill),
        Some(false)
    );
    preset::save(&rt, &s, who).unwrap();
    act(&rt, &mut s, "support-reset", "");
    assert_eq!(
        s.sim
            .living
            .bot_visibility
            .orders
            .preference(b[0], who.id, skill),
        None
    );
    preset::restore(&rt, &mut s, who, &mut vec![]).unwrap();
    assert_eq!(
        s.sim
            .living
            .bot_visibility
            .orders
            .preference(b[0], who.id, skill),
        Some(false)
    );
    let edit = request(&s, "support-set", &format!("{index} 0 1"));
    control::add_main(&rt, &mut s, who, b[1], 0, &mut vec![]).unwrap();
    bypass(&rt, &mut s, &edit);
    assert_eq!(
        s.sim
            .living
            .bot_visibility
            .orders
            .preference(b[0], who.id, skill),
        Some(false)
    );
    assert!(page(&s).message.contains("changed"));
}

#[test]
fn two_selected_friends_pause_their_original_team_until_the_last_one_leaves() {
    let (_dir, rt) = setup_clan_runtime("const-group");
    let mut state = rt.state.lock().unwrap();
    let s = &mut *state;
    let (who, ids) = super::super::tests::hunting_team(&rt, s, 3);
    for &id in &ids {
        s.sim.living.bots[s.sim.living.by_id[&id]].level = 73;
    }
    let offset = s.sim.living.by_id[&ids[1]];
    let start = s.epoch_now_ms();
    {
        let b = &mut s.sim.living.bots[offset];
        b.loc_x = 5555;
        b.next_resolve_ms = start + 4412;
        b.clan_id = 0;
    }
    {
        let mut db = rt.store.lock().unwrap();
        for &id in &ids[..2] {
            db.request_bot_friend(who.id, id, true, start).unwrap();
            db.toggle_const(who.id, id, start).unwrap();
        }
    }
    bypass(&rt, s, "native-party-hub open 2 friends").unwrap();
    act(&rt, s, "form", "");
    assert_eq!(preset::main_bots(s, who), ids[..2]);
    assert!(s.sim.living.parties.is_empty());
    let slot = s.sim.living.by_id[&ids[2]];
    assert_eq!(s.sim.living.bots[slot].activity, "const_wait");
    assert!(companions::invite::check(s, ids[2], Some(who.clan)).is_err());
    let p = who.main(s).unwrap();
    let earned = s.sim.living.bots[offset].adena + 785;
    s.sim.living.bots[offset].adena = earned;
    s.sim.living.bots[offset].hp = 15.;
    remove_member_from_party(s, p, ids[0], PartyRemovalReason::Expelled, &mut vec![]);
    assert!(
        s.sim.living.parties.is_empty(),
        "a selected friend is still out"
    );
    assert_eq!(
        s.sim.living.bots[s.sim.living.by_id[&ids[0]]].activity,
        "const_wait"
    );
    let paused = s.sim.living.bots[offset].extra_stats["nativeConstParty"]["at"]
        .as_i64()
        .unwrap();
    let dismissed = s.epoch_now_ms();
    rt.on_request_dismiss_party(s, 1, &mut vec![]);
    let l = &s.sim.living;
    assert_eq!(l.hunting_party(ids[2]).unwrap(), ids);
    let b = &l.bots[offset];
    assert_eq!((b.activity.as_str(), b.phase.as_str()), ("hunting", "cold"));
    assert_eq!((b.loc_x, b.hp, b.adena, b.level), (5555, 15., earned, 73));
    assert_eq!(
        b.next_resolve_ms - b.last_resolved_ms,
        (start + 4412 - paused).max(1000)
    );
    assert!((dismissed..=s.epoch_now_ms()).contains(&b.last_resolved_ms));
    assert!(ids.iter().all(|&id| {
        !l.bots[l.by_id[&id]]
            .extra_stats
            .contains_key("nativeConstParty")
    }));
}

#[test]
fn forming_const_from_a_takeover_restores_unselected_hunters_together() {
    let (_dir, rt) = setup_clan_runtime("const-reclaim");
    let mut state = rt.state.lock().unwrap();
    let s = &mut *state;
    let (who, ids) = super::super::tests::hunting_team(&rt, s, 3);
    super::super::takeover::request(&rt, s, 1, ids[0], &mut vec![]);
    assert_eq!(preset::main_bots(s, who), ids);
    {
        let mut db = rt.store.lock().unwrap();
        db.request_bot_friend(who.id, ids[1], true, 1).unwrap();
        db.toggle_const(who.id, ids[1], 1).unwrap();
    }
    bypass(&rt, s, "native-party-hub open 2 friends").unwrap();
    act(&rt, s, "form", "");
    assert_eq!(preset::main_bots(s, who), [ids[1]]);
    assert!(s.sim.living.parties.is_empty());
    rt.on_request_dismiss_party(s, 1, &mut vec![]);
    assert_eq!(s.sim.living.hunting_party(ids[1]).unwrap(), ids);
}

#[test]
fn status_projects_only_a_visible_page_and_does_not_wake_a_named_cold_hunter() {
    let (_dir, rt) = setup_clan_runtime("status-panel");
    let mut s = rt.state.lock().unwrap();
    let (_, ids) = seed(&rt, &mut s, 18);
    let l = &mut s.sim.living;
    for &id in &ids[..17] {
        l.bots[l.by_id[&id]].phase = "hot".into();
    }
    let bot = &mut l.bots[l.by_id[&ids[17]]];
    bot.hp = 91.;
    bot.max_hp = 100.;
    bot.mp = 46.;
    bot.max_mp = 100.;
    s.sessions.get_mut(&1).unwrap().target_id = Some(ids[1] as i32);
    let html = bypass(&rt, &mut s, ".bs").unwrap();
    assert!(html.contains("Bot Status") && html.contains("Hawk1"));
    let view = bypass(&rt, &mut s, "native-status open 1").unwrap();
    assert!(view.starts_with("L2SOLO_STATUS_V1\nstate\toverview"));
    assert!(view.contains("\tHawk1\t30\t"));
    let list = bypass(&rt, &mut s, "native-status list").unwrap();
    assert!(list.contains("state\tlist\t0\t3\t17\t0\t8\tHawk1\t"));
    assert_eq!(list.lines().count(), 10);
    let details = bypass(&rt, &mut s, "native-status tab details").unwrap();
    assert!(details.contains("field\tNearby\t"));
    bypass(&rt, &mut s, "native-status list").unwrap();
    let end = bypass(&rt, &mut s, "native-status page 999999").unwrap();
    assert!(end.contains("state\tlist\t2\t3\t17\t0\t1\t"));
    for bad in [
        "native-status inspect Hawk0",
        "native-status page -1",
        "native-status tab other",
    ] {
        assert!(bypass(&rt, &mut s, bad).is_none());
    }
    let name = end.lines().last().unwrap().split('\t').nth(1).unwrap();
    let shown = bypass(&rt, &mut s, &format!("native-status inspect {name}")).unwrap();
    assert!(shown.contains(&format!("\t{name}\t30\t")));
    let cold = bypass(&rt, &mut s, ".botstatus hAWk17").unwrap();
    assert!(cold.contains("\tbackground\t91\t46\t"));
    assert_eq!(
        s.sim.living.bots[s.sim.living.by_id[&ids[17]]].phase,
        "cold"
    );
    assert!(bypass(&rt, &mut s, "native-status close").is_none());
    assert!(bypass(&rt, &mut s, "native-status refresh").is_none());
    let path = bypass(&rt, &mut s, ".bpath Hawk1").unwrap();
    assert!(path.contains("Bot Path") && path.contains("Hawk1"));
}

#[test]
fn legacy_finder_and_friends_are_independent_and_revalidate_visible_commands() {
    use crate::game_server::bots::living_world::Interaction;
    let (_dir, rt) = setup_clan_runtime("friends-v1");
    let mut s = rt.state.lock().unwrap();
    let (who, ids) = seed(&rt, &mut s, 12);
    let id = ids[1];
    for event in [
        Interaction::HelpedInCombat,
        Interaction::Resurrected,
        Interaction::Gift,
    ] {
        companions::record(&mut s, id, who.id, event);
    }
    let initial = bypass(&rt, &mut s, "native-finder open 1").unwrap();
    assert!(initial.starts_with("L2SOLO_FINDER_V1\n"));
    let page = bypass(&rt, &mut s, "native-finder filter Hawk3 all all").unwrap();
    assert!(page.contains("candidate\tHawk3\t30\t"));
    assert!(bypass(&rt, &mut s, "native-finder invite Hawk1").is_none());
    let _ = bypass(&rt, &mut s, "native-friends open 1").unwrap();
    let add = bypass(&rt, &mut s, "native-friends tab add").unwrap();
    assert!(add.starts_with("L2SOLO_FRIENDS_V1\nstate\tadd\t"));
    assert!(add.contains(&format!("friend\t{id}\tHawk1\t")));
    for link in [
        "native-friends page 1",
        "native-friends request 5",
        "native-friends form",
        "native-friends tab unknown",
    ] {
        assert!(bypass(&rt, &mut s, link).is_none());
    }
    bypass(&rt, &mut s, &format!("native-friends request {id}")).unwrap();
    assert!(rt.store.lock().unwrap().bot_friend(who.id, id).unwrap());
    bypass(&rt, &mut s, "native-friends tab friends").unwrap();
    let selected = bypass(&rt, &mut s, &format!("native-friends const {id}")).unwrap();
    assert!(selected.contains("state\tfriends\t0\t0\t1\t6\t"));
    assert!(bypass(&rt, &mut s, "native-friends close").is_none());
    assert!(bypass(&rt, &mut s, &format!("native-friends remove {id}")).is_none());
    assert!(rt.store.lock().unwrap().bot_friend(who.id, id).unwrap());
    let i = s.sim.living.by_id[&ids[3]];
    s.sim.living.bots[i].dead = true;
    let response = bypass(&rt, &mut s, "native-finder invite Hawk3").unwrap();
    assert!(response.contains("declined") && !preset::main_bots(&s, who).contains(&ids[3]));
    s.sim.living.bots[i].dead = false;
    bypass(&rt, &mut s, "native-finder refresh").unwrap();
    bypass(&rt, &mut s, "native-finder invite Hawk3").unwrap();
    assert!(preset::main_bots(&s, who).contains(&ids[3]));
    bypass(&rt, &mut s, "native-finder close");
    assert!(bypass(&rt, &mut s, "native-finder refresh").is_none());
    assert!(
        bypass(&rt, &mut s, "native-friends open 0")
            .unwrap()
            .contains("<html>")
    );
    assert!(bypass(&rt, &mut s, "bot-party").unwrap().contains("<html>"));
}
