//! BotCombatUtility.select. A hunt pays for MP in time spent resting.
//! Raid, PvP and explicit leader preferences use the unpriced ordering.
//! Iterate the compiled book once, with no sorted list or skill data lookups.
use super::{Aim, Attack, BotState, Tactics};
use crate::game_server::{bots::profile::Profile, damage_modifiers::target_hit_modifier};
use l2_bot_travel_core::spot_index_ground as class;
use l2_hot_combat_core::c4_calc_melee_damage;
use l2_matchup_core::skill_selector as js;

#[derive(Clone, Copy)]
struct Price {
    attack_rate: f64,
    rest_ms: f64,
    p_atk: f64,
    p_def: f64,
    m_def: f64,
    hp: f64,
}
impl Price {
    fn for_hunt(
        t: &Tactics,
        p: &Profile,
        aim: &Aim<'_>,
        p_atk: f64,
        party: bool,
        ratio: f64,
    ) -> Option<Self> {
        if aim.pvp || aim.raid || aim.policy.is_some_and(|x| x.active()) {
            return None;
        }
        let (hp, p_def, m_def) = aim.opponent?;
        if !(hp > 0. && p_atk > 0. && p_def > 0. && m_def > 0.) {
            return None;
        }
        let attack_rate = if t.caster {
            0.
        } else {
            let damage =
                c4_calc_melee_damage(p_atk, 0., p_def, false, false, 0., 1., 0., 0.5).round();
            hp.min(damage) / p.swing_ms.max(1) as f64
        };
        let sits = t.sits_for_mana(party);
        let seated = p.mp_regen * l2_stat_core::regen_state_multiplier(true, false);
        let rest_ms = if sits && seated > 0. {
            (1. - ratio).clamp(0., 1.) * 1000. / seated
        } else {
            0.
        };
        Some(Self {
            attack_rate,
            rest_ms,
            p_atk,
            p_def,
            m_def,
            hp,
        })
    }

    fn rate(
        &self,
        a: &Attack,
        p: &Profile,
        power: f64,
        modifier: f64,
        cost: f64,
        extra: f64,
    ) -> f64 {
        js::calc_mana_price_rate(
            a.skill.magic,
            a.conditions.blow.is_some(),
            false,
            a.skill.base_hit_time,
            power,
            modifier,
            cost,
            extra,
            self.p_atk,
            self.p_def,
            p.stats.m_atk,
            self.m_def,
            self.hp,
            p.atk_spd.into(),
            p.cast_spd.into(),
            1.,
            self.rest_ms,
        )
    }
}

#[derive(Clone, Copy)]
struct Pick<'a> {
    attack: &'a Attack,
    approach: f64,
    rate: f64,
    score: f64,
}
impl Pick<'_> {
    fn beats(&self, other: Self) -> bool {
        self.approach < other.approach
            || (self.approach == other.approach
                && (self.rate > other.rate
                    || (self.rate == other.rate && self.score > other.score)))
    }
}

