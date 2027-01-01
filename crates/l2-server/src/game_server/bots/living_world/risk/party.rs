use super::*;
use rule::{RecordResolveOutcome, ResolveSample, SpotRiskState};

impl Party {
    fn matches(&self, party: &SimParty) -> bool {
        self.party_id == party.id
            && self.members.len() == party.members.len()
            && party.members.iter().all(|id| self.members.contains(id))
    }
    fn join(&mut self, party: &SimParty) {
        if self.matches(party) {
            return;
        }
        if self.party_id != party.id {
            self.rounds = 0;
        }
        self.memory = Memory::default();
        self.party_id.clone_from(&party.id);
        self.members.clone_from(&party.members);
        self.members.sort_unstable();
        self.members.dedup();
        self.roster_key = self
            .members
            .iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join(",");
    }

    pub(super) fn record(
        &mut self,
        party: &SimParty,
        spot: &str,
        fights: u64,
        wins: u64,
        deaths: u64,
        now: i64,
    ) -> bool {
        self.join(party);
        self.rounds = self.rounds.saturating_add(1);
        if (fights == 0 && deaths == 0) || spot.is_empty() {
            return false;
        }
        let previous = self.memory.spot_risk.take().unwrap_or_default();
        let next = rule::record_resolve(
            &previous,
            &ResolveSample {
                spot_id: Some(spot.to_owned()),
                timestamp: now as f64,
                fights: fights as f64,
                deaths: deaths as f64,
                wins: wins as f64,
                total_deaths: 0.,
                total_fights: 0.,
                total_wins: 0.,
                failed_hunts: 0.,
                failed_hunts_truthy: false,
                item_hunt: false,
            },
        );
        let state = SpotRiskState {
            spot_risk: Some(match next {
                RecordResolveOutcome::Frozen => previous,
                RecordResolveOutcome::Updated(w) => w,
            }),
            ..Default::default()
        };
        let pressure = rule::death_pressure(&state, Some(spot));
        self.memory.spot_risk = state.spot_risk;
        let Some(p) = pressure else { return false };
        let step = self.rounds as f64;
        if self
            .memory
            .spot_backoffs
            .iter()
            .any(|v| v.spot_id == spot && rule::mark_active(v.until_step, step))
        {
            return false;
        }
        if let Some(next) = rule::with_backoff(
            step,
            &self.memory.entries(),
            Some(spot),
            Some(now as f64),
            p.reason.as_deref(),
            now as f64,
        ) {
            self.memory.apply(p, next);
            true
        } else {
            false
        }
    }
}

impl Tracker {
    pub(in crate::game_server::bots::living_world) fn party_avoids_room(
        &self, party: &SimParty, map: &HuntingSpots, spots: &[BotSpot], dest: &BotSpot,
    ) -> bool {
        self.team.as_ref().is_some_and(|p| p.matches(party)
            && p.memory.excludes_room(map, spots, dest, p.rounds))
    }

    pub(in crate::game_server::bots::living_world) fn party_avoids(
        &self,
        party: &SimParty,
        spot: &str,
    ) -> bool {
        self.team
            .as_ref()
            .is_some_and(|p| p.matches(party) && p.memory.excluded(spot, p.rounds))
    }
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world) fn contest_step(&self, b: &BotState) -> u64 {
        if b.party_id.is_none() { return b.risk.step }
        self.party_slots.get(&b.id).and_then(|&i| self.parties.get(i))
            .filter(|p| Some(&p.id)==b.party_id.as_ref())
            .and_then(|p| b.risk.team.as_ref().filter(|r|r.matches(p)))
            .map_or(0,|r|r.rounds)
    }

    // A partial team can pull without its dead leader. Store its round on
    // the roster owner, not the first surviving fighter. Count the shared
    // kill exactly once even though all survivors earned experience.
    pub(in crate::game_server::bots::living_world) fn party_outcome(
        &mut self,
        results: &[(usize, BotDelta)],
        now: i64,
    ) -> bool {
        let Some(&(i, _)) = results.first() else {
            return false;
        };
        let b = &self.bots[i];
        let Some(group) = self
            .party_slots
            .get(&b.id)
            .and_then(|&k| self.parties.get(k))
            .filter(|g| Some(&g.id) == b.party_id.as_ref())
        else {
            return false;
        };
        let Some(&lead) = group.members.first().and_then(|id| self.by_id.get(id)) else {
            return false;
        };
        if self.bots[lead].party_id.as_ref() != Some(&group.id) {
            return false;
        }
        let wins = results.iter().map(|(_, d)| d.fight.kills).sum::<u64>();
        let deaths = results.iter().filter(|(_, d)| d.fight.died).count() as u64;
        let failed = results.iter().any(|(_, d)| d.fight.retreated) || (deaths > 0 && wins == 0);
        let mut p = self.bots[lead].risk.team.take().unwrap_or_default();
        let blocked = p.record(
            group,
            &self.bots[i].spot_id,
            wins + u64::from(failed),
            wins,
            deaths,
            now,
        );
        self.bots[lead].risk.team = Some(p);
        blocked
    }
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world) fn contest_lost(&mut self, slot: usize) {
        let b = &self.bots[slot];
        if b.spot_id.is_empty() {
            return;
        }
        if b.party_id.is_none() {
            let b = &mut self.bots[slot];
            b.risk
                .solo
                .get_or_insert_with(Default::default)
                .mark(&b.spot_id, "contest_lost");
            return;
        }
        if let Some(p) = self
            .party_slots
            .get(&b.id)
            .and_then(|&i| self.parties.get(i))
            .filter(|p| b.party_id.as_ref() == Some(&p.id))
            && let Some(&i) = p.members.first().and_then(|id| self.by_id.get(id))
        {
            let b = &mut self.bots[i];
            let t = b.risk.team.get_or_insert_with(Default::default);
            t.join(p);
            t.memory.mark(&b.spot_id, "contest_lost");
        }
    }
    pub(in crate::game_server::bots::living_world) fn avoids_with_party(
        &self,
        leader: &BotState,
        spot: &str,
    ) -> bool {
        leader.risk.team.is_some()
            && self
                .party_slots
                .get(&leader.id)
                .and_then(|&i| self.parties.get(i))
                .is_some_and(|p| {
                    p.members.first() == Some(&leader.id) && leader.risk.party_avoids(p, spot)
                })
    }
}
