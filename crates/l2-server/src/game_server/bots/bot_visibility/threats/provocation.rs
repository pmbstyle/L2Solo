//! First sight of a player with a grievance or a mutual war. A warning
//! is queued on the AoI transition and rechecked before speaking. Only
//! one named target receives a temporary first-strike permission.
use super::*;
use l2_bot_party_core::hot_tactics_pvp as js;
use l2_bot_travel_core::spot_contest as policy;
use std::{collections::VecDeque, sync::Arc};
mod meeting;
mod rivals;
mod trespass;
pub(in crate::game_server::bots) use trespass::{complain, may_complain};
mod vote;

const NOTICE: f64 = 900.;
const WINDOW: u64 = js::REVENGE_ENCOUNTER_MS as u64;

#[derive(Default)]
pub(super) struct Challenges {
    seen: HashMap<i64, meeting::Seen>,
    waiting: VecDeque<Warning>,
    queued: std::collections::HashSet<i64>,
    grants: HashMap<i64, Grant>,
    budget: meeting::Budget,
}

#[derive(Clone, Copy, Debug)]
struct Meeting {
    id: i64,
    to: i64,
    stay: u32,
    reason: &'static str,
    roll: f64,
    at: u64,
}
struct Warning {
    encounter: Meeting,
    vote: Option<vote::Consent>,
    rival: Option<Box<rivals::Dispute>>,
    draw: f64,
    warn_only: bool,
}
#[derive(Debug)]
struct Permission {
    encounter: Meeting,
    vote: vote::Consent,
    until: u64,
}
struct Grant {
    right: Arc<Permission>,
    started: bool,
}

fn state(s: &WorldState) -> &Challenges {
    &s.sim.living.bot_visibility.defense.challenges
}
fn update(s: &mut WorldState) -> &mut Challenges {
    &mut s.sim.living.bot_visibility.defense.challenges
}

fn autonomous(s: &WorldState, id: i64) -> bool {
    let Some(b) = bot(s, id) else { return false };
    !b.dead
        && !b.clan_duty()
        && b.observing_raid.is_none()
        && b.afk_shop.is_none()
        && b.merchant_title.is_none()
        && bot_store_state(b).is_none()
        && matches!(b.activity.as_str(), "hunting" | "resting" | "following")
        && s.sim.living.bot_visibility.is_tracked(id)
        && s.sim.parties.group_for_char(id).is_none()
}
fn free(s: &WorldState, id: i64) -> bool {
    autonomous(s, id) && !s.sim.living.bot_visibility.is_retaliating(id)
}
pub(in crate::game_server::bots) fn available(s: &WorldState, id: i64, at: u64) -> bool {
    free(s, id) && can_act(s, id, at) && !state(s).queued.contains(&id)
}
fn can_act(s: &WorldState, id: i64, at: u64) -> bool {
    bot(s, id).is_some_and(|b| l2_hot_combat_core::can_use_basic_action(&b.buffs.control(at)))
}

fn eligible(w: Option<&LoadedWorldData>, s: &WorldState, id: i64, to: i64, notice: bool) -> bool {
    let Some((a, t)) = position(s, id).zip(position(s, to)) else {
        return false;
    };
    if !alive(&a)
        || !alive(&t)
        || !near(&a, &t)
        || safe(w, &a)
        || safe(w, &t)
        || !pvp::open_world_incident(s, id as u32, to as u32)
        || !player(s, to)
            .is_some_and(|p| p.known_bots.contains(&id) && !toggle_skills::is_fake_dead(p))
    {
        return false;
    }
    if notice
        && f64::from(a.x - t.x)
            .hypot(f64::from(a.y - t.y))
            .hypot(f64::from(a.z - t.z))
            > NOTICE
    {
        return false;
    }
    let (owner, team) = roster(s, id);
    !ally(s, id, owner, &team, to)
}

impl Meeting {
    fn wanted(&self, s: &WorldState, at: u64) -> bool {
        if self.reason == "mob_competition" {
            return true;
        }
        if self.reason == "clan_war" {
            return meeting::war(s, self.id, self.to);
        }
        meeting::assess(s, self.id, self.to, at).is_some_and(|d| d.chance > self.roll)
    }
}

