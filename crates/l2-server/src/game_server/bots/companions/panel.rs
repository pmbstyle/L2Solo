//! Native C4 companion-control bypass. The client supplies a name, never a
//! character ID or location. Rebuild the roster and privileges on every click.
use super::{
    WorldState, direct,
    orders::{Motion, Pull, Rules, Stance},
};
use crate::game_server::{
    GameRuntime, OutboundCmd,
    npc_dialog::{html_esc, html_link, send_npc_html},
};
use l2_bot_ai_planning_core::party_companion_planning as js;
use l2_c4_protocol::game_responses::encode_teleport_to_location;
use std::fmt::Write;

pub(in crate::game_server::bots) fn stand_near(state:&mut WorldState,leader:i64,offset:i32)->Option<(i32,i32,i32)> {
    let to=state.hot_world.get_entity(leader as u32)?;
    let origin = (
        to.x.round() as i32,
        to.y.round() as i32,
        to.z.round() as i32,
    );
    let x = origin.0.saturating_add(offset);
    let y = origin.1.saturating_add(offset);
    let z = state.geodata.floor_z(x, y, origin.2).unwrap_or(origin.2);
    // Avoid placing a companion through a doorway or under the floor.
    let (x, y, z) = if state.geodata.can_walk_straight(origin, (x, y, z)) {
        (x, y, z)
    } else {
        origin
    };
    Some((x,y,z))
}

pub(in crate::game_server) fn summon(state: &mut WorldState, id: i64, leader: i64, offset: i32, out: &mut Vec<OutboundCmd>) {
    let Some(&index) = state.sim.living.by_id.get(&id) else {
        return;
    };
    let bot = &state.sim.living.bots[index];
    if bot.dead || bot.activity != "party_companion" || bot.errand.is_some() {
        return;
    }
    let Some((x,y,z))=stand_near(state,leader,offset) else {return};
    let now = state.epoch_now_ms();
    let living = &mut state.sim.living;
    let bot = &mut living.bots[index];
    bot.loc_x = x;
    bot.loc_y = y;
    bot.loc_z = z;
    bot.target_x = x;
    bot.target_y = y;
    bot.target_z = z;
    bot.move_from = (x, y, z);
    bot.move_started_ms = now;
    bot.move_ends_ms = now;
    bot.route.clear();
    living.bot_visibility.companion_next_path_ms.remove(&id);
    // A returning courier will be published by the normal visibility
    // pass. Never insert an AOI entry without a living actor.
    if state.hot_world.get_entity(id as u32).is_none() {
        return;
    }
    let _ = state
        .hot_world
        .set_position(id as u32, x as f32, y as f32, z as f32);
    state.aoi_grid.upsert(id as u32, x as f64, y as f64);
    let packet = encode_teleport_to_location(id as i32, x, y, z, false);
    super::super::bot_visibility::broadcast_bot_packet_in_state(state, id, &packet, out);
}

