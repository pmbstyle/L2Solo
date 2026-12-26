//! Pure-safe Chronicle 4 sonic/force charge lifecycle and cleanse matching helpers.
//!
//! All helpers in this module are shared directly by both `l2-server`
//! (`game_server::skill_requirements`, `game_server::skills`) and
//! `l2-c4-conformance`.

/// C4 sonic/force charge stack expiry duration (10 minutes in milliseconds).
pub const CHARGE_EXPIRY_MS: u64 = 600_000;

/// C4 skill id exempt from the strider-mounted cast restriction (Strider Assault).
pub const MOUNTED_EXEMPT_SKILL_ID: i32 = 325;

/// Resets charge count and expiry deadline on stack expiry or owner death.
#[inline]
pub const fn clear_charges_state() -> (i32, u64) {
    (0, 0)
}

/// Applies a C4 `giveSp` skill grant (`sp.give_sp_skill`): rounds finite
/// `power` with ECMAScript `Math.round` semantics (ties toward `+infinity`)
/// and saturates `current_sp + gained`. Returns `(gained_sp, sp_after)`.
#[inline]
pub fn apply_give_sp(current_sp: i64, power: f64) -> (i64, i64) {
    let gained = if power.is_finite() {
        let rounded = if power == 0.0 || (-0.5..0.0).contains(&power) {
            0.0
        } else {
            let f = power.floor();
            if power - f >= 0.5 {
                f + 1.0
            } else {
                f
            }
        };
        rounded as i64
    } else {
        0
    };
    (gained, current_sp.saturating_add(gained))
}

/// C4 `Attack.shouldConsumeSkillItems`: only `damage`, `effect`, `healPercent`,
/// `siegeFlag`, and `resurrect` casts consume generic reagents at landing.
#[inline]
pub fn should_consume_skill_items(skill_type: &str) -> bool {
    matches!(
        skill_type,
        "damage" | "effect" | "healPercent" | "siegeFlag" | "resurrect" | "unlock"
    )
}

/// Computes `(item_consumed, remaining)` for a generic skill reagent at landing.
#[inline]
pub fn resolve_skill_reagent_outcome(
    skill_type: &str,
    success: bool,
    item_count: i64,
    required: i64,
    should_consume: bool,
) -> (i64, i64) {
    let available = item_count.max(0);
    let needed = required.max(0);
    if success && should_consume && should_consume_skill_items(skill_type) && needed > 0 && available >= needed {
        (needed, available - needed)
    } else {
        (0, available)
    }
}

/// Computes `(allowed, material_consumed, products_created, item_consumed)` for a
/// `createItem` skill cast.
#[inline]
pub fn resolve_create_item_outcome(
    success: bool,
    material_count: i64,
    material_required: i64,
    product_count: i64,
) -> (bool, i64, i64, i64) {
    let available = material_count.max(0);
    let needed = material_required.max(0);
    if success && available >= needed {
        (true, needed, product_count.max(0), 0)
    } else {
        (false, 0, 0, 0)
    }
}

/// Actor state checked by [`evaluate_active_skill_requirements`].
#[derive(Clone, Debug, Default)]
pub struct SkillRequirementState {
    pub skill_id: Option<i32>,
    pub hp: f64,
    pub max_hp: f64,
    pub is_summon: bool,
    pub mounted: bool,
    pub summon_valid: bool,
    pub item_count: i64,
    pub material_count: i64,
    pub charges: i32,
    pub weapon_mask: i32,
    pub has_shield: bool,
    pub seated: bool,
    pub clan_leader: bool,
    pub elemental_seeds: bool,
    pub is_night: bool,
    pub siege_attacker: bool,
}

/// Active-skill requirements checked by [`evaluate_active_skill_requirements`].
#[derive(Clone, Debug, Default)]
pub struct SkillRequirementInput {
    pub hp_cost: Option<f64>,
    pub spell: bool,
    pub summon: bool,
    pub generic_reagent: bool,
    pub item_count: i64,
    pub create_item_material: bool,
    pub material_count: i64,
    pub charges: i32,
    pub weapons_allowed: Option<i32>,
    pub shield: bool,
    pub standing: bool,
    pub hp_percent_at_most: Option<f64>,
    pub clan_leader: bool,
    pub elemental_seeds: bool,
    pub night: bool,
    pub siege_attacker: bool,
}

/// Failure descriptor returned by [`evaluate_active_skill_requirements`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillRequirementFailure {
    pub reason: &'static str,
    pub message: String,
}

