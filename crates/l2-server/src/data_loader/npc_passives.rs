//! Load the NPC skill bindings once. Resolve each distinct passive rank
//! once, then distribute its HP, damage and effect modifiers to templates.
//! Per-spawn state only needs the NPC template ID.
use super::{AbnormalResistMods, DamageModifierStats, EffectStatModifiers, HashMap, NpcTemplate};
use l2_skills_core::skill_rules::{StatValue, resolve_rule};
use std::sync::Arc;

#[derive(Debug, Clone)]
struct Trait {
    name: Arc<str>,
    resist: f64,
    vulnerability: f64,
}

#[derive(Default, Debug)]
pub(crate) struct EffectTraits {
    protection: HashMap<u32, Vec<Trait>>,
    combat: HashMap<u32, Combat>,
}

/// Flat, sparse permanent modifiers. A template can have several ranks
/// affecting one stat. Round the result once, after all of them are in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Combat {
    pub p_def: f64,
    pub m_def: f64,
    pub evasion: f64,
    pub crit_rate: f64,
    pub crit_damage: f64,
    pub cast_speed: f64,
    pub reflect: f64,
    pub absorb: f64,
}

impl Default for Combat {
    fn default() -> Self {
        Self {
            p_def: 1.,
            m_def: 1.,
            evasion: 0.,
            crit_rate: 1.,
            crit_damage: 1.,
            cast_speed: 1.,
            reflect: 0.,
            absorb: 0.,
        }
    }
}

impl Combat {
    fn merge(&mut self, rank: &Self) {
        self.p_def *= rank.p_def;
        self.m_def *= rank.m_def;
        self.evasion += rank.evasion;
        self.crit_rate *= rank.crit_rate;
        self.crit_damage *= rank.crit_damage;
        self.cast_speed *= rank.cast_speed;
        self.reflect += rank.reflect;
        self.absorb += rank.absorb;
    }

    fn apply(&self, t: &mut NpcTemplate) {
        // These template fields are consumed by every controller, including
        // player attacks. Keep the base DEX/level contribution separate.
        if self.p_def != 1. {
            t.p_def = (t.p_def * self.p_def).round().max(1.);
        }
        if self.m_def != 1. {
            t.m_def = (t.m_def * self.m_def).round().max(1.);
        }
        if self.cast_speed != 1. {
            t.cast_spd = (f64::from(t.cast_spd) * self.cast_speed).round().max(1.) as i32;
        }
        t.evasion += self.evasion;
        t.crit *= self.crit_rate;
    }
}

impl EffectTraits {
    #[inline]
    pub(crate) fn combat(&self, npc: u32) -> Combat {
        self.combat.get(&npc).copied().unwrap_or_default()
    }

    /// `HitRules.resistStats` maps shock onto stun, and both banes onto cancel.
    /// Return the separate percentage and multiplier so active resist adds
    /// to passive resist before clamping.
    pub(crate) fn terms(&self, npc: u32, name: &str) -> (f64, f64) {
        let name = match name {
            "shock" => "stun",
            "warrior_bane" | "mage_bane" => "cancel",
            other => other,
        };
        self.protection
            .get(&npc)
            .and_then(|ts| ts.iter().find(|v| v.name.eq_ignore_ascii_case(name)))
            .map_or((0., 1.), |v| (v.resist, v.vulnerability))
    }
    fn merge(&mut self, npc: u32, term: &Trait) {
        let list = self.protection.entry(npc).or_default();
        if let Some(existing) = list.iter_mut().find(|v| v.name == term.name) {
            existing.resist += term.resist;
            existing.vulnerability *= term.vulnerability;
        } else {
            list.push(term.clone());
        }
    }
}

#[derive(Default)]
pub(super) struct Passives {
    pub(super) hp: HashMap<u32, f64>,
    pub(super) strong: HashMap<u32, Vec<i32>>,
    pub(super) damage: HashMap<u32, DamageModifierStats>,
    pub(super) abnormal: HashMap<u32, AbnormalResistMods>,
    traits: EffectTraits,
}

pub(super) struct Rank {
    pub(super) hp: Option<f64>,
    pub(super) damage: DamageModifierStats,
    abnormal: AbnormalResistMods,
    traits: Vec<Trait>,
    combat: Combat,
}

