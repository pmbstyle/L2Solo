//! Recruitment has no SQL lookup per candidate. Narrow the page before
//! formatting names and notes. Invitation rechecks the live activity.
use super::*;
use crate::game_server::bots::living_world::BotState;
use std::collections::HashMap;
pub(super) const LEVELS: [&str; 7] = ["all", "1-19", "20-39", "40-49", "50-59", "60-69", "70+"];
pub(super) const ROLES: [&str; 8] = [
    "all", "tank", "melee", "mage", "archer", "support", "healer", "spoiler",
];
pub(super) const ERROR: &str = "Could not read the friend roster.";
pub(super) fn query(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(16)
        .collect()
}
pub(super) fn level(n: i32) -> &'static str {
    match n {
        ..=19 => "1-19",
        20..=39 => "20-39",
        40..=49 => "40-49",
        50..=59 => "50-59",
        60..=69 => "60-69",
        _ => "70+",
    }
}
fn role(s: &str) -> &str {
    match s {
        "dps" | "dagger" | "crafter" | "fighter" => "melee",
        "buffer" => "support",
        s => s,
    }
}
pub(super) fn compare(a: &str, b: &str) -> std::cmp::Ordering {
    a.bytes()
        .map(|c| c.to_ascii_lowercase())
        .cmp(b.bytes().map(|c| c.to_ascii_lowercase()))
}
pub(super) fn page<T>(
    v: &mut Snapshot,
    rows: &mut [T],
    mut compare: impl FnMut(&T, &T) -> std::cmp::Ordering,
    exact: bool,
) -> std::ops::Range<usize> {
    let pages = rows.len().div_ceil(8).max(1);
    v.page = v.page.min(pages - 1);
    let start = v.page * 8;
    let end = (start + 8).min(rows.len());
    v.total = if exact { rows.len() } else { 0 };
    v.pages = if exact {
        pages
    } else {
        (v.page + 2).min(pages)
    };
    if start > 0 {
        rows.select_nth_unstable_by(start, &mut compare);
    }
    let len = end - start;
    if end < rows.len() {
        rows[start..].select_nth_unstable_by(len, &mut compare);
    }
    rows[start..end].sort_unstable_by(compare);
    start..end
}
fn row(rt: &GameRuntime, b: &BotState, actions: u16, note: String) -> Row {
    Row {
        id: b.id,
        name: b.name.clone(),
        class_id: Some(b.class_id as i32),
        level: b.level,
        detail: class_name(&rt.world_data, b.class_id as i32),
        note,
        actions,
        ..Default::default()
    }
}
fn search(rt: &GameRuntime, state: &WorldState, who: Owner, v: &mut Snapshot) {
    let additional = v.scope != "main";
    let filtered = v.source == "clan" && v.leader;
    let mut found = vec![];
    for b in &state.sim.living.bots {
        if (filtered && b.clan_id != who.clan)
            || (v.level != "all" && v.level != level(b.level))
            || (v.role != "all" && v.role != role(&b.role))
            || (!v.query.is_empty()
                && !b
                    .name
                    .as_bytes()
                    .windows(v.query.len())
                    .any(|s| s.eq_ignore_ascii_case(v.query.as_bytes())))
        {
            continue;
        }
        let own = v.leader && b.clan_id == who.clan;
        let eligible =
            companions::invite::check(state, b.id, (own || additional).then_some(who.clan))
                .and_then(|b| companions::availability(state, who.conn, b, own));
        found.push((b, eligible))
    }
    let sort = v.sort.clone();
    let v1 = v.version == 1;
    let range = page(
        v,
        &mut found,
        |(a, ok), (b, other)| {
            (v1 && other.is_ok())
                .cmp(&(v1 && ok.is_ok()))
                .then_with(|| match sort.as_str() {
                    "name_asc" => compare(&a.name, &b.name).then(a.level.cmp(&b.level)),
                    "name_desc" => compare(&b.name, &a.name).then(a.level.cmp(&b.level)),
                    "level_desc" => b
                        .level
                        .cmp(&a.level)
                        .then_with(|| compare(&a.name, &b.name)),
                    _ => a
                        .level
                        .cmp(&b.level)
                        .then_with(|| compare(&a.name, &b.name)),
                })
                .then(a.id.cmp(&b.id))
        },
        true,
    );
    for (b, reason) in &found[range] {
        let note = match reason {
            Ok(()) => {
                if b.phase == "hot" {
                    "Active"
                } else {
                    "Background"
                }
            }
            Err(_) if b.activity == "party_companion" => "In party",
            Err(msg) => msg,
        };
        v.rows.push(row(
            rt,
            b,
            if reason.is_ok() { wire::INVITE } else { 0 },
            note.into(),
        ))
    }
}

