//! The V1/V2 party window and the HTML fallback share the same checked
//! action router. Store only the last page, never a full population snapshot.
use super::{
    control::{self, Owner},
    *,
};
use crate::game_server::{npc_dialog::send_npc_html, observer_bridge::class_name};
use companions::orders::{Motion, Pull, Stance};
use l2_c4_protocol::party_hub::{self as wire, Group, Row, Snapshot};
mod actions;
mod catalog;
mod directory;
mod html;
mod legacy;
mod render;
mod siege;
mod status;
#[cfg(test)]
mod tests;

#[derive(Default)]
pub(in crate::game_server) struct Session {
    epoch: u64,
    version: u8,
    legacy: u8,
    friends: directory::Window,
    finder: directory::Window,
    status: status::Window,
    siege: siege::Window,
    pub(super) distribution: i32,
    actor: i64,
    pub(super) page: Option<Box<Snapshot>>,
}

impl Session {
    fn bind(&mut self, actor: i64) {
        if self.actor != 0 && self.actor != actor {
            self.reset();
        }
        self.actor = actor;
    }

    pub(in crate::game_server) fn reset(&mut self) {
        self.page = None;
        self.actor = 0;
        self.friends = Default::default();
        self.finder = Default::default();
        self.status = Default::default();
        self.siege = Default::default();
        self.legacy = 0;
        self.distribution = 0;
        self.epoch = self.epoch.wrapping_add(1);
    }
}

fn page_number(raw: &str) -> Option<usize> {
    if raw.len() > 6 || !raw.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    raw.parse().ok()
}

fn send_native(state: &mut WorldState, who: Owner, text: &str, out: &mut Vec<OutboundCmd>) {
    let packet = l2_c4_protocol::social_responses::encode_npc_html(who.id as i32, text);
    queue_send(&mut state.sessions, who.conn, &packet, out);
}

fn owner(state: &WorldState, conn: u64) -> Option<Owner> {
    let s = state.sessions.get(&conn)?;
    let actor = s.actor.as_ref()?;
    (s.phase == ConnPhase::InWorld && state.char_to_conn.get(&actor.char_id) == Some(&conn))
        .then_some(Owner {
            conn,
            id: actor.char_id,
            clan: actor.clan_id,
        })
}

fn select(state: &WorldState, owner: Owner, scope: &str) -> Option<u64> {
    if scope == "main" {
        return owner.main(state);
    }
    let n = scope.strip_prefix('p')?.parse::<u32>().ok()?;
    let p = state.sim.parties.number(owner.id, n)?;
    let s = state.sim.parties.squad(p)?;
    valid_main(state, s).then_some(p)
}

fn open(
    rt: &GameRuntime,
    state: &mut WorldState,
    owner: Owner,
    version: u8,
    target: &str,
    out: &mut Vec<OutboundCmd>,
) {
    if !matches!(target, "party" | "finder" | "friends" | "add" | "clan") {
        return;
    }
    let hub = &mut state
        .sessions
        .get_mut(&owner.conn)
        .expect("active connection has a session")
        .party_hub;
    hub.version = version;
    hub.legacy = 0;
    hub.epoch = hub.epoch.wrapping_add(1).max(1);
    let mut view = Snapshot {
        version,
        epoch: hub.epoch,
        tab: if target == "party" {
            "party"
        } else {
            "recruit"
        }
        .into(),
        scope: "main".into(),
        source: if target == "party" { "friends" } else { target }.into(),
        level: "all".into(),
        role: "all".into(),
        sort: "level_asc".into(),
        ..Default::default()
    };
    if hub.actor == owner.id
        && let Some(old) = hub.page.take()
    {
        view.group_page = old.group_page;
        if target == "party" {
            if old.scope != "new" {
                view.scope = old.scope
            }
            view.source = old.source;
        }
    }
    hub.actor = owner.id;
    render::publish(rt, state, owner, Box::new(view), out)
}

