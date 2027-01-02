//! NativeStatus V1 and the stock client's HTML inspector. Details are
//! projected on demand from the live actor or the resident cold bot.
use super::*;
use crate::game_server::{
    bots::{living_world::BotState, status as info},
    npc_dialog::{html_esc, html_link},
};
use l2_c4_protocol::bot_windows::{Identity, StatusPage, StatusRow};
use std::fmt::Write;

#[derive(Default)]
pub(super) struct Window {
    native: bool,
    view: Option<Box<View>>,
}
struct View {
    actor: i64,
    selected: Option<(i64, String)>,
    tab: &'static str,
    page: usize,
    visible: Vec<(i64, String)>,
    open: bool,
}

fn identity(rt: &GameRuntime, b: &BotState) -> Identity {
    Identity {
        name: b.name.clone(),
        level: b.level,
        class_id: b.class_id,
        class_name: class_name(&rt.world_data, b.class_id as i32),
    }
}
fn percent(n: f64, max: f64) -> u8 {
    if !n.is_finite() || !max.is_finite() || max <= 0. {
        return 101;
    }
    (n / max * 100.).round().clamp(0., 100.) as u8
}

fn fields(rows: Vec<(&str, String)>) -> Vec<StatusRow> {
    let mut out = Vec::with_capacity(rows.len());
    for (label, value) in rows {
        let field = wire::field(if value.is_empty() { "none" } else { &value }, 1024);
        let mut text = field.as_str();
        let mut continued = false;
        while !text.is_empty() {
            let mut len = wire::field(text, 64).len();
            if len < text.len()
                && let Some(space) = text[..len].rfind(' ')
                && space > 32
            {
                len = space;
            }
            let title = if continued {
                format!("{label} (cont.)")
            } else {
                label.to_string()
            };
            out.push(StatusRow::Field(title, text[..len].to_string()));
            text = text[len..].trim_start();
            continued = true;
        }
    }
    out
}

fn collect(rt: &GameRuntime, state: &WorldState, v: &mut View, opening: bool) -> StatusPage {
    let mut p = StatusPage {
        tab: v.tab,
        phase: "list",
        pages: 1,
        hp: 101,
        mp: 101,
        open: opening,
        ..Default::default()
    };
    v.visible.clear();
    let l = &state.sim.living;
    if let Some((_, name)) = &v.selected {
        p.bot.name = name.clone()
    }
    if v.tab == "list" {
        let mut hot = l
            .bots
            .iter()
            .filter(|b| b.phase == "hot")
            .collect::<Vec<_>>();
        let mut page = Snapshot {
            page: v.page,
            ..Default::default()
        };
        let range = catalog::page(
            &mut page,
            &mut hot,
            |a, b| catalog::compare(&a.name, &b.name).then(a.id.cmp(&b.id)),
            true,
        );
        p.total = page.total;
        p.page = page.page;
        p.pages = page.pages;
        for b in &hot[range] {
            v.visible.push((b.id, b.name.clone()));
            p.rows.push(StatusRow::Bot(
                identity(rt, b),
                format!(
                    "{} / {}",
                    b.activity.replace('_', " "),
                    info::intent(state, b)
                ),
            ));
        }
    } else if let Some((id, name)) = &v.selected
        && let Some(&i) = l.by_id.get(id)
        && l.bots[i].name == *name
    {
        let b = &l.bots[i];
        let hot = b.phase == "hot";
        p.bot = identity(rt, b);
        p.phase = if hot { "active" } else { "background" };
        let hp = if hot {
            state
                .hot_world
                .get_entity(*id as u32)
                .map_or(b.hp, |s| s.hp as f64)
        } else {
            b.hp
        };
        p.hp = percent(hp, b.max_hp);
        p.mp = percent(b.mp, b.max_mp);
        let rows = fields(info::fields(
            rt,
            state,
            state.char_to_conn[&v.actor],
            b,
            v.tab == "details",
        ));
        p.total = rows.len();
        p.pages = p.total.div_ceil(8).max(1);
        p.page = v.page.min(p.pages - 1);
        p.rows = rows.into_iter().skip(p.page * 8).take(8).collect();
    } else {
        p.phase = "missing";
        p.message = "Character is unavailable. Try Refresh.".into();
    }
    v.page = p.page;
    p
}

fn html(p: &StatusPage) -> String {
    let mut s =
        "<html><title>Bot Status</title><body><center><font color=\"LEVEL\">Bot Status</font><br>"
            .to_string();
    if p.tab != "list" {
        let _ = write!(
            s,
            "{} / Lv {} {}<br>HP {} &nbsp; MP {} &nbsp; {}<br>",
            html_esc(&p.bot.name),
            p.bot.level,
            html_esc(&p.bot.class_name),
            p.hp,
            p.mp,
            p.phase
        );
    }
    if !p.message.is_empty() {
        let _ = write!(s, "{}<br>", html_esc(&p.message));
    }
    for (i, row) in p.rows.iter().enumerate() {
        match row {
            StatusRow::Bot(b, note) => {
                let _ = write!(
                    s,
                    "{} Lv {} {}<br1>{}<br>",
                    html_link(&b.name, &format!("native-status row {i}"), "A8C9FF", true),
                    b.level,
                    html_esc(&b.class_name),
                    html_esc(note)
                );
            }
            StatusRow::Field(k, v) => {
                let _ = write!(
                    s,
                    "<font color=\"LEVEL\">{}</font> {}<br>",
                    html_esc(k),
                    html_esc(v)
                );
            }
        }
    }
    if p.page > 0 {
        s.push_str(&html_link(
            "Prev",
            &format!("native-status page {}", p.page - 1),
            "A8C9FF",
            true,
        ))
    }
    let _ = write!(s, " {}/{} ", p.page + 1, p.pages);
    if p.page + 1 < p.pages {
        s.push_str(&html_link(
            "Next",
            &format!("native-status page {}", p.page + 1),
            "A8C9FF",
            true,
        ))
    }
    s.push_str("<br>");
    for (op, label) in [
        ("list", "List"),
        ("tab overview", "Overview"),
        ("tab details", "Details"),
        ("refresh", "Refresh"),
    ] {
        if op.starts_with("tab") && p.bot.name.is_empty() {
            continue;
        }
        s.push_str(&html_link(
            label,
            &format!("native-status {op}"),
            "A8C9FF",
            true,
        ));
        s.push_str(" &nbsp; ");
    }
    s.push_str("</center></body></html>");
    s
}

