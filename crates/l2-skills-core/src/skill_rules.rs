//! Pure-safe Lineage 2 Chronicle 4 skill semantic rules, inference, and level expansion.

use std::collections::BTreeMap;

use crate::skill_rules_data::{
    CONTROL_STACK_FAMILY_BY_EFFECT, NEXT_ACTION_ATTACK_COOL_TIME, RULES,
    STACK_FAMILY_BY_SKILL_ID, STACK_ORDER_BY_SKILL_ID,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StatValue {
    Num(f64),
    Bool(bool),
    Str(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrProp {
    SkillType,
    Target,
    SourceTarget,
    Effect,
    EffectType,
    EffectTargetKind,
    Trait,
    EffectTrait,
    OperateType,
    StackFamily,
    TeleportWhereType,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumProp {
    Radius,
    SsBoost,
    BaseLandRate,
    BaseCritRate,
    LevelDepend,
    MagicLevel,
    BlowChance,
    HealPower,
    ManaPower,
    ManaHealPercent,
    AbsorbPart,
    MaxCharges,
    ChargeOnUse,
    AggroPoints,
    UnlockDoorChance,
    CastRange,
    EffectRange,
    HitTime,
    CoolTime,
    ReuseTime,
    DurationMs,
    Power,
    MpConsume,
    HpConsume,
    MpInitialConsume,
    ToggleMpConsume,
    ToggleHpConsume,
    ToggleIntervalMs,
    ItemConsumeId,
    ItemConsumeCount,
    CreateItemId,
    CreateItemCount,
    SeedDurationMs,
    NpcId,
    Element,
    Multiplier,
    Feed,
    CosmeticValue,
    NegatePower,
    NextDanceCost,
    MaxLevel,
    MaxCancelled,
    StackOrder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoolProp {
    IsMagic,
    UsesMagicFormula,
    OverHit,
    StaticReuse,
    StaticHitTime,
    ToggleMpPerLevel,
    StopAtFullHp,
    BlessedSpiritshot,
    IsPotion,
    NotUsedInC4,
    Dispellable,
    IsDance,
    TurnBack,
    RemoveTarget,
    SpoilOnHit,
    MobOnly,
    ConfusionMobOnly,
    UndeadOnly,
    DispelAll,
    FatalDot,
    HpLink,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrProp {
    RadiusByLevel,
    BaseLandRateByLevel,
    MagicLevelByLevel,
    HealPowerByLevel,
    ManaPowerByLevel,
    CpDamagePercentByLevel,
    AbsorbAbsByLevel,
    MaxChargesByLevel,
    AggroPointsByLevel,
    UnlockDoorChanceByLevel,
    CastRangeByLevel,
    EffectRangeByLevel,
    HitTimeByLevel,
    DurationMsByLevel,
    PowerByLevel,
    MpConsumeByLevel,
    MpInitialConsumeByLevel,
    ToggleMpConsumeByLevel,
    ItemConsumeIdByLevel,
    StackOrderByLevel,
    NegateId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrArrProp {
    NegateStats,
    BaneStackFamilies,
}

#[derive(Clone, Copy, Debug)]
pub struct ConditionDef {
    pub actor_hp_percent_at_most: Option<f64>,
    pub actor_standing: Option<bool>,
    pub clan_leader: Option<bool>,
    pub elemental_seeds: &'static [(&'static str, i32)],
    pub night: Option<bool>,
    pub siege_attacker: Option<bool>,
}

#[derive(Clone, Copy, Debug)]
pub struct RequiresDef {
    pub weapons_allowed: Option<i32>,
    pub weapon_kinds: &'static [&'static str],
    pub item_kind: Option<&'static str>,
    pub armor_kind: Option<&'static str>,
    pub armor_set_kind: Option<&'static str>,
    pub excluded_armor_set_kinds: &'static [&'static str],
    pub shield: Option<bool>,
    pub charges: Option<i32>,
    pub condition: Option<i32>,
    pub condition_value: Option<i32>,
}

#[derive(Clone, Copy, Debug)]
pub struct TickEffectDef {
    pub count: i32,
    pub interval_ms: i32,
    pub amount: Option<f64>,
    pub amount_by_level: &'static [f64],
}

#[derive(Clone, Copy, Debug)]
pub struct SelfEffectDef {
    pub effect: Option<&'static str>,
    pub effect_type: Option<&'static str>,
    pub trait_name: Option<&'static str>,
    pub stack_family: Option<&'static str>,
    pub stack_order: Option<f64>,
    pub duration_ms: Option<i32>,
    pub stats: &'static [(&'static str, StatValue)],
}

#[derive(Clone, Copy, Debug)]
pub struct CleanseEntryDef {
    pub category: Option<&'static str>,
    pub skill_id: Option<i32>,
    pub max_level: Option<i32>,
    pub max_level_by_level: &'static [i32],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CondStatConditionDef {
    pub actor_hp_percent_at_most: Option<f64>,
    pub moving: Option<bool>,
    pub seated: Option<bool>,
    pub walking: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CondStatRequiresDef {
    pub armor_kind: Option<&'static str>,
    pub armor_kinds: &'static [&'static str],
    pub excluded_armor_kinds: &'static [&'static str],
}

#[derive(Clone, Copy, Debug)]
pub struct ConditionalStatDef {
    pub condition: Option<CondStatConditionDef>,
    pub requires: Option<CondStatRequiresDef>,
    pub stats: &'static [(&'static str, StatValue)],
    pub stats_by_level: &'static [(&'static str, &'static [StatValue])],
}

#[derive(Clone, Copy, Debug)]
pub struct SituationalStatDef {
    pub position: &'static str,
    pub weapon_kinds: &'static [&'static str],
    pub stats: &'static [(&'static str, StatValue)],
}

#[derive(Clone, Copy, Debug)]
pub enum LethalDef {
    Disabled,
    SourceFormula,
    KillChance(f64),
    HalfKillChance(f64),
}

#[derive(Clone, Copy, Debug)]
pub enum RuleAttr {
    Str(StrProp, Option<&'static str>),
    Num(NumProp, f64),
    Bool(BoolProp, bool),
    Arr(ArrProp, &'static [f64]),
    StrArr(StrArrProp, &'static [&'static str]),
    Stats(&'static [(&'static str, StatValue)]),
    StatsByLevel(&'static [(&'static str, &'static [StatValue])]),
    Condition(ConditionDef),
    Requires(RequiresDef),
    Dot(TickEffectDef),
    Hot(TickEffectDef),
    ManaDot(TickEffectDef),
    ManaHot(TickEffectDef),
    SelfEffect(SelfEffectDef),
    Cleanse(&'static [CleanseEntryDef]),
    ConditionalStats(&'static [ConditionalStatDef]),
    SituationalStats(&'static [SituationalStatDef]),
    Lethal(LethalDef),
}

#[derive(Clone, Copy, Debug)]
pub struct SkillRuleEntry {
    pub skill_id: i32,
    pub attrs: &'static [RuleAttr],
}

#[derive(Clone, Copy, Debug)]
pub enum CoolTimeEntry {
    Scalar(f64),
    ByLevel(&'static [f64]),
}

#[derive(Clone, Debug)]
pub struct ResolvedCleanse {
    pub category: Option<&'static str>,
    pub skill_id: Option<i32>,
    pub max_level: Option<i32>,
    pub max_level_by_level: &'static [i32],
}

#[derive(Clone, Debug)]
pub struct ResolvedTick {
    pub count: i32,
    pub interval_ms: i32,
    pub amount: Option<f64>,
    pub amount_by_level: &'static [f64],
}

#[derive(Clone, Debug)]
pub struct ResolvedConditionalStat {
    pub condition: CondStatConditionDef,
    pub requires: Option<CondStatRequiresDef>,
    pub stats: Vec<(String, StatValue)>,
}

#[derive(Clone, Debug)]
pub struct ResolvedSituationalStat {
    pub position: &'static str,
    pub weapon_kinds: &'static [&'static str],
    pub stats: Vec<(String, StatValue)>,
}

#[derive(Clone, Debug)]
pub struct SkillSemantic {
    pub skill_type: String,
    pub target: String,
    pub source_target: Option<String>,
    pub radius: f64,
    pub effect: Option<String>,
    pub effect_type: Option<String>,
    pub has_effect_null: bool,
    pub has_effect_type_null: bool,
    pub effect_target_kind: Option<String>,
    pub self_effect: Option<SelfEffectDef>,
    pub trait_name: String,
    pub is_magic: Option<bool>,
    /// Explicit override for magic damage/formula routing when C4 `is_magic = 0`
    /// (immune to `magicMute`) still scales with `M.Atk` vs `M.Def`.
    pub uses_magic_formula: Option<bool>,
    pub effect_trait: Option<String>,
    pub ss_boost: Option<f64>,
    pub base_land_rate: Option<f64>,
    pub base_crit_rate: Option<f64>,
    /// Explicit C4 `level_depend` (None when the skill data omits it, so the
    /// effect-land caller can apply the per-effect default of 1/2).
    pub level_depend: Option<f64>,
    pub magic_level: Option<f64>,
    pub blow_chance: Option<f64>,
    pub heal_power: Option<f64>,
    pub mana_power: Option<f64>,
    pub mana_heal_percent: Option<f64>,
    pub cp_damage_percent: Option<f64>,
    pub absorb_part: f64,
    pub absorb_abs: f64,
    pub dot: Option<ResolvedTick>,
    pub mana_dot: Option<ResolvedTick>,
    pub mana_hot: Option<ResolvedTick>,
    pub hot: Option<ResolvedTick>,
    pub cleanse: Vec<ResolvedCleanse>,
    pub lethal: Option<LethalDef>,
    pub condition: Option<ConditionDef>,
    pub requires: Option<RequiresDef>,
    pub max_charges: Option<f64>,
    pub charge_on_use: Option<f64>,
    pub aggro_points: f64,
    pub over_hit: bool,
    pub unlock_door_chance: Option<f64>,
    pub cast_range: Option<f64>,
    pub effect_range: Option<f64>,
    pub static_reuse: bool,
    pub static_hit_time: bool,
    pub hit_time: Option<f64>,
    pub cool_time: Option<f64>,
    pub reuse_time: Option<f64>,
    pub duration_ms: Option<f64>,
    pub power: Option<f64>,
    pub mp_consume: Option<f64>,
    pub hp_consume: Option<f64>,
    pub mp_initial_consume: Option<f64>,
    pub toggle_mp_consume: Option<f64>,
    pub toggle_hp_consume: Option<f64>,
    pub toggle_interval_ms: Option<f64>,
    pub toggle_mp_per_level: bool,
    pub stop_at_full_hp: bool,
    pub item_consume_id: Option<f64>,
    pub item_consume_count: Option<f64>,
    pub create_item_id: Option<f64>,
    pub create_item_count: Option<f64>,
    pub seed_duration_ms: Option<f64>,
    pub npc_id: Option<f64>,
    pub teleport_where_type: Option<String>,
    pub blessed_spiritshot: bool,
    pub element: Option<f64>,
    pub multiplier: Option<f64>,
    pub is_potion: bool,
    pub feed: Option<f64>,
    pub cosmetic_value: Option<f64>,
    pub operate_type: Option<String>,
    pub negate_stats: Option<&'static [&'static str]>,
    pub negate_id: Option<&'static [f64]>,
    pub negate_power: Option<f64>,
    pub not_used_in_c4: bool,
    pub dispellable: Option<bool>,
    pub next_action_attack: bool,
    pub is_dance: bool,
    pub next_dance_cost: f64,
    pub turn_back: bool,
    pub remove_target: bool,
    pub spoil_on_hit: bool,
    pub max_level: Option<f64>,
    pub mob_only: bool,
    pub confusion_mob_only: bool,
    pub undead_only: bool,
    pub dispel_all: bool,
    pub fatal_dot: bool,
    pub hp_link: bool,
    pub max_cancelled: Option<f64>,
    pub stack_family: Option<String>,
    pub stack_order: Option<f64>,
    pub bane_stack_families: Option<&'static [&'static str]>,
    pub stats: Vec<(String, StatValue)>,
    pub conditional_stats: Vec<ResolvedConditionalStat>,
    pub situational_stats: Vec<ResolvedSituationalStat>,
}

fn find_rule(skill_id: i32) -> &'static [RuleAttr] {
    RULES
        .binary_search_by_key(&skill_id, |r| r.skill_id)
        .ok()
        .map(|idx| RULES[idx].attrs)
        .unwrap_or(&[])
}

