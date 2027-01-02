//! Compile the learned ranks and actual equipment once per profile. No skill
//! tree traversal, string classification or gear lookup in the fight loop.
use super::{
    bot_visibility::{BotCombatSkill, offense_for_rule},
    living_world::BotState,
    profile::Kit,
};
use crate::{
    data_loader::LoadedWorldData, game_server::skill_requirements::GearRequirementContext,
};
use l2_bot_ai_core::combat_policy::party_heal_score;
use l2_bot_ops_core::bot_roles::{ActorRoleInput, should_rest_for_mana};
use l2_hot_combat_core::{calc_skill_hit_time, calc_skill_mp_cost, calc_skill_reuse_ms};
use l2_skills_core::{
    skill_rules::resolve_rule,
    weapon_mask::{compute_weapon_mask, weapon_type},
};

/// Visible and background attacks use one C4 Damage Shield rule. The
/// defender takes the full hit, and no damage is returned by a bow.
#[inline]
pub(super) fn reflected(damage: f64, pct: f64, bow: bool) -> f64 {
    if pct <= 0. || bow || damage <= 0. {
        return 0.;
    }
    f64::from(l2_hot_combat_core::c4_additive_melee_reflection(
        damage as i32, pct, bow,
    ).1)
}

mod area;
pub(super) use area::Area;
pub(super) mod blow;
pub(super) mod charges;
mod conditions;
pub(super) mod control;
pub(super) mod debuffs;
pub(super) mod healing;
mod planning;
pub(super) use conditions::{Aim, Conditions};

#[derive(Clone, Copy, Debug)]
pub(super) struct Attack {
    pub conditions: Conditions,
    pub skill: BotCombatSkill,
    pub ms: i64,
    pub reuse: i64,
    pub hp: f64,
    pub overhit: bool,
    pub debuff: bool,
    pub ss_boost: f64,
    pub effect_range: f64,
    charged_ms: i64,
    pub base_crit_rate: f64,
    pub crit_rate: f64,
    pub drain: (f64, f64),
}

impl Attack {
    pub fn power(&self, hp: f64, max_hp: f64) -> f64 {
        self.conditions.power(self.skill.power, hp, max_hp)
    }

    pub fn forecast(&self, bot: &BotState, hp: f64, mp: f64) -> bool {
        (self.skill.magic || bot.role != "mage")
            && self.skill.mp_cost <= mp
            && self.hp < hp
            && !self.conditions.blow.is_some_and(|b| b.requires_rear())
            && self.conditions.stocked(bot, None)
            && self.conditions.flow.need
                <= bot
                    .buffs
                    .charges
                    .current(bot.last_resolved_ms.max(0) as u64)
            && self.power(hp, bot.max_hp) > 0.
    }

