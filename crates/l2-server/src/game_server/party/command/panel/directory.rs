//! The pre-hub V1 windows have no epoch in their protocol. Each owns a
//! separate last page, valid only for this character while the window is
//! open. Delegate mutations to the same checked handlers as the newer hub.
use super::*;
use l2_c4_protocol::bot_windows::{Candidate, recruitment};

#[derive(Default)]
pub(super) struct Window {
    visible: bool,
    view: Option<Box<Snapshot>>,
}
impl Window {
    fn select(session: &mut Session, finder: bool) -> &mut Self {
        if finder {
            &mut session.finder
        } else {
            &mut session.friends
        }
    }
}

fn action(
    rt: &GameRuntime,
    state: &mut WorldState,
    who: Owner,
    view: &mut Snapshot,
    args: &[&str],
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let finder = view.source == "finder";
    view.message.clear();
    let (op, id) = match args {
        ["refresh"] => return true,
        ["page", n] => {
            let Some(n) = page_number(n) else {
                return false;
            };
            if !finder && (n > view.page + 1 || n >= view.pages) {
                return false;
            }
            view.page = n;
            return true;
        }
        ["filter", query, level, role]
            if finder && catalog::LEVELS.contains(level) && catalog::ROLES.contains(role) =>
        {
            view.query = if *query == "-" {
                String::new()
            } else {
                catalog::query(query)
            };
            view.level = level.to_string();
            view.role = role.to_string();
            view.page = 0;
            return true;
        }
        ["tab", source @ ("friends" | "add")] if !finder => {
            view.source = source.to_string();
            view.page = 0;
            return true;
        }
        ["invite", name] if finder => {
            let Some(row) = view.rows.iter().find(|r| r.name == *name) else {
                return false;
            };
            ("invite", Some(row.id))
        }
        [op @ ("request" | "const" | "remove"), id]
            if !finder && (*op == "request") == (view.source == "add") =>
        {
            let Some(row) = view.rows.iter().find(|r| r.id.to_string() == *id) else {
                return false;
            };
            (if *op == "request" { "add" } else { *op }, Some(row.id))
        }
        ["form"] if view.source == "friends" => ("form", None),
        _ => return false,
    };
    render::validate(rt, state, who, view);
    let id = id.map(|n| n.to_string());
    let args = id.as_deref();
    view.message = match actions::apply(rt, state, who, view, op, args.as_slice(), out) {
        Ok(s) if s.is_empty() && finder => "Invitation processed.".into(),
        Ok(s) => s,
        Err(_) if finder => "Invitation declined or unavailable.".into(),
        Err(e) => e.into(),
    };
    true
}

pub(super) fn handle(
    rt: &GameRuntime,
    state: &mut WorldState,
    who: Owner,
    parts: &[&str],
    out: &mut Vec<OutboundCmd>,
) {
    let finder = parts[0] == "native-finder";
    let args = &parts[1..];
    let h = &mut state
        .sessions
        .get_mut(&who.conn)
        .expect("active connection has a session")
        .party_hub;
    let window = Window::select(h, finder);
    if args == ["open", "0"] {
        let source = if finder {
            "finder"
        } else if window.view.as_ref().is_some_and(|v| v.source == "add") {
            "add"
        } else {
            "friends"
        };
        *window = Window::default();
        return open(rt, state, who, 0, source, out);
    }
    let opening = args == ["open", "1"];
    if !opening && !window.visible {
        return;
    }
    if args == ["close"] {
        window.visible = false;
        return;
    }
    window.visible = true;
    let saved = window.view.take();
    let mut v = saved.unwrap_or_else(|| {
        let level = state.sessions[&who.conn]
            .actor
            .as_ref()
            .expect("in-world session has an actor")
            .level;
        Box::new(Snapshot {
            version: 1,
            tab: "recruit".into(),
            scope: "main".into(),
            source: if finder { "finder" } else { "friends" }.into(),
            level: catalog::level(level as i32).into(),
            role: "all".into(),
            sort: "level_asc".into(),
            ..Default::default()
        })
    });
    if opening {
        v.message.clear();
    }
    if opening || action(rt, state, who, &mut v, args, out) {
        v.rows.clear();
        v.pages = 1;
        v.selected = 0;
        v.total = 0;
        render::validate(rt, state, who, &mut v);
        if let Err(e) = catalog::fill(rt, state, who, &mut v) {
            v.rows.clear();
            v.page = 0;
            v.message = e.into();
        }
        let l = &state.sim.living;
        let now = state.epoch_now_ms();
        let data = v
            .rows
            .iter()
            .map(|r| {
                let b = &l.bots[l.by_id[&r.id]];
                let (trust, familiarity, _) = b.friendship(who.id, now);
                Candidate {
                    role: &b.role,
                    active: b.phase == "hot",
                    trust,
                    familiarity,
                    activity: &b.activity,
                    region: &b.current_region,
                }
            })
            .collect::<Vec<_>>();
        if let Some(text) = recruitment(&v, opening, 6, &data) {
            send_native(state, who, &text, out);
        }
    }
    Window::select(
        &mut state.sessions.get_mut(&who.conn).expect("active connection has a session").party_hub,
        finder,
    )
    .view = Some(v);
}

/// Old server HTML links open the same standard C4 panel. Changes must
/// reference the visible row of that panel, just like newer HTML clicks.
pub(super) fn html(
    rt: &GameRuntime,
    state: &mut WorldState,
    who: Owner,
    parts: &[&str],
    out: &mut Vec<OutboundCmd>,
) {
    let finder = parts[0] == "bot-party";
    let source = if finder {
        "finder"
    } else if parts.get(1) == Some(&"add") {
        "add"
    } else {
        "friends"
    };
    let h = &mut state
        .sessions
        .get_mut(&who.conn)
        .expect("active connection has a session")
        .party_hub;
    if parts.len() == 1 || matches!(parts.get(1), Some(&"open" | &"friends" | &"add")) {
        return open(rt, state, who, 0, source, out);
    }
    if h.actor != who.id
        || !h.page.as_ref().is_some_and(|v| {
            v.version == 0 && v.tab == "recruit" && (v.source == "finder") == finder
        })
    {
        return;
    }
    let mut v = h.page.take().expect("hub page is open");
    let op = parts[1];
    let arg = parts.get(2).copied().unwrap_or_default();
    match op {
        "level" if finder && catalog::LEVELS.contains(&arg) => {
            v.level = arg.into();
            v.page = 0
        }
        "role" if finder && catalog::ROLES.contains(&arg) => {
            v.role = arg.into();
            v.page = 0
        }
        "search" if finder => {
            v.query = catalog::query(arg);
            v.page = 0
        }
        "back" if finder => {
            v.query.clear();
            v.role = "all".into();
            v.level = "all".into();
            v.page = 0
        }
        "request" if !finder => {
            if let Some(row) = v.rows.iter().find(|r| r.name == arg) {
                let target = row.id.to_string();
                action(rt, state, who, &mut v, &[op, &target], out);
            }
        }
        _ => {
            let n = if matches!(op, "refresh" | "form") {
                2
            } else {
                3
            };
            action(rt, state, who, &mut v, &parts[1..n.min(parts.len())], out);
        }
    }
    render::publish(rt, state, who, v, out);
}
