//! Keep the bot's paid servitor effects through handoffs. The NPC effect
//! store remains authoritative while a player can dispel or replace them.
use super::*;
use crate::game_server::effects::ActiveEffect;
use l2_hot_combat_core::{EffectKind, EffectStatModifiers, npc_effect_adjusted};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub(in crate::game_server::bots) struct EnchantSpell {
    pub spell: Spell,
    pub effect: Arc<ActiveEffect>,
}

impl EnchantSpell {
    pub fn covered(&self, entries: &[ActiveEffect], wall: u64) -> bool {
        let want = &self.effect;
        entries
            .iter()
            .filter(|e| e.expires_at_ms.is_none_or(|t| t > wall))
            .any(|e| {
                e.id == want.id
                    || (!want.key.is_empty() && e.key == want.key)
                    || (want.stack_family.is_some()
                        && want.stack_family == e.stack_family
                        && e.kind != EffectKind::Debuff
                        && e.stack_order >= want.stack_order)
            })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::game_server::bots) struct Enchantment {
    pub skill: u32,
    pub rank: i32,
    pub release: i64,
    pub until: i64,
    #[serde(skip)]
    pub template: Option<Arc<ActiveEffect>>,
    #[serde(skip)]
    pub range: f64,
    #[serde(skip)]
    pub landed: bool,
}

impl Enchantment {
    pub fn begin(cast: &EnchantSpell, release: i64) -> Self {
        Self {
            skill: cast.spell.id,
            rank: cast.spell.rank,
            release,
            until: release.saturating_add(cast.effect.expires_at_ms.unwrap_or_default() as i64),
            range: cast.spell.range,
            template: Some(std::sync::Arc::clone(&cast.effect)),
            landed: false,
        }
    }
    pub(super) fn restore(&mut self, world: &LoadedWorldData, rewind: i64) -> bool {
        if !js::PET_BUFF_IDS.contains(&(self.skill as i32)) {
            return false;
        }
        let Some(def) = world.skill_def(self.skill) else {
            return false;
        };
        let Some(lv) = def.resolve_level_def(self.rank) else {
            return false;
        };
        let rule = l2_skills_core::skill_rules::resolve_rule(
            self.skill as i32,
            lv.level,
            &def.name,
            lv.power,
            def.buff as f64,
            def.spell,
            def.distance as f64,
        );
        if rule.target != "pet" || lv.level != self.rank {
            return false;
        }
        let Some(effect) =
            crate::game_server::bots::buffs::buff_template(self.skill, def, lv, &rule)
        else {
            return false;
        };
        self.release = self.release.saturating_sub(rewind).max(0);
        self.until = self.until.saturating_sub(rewind).min(
            self.release
                .saturating_add(effect.expires_at_ms.unwrap_or_default() as i64),
        );
        self.range = def.distance.max(0) as f64;
        self.template = Some(Arc::new(effect));
        self.until > self.release
    }
}

impl Life {
    pub(in crate::game_server::bots) fn adjusted(
        &self,
        n: &NpcTemplate,
        at: i64,
    ) -> (CombatView, i64) {
        let mut stats = combat(n);
        if self.enchantments.is_empty() {
            return (stats, swing(n));
        }
        let mut m = EffectStatModifiers::default();
        for e in &self.enchantments {
            if e.release <= at
                && at < e.until
                && let Some(t) = e.template.as_ref()
            {
                for (k, v) in &t.stats {
                    m.apply_stat(k, *v);
                }
            }
        }
        stats.p_atk = npc_effect_adjusted(n.p_atk, m.p_atk_add, m.p_atk_mul, false).max(1.);
        stats.p_def = npc_effect_adjusted(n.p_def, m.p_def_add, m.p_def_mul, false).max(1.);
        stats.m_def = npc_effect_adjusted(n.m_def, m.m_def_add, m.m_def_mul, false).max(1.);
        let speed = npc_effect_adjusted(n.atk_spd as f64, 0., m.p_atk_spd_mul, false).max(1.);
        (stats, calc_melee_atk_time(speed).round().max(250.) as i64)
    }
}
