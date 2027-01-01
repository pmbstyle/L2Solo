//! PeopleKnowledge: count encounters, not repeated damage ticks. Persist
//! the last episode and points with the bot; the in-session set is bounded.
use super::*;
use l2_bot_economy_core::decision_sections::learned_error;
use l2_bot_travel_core::{
    persona_pk::understanding,
    spot_contest::{PersonaTraits, RollPart, tendency_roll},
};

impl BotState {
    pub(in crate::game_server::bots) fn pvp_traits(&self) -> PersonaTraits {
        conflicts::traits_for(self)
    }

    pub(in crate::game_server::bots::living_world) fn learn_episode(&mut self, key: &str) -> bool {
        if self
            .extra_stats
            .get("peopleEpisode")
            .and_then(Value::as_str)
            == Some(key)
        {
            return false;
        }
        let points = self
            .extra_stats
            .get("peoplePoints")
            .and_then(Value::as_u64)
            .unwrap_or_default();
        self.extra_stats.insert("peopleEpisode".into(), json!(key));
        self.extra_stats
            .insert("peoplePoints".into(), json!(points.saturating_add(1)));
        true
    }
}

impl LivingWorld {
    pub(in crate::game_server) fn study_player(&mut self, id: i64, other: i64, at: i64) {
        if other <= 0 || id == other || at < 0 {
            return;
        }
        let Some(&i) = self.by_id.get(&id) else {
            return;
        };
        let b = &mut self.bots[i];
        let minute = at / 60_000;
        let recent = &mut b.relations.get_or_insert_with(Default::default).people;
        if recent.contains(&(other, minute)) {
            return;
        }
        if recent.len() == 32 {
            recent.pop_front();
        }
        recent.push_back((other, minute));
        let key = format!("hot:{}:{}:{}", id.min(other), id.max(other), minute);
        if b.learn_episode(&key) {
            self.link_snapshot(id);
        }
    }

    pub(super) fn people_error(&self, b: &BotState, enabled: bool) -> f64 {
        if !enabled {
            return 0.;
        }
        let skill = b
            .persona
            .map(|p| {
                understanding(
                    p.drive,
                    p.traits.caution,
                    p.inclinations.speculation,
                    b.id as f64,
                )
            })
            .or_else(|| {
                b.extra_stats
                    .get("persona")
                    .and_then(|p| p.get("understanding"))
                    .and_then(Value::as_f64)
            })
            .unwrap_or(0.5)
            .clamp(0., 1.);
        let points = b
            .extra_stats
            .get("peoplePoints")
            .and_then(Value::as_f64)
            .unwrap_or_default();
        let base = 0.5 * (1. - skill);
        self.earning_index
            .half_life(b.level)
            .and_then(|life| learned_error(base, 0.02, points, life).ok())
            .unwrap_or(base.max(0.02))
    }

    pub(in crate::game_server::bots) fn estimate_rival(
        &self,
        b: &BotState,
        seen: f64,
        now: u64,
        enabled: bool,
    ) -> Option<f64> {
        // PeopleKnowledge passes the whole defense key as one array.
        self.estimate_with(b, seen, enabled, || format!("defense,{},{}", b.id, now))
    }

    pub(in crate::game_server::bots) fn estimate_with(
        &self,
        b: &BotState,
        seen: f64,
        enabled: bool,
        key: impl FnOnce() -> String,
    ) -> Option<f64> {
        if b.persona.is_none() && !b.extra_stats.contains_key("persona") {
            return None;
        }
        let err = self.people_error(b, enabled);
        if err <= 0. {
            return None;
        }
        let key = key();
        let roll = tendency_roll(&[
            RollPart::Str("people_estimate"),
            RollPart::Num(b.id as f64),
            RollPart::Str(&key),
        ]);
        Some(seen * (1. + (2. * roll - 1.) * err))
    }
}
