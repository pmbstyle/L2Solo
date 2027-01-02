//! Auxiliary clan parties are ordinary PartyRoster instances, never extra
//! seats in a player's party or a second C4 command channel. A small link
//! supplies command scope for movement and offensive decisions only.
use super::*;
use crate::persistence::WorldStore;
use std::sync::Mutex;
mod control;
mod movement;
mod preset;
pub(in crate::game_server) mod takeover;
pub(in crate::game_server) mod panel;
#[cfg(test)]
mod tests;

pub(in crate::game_server) use control::chat;
pub(super) use movement::position;
pub(in crate::game_server) use movement::sync_loot;

#[derive(Debug, Clone, Copy)]
pub(in crate::game_server) struct Squad {
    pub main: u64,
    pub commander: i64,
    pub number: u32,
    clan: i64,
    movement: movement::Movement,
}

#[derive(Default)]
pub(super) struct Registry {
    pub(super) groups: HashMap<u64, Squad>,
    next: HashMap<i64, u32>,
    check_at: u64,
}

impl PartyRegistry {
    /// The raid planner runs once per human command, including ordinary
    /// parties without auxiliaries. Never enumerate the ambient population.
    pub(in crate::game_server) fn main_rosters(&self) -> impl Iterator<Item = (u64, i64)> + '_ {
        self.groups.iter().filter_map(|(&id, group)| {
            (!self.command.groups.contains_key(&id)).then_some((id, group.roster.leader()))
        })
    }

    pub(in crate::game_server) fn command_rosters(
        &self,
        main: u64,
    ) -> impl Iterator<Item = (u64, &[i64])> + '_ {
        std::iter::once(main)
            .chain(
                self.command
                    .groups
                    .iter()
                    .filter_map(move |(&id, squad)| (squad.main == main).then_some(id)),
            )
            .filter_map(|id| self.members_of(id).map(|members| (id, members)))
    }

    #[cfg(test)]
    pub(in crate::game_server) fn insert_test_squad(&mut self, main: u64, id: i64, clan: i64) -> u64 {
        let commander = self.roster_leader(main).unwrap();
        let party = self.create_group(id, "Aux".into(), 0).unwrap();
        self.command.groups.insert(
            party,
            Squad {
                main,
                commander,
                clan,
                number: 1,
                movement: Default::default(),
            },
        );
        party
    }

    pub(in crate::game_server) fn roster_leader(&self, p: u64) -> Option<i64> {
        self.groups.get(&p).map(|g| g.roster.leader())
    }
    pub(in crate::game_server) fn combat_party(&self, id: i64) -> Option<&PartyGroup> {
        let (p, g) = self.group_for_char(id)?;
        match self.squad(p) {
            Some(s) => self.groups.get(&s.main),
            None => Some(g),
        }
    }
    pub(in crate::game_server) fn auxiliary_member(&self, id: i64) -> bool {
        !self.command.groups.is_empty()
            && self
                .group_for_char(id)
                .is_some_and(|(p, _)| self.squad(p).is_some())
    }
    pub(in crate::game_server) fn squad(&self, id: u64) -> Option<Squad> {
        self.command.groups.get(&id).copied()
    }
    pub(in crate::game_server) fn command_main(&self, party: u64) -> u64 {
        self.squad(party).map_or(party, |g| g.main)
    }
    pub(in crate::game_server) fn same_command(&self, a: i64, b: i64) -> bool {
        if self.command.groups.is_empty() {
            return false;
        }
        matches!((self.group_for_char(a),self.group_for_char(b)),
            (Some((x,_)),Some((y,_))) if x!=y && self.command_main(x)==self.command_main(y))
    }
    pub(in crate::game_server) fn command_contains(&self, party: u64, id: i64) -> bool {
        if self
            .groups
            .get(&party)
            .is_some_and(|g| g.roster.contains(id))
        {
            return true;
        }
        if self.command.groups.is_empty() {
            return false;
        }
        let main = self.command_main(party);
        self.group_for_char(id)
            .is_some_and(|(p, _)| self.command_main(p) == main)
    }
    fn auxiliary(&self, commander: i64) -> Vec<(u64, Squad)> {
        let mut result: Vec<_> = self
            .command
            .groups
            .iter()
            .filter(|(_, s)| s.commander == commander)
            .map(|(&p, &s)| (p, s))
            .collect();
        result.sort_unstable_by_key(|(_, s)| s.number);
        result
    }
    fn number(&self, commander: i64, number: u32) -> Option<u64> {
        self.command
            .groups
            .iter()
            .find_map(|(&p, s)| (s.commander == commander && s.number == number).then_some(p))
    }
    fn create_group(
        &mut self,
        owner: i64,
        name: String,
        distribution: i32,
    ) -> Result<u64, &'static str> {
        let roster = PartyRoster::new(owner, distribution).map_err(|_| "Invalid party leader.")?;
        Ok(self.publish_group(roster, HashMap::from([(owner, name)])))
    }

    fn publish_group(&mut self, roster: PartyRoster, names: HashMap<i64, String>) -> u64 {
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let id = self.next_id;
        self.insert_group(
            id,
            PartyGroup {
                roster,
                names,
                loot_cursor: 0,
                last_hud: HashMap::new(),
                last_hud_ms: HashMap::new(),
                last_pos: HashMap::new(),
                last_pos_ms: 0,
                last_companion_tick_ms: 0,
            },
        );
        id
    }
}

