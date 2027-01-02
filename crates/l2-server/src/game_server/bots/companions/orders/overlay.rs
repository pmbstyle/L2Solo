//! JS HotBotPolicyOverlay. These are temporary additions to the live
//! leader's orders, never entries in a party preset or a bot checkpoint.
use super::{Orders, Pull};
use l2_bot_party_core::hot_tactics_pvp as js;
use l2_matchup_core::skill_selector as skills;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug)]
pub(super) struct PullOrder {
    pub source: i64,
    pub mode: Pull,
    until: i64,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::game_server::bots) struct Overlay {
    pub until: i64,
    pub stance: i32,
    pub priorities: Vec<(u32, f64)>,
    pub excluded: Vec<String>,
}
impl Overlay {
    pub fn active(&self) -> bool {
        self.stance != skills::STANCE_BALANCED || !self.priorities.is_empty()
    }
    pub fn weight(&mut self, id: u32, weight: f64) -> bool {
        if id == 0 || !weight.is_finite() || weight.abs() > js::OVERLAY_MAX_SKILL_WEIGHT {
            return false;
        }
        let mut raw = self
            .priorities
            .iter()
            .filter(|(s, _)| *s != id)
            .map(|&(s, n)| js::OverlayPriorityRaw {
                skill_id: s.into(),
                weight: n,
            })
            .collect::<Vec<_>>();
        raw.push(js::OverlayPriorityRaw {
            skill_id: id.into(),
            weight,
        });
        self.priorities = js::overlay_normalize_priorities(&raw)
            .into_iter()
            .filter_map(|v| Some((v.skill_id.parse().ok()?, v.weight)))
            .collect();
        weight == 0. || self.priorities.iter().any(|(s, _)| *s == id)
    }
    pub fn exclude(&mut self, effect: &str, deny: bool) -> bool {
        let name = effect
            .trim()
            .to_ascii_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("_");
        if name.is_empty() {
            return false;
        }
        self.excluded.retain(|s| s != &name);
        if deny {
            if self.excluded.len() >= js::OVERLAY_MAX_BUFF_POLICIES {
                return false;
            }
            self.excluded.push(name);
        }
        true
    }
    pub fn adjustment(
        &self,
        role: &str,
        id: u32,
        power: f64,
        range: f64,
        cost: f64,
        max_mp: f64,
    ) -> i32 {
        let priority = self
            .priorities
            .iter()
            .find(|(k, _)| *k == id)
            .map_or(0., |(_, v)| *v);
        skills::calc_policy_adjustment(
            power,
            range,
            cost,
            max_mp,
            priority,
            self.stance,
            l2_bot_travel_core::spot_index_ground::reserve_ratio(Some(role)),
        )
    }
    pub fn stance_name(&self) -> &'static str {
        js::OVERLAY_STANCES
            .get(self.stance as usize)
            .copied()
            .unwrap_or("balanced")
    }
}
impl Orders {
    pub(in crate::game_server::bots) fn overlay(&self, id: i64) -> Option<&Overlay> {
        self.by_actor.get(&id)?.policy.as_deref()
    }
    pub(in crate::game_server::bots) fn expire_policies(&mut self, now: i64) {
        if self.next_expiry.is_none_or(|next| now < next) {
            return;
        }
        self.next_expiry = None;
        for row in self.by_actor.values_mut() {
            if row.policy.as_deref().is_some_and(|o| o.until <= now) {
                row.policy = None
            }
            if row.chat_pull.is_some_and(|p| p.until <= now) {
                row.chat_pull = None
            }
            for at in [
                row.policy.as_deref().map(|o| o.until),
                row.chat_pull.map(|p| p.until),
            ]
            .into_iter()
            .flatten()
            {
                self.next_expiry = Some(self.next_expiry.map_or(at, |v| v.min(at)));
            }
        }
    }
    pub(in crate::game_server::bots) fn clear_policy(&mut self, id: i64) {
        if let Some(s) = self.by_actor.get_mut(&id) {
            s.policy = None;
        }
        if self.next_expiry.is_some() {
            for s in self.by_actor.values_mut() {
                if s.chat_pull.is_some_and(|o| o.source == id) {
                    s.chat_pull = None
                }
            }
        }
    }
    pub(in crate::game_server::bots::companions) fn policy_for(
        &self,
        id: i64,
        owner: i64,
        now: i64,
        ttl: Option<f64>,
    ) -> Overlay {
        let active = self
            .by_actor
            .get(&id)
            .filter(|s| s.leader == owner)
            .and_then(|s| s.policy.as_deref())
            .filter(|o| now < o.until);
        let ms = ttl.unwrap_or_else(|| {
            active.map_or(js::OVERLAY_DEFAULT_TTL_MS, |o| (o.until - now) as f64)
        });
        let mut next = active.cloned().unwrap_or_default();
        next.until = now.saturating_add(js::overlay_ttl(ms) as i64);
        next
    }
    pub(in crate::game_server::bots::companions) fn set_policy(
        &mut self,
        id: i64,
        owner: i64,
        roster: &[i64],
        overlay: Overlay,
        pull: Option<Pull>,
    ) {
        let until = overlay.until;
        self.next_expiry = Some(self.next_expiry.map_or(until, |v| v.min(until)));
        self.get(id, owner).policy = Some(Box::new(overlay));
        for &member in roster {
            let row = self.get(member, owner);
            if let Some(mode) = pull {
                row.chat_pull = Some(PullOrder {
                    source: id,
                    mode,
                    until,
                });
            } else if let Some(p) = row.chat_pull.as_mut().filter(|p| p.source == id) {
                p.until = until;
            }
        }
    }
}
