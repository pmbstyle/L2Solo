use super::*;
use crate::persistence::bot_friends::Selection;
const REFRESH: &str = "Party changed. Refresh the list.";
const INVALID: &str = "Unavailable.";

pub(super) fn assist(
    rt: &GameRuntime,
    state: &mut WorldState,
    who: Owner,
    id: i64,
    out: &mut Vec<OutboundCmd>,
) {
    if !preset::main_bots(state, who).contains(&id)
        || state
            .hot_world
            .get_entity(who.id as u32)
            .is_none_or(|e| e.hp <= 0.)
    {
        return;
    }
    let Some(t) = companions::invite::target(state, id) else {
        return;
    };
    let s = &state.sessions[&who.conn];
    // Only the first click is a selection. Never turn a repeated assist
    // into an attack, trade, pickup, or interaction with an unknown object.
    if s.target_id != Some(t as i32)
        && s.known_npcs.contains(&t)
        && state.npc_world.npcs.contains_key(&t)
    {
        rt.on_action(state, who.conn, t as i32, out);
    }
}

fn mask(action: &str) -> u16 {
    match action {
        "hold" | "follow" => wire::HOLD,
        "call" => wire::CALL,
        "pull" | "stop-pull" => wire::PULL,
        "leader" => wire::LEADER,
        "kick" => wire::KICK,
        "invite" => wire::INVITE,
        "add" => wire::ADD,
        "const" => wire::CONST,
        "remove" => wire::REMOVE,
        _ => 0,
    }
}
pub(super) fn member(
    rt: &GameRuntime,
    state: &mut WorldState,
    who: Owner,
    id: i64,
    op: &str,
    out: &mut Vec<OutboundCmd>,
) -> Result<String, &'static str> {
    if !preset::main_bots(state, who).contains(&id) {
        return Err(REFRESH);
    }
    let l = &state.sim.living;
    let name = l.bots[l.by_id[&id]].name.clone();
    let args: &[&str] = match op {
        "hold" | "stay" => &["companion-control", "stay", &name],
        "follow" => &["companion-control", "follow", &name],
        "call" | "summon" => &["companion-control", "summon", &name],
        "pull" | "pull-on" => &["companion-control", "member-pull", "on", &name],
        "stop-pull" | "pull-off" => &["companion-control", "member-pull", "off", &name],
        _ => return Err(INVALID),
    };
    companions::panel::run(rt, state, who.conn, args, false, out);
    Ok(String::new())
}

pub(super) fn orders(
    rt: &GameRuntime,
    state: &mut WorldState,
    who: Owner,
    scope: &str,
    args: &[&str],
    out: &mut Vec<OutboundCmd>,
) -> Result<String, &'static str> {
    if scope != "main" {
        if let ["move", mode @ ("hold" | "follow" | "regroup")] = args
            && who.authorized(rt)
            && (scope == "all" || select(state, who, scope).is_some())
        {
            return control::apply(
                rt,
                state,
                who,
                l2_bot_ai_planning_core::clan_quest_buffs::parse_command(&format!(
                    ".{scope} {mode}"
                )),
                out,
            );
        }
        return Err(INVALID);
    }
    if who.main(state).is_none() {
        return Err("Invite a companion first.");
    }
    let (k, value) = match args {
        ["move" | "movement", v @ ("follow" | "hold")] => ("movement", *v),
        ["move", "regroup"] | ["regroup"] => ("regroup", ""),
        ["combat", v @ ("assist" | "protect" | "passive")] => ("combat", *v),
        ["pull", v @ ("auto" | "leader" | "off")] => ("pull", *v),
        ["loot", v @ ("on" | "off")] => ("loot", *v),
        _ => return Err(INVALID),
    };
    if k == "regroup" {
        companions::panel::run(
            rt,
            state,
            who.conn,
            &["companion-control", "regroup"],
            false,
            out,
        );
    } else {
        companions::panel::run(
            rt,
            state,
            who.conn,
            &["companion-control", k, value],
            false,
            out,
        );
    }
    Ok(String::new())
}