/// Evaluates active-skill cast requirements in C4 `Attack.skillUseConditionFailure` order
/// (reagent/material checks run before weapon/shield/standing/HP% checks).
pub fn evaluate_active_skill_requirements(
    state: &SkillRequirementState,
    req: &SkillRequirementInput,
) -> Option<SkillRequirementFailure> {
    if let Some(hp_cost) = req.hp_cost {
        if hp_cost > 0.0 && state.is_summon && state.hp <= hp_cost {
            return Some(SkillRequirementFailure {
                reason: "hp_cost",
                message: "Not enough HP.".to_string(),
            });
        }
    }
    if state.mounted && !req.spell && state.skill_id != Some(MOUNTED_EXEMPT_SKILL_ID) {
        return Some(SkillRequirementFailure {
            reason: "mounted",
            message: "Physical skills cannot be used while riding a strider.".to_string(),
        });
    }
    if req.summon && !state.summon_valid {
        return Some(SkillRequirementFailure {
            reason: "summon",
            message: "Cannot use summon skill.".to_string(),
        });
    }
    if req.generic_reagent && req.item_count > 0 && state.item_count < req.item_count {
        return Some(SkillRequirementFailure {
            reason: "items",
            message: "Not enough required items.".to_string(),
        });
    }
    if req.create_item_material && req.material_count > 0 && state.material_count < req.material_count {
        return Some(SkillRequirementFailure {
            reason: "material",
            message: "Not enough required items.".to_string(),
        });
    }
    let required_charges = req.charges.max(0);
    if required_charges > state.charges.max(0) {
        return Some(SkillRequirementFailure {
            reason: "charges",
            message: "Not enough charges.".to_string(),
        });
    }
    if let Some(mask) = req.weapons_allowed {
        if mask != 0 && (mask & state.weapon_mask) == 0 {
            return Some(SkillRequirementFailure {
                reason: "weapon",
                message: "Incorrect weapon.".to_string(),
            });
        }
    }
    if req.shield && !state.has_shield {
        return Some(SkillRequirementFailure {
            reason: "shield",
            message: "A shield must be equipped.".to_string(),
        });
    }
    if req.standing && state.seated {
        return Some(SkillRequirementFailure {
            reason: "standing",
            message: "Cannot use while sitting.".to_string(),
        });
    }
    if let Some(at_most) = req.hp_percent_at_most {
        if state.max_hp > 0.0 && state.hp / state.max_hp * 100.0 > at_most {
            return Some(SkillRequirementFailure {
                reason: "hp_percent",
                message: format!(
                    "Can only be used when one's own remaining HP is {at_most}% or less."
                ),
            });
        }
    }
    if req.clan_leader && !state.clan_leader {
        return Some(SkillRequirementFailure {
            reason: "clan_leader",
            message: "Only a clan leader can use this skill.".to_string(),
        });
    }
    if req.elemental_seeds && !state.elemental_seeds {
        return Some(SkillRequirementFailure {
            reason: "elemental_seeds",
            message: "Proper elemental seeds required.".to_string(),
        });
    }
    if req.night && !state.is_night {
        return Some(SkillRequirementFailure {
            reason: "night",
            message: "Can only be used at night.".to_string(),
        });
    }
    if req.siege_attacker && !state.siege_attacker {
        return Some(SkillRequirementFailure {
            reason: "siege_attacker",
            message: "Can only be used by siege attackers.".to_string(),
        });
    }
    None
}

/// Compute the next charge count after adding `amount` charges with optional `max_charges` cap (`0` = uncapped).
#[inline]
pub fn next_charge_add(current: i32, amount: i32, max_charges: i32) -> i32 {
    let previous = current.max(0);
    let increment = amount.max(0);
    let cap = max_charges.max(0);
    if cap > 0 {
        previous.saturating_add(increment).min(cap)
    } else {
        previous.saturating_add(increment)
    }
}

/// Attempt to consume `amount` charges; returns `(allowed, next_charges)`.
#[inline]
pub fn next_charge_consume(current: i32, amount: i32) -> (bool, i32) {
    let previous = current.max(0);
    let required = amount.max(0);
    if previous < required {
        (false, previous)
    } else {
        (true, previous - required)
    }
}

/// Match one active effect against a C4 cleanse rule entry (`skillId` or `category`/`key`, plus optional inclusive `maxLevel`).
#[inline]
pub fn cleanse_matches(
    effect_key: &str,
    effect_category: &str,
    effect_skill_id: i32,
    effect_level: i32,
    rule_category: Option<&str>,
    rule_skill_id: Option<i32>,
    rule_max_level: Option<i32>,
) -> bool {
    if !rule_max_level.is_none_or(|max| effect_level <= max) {
        return false;
    }
    if let Some(skill_id) = rule_skill_id {
        return effect_skill_id == skill_id;
    }
    match rule_category {
        Some(category) => effect_key == category || effect_category == category,
        None => false,
    }
}

/// Selects the last entry in `levels` whose `p_level(item) <= target_level` (zero-allocation).
#[inline]
pub fn select_tree_skill_by<T>(
    levels: &[T],
    target_level: i32,
    p_level: impl Fn(&T) -> i32,
) -> Option<&T> {
    levels.iter().rfind(|item| p_level(item) <= target_level)
}

/// Selects the last `(p_level, requested_level)` entry whose `p_level <= target_level`.
#[inline]
pub fn select_tree_skill_level(levels: &[(i32, i32)], target_level: i32) -> Option<(i32, i32)> {
    select_tree_skill_by(levels, target_level, |&(p_lv, _)| p_lv).copied()
}

/// Non-downgrading skill-upsert check: returns `true` only when `resolved_level > stored_level`.
#[inline]
pub fn should_upsert_skill_level(stored_level: i32, resolved_level: i32) -> bool {
    resolved_level > stored_level
}

// ---------------------------------------------------------------------------
// Cancel / Bane / Negate selection (C4Spec/Skills.lean)
// ---------------------------------------------------------------------------

