//! Observations belong to a solo hunter or to one exact hunting roster.
//! A worker reports the result, the world thread advances the holder's
//! clock. Mark lifetimes use logical steps even across a restart.
use super::*;
use l2_bot_policy_core::spot_risk as rule;
use rule::{BackoffEntryIn, HuntingRecovery, SpotMarkIn, SpotPressure, SpotRiskWindow};
use serde::{Deserialize, Serialize};

mod party;
mod solo;
#[cfg(test)]
mod tests;
mod wire;

#[derive(Clone, Debug, Default)]
pub(in crate::game_server::bots) struct Tracker {
    pub(in crate::game_server::bots::living_world) step: u64,
    // Holds start over when the worker restarts. Never persist a listener's
    // sequence or compare it with records from a different world.
    pub(in crate::game_server::bots::living_world) heard: u64,
    pub(in crate::game_server::bots::living_world) evacuating: bool,
    resolved: u64,
    won: u64,
    solo: Option<Box<Memory>>,
    team: Option<Box<Party>>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Memory {
    spot_risk: Option<SpotRiskWindow>,
    spot_backoffs: Vec<Block>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    spot_marks: Vec<SpotMarkIn>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hunting_recovery: Option<HuntingRecovery>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Party {
    party_id: String,
    roster_key: String,
    rounds: u64,
    #[serde(flatten)]
    memory: Memory,
    // Keep this ordered list for comparisons in the world loop. The JS
    // checkpoint uses a comma-separated key only when the roster changes.
    #[serde(skip)]
    members: Vec<i64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Block {
    spot_id: String,
    reason: String,
    attempts: f64,
    started_at: f64,
    until_step: f64,
    deaths: f64,
    fights: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    wins: Option<f64>,
    death_rate: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    win_rate: Option<f64>,
}

impl Memory {
    fn excluded(&self, spot: &str, step: u64) -> bool {
        self.spot_backoffs
            .iter()
            .any(|b| b.spot_id == spot && rule::mark_active(b.until_step, step as f64))
            || self.spot_marks.iter().any(|m| m.raw_spot_id == spot)
    }

    /// One JS field can contain several species and several saved arrival
    /// points. Avoid the whole field without copying every spawn into a mark.
    fn excludes_room(&self, map: &HuntingSpots, spots: &[BotSpot], dest: &BotSpot, step: u64) -> bool {
        let covers = |key: &str| {
            key == dest.key || (dest.habitat.field != 0 && map.saved(spots, key)
                .is_some_and(|s| s.habitat.field == dest.habitat.field))
        };
        self.spot_backoffs.iter().any(|b|
            rule::mark_active(b.until_step, step as f64) && covers(&b.spot_id))
            || self.spot_marks.iter().any(|m| covers(&m.raw_spot_id))
    }

    fn entries(&self) -> Vec<BackoffEntryIn> {
        self.spot_backoffs
            .iter()
            .map(|b| BackoffEntryIn {
                spot_id: Some(b.spot_id.clone()),
                until_step: b.until_step,
                attempts: b.attempts,
                started_at: b.started_at,
            })
            .collect()
    }

    fn apply(&mut self, pressure: SpotPressure, change: rule::WithBackoffOut) {
        let b = Block {
            spot_id: change.next_spot_id,
            reason: change.next_reason,
            attempts: change.next_attempts,
            started_at: change.next_started_at,
            until_step: change.next_until_step,
            deaths: pressure.deaths,
            fights: pressure.fights,
            wins: pressure.wins,
            death_rate: pressure.death_rate,
            win_rate: pressure.win_rate,
        };
        let mut old = std::mem::take(&mut self.spot_backoffs);
        let mut new = Some(b);
        self.spot_backoffs = change
            .ordered
            .into_iter()
            .filter_map(|r| {
                if r.is_new {
                    new.take()
                } else {
                    old.get_mut(r.orig_idx as usize).map(std::mem::take)
                }
            })
            .collect();
    }

    fn mark(&mut self, spot: &str, reason: &str) {
        let update = rule::with_spot_mark(&self.spot_marks, Some(spot), reason);
        let mut old = std::mem::take(&mut self.spot_marks);
        self.spot_marks = update
            .kept_indices
            .into_iter()
            .filter_map(|i| old.get_mut(i as usize).map(std::mem::take))
            .collect();
        if let Some(m) = update.appended {
            self.spot_marks.push(SpotMarkIn {
                raw_spot_id: m.spot_id,
                reason: m.reason,
            });
        }
    }

    fn forget(&mut self, event: &str) {
        if !self.spot_marks.is_empty()
            && let Some(kept) = rule::forget_indices(&self.spot_marks, event)
        {
            let mut i = 0;
            self.spot_marks.retain(|_| {
                let keep = kept.contains(&i);
                i += 1;
                keep
            });
        }
    }
}

impl Tracker {
    pub(in crate::game_server::bots) fn forget(&mut self, event: &str) {
        if let Some(m) = &mut self.solo {
            m.forget(event);
        }
        if event == "party_left" {
            self.team = None;
        }
    }
    pub(in crate::game_server::bots) fn avoids(&self, spot: &str) -> bool {
        self.solo
            .as_ref()
            .is_some_and(|m| m.excluded(spot, self.step))
    }
    pub(in crate::game_server::bots) fn target(&self, level: i32) -> i32 {
        let penalty = self
            .solo
            .as_ref()
            .and_then(|m| m.hunting_recovery.as_ref())
            .map_or(0, |r| (r.level_penalty as i32).clamp(0, 6));
        (level - penalty).max(1)
    }
    pub(in crate::game_server::bots) fn permits(
        &self, map: &HuntingSpots, spots: &[BotSpot], level: i32, s: &BotSpot,
    ) -> bool {
        let safe = self.target(level);
        (safe == level || s.npc_level <= f64::from(safe))
            && !self.solo.as_ref().is_some_and(|m| m.excludes_room(map, spots, s, self.step))
    }

    pub(in crate::game_server::bots::living_world) fn facts(&self, party:bool) -> situations::Facts {
        let solo=self.solo.as_deref();
        let risk=solo.and_then(|m|m.spot_risk.as_ref());
        let recovery=solo.and_then(|m|m.hunting_recovery.as_ref());
        situations::Facts {
            kills: self.won,
            risk_deaths:risk.map_or(0, |r| r.window_deaths as u64),
            recovery: if party {0} else { recovery.map_or(0, |r|r.level_penalty as u8) },
            ..Default::default()
        }
    }
    pub(super) fn danger(&self, spot: &str) -> Option<f64> {
        let m = self.solo.as_ref()?.spot_risk.as_ref()?;
        (m.spot_id.as_deref() == Some(spot) && m.window_fights > 0.)
            .then(|| m.window_deaths / m.window_fights)
    }
}

impl BotState {
    /// HuntingState.failWalkRelocation. Only a negative answer to this
    /// destination's last walk is a route failure. The caller matched both
    /// the navigation epoch and the final goal and checked loaded regions.
    pub(super) fn unreachable_field(&mut self, goal: (i32, i32, i32), now: i64) -> bool {
        if self.phase != "hot" || self.activity != "traveling" || self.dead ||
            self.party_id.is_some() || self.clan_duty() || self.on_ambition()
            || self.observing_raid.is_some() || self.spot_id.is_empty()
            || self.mob_id == 0 || goal != (self.spot_x,self.spot_y,self.spot_z)
            || !self.errand.as_ref().is_some_and(|e| e.final_field_walk(goal)) {
            return false;
        }
        self.risk.solo.get_or_insert_with(Default::default).mark(&self.spot_id,"spot_unreachable");
        self.errand=None;
        self.risk.evacuating=false;
        self.extra_stats.insert("nativeReconsider".into(), json!(true));
        self.geo_snap_epoch=self.geo_snap_epoch.wrapping_add(1);
        "hunting".clone_into(&mut self.activity);
        self.activity_started_ms=now;
        stop_bot_movement(self,now);
        reset_bot_resolve_window(self,now);
        true
    }
}
