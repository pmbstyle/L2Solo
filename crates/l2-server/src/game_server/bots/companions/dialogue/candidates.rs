//! JS BotAvailability and BotAgentTools.list_party_candidates. Consult
//! the same invitation guards as a direct request. Looking for a party
//! must never claim a character, shut a shop or wake the cold population.
use super::{WorldState, append_choice};
use crate::game_server::{
    GameRuntime,
    bots::companions::{availability_reason, invite},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Free,
    Grouped,
    Busy,
    Gap,
    Conflict,
    Dead,
}

impl Status {
    fn label(self, ru: bool) -> &'static str {
        let (en, rus) = match self {
            Self::Free => ("free", "свободен"),
            Self::Grouped => ("in party", "в группе"),
            Self::Busy => ("busy", "занят"),
            Self::Gap => ("level gap", "разница уровней"),
            Self::Conflict => ("conflict", "конфликт"),
            Self::Dead => ("dead", "погиб"),
        };
        if ru { rus } else { en }
    }
}

struct Candidate {
    id: i64,
    distance2: f64,
    status: Status,
}

impl Candidate {
    fn compare(&self, other: &Self) -> std::cmp::Ordering {
        (self.status != Status::Free)
            .cmp(&(other.status != Status::Free))
            .then_with(|| self.distance2.total_cmp(&other.distance2))
            .then_with(|| self.id.cmp(&other.id))
    }
}

fn nearby(rt: &GameRuntime, s: &WorldState, cid: u64, speaker: i64) -> Option<Vec<Candidate>> {
    let session = s.sessions.get(&cid)?;
    let actor = session.actor.as_ref()?;
    let pos = s.hot_world.get_entity(actor.char_id as u32)?;
    let l = &s.sim.living;
    let own = actor.clan_id > 0
        && rt
            .store
            .try_lock()
            .ok()
            .is_some_and(|db| db.leads_clan(actor.char_id, actor.clan_id).unwrap_or(false));
    let mut best = Vec::<Candidate>::with_capacity(5);
    for id in l.bot_visibility.active_ids() {
        if id == speaker || s.char_to_conn.contains_key(&id) {
            continue;
        }
        let Some(&slot) = l.by_id.get(&id) else {
            continue;
        };
        let b = &l.bots[slot];
        if invite::static_service(b)
            || session.party_id.is_some_and(|p| {
                s.sim
                    .parties
                    .group_for_char(id)
                    .is_some_and(|(pid, _)| p == pid)
            })
        {
            continue;
        }
        let Some(at) = s.hot_world.get_entity(id as u32) else {
            continue;
        };
        let distance2 = f64::from(at.x - pos.x).powi(2)
            + f64::from(at.y - pos.y).powi(2)
            + f64::from(at.z - pos.z).powi(2);
        if !distance2.is_finite() {
            continue;
        }
        let own_member = own && actor.clan_id == b.clan_id;
        let status = if invite::check(s, id, own_member.then_some(b.clan_id)).is_err() {
            if b.dead || b.hp <= 0. || at.hp <= 0. {
                Status::Dead
            } else if b.party_id.is_some()
                || s.sim.parties.group_for_char(id).is_some()
                || b.activity == "party_companion"
            {
                Status::Grouped
            } else {
                Status::Busy
            }
        } else {
            match availability_reason(s, cid, b, own_member).as_deref() {
                Some("available") => Status::Free,
                Some("level_gap_too_large") => Status::Gap,
                _ => Status::Conflict,
            }
        };
        let next = Candidate {
            id,
            distance2,
            status,
        };
        let where_to = best.partition_point(|other| other.compare(&next).is_lt());
        if where_to < 5 {
            if best.len() == 5 {
                best.pop();
            }
            best.insert(where_to, next);
        }
    }
    Some(best)
}

pub(in crate::game_server::bots::companions) fn answer(
    rt: &GameRuntime,
    s: &WorldState,
    cid: u64,
    id: i64,
    text: &str,
    ru: bool,
) -> Option<String> {
    let line = text
        .trim()
        .trim_start_matches('.')
        .trim_end_matches(['?', '!', '.'])
        .to_lowercase();
    if !matches!(
        line.trim(),
        "list_party_candidates"
            | "party candidates"
            | "who can join"
            | "who can join my party"
            | "who is free"
            | "кто свободен"
            | "кого позвать в пати"
            | "кто может в пати"
            | "кого в группу"
            | "кто может в группу"
    ) {
        return None;
    }
    list(rt, s, cid, id, ru)
}

pub(super) fn list(
    rt: &GameRuntime,
    s: &WorldState,
    cid: u64,
    id: i64,
    ru: bool,
) -> Option<String> {
    let candidates = nearby(rt, s, cid, id)?;
    if candidates.is_empty() {
        return Some(
            if ru {
                "Других кандидатов поблизости не вижу."
            } else {
                "I don't see any other candidates nearby."
            }
            .to_owned(),
        );
    }
    let l = &s.sim.living;
    let mut reply = String::new();
    for c in candidates {
        let b = &l.bots[l.by_id[&c.id]];
        let sep = if reply.is_empty() { "" } else { ", " };
        if !append_choice(
            &mut reply,
            format_args!(
                "{}{} ({} {}, {}, {:.0})",
                sep,
                b.name,
                if ru { "ур." } else { "lv." },
                b.level,
                c.status.label(ru),
                c.distance2.sqrt()
            ),
        ) {
            break;
        }
    }
    Some(reply)
}
