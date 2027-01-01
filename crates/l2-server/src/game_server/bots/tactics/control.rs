//! Store just trained ranks in a bot profile. Geometry, cooldowns, mana
//! and immunity can all change between decisions.
use super::*;
use l2_hot_combat_core::DamageTrait;
use l2_skills_core::skill_rules::SkillSemantic;

#[derive(Clone, Copy, Debug)]
pub(in crate::game_server::bots) struct Control {
    pub id: u32,
    pub level: i32,
}

pub(in crate::game_server::bots) fn fits(
    rule: &SkillSemantic,
    gear: &GearRequirementContext,
) -> bool {
    let Some(req) = rule.requires else {
        return true;
    };
    if let Some(mask) = req.weapons_allowed
        && mask != 0
        && mask & gear.weapon_mask == 0
    {
        return false;
    }
    if !req.weapon_kinds.is_empty()
        && !req
            .weapon_kinds
            .iter()
            .any(|k| k.eq_ignore_ascii_case(&gear.weapon_kind))
    {
        return false;
    }
    if (req.shield == Some(true) || req.item_kind == Some("shield")) && !gear.has_shield {
        return false;
    }
    true
}

impl Control {
    pub(super) fn learn(
        id: u32,
        level: i32,
        rule: &SkillSemantic,
        gear: &GearRequirementContext,
        cond: Conditions,
    ) -> Option<Self> {
        if cond.undead
            || cond.item != 0
            || cond.flow.need > 0
            || cond.area.is_some()
            || !fits(rule, gear)
            || rule.condition.is_some_and(|c| {
                !c.elemental_seeds.is_empty()
                    || c.clan_leader == Some(true)
                    || c.siege_attacker == Some(true)
                    || c.night.is_some()
                    || c.actor_standing == Some(false)
            })
        {
            return None;
        }
        Some(Self { id, level })
    }

    pub(in crate::game_server::bots) fn ready(
        self,
        w: &LoadedWorldData,
        rule: &SkillSemantic,
        b: &BotState,
        a: &l2_hot_world_core::EntitySnapshot,
        distance: f64,
        now: u64,
    ) -> Option<Attack> {
        if !b.buffs.available(self.id, now) {
            return None;
        }
        let def = w.skill_def(self.id)?;
        let lv = def.resolve_level_def(self.level)?;
        let magic = rule.is_magic.unwrap_or(def.spell);
        let range = rule.cast_range.unwrap_or(def.distance as f64);
        if range < distance
            || !b.buffs.can_cast(now, magic)
            || rule
                .condition
                .and_then(|c| c.actor_hp_percent_at_most)
                .is_some_and(|limit| f64::from(a.hp) * 100. > f64::from(a.max_hp) * limit)
        {
            return None;
        }
        let mp_cost = calc_skill_mp_cost(rule.mp_consume.unwrap_or(lv.mp), 1., 1.);
        let hp = rule.hp_consume.unwrap_or(lv.hp).max(0.);
        if mp_cost > f64::from(a.mp) || hp >= f64::from(a.hp) {
            return None;
        }
        let stats = b.profile.as_ref()?;
        let speed = f64::from(if magic { stats.cast_spd } else { stats.atk_spd }.max(1));
        let hit_time = rule.hit_time.unwrap_or(def.hit_time.into());
        let reuse = rule
            .reuse_time
            .unwrap_or(lv.reuse.unwrap_or(def.reuse).into());
        let delay = |charged| {
            calc_skill_hit_time(hit_time, speed, magic, charged, rule.static_hit_time)
                .round()
                .max(250.) as i64
        };
        let conditions = Conditions::learned(rule, lv)?;
        if !conditions.stocked(b, None) {
            return None;
        }
        Some(Attack {
            skill: BotCombatSkill {
                skill_id: self.id,
                level: self.level,
                magic,
                range,
                mp_cost,
                trait_kind: DamageTrait::from_trait_name(&rule.trait_name),
                power: 0.,
                magic_level: rule.magic_level.unwrap_or(0.),
                level_depend: rule.level_depend.unwrap_or(0.),
                uses_magic_formula: rule.uses_magic_formula_effective(magic),
                rolls_magic: false,
                base_hit_time: hit_time,
                static_hit_time: rule.static_hit_time,
                base_reuse: reuse,
                static_reuse: rule.static_reuse,
            },
            conditions,
            hp,
            overhit: false,
            debuff: true,
            ms: delay(false),
            charged_ms: delay(true),
            ss_boost: rule.ss_boost.unwrap_or(0.),
            reuse: calc_skill_reuse_ms(reuse, speed, rule.static_reuse, 1., 1.) as i64,
            effect_range: rule
                .effect_range
                .filter(|&v| v > 0.)
                .unwrap_or(range + 400.),
            base_crit_rate: 0.,
            crit_rate: 0.,
            drain: (0., 0.),
        })
    }
}
