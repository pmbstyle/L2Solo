#![forbid(unsafe_code)]
//! Chronicle 4 target/PvP/race/undead damage modifiers.
//!
//! Mirrors pre-cutover L2Solo JS `HitRules.targetModifier`,
//! `HitRules.elementVulnStat`/`weaponVulnStat`/`raceStat`,
//! `Attack.hitModifier` and `C4WeaponSA.pvpMultiplier`, plus the NPC
//! `NpcTraits.isUndead` rule. All functions are pure, no dependencies.

use crate::effects::EffectStatModifiers;
use crate::WeaponKind;

/// Minimum character id that identifies a playable player/bot actor in hot
/// combat (pre-cutover JS `C4WeaponSA.pvpMultiplier`: `id >= 2_000_000`;
/// fresh-DB character ids start at 2,000,000 and NPC entity ids stay below).
pub const PLAYABLE_ENTITY_ID_MIN: u32 = 2_000_000;

/// Elemental damage traits whose target weakness stat is `<trait>Vuln`
/// (`HitRules.ELEMENTAL_DAMAGE_TRAITS`).
pub const ELEMENTAL_DAMAGE_TRAITS: [&str; 6] = ["fire", "water", "wind", "earth", "holy", "dark"];

/// Target trait race -> attacker race-bonus stat (`HitRules.PHYSICAL_RACE_STATS`).
pub const PHYSICAL_RACE_STATS: [(&str, &str); 7] = [
    ("animal", "pAtk-animals"),
    ("beast", "pAtk-monsters"),
    ("construct", "pAtk-mcreatures"),
    ("dragon", "pAtk-dragons"),
    ("giant", "pAtk-giants"),
    ("insect", "pAtk-insects"),
    ("plant", "pAtk-plants"),
];

/// Every target vulnerability stat `HitRules.targetModifier` can read
/// (`HitRules.DAMAGE_VULN_STATS`), in the same order as the C4 68-stat
/// catalog's 55..64 block.
pub const DAMAGE_VULN_STAT_KEYS: [&str; 9] = [
    "bowWpnVuln",
    "bluntWpnVuln",
    "daggerWpnVuln",
    "fireVuln",
    "waterVuln",
    "windVuln",
    "earthVuln",
    "holyVuln",
    "darkVuln",
];

/// Attacker target-bonus stats: undead, then the seven race bonuses.
pub const ATTACKER_BONUS_STAT_KEYS: [&str; 8] = [
    "pAtkUndeadMul",
    "pAtk-animals",
    "pAtk-monsters",
    "pAtk-mcreatures",
    "pAtk-dragons",
    "pAtk-giants",
    "pAtk-insects",
    "pAtk-plants",
];

/// PvP damage multiplier stats applied only when attacker and target are both
/// playable (`C4WeaponSA.pvpMultiplier`).
pub const PVP_DAMAGE_STAT_KEYS: [&str; 3] = ["pvpPhysDmg", "pvpPhysSkillsDmg", "pvpMagicalDmg"];

/// Trait resistance additions accumulated by `EffectStatModifiers` for the
/// effect-land and trait-resist consumers (the data-present `*Resist` keys plus
/// the `RESIST_FAMILY_BY_TRAIT` cancel family and elemental traits). The
/// effect-land consumer is a separate D3a slice; this table pins the stat-key
/// domain handled by `apply_stat`.
pub const TRAIT_RESIST_STAT_KEYS: [&str; 13] = [
    "bleedResist",
    "poisonResist",
    "rootResist",
    "sleepResist",
    "mentalResist",
    "stunResist",
    "cancelResist",
    "fireResist",
    "waterResist",
    "windResist",
    "earthResist",
    "holyResist",
    "darkResist",
];

/// The only semantic trait names that matter to `HitRules.targetModifier`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DamageTrait {
    /// No skill trait (normal attack / untraited skill).
    #[default]
    None,
    Bow,
    Dagger,
    Fire,
    Water,
    Wind,
    Earth,
    Holy,
    Dark,
    /// Any other semantic trait (`buff`, `magic`, `detect_weakness`, ...).
    Other,
}

