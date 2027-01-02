use super::*;
use companions::invite;
use l2_bot_ai_planning_core::clan_quest_buffs::{ParsedCommand, parse_command};

#[derive(Clone, Copy)]
pub(super) struct Owner {
    pub conn: u64,
    pub id: i64,
    pub clan: i64,
}

pub(super) const LEADER: &str = "A clan leader with an active main party is required.";
pub(super) const MISSING: &str = "That party does not exist.";

pub(super) fn player(state: &WorldState, conn: u64) -> Result<Owner, &'static str> {
    let s = state
        .sessions
        .get(&conn)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .ok_or(LEADER)?;
    let a = s.actor.as_ref().ok_or(LEADER)?;
    if state.char_to_conn.get(&a.char_id) != Some(&conn)
        || state
            .hot_world
            .get_entity(a.char_id as u32)
            .is_none_or(|e| e.hp <= 0. || e.flags & l2_hot_world_core::FLAG_ALIVE == 0)
    {
        return Err("You are unavailable.");
    }
    if has_pending_transaction(s, now_ms(state)) {
        return Err("Finish your current invitation or trade first.");
    }
    if let Some(p) = s.party_id
        && !state
            .sim
            .parties
            .groups
            .get(&p)
            .is_some_and(|g| g.roster.is_leader(a.char_id))
    {
        return Err("Only the party leader can do that.");
    }
    Ok(Owner {
        conn,
        id: a.char_id,
        clan: a.clan_id,
    })
}

impl Owner {
    pub fn authorized(self, rt: &GameRuntime) -> bool {
        self.clan > 0
            && rt
                .store
                .lock()
                .ok()
                .is_some_and(|db| db.leads_clan(self.id, self.clan).unwrap_or(false))
    }
    pub fn main(self, state: &WorldState) -> Option<u64> {
        let p = state.sessions.get(&self.conn)?.party_id?;
        let g = state.sim.parties.groups.get(&p)?;
        (g.roster.is_leader(self.id)
            && g.roster.members().iter().any(|id| state.sim.living.companion(*id)))
        .then_some(p)
    }
}

pub(super) fn reply(state: &mut WorldState, conn: u64, text: &str, out: &mut Vec<OutboundCmd>) {
    for line in text.lines() {
        let pkt = encode_speak(0, CHAT_TELL, "Party", line);
        queue_send(&mut state.sessions, conn, &pkt, out)
    }
}

pub(super) fn joined(
    state: &mut WorldState,
    owner: Owner,
    party: u64,
    id: i64,
    out: &mut Vec<OutboundCmd>,
) {
    invite::activate(state, id, out);
    let roster = &state.sim.parties.groups[&party].roster;
    let size = roster
        .members()
        .iter()
        .position(|&member| member == id)
        .map_or(roster.len(), |slot| slot + 1);
    if let Some(s) = state.sim.parties.squad(party) {
        let rules = movement::inherited(state, s.main);
        state
            .sim
            .living
            .bot_visibility
            .orders
            .set_rules(owner.id, &[id], rules);
        companions::direct(state, id, owner.id, s.movement.motion)
    }
    companions::panel::summon(state, id, owner.id, 50 + size as i32 * 12, out);
    companions::record(state, id, owner.id, Interaction::PartyFormed);
    if state.sim.parties.squad(party).is_none() {
        send_join_packets(state, party, id, out);
        let pkt = encode_join_party(1);
        queue_send(&mut state.sessions, owner.conn, &pkt, out);
    }
}

fn append(state: &mut WorldState, party: u64, id: i64, name: String) -> Result<(), &'static str> {
    if !state.sim.parties.groups.contains_key(&party) {
        return Err(MISSING);
    }
    if !state.sim.parties.add_member_to_group(party, id, name) {
        return Err("Party full or member already present.");
    }
    Ok(())
}

pub(super) fn add_main(
    rt: &GameRuntime,
    state: &mut WorldState,
    owner: Owner,
    id: i64,
    distribution: i32,
    out: &mut Vec<OutboundCmd>,
) -> Result<u64, &'static str> {
    attach_main(state, owner, id, distribution, out, |state| {
        let clan = state
            .sim
            .living
            .by_id
            .get(&id)
            .is_some_and(|&i| state.sim.living.bots[i].clan_id == owner.clan)
            && owner.authorized(rt);
        invite::claim(rt, state, owner.conn, id, clan.then_some(owner.clan))
    })
}

