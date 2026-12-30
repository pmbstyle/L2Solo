#![forbid(unsafe_code)]

//! Canonical C4 monster combat skill selection (`NpcCombatChoice.js`) directly
//! over `StaticWorldData`'s `NpcCombatSkill` slices.

use crate::rng::ColdRng;
use l2_world_data::{
    NpcCombatSkill, CHOICE_AI_ARCHER, CHOICE_AI_BALANCED, CHOICE_AI_FIGHTER, CHOICE_AI_MAGE,
    CHOICE_AI_NONE, NPC_SKILL_FLAG_BUFF_EFFECT, NPC_SKILL_FLAG_HAS_EFFECT, NPC_SKILL_FLAG_HOT,
    NPC_SKILL_FLAG_SPELL, SKILL_CAT_DAMAGE, SKILL_CAT_DEBUFF, SKILL_CAT_HARD_CONTROL,
    SKILL_CAT_HEAL, SKILL_CAT_MUTE, SKILL_CAT_ROOT, SKILL_CAT_SLEEP, SKILL_TARGET_ENEMY,
    SKILL_TARGET_FRIENDLY, SKILL_TARGET_SELF,
};

pub const DEBUFF_GAP_MS: f64 = 6000.0;

#[derive(Debug, Clone, Copy, Default)]
pub struct TargetImpairments {
    pub disabled: bool,
    pub rooted: bool,
    pub silenced: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectedActionKind {
    Buff,
    HardControl,
    Sleep,
    Root,
    Mute,
    Debuff,
    Damage,
}

impl SelectedActionKind {
    #[inline]
    pub fn from_cat(cat: u8) -> Self {
        match cat {
            SKILL_CAT_HARD_CONTROL => Self::HardControl,
            SKILL_CAT_SLEEP => Self::Sleep,
            SKILL_CAT_ROOT => Self::Root,
            SKILL_CAT_MUTE => Self::Mute,
            SKILL_CAT_DEBUFF => Self::Debuff,
            _ => Self::Damage,
        }
    }

