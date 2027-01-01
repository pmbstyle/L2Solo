//! HotCompetitionParty. Both consent and membership are checked in a single
//! world turn. Every affected row goes to one checkpoint without doing disk
//! I/O while advancing combat.
use super::*;
use l2_bot_party_core::party_rules::{LeaderCandidate, comp_choose_leader, comp_shares_experience};

impl LivingWorld {
    fn current_team(&self, team: &[i64]) -> bool {
        let Some(&leader) = team.first() else {
            return false;
        };
        match self.hunting_party(leader) {
            Some(actual) => team.len() >= 2 && actual == team,
            None => {
                team.len() == 1
                    && self
                        .by_id
                        .get(&leader)
                        .is_some_and(|&i| self.bots[i].party_id.is_none())
            }
        }
    }

    pub(in crate::game_server::bots) fn join_at_mob(
        &mut self,
        a: &[i64],
        b: &[i64],
        max_size: u8,
        now: i64,
    ) -> bool {
        let size = a.len() + b.len();
        if !(2..=usize::from(max_size.min(5))).contains(&size)
            || (a.len() > 1 && b.len() > 1)
            || !self.current_team(a)
            || !self.current_team(b)
        {
            return false;
        }
        let (first, second) = if b.len() > 1 { (b, a) } else { (a, b) };
        let mut members = Vec::with_capacity(size);
        let mut levels = [0.; 5];
        for &id in first.iter().chain(second) {
            let Some(&slot) = self.by_id.get(&id) else {
                return false;
            };
            let p = &self.bots[slot];
            if members.contains(&id)
                || p.dead
                || p.material_team()
                || p.direct_hunt()
                || p.on_equipment_call()
                || p.has_escrow()
                || p.prefers_solo(now)
                || p.phase != "hot"
                || p.activity != "hunting"
                || p.clan_duty()
                || p.errand.is_some()
                || p.observing_raid.is_some()
                || p.risk.evacuating
                || is_seated_bot(p)
                || super::super::grounds::earning::commanded(p)
                || p.extra_stats
                    .get("partyRequest")
                    .is_some_and(|v| v["materialParty"] == true && v["clanGoalKey"].is_null())
            {
                return false;
            }
            levels[members.len()] = f64::from(p.level);
            members.push(id);
        }
        if !comp_shares_experience(&levels[..size]) {
            return false;
        }
        for &x in first {
            for &y in second {
                let (xy, yx) = self.feelings(x, y, now);
                if !xy.ready
                    || !yx.ready
                    || xy.disposition == "hostile"
                    || yx.disposition == "hostile"
                    || xy.war_mutual
                    || yx.war_mutual
                {
                    return false;
                }
            }
        }
        let new = first.len() == 1;
        if new {
            let candidates = members
                .iter()
                .map(|id| {
                    let p = &self.bots[self.by_id[id]];
                    LeaderCandidate {
                        is_spoiler: matches!(p.class_id, 54 | 55 | 117),
                        explicit_role: Some(p.role.clone()),
                        level: p.level.into(),
                        character_id: p.id as f64,
                    }
                })
                .collect::<Vec<_>>();
            let leader = comp_choose_leader(&candidates).unwrap_or_default();
            members.swap(leader, 0);
        }
        let leader = &self.bots[self.by_id[&members[0]]];
        let Some(spot) = self.hunt_index.saved(&self.spots, &leader.spot_id) else {
            return false;
        };
        // A member can share a field with a different saved spawn. Repoint
        // its cold objective, leaving the actual hot coordinates untouched.
        if members.iter().any(|id| {
            let p = &self.bots[self.by_id[id]];
            p.level.abs_diff(leader.level) > DEFAULT_LEVEL_RANGE as u32
                || (p.spot_id != spot.key
                    && (spot.habitat.field == 0
                        || !self
                            .hunt_index
                            .saved(&self.spots, &p.spot_id)
                            .is_some_and(|other| other.habitat.field == spot.habitat.field)))
        }) {
            return false;
        }

        let slot = if new {
            let Some(seq) = self.party_seq.checked_add(1) else {
                return false;
            };
            self.party_seq = seq;
            self.parties.push(SimParty {
                id: format!("native_party_{seq}"),
                members: vec![],
            });
            self.work.hot_party_created += 1;
            self.parties.len() - 1
        } else {
            self.work.hot_party_recruited += 1;
            self.party_slots[&members[0]]
        };
        let mut terms = agreement::joining(leader);
        let party = &mut self.parties[slot];
        for (rank, &id) in members.iter().enumerate() {
            let p = &mut self.bots[self.by_id[&id]];
            if p.spot_id != spot.key {
                sync_bot_spot_location(p, spot, false);
            }
            if !new && rank >= first.len() {
                p.agreement = terms.take();
            }
            p.party_id = Some(party.id.clone());
            p.extra_stats.insert(ORDER.into(), Value::from(rank));
            self.party_slots.insert(id, slot);
        }
        if new {
            self.trace.formed(&party.id, &members, "competition");
        } else {
            for &id in members.iter().skip(first.len()) {
                self.trace.record(id, "party", || serde_json::json!({"party":party.id,"phase":"joined"}));
            }
        }
        party.members = members;
        for &id in a.iter().chain(b) {
            self.link_snapshot(id);
        }
        true
    }
}