fn release(state: &mut WorldState, id: i64) {
    release_bot_companion(state, id);
    state.sim.living.link_snapshot(id);
}

fn dismiss(state: &mut WorldState, party: u64) {
    if state.sim.parties.command.groups.remove(&party).is_some()
        && let Some(group) = state.sim.parties.remove_group(party)
    {
        for &id in group.roster.members() {
            release(state, id)
        }
    }
}

// Two members dropping to one is valid for a squad. Keep the party id and
// loot cursor even when the bot who led at the time of a kill is removed.
pub(super) fn remove(state: &mut WorldState, party: u64, member: i64) -> bool {
    let Some(g) = state.sim.parties.groups.get_mut(&party) else {
        return true;
    };
    if !g.roster.contains(member) {
        return false;
    }
    if g.roster.len() == 1 {
        dismiss(state, party);
        return true;
    }
    if let LeaveOutcome::Disbanded {
        remaining_members, ..
    } = g.roster.remove_member(member)
    {
        g.roster = PartyRoster::new(remaining_members[0], g.roster.distribution())
            .expect("existing member");
    }
    g.names.remove(&member);
    state.sim.parties.clear_char_to_party_if_matches(member, party);
    release(state, member);
    false
}

pub(super) fn detach(state: &mut WorldState, commander: i64) {
    let reg = &mut state.sim.parties;
    reg.command.next.remove(&commander);
    for (party, _) in reg.auxiliary(commander) {
        dismiss(state, party)
    }
}

fn valid_main(state: &WorldState, s: Squad) -> bool {
    state
        .char_to_conn
        .get(&s.commander)
        .and_then(|c| state.sessions.get(c))
        .is_some_and(|session| {
            session.phase == ConnPhase::InWorld
                && session.party_id == Some(s.main)
                && session
                    .actor
                    .as_ref()
                    .is_some_and(|a| a.clan_id == s.clan && a.char_id == s.commander)
        })
        && state.sim.parties.groups.get(&s.main).is_some_and(|g| {
            g.roster.is_leader(s.commander)
                && g.roster.members().iter().any(|id| state.sim.living.companion(*id))
        })
}

pub(super) fn check_main(state: &mut WorldState, main: u64) {
    let reg = &state.sim.parties.command;
    if let Some(s) = reg.groups.values().find(|s| s.main == main)
        && !valid_main(state, *s)
    {
        let commander = s.commander;
        for (p, _) in state.sim.parties.auxiliary(commander) {
            dismiss(state, p)
        }
    }
}

pub(super) fn reconcile(state: &mut WorldState) {
    if state.sim.parties.command.groups.is_empty() {
        return;
    }
    let mut invalid = Vec::new();
    let mut exits = Vec::new();
    for (&party, &s) in &state.sim.parties.command.groups {
        let Some(g) = state
            .sim
            .parties
            .groups
            .get(&party)
            .filter(|_| valid_main(state, s))
        else {
            invalid.push(party);
            continue;
        };
        for &id in g.roster.members() {
            if state
                .sim
                .living
                .by_id
                .get(&id)
                .is_none_or(|&i| state.sim.living.bots[i].clan_id != s.clan)
                || state.char_to_conn.contains_key(&id)
            {
                exits.push((party, id));
            }
        }
    }
    for party in invalid {
        dismiss(state, party)
    }
    for (p, id) in exits {
        remove(state, p, id);
    }
}

/// Authoritative revalidation for offline clan mutations. No world tick waits
/// for the population writer. UI requests recheck immediately as well.
pub(in crate::game_server) fn verify_clans(
    state: &mut WorldState,
    store: &Mutex<WorldStore>,
    now: u64,
) {
    let reg = &mut state.sim.parties.command;
    if reg.groups.is_empty() || now < reg.check_at {
        return;
    }
    let Ok(db) = store.try_lock() else { return };
    reg.check_at = now.saturating_add(1000);
    let mut checked = HashMap::new();
    let mut revoked = Vec::new();
    let mut exits = Vec::new();
    for (&party, s) in &reg.groups {
        let owner = *checked
            .entry(s.commander)
            .or_insert_with(|| db.leads_clan(s.commander, s.clan).unwrap_or(false));
        if !owner {
            revoked.push(party);
            continue;
        }
        if let Some(g) = state.sim.parties.groups.get(&party) {
            for &id in g.roster.members() {
                if !db.belongs_to_clan(id, s.clan).unwrap_or(false) {
                    exits.push((party, id))
                }
            }
        }
    }
    drop(db);
    for p in revoked {
        dismiss(state, p)
    }
    for (p, id) in exits {
        remove(state, p, id);
    }
}