    #[inline]
    pub fn as_code(self) -> u8 {
        match self {
            Self::Buff => 6,
            Self::HardControl => SKILL_CAT_HARD_CONTROL,
            Self::Sleep => SKILL_CAT_SLEEP,
            Self::Root => SKILL_CAT_ROOT,
            Self::Mute => SKILL_CAT_MUTE,
            Self::Debuff => SKILL_CAT_DEBUFF,
            Self::Damage => SKILL_CAT_DAMAGE,
        }
    }
}

/// Maps a raw `data/Npcs/ai.json` label to `l2_world_data::CHOICE_AI_*`.
/// Matches canonical C4 (`NpcCombatChoice.aiTypeOfModel`): `corpse` and
/// `healer` fight as `balanced`; missing or unknown labels yield `CHOICE_AI_NONE`.
#[inline]
pub fn parse_npc_ai_type(label: Option<&str>) -> u8 {
    let Some(raw) = label.map(str::trim) else {
        return CHOICE_AI_NONE;
    };
    if raw.eq_ignore_ascii_case("fighter") {
        CHOICE_AI_FIGHTER
    } else if raw.eq_ignore_ascii_case("mage") {
        CHOICE_AI_MAGE
    } else if raw.eq_ignore_ascii_case("balanced")
        || raw.eq_ignore_ascii_case("corpse")
        || raw.eq_ignore_ascii_case("healer")
    {
        CHOICE_AI_BALANCED
    } else if raw.eq_ignore_ascii_case("archer") {
        CHOICE_AI_ARCHER
    } else {
        CHOICE_AI_NONE
    }
}

/// Exact `NpcCombatChoice.aiTypeFor(explicit, skills, attackRadius)`.
pub fn ai_type_for(explicit_ai: u8, skills: &[NpcCombatSkill], attack_radius: f64) -> u8 {
    if explicit_ai <= CHOICE_AI_ARCHER && explicit_ai != CHOICE_AI_NONE {
        return explicit_ai;
    }
    let caster = skills.iter().any(|sk| {
        sk.target_kind == SKILL_TARGET_ENEMY
            && (sk.flags & NPC_SKILL_FLAG_SPELL) != 0
            && sk.distance >= 200.0
            && (sk.flags & NPC_SKILL_FLAG_HAS_EFFECT) == 0
    });
    if caster {
        return CHOICE_AI_MAGE;
    }
    if attack_radius.is_finite() && attack_radius >= 200.0 {
        return CHOICE_AI_ARCHER;
    }
    CHOICE_AI_FIGHTER
}

/// Exact `NpcCombatChoice.chance(skill, kind, aiType, targetAiType)`.
#[inline]
pub fn skill_chance(distance: f64, category: u8, ai_type: u8, target_ai_type: u8) -> f64 {
    let close_range = distance < 200.0;
    match category {
        SKILL_CAT_HARD_CONTROL => {
            if close_range {
                10.0
            } else {
                7.0
            }
        }
        SKILL_CAT_SLEEP => 1.0,
        SKILL_CAT_ROOT => 8.0,
        SKILL_CAT_MUTE => {
            if target_ai_type == CHOICE_AI_MAGE || target_ai_type == CHOICE_AI_BALANCED {
                8.0
            } else {
                3.0
            }
        }
        SKILL_CAT_DEBUFF => {
            let mut value = 5.0;
            if ai_type == CHOICE_AI_FIGHTER
                && (target_ai_type == CHOICE_AI_MAGE || target_ai_type == CHOICE_AI_ARCHER)
            {
                value = 3.0;
            }
            if ai_type == CHOICE_AI_MAGE && target_ai_type != CHOICE_AI_MAGE {
                value = 4.0;
            }
            if close_range {
                value += 3.0;
            }
            value
        }
        _ => match ai_type {
            CHOICE_AI_MAGE => {
                if close_range {
                    35.0
                } else {
                    25.0
                }
            }
            CHOICE_AI_BALANCED => {
                if close_range {
                    12.0
                } else if target_ai_type == CHOICE_AI_MAGE {
                    2.0
                } else {
                    5.0
                }
            }
            CHOICE_AI_ARCHER => {
                if close_range {
                    12.0
                } else {
                    3.0
                }
            }
            _ => {
                if close_range {
                    12.0
                } else if target_ai_type == CHOICE_AI_MAGE {
                    1.0
                } else {
                    3.0
                }
            }
        },
    }
}

/// Exact `NpcCombatChoice.select(...)` over a monster's `NpcCombatSkill` list.
/// Returns `Some((skill_index, kind))` or `None` for normal weapon hit.
#[allow(clippy::too_many_arguments)]
pub fn select_skill<R, FUsable, FHasBuff>(
    skills: &[NpcCombatSkill],
    mob_hp: f64,
    mob_max_hp: f64,
    has_target: bool,
    impairments: TargetImpairments,
    ai_type: u8,
    target_ai_type: u8,
    debuff_ready: bool,
    mut is_usable: FUsable,
    mut has_buff: FHasBuff,
    rng: &mut R,
) -> Option<(usize, SelectedActionKind)>
where
    R: ColdRng,
    FUsable: FnMut(&NpcCombatSkill) -> bool,
    FHasBuff: FnMut(&str) -> bool,
{
    for (idx, sk) in skills.iter().enumerate() {
        if sk.target_kind == SKILL_TARGET_SELF && (sk.flags & NPC_SKILL_FLAG_BUFF_EFFECT) != 0 {
            if is_usable(sk)
                && !has_buff(&sk.effect_name)
                && ((sk.flags & NPC_SKILL_FLAG_HOT) == 0 || mob_hp < mob_max_hp)
            {
                return Some((idx, SelectedActionKind::Buff));
            }
        }
    }
    if !has_target {
        return None;
    }

    let order: [(u8, bool); 6] = [
        (SKILL_CAT_HARD_CONTROL, !impairments.disabled),
        (SKILL_CAT_SLEEP, !impairments.disabled),
        (SKILL_CAT_ROOT, !impairments.rooted),
        (SKILL_CAT_MUTE, !impairments.silenced),
        (SKILL_CAT_DEBUFF, debuff_ready),
        (SKILL_CAT_DAMAGE, true),
    ];

    for (cat, allowed) in order {
        if !allowed {
            continue;
        }
        for (idx, sk) in skills.iter().enumerate() {
            if sk.target_kind != SKILL_TARGET_ENEMY || sk.category != cat {
                continue;
            }
            if is_usable(sk)
                && rng.next_f64() * 100.0 <= skill_chance(sk.distance, cat, ai_type, target_ai_type)
            {
                return Some((idx, SelectedActionKind::from_cat(cat)));
            }
        }
    }
    None
}

/// Selects a usable ally-heal skill (`SKILL_CAT_HEAL`) only when `ally_hp_ratio`
/// is strictly below `hp_threshold` (C4 raid healer threshold is `0.50`).
#[inline]
pub fn select_heal_skill<FUsable>(
    skills: &[NpcCombatSkill],
    ally_hp_ratio: f64,
    hp_threshold: f64,
    mut is_usable: FUsable,
) -> Option<usize>
where
    FUsable: FnMut(&NpcCombatSkill) -> bool,
{
    if !ally_hp_ratio.is_finite()
        || !hp_threshold.is_finite()
        || ally_hp_ratio < 0.0
        || ally_hp_ratio >= hp_threshold
    {
        return None;
    }
    skills.iter().position(|sk| {
        sk.category == SKILL_CAT_HEAL
            && (sk.target_kind == SKILL_TARGET_FRIENDLY || sk.target_kind == SKILL_TARGET_SELF)
            && is_usable(sk)
    })
}

/// Selects a raid healer's target among eligible living party members strictly
/// below `hp_threshold` (`0.50`): the living leader (boss) takes priority when
/// wounded below the threshold; otherwise the lowest HP-ratio ally (tie-broken
/// by lowest entity ID) is chosen. Returns `None` when everyone is at or above
/// `hp_threshold` (including `100%` HP).
#[inline]
pub fn select_raid_healer_target(
    leader: Option<(u32, f64)>,
    allies: &[(u32, f64)],
    hp_threshold: f64,
) -> Option<u32> {
    if !hp_threshold.is_finite() || hp_threshold <= 0.0 {
        return None;
    }
    if let Some((leader_id, ratio)) = leader {
        if ratio.is_finite() && ratio >= 0.0 && ratio < hp_threshold {
            return Some(leader_id);
        }
    }
    let mut best: Option<(u32, f64)> = None;
    for &(ally_id, ratio) in allies {
        if !ratio.is_finite() || ratio < 0.0 || ratio >= hp_threshold {
            continue;
        }
        let replace = match best {
            None => true,
            Some((best_id, best_ratio)) => {
                ratio < best_ratio || ((ratio - best_ratio).abs() <= f64::EPSILON && ally_id < best_id)
            }
        };
        if replace {
            best = Some((ally_id, ratio));
        }
    }
    best.map(|(id, _)| id)
}

/// Raid minion AI role inferred from template AI type and combat skills
/// (zero hardcoded NPC IDs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RaidMinionRole {
    /// Carries an ally/self heal skill: empty `SEE_SPELL` handler (0 hate, 0 counter).
    Healer,
    /// Ranged physical minion: receives standard `SEE_SPELL` hate, no `raid_fighter` counter.
    Archer,
    /// Caster minion: receives standard `SEE_SPELL` hate, no `raid_fighter` counter.
    Wizard,
    /// Melee minion: receives standard `SEE_SPELL` hate and `1/15` physical special counter.
    Fighter,
}