/// C4 Cancel/Dispel base rate by buff level: `clamp(100 - level * 5, 25, 75)`.
#[inline]
pub fn cancel_rate(level: i64) -> f64 {
    let lv = level.max(0) as f64;
    (100.0 - lv * 5.0).clamp(25.0, 75.0)
}

/// C4 per-effect dispel chance respecting `magic_level == -1` immunity
/// unless `base_prob >= 100.0`.
#[inline]
pub fn c4_dispel_effect_chance(
    caster_magic_level: i64,
    target_effect_magic_level: i64,
    base_prob: f64,
    remaining_sec: f64,
) -> f64 {
    if target_effect_magic_level == -1 {
        return if base_prob.is_finite() && base_prob >= 100.0 {
            100.0
        } else {
            0.0
        };
    }
    if !base_prob.is_finite() || base_prob <= 0.0 {
        return 0.0;
    }
    if base_prob >= 100.0 {
        return 100.0;
    }
    let d_lv = (caster_magic_level - target_effect_magic_level) as f64;
    let time_bonus = if remaining_sec.is_finite() && remaining_sec > 0.0 {
        (remaining_sec / 120.0).min(15.0)
    } else {
        0.0
    };
    (base_prob + d_lv * 2.0 + time_bonus).clamp(25.0, 75.0)
}

/// `C4Spec.Skills.baneRate`: `clamp(180 / (1 + level), 40, 95)`.
#[inline]
pub fn bane_rate(level: i64) -> f64 {
    let lv = level.max(0) as f64;
    (180.0 / (1.0 + lv)).clamp(40.0, 95.0)
}

/// Minimal effect metadata used by pure bane/cancel/negate selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CleanEffectEntry<'a> {
    pub key: &'a str,
    pub category: &'a str,
    pub stack_family: Option<&'a str>,
    pub kind_type: &'a str,
    pub level: i64,
    pub magic_level: i64,
    pub dispellable: bool,
    pub debuff: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CleanAttempt<'a> {
    pub key: &'a str,
    pub level: i64,
    pub rate: f64,
    pub roll: f64,
    pub hit: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CleanSelection<'a> {
    pub removed: Vec<&'a str>,
    pub kept: Vec<&'a str>,
    pub attempts: Vec<CleanAttempt<'a>>,
    pub rate: f64,
}

/// Pure C4 cleanse skill-type check (`cleanse` | `healCleanse`).
#[inline]
pub fn is_cleanse_skill_type(skill_type: &str) -> bool {
    matches!(skill_type, "cleanse" | "healCleanse")
}

/// Pure C4 heal-cleanse predicate (`skill.heal`): returns `true` for `healCleanse`.
#[inline]
pub fn skill_type_cleanses_before_heal(skill_type: &str) -> bool {
    skill_type == "healCleanse"
}

/// Pure bane selection: removes dispellable non-debuff effects matching `family`
/// when `roll * 100 < bane_rate(level)`. Uses one shared `roll` across the family
/// (matching the C4 bane oracle contract).
pub fn select_bane_effects<'a>(
    effects: &[CleanEffectEntry<'a>],
    family: &str,
    level: i64,
    roll: f64,
) -> CleanSelection<'a> {
    let rate = bane_rate(level);
    let hit = roll.is_finite() && roll * 100.0 < rate;
    let mut removed = Vec::new();
    let mut kept = Vec::new();
    for e in effects {
        let candidate = !e.debuff && e.dispellable && e.stack_family == Some(family);
        if candidate && hit {
            removed.push(e.key);
        } else {
            kept.push(e.key);
        }
    }
    CleanSelection {
        removed,
        kept,
        attempts: Vec::new(),
        rate,
    }
}

/// Pure cancel selection: rolls each dispellable non-debuff effect against
/// `cancel_rate(e.level)` in order, skipping `magic_level == -1` immune buffs
/// and stopping when `max_cancelled > 0` hits reach the cap.
pub fn select_cancel_effects<'a>(
    effects: &[CleanEffectEntry<'a>],
    max_cancelled: usize,
    rolls: &[f64],
    landed: bool,
) -> CleanSelection<'a> {
    select_cancel_effects_with_prob(effects, max_cancelled, rolls, landed, 0.0)
}

/// Like [`select_cancel_effects`], but allows `base_prob >= 100.0` to override
/// `magic_level == -1` immunity.
pub fn select_cancel_effects_with_prob<'a>(
    effects: &[CleanEffectEntry<'a>],
    max_cancelled: usize,
    rolls: &[f64],
    landed: bool,
    base_prob: f64,
) -> CleanSelection<'a> {
    select_cancel_effects_with_vuln(effects, max_cancelled, rolls, landed, base_prob, 1.0)
}

