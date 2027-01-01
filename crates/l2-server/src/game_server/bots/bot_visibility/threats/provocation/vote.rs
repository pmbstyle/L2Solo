//! Take a vote once. Changing the leader or the nearby roster before
//! the initiating action invalidates it, even if the IDs later return.
use super::*;
use policy::{ConflictRole, ConflictSideInput};

#[derive(Debug)]
pub(super) struct Consent {
    party: Option<Box<str>>,
    leader: i64,
    nearby: Vec<i64>,
    pub allies: Vec<i64>,
    pub attack: bool,
}

fn local(s: &WorldState, id: i64) -> Option<(i64, Vec<i64>)> {
    let me = position(s, id)?;
    let ids = s
        .sim
        .living
        .hunting_party(id)
        .unwrap_or(std::slice::from_ref(&id));
    let leader = ids.first().copied()?;
    let mut v: Vec<_> = ids
        .iter()
        .copied()
        .filter(|&k| position(s, k).is_some_and(|p| alive(&p) && near(&p, &me)))
        .collect();
    if !v.contains(&id) || v.len() > 9 {
        return None;
    }
    v.sort_unstable();
    Some((leader, v))
}

impl Consent {
    pub(super) fn prepare(
        s: &WorldState,
        e: &Meeting,
        rng: &mut impl FnMut() -> f64,
    ) -> Option<Self> {
        let (leader, nearby) = local(s, e.id)?;
        let party = bot(s, e.id)?.party_id.as_deref().map(Into::into);
        let sides = [
            ConflictSideInput {
                principal_id: e.id as f64,
                party_leader_id: party.as_ref().map(|_| leader as f64),
                member_ids: nearby.iter().map(|&k| k as f64).collect(),
            },
            ConflictSideInput {
                principal_id: e.to as f64,
                party_leader_id: None,
                member_ids: vec![e.to as f64],
            },
        ];
        let war = e.reason == "clan_war";
        let vote = policy::select_conflict_roles(
            &sides,
            war,
            |_, k| {
                let id = k as i64;
                let b = bot(s, id)?;
                let mutual = meeting::war(s, id, e.to);
                let can = available(s, id, e.at);
                Some((
                    b.pvp_traits(),
                    meeting::relation(s, b, e.id, true, false, e.at),
                    meeting::relation(s, b, e.to, false, mutual, e.at),
                    can,
                    can && mutual,
                ))
            },
            rng,
        )
        .ok()?;
        let allies = vote
            .roles
            .into_iter()
            .filter_map(|(who, role)| (role == ConflictRole::Support).then_some(who as i64))
            .collect();
        Some(Self {
            party,
            leader,
            nearby,
            allies,
            attack: !vote.deescalated,
        })
    }

    pub(super) fn valid(&self, s: &WorldState, id: i64) -> bool {
        bot(s, id).is_some_and(|b| b.party_id.as_deref() == self.party.as_deref())
            && local(s, id).is_some_and(|(leader, ids)| self.leader == leader && self.nearby == ids)
    }
    pub(super) fn together(&self, s: &WorldState, id: i64, member: i64) -> bool {
        self.party.is_some()
            && bot(s, id).is_some_and(|b| b.party_id.as_deref() == self.party.as_deref())
            && bot(s, member).is_some_and(|b| b.party_id.as_deref() == self.party.as_deref())
            && s.sim
                .living
                .hunting_party(id)
                .is_some_and(|ids| ids.contains(&member))
    }
}