impl DamageTrait {
    /// Resolves a C4 skill semantic trait name exactly as `HitRules` compares
    /// it (case-sensitive lowercase datapack traits).
    #[inline]
    pub fn from_trait_name(name: &str) -> Self {
        match name {
            "" => Self::None,
            "bow" => Self::Bow,
            "dagger" => Self::Dagger,
            "fire" => Self::Fire,
            "water" => Self::Water,
            "wind" => Self::Wind,
            "earth" => Self::Earth,
            "holy" => Self::Holy,
            "dark" => Self::Dark,
            _ => Self::Other,
        }
    }
}

/// Damage channel used to select the attacker's PvP multiplier stat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PvpDamageKind {
    /// Normal melee / bow auto-attack (`pvpPhysDmg`).
    Melee,
    /// Physical skills and blows (`pvpPhysSkillsDmg`).
    PhysicalSkill,
    /// Magic skills and drains (`pvpMagicalDmg`).
    Magic,
}

/// Pre-cutover JS `NpcTraits.isUndead`: the datapack marks undead by the
/// `undead` flag or by race `undead` (L2J `Creature.isUndead`).
#[inline]
pub fn is_undead_trait(undead_flag: bool, race: &str) -> bool {
    undead_flag || race.eq_ignore_ascii_case("undead")
}

/// Pre-cutover JS `C4WeaponSA.pvpMultiplier` playable test.
#[inline]
pub fn is_playable_entity_id(id: u32) -> bool {
    id >= PLAYABLE_ENTITY_ID_MIN
}

/// `HitRules.elementVulnStat(trait)`: a spell's element weakness stat.
#[inline]
pub fn element_vuln_stat(trait_kind: DamageTrait) -> Option<&'static str> {
    match trait_kind {
        DamageTrait::Fire => Some("fireVuln"),
        DamageTrait::Water => Some("waterVuln"),
        DamageTrait::Wind => Some("windVuln"),
        DamageTrait::Earth => Some("earthVuln"),
        DamageTrait::Holy => Some("holyVuln"),
        DamageTrait::Dark => Some("darkVuln"),
        _ => None,
    }
}

/// `HitRules.weaponVulnStat(weaponKind, trait, skill)`: the target weakness
/// stat read by a physical hit.
#[inline]
pub fn weapon_vuln_stat(
    weapon_kind: WeaponKind,
    trait_kind: DamageTrait,
    skill: bool,
) -> Option<&'static str> {
    if trait_kind == DamageTrait::Bow || weapon_kind == WeaponKind::Bow {
        return Some("bowWpnVuln");
    }
    if matches!(weapon_kind, WeaponKind::Blunt | WeaponKind::BigBlunt) {
        return Some("bluntWpnVuln");
    }
    if weapon_kind == WeaponKind::Knife || (skill && trait_kind == DamageTrait::Dagger) {
        return Some("daggerWpnVuln");
    }
    None
}

/// `HitRules.raceStat(race)`: the attacker race-bonus stat for a target race.
#[inline]
pub fn race_stat(race: &str) -> Option<&'static str> {
    let key = race.to_ascii_lowercase();
    PHYSICAL_RACE_STATS
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, stat)| *stat)
}

/// Target/attacker/PvP modifier snapshot copied out of the full stat
/// accumulator (`EffectStatModifiers`) for the hot damage call sites.
///
/// Every field is multiplicative and defaults to 1.0, matching
/// `EffectStats.multiplier(actor, stat, 1)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DamageModifierStats {
    pub p_atk_undead_mul: f64,
    pub p_atk_animals_mul: f64,
    pub p_atk_monsters_mul: f64,
    pub p_atk_mcreatures_mul: f64,
    pub p_atk_dragons_mul: f64,
    pub p_atk_giants_mul: f64,
    pub p_atk_insects_mul: f64,
    pub p_atk_plants_mul: f64,
    pub bow_wpn_vuln_mul: f64,
    pub blunt_wpn_vuln_mul: f64,
    pub dagger_wpn_vuln_mul: f64,
    pub fire_vuln_mul: f64,
    pub water_vuln_mul: f64,
    pub wind_vuln_mul: f64,
    pub earth_vuln_mul: f64,
    pub holy_vuln_mul: f64,
    pub dark_vuln_mul: f64,
    pub pvp_phys_dmg_mul: f64,
    pub pvp_phys_skills_dmg_mul: f64,
    pub pvp_magical_dmg_mul: f64,
    /// Elemental attack attribute imbued on physical hits (`ATTACK_ATTR_*`).
    pub attack_attribute: u8,
}

