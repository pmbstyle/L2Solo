//! Runtime prerequisites are compiled from a learned rank. The same
//! checks gate planning, the inventory debit, and damage at impact.
use super::super::{companions::orders::Overlay, living_world::BotState, loot::Bag};
use crate::{data_loader::SkillLevelDef, game_server::skills::skill_item_requirement};
use l2_hot_combat_core::{calc_death_link_power, calc_fatal_power};
use l2_skills_core::skill_rules::SkillSemantic;

#[derive(Default)]
pub(in crate::game_server::bots) struct Aim<'a> {
    // No heading is available in the cold world.
    pub behind: bool,
    pub avoid_area: bool,
    pub undead: bool,
    pub expenses: Option<&'a Bag>,
    pub distance: f64,
    pub pvp: bool,
    pub raid: bool,
    pub charges: u8,
    pub control: l2_hot_combat_core::EffectImpairments,
    pub party: Option<bool>,
    pub party_attack_seed: Option<u64>,
    /// Current target HP, physical defence and magical defence.
    pub opponent: Option<(f64, f64, f64)>,
    pub terms: Option<&'a crate::game_server::damage_modifiers::TargetHitTerms>,
    pub policy: Option<&'a Overlay>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Curve {
    #[default]
    Normal,
    DeathLink,
    Fatal,
}

#[derive(Clone, Copy, Debug, Default)]
pub(in crate::game_server::bots) struct Conditions {
    pub flow: super::charges::Flow,
    pub area: Option<super::Area>,
    pub blow: Option<crate::game_server::blow_skills::Blow>,
    pub lethal: Option<l2_skills_core::skill_rules::LethalDef>,
    pub item: u32,
    pub arrow: bool,
    pub count: u16,
    pub undead: bool,
    curve: Curve,
}

impl Conditions {
    pub(super) fn learned(rule: &SkillSemantic, level: &SkillLevelDef) -> Option<Self> {
        let (item, count) = skill_item_requirement(rule, level);
        // Do not treat scrolls, summoning crystals or generic non-damage
        // casts as ordinary weapons. An incomplete cost is never free.
        if (item != 0 || count != 0)
            && (item == 0 || item == 57 || count <= 0 || rule.skill_type != "damage")
        {
            return None;
        }
        Some(Self {
            flow: super::charges::Flow::from_rule(rule, level.power),
            area: super::Area::compile(rule),
            blow: (rule.skill_type == "blow")
                .then(|| crate::game_server::blow_skills::Blow::compile(rule)),
            lethal: rule
                .lethal
                .filter(|d| !matches!(d, l2_skills_core::skill_rules::LethalDef::Disabled)),
            item,
            arrow: item == 0 && crate::game_server::skill_requirements::requires_bow_arrow(rule),
            count: count.try_into().ok()?,
            undead: rule.undead_only,
            curve: match rule.skill_type.as_str() {
                "deathLink" => Curve::DeathLink,
                "fatal" => Curve::Fatal,
                _ => Curve::Normal,
            },
        })
    }

    #[inline]
    pub fn dynamic(self) -> bool {
        self.curve != Curve::Normal
    }

    #[inline]
    pub fn power(self, base: f64, hp: f64, max_hp: f64) -> f64 {
        match self.curve {
            Curve::Normal => base,
            Curve::DeathLink => calc_death_link_power(base, hp, max_hp),
            Curve::Fatal => calc_fatal_power(base, hp, max_hp),
        }
    }

    // Resolve against current equipment at both selection and release.
    // Double Shot still costs one arrow. Its own MP cost replaces bow MP.
    #[inline]
    fn requirement(self, b: &BotState) -> (u32, i64) {
        if self.arrow {
            (b.profile.as_ref().map_or(0, |p| p.ammo.arrow), 1)
        } else {
            (self.item, i64::from(self.count))
        }
    }

    #[inline]
    pub fn stocked(self, b: &BotState, spent: Option<&Bag>) -> bool {
        let (id, n) = self.requirement(b);
        n == 0 || (id != 0 && b.spare(id) + spent.map_or(0, |d| d.amount(id)) >= n)
    }

    // MP and shots cost at start. Reagents cost at release, after the
    // target, range and line of sight have been checked again. This follows
    // SkillItemRequirements and Attack.shouldConsumeSkillItems in JS.
    pub fn pay(self, b: &BotState, spent: &mut Bag, undead: bool) -> bool {
        let (id, n) = self.requirement(b);
        (!self.undead || undead) && (n == 0 || spent.spend(b, id, n))
    }

    #[inline]
    pub fn release(self, b: &mut BotState, undead: bool) -> bool {
        if self.item == 0 && !self.arrow {
            return !self.undead || undead;
        }
        let mut spent = Bag::default();
        if !self.pay(b, &mut spent, undead) {
            return false;
        }
        b.spend_bag(spent);
        true
    }
}