fn find_cool_time(skill_id: i32) -> Option<CoolTimeEntry> {
    NEXT_ACTION_ATTACK_COOL_TIME
        .binary_search_by_key(&skill_id, |e| e.0)
        .ok()
        .map(|idx| NEXT_ACTION_ATTACK_COOL_TIME[idx].1)
}

fn find_stack_family(skill_id: i32) -> Option<&'static str> {
    STACK_FAMILY_BY_SKILL_ID
        .binary_search_by_key(&skill_id, |e| e.0)
        .ok()
        .map(|idx| STACK_FAMILY_BY_SKILL_ID[idx].1)
}

fn find_stack_order(skill_id: i32) -> Option<CoolTimeEntry> {
    STACK_ORDER_BY_SKILL_ID
        .binary_search_by_key(&skill_id, |e| e.0)
        .ok()
        .map(|idx| STACK_ORDER_BY_SKILL_ID[idx].1)
}

fn find_control_stack_family(effect: &str) -> Option<&'static str> {
    CONTROL_STACK_FAMILY_BY_EFFECT
        .iter()
        .find(|(k, _)| *k == effect)
        .map(|(_, v)| *v)
}

fn resolve_by_level(values: &[f64], level: i32) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let idx = ((level.max(1) - 1) as usize).min(values.len() - 1);
    Some(values[idx])
}

fn resolve_stat_by_level(values: &[StatValue], level: i32) -> Option<StatValue> {
    if values.is_empty() {
        return None;
    }
    let idx = ((level.max(1) - 1) as usize).min(values.len() - 1);
    Some(values[idx])
}

fn resolve_i32_by_level(values: &[i32], level: i32) -> Option<i32> {
    if values.is_empty() {
        return None;
    }
    let idx = ((level.max(1) - 1) as usize).min(values.len() - 1);
    Some(values[idx])
}