impl Default for DamageModifierStats {
    fn default() -> Self {
        Self {
            p_atk_undead_mul: 1.0,
            p_atk_animals_mul: 1.0,
            p_atk_monsters_mul: 1.0,
            p_atk_mcreatures_mul: 1.0,
            p_atk_dragons_mul: 1.0,
            p_atk_giants_mul: 1.0,
            p_atk_insects_mul: 1.0,
            p_atk_plants_mul: 1.0,
            bow_wpn_vuln_mul: 1.0,
            blunt_wpn_vuln_mul: 1.0,
            dagger_wpn_vuln_mul: 1.0,
            fire_vuln_mul: 1.0,
            water_vuln_mul: 1.0,
            wind_vuln_mul: 1.0,
            earth_vuln_mul: 1.0,
            holy_vuln_mul: 1.0,
            dark_vuln_mul: 1.0,
            pvp_phys_dmg_mul: 1.0,
            pvp_phys_skills_dmg_mul: 1.0,
            pvp_magical_dmg_mul: 1.0,
            attack_attribute: crate::effects::ATTACK_ATTR_NONE,
        }
    }
}

impl DamageModifierStats {
    /// Extracts the target/PvP modifier subset from a full stat snapshot.
    #[inline]
    pub fn from_modifiers(mods: &EffectStatModifiers) -> Self {
        Self {
            p_atk_undead_mul: mods.p_atk_undead_mul,
            p_atk_animals_mul: mods.p_atk_animals_mul,
            p_atk_monsters_mul: mods.p_atk_monsters_mul,
            p_atk_mcreatures_mul: mods.p_atk_mcreatures_mul,
            p_atk_dragons_mul: mods.p_atk_dragons_mul,
            p_atk_giants_mul: mods.p_atk_giants_mul,
            p_atk_insects_mul: mods.p_atk_insects_mul,
            p_atk_plants_mul: mods.p_atk_plants_mul,
            bow_wpn_vuln_mul: mods.bow_wpn_vuln_mul,
            blunt_wpn_vuln_mul: mods.blunt_wpn_vuln_mul,
            dagger_wpn_vuln_mul: mods.dagger_wpn_vuln_mul,
            fire_vuln_mul: mods.fire_vuln_mul,
            water_vuln_mul: mods.water_vuln_mul,
            wind_vuln_mul: mods.wind_vuln_mul,
            earth_vuln_mul: mods.earth_vuln_mul,
            holy_vuln_mul: mods.holy_vuln_mul,
            dark_vuln_mul: mods.dark_vuln_mul,
            pvp_phys_dmg_mul: mods.pvp_phys_dmg_mul,
            pvp_phys_skills_dmg_mul: mods.pvp_phys_skills_dmg_mul,
            pvp_magical_dmg_mul: mods.pvp_magical_dmg_mul,
            attack_attribute: mods.attack_attribute,
        }
    }

    /// Multiplies another snapshot into this one (NPC passive + active effects).
    #[inline]
    pub fn merge(&mut self, other: &Self) {
        self.p_atk_undead_mul *= other.p_atk_undead_mul;
        self.p_atk_animals_mul *= other.p_atk_animals_mul;
        self.p_atk_monsters_mul *= other.p_atk_monsters_mul;
        self.p_atk_mcreatures_mul *= other.p_atk_mcreatures_mul;
        self.p_atk_dragons_mul *= other.p_atk_dragons_mul;
        self.p_atk_giants_mul *= other.p_atk_giants_mul;
        self.p_atk_insects_mul *= other.p_atk_insects_mul;
        self.p_atk_plants_mul *= other.p_atk_plants_mul;
        self.bow_wpn_vuln_mul *= other.bow_wpn_vuln_mul;
        self.blunt_wpn_vuln_mul *= other.blunt_wpn_vuln_mul;
        self.dagger_wpn_vuln_mul *= other.dagger_wpn_vuln_mul;
        self.fire_vuln_mul *= other.fire_vuln_mul;
        self.water_vuln_mul *= other.water_vuln_mul;
        self.wind_vuln_mul *= other.wind_vuln_mul;
        self.earth_vuln_mul *= other.earth_vuln_mul;
        self.holy_vuln_mul *= other.holy_vuln_mul;
        self.dark_vuln_mul *= other.dark_vuln_mul;
        self.pvp_phys_dmg_mul *= other.pvp_phys_dmg_mul;
        self.pvp_phys_skills_dmg_mul *= other.pvp_phys_skills_dmg_mul;
        self.pvp_magical_dmg_mul *= other.pvp_magical_dmg_mul;
        if other.attack_attribute != crate::effects::ATTACK_ATTR_NONE {
            self.attack_attribute = other.attack_attribute;
        }
    }