fn publish(
    rt: &GameRuntime,
    state: &mut WorldState,
    who: Owner,
    mut v: Box<View>,
    opening: bool,
    out: &mut Vec<OutboundCmd>,
) {
    v.open = true;
    let p = collect(rt, state, &mut v, opening);
    let window = &mut state
        .sessions
        .get_mut(&who.conn)
        .expect("active connection has a session")
        .party_hub
        .status;
    window.view = Some(v);
    if window.native {
        if let Some(payload) = p.encode() {
            send_native(state, who, &payload, out)
        }
    } else {
        send_npc_html(&mut state.sessions, who.conn, 0, &html(&p), out);
    }
}

fn path(state: &mut WorldState, who: Owner, bot: Option<i64>, out: &mut Vec<OutboundCmd>) {
    let mut s="<html><title>Bot Path</title><body><center><font color=\"LEVEL\">Bot Path Diagnostics</font><br>".to_string();
    for b in state
        .sim
        .living
        .bots
        .iter()
        .filter(|b| b.phase == "hot" && bot.is_none_or(|id| b.id == id))
        .take(14)
    {
        let (count, moving) = info::movement(state, b);
        let _ = write!(
            s,
            "{} / {} / {} waypoints<br1>{},{},{} to {},{},{}<br>",
            html_esc(&b.name),
            if moving { "moving" } else { "idle" },
            count,
            b.loc_x,
            b.loc_y,
            b.loc_z,
            b.target_x,
            b.target_y,
            b.target_z
        );
        if bot.is_some() {
            let _ = write!(
                s,
                "{} / {}<br>Stalled samples {}<br>",
                html_esc(&b.activity),
                html_esc(info::intent(state, b)),
                b.move_stalled_samples
            );
            for (x, y, z) in b.route.iter().take(12) {
                let _ = write!(s, "{x},{y},{z}<br1>");
            }
        }
    }
    s.push_str("</center></body></html>");
    send_npc_html(&mut state.sessions, who.conn, 0, &s, out);
}

pub(super) fn inspect(
    rt: &GameRuntime,
    state: &mut WorldState,
    who: Owner,
    name: Option<&str>,
    show_path: bool,
    out: &mut Vec<OutboundCmd>,
) {
    let l = &state.sim.living;
    let id = if let Some(n) = name {
        let Some(id) = l.named(n) else {
            return control::reply(state, who.conn, "Bot not found.", out);
        };
        Some(id)
    } else {
        state.sessions[&who.conn]
            .target_id
            .map(i64::from)
            .filter(|id| l.by_id.contains_key(id))
    };
    if show_path {
        return path(state, who, id, out);
    }
    let selected = id.map(|id| (id, l.bots[l.by_id[&id]].name.clone()));
    let view = Box::new(View {
        actor: who.id,
        selected,
        tab: if id.is_some() { "overview" } else { "list" },
        page: 0,
        visible: vec![],
        open: true,
    });
    publish(rt, state, who, view, true, out);
}

pub(super) fn handle(
    rt: &GameRuntime,
    state: &mut WorldState,
    who: Owner,
    parts: &[&str],
    out: &mut Vec<OutboundCmd>,
) {
    let window = &mut state
        .sessions
        .get_mut(&who.conn)
        .expect("active connection has a session")
        .party_hub
        .status;
    if let [_, "open", ver @ ("0" | "1")] = parts {
        window.native = *ver == "1";
        let name = window
            .view
            .as_ref()
            .filter(|v| v.actor == who.id)
            .and_then(|v| v.selected.as_ref().map(|(_, n)| n.clone()));
        return inspect(rt, state, who, name.as_deref(), false, out);
    }
    let Some(v) = window.view.as_mut().filter(|v| v.open && v.actor == who.id) else {
        return;
    };
    let mut opening = false;
    match parts {
        [_, "close"] => {
            v.open = false;
            v.visible.clear();
            return;
        }
        [_, "refresh"] => (),
        [_, "list"] => {
            v.tab = "list";
            v.page = 0
        }
        [_, "tab", tab @ ("overview" | "details")] if v.selected.is_some() => {
            v.tab = if *tab == "overview" {
                "overview"
            } else {
                "details"
            };
            v.page = 0
        }
        [_, "page", n] => {
            let Some(n) = page_number(n) else { return };
            v.page = n
        }
        [_, "inspect", name] if v.tab == "list" && window.native => {
            let Some(bot) = v.visible.iter().find(|(_, n)| n == name) else {
                return;
            };
            v.selected = Some(bot.clone());
            v.tab = "overview";
            v.page = 0;
            opening = true;
        }
        [_, "row", n] if v.tab == "list" && !window.native => {
            let Some(bot) = page_number(n).and_then(|i| v.visible.get(i)) else {
                return;
            };
            v.selected = Some(bot.clone());
            v.tab = "overview";
            v.page = 0;
            opening = true;
        }
        _ => return,
    }
    let v = window.view.take().expect("status window is open");
    publish(rt, state, who, v, opening, out);
}
