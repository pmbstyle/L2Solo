//! A contested monster is cause for a complaint. A threat requires
//! a separate aggression roll, consent and a favourable assessment.
use super::*;

pub(in crate::game_server::bots) fn may_complain(
    w: Option<&LoadedWorldData>,
    s: &WorldState,
    id: i64,
    to: i64,
    now: u64,
) -> bool {
    available(s, id, now)
        && if player(s, to).is_some() {
            eligible(w, s, id, to, true)
        } else {
            rivals::eligible(w, s, id, to)
        }
}

pub(in crate::game_server::bots) fn complain(
    w: Option<&LoadedWorldData>,
    s: &mut WorldState,
    id: i64,
    to: i64,
    npc: u32,
    now: u64,
) {
    let Some(stay) = s.sim.living.spot_stay(id) else {
        return;
    };
    let Some(b) = bot(s, id) else {
        return;
    };
    let war = meeting::war(s, id, to);
    let (karma, flagged, human) = if let Some(peer) = player(s, to) {
        let Some(a) = peer.actor.as_ref() else { return };
        (
            a.karma as f64,
            pvp::session_pvp_flag_wire(peer, s.now_ms()) > 0,
            true,
        )
    } else if let Some(target) = bot(s, to) {
        (target.karma as f64, target.flag_until() > now as i64, false)
    } else {
        return;
    };
    let rel = if human {
        meeting::relation(s, b, to, false, war, now)
    } else {
        s.sim.living.feelings(id, to, now as i64).0
    };
    let chance = policy::escalation_chance(
        &b.pvp_traits(),
        &rel,
        b.karma.into(),
        karma,
        flagged,
        war,
        s.sim.config.bot_population.pvp_aggression,
    );
    let mut rng = policy::tendency_stream(&format!("mob_competition:{id}:{to}:{npc}:{now}"));
    let roll = rng();
    let e = Meeting {
        id,
        to,
        stay,
        reason: "mob_competition",
        roll,
        at: now,
    };
    let rival = if human {
        None
    } else {
        let attack = roll < chance
            && w.is_some_and(|w| encounter::willing(w, s, id, to, e.reason, now, now, |_| true));
        let Some(d) = rivals::Dispute::prepare(s, e, attack, &mut rng) else {
            return;
        };
        Some(Box::new(d))
    };
    update(s).queued.insert(id);
    update(s).waiting.push_back(Warning {
        encounter: e,
        rival,
        vote: None,
        draw: rng(),
        warn_only: roll >= chance,
    });
    s.sim.living.work.hot_complaints += 1;
}

pub(super) fn line(ru: bool, assertive: bool, draw: f64) -> &'static str {
    let lines = match (ru, assertive) {
        (true, true) => [
            "{0}, я первым начал бить этого моба. Отойди.",
            "Найди другого, {0}. Этого я забрал.",
        ],
        (true, false) => [
            "{0}, я уже бил этого моба. Поищи другого, пожалуйста.",
            "Зачем ты забираешь моего моба, {0}?",
        ],
        (false, true) => [
            "{0}, I started on this mob. Back off.",
            "Find your own mob, {0}. I'm not sharing this one.",
        ],
        (false, false) => [
            "{0}, I was already fighting this mob. Please find another.",
            "I don't like you taking my mob, {0}.",
        ],
    };
    lines[usize::from(draw >= 0.5)]
}