pub(super) fn add_selected(
    state: &mut WorldState,
    owner: Owner,
    id: i64,
    distribution: i32,
    out: &mut Vec<OutboundCmd>,
) -> Result<u64, &'static str> {
    attach_main(state, owner, id, distribution, out, |state| {
        crate::game_server::bots::living_world::const_party::borrow(state, owner.id, id)
    })
}

fn attach_main(
    state: &mut WorldState,
    owner: Owner,
    id: i64,
    distribution: i32,
    out: &mut Vec<OutboundCmd>,
    prepare: impl FnOnce(&mut WorldState) -> Result<String, &'static str>,
) -> Result<u64, &'static str> {
    let session = &state.sessions[&owner.conn];
    let existing = session.party_id;
    let name = session.actor.as_ref().ok_or(LEADER)?.name.clone();
    if let Some(p) = existing {
        let group = state.sim.parties.groups.get(&p).ok_or(MISSING)?;
        if !group.roster.is_leader(owner.id) {
            return Err(LEADER);
        }
        if group.roster.contains(id) {
            return Ok(p);
        }
        if group.roster.len() >= 9 {
            return Err("Main party is full.");
        }
    }
    let bot_name = prepare(state)?;
    let party = match existing {
        Some(p) => p,
        None => {
            let p = match state
                .sim
                .parties
                .create_group(owner.id, name, distribution.clamp(0, 4))
            {
                Ok(p) => p,
                Err(err) => {
                    release(state, id);
                    return Err(err);
                }
            };
            state
                .sessions
                .get_mut(&owner.conn)
                .expect("active connection has a session")
                .party_id = Some(p);
            p
        }
    };
    if let Err(e) = append(state, party, id, bot_name) {
        if existing.is_none() {
            state.sim.parties.remove_group(party);
            clear_session_party_state(state, owner.conn)
        }
        release(state, id);
        return Err(e);
    }
    joined(state, owner, party, id, out);
    Ok(party)
}

pub(super) fn recruit(
    rt: &GameRuntime,
    state: &mut WorldState,
    owner: Owner,
    party: Option<u64>,
    id: i64,
    out: &mut Vec<OutboundCmd>,
) -> Result<u64, &'static str> {
    let main = owner.main(state).ok_or(LEADER)?;
    if let Some(p) = party {
        let g = state
            .sim
            .parties
            .groups
            .get(&p)
            .filter(|_| {
                state
                    .sim
                    .parties
                    .squad(p)
                    .is_some_and(|s| s.commander == owner.id && s.main == main)
            })
            .ok_or(MISSING)?;
        if g.roster.contains(id) {
            return Ok(p);
        }
        if g.roster.len() >= 9 {
            return Err("That party is full.");
        }
    }
    let name = invite::claim(rt, state, owner.conn, id, Some(owner.clan))?;
    let p = match party {
        Some(p) => {
            append(state, p, id, name)?;
            p
        }
        None => {
            let reg = &mut state.sim.parties;
            let number = reg
                .command
                .next
                .get(&owner.id)
                .copied()
                .unwrap_or_default()
                .checked_add(1)
                .ok_or("No free party number.")?;
            let p = reg.create_group(id, name, reg.groups[&main].roster.distribution())?;
            reg.command.next.insert(owner.id, number);
            reg.command.groups.insert(
                p,
                Squad {
                    main,
                    commander: owner.id,
                    clan: owner.clan,
                    number,
                    movement: Default::default(),
                },
            );
            p
        }
    };
    joined(state, owner, p, id, out);
    Ok(p)
}

pub(super) fn promote(state: &mut WorldState, p: u64, id: i64) -> Result<(), &'static str> {
    let roster = &mut state.sim.parties.groups.get_mut(&p).ok_or(MISSING)?.roster;
    if !roster.is_leader(id) {
        roster.change_leader(roster.leader(), id)?;
    }
    Ok(())
}

pub(super) fn named(state: &WorldState, name: &str) -> Result<i64, &'static str> {
    if name.is_empty() {
        return Err("Specify a character name.");
    }
    state.sim.living.named(name).ok_or("Bot not found.")
}