/// Variant of [`select_cancel_effects_with_prob`] applying the defender's
/// `cancelVuln` multiplier (e.g. Touch of Life 341 = `0.4`) to each candidate
/// buff's cancel chance before comparing against `rolls`.
pub fn select_cancel_effects_with_vuln<'a>(
    effects: &[CleanEffectEntry<'a>],
    max_cancelled: usize,
    rolls: &[f64],
    landed: bool,
    base_prob: f64,
    cancel_vuln_mul: f64,
) -> CleanSelection<'a> {
    if !landed {
        return CleanSelection {
            removed: Vec::new(),
            kept: effects.iter().map(|e| e.key).collect(),
            attempts: Vec::new(),
            rate: 0.0,
        };
    }
    let override_immune = base_prob.is_finite() && base_prob >= 100.0;
    let vuln = if cancel_vuln_mul.is_finite() {
        cancel_vuln_mul.max(0.0)
    } else {
        1.0
    };
    let mut removed = Vec::new();
    let mut kept = Vec::new();
    let mut attempts = Vec::new();
    let mut roll_idx = 0usize;
    let mut capped = false;
    for e in effects {
        let immune = e.magic_level == -1 && !override_immune;
        let candidate = !e.debuff && e.dispellable && !immune;
        if candidate && !capped {
            let base_rate = if override_immune {
                100.0
            } else {
                cancel_rate(e.level)
            };
            let rate = (base_rate * vuln).clamp(0.0, 100.0);
            let roll = rolls.get(roll_idx).copied().unwrap_or(1.0);
            roll_idx += 1;
            let hit = roll.is_finite() && roll * 100.0 < rate;
            attempts.push(CleanAttempt {
                key: e.key,
                level: e.level,
                rate,
                roll,
                hit,
            });
            if hit {
                removed.push(e.key);
                if max_cancelled > 0 && removed.len() >= max_cancelled {
                    capped = true;
                }
            } else {
                kept.push(e.key);
            }
        } else {
            kept.push(e.key);
        }
    }
    CleanSelection {
        removed,
        kept,
        attempts,
        rate: 0.0,
    }
}

fn infer_negate_type(e: &CleanEffectEntry<'_>) -> String {
    if e.kind_type.eq_ignore_ascii_case("debuff") || e.debuff {
        let cat = if e.category.is_empty() {
            e.key
        } else {
            e.category
        };
        cat.to_ascii_uppercase()
    } else {
        "BUFF".to_string()
    }
}

/// Pure negate matching (`C4Spec.Skills.negateMatches`), gating on slot level (`e.level <= negate_power`).
pub fn select_negate_effects<'a>(
    effects: &[CleanEffectEntry<'a>],
    negate_stats: &[&str],
    negate_power: i64,
    landed: bool,
) -> CleanSelection<'a> {
    if !landed {
        return CleanSelection {
            removed: Vec::new(),
            kept: effects.iter().map(|e| e.key).collect(),
            attempts: Vec::new(),
            rate: 0.0,
        };
    }
    let upper: Vec<String> = negate_stats.iter().map(|s| s.to_ascii_uppercase()).collect();
    let mut removed = Vec::new();
    let mut kept = Vec::new();
    for e in effects {
        let cat = if e.category.is_empty() {
            e.key.to_ascii_uppercase()
        } else {
            e.category.to_ascii_uppercase()
        };
        let ntype = infer_negate_type(e);
        let type_match = upper.contains(&ntype)
            || upper.contains(&cat)
            || (upper.iter().any(|u| u == "STUN") && cat == "SHOCK")
            || (upper.iter().any(|u| u == "MUTE")
                && (cat == "PHYSICAL_MUTE" || cat == "MAGIC_MUTE"));
        let power_ok = negate_power <= 0 || e.level <= negate_power;
        if e.dispellable && type_match && power_ok {
            removed.push(e.key);
        } else {
            kept.push(e.key);
        }
    }
    CleanSelection {
        removed,
        kept,
        attempts: Vec::new(),
        rate: 0.0,
    }
}

// ---------------------------------------------------------------------------
// Heal / Aggro / Area-Party targets (C4Spec/SkillTargets.lean)
// ---------------------------------------------------------------------------

#[inline]
fn js_round_local(x: f64) -> f64 {
    if !x.is_finite() {
        return 0.0;
    }
    if x == 0.0 || (-0.5..0.0).contains(&x) {
        0.0
    } else {
        let f = x.floor();
        if x - f >= 0.5 {
            f + 1.0
        } else {
            f
        }
    }
}

/// Applies `gainHpMul` multiplier to a non-static heal power.
#[inline]
pub fn calc_heal_with_gain_mul(power: f64, gain_hp_mul: f64) -> f64 {
    if !power.is_finite() || power <= 0.0 {
        return 0.0;
    }
    let mul = if gain_hp_mul.is_finite() && gain_hp_mul > 0.0 {
        gain_hp_mul
    } else {
        1.0
    };
    js_round_local(power * mul)
}

/// C4 `healPercent`: `Math.round(maxHp * pct / 100)`.
#[inline]
pub fn calc_heal_percent(max_hp: f64, pct: f64) -> f64 {
    if !max_hp.is_finite() || !pct.is_finite() || max_hp <= 0.0 || pct <= 0.0 {
        return 0.0;
    }
    js_round_local((max_hp * pct) / 100.0)
}

/// Clamps `hp + heal` to `[0, max_hp]`.
#[inline]
pub fn calc_heal_clamped(hp: f64, max_hp: f64, power: f64) -> f64 {
    let safe_max = if max_hp.is_finite() && max_hp > 0.0 {
        max_hp
    } else {
        0.0
    };
    let safe_hp = if hp.is_finite() { hp } else { 0.0 };
    let safe_power = if power.is_finite() && power > 0.0 {
        power
    } else {
        0.0
    };
    (safe_hp + safe_power).clamp(0.0, safe_max)
}

