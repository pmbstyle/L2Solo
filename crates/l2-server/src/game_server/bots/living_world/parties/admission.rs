//! PartyStay.joins before recruiting. Inventory, class fit and town routes
//! are the expensive part. Spread them over spare frames, then rank once
//! across the whole field, including friends in other slices.
use super::*;
use crate::game_server::perf::elapsed_us;
use l2_bot_party_core::stay::Bag;
use std::time::Instant;

#[derive(Default)]
pub(in crate::game_server::bots::living_world) struct Admission {
    // Append-only within a review. An empty entry means not eligible.
    candidates: Vec<Option<Stamp>>,
    owners: Vec<usize>,
    now: i64,
    end: usize,
}

#[derive(Clone, Copy, PartialEq)]
struct Stamp {
    id: i64,
    resolved: i64,
    adena: i64,
    level: i32,
    class: u32,
    items: usize,
    edits: usize,
}

impl Stamp {
    fn of(b: &BotState) -> Self {
        Self {
            id: b.id,
            resolved: b.last_resolved_ms,
            adena: b.adena,
            level: b.level,
            class: b.class_id,
            items: b.profile.as_ref().map_or(0, |p| p.kit.items.len()),
            edits: b.bag.edits.len(),
        }
    }
}

impl LivingWorld {
    pub(super) fn cleared_for_hunt(&self, i: usize) -> bool {
        let b = &self.bots[i];
        composition::available(self, b)
            && self.admission.candidates.get(i).copied().flatten() == Some(Stamp::of(b))
    }

    /// Upper bound on physical admissions per frame. An actor awaiting a
    /// supplier visit is already queued. Keep its wakeup, even under load.
    fn consider_hunter(&mut self, w: &LoadedWorldData, i: usize) -> Option<Stamp> {
        let b = &mut self.bots[i];
        self.work.party_recruit_checks += 1;
        let facts = self.suppliers.recruit_facts(w, b);
        if facts.joins() {
            return Some(Stamp::of(b));
        }
        self.work.party_recruit_deferred += 1;
        match facts.bag {
            Bag::Floor => self.work.party_recruit_floor += 1,
            Bag::Cleanup => self.work.party_recruit_cleanup += 1,
            Bag::Free => self.work.party_recruit_gear += 1,
        }
        b.recruit_review = Some(RecruitCheck::Queued);
        let wake = self
            .last_tick_ms
            .saturating_add(1 + (hash64(b.id as u64) % 5000) as i64);
        if b.next_review_ms == 0 || b.next_review_ms > wake {
            b.next_review_ms = wake;
        }
        None
    }

    pub(in crate::game_server::bots::living_world) fn start_admission(
        &mut self,
        w: &LoadedWorldData,
        size: u8,
        now: i64,
    ) {
        let clock = Instant::now();
        self.assemble_materials(w, size, now);
        self.work.peak_us.material_assembly =
            self.work.peak_us.material_assembly.max(elapsed_us(clock));
        let clock = Instant::now();
        self.check_rosters();
        self.work.peak_us.roster_cleanup = self.work.peak_us.roster_cleanup.max(elapsed_us(clock));
        let clock = Instant::now();
        // Judge existing hunts before clearing delivered clan assignments.
        // A handoff must not dissolve its own party in the same review.
        self.review_hunt_returns(w, now);
        self.work.peak_us.party_forecast_review =
            self.work.peak_us.party_forecast_review.max(elapsed_us(clock));
        let clock = Instant::now();
        self.review_clan_hunts();
        self.work.peak_us.clan_hunt_review =
            self.work.peak_us.clan_hunt_review.max(elapsed_us(clock));
        self.admission.end = self.bots.len();
        self.admission.now = now;
        self.admission.owners.clear();
        self.admission.candidates.clear();
    }

    pub(in crate::game_server::bots::living_world) fn admitting(&self) -> bool {
        self.admission.end > 0
    }

