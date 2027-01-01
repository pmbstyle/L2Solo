//! Stock clients have no tactical map. Keep each list to six entries and
//! offer the same actions as the native window, using server IDs only.
use super::{Tab, View, tactics::*};
use crate::game_server::npc_dialog::{html_esc as esc, html_link};
use std::fmt::Write;
const PAGE: usize = 6;
fn name(key: &str) -> String {
    if key == "main" {
        "Main".into()
    } else {
        key.to_uppercase()
    }
}
fn verb(action: &str, defending: bool) -> &str {
    match (action, defending) {
        ("hold", true) => "Defend position",
        ("attack", true) => "Counterattack",
        ("hold", false) => "Hold position",
        ("attack", false) => "Attack",
        ("clear", _) => "Clear approach",
        ("golem", _) => "Deploy golem",
        _ => "Order",
    }
}
fn link(m: &Snapshot, label: &str, spec: &str) -> String {
    html_link(
        label,
        &format!("siege-tactics {} {spec}", m.revision),
        "A8C9FF",
        true,
    )
}
fn pages(s: &mut String, m: &Snapshot, page: usize, total: usize) {
    if page > 0 {
        s.push_str(&link(m, "Previous", &format!("page {}", page - 1)));
    }
    if (page + 1) * PAGE < total {
        s.push_str(&link(m, "Next", &format!("page {}", page + 1)));
    }
}
fn objective<'a>(m: &'a Snapshot, o: &'a Active) -> &'a str {
    m.targets
        .iter()
        .find(|t| t.key == o.target)
        .map_or(o.target.as_str(), |t| t.label.as_str())
}
fn target(s: &mut String, m: &Snapshot, v: &mut View, p: &Party, t: &Target) {
    let _ = write!(
        s,
        "<font color=\"LEVEL\">{}</font> · {}<br>",
        esc(&t.label),
        link(m, "Choose another", "tab targets")
    );
    let engineers: Vec<_> = p.members.iter().filter(|b| b.engineer).collect();
    if !engineers.iter().any(|b| b.id == v.engineer) {
        v.engineer = 0;
    }
    if v.backup == v.engineer || !engineers.iter().any(|b| b.id == v.backup) {
        v.backup = 0;
    }
    let golem = t.flags & GOLEM != 0;
    if golem && !engineers.is_empty() {
        for (label, key, current) in [
            ("Engineer", "engineer", v.engineer),
            ("Backup", "backup", v.backup),
        ] {
            let backup = key == "backup";
            if backup && (v.engineer == 0 || engineers.len() < 2) {
                break;
            }
            let _ = write!(s, "<br>{label}<br>");
            if backup {
                s.push_str(&link(m, "None", "backup 0"));
            }
            for b in &engineers {
                if backup && b.id == v.engineer {
                    continue;
                }
                let mark = if current == b.id { "* " } else { "" };
                let _ = write!(
                    s,
                    "{} ",
                    link(m, &format!("{mark}{}", b.name), &format!("{key} {}", b.id))
                );
            }
        }
        s.push_str("<br>");
    }
    if !m.active || !m.ready {
        return;
    }
    let intact = t.flags & DONE == 0;
    for (kind, allowed) in [
        ("hold", true),
        (
            "attack",
            intact && t.key != "camp" && t.flags & (WALL | HOLD_ONLY) == 0,
        ),
        ("clear", t.flags & CLEAR != 0),
        ("golem", intact && golem && v.engineer != 0),
    ] {
        if !allowed {
            continue;
        }
        let mut spec = format!("now {kind} {} {}", t.key, p.key);
        if kind == "golem" {
            let _ = write!(spec, " {}", v.engineer);
            if v.backup != 0 {
                let _ = write!(spec, " {}", v.backup);
            }
        }
        let _ = write!(s, "{}<br>", link(m, verb(kind, m.defending), &spec));
    }
}
fn lists(s: &mut String, m: &Snapshot, v: &mut View, p: &Party) {
    let start = v.page * PAGE;
    match v.tab {
        Tab::Parties => {
            for g in m.parties.iter().skip(start).take(PAGE) {
                let alive = g.members.iter().filter(|b| b.alive).count();
                let _ = write!(
                    s,
                    "{} · {} · {alive}/{}<br>",
                    link(m, &name(&g.key), &format!("party {}", g.key)),
                    esc(&g.leader),
                    g.members.len()
                );
                if let Some(o) = m.orders.iter().find(|o| o.groups.contains(&g.key)) {
                    let _ = write!(
                        s,
                        "{} {} · {}<br>",
                        verb(o.kind, m.defending),
                        esc(objective(m, o)),
                        link(m, "Release", &format!("release {}", g.key))
                    );
                } else {
                    s.push_str("No order · Fight nearby enemies<br>");
                }
                if let Some(b) = g.members.iter().find(|b| {
                    b.action.starts_with("siege_waiting_") || b.action == "siege_returning"
                }) {
                    let _ = write!(
                        s,
                        "{}<br>",
                        esc(&b.action.trim_start_matches("siege_").replace('_', " "))
                    );
                }
            }
            if !m.parties[0].excluded.is_empty() {
                let _ = write!(
                    s,
                    "<br>Outside clan: {}<br>",
                    esc(&m.parties[0].excluded.join(", "))
                );
            }
            pages(s, m, v.page, m.parties.len())
        }
        Tab::Orders => {
            let _ = write!(s, "Selected party {}<br>", name(&p.key));
            for o in m.orders.iter().skip(start).take(PAGE) {
                let groups = o
                    .groups
                    .iter()
                    .map(|k| name(k))
                    .collect::<Vec<_>>()
                    .join(", ");
                let _ = write!(
                    s,
                    "<br><font color=\"LEVEL\">{} · {}</font><br>{} · ",
                    verb(o.kind, m.defending),
                    esc(objective(m, o)),
                    esc(&groups)
                );
                if !o.groups.contains(&p.key) {
                    let _ = write!(
                        s,
                        "{} | ",
                        link(
                            m,
                            &format!("Add {}", name(&p.key)),
                            &format!("reinforce {} {}", o.id, p.key)
                        )
                    );
                }
                let _ = write!(s, "{}<br>", link(m, "Stop", &format!("stop {}", o.id)));
            }
            if m.orders.is_empty() {
                s.push_str("No active orders.<br>");
            }
            pages(s, m, v.page, m.orders.len())
        }
        Tab::Targets => {
            let _ = write!(s, "{} · {}<br>", name(&p.key), esc(&p.leader));
            if let Some(t) = m.targets.iter().find(|t| t.key == v.target) {
                target(s, m, v, p, t);
            } else {
                for t in m.targets.iter().skip(start).take(PAGE) {
                    let _ = write!(
                        s,
                        "{}{}<br>",
                        link(m, &t.label, &format!("target {}", t.key)),
                        if t.flags & DONE != 0 {
                            " (destroyed)"
                        } else {
                            ""
                        }
                    );
                }
                pages(s, m, v.page, m.targets.len())
            }
        }
    }
}
pub(super) fn render(v: &mut View, m: &Snapshot) -> String {
    let title = if m.defending {
        "Castle Defense"
    } else {
        "Siege Tactics"
    };
    let mut s = format!(
        "<html><body><center><font color=\"LEVEL\">{} {title}</font></center><br>",
        esc(&m.castle)
    );
    if !m.message.is_empty() && m.message != "Clan leader required." {
        let _ = write!(s, "<font color=\"LEVEL\">{}</font><br>", esc(&m.message));
    }
    if m.message == "Clan leader required." {
        s.push_str("A clan leader of level 4 or higher is required.");
    } else if !m.registered && !m.parties.is_empty() {
        s.push_str(
            "Register your clan with the castle messenger. Defenders need approval from the owner.",
        );
    } else if !m.parties.is_empty() {
        let party = m
            .parties
            .iter()
            .find(|g| g.key == v.group)
            .unwrap_or(&m.parties[0]);
        v.group.clone_from(&party.key);
        s.push_str(if m.active {
            "Siege active<br>"
        } else {
            "Waiting for the siege<br>"
        });
        let _ = write!(
            s,
            "{} | {} | {} | {}<br><br>",
            link(m, "Parties", "tab parties"),
            link(m, "Objectives", "tab targets"),
            link(m, "Orders", "tab orders"),
            link(m, "Refresh", "refresh")
        );
        lists(&mut s, m, v, party);
    }
    let _ = write!(s, "<br>{}</body></html>", link(m, "Party Hub", "hub"));
    s
}
