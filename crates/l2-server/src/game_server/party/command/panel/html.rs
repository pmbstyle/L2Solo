//! Stock C4 clients use the very same revision and row validation. Only
//! numbers and server-controlled enum values are embedded in bypass links.
use super::*;
use crate::game_server::npc_dialog::{html_esc, html_link};
use std::fmt::Write;
fn link(v: &Snapshot, action: &str, arg: &str, label: &str) -> String {
    let command = format!("native-party-hub {action} {} {} {arg}", v.epoch, v.revision);
    html_link(label, command.trim_end(), "A8C9FF", true)
}
pub(super) fn render(v: &Snapshot) -> String {
    let mut s = String::from("<html><body><center><font color=\"LEVEL\">Party</font><br>");
    for (name, title) in [
        ("party", "Party"),
        ("recruit", "Recruit"),
        ("saved", "Saved"),
    ] {
        if name != "saved" || v.leader {
            let _ = write!(s, "{} &nbsp; ", link(v, "tab", name, title));
        }
    }
    s.push_str("<br>");
    if v.leader {
        if v.group_page > 0 {
            s.push_str(&link(v, "groups", &(v.group_page - 1).to_string(), "&lt;"))
        }
        for g in &v.groups {
            let _ = write!(s, "{} ", link(v, "scope", &g.key(), &g.key()));
        }
        if v.group_page + 1 < v.group_pages {
            s.push_str(&link(v, "groups", &(v.group_page + 1).to_string(), ">"))
        }
        if v.can_create {
            let _ = write!(
                s,
                "{} {}",
                link(v, "scope", "new", "New"),
                link(v, "scope", "all", "All")
            );
        }
        s.push_str("<br>");
    }
    s.push_str("</center>");
    if !v.message.is_empty() {
        let _ = write!(
            s,
            "<font color=\"LEVEL\">{}</font><br>",
            html_esc(&v.message)
        );
    }
    match v.tab.as_str() {
        "party" => {
            let _ = write!(s, "{} &nbsp; {}<br>", html_esc(&v.scope), v.movement);
            for cmd in ["follow", "hold", "regroup"] {
                let _ = write!(s, "{} ", link(v, "order", &format!("move {cmd}"), cmd));
            }
            s.push_str("<br>");
            if v.scope == "main" {
                for (kind, choices) in [
                    ("combat", &["assist", "protect", "passive"][..]),
                    ("pull", &["auto", "leader", "off"][..]),
                    ("loot", &["on", "off"][..]),
                ] {
                    let _ = write!(s, "{kind} &nbsp; ");
                    for cmd in choices {
                        let _ = write!(s, "{} ", link(v, "order", &format!("{kind} {cmd}"), cmd));
                    }
                    s.push_str("<br>");
                }
                s.push_str(&html_link(
                    "Companion controls",
                    "companion-control",
                    "A8C9FF",
                    true,
                ));
            } else if v.scope.starts_with('p') {
                s.push_str(&link(v, "dismiss", "", "Dismiss party"))
            }
        }
        "recruit" => {
            for (source, title) in [
                ("finder", "Search"),
                ("friends", "Friends"),
                ("add", "Add"),
                ("clan", "Clan"),
            ] {
                if (source != "finder" || v.scope == "main") && (source != "clan" || v.leader) {
                    let _ = write!(s, "{} ", link(v, "source", source, title));
                }
            }
            if matches!(v.source.as_str(), "finder" | "clan") {
                let _ = write!(
                    s,
                    "<br><edit var=\"q\" width=150 length=16>{} {}",
                    link(v, "filter", "$q all all", "Find"),
                    link(v, "filter", "- all all", "Clear")
                );
            } else if v.source == "friends" && v.scope == "main" {
                let _ = write!(
                    s,
                    "<br>{} ({}/8)",
                    link(v, "form", "", "Form party"),
                    v.selected
                );
            }
        }
        "saved" => {
            let _ = write!(
                s,
                "{} &nbsp; {}",
                link(v, "save", "", "Save"),
                link(v, "restore", "", "Restore")
            );
        }
        _ => (),
    }
    for row in &v.rows {
        let _ = write!(
            s,
            "<br><font color=\"LEVEL\">{}</font> ",
            html_esc(&row.name)
        );
        if row.level > 0 {
            let _ = write!(s, "Lv {} ", row.level);
        }
        if row.expected > 0 {
            let _ = write!(s, "{}/{} ", row.count, row.expected);
        }
        let _ = write!(s, "{} {}<br>", html_esc(&row.detail), html_esc(&row.note));
        let target = row.id.to_string();
        for (flag, cmd, label) in [
            (
                wire::HOLD,
                if row.selected { "follow" } else { "hold" },
                if row.selected { "Follow" } else { "Hold" },
            ),
            (wire::CALL, "call", "Call"),
            (
                wire::PULL,
                if row.count > 0 { "stop-pull" } else { "pull" },
                if row.count > 0 { "Stop pull" } else { "Pull" },
            ),
            (wire::LEADER, "leader", "Lead"),
            (wire::KICK, "kick", "Kick"),
            (wire::INVITE, "invite", "Invite"),
            (wire::ADD, "add", "Add"),
            (
                wire::CONST,
                "const",
                if row.selected { "Unselect" } else { "Select" },
            ),
            (wire::REMOVE, "remove", "Remove"),
        ] {
            if row.actions & flag != 0 {
                let _ = write!(s, "{} ", link(v, cmd, &target, label));
            }
        }
    }
    s.push_str("<br><center>");
    if v.page > 0 {
        s.push_str(&link(v, "page", &(v.page - 1).to_string(), "Prev"))
    }
    let _ = write!(s, " {} / {} ", v.page + 1, v.pages);
    if v.page + 1 < v.pages {
        s.push_str(&link(v, "page", &(v.page + 1).to_string(), "Next"))
    }
    let _ = write!(
        s,
        "<br>{}</center></body></html>",
        link(v, "refresh", "", "Refresh")
    );
    s
}