    /// Maps `p_attack_attribute` code to the corresponding elemental `DamageTrait`.
    #[inline]
    pub const fn attack_attribute_trait(&self) -> DamageTrait {
        match self.attack_attribute {
            crate::effects::ATTACK_ATTR_FIRE => DamageTrait::Fire,
            crate::effects::ATTACK_ATTR_WATER => DamageTrait::Water,
            crate::effects::ATTACK_ATTR_WIND => DamageTrait::Wind,
            crate::effects::ATTACK_ATTR_EARTH => DamageTrait::Earth,
            crate::effects::ATTACK_ATTR_HOLY => DamageTrait::Holy,
            crate::effects::ATTACK_ATTR_DARK => DamageTrait::Dark,
            _ => DamageTrait::Other,
        }
    }

    /// Target weakness multiplier for a `DAMAGE_VULN_STAT_KEYS` entry (1.0
    /// when the target has no such weakness stat).
    #[inline]
    pub fn target_vuln_mul(&self, stat: &str) -> f64 {
        match stat {
            "bowWpnVuln" => self.bow_wpn_vuln_mul,
            "bluntWpnVuln" => self.blunt_wpn_vuln_mul,
            "daggerWpnVuln" => self.dagger_wpn_vuln_mul,
            "fireVuln" => self.fire_vuln_mul,
            "waterVuln" => self.water_vuln_mul,
            "windVuln" => self.wind_vuln_mul,
            "earthVuln" => self.earth_vuln_mul,
            "holyVuln" => self.holy_vuln_mul,
            "darkVuln" => self.dark_vuln_mul,
            _ => 1.0,
        }
    }

    /// Attacker target-bonus multiplier for an `ATTACKER_BONUS_STAT_KEYS`
    /// entry (1.0 when the attacker has no such bonus stat).
    #[inline]
    pub fn attacker_bonus_mul(&self, stat: &str) -> f64 {
        match stat {
            "pAtkUndeadMul" => self.p_atk_undead_mul,
            "pAtk-animals" => self.p_atk_animals_mul,
            "pAtk-monsters" => self.p_atk_monsters_mul,
            "pAtk-mcreatures" => self.p_atk_mcreatures_mul,
            "pAtk-dragons" => self.p_atk_dragons_mul,
            "pAtk-giants" => self.p_atk_giants_mul,
            "pAtk-insects" => self.p_atk_insects_mul,
            "pAtk-plants" => self.p_atk_plants_mul,
            _ => 1.0,
        }
    }

    /// Attacker PvP multiplier for one damage channel.
    #[inline]
    pub fn pvp_damage_mul(&self, kind: PvpDamageKind) -> f64 {
        match kind {
            PvpDamageKind::Melee => self.pvp_phys_dmg_mul,
            PvpDamageKind::PhysicalSkill => self.pvp_phys_skills_dmg_mul,
            PvpDamageKind::Magic => self.pvp_magical_dmg_mul,
        }
    }
}

/// Hit description for `HitRules.targetModifier` (`Attack.hitModifier`).
#[derive(Debug, Clone, Copy)]
pub struct TargetModifierHit<'a> {
    pub magic: bool,
    pub skill: bool,
    pub trait_name: &'a str,
    pub weapon_kind: WeaponKind,
    /// Target trait race string (`Npc.fetchRace`; empty/unknown for players).
    pub race: &'a str,
    pub undead: bool,
}

