//! Precompiled control resistance. Capture the actor's combined equipment,
//! passive skills and active support once per profile. The combat worker
//! does not scan item templates, allocate keys or rebuild modifiers per hit.
use l2_cold_world_core::hit_rules::trait_resist_modifier;
use l2_hot_combat_core::EffectStatModifiers;
use l2_world_data::NpcCombatSkill;

#[derive(Clone, Copy, Debug)]
pub(in crate::game_server::bots) struct Resistance {
    held: [f64; 6],
    mental: f64,
    cancel: f64,
}

impl Resistance {
    pub fn new(m: &EffectStatModifiers) -> Self {
        Self {
            held: [
                trait_resist_modifier(m.bleed_resist, m.bleed_vuln_mul),
                trait_resist_modifier(m.poison_resist, m.poison_vuln_mul),
                trait_resist_modifier(m.sleep_resist, m.sleep_vuln_mul),
                trait_resist_modifier(m.root_resist, m.root_vuln_mul),
                trait_resist_modifier(m.stun_resist, m.stun_vuln_mul),
                trait_resist_modifier(0., m.paralyze_vuln_mul),
            ],
            mental: trait_resist_modifier(m.mental_resist, 1.),
            cancel: trait_resist_modifier(m.cancel_resist, 1.),
        }
    }

    pub fn factor(&self, trait_name: &str) -> f64 {
        match trait_name {
            "bleed" => self.held[0],
            "poison" => self.held[1],
            "sleep" => self.held[2],
            "root" => self.held[3],
            "stun" | "shock" => self.held[4],
            "paralyze" => self.held[5],
            "mental" => self.mental,
            "cancel" | "warrior_bane" | "mage_bane" => self.cancel,
            _ => 1.,
        }
    }

    pub fn npc(&self, s: &NpcCombatSkill) -> (f64, f64, Option<f64>) {
        // The cold JS fighter passes its trait modifier, without a
        // separate base-stat roll. The hot C4 actor does include that roll.
        (0., self.factor(family(s)), None)
    }
}

pub(in crate::game_server::bots) fn family(s: &NpcCombatSkill) -> &str {
    s.resist_stat_name
        .strip_suffix("Resist")
        .unwrap_or(&s.effect_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_real_zero_multiplier_is_not_a_missing_stat() {
        let mut m = EffectStatModifiers::default();
        m.apply_stat("stunVuln", 0.5);
        m.apply_stat("stunResist", 40.);
        m.apply_stat("poisonVuln", 0.);
        m.apply_stat("rootResist", 120.);
        let r = Resistance::new(&m);
        assert_eq!(r.factor("stun"), 0.3);
        assert_eq!(r.factor("shock"), 0.3);
        assert_eq!(r.factor("poison"), 0.);
        assert_eq!(r.factor("root"), 0.);
        assert_eq!(r.factor("sleep"), 1.);
    }
}
