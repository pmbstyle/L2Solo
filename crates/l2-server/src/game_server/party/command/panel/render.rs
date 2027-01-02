use super::*;

pub(super) fn validate(rt: &GameRuntime, state: &WorldState, who: Owner, v: &mut Snapshot) -> bool {
    let leader = who.authorized(rt);
    let old = (v.leader, v.tab.clone(), v.scope.clone(), v.source.clone());
    v.leader = leader;
    v.can_create = leader && who.main(state).is_some();
    if !leader {
        v.scope = "main".into();
        v.group_page = 0;
        if v.source == "clan" {
            v.source = "friends".into()
        }
        if v.tab == "saved" {
            v.tab = "party".into()
        }
    }
    if v.scope == "new" && !v.can_create
        || !matches!(v.scope.as_str(), "main" | "new" | "all")
            && select(state, who, &v.scope).is_none()
    {
        v.scope = "main".into()
    }
    if v.scope != "main" && v.source == "finder" {
        v.source = "clan".into()
    }
    old.0 == leader && old.1 == v.tab && old.2 == v.scope && old.3 == v.source
}

pub(super) fn members(rt: &GameRuntime, state: &WorldState, who: Owner, v: &mut Snapshot) {
    let l = &state.sim.living;
    let main = v.scope == "main";
    let Some(p) = select(state, who, &v.scope) else {
        return;
    };
    let g = &state.sim.parties.groups[&p];
    let now = state.epoch_now_ms();
    for &id in g.roster.members() {
        let Some(&i) = l.by_id.get(&id) else { continue };
        let b = &l.bots[i];
        let order = l.bot_visibility.orders.motion(id, now);
        let pull = l.bot_visibility.orders.rules(id).pull == Pull::Member(id);
        let leader = g.roster.is_leader(id);
        let flags = if main {
            wire::HOLD
                | wire::CALL
                | if matches!(b.role.as_str(), "tank" | "dps" | "dagger") {
                    wire::PULL
                } else {
                    0
                }
        } else {
            wire::KICK | if leader { 0 } else { wire::LEADER }
        };
        let note = if b.dead {
            "Dead"
        } else if pull {
            "Pulling"
        } else {
            motion(order)
        };
        v.rows.push(Row {
            id,
            name: b.name.clone(),
            level: b.level,
            class_id: Some(b.class_id as i32),
            detail: class_name(&rt.world_data, b.class_id as i32),
            note: note.into(),
            actions: flags,
            selected: main && order == Motion::Hold,
            leader,
            count: usize::from(pull),
            ..Default::default()
        });
    }
}

fn motion(m: Motion) -> &'static str {
    match m {
        Motion::Hold => "hold",
        Motion::Follow => "follow",
        Motion::Regroup { .. } => "regroup",
    }
}

pub(super) fn settings(state: &WorldState, who: Owner, v: &mut Snapshot) {
    let main = preset::main_bots(state, who);
    let orders = &state.sim.living.bot_visibility.orders;
    let first = main.first().copied().unwrap_or_default();
    let rules = orders.rules(first);
    v.loot = rules.loot;
    v.pull = match rules.pull {
        Pull::Off => "off",
        Pull::Auto => "auto",
        Pull::Leader => "leader",
        Pull::Member(_) => "bot",
    };
    v.combat = match rules.stance {
        Stance::Assist => "assist",
        Stance::Protect => "protect",
        Stance::Passive => "passive",
    };
    v.movement = motion(orders.motion(first, state.epoch_now_ms()));
}

