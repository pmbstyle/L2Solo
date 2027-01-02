//! One held rebuff decision. Coverage is cached when the effect book
//! changes, so the field scan does not walk skills or effect lists.
use super::*;
use l2_bot_ai_core::combat_policy::rebuff_decide;

#[derive(Clone, Copy)]
pub(in crate::game_server::bots) enum Source {
    Guide,
    Hall,
    Provider(i64),
    Miss,
}

impl BotState {
    pub(in crate::game_server::bots::living_world) fn check_coverage(
        &mut self,
        t: &mut Trace,
        now: i64,
    ) {
        if self.dead || self.party_id.is_some() || self.activity == "party_companion" {
            self.decisions.buffed = None;
            return;
        }
        if !matches!(self.activity.as_str(), "hunting" | "resting" | "traveling") {
            return;
        }
        let buffed = self.buffs.covered(now.max(0) as u64);
        if self.decisions.buffed.replace(buffed) != Some(false) && !buffed {
            self.signal(t, Event::BuffsExpired, now);
        }
    }
    pub(in crate::game_server::bots) fn rest_event(&mut self, t: &mut Trace, now: i64) {
        self.check_coverage(t, now);
        self.hear_stop(t, Place::Rest, now);
    }
    pub(in crate::game_server::bots) fn can_renew(&self, now: u64) -> bool {
        let m = &self.decisions.mind;
        self.buffs.wants_rebuff(now) && (m.woken & REBUFF != 0 || m.waiting & planes(REBUFF) == 0)
    }
    pub(in crate::game_server::bots) fn chose_rebuff(
        &mut self,
        t: &mut Trace,
        source: Source,
        at: i64,
    ) {
        let provider = match source {
            Source::Provider(id) => Some(id),
            _ => None,
        };
        let answer = rebuff_decide(
            self.party_id.is_some(),
            matches!(source, Source::Guide),
            matches!(source, Source::Hall),
            provider.is_some(),
            provider.is_some() && self.phase != "hot",
            provider.unwrap_or_default() as f64,
        );
        self.decided(t, REBUFF, "rebuff", |_| json!({"answer":answer.via}));
        self.extra_stats.insert("rebuff".into(),json!({"via":answer.via,"providerId":answer.provider_id.map(|n|n as i64),"at":at,"done":true}));
    }
}
