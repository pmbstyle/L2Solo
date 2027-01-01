//! Native SiegeTactics V1 and stock C4 .siege share the live order path.
//! Scope, engineer and tab selection are UI hints, never authority.
use super::*;
use crate::game_server::bots::siege::player;
use l2_c4_protocol::siege_tactics as tactics;
mod html;

#[derive(Default)]
pub(super) struct Window {
    revision: u32,
    current: Option<Box<View>>,
}
#[derive(Default)]
struct View {
    id: u32,
    native: bool,
    previous: Option<(i64, bool)>,
    tab: Tab,
    page: usize,
    group: String,
    target: String,
    engineer: i64,
    backup: i64,
}
#[derive(Default)]
enum Tab {
    #[default]
    Parties,
    Targets,
    Orders,
}

impl View {
    fn show(&mut self, tab: Tab) {
        self.tab = tab;
        self.page = 0;
        self.target.clear()
    }
    fn navigate(&mut self, args: &[&str]) -> bool {
        match args {
            ["tab", "parties"] => self.show(Tab::Parties),
            ["tab", "orders"] => self.show(Tab::Orders),
            ["tab", "targets"] => self.show(Tab::Targets),
            ["party", key] if key.len() <= 16 => {
                self.group = key.to_string();
                self.show(Tab::Targets);
            }
            ["page", i] if i.len() <= 2 => self.page = page_number(i).unwrap_or(0),
            ["target", key] if key.len() <= 32 => self.target = key.to_string(),
            ["engineer", id] => self.engineer = id.parse().unwrap_or(0),
            ["backup", id] => self.backup = id.parse().unwrap_or(0),
            _ => return false,
        }
        true
    }
}

pub(super) fn open(
    rt: &GameRuntime,
    s: &mut WorldState,
    who: Owner,
    name: Option<&str>,
    native: bool,
    out: &mut Vec<OutboundCmd>,
) {
    let now = s.epoch_now_ms();
    crate::game_server::siege::ensure_castles_initialized(&mut s.sim, &rt.store, now);
    let id = player::preferred(s, who.clan, name);
    let view = Box::new(View {
        id,
        native,
        group: "main".into(),
        ..Default::default()
    });
    render(rt, s, who, view, &[], false, out);
}

pub(super) fn handle(
    rt: &GameRuntime,
    s: &mut WorldState,
    who: Owner,
    parts: &[&str],
    out: &mut Vec<OutboundCmd>,
) {
    if let [_, "open", "1", more @ ..] = parts
        && more.len() <= 1
    {
        return open(rt, s, who, more.first().copied(), true, out);
    }
    let [_, revision, action, rest @ ..] = parts else {
        return;
    };
    let window = &mut s
        .sessions
        .get_mut(&who.conn)
        .expect("active connection has a session")
        .party_hub
        .siege;
    let Some(mut view) = window.current.take() else {
        return;
    };
    if window.revision.to_string() != *revision {
        if view.native {
            render(rt, s, who, view, &[], true, out)
        } else {
            window.current = Some(view);
        }
        return;
    }
    if *action == "close" {
        return;
    }
    if *action == "hub" {
        let version = s.sessions[&who.conn].party_hub.version;
        super::open(rt, s, who, version, "party", out);
        return;
    }
    let refresh = *action == "refresh" && rest.is_empty();
    let keep = view.native && refresh;
    let execute = if refresh || (!view.native && view.navigate(&parts[2..])) {
        &[][..]
    } else {
        &parts[2..]
    };
    render(rt, s, who, view, execute, keep, out);
}

fn render(
    rt: &GameRuntime,
    s: &mut WorldState,
    who: Owner,
    mut view: Box<View>,
    args: &[&str],
    keep: bool,
    out: &mut Vec<OutboundCmd>,
) {
    let mut page = player::snapshot(rt, s, who.conn, view.id, args, view.previous);
    let start = s
        .sim
        .sieges
        .iter()
        .find(|c| c.id == view.id)
        .map_or(0, |c| c.starts_at);
    let changed = view
        .previous
        .is_some_and(|key| key != (start, page.defending));
    if changed {
        view.show(Tab::Parties);
        if page.registered && page.message.is_empty() {
            page.message = "Castle ownership changed. Choose a new order.".into();
        }
    } else if args.first() == Some(&"now") && page.message == "Order issued." {
        view.show(Tab::Orders);
    }
    view.previous = Some((start, page.defending));
    let w = &mut s
        .sessions
        .get_mut(&who.conn)
        .expect("active connection has a session")
        .party_hub
        .siege;
    if !keep || changed {
        w.revision = w.revision.wrapping_add(1).max(1);
    }
    page.revision = w.revision;
    let text = if view.native {
        page.encode()
    } else {
        html::render(&mut view, &page)
    };
    w.current = Some(view);
    let packet = l2_c4_protocol::social_responses::encode_npc_html(0, &text);
    queue_send(&mut s.sessions, who.conn, &packet, out)
}
