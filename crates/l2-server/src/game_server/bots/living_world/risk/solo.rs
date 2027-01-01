use super::*;
use rule::{
    HuntSampleIn, HuntStateIn, RecordRecoveryOut, RecordResolveOutcome, RecoveryState,
    SpotRiskState,
};

impl Tracker {
    // Counters cover every completed PvE fight. Neither party kills nor
    // a kill en route may poison the solo window at the planned field.
    pub(super) fn record(
        &mut self,
        sample: HuntSampleIn,
        total_deaths: u64,
        exp: i64,
        last_exp: f64,
        cold: bool,
    ) -> bool {
        let mut blocked = false;
        if sample.fights > 0. && sample.spot_id.is_some() {
            let m = self.solo.get_or_insert_with(Default::default);
            let recovery = m.hunting_recovery.as_ref();
            let input = HuntStateIn {
                stats_fights_won: self.won as f64,
                step_count_raw: self.step as f64,
                backoffs: m.entries(),
                recovery_state: RecoveryState {
                    in_party: false,
                    exp: exp as f64,
                    exp_before_death: last_exp,
                    has_hunting_recovery: recovery.is_some(),
                    existing_level_penalty: recovery.map_or(0., |r| r.level_penalty),
                    existing_clean_wins: recovery.map_or(0., |r| r.clean_wins),
                    existing_resume_exp: recovery.map_or(0., |r| r.resume_exp),
                    risk_state: SpotRiskState {
                        spot_id: sample.spot_id.clone(),
                        stats_deaths: total_deaths as f64,
                        stats_fights_resolved: self.resolved as f64,
                        spot_risk: m.spot_risk.take(),
                    },
                },
            };
            let result = rule::record_hunt(&input, &sample);
            m.spot_risk = match result.spot_risk {
                RecordResolveOutcome::Updated(w) => Some(w),
                RecordResolveOutcome::Frozen => input.recovery_state.risk_state.spot_risk,
            };
            match result.recovery {
                RecordRecoveryOut::Null => m.hunting_recovery = None,
                RecordRecoveryOut::Existing => {}
                RecordRecoveryOut::UpdateExisting(r) | RecordRecoveryOut::Replace(r) => {
                    m.hunting_recovery = Some(r)
                }
            }
            if let (Some(p), Some(next)) = (result.new_backoff_pressure, result.backoff_update) {
                m.apply(p, next);
                blocked = true;
            }
        }
        self.resolved = self.resolved.saturating_add(sample.fights as u64);
        self.won = self.won.saturating_add(sample.wins as u64);
        self.evacuating = false;
        self.step = self.step.saturating_add(u64::from(cold));
        blocked
    }
}

impl BotState {
    fn standing_at_field(&self) -> bool {
        let at = (self.loc_x, self.loc_y, self.loc_z);
        let goal = (self.spot_x, self.spot_y, self.spot_z);
        HuntingSpots::same_cell(at, goal)
            || (f64::from(at.0) - f64::from(goal.0)).hypot(f64::from(at.1) - f64::from(goal.1))
                <= 1000.
    }

    fn fight_outcome(
        &mut self,
        wins: u64,
        death: bool,
        abandoned: bool,
        after: i64,
        prior: i64,
        now: i64,
        cold: bool,
    ) -> bool {
        let fights = wins.saturating_add(u64::from(death || abandoned));
        let solo = fights > 0
            && self.party_id.is_none()
            && self.activity == "hunting"
            && self.observing_raid.is_none()
            && !self.spot_id.is_empty()
            && (cold || self.standing_at_field());
        let last_exp = self
            .extra_stats
            .get("deathExperience")
            .and_then(|r| r.get("expBeforeDeath")?.as_f64())
            .unwrap_or(0.);
        self.risk.record(
            HuntSampleIn {
                spot_id: solo.then(|| self.spot_id.clone()),
                timestamp: now as f64,
                fights: fights as f64,
                wins: wins as f64,
                deaths: if death { 1. } else { 0. },
                exp: after as f64,
                exp_before_death_or_state_exp: prior as f64,
                item_hunt: solo && self.extra_stats.contains_key("nativeOrderItem"),
            },
            self.deaths,
            self.exp,
            last_exp,
            cold,
        )
    }

    pub(in crate::game_server::bots::living_world) fn cold_outcome(
        &mut self,
        d: &BotDelta,
        now: i64,
    ) -> bool {
        // A slice that ends in the middle of an attack is not a failed hunt.
        let prior = if d.fight.died {
            d.exp.saturating_add(d.fight.exp_lost)
        } else {
            self.exp
        };
        self.fight_outcome(
            d.kills,
            d.fight.died,
            d.fight.retreated,
            d.exp,
            prior,
            now,
            true,
        )
    }

    pub(in crate::game_server::bots) fn near_outcome(
        &mut self,
        won: bool,
        after: i64,
        now: i64,
    ) -> bool {
        self.fight_outcome(u64::from(won), !won, false, after, self.exp, now, false)
    }
}