impl Challenges {
    pub(super) fn forget(&mut self, id: i64) {
        self.attacked(id);
        self.grants.remove(&id);
    }
    pub(super) fn attacked(&mut self, id: i64) {
        if self.queued.remove(&id) {
            self.waiting.retain(|w| w.encounter.id != id);
        }
        if self.grants.get(&id).is_some_and(|g| !g.started) {
            self.grants.remove(&id);
        }
    }
    pub(super) fn granted(&self, id: i64, to: i64) -> bool {
        self.grants
            .get(&id)
            .is_some_and(|g| g.right.encounter.to == to)
    }
    pub(super) fn target(&self, id: i64, now: u64) -> Option<i64> {
        self.grants
            .get(&id)
            .filter(|g| g.right.until > now)
            .map(|g| g.right.encounter.to)
    }
}

// AoI has no world-data borrow. Do the inexpensive social roll here and
// check the full world (including peace zones) before taking any action.
pub(in crate::game_server) fn seen(s: &mut WorldState, id: i64, to: i64) {
    if id == to || to <= 0 || player(s, to).is_none() {
        return;
    }
    let Some(stay) = s.sim.living.spot_stay(id) else {
        return;
    };
    if !update(s).seen.entry(id).or_default().judge(stay, to) {
        return;
    }
    let now = s.epoch_now_ms().max(0) as u64;
    let Some(social) = meeting::assess(s, id, to, now) else {
        return;
    };
    let Some(met) = policy::enemy_met_player(
        id as f64,
        to as f64,
        stay as f64,
        social.chance,
        social.reason,
        policy::tendency_roll,
    ) else {
        return;
    };
    if !available(s, id, now) || !eligible(None, s, id, to, true) {
        return;
    }
    let e = Meeting {
        id,
        to,
        stay,
        reason: met.reason,
        roll: met.roll,
        at: now,
    };
    update(s).queued.insert(id);
    update(s).waiting.push_back(Warning {
        encounter: e,
        vote: None,
        rival: None,
        draw: 0.,
        warn_only: false,
    });
    s.sim.living.work.pvp_notices += 1;
}

fn speak(s: &mut WorldState, e: Meeting, draw: f64, out: &mut Vec<OutboundCmd>) -> bool {
    use crate::game_server::{
        CHAT_ALL,
        bots::{chatter, companions::dialogue::Language},
    };
    let Some(p) = position(s, e.id) else {
        return false;
    };
    let at = chatter::clock(s);
    if !update(s).budget.reserve(e.id, p.x.into(), p.y.into(), at) {
        return false;
    }
    let Some(target) = player(s, e.to)
        .and_then(|p| p.actor.as_ref())
        .map(|a| a.name.as_str())
        .or_else(|| bot(s, e.to).map(|b| b.name.as_str()))
    else {
        return false;
    };
    let name = js::revenge_sanitize_name(target);
    let templates = js::revenge_provocation_templates(e.reason);
    let i = (draw * templates.len() as f64) as usize;
    let ru = Language::new(&s.sim.config.bot_population.speech_language, "").russian;
    let line = if e.reason == "mob_competition" {
        let assertive = bot(s, e.id).is_some_and(|b| b.pvp_traits().assertiveness > 0.6);
        trespass::line(ru, assertive, draw)
    } else if !ru {
        templates[i]
    } else if e.reason == "revenge" {
        [
            "{0}, у нас с тобой счёты.",
            "Помню, что ты натворил, {0}.",
            "Узнал меня, {0}? Я тебя помню.",
        ][i]
    } else {
        ["{0}, твой клан сам выбрал эту войну.", "За клан, {0}!"][i]
    };
    let Some(b) = bot(s, e.id) else {
        return false;
    };
    let packet = encode_speak(e.id as i32, CHAT_ALL, &b.name, &line.replace("{0}", &name));
    broadcast_bot_packet_in_state(s, e.id, &packet, out);
    s.sim.living.work.pvp_warnings += 1;
    true
}

fn engage(s: &mut WorldState, id: i64, right: Arc<Permission>, started: bool, now: u64) {
    let v = &mut s.sim.living.bot_visibility;
    v.retaliation.insert(
        id,
        BotRetaliation {
            siege: false,
            attacker_char_id: right.encounter.to,
            next_action_ms: now.saturating_add(BOT_RETALIATE_DELAY_MS),
            expires_at_ms: right.until,
            pending: None,
        },
    );
    if let Some(p) = v.pve.get_mut(&id) {
        p.wake_for_defence();
    }
    // Do not invent an incident: there is no evidence for retaliation yet.
    v.defense.members.entry(id).or_default();
    v.defense
        .challenges
        .grants
        .insert(id, Grant { right, started });
}

