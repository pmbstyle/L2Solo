//! Shared rule tables for damaging attacks and standalone hostile effects.
//! A trained rank references it by the same (ID, level) pair as the
//! cast. No rule parsing or string allocation per hit or per bot profile.
use super::{HashMap, SkillDef};
use l2_skills_core::skill_rules::{SkillSemantic, resolve_rule};

#[derive(Default)]
pub(crate) struct AttackEffects {
    hits: HashMap<(u32, i32), SkillSemantic>,
    #[cfg(feature = "bots")]
    controls: HashMap<(u32, i32), SkillSemantic>,
}

impl AttackEffects {
    pub(super) fn compile(defs: &HashMap<u32, SkillDef>) -> Self {
        let mut table = Self::default();
        for def in defs.values() {
            table.add(def);
        }
        table
    }
    pub(super) fn add(&mut self, def: &SkillDef) {
        if def.passive {
            return;
        }
        // Type, target and effect key belong to the rule, not the rank.
        // Resolve only the first rank for assistance, passives, pure
        // damage and other actions without a hostile secondary effect.
        for r in &def.level_defs {
            let sem = resolve_rule(
                def.self_id as i32,
                r.level,
                &def.name,
                r.power,
                f64::from(def.buff),
                def.spell,
                f64::from(def.distance),
            );
            if Self::eligible(&sem) {
                self.hits.insert((def.self_id, r.level), sem);
                continue;
            }
            #[cfg(feature = "bots")]
            if Self::standalone(&sem) {
                self.controls.insert((def.self_id, r.level), sem);
                continue;
            }
            break;
        }
    }
    pub(crate) fn eligible(sem: &SkillSemantic) -> bool {
        !sem.not_used_in_c4
            && matches!(
                sem.skill_type.as_str(),
                "damageEffect" | "drain" | "damage" | "blow"
            )
            && sem.effect_type.as_deref() == Some("debuff")
            && sem.effect.as_deref().is_some_and(|key| !key.is_empty())
    }
    pub(crate) fn get(&self, id: u32, rank: i32) -> Option<&SkillSemantic> {
        self.hits.get(&(id, rank))
    }

    #[cfg(feature = "bots")]
    fn standalone(s: &SkillSemantic) -> bool {
        !s.not_used_in_c4
            && s.target == "enemy"
            && !s.undead_only
            && !s.mob_only
            && !matches!(
                s.source_target.as_deref(),
                Some("area" | "aura" | "fan" | "front_area")
            )
            && (matches!(s.skill_type.as_str(), "cancel" | "bane")
                || s.skill_type == "effect"
                    && s.effect_type.as_deref() == Some("debuff")
                    && s.effect.as_deref().is_some_and(|key| !key.is_empty()))
    }

    #[cfg(feature = "bots")]
    pub(crate) fn control(&self, id: u32, rank: i32) -> Option<&SkillSemantic> {
        self.controls.get(&(id, rank))
    }
}