fn social(
    rt: &GameRuntime,
    state: &WorldState,
    who: Owner,
    op: &str,
    id: i64,
) -> Result<String, &'static str> {
    let l = &state.sim.living;
    let b = &l.bots[*l.by_id.get(&id).ok_or(INVALID)?];
    let now = state.epoch_now_ms();
    let mut db = rt.store.lock().map_err(|_| catalog::ERROR)?;
    let msg = match op {
        "add" => {
            let (_, _, ok) = b.friendship(who.id, now);
            if db
                .request_bot_friend(who.id, id, ok, now)
                .map_err(|_| catalog::ERROR)?
            {
                "Added."
            } else {
                "Declined."
            }
        }
        "remove" => {
            if db
                .remove_bot_friend(who.id, id)
                .map_err(|_| catalog::ERROR)?
            {
                "Removed."
            } else {
                INVALID
            }
        }
        "const" => match db
            .toggle_const(who.id, id, now)
            .map_err(|_| catalog::ERROR)?
        {
            Selection::Selected => "Selected.",
            Selection::Removed => "Removed from roster.",
            Selection::Full => "Const party is full.",
            Selection::NotFriend => INVALID,
        },
        _ => return Err(INVALID),
    };
    Ok(msg.into())
}

fn form(
    rt: &GameRuntime,
    state: &mut WorldState,
    who: Owner,
    out: &mut Vec<OutboundCmd>,
) -> Result<String, &'static str> {
    let friends = rt
        .store
        .lock()
        .map_err(|_| catalog::ERROR)?
        .bot_friends(who.id)
        .map_err(|_| catalog::ERROR)?;
    let selected = friends
        .iter()
        .filter(|(_, on)| *on)
        .map(|&(id, _)| id)
        .take(8)
        .collect::<Vec<_>>();
    let prior = preset::main_bots(state, who);
    // A stale empty selection must not dissolve a working party.
    if selected.is_empty()
        || !selected.iter().any(|id| {
            prior.contains(id)
                || crate::game_server::bots::living_world::const_party::candidates(state, *id)
                    .is_ok()
        })
    {
        return Err("No selected friends available.");
    }
    if let Some(p) = who.main(state) {
        state
            .sim
            .living
            .preserve_roster(who.id, &prior, Some(&selected));
        for id in prior {
            if !selected.contains(&id) {
                remove_member_from_party(state, p, id, PartyRemovalReason::Left, out);
            }
        }
    }
    let dist = state.sessions[&who.conn].party_hub.distribution;
    let mut joined = 0;
    for &id in &selected {
        if control::add_selected(state, who, id, dist, out).is_ok() {
            joined += 1
        }
    }
    Ok(format!(
        "Party invitations processed: {joined} / {}.",
        selected.len()
    ))
}

fn navigate(state: &WorldState, who: Owner, v: &mut Snapshot, op: &str, args: &[&str]) -> bool {
    let first = args.first().copied().unwrap_or_default();
    let search = v.tab == "recruit";
    let main = v.scope == "main";
    match (op, args) {
        ("tab", ["party" | "recruit" | "saved" | "support"])
            if (first != "saved" || v.leader) && (first != "support" || main && v.version == 2) =>
        {
            v.tab = first.into();
            v.page = 0;
        }
        _ if v.tab == "support" => return false,
        ("scope", [_])
            if first == "main"
                || v.leader
                    && (first == "all"
                        || first == "new" && v.can_create
                        || select(state, who, first).is_some()) =>
        {
            v.scope = first.into();
            v.page = 0;
            if first == "new" {
                v.tab = "recruit".into();
                v.source = "clan".into()
            }
        }
        ("source", ["friends" | "add" | "finder" | "clan"])
            if search && (first != "finder" || main) && (first != "clan" || v.leader) =>
        {
            v.source = first.into();
            v.page = 0;
        }
        ("groups" | "page", [_]) => {
            let Ok(next) = first.parse::<usize>() else {
                return false;
            };
            if op == "groups" && v.leader && next < v.group_pages {
                v.group_page = next
            }
            if op == "page" && next < v.pages {
                v.page = next
            }
        }
        ("filter", [query, level, role, sort @ ..])
            if search
                && matches!(v.source.as_str(), "finder" | "clan")
                && catalog::LEVELS.contains(level)
                && catalog::ROLES.contains(role)
                && (v.version == 2 && sort.len() == 1 && wire::SORTS.contains(&sort[0])
                    || v.version != 2 && sort.is_empty()) =>
        {
            v.query = if *query == "-" {
                String::new()
            } else {
                catalog::query(query)
            };
            v.level = level.to_string();
            v.role = role.to_string();
            v.page = 0;
            if let Some(s) = sort.first() {
                v.sort = s.to_string()
            }
        }
        _ => return false,
    }
    true
}