/// Classifies a raid minion's `SEE_SPELL` role from its explicit `ai_type` and
/// loaded combat skills.
#[inline]
pub fn classify_raid_minion_role(ai_type: u8, skills: &[NpcCombatSkill]) -> RaidMinionRole {
    if skills.iter().any(|sk| {
        sk.category == SKILL_CAT_HEAL
            && (sk.target_kind == SKILL_TARGET_FRIENDLY || sk.target_kind == SKILL_TARGET_SELF)
    }) {
        return RaidMinionRole::Healer;
    }
    if ai_type == CHOICE_AI_ARCHER
        || skills.iter().any(|sk| {
            sk.target_kind == SKILL_TARGET_ENEMY
                && sk.category == SKILL_CAT_DAMAGE
                && (sk.flags & NPC_SKILL_FLAG_SPELL) == 0
                && sk.distance >= 200.0
        })
    {
        return RaidMinionRole::Archer;
    }
    if ai_type == CHOICE_AI_MAGE
        || skills.iter().any(|sk| {
            sk.target_kind == SKILL_TARGET_ENEMY
                && sk.category == SKILL_CAT_DAMAGE
                && (sk.flags & NPC_SKILL_FLAG_SPELL) != 0
                && sk.distance >= 200.0
        })
    {
        return RaidMinionRole::Wizard;
    }
    RaidMinionRole::Fighter
}

