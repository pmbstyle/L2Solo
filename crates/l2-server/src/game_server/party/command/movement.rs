use super::*;
use companions::orders::{Motion, Pull, Rules};
use l2_bot_ai_planning_core::clan_quest_buffs::formation_target;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Movement {
    pub motion: Motion,
    previous: Motion,
}
impl Movement {
    fn set(&mut self, next: Motion) {
        if !matches!(self.motion, Motion::Regroup { .. }) {
            self.previous = self.motion
        }
        self.motion = next;
    }
    pub fn name(self) -> &'static str {
        match self.motion {
            Motion::Follow => "follow",
            Motion::Hold => "hold",
            Motion::Regroup { .. } => "regroup",
        }
    }
}

pub(super) fn order(state: &mut WorldState, commander: i64, party: u64, mode: &str) {
    let next = match mode {
        "regroup" => Motion::Regroup {
            until: state.epoch_now_ms().saturating_add(20_000),
            radius: 120,
        },
        "hold" => Motion::Hold,
        _ => Motion::Follow,
    };
    if let Some(s) = state.sim.parties.command.groups.get_mut(&party) {
        s.movement.set(next)
    }
    let Some(g) = state.sim.parties.groups.get(&party) else {
        return;
    };
    for id in g.roster.members().to_vec() {
        if id != commander && !state.char_to_conn.contains_key(&id) {
            companions::direct(state, id, commander, next)
        }
    }
}

pub(super) fn inherited(state: &WorldState, main: u64) -> Rules {
    let l = &state.sim.living;
    let base = state
        .sim
        .parties
        .members_of(main)
        .unwrap_or_default()
        .iter()
        .find(|id| l.by_id.contains_key(id))
        .map(|&id| l.bot_visibility.orders.rules(id))
        .unwrap_or_default();
    Rules {
        pull: Pull::Off,
        ..base
    }
}

pub(in crate::game_server) fn sync_loot(state: &mut WorldState, main: u64) {
    if state.sim.parties.command.groups.is_empty() {
        return;
    }
    let Some(g) = state.sim.parties.groups.get(&main) else {
        return;
    };
    let distribution = g.roster.distribution();
    let rules = inherited(state, main);
    for (&p, s) in &state.sim.parties.command.groups {
        if s.main != main {
            continue;
        }
        let Some(g) = state.sim.parties.groups.get_mut(&p) else {
            continue;
        };
        g.roster.set_distribution(distribution);
        let ids = g.roster.members();
        let l = &mut state.sim.living;
        if ids
            .iter()
            .any(|&id| l.bot_visibility.orders.rules(id) != rules)
        {
            l.bot_visibility.orders.set_rules(s.commander, ids, rules);
            if !rules.loot {
                companions::invite::stop_loot(l, p)
            }
        }
    }
}

pub(in crate::game_server) fn position(
    state: &mut WorldState,
    party: u64,
    members: &[i64],
    pos: (f32, f32, f32),
    now: i64,
) {
    let Some(s) = state.sim.parties.squad(party) else {
        return;
    };
    let head = state
        .char_to_conn
        .get(&s.commander)
        .and_then(|cid| state.sessions.get(cid))
        .and_then(|session| session.actor.as_ref())
        .map_or(0, |a| a.head);
    let l = &mut state.sim.living;
    let mut arrived = true;
    for (rank, &id) in members.iter().enumerate() {
        let Some(&i) = l.by_id.get(&id) else {
            arrived = false;
            continue;
        };
        let b = &l.bots[i];
        let to = formation_target(
            pos.0.into(),
            pos.1.into(),
            pos.2.into(),
            head.into(),
            s.number as i32,
            rank as u32,
        );
        let target = (s.movement.motion != Motion::Hold).then_some((
            to.loc_x as f32,
            to.loc_y as f32,
            to.loc_z as f32,
        ));
        l.bot_visibility.orders.formation(id, s.commander, target);
        arrived &= b.dead
            || (b.loc_x as f64 - to.loc_x)
                .hypot(b.loc_y as f64 - to.loc_y)
                .hypot(b.loc_z as f64 - to.loc_z)
                <= 120.;
    }
    if let Motion::Regroup { until, .. } = s.movement.motion
        && (arrived || now >= until)
    {
        let mode = if s.movement.previous == Motion::Hold {
            "hold"
        } else {
            "follow"
        };
        order(state, s.commander, party, mode)
    }
}
