//! Pure-safe typed runtime evaluation for C4 equipment item skills and conditional stats.

use std::collections::BTreeMap;

use crate::equipment_skills_data::{
    CondEntryData, ItemSkillRef, SkillData, StatKv, CONDITIONAL_SKILL_STATS, ITEM_SKILLS, SKILLS,
};

const MULTIPLIER_STATS: &[&str] = &[
    "cAtk",
    "mAtkMul",
    "mCritRateMul",
    "mDefMul",
    "magicMpConsumeRateMul",
    "maxCpMul",
    "maxHpMul",
    "maxMpMul",
    "pAtkMul",
    "pAtkSpdMul",
    "pCritDamageMul",
    "pCritRateMul",
    "physicalMpConsumeRateMul",
    "pReuseMul",
    "mReuseMul",
    "pvpMagicalDmg",
    "pvpPhysDmg",
    "pvpPhysSkillsDmg",
    "rShldMul",
    "runSpdMul",
    "sDefMul",
    "bleedVuln",
    "darkVuln",
    "derangementVuln",
    "earthVuln",
    "fireVuln",
    "holyVuln",
    "mentalVuln",
    "paralyzeVuln",
    "poisonVuln",
    "rootVuln",
    "sleepVuln",
    "stunVuln",
    "waterVuln",
    "windVuln",
];

#[derive(Clone, Copy, Debug, Default)]
pub struct EvalContext {
    pub hp: Option<f64>,
    pub max_hp: Option<f64>,
    pub behind_target: Option<bool>,
}

#[derive(Clone, Debug)]
pub struct EvalStatsResult {
    pub skill_id: i32,
    pub level: i32,
    pub name: &'static str,
    pub source: &'static str,
    pub conditional: &'static [&'static str],
    pub conditional_stats_levels: &'static [crate::equipment_skills_data::CondLevelData],
    pub stats: Vec<(&'static str, f64)>,
}

fn is_multiplier(stat: &str) -> bool {
    MULTIPLIER_STATS.contains(&stat)
}

fn round6(v: f64) -> f64 {
    (v * 1_000_000.0).round() / 1_000_000.0
}

pub fn merge_stats(target: &mut BTreeMap<&'static str, f64>, stats: &[StatKv]) {
    for kv in stats {
        if !kv.val.is_finite() {
            continue;
        }
        if is_multiplier(kv.key) {
            let cur = target.get(kv.key).copied().unwrap_or(1.0);
            target.insert(kv.key, round6(cur * kv.val));
        } else {
            let cur = target.get(kv.key).copied().unwrap_or(0.0);
            target.insert(kv.key, round6(cur + kv.val));
        }
    }
}

fn hp_percent_at_most(ctx: EvalContext, threshold: f64) -> bool {
    let max_hp = ctx.max_hp.filter(|v| v.is_finite() && *v > 0.0).unwrap_or(0.0);
    let hp = ctx.hp.filter(|v| v.is_finite()).unwrap_or(0.0);
    max_hp > 0.0 && (hp * 100.0 / max_hp) <= threshold
}

fn condition_matches(entry: &CondEntryData, ctx: EvalContext) -> bool {
    if let Some(threshold) = entry.hp_at_most {
        if !hp_percent_at_most(ctx, threshold) {
            return false;
        }
    }
    if let Some(expected_behind) = entry.behind_target {
        if ctx.behind_target != Some(expected_behind) {
            return false;
        }
    }
    true
}

pub fn resolve_item(self_id: i32) -> Option<ItemSkillRef> {
    ITEM_SKILLS
        .binary_search_by_key(&self_id, |entry| entry.self_id)
        .ok()
        .map(|idx| ITEM_SKILLS[idx])
}

fn find_skill(skill_id: i32) -> Option<&'static SkillData> {
    SKILLS
        .binary_search_by_key(&skill_id, |s| s.skill_id)
        .ok()
        .map(|idx| &SKILLS[idx])
}

fn find_conditional_skill(skill_id: i32) -> &'static [crate::equipment_skills_data::CondLevelData] {
    CONDITIONAL_SKILL_STATS
        .binary_search_by_key(&skill_id, |c| c.skill_id)
        .ok()
        .map(|idx| CONDITIONAL_SKILL_STATS[idx].levels)
        .unwrap_or(&[])
}

fn conditional_entries(skill_id: i32, level: i32) -> &'static [CondEntryData] {
    let levels = find_conditional_skill(skill_id);
    if levels.is_empty() {
        return &[];
    }
    let wanted = if level > 0 { level } else { 1 };
    if let Some(found) = levels.iter().find(|l| l.level == wanted) {
        return found.entries;
    }
    let fallback = levels.len() as i32;
    levels
        .iter()
        .find(|l| l.level == fallback)
        .map(|l| l.entries)
        .unwrap_or(&[])
}