pub(in crate::game_server) fn handle(
    runtime: &GameRuntime,
    state: &mut WorldState,
    cid: u64,
    parts: &[&str],
    out: &mut Vec<OutboundCmd>,
) {
    run(runtime,state,cid,parts,true,out)
}
pub(in crate::game_server) fn run(
    runtime: &GameRuntime, state:&mut WorldState, cid:u64, parts:&[&str], html:bool, out:&mut Vec<OutboundCmd>
) {
    let Some(leader) = state
        .sessions
        .get(&cid)
        .and_then(|s| s.actor.as_ref())
        .map(|a| a.char_id)
    else {
        return;
    };
    if state
        .hot_world
        .get_entity(leader as u32)
        .is_none_or(|e| e.hp <= 0. || e.flags & l2_hot_world_core::FLAG_ALIVE == 0)
    {
        return;
    }
    let Some((_, group)) = state
        .sim
        .parties
        .group_for_char(leader)
        .filter(|(_, g)| g.roster.is_leader(leader))
    else {
        send_npc_html(
            &mut state.sessions,
            cid,
            0,
            "<html><body>Only a party leader can issue orders.</body></html>",
            out,
        );
        return;
    };
    let l = &state.sim.living;
    let mut ids = group
        .roster
        .members()
        .iter()
        .copied()
        .filter(|id| {
            l.by_id
                .get(id)
                .is_some_and(|&idx| l.bots[idx].activity == "party_companion")
        })
        .collect::<Vec<_>>();
    ids.sort_unstable();
    let Some(&first) = ids.first() else {
        send_npc_html(
            &mut state.sessions,
            cid,
            0,
            "<html><body>Invite a companion first.</body></html>",
            out,
        );
        return;
    };
    let named = |name: &str| {
        ids.iter()
            .copied()
            .find(|id| l.bots[l.by_id[id]].name.eq_ignore_ascii_case(name))
    };
    let mut rules = l.bot_visibility.orders.rules(first);
    let old = rules;
    let now = state.epoch_now_ms();
    let mut page = 0usize;
    match parts {
        [_, "movement", mode @ ("hold" | "follow")] => {
            let motion = if *mode == "hold" {
                Motion::Hold
            } else {
                Motion::Follow
            };
            for &id in &ids {
                direct(state, id, leader, motion);
            }
        }
        [_, "combat", "passive"] => rules.stance = Stance::Passive,
        [_, "combat", "protect"] => rules.stance = Stance::Protect,
        [_, "combat", "assist"] => rules.stance = Stance::Assist,
        [_, "pull", "auto"] => rules.pull = Pull::Auto,
        [_, "pull", "leader"] => rules.pull = Pull::Leader,
        [_, "pull", "off"] => rules.pull = Pull::Off,
        [_, "loot", mode @ ("on" | "off")] => rules.loot = *mode == "on",
        [_, "member-pull", mode, name] => {
            if let Some(id) = named(name) {
                let bot = &l.bots[l.by_id[&id]];
                if *mode == "on" && matches!(bot.role.as_str(), "tank" | "dagger" | "dps") {
                    rules.pull = Pull::Member(id);
                    direct(state, id, leader, Motion::Follow);
                } else if *mode == "off" && rules.pull == Pull::Member(id) {
                    rules.pull = Pull::Off;
                }
            }
        }
        [_, "regroup"] => {
            for (index, &id) in ids.iter().enumerate() {
                if state.sim.living.bots[state.sim.living.by_id[&id]]
                    .errand
                    .is_some()
                {
                    continue;
                }
                direct(
                    state,
                    id,
                    leader,
                    Motion::Regroup {
                        until: now.saturating_add(js::REGROUP_TTL_MS as i64),
                        radius: js::DEFAULT_REGROUP_RADIUS,
                    },
                );
                summon(state, id, leader, 60 + 20 * index as i32, out);
            }
        }
        [_, cmd @ ("follow" | "stay" | "summon" | "dismiss"), name] => {
            if let Some(id) = named(name) {
                match *cmd {
                    "follow" => direct(state, id, leader, Motion::Follow),
                    "stay" => direct(state, id, leader, Motion::Hold),
                    "summon" => summon(state, id, leader, 60, out),
                    "dismiss" => {
                        runtime.on_oust_party_member(state, cid, name, out);
                        ids.retain(|&i| i != id);
                    }
                    _ => {}
                }
            }
        }
        [_, "page", p] => page = p.parse().unwrap_or_default(),
        _ => {}
    }
    let pull_control = matches!(parts, [_, "pull", "auto"|"leader"|"off"])
        || matches!(parts, [_, "member-pull", ..]) && old.pull != rules.pull;
    if old != rules || pull_control {
        let orders = &mut state.sim.living.bot_visibility.orders;
        if pull_control {
            orders.set_rules(leader, &ids, rules);
        } else {
            orders.set_behavior(leader, &ids, rules.stance, rules.loot);
        }
        if let Some((main,_))=state.sim.parties.group_for_char(leader){
            if !rules.loot {super::invite::stop_loot(&mut state.sim.living, main)}
            crate::game_server::party::command::sync_loot(state,main);
        }
    }
    if !html {return}
    let l = &state.sim.living;
    let rules = ids
        .first()
        .map_or_else(Rules::default, |&i| l.bot_visibility.orders.rules(i));
    let mut html = String::from(
        "<html><body><center><font color=\"LEVEL\">Party companions</font></center><br>",
    );
    let link = |text: &str, command: &str, selected: bool| {
        html_link(
            text,
            &format!("companion-control {command}"),
            if selected { "LEVEL" } else { "A8C9FF" },
            true,
        )
    };
    let _ = write!(
        html,
        "Move  {}  {}  {}<br1>Combat  {}  {}  {}<br1>Pull  {}  {}  {}<br1>Pickup  {}  {}<br>",
        link("Follow", "movement follow", false),
        link("Hold", "movement hold", false),
        link("Regroup", "regroup", false),
        link("Assist", "combat assist", rules.stance == Stance::Assist),
        link("Protect", "combat protect", rules.stance == Stance::Protect),
        link("Passive", "combat passive", rules.stance == Stance::Passive),
        link("Auto", "pull auto", rules.pull == Pull::Auto),
        link("Leader", "pull leader", rules.pull == Pull::Leader),
        link("Off", "pull off", rules.pull == Pull::Off),
        link("On", "loot on", rules.loot),
        link("Off", "loot off", !rules.loot)
    );
    const PAGE: usize = 3;
    let pages = ids.len().div_ceil(PAGE).max(1);
    page = page.min(pages - 1);
    for &id in ids.iter().skip(page * PAGE).take(PAGE) {
        let b = &l.bots[l.by_id[&id]];
        let held = l.bot_visibility.orders.motion(id, now) == Motion::Hold;
        let _ = write!(
            html,
            "<font color=\"LEVEL\">{}</font>  Lv. {} {}<br1>HP {:.0}/{:.0}  MP {:.0}/{:.0}<br1>",
            html_esc(&b.name),
            b.level,
            html_esc(&b.role),
            b.hp,
            b.max_hp,
            b.mp,
            b.max_mp
        );
        for (label, cmd, selected) in [
            ("Follow", "follow", !held),
            ("Stay", "stay", held),
            ("Summon", "summon", false),
            ("Dismiss", "dismiss", false),
        ] {
            let _ = write!(
                html,
                "{}  ",
                link(label, &format!("{cmd} {}", b.name), selected)
            );
        }
        if matches!(b.role.as_str(), "tank" | "dagger" | "dps") {
            let active = rules.pull == Pull::Member(id);
            let (title, mode) = if active {
                ("Stop pull", "off")
            } else {
                ("Pull", "on")
            };
            html.push_str(&link(
                title,
                &format!("member-pull {mode} {}", b.name),
                active,
            ));
        }
        html.push_str("<br>");
    }
    if page > 0 {
        html.push_str(&link("Back", &format!("page {}", page - 1), false));
    }
    let _ = write!(
        html,
        "  {}  ",
        link("Refresh", &format!("page {page}"), false)
    );
    if page + 1 < pages {
        html.push_str(&link("Next", &format!("page {}", page + 1), false));
    }
    html.push_str("</body></html>");
    send_npc_html(&mut state.sessions, cid, 0, &html, out);
}
