//! HotResourceCompetition.beforeAttack, invoked on the chosen monster only.
//! No call to the store, no simulation of a hit and no all-population walk.
use super::*;
use crate::game_server::bots::bot_visibility::threats::encounter;
use l2_bot_travel_core::spot_contest::{
    CompetitionAction as Action, CompetitionUnitView, VisibleSide,
};
use march::{Decision, Team};
use std::sync::Arc;
const RANGE: f64 = 1800.;

fn supply(s: &mut WorldState, id: i64, npc: u32) -> usize {
    let Some(actor) = s.hot_world.get_entity(id as u32) else {
        return 1;
    };
    let template = s.npc_world.npcs[&npc].template.self_id;
    let ids = &mut s.sim.living.bot_visibility.scratch_npcs;
    s.hot_world
        .query_npcs_in_radius_into(actor.x.into(), actor.y.into(), RANGE, ids);
    ids.iter()
        .filter(|&&k| {
            s.npc_world
                .npcs
                .get(&k)
                .is_some_and(|n| !n.dead && n.template.self_id == template)
                && s.hot_world.get_entity(k).is_some_and(|n| {
                    n.flags & FLAG_ALIVE != 0
                        && n.hp > 0.
                        && (n.z - actor.z).abs() < 500.
                        && (n.x - actor.x).hypot(n.y - actor.y) <= RANGE as f32
                })
        })
        .count()
        .max(1)
}

fn ready(s: &WorldState, a: &Team, b: &Team, id: i64, now: u64) -> bool {
    if !a.free(s, now) || !b.free(s, now) {
        return false;
    }
    let Some(pos) = s.hot_world.get_entity(id as u32) else {
        return false;
    };
    let l = &s.sim.living;
    let mut ids = a.ids.iter().chain(&b.ids);
    if !ids.all(|&p| {
        let v = &l.bot_visibility.pve[&p];
        !v.dispute.as_ref().is_some_and(|d| d.holding(now))
            && s.hot_world.get_entity(p as u32).is_some_and(|t| {
                (t.x - pos.x).hypot(t.y - pos.y).hypot(t.z - pos.z) <= RANGE as f32
            })
    }) {
        return false;
    }
    !s.sessions.values().any(|p| {
        p.active_trade.as_ref().is_some_and(|t| {
            a.ids.contains(&t.partner_char_id) || b.ids.contains(&t.partner_char_id)
        })
    })
}

fn view(w: &LoadedWorldData, s: &WorldState, t: &Team, id: i64, now: u64) -> CompetitionUnitView {
    let l = &s.sim.living;
    let b = &l.bots[l.by_id[&id]];
    let seen = encounter::side(w, s, &t.ids, false);
    let size = t.ids.len() as f64;
    let level = t
        .ids
        .iter()
        .map(|id| f64::from(l.bots[l.by_id[id]].level))
        .sum::<f64>()
        / size;
    CompetitionUnitView {
        party_present: size > 1.,
        size,
        level,
        own: VisibleSide {
            strength: seen.people,
            ..seen
        },
        seen,
        karma: b.karma.into(),
        flagged: b.flag_until() > now as i64,
    }
}

fn busy(s: &WorldState, t: &Team, now: u64) -> bool {
    t.ids.iter().any(|id| {
        s.sim.living.bot_visibility.pve[id]
            .dispute
            .as_ref()
            .is_some_and(|p| now < p.next)
    })
}

pub(super) fn choose(
    w: &LoadedWorldData,
    s: &mut WorldState,
    d: &Decision,
    id: i64,
    now: u64,
) -> l2_bot_travel_core::spot_contest::CompetitionOutcome {
    let n = supply(s, id, d.npc);
    let l = &s.sim.living;
    let opts = &s.sim.config.bot_population;
    let actor = &l.bots[l.by_id[&id]];
    let other = &l.bots[l.by_id[&d.owner]];
    let a = view(w, s, &d.a, id, now);
    let b = view(w, s, &d.b, d.owner, now);
    let (ab, ba) = l.feelings(id, d.owner, now as i64);
    let key = format!("hot_competition:{id}:{}:{}:{now}", d.owner, d.npc);
    let a_est = l.estimate_with(
        actor,
        b.seen.strength,
        opts.knowledge_errors_enabled,
        || format!("{key}:0"),
    );
    let b_est = l.estimate_with(
        other,
        a.seen.strength,
        opts.knowledge_errors_enabled,
        || format!("{key}:1"),
    );
    decision::choose(
        decision::Side {
            view: a,
            persona: actor.pvp_traits(),
            feelings: ab,
            estimate: a_est,
        },
        decision::Side {
            view: b,
            persona: other.pvp_traits(),
            feelings: ba,
            estimate: b_est,
        },
        n,
        opts.pvp_aggression,
        &key,
    )
}