pub(in crate::game_server) fn shortcut(
    rt: &GameRuntime,
    state: &mut WorldState,
    conn: u64,
    text: &str,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(who) = owner(state, conn) else {
        return false;
    };
    state
        .sessions
        .get_mut(&conn)
        .expect("active connection has a session")
        .party_hub
        .bind(who.id);
    let mut words = text.split_whitespace();
    let command = words.next().unwrap_or_default();
    if command.eq_ignore_ascii_case(".siege") {
        let name = words.next();
        if words.next().is_some() {
            return false;
        }
        siege::open(rt, state, who, name, false, out);
        return true;
    }
    if matches!(
        command.to_ascii_lowercase().as_str(),
        ".bs" | ".botstatus" | ".bpath" | ".botpath"
    ) {
        let path =
            command.eq_ignore_ascii_case(".bpath") || command.eq_ignore_ascii_case(".botpath");
        status::inspect(rt, state, who, words.next(), path, out);
        return true;
    }
    let target = match text.to_ascii_lowercase().as_str() {
        ".b" | ".bot" | ".companion" => "party",
        ".bp" | ".botparty" => "finder",
        ".bf" | ".botfriends" => "friends",
        ".bf add" | ".botfriends add" => "add",
        ".leave" => {
            rt.on_dismiss_party(state, conn, out);
            return true;
        }
        _ => {
            let (op, arg) = text.split_once(' ').unwrap_or((text, ""));
            if op.eq_ignore_ascii_case(".kick") {
                rt.on_oust_party_member(state, conn, arg.trim(), out);
                return true;
            }
            if op.eq_ignore_ascii_case(".invite") || op.eq_ignore_ascii_case("/invite") {
                let dist = state.sessions[&conn].party_hub.distribution;
                let accepted = control::player(state, conn).and_then(|who| {
                    let id = control::named(state, arg.trim())?;
                    control::add_main(rt, state, who, id, dist, out)
                });
                if let Err(e) = accepted {
                    control::reply(state, conn, e, out)
                }
                return true;
            }
            return false;
        }
    };
    let version = state.sessions[&conn].party_hub.version;
    open(rt, state, who, version, target, out);
    true
}

pub(in crate::game_server) fn handle(
    rt: &GameRuntime,
    state: &mut WorldState,
    conn: u64,
    parts: &[&str],
    out: &mut Vec<OutboundCmd>,
) {
    let Some(who) = owner(state, conn) else {
        return;
    };
    state
        .sessions
        .get_mut(&conn)
        .expect("active connection has a session")
        .party_hub
        .bind(who.id);
    match parts.first().copied() {
        Some("siege-tactics") => return siege::handle(rt, state, who, parts, out),
        Some("native-party") => return legacy::handle(rt, state, who, parts, out),
        Some("native-finder" | "native-friends") => {
            return directory::handle(rt, state, who, parts, out);
        }
        Some("native-status") => return status::handle(rt, state, who, parts, out),
        Some("bot-status" | "bot-path") => {
            return status::inspect(
                rt,
                state,
                who,
                parts.get(1).copied(),
                parts[0] == "bot-path",
                out,
            );
        }
        Some("bot-friends" | "bot-party") => return directory::html(rt, state, who, parts, out),
        Some("native-party-hub") => (),
        _ => return,
    }
    if let [_, "assist", id] = parts {
        if let Ok(id) = id.parse::<i64>() {
            actions::assist(rt, state, who, id, out)
        }
        return;
    }
    if let [_, "open", v, rest @ ..] = parts {
        if !matches!(*v, "0" | "1" | "2") || rest.len() > 1 {
            return;
        }
        open(
            rt,
            state,
            who,
            v.parse().unwrap_or(0),
            rest.first().copied().unwrap_or("party"),
            out,
        );
        return;
    }
    let [_, op, epoch, rest @ ..] = parts else {
        return;
    };
    let hub = &mut state
        .sessions
        .get_mut(&conn)
        .expect("active connection has a session")
        .party_hub;
    if hub.actor != who.id || hub.epoch.to_string() != *epoch {
        return;
    }
    if *op == "close" {
        hub.page = None;
        return;
    }
    let Some(mut view) = hub.page.take() else {
        return;
    };
    view.message.clear();
    let mut ready = false;
    if let [rev, ..] = rest {
        ready = view.revision.to_string() == *rev;
    }
    reconcile(state);
    let valid = render::validate(rt, state, who, &mut view);
    if *op != "refresh" && ready && valid {
        view.message = actions::apply(rt, state, who, &mut view, op, &rest[1..], out)
            .unwrap_or_else(str::to_owned);
    }
    render::publish(rt, state, who, view, out);
}