fn slice(v: &mut Snapshot, len: usize) -> std::ops::Range<usize> {
    v.total = len;
    v.pages = len.div_ceil(8).max(1);
    v.page = v.page.min(v.pages - 1);
    v.page * 8..(v.page * 8 + 8).min(len)
}
fn saved(
    rt: &GameRuntime,
    state: &WorldState,
    who: Owner,
    v: &mut Snapshot,
) -> Result<(), &'static str> {
    let entries = preset::describe(rt, state, who)?;
    v.saved = true;
    for i in slice(v, entries.len()) {
        let entry = &entries[i];
        let missing = entry
            .missing
            .iter()
            .map(|m| m.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let note = if missing.encode_utf16().count() > 64 {
            format!(
                "{} missing. Restore lists names in chat.",
                entry.missing.len()
            )
        } else {
            missing
        };
        v.rows.push(Row {
            id: i as i64 + 1,
            name: entry.name.clone(),
            detail: entry.leader_name.clone(),
            note,
            count: (entry.expected as usize).saturating_sub(entry.missing.len()),
            expected: entry.expected as usize,
            ..Default::default()
        })
    }
    Ok(())
}

fn collect(
    rt: &GameRuntime,
    state: &WorldState,
    who: Owner,
    v: &mut Snapshot,
) -> Result<(), &'static str> {
    v.rows.clear();
    v.groups.clear();
    v.plan.clear();
    v.pages = 1;
    v.total = 0;
    v.saved = false;
    v.selected = 0;
    validate(rt, state, who, v);
    settings(state, who, v);
    let mut groups = vec![Group {
        number: 0,
        leader: who.id,
        name: state.sessions[&who.conn]
            .actor
            .as_ref()
            .expect("in-world session has an actor")
            .name
            .clone(),
        count: preset::main_bots(state, who).len() + 1,
        movement: v.movement,
    }];
    if v.leader {
        for (p, s) in state.sim.parties.auxiliary(who.id) {
            if !valid_main(state, s) {
                continue;
            }
            let g = &state.sim.parties.groups[&p];
            let id = g.roster.leader();
            let row = Group {
                number: s.number,
                leader: id,
                name: g.names[&id].clone(),
                count: g.roster.len(),
                movement: s.movement.name(),
            };
            if row.key() == v.scope {
                v.movement = row.movement
            }
            groups.push(row)
        }
    }
    v.group_total = groups.len();
    v.group_pages = (groups.len() - 1).div_ceil(7).max(1);
    v.group_page = v.group_page.min(v.group_pages - 1);
    if v.leader {
        v.groups.push(groups[0].clone());
        v.groups
            .extend(groups.iter().skip(1 + v.group_page * 7).take(7).cloned());
    }
    match v.tab.as_str() {
        "party" if v.scope == "all" => {
            for (index, i) in slice(v, groups.len()).enumerate() {
                let g = &groups[i];
                v.rows.push(Row {
                    id: index as i64 + 1,
                    name: if i == 0 { "Main".into() } else { g.key() },
                    detail: g.name.clone(),
                    note: g.movement.into(),
                    count: g.count,
                    expected: 9,
                    ..Default::default()
                })
            }
        }
        "party" => members(rt, state, who, v),
        "saved" => saved(rt, state, who, v)?,
        "recruit" => catalog::fill(rt, state, who, v)?,
        "support" => companions::support_plan::snapshot(state, who.conn, v)?,
        _ => return Err("Unknown tab."),
    }
    v.page = v.page.min(v.pages - 1);
    Ok(())
}

pub(super) fn publish(
    rt: &GameRuntime,
    state: &mut WorldState,
    who: Owner,
    mut v: Box<Snapshot>,
    out: &mut Vec<OutboundCmd>,
) {
    if let Err(reason) = collect(rt, state, who, &mut v) {
        if v.message.is_empty() {
            v.message = reason.into()
        }
        v.rows.clear();
        v.plan.clear();
    }
    v.revision = v.revision.wrapping_add(1).max(1);
    if v.version == 0 {
        send_npc_html(&mut state.sessions, who.conn, 0, &html::render(&v), out);
    } else {
        let payload = v.encode().or_else(|| {
            v.message = "Too many support entries for this client.".into();
            v.rows.clear();
            v.plan.clear();
            v.encode()
        });
        let Some(text) = payload else { return };
        send_native(state,who,&text,out);
    }
    state
        .sessions
        .get_mut(&who.conn)
        .expect("active connection has a session")
        .party_hub
        .page = Some(v);
}