pub fn normalize_key(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut last_underscore = true;
    for ch in name.trim().chars() {
        let low = ch.to_ascii_lowercase();
        if low.is_ascii_alphanumeric() {
            out.push(low);
            last_underscore = false;
        } else if !last_underscore {
            out.push('_');
            last_underscore = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

fn is_self_name_pattern(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    low == "dash"
        || low == "self heal"
        || low.starts_with("ultimate ")
        || low.starts_with("totem spirit ")
        || low == "war cry"
        || low == "rage"
        || low == "rapid shot"
        || low == "deflect arrow"
        || low.ends_with(" aura")
        || low.starts_with("detect ")
}

struct Inferred {
    skill_type: &'static str,
    target: &'static str,
    effect: Option<String>,
    effect_type: Option<&'static str>,
    trait_name: &'static str,
    base_land_rate: Option<f64>,
    ss_boost: Option<f64>,
    blow_chance: Option<f64>,
    lethal: Option<LethalDef>,
}

fn infer_debuff(name: &str) -> Option<(String, &'static str, f64)> {
    let low = name.to_ascii_lowercase();
    if low.contains("sleep") {
        return Some(("sleep".to_string(), "sleep", 70.0));
    }
    if low.contains("stun") {
        return Some(("stun".to_string(), "shock", 50.0));
    }
    if low.contains("poison") {
        return Some(("poison".to_string(), "poison", 70.0));
    }
    if low.contains("bleed") {
        return Some(("bleed".to_string(), "bleed", 70.0));
    }
    if low.contains("root") {
        return Some(("root".to_string(), "root", 70.0));
    }
    if low.contains("hex") || low.contains("power break") {
        return Some((normalize_key(name), "debuff", 80.0));
    }
    if low.contains("entangle") || low.contains("cripple") || low.contains("slow") {
        return Some(("slow".to_string(), "slow", 70.0));
    }
    None
}

fn infer(name: &str, power: f64, buff_ms: f64, spell: bool, distance: f64) -> Inferred {
    let low = name.to_ascii_lowercase();
    let self_target = distance < 0.0 || is_self_name_pattern(name);

    if low.contains("heal") {
        return Inferred {
            skill_type: "heal",
            target: if self_target { "self" } else { "friendly" },
            effect: None,
            effect_type: None,
            trait_name: "heal",
            base_land_rate: None,
            ss_boost: Some(0.0),
            blow_chance: None,
            lethal: None,
        };
    }

    if low.contains("blow") || low.contains("backstab") {
        return Inferred {
            skill_type: "blow",
            target: "enemy",
            effect: None,
            effect_type: None,
            trait_name: "dagger",
            base_land_rate: None,
            ss_boost: Some(1.0),
            blow_chance: Some(if low.contains("mortal") { 50.0 } else { 70.0 }),
            lethal: if low.contains("deadly") || low.contains("backstab") {
                Some(LethalDef::HalfKillChance(5.0))
            } else {
                None
            },
        };
    }

    if buff_ms > 0.0 {
        if let Some((eff, tr, rate)) = infer_debuff(name) {
            return Inferred {
                skill_type: if power > 1.0 { "damageEffect" } else { "effect" },
                target: "enemy",
                effect: Some(eff),
                effect_type: Some("debuff"),
                trait_name: tr,
                base_land_rate: Some(rate),
                ss_boost: Some(if spell { 1.0 } else { 0.0 }),
                blow_chance: None,
                lethal: None,
            };
        }
        return Inferred {
            skill_type: "effect",
            target: "self",
            effect: Some(normalize_key(name)),
            effect_type: Some("buff"),
            trait_name: "buff",
            base_land_rate: Some(100.0),
            ss_boost: Some(0.0),
            blow_chance: None,
            lethal: None,
        };
    }

    Inferred {
        skill_type: "damage",
        target: if self_target { "self" } else { "enemy" },
        effect: None,
        effect_type: None,
        trait_name: if spell { "magic" } else { "physical" },
        base_land_rate: Some(if spell { 92.0 } else { 100.0 }),
        ss_boost: Some(1.0),
        blow_chance: None,
        lethal: None,
    }
}

pub fn stack_order_from_stats(
    stack_family: Option<&str>,
    stats: &[(String, StatValue)],
    level: i32,
) -> Option<f64> {
    let fam = stack_family?;
    let stat_num = |key: &str| -> Option<f64> {
        stats.iter().find(|(k, _)| k == key).and_then(|(_, v)| match v {
            StatValue::Num(n) if *n != 0.0 && n.is_finite() => Some(*n),
            _ => None,
        })
    };
    let lvl = level.max(1) as f64;
    match fam {
        "possession" => Some(1.0),
        "SpeedUp" => Some(stat_num("runSpdAdd").unwrap_or(lvl)),
        "pAtk" => Some(stat_num("pAtkMul").unwrap_or(lvl)),
        "pDef" => Some(lvl),
        "pAtkSpeedUp" => Some(stat_num("pAtkSpdMul").unwrap_or(lvl)),
        "mAtkSpeedUp" => Some(stat_num("castSpdMul").unwrap_or(lvl)),
        "mAtk" => Some(stat_num("mAtkMul").unwrap_or(lvl)),
        "MagicDefUp" => Some(lvl),
        "MaxHPUp" => Some(stat_num("maxHpMul").unwrap_or(lvl)),
        "DmgShield" => Some(lvl),
        _ => None,
    }
}

pub fn shot_boosts_heal(skill_type: &str) -> bool {
    matches!(skill_type, "heal" | "healHot" | "healCleanse")
}

/// HitRules.rollsMagicLevel, shared by players, bots and monsters.
/// Effects with their own land rate must not take a second failure roll.
pub fn rolls_magic_level(semantic: &SkillSemantic, magic: bool) -> bool {
    let offensive = semantic.target != "self" && semantic.effect_type.as_deref() != Some("buff");
    magic
        && offensive
        && semantic.skill_type != "blow"
        && !matches!(
            semantic.skill_type.as_str(),
            "effect"
                | "damageEffect"
                | "cancel"
                | "bane"
                | "aggroRemove"
                | "aggroReduceChar"
        )
}

pub fn hits_area(source_target: Option<&str>) -> bool {
    matches!(source_target, Some("area" | "front_area" | "aura"))
}

pub fn provokes_npc(target: &str, source_target: Option<&str>, skill_type: &str) -> bool {
    if target != "enemy" && (target != "corpse_mob" || !hits_area(source_target)) {
        return false;
    }
    !matches!(
        skill_type,
        "aggroRemove" | "aggroReduce" | "aggroReduceChar" | "blow"
    )
}

pub fn sourced_max_level(skill_id: i32) -> i32 {
    for attr in find_rule(skill_id) {
        if let RuleAttr::Num(NumProp::MaxLevel, v) = attr {
            return (*v as i32).max(0);
        }
    }
    0
}

pub struct SourcedLevelPatch {
    pub power: Option<f64>,
    pub mp: Option<f64>,
    pub hp: Option<f64>,
}

pub fn materialize_sourced_level(skill_id: i32, level: i32) -> SourcedLevelPatch {
    let attrs = find_rule(skill_id);
    let get_num = |prop: NumProp| -> Option<f64> {
        attrs.iter().find_map(|a| match a {
            RuleAttr::Num(p, v) if *p == prop => Some(*v),
            _ => None,
        })
    };
    let get_arr = |prop: ArrProp| -> Option<f64> {
        attrs.iter().find_map(|a| match a {
            RuleAttr::Arr(p, vals) if *p == prop => resolve_by_level(vals, level),
            _ => None,
        })
    };
    SourcedLevelPatch {
        power: get_arr(ArrProp::PowerByLevel).or_else(|| get_num(NumProp::Power)),
        mp: get_arr(ArrProp::MpConsumeByLevel).or_else(|| get_num(NumProp::MpConsume)),
        hp: get_num(NumProp::HpConsume),
    }
}

pub fn resolve_rule(
    skill_id: i32,
    level: i32,
    name: &str,
    power: f64,
    buff_ms: f64,
    spell: bool,
    distance: f64,
) -> SkillSemantic {
    let attrs = find_rule(skill_id);
    let inf = infer(name, power, buff_ms, spell, distance);
    let lvl = if level > 0 { level } else { 1 };

    let mut has_effect = false;
    let mut rule_effect: Option<&'static str> = None;
    let mut has_effect_type = false;
    let mut rule_effect_type: Option<&'static str> = None;
    let mut has_lethal = false;
    let mut rule_lethal: Option<LethalDef> = None;

    let mut str_props: BTreeMap<u8, Option<&'static str>> = BTreeMap::new();
    let mut num_props: BTreeMap<u8, f64> = BTreeMap::new();
    let mut bool_props: BTreeMap<u8, bool> = BTreeMap::new();
    let mut arr_props: BTreeMap<u8, &'static [f64]> = BTreeMap::new();
    let mut str_arr_props: BTreeMap<u8, &'static [&'static str]> = BTreeMap::new();

    let mut rule_stats: &'static [(&'static str, StatValue)] = &[];
    let mut rule_stats_by_level: &'static [(&'static str, &'static [StatValue])] = &[];
    let mut rule_condition: Option<ConditionDef> = None;
    let mut rule_requires: Option<RequiresDef> = None;
    let mut rule_dot: Option<TickEffectDef> = None;
    let mut rule_hot: Option<TickEffectDef> = None;
    let mut rule_mana_dot: Option<TickEffectDef> = None;
    let mut rule_mana_hot: Option<TickEffectDef> = None;
    let mut rule_self_effect: Option<SelfEffectDef> = None;
    let mut rule_cleanse: &'static [CleanseEntryDef] = &[];
    let mut rule_cond_stats: &'static [ConditionalStatDef] = &[];
    let mut rule_sit_stats: &'static [SituationalStatDef] = &[];

    for attr in attrs {
        match attr {
            RuleAttr::Str(p, v) => {
                if *p == StrProp::Effect {
                    has_effect = true;
                    rule_effect = *v;
                } else if *p == StrProp::EffectType {
                    has_effect_type = true;
                    rule_effect_type = *v;
                } else {
                    str_props.insert(*p as u8, *v);
                }
            }
            RuleAttr::Num(p, v) => {
                num_props.insert(*p as u8, *v);
            }
            RuleAttr::Bool(p, v) => {
                bool_props.insert(*p as u8, *v);
            }
            RuleAttr::Arr(p, v) => {
                arr_props.insert(*p as u8, *v);
            }
            RuleAttr::StrArr(p, v) => {
                str_arr_props.insert(*p as u8, *v);
            }
            RuleAttr::Stats(s) => rule_stats = s,
            RuleAttr::StatsByLevel(s) => rule_stats_by_level = s,
            RuleAttr::Condition(c) => rule_condition = Some(*c),
            RuleAttr::Requires(r) => rule_requires = Some(*r),
            RuleAttr::Dot(d) => rule_dot = Some(*d),
            RuleAttr::Hot(h) => rule_hot = Some(*h),
            RuleAttr::ManaDot(d) => rule_mana_dot = Some(*d),
            RuleAttr::ManaHot(h) => rule_mana_hot = Some(*h),
            RuleAttr::SelfEffect(s) => rule_self_effect = Some(*s),
            RuleAttr::Cleanse(c) => rule_cleanse = c,
            RuleAttr::ConditionalStats(c) => rule_cond_stats = c,
            RuleAttr::SituationalStats(s) => rule_sit_stats = s,
            RuleAttr::Lethal(l) => {
                has_lethal = true;
                rule_lethal = Some(*l);
            }
        }
    }

    let get_str = |p: StrProp| -> Option<&'static str> { str_props.get(&(p as u8)).copied().flatten() };
    let get_num = |p: NumProp| -> Option<f64> { num_props.get(&(p as u8)).copied() };
    let get_bool = |p: BoolProp| -> Option<bool> { bool_props.get(&(p as u8)).copied() };
    let get_arr = |p: ArrProp| -> Option<f64> {
        arr_props
            .get(&(p as u8))
            .and_then(|vals| resolve_by_level(vals, lvl))
    };

    let effect = if has_effect {
        rule_effect.map(str::to_string)
    } else {
        inf.effect
    };
    let effect_type = if has_effect_type {
        rule_effect_type.map(str::to_string)
    } else {
        inf.effect_type.map(str::to_string)
    };
    let sourced_stack_family = find_stack_family(skill_id)
        .or_else(|| effect.as_deref().and_then(find_control_stack_family));
    let target = get_str(StrProp::Target).unwrap_or(inf.target).to_string();

    let mut stats_map: BTreeMap<String, StatValue> = BTreeMap::new();
    for (k, v) in rule_stats {
        stats_map.insert((*k).to_string(), *v);
    }
    for (k, vals) in rule_stats_by_level {
        if let Some(v) = resolve_stat_by_level(vals, lvl) {
            stats_map.insert((*k).to_string(), v);
        }
    }
    let stats: Vec<(String, StatValue)> = stats_map.into_iter().collect();

    let stack_family = get_str(StrProp::StackFamily)
        .or(sourced_stack_family)
        .map(str::to_string);

    let cool_from_table = find_cool_time(skill_id).and_then(|entry| match entry {
        CoolTimeEntry::Scalar(v) => Some(v),
        CoolTimeEntry::ByLevel(vals) => resolve_by_level(vals, lvl),
    });

    let stack_order_from_table = find_stack_order(skill_id).and_then(|entry| match entry {
        CoolTimeEntry::Scalar(v) => Some(v),
        CoolTimeEntry::ByLevel(vals) => resolve_by_level(vals, lvl),
    });

    let stack_order = get_arr(ArrProp::StackOrderByLevel)
        .or_else(|| get_num(NumProp::StackOrder))
        .or(stack_order_from_table)
        .or_else(|| {
            effect
                .as_deref()
                .and_then(find_control_stack_family)
                .map(|_| 1.0)
        })
        .or_else(|| stack_order_from_stats(stack_family.as_deref(), &stats, lvl));

    let map_tick = |t: TickEffectDef, is_hot: bool| -> ResolvedTick {
        let amt = if is_hot {
            resolve_by_level(t.amount_by_level, lvl).or(t.amount)
        } else {
            t.amount
        };
        ResolvedTick {
            count: t.count,
            interval_ms: t.interval_ms,
            amount: amt,
            amount_by_level: t.amount_by_level,
        }
    };

    let cleanse = rule_cleanse
        .iter()
        .map(|entry| ResolvedCleanse {
            category: entry.category,
            skill_id: entry.skill_id,
            max_level: resolve_i32_by_level(entry.max_level_by_level, lvl).or(entry.max_level),
            max_level_by_level: entry.max_level_by_level,
        })
        .collect();

    let conditional_stats = rule_cond_stats
        .iter()
        .map(|entry| {
            let mut st: BTreeMap<String, StatValue> = BTreeMap::new();
            for (k, v) in entry.stats {
                st.insert((*k).to_string(), *v);
            }
            for (k, vals) in entry.stats_by_level {
                if let Some(v) = resolve_stat_by_level(vals, lvl) {
                    st.insert((*k).to_string(), v);
                }
            }
            ResolvedConditionalStat {
                condition: entry.condition.unwrap_or(CondStatConditionDef {
                    actor_hp_percent_at_most: None,
                    moving: None,
                    seated: None,
                    walking: None,
                }),
                requires: entry.requires,
                stats: st.into_iter().collect(),
            }
        })
        .collect();

    let situational_stats = rule_sit_stats
        .iter()
        .map(|entry| ResolvedSituationalStat {
            position: entry.position,
            weapon_kinds: entry.weapon_kinds,
            stats: entry
                .stats
                .iter()
                .map(|(k, v)| ((*k).to_string(), *v))
                .collect(),
        })
        .collect();

    SkillSemantic {
        skill_type: get_str(StrProp::SkillType)
            .unwrap_or(inf.skill_type)
            .to_string(),
        target: target.clone(),
        source_target: get_str(StrProp::SourceTarget).map(str::to_string),
        radius: get_arr(ArrProp::RadiusByLevel)
            .or_else(|| get_num(NumProp::Radius))
            .unwrap_or(if target == "party" { 80.0 } else { 0.0 }),
        has_effect_null: has_effect && effect.is_none(),
        has_effect_type_null: has_effect_type && effect_type.is_none(),
        effect,
        effect_type,
        effect_target_kind: get_str(StrProp::EffectTargetKind).map(str::to_string),
        self_effect: rule_self_effect,
        trait_name: get_str(StrProp::Trait)
            .unwrap_or(inf.trait_name)
            .to_string(),
        is_magic: get_bool(BoolProp::IsMagic),
        uses_magic_formula: get_bool(BoolProp::UsesMagicFormula),
        effect_trait: get_str(StrProp::EffectTrait).map(str::to_string),
        ss_boost: get_num(NumProp::SsBoost).or(inf.ss_boost),
        base_land_rate: get_arr(ArrProp::BaseLandRateByLevel)
            .or_else(|| get_num(NumProp::BaseLandRate))
            .or(inf.base_land_rate),
        base_crit_rate: get_num(NumProp::BaseCritRate),
        level_depend: get_num(NumProp::LevelDepend),
        magic_level: get_arr(ArrProp::MagicLevelByLevel).or_else(|| get_num(NumProp::MagicLevel)),
        blow_chance: get_num(NumProp::BlowChance).or(inf.blow_chance),
        heal_power: get_arr(ArrProp::HealPowerByLevel).or_else(|| get_num(NumProp::HealPower)),
        mana_power: get_arr(ArrProp::ManaPowerByLevel).or_else(|| get_num(NumProp::ManaPower)),
        mana_heal_percent: get_num(NumProp::ManaHealPercent),
        cp_damage_percent: get_arr(ArrProp::CpDamagePercentByLevel),
        absorb_part: get_num(NumProp::AbsorbPart).unwrap_or(0.0),
        absorb_abs: get_arr(ArrProp::AbsorbAbsByLevel).unwrap_or(0.0),
        dot: rule_dot.map(|d| map_tick(d, false)),
        mana_dot: rule_mana_dot.map(|d| map_tick(d, false)),
        mana_hot: rule_mana_hot.map(|h| map_tick(h, true)),
        hot: rule_hot.map(|h| map_tick(h, true)),
        cleanse,
        lethal: if has_lethal { rule_lethal } else { inf.lethal },
        condition: rule_condition,
        requires: rule_requires,
        max_charges: get_arr(ArrProp::MaxChargesByLevel).or_else(|| get_num(NumProp::MaxCharges)),
        charge_on_use: get_num(NumProp::ChargeOnUse),
        aggro_points: get_arr(ArrProp::AggroPointsByLevel)
            .or_else(|| get_num(NumProp::AggroPoints))
            .unwrap_or(0.0),
        over_hit: get_bool(BoolProp::OverHit).unwrap_or(false),
        unlock_door_chance: get_arr(ArrProp::UnlockDoorChanceByLevel)
            .or_else(|| get_num(NumProp::UnlockDoorChance)),
        cast_range: get_arr(ArrProp::CastRangeByLevel).or_else(|| get_num(NumProp::CastRange)),
        effect_range: get_arr(ArrProp::EffectRangeByLevel)
            .or_else(|| get_num(NumProp::EffectRange)),
        static_reuse: get_bool(BoolProp::StaticReuse).unwrap_or(false),
        static_hit_time: get_bool(BoolProp::StaticHitTime).unwrap_or(false),
        hit_time: get_arr(ArrProp::HitTimeByLevel).or_else(|| get_num(NumProp::HitTime)),
        cool_time: get_num(NumProp::CoolTime).or(cool_from_table),
        reuse_time: get_num(NumProp::ReuseTime),
        duration_ms: get_arr(ArrProp::DurationMsByLevel).or_else(|| get_num(NumProp::DurationMs)),
        power: get_arr(ArrProp::PowerByLevel).or_else(|| get_num(NumProp::Power)),
        mp_consume: get_arr(ArrProp::MpConsumeByLevel).or_else(|| get_num(NumProp::MpConsume)),
        hp_consume: get_num(NumProp::HpConsume),
        mp_initial_consume: get_arr(ArrProp::MpInitialConsumeByLevel)
            .or_else(|| get_num(NumProp::MpInitialConsume)),
        toggle_mp_consume: get_arr(ArrProp::ToggleMpConsumeByLevel)
            .or_else(|| get_num(NumProp::ToggleMpConsume)),
        toggle_hp_consume: get_num(NumProp::ToggleHpConsume),
        toggle_interval_ms: get_num(NumProp::ToggleIntervalMs),
        toggle_mp_per_level: get_bool(BoolProp::ToggleMpPerLevel).unwrap_or(false),
        stop_at_full_hp: get_bool(BoolProp::StopAtFullHp).unwrap_or(false),
        item_consume_id: get_arr(ArrProp::ItemConsumeIdByLevel)
            .or_else(|| get_num(NumProp::ItemConsumeId)),
        item_consume_count: get_num(NumProp::ItemConsumeCount),
        create_item_id: get_num(NumProp::CreateItemId),
        create_item_count: get_num(NumProp::CreateItemCount),
        seed_duration_ms: get_num(NumProp::SeedDurationMs),
        npc_id: get_num(NumProp::NpcId),
        teleport_where_type: get_str(StrProp::TeleportWhereType).map(str::to_string),
        blessed_spiritshot: get_bool(BoolProp::BlessedSpiritshot).unwrap_or(false),
        element: get_num(NumProp::Element),
        multiplier: get_num(NumProp::Multiplier),
        is_potion: get_bool(BoolProp::IsPotion).unwrap_or(false),
        feed: get_num(NumProp::Feed),
        cosmetic_value: get_num(NumProp::CosmeticValue),
        operate_type: get_str(StrProp::OperateType).map(str::to_string),
        negate_stats: str_arr_props.get(&(StrArrProp::NegateStats as u8)).copied(),
        negate_id: arr_props.get(&(ArrProp::NegateId as u8)).copied(),
        negate_power: get_num(NumProp::NegatePower),
        not_used_in_c4: get_bool(BoolProp::NotUsedInC4).unwrap_or(false),
        dispellable: get_bool(BoolProp::Dispellable),
        next_action_attack: find_cool_time(skill_id).is_some(),
        is_dance: get_bool(BoolProp::IsDance).unwrap_or(false),
        next_dance_cost: get_num(NumProp::NextDanceCost).unwrap_or(0.0),
        turn_back: get_bool(BoolProp::TurnBack).unwrap_or(false),
        remove_target: get_bool(BoolProp::RemoveTarget).unwrap_or(false),
        spoil_on_hit: get_bool(BoolProp::SpoilOnHit).unwrap_or(false),
        max_level: get_num(NumProp::MaxLevel),
        mob_only: get_bool(BoolProp::MobOnly).unwrap_or(false),
        confusion_mob_only: get_bool(BoolProp::ConfusionMobOnly).unwrap_or(false),
        undead_only: get_bool(BoolProp::UndeadOnly).unwrap_or(false),
        dispel_all: get_bool(BoolProp::DispelAll).unwrap_or(false),
        fatal_dot: get_bool(BoolProp::FatalDot).unwrap_or(false),
        hp_link: get_bool(BoolProp::HpLink).unwrap_or(false),
        max_cancelled: get_num(NumProp::MaxCancelled),
        stack_family,
        stack_order,
        bane_stack_families: str_arr_props
            .get(&(StrArrProp::BaneStackFamilies as u8))
            .copied(),
        stats,
        conditional_stats,
        situational_stats,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_inferred_and_sourced_skills() {
        let blow = resolve_rule(0, 1, "Mortal Blow", 100.0, 0.0, false, 40.0);
        assert_eq!(blow.skill_type, "blow");
        assert_eq!(blow.blow_chance, Some(50.0));

        assert!(shot_boosts_heal("heal"));
        assert!(!shot_boosts_heal("damage"));
        assert!(hits_area(Some("area")));
        assert!(!provokes_npc("enemy", None, "blow"));
        assert!(provokes_npc("enemy", None, "damage"));
    }

    #[test]
    fn arcane_chaos_shares_multi_debuff_stack_with_vortex_skills() {
        // Positive control: the four Vortex skills and Dark Vortex share the C4
        // multi_debuff slot (stackFamily multiple_debuff, stackOrder 1).
        let fire = resolve_rule(1339, 1, "Fire Vortex", 140.0, 30_000.0, true, 900.0);
        assert_eq!(fire.stack_family.as_deref(), Some("multiple_debuff"));
        assert_eq!(fire.stack_order, Some(1.0));

        // RED: Arcane Chaos (1338) has C4 abnormal_type multi_debuff and must
        // share the same stack family/order so it cannot stack with a Vortex.
        let arcane = resolve_rule(1338, 1, "Arcane Chaos", 40.0, 30_000.0, true, 600.0);
        assert_eq!(
            arcane.stack_family.as_deref(),
            Some("multiple_debuff"),
            "Arcane Chaos (1338) must share the C4 multi_debuff stack family"
        );
        assert_eq!(arcane.stack_order, Some(1.0));

        // Negative control: a control debuff keeps its own family/order.
        let stun = resolve_rule(100, 1, "Stun Attack", 30.0, 9_000.0, false, 40.0);
        assert_eq!(stun.stack_family.as_deref(), Some("Stun"));
        assert_eq!(stun.stack_order, Some(1.0));
    }

    #[test]
    fn periodic_rule_summary_and_lookup_match_rules_table() {
        let summary = periodic_rule_summary();
        assert_eq!(summary.dot_count, 33);
        assert_eq!(summary.hot_count, 15);
        assert_eq!(summary.manadot_count, 8);
        let poison_84 = periodic_tick_def(84).expect("skill 84 tick");
        assert_eq!(poison_84.count, 10);
        assert_eq!(poison_84.interval_ms, 3000);
        assert_eq!(poison_84.amount, None);
        assert_eq!(poison_84.amount_by_level, &[38.0, 44.0, 48.0]);
        let hot_4787 = periodic_tick_def(4787).expect("skill 4787 BOSS Chant of Life tick");
        assert_eq!(hot_4787.count, 15);
        assert_eq!(hot_4787.interval_ms, 1000);
        assert_eq!(hot_4787.amount, None);
        assert_eq!(hot_4787.amount_by_level.len(), 12);
        assert_eq!(hot_4787.amount_by_level[0], 50.0);
        assert_eq!(hot_4787.amount_by_level[11], 414.0);
        assert!(periodic_tick_def(100).is_none());
    }
}

impl SkillSemantic {
    /// Whether this skill routes damage/scaling through the magic formula
    /// (`M.Atk` vs `M.Def`), independently of whether `magicMute` silences it.
    pub fn uses_magic_formula_effective(&self, fallback_spell: bool) -> bool {
        self.uses_magic_formula
            .or(self.is_magic)
            .unwrap_or(fallback_spell)
    }
}

/// Counts of periodic effect definitions stored in `skill_rules_data::RULES`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeriodicRuleSummary {
    pub dot_count: usize,
    pub hot_count: usize,
    pub manadot_count: usize,
}

