//! The background monster is one aggregate action clock per pull. As in
//! ColdMobAction.landOnMob, a stun has to hit the whole pull to stop it.
//! The visible engine instead tracks each struck NPC independently.
use super::*;
use crate::game_server::{bots::bot_visibility::BotCombatSkill, effects::build_periodic_tick};
use l2_hot_combat_core::shots::LoadedShots;
use l2_skills_core::skill_rules::SkillSemantic;

pub(super) struct Impact<'a> {
    rule: &'a SkillSemantic,
    key: &'a str,
    hold: i64,
    dot: Option<Periodic>,
}

impl<'a> Impact<'a> {
    #[cfg(test)]
    pub(super) fn for_probability(rule: &'a SkillSemantic) -> Option<Self> {
        Some(Self { rule, key: rule.effect.as_deref()?, hold: 0, dot: None })
    }

    pub(super) fn resolve(
        rule: &'a SkillSemantic,
        rank: i32,
        power: f64,
        fallback: f64,
        all: bool,
        at: i64,
    ) -> Option<Self> {
        let key = rule.effect.as_deref()?;
        let hold = if all && matches!(key, "stun" | "paralyze") {
            rule.duration_ms.unwrap_or(fallback).max(0.) as i64
        } else {
            0
        };
        let dot = rule
            .dot
            .as_ref()
            .and_then(|tick| build_periodic_tick(tick, rank, at.max(0) as u64, power, 3000))
            .map(|tick| Periodic {
                at: tick.next_at_ms as i64,
                amount: tick.amount,
                interval: tick.interval_ms as i64,
                remaining: tick.remaining,
            });
        if hold == 0 && dot.is_none() {
            return None;
        }
        Some(Self {
            rule,
            key,
            hold,
            dot,
        })
    }

    pub(super) fn resistance(&self) -> &str {
        self.rule
            .effect_trait
            .as_deref()
            .unwrap_or(&self.rule.trait_name)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn chance(
        &self,
        magic: bool,
        level: f64,
        matk: f64,
        shot: LoadedShots,
        victim_level: f64,
        mdef: f64,
        resist: (f64, f64),
    ) -> f64 {
        let r = self.rule;
        let depend = l2_c4_rules_core::resolve_effect_level_depend(
            r.level_depend,
            self.key,
            self.resistance(),
            &r.trait_name,
        );
        hit::effect_land_chance(
            r.base_land_rate.unwrap_or(0.),
            magic,
            matk,
            mdef,
            shot.soulshot,
            shot.spiritshot,
            shot.blessed_active(),
            level,
            victim_level,
            r.magic_level.unwrap_or(0.),
            depend,
            hit::trait_resist_modifier(resist.0, resist.1),
            0,
            None,
        )
    }

    pub(super) fn apply(self, enemy: &mut Target, owner: i64, at: i64, stats: &mut ResultState) {
        stats.cold_debuffs += 1;
        if self.hold > 0 {
            enemy.ready = enemy.ready.max(at.saturating_add(self.hold));
            stats.cold_holds += 1;
        }
        if let Some(pulse) = self.dot {
            enemy.dots.set(self.key, owner, pulse);
            stats.cold_periodic += 1;
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn on_hit(
    world: &LoadedWorldData,
    mob: &actions::Opponent<'_>,
    enemy: &mut Target,
    owner: i64,
    delta: &mut BotDelta,
    matk: f64,
    skill: &BotCombatSkill,
    shot: LoadedShots,
    struck: u16,
    at: i64,
    rng: &mut impl ColdRng,
) {
    let Some(rule) = world.attack_effects.get(skill.skill_id, skill.level) else {
        return;
    };
    let fallback = if rule.duration_ms.is_none() {
        world
            .skill_def(skill.skill_id)
            .map_or(0., |d| f64::from(d.buff))
    } else {
        0.
    };
    let Some(impact) = Impact::resolve(
        rule,
        skill.level,
        skill.power,
        fallback,
        struck >= enemy.count(),
        at,
    ) else {
        return;
    };
    let resist = world
        .npc_effect_traits
        .terms(mob.npc.self_id, impact.resistance());
    let chance = impact.chance(
        skill.magic,
        delta.level.into(),
        matk,
        shot,
        mob.npc.level.into(),
        mob.stats.m_def,
        resist,
    );
    delta.fight.cold_debuff_rolls += 1;
    let roll = rng.next_f64();
    if chance > 0. && chance >= roll * 100. {
        impact.apply(enemy, owner, at, &mut delta.fight);
    }
}