/// Converts a raid boss or raid minion `SEE_SPELL` effect-point reaction into
/// the server's normalized `npc_hate` scale (`1.0` hate = `200.0` desire units,
/// matching `scaled_direct_damage_hate` where direct damage uses `100 / (lv + 7)`).
#[inline]
pub fn raid_see_spell_hate(effect_point: f64, target_max_hp: f64, is_boss: bool) -> f64 {
    if !effect_point.is_finite()
        || !target_max_hp.is_finite()
        || effect_point <= 0.0
        || target_max_hp <= 0.0
    {
        return 0.0;
    }
    // Boss uses 4000 * 150 / 200 = 3000; minion uses 2000 * 150 / 200 = 1500.
    let coeff = if is_boss { 3_000.0 } else { 1_500.0 };
    let hate = (effect_point / target_max_hp) * coeff;
    if hate.is_finite() && hate > 0.0 {
        hate
    } else {
        0.0
    }
}

/// Canonical `1/15` roll used by raid fighter minions on `PARTY_ATTACKED` and
/// `SEE_SPELL` when their current target acts (`roll` in `[0, 1)`).
#[inline]
pub fn should_raid_fighter_use_skill(roll_0_to_1: f64) -> bool {
    roll_0_to_1.is_finite()
        && roll_0_to_1 >= 0.0
        && roll_0_to_1 < 1.0
        && (roll_0_to_1 * 15.0).floor() == 0.0
}