impl Rank {
    pub(super) fn resolve(skill: i32, level: i32) -> Option<Self> {
        let semantic = resolve_rule(skill, level, "", 0., 0., false, 0.);
        if semantic.skill_type != "passive" {
            return None;
        }
        let mut hp = None;
        let mut damage = EffectStatModifiers::default();
        let mut traits = Vec::new();
        for (name, value) in &semantic.stats {
            let StatValue::Num(amount) = value else {
                continue;
            };
            if !amount.is_finite() {
                continue;
            }
            damage.apply_stat(name, *amount);
            if name == "maxHpMul" && *amount > 0. {
                *hp.get_or_insert(1.) *= *amount;
            }
            let (key, resist, vulnerability) = if let Some(key) = name.strip_suffix("Vuln") {
                (key, 0., *amount)
            } else if let Some(key) = name.strip_suffix("Resist") {
                (key, *amount, 1.)
            } else {
                continue;
            };
            traits.push(Trait {
                name: Arc::from(key),
                resist,
                vulnerability,
            });
        }
        Some(Self {
            hp,
            combat: Combat {
                p_def: damage.p_def_mul,
                m_def: damage.m_def_mul,
                evasion: damage.p_evasion_rate_add,
                crit_rate: damage.p_crit_rate_mul,
                crit_damage: damage.p_crit_damage_mul,
                cast_speed: damage.cast_spd_mul,
                reflect: damage.reflect_dam,
                absorb: damage.effective_absorb_dam(),
            },
            damage: DamageModifierStats::from_modifiers(&damage),
            abnormal: AbnormalResistMods::from_modifiers(&damage),
            traits,
        })
    }
}

impl Passives {
    /// Input rows are already deduplicated by collect_npc_skill_bindings.
    pub(super) fn compile(rows: &[(u32, i32, i32)]) -> Self {
        let mut result = Self::default();
        let mut cache = HashMap::new();
        for &(npc, skill, level) in rows {
            if (4303..=4311).contains(&skill) {
                let list = result.strong.entry(npc).or_default();
                if !list.contains(&skill) {
                    list.push(skill)
                }
            }
            let Some(rule) = cache
                .entry((skill, level))
                .or_insert_with(|| Rank::resolve(skill, level))
            else {
                continue;
            };
            if let Some(mul) = rule.hp.filter(|v| v.is_finite() && *v > 0.) {
                *result.hp.entry(npc).or_insert(1.) *= mul;
            }
            if rule.damage != DamageModifierStats::default() {
                result.damage.entry(npc).or_default().merge(&rule.damage);
            }
            if rule.abnormal != AbnormalResistMods::default() {
                result.abnormal.entry(npc).or_default().merge(&rule.abnormal);
            }
            if rule.combat != Combat::default() {
                result
                    .traits
                    .combat
                    .entry(npc)
                    .or_default()
                    .merge(&rule.combat);
            }
            for term in &rule.traits {
                result.traits.merge(npc, term)
            }
        }
        result
            .hp
            .retain(|_, v| v.is_finite() && *v > 0. && *v != 1.);
        for list in result.strong.values_mut() {
            list.sort_unstable()
        }
        result
    }
    pub(super) fn apply(self, templates: &mut HashMap<u32, Arc<NpcTemplate>>) -> EffectTraits {
        for (id, mul) in self.hp {
            if let Some(t) = templates.get_mut(&id) {
                Arc::make_mut(t).strong_type_max_hp_mul = mul;
            }
        }
        for (id, skills) in self.strong {
            if let Some(t) = templates.get_mut(&id) {
                Arc::make_mut(t).strong_type_skill_ids = skills;
            }
        }
        for (id, mods) in self.damage {
            if let Some(t) = templates.get_mut(&id) {
                Arc::make_mut(t).passive_damage_modifiers = mods;
            }
        }
        for (id, mods) in self.abnormal {
            if let Some(t) = templates.get_mut(&id) {
                Arc::make_mut(t).passive_abnormal_mods = mods;
            }
        }
        for (id, combat) in &self.traits.combat {
            if let Some(t) = templates.get_mut(id) {
                combat.apply(Arc::make_mut(t));
            }
        }
        self.traits
    }
}

#[cfg(test)]
mod tests;
