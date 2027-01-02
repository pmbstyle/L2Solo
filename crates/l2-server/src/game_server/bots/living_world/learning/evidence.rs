//! Decision reads are infrequent. Only matching recent observations can
//! replace the fallback table. A new class, gear or group starts a new row.
use super::*;

impl BotState {
    fn samples(&self) -> Option<(&Journal, &str)> {
        let journal = self.learning.as_deref()?;
        let c = journal.context.as_ref().filter(|c| c.matches(self))?;
        let mode = usize::from(self.party_id.is_some());
        Some((journal, &c.keys[mode]))
    }

    pub(in crate::game_server::bots) fn measured_income(
        &self,
        now: i64,
    ) -> Option<rules::BestIncomeOut> {
        let (journal, key) = self.samples()?;
        let share = rules::on_spot_share(journal.clock.on_spot, journal.clock.total);
        let indices = rules::sampled_rows_indices(&journal.rows, key, now as f64);
        rules::best_income_of(
            indices.into_iter().map(|i| &journal.rows[i as usize]),
            share,
        )
        .filter(|r| r.per_hour > 0. && r.per_hour.is_finite())
    }

    pub(in crate::game_server::bots) fn preferences(&self, now: i64) -> Vec<(String, f64)> {
        self.samples()
            .map(|(j, key)| rules::efficiency_scores(&j.rows, key, now as f64))
            .unwrap_or_default()
    }

    pub(in crate::game_server::bots::living_world) fn solo_samples(
        &self,
        now: i64,
    ) -> Vec<(&str, l2_bot_economy_core::spot_economics::Sample)> {
        let Some((journal, key)) = self.samples().filter(|_| self.party_id.is_none()) else {
            return Vec::new();
        };
        rules::sampled_rows_indices(&journal.rows, key, now as f64)
            .into_iter()
            .map(|i| {
                let r = &journal.rows[i as usize];
                (
                    r.spot_id.as_str(),
                    l2_bot_economy_core::spot_economics::Sample {
                        ms: r.cycle_ms,
                        exp: r.exp,
                        adena: r.adena,
                        loot: r.loot,
                        costs: r.costs,
                        kills: r.kills,
                    },
                )
            })
            .collect()
    }

    /// A player-named destination has no promised income. Only a solo
    /// rest can judge a held answer, and only once over the entire stay.
    pub(in crate::game_server::bots::living_world) fn judge_stay(&mut self, now: i64) -> bool {
        if self.party_id.is_some()
            || self.dead
            || self.phase != "cold"
            || self.clan_duty()
            || self.observing_raid.is_some()
        {
            return false;
        }
        let Some(held) = self.extra_stats.get("earning") else {
            return false;
        };
        if held["command"] == true {
            return false;
        }
        let Some(stay) = self.learning.as_mut().and_then(|j| j.stay.as_mut()) else {
            return false;
        };
        if stay.spot_id.as_deref() != Some(&self.spot_id)
            || !rules::disappoints(
                true,
                stay.judged,
                stay.kills,
                stay.ms,
                stay.net,
                stay.spot_id.as_deref(),
                held["spotId"].as_str(),
                held["expected"].as_f64().unwrap_or(0.),
            )
        {
            return false;
        }
        stay.judged = true;
        self.extra_stats
            .insert("nativeReconsider".into(), json!(true));
        let wake = now.saturating_add(500);
        self.next_review_ms = if self.next_review_ms <= 0 {
            wake
        } else {
            self.next_review_ms.min(wake)
        };
        true
    }
}

// A different roster, kit, progression rate or level invalidates the
// comparison. Persisted observations have the same signature on restart.
impl BotState {
    pub(in crate::game_server::bots::living_world) fn party_evidence(
        &self,
        now: i64,
        roster: &[i64],
        cap: i32,
        next: Option<f64>,
    ) -> Option<String> {
        use l2_bot_party_core::pop_planning_ext as cmp;
        let j = self.learning.as_deref()?;
        let c = j.context.as_ref().filter(|c| c.matches(self))?;
        let live = j.rows.first()?;
        if live.signature != c.keys[1]
            || live.spot_id != self.spot_id
            || !self.party_sample_ready()
            || live.at > now as f64
            || now as f64 - live.at >= rules::MAX_AGE_MS
            || !(live.cycle_ms > 0.)
        {
            return None;
        }
        let mut sorted = roster.iter().copied().collect::<Vec<_>>();
        sorted.sort_unstable();
        if !live
            .party_roster
            .as_deref()?
            .split(',')
            .map(|v| v.parse::<i64>().ok())
            .eq(sorted.into_iter().map(Some))
        {
            return None;
        }
        let remaining =
            cmp::progress_remaining_exp(self.level.into(), cap.into(), next, self.exp as f64);
        let best = rules::sampled_rows_indices(&j.rows, &c.keys[0], now as f64)
            .into_iter()
            .map(|i| &j.rows[i as usize])
            .filter(|r| r.party_roster.is_none() && r.exp > 0. && r.kills > 0.)
            .max_by(|a, b| {
                let pace = |r: &EffRowIn| {
                    if remaining > 0. {
                        r.exp / r.cycle_ms
                    } else {
                        (r.adena + r.loot - r.costs) / r.cycle_ms
                    }
                };
                pace(a).total_cmp(&pace(b))
            })?;
        let route = |r: &EffRowIn| {
            let per_hour = 3_600_000. / r.cycle_ms;
            cmp::ProgressEvalRoute {
                exp: r.exp * per_hour,
                income: (r.adena + r.loot - r.costs) * per_hour,
                risk_hours: 0.,
                travel_hours: 0.,
                spot_id: None,
                buff_price: 0.,
            }
        };
        let answer = cmp::progress_evaluate(&cmp::ProgressEvalInput {
            solo: Some(route(best)),
            party: Some(route(live)),
            remaining,
            lean: cmp::progress_lean(self.persona.map_or(0.5, |p| p.traits.sociability)),
            cash: None,
            spendable: self.adena as f64,
            fee: 0.,
            reward_fee: 0.,
            solo_item_hours: None,
            party_item_hours: None,
            delivery_hours: None,
            assembly_hours: 0.,
        });
        matches!(answer.reason.as_str(), "solo_sooner" | "party_at_loss")
            .then(|| best.spot_id.clone())
    }

    pub(in crate::game_server::bots::living_world) fn party_sample_ready(&self) -> bool {
        self.learning
            .as_deref()
            .and_then(|j| j.rows.first())
            .is_some_and(|r| r.party_roster.is_some() && r.samples >= 3.)
    }
}
