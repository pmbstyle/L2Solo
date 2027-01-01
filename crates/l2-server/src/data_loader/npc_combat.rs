//! Resolve the old WorldDataNative.ensureNpcCold record once for each
//! skill rank. Both live NPC actions and background hunters read these rows.
//! A friendly heal remains available to the live raid controller.
use super::{DataLoadError, HashMap, HashSet, SkillDef};
use l2_c4_rules_core as c4;
use l2_skills_core::skill_rules::{SkillSemantic, StatValue, resolve_rule, rolls_magic_level};
use l2_world_data::*;
use std::sync::Arc;

pub fn load_npc_combat_skills(
    bindings: &[(u32, i32, i32)],
    defs: &HashMap<u32, SkillDef>,
) -> Result<HashMap<u32, Arc<[NpcCombatSkill]>>, DataLoadError> {
    Ok(catalogue(bindings, |id| defs.get(&id)))
}

pub(super) fn catalogue<'a>(
    bindings: &[(u32, i32, i32)],
    definition: impl Fn(u32) -> Option<&'a SkillDef>,
) -> HashMap<u32, Arc<[NpcCombatSkill]>> {
    let mut by_npc: HashMap<u32, Vec<NpcCombatSkill>> = HashMap::new();
    let mut ranks = HashMap::new();
    let mut seen = HashSet::new();
    for &(npc, id, level) in bindings {
        if id <= 0 {
            continue;
        }
        if let Some(skill) = ranks
            .entry((id, level))
            .or_insert_with(|| compile(definition(id as u32)?, level))
            // Different ranks are distinct actions. Deduplicate after clamping
            // so an out-of-range binding cannot double a valid rank's weight.
            && seen.insert((npc, id, skill.level))
        {
            by_npc.entry(npc).or_default().push(skill.clone());
        }
    }
    by_npc
        .into_iter()
        .map(|(id, rows)| (id, rows.into()))
        .collect()
}

pub(super) fn rank(def: &SkillDef, level: i32) -> Option<&super::SkillLevelDef> {
    // SkillRankIndex.findOrPosition: explicit rank, then clamped 1-based
    // position. An out-of-range binding must not remove a mob's only spell.
    def.level_defs
        .iter()
        .find(|r| r.level == level)
        .or_else(|| {
            let idx = (level.max(1) as usize - 1).min(def.level_defs.len().saturating_sub(1));
            def.level_defs.get(idx)
        })
}