/// Counts all `Dot`, `Hot`, and `ManaDot` entries in `skill_rules_data::RULES`.
pub fn periodic_rule_summary() -> PeriodicRuleSummary {
    let mut dot_count = 0usize;
    let mut hot_count = 0usize;
    let mut manadot_count = 0usize;
    for entry in RULES {
        for attr in entry.attrs {
            match attr {
                RuleAttr::Dot(_) => dot_count += 1,
                RuleAttr::Hot(_) => hot_count += 1,
                RuleAttr::ManaDot(_) => manadot_count += 1,
                _ => {}
            }
        }
    }
    PeriodicRuleSummary {
        dot_count,
        hot_count,
        manadot_count,
    }
}

/// C4 abnormal slot level (`1..=9`) for Negate/Cancel filtering, decoupled from
/// `SkillSemantic::stack_order` (which stores buff-replacement priority such as
/// `runSpdAdd`, `reflectDam`, fractional multipliers, or boss priorities).
pub fn abnormal_slot_level(
    skill_id: i32,
    skill_level: i32,
    effect: Option<&str>,
    trait_name: &str,
    max_level: i32,
) -> i64 {
    match skill_id {
        1160 => return if skill_level <= 1 { 2 } else { 3 },
        1206 => {
            return match skill_level {
                ..=1 => 1,
                2..=5 => 2,
                _ => 3,
            };
        }
        _ => {}
    }
    let is_control_effect = matches!(
        effect,
        Some(
            "stun"
                | "shock"
                | "root"
                | "hold"
                | "hold_undead"
                | "sleep"
                | "silence"
                | "magic_mute"
                | "physical_mute"
                | "mute"
                | "paralyze"
                | "paralysis"
                | "anchor"
                | "petrify"
                | "fear"
                | "confusion"
                | "discord"
                | "bluff"
        )
    ) || matches!(
        trait_name,
        "shock"
            | "stun"
            | "root"
            | "sleep"
            | "paralyze"
            | "fear"
            | "confusion"
            | "derangement"
    );
    if is_control_effect {
        return 1;
    }
    let lv = skill_level.max(1);
    let max_lv = max_level.max(lv);
    if max_lv <= 9 {
        i64::from(lv)
    } else {
        i64::from(1 + ((lv - 1) * 8) / (max_lv - 1))
    }
}