pub fn conditional_stats_for(
    skill_id: i32,
    level: i32,
    ctx: EvalContext,
) -> Vec<(&'static str, f64)> {
    let mut stats = BTreeMap::new();
    for entry in conditional_entries(skill_id, level) {
        if condition_matches(entry, ctx) {
            merge_stats(&mut stats, entry.stats);
        }
    }
    stats.into_iter().collect()
}

pub fn stats_for(skill_id: i32, level: i32, ctx: EvalContext) -> Option<EvalStatsResult> {
    let skill = find_skill(skill_id)?;
    let wanted = if level > 0 { level } else { 1 };
    let lvl_stats = skill
        .levels
        .iter()
        .find(|l| l.level == wanted)
        .or_else(|| {
            let fallback = skill.levels.len() as i32;
            skill.levels.iter().find(|l| l.level == fallback)
        })
        .map(|l| l.stats)
        .unwrap_or(&[]);

    let mut stats = BTreeMap::new();
    for kv in lvl_stats {
        stats.insert(kv.key, kv.val);
    }
    for entry in conditional_entries(skill_id, wanted) {
        if condition_matches(entry, ctx) {
            merge_stats(&mut stats, entry.stats);
        }
    }

    Some(EvalStatsResult {
        skill_id: skill.skill_id,
        level: wanted,
        name: skill.name,
        source: skill.source,
        conditional: skill.conditional,
        conditional_stats_levels: find_conditional_skill(skill_id),
        stats: stats.into_iter().collect(),
    })
}

pub fn situational_stats_for_items(
    item_self_ids: &[i32],
    ctx: EvalContext,
) -> Vec<(&'static str, f64)> {
    let mut merged = BTreeMap::new();
    for &self_id in item_self_ids {
        let Some(item_skill) = resolve_item(self_id) else {
            continue;
        };
        for entry in conditional_entries(item_skill.skill_id, item_skill.level) {
            if condition_matches(entry, ctx) {
                merge_stats(&mut merged, entry.stats);
            }
        }
    }
    merged.into_iter().collect()
}

pub fn condition_key_for_items(item_self_ids: &[i32], ctx: EvalContext) -> String {
    let mut key = String::with_capacity(item_self_ids.len() * 2);
    for &self_id in item_self_ids {
        let Some(item_skill) = resolve_item(self_id) else {
            continue;
        };
        for entry in conditional_entries(item_skill.skill_id, item_skill.level) {
            key.push(if condition_matches(entry, ctx) { '+' } else { '-' });
        }
        key.push(',');
    }
    key
}

/// Reference HP Drain weapon-SA correction (`sa.weapon_passives`):
/// Basalt Battlehammer - HP Drain (6584) contributes `absorbDam: 3.0`.
#[inline]
pub fn weapon_sa_hp_drain_correction(self_id: u32) -> Option<f64> {
    if self_id == 6584 {
        Some(3.0)
    } else {
        None
    }
}

/// Returns `true` for continuous 3% melee HP Drain SA weapons (`WEAPON_SA.md`),
/// which replace the broken XML critical-drain link and must never fire `oncrit`.
#[inline]
pub fn is_weapon_sa_hp_drain(self_id: u32) -> bool {
    matches!(self_id, 6584 | 6591 | 6598)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weapon_sa_hp_drain_correction_only_matches_6584() {
        assert_eq!(weapon_sa_hp_drain_correction(6584), Some(3.0));
        assert_eq!(weapon_sa_hp_drain_correction(6585), None);
        assert_eq!(weapon_sa_hp_drain_correction(0), None);
    }

    #[test]
    fn weapon_sa_drain_tables_match_c4_catalog() {
        assert!(is_weapon_sa_hp_drain(6584));
        assert!(is_weapon_sa_hp_drain(6591));
        assert!(is_weapon_sa_hp_drain(6598));
        assert!(!is_weapon_sa_hp_drain(5604));
    }

    #[test]
    fn resolves_item_and_stats_and_conditions() {
        let resolved = resolve_item(4681).unwrap();
        assert_eq!(resolved.skill_id, 3026);
        assert_eq!(resolved.level, 1);

        let full = stats_for(3010, 1, EvalContext::default()).unwrap();
        assert_eq!(full.skill_id, 3010);
        assert!(!full.stats.is_empty());

        let cond_behind = stats_for(
            3018,
            1,
            EvalContext {
                hp: None,
                max_hp: None,
                behind_target: Some(true),
            },
        )
        .unwrap();
        assert!(!cond_behind.stats.is_empty());

        let ckey = condition_key_for_items(&[4681], EvalContext::default());
        assert_eq!(ckey, ",");

        let sit = situational_stats_for_items(&[4681], EvalContext::default());
        assert!(sit.is_empty());
    }
}
