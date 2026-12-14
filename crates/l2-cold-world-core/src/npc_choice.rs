#![forbid(unsafe_code)]

//! Canonical C4 monster combat skill selection (`NpcCombatChoice.js`) directly
//! over `StaticWorldData`'s `NpcCombatSkill` slices.

use crate::rng::ColdRng;
use l2_world_data::{
    NpcCombatSkill, CHOICE_AI_ARCHER, CHOICE_AI_BALANCED, CHOICE_AI_FIGHTER, CHOICE_AI_MAGE,
    CHOICE_AI_NONE, NPC_SKILL_FLAG_BUFF_EFFECT, NPC_SKILL_FLAG_HAS_EFFECT, NPC_SKILL_FLAG_HOT,
    NPC_SKILL_FLAG_SPELL, SKILL_CAT_DAMAGE, SKILL_CAT_DEBUFF, SKILL_CAT_HARD_CONTROL,
    SKILL_CAT_MUTE, SKILL_CAT_ROOT, SKILL_CAT_SLEEP, SKILL_TARGET_ENEMY, SKILL_TARGET_SELF,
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