fn friends(
    rt: &GameRuntime,
    state: &WorldState,
    who: Owner,
    v: &mut Snapshot,
) -> Result<(), &'static str> {
    let accepted: HashMap<_, _> = rt
        .store
        .lock()
        .map_err(|_| ERROR)?
        .bot_friends(who.id)
        .map_err(|_| ERROR)?
        .into_iter()
        .collect();
    let add = v.source == "add";
    let now = state.epoch_now_ms();
    let mut rows = vec![];
    for b in &state.sim.living.bots {
        if accepted.contains_key(&b.id) == add
            || b.extra_stats
                .get("staticService")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
        {
            continue;
        }
        let (trust, familiarity, ok) = b.friendship(who.id, now);
        if add && trust <= 0. {
            continue;
        }
        let selected = accepted.get(&b.id) == Some(&true);
        v.selected += usize::from(selected);
        rows.push((b, trust, familiarity, ok, selected))
    }
    let range = page(
        v,
        &mut rows,
        |a, b| {
            b.1.total_cmp(&a.1)
                .then_with(|| b.2.total_cmp(&a.2))
                .then_with(|| compare(&a.0.name, &b.0.name))
                .then(a.0.id.cmp(&b.0.id))
        },
        false,
    );
    for &(b, trust, _, accept, selected) in &rows[range] {
        let main = v.scope == "main";
        let mut flags = if add {
            if accept { wire::ADD } else { 0 }
        } else {
            wire::REMOVE | if main { wire::CONST } else { 0 }
        };
        let note = if add {
            format!("Trust {trust:.1}/6")
        } else if state.sim.parties.group_for_char(b.id).is_some() {
            "In party".into()
        } else if !main && (!v.leader || b.clan_id != who.clan) {
            "Clan only".into()
        } else {
            flags |= wire::INVITE;
            if b.activity == "const_wait" {
                "Waiting".into()
            } else {
                b.activity.clone()
            }
        };
        let mut item = row(rt, b, flags, note);
        item.selected = selected;
        v.rows.push(item)
    }
    Ok(())
}

pub(super) fn fill(
    rt: &GameRuntime,
    state: &WorldState,
    who: Owner,
    v: &mut Snapshot,
) -> Result<(), &'static str> {
    if v.scope == "all" {
        return Ok(());
    }
    if matches!(v.source.as_str(), "friends" | "add") {
        friends(rt, state, who, v)?
    } else {
        search(rt, state, who, v)
    }
    if v.version == 2 && v.source != "clan" {
        let l = &state.sim.living;
        let clan = |id: &i64| l.by_id.get(id).map_or(0, |&i| l.bots[i].clan_id);
        if v.rows.iter().any(|r| clan(&r.id) > 0) {
            let db = rt.store.lock().map_err(|_| ERROR)?;
            let crests: HashMap<_, _> = db
                .fetch_clans()
                .into_iter()
                .map(|c| (c.id, c.crest_id as i64))
                .collect();
            for row in &mut v.rows {
                row.crest_id = crests.get(&clan(&row.id)).copied().unwrap_or(0)
            }
        }
    }
    Ok(())
}