fn recruit(w: &LoadedWorldData, s: &mut WorldState, d: &Decision, now: u64, out: &mut Vec<OutboundCmd>) -> bool {
    let opts = &s.sim.config.bot_population;
    if !opts.background_party_enabled
        || !s.sim.living.profitable_join(w, &d.a.ids, &d.b.ids, s.npc_world.npcs[&d.npc].template.self_id, now as i64)
        || !s
            .sim
            .living
            .join_at_mob(&d.a.ids, &d.b.ids, opts.party_max_size, now as i64)
    {
        return false;
    }
    // A fresh order will be derived from the new leader on the next frame.
    // Never drop a cast already paid by a member of the defending party.
    for &id in d.a.ids.iter().chain(&d.b.ids) {
        s.sim.living.bot_visibility.field_orders.remove(&id);
        if !s.sim.living.bot_visibility.pve[&id].casting() {
            defense::stop(s, id, now, out);
            let p = s
                .sim
                .living
                .bot_visibility
                .pve
                .get_mut(&id)
                .expect("visible bot has PvE state");
            p.clear_target();
            p.target_npc_id = Some(d.npc);
            p.next_scan_ms = 0;
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
pub(in crate::game_server::bots::hot_bot_combat) fn before_attack(
    w: &LoadedWorldData,
    s: &mut WorldState,
    id: i64,
    npc: u32,
    now: u64,
    budget: &mut BotPveBudget,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(c) = owner(s, npc, now) else {
        return false;
    };
    if c.session.is_some()
        || may_assist(s, id, c.owner)
        || !access::free(s, id, now)
        || !access::free(s, c.owner, now)
    {
        return false;
    }
    if let Some(p) = s
        .sim
        .living
        .bot_visibility
        .pve
        .get(&id)
        .and_then(|p| p.dispute.as_deref())
        && let Some(permitted) = p.permits(s, npc, c, now)
    {
        return !permitted && !field::contact(s, npc, id);
    }
    let (Some(a), Some(b)) = (Team::read(s, id), Team::read(s, c.owner)) else {
        return true;
    };
    if a.ids.iter().any(|p| b.ids.contains(p)) || a.incoming(s) {
        return false;
    }
    if !ready(s, &a, &b, id, now) {
        if let Some(p) = s.sim.living.bot_visibility.pve.get_mut(&id) {
            p.clear_target();
            p.next_scan_ms = now.saturating_add(500);
        }
        return true;
    }
    let mut d = Decision {
        a,
        b,
        npc,
        owner: c.owner,
        sequence: c.sequence,
        consent: false,
        until: now.saturating_add(REACT_MS),
    };
    if busy(s, &d.a, now) || busy(s, &d.b, now) {
        march::wait(s, Arc::new(d), now, false, None, out);
        return true;
    }
    let r = choose(w, s, &d, id, now);
    d.consent = r.action == Action::Contest;
    let d = Arc::new(d);
    march::remember(s, &d);
    let mut routes = None;
    match r.action {
        Action::Contest => {
            s.sim.living.work.hot_contests += 1;
            // Willingness is not an offense. Only an accepted swing or spell
            // can produce a grievance in BotMobCompetition.
            return false;
        }
        Action::Coexist => s.sim.living.work.hot_coexist += 1,
        Action::OfferParty => {
            s.sim.living.work.hot_party_offers += 1;
            if r.accepted == Some(true) && recruit(w, s, &d, now, out) {
                return true;
            }
            s.sim.living.work.hot_party_rejected += 1;
        }
        Action::Avoid => {
            routes = march::withdraw(s, &d, now, budget);
            if routes.is_some() {
                s.sim.living.work.hot_avoids += 1;
            } else {
                s.sim.living.work.hot_yields += 1;
            }
        }
        Action::Yield => s.sim.living.work.hot_yields += 1,
    }
    march::wait(s, d, now, r.action == Action::Coexist, routes, out);
    true
}
