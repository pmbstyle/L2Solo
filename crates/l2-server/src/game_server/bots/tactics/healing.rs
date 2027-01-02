//! JS SoloSelfHeal, shared by both fight clocks. Candidates come from the
//! actor's trained kit. No temporary collection or skill-tree lookup per turn.
use super::{Restore, Tactics};
use crate::game_server::bots::profile::Profile;
use l2_bot_ai_core::combat_policy::REST_SOLO_MP;
use l2_bot_party_core::support_revival::{
    SoloSelfHealCandidate, solo_self_heal_amount, solo_self_heal_pace,
    solo_self_heal_pick_between_fights_from, solo_self_heal_pick_in_fight_from,
};
use serde::{Deserialize, Serialize};

impl Tactics {
    pub fn sits_for_mana(&self, party: bool) -> bool {
        if party {
            self.party_mana
        } else {
            self.rest_mana || self.self_heal
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub(in crate::game_server::bots) struct Pace {
    pub at: i64,
    hp: f64,
    mob: f64,
    pub healed: f64,
}
impl Pace {
    pub fn new(at: i64, hp: f64, mob: f64) -> Self {
        Self {
            at,
            hp,
            mob,
            healed: 0.,
        }
    }
}

impl Restore {
    pub fn permitted(&self, hp: f64, max: f64) -> bool {
        self.limit.is_none_or(|v| hp / max.max(1.) * 100. <= v)
    }

    fn estimate(&self, cap: f64, gain: f64, periodic: bool) -> f64 {
        let kind = if self.percent {
            "healPercent"
        } else if self.fixed {
            "healStatic"
        } else if self.periodic_only {
            "hot"
        } else if self.ticks > 0 {
            "healHot"
        } else {
            "heal"
        };
        solo_self_heal_amount(
            Some(kind),
            cap,
            self.power,
            gain,
            periodic,
            self.pulse_total,
            1.,
        )
    }
}

pub(in crate::game_server::bots) struct Patient<'a> {
    pub profile: &'a Profile,
    pub hp: f64,
    pub max_hp: f64,
    pub mp: f64,
    pub max_mp: f64,
}

impl Patient<'_> {
    fn candidates<'a>(
        &'a self,
        between: bool,
        mut cooldown: impl FnMut(&Restore) -> Option<i64> + 'a,
    ) -> impl Iterator<Item = (usize, SoloSelfHealCandidate)> + 'a {
        self.profile
            .tactics
            .restores
            .iter()
            .enumerate()
            .filter_map(move |(i, h)| {
                if !h.solo
                    || h.hp_cost >= self.hp
                    || h.cost > self.mp
                    || (!between && h.periodic_only)
                {
                    return None;
                }
                let delay = cooldown(h)?;
                Some((
                    i,
                    SoloSelfHealCandidate {
                        amount: h.estimate(self.max_hp, self.profile.gain_hp, between),
                        limit: h.limit,
                        cast_ms: h.ms as f64,
                        mp: h.cost,
                        can_use: delay <= 0,
                        ready_in_ms: delay.max(0) as f64,
                    },
                ))
            })
    }

    pub fn fight(
        &self,
        start: Pace,
        at: i64,
        mob: f64,
        cooldown: impl FnMut(&Restore) -> Option<i64>,
    ) -> Option<Restore> {
        let pace = solo_self_heal_pace(
            start.at as f64,
            start.hp,
            start.mob,
            start.healed,
            at as f64,
            self.hp,
            mob,
        );
        let i = solo_self_heal_pick_in_fight_from(
            self.hp,
            self.max_hp,
            self.mp,
            mob,
            pace.dealt_per_ms,
            pace.taken_per_ms,
            false,
            self.candidates(false, cooldown),
        )?;
        Some(self.profile.tactics.restores[i])
    }

    pub fn between(
        &self,
        wait: bool,
        cooldown: impl FnMut(&Restore) -> Option<i64>,
    ) -> Option<(Restore, i64)> {
        let t = &self.profile.tactics;
        let sits = t.sits_for_mana(false);
        let seated = l2_stat_core::regen_state_multiplier(true, false) / 1000.;
        let mp_rate = self.profile.mp_regen * seated;
        let price = if sits && mp_rate > 0. {
            (1. - self.mp / self.max_mp.max(1.)).clamp(0., 1.) / mp_rate
        } else {
            0.
        };
        let pick = solo_self_heal_pick_between_fights_from(
            self.hp,
            self.max_hp,
            self.mp,
            self.max_mp,
            self.profile.hp_regen * seated,
            price,
            REST_SOLO_MP,
            sits,
            wait,
            false,
            self.candidates(true, cooldown),
        )?;
        Some((t.restores[pick.index], pick.wait_ms as i64))
    }
}