/// Pre-cutover JS `HitRules.targetModifier(hit, targetMul, attackerMul)`,
/// resolving `targetMul`/`attackerMul` from the two snapshots.
pub fn target_modifier(
    hit: TargetModifierHit<'_>,
    target: &DamageModifierStats,
    attacker: &DamageModifierStats,
) -> f64 {
    target_modifier_from_parts(
        hit.magic,
        hit.skill,
        DamageTrait::from_trait_name(hit.trait_name),
        hit.weapon_kind,
        race_stat(hit.race),
        hit.undead,
        target,
        attacker,
    )
}

/// `HitRules.targetModifier` with the trait and race bonus stat pre-resolved,
/// used by the hot hit paths (no per-hit string allocation).
#[allow(clippy::too_many_arguments)]
pub fn target_modifier_from_parts(
    magic: bool,
    skill: bool,
    trait_kind: DamageTrait,
    weapon_kind: WeaponKind,
    race_bonus_stat: Option<&str>,
    undead: bool,
    target: &DamageModifierStats,
    attacker: &DamageModifierStats,
) -> f64 {
    if magic {
        return element_vuln_stat(trait_kind)
            .map(|stat| target.target_vuln_mul(stat))
            .unwrap_or(1.0);
    }
    let mut modifier = weapon_vuln_stat(weapon_kind, trait_kind, skill)
        .map(|stat| target.target_vuln_mul(stat))
        .unwrap_or(1.0);
    if let Some(stat) = element_vuln_stat(trait_kind)
        .or_else(|| element_vuln_stat(attacker.attack_attribute_trait()))
    {
        modifier *= target.target_vuln_mul(stat);
    }
    if undead {
        modifier *= attacker.attacker_bonus_mul("pAtkUndeadMul");
    }
    if let Some(stat) = race_bonus_stat {
        modifier *= attacker.attacker_bonus_mul(stat);
    }
    modifier
}