impl Tactics {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::game_server::bots) fn choose_attack(
        &self,
        bot: &BotState,
        hp: f64,
        mp: f64,
        p_atk: f64,
        silenced: bool,
        ready: impl Fn(u32) -> bool,
        aim: Aim<'_>,
    ) -> Option<&Attack> {
        if self.attacks.is_empty() {
            return None;
        }
        let p = bot.profile.as_ref()?;
        let party = aim
            .party
            .unwrap_or_else(|| bot.party_id.is_some() || bot.activity == "party_companion");
        let reserve = class::offensive_mp_reserve(
            self.supported,
            class::mana_reserve(&bot.role, party, aim.pvp),
            Some(&bot.role),
            aim.pvp,
        );
        let max_mp = bot.max_mp.max(1.);
        let price = Price::for_hunt(self, p, &aim, p_atk, party, mp / max_mp);
        let role = match bot.role.as_str() {
            "archer" => js::ROLE_ARCHER,
            "mage" => js::ROLE_MAGE,
            "dagger" => js::ROLE_DAGGER,
            "tank" => js::ROLE_TANK,
            _ => js::ROLE_OTHER,
        };
        let mut best: Option<Pick<'_>> = None;
        // At most one legal Focus skill for a C4 weapon. Compare the best
        // preparation with the final ready choice, not with an earlier rank.
        let mut plan_score = f64::NEG_INFINITY;
        for a in &self.attacks {
            let s = &a.skill;
            let mage = role == js::ROLE_MAGE;
            if (mage && !s.magic)
                || (s.magic && silenced)
                || !l2_hot_combat_core::can_cast(&aim.control, s.magic)
                || a.hp >= hp
                || s.mp_cost > mp
                || (mp - s.mp_cost) / max_mp < reserve
                || (a.conditions.undead && !aim.undead)
                || (a.conditions.area.is_some() && (aim.pvp || aim.avoid_area))
                || (!aim.behind && a.conditions.blow.is_some_and(|b| b.requires_rear()))
                || !ready(s.skill_id)
                || !a.conditions.stocked(bot, aim.expenses)
            {
                continue;
            }
            let approach = if mage {
                (aim.distance - s.range).max(0.)
            } else {
                0.
            };
            if (!aim.pvp && approach > 0. && s.range < js::MIN_MAGE_APPROACH_RANGE)
                || best.is_some_and(|b| b.approach < approach)
            {
                continue;
            }
            let flow = a.conditions.flow;
            let casts = flow.need.saturating_sub(aim.charges);
            let (extra_mp, extra_ms) = if casts == 0 {
                (0., 0.)
            } else {
                let Some(prep) = self.focus.as_deref() else {
                    continue;
                };
                if prep.conditions.flow.cap < flow.need || !ready(prep.skill.skill_id)
                    || !l2_hot_combat_core::can_cast(&aim.control, prep.skill.magic)
                {
                    continue;
                }
                let cost = f64::from(casts) * prep.skill.mp_cost;
                if (mp - s.mp_cost - cost) / max_mp < reserve
                    || hp <= a.hp + prep.hp * f64::from(casts)
                {
                    continue;
                }
                let delay = js::calc_skill_hit_ms(
                    prep.skill.base_hit_time,
                    prep.skill.magic,
                    p.atk_spd.into(),
                    p.cast_spd.into(),
                );
                (cost, f64::from(casts) * delay)
            };
            let power = a.power(hp, bot.max_hp) * flow.factor(aim.charges.max(flow.need));
            if power <= 0. {
                continue;
            }
            let effect = aim.terms.map_or(1., |target| {
                target_hit_modifier(s.magic, true, s.trait_kind, p.weapon, &p.modifiers, target)
            });
            let mut rate = 0.;
            if let Some(v) = price {
                rate = v.rate(a, p, power, effect, s.mp_cost + extra_mp, extra_ms);
                if rate <= v.attack_rate {
                    continue;
                }
                // Only break close contests between viable, ready attacks. Never
                // promote a skill that loses to a free swing or needs a charge.
                if casts == 0 && let Some(seed) = aim.party_attack_seed {
                    let bias = super::super::living_world::hash64(seed ^ u64::from(s.skill_id));
                    rate *= 1. + (bias % 401) as f64 / 10_000.;
                }
                if casts == 0 && best.is_some_and(|b| b.approach == approach && b.rate > rate) {
                    continue;
                }
            }
            let (mut score, _) = js::offensive_base_score(
                power,
                s.mp_cost,
                s.range,
                aim.distance,
                mage,
                role,
                if a.conditions.blow.is_some() {
                    js::SKILL_TYPE_BLOW
                } else {
                    js::SKILL_TYPE_DAMAGE
                },
            );
            if let Some(pref) = aim.policy {
                score += f64::from(pref.adjustment(
                    &bot.role, s.skill_id, s.power, s.range, s.mp_cost, bot.max_mp,
                ));
            }
            if a.drain != (0., 0.) {
                score += if hp < bot.max_hp { 18. } else { -12. };
            }
            if bot.servitor.is_some() && self.servitors.is_some() {
                score -= s.mp_cost.clamp(0., 20.);
            }
            if effect != 1. {
                score += (180. * effect.clamp(0.01, 2.).log2() + 0.5).floor();
            }
            let score = (score + 0.5).floor();
            if casts > 0 {
                plan_score = plan_score.max(score - f64::from(casts) * 25. - extra_mp * 1.5);
                continue;
            }
            let pick = Pick {
                attack: a,
                approach,
                rate,
                score,
            };
            if best.is_none_or(|v| pick.beats(v)) {
                best = Some(pick);
            }
        }
        if plan_score > best.map_or(f64::NEG_INFINITY, |p| p.score) {
            return self.focus.as_deref();
        }
        best.map(|v| v.attack)
    }
}

#[cfg(test)]
mod tests;