pub(in crate::game_server::bots) fn flush(
    w: &LoadedWorldData,
    s: &mut WorldState,
    at: u64,
    out: &mut Vec<OutboundCmd>,
) {
    rivals::arrivals(w, s, at);
    let n = state(s).waiting.len().min(8);
    for _ in 0..n {
        let Some(mut pending) = update(s).waiting.pop_front() else {
            break;
        };
        let e = pending.encounter;
        update(s).queued.remove(&e.id);
        if at >= e.at.saturating_add(WINDOW)
            || s.sim.living.spot_stay(e.id) != Some(e.stay)
            || !free(s, e.id)
        {
            continue;
        }
        if pending.rival.is_some() {
            if rivals::flush(w, s, &mut pending, at, out) {
                update(s).queued.insert(e.id);
                update(s).waiting.push_back(pending);
            }
            continue;
        }
        if !eligible(Some(w), s, e.id, e.to, true) || !e.wanted(s, at) {
            continue;
        }
        if !pending.warn_only && pending.vote.is_none() {
            if encounter::willing(w, s, e.id, e.to, e.reason, e.at, at, |_| true) {
                let mut rng = policy::tendency_stream(&format!(
                    "enemy_met:player:{}:{}:{}",
                    e.id, e.to, e.stay
                ));
                let Some(vote) = vote::Consent::prepare(s, &e, &mut rng) else {
                    continue;
                };
                pending.vote = Some(vote);
                pending.draw = rng();
            } else if e.reason == "mob_competition" {
                pending.warn_only = true;
            } else {
                continue;
            }
        }
        if pending
            .vote
            .as_ref()
            .is_some_and(|vote| !vote.valid(s, e.id))
        {
            continue;
        }
        if !can_act(s, e.id, at) || !speak(s, e, pending.draw, out) {
            update(s).queued.insert(e.id);
            update(s).waiting.push_back(pending);
            continue;
        }
        let Some(vote) = pending.vote.as_ref() else {
            continue;
        };
        if !vote.attack
            || !encounter::willing(w, s, e.id, e.to, e.reason, e.at, at, |m| {
                m == e.id || vote.allies.contains(&m) && available(s, m, at)
            })
        {
            continue;
        }
        let right = Arc::new(Permission {
            encounter: e,
            vote: pending.vote.expect("pending vote was checked"),
            until: at.saturating_add(WINDOW),
        });
        engage(s, e.id, right, false, at);
        s.sim.living.work.pvp_challenges += 1;
    }
}

pub(super) fn allowed(
    w: Option<&LoadedWorldData>,
    s: &WorldState,
    id: i64,
    at: u64,
) -> Option<i64> {
    let g = state(s).grants.get(&id)?;
    let right = &g.right;
    let e = right.encounter;
    if at >= right.until || !autonomous(s, id) || !eligible(w, s, id, e.to, false) {
        return None;
    }
    if !g.started && (!e.wanted(s, at) || !right.vote.valid(s, e.id)) {
        return None;
    }
    if id != e.id && !right.vote.together(s, e.id, id) {
        return None;
    }
    if e.reason == "clan_war" && !meeting::war(s, id, e.to) {
        return None;
    }
    Some(e.to)
}

// Called on the first real action, including a miss or a resisted spell.
// Allies do not get to open the fight while the leader is still winding up.
pub(in crate::game_server) fn committed(s: &mut WorldState, id: i64, to: i64, at: u64) {
    let Some(g) = update(s).grants.get_mut(&id) else {
        return;
    };
    if g.started || g.right.encounter.to != to || g.right.until <= at {
        return;
    }
    g.started = true;
    let right = Arc::clone(&g.right);
    let Some(a) = position(s, id) else {
        return;
    };
    for &m in &right.vote.allies {
        if !right.vote.together(s, id, m)
            || !available(s, m, at)
            || !eligible(None, s, m, to, false)
            || !position(s, m).is_some_and(|v| near(&v, &a))
            || (right.encounter.reason == "clan_war" && !meeting::war(s, m, to))
        {
            continue;
        }
        engage(s, m, Arc::clone(&right), true, at);
        s.sim.living.work.pvp_assists += 1;
    }
}

#[cfg(test)]
mod tests;