/// Pre-cutover JS `C4WeaponSA.pvpMultiplier(actor, target, kind)`: the
/// attacker's PvP damage stat applies only when both sides are playable.
#[inline]
pub fn pvp_multiplier(
    attacker_playable: bool,
    target_playable: bool,
    kind: PvpDamageKind,
    attacker: &DamageModifierStats,
) -> f64 {
    if attacker_playable && target_playable {
        attacker.pvp_damage_mul(kind)
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mods_with_stat(key: &str, value: f64) -> DamageModifierStats {
        let mut mods = EffectStatModifiers::default();
        mods.apply_stat(key, value);
        DamageModifierStats::from_modifiers(&mods)
    }

    #[test]
    fn target_modifier_matches_js_hit_rules_matrix() {
        let none = DamageModifierStats::default();
        // Unknown/non-elemental magic trait and unarmed physical hit: 1.0.
        assert_eq!(
            target_modifier(
                TargetModifierHit {
                    magic: true,
                    skill: true,
                    trait_name: "buff",
                    weapon_kind: WeaponKind::Sword,
                    race: "",
                    undead: false
                },
                &none,
                &none,
            ),
            1.0
        );
        assert_eq!(
            target_modifier(
                TargetModifierHit {
                    magic: false,
                    skill: false,
                    trait_name: "",
                    weapon_kind: WeaponKind::Sword,
                    race: "humanoid",
                    undead: false
                },
                &none,
                &none,
            ),
            1.0
        );

        // Magic element weakness: fireVuln 1.2 scales only the fire trait.
        let target = mods_with_stat("fireVuln", 1.2);
        for (trait_name, expected) in [
            ("fire", 1.2),
            ("water", 1.0),
            ("wind", 1.0),
            ("earth", 1.0),
            ("holy", 1.0),
            ("dark", 1.0),
        ] {
            let got = target_modifier(
                TargetModifierHit {
                    magic: true,
                    skill: true,
                    trait_name,
                    weapon_kind: WeaponKind::Sword,
                    race: "",
                    undead: false,
                },
                &target,
                &none,
            );
            assert!(
                (got - expected).abs() < 1e-12,
                "magic trait {trait_name}: {got}"
            );
        }

        // Physical weapon vulnerability selection: bow, blunt/big blunt, knife,
        // and the skill-trait dagger path; dual/sword/unarmed read no weapon vuln.
        let target = DamageModifierStats {
            bow_wpn_vuln_mul: 1.5,
            blunt_wpn_vuln_mul: 1.3,
            dagger_wpn_vuln_mul: 0.7,
            ..DamageModifierStats::default()
        };
        let phys = |weapon_kind, trait_name, skill| {
            target_modifier(
                TargetModifierHit {
                    magic: false,
                    skill,
                    trait_name,
                    weapon_kind,
                    race: "",
                    undead: false,
                },
                &target,
                &none,
            )
        };
        assert_eq!(phys(WeaponKind::Bow, "", false), 1.5);
        assert_eq!(phys(WeaponKind::Sword, "bow", true), 1.5);
        assert_eq!(phys(WeaponKind::Blunt, "", false), 1.3);
        assert_eq!(phys(WeaponKind::BigBlunt, "", false), 1.3);
        assert_eq!(phys(WeaponKind::Knife, "", false), 0.7);
        assert_eq!(phys(WeaponKind::Sword, "dagger", true), 0.7);
        assert_eq!(phys(WeaponKind::Sword, "dagger", false), 1.0);
        assert_eq!(phys(WeaponKind::Dual, "", false), 1.0);
        assert_eq!(phys(WeaponKind::Unarmed, "", false), 1.0);

        // Undead bonus: pAtkUndeadMul 1.3 on an undead target only.
        let attacker = mods_with_stat("pAtkUndeadMul", 1.3);
        let hit = |undead| TargetModifierHit {
            magic: false,
            skill: false,
            trait_name: "",
            weapon_kind: WeaponKind::Sword,
            race: "undead",
            undead,
        };
        assert_eq!(target_modifier(hit(true), &none, &attacker), 1.3);
        assert_eq!(target_modifier(hit(false), &none, &attacker), 1.0);
    }

    #[test]
    fn target_modifier_applies_race_bonuses_and_composes_terms() {
        let none = DamageModifierStats::default();
        for (race, key) in PHYSICAL_RACE_STATS {
            let attacker = mods_with_stat(key, 1.5);
            let got = target_modifier(
                TargetModifierHit {
                    magic: false,
                    skill: false,
                    trait_name: "",
                    weapon_kind: WeaponKind::Sword,
                    race,
                    undead: false,
                },
                &none,
                &attacker,
            );
            assert!((got - 1.5).abs() < 1e-12, "race {race} -> {key}: {got}");
        }
        // Unmapped target races read no race bonus.
        for race in ["humanoid", "undead", "demonic", "castle_guard", ""] {
            let attacker = mods_with_stat("pAtk-animals", 1.5);
            assert_eq!(
                target_modifier(
                    TargetModifierHit {
                        magic: false,
                        skill: false,
                        trait_name: "",
                        weapon_kind: WeaponKind::Sword,
                        race,
                        undead: false
                    },
                    &none,
                    &attacker,
                ),
                1.0,
                "unmapped race {race}"
            );
        }
        // Race lookup is case-insensitive like `String(race).toLowerCase()`.
        assert_eq!(race_stat("Animal"), Some("pAtk-animals"));
        assert_eq!(race_stat("beast"), Some("pAtk-monsters"));
        assert_eq!(race_stat("mcreatures"), None);

        // Composition: dagger vulnerability x undead x animal bonus.
        let target = DamageModifierStats {
            dagger_wpn_vuln_mul: 0.7,
            ..DamageModifierStats::default()
        };
        let mut attacker = mods_with_stat("pAtkUndeadMul", 1.3);
        attacker.merge(&mods_with_stat("pAtk-animals", 1.5));
        let got = target_modifier(
            TargetModifierHit {
                magic: false,
                skill: false,
                trait_name: "",
                weapon_kind: WeaponKind::Knife,
                race: "animal",
                undead: true,
            },
            &target,
            &attacker,
        );
        assert!((got - 0.7 * 1.3 * 1.5).abs() < 1e-12, "composition: {got}");
    }

    #[test]
    fn pvp_multiplier_only_applies_between_playable_actors() {
        let attacker = DamageModifierStats {
            pvp_phys_dmg_mul: 1.05,
            pvp_phys_skills_dmg_mul: 1.07,
            pvp_magical_dmg_mul: 1.09,
            ..DamageModifierStats::default()
        };
        assert_eq!(
            pvp_multiplier(true, true, PvpDamageKind::Melee, &attacker),
            1.05
        );
        assert_eq!(
            pvp_multiplier(true, true, PvpDamageKind::PhysicalSkill, &attacker),
            1.07
        );
        assert_eq!(
            pvp_multiplier(true, true, PvpDamageKind::Magic, &attacker),
            1.09
        );
        // NPC attacker or NPC target never applies the PvP stat.
        assert_eq!(
            pvp_multiplier(false, true, PvpDamageKind::Melee, &attacker),
            1.0
        );
        assert_eq!(
            pvp_multiplier(true, false, PvpDamageKind::PhysicalSkill, &attacker),
            1.0
        );
        assert_eq!(
            pvp_multiplier(false, false, PvpDamageKind::Magic, &attacker),
            1.0
        );
        // The identity attacker never scales damage; there is no blanket PvP halving.
        assert_eq!(
            pvp_multiplier(
                true,
                true,
                PvpDamageKind::Melee,
                &DamageModifierStats::default()
            ),
            1.0
        );

        // Pre-cutover JS id threshold: first DB character id 2,000,000 is playable,
        // NPC ids below it are not.
        assert!(!is_playable_entity_id(1));
        assert!(!is_playable_entity_id(1_999_999));
        assert!(is_playable_entity_id(2_000_000));
        assert!(is_playable_entity_id(2_100_000));
    }

    #[test]
    fn undead_trait_and_damage_trait_parsing_match_js() {
        // NpcTraits.isUndead: undead flag OR race 'undead'.
        assert!(is_undead_trait(true, "humanoid"));
        assert!(is_undead_trait(false, "undead"));
        assert!(is_undead_trait(false, "Undead"));
        assert!(is_undead_trait(true, "undead"));
        assert!(!is_undead_trait(false, "demonic"));
        assert!(!is_undead_trait(false, ""));

        // HitRules trait checks are exact lowercase comparisons.
        assert_eq!(DamageTrait::from_trait_name(""), DamageTrait::None);
        assert_eq!(DamageTrait::from_trait_name("bow"), DamageTrait::Bow);
        assert_eq!(DamageTrait::from_trait_name("dagger"), DamageTrait::Dagger);
        assert_eq!(DamageTrait::from_trait_name("fire"), DamageTrait::Fire);
        assert_eq!(DamageTrait::from_trait_name("dark"), DamageTrait::Dark);
        assert_eq!(DamageTrait::from_trait_name("buff"), DamageTrait::Other);
        assert_eq!(DamageTrait::from_trait_name("Fire"), DamageTrait::Other);

        // Element weakness table covers the six damage elements only.
        assert_eq!(element_vuln_stat(DamageTrait::Fire), Some("fireVuln"));
        assert_eq!(element_vuln_stat(DamageTrait::Dark), Some("darkVuln"));
        assert_eq!(element_vuln_stat(DamageTrait::Bow), None);
        assert_eq!(element_vuln_stat(DamageTrait::None), None);
    }

    #[test]
    fn attack_attribute_scales_physical_hits_by_target_element_vuln() {
        let holy_attacker = mods_with_stat("attackAttrHoly", 1.0);
        let neutral_attacker = DamageModifierStats::default();
        let weak_to_holy = mods_with_stat("holyVuln", 1.25);
        let resistant_to_holy = mods_with_stat("holyVuln", 0.7);
        let hit = TargetModifierHit {
            magic: false,
            skill: false,
            trait_name: "physical",
            weapon_kind: WeaponKind::Sword,
            race: "",
            undead: false,
        };
        assert!((target_modifier(hit, &weak_to_holy, &holy_attacker) - 1.25).abs() < 1e-12);
        assert!((target_modifier(hit, &resistant_to_holy, &holy_attacker) - 0.7).abs() < 1e-12);
        assert!((target_modifier(hit, &weak_to_holy, &neutral_attacker) - 1.0).abs() < 1e-12);
        let mut merged = neutral_attacker;
        merged.merge(&holy_attacker);
        assert_eq!(merged.attack_attribute_trait(), DamageTrait::Holy);
    }
}