pub(super) fn apply(
    rt: &GameRuntime,
    state: &mut WorldState,
    owner: Owner,
    c: ParsedCommand,
    out: &mut Vec<OutboundCmd>,
) -> Result<String, &'static str> {
    let main = owner.main(state).ok_or(LEADER)?;
    let arg = c.arg.as_deref().unwrap_or("").trim();
    let p = if let Some(number) = c.party_number {
        Some(state.sim.parties.number(owner.id, number).ok_or(MISSING)?)
    } else {
        None
    };
    if let (Some(selector), Some(mode)) = (c.selector, c.order) {
        if matches!(selector.as_str(), "main" | "all") {
            movement::order(state, owner.id, main, &mode)
        }
        if selector == "all" {
            for (id, _) in state.sim.parties.auxiliary(owner.id) {
                movement::order(state, owner.id, id, &mode)
            }
        } else if let Some(id) = p {
            movement::order(state, owner.id, id, &mode)
        }
        return Ok(format!("{selector}: {mode}."));
    }
    match c.action.as_str() {
        "parties" => {
            let parties = state.sim.parties.auxiliary(owner.id);
            if parties.is_empty() {
                return Ok("No additional parties.".into());
            }
            let mut lines = vec![];
            for (id, s) in parties {
                let g = &state.sim.parties.groups[&id];
                let members = g
                    .roster
                    .members()
                    .iter()
                    .map(|id| {
                        let dead = state
                            .sim
                            .living
                            .by_id
                            .get(id)
                            .is_some_and(|&i| state.sim.living.bots[i].dead);
                        format!("{}{}", g.names[id], if dead { " (dead)" } else { "" })
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                lines.push(format!(
                    "p{}: {} ({}/9) {}. {}",
                    s.number,
                    g.names[&g.roster.leader()],
                    g.roster.len(),
                    s.movement.name(),
                    members
                ))
            }
            Ok(lines.join("\n"))
        }
        "createparty" | "invite" => {
            let id = named(state, arg)?;
            let group = recruit(rt, state, owner, p, id, out)?;
            let s = state.sim.parties.squad(group).ok_or(MISSING)?;
            Ok(format!(
                "{} joined p{}.",
                state.sim.parties.groups[&group].names[&id], s.number
            ))
        }
        "dismiss" => {
            dismiss(state, p.ok_or(MISSING)?);
            Ok("Party dismissed.".into())
        }
        "kick" | "leader" => {
            let p = p.ok_or(MISSING)?;
            let id = state.sim.parties.groups[&p]
                .names
                .iter()
                .find(|(_, name)| name.eq_ignore_ascii_case(arg))
                .map(|(&id, _)| id)
                .ok_or("Character is not in that party.")?;
            if c.action == "leader" {
                promote(state, p, id)?;
                Ok(format!("{arg} now leads the party."))
            } else {
                companions::record(state, id, owner.id, Interaction::PartyDismissed);
                remove(state, p, id);
                Ok(format!("{arg} left the party."))
            }
        }
        _ => Err("Unknown party request."),
    }
}

pub(in crate::game_server) fn chat(
    rt: &GameRuntime,
    state: &mut WorldState,
    conn: u64,
    text: &str,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let text = text.trim();
    let (op, name) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    if op.eq_ignore_ascii_case(".joinparty") {
        let target = if name.is_empty() {
            super::takeover::nearby(state, conn).ok_or("No hunting party nearby.")
        } else {
            named(state, name.trim())
        };
        match target {
            Ok(id) => super::takeover::request(rt, state, conn, id, out),
            Err(reason) => reply(state, conn, reason, out),
        }
        return true;
    }
    if super::panel::shortcut(rt, state, conn, text, out) {
        return true;
    }
    let save = text.eq_ignore_ascii_case(".partysave");
    let restore = text.eq_ignore_ascii_case(".partyrestore");
    let parsed = parse_command(text);
    if !parsed.matched && !save && !restore {
        return false;
    }
    reconcile(state);
    let result = player(state, conn).and_then(|owner| {
        if !owner.authorized(rt) {
            return Err(LEADER);
        }
        if save {
            preset::save(rt, state, owner)
        } else if restore {
            preset::restore(rt, state, owner, out)
        } else {
            apply(rt, state, owner, parsed, out)
        }
    });
    match result {
        Ok(s) => reply(state, conn, &s, out),
        Err(reason) => reply(state, conn, reason, out),
    }
    true
}