    pub fn delay(&self, shots: l2_hot_combat_core::shots::LoadedShots) -> i64 {
        if shots.spiritshot {
            self.charged_ms
        } else {
            self.ms
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Restore {
    pub magic: bool,
    pub id: u32,
    pub level: i32,
    pub cost: f64,
    pub hp_cost: f64,
    pub ms: i64,
    pub reuse: i64,
    pub power: f64,
    pub group: bool,
    pub self_only: bool,
    pub mana: bool,
    pub recharge: bool,
    pub clan_only: bool,
    pub periodic_only: bool,
    solo: bool,
    coupled_buff: bool,
    pulse_total: f64,
    limit: Option<f64>,
    pub ticks: u32,
    charged_ms: i64,
    pub boost: bool,
    pub fixed: bool,
    pub percent: bool,
    pub range: f64,
}

impl Restore {
    pub fn delay(&self, shots: l2_hot_combat_core::shots::LoadedShots) -> i64 {
        if shots.spiritshot {
            self.charged_ms
        } else {
            self.ms
        }
    }
    pub fn covered(&self, effects: &[crate::game_server::effects::ActiveEffect], now: u64) -> bool {
        self.periodic_only
            && effects.iter().any(|e| {
                e.id == self.id
                    && e.level >= self.level
                    && (e.hot.is_some() || e.mana_hot.is_some())
                    && e.expires_at_ms.is_none_or(|t| t > now)
            })
    }
    pub fn pulse_effect(
        &self,
        world: &LoadedWorldData,
        source: i64,
        now: u64,
    ) -> Option<crate::game_server::effects::ActiveEffect> {
        if self.ticks == 0 && !self.coupled_buff {
            return None;
        }
        let def = world.skill_def(self.id)?;
        let lv = def.resolve_level_def(self.level)?;
        let rule = resolve_rule(
            self.id as i32,
            lv.level,
            &def.name,
            lv.power,
            def.buff as f64,
            def.spell,
            def.distance as f64,
        );
        let mut effect = crate::game_server::effects::landed_effect_from_rule(
            world,
            self.id,
            self.level,
            &def.name,
            def.buff as f64,
            &rule,
            now,
        )?;
        effect.source_id = source as u32;
        Some(effect)
    }
    pub fn amount(&self, max: f64) -> f64 {
        if self.percent {
            self.power * max * 0.01
        } else {
            self.power
        }
    }

    pub fn score(&self, missing: f64, max: f64, recipients: usize) -> f64 {
        party_heal_score(
            missing,
            max,
            self.amount(max),
            self.cost,
            self.ms as f64,
            self.periodic_only,
            f64::from(self.ticks.max(1)),
            if self.group { recipients as f64 } else { 1. },
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Rescue {
    pub id: u32,
    pub level: i32,
    pub mp: f64,
    pub hp: f64,
    pub ms: u64,
    pub reuse: u64,
    pub range: f64,
    pub effect_range: f64,
    pub percent: f64,
    pub scroll: u32,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Tactics {
    pub servitors: Option<Box<super::servitors::Kit>>,
    pub rescue: Option<Rescue>,
    pub aggression: Option<Box<Attack>>,
    pub hate_aura: Option<Box<Attack>>,
    pub attacks: Vec<Attack>,
    pub controls: Vec<control::Control>,
    pub focus: Option<Box<Attack>>,
    pub restores: Vec<Restore>,
    pub buffs: Vec<super::buffs::Buff>,
    pub class_stance: bool,
    pub rest_mana: bool,
    supported: bool,
    party_mana: bool,
    self_heal: bool,
    pub heals_solo: bool,
    pub(super) caster: bool,
    pub lucky: bool,
}

fn gear(world: &LoadedWorldData, kit: &Kit) -> GearRequirementContext {
    let kind = |id| {
        world
            .static_world
            .get_item_meta(id)
            .map_or("", |meta| meta.kind.as_str())
    };
    let weapon = kit
        .items
        .iter()
        .filter(|it| it.equipped && matches!(it.slot, 7 | 14))
        .min_by_key(|it| it.slot);
    let slot = weapon.map(|it| it.slot);
    let name = weapon.map_or("", |it| kind(it.self_id));
    let has_shield = kit
        .items
        .iter()
        .any(|it| it.equipped && kind(it.self_id) == "Armor.Shield");
    GearRequirementContext {
        weapon_mask: compute_weapon_mask(name, slot, has_shield),
        weapon_kind: weapon_type(name, slot),
        has_shield,
    }
}

impl Tactics {
    /// Unpriced, no-target lookup for approach and siege reach.
    pub fn attack(
        &self,
        bot: &BotState,
        hp: f64,
        mp: f64,
        p_atk: f64,
        silenced: bool,
        ready: impl Fn(u32) -> bool,
    ) -> Option<&Attack> {
        self.choose_attack(bot, hp, mp, p_atk, silenced, ready, Aim::default())
    }

    pub fn compile(
        world: &LoadedWorldData,
        bot: &BotState,
        kit: &Kit,
        atk: i32,
        cast: i32,
        wit: i32,
        strength: i32,
    ) -> Self {
        use l2_bot_ops_core::bot_roles::{needs_party_mana_recovery, uses_caster_weapon_combat};
        let info = ActorRoleInput {
            class_id: Some(bot.class_id as i64),
            level: Some(bot.level as f64),
            bot_character_id: Some(bot.id),
        };
        let mut result = Self {
            rest_mana: should_rest_for_mana(&info),
            party_mana: needs_party_mana_recovery(&info),
            supported: l2_bot_travel_core::spot_index_ground::is_supported_class(Some(
                bot.class_id as f64,
            )),
            caster: uses_caster_weapon_combat(&info),
            ..Default::default()
        };
        let gear = gear(world, kit);
        let school = super::servitors::School::of(bot);
        for &(id, rank, passive) in &kit.skills {
            if id == 194 {
                result.lucky = true;
            }
            if passive {
                continue;
            }
            let Some(def) = world.skill_def(id as u32) else {
                continue;
            };
            let Some(lv) = def.resolve_level_def(rank) else {
                continue;
            };
            if def.passive {
                continue;
            }
            let rule = resolve_rule(
                id,
                lv.level,
                &def.name,
                lv.power,
                f64::from(def.buff),
                def.spell,
                f64::from(def.distance),
            );
            if rule.not_used_in_c4 {
                continue;
            }
            let magic = rule.is_magic.unwrap_or(def.spell);
            let speed = f64::from(if magic { cast } else { atk }.max(1));
            let ms = calc_skill_hit_time(
                rule.hit_time.unwrap_or(def.hit_time as f64),
                speed,
                magic,
                false,
                rule.static_hit_time,
            )
            .round()
            .max(250.) as i64;
            let reuse = calc_skill_reuse_ms(
                rule.reuse_time
                    .unwrap_or(lv.reuse.unwrap_or(def.reuse) as f64),
                speed,
                rule.static_reuse,
                1.,
                1.,
            ) as i64;
            let hp = rule.hp_consume.unwrap_or(lv.hp).max(0.);
            if let Some(school) = school
                && super::servitors::Kit::learn(
                    &mut result.servitors,
                    school,
                    world,
                    def,
                    lv,
                    &rule,
                    ms,
                    speed,
                    reuse,
                    hp,
                )
            {
                continue;
            }
            let Some(conditions) = Conditions::learned(&rule, lv) else {
                continue;
            };
            if let Some(sem) = world.attack_effects.control(id as u32, lv.level) {
                if let Some(c) = control::Control::learn(id as u32, lv.level, sem, &gear, conditions) {
                    result.controls.push(c);
                }
                continue;
            }
            if id == 1016 && rule.target == "corpse_player" && rule.skill_type == "resurrect" {
                if let Some(percent) = l2_cold_world_core::resurrect::resurrect_recovery_percent(
                    id as u32,
                    lv.level as u32,
                    wit,
                ) {
                    let range = rule.cast_range.unwrap_or(def.distance as f64);
                    result.rescue = Some(Rescue {
                        id: id as u32,
                        level: lv.level,
                        mp: calc_skill_mp_cost(rule.mp_consume.unwrap_or(lv.mp), 1., 1.),
                        hp,
                        ms: ms as u64,
                        reuse: reuse.max(ms) as u64,
                        range,
                        effect_range: rule.effect_range.filter(|&r| r > 0.).unwrap_or(range),
                        percent,
                        scroll: 0,
                    });
                }
                continue;
            }
            if let Some(candidate) = offense_for_rule(id as u32, def, lv, &rule, Some(&gear)) {
                if (candidate.single_target || conditions.area.is_some())
                    && candidate.skill.power > 0.
                {
                    // A bow user waits for the next ranged skill while
                    // generic melee attacks stay out of the bow rotation.
                    if gear.weapon_mask & 32 != 0 && candidate.skill.range < 400. {
                        continue;
                    }
                    let base_crit_rate = rule.base_crit_rate.unwrap_or(0.);
                    let action = Attack {
                        conditions,
                        skill: candidate.skill,
                        charged_ms: calc_skill_hit_time(
                            candidate.skill.base_hit_time,
                            speed,
                            magic,
                            true,
                            candidate.skill.static_hit_time,
                        )
                        .round()
                        .max(250.) as i64,
                        ms,
                        reuse,
                        hp,
                        overhit: rule.over_hit,
                        debuff: world.attack_effects.get(id as u32, lv.level).is_some(),
                        ss_boost: if conditions.flow.focus {
                            0.
                        } else {
                            rule.ss_boost.unwrap_or(0.)
                        },
                        effect_range: rule
                            .effect_range
                            .filter(|&r| r > 0.)
                            .unwrap_or(candidate.skill.range),
                        base_crit_rate,
                        crit_rate: l2_hot_combat_core::physical_skill_crit_rate(
                            base_crit_rate,
                            f64::from(strength),
                        ),
                        drain: (rule.absorb_part, rule.absorb_abs),
                    };
                    if conditions.flow.focus {
                        result.focus = Some(Box::new(action));
                    } else if id == 18 {
                        result.hate_aura = Some(Box::new(action));
                    } else if id == 28 {
                        // Threat has no damage roll and is never an ordinary
                        // offensive action. Only a tank protecting a party uses it.
                        result.aggression = Some(Box::new(action));
                    } else {
                        result.attacks.push(action);
                    }
                }
                continue;
            }
            if conditions.item != 0 {
                continue;
            }
            let kind = rule.skill_type.as_str();
            if rule.effect_type.as_deref() == Some("buff")
                && let Some(buff) =
                    super::buffs::Buff::compile(id as u32, def, lv, &rule, &gear, ms, reuse, hp)
            {
                result.class_stance |= super::buffs::Buff::class_stance(buff.template.id);
                result.buffs.push(buff);
                // Hybrid skills such as Battle Roar have one shared reuse.
                // They also belong to the direct recovery planner.
                if !matches!(kind, "heal" | "healPercent" | "healStatic" | "healHot") {
                    continue;
                }
            }
            let mana = matches!(
                kind,
                "manaHeal" | "manaRecharge" | "manaHealPercent" | "manaHot"
            );
            let periodic_only = matches!(kind, "hot" | "manaHot");
            if !mana
                && !matches!(
                    kind,
                    "heal" | "healPercent" | "healStatic" | "healCleanse" | "healHot" | "hot"
                )
            {
                continue;
            }
            if rule.undead_only
                || rule.condition.is_some_and(|c| {
                    c.actor_hp_percent_at_most.is_none()
                        || c.actor_standing.is_some() || c.clan_leader.is_some()
                        || !c.elemental_seeds.is_empty() || c.night.is_some()
                        || c.siege_attacker.is_some()
                })
                || rule.target == "enemy"
                || rule.target == "pet"
                || rule.target == "corpse"
            {
                continue;
            }
            let pulse = if rule.hot.is_some() || rule.mana_hot.is_some() {
                crate::game_server::effects::landed_effect_from_rule(
                    world,
                    id as u32,
                    lv.level,
                    &def.name,
                    def.buff as f64,
                    &rule,
                    0,
                )
                .and_then(|e| e.hot.or(e.mana_hot))
            } else {
                None
            };
            let power = if periodic_only {
                Some(pulse.map_or(0., |t| t.amount))
            } else if mana {
                rule.mana_heal_percent.or(rule.mana_power)
            } else {
                rule.heal_power
            }
            .or(rule.power)
            .unwrap_or(lv.power);
            if power <= 0. {
                continue;
            }
            result.restores.push(Restore {
                magic,
                id: id as u32,
                level: lv.level,
                cost: calc_skill_mp_cost(rule.mp_consume.unwrap_or(lv.mp), 1., 1.),
                hp_cost: hp,
                ms,
                reuse,
                power,
                group: matches!(rule.target.as_str(), "party" | "ally"),
                clan_only: rule.target == "ally",
                ticks: pulse.map_or(0, |t| t.remaining),
                pulse_total: pulse.map_or(0., |t| t.amount * f64::from(t.remaining)),
                limit: rule.condition.and_then(|c| c.actor_hp_percent_at_most),
                coupled_buff: rule.effect_type.as_deref() == Some("buff"),
                solo: hp == 0. && l2_bot_party_core::support_revival::solo_self_heal_is_self_heal(
                    Some(kind), Some(&rule.target), None, true,
                ),
                periodic_only,
                charged_ms: calc_skill_hit_time(
                    rule.hit_time.unwrap_or(def.hit_time as f64),
                    speed,
                    magic,
                    true,
                    rule.static_hit_time,
                )
                .round()
                .max(250.) as i64,
                self_only: rule.target == "self",
                mana,
                recharge: kind == "manaRecharge",
                boost: l2_skills_core::skill_rules::shot_boosts_heal(kind),
                fixed: kind == "healStatic",
                percent: kind.ends_with("Percent"),
                range: rule
                    .cast_range
                    .unwrap_or(def.distance as f64)
                    .max(rule.radius),
            });
        }
        result.heals_solo = result.restores.iter().any(|h| h.solo);
        result.self_heal = result
            .restores
            .iter()
            .any(|h| h.solo && h.cost > 0. && !h.coupled_buff && h.limit.is_none());
        result.attacks.sort_by(|a, b| {
            let score = |a: &Attack| a.skill.power / a.ms as f64;
            score(b)
                .total_cmp(&score(a))
                .then(a.skill.skill_id.cmp(&b.skill.skill_id))
        });
        result
            .buffs
            .sort_unstable_by_key(|b| (std::cmp::Reverse(b.priority), b.template.id));
        result.buffs.shrink_to_fit();
        result.attacks.shrink_to_fit();
        result.restores.shrink_to_fit();
        result
    }
}

#[cfg(test)]
mod tests;
