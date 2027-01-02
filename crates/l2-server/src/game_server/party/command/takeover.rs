//! Accept a whole autonomous hunting party or leave it untouched.
//! Everything mutable lives behind the same world lock. Stage the C4
//! roster before removing the first hunter. link_snapshot in invite::activate
//! ties all affected owners to the same ordered checkpoint.
use super::*;
use control::Owner;
use l2_bot_ai_planning_core::party_companion_planning as js;
use l2_bot_party_core::hot_tactics_pvp::avail_social_refusal;

/// A bare .joinparty favors a selected hunter within 1,500 units,
/// then the nearest visible hunter. Use the session's interest set.
pub(super) fn nearby(state: &WorldState, conn: u64) -> Option<i64> {
    let s = state.sessions.get(&conn)?;
    let a = state
        .hot_world
        .get_entity(s.actor.as_ref()?.char_id as u32)?;
    let l = &state.sim.living;
    s.known_bots
        .iter()
        .filter_map(|&id| {
            l.hunting_party(id)?;
            let b = &l.bots[*l.by_id.get(&id)?];
            if b.dead || b.phase != "hot" {
                return None;
            }
            let target = state.hot_world.get_entity(id as u32)?;
            let d = (f64::from(a.x) - f64::from(target.x)).powi(2)
                + (f64::from(a.y) - f64::from(target.y)).powi(2)
                + (f64::from(a.z) - f64::from(target.z)).powi(2);
            (target.hp > 0. && d <= 1500. * 1500.).then_some((
                s.target_id != Some(id as i32),
                d,
                id,
            ))
        })
        .min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)))
        .map(|e| e.2)
}

struct Transfer {
    roster: PartyRoster,
    names: HashMap<i64, String>,
    members: Vec<i64>,
    same_clan: bool,
}

fn prepare(
    rt: &GameRuntime,
    state: &WorldState,
    who: Owner,
    target: i64,
) -> Result<Transfer, &'static str> {
    let l = &state.sim.living;
    let session = &state.sessions[&who.conn];
    let actor = session.actor.as_ref().ok_or("player_unavailable")?;
    let (mut roster, mut names) = if let Some(p) = session.party_id {
        let g = state.sim.parties.groups.get(&p).ok_or("party_changed")?;
        if g.roster.members().iter().any(|id| l.by_id.contains_key(id)) {
            return Err("player_party_not_empty");
        }
        (g.roster.clone(), g.names.clone())
    } else {
        let distribution = session.party_hub.distribution.clamp(0, 4);
        (
            PartyRoster::new(who.id, distribution).map_err(|_| "player_unavailable")?,
            HashMap::from([(who.id, actor.name.clone())]),
        )
    };
    let members = l
        .hunting_party(target)
        .ok_or("target_not_in_autonomous_party")?;
    if !(2..=js::MAX_COMPANIONS).contains(&members.len())
        || !members.contains(&target)
        || members.len() + roster.len() > js::MAX_PARTY_MEMBERS
    {
        return Err("invalid_party_roster");
    }
    let key = l.bots[l.by_id[&target]]
        .party_id
        .as_deref()
        .ok_or("party_not_available")?;
    let mut levels = vec![actor.level];
    let mut social_ok = true;
    let mut same_clan = who.clan > 0;
    for &id in members {
        let i = *l.by_id.get(&id).ok_or("party_roster_changed")?;
        let b = &l.bots[i];
        if b.id != id
            || b.party_id.as_deref() != Some(key)
            || !b.hp.is_finite()
            || b.hp <= 0.
            || b.dead
            || l.hunting_party(id) != Some(members)
        {
            return Err("party_roster_changed");
        }
        // Native parties never persist a separate party activity. A member's
        // trip, battle, shop reservation or clan duty blocks the whole group.
        if !matches!(b.activity.as_str(), "hunting" | "resting")
            || companions::invite::screen(state, id, None, Some(key)).is_err()
        {
            return Err("party_busy");
        }
        roster.add_member(id).map_err(|_| "invalid_party_roster")?;
        names.insert(id, b.name.clone());
        same_clan &= who.clan == b.clan_id;
        let (hostile, trust, hostility) = companions::social(state, who.conn, b);
        social_ok &= !hostile && avail_social_refusal(trust, hostility).is_none();
        levels.push(b.level);
    }
    if same_clan {
        let db = rt.store.lock().map_err(|_| "persistence_failed")?;
        same_clan = members
            .iter()
            .copied()
            .chain([who.id])
            .all(|id| db.belongs_to_clan(id, who.clan).unwrap_or(false));
    }
    if !same_clan {
        if !js::takeover_levels_compatible(&levels) {
            return Err("level_mismatch");
        }
        if !social_ok {
            return Err("relationship_hostile");
        }
    }
    Ok(Transfer {
        roster,
        names,
        members: members.to_vec(),
        same_clan,
    })
}

fn run(
    rt: &GameRuntime,
    state: &mut WorldState,
    conn: u64,
    target: i64,
    out: &mut Vec<OutboundCmd>,
) -> Result<bool, &'static str> {
    let who = control::player(state, conn).map_err(|_| "player_unavailable")?;
    let Transfer {
        roster,
        names,
        members,
        same_clan,
    } = prepare(rt, state, who, target)?;
    let p = if let Some(p) = state.sessions[&conn].party_id {
        let g = state
            .sim
            .parties
            .groups
            .get_mut(&p)
            .ok_or("party_changed")?;
        g.roster = roster;
        g.names = names;
        for &member in &members {
            state.sim.parties.char_to_party.insert(member, p);
        }
        p
    } else {
        let p = state.sim.parties.publish_group(roster, names);
        state.sessions.get_mut(&conn).expect("active connection has a session").party_id = Some(p);
        p
    };
    let now = state.epoch_now_ms();
    state.sim.living.note_takeover(&members, who.id, now);
    for member in members {
        control::joined(state, who, p, member, out);
    }
    Ok(same_clan)
}

pub(in crate::game_server) fn answer(
    rt: &GameRuntime,
    state: &mut WorldState,
    conn: u64,
    target: i64,
    out: &mut Vec<OutboundCmd>,
) -> &'static str {
    match run(rt, state, conn, target, out) {
        Ok(true) => "Of course. Clan comes first. You are leading now.",
        Ok(false) => "All right. You are leading now. Let us keep moving.",
        Err(reason) => js::takeover_rejection_reply(reason),
    }
}

pub(in crate::game_server) fn request(
    rt: &GameRuntime,
    state: &mut WorldState,
    conn: u64,
    target: i64,
    out: &mut Vec<OutboundCmd>,
) {
    let reply = answer(rt, state, conn, target, out);
    let Some(&index) = state.sim.living.by_id.get(&target) else {
        return;
    };
    let packet = encode_speak(
        target as i32,
        CHAT_TELL,
        &state.sim.living.bots[index].name,
        reply,
    );
    queue_send(&mut state.sessions, conn, &packet, out);
}