fn compile(def: &SkillDef, level: i32) -> Option<NpcCombatSkill> {
    if def.passive {
        return None;
    }
    let lv = rank(def, level)?;
    let sem = resolve_rule(
        def.self_id as i32,
        lv.level,
        &def.name,
        lv.power,
        f64::from(def.buff),
        def.spell,
        f64::from(def.distance),
    );
    if sem.not_used_in_c4 {
        return None;
    }
    let kind = sem.skill_type.as_str();
    let distance = sem.cast_range.unwrap_or(f64::from(def.distance));
    let target = match sem.target.as_str() {
        "enemy" if distance >= 0. || sem.source_target.as_deref() == Some("aura") => {
            SKILL_TARGET_ENEMY
        }
        "self" => SKILL_TARGET_SELF,
        "friendly" | "clan" if kind == "heal" => SKILL_TARGET_FRIENDLY,
        _ => return None,
    };
    let heal = kind == "heal" && target != SKILL_TARGET_ENEMY;
    if !heal
        && !matches!(
            kind,
            "damage"
                | "damageEffect"
                | "deathLink"
                | "fatal"
                | "drain"
                | "blow"
                | "effect"
                | "hot"
                | "aggroDamage"
                | "getPlayer"
        )
    {
        return None;
    }
    let spell = sem.is_magic.unwrap_or(def.spell);
    let effect = sem.effect.as_deref().unwrap_or_default();
    let category = if heal { SKILL_CAT_HEAL } else { category(&sem) };
    let mut flags = 0;
    for (on, flag) in [
        (spell, NPC_SKILL_FLAG_SPELL),
        (sem.uses_magic_formula_effective(def.spell), NPC_SKILL_FLAG_MAGIC_FORMULA),
        (kind == "hot", NPC_SKILL_FLAG_HOT),
        (kind == "blow", NPC_SKILL_FLAG_BLOW),
        (
            rolls_magic_level(&sem, spell),
            NPC_SKILL_FLAG_ROLLS_MAGIC_LEVEL,
        ),
        (!effect.is_empty(), NPC_SKILL_FLAG_HAS_EFFECT),
        (
            !effect.is_empty() && sem.effect_type.as_deref() == Some("buff"),
            NPC_SKILL_FLAG_BUFF_EFFECT,
        ),
        (sem.dot.is_some(), NPC_SKILL_FLAG_HAS_DOT),
        // The live engine also uses this bit to distinguish a damaging
        // secondary effect from an action whose power is its land rate.
        (
            kind == "damageEffect"
                && !matches!(category, SKILL_CAT_SLEEP | SKILL_CAT_ROOT | SKILL_CAT_MUTE),
            NPC_SKILL_FLAG_DAMAGE_EFFECT,
        ),
    ] {
        if on {
            flags |= flag
        }
    }
    let power = sem.power.unwrap_or(lv.power);
    let (dot_count, dot_interval_ms, dot_damage) = sem.dot.as_ref().map_or((0, 0., 0.), |d| {
        let idx = (lv.level.max(1) as usize - 1).min(d.amount_by_level.len().saturating_sub(1));
        let dmg = d
            .amount
            .or_else(|| d.amount_by_level.get(idx).copied())
            .unwrap_or(power);
        (
            d.count.max(0) as u32,
            if d.interval_ms == 0 {
                3000.
            } else {
                f64::from(d.interval_ms).max(1.)
            },
            dmg.max(0.),
        )
    });
    let tr = sem
        .effect_trait
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(&sem.trait_name);
    let family = match tr {
        "shock" => "stun",
        "warrior_bane" | "mage_bane" => "cancel",
        tr => tr,
    };
    let resist_stat_code = match c4::debuff_resist_stat_code(tr, effect) {
        c4::STAT_CON => RESIST_STAT_CON,
        c4::STAT_MEN => RESIST_STAT_MEN,
        c4::STAT_WIT => RESIST_STAT_WIT,
        _ => RESIST_STAT_NONE,
    };
    let stat = |name: &str, default: f64| {
        sem.stats
            .iter()
            .find_map(|(k, v)| match v {
                StatValue::Num(n) if k == name && n.is_finite() => Some(*n),
                _ => None,
            })
            .unwrap_or(default)
    };
    Some(NpcCombatSkill {
        self_id: def.self_id,
        level: lv.level.max(1) as u32,
        target_kind: target,
        category,
        flags,
        vuln_idx: weakness(&sem.trait_name, spell),
        resist_stat_code,
        consumed_mp: sem.mp_consume.unwrap_or(lv.mp).max(0.),
        power,
        hit_time_ms: sem.hit_time.unwrap_or(f64::from(def.hit_time)),
        reuse_ms: sem
            .reuse_time
            .unwrap_or(f64::from(lv.reuse.unwrap_or(def.reuse)))
            .max(1000.),
        distance: distance.max(0.),
        raw_distance: distance,
        // The JS cold adapter dropped control when only the rank's
        // authored buff time was present. The live cast already uses it.
        duration_ms: sem.duration_ms.unwrap_or(f64::from(def.buff.max(0))),
        magic_level: sem.magic_level.unwrap_or(0.),
        level_depend: sem.level_depend.unwrap_or(0.),
        eff_level_depend: c4::resolve_effect_level_depend(
            sem.level_depend,
            effect,
            tr,
            &sem.trait_name,
        ),
        base_land_rate: sem.base_land_rate.unwrap_or(80.),
        dot_count,
        dot_interval_ms,
        dot_damage,
        effect_name: effect.into(),
        resist_stat_name: format!("{family}Resist"),
        vuln_stat_name: format!("{family}Vuln"),
        buff_muls: [
            "pAtkMul",
            "pDefMul",
            "mAtkMul",
            "mDefMul",
            "pAtkSpdMul",
            "castSpdMul",
            "mCritRateMul",
        ]
        .map(|k| stat(k, 1.)),
        buff_adds: ["pEvasionRateAdd", "pAccuracyCombatAdd", "reflectDam"].map(|k| stat(k, 0.)),
    })
}

fn category(rule: &SkillSemantic) -> u8 {
    match rule.effect.as_deref().unwrap_or(&rule.trait_name) {
        "stun" | "paralyze" => SKILL_CAT_HARD_CONTROL,
        "sleep" => SKILL_CAT_SLEEP,
        "root" => SKILL_CAT_ROOT,
        "silence" | "physical_mute" | "magic_mute" | "mute" => SKILL_CAT_MUTE,
        _ if rule.effect_type.as_deref() == Some("debuff") => SKILL_CAT_DEBUFF,
        _ => SKILL_CAT_DAMAGE,
    }
}

// Index 0 denotes neutral. Remaining positions follow the packed target
// multipliers consumed by cold_world::mob_action and the matchup gates.
fn weakness(tr: &str, spell: bool) -> u8 {
    match (spell, tr) {
        (false, "bow") => 1,
        (false, "dagger") => 3,
        (true, "fire") => 4,
        (true, "water") => 5,
        (true, "wind") => 6,
        (true, "earth") => 7,
        (true, "holy") => 8,
        (true, "dark") => 9,
        _ => 0,
    }
}

#[cfg(test)]
mod tests;
