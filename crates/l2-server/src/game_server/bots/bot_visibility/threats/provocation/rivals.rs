//! A bot may warn another bot as well as a player. Never create a synthetic
//! connection, fabricate a hit, or route a bot into player-only retaliation.
//! The decision is revalidated when local chat has bandwidth.
use super::*;
use crate::game_server::bots::{competition::Team, hot_bot_combat::defense};
use policy::{ConflictRole, ConflictSelectionOut, ConflictSideInput};

pub(super) struct Dispute {
    teams: [Team; 2],
    vote: Option<ConflictSelectionOut>,
    war: bool,
    peer_stay: u32,
}

pub(super) fn eligible(w: Option<&LoadedWorldData>, s: &WorldState, id: i64, to: i64) -> bool {
    if id == to
        || !free(s, id)
        || !free(s, to)
        || !pvp::open_world_incident(s, id as u32, to as u32)
    {
        return false;
    }
    let Some((a, b)) = position(s, id).zip(position(s, to)) else {
        return false;
    };
    if !alive(&a)
        || !alive(&b)
        || safe(w, &a)
        || safe(w, &b)
        || f64::from((a.x - b.x).hypot(a.y - b.y).hypot(a.z - b.z)) > NOTICE
    {
        return false;
    }
    let (leader, ids) = roster(s, id);
    !ally(s, id, leader, &ids, to)
}

impl Dispute {
    pub(super) fn prepare(
        s: &WorldState,
        e: Meeting,
        attack: bool,
        rng: &mut impl FnMut() -> f64,
    ) -> Option<Self> {
        let pair = [e.id, e.to];
        let teams = [Team::read(s, e.id)?, Team::read(s, e.to)?];
        if teams[0].ids.iter().any(|id| teams[1].ids.contains(id)) {
            return None;
        }
        let l = &s.sim.living;
        let war = meeting::war(s, e.id, e.to);
        let vote = if attack {
            let sides = [0, 1].map(|i| {
                let team = &teams[i].ids;
                ConflictSideInput {
                    principal_id: pair[i] as f64,
                    party_leader_id: (team.len() > 1).then_some(team[0] as f64),
                    member_ids: team.iter().map(|&m| m as f64).collect(),
                }
            });
            let v = policy::select_conflict_roles(
                &sides,
                e.reason == "clan_war",
                |side, k| {
                    let id = k as i64;
                    let b = bot(s, id)?;
                    let relation = l.feelings(id, pair[1 - side], e.at as i64).0;
                    let can = available(s, id, e.at);
                    let can_war = can && relation.war_mutual;
                    Some((
                        b.pvp_traits(),
                        l.feelings(id, pair[side], e.at as i64).0,
                        relation,
                        can,
                        can_war,
                    ))
                },
                rng,
            )
            .ok()?;
            (!v.deescalated).then_some(v)
        } else {
            None
        };
        Some(Self {
            teams,
            vote,
            war,
            peer_stay: s.sim.living.spot_stay(e.to)?,
        })
    }
    fn valid(&self, w: &LoadedWorldData, s: &WorldState, e: Meeting) -> bool {
        eligible(Some(w), s, e.id, e.to)
            && self.teams.iter().all(|t| t.current(s))
            && (!self.war || meeting::war(s, e.id, e.to))
            && !s.sessions.values().any(|peer| {
                peer.active_trade.as_ref().is_some_and(|t| {
                    self.teams
                        .iter()
                        .any(|team| team.ids.contains(&t.partner_char_id))
                })
            })
    }
}

/// Return true only when the same unsent challenge should wait. An actual
/// player attack, changing party or entering town discards it immediately.
pub(super) fn flush(
    w: &LoadedWorldData,
    s: &mut WorldState,
    p: &mut Warning,
    at: u64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let e = p.encounter;
    let Some(d) = p.rival.as_mut() else {
        return false;
    };
    if !d.valid(w, s, e) || s.sim.living.spot_stay(e.to) != Some(d.peer_stay) || !wanted(s, e, at) {
        return false;
    }
    if d.vote.is_some() {
        for id in d.teams.iter().flat_map(|t| t.ids.iter()) {
            let l = &s.sim.living;
            if !free(s, *id) || l.services.booked(*id) || state(s).queued.contains(id) {
                return false;
            }
            if l.bot_visibility.pve.get(id).is_some_and(|v| v.casting()) {
                return true;
            }
        }
    }
    if !can_act(s, e.id, at) || !speak(s, e, p.draw, out) {
        return true;
    }
    s.sim.living.work.rival_warnings += 1;
    let Some(vote) = d.vote.take() else {
        return false;
    };
    if !d.teams.iter().all(|t| t.free(s, at))
        || !encounter::willing(w, s, e.id, e.to, e.reason, e.at, at, |id| {
            id == e.id
                || vote
                    .roles
                    .iter()
                    .any(|(who, role)| *who == id as f64 && *role == ConflictRole::Support)
        })
    {
        return false;
    }
    if s.sim
        .living
        .visible_bout(w, [e.id, e.to], vote, d.war, at as i64)
    {
        s.sim.living.work.rival_fights += 1;
        for id in d.teams.iter().flat_map(|t| t.ids.iter()) {
            if bot(s, *id).is_some_and(|b| b.activity == "pvp") {
                defense::stop(s, *id, at, out);
                let l = &mut s.sim.living;
                l.bot_visibility.pve.remove(id);
                l.bot_visibility.field_orders.remove(id);
            }
        }
    }
    false
}

/// Drain only the worker's bounded arrival commands. Merely staying on a
/// busy ground or becoming visible does not give another revenge roll.
pub(super) fn arrivals(w: &LoadedWorldData, s: &mut WorldState, now: u64) {
    for _ in 0..4 {
        let Some(event) = s.sim.living.take_sighting() else {
            break;
        };
        let id = event.actor;
        let to = event.peer;
        if now.saturating_sub(event.at.max(0) as u64) > policy::EVENT_TTL_MS as u64
            || [id, to].map(|i| s.sim.living.spot_stay(i)) != event.stays.map(Some)
            || !available(s, id, now)
            || !eligible(Some(w), s, id, to)
            || !encounter::willing(w, s, id, to, event.reason, now, now, |_| true)
        {
            continue;
        }
        let e = Meeting {
            id,
            to,
            stay: event.stays[0],
            reason: event.reason,
            roll: event.roll,
            at: now,
        };
        if !wanted(s, e, now) {
            continue;
        }
        let mut rng = policy::tendency_stream(&event.key);
        let Some(d) = Dispute::prepare(s, e, true, &mut rng) else {
            continue;
        };
        update(s).queued.insert(id);
        update(s).waiting.push_back(Warning {
            encounter: e,
            vote: None,
            rival: Some(Box::new(d)),
            draw: rng(),
            warn_only: false,
        });
    }
}

fn wanted(s: &WorldState, e: Meeting, at: u64) -> bool {
    if e.reason == "mob_competition" {
        return true;
    }
    let war = meeting::war(s, e.id, e.to);
    if e.reason == "clan_war" {
        return war;
    }
    let Some((a, b)) = bot(s, e.id).zip(bot(s, e.to)) else {
        return false;
    };
    let r = s.sim.living.feelings(e.id, e.to, at as i64).0;
    policy::evaluate_revenge(
        &r,
        &a.pvp_traits(),
        a.karma.into(),
        b.karma.into(),
        b.flag_until() > at as i64,
        war,
        s.sim.config.bot_population.pvp_aggression,
    )
    .chance
        > e.roll
}