/// `C4Spec.SkillTargets.aggroHate`: `floor(150 * points / (npc_level + 7))`,
/// clamped to `[0, i64::MAX]`.
#[inline]
pub fn aggro_hate_for_skill(points: i64, npc_level: i64) -> i64 {
    if points <= 0 {
        return 0;
    }
    let denom = npc_level.max(0).saturating_add(7);
    let raw = i128::from(points) * 150 / i128::from(denom);
    raw.clamp(0, i128::from(i64::MAX)) as i64
}

/// `C4Spec.SkillTargets.aggroReduce`: `reduce == 0` removes all aggro; else saturating subtract.
#[inline]
pub fn aggro_reduce_amount(current: i64, reduce: i64) -> i64 {
    if reduce <= 0 {
        0
    } else {
        current.saturating_sub(reduce).max(0)
    }
}

/// Checks whether active elemental seeds satisfy `required` (e.g. `[("various", 2)]`
/// for Aura Symphony 1288 or `[("fire", 2)]` for Inferno 1289).
pub fn elemental_seeds_satisfied(
    seeds: &[(String, u64)],
    now_ms: u64,
    required: &[(&str, i32)],
) -> bool {
    if required.is_empty() {
        return true;
    }
    let live: Vec<&str> = seeds
        .iter()
        .filter(|(_, exp)| *exp > now_ms)
        .map(|(elem, _)| elem.as_str())
        .collect();
    for &(elem, need_raw) in required {
        let need = need_raw.max(0) as usize;
        if need == 0 {
            continue;
        }
        if elem.eq_ignore_ascii_case("various") {
            let mut distinct: Vec<&str> = Vec::new();
            for s in &live {
                if !distinct.iter().any(|d| d.eq_ignore_ascii_case(s)) {
                    distinct.push(s);
                }
            }
            if distinct.len() < need {
                return false;
            }
        } else {
            let count = live.iter().filter(|s| s.eq_ignore_ascii_case(elem)).count();
            if count < need {
                return false;
            }
        }
    }
    true
}

/// Consumes live elemental seeds matching `required` and drops expired seeds.
pub fn consume_elemental_seeds(
    seeds: &mut Vec<(String, u64)>,
    now_ms: u64,
    required: &[(&str, i32)],
) {
    seeds.retain(|(_, exp)| *exp > now_ms);
    if required.is_empty() {
        return;
    }
    for &(elem, need_raw) in required {
        let mut need = need_raw.max(0) as usize;
        if need == 0 {
            continue;
        }
        if elem.eq_ignore_ascii_case("various") {
            let mut seen: Vec<String> = Vec::new();
            let mut kept: Vec<(String, u64)> = Vec::with_capacity(seeds.len());
            for (name, exp) in seeds.drain(..) {
                let lower = name.to_ascii_lowercase();
                if need > 0 && !seen.contains(&lower) {
                    seen.push(lower);
                    need -= 1;
                } else {
                    kept.push((name, exp));
                }
            }
            *seeds = kept;
        } else {
            let mut kept: Vec<(String, u64)> = Vec::with_capacity(seeds.len());
            for (name, exp) in seeds.drain(..) {
                if need > 0 && name.eq_ignore_ascii_case(elem) {
                    need -= 1;
                } else {
                    kept.push((name, exp));
                }
            }
            *seeds = kept;
        }
    }
}

/// Actor candidate for pure area/party/front_area skill target selection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TargetCandidate {
    pub id: i64,
    pub x: f64,
    pub y: f64,
    pub party: bool,
    pub enemy: bool,
    pub alive: bool,
}

/// Selects matching skill target ids for `area`, `party`, and `front_area`.
pub fn select_skill_targets(
    kind: &str,
    radius: f64,
    caster_x: f64,
    caster_y: f64,
    caster_heading_rad: f64,
    actors: &[TargetCandidate],
) -> Vec<i64> {
    let r = if radius.is_finite() && radius > 0.0 {
        radius
    } else {
        0.0
    };
    let r_sq = r * r;
    let fx = caster_heading_rad.cos();
    let fy = caster_heading_rad.sin();
    let mut out = Vec::new();
    for a in actors {
        if !a.alive {
            continue;
        }
        let dx = a.x - caster_x;
        let dy = a.y - caster_y;
        if !dx.is_finite() || !dy.is_finite() {
            continue;
        }
        let dist_sq = dx * dx + dy * dy;
        let in_range = r <= 0.0 || dist_sq <= r_sq;
        let matched = match kind {
            "area" => a.enemy && in_range,
            "party" => a.party && in_range,
            "front_area" => a.enemy && in_range && (dx * fx + dy * fy) >= 0.0,
            _ => false,
        };
        if matched {
            out.push(a.id);
        }
    }
    out
}


/// Weighted arrow output for `Quiver of Arrow: Grade A` (skill 323):
/// C4 distributes 450 (30%), 900 (50%), and 1800 (20%) Mithril Arrows.
#[inline]
pub fn quiver_grade_a_arrow_count(roll_0_1: f64) -> i64 {
    let r = if roll_0_1.is_finite() {
        roll_0_1.clamp(0.0, 0.999_999_999)
    } else {
        0.0
    };
    if r < 0.30 {
        450
    } else if r < 0.80 {
        900
    } else {
        1800
    }
}