pub(super) fn apply(
    rt: &GameRuntime,
    state: &mut WorldState,
    who: Owner,
    v: &mut Snapshot,
    op: &str,
    args: &[&str],
    out: &mut Vec<OutboundCmd>,
) -> Result<String, &'static str> {
    if navigate(state, who, v, op, args) {
        return Ok(String::new());
    }
    let who = control::player(state, who.conn)?;
    let main = v.scope == "main";
    let scope = v.scope.as_str();
    let leader = v.leader;
    let source = v.source.as_str();
    match (v.tab.as_str(), op) {
        ("support", "support-set" | "support-reset") if main && v.version == 2 => {
            return companions::support_plan::update(
                state,
                who.conn,
                v,
                (op == "support-set").then_some(args),
            );
        }
        ("party", "order") => return orders(rt, state, who, scope, args, out),
        ("party", "dismiss") if leader && !main => {
            dismiss(state, select(state, who, scope).ok_or(REFRESH)?);
            v.scope = "main".into();
            return Ok("Party dismissed.".into());
        }
        ("saved", "save") if leader => return preset::save(rt, state, who),
        ("saved", "restore") if leader => {
            let msg = preset::restore(rt, state, who, out)?;
            control::reply(state, who.conn, &msg, out);
            return Ok(if msg.contains("unavailable:") {
                "Partially restored."
            } else {
                "Restored."
            }
            .into());
        }
        ("recruit", "form") if main && source == "friends" => return form(rt, state, who, out),
        _ => (),
    }
    let [id] = args else { return Err(INVALID) };
    let id = id.parse::<i64>().map_err(|_| INVALID)?;
    let row = v
        .rows
        .iter()
        .find(|r| r.id == id && r.actions & mask(op) != 0)
        .ok_or(INVALID)?;
    let l = &state.sim.living;
    if l.by_id.get(&id).is_none_or(|&i| l.bots[i].name != row.name) {
        return Err(REFRESH);
    }
    match (v.tab.as_str(), op) {
        ("party", _) if main => member(rt, state, who, id, op, out),
        ("party", "leader" | "kick") if leader => {
            let p = select(state, who, scope).ok_or(REFRESH)?;
            if !state.sim.parties.groups[&p].roster.contains(id) {
                return Err(REFRESH);
            }
            if op == "leader" {
                control::promote(state, p, id)?
            } else {
                remove(state, p, id);
            }
            Ok(String::new())
        }
        ("recruit", "invite") if scope != "all" => {
            if source == "friends"
                && !rt
                    .store
                    .lock()
                    .map_err(|_| catalog::ERROR)?
                    .bot_friend(who.id, id)
                    .map_err(|_| catalog::ERROR)?
            {
                return Err(REFRESH);
            }
            if source == "clan" && l.bots[l.by_id[&id]].clan_id != who.clan {
                return Err(REFRESH);
            }
            if main {
                let dist = state.sessions[&who.conn].party_hub.distribution;
                control::add_main(rt, state, who, id, dist, out)?;
            } else if leader {
                let current = if scope == "new" {
                    None
                } else {
                    Some(select(state, who, scope).ok_or(REFRESH)?)
                };
                let p = control::recruit(rt, state, who, current, id, out)?;
                v.scope = format!(
                    "p{}",
                    state
                        .sim
                        .parties
                        .squad(p)
                        .expect("member belongs to a squad")
                        .number
                )
            } else {
                return Err(INVALID);
            }
            Ok("Joined.".into())
        }
        ("recruit", "add") if source == "add" => social(rt, state, who, op, id),
        ("recruit", "const" | "remove") if source == "friends" && (op == "remove" || main) => {
            social(rt, state, who, op, id)
        }
        _ => Err(INVALID),
    }
}