/// Looks up the first `Dot`, `Hot`, or `ManaDot` tick definition for `skill_id`
/// in `skill_rules_data::RULES`.
pub fn periodic_tick_def(skill_id: i32) -> Option<TickEffectDef> {
    let entry = RULES.iter().find(|e| e.skill_id == skill_id)?;
    for attr in entry.attrs {
        match attr {
            RuleAttr::Dot(t) | RuleAttr::Hot(t) | RuleAttr::ManaDot(t) => return Some(*t),
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod abnormal_slot_level_tests {
    use super::*;

    #[test]
    fn abnormal_slot_level_decouples_from_stack_order_and_bounds_multilevel_debuffs() {
        // Buffs with raw stat stack_order keep replacement priority untouched while slot level stays 1..=3.
        let ww2 = resolve_rule(1204, 2, "Wind Walk", 0.0, 1_200_000.0, true, 400.0);
        assert_eq!(ww2.stack_order, Some(33.0));
        assert_eq!(
            abnormal_slot_level(1204, 2, ww2.effect.as_deref(), &ww2.trait_name, 2),
            2
        );
        let sww2 = resolve_rule(1144, 2, "Servitor Wind Walk", 0.0, 1_200_000.0, true, 400.0);
        assert_eq!(
            abnormal_slot_level(1144, 2, sww2.effect.as_deref(), &sww2.trait_name, 2),
            2
        );
        let ref3 = resolve_rule(86, 3, "Reflect Damage", 0.0, 1_200_000.0, false, 0.0);
        assert_eq!(ref3.stack_order, Some(3.0));
        assert_eq!(
            abnormal_slot_level(86, 3, ref3.effect.as_deref(), &ref3.trait_name, 3),
            3
        );
        let qsp = resolve_rule(2077, 1, "Quick Step Potion", 0.0, 1_200_000.0, false, 0.0);
        assert_eq!(
            abnormal_slot_level(2077, 1, qsp.effect.as_deref(), &qsp.trait_name, 1),
            1
        );

        // Control debuffs with >9 skill levels always map to slot level 1.
        for (sid, name, lv) in [
            (1069, "Sleep", 24),
            (1097, "Dreaming Spirit", 20),
            (1201, "Dryad Root", 33),
            (1208, "Seal of Binding", 17),
            (92, "Shield Stun", 52),
            (260, "Hammer Crush", 37),
            (281, "Soul Breaker", 37),
            (48, "Thunder Storm", 37),
            (101, "Stun Shot", 24),
            (1064, "Silence", 14),
            (1092, "Fear", 19),
            (1169, "Curse Fear", 14),
            (2, "Confusion", 19),
            (4117, "Paralysis", 12),
        ] {
            let sem = resolve_rule(sid, lv, name, 0.0, 30_000.0, true, 600.0);
            assert_eq!(
                abnormal_slot_level(sid, lv, sem.effect.as_deref(), &sem.trait_name, lv),
                1,
                "skill {sid} ({name}) lv {lv} must have abnormal slot level 1"
            );
        }

        // Non-control multi-level debuffs/DoTs scale monotonically into 1..=9.
        for (sid, name, max_lv) in [
            (223, "Sting", 49),
            (4088, "Bleed", 12),
            (95, "Cripple", 20),
            (1164, "Curse:Weakness", 19),
            (1263, "Curse Gloom", 13),
        ] {
            let sem1 = resolve_rule(sid, 1, name, 0.0, 30_000.0, true, 600.0);
            let semm = resolve_rule(sid, max_lv, name, 0.0, 30_000.0, true, 600.0);
            assert_eq!(
                abnormal_slot_level(sid, 1, sem1.effect.as_deref(), &sem1.trait_name, max_lv),
                1
            );
            assert_eq!(
                abnormal_slot_level(sid, max_lv, semm.effect.as_deref(), &semm.trait_name, max_lv),
                9
            );
        }

        // Explicit tiered slows / wind shackle.
        let slow = resolve_rule(1160, 1, "Slow", 0.0, 120_000.0, true, 600.0);
        assert_eq!(abnormal_slot_level(1160, 1, slow.effect.as_deref(), &slow.trait_name, 15), 2);
        assert_eq!(abnormal_slot_level(1160, 15, slow.effect.as_deref(), &slow.trait_name, 15), 3);
        let ws = resolve_rule(1206, 1, "Wind Shackle", 0.0, 120_000.0, true, 600.0);
        assert_eq!(abnormal_slot_level(1206, 1, ws.effect.as_deref(), &ws.trait_name, 19), 1);
        assert_eq!(abnormal_slot_level(1206, 19, ws.effect.as_deref(), &ws.trait_name, 19), 3);
    }

    #[test]
    fn rules_table_is_strictly_sorted_without_duplicates_and_covers_all_wave5_buckets() {
        assert!(!RULES.is_empty());
        for pair in RULES.windows(2) {
            assert!(
                pair[0].skill_id < pair[1].skill_id,
                "RULES must be strictly ascending without duplicates: {} >= {}",
                pair[0].skill_id,
                pair[1].skill_id
            );
        }
        for entry in RULES {
            assert!(
                !entry.attrs.is_empty(),
                "skill {} must have at least one RuleAttr",
                entry.skill_id
            );
        }

        // Bucket 1 (<2000): mount, fishing, noblesse active skills
        let s325 = resolve_rule(325, 1, "Strider Siege Assault", 15005.0, 0.0, false, 40.0);
        assert_eq!(s325.skill_type, "damage");
        assert_eq!(s325.target, "enemy");
        assert_eq!(s325.is_magic, Some(false));
        assert_eq!(s325.item_consume_id, Some(3031.0));
        assert_eq!(s325.item_consume_count, Some(5.0));

        let s327 = resolve_rule(327, 1, "Wyvern Aegis", 0.0, 9000.0, false, -1.0);
        assert_eq!(s327.skill_type, "effect");
        assert_eq!(s327.effect_type.as_deref(), Some("buff"));
        assert_eq!(s327.target, "self");
        assert!(s327.stats.iter().any(|(k, v)| k == "pDefAdd" && *v == StatValue::Num(7000.0)));
        assert!(s327.stats.iter().any(|(k, v)| k == "mDefAdd" && *v == StatValue::Num(6000.0)));

        let s1312 = resolve_rule(1312, 1, "Fishing", 0.0, 0.0, true, -1.0);
        assert_eq!(s1312.skill_type, "dummy");
        assert_eq!(s1312.target, "self");
        assert_ne!(s1312.skill_type, "damage");

        let s1324 = resolve_rule(1324, 1, "Summon CP Potion", 0.0, 0.0, false, -1.0);
        assert_eq!(s1324.skill_type, "createItem");
        assert_eq!(s1324.item_consume_id, Some(1785.0));
        assert_eq!(s1324.item_consume_count, Some(80.0));
        assert_eq!(s1324.create_item_id, Some(5592.0));
        assert_eq!(s1324.create_item_count, Some(20.0));

        let s1326 = resolve_rule(1326, 1, "Harmony of Noblesse", 250.0, 0.0, true, 700.0);
        assert_eq!(s1326.skill_type, "damage");
        assert_eq!(s1326.source_target.as_deref(), Some("area"));
        assert_eq!(s1326.is_magic, Some(true));
        assert_eq!(
            s1326.condition.as_ref().map(|c| c.elemental_seeds),
            Some(&[("any", 4)][..])
        );

        let s1327 = resolve_rule(1327, 1, "Symphony of Noblesse", 400.0, 0.0, true, 700.0);
        assert_eq!(s1327.skill_type, "damage");
        assert_eq!(s1327.source_target.as_deref(), Some("area"));
        assert_eq!(s1327.is_magic, Some(true));
        assert_eq!(
            s1327.condition.as_ref().map(|c| c.elemental_seeds),
            Some(&[("any", 8)][..])
        );

        // Bucket 2 (2000..3999): item & weapon SA skills
        let s2100 = resolve_rule(2100, 1, "Escape: 1 second", 0.0, 0.0, false, -1.0);
        assert_eq!(s2100.skill_type, "recall");
        assert_eq!(s2100.target, "self");
        assert_eq!(s2100.hit_time, Some(1000.0));
        assert!(s2100.static_hit_time);

        let s2104 = resolve_rule(2104, 1, "Greater Compressed Package of Soulshots: No-grade", 0.0, 0.0, false, -1.0);
        assert_eq!(s2104.skill_type, "createItem");
        assert_eq!(s2104.create_item_id, Some(1835.0));
        assert_eq!(s2104.create_item_count, Some(1000.0));

        let s3571 = resolve_rule(3571, 1, "Special Ability: Crt. Stun", 70.0, 9000.0, false, -1.0);
        assert_eq!(s3571.skill_type, "effect");
        assert_eq!(s3571.effect.as_deref(), Some("stun"));
        assert_eq!(s3571.effect_type.as_deref(), Some("debuff"));

        // Bucket 3 (4000+): mob/raid/NPC/servitor skills
        let s4001 = resolve_rule(4001, 1, "NPC Wind Strike", 18.0, 0.0, true, 600.0);
        assert_eq!(s4001.skill_type, "damage");
        assert_eq!(s4001.trait_name, "wind");
        assert_eq!(s4001.is_magic, Some(true));

        let s4046 = resolve_rule(4046, 1, "Sleep", 80.0, 30000.0, true, 600.0);
        assert_eq!(s4046.skill_type, "effect");
        assert_eq!(s4046.trait_name, "sleep");
        assert_eq!(s4046.effect_type.as_deref(), Some("debuff"));

        let s4065 = resolve_rule(4065, 1, "NPC Heal", 83.0, 0.0, true, 600.0);
        assert_eq!(s4065.skill_type, "heal");
        assert_eq!(s4065.target, "friendly");
        assert!(!provokes_npc(&s4065.target, s4065.source_target.as_deref(), &s4065.skill_type));

        let s4344 = resolve_rule(4344, 3, "Clan Hall: Shield", 0.0, 1200000.0, true, 400.0);
        assert_eq!(s4344.skill_type, "effect");
        assert_eq!(s4344.effect_type.as_deref(), Some("buff"));
        assert!(s4344.stats.iter().any(|(k, v)| k == "pDefMul" && *v == StatValue::Num(1.15)));

        let s4703 = resolve_rule(4703, 13, "Gift of Seraphim", 0.0, 0.0, true, -1.0);
        assert_eq!(s4703.skill_type, "effect");
        assert_eq!(s4703.target, "party");
        assert!(s4703.stats.iter().any(|(k, v)| k == "mReuseMul" && *v == StatValue::Num(0.65)));

        // Negative control: uncataloged synthetic skill ID is absent from RULES
        assert!(RULES.binary_search_by_key(&999_999, |r| r.skill_id).is_err());
    }

    #[test]
    fn wave5_buff_stack_order_and_ssq_stats_and_4787_hot_match_canonical_c4() {
        // 1. Exact stack_family + stack_order parity with player buff counterparts across all levels.
        let multi_level_pairs: &[(i32, i32, i32)] = &[
            (4348, 1048, 6), // Clan Hall: Bless the Soul vs Bless the Soul
            (4395, 1048, 6), // NPC Bless the Soul vs Bless the Soul
            (4352, 1062, 2), // Clan Hall: Berserker Spirit vs Berserker Spirit
            (4608, 1062, 2), // NPC Clan Buff - Berserk vs Berserker Spirit
            (4353, 1243, 6), // Clan Hall: Bless Shield vs Bless Shield
            (4398, 1243, 6), // NPC Bless Shield vs Bless Shield
            (4354, 1268, 4), // Clan Hall: Vampiric Rage vs Vampiric Rage
            (7005, 1268, 4), // Greater Chant of Vampire vs Vampiric Rage
            (4358, 1240, 3), // Clan Hall: Guidance vs Guidance
            (4403, 1240, 3), // NPC Guidance vs Guidance
            (4359, 1077, 3), // Clan Hall: Focus vs Focus
            (4404, 1077, 3), // NPC Focus vs Focus
            (4610, 1077, 3), // NPC Clan Buff - Focus vs Focus
            (4645, 1077, 3), // Area Buff - Focus vs Focus
            (4360, 1242, 3), // Clan Hall: Death Whisper vs Death Whisper
            (4405, 1242, 3), // NPC Death Whisper vs Death Whisper
            (4611, 1242, 3), // NPC Clan Buff - Death Whisper vs Death Whisper
            (4646, 1242, 3), // Area Buff - Death Whisper vs Death Whisper
            (4406, 1087, 3), // NPC Agility vs Agility
        ];
        for &(npc_sid, player_sid, max_lv) in multi_level_pairs {
            for lv in 1..=max_lv {
                let npc = resolve_rule(npc_sid, lv, "", 0.0, 1_200_000.0, true, 400.0);
                let player = resolve_rule(player_sid, lv, "", 0.0, 1_200_000.0, true, 400.0);
                assert_eq!(
                    npc.stack_family, player.stack_family,
                    "skill {npc_sid} lv {lv} stack_family mismatch vs player {player_sid}"
                );
                assert_eq!(
                    npc.stack_order, player.stack_order,
                    "skill {npc_sid} lv {lv} stack_order mismatch vs player {player_sid}"
                );
                assert!(
                    npc.stack_order.is_some(),
                    "skill {npc_sid} lv {lv} must have explicit stack_order"
                );
            }
        }
        // PC-bang Berserker Spirit (4397) and Vampiric Rage (4399) sit +1 abnormal_lv above base buffs.
        for lv in 1..=2 {
            let npc = resolve_rule(4397, lv, "", 0.0, 3_600_000.0, true, 400.0);
            let player = resolve_rule(1062, lv, "", 0.0, 1_200_000.0, true, 400.0);
            assert_eq!(npc.stack_family, player.stack_family);
            assert_eq!(npc.stack_order, Some(f64::from(lv + 1)));
            assert_eq!(player.stack_order, Some(f64::from(lv)));
        }
        for lv in 1..=4 {
            let npc = resolve_rule(4399, lv, "", 0.0, 3_600_000.0, true, 400.0);
            let player = resolve_rule(1268, lv, "", 0.0, 1_200_000.0, true, 400.0);
            assert_eq!(npc.stack_family, player.stack_family);
            assert_eq!(npc.stack_order, Some(f64::from(lv + 1)));
            assert_eq!(player.stack_order, Some(f64::from(lv)));
        }
        // Single-level Novice buffs match C4 abnormal_lv (4325 ranks above max player Vampiric Rage lv4).
        let s4325 = resolve_rule(4325, 1, "Vampiric Rage For Novice", 0.0, 3_600_000.0, false, 400.0);
        let p1268 = resolve_rule(1268, 4, "Vampiric Rage", 0.0, 1_200_000.0, true, 400.0);
        assert_eq!(s4325.stack_family, p1268.stack_family);
        assert_eq!(p1268.stack_order, Some(4.0));
        assert_eq!(s4325.stack_order, Some(5.0));

        let s4328 = resolve_rule(4328, 1, "Bless the Soul For Novice", 0.0, 3_600_000.0, true, 400.0);
        let p1048 = resolve_rule(1048, 6, "Bless the Soul", 0.0, 1_200_000.0, true, 400.0);
        assert_eq!(s4328.stack_family, p1048.stack_family);
        assert_eq!(s4328.stack_order, p1048.stack_order);
        assert_eq!(s4328.stack_order, Some(1.35));

        // 2. Seven Signs Orator/Preacher skills match canonical ssq_priest_blessing_spec stats.
        let has_stat = |sem: &SkillSemantic, key: &str, val: f64| {
            sem.stats
                .iter()
                .any(|(k, v)| k == key && *v == StatValue::Num(val))
        };
        let s4361 = resolve_rule(4361, 1, "Curse of Destruction", 1.0, 1_200_000.0, true, 600.0);
        assert!(has_stat(&s4361, "sleepVuln", 1.5));
        assert!(has_stat(&s4361, "rootVuln", 1.5));
        assert!(has_stat(&s4361, "stunVuln", 1.5));
        assert!(has_stat(&s4361, "pAccuracyCombatAdd", -10.0));
        assert!(!s4361.stats.iter().any(|(k, _)| k == "pAtkMul" || k == "pDefMul"));

        let s4362 = resolve_rule(4362, 1, "Curse of Destruction", 1.0, 1_200_000.0, true, 600.0);
        assert!(has_stat(&s4362, "sleepVuln", 1.5));
        assert!(has_stat(&s4362, "rootVuln", 1.5));
        assert!(has_stat(&s4362, "stunVuln", 1.5));
        assert!(has_stat(&s4362, "castSpdMul", 0.7));

        let s4364 = resolve_rule(4364, 1, "Blessing of Prophecy", 1.0, 1_200_000.0, true, 400.0);
        assert!(has_stat(&s4364, "rootVuln", 0.75));
        assert!(has_stat(&s4364, "stunVuln", 0.75));
        assert!(has_stat(&s4364, "paralyzeVuln", 0.75));
        assert!(has_stat(&s4364, "maxLoadMul", 1.25));
        assert!(has_stat(&s4364, "poisonVuln", 0.75));
        assert!(has_stat(&s4364, "bleedVuln", 0.75));

        let s4365 = resolve_rule(4365, 1, "Blessing of Prophecy", 1.0, 1_200_000.0, true, 400.0);
        assert!(has_stat(&s4365, "rootVuln", 0.75));
        assert!(has_stat(&s4365, "stunVuln", 0.75));
        assert!(has_stat(&s4365, "paralyzeVuln", 0.75));
        assert!(has_stat(&s4365, "derangementVuln", 0.75));
        assert!(has_stat(&s4365, "cancelResist", 25.0));

        // 3. 4787 BOSS Chant of Life matches sibling 4786/4788 HoT semantics & stack order.
        let s4787 = resolve_rule(4787, 12, "BOSS Chant of Life", 1.0, 1000.0, true, -1.0);
        let s4786 = resolve_rule(4786, 12, "BOSS Chant of Life", 1.0, 1000.0, true, -1.0);
        assert_eq!(s4787.skill_type, "hot");
        assert_eq!(s4787.stack_family, s4786.stack_family);
        assert_eq!(s4787.stack_order, Some(19.0));
        assert_eq!(s4787.hit_time, Some(2000.0));
        assert_eq!(s4787.mp_consume, Some(263.0));
        assert_eq!(s4787.magic_level, Some(99.0));
        let hot = s4787.hot.expect("4787 must resolve Hot tick def");
        assert_eq!(hot.count, 15);
        assert_eq!(hot.interval_ms, 1000);
        assert_eq!(hot.amount, Some(414.0));
    }

    #[test]
    fn npc_4000_plus_repair_round_preserves_combat_semantics() {
        let has_stat = |sem: &SkillSemantic, key: &str, val: f64| {
            sem.stats
                .iter()
                .any(|(k, v)| k == key && *v == StatValue::Num(val))
        };

        // 4625 & 4583 RunSpeedDown stack order matches sibling 4187/4203 and 1160 ordinal tiers
        // (15% slow -> 1.0, 30% slow -> 2.0, 50% slow -> 3.0; higher replaces weaker).
        let s1160_1 = resolve_rule(1160, 1, "Decrease Speed", 0.0, 120_000.0, true, 600.0);
        let s1160_2 = resolve_rule(1160, 2, "Decrease Speed", 0.0, 120_000.0, true, 600.0);
        let s4258 = resolve_rule(4258, 1, "Anti Strider Slow", 0.0, 1_200_000.0, true, 1000.0);
        assert_eq!(s1160_1.stack_order, Some(2.0));
        assert_eq!(s1160_2.stack_order, Some(3.0));
        assert_eq!(s4258.stack_order, Some(99.0));
        for lv in 1..=12 {
            let s4187 = resolve_rule(4187, lv, "Decrease Speed", 0.0, 120_000.0, false, -1.0);
            let s4203 = resolve_rule(4203, lv, "Decrease Speed", 0.0, 120_000.0, false, 750.0);
            let s4583 = resolve_rule(4583, lv, "Decrease Speed", 0.0, 120_000.0, false, 700.0);
            let s4625 = resolve_rule(4625, lv, "Decrease Speed", 0.0, 5_000.0, true, -1.0);
            assert_eq!(s4625.stack_family.as_deref(), Some("RunSpeedDown"));
            assert_eq!(s4583.stack_family.as_deref(), Some("RunSpeedDown"));
            assert_eq!(s4625.stack_order, s4187.stack_order, "4625 lv {lv}");
            assert_eq!(s4583.stack_order, s4203.stack_order, "4583 lv {lv}");
            let (exp_mul, exp_order) = match lv {
                1 => (0.85, 1.0),
                2 | 3 => (0.7, 2.0),
                _ => (0.5, 3.0),
            };
            assert_eq!(s4625.stack_order, Some(exp_order), "4625 lv {lv} order");
            assert_eq!(s4583.stack_order, Some(exp_order), "4583 lv {lv} order");
            assert!(has_stat(&s4625, "runSpdMul", exp_mul), "4625 lv {lv}");
            assert!(has_stat(&s4583, "runSpdMul", exp_mul), "4583 lv {lv}");
        }
        // Stronger slows strictly displace weaker slows (50% = 3.0 > 30% = 2.0 > 15% = 1.0).
        let slow_15 = resolve_rule(4187, 1, "Decrease Speed", 0.0, 120_000.0, false, -1.0);
        let slow_30 = resolve_rule(4187, 2, "Decrease Speed", 0.0, 120_000.0, false, -1.0);
        let slow_50 = resolve_rule(4187, 4, "Decrease Speed", 0.0, 120_000.0, false, -1.0);
        assert!(slow_50.stack_order.unwrap() > slow_30.stack_order.unwrap());
        assert!(slow_30.stack_order.unwrap() > slow_15.stack_order.unwrap());
        assert!(s4258.stack_order.unwrap() > slow_50.stack_order.unwrap());
        for (sid, exp_order) in [
            (3574, 3.0),
            (3594, 3.0),
            (4018, 3.0),
            (4019, 3.0),
            (4034, 2.0),
            (4153, 2.0),
            (4196, 2.0),
            (4237, 3.0),
            (4249, 2.0),
        ] {
            let sem = resolve_rule(sid, 1, "Decrease Speed", 0.0, 120_000.0, false, 600.0);
            assert_eq!(sem.stack_family.as_deref(), Some("RunSpeedDown"), "skill {sid}");
            assert_eq!(sem.stack_order, Some(exp_order), "skill {sid} stack_order");
        }

        // 4088 Bleed (20s = 10 * 2000ms) and 4104 Flame (45s = 45 * 1000ms) never truncate DoT ticks.
        let s4088_1 = resolve_rule(4088, 1, "Bleed", 0.0, 20_000.0, false, 40.0);
        let s4088_12 = resolve_rule(4088, 12, "Bleed", 0.0, 20_000.0, false, 40.0);
        let d4088 = s4088_1.dot.expect("4088 dot");
        assert_eq!(s4088_1.duration_ms, Some(20_000.0));
        assert_eq!(d4088.count, 10);
        assert_eq!(d4088.interval_ms, 2000);
        assert!(i64::from(d4088.count) * i64::from(d4088.interval_ms) <= 20_000);
        assert_eq!(d4088.amount_by_level[0], 9.0);
        assert_eq!(s4088_12.dot.expect("4088 lv12 dot").amount_by_level[11], 36.0);

        let s4104 = resolve_rule(4104, 1, "Flame", 0.0, 45_000.0, true, 600.0);
        let d4104 = s4104.dot.expect("4104 dot");
        assert_eq!(s4104.duration_ms, Some(45_000.0));
        assert_eq!(d4104.count, 45);
        assert_eq!(d4104.interval_ms, 1000);
        assert!(i64::from(d4104.count) * i64::from(d4104.interval_ms) <= 45_000);

        // 4690 & 4738 match canonical C4 self-centered hostile aura target_type.
        let s4690 = resolve_rule(4690, 1, "Valakas Meteor Storm", 834.0, 0.0, true, -1.0);
        assert_eq!(s4690.target, "self");
        assert_eq!(s4690.source_target.as_deref(), Some("aura"));
        assert_eq!(s4690.radius, 300.0);
        assert_eq!(s4690.is_magic, Some(false));
        assert!(s4690.uses_magic_formula_effective(false));

        let s4738 = resolve_rule(4738, 1, "BOSS Spinning Slasher", 23.0, 0.0, false, -1.0);
        assert_eq!(s4738.target, "self");
        assert_eq!(s4738.source_target.as_deref(), Some("aura"));
        assert_eq!(s4738.radius, 200.0);

        // 4539/4540/4541 carry real C4 debuff penalties rather than zero-stat buff-evicting stubs.
        let s4539 = resolve_rule(4539, 1, "Curse of Vague", 0.0, 600_000.0, true, 400.0);
        let s1240_3 = resolve_rule(1240, 3, "Guidance", 0.0, 1_200_000.0, true, 400.0);
        assert_eq!(s4539.stack_family.as_deref(), Some("accuracyUp"));
        assert_eq!(s4539.stack_family, s1240_3.stack_family);
        assert_eq!(s4539.stack_order, Some(3.0));
        assert_eq!(s1240_3.stack_order, Some(4.0));
        // Same stack family with 4.0 >= 3.0 satisfies check_effect_displacement (Guidance lv3 displaces 4539).
        assert!(s1240_3.stack_order.expect("1240 lv3 order") > s4539.stack_order.expect("4539 order"));
        assert!(has_stat(&s4539, "runSpdMul", 0.5));
        assert!(has_stat(&s4539, "pAccuracyCombatAdd", -40.0));

        let s4540 = resolve_rule(4540, 1, "Curse of Weakness", 0.0, 600_000.0, true, 400.0);
        assert_eq!(s4540.stack_family.as_deref(), Some("pDef"));
        assert_eq!(s4540.stack_order, Some(3.0));
        assert!(has_stat(&s4540, "pDefMul", 0.5));
        assert!(has_stat(&s4540, "runSpdMul", 0.5));

        let s4541 = resolve_rule(4541, 1, "Curse of Nihil", 0.0, 600_000.0, true, 400.0);
        assert_eq!(s4541.stack_family.as_deref(), Some("pAtk"));
        assert_eq!(s4541.stack_order, Some(3.0));
        assert!(has_stat(&s4541, "pAtkMul", 0.5));
        assert!(has_stat(&s4541, "pAtkSpdMul", 0.5));
        assert!(has_stat(&s4541, "mAtkMul", 0.5));

        // Boss skills carry C4 is_magic=0 (not silenced by magicMute); those that damage/drain/cancel/debuff
        // keep uses_magic_formula=true for M.Atk/M.Def scaling, while pure heals/teleport omit it.
        for sid in [
            4110, 4130, 4139, 4177, 4178, 4182, 4185, 4191, 4192, 4193, 4194, 4195,
            4201, 4218, 4289, 4314, 4316, 4683, 4684, 4690,
        ] {
            let sem = resolve_rule(sid, 1, "Boss Skill", 0.0, 0.0, true, 600.0);
            assert_eq!(sem.is_magic, Some(false), "skill {sid} must match C4 is_magic=0");
            assert!(
                sem.uses_magic_formula_effective(false),
                "skill {sid} must keep uses_magic_formula=true"
            );
        }
        for sid in [4161, 4209, 4779, 4780, 4781, 4782, 4783] {
            let sem = resolve_rule(sid, 1, "Boss Skill", 0.0, 0.0, true, 600.0);
            assert_eq!(sem.is_magic, Some(false), "skill {sid} must match C4 is_magic=0");
            assert!(
                !sem.uses_magic_formula_effective(false),
                "non-scaling boss skill {sid} must not carry dead uses_magic_formula=true"
            );
        }
        let s4607 = resolve_rule(4607, 1, "Magma Attack", 0.0, 0.0, false, 600.0);
        assert_eq!(s4607.is_magic, Some(false));
        assert!(!s4607.uses_magic_formula_effective(false));

        // pDef and MagicDefUp share C4 integer abnormal_lv scale so weak NPC barriers cannot overwrite Shield/Magic Barrier.
        let shield_3 = resolve_rule(1040, 3, "Shield", 0.0, 1_200_000.0, true, 400.0);
        let npc_pdef_2 = resolve_rule(4626, 2, "NPC Physical Barrier", 0.0, 120_000.0, true, -1.0);
        assert_eq!(shield_3.stack_order, Some(3.0));
        assert_eq!(npc_pdef_2.stack_order, Some(2.0));
        assert!(shield_3.stack_order.unwrap() > npc_pdef_2.stack_order.unwrap());
        assert_eq!(resolve_rule(4266, 3, "", 0.0, 1_200_000.0, true, 400.0).stack_order, Some(3.0));
        assert_eq!(resolve_rule(2059, 1, "", 0.0, 1_200_000.0, false, -1.0).stack_order, Some(4.0));
        assert_eq!(resolve_rule(4323, 1, "", 0.0, 3_600_000.0, true, 400.0).stack_order, Some(4.0));
        assert_eq!(resolve_rule(4392, 1, "", 0.0, 3_600_000.0, true, 400.0).stack_order, Some(2.0));
        assert_eq!(resolve_rule(4392, 3, "", 0.0, 3_600_000.0, true, 400.0).stack_order, Some(4.0));
        let mb_2 = resolve_rule(1036, 2, "Magic Barrier", 0.0, 1_200_000.0, true, 400.0);
        let npc_mdef_2 = resolve_rule(4627, 2, "NPC Magical Barrier", 0.0, 120_000.0, true, -1.0);
        assert_eq!(mb_2.stack_order, Some(3.0));
        assert_eq!(npc_mdef_2.stack_order, Some(2.0));
        assert!(mb_2.stack_order.unwrap() > npc_mdef_2.stack_order.unwrap());
        assert_eq!(resolve_rule(4396, 1, "", 0.0, 3_600_000.0, true, 400.0).stack_order, Some(3.0));
        assert_eq!(resolve_rule(4396, 2, "", 0.0, 3_600_000.0, true, 400.0).stack_order, Some(4.0));

        // Entangle (102) lv1 is -30% speed (0.70x), lv2+ is -50% (0.50x).
        let s102_1 = resolve_rule(102, 1, "Entangle", 1.0, 120_000.0, true, 600.0);
        let s102_2 = resolve_rule(102, 2, "Entangle", 1.0, 120_000.0, true, 600.0);
        assert!(has_stat(&s102_1, "runSpdMul", 0.7));
        assert!(has_stat(&s102_2, "runSpdMul", 0.5));

        // Summon Blood Sucking (4260) scales effective_range with cast_range (+500).
        assert_eq!(resolve_rule(4260, 1, "", 18.0, 0.0, true, 600.0).effect_range, Some(1100.0));
        assert_eq!(resolve_rule(4260, 2, "", 26.0, 0.0, true, 750.0).effect_range, Some(1250.0));
        assert_eq!(resolve_rule(4260, 3, "", 38.0, 0.0, true, 750.0).effect_range, Some(1250.0));
        assert_eq!(resolve_rule(4260, 4, "", 52.0, 0.0, true, 900.0).effect_range, Some(1400.0));

        // Weapon SA Magic Damage (3049) targets enemy with magic formula.
        let s3049_1 = resolve_rule(3049, 1, "", 8.39, 0.0, true, 1000.0);
        let s3049_2 = resolve_rule(3049, 2, "", 8.39, 0.0, true, 1000.0);
        assert_eq!(s3049_1.target, "enemy");
        assert_eq!(s3049_2.target, "enemy");
        assert_eq!(s3049_1.is_magic, Some(true));
        assert_eq!(s3049_1.magic_level, Some(64.0));
        assert_eq!(s3049_2.magic_level, Some(67.0));

        // C4 abnormal_lv alignments for dmg_shield, max_breath_up, and NPC barrier buffs.
        assert_eq!(resolve_rule(2076, 1, "", 0.0, 0.0, false, -1.0).stack_order, Some(1.0));
        assert_eq!(resolve_rule(2077, 1, "", 0.0, 0.0, false, -1.0).stack_order, Some(3.0));
        assert_eq!(resolve_rule(4163, 1, "", 0.0, 60_000.0, false, -1.0).stack_order, Some(2.0));
        assert_eq!(resolve_rule(4378, 1, "", 0.0, 60_000.0, false, -1.0).stack_order, Some(2.0));
        for lv in 1..=12 {
            assert_eq!(resolve_rule(4626, lv, "", 0.0, 120_000.0, true, -1.0).stack_order, Some(f64::from(lv)));
            assert_eq!(resolve_rule(4627, lv, "", 0.0, 120_000.0, true, -1.0).stack_order, Some(f64::from(lv)));
        }

        // 7029 Super Haste lv1..4 C4 GM-utility profile and strictly monotonic stack order above Haste (1.33).
        let s7029_1 = resolve_rule(7029, 1, "Super Haste", 0.0, 0.0, false, -1.0);
        let s7029_2 = resolve_rule(7029, 2, "Super Haste", 0.0, 0.0, false, -1.0);
        let s7029_3 = resolve_rule(7029, 3, "Super Haste", 0.0, 0.0, false, -1.0);
        let s7029_4 = resolve_rule(7029, 4, "Super Haste", 0.0, 0.0, false, -1.0);
        let s1086_2 = resolve_rule(1086, 2, "Haste", 0.0, 1_200_000.0, true, 400.0);
        assert_eq!(s7029_1.stack_family, s1086_2.stack_family);
        assert!(s7029_1.stack_order.expect("7029 lv1") > s1086_2.stack_order.expect("1086 lv2"));
        assert_eq!(s7029_1.stack_order, Some(2.0));
        assert_eq!(s7029_2.stack_order, Some(3.0));
        assert_eq!(s7029_3.stack_order, Some(4.0));
        assert_eq!(s7029_4.stack_order, Some(5.0));
        assert!(s7029_4.stack_order.expect("7029 lv4") > s7029_3.stack_order.expect("7029 lv3"));
        assert!(has_stat(&s7029_4, "runSpdMul", 1.0));
        assert!(has_stat(&s7029_4, "pAtkSpdMul", 2.0));
        assert!(has_stat(&s7029_4, "castSpdMul", 2.0));

        // 4258 Anti Strider Slow canonical duration and stack priority.
        let s4258 = resolve_rule(4258, 1, "Anti Strider Slow", 0.0, 1_200_000.0, false, 1000.0);
        assert_eq!(s4258.duration_ms, Some(1_200_000.0));
        assert_eq!(s4258.stack_family.as_deref(), Some("RunSpeedDown"));
        assert_eq!(s4258.stack_order, Some(99.0));
        assert!(has_stat(&s4258, "runSpdMul", 0.5));

        // 298 Totem Spirit Rabbit canonical C4 modifiers: +50% speed, +25 evasion, -99% P.Atk.
        let s298 = resolve_rule(298, 1, "Totem Spirit Rabbit", 1.0, 60_000.0, false, -1.0);
        assert!(has_stat(&s298, "runSpdMul", 1.5));
        assert!(has_stat(&s298, "pEvasionRateAdd", 25.0));
        assert!(has_stat(&s298, "pAtkMul", 0.01));
    }
}
