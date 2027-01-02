//! A player sees a bot once per stay. Store only the first ID inline
//! for a solo world. Retry only actual unsent challenges.
use super::*;
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Seen {
    stay: u32,
    first: i64,
    others: Vec<i64>,
}
impl Seen {
    pub(super) fn judge(&mut self, stay: u32, player: i64) -> bool {
        if self.first == 0 || self.stay != stay {
            self.first = player;
            self.stay = stay;
            self.others.clear();
            return true;
        }
        if self.first == player
            || self.others.len() + 1 >= js::REVENGE_PLAYERS_A_STAY as usize
            || self.others.contains(&player)
        {
            return false;
        }
        self.others.push(player);
        true
    }
}

struct Line {
    at: i64,
    id: i64,
    x: f64,
    y: f64,
}
#[derive(Default)]
pub(super) struct Budget(VecDeque<Line>);
impl Budget {
    // Independent from ordinary chatter. Sending a warning is mandatory
    // before a fight, and a suppressed line confers no right to attack.
    pub(super) fn reserve(&mut self, id: i64, x: f64, y: f64, at: i64) -> bool {
        while self.0.front().is_some_and(|e| at - e.at >= 30000) {
            self.0.pop_front();
        }
        let mut n = 0;
        for e in &self.0 {
            if e.id == id {
                return false;
            }
            if at - e.at < 5000 {
                n += 1;
                if n >= 6 || (e.x - x).hypot(e.y - y) < 2000. {
                    return false;
                }
            }
        }
        if self.0.len() >= 256 {
            self.0.pop_front();
        }
        self.0.push_back(Line { at, id, x, y });
        true
    }
}

pub(super) fn relation(
    s: &WorldState,
    from: &BotState,
    to: i64,
    own: bool,
    war: bool,
    at: u64,
) -> policy::RelationAssess {
    use policy::Affiliation;
    let from_ally = s
        .sim
        .living
        .bot_visibility
        .views
        .get(&from.id)
        .map_or(0, |v| v.view.clan_ally_id);
    let same_ally = from_ally != 0
        && player(s, to)
            .and_then(|p| p.actor.as_ref())
            .is_some_and(|p| p.clan_ally_id == from_ally);
    let memory = from.feelings_for(to, at as i64);
    policy::RelationAssess {
        ready: true,
        affiliation: if from.id == to {
            Affiliation::SelfRel
        } else if own || from.clan_id > 0 && from.clan_id == clan(s, to) {
            Affiliation::Own
        } else if same_ally {
            Affiliation::Ally
        } else {
            Affiliation::Stranger
        },
        source_clan_id: from.clan_id as f64,
        target_clan_id: clan(s, to) as f64,
        personal: memory,
        effective: memory,
        war_mutual: war,
        ..Default::default()
    }
}

pub(super) fn war(s: &WorldState, id: i64, to: i64) -> bool {
    let (a, b) = (clan(s, id), clan(s, to));
    a > 0 && b > 0 && a != b && s.sim.config.clan_wars.enabled && pvp::bot_clan_at_war(s, b, a)
}

pub(super) fn assess(
    s: &WorldState,
    id: i64,
    to: i64,
    at: u64,
) -> Option<policy::RevengeEvaluation> {
    let b = bot(s, id)?;
    let p = player(s, to)?;
    let a = p.actor.as_ref()?;
    let mutual = war(s, id, to);
    let rel = relation(s, b, to, false, mutual, at);
    if rel.personal.is_none() && !mutual {
        return None;
    }
    Some(policy::evaluate_revenge(
        &rel,
        &b.pvp_traits(),
        b.karma.into(),
        a.karma.into(),
        pvp::session_pvp_flag_wire(p, s.now_ms()) > 0,
        mutual,
        s.sim.config.bot_population.pvp_aggression,
    ))
}