/// Counts distinct active elemental seeds (`seed_of_fire`, `seed_of_water`,
/// `seed_of_wind`) for elemental symphony cast conditions (e.g. skill 1288).
pub fn count_elemental_seeds<'a, I>(effect_keys: I) -> usize
where
    I: IntoIterator<Item = &'a str>,
{
    let mut fire = false;
    let mut water = false;
    let mut wind = false;
    for key in effect_keys {
        match key {
            "seed_of_fire" => fire = true,
            "seed_of_water" => water = true,
            "seed_of_wind" => wind = true,
            _ => {}
        }
    }
    usize::from(fire) + usize::from(water) + usize::from(wind)
}

/// Evaluates `Unlock` (skill 27) against a door chance percentage in `[0, 100]`
/// and a uniform roll in `[0, 100)`.
#[inline]
pub fn unlock_door_succeeds(chance_pct: f64, roll_0_100: f64) -> bool {
    if !chance_pct.is_finite() || chance_pct <= 0.0 {
        return false;
    }
    if chance_pct >= 100.0 {
        return true;
    }
    roll_0_100.is_finite() && roll_0_100 >= 0.0 && roll_0_100 < chance_pct
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charge_add_and_consume_match_c4_bounds() {
        assert_eq!(next_charge_add(0, 1, 0), 1);
        assert_eq!(next_charge_add(3, 1, 5), 4);
        assert_eq!(next_charge_add(5, 1, 5), 5);
        assert_eq!(next_charge_add(5, 1, 0), 6);
        assert_eq!(next_charge_add(-2, 1, 0), 1);

        assert_eq!(next_charge_consume(3, 2), (true, 1));
        assert_eq!(next_charge_consume(1, 2), (false, 1));
        assert_eq!(next_charge_consume(0, 0), (true, 0));
    }

    #[test]
    fn cleanse_matches_by_skill_id_category_and_max_level() {
        assert!(cleanse_matches("stun", "stun", 100, 1, Some("stun"), None, None));
        assert!(!cleanse_matches("poison", "poison", 101, 2, Some("stun"), None, None));
        assert!(cleanse_matches("x", "poison", 4082, 3, None, Some(4082), None));
        assert!(cleanse_matches("poison", "poison", 101, 3, Some("poison"), None, Some(3)));
        assert!(!cleanse_matches("poison", "poison", 101, 4, Some("poison"), None, Some(3)));
        assert!(!cleanse_matches("poison", "poison", 101, 1, None, None, None));
    }

    #[test]
    fn tree_skill_selection_and_non_downgrade_match_c4() {
        let levels = [(1, 1), (5, 3), (10, 6), (15, 9)];
        assert_eq!(select_tree_skill_level(&levels, 0), None);
        assert_eq!(select_tree_skill_level(&levels, 1), Some((1, 1)));
        assert_eq!(select_tree_skill_level(&levels, 7), Some((5, 3)));
        assert_eq!(select_tree_skill_level(&levels, 40), Some((15, 9)));
        assert!(!should_upsert_skill_level(9, 6));
        assert!(!should_upsert_skill_level(6, 6));
        assert!(should_upsert_skill_level(2, 6));
    }

    #[test]
    fn active_requirements_order_and_reagent_outcomes() {
        assert_eq!(clear_charges_state(), (0, 0));
        assert!(should_consume_skill_items("damage"));
        assert!(should_consume_skill_items("healPercent"));
        assert!(!should_consume_skill_items("heal"));
        assert_eq!(resolve_skill_reagent_outcome("damage", true, 7, 3, true), (3, 4));
        assert_eq!(resolve_skill_reagent_outcome("damage", false, 7, 3, true), (0, 7));
        assert_eq!(resolve_skill_reagent_outcome("heal", true, 7, 0, false), (0, 7));
        assert_eq!(resolve_create_item_outcome(true, 5, 3, 10), (true, 3, 10, 0));
        assert_eq!(resolve_create_item_outcome(false, 2, 3, 10), (false, 0, 0, 0));

        // Positive: items checked before weapon mask.
        let st = SkillRequirementState {
            hp: 500.0,
            item_count: 0,
            weapon_mask: 32,
            ..SkillRequirementState::default()
        };
        let req = SkillRequirementInput {
            generic_reagent: true,
            item_count: 1,
            weapons_allowed: Some(4),
            ..SkillRequirementInput::default()
        };
        let err = evaluate_active_skill_requirements(&st, &req).expect("items fail");
        assert_eq!(err.reason, "items");

        // Negative control: mounted exempt for spell and skill 325.
        let mounted_spell = SkillRequirementState {
            hp: 500.0,
            mounted: true,
            ..SkillRequirementState::default()
        };
        assert_eq!(
            evaluate_active_skill_requirements(
                &mounted_spell,
                &SkillRequirementInput {
                    spell: true,
                    ..SkillRequirementInput::default()
                }
            ),
            None
        );
        let mounted_325 = SkillRequirementState {
            hp: 500.0,
            mounted: true,
            skill_id: Some(325),
            ..SkillRequirementState::default()
        };
        assert_eq!(
            evaluate_active_skill_requirements(&mounted_325, &SkillRequirementInput::default()),
            None
        );
        assert_eq!(
            evaluate_active_skill_requirements(&mounted_spell, &SkillRequirementInput::default())
                .map(|e| e.reason),
            Some("mounted")
        );

        // Summon HP cost vs non-summon.
        assert_eq!(
            evaluate_active_skill_requirements(
                &SkillRequirementState {
                    hp: 100.0,
                    is_summon: true,
                    ..SkillRequirementState::default()
                },
                &SkillRequirementInput {
                    hp_cost: Some(100.0),
                    ..SkillRequirementInput::default()
                }
            )
            .map(|e| e.reason),
            Some("hp_cost")
        );
        assert_eq!(
            evaluate_active_skill_requirements(
                &SkillRequirementState {
                    hp: 50.0,
                    is_summon: false,
                    ..SkillRequirementState::default()
                },
                &SkillRequirementInput {
                    hp_cost: Some(100.0),
                    ..SkillRequirementInput::default()
                }
            ),
            None
        );
    }

    #[test]
    fn apply_give_sp_rounds_and_saturates() {
        assert_eq!(apply_give_sp(100, 500.0), (500, 600));
        assert_eq!(apply_give_sp(10, 2.5), (3, 13));
        assert_eq!(apply_give_sp(10, -0.5), (0, 10));
        assert_eq!(apply_give_sp(10, 0.49999999999999994), (0, 10));
        assert_eq!(apply_give_sp(10, f64::NAN), (0, 10));
        assert_eq!(apply_give_sp(10, f64::INFINITY), (0, 10));
        assert_eq!(apply_give_sp(i64::MAX - 5, 100.0), (100, i64::MAX));
    }

    #[test]
    fn cancel_rate_and_dispel_chance_boundaries() {
        assert_eq!(cancel_rate(-1), 75.0);
        assert_eq!(cancel_rate(0), 75.0);
        assert_eq!(cancel_rate(5), 75.0);
        assert_eq!(cancel_rate(6), 70.0);
        assert_eq!(cancel_rate(10), 50.0);
        assert_eq!(cancel_rate(15), 25.0);
        assert_eq!(cancel_rate(20), 25.0);

        // magic_level == -1 immunity requires finite base_prob >= 100.
        assert_eq!(c4_dispel_effect_chance(70, -1, 99.0, 60.0), 0.0);
        assert_eq!(c4_dispel_effect_chance(70, -1, f64::INFINITY, 60.0), 0.0);
        assert_eq!(c4_dispel_effect_chance(70, -1, 100.0, 0.0), 100.0);

        // Non-immune base_prob guards and >= 100 override.
        assert_eq!(c4_dispel_effect_chance(70, 50, f64::NAN, 60.0), 0.0);
        assert_eq!(c4_dispel_effect_chance(70, 50, 0.0, 60.0), 0.0);
        assert_eq!(c4_dispel_effect_chance(70, 50, -5.0, 60.0), 0.0);
        assert_eq!(c4_dispel_effect_chance(70, 50, 100.0, 0.0), 100.0);
        assert_eq!(c4_dispel_effect_chance(70, 50, 120.0, 0.0), 100.0);

        // Level delta + remaining time bonus + clamp [25, 75].
        assert_eq!(c4_dispel_effect_chance(60, 50, 30.0, 0.0), 50.0);
        assert_eq!(c4_dispel_effect_chance(60, 50, 30.0, -120.0), 50.0);
        assert_eq!(c4_dispel_effect_chance(60, 50, 30.0, f64::NAN), 50.0);
        assert_eq!(c4_dispel_effect_chance(60, 50, 30.0, 120.0), 51.0);
        assert_eq!(c4_dispel_effect_chance(60, 50, 30.0, 3600.0), 65.0);
        assert_eq!(c4_dispel_effect_chance(30, 70, 30.0, 0.0), 25.0);
        assert_eq!(c4_dispel_effect_chance(80, 30, 30.0, 0.0), 75.0);
    }

    #[test]
    fn select_cancel_effects_with_prob_rules_and_caps() {
        let e = |key: &'static str, level: i64, magic_level: i64, dispellable: bool, debuff: bool| {
            CleanEffectEntry {
                key,
                category: "",
                stack_family: None,
                kind_type: if debuff { "debuff" } else { "buff" },
                level,
                magic_level,
                dispellable,
                debuff,
            }
        };
        let list = [
            e("debuff", 10, 50, true, true),
            e("locked", 10, 50, false, false),
            e("immune", 10, -1, true, false),
            e("b1", 10, 50, true, false),
            e("b2", 10, 50, true, false),
        ];

        // Not landed keeps everything with zero attempts.
        let missed = select_cancel_effects_with_prob(&list, 0, &[0.0, 0.0, 0.0], false, 100.0);
        assert!(missed.removed.is_empty());
        assert!(missed.attempts.is_empty());
        assert_eq!(missed.kept.len(), 5);

        // base_prob < 100 skips debuff, non-dispellable, and magic_level == -1.
        // b1 hits (0.49 * 100 < 50), b2 misses at exact boundary (0.5 * 100 == 50).
        let res = select_cancel_effects_with_prob(&list, 0, &[0.49, 0.50], true, 99.0);
        assert_eq!(res.removed, vec!["b1"]);
        assert_eq!(res.kept, vec!["debuff", "locked", "immune", "b2"]);
        assert_eq!(res.attempts.len(), 2);
        assert!(res.attempts[0].hit);
        assert!(!res.attempts[1].hit);

        // Non-finite roll misses; roll_idx increments across candidates.
        let nan_roll = select_cancel_effects_with_prob(&list, 0, &[f64::NAN, 0.1], true, 0.0);
        assert_eq!(nan_roll.removed, vec!["b2"]);
        assert_eq!(nan_roll.attempts.len(), 2);

        // Missing rolls default to 1.0 (miss).
        let short_rolls = select_cancel_effects_with_prob(&list, 0, &[], true, 0.0);
        assert!(short_rolls.removed.is_empty());
        assert_eq!(short_rolls.attempts.len(), 2);

        // base_prob >= 100 overrides magic_level == -1 with rate 100; max_cancelled=1 stops early.
        let cap1 = select_cancel_effects_with_prob(&list, 1, &[0.99, 0.0], true, 100.0);
        assert_eq!(cap1.removed, vec!["immune"]);
        assert_eq!(cap1.attempts.len(), 1);
        assert_eq!(cap1.attempts[0].rate, 100.0);
        assert_eq!(cap1.kept, vec!["debuff", "locked", "b1", "b2"]);

        // Non-finite base_prob does NOT override immunity.
        let inf_prob = select_cancel_effects_with_prob(&list, 0, &[0.0, 0.0], true, f64::INFINITY);
        assert_eq!(inf_prob.removed, vec!["b1", "b2"]);
        assert!(inf_prob.kept.contains(&"immune"));

        // max_cancelled=2 stops after 2 removals.
        let cap2 = select_cancel_effects_with_prob(&list, 2, &[0.0, 0.0, 0.0], true, 100.0);
        assert_eq!(cap2.removed, vec!["immune", "b1"]);
        assert_eq!(cap2.kept, vec!["debuff", "locked", "b2"]);
        assert_eq!(cap2.attempts.len(), 2);

        // cancelVuln=0.4 (Touch of Life 341) scales both cancel_rate(level) and base_prob>=100.
        let b1_rate = cancel_rate(2);
        let vuln_miss = select_cancel_effects_with_vuln(&list, 0, &[b1_rate * 0.6 / 100.0, 0.99], true, 0.0, 0.4);
        assert!(vuln_miss.removed.is_empty(), "0.4 cancelVuln must resist roll at 60% of base rate");
        let base_hit = select_cancel_effects_with_vuln(&list, 0, &[b1_rate * 0.6 / 100.0, 0.99], true, 0.0, 1.0);
        assert_eq!(base_hit.removed, vec!["b1"], "positive control at 1.0 cancelVuln must hit");
        let override_scaled = select_cancel_effects_with_vuln(&list, 1, &[0.50], true, 100.0, 0.4);
        assert!(override_scaled.removed.is_empty());
        assert!((override_scaled.attempts[0].rate - 40.0).abs() < 1e-9);
    }

    #[test]
    fn negate_filters_by_slot_level_not_magic_level() {
        let effects = [
            CleanEffectEntry {
                key: "low_slot_high_ml",
                category: "POISON",
                stack_family: None,
                kind_type: "debuff",
                level: 3,
                magic_level: 90,
                dispellable: true,
                debuff: true,
            },
            CleanEffectEntry {
                key: "high_slot_low_ml",
                category: "POISON",
                stack_family: None,
                kind_type: "debuff",
                level: 4,
                magic_level: 20,
                dispellable: true,
                debuff: true,
            },
        ];
        let sel3 = select_negate_effects(&effects, &["POISON"], 3, true);
        assert_eq!(sel3.removed, vec!["low_slot_high_ml"]);
        assert_eq!(sel3.kept, vec!["high_slot_low_ml"]);
        let sel0 = select_negate_effects(&effects, &["POISON"], 0, true);
        assert_eq!(sel0.removed, vec!["low_slot_high_ml", "high_slot_low_ml"]);
        let miss = select_negate_effects(&effects, &["POISON"], 3, false);
        assert!(miss.removed.is_empty());
    }

    #[test]
    fn quiver_seeds_unlock_helpers_match_c4() {
        assert_eq!(quiver_grade_a_arrow_count(0.0), 450);
        assert_eq!(quiver_grade_a_arrow_count(0.29), 450);
        assert_eq!(quiver_grade_a_arrow_count(0.30), 900);
        assert_eq!(quiver_grade_a_arrow_count(0.79), 900);
        assert_eq!(quiver_grade_a_arrow_count(0.80), 1800);
        assert_eq!(quiver_grade_a_arrow_count(1.5), 1800);
        assert_eq!(count_elemental_seeds(["seed_of_fire", "seed_of_fire"]), 1);
        assert_eq!(count_elemental_seeds(["seed_of_fire", "seed_of_water"]), 2);
        assert_eq!(count_elemental_seeds(["seed_of_fire", "seed_of_water", "seed_of_wind"]), 3);
        assert!(unlock_door_succeeds(100.0, 99.9));
        assert!(unlock_door_succeeds(30.0, 29.9));
        assert!(!unlock_door_succeeds(30.0, 30.0));
        assert!(!unlock_door_succeeds(0.0, 0.0));
        assert!(should_consume_skill_items("unlock"));
    }
}