/// Selects the first usable enemy-targeted physical special skill (`SKILL_CAT_DAMAGE`
/// without `NPC_SKILL_FLAG_SPELL`).
#[inline]
pub fn select_physical_special_skill<FUsable>(
    skills: &[NpcCombatSkill],
    mut is_usable: FUsable,
) -> Option<usize>
where
    FUsable: FnMut(&NpcCombatSkill) -> bool,
{
    skills.iter().position(|sk| {
        sk.target_kind == SKILL_TARGET_ENEMY
            && sk.category == SKILL_CAT_DAMAGE
            && (sk.flags & NPC_SKILL_FLAG_SPELL) == 0
            && is_usable(sk)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(self_id: u32, category: u8, target_kind: u8, consumed_mp: f64) -> NpcCombatSkill {
        NpcCombatSkill {
            self_id,
            level: 1,
            target_kind,
            category,
            flags: NPC_SKILL_FLAG_SPELL,
            vuln_idx: 0,
            resist_stat_code: 0,
            consumed_mp,
            power: 500.0,
            hit_time_ms: 2000.0,
            reuse_ms: 0.0,
            distance: 700.0,
            raw_distance: 700.0,
            duration_ms: 0.0,
            magic_level: 0.0,
            level_depend: 0.0,
            eff_level_depend: 0.0,
            base_land_rate: 100.0,
            dot_count: 0,
            dot_interval_ms: 0.0,
            dot_damage: 0.0,
            effect_name: String::new(),
            resist_stat_name: String::new(),
            vuln_stat_name: String::new(),
            buff_muls: [0.0; 7],
            buff_adds: [0.0; 3],
        }
    }

    #[test]
    fn select_heal_skill_respects_threshold_and_usability() {
        let skills = vec![
            skill(4743, SKILL_CAT_DAMAGE, SKILL_TARGET_ENEMY, 18.0),
            skill(4783, SKILL_CAT_HEAL, SKILL_TARGET_FRIENDLY, 34.0),
        ];
        // Positive control: strictly below 50% selects the friendly heal skill.
        assert_eq!(
            select_heal_skill(&skills, 0.49, 0.50, |sk| sk.consumed_mp <= 50.0),
            Some(1)
        );
        // Negative controls: at/above 50%, NaN, negative ratio, or unusable MP return None.
        assert_eq!(
            select_heal_skill(&skills, 0.50, 0.50, |sk| sk.consumed_mp <= 50.0),
            None
        );
        assert_eq!(
            select_heal_skill(&skills, 0.85, 0.50, |sk| sk.consumed_mp <= 50.0),
            None
        );
        assert_eq!(
            select_heal_skill(&skills, f64::NAN, 0.50, |_| true),
            None
        );
        assert_eq!(
            select_heal_skill(&skills, -0.1, 0.50, |_| true),
            None
        );
        assert_eq!(
            select_heal_skill(&skills, 0.30, 0.50, |sk| sk.consumed_mp <= 10.0),
            None
        );
    }

    #[test]
    fn raid_healer_target_prioritizes_boss_then_lowest_ally_below_threshold() {
        // Boss below 50% always beats a lower-HP minion.
        assert_eq!(
            select_raid_healer_target(Some((10, 0.49)), &[(20, 0.10), (30, 0.20)], 0.50),
            Some(10)
        );
        // Boss at/above 50% lets lowest-HP minion below 50% receive healing (tie-broken by ID).
        assert_eq!(
            select_raid_healer_target(Some((10, 0.50)), &[(30, 0.30), (20, 0.30), (40, 0.45)], 0.50),
            Some(20)
        );
        assert_eq!(
            select_raid_healer_target(None, &[(20, 0.40), (30, 0.25)], 0.50),
            Some(30)
        );
        // Negative controls: full HP, exact threshold, NaN, and negative ratios produce None.
        assert_eq!(
            select_raid_healer_target(Some((10, 1.0)), &[(20, 1.0), (30, 0.50)], 0.50),
            None
        );
        assert_eq!(
            select_raid_healer_target(Some((10, f64::NAN)), &[(20, -0.2)], 0.50),
            None
        );
    }

    #[test]
    fn raid_see_spell_hate_and_fighter_skill_selection_match_c4_bounds() {
        let boss_hate = raid_see_spell_hate(600.0, 50_000.0, true);
        let minion_hate = raid_see_spell_hate(600.0, 50_000.0, false);
        assert!((boss_hate - 36.0).abs() < 1e-9);
        assert!((minion_hate - 18.0).abs() < 1e-9);
        assert_eq!(raid_see_spell_hate(0.0, 50_000.0, true), 0.0);
        assert_eq!(raid_see_spell_hate(-10.0, 50_000.0, true), 0.0);
        assert_eq!(raid_see_spell_hate(100.0, 0.0, true), 0.0);
        assert_eq!(raid_see_spell_hate(f64::NAN, 50_000.0, true), 0.0);

        assert!(should_raid_fighter_use_skill(0.0));
        assert!(should_raid_fighter_use_skill(1.0 / 15.0 - 1e-9));
        assert!(!should_raid_fighter_use_skill(1.0 / 15.0));
        assert!(!should_raid_fighter_use_skill(1.0));
        assert!(!should_raid_fighter_use_skill(-0.01));
        assert!(!should_raid_fighter_use_skill(f64::NAN));

        let mut phys_blow = skill(4733, SKILL_CAT_DAMAGE, SKILL_TARGET_ENEMY, 25.0);
        phys_blow.flags = 0;
        let skills = vec![
            skill(4001, SKILL_CAT_DAMAGE, SKILL_TARGET_ENEMY, 10.0), // spell, ignored
            skill(4783, SKILL_CAT_HEAL, SKILL_TARGET_FRIENDLY, 34.0), // heal, ignored
            phys_blow,
        ];
        assert_eq!(select_physical_special_skill(&skills, |sk| sk.consumed_mp <= 30.0), Some(2));
        assert_eq!(select_physical_special_skill(&skills, |sk| sk.consumed_mp <= 10.0), None);

        // Role classification covers healer (empty SEE_SPELL), archer, wizard, and fighter.
        let mut phys_ranged = skill(4120, SKILL_CAT_DAMAGE, SKILL_TARGET_ENEMY, 20.0);
        phys_ranged.flags = 0;
        phys_ranged.distance = 600.0;
        let mut phys_melee = skill(4733, SKILL_CAT_DAMAGE, SKILL_TARGET_ENEMY, 25.0);
        phys_melee.flags = 0;
        phys_melee.distance = 40.0;
        let mage_nuke = skill(4100, SKILL_CAT_DAMAGE, SKILL_TARGET_ENEMY, 30.0);
        let heal = skill(4783, SKILL_CAT_HEAL, SKILL_TARGET_FRIENDLY, 34.0);
        assert_eq!(classify_raid_minion_role(CHOICE_AI_FIGHTER, &[heal]), RaidMinionRole::Healer);
        assert_eq!(classify_raid_minion_role(CHOICE_AI_FIGHTER, &[phys_ranged]), RaidMinionRole::Archer);
        assert_eq!(classify_raid_minion_role(CHOICE_AI_ARCHER, &[]), RaidMinionRole::Archer);
        assert_eq!(classify_raid_minion_role(CHOICE_AI_FIGHTER, &[mage_nuke]), RaidMinionRole::Wizard);
        assert_eq!(classify_raid_minion_role(CHOICE_AI_MAGE, &[]), RaidMinionRole::Wizard);
        assert_eq!(classify_raid_minion_role(CHOICE_AI_FIGHTER, &[phys_melee]), RaidMinionRole::Fighter);
    }
}