    pub(in crate::game_server::bots::living_world) fn admit_hunters(
        &mut self,
        w: &LoadedWorldData,
        size: u8,
        limit: usize,
    ) -> bool {
        let clock = Instant::now();
        let end = self.admission.end.min(self.bots.len());
        let mut checked = 0usize;
        while self.admission.candidates.len() < end && checked < limit {
            let i = self.admission.candidates.len();
            let b = &self.bots[i];
            let row = if !composition::available(self, b) {
                None
            } else if b.recruit_review.is_some() {
                self.work.party_recruit_waiting += 1;
                None
            } else {
                checked += 1;
                self.consider_hunter(w, i)
            };
            if row.is_some()
                && self.bots[i].direct_hunt()
                && self.bots[i].extra_stats.contains_key("partyRequest")
            {
                self.admission.owners.push(i);
            }
            self.admission.candidates.push(row);
        }
        self.work.party_recruit_slices += 1;
        self.work.peak_us.admission = self.work.peak_us.admission.max(elapsed_us(clock));
        if self.admission.candidates.len() < end {
            return false;
        }
        let clock = Instant::now();
        // Every occupation, party, field and relationship is read again at
        // commit. A new fight, inventory or funding change invalidates the
        // prior check; stale candidates wait for their next normal review.
        let mut changed = 0;
        let mut owners = std::mem::take(&mut self.admission.owners);
        owners.retain(|&i| {
            let b = &self.bots[i];
            let fresh = self.admission.candidates[i] == Some(Stamp::of(b));
            changed += u64::from(!fresh);
            fresh && composition::available(self, b)
        });
        let now = self.last_tick_ms.max(self.admission.now);
        self.assist_clan_hunters(w, size, now, &owners);
        self.assemble_direct(w, size, now, &owners);
        owners.clear();
        self.admission.owners = owners;
        let rosters = composition::recruit(self, size, |i, b| {
            let Some(Some(stamp)) = self.admission.candidates.get(i) else {
                return false;
            };
            let fresh = *stamp == Stamp::of(b);
            changed += u64::from(!fresh);
            fresh
        });
        self.work.party_recruit_changed += changed;
        self.admission.end = 0;
        self.admission.candidates.clear();
        let proposed: usize = rosters.iter().map(Vec::len).sum();
        let plans = self.profitable_hunts(w, rosters, now);
        let accepted: usize = plans.iter().map(|(ids, _)| ids.len()).sum();
        self.work.party_forecast_declined += (proposed - accepted) as u64;
        self.work.party_forecast_redirects += plans
            .iter()
            .filter(|(ids, key)| {
                key.as_ref().is_some_and(|k| k != &self.bots[self.by_id[&ids[0]]].spot_id)
            })
            .count() as u64;
        self.commit_rosters(plans);
        self.work.peak_us.composition = self.work.peak_us.composition.max(elapsed_us(clock));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_server::bots::living_world::tests::cold_progress_bot;
    fn hunters(n: i64) -> LivingWorld {
        let mut l = LivingWorld::default();
        l.initialized = true;
        l.last_tick_ms = 1_000;
        for i in 1..=n {
            let mut b = cold_progress_bot(30, 30., 500., 30.);
            b.id = i;
            l.add_bot(b);
        }
        l
    }
    #[test]
    fn slicing_does_not_partition_the_pool_and_commits_only_once() {
        let w = LoadedWorldData::minimal_builtin();
        let mut once = hunters(23);
        let mut staged = hunters(23);
        once.form_hunts(9, Some(&w));
        staged.start_admission(&w, 9, 1000);
        for batch in 1..=5 {
            assert!(!staged.admit_hunters(&w, 9, 4));
            assert!(staged.parties.is_empty());
            assert_eq!(staged.work.party_recruit_checks, batch * 4);
        }
        assert!(staged.admit_hunters(&w, 9, 4));
        assert_eq!(staged.work.party_recruit_checks, 23);
        assert_eq!(staged.work.party_recruit_slices, 6);
        assert!(!staged.admitting());
        assert_eq!(staged.parties.len(), 3);
        for (a, b) in once.parties.iter().zip(&staged.parties) {
            assert_eq!(a.members, b.members);
        }
    }
    #[test]
    fn two_pass_admission_loses_a_changed_wallet_fight_hot_promotion_or_booking() {
        let w = LoadedWorldData::minimal_builtin();
        let mut l = hunters(9);
        l.start_admission(&w, 9, 1000);
        assert!(!l.admit_hunters(&w, 9, 6));
        l.bots[0].adena += 1;
        l.bots[1].kill_progress = 0.5;
        l.bots[2].phase = "hot".into();
        l.bots[3].activity = "shopping".into();
        l.bots[4].last_resolved_ms += 1000;
        l.bots[5].class_id += 1;
        assert!(l.admit_hunters(&w, 9, 6));
        assert_eq!(l.work.party_recruit_changed, 3);
        assert_eq!(l.parties.len(), 1);
        assert_eq!(l.parties[0].members.len(), 3);
        assert!(l.parties[0].members.iter().all(|&id| id > 6));
        assert!(l.bots[..6].iter().all(|b| b.party_id.is_none()));
    }
}
