#![forbid(unsafe_code)]
//! Clean-room differential formula & geodata evaluator (`--eval-formulas`).
//!
//! Reads a JSON batch request (`{"queries": [...]}`) from stdin (or `--in <file>`)
//! and evaluates every query directly against compiled production functions from
//! `l2-hot-combat-core`, `l2-combat-verified`, `l2-cold-world-core`,
//! `l2-c4-rules-core`, `l2-skills-core`, `l2-items-core`, `l2-siege-core`, and
//! `l2-geodata-core`, writing `{"schemaVersion": 1, "results": [...]}` to stdout.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use l2_c4_rules_core::pvp::{
    flags_attacker, is_pvp_flag_active, pvp_flag_expiry, pvp_flag_phase, PVP_FLAG_BLINK_MS,
    PVP_FLAG_MS,
};
use l2_c4_rules_core::skills_buffs::{
    c4_cast_break_chance_pct, c4_cast_break_rolls, music_group_for_skill,
};
use l2_c4_rules_core::{
    armor_enchant_def_bonus, base_stat_bonus_pct, base_stat_mod, calc_magic_success_rate,
    calc_resurrect_restore_pct, calc_skill_effect_success_rate,
    canonical_weight_penalty_effects_with_bonus,
    canonical_weight_penalty_grade_f64, clamp_cast_spd, clamp_crit_rate, clamp_patk_spd,
    clamp_run_spd, debuff_resist_stat_code,
    default_weapon_enchant_chance_pct, enchant_stat_bonus, evaluate_kill_reward_eligibility,
    expertise_penalty_level, grade_penalty_multiplier, grade_rank_index, is_magic_weapon,
    magic_resist_outcome, plan_npc_death_drop, resolve_effect_level_depend, weapon_enchant_class,
    weapon_enchant_matk_bonus, weapon_enchant_patk_bonus, weight_penalty_blocks_combat,
    weight_penalty_blocks_move, weight_penalty_regen_pct,
    weight_penalty_run_spd_pct, KillRewardCandidate, NpcDeathDropCandidate, NpcDeathDropInput,
    DEFAULT_PLAYER_DROP_LIMIT, DEFAULT_PLAYER_RATE_DROP_PCT, GRADE_A, GRADE_B, GRADE_C, GRADE_D,
    GRADE_NONE, GRADE_S, MAGIC_OUTCOME_FULL, MAGIC_OUTCOME_HALF, MAX_CAST_SPD, MAX_CRIT_RATE,
    MAX_PATK_SPD, MAX_RUN_SPD, STAT_CON, STAT_DEX, STAT_INT, STAT_MEN, STAT_NONE, STAT_STR,
    STAT_WIT, WEAPON_KIND_BLUNT, WEAPON_KIND_BOW, WEAPON_KIND_DUAL, WEAPON_KIND_DUAL_FIST,
    WEAPON_KIND_ETC, WEAPON_KIND_FIST, WEAPON_KIND_GREAT_SWORD, WEAPON_KIND_KNIFE,
    WEAPON_KIND_OTHER, WEAPON_KIND_POLE, WEAPON_KIND_SWORD,
};
use l2_clan_core::clan_hall::evaluate_clan_hall_regen;
use l2_cold_world_core::death::c4_death_exp_loss_half_bps;
use l2_cold_world_core::hit_rules::{
    blow_land_chance, hit_chance as cold_hit_chance, melee_reflection, trait_resist_modifier,
    COND_BEHIND, COND_CRIT,
};
use l2_cold_world_core::karma::{
    c4_karma_wash_for_experience, death_karma_wash, karma_lost_for_experience,
    karma_wash_for_experience, pk_kill_karma, KARMA_XP_DIVIDER, PK_KILL_MAX_KARMA,
    PK_KILL_MIN_KARMA,
};
use l2_cold_world_core::pk_drop::{
    c4_pk_drop_configured_chance, pk_death_drop_allowed, pk_drop_enabled,
    pk_drop_karma_item_chance, roll_pk_drop_plan_for_karma, PkDeathDropContext, PkDropCandidate,
    C4_PK_DROP_DEFAULT_CHANCE, PK_DROP_MAX_DROPS, PK_DROP_MIN_PK,
};
use l2_cold_world_core::resurrect::{
    c4_resurrect_recovery_percent, pet_resurrect_recovery_percent,
    PET_RESURRECT_2179_EFFECT_POWER,
};
use l2_cold_world_core::rewards::{
    c4_resolve_overhit, capture_overhit, mob_experience_rewards, resolve_overhit,
};
use l2_cold_world_core::rng::SliceRng;
use l2_combat_verified::melee_reflection_split;
use l2_geodata_core::{
    region_x_of, region_y_of, DynamicBarriers, GeodataWorld, LosOutcome, RegionData,
    WalkStraightOutcome,
};
use l2_hot_combat_core::effects::{
    check_effect_displacement, included_in_buff_count, incoming_blocked_by_debuff_cap,
    select_slot_evictions, EffectKind, EffectStackMeta, BUFF_LIMIT, DEBUFF_RESERVED_SLOTS,
};
use l2_hot_combat_core::shots::{magic_m_atk_multiplier, melee_p_atk_multiplier};
use l2_hot_combat_core::{
    c4_additive_melee_reflection, c4_blow_crit_chance_pct, c4_blow_land_chance_with_mode,
    c4_blow_raw_damage, c4_blow_roll_shield, c4_blow_shield_chances, c4_calc_melee_damage,
    c4_magic_crit_rate_pct, c4_magic_outcome, c4_magic_outcome_damage, c4_magic_raw_damage,
    c4_shield_chances, calc_blow_damage, calc_critical, calc_level_mod, calc_magic_damage,
    calc_melee_damage, cast_break_chance_pct, cast_break_rolls, hit_chance, is_behind_target,
    is_facing, magic_crit_and_damage, magic_critical_rate, physical_skill_crit_rate,
    position_context, resolve_damage_edge_rounding, roll_physical_skill_crit, roll_shield_use,
    shield_block_rate, PositionContext, SHIELD_DEFENSE_PERFECT_BLOCK, SHIELD_DEFENSE_SUCCEED,
};
use l2_items_core::enchant_rules::{
    break_crystal_yield, crystal_count, crystal_id_for_grade, enchant_category, enchant_chance,
    is_safe_enchant, resolve_enchant_scroll, EnchantCategory, EnchantConfig, EnchantScrollType,
};
use l2_items_core::multisell::{is_taxable_ingredient, ADENA_ITEM_ID};
use l2_party_core::shares::{
    is_within_party_reward_radius, party_bonus_for_levels, shares_for_levels_with_rate_and_rolls,
    valid_member_indexes, PARTY_REWARD_RADIUS,
};
use l2_siege_core::rules::evaluate_castle_regen;
use l2_siege_core::tax::{
    display_price_at_rate, effective_tax_pct, purchase_charge, tax_limit_pct, tax_quote,
};
use l2_skills_core::lifecycle::{
    bane_rate, c4_dispel_effect_chance, cancel_rate, select_bane_effects,
    select_cancel_effects_with_vuln, select_negate_effects, CleanEffectEntry,
};
use l2_skills_core::skill_enchant::{
    enchant_scaling, enchant_step_learn_level, skill_enchant_cost_entry, skill_enchant_exp_cost,
    skill_enchant_sp_cost, skill_enchant_success_rate_pct, supports_enchant_route,
    SkillEnchantRoute, MIN_SKILL_ENCHANT_PLAYER_LEVEL, SECRET_BOOK_OF_GIANTS_ITEM_ID,
    SKILL_ENCHANT_MAX_STEP,
};
use l2_stat_core::{
    player_regen_tick_amounts, regen_posture_multiplier, ClassVitals, EffectBlockSlice,
    GearSituation, NumbersPassInput, RuleGuard, StatCatalog, NUMBERS_PASS_OUT_LEN,
    REGEN_TICK_SECONDS, STAT_CAST_SPD_MUL, STAT_CRIT_ADD, STAT_CRIT_MUL, STAT_MATK_ADD,
    STAT_MATK_MUL, STAT_MDEF_ADD, STAT_MDEF_MUL, STAT_PATK_ADD, STAT_PATK_MUL, STAT_PATK_SPD_MUL,
    STAT_PDEF_ADD, STAT_PDEF_MUL, STAT_RUNSPD_ADD, STAT_RUNSPD_MUL,
};

pub const EVAL_FORMULAS_SCHEMA_VERSION: u32 = 1;

fn default_true() -> bool {
    true
}
fn default_max_hp() -> f64 {
    100_000.0
}
fn default_target_max_hp() -> f64 {
    1_000.0
}
fn default_level_i32() -> i32 {
    40
}
fn default_level_f64() -> f64 {
    40.0
}
fn default_base_stat() -> i32 {
    20
}
fn default_dex() -> i32 {
    30
}
fn default_one_i32() -> i32 {
    1
}
fn default_one_u32() -> u32 {
    1
}
fn default_one_i64() -> i64 {
    1
}
fn default_one_f64() -> f64 {
    1.0
}
fn default_hundred_f64() -> f64 {
    100.0
}
fn default_p_atk() -> f64 {
    200.0
}
fn default_power() -> f64 {
    1_000.0
}
fn default_p_def() -> f64 {
    300.0
}
fn default_blow_chance() -> f64 {
    50.0
}
fn default_shield_def_angle() -> f64 {
    120.0
}
fn default_killer_kind() -> String {
    "npc".to_string()
}
fn default_pk_chance() -> f64 {
    C4_PK_DROP_DEFAULT_CHANCE
}
fn default_player_rate_drop_pct() -> f64 {
    DEFAULT_PLAYER_RATE_DROP_PCT
}
fn default_player_drop_limit() -> usize {
    DEFAULT_PLAYER_DROP_LIMIT
}
fn default_buff_kind() -> String {
    "buff".to_string()
}
fn default_adena_id() -> u32 {
    ADENA_ITEM_ID
}
fn default_half_f64() -> f64 {
    0.5
}
fn default_str_i32() -> i32 {
    40
}
fn default_con_i32() -> i32 {
    43
}
fn default_int_i32() -> i32 {
    21
}
fn default_wit_i32() -> i32 {
    11
}
fn default_men_i32() -> i32 {
    25
}
fn default_50_f64() -> f64 {
    50.0
}
fn default_80_f64() -> f64 {
    80.0
}
fn default_115_f64() -> f64 {
    115.0
}
fn default_379_f64() -> f64 {
    379.0
}
fn default_400_f64() -> f64 {
    400.0
}
fn default_500_f64() -> f64 {
    500.0
}
fn default_69000_f64() -> f64 {
    69_000.0
}
fn default_rev_hp() -> f64 {
    2.0
}
fn default_rev_mp() -> f64 {
    0.9
}
fn default_posture() -> String {
    "stand".to_string()
}
fn default_dispel_mode() -> String {
    "cancel".to_string()
}
fn default_25_f64() -> f64 {
    25.0
}
fn default_5_usize() -> usize {
    5
}
fn default_4_i32() -> i32 {
    4
}
fn default_7_u32() -> u32 {
    7
}
fn default_100_u32() -> u32 {
    100
}
fn default_grade_c() -> String {
    "C".to_string()
}
fn default_grade_none() -> String {
    "none".to_string()
}
fn default_scroll_normal() -> String {
    "normal".to_string()
}

/// Effect entry passed to `dispel_cancel` queries.
#[derive(Debug, Deserialize)]
pub struct DispelEffectInput {
    pub key: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub stack_family: Option<String>,
    #[serde(default = "default_buff_kind")]
    pub kind_type: String,
    #[serde(default = "default_one_i64")]
    pub level: i64,
    #[serde(default)]
    pub magic_level: i64,
    #[serde(default = "default_true")]
    pub dispellable: bool,
    #[serde(default)]
    pub debuff: bool,
    #[serde(default)]
    pub remaining_sec: f64,
}

/// Party member entry passed to `party_exp_sp_split` queries.
#[derive(Debug, Deserialize)]
pub struct PartyMemberInput {
    #[serde(default = "default_level_f64")]
    pub level: f64,
    #[serde(default = "default_true")]
    pub alive: bool,
    #[serde(default = "default_true")]
    pub in_world: bool,
    #[serde(default)]
    pub dx: f64,
    #[serde(default)]
    pub dy: f64,
    #[serde(default)]
    pub dz: f64,
}

/// Top-level JSON batch request accepted by `--eval-formulas`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvalFormulasRequest {
    pub queries: Vec<EvalQuery>,
}

/// Single query entry in an `--eval-formulas` batch.
#[derive(Debug, Deserialize)]
pub struct EvalQuery {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(flatten)]
    pub payload: FormulaQuery,
}

/// Candidate item passed to `death_drop` queries.
#[derive(Debug, Deserialize)]
pub struct DeathDropCandidateInput {
    pub item_id: i64,
    #[serde(default = "default_true")]
    pub eligible: bool,
    #[serde(default)]
    pub equipped: bool,
    #[serde(default)]
    pub is_weapon: bool,
}

/// Single active or incoming effect passed to `buff_eviction` queries.
#[derive(Debug, Deserialize)]
pub struct BuffSlotInput {
    #[serde(default)]
    pub key: Option<String>,
    pub id: u32,
    #[serde(default = "default_one_i32")]
    pub level: i32,
    #[serde(default = "default_buff_kind")]
    pub kind: String,
    #[serde(default)]
    pub toggle: bool,
    #[serde(default)]
    pub stack_family: Option<String>,
    #[serde(default)]
    pub stack_order: f64,
    #[serde(default)]
    pub sequence: Option<u64>,
}

/// Geodata operation requested by `geodata_query`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GeodataOp {
    GetHeight,
    CanMove,
    CanSee,
}

/// Tagged union of all 11 supported differential formula & geodata query kinds.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FormulaQuery {
    DamageShield {
        raw_damage: i32,
        #[serde(default)]
        damage: Option<f64>,
        reflect_pct: f64,
        #[serde(default)]
        is_bow: bool,
        #[serde(default = "default_max_hp")]
        max_hp: f64,
    },
    CastBreak {
        damage: f64,
        #[serde(default = "default_target_max_hp")]
        target_max_hp: f64,
        #[serde(default = "default_level_i32")]
        target_level: i32,
        #[serde(default = "default_level_i32")]
        attacker_level: i32,
        #[serde(default)]
        is_crit: bool,
        #[serde(default)]
        is_magic: bool,
        #[serde(default = "default_one_f64")]
        cancel_mul: f64,
        #[serde(default)]
        cancel_add: f64,
        #[serde(default = "default_base_stat")]
        men: i32,
        #[serde(default)]
        roll: Option<f64>,
    },
    DeathDrop {
        #[serde(default)]
        karma: i32,
        #[serde(default)]
        pk_count: i32,
        #[serde(default = "default_level_i32")]
        level: i32,
        #[serde(default = "default_killer_kind")]
        killer_kind: String,
        #[serde(default)]
        gm: bool,
        #[serde(default)]
        siege_or_arena: bool,
        #[serde(default)]
        pvp_zone_playable_killer: bool,
        #[serde(default)]
        mutual_clan_war: bool,
        #[serde(default)]
        festival: bool,
        #[serde(default)]
        lucky_vs_raid: bool,
        #[serde(default)]
        quarter_penalty: bool,
        #[serde(default = "default_pk_chance")]
        pk_drop_chance: f64,
        #[serde(default = "default_player_rate_drop_pct")]
        player_rate_drop_pct: f64,
        #[serde(default = "default_player_drop_limit")]
        player_drop_limit: usize,
        #[serde(default)]
        candidates: Vec<DeathDropCandidateInput>,
        #[serde(default)]
        rolls: Vec<f64>,
    },
    ResurrectExp {
        #[serde(default)]
        base_restore_pct: f64,
        #[serde(default = "default_base_stat")]
        wit: i32,
        #[serde(default)]
        is_scroll: bool,
        #[serde(default)]
        is_pet: bool,
        #[serde(default)]
        skill_id: Option<u32>,
        #[serde(default = "default_one_u32")]
        skill_level: u32,
    },
    DebuffActivate {
        base_rate: f64,
        #[serde(default = "default_true")]
        is_magic: bool,
        #[serde(default = "default_hundred_f64")]
        m_atk: f64,
        #[serde(default = "default_hundred_f64")]
        m_def: f64,
        #[serde(default)]
        soulshot: bool,
        #[serde(default)]
        spiritshot: bool,
        #[serde(default)]
        blessed_spiritshot: bool,
        #[serde(default = "default_level_f64")]
        attacker_level: f64,
        #[serde(default = "default_level_f64")]
        target_level: f64,
        #[serde(default)]
        magic_level: f64,
        #[serde(default)]
        skill_level: Option<f64>,
        #[serde(default)]
        level_depend: Option<f64>,
        #[serde(default)]
        trait_mod: Option<f64>,
        #[serde(default)]
        trait_resist_pct: f64,
        #[serde(default = "default_one_f64")]
        trait_vuln: f64,
        #[serde(default)]
        resist_stat: Option<String>,
        #[serde(default)]
        trait_name: String,
        #[serde(default)]
        effect: String,
        #[serde(default)]
        effect_trait: String,
        #[serde(default = "default_base_stat")]
        target_base_stat: i32,
    },
    BuffEviction {
        effects: Vec<BuffSlotInput>,
        #[serde(default)]
        incoming: Option<BuffSlotInput>,
    },
    Backstab {
        #[serde(default)]
        behind: Option<bool>,
        #[serde(default)]
        front: Option<bool>,
        #[serde(default)]
        facing: Option<bool>,
        #[serde(default)]
        angle_deg: Option<f64>,
        #[serde(default)]
        attacker_x: Option<f64>,
        #[serde(default)]
        attacker_y: Option<f64>,
        #[serde(default)]
        target_x: Option<f64>,
        #[serde(default)]
        target_y: Option<f64>,
        #[serde(default)]
        target_heading: Option<i32>,
        #[serde(default = "default_shield_def_angle")]
        shield_def_angle: f64,
        #[serde(default = "default_dex")]
        attacker_dex: i32,
        #[serde(default = "default_dex")]
        target_dex: i32,
        #[serde(default = "default_blow_chance")]
        base_blow_chance: f64,
        #[serde(default)]
        blow_rate_factor: Option<f64>,
        #[serde(default)]
        blow_chance_param: f64,
        #[serde(default = "default_one_f64")]
        caster_blow_mult: f64,
        #[serde(default)]
        z_diff: f64,
        #[serde(default = "default_true")]
        require_behind: bool,
        #[serde(default)]
        shield_rate: f64,
        #[serde(default)]
        shield_p_def: f64,
        #[serde(default)]
        is_bow: bool,
        #[serde(default = "default_p_atk")]
        p_atk: f64,
        #[serde(default = "default_power")]
        power: f64,
        #[serde(default = "default_p_def")]
        p_def: f64,
        #[serde(default = "default_one_f64")]
        burst: f64,
        #[serde(default = "default_one_f64")]
        spread: f64,
        #[serde(default = "default_one_f64")]
        crit_damage: f64,
        #[serde(default = "default_one_f64")]
        positional_crit_mul: f64,
        #[serde(default)]
        positional_crit_add: f64,
        #[serde(default)]
        crit_add: f64,
        #[serde(default = "default_one_f64")]
        target_mod: f64,
        #[serde(default = "default_one_f64")]
        attribute_mod: f64,
        #[serde(default = "default_one_f64")]
        pvp_mod: f64,
        #[serde(default)]
        target_is_player: bool,
        #[serde(default)]
        critical: bool,
        #[serde(default)]
        crit_param: f64,
        #[serde(default)]
        roll_block: Option<f64>,
        #[serde(default)]
        roll_perfect: Option<f64>,
    },
    MultisellTax {
        base_price: i64,
        #[serde(default = "default_one_i64")]
        amount: i64,
        tax_rate_pct: i64,
        #[serde(default = "default_true")]
        apply_taxes: bool,
        #[serde(default = "default_adena_id")]
        ingredient_item_id: u32,
        #[serde(default)]
        strife: u8,
        #[serde(default)]
        tax_limit_override: Option<i64>,
    },
    PvpFlagDuration {
        #[serde(default)]
        mark_at_ms: u64,
        #[serde(default)]
        now_ms: u64,
        #[serde(default)]
        duration_ms: Option<u64>,
        #[serde(default = "default_true")]
        blink: bool,
        #[serde(default)]
        target_karma: i32,
    },
    SkillEnchantProb {
        player_level: i32,
        enchant_level: i32,
        #[serde(default)]
        route: Option<String>,
        #[serde(default)]
        skill_id: Option<u32>,
        #[serde(default)]
        route_id: Option<i32>,
    },
    GeodataQuery {
        op: GeodataOp,
        #[serde(default)]
        x: Option<i32>,
        #[serde(default)]
        y: Option<i32>,
        #[serde(default)]
        z: Option<i32>,
        #[serde(default)]
        x1: Option<i32>,
        #[serde(default)]
        y1: Option<i32>,
        #[serde(default)]
        z1: Option<i32>,
        #[serde(default)]
        x2: Option<i32>,
        #[serde(default)]
        y2: Option<i32>,
        #[serde(default)]
        z2: Option<i32>,
    },
    BaseStatsAndCaps {
        #[serde(default = "default_level_i32")]
        level: i32,
        #[serde(default = "default_str_i32")]
        str_stat: i32,
        #[serde(default = "default_dex")]
        dex_stat: i32,
        #[serde(default = "default_con_i32")]
        con_stat: i32,
        #[serde(default = "default_int_i32")]
        int_stat: i32,
        #[serde(default = "default_wit_i32")]
        wit_stat: i32,
        #[serde(default = "default_men_i32")]
        men_stat: i32,
        #[serde(default = "default_hundred_f64")]
        weapon_p_atk: f64,
        #[serde(default = "default_50_f64")]
        weapon_m_atk: f64,
        #[serde(default = "default_hundred_f64")]
        armor_p_def: f64,
        #[serde(default = "default_50_f64")]
        armor_m_def: f64,
        #[serde(default = "default_80_f64")]
        weapon_crit: f64,
        #[serde(default = "default_379_f64")]
        weapon_atk_spd: f64,
        #[serde(default)]
        weapon_accur: f64,
        #[serde(default)]
        armor_evasion: f64,
        #[serde(default = "default_115_f64")]
        base_run_spd: f64,
        #[serde(default = "default_target_max_hp")]
        base_hp: f64,
        #[serde(default = "default_500_f64")]
        base_mp: f64,
        #[serde(default = "default_400_f64")]
        base_cp: f64,
        #[serde(default = "default_true")]
        has_weapon: bool,
        #[serde(default = "default_one_f64")]
        p_atk_mul: f64,
        #[serde(default)]
        p_atk_add: f64,
        #[serde(default = "default_one_f64")]
        m_atk_mul: f64,
        #[serde(default)]
        m_atk_add: f64,
        #[serde(default = "default_one_f64")]
        p_def_mul: f64,
        #[serde(default)]
        p_def_add: f64,
        #[serde(default = "default_one_f64")]
        m_def_mul: f64,
        #[serde(default)]
        m_def_add: f64,
        #[serde(default = "default_one_f64")]
        atk_spd_mul: f64,
        #[serde(default = "default_one_f64")]
        cast_spd_mul: f64,
        #[serde(default = "default_one_f64")]
        crit_mul: f64,
        #[serde(default)]
        crit_add: f64,
        #[serde(default = "default_one_f64")]
        run_spd_mul: f64,
        #[serde(default)]
        run_spd_add: f64,
        #[serde(default)]
        raw_atk_spd: Option<i32>,
        #[serde(default)]
        raw_cast_spd: Option<i32>,
        #[serde(default)]
        raw_crit_rate: Option<i32>,
        #[serde(default)]
        raw_run_spd: Option<i32>,
    },
    PhysicalDamage {
        #[serde(default = "default_p_atk")]
        p_atk: f64,
        #[serde(default)]
        p_atk_rnd: f64,
        #[serde(default = "default_p_def")]
        p_def: f64,
        #[serde(default)]
        critical: bool,
        #[serde(default)]
        soulshot: bool,
        #[serde(default)]
        skill_power: f64,
        #[serde(default = "default_one_f64")]
        crit_damage_mul: f64,
        #[serde(default)]
        crit_damage_add: f64,
        #[serde(default = "default_half_f64")]
        spread_roll: f64,
        #[serde(default)]
        is_bow: bool,
        #[serde(default)]
        shield_rate: f64,
        #[serde(default)]
        shield_p_def: f64,
        #[serde(default = "default_dex")]
        target_dex: i32,
        #[serde(default = "default_true")]
        facing: bool,
        #[serde(default = "default_one_f64")]
        modifier: f64,
        #[serde(default)]
        roll_block: Option<f64>,
        #[serde(default)]
        roll_perfect: Option<f64>,
    },
    MagicDamage {
        #[serde(default = "default_p_atk")]
        m_atk: f64,
        #[serde(default = "default_hundred_f64")]
        power: f64,
        #[serde(default = "default_p_atk")]
        m_def: f64,
        #[serde(default)]
        spiritshot: bool,
        #[serde(default)]
        blessed_spiritshot: bool,
        #[serde(default)]
        magic_critical: bool,
        #[serde(default = "default_level_f64")]
        attacker_level: f64,
        #[serde(default = "default_level_f64")]
        target_level: f64,
        #[serde(default)]
        magic_level: f64,
        #[serde(default)]
        level_depend: f64,
        #[serde(default = "default_base_stat")]
        caster_wit: i32,
        #[serde(default = "default_base_stat")]
        target_wit: i32,
        #[serde(default = "default_one_f64")]
        m_crit_mul: f64,
        #[serde(default)]
        m_crit_add: f64,
        #[serde(default)]
        resist_state: i32,
        #[serde(default = "default_half_f64")]
        roll1: f64,
        #[serde(default = "default_half_f64")]
        roll2: f64,
        #[serde(default)]
        crit_roll: Option<f64>,
    },
    HitMissEvasion {
        #[serde(default = "default_hundred_f64")]
        accuracy: f64,
        #[serde(default = "default_hundred_f64")]
        evasion: f64,
        #[serde(default)]
        behind: bool,
        #[serde(default = "default_true")]
        front: bool,
        #[serde(default)]
        night: bool,
        #[serde(default)]
        z_diff: f64,
        #[serde(default)]
        shield_rate: f64,
        #[serde(default = "default_dex")]
        target_dex: i32,
        #[serde(default = "default_true")]
        facing: bool,
        #[serde(default)]
        is_bow: bool,
        #[serde(default)]
        hit_roll: Option<f64>,
        #[serde(default)]
        roll_block: Option<f64>,
        #[serde(default)]
        roll_perfect: Option<f64>,
    },
    BlowAndPhysSkill {
        #[serde(default = "default_p_atk")]
        p_atk: f64,
        #[serde(default)]
        p_atk_rnd: f64,
        #[serde(default = "default_p_def")]
        p_def: f64,
        #[serde(default = "default_power")]
        power: f64,
        #[serde(default)]
        soulshot: bool,
        #[serde(default = "default_one_f64")]
        crit_damage_mul: f64,
        #[serde(default)]
        crit_damage_add: f64,
        #[serde(default = "default_half_f64")]
        spread_roll: f64,
        #[serde(default)]
        base_crit_rate: f64,
        #[serde(default = "default_level_f64")]
        str_stat: f64,
        #[serde(default = "default_dex")]
        dex_stat: i32,
        #[serde(default = "default_80_f64")]
        weapon_crit: f64,
        #[serde(default)]
        crit_roll: Option<f64>,
        #[serde(default = "default_blow_chance")]
        base_blow_chance: f64,
        #[serde(default = "default_true")]
        behind: bool,
        #[serde(default)]
        front: bool,
        #[serde(default)]
        require_behind: bool,
        #[serde(default)]
        z_diff: f64,
        #[serde(default = "default_one_f64")]
        caster_blow_mult: f64,
        #[serde(default)]
        blow_chance_param: f64,
        #[serde(default)]
        overhit_enabled: bool,
        #[serde(default)]
        overhit_damage: f64,
        #[serde(default)]
        target_hp_before_hit: f64,
        #[serde(default = "default_target_max_hp")]
        target_max_hp: f64,
        #[serde(default = "default_target_max_hp")]
        base_exp: f64,
    },
    DispelCancel {
        #[serde(default = "default_dispel_mode")]
        mode: String,
        #[serde(default = "default_one_i64")]
        skill_level: i64,
        #[serde(default = "default_25_f64")]
        base_prob_pct: f64,
        #[serde(default = "default_level_i32")]
        caster_magic_level: i32,
        #[serde(default = "default_5_usize")]
        max_cancelled: usize,
        #[serde(default = "default_one_f64")]
        cancel_vuln_mul: f64,
        #[serde(default = "default_true")]
        landed: bool,
        #[serde(default)]
        bane_family: String,
        #[serde(default)]
        negate_stats: Vec<String>,
        #[serde(default)]
        negate_power: i64,
        #[serde(default)]
        effects: Vec<DispelEffectInput>,
        #[serde(default)]
        rolls: Vec<f64>,
    },
    RegenHpMpCp {
        #[serde(default = "default_rev_hp")]
        rev_hp: f64,
        #[serde(default = "default_rev_mp")]
        rev_mp: f64,
        #[serde(default = "default_level_f64")]
        level: f64,
        #[serde(default = "default_level_f64")]
        con: f64,
        #[serde(default = "default_25_f64")]
        men: f64,
        #[serde(default = "default_one_f64")]
        reg_hp_mul: f64,
        #[serde(default)]
        reg_hp_add: f64,
        #[serde(default = "default_one_f64")]
        reg_mp_mul: f64,
        #[serde(default)]
        reg_mp_add: f64,
        #[serde(default = "default_one_f64")]
        reg_cp_mul: f64,
        #[serde(default = "default_posture")]
        posture: String,
        #[serde(default)]
        clan_hall_hp_level: i64,
        #[serde(default)]
        clan_hall_mp_level: i64,
        #[serde(default)]
        castle_hp_level: i32,
        #[serde(default)]
        castle_mp_level: i32,
        #[serde(default)]
        weight_load: Option<f64>,
        #[serde(default)]
        weight_max_load: Option<f64>,
    },
    PartyExpSpSplit {
        #[serde(default = "default_target_max_hp")]
        base_exp: f64,
        #[serde(default = "default_hundred_f64")]
        base_sp: f64,
        #[serde(default = "default_level_f64")]
        mob_level: f64,
        #[serde(default = "default_one_f64")]
        party_exprate: f64,
        #[serde(default)]
        members: Vec<PartyMemberInput>,
        #[serde(default)]
        killer_index: usize,
        #[serde(default)]
        overhit_enabled: bool,
        #[serde(default)]
        overhit_damage: f64,
        #[serde(default)]
        target_hp_before_hit: f64,
        #[serde(default = "default_target_max_hp")]
        target_max_hp: f64,
    },
    KarmaAndPk {
        #[serde(default)]
        actor_pk: i32,
        #[serde(default = "default_level_i32")]
        actor_level: i32,
        #[serde(default = "default_level_i32")]
        victim_level: i32,
        #[serde(default)]
        current_karma: i32,
        #[serde(default)]
        exp_gained: i64,
        #[serde(default)]
        exp_lost_on_death: i64,
        #[serde(default)]
        pvp_zone: bool,
    },
    EnchantWeaponArmor {
        #[serde(default = "default_true")]
        is_weapon: bool,
        #[serde(default)]
        item_id: u32,
        #[serde(default)]
        item_kind: Option<String>,
        #[serde(default = "default_7_u32")]
        slot: u32,
        #[serde(default = "default_grade_c")]
        grade: String,
        #[serde(default = "default_4_i32")]
        enchant_level: i32,
        #[serde(default = "default_hundred_f64")]
        base_p_atk: f64,
        #[serde(default = "default_50_f64")]
        base_m_atk: f64,
        #[serde(default = "default_100_u32")]
        base_crystals: u32,
        #[serde(default = "default_scroll_normal")]
        scroll_type: String,
        #[serde(default)]
        scroll_id: Option<u32>,
    },
    WeightAndGradePenalty {
        #[serde(default)]
        load: f64,
        #[serde(default = "default_69000_f64")]
        max_load: f64,
        #[serde(default = "default_grade_none")]
        equipped_grade: String,
        #[serde(default)]
        expertise_level: i32,
    },
}

impl FormulaQuery {
    pub fn kind_str(&self) -> &'static str {
        match self {
            Self::DamageShield { .. } => "damage_shield",
            Self::CastBreak { .. } => "cast_break",
            Self::DeathDrop { .. } => "death_drop",
            Self::ResurrectExp { .. } => "resurrect_exp",
            Self::DebuffActivate { .. } => "debuff_activate",
            Self::BuffEviction { .. } => "buff_eviction",
            Self::Backstab { .. } => "backstab",
            Self::MultisellTax { .. } => "multisell_tax",
            Self::PvpFlagDuration { .. } => "pvp_flag_duration",
            Self::SkillEnchantProb { .. } => "skill_enchant_prob",
            Self::GeodataQuery { .. } => "geodata_query",
            Self::BaseStatsAndCaps { .. } => "base_stats_and_caps",
            Self::PhysicalDamage { .. } => "physical_damage",
            Self::MagicDamage { .. } => "magic_damage",
            Self::HitMissEvasion { .. } => "hit_miss_evasion",
            Self::BlowAndPhysSkill { .. } => "blow_and_phys_skill",
            Self::DispelCancel { .. } => "dispel_cancel",
            Self::RegenHpMpCp { .. } => "regen_hp_mp_cp",
            Self::PartyExpSpSplit { .. } => "party_exp_sp_split",
            Self::KarmaAndPk { .. } => "karma_and_pk",
            Self::EnchantWeaponArmor { .. } => "enchant_weapon_armor",
            Self::WeightAndGradePenalty { .. } => "weight_and_grade_penalty",
        }
    }
}

/// Single query evaluation result returned by `--eval-formulas`.
#[derive(Debug, Serialize)]
pub struct EvalQueryResult {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub kind: &'static str,
    pub ok: bool,
    pub output: Value,
}

/// Top-level JSON batch response emitted by `--eval-formulas`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvalFormulasResponse {
    pub schema_version: u32,
    pub results: Vec<EvalQueryResult>,
}

/// Reusable cached `.l2j` region loader wrapping [`GeodataWorld`].
///
/// Lazy-loads each `(rx, ry)` region file at most once per invocation and shares
/// the exact `RegionData::from_l2j_bytes` parser used by `l2-server`.
pub struct GeodataCache {
    geo_dir: PathBuf,
    world: GeodataWorld,
    loaded: HashSet<(i32, i32)>,
    missing: HashSet<(i32, i32)>,
    disk_loads: usize,
}

impl GeodataCache {
    /// Creates a new geodata cache rooted at `<data_dir>/Geodata` (or `<data_dir>` if it
    /// directly contains `.l2j` files).
    pub fn new(data_dir: &Path) -> Self {
        let sub = data_dir.join("Geodata");
        let geo_dir = if sub.is_dir() {
            sub
        } else {
            data_dir.to_path_buf()
        };
        Self {
            geo_dir,
            world: GeodataWorld::new(),
            loaded: HashSet::new(),
            missing: HashSet::new(),
            disk_loads: 0,
        }
    }

    /// Returns the number of distinct `.l2j` region files loaded from disk.
    pub fn disk_loads(&self) -> usize {
        self.disk_loads
    }

    /// Returns the resolved directory containing `.l2j` files.
    pub fn geo_dir(&self) -> &Path {
        &self.geo_dir
    }

    /// Registers an in-memory region directly (used by unit tests).
    #[cfg(test)]
    pub fn register_bytes(&mut self, rx: i32, ry: i32, bytes: Vec<u8>) -> Result<(), &'static str> {
        let region = Arc::new(RegionData::from_l2j_bytes(bytes)?);
        self.world.register_shared_region(rx, ry, region)?;
        self.missing.remove(&(rx, ry));
        self.loaded.insert((rx, ry));
        Ok(())
    }

    /// Ensures region `(rx, ry)` is loaded if its `.l2j` file exists on disk.
    pub fn ensure_region(&mut self, rx: i32, ry: i32) -> bool {
        if !(0..=40).contains(&rx) || !(0..=40).contains(&ry) {
            return false;
        }
        if self.loaded.contains(&(rx, ry)) {
            return true;
        }
        if self.missing.contains(&(rx, ry)) {
            return false;
        }
        let path = self.geo_dir.join(format!("{rx}_{ry}.l2j"));
        match fs::read(&path) {
            Ok(bytes) => {
                if let Ok(region) = RegionData::from_l2j_bytes(bytes) {
                    let shared = Arc::new(region);
                    if self.world.register_shared_region(rx, ry, shared).is_ok() {
                        self.loaded.insert((rx, ry));
                        self.disk_loads += 1;
                        return true;
                    }
                }
                self.missing.insert((rx, ry));
                false
            }
            Err(_) => {
                self.missing.insert((rx, ry));
                false
            }
        }
    }

    /// Returns `true` when the `.l2j` region covering world `(x, y)` is loaded.
    pub fn has_region_for(&mut self, x: i32, y: i32) -> bool {
        let rx = region_x_of(x);
        let ry = region_y_of(y);
        self.ensure_region(rx, ry) && self.world.has_loaded_region(x, y)
    }

    /// Evaluates `floor_z` and `stand_point_walkable` at world `(x, y, z)`.
    pub fn get_height(&mut self, x: i32, y: i32, z: i32) -> (bool, (i32, i32), Option<i32>, Option<bool>) {
        let rx = region_x_of(x);
        let ry = region_y_of(y);
        if !self.ensure_region(rx, ry) {
            return (false, (rx, ry), None, None);
        }
        let h = self.world.floor_z(x, y, z);
        let walkable = self.world.stand_point_walkable(x, y, z, 128);
        (true, (rx, ry), h, walkable)
    }

    /// Evaluates straight-line geodata walkability via `GeodataWorld::walk_straight`.
    pub fn can_move(&mut self, from: (i32, i32, i32), to: (i32, i32, i32)) -> (bool, bool, (i32, i32, i32)) {
        let start_ok = self.ensure_region(region_x_of(from.0), region_y_of(from.1));
        let end_ok = self.ensure_region(region_x_of(to.0), region_y_of(to.1));
        if !start_ok || !end_ok {
            return (false, true, to);
        }
        let barriers = DynamicBarriers {
            garden_closed: false,
            siege_masks: &[],
            clan_hall_closed_mask: 0,
        };
        for _ in 0..64 {
            match self.world.walk_straight(
                f64::from(from.0),
                f64::from(from.1),
                f64::from(from.2),
                f64::from(to.0),
                f64::from(to.1),
                f64::from(to.2),
                barriers,
            ) {
                WalkStraightOutcome::Result {
                    reached,
                    stop_cx,
                    stop_cy,
                    stop_cz,
                } => {
                    let stop = if reached {
                        to
                    } else {
                        (
                            stop_cx.saturating_mul(16).saturating_add(8),
                            stop_cy.saturating_mul(16).saturating_add(8),
                            f64_to_i32_clamped(stop_cz),
                        )
                    };
                    return (true, reached, stop);
                }
                WalkStraightOutcome::NeedRegion(rx, ry) => {
                    if !self.ensure_region(rx, ry) {
                        return (false, true, to);
                    }
                }
            }
        }
        (false, false, to)
    }

    /// Evaluates line of sight via `GeodataWorld::has_line_of_sight`.
    pub fn can_see(&mut self, from: (i32, i32, i32), to: (i32, i32, i32)) -> (bool, bool) {
        let start_ok = self.ensure_region(region_x_of(from.0), region_y_of(from.1));
        let end_ok = self.ensure_region(region_x_of(to.0), region_y_of(to.1));
        if !start_ok || !end_ok {
            return (false, true);
        }
        let barriers = DynamicBarriers {
            garden_closed: false,
            siege_masks: &[],
            clan_hall_closed_mask: 0,
        };
        for _ in 0..64 {
            match self.world.has_line_of_sight(
                f64::from(from.0),
                f64::from(from.1),
                f64::from(from.2),
                f64::from(to.0),
                f64::from(to.1),
                f64::from(to.2),
                barriers,
            ) {
                LosOutcome::Result(clear) => return (true, clear),
                LosOutcome::NeedRegion(rx, ry) => {
                    if !self.ensure_region(rx, ry) {
                        return (false, true);
                    }
                }
            }
        }
        (false, false)
    }
}

fn require_finite(name: &str, v: f64) -> Result<f64, String> {
    if v.is_finite() {
        Ok(v)
    } else {
        Err(format!("non-finite float value for '{name}'"))
    }
}

#[allow(clippy::cast_possible_truncation)]
fn f64_to_i32_clamped(v: f64) -> i32 {
    if !v.is_finite() {
        return 0;
    }
    v.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn f64_to_u64_clamped(v: f64) -> u64 {
    if !v.is_finite() || v <= 0.0 {
        return 0;
    }
    v.floor().min(9_007_199_254_740_991.0) as u64
}

fn parse_effect_kind(raw: &str) -> Result<EffectKind, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "buff" => Ok(EffectKind::Buff),
        "debuff" => Ok(EffectKind::Debuff),
        "item_passive" | "itempassive" => Ok(EffectKind::ItemPassive),
        other => Err(format!(
            "invalid effect kind '{other}' (expected buff, debuff, or item_passive)"
        )),
    }
}

fn parse_resist_stat_code(raw: &str) -> Result<u8, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "con" => Ok(STAT_CON),
        "men" => Ok(STAT_MEN),
        "wit" => Ok(STAT_WIT),
        "none" | "" => Ok(STAT_NONE),
        other => Err(format!(
            "invalid resist_stat '{other}' (expected con, men, wit, or none)"
        )),
    }
}

fn parse_grade_id(raw: &str) -> Result<u8, String> {
    match raw.trim().to_ascii_uppercase().as_str() {
        "NONE" | "NG" | "NO_GRADE" | "" => Ok(GRADE_NONE),
        "D" => Ok(GRADE_D),
        "C" => Ok(GRADE_C),
        "B" => Ok(GRADE_B),
        "A" => Ok(GRADE_A),
        "S" => Ok(GRADE_S),
        other => Err(format!(
            "invalid grade '{other}' (expected none, D, C, B, A, or S)"
        )),
    }
}

fn parse_weapon_kind_id(kind: &str) -> u8 {
    let lower = kind.trim().to_ascii_lowercase();
    match lower.as_str() {
        "weapon.sword" => WEAPON_KIND_SWORD,
        "weapon.blunt" => WEAPON_KIND_BLUNT,
        "weapon.knife" => WEAPON_KIND_KNIFE,
        "weapon.bow" => WEAPON_KIND_BOW,
        "weapon.greatsword" | "weapon.bigsword" => WEAPON_KIND_GREAT_SWORD,
        "weapon.dual" => WEAPON_KIND_DUAL,
        "weapon.fist" => WEAPON_KIND_FIST,
        "weapon.dualfist" => WEAPON_KIND_DUAL_FIST,
        "weapon.pole" => WEAPON_KIND_POLE,
        "weapon.etc" => WEAPON_KIND_ETC,
        _ if lower.contains("bow") => WEAPON_KIND_BOW,
        _ if lower.contains("blunt") || lower.contains("staff") => WEAPON_KIND_BLUNT,
        _ if lower.contains("greatsword")
            || lower.contains("bigsword")
            || lower.contains("twohandsword") =>
        {
            WEAPON_KIND_GREAT_SWORD
        }
        _ if lower.contains("dualfist") => WEAPON_KIND_DUAL_FIST,
        _ if lower.contains("dual") => WEAPON_KIND_DUAL,
        _ if lower.contains("fist") => WEAPON_KIND_FIST,
        _ if lower.contains("pole") => WEAPON_KIND_POLE,
        _ if lower.contains("knife") || lower.contains("dagger") => WEAPON_KIND_KNIFE,
        _ if lower.contains("sword") => WEAPON_KIND_SWORD,
        _ if lower.contains("etc") => WEAPON_KIND_ETC,
        _ => WEAPON_KIND_OTHER,
    }
}

fn parse_scroll_type(raw: &str) -> Result<EnchantScrollType, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "normal" => Ok(EnchantScrollType::Normal),
        "blessed" => Ok(EnchantScrollType::Blessed),
        "crystal" => Ok(EnchantScrollType::Crystal),
        other => Err(format!(
            "invalid scroll_type '{other}' (expected normal, blessed, or crystal)"
        )),
    }
}

fn shield_outcome_str(code: u8) -> &'static str {
    match code {
        SHIELD_DEFENSE_SUCCEED => "block",
        SHIELD_DEFENSE_PERFECT_BLOCK => "perfect_block",
        _ => "none",
    }
}

fn magic_outcome_str(code: u8) -> &'static str {
    match code {
        MAGIC_OUTCOME_FULL => "full",
        MAGIC_OUTCOME_HALF => "half",
        _ => "resisted",
    }
}

fn eval_single_query(query: &FormulaQuery, geo: &mut GeodataCache) -> Result<Value, String> {
    match query {
        FormulaQuery::DamageShield {
            raw_damage,
            damage,
            reflect_pct,
            is_bow,
            max_hp,
        } => {
            require_finite("reflect_pct", *reflect_pct)?;
            require_finite("max_hp", *max_hp)?;
            let dmg_f64 = require_finite("damage", damage.unwrap_or_else(|| f64::from(*raw_damage)))?;
            let (hot_target_damage, hot_reflected) =
                c4_additive_melee_reflection(*raw_damage, *reflect_pct, *is_bow);
            let cold = melee_reflection(dmg_f64, *reflect_pct, *max_hp, *is_bow);
            require_finite("cold_target_damage", cold.damage)?;
            require_finite("cold_reflected", cold.reflected)?;
            let verified = melee_reflection_split(
                u64::try_from((*raw_damage).max(0)).unwrap_or(0),
                f64_to_u64_clamped(*reflect_pct).min(100),
                f64_to_u64_clamped(*max_hp),
                *is_bow,
            );
            Ok(serde_json::json!({
                "hot_target_damage": hot_target_damage,
                "hot_reflected": hot_reflected,
                "cold_target_damage": cold.damage,
                "cold_reflected": cold.reflected,
                "verified_out_damage": verified.out_damage,
                "verified_reflected": verified.reflected,
            }))
        }
        FormulaQuery::CastBreak {
            damage,
            target_max_hp,
            target_level,
            attacker_level,
            is_crit: _,
            is_magic: _,
            cancel_mul,
            cancel_add,
            men,
            roll,
        } => {
            require_finite("damage", *damage)?;
            require_finite("target_max_hp", *target_max_hp)?;
            require_finite("cancel_mul", *cancel_mul)?;
            require_finite("cancel_add", *cancel_add)?;
            if let Some(r) = *roll {
                require_finite("roll", r)?;
            }
            let c4_chance_pct = c4_cast_break_chance_pct(
                *damage,
                *target_max_hp,
                *target_level,
                *attacker_level,
                *men,
                *cancel_mul,
                *cancel_add,
            );
            let hot_chance_pct = cast_break_chance_pct(
                *damage,
                *target_max_hp,
                *target_level,
                *attacker_level,
                *men,
                *cancel_mul,
                *cancel_add,
            );
            require_finite("c4_chance_pct", c4_chance_pct)?;
            require_finite("hot_chance_pct", hot_chance_pct)?;
            // `roll` is standardized in unit [0.0, 1.0); c4_cast_break_rolls expects [0.0, 100.0).
            let c4_rolls = roll.map(|r| {
                c4_cast_break_rolls(
                    *damage,
                    *target_max_hp,
                    *target_level,
                    *attacker_level,
                    *men,
                    *cancel_mul,
                    *cancel_add,
                    r * 100.0,
                )
            });
            let hot_rolls = roll.map(|r| {
                cast_break_rolls(
                    *damage,
                    *target_max_hp,
                    *target_level,
                    *attacker_level,
                    *men,
                    *cancel_mul,
                    *cancel_add,
                    r,
                )
            });
            Ok(serde_json::json!({
                "c4_chance_pct": c4_chance_pct,
                "hot_chance_pct": hot_chance_pct,
                "c4_rolls": c4_rolls,
                "hot_rolls": hot_rolls,
            }))
        }
        FormulaQuery::DeathDrop {
            karma,
            pk_count,
            level,
            killer_kind,
            gm,
            siege_or_arena,
            pvp_zone_playable_killer,
            mutual_clan_war,
            festival,
            lucky_vs_raid,
            quarter_penalty,
            pk_drop_chance,
            player_rate_drop_pct,
            player_drop_limit,
            candidates,
            rolls,
        } => {
            require_finite("pk_drop_chance", *pk_drop_chance)?;
            require_finite("player_rate_drop_pct", *player_rate_drop_pct)?;
            for (idx, &r) in rolls.iter().enumerate() {
                if !r.is_finite() {
                    return Err(format!("non-finite float value for 'rolls[{idx}]'"));
                }
            }
            let pk_enabled = pk_drop_enabled(*karma, *pk_count);
            let pk_allowed = pk_death_drop_allowed(
                *karma,
                *pk_count,
                PkDeathDropContext {
                    siege_or_arena: *siege_or_arena,
                    pvp_zone_with_playable_killer: *pvp_zone_playable_killer,
                    clan_war_either_direction: *mutual_clan_war,
                },
            );
            let eff_pk_chance = c4_pk_drop_configured_chance(*pk_drop_chance);
            let eligible_meta: Vec<(usize, i64, PkDropCandidate)> = candidates
                .iter()
                .enumerate()
                .filter(|(_, c)| c.eligible)
                .map(|(orig_idx, c)| {
                    (
                        orig_idx,
                        c.item_id,
                        PkDropCandidate {
                            equipped: c.equipped,
                            is_weapon: c.is_weapon,
                        },
                    )
                })
                .collect();
            let pk_cands: Vec<PkDropCandidate> = eligible_meta.iter().map(|(_, _, c)| *c).collect();
            let (pk_dropped_indices, pk_dropped_item_ids) = if pk_allowed && !pk_cands.is_empty() {
                let mut rng = SliceRng::new(rolls, 0.0);
                let picked = roll_pk_drop_plan_for_karma(
                    &pk_cands,
                    *karma,
                    *siege_or_arena,
                    eff_pk_chance,
                    &mut rng,
                );
                let mut orig_indices = Vec::with_capacity(picked.len());
                let mut item_ids = Vec::with_capacity(picked.len());
                for ei in picked {
                    if let Some(&(orig_idx, item_id, _)) = eligible_meta.get(ei) {
                        orig_indices.push(orig_idx);
                        item_ids.push(item_id);
                    }
                }
                (orig_indices, item_ids)
            } else {
                (Vec::new(), Vec::new())
            };

            let npc_cands: Vec<NpcDeathDropCandidate> = candidates
                .iter()
                .map(|c| NpcDeathDropCandidate {
                    item_id: c.item_id,
                    eligible: c.eligible,
                    equipped: c.equipped,
                    is_weapon: c.is_weapon,
                })
                .collect();
            let npc_outcome = plan_npc_death_drop(&NpcDeathDropInput {
                killer_kind: killer_kind.as_str(),
                level: i64::from(*level),
                gm: *gm,
                mutual_clan_war: *mutual_clan_war,
                pvp_zone_playable_killer: *pvp_zone_playable_killer,
                festival: *festival,
                lucky_vs_raid: *lucky_vs_raid,
                player_rate_drop_pct: *player_rate_drop_pct,
                player_drop_limit: *player_drop_limit,
                candidates: &npc_cands,
                rolls,
            });

            let half_bps = c4_death_exp_loss_half_bps(
                u32::try_from((*level).max(1)).unwrap_or(1),
                *quarter_penalty,
            );
            let denom = if *quarter_penalty { 800.0 } else { 200.0 };
            let death_exp_loss_pct = f64::from(half_bps) / denom;

            Ok(serde_json::json!({
                "pk_drop_enabled": pk_enabled,
                "pk_death_drop_allowed": pk_allowed,
                "pk_min_pk": PK_DROP_MIN_PK,
                "pk_max_drops": PK_DROP_MAX_DROPS,
                "pk_effective_chance": eff_pk_chance,
                "pk_item_chances": {
                    "bag": pk_drop_karma_item_chance(*karma, false, false, *siege_or_arena),
                    "equipped_armor": pk_drop_karma_item_chance(*karma, true, false, *siege_or_arena),
                    "equipped_weapon": pk_drop_karma_item_chance(*karma, true, true, *siege_or_arena),
                },
                "pk_dropped_indices": pk_dropped_indices,
                "pk_dropped_item_ids": pk_dropped_item_ids,
                "npc_drop_branch": npc_outcome.branch,
                "npc_drop_roll_hit": npc_outcome.drop_roll_hit,
                "npc_dropped_item_ids": npc_outcome.dropped,
                "npc_drop_rng_draws": npc_outcome.rng_draws,
                "npc_drop_limit": npc_outcome.player_drop_limit,
                "death_exp_loss_half_bps": half_bps,
                "death_exp_loss_pct": death_exp_loss_pct,
            }))
        }
        FormulaQuery::ResurrectExp {
            base_restore_pct,
            wit,
            is_scroll,
            is_pet,
            skill_id,
            skill_level,
        } => {
            require_finite("base_restore_pct", *base_restore_pct)?;
            let wit_scaled_pct = calc_resurrect_restore_pct(*base_restore_pct, *wit);
            let pet_wit_scaled_pct = pet_resurrect_recovery_percent(*base_restore_pct, *wit);
            let skill_recovery_pct = match *skill_id {
                Some(2179) if *skill_level == 1 => Some(pet_resurrect_recovery_percent(
                    PET_RESURRECT_2179_EFFECT_POWER,
                    *wit,
                )),
                Some(sid) => {
                    let resolved = c4_resurrect_recovery_percent(sid, *skill_level, *wit).ok_or_else(
                        || format!("unknown resurrect skill_id={sid} level={skill_level}"),
                    )?;
                    Some(resolved)
                }
                None => None,
            };
            let restore_pct = if let Some(pct) = skill_recovery_pct {
                pct
            } else if *is_scroll {
                wit_scaled_pct
            } else if *is_pet {
                pet_wit_scaled_pct
            } else {
                wit_scaled_pct
            };
            require_finite("restore_pct", restore_pct)?;
            Ok(serde_json::json!({
                "restore_pct": restore_pct,
                "restore_fraction": restore_pct / 100.0,
                "wit_scaled_pct": wit_scaled_pct,
                "pet_wit_scaled_pct": pet_wit_scaled_pct,
                "skill_recovery_pct": skill_recovery_pct,
            }))
        }
        FormulaQuery::DebuffActivate {
            base_rate,
            is_magic,
            m_atk,
            m_def,
            soulshot,
            spiritshot,
            blessed_spiritshot,
            attacker_level,
            target_level,
            magic_level,
            skill_level,
            level_depend,
            trait_mod,
            trait_resist_pct,
            trait_vuln,
            resist_stat,
            trait_name,
            effect,
            effect_trait,
            target_base_stat,
        } => {
            require_finite("base_rate", *base_rate)?;
            require_finite("m_atk", *m_atk)?;
            require_finite("m_def", *m_def)?;
            require_finite("attacker_level", *attacker_level)?;
            require_finite("target_level", *target_level)?;
            require_finite("magic_level", *magic_level)?;
            if let Some(sl) = *skill_level {
                require_finite("skill_level", sl)?;
            }
            if let Some(ld) = *level_depend {
                require_finite("level_depend", ld)?;
            }
            if let Some(tm) = *trait_mod {
                require_finite("trait_mod", tm)?;
            }
            require_finite("trait_resist_pct", *trait_resist_pct)?;
            require_finite("trait_vuln", *trait_vuln)?;
            let eff_magic_level = if *magic_level != 0.0 {
                *magic_level
            } else {
                skill_level.unwrap_or(0.0)
            };
            let effective_trait = if effect_trait.trim().is_empty() {
                trait_name.as_str()
            } else {
                effect_trait.as_str()
            };
            let resist_stat_code = match resist_stat.as_deref() {
                Some(raw) => parse_resist_stat_code(raw)?,
                None => debuff_resist_stat_code(effective_trait, effect),
            };
            let resolved_ld =
                resolve_effect_level_depend(*level_depend, effect, effect_trait, trait_name);
            let resolved_trait_mod = trait_mod
                .unwrap_or_else(|| trait_resist_modifier(*trait_resist_pct, *trait_vuln));
            let stat_resist_multiplier = match resist_stat_code {
                STAT_CON | STAT_MEN | STAT_WIT => {
                    let bonus = base_stat_mod(resist_stat_code, *target_base_stat).max(0.0);
                    l2_c4_rules_core::stat_resist_multiplier(bonus)
                }
                _ => 1.0,
            };
            let land_rate_pct = calc_skill_effect_success_rate(
                *base_rate,
                *is_magic,
                *m_atk,
                *m_def,
                *soulshot,
                *spiritshot,
                *blessed_spiritshot,
                *attacker_level,
                *target_level,
                eff_magic_level,
                resolved_ld,
                resolved_trait_mod,
                resist_stat_code,
                *target_base_stat,
            );
            require_finite("land_rate_pct", land_rate_pct)?;
            require_finite("stat_resist_multiplier", stat_resist_multiplier)?;
            require_finite("trait_resist_modifier", resolved_trait_mod)?;
            Ok(serde_json::json!({
                "land_rate_pct": land_rate_pct,
                "stat_resist_multiplier": stat_resist_multiplier,
                "trait_resist_modifier": resolved_trait_mod,
                "resist_stat_code": resist_stat_code,
                "resolved_level_depend": resolved_ld,
            }))
        }
        FormulaQuery::BuffEviction { effects, incoming } => {
            struct OwnedSlot {
                key: String,
                id: u32,
                level: i32,
                kind: EffectKind,
                toggle: bool,
                stack_family: Option<String>,
                stack_order: f64,
                sequence: u64,
            }
            let mut owned: Vec<OwnedSlot> = Vec::with_capacity(effects.len() + 1);
            for (idx, e) in effects.iter().enumerate() {
                require_finite("effects.stack_order", e.stack_order)?;
                owned.push(OwnedSlot {
                    key: e.key.clone().unwrap_or_else(|| format!("s_{}", e.id)),
                    id: e.id,
                    level: e.level,
                    kind: parse_effect_kind(&e.kind)?,
                    toggle: e.toggle,
                    stack_family: e.stack_family.clone(),
                    stack_order: e.stack_order,
                    sequence: e.sequence.unwrap_or((idx as u64) + 1),
                });
            }

            let mut incoming_blocked = false;
            let mut displaced_indices: Vec<usize> = Vec::new();
            if let Some(inc) = incoming {
                require_finite("incoming.stack_order", inc.stack_order)?;
                let next_seq = owned
                    .iter()
                    .map(|s| s.sequence)
                    .max()
                    .unwrap_or(0)
                    .saturating_add(1);
                let inc_slot = OwnedSlot {
                    key: inc.key.clone().unwrap_or_else(|| format!("s_{}", inc.id)),
                    id: inc.id,
                    level: inc.level,
                    kind: parse_effect_kind(&inc.kind)?,
                    toggle: inc.toggle,
                    stack_family: inc.stack_family.clone(),
                    stack_order: inc.stack_order,
                    sequence: inc.sequence.unwrap_or(next_seq),
                };
                let existing_metas: Vec<EffectStackMeta<'_>> = owned
                    .iter()
                    .map(|s| EffectStackMeta {
                        key: s.key.as_str(),
                        id: s.id,
                        level: s.level,
                        kind: s.kind,
                        toggle: s.toggle,
                        stack_family: s.stack_family.as_deref(),
                        stack_order: s.stack_order,
                        sequence: s.sequence,
                    })
                    .collect();
                let inc_meta = EffectStackMeta {
                    key: inc_slot.key.as_str(),
                    id: inc_slot.id,
                    level: inc_slot.level,
                    kind: inc_slot.kind,
                    toggle: inc_slot.toggle,
                    stack_family: inc_slot.stack_family.as_deref(),
                    stack_order: inc_slot.stack_order,
                    sequence: inc_slot.sequence,
                };
                match check_effect_displacement(&existing_metas, &inc_meta) {
                    None => {
                        incoming_blocked = true;
                    }
                    Some(disp) => {
                        if incoming_blocked_by_debuff_cap(&existing_metas, &disp, &inc_meta) {
                            incoming_blocked = true;
                        } else {
                            displaced_indices = disp;
                            let disp_set: HashSet<usize> =
                                displaced_indices.iter().copied().collect();
                            let mut filtered = Vec::with_capacity(owned.len() + 1);
                            for (idx, item) in owned.into_iter().enumerate() {
                                if !disp_set.contains(&idx) {
                                    filtered.push(item);
                                }
                            }
                            filtered.push(inc_slot);
                            owned = filtered;
                        }
                    }
                }
            }

            let metas: Vec<EffectStackMeta<'_>> = owned
                .iter()
                .map(|s| EffectStackMeta {
                    key: s.key.as_str(),
                    id: s.id,
                    level: s.level,
                    kind: s.kind,
                    toggle: s.toggle,
                    stack_family: s.stack_family.as_deref(),
                    stack_order: s.stack_order,
                    sequence: s.sequence,
                })
                .collect();
            let evicted_indices = select_slot_evictions(&metas);
            let evicted_set: HashSet<usize> = evicted_indices.iter().copied().collect();
            let evicted_keys: Vec<String> = evicted_indices
                .iter()
                .filter_map(|&idx| owned.get(idx).map(|s| s.key.clone()))
                .collect();
            let surviving_keys: Vec<String> = owned
                .iter()
                .enumerate()
                .filter(|(idx, _)| !evicted_set.contains(idx))
                .map(|(_, s)| s.key.clone())
                .collect();
            let counted_buff_count = metas
                .iter()
                .enumerate()
                .filter(|(idx, m)| !evicted_set.contains(idx) && included_in_buff_count(m))
                .count();
            let debuff_count = metas
                .iter()
                .enumerate()
                .filter(|(idx, m)| !evicted_set.contains(idx) && m.kind == EffectKind::Debuff)
                .count();
            let music_count = owned
                .iter()
                .enumerate()
                .filter(|(idx, s)| {
                    !evicted_set.contains(idx)
                        && i32::try_from(s.id)
                            .ok()
                            .and_then(music_group_for_skill)
                            .is_some()
                })
                .count();

            Ok(serde_json::json!({
                "buff_limit": BUFF_LIMIT,
                "debuff_reserved_slots": DEBUFF_RESERVED_SLOTS,
                "evicted_indices": evicted_indices,
                "evicted_keys": evicted_keys,
                "surviving_keys": surviving_keys,
                "counted_buff_count": counted_buff_count,
                "debuff_count": debuff_count,
                "music_count": music_count,
                "incoming_blocked": incoming_blocked,
                "displaced_indices": displaced_indices,
            }))
        }
        FormulaQuery::Backstab {
            behind,
            front,
            facing,
            angle_deg,
            attacker_x,
            attacker_y,
            target_x,
            target_y,
            target_heading,
            shield_def_angle,
            attacker_dex,
            target_dex,
            base_blow_chance,
            blow_rate_factor,
            blow_chance_param,
            caster_blow_mult,
            z_diff,
            require_behind,
            shield_rate,
            shield_p_def,
            is_bow,
            p_atk,
            power,
            p_def,
            burst,
            spread,
            crit_damage,
            positional_crit_mul,
            positional_crit_add,
            crit_add,
            target_mod,
            attribute_mod,
            pvp_mod,
            target_is_player,
            critical,
            crit_param,
            roll_block,
            roll_perfect,
        } => {
            require_finite("shield_def_angle", *shield_def_angle)?;
            require_finite("base_blow_chance", *base_blow_chance)?;
            require_finite("blow_chance_param", *blow_chance_param)?;
            require_finite("caster_blow_mult", *caster_blow_mult)?;
            require_finite("z_diff", *z_diff)?;
            require_finite("shield_rate", *shield_rate)?;
            require_finite("shield_p_def", *shield_p_def)?;
            require_finite("p_atk", *p_atk)?;
            require_finite("power", *power)?;
            require_finite("p_def", *p_def)?;
            require_finite("burst", *burst)?;
            require_finite("spread", *spread)?;
            require_finite("crit_damage", *crit_damage)?;
            require_finite("positional_crit_mul", *positional_crit_mul)?;
            require_finite("positional_crit_add", *positional_crit_add)?;
            require_finite("crit_add", *crit_add)?;
            require_finite("target_mod", *target_mod)?;
            require_finite("attribute_mod", *attribute_mod)?;
            require_finite("pvp_mod", *pvp_mod)?;
            require_finite("crit_param", *crit_param)?;
            for (name, opt) in [
                ("angle_deg", *angle_deg),
                ("attacker_x", *attacker_x),
                ("attacker_y", *attacker_y),
                ("target_x", *target_x),
                ("target_y", *target_y),
                ("blow_rate_factor", *blow_rate_factor),
                ("roll_block", *roll_block),
                ("roll_perfect", *roll_perfect),
            ] {
                if let Some(v) = opt {
                    require_finite(name, v)?;
                }
            }
            let (resolved_behind, resolved_front, resolved_facing) =
                if let (Some(ax), Some(ay), Some(tx), Some(ty), Some(th)) =
                    (*attacker_x, *attacker_y, *target_x, *target_y, *target_heading)
                {
                    let ctx = position_context(ax, ay, tx, ty, th, false);
                    let fac = is_facing(tx, ty, th, ax, ay, *shield_def_angle);
                    let beh = is_behind_target(ax, ay, tx, ty, th);
                    (
                        behind.unwrap_or(beh),
                        front.unwrap_or(ctx.front),
                        facing.unwrap_or(fac),
                    )
                } else if let Some(deg) = *angle_deg {
                    let rad = deg.to_radians();
                    let ax = 100.0 * rad.cos();
                    let ay = 100.0 * rad.sin();
                    let ctx = position_context(ax, ay, 0.0, 0.0, 0, false);
                    let fac = is_facing(0.0, 0.0, 0, ax, ay, *shield_def_angle);
                    (
                        behind.unwrap_or(ctx.behind),
                        front.unwrap_or(ctx.front),
                        facing.unwrap_or(fac),
                    )
                } else {
                    let beh = behind.unwrap_or(false);
                    let fr = front.unwrap_or(!beh);
                    let fac = facing.unwrap_or(!beh);
                    (beh, fr, fac)
                };

            let attacker_dex_factor = base_stat_mod(STAT_DEX, (*attacker_dex).clamp(1, 99));
            let target_dex_factor = base_stat_mod(STAT_DEX, (*target_dex).clamp(1, 99));
            let eff_blow_rate_factor = blow_rate_factor.unwrap_or(*base_blow_chance / 1.1);

            let land_chance_pct = c4_blow_land_chance_with_mode(
                attacker_dex_factor,
                eff_blow_rate_factor,
                *blow_chance_param,
                *caster_blow_mult,
                *z_diff,
                resolved_behind,
                resolved_front,
                *require_behind,
            );
            let cond = if *require_behind {
                COND_BEHIND
            } else {
                COND_CRIT
            };
            let cold_land_chance_pct = blow_land_chance(
                cond,
                f64::from(*attacker_dex),
                *caster_blow_mult,
                resolved_behind,
                resolved_front,
            );
            let (shield_perfect_chance, shield_succeed_chance) =
                c4_blow_shield_chances(*shield_rate, target_dex_factor, resolved_facing, *is_bow);
            let shield_roll_result = match (*roll_block, *roll_perfect) {
                (Some(rb), Some(rp)) => Some(c4_blow_roll_shield(
                    *shield_rate,
                    target_dex_factor,
                    resolved_facing,
                    *is_bow,
                    rb,
                    rp,
                )),
                _ => None,
            };
            let raw_damage_unblocked = c4_blow_raw_damage(
                *p_atk,
                *power,
                *burst,
                *spread,
                *crit_damage,
                *positional_crit_mul,
                *positional_crit_add,
                *crit_add,
                *target_mod,
                *attribute_mod,
                *pvp_mod,
                0.0,
                *p_def,
                *target_is_player,
                *critical,
            );
            let raw_damage_shield_blocked = c4_blow_raw_damage(
                *p_atk,
                *power,
                *burst,
                *spread,
                *crit_damage,
                *positional_crit_mul,
                *positional_crit_add,
                *crit_add,
                *target_mod,
                *attribute_mod,
                *pvp_mod,
                *shield_p_def,
                *p_def,
                *target_is_player,
                *critical,
            );
            let blow_crit_chance_pct = c4_blow_crit_chance_pct(attacker_dex_factor, *crit_param);
            require_finite("land_chance_pct", land_chance_pct)?;
            require_finite("cold_land_chance_pct", cold_land_chance_pct)?;
            require_finite("shield_perfect_chance", shield_perfect_chance)?;
            require_finite("shield_succeed_chance", shield_succeed_chance)?;
            require_finite("raw_damage_unblocked", raw_damage_unblocked)?;
            require_finite("raw_damage_shield_blocked", raw_damage_shield_blocked)?;
            require_finite("blow_crit_chance_pct", blow_crit_chance_pct)?;

            Ok(serde_json::json!({
                "behind": resolved_behind,
                "front": resolved_front,
                "facing": resolved_facing,
                "attacker_dex_factor": attacker_dex_factor,
                "land_chance_pct": land_chance_pct,
                "cold_land_chance_pct": cold_land_chance_pct,
                "shield_perfect_chance": shield_perfect_chance,
                "shield_succeed_chance": shield_succeed_chance,
                "shield_roll_result": shield_roll_result,
                "raw_damage_unblocked": raw_damage_unblocked,
                "raw_damage_shield_blocked": raw_damage_shield_blocked,
                "blow_crit_chance_pct": blow_crit_chance_pct,
            }))
        }
        FormulaQuery::MultisellTax {
            base_price,
            amount,
            tax_rate_pct,
            apply_taxes,
            ingredient_item_id,
            strife,
            tax_limit_override,
        } => {
            let duty_free = !*apply_taxes;
            let taxable = is_taxable_ingredient(duty_free, *ingredient_item_id);
            let limit = tax_limit_override.unwrap_or_else(|| tax_limit_pct(*strife));
            let eff_tax = if taxable {
                effective_tax_pct(*tax_rate_pct, limit)
            } else {
                0
            };
            let unit_tax = if taxable {
                tax_quote(*base_price, *tax_rate_pct, limit)
            } else {
                0
            };
            let unit_display_price = if taxable {
                display_price_at_rate(*base_price, eff_tax)
            } else {
                *base_price
            };
            let subtotal = base_price.saturating_mul((*amount).max(0));
            let (total_tax, total_charge) = if taxable {
                match purchase_charge(subtotal, *tax_rate_pct, limit) {
                    Some(pc) => (pc.tax, Some(pc.charge)),
                    None => (tax_quote(subtotal, *tax_rate_pct, limit), None),
                }
            } else {
                (0, Some(subtotal))
            };
            Ok(serde_json::json!({
                "taxable": taxable,
                "tax_limit_pct": limit,
                "effective_tax_pct": eff_tax,
                "unit_tax": unit_tax,
                "unit_display_price": unit_display_price,
                "subtotal": subtotal,
                "total_tax": total_tax,
                "total_charge": total_charge,
            }))
        }
        FormulaQuery::PvpFlagDuration {
            mark_at_ms,
            now_ms,
            duration_ms,
            blink,
            target_karma,
        } => {
            let dur = duration_ms.unwrap_or(PVP_FLAG_MS);
            let expiry_ms = pvp_flag_expiry(*mark_at_ms, dur);
            let active = is_pvp_flag_active(*now_ms, expiry_ms);
            let (phase, _, _) = pvp_flag_phase(*now_ms, *mark_at_ms, dur, *blink);
            let flags = flags_attacker(*target_karma);
            Ok(serde_json::json!({
                "pvp_flag_ms": PVP_FLAG_MS,
                "pvp_flag_blink_ms": PVP_FLAG_BLINK_MS,
                "duration_ms": dur,
                "expiry_ms": expiry_ms,
                "active": active,
                "phase": phase,
                "flags_attacker": flags,
            }))
        }
        FormulaQuery::SkillEnchantProb {
            player_level,
            enchant_level,
            route,
            skill_id,
            route_id,
        } => {
            let parsed_from_name = match route.as_deref() {
                Some(raw) => Some(match raw.trim().to_ascii_lowercase().as_str() {
                    "power" | "time" | "chance" => SkillEnchantRoute::Power,
                    "cost" => SkillEnchantRoute::Cost,
                    other => {
                        return Err(format!(
                            "invalid skill_enchant_prob route '{other}' (expected power or cost)"
                        ));
                    }
                }),
                None => None,
            };
            let parsed_from_id = match route_id {
                Some(rid) => Some(SkillEnchantRoute::from_route_id(*rid).ok_or_else(|| {
                    format!("invalid skill_enchant_prob route_id '{rid}' (expected 1 or 2)")
                })?),
                None => None,
            };
            let parsed_route = match (parsed_from_name, parsed_from_id) {
                (Some(a), Some(b)) if a != b => {
                    return Err(format!(
                        "conflicting skill_enchant_prob route and route_id ({} vs {})",
                        a.route_id(),
                        b.route_id()
                    ));
                }
                (Some(a), _) => a,
                (None, Some(b)) => b,
                (None, None) => SkillEnchantRoute::Power,
            };
            let step_in_range = (1..=SKILL_ENCHANT_MAX_STEP).contains(enchant_level);
            let learn_tier_level = enchant_step_learn_level(*enchant_level);
            let wire_level =
                parsed_route.wire_level((*enchant_level).clamp(1, SKILL_ENCHANT_MAX_STEP));
            let scaling = enchant_scaling(wire_level);
            let (supported_route, raw_clamped_success_rate_pct, sp_cost, exp_cost) =
                if let Some(sid) = skill_id {
                    let route_ok = supports_enchant_route(*sid, parsed_route);
                    if let Some(entry) = skill_enchant_cost_entry(*sid, parsed_route, *enchant_level)
                    {
                        (
                            true,
                            entry.prob_for_level(*player_level),
                            entry.sp_cost,
                            entry.exp_cost,
                        )
                    } else {
                        (route_ok, 0, 0, 0)
                    }
                } else {
                    (
                        true,
                        skill_enchant_success_rate_pct(*enchant_level, *player_level),
                        skill_enchant_sp_cost(*enchant_level),
                        skill_enchant_exp_cost(*enchant_level),
                    )
                };
            let eligible_level = supported_route
                && *player_level >= MIN_SKILL_ENCHANT_PLAYER_LEVEL
                && step_in_range;
            let success_rate_pct = if eligible_level {
                raw_clamped_success_rate_pct
            } else {
                0
            };
            Ok(serde_json::json!({
                "skill_id": skill_id,
                "route_id": parsed_route.route_id(),
                "supported_route": supported_route,
                "player_level": player_level,
                "enchant_level": enchant_level,
                "eligible_level": eligible_level,
                "learn_tier_level": learn_tier_level,
                "success_rate_pct": success_rate_pct,
                "raw_clamped_success_rate_pct": raw_clamped_success_rate_pct,
                "sp_cost": sp_cost,
                "exp_cost": exp_cost,
                "requires_book_for_first_step": *enchant_level == 1,
                "book_item_id": SECRET_BOOK_OF_GIANTS_ITEM_ID,
                "wire_level": wire_level,
                "power_mul": scaling.power_mul,
                "mp_cost_mul": scaling.mp_cost_mul,
                "duration_mul": scaling.duration_mul,
                "land_rate_add_pct": scaling.land_rate_add_pct,
            }))
        }
        FormulaQuery::GeodataQuery {
            op,
            x,
            y,
            z,
            x1,
            y1,
            z1,
            x2,
            y2,
            z2,
        } => match op {
            GeodataOp::GetHeight => {
                let qx = x.or(*x1).ok_or("geodata_query get_height requires x")?;
                let qy = y.or(*y1).ok_or("geodata_query get_height requires y")?;
                let qz = z.or(*z1).ok_or("geodata_query get_height requires z")?;
                let (loaded, (rx, ry), height, walkable) = geo.get_height(qx, qy, qz);
                Ok(serde_json::json!({
                    "op": "get_height",
                    "region_loaded": loaded,
                    "region": [rx, ry],
                    "height": height,
                    "walkable": walkable,
                }))
            }
            GeodataOp::CanMove => {
                let ax = x1.ok_or("geodata_query can_move requires x1")?;
                let ay = y1.ok_or("geodata_query can_move requires y1")?;
                let az = z1.ok_or("geodata_query can_move requires z1")?;
                let bx = x2.ok_or("geodata_query can_move requires x2")?;
                let by = y2.ok_or("geodata_query can_move requires y2")?;
                let bz = z2.ok_or("geodata_query can_move requires z2")?;
                let (loaded, can_move, (sx, sy, sz)) = geo.can_move((ax, ay, az), (bx, by, bz));
                Ok(serde_json::json!({
                    "op": "can_move",
                    "region_loaded": loaded,
                    "can_move": can_move,
                    "stop_x": sx,
                    "stop_y": sy,
                    "stop_z": sz,
                }))
            }
            GeodataOp::CanSee => {
                let ax = x1.ok_or("geodata_query can_see requires x1")?;
                let ay = y1.ok_or("geodata_query can_see requires y1")?;
                let az = z1.ok_or("geodata_query can_see requires z1")?;
                let bx = x2.ok_or("geodata_query can_see requires x2")?;
                let by = y2.ok_or("geodata_query can_see requires y2")?;
                let bz = z2.ok_or("geodata_query can_see requires z2")?;
                let (loaded, can_see) = geo.can_see((ax, ay, az), (bx, by, bz));
                Ok(serde_json::json!({
                    "op": "can_see",
                    "region_loaded": loaded,
                    "can_see": can_see,
                }))
            }
        },
        FormulaQuery::BaseStatsAndCaps {
            level,
            str_stat,
            dex_stat,
            con_stat,
            int_stat,
            wit_stat,
            men_stat,
            weapon_p_atk,
            weapon_m_atk,
            armor_p_def,
            armor_m_def,
            weapon_crit,
            weapon_atk_spd,
            weapon_accur,
            armor_evasion,
            base_run_spd,
            base_hp,
            base_mp,
            base_cp,
            has_weapon,
            p_atk_mul,
            p_atk_add,
            m_atk_mul,
            m_atk_add,
            p_def_mul,
            p_def_add,
            m_def_mul,
            m_def_add,
            atk_spd_mul,
            cast_spd_mul,
            crit_mul,
            crit_add,
            run_spd_mul,
            run_spd_add,
            raw_atk_spd,
            raw_cast_spd,
            raw_crit_rate,
            raw_run_spd,
        } => {
            for (name, val) in [
                ("weapon_p_atk", *weapon_p_atk),
                ("weapon_m_atk", *weapon_m_atk),
                ("armor_p_def", *armor_p_def),
                ("armor_m_def", *armor_m_def),
                ("weapon_crit", *weapon_crit),
                ("weapon_atk_spd", *weapon_atk_spd),
                ("weapon_accur", *weapon_accur),
                ("armor_evasion", *armor_evasion),
                ("base_run_spd", *base_run_spd),
                ("base_hp", *base_hp),
                ("base_mp", *base_mp),
                ("base_cp", *base_cp),
                ("p_atk_mul", *p_atk_mul),
                ("p_atk_add", *p_atk_add),
                ("m_atk_mul", *m_atk_mul),
                ("m_atk_add", *m_atk_add),
                ("p_def_mul", *p_def_mul),
                ("p_def_add", *p_def_add),
                ("m_def_mul", *m_def_mul),
                ("m_def_add", *m_def_add),
                ("atk_spd_mul", *atk_spd_mul),
                ("cast_spd_mul", *cast_spd_mul),
                ("crit_mul", *crit_mul),
                ("crit_add", *crit_add),
                ("run_spd_mul", *run_spd_mul),
                ("run_spd_add", *run_spd_add),
            ] {
                require_finite(name, val)?;
            }

            let lv = f64::from((*level).max(1));
            let level_mod = calc_level_mod(lv);
            let mut cat = StatCatalog::new();
            cat.register_class(
                1,
                ClassVitals {
                    hp: vec![*base_hp],
                    mp: vec![*base_mp],
                    cp: vec![*base_cp],
                },
            );
            let delta_ids = [
                u16::try_from(STAT_PATK_MUL).unwrap_or(0),
                u16::try_from(STAT_PATK_ADD).unwrap_or(0),
                u16::try_from(STAT_MATK_MUL).unwrap_or(0),
                u16::try_from(STAT_MATK_ADD).unwrap_or(0),
                u16::try_from(STAT_PDEF_MUL).unwrap_or(0),
                u16::try_from(STAT_PDEF_ADD).unwrap_or(0),
                u16::try_from(STAT_MDEF_MUL).unwrap_or(0),
                u16::try_from(STAT_MDEF_ADD).unwrap_or(0),
                u16::try_from(STAT_PATK_SPD_MUL).unwrap_or(0),
                u16::try_from(STAT_CAST_SPD_MUL).unwrap_or(0),
                u16::try_from(STAT_CRIT_MUL).unwrap_or(0),
                u16::try_from(STAT_CRIT_ADD).unwrap_or(0),
                u16::try_from(STAT_RUNSPD_MUL).unwrap_or(0),
                u16::try_from(STAT_RUNSPD_ADD).unwrap_or(0),
            ];
            let delta_vals = [
                *p_atk_mul,
                *p_atk_add,
                *m_atk_mul,
                *m_atk_add,
                *p_def_mul,
                *p_def_add,
                *m_def_mul,
                *m_def_add,
                *atk_spd_mul,
                *cast_spd_mul,
                *crit_mul,
                *crit_add,
                *run_spd_mul,
                *run_spd_add,
            ];
            let blocks = [EffectBlockSlice {
                guard: RuleGuard::default(),
                delta_start: 0,
                delta_len: delta_ids.len(),
            }];
            let input = NumbersPassInput {
                class_id: 1,
                level: lv,
                has_weapon: *has_weapon,
                gear: GearSituation::cold(0, 0, 0, false, false, false),
                base_stats: [
                    f64::from(*str_stat),
                    f64::from(*dex_stat),
                    f64::from(*con_stat),
                    f64::from(*int_stat),
                    f64::from(*wit_stat),
                    f64::from(*men_stat),
                ],
                raw_combat: [
                    *weapon_p_atk,
                    *weapon_m_atk,
                    *armor_p_def,
                    *armor_m_def,
                    *weapon_atk_spd,
                    *weapon_accur,
                    *armor_evasion,
                    *weapon_crit,
                    0.0,
                    *base_run_spd,
                ],
                effect_blocks: &blocks,
                effect_delta_ids: &delta_ids,
                effect_delta_vals: &delta_vals,
                passive_ids: &[],
                passive_levels: &[],
            };
            let mut out = [0.0_f64; NUMBERS_PASS_OUT_LEN];
            cat.eval_numbers_pass(&input, &mut out)
                .map_err(|e| format!("eval_numbers_pass failed: {e}"))?;
            for (idx, &v) in out.iter().enumerate() {
                if !v.is_finite() {
                    return Err(format!("non-finite numbers_pass output[{idx}]"));
                }
            }
            let capped_atk_spd = clamp_patk_spd(raw_atk_spd.unwrap_or_else(|| f64_to_i32_clamped(out[13])));
            let capped_cast_spd = clamp_cast_spd(raw_cast_spd.unwrap_or_else(|| f64_to_i32_clamped(out[14])));
            let capped_crit_rate = clamp_crit_rate(raw_crit_rate.unwrap_or_else(|| f64_to_i32_clamped(out[11])));
            let capped_run_spd = clamp_run_spd(raw_run_spd.unwrap_or_else(|| f64_to_i32_clamped(out[19])));

            Ok(serde_json::json!({
                "level_mod": level_mod,
                "str_mod": base_stat_mod(STAT_STR, *str_stat),
                "con_mod": base_stat_mod(STAT_CON, *con_stat),
                "dex_mod": base_stat_mod(STAT_DEX, *dex_stat),
                "int_mod": base_stat_mod(STAT_INT, *int_stat),
                "wit_mod": base_stat_mod(STAT_WIT, *wit_stat),
                "men_mod": base_stat_mod(STAT_MEN, *men_stat),
                "str_bonus_pct": base_stat_bonus_pct(STAT_STR, *str_stat),
                "con_bonus_pct": base_stat_bonus_pct(STAT_CON, *con_stat),
                "dex_bonus_pct": base_stat_bonus_pct(STAT_DEX, *dex_stat),
                "int_bonus_pct": base_stat_bonus_pct(STAT_INT, *int_stat),
                "wit_bonus_pct": base_stat_bonus_pct(STAT_WIT, *wit_stat),
                "men_bonus_pct": base_stat_bonus_pct(STAT_MEN, *men_stat),
                "max_load": out[0],
                "max_cp": out[1],
                "max_hp": out[3],
                "max_mp": out[4],
                "p_atk": out[5],
                "m_atk": out[6],
                "p_def": out[7],
                "m_def": out[8],
                "accuracy": out[9],
                "evasion": out[10],
                "crit_rate": out[11],
                "m_crit_rate": out[12],
                "atk_spd": out[13],
                "cast_spd": out[14],
                "run_spd": out[19],
                "capped_atk_spd": capped_atk_spd,
                "capped_cast_spd": capped_cast_spd,
                "capped_crit_rate": capped_crit_rate,
                "capped_run_spd": capped_run_spd,
                "hard_caps": {
                    "atk_spd": MAX_PATK_SPD,
                    "cast_spd": MAX_CAST_SPD,
                    "crit_rate": MAX_CRIT_RATE,
                    "run_spd": MAX_RUN_SPD,
                },
            }))
        }
        FormulaQuery::PhysicalDamage {
            p_atk,
            p_atk_rnd,
            p_def,
            critical,
            soulshot,
            skill_power,
            crit_damage_mul,
            crit_damage_add,
            spread_roll,
            is_bow,
            shield_rate,
            shield_p_def,
            target_dex,
            facing,
            modifier,
            roll_block,
            roll_perfect,
        } => {
            for (name, val) in [
                ("p_atk", *p_atk),
                ("p_atk_rnd", *p_atk_rnd),
                ("p_def", *p_def),
                ("skill_power", *skill_power),
                ("crit_damage_mul", *crit_damage_mul),
                ("crit_damage_add", *crit_damage_add),
                ("spread_roll", *spread_roll),
                ("shield_rate", *shield_rate),
                ("shield_p_def", *shield_p_def),
                ("modifier", *modifier),
            ] {
                require_finite(name, val)?;
            }
            if let Some(rb) = *roll_block {
                require_finite("roll_block", rb)?;
            }
            if let Some(rp) = *roll_perfect {
                require_finite("roll_perfect", rp)?;
            }
            let dex_factor = base_stat_mod(STAT_DEX, (*target_dex).clamp(1, 99));
            let shield_block_rate_pct = shield_block_rate(*shield_rate, *target_dex, *facing, *is_bow);
            let (shield_perfect_frac, shield_normal_frac) =
                c4_shield_chances(*shield_rate, dex_factor, *facing, *is_bow);
            let shield_perfect_chance_pct = shield_perfect_frac * 100.0;
            let shield_normal_chance_pct = shield_normal_frac * 100.0;
            let shield_code = match (*roll_block, *roll_perfect) {
                (Some(rb), Some(rp)) => {
                    roll_shield_use(*shield_rate, *target_dex, *facing, *is_bow, rp, rb)
                }
                _ => 0,
            };
            let effective_p_def = if shield_code == SHIELD_DEFENSE_SUCCEED {
                *p_def + shield_p_def.max(0.0)
            } else {
                *p_def
            };
            let raw_damage = calc_melee_damage(
                *p_atk,
                *p_atk_rnd,
                effective_p_def,
                *critical,
                *soulshot,
                *skill_power,
                *crit_damage_mul,
                *crit_damage_add,
                *spread_roll,
            );
            let c4_raw_damage = c4_calc_melee_damage(
                *p_atk,
                *p_atk_rnd,
                effective_p_def,
                *critical,
                *soulshot,
                *skill_power,
                *crit_damage_mul,
                *crit_damage_add,
                *spread_roll,
            );
            require_finite("raw_damage", raw_damage)?;
            require_finite("c4_raw_damage", c4_raw_damage)?;
            let scaled = c4_raw_damage * modifier.max(0.0);
            require_finite("scaled_damage", scaled)?;
            let (final_damage, _, _) = if shield_code == SHIELD_DEFENSE_PERFECT_BLOCK {
                resolve_damage_edge_rounding(scaled, "perfectBlock")
            } else {
                resolve_damage_edge_rounding(scaled, "normal")
            };
            require_finite("final_damage", final_damage)?;

            Ok(serde_json::json!({
                "soulshot_mul": melee_p_atk_multiplier(*soulshot),
                "effective_p_def": effective_p_def,
                "raw_damage": raw_damage,
                "c4_raw_damage": c4_raw_damage,
                "final_damage": final_damage,
                "shield_block_rate_pct": shield_block_rate_pct,
                "shield_normal_chance_pct": shield_normal_chance_pct,
                "shield_perfect_chance_pct": shield_perfect_chance_pct,
                "shield_code": shield_code,
                "shield_outcome": shield_outcome_str(shield_code),
            }))
        }
        FormulaQuery::MagicDamage {
            m_atk,
            power,
            m_def,
            spiritshot,
            blessed_spiritshot,
            magic_critical,
            attacker_level,
            target_level,
            magic_level,
            level_depend,
            caster_wit,
            target_wit,
            m_crit_mul,
            m_crit_add,
            resist_state,
            roll1,
            roll2,
            crit_roll,
        } => {
            for (name, val) in [
                ("m_atk", *m_atk),
                ("power", *power),
                ("m_def", *m_def),
                ("attacker_level", *attacker_level),
                ("target_level", *target_level),
                ("magic_level", *magic_level),
                ("level_depend", *level_depend),
                ("m_crit_mul", *m_crit_mul),
                ("m_crit_add", *m_crit_add),
                ("roll1", *roll1),
                ("roll2", *roll2),
            ] {
                require_finite(name, val)?;
            }
            if let Some(cr) = *crit_roll {
                require_finite("crit_roll", cr)?;
            }
            let shot_mul = magic_m_atk_multiplier(*spiritshot, *blessed_spiritshot);
            let raw_damage = calc_magic_damage(
                *m_atk,
                *power,
                *m_def,
                *spiritshot,
                *blessed_spiritshot,
                *magic_critical,
            );
            let boosted_m_atk = m_atk.max(0.0) * shot_mul;
            let c4_raw_base = c4_magic_raw_damage(boosted_m_atk, *power, *m_def);
            let caster_wit_factor = base_stat_mod(STAT_WIT, (*caster_wit).clamp(1, 99));
            let target_wit_factor = base_stat_mod(STAT_WIT, (*target_wit).clamp(1, 99));
            let magic_crit_rate_pct =
                c4_magic_crit_rate_pct(caster_wit_factor, *m_crit_mul, *m_crit_add);
            let magic_crit_permille = magic_critical_rate(
                *m_crit_mul,
                *m_crit_add * 10.0,
                (*caster_wit).clamp(1, 99),
                true,
            );
            let eff_magic_lv = if *magic_level > 0.0 {
                *magic_level
            } else {
                *attacker_level
            };
            let magic_success_rate_pct = calc_magic_success_rate(
                *attacker_level,
                *target_level,
                *magic_level,
                *level_depend,
            );
            let resist_code = magic_resist_outcome(
                *attacker_level,
                *target_level,
                *magic_level,
                *level_depend,
                *roll1,
                *roll2,
            );
            let c4_outcome_code = c4_magic_outcome(
                *target_level,
                eff_magic_lv,
                target_wit_factor,
                caster_wit_factor,
                *resist_state,
                *roll1,
                *roll2,
            );
            let c4_outcome_damage =
                c4_magic_outcome_damage(c4_raw_base, c4_outcome_code, *magic_critical);
            let (crit_roll_triggered, crit_and_damage) = match *crit_roll {
                Some(cr) => {
                    let (_, crit, dmg) = magic_crit_and_damage(
                        caster_wit_factor,
                        *m_crit_mul,
                        *m_crit_add,
                        boosted_m_atk,
                        *power,
                        *m_def,
                        cr,
                    );
                    require_finite("crit_and_damage", dmg)?;
                    (Some(crit), Some(dmg))
                }
                None => (None, None),
            };
            require_finite("raw_damage", raw_damage)?;
            require_finite("c4_raw_base", c4_raw_base)?;
            require_finite("magic_crit_rate_pct", magic_crit_rate_pct)?;
            require_finite("magic_crit_permille", magic_crit_permille)?;
            require_finite("magic_success_rate_pct", magic_success_rate_pct)?;

            Ok(serde_json::json!({
                "shot_mul": shot_mul,
                "raw_damage": raw_damage,
                "c4_raw_damage": c4_raw_base,
                "magic_crit_rate_pct": magic_crit_rate_pct,
                "magic_crit_permille": magic_crit_permille,
                "magic_success_rate_pct": magic_success_rate_pct,
                "magic_resist_code": resist_code,
                "magic_resist_outcome": magic_outcome_str(resist_code),
                "c4_magic_outcome_code": c4_outcome_code,
                "c4_magic_outcome": magic_outcome_str(c4_outcome_code),
                "c4_outcome_damage": c4_outcome_damage,
                "crit_roll_triggered": crit_roll_triggered,
                "crit_and_damage": crit_and_damage,
            }))
        }
        FormulaQuery::HitMissEvasion {
            accuracy,
            evasion,
            behind,
            front,
            night,
            z_diff,
            shield_rate,
            target_dex,
            facing,
            is_bow,
            hit_roll,
            roll_block,
            roll_perfect,
        } => {
            for (name, val) in [
                ("accuracy", *accuracy),
                ("evasion", *evasion),
                ("z_diff", *z_diff),
                ("shield_rate", *shield_rate),
            ] {
                require_finite(name, val)?;
            }
            if let Some(hr) = *hit_roll {
                require_finite("hit_roll", hr)?;
            }
            if let Some(rb) = *roll_block {
                require_finite("roll_block", rb)?;
            }
            if let Some(rp) = *roll_perfect {
                require_finite("roll_perfect", rp)?;
            }
            let ctx = PositionContext {
                behind: *behind,
                front: *front,
                night: *night,
            };
            let chance = hit_chance(*accuracy, *evasion, ctx, *z_diff);
            let cold_chance = cold_hit_chance(*accuracy, *evasion);
            let dex_factor = base_stat_mod(STAT_DEX, (*target_dex).clamp(1, 99));
            let shield_block_rate_pct = shield_block_rate(*shield_rate, *target_dex, *facing, *is_bow);
            let (shield_perfect_frac, shield_normal_frac) =
                c4_shield_chances(*shield_rate, dex_factor, *facing, *is_bow);
            let shield_perfect_chance_pct = shield_perfect_frac * 100.0;
            let shield_normal_chance_pct = shield_normal_frac * 100.0;
            let shield_code = match (*roll_block, *roll_perfect) {
                (Some(rb), Some(rp)) => {
                    Some(roll_shield_use(*shield_rate, *target_dex, *facing, *is_bow, rp, rb))
                }
                _ => None,
            };
            require_finite("hit_chance", chance)?;
            require_finite("cold_hit_chance", cold_chance)?;

            Ok(serde_json::json!({
                "hit_chance": chance,
                "hit_chance_pct": chance * 100.0,
                "cold_hit_chance": cold_chance,
                "hit_landed": hit_roll.map(|r| chance >= r),
                "shield_block_rate_pct": shield_block_rate_pct,
                "shield_normal_chance_pct": shield_normal_chance_pct,
                "shield_perfect_chance_pct": shield_perfect_chance_pct,
                "shield_code": shield_code,
                "shield_outcome": shield_code.map(shield_outcome_str),
            }))
        }
        FormulaQuery::BlowAndPhysSkill {
            p_atk,
            p_atk_rnd,
            p_def,
            power,
            soulshot,
            crit_damage_mul,
            crit_damage_add,
            spread_roll,
            base_crit_rate,
            str_stat,
            dex_stat,
            weapon_crit,
            crit_roll,
            base_blow_chance,
            behind,
            front,
            require_behind,
            z_diff,
            caster_blow_mult,
            blow_chance_param,
            overhit_enabled,
            overhit_damage,
            target_hp_before_hit,
            target_max_hp,
            base_exp,
        } => {
            for (name, val) in [
                ("p_atk", *p_atk),
                ("p_atk_rnd", *p_atk_rnd),
                ("p_def", *p_def),
                ("power", *power),
                ("crit_damage_mul", *crit_damage_mul),
                ("crit_damage_add", *crit_damage_add),
                ("spread_roll", *spread_roll),
                ("base_crit_rate", *base_crit_rate),
                ("str_stat", *str_stat),
                ("weapon_crit", *weapon_crit),
                ("base_blow_chance", *base_blow_chance),
                ("z_diff", *z_diff),
                ("caster_blow_mult", *caster_blow_mult),
                ("blow_chance_param", *blow_chance_param),
                ("overhit_damage", *overhit_damage),
                ("target_hp_before_hit", *target_hp_before_hit),
                ("target_max_hp", *target_max_hp),
                ("base_exp", *base_exp),
            ] {
                require_finite(name, val)?;
            }
            if let Some(cr) = *crit_roll {
                require_finite("crit_roll", cr)?;
            }
            let phys_skill_crit_rate_permille = physical_skill_crit_rate(*base_crit_rate, *str_stat);
            let phys_skill_crit_rolled =
                crit_roll.map(|r| roll_physical_skill_crit(*base_crit_rate, *str_stat, r));
            let is_crit = phys_skill_crit_rolled.unwrap_or(false);
            let phys_skill_raw_damage = calc_melee_damage(
                *p_atk,
                *p_atk_rnd,
                *p_def,
                is_crit,
                *soulshot,
                *power,
                *crit_damage_mul,
                *crit_damage_add,
                *spread_roll,
            );
            let phys_skill_c4_raw_damage = c4_calc_melee_damage(
                *p_atk,
                *p_atk_rnd,
                *p_def,
                is_crit,
                *soulshot,
                *power,
                *crit_damage_mul,
                *crit_damage_add,
                *spread_roll,
            );
            let dex_weapon_crit = calc_critical((*dex_stat).clamp(1, 99), *weapon_crit);
            let dex_factor = base_stat_mod(STAT_DEX, (*dex_stat).clamp(1, 99));
            let blow_land_chance_pct = c4_blow_land_chance_with_mode(
                dex_factor,
                *base_blow_chance / 1.1,
                *blow_chance_param,
                *caster_blow_mult,
                *z_diff,
                *behind,
                *front,
                *require_behind,
            );
            let blow_raw_damage = calc_blow_damage(
                *p_atk,
                *p_atk_rnd,
                *p_def,
                *power,
                *soulshot,
                *crit_damage_mul,
                *crit_damage_add,
                *spread_roll,
            );
            let c4_blow_raw_dmg = c4_blow_raw_damage(
                *p_atk,
                *power,
                melee_p_atk_multiplier(*soulshot),
                1.0 + (2.0 * spread_roll.clamp(0.0, 1.0) - 1.0) * (p_atk_rnd.max(0.0) / 100.0),
                *crit_damage_mul,
                1.0,
                0.0,
                *crit_damage_add,
                1.0,
                1.0,
                1.0,
                0.0,
                *p_def,
                false,
                false,
            );
            let blow_crit_chance_pct = c4_blow_crit_chance_pct(dex_factor, *base_crit_rate);
            let oh_input = capture_overhit(
                *overhit_enabled,
                *overhit_damage,
                *target_hp_before_hit,
                *target_max_hp,
            );
            let oh = resolve_overhit(oh_input, *base_exp);
            let c4_oh = c4_resolve_overhit(oh_input, *base_exp);
            for (name, val) in [
                ("phys_skill_raw_damage", phys_skill_raw_damage),
                ("phys_skill_c4_raw_damage", phys_skill_c4_raw_damage),
                ("phys_skill_crit_rate_permille", phys_skill_crit_rate_permille),
                ("dex_weapon_crit", dex_weapon_crit),
                ("blow_land_chance_pct", blow_land_chance_pct),
                ("blow_raw_damage", blow_raw_damage),
                ("c4_blow_raw_damage", c4_blow_raw_dmg),
                ("blow_crit_chance_pct", blow_crit_chance_pct),
                ("overhit_bonus_exp", oh.bonus_exp),
                ("c4_overhit_bonus_exp", c4_oh.bonus_exp),
            ] {
                require_finite(name, val)?;
            }

            Ok(serde_json::json!({
                "phys_skill_raw_damage": phys_skill_raw_damage,
                "phys_skill_c4_raw_damage": phys_skill_c4_raw_damage,
                "phys_skill_crit_rate_permille": phys_skill_crit_rate_permille,
                "phys_skill_crit_rolled": phys_skill_crit_rolled,
                "dex_weapon_crit": dex_weapon_crit,
                "blow_land_chance_pct": blow_land_chance_pct,
                "blow_raw_damage": blow_raw_damage,
                "c4_blow_raw_damage": c4_blow_raw_dmg,
                "blow_crit_chance_pct": blow_crit_chance_pct,
                "overhit_eligible": oh.eligible,
                "overhit_bonus_ratio": oh.bonus_ratio,
                "overhit_bonus_exp": oh.bonus_exp,
                "overhit_total_exp": oh.adjusted_exp,
                "c4_overhit_bonus_exp": c4_oh.bonus_exp,
                "c4_overhit_total_exp": c4_oh.adjusted_exp,
            }))
        }
        FormulaQuery::DispelCancel {
            mode,
            skill_level,
            base_prob_pct,
            caster_magic_level,
            max_cancelled,
            cancel_vuln_mul,
            landed,
            bane_family,
            negate_stats,
            negate_power,
            effects,
            rolls,
        } => {
            require_finite("base_prob_pct", *base_prob_pct)?;
            require_finite("cancel_vuln_mul", *cancel_vuln_mul)?;
            for (idx, &r) in rolls.iter().enumerate() {
                if !r.is_finite() {
                    return Err(format!("non-finite float value for 'rolls[{idx}]'"));
                }
            }
            for (idx, e) in effects.iter().enumerate() {
                if !e.remaining_sec.is_finite() {
                    return Err(format!("non-finite float value for 'effects[{idx}].remaining_sec'"));
                }
            }
            let mode_lower = mode.trim().to_ascii_lowercase();
            let entries: Vec<CleanEffectEntry<'_>> = effects
                .iter()
                .map(|e| CleanEffectEntry {
                    key: e.key.as_str(),
                    category: e.category.as_str(),
                    stack_family: e.stack_family.as_deref(),
                    kind_type: e.kind_type.as_str(),
                    level: e.level,
                    magic_level: e.magic_level,
                    dispellable: e.dispellable,
                    debuff: e.debuff,
                })
                .collect();
            let per_effect_chances_pct: Vec<f64> = effects
                .iter()
                .map(|e| {
                    c4_dispel_effect_chance(
                        i64::from(*caster_magic_level),
                        e.magic_level,
                        *base_prob_pct,
                        e.remaining_sec,
                    )
                })
                .collect();
            let sel = match mode_lower.as_str() {
                "cancel" | "dispel_by_category" | "dispel_all" => {
                    select_cancel_effects_with_vuln(
                        &entries,
                        *max_cancelled,
                        rolls,
                        *landed,
                        *base_prob_pct,
                        *cancel_vuln_mul,
                    )
                }
                "bane" | "dispel_by_slot" | "dispel_by_slot_prob" => {
                    let r = rolls.first().copied().unwrap_or(0.0);
                    select_bane_effects(&entries, bane_family.as_str(), *skill_level, r)
                }
                "negate" => {
                    let stat_refs: Vec<&str> = negate_stats.iter().map(String::as_str).collect();
                    select_negate_effects(&entries, &stat_refs, *negate_power, *landed)
                }
                other => {
                    return Err(format!(
                        "invalid dispel_cancel mode '{other}' (expected cancel, dispel_by_category, dispel_all, bane, dispel_by_slot, dispel_by_slot_prob, or negate)"
                    ));
                }
            };
            let removed_keys: Vec<String> = sel.removed.iter().map(|s| (*s).to_string()).collect();
            let kept_keys: Vec<String> = sel.kept.iter().map(|s| (*s).to_string()).collect();

            Ok(serde_json::json!({
                "mode": mode_lower,
                "cancel_rate_pct": cancel_rate(*skill_level),
                "bane_rate_pct": bane_rate(*skill_level),
                "per_effect_chances_pct": per_effect_chances_pct,
                "removed_keys": removed_keys,
                "kept_keys": kept_keys,
                "removed_count": sel.removed.len(),
                "attempts_count": sel.attempts.len(),
            }))
        }
        FormulaQuery::RegenHpMpCp {
            rev_hp,
            rev_mp,
            level,
            con,
            men,
            reg_hp_mul,
            reg_hp_add,
            reg_mp_mul,
            reg_mp_add,
            reg_cp_mul,
            posture,
            clan_hall_hp_level,
            clan_hall_mp_level,
            castle_hp_level,
            castle_mp_level,
            weight_load,
            weight_max_load,
        } => {
            for (name, val) in [
                ("rev_hp", *rev_hp),
                ("rev_mp", *rev_mp),
                ("level", *level),
                ("con", *con),
                ("men", *men),
                ("reg_hp_mul", *reg_hp_mul),
                ("reg_hp_add", *reg_hp_add),
                ("reg_mp_mul", *reg_mp_mul),
                ("reg_mp_add", *reg_mp_add),
                ("reg_cp_mul", *reg_cp_mul),
            ] {
                require_finite(name, val)?;
            }
            if let Some(wl) = *weight_load {
                require_finite("weight_load", wl)?;
            }
            if let Some(wm) = *weight_max_load {
                require_finite("weight_max_load", wm)?;
            }
            let (seated, moving, walking) = match posture.trim().to_ascii_lowercase().as_str() {
                "sit" | "seated" => (true, false, false),
                "stand" | "standing" => (false, false, false),
                "walk" | "walking" => (false, true, true),
                "run" | "running" | "moving" => (false, true, false),
                other => {
                    return Err(format!(
                        "invalid posture '{other}' (expected sit, stand, walk, or run)"
                    ));
                }
            };
            let posture_mul = regen_posture_multiplier(seated, moving, walking);
            let (_, ch_hp_mul, _) = evaluate_clan_hall_regen("hp", *clan_hall_hp_level);
            let (_, ch_mp_mul, _) = evaluate_clan_hall_regen("mp", *clan_hall_mp_level);
            let (_, castle_hp_mul, _) = evaluate_castle_regen("hp", *castle_hp_level);
            let (_, castle_mp_mul, _) = evaluate_castle_regen("mp", *castle_mp_level);
            let weight_regen_pct = match (*weight_load, *weight_max_load) {
                (Some(l), Some(m)) => canonical_weight_penalty_effects_with_bonus(l, m, 0.0).2,
                (None, None) => 100,
                _ => {
                    return Err(
                        "regen_hp_mp_cp requires both weight_load and weight_max_load together"
                            .to_string(),
                    );
                }
            };
            let weight_mul = f64::from(weight_regen_pct) / 100.0;
            let eff_hp_mul = *reg_hp_mul * ch_hp_mul * castle_hp_mul * weight_mul;
            let eff_mp_mul = *reg_mp_mul * ch_mp_mul * castle_mp_mul * weight_mul;
            let eff_cp_mul = *reg_cp_mul * weight_mul;
            let (base_hp_tick, base_mp_tick, base_cp_tick) = player_regen_tick_amounts(
                *rev_hp,
                *rev_mp,
                *level,
                *con,
                *men,
                eff_hp_mul,
                *reg_hp_add,
                eff_mp_mul,
                *reg_mp_add,
                eff_cp_mul,
            );
            let hp_tick = base_hp_tick * posture_mul;
            let mp_tick = base_mp_tick * posture_mul;
            let cp_tick = base_cp_tick * posture_mul;
            for (name, val) in [
                ("base_hp_tick", base_hp_tick),
                ("base_mp_tick", base_mp_tick),
                ("base_cp_tick", base_cp_tick),
                ("hp_tick", hp_tick),
                ("mp_tick", mp_tick),
                ("cp_tick", cp_tick),
            ] {
                require_finite(name, val)?;
            }

            Ok(serde_json::json!({
                "tick_seconds": REGEN_TICK_SECONDS,
                "posture_multiplier": posture_mul,
                "ch_hp_mul": ch_hp_mul,
                "ch_mp_mul": ch_mp_mul,
                "castle_hp_mul": castle_hp_mul,
                "castle_mp_mul": castle_mp_mul,
                "weight_regen_pct": weight_regen_pct,
                "base_hp_tick": base_hp_tick,
                "base_mp_tick": base_mp_tick,
                "base_cp_tick": base_cp_tick,
                "hp_tick": hp_tick,
                "mp_tick": mp_tick,
                "cp_tick": cp_tick,
            }))
        }
        FormulaQuery::PartyExpSpSplit {
            base_exp,
            base_sp,
            mob_level,
            party_exprate,
            members,
            killer_index,
            overhit_enabled,
            overhit_damage,
            target_hp_before_hit,
            target_max_hp,
        } => {
            for (name, val) in [
                ("base_exp", *base_exp),
                ("base_sp", *base_sp),
                ("mob_level", *mob_level),
                ("party_exprate", *party_exprate),
                ("overhit_damage", *overhit_damage),
                ("target_hp_before_hit", *target_hp_before_hit),
                ("target_max_hp", *target_max_hp),
            ] {
                require_finite(name, val)?;
            }
            if members.is_empty() {
                return Err("party_exp_sp_split requires at least one member".to_string());
            }
            if *killer_index >= members.len() {
                return Err(format!(
                    "killer_index {} out of bounds for {} members",
                    killer_index,
                    members.len()
                ));
            }
            for (idx, m) in members.iter().enumerate() {
                for (field, v) in [
                    ("level", m.level),
                    ("dx", m.dx),
                    ("dy", m.dy),
                    ("dz", m.dz),
                ] {
                    if !v.is_finite() {
                        return Err(format!("non-finite float value for 'members[{idx}].{field}'"));
                    }
                }
            }
            let candidates: Vec<KillRewardCandidate> = members
                .iter()
                .map(|m| KillRewardCandidate {
                    level: i64::from(f64_to_i32_clamped(m.level)),
                    alive: m.alive,
                    in_world: m.in_world,
                    dx: m.dx,
                    dy: m.dy,
                    dz: m.dz,
                })
                .collect();
            let killer_cand = candidates[*killer_index];
            let (eligible, killer_eligible, eligible_indices, reward_level_opt) =
                evaluate_kill_reward_eligibility(true, killer_cand, &candidates);
            let eligible_levels: Vec<f64> = eligible_indices
                .iter()
                .map(|&idx| members[idx].level)
                .collect();
            let valid_sub_indices = valid_member_indexes(&eligible_levels);
            let valid_member_indices: Vec<usize> = valid_sub_indices
                .iter()
                .map(|&sub| eligible_indices[sub])
                .collect();
            let party_bonus_multiplier = if eligible_levels.is_empty() {
                0.0
            } else {
                party_bonus_for_levels(&eligible_levels, *party_exprate)
            };
            let reward_level = reward_level_opt.map_or(*mob_level, |l| l as f64);
            let (scaled_exp, scaled_sp) =
                mob_experience_rewards(*base_exp, *base_sp, reward_level, *mob_level);
            let oh_input = capture_overhit(
                *overhit_enabled,
                *overhit_damage,
                *target_hp_before_hit,
                *target_max_hp,
            );
            let oh = c4_resolve_overhit(oh_input, scaled_exp);
            let shares = if eligible && !eligible_levels.is_empty() {
                shares_for_levels_with_rate_and_rolls(
                    &eligible_levels,
                    oh.adjusted_exp,
                    scaled_sp,
                    *party_exprate,
                    &[],
                    &[],
                )
            } else {
                Vec::new()
            };
            let mut share_by_orig: std::collections::HashMap<usize, (i64, i64)> =
                std::collections::HashMap::new();
            for (pos, s) in shares.iter().enumerate() {
                if let Some(&orig_idx) = eligible_indices.get(pos) {
                    share_by_orig.insert(orig_idx, (s.exp, s.sp));
                }
            }
            let member_shares: Vec<Value> = members
                .iter()
                .enumerate()
                .map(|(idx, m)| {
                    let in_range = is_within_party_reward_radius(m.dx, m.dy, m.dz);
                    let (exp, sp) = share_by_orig.get(&idx).copied().unwrap_or((0, 0));
                    serde_json::json!({
                        "index": idx,
                        "level": m.level,
                        "in_range": in_range,
                        "eligible": eligible_indices.contains(&idx),
                        "exp": exp,
                        "sp": sp,
                    })
                })
                .collect();
            require_finite("scaled_exp", scaled_exp)?;
            require_finite("scaled_sp", scaled_sp)?;
            require_finite("overhit_bonus_exp", oh.bonus_exp)?;

            Ok(serde_json::json!({
                "party_reward_radius": PARTY_REWARD_RADIUS,
                "eligible": eligible,
                "killer_eligible": killer_eligible,
                "eligible_member_indices": eligible_indices,
                "valid_member_indices": valid_member_indices,
                "party_bonus_multiplier": party_bonus_multiplier,
                "reward_level": reward_level_opt,
                "scaled_exp": scaled_exp,
                "scaled_sp": scaled_sp,
                "overhit_eligible": oh.eligible,
                "overhit_bonus_exp": oh.bonus_exp,
                "adjusted_exp": oh.adjusted_exp,
                "member_shares": member_shares,
            }))
        }
        FormulaQuery::KarmaAndPk {
            actor_pk,
            actor_level,
            victim_level,
            current_karma,
            exp_gained,
            exp_lost_on_death,
            pvp_zone,
        } => {
            let pk_kill_karma_gain = pk_kill_karma(*actor_pk, *actor_level, *victim_level);
            let karma_after_pk = (*current_karma).max(0).saturating_add(pk_kill_karma_gain);
            let karma_wash_for_exp = karma_wash_for_experience(*exp_gained, *actor_level);
            let c4_karma_wash_for_exp = c4_karma_wash_for_experience(*exp_gained, *actor_level);
            let karma_lost_for_exp =
                karma_lost_for_experience(*current_karma, *exp_gained, *actor_level);
            let karma_after_exp = (*current_karma).max(0).saturating_sub(karma_lost_for_exp);
            let death_wash =
                death_karma_wash(*current_karma, *exp_lost_on_death, *actor_level, *pvp_zone);

            Ok(serde_json::json!({
                "pk_kill_karma_gain": pk_kill_karma_gain,
                "karma_after_pk": karma_after_pk,
                "karma_wash_for_exp": karma_wash_for_exp,
                "c4_karma_wash_for_exp": c4_karma_wash_for_exp,
                "karma_lost_for_exp": karma_lost_for_exp,
                "karma_after_exp": karma_after_exp,
                "death_karma_wash": death_wash,
                "xp_divider": KARMA_XP_DIVIDER,
                "min_karma": PK_KILL_MIN_KARMA,
                "max_karma": PK_KILL_MAX_KARMA,
            }))
        }
        FormulaQuery::EnchantWeaponArmor {
            is_weapon,
            item_id,
            item_kind,
            slot,
            grade,
            enchant_level,
            base_p_atk,
            base_m_atk,
            base_crystals,
            scroll_type,
            scroll_id,
        } => {
            require_finite("base_p_atk", *base_p_atk)?;
            require_finite("base_m_atk", *base_m_atk)?;
            let grade_id = parse_grade_id(grade)?;
            let eff_item_kind = item_kind
                .as_deref()
                .unwrap_or(if *is_weapon { "Weapon.Sword" } else { "Armor.Heavy" });
            let kind_id = parse_weapon_kind_id(eff_item_kind);
            let parsed_scroll_type = parse_scroll_type(scroll_type)?;
            let cfg = EnchantConfig::default();
            let category = enchant_category(eff_item_kind);
            match (*is_weapon, category) {
                (true, Some(EnchantCategory::Weapon)) => {}
                (true, _) => {
                    return Err(format!(
                        "contradictory enchant_weapon_armor input: is_weapon=true but item_kind '{eff_item_kind}' is not a weapon"
                    ));
                }
                (false, Some(EnchantCategory::Armor | EnchantCategory::Accessory)) => {}
                (false, _) => {
                    return Err(format!(
                        "contradictory enchant_weapon_armor input: is_weapon=false but item_kind '{eff_item_kind}' is not armor/accessory"
                    ));
                }
            }
            let cat_str = category.map(|c| c.as_str());
            let magic_wpn = *is_weapon && is_magic_weapon(*item_id, kind_id, *base_p_atk, *base_m_atk);
            let ench_class = weapon_enchant_class(*item_id, kind_id, *slot, *base_p_atk, *base_m_atk);
            let p_atk_bonus = if *is_weapon {
                enchant_stat_bonus(
                    true,
                    true,
                    *item_id,
                    kind_id,
                    *slot,
                    grade_id,
                    *enchant_level,
                    *base_p_atk,
                    *base_m_atk,
                )
            } else {
                0
            };
            let m_atk_bonus = if *is_weapon {
                enchant_stat_bonus(
                    true,
                    false,
                    *item_id,
                    kind_id,
                    *slot,
                    grade_id,
                    *enchant_level,
                    *base_p_atk,
                    *base_m_atk,
                )
            } else {
                0
            };
            let p_def_bonus = if *is_weapon {
                0
            } else {
                armor_enchant_def_bonus(*enchant_level)
            };
            let direct_weapon_patk_bonus = if *is_weapon {
                weapon_enchant_patk_bonus(grade_id, ench_class, *enchant_level)
            } else {
                0
            };
            let direct_weapon_matk_bonus = if *is_weapon {
                weapon_enchant_matk_bonus(grade_id, *enchant_level)
            } else {
                0
            };
            let is_safe_next_step = is_safe_enchant(
                cat_str,
                i32::try_from(*slot).unwrap_or(0),
                *enchant_level,
                cfg.safe_max,
                cfg.safe_max_full,
            );
            let is_full_body = category == Some(EnchantCategory::Armor) && *slot == 15;
            let success_chance_pct = category.map(|cat| {
                enchant_chance(
                    cat,
                    parsed_scroll_type,
                    magic_wpn,
                    grade_id,
                    is_full_body,
                    *enchant_level,
                    &cfg,
                )
            });
            let default_weapon_chance_pct = default_weapon_enchant_chance_pct(magic_wpn);
            let grade_upper = grade.trim().to_ascii_uppercase();
            let crystal_id = crystal_id_for_grade(&grade_upper);
            let total_crystals = crystal_count(
                i32::try_from(*base_crystals).unwrap_or(i32::MAX),
                &grade_upper,
                *is_weapon,
                *enchant_level,
            );
            let break_yield = break_crystal_yield(
                *base_crystals,
                &grade_upper,
                *is_weapon,
                is_full_body,
                *enchant_level,
            );
            let scroll_resolved = scroll_id.and_then(resolve_enchant_scroll).map(|spec| {
                serde_json::json!({
                    "grade": spec.grade,
                    "target": spec.target.as_str(),
                    "scroll_type": match spec.scroll_type {
                        EnchantScrollType::Normal => "normal",
                        EnchantScrollType::Blessed => "blessed",
                        EnchantScrollType::Crystal => "crystal",
                    },
                })
            });

            Ok(serde_json::json!({
                "category": cat_str,
                "is_magic_weapon": magic_wpn,
                "enchant_class": ench_class,
                "safe_max": cfg.safe_max,
                "safe_max_full": cfg.safe_max_full,
                "is_safe_next_step": is_safe_next_step,
                "p_atk_bonus": p_atk_bonus,
                "m_atk_bonus": m_atk_bonus,
                "p_def_bonus": p_def_bonus,
                "direct_weapon_patk_bonus": direct_weapon_patk_bonus,
                "direct_weapon_matk_bonus": direct_weapon_matk_bonus,
                "success_chance_pct": success_chance_pct,
                "default_weapon_chance_pct": default_weapon_chance_pct,
                "crystal_id": crystal_id,
                "total_crystal_count": total_crystals,
                "break_crystal_yield": break_yield,
                "scroll_resolved": scroll_resolved,
            }))
        }
        FormulaQuery::WeightAndGradePenalty {
            load,
            max_load,
            equipped_grade,
            expertise_level,
        } => {
            require_finite("load", *load)?;
            require_finite("max_load", *max_load)?;
            let _ = parse_grade_id(equipped_grade)?;
            let canonical_grade = canonical_weight_penalty_grade_f64(*load, *max_load);
            let legacy_grade = u32::from(canonical_grade);
            let legacy_grade_u8 = canonical_grade;
            let (
                eff_grade,
                canonical_run_spd_pct,
                canonical_regen_pct,
                canonical_blocks_combat,
                canonical_blocks_move,
            ) = canonical_weight_penalty_effects_with_bonus(*load, *max_load, 0.0);
            let equipped_rank = grade_rank_index(equipped_grade);
            let grade_penalty_level = expertise_penalty_level(equipped_grade, *expertise_level);
            let grade_penalty_mul = grade_penalty_multiplier(grade_penalty_level);

            Ok(serde_json::json!({
                "weight_grade": canonical_grade,
                "canonical_weight_grade": eff_grade,
                "canonical_run_spd_pct": canonical_run_spd_pct,
                "canonical_regen_pct": canonical_regen_pct,
                "canonical_blocks_combat": canonical_blocks_combat,
                "canonical_blocks_move": canonical_blocks_move,
                "verified_weight_grade": legacy_grade,
                "verified_run_spd_pct": weight_penalty_run_spd_pct(legacy_grade_u8),
                "verified_regen_pct": weight_penalty_regen_pct(legacy_grade_u8),
                "verified_blocks_combat": weight_penalty_blocks_combat(legacy_grade_u8),
                "verified_blocks_move": weight_penalty_blocks_move(legacy_grade_u8),
                "equipped_grade_rank": equipped_rank,
                "expertise_level": *expertise_level,
                "grade_penalty_level": grade_penalty_level,
                "grade_penalty_active": grade_penalty_level > 0,
                "grade_penalty_multiplier": grade_penalty_mul,
            }))
        }
    }
}

/// Evaluates a parsed [`EvalFormulasRequest`] against production Rust functions using `geo`.
pub fn eval_formulas_request(
    req: &EvalFormulasRequest,
    geo: &mut GeodataCache,
) -> Result<EvalFormulasResponse, String> {
    let mut results = Vec::with_capacity(req.queries.len());
    for (idx, q) in req.queries.iter().enumerate() {
        let output = eval_single_query(&q.payload, geo).map_err(|err| {
            let label = q.id.as_deref().unwrap_or("#");
            format!("query[{idx}] ({label}, {}): {err}", q.payload.kind_str())
        })?;
        results.push(EvalQueryResult {
            id: q.id.clone(),
            kind: q.payload.kind_str(),
            ok: true,
            output,
        });
    }
    Ok(EvalFormulasResponse {
        schema_version: EVAL_FORMULAS_SCHEMA_VERSION,
        results,
    })
}

/// Parses JSON input and evaluates all queries in one pass with shared geodata caching.
pub fn eval_formulas_json(input: &str, data_dir: &Path) -> Result<EvalFormulasResponse, String> {
    let req: EvalFormulasRequest =
        serde_json::from_str(input).map_err(|e| format!("invalid --eval-formulas JSON: {e}"))?;
    let mut geo = GeodataCache::new(data_dir);
    eval_formulas_request(&req, &mut geo)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_flat_region_bytes(z: i16) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(l2_geodata_core::L2J_REGION_BLOCKS * 3);
        let z_le = z.to_le_bytes();
        for _ in 0..l2_geodata_core::L2J_REGION_BLOCKS {
            bytes.push(0); // flat block
            bytes.extend_from_slice(&z_le);
        }
        bytes
    }

    fn synthetic_wall_region_bytes(floor_z: i16, wall_block_x: usize, wall_block_y: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        let floor_raw: i16 = ((floor_z >> 3) << 4) | 0x0f; // all 4 directions open
        let wall_raw: i16 = (((floor_z + 256) >> 3) << 4) | 0x00; // raised solid wall, nswe=0
        let floor_le = floor_raw.to_le_bytes();
        let wall_le = wall_raw.to_le_bytes();
        let z_le = floor_z.to_le_bytes();
        for bx in 0..256 {
            for by in 0..256 {
                if bx == wall_block_x && by == wall_block_y {
                    bytes.push(1); // complex block (64 cells)
                    for _ in 0..64 {
                        bytes.extend_from_slice(&wall_le);
                    }
                } else if bx == wall_block_x.saturating_sub(1) && by == wall_block_y {
                    bytes.push(1);
                    for _ in 0..64 {
                        bytes.extend_from_slice(&floor_le);
                    }
                } else {
                    bytes.push(0); // flat block
                    bytes.extend_from_slice(&z_le);
                }
            }
        }
        bytes
    }

    #[test]
    fn rejects_invalid_json_and_unknown_kind() {
        let dir = Path::new(".");
        assert!(eval_formulas_json("{not valid json", dir).is_err());
        assert!(eval_formulas_json("{}", dir).is_err());
        assert!(eval_formulas_json(r#"{"queries":[{"kind":"nonexistent_formula"}]}"#, dir).is_err());
        assert!(eval_formulas_json(
            r#"{"queries":[{"kind":"geodata_query","op":"get_height"}]}"#,
            dir
        )
        .is_err());
    }

    #[test]
    fn evaluates_all_core_formula_kinds_with_positive_and_negative_controls() {
        let mut buffs_21 = Vec::new();
        for i in 1..=21u32 {
            buffs_21.push(serde_json::json!({
                "key": format!("b{i}"),
                "id": 1000 + i,
                "level": 1,
                "kind": "buff",
                "sequence": i
            }));
        }

        let input = serde_json::json!({
            "queries": [
                {
                    "id": "ds_melee",
                    "kind": "damage_shield",
                    "raw_damage": 1000,
                    "reflect_pct": 20.0,
                    "is_bow": false,
                    "max_hp": 150.0
                },
                {
                    "id": "ds_bow_neg",
                    "kind": "damage_shield",
                    "raw_damage": 1000,
                    "reflect_pct": 20.0,
                    "is_bow": true,
                    "max_hp": 150.0
                },
                {
                    "id": "cb_hit",
                    "kind": "cast_break",
                    "damage": 100.0,
                    "target_max_hp": 500.0,
                    "target_level": 40,
                    "attacker_level": 40,
                    "is_crit": false,
                    "is_magic": false,
                    "cancel_add": 0.0,
                    "men": 20,
                    "roll": 0.1
                },
                {
                    "id": "cb_zero_neg",
                    "kind": "cast_break",
                    "damage": 0.0,
                    "target_max_hp": 500.0,
                    "men": 20
                },
                {
                    "id": "dd_pk6",
                    "kind": "death_drop",
                    "karma": 240,
                    "pk_count": 6,
                    "level": 50,
                    "killer_kind": "npc",
                    "candidates": [
                        { "item_id": 1001, "eligible": true, "equipped": false, "is_weapon": false },
                        { "item_id": 1002, "eligible": true, "equipped": true, "is_weapon": true }
                    ],
                    "rolls": [0.005, 0.2, 0.5]
                },
                {
                    "id": "dd_pk5_neg",
                    "kind": "death_drop",
                    "karma": 240,
                    "pk_count": 5,
                    "level": 4,
                    "killer_kind": "npc"
                },
                {
                    "id": "res_wit_high",
                    "kind": "resurrect_exp",
                    "base_restore_pct": 70.0,
                    "wit": 25,
                    "is_scroll": false
                },
                {
                    "id": "res_scroll_neg",
                    "kind": "resurrect_exp",
                    "base_restore_pct": 0.0,
                    "wit": 30,
                    "is_scroll": true,
                    "skill_id": 2014,
                    "skill_level": 1
                },
                {
                    "id": "debuff_pos",
                    "kind": "debuff_activate",
                    "base_rate": 60.0,
                    "is_magic": true,
                    "m_atk": 400.0,
                    "m_def": 200.0,
                    "attacker_level": 50.0,
                    "target_level": 50.0,
                    "trait_name": "shock",
                    "target_base_stat": 30
                },
                {
                    "id": "debuff_immune_neg",
                    "kind": "debuff_activate",
                    "base_rate": 80.0,
                    "trait_mod": 0.0
                },
                {
                    "id": "evict_21",
                    "kind": "buff_eviction",
                    "effects": buffs_21
                },
                {
                    "id": "bs_behind",
                    "kind": "backstab",
                    "angle_deg": 180.0,
                    "attacker_dex": 35,
                    "target_dex": 30,
                    "shield_rate": 20.0,
                    "shield_p_def": 250.0,
                    "require_behind": true
                },
                {
                    "id": "bs_front_neg",
                    "kind": "backstab",
                    "angle_deg": 0.0,
                    "attacker_dex": 35,
                    "target_dex": 30,
                    "shield_rate": 20.0,
                    "shield_p_def": 250.0,
                    "require_behind": true
                },
                {
                    "id": "ms_tax_pos",
                    "kind": "multisell_tax",
                    "base_price": 1000,
                    "amount": 3,
                    "tax_rate_pct": 15,
                    "apply_taxes": true,
                    "strife": 0
                },
                {
                    "id": "ms_tax_duty_free_neg",
                    "kind": "multisell_tax",
                    "base_price": 1000,
                    "amount": 3,
                    "tax_rate_pct": 15,
                    "apply_taxes": false
                },
                {
                    "id": "pvp_active_and_blink",
                    "kind": "pvp_flag_duration",
                    "mark_at_ms": 1000,
                    "now_ms": 17000,
                    "blink": true,
                    "target_karma": 0
                },
                {
                    "id": "pvp_pk_target_neg",
                    "kind": "pvp_flag_duration",
                    "mark_at_ms": 1000,
                    "now_ms": 25000,
                    "blink": true,
                    "target_karma": 240
                },
                {
                    "id": "se_lv78_step1",
                    "kind": "skill_enchant_prob",
                    "player_level": 78,
                    "enchant_level": 1,
                    "route": "power"
                },
                {
                    "id": "se_lv75_neg",
                    "kind": "skill_enchant_prob",
                    "player_level": 75,
                    "enchant_level": 1,
                    "route": "cost"
                }
            ]
        });

        let resp = eval_formulas_json(&input.to_string(), Path::new(".")).expect("eval");
        assert_eq!(resp.schema_version, 1);
        assert_eq!(resp.results.len(), 19);
        assert!(resp.results.iter().all(|r| r.ok));

        // 1. damage_shield
        let ds_melee = &resp.results[0].output;
        assert_eq!(ds_melee["hot_target_damage"], 1000);
        assert_eq!(ds_melee["hot_reflected"], 200);
        assert_eq!(ds_melee["cold_target_damage"], 1000.0);
        assert_eq!(ds_melee["cold_reflected"], 150.0);
        assert_eq!(ds_melee["verified_out_damage"], 1000);
        assert_eq!(ds_melee["verified_reflected"], 150);
        let ds_bow = &resp.results[1].output;
        assert_eq!(ds_bow["hot_reflected"], 0);
        assert_eq!(ds_bow["verified_reflected"], 0);

        // 2. cast_break
        assert!(resp.results[2].output["c4_chance_pct"].as_f64().unwrap() > 30.0);
        assert_eq!(resp.results[2].output["hot_chance_pct"], 40.0);
        assert_eq!(resp.results[3].output["c4_chance_pct"], 0.0);
        assert_eq!(resp.results[3].output["hot_chance_pct"], 0.0);

        // 3. death_drop
        assert_eq!(resp.results[4].output["pk_drop_enabled"], true);
        assert_eq!(resp.results[4].output["pk_death_drop_allowed"], true);
        assert_eq!(resp.results[4].output["death_exp_loss_half_bps"], 800);
        assert_eq!(resp.results[4].output["npc_drop_roll_hit"], true);
        assert_eq!(resp.results[5].output["pk_drop_enabled"], false);
        assert_eq!(resp.results[5].output["npc_drop_branch"], "none");

        // 4. resurrect_exp
        assert!(resp.results[6].output["restore_pct"].as_f64().unwrap() > 70.0);
        assert_eq!(resp.results[7].output["restore_pct"], 0.0);

        // 5. debuff_activate
        assert!(resp.results[8].output["land_rate_pct"].as_f64().unwrap() > 0.0);
        assert_eq!(resp.results[8].output["resist_stat_code"], STAT_CON);
        assert_eq!(resp.results[9].output["land_rate_pct"], 0.0);

        // 6. buff_eviction
        assert_eq!(resp.results[10].output["buff_limit"], 20);
        assert_eq!(resp.results[10].output["debuff_reserved_slots"], 0);
        assert_eq!(resp.results[10].output["evicted_keys"], serde_json::json!(["b1"]));
        assert_eq!(resp.results[10].output["counted_buff_count"], 20);

        // 7. backstab
        assert_eq!(resp.results[11].output["behind"], true);
        assert_eq!(resp.results[11].output["facing"], false);
        assert_eq!(resp.results[11].output["shield_succeed_chance"], 0.0);
        assert!(resp.results[11].output["land_chance_pct"].as_f64().unwrap() > 50.0);
        assert_eq!(resp.results[12].output["behind"], false);
        assert_eq!(resp.results[12].output["facing"], true);
        assert!(resp.results[12].output["land_chance_pct"].as_f64().unwrap() <= 3.0);
        assert!(resp.results[12].output["shield_succeed_chance"].as_f64().unwrap() > 0.0);

        // 8. multisell_tax
        assert_eq!(resp.results[13].output["taxable"], true);
        assert_eq!(resp.results[13].output["unit_tax"], 150);
        assert_eq!(resp.results[13].output["unit_display_price"], 1150);
        assert_eq!(resp.results[13].output["total_charge"], 3450);
        assert_eq!(resp.results[14].output["taxable"], false);
        assert_eq!(resp.results[14].output["total_tax"], 0);
        assert_eq!(resp.results[14].output["total_charge"], 3000);

        // 9. pvp_flag_duration
        assert_eq!(resp.results[15].output["pvp_flag_ms"], 20_000);
        assert_eq!(resp.results[15].output["pvp_flag_blink_ms"], 5_000);
        assert_eq!(resp.results[15].output["phase"], "blink");
        assert_eq!(resp.results[15].output["flags_attacker"], true);
        assert_eq!(resp.results[16].output["phase"], "inactive");
        assert_eq!(resp.results[16].output["flags_attacker"], false);

        // 10. skill_enchant_prob
        assert_eq!(resp.results[17].output["eligible_level"], true);
        assert_eq!(resp.results[17].output["supported_route"], true);
        assert_eq!(resp.results[17].output["route_id"], 1);
        assert_eq!(resp.results[17].output["success_rate_pct"], 97);
        assert_eq!(resp.results[17].output["sp_cost"], 306_000);
        assert_eq!(resp.results[17].output["exp_cost"], 3_060_000);
        assert_eq!(resp.results[18].output["eligible_level"], false);
        assert_eq!(resp.results[18].output["success_rate_pct"], 0);

        let se_req = serde_json::json!({
            "queries": [
                {
                    "id": "t3_1230_r1_s1",
                    "kind": "skill_enchant_prob",
                    "skill_id": 1230,
                    "route_id": 1,
                    "player_level": 78,
                    "enchant_level": 1
                },
                {
                    "id": "t0_1040_r2_s10",
                    "kind": "skill_enchant_prob",
                    "skill_id": 1040,
                    "route_id": 2,
                    "player_level": 78,
                    "enchant_level": 10
                },
                {
                    "id": "r1_only_1111_r2",
                    "kind": "skill_enchant_prob",
                    "skill_id": 1111,
                    "route_id": 2,
                    "player_level": 78,
                    "enchant_level": 1
                },
                {
                    "id": "t3_1230_r1_s30",
                    "kind": "skill_enchant_prob",
                    "skill_id": 1230,
                    "route_id": 1,
                    "player_level": 78,
                    "enchant_level": 30
                },
                {
                    "id": "t3_1230_r1_s31",
                    "kind": "skill_enchant_prob",
                    "skill_id": 1230,
                    "route_id": 1,
                    "player_level": 78,
                    "enchant_level": 31
                },
                {
                    "id": "t3_1230_r1_lv75",
                    "kind": "skill_enchant_prob",
                    "skill_id": 1230,
                    "route_id": 1,
                    "player_level": 75,
                    "enchant_level": 1
                }
            ]
        });
        let se_resp = eval_formulas_json(&se_req.to_string(), Path::new(".")).expect("se eval");
        assert!(se_resp.results.iter().all(|r| r.ok));
        assert_eq!(se_resp.results[0].output["supported_route"], true);
        assert_eq!(se_resp.results[0].output["sp_cost"], 550_000);
        assert_eq!(se_resp.results[0].output["exp_cost"], 5_500_000);
        assert_eq!(se_resp.results[0].output["success_rate_pct"], 97);
        assert_eq!(se_resp.results[1].output["wire_level"], 150);
        assert_eq!(se_resp.results[1].output["sp_cost"], 304_000);
        assert_eq!(se_resp.results[1].output["exp_cost"], 3_040_000);
        assert_eq!(se_resp.results[1].output["success_rate_pct"], 40);
        assert_eq!(se_resp.results[2].output["supported_route"], false);
        assert_eq!(se_resp.results[2].output["eligible_level"], false);
        assert_eq!(se_resp.results[2].output["success_rate_pct"], 0);
        assert_eq!(se_resp.results[3].output["supported_route"], true);
        assert_eq!(se_resp.results[3].output["sp_cost"], 4_681_000);
        assert_eq!(se_resp.results[3].output["exp_cost"], 46_810_000);
        assert_eq!(se_resp.results[3].output["success_rate_pct"], 0);
        assert_eq!(se_resp.results[3].output["requires_book_for_first_step"], false);
        assert_eq!(se_resp.results[4].output["supported_route"], true);
        assert_eq!(se_resp.results[4].output["eligible_level"], false);
        assert_eq!(se_resp.results[4].output["success_rate_pct"], 0);
        assert_eq!(se_resp.results[5].output["supported_route"], true);
        assert_eq!(se_resp.results[5].output["eligible_level"], false);
        assert_eq!(se_resp.results[5].output["success_rate_pct"], 0);
        assert_eq!(se_resp.results[5].output["raw_clamped_success_rate_pct"], 82);
        let conflict_req = serde_json::json!({
            "queries": [{
                "id": "conflict",
                "kind": "skill_enchant_prob",
                "skill_id": 1230,
                "route": "power",
                "route_id": 2,
                "player_level": 78,
                "enchant_level": 1
            }]
        });
        assert!(eval_formulas_json(&conflict_req.to_string(), Path::new(".")).is_err());
    }

    #[test]
    fn regression_fixes_cast_break_damage_shield_death_drop_resurrect_debuff_buff_and_non_finite() {
        let dir = Path::new(".");

        // CastBreak unit [0.0, 1.0) roll scale, exact hot_chance_pct, cancel_add,
        // threshold crossing, and negative-roll guard.
        let cb_req = serde_json::json!({
            "queries": [
                {
                    "id": "cb_roll_half",
                    "kind": "cast_break",
                    "damage": 100.0,
                    "target_max_hp": 500.0,
                    "target_level": 40,
                    "attacker_level": 40,
                    "men": 20,
                    "roll": 0.5
                },
                {
                    "id": "cb_roll_edge_hit",
                    "kind": "cast_break",
                    "damage": 100.0,
                    "target_max_hp": 500.0,
                    "target_level": 40,
                    "attacker_level": 40,
                    "men": 20,
                    "roll": 0.3999
                },
                {
                    "id": "cb_roll_edge_miss",
                    "kind": "cast_break",
                    "damage": 100.0,
                    "target_max_hp": 500.0,
                    "target_level": 40,
                    "attacker_level": 40,
                    "men": 20,
                    "roll": 0.40
                },
                {
                    "id": "cb_cancel_add_hit",
                    "kind": "cast_break",
                    "damage": 100.0,
                    "target_max_hp": 500.0,
                    "target_level": 40,
                    "attacker_level": 40,
                    "men": 20,
                    "cancel_add": -20.0,
                    "roll": 0.3199
                },
                {
                    "id": "cb_cancel_add_miss",
                    "kind": "cast_break",
                    "damage": 100.0,
                    "target_max_hp": 500.0,
                    "target_level": 40,
                    "attacker_level": 40,
                    "men": 20,
                    "cancel_add": -20.0,
                    "roll": 0.32
                },
                {
                    "id": "cb_below_threshold",
                    "kind": "cast_break",
                    "damage": 1.0,
                    "target_max_hp": 100.0,
                    "target_level": 20,
                    "attacker_level": 20,
                    "men": 24,
                    "roll": 0.0499
                },
                {
                    "id": "cb_over_threshold_low_ratio",
                    "kind": "cast_break",
                    "damage": 1.0,
                    "target_max_hp": 100.0,
                    "target_level": 20,
                    "attacker_level": 40,
                    "men": 24,
                    "roll": 0.02
                },
                {
                    "id": "cb_negative_roll",
                    "kind": "cast_break",
                    "damage": 100.0,
                    "target_max_hp": 500.0,
                    "target_level": 40,
                    "attacker_level": 40,
                    "men": 20,
                    "roll": -0.1
                },
                {
                    "id": "cb_roll_tenth",
                    "kind": "cast_break",
                    "damage": 100.0,
                    "target_max_hp": 500.0,
                    "target_level": 40,
                    "attacker_level": 40,
                    "men": 20,
                    "roll": 0.1
                }
            ]
        });
        let cb_resp = eval_formulas_json(&cb_req.to_string(), dir).expect("cb eval");
        assert_eq!(cb_resp.results[0].output["c4_chance_pct"], 40.0);
        assert_eq!(cb_resp.results[0].output["hot_chance_pct"], 40.0);
        assert_eq!(cb_resp.results[0].output["c4_rolls"], false);
        assert_eq!(cb_resp.results[0].output["hot_rolls"], false);
        assert_eq!(cb_resp.results[1].output["hot_rolls"], true);
        assert_eq!(cb_resp.results[2].output["hot_rolls"], false);
        assert_eq!(cb_resp.results[3].output["hot_chance_pct"], 32.0);
        assert_eq!(cb_resp.results[3].output["hot_rolls"], true);
        assert_eq!(cb_resp.results[4].output["hot_rolls"], false);
        assert_eq!(cb_resp.results[5].output["hot_chance_pct"], 5.0);
        assert_eq!(cb_resp.results[5].output["hot_rolls"], true);
        assert_eq!(cb_resp.results[6].output["hot_chance_pct"], 2.0);
        assert_eq!(cb_resp.results[6].output["hot_rolls"], false);
        assert_eq!(cb_resp.results[7].output["hot_rolls"], false);
        assert_eq!(cb_resp.results[8].output["c4_rolls"], true);
        assert_eq!(cb_resp.results[8].output["hot_rolls"], true);

        // MagicDamage verifies percent->permille (* 10.0) conversion for non-zero m_crit_add.
        let md_req = serde_json::json!({
            "queries": [
                {
                    "id": "md_add_pct",
                    "kind": "magic_damage",
                    "m_atk": 400.0,
                    "power": 100.0,
                    "m_def": 200.0,
                    "caster_wit": 20,
                    "target_wit": 20,
                    "m_crit_mul": 1.0,
                    "m_crit_add": 2.5
                },
                {
                    "id": "md_wit10_zero_add",
                    "kind": "magic_damage",
                    "m_atk": 400.0,
                    "power": 100.0,
                    "m_def": 200.0,
                    "caster_wit": 10,
                    "target_wit": 20,
                    "m_crit_mul": 1.0,
                    "m_crit_add": 0.0
                }
            ]
        });
        let md_resp = eval_formulas_json(&md_req.to_string(), dir).expect("md eval");
        assert_eq!(md_resp.results[0].output["magic_crit_rate_pct"], 3.0);
        assert_eq!(md_resp.results[0].output["magic_crit_permille"], 30.0);
        let pct10 = md_resp.results[1].output["magic_crit_rate_pct"].as_f64().unwrap();
        let pm10 = md_resp.results[1].output["magic_crit_permille"].as_f64().unwrap();
        assert!((pct10 - 0.305).abs() < 1e-12);
        assert!((pm10 - 3.05).abs() < 1e-12);

        // DamageShield extreme reflect_pct must not overflow u64 in melee_reflection_split.
        let ds_req = serde_json::json!({
            "queries": [{
                "id": "ds_overflow_neg",
                "kind": "damage_shield",
                "raw_damage": i32::MAX,
                "reflect_pct": 1e18,
                "is_bow": false,
                "max_hp": 1_000_000.0
            }]
        });
        let ds_resp = eval_formulas_json(&ds_req.to_string(), dir).expect("ds overflow eval");
        assert_eq!(ds_resp.results[0].output["verified_out_damage"], i32::MAX);
        assert_eq!(ds_resp.results[0].output["verified_reflected"], 1_000_000);
        assert_eq!(ds_resp.results[0].output["hot_reflected"], i32::MAX);

        // DeathDrop maps pk_dropped_indices back to original candidates indices + emits pk_dropped_item_ids.
        // At karma=500, canonical C4 bag drop chance is 1% (0.01); roll 0.009 drops, roll 0.01 misses.
        let dd_req = serde_json::json!({
            "queries": [
                {
                    "id": "dd_ineligible_first",
                    "kind": "death_drop",
                    "karma": 500,
                    "pk_count": 6,
                    "level": 50,
                    "candidates": [
                        { "item_id": 2001, "eligible": false, "equipped": false, "is_weapon": false },
                        { "item_id": 2002, "eligible": true, "equipped": false, "is_weapon": false }
                    ],
                    "rolls": [0.009]
                },
                {
                    "id": "dd_ineligible_first_miss",
                    "kind": "death_drop",
                    "karma": 500,
                    "pk_count": 6,
                    "level": 50,
                    "candidates": [
                        { "item_id": 2001, "eligible": false, "equipped": false, "is_weapon": false },
                        { "item_id": 2002, "eligible": true, "equipped": false, "is_weapon": false }
                    ],
                    "rolls": [0.01]
                }
            ]
        });
        let dd_resp = eval_formulas_json(&dd_req.to_string(), dir).expect("dd eval");
        assert_eq!(dd_resp.results[0].output["pk_dropped_indices"], serde_json::json!([1]));
        assert_eq!(dd_resp.results[0].output["pk_dropped_item_ids"], serde_json::json!([2002]));
        assert_eq!(dd_resp.results[1].output["pk_dropped_indices"], serde_json::json!([]));
        assert_eq!(dd_resp.results[1].output["pk_dropped_item_ids"], serde_json::json!([]));

        // ResurrectExp skill 2179 mirrors skills.rs (power 200.0) & unknown skill_id returns Err.
        let res_2179 = serde_json::json!({
            "queries": [
                { "id": "r2179_hi", "kind": "resurrect_exp", "skill_id": 2179, "skill_level": 1, "wit": 20 },
                { "id": "r2179_lo", "kind": "resurrect_exp", "skill_id": 2179, "skill_level": 1, "wit": 1 }
            ]
        });
        let r2179_resp = eval_formulas_json(&res_2179.to_string(), dir).expect("2179 eval");
        assert_eq!(r2179_resp.results[0].output["restore_pct"], 100.0);
        let lo_pct = r2179_resp.results[1].output["restore_pct"].as_f64().unwrap();
        assert!(lo_pct > 70.0 && lo_pct < 100.0, "expected low-WIT 2179 scaling, got {lo_pct}");
        let res_unknown = serde_json::json!({
            "queries": [{ "kind": "resurrect_exp", "skill_id": 99999, "skill_level": 1, "wit": 20 }]
        });
        assert!(eval_formulas_json(&res_unknown.to_string(), dir).is_err());

        // DebuffActivate uses effect_trait when trait_name is empty.
        let deb_req = serde_json::json!({
            "queries": [{
                "kind": "debuff_activate",
                "base_rate": 60.0,
                "trait_name": "",
                "effect_trait": "shock",
                "target_base_stat": 30
            }]
        });
        let deb_resp = eval_formulas_json(&deb_req.to_string(), dir).expect("debuff eval");
        assert_eq!(deb_resp.results[0].output["resist_stat_code"], STAT_CON);

        // BuffEviction default incoming.sequence = max_seq + 1 (not len + 1).
        let mut buffs_high_seq = Vec::new();
        for i in 0..20u32 {
            buffs_high_seq.push(serde_json::json!({
                "key": format!("b{}", 100 + i),
                "id": 1000 + i,
                "level": 1,
                "kind": "buff",
                "sequence": 100 + u64::from(i)
            }));
        }
        let bev_req = serde_json::json!({
            "queries": [{
                "kind": "buff_eviction",
                "effects": buffs_high_seq,
                "incoming": {
                    "key": "incoming_new",
                    "id": 1999,
                    "level": 1,
                    "kind": "buff"
                }
            }]
        });
        let bev_resp = eval_formulas_json(&bev_req.to_string(), dir).expect("bev eval");
        assert_eq!(bev_resp.results[0].output["evicted_keys"], serde_json::json!(["b100"]));
        let surviving = bev_resp.results[0].output["surviving_keys"].as_array().unwrap();
        assert!(surviving.iter().any(|v| v == "incoming_new"));

        // 20 active debuffs: incoming regular buff is blocked, while a 21st debuff evicts d1.
        let debuffs20: Vec<serde_json::Value> = (1..=20u32)
            .map(|i| {
                serde_json::json!({
                    "key": format!("d{i}"),
                    "id": 2000 + i,
                    "level": 1,
                    "kind": "debuff",
                    "sequence": u64::from(i)
                })
            })
            .collect();
        let overflow_req = serde_json::json!({
            "queries": [
                {
                    "id": "debuffs_block_buff",
                    "kind": "buff_eviction",
                    "effects": debuffs20,
                    "incoming": {
                        "key": "inc_buff",
                        "id": 1040,
                        "level": 1,
                        "kind": "buff"
                    }
                },
                {
                    "id": "debuffs_evict_oldest",
                    "kind": "buff_eviction",
                    "effects": debuffs20,
                    "incoming": {
                        "key": "d21",
                        "id": 2021,
                        "level": 1,
                        "kind": "debuff"
                    }
                }
            ]
        });
        let ov_resp = eval_formulas_json(&overflow_req.to_string(), dir).expect("overflow eval");
        let blocked_out = &ov_resp.results[0].output;
        assert_eq!(blocked_out["incoming_blocked"], true);
        assert_eq!(blocked_out["debuff_count"], 20);
        assert_eq!(blocked_out["evicted_keys"], serde_json::json!([]));
        assert_eq!(blocked_out["displaced_indices"], serde_json::json!([]));
        assert!(!blocked_out["surviving_keys"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "inc_buff"));
        let debuff_out = &ov_resp.results[1].output;
        assert_eq!(debuff_out["incoming_blocked"], false);
        assert_eq!(debuff_out["debuff_count"], 20);
        assert_eq!(debuff_out["evicted_keys"], serde_json::json!(["d1"]));
        assert!(debuff_out["surviving_keys"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "d21"));

        // Non-finite float input or overflow output is rejected cleanly instead of serializing null.
        let inf_out_req = serde_json::json!({
            "queries": [{
                "kind": "backstab",
                "p_atk": 1e308,
                "burst": 10.0
            }]
        });
        assert!(eval_formulas_json(&inf_out_req.to_string(), dir).is_err());

        let mut geo = GeodataCache::new(dir);
        let nan_req = EvalFormulasRequest {
            queries: vec![EvalQuery {
                id: Some("nan_in".to_string()),
                payload: FormulaQuery::CastBreak {
                    damage: f64::NAN,
                    target_max_hp: 500.0,
                    target_level: 40,
                    attacker_level: 40,
                    is_crit: false,
                    is_magic: false,
                    cancel_mul: 1.0,
                    cancel_add: 0.0,
                    men: 20,
                    roll: None,
                },
            }],
        };
        assert!(eval_formulas_request(&nan_req, &mut geo).is_err());
    }

    #[test]
    fn geodata_query_evaluates_height_move_and_los_with_wall_negative_control() {
        let mut geo = GeodataCache::new(Path::new("."));
        // Region (20, 18): world x in [0, 32768), y in [0, 32768).
        // Put a solid raised wall at block (10, 10) -> world x in [1280, 1408), y in [1280, 1408).
        let bytes = synthetic_wall_region_bytes(-3000, 10, 10);
        geo.register_bytes(20, 18, bytes).expect("register");

        let req: EvalFormulasRequest = serde_json::from_value(serde_json::json!({
            "queries": [
                {
                    "id": "h_open",
                    "kind": "geodata_query",
                    "op": "get_height",
                    "x": 1200, "y": 1344, "z": -3000
                },
                {
                    "id": "move_clear",
                    "kind": "geodata_query",
                    "op": "can_move",
                    "x1": 1160, "y1": 1344, "z1": -3000,
                    "x2": 1240, "y2": 1344, "z2": -3000
                },
                {
                    "id": "move_wall_neg",
                    "kind": "geodata_query",
                    "op": "can_move",
                    "x1": 1200, "y1": 1344, "z1": -3000,
                    "x2": 1500, "y2": 1344, "z2": -3000
                },
                {
                    "id": "los_wall_neg",
                    "kind": "geodata_query",
                    "op": "can_see",
                    "x1": 1200, "y1": 1344, "z1": -3000,
                    "x2": 1500, "y2": 1344, "z2": -3000
                }
            ]
        }))
        .expect("parse");
        let resp = eval_formulas_request(&req, &mut geo).expect("eval");
        assert_eq!(resp.results[0].output["height"], -3000);
        assert_eq!(resp.results[0].output["walkable"], true);
        assert_eq!(resp.results[1].output["can_move"], true);
        assert_eq!(resp.results[2].output["can_move"], false);
        assert_eq!(resp.results[3].output["can_see"], false);
    }

    #[test]
    fn geodata_query_caches_real_l2j_region_when_present() {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .map(|r| r.join("data"))
            .unwrap_or_else(|| PathBuf::from("data"));
        if !data_dir.join("Geodata").join("22_22.l2j").is_file() {
            return;
        }
        let mut geo = GeodataCache::new(&data_dir);
        let req: EvalFormulasRequest = serde_json::from_value(serde_json::json!({
            "queries": [
                {
                    "id": "giran_h1",
                    "kind": "geodata_query",
                    "op": "get_height",
                    "x": 83400, "y": 147943, "z": -3404
                },
                {
                    "id": "giran_h2",
                    "kind": "geodata_query",
                    "op": "get_height",
                    "x": 83450, "y": 147943, "z": -3404
                },
                {
                    "id": "giran_move",
                    "kind": "geodata_query",
                    "op": "can_move",
                    "x1": 83400, "y1": 147943, "z1": -3404,
                    "x2": 83450, "y2": 147943, "z2": -3404
                },
                {
                    "id": "giran_los",
                    "kind": "geodata_query",
                    "op": "can_see",
                    "x1": 83400, "y1": 147943, "z1": -3404,
                    "x2": 83450, "y2": 147943, "z2": -3404
                }
            ]
        }))
        .expect("parse");
        let resp = eval_formulas_request(&req, &mut geo).expect("eval");
        assert_eq!(resp.results[0].output["region_loaded"], true);
        assert!(resp.results[0].output["height"].as_i64().is_some());
        assert_eq!(resp.results[2].output["can_move"], true);
        assert_eq!(resp.results[3].output["can_see"], true);
        assert_eq!(geo.disk_loads(), 1, "region 22_22.l2j must be loaded once and cached");

        // Negative control on synthetic flat region bytes helper (ensures helper is exercised).
        let flat = synthetic_flat_region_bytes(-3500);
        assert_eq!(flat.len(), l2_geodata_core::L2J_REGION_BLOCKS * 3);
    }

    #[test]
    fn evaluates_all_11_new_c4_formula_families_with_positive_and_negative_controls() {
        let mut geo = GeodataCache::new(Path::new("/nonexistent"));
        let req: EvalFormulasRequest = serde_json::from_value(serde_json::json!({
            "queries": [
                {
                    "id": "q_stats",
                    "kind": "base_stats_and_caps",
                    "level": 40,
                    "str_stat": 40,
                    "dex_stat": 30,
                    "con_stat": 43,
                    "int_stat": 21,
                    "wit_stat": 20,
                    "men_stat": 25,
                    "weapon_p_atk": 150.0,
                    "weapon_m_atk": 80.0,
                    "armor_p_def": 200.0,
                    "armor_m_def": 100.0,
                    "raw_atk_spd": 2000,
                    "raw_cast_spd": 2500,
                    "raw_crit_rate": 800,
                    "raw_run_spd": 400
                },
                {
                    "id": "q_phys_normal",
                    "kind": "physical_damage",
                    "p_atk": 200.0,
                    "p_def": 100.0,
                    "soulshot": true,
                    "critical": true,
                    "spread_roll": 0.5
                },
                {
                    "id": "q_phys_shield_perfect",
                    "kind": "physical_damage",
                    "p_atk": 200.0,
                    "p_def": 100.0,
                    "shield_rate": 100.0,
                    "shield_p_def": 200.0,
                    "target_dex": 30,
                    "facing": true,
                    "roll_block": 0.0,
                    "roll_perfect": 0.0
                },
                {
                    "id": "q_magic",
                    "kind": "magic_damage",
                    "m_atk": 400.0,
                    "power": 100.0,
                    "m_def": 200.0,
                    "blessed_spiritshot": true,
                    "magic_critical": false,
                    "attacker_level": 40.0,
                    "target_level": 40.0,
                    "caster_wit": 20,
                    "target_wit": 20,
                    "crit_roll": 0.0
                },
                {
                    "id": "q_hit",
                    "kind": "hit_miss_evasion",
                    "accuracy": 100.0,
                    "evasion": 100.0,
                    "behind": true,
                    "front": false,
                    "z_diff": 60.0,
                    "hit_roll": 0.5,
                    "shield_rate": 20.0,
                    "target_dex": 30,
                    "facing": true,
                    "is_bow": true
                },
                {
                    "id": "q_blow_phys",
                    "kind": "blow_and_phys_skill",
                    "p_atk": 250.0,
                    "p_def": 200.0,
                    "power": 1200.0,
                    "soulshot": true,
                    "base_crit_rate": 15.0,
                    "str_stat": 40.0,
                    "dex_stat": 30,
                    "crit_roll": 0.01,
                    "behind": true,
                    "front": false,
                    "overhit_enabled": true,
                    "overhit_damage": 500.0,
                    "target_hp_before_hit": 100.0,
                    "target_max_hp": 1000.0,
                    "base_exp": 1000.0
                },
                {
                    "id": "q_dispel",
                    "kind": "dispel_cancel",
                    "mode": "cancel",
                    "skill_level": 5,
                    "base_prob_pct": 25.0,
                    "caster_magic_level": 60,
                    "max_cancelled": 2,
                    "cancel_vuln_mul": 1.0,
                    "effects": [
                        { "key": "might", "level": 3, "magic_level": 40, "dispellable": true, "debuff": false, "remaining_sec": 600.0 },
                        { "key": "shield", "level": 3, "magic_level": 40, "dispellable": true, "debuff": false, "remaining_sec": 600.0 },
                        { "key": "haste", "level": 2, "magic_level": 52, "dispellable": true, "debuff": false, "remaining_sec": 600.0 },
                        { "key": "noblesse_immune", "level": 1, "magic_level": -1, "dispellable": true, "debuff": false, "remaining_sec": 600.0 }
                    ],
                    "rolls": [0.0, 0.0, 0.0]
                },
                {
                    "id": "q_regen_sit",
                    "kind": "regen_hp_mp_cp",
                    "rev_hp": 2.0,
                    "rev_mp": 0.9,
                    "level": 40.0,
                    "con": 43.0,
                    "men": 25.0,
                    "posture": "sit",
                    "clan_hall_hp_level": 200,
                    "castle_mp_level": 3,
                    "weight_load": 35000.0,
                    "weight_max_load": 69000.0
                },
                {
                    "id": "q_party",
                    "kind": "party_exp_sp_split",
                    "base_exp": 1000.0,
                    "base_sp": 100.0,
                    "mob_level": 40.0,
                    "members": [
                        { "level": 40.0, "dx": 0.0, "dy": 0.0, "dz": 0.0 },
                        { "level": 40.0, "dx": 500.0, "dy": 0.0, "dz": 0.0 },
                        { "level": 40.0, "dx": 2000.0, "dy": 0.0, "dz": 0.0 }
                    ],
                    "killer_index": 0,
                    "overhit_enabled": true,
                    "overhit_damage": 400.0,
                    "target_hp_before_hit": 100.0,
                    "target_max_hp": 1000.0
                },
                {
                    "id": "q_karma",
                    "kind": "karma_and_pk",
                    "actor_pk": 4,
                    "actor_level": 50,
                    "victim_level": 10,
                    "current_karma": 500,
                    "exp_gained": 2600,
                    "exp_lost_on_death": 1300,
                    "pvp_zone": false
                },
                {
                    "id": "q_enchant_wpn",
                    "kind": "enchant_weapon_armor",
                    "is_weapon": true,
                    "item_id": 6364,
                    "item_kind": "Weapon.Sword",
                    "slot": 7,
                    "grade": "S",
                    "enchant_level": 4,
                    "base_p_atk": 281.0,
                    "base_m_atk": 132.0,
                    "base_crystals": 2000,
                    "scroll_type": "normal",
                    "scroll_id": 959
                },
                {
                    "id": "q_weight_grade",
                    "kind": "weight_and_grade_penalty",
                    "load": 46000.0,
                    "max_load": 69000.0,
                    "equipped_grade": "A",
                    "expertise_level": 2
                }
            ]
        }))
        .expect("parse 11 new formula kinds");

        let resp = eval_formulas_request(&req, &mut geo).expect("evaluate 11 new formula kinds");
        assert_eq!(resp.results.len(), 12);

        // 1. base_stats_and_caps
        let r0 = &resp.results[0].output;
        assert_eq!(r0["capped_atk_spd"], 1500);
        assert_eq!(r0["capped_cast_spd"], 1999);
        assert_eq!(r0["capped_crit_rate"], 500);
        assert_eq!(r0["capped_run_spd"], 250);
        assert!(r0["p_atk"].as_f64().unwrap() > 150.0);

        // 2. physical_damage (soulshot 2x + crit 2x vs perfect block = 1, and shield % sum == block rate)
        let r1 = &resp.results[1].output;
        assert_eq!(r1["soulshot_mul"], 2.0);
        assert!((r1["c4_raw_damage"].as_f64().unwrap() - 560.0).abs() < 1e-6);
        let r2 = &resp.results[2].output;
        assert_eq!(r2["shield_outcome"], "perfect_block");
        assert_eq!(r2["final_damage"], 1.0);
        let r2_sum = r2["shield_normal_chance_pct"].as_f64().unwrap()
            + r2["shield_perfect_chance_pct"].as_f64().unwrap();
        let r2_rate = r2["shield_block_rate_pct"].as_f64().unwrap().min(100.0);
        assert!(
            (r2_sum - r2_rate).abs() < 1e-9,
            "physical_damage shield pct sum {r2_sum} != clamped block rate {r2_rate}"
        );

        // 3. magic_damage (BSS 4x -> sqrt(1600)=40, 91*40*100/200 = 1820)
        let r3 = &resp.results[3].output;
        assert_eq!(r3["shot_mul"], 4.0);
        assert!((r3["c4_raw_damage"].as_f64().unwrap() - 1820.0).abs() < 1e-6);
        assert_eq!(r3["crit_roll_triggered"], true);
        assert!((r3["crit_and_damage"].as_f64().unwrap() - 7280.0).abs() < 1e-6);

        // 4. hit_miss_evasion (behind + high ground > neutral 0.80, bow shield *1.3, shield % sum == block rate)
        let r4 = &resp.results[4].output;
        assert!(r4["hit_chance"].as_f64().unwrap() > 0.85);
        assert_eq!(r4["hit_landed"], true);
        let r4_rate = r4["shield_block_rate_pct"].as_f64().unwrap();
        assert!(r4_rate > 20.0);
        let r4_sum = r4["shield_normal_chance_pct"].as_f64().unwrap()
            + r4["shield_perfect_chance_pct"].as_f64().unwrap();
        assert!(
            (r4_sum - r4_rate.min(100.0)).abs() < 1e-9,
            "hit_miss_evasion shield pct sum {r4_sum} != clamped block rate {}",
            r4_rate.min(100.0)
        );

        // 5. blow_and_phys_skill
        let r5 = &resp.results[5].output;
        assert!(r5["phys_skill_crit_rate_permille"].as_f64().unwrap() > 0.0);
        assert_eq!(r5["phys_skill_crit_rolled"], true);
        assert!(r5["c4_blow_raw_damage"].as_f64().unwrap() > 0.0);
        assert_eq!(r5["overhit_eligible"], true);
        assert!(r5["c4_overhit_bonus_exp"].as_f64().unwrap() > 0.0);

        // 6. dispel_cancel (max_cancelled=2 caps at 2, magic_level=-1 immune skipped)
        let r6 = &resp.results[6].output;
        assert_eq!(r6["removed_count"], 2);
        let removed_arr = r6["removed_keys"].as_array().unwrap();
        assert_eq!(removed_arr, &vec![Value::from("might"), Value::from("shield")]);
        assert_eq!(r6["per_effect_chances_pct"][3], 0.0);

        // 7. regen_hp_mp_cp (sit 1.5x, CH HP 200 -> 3.0x, Castle MP lv3 -> 1.3x, weight >50% -> 50%)
        let r7 = &resp.results[7].output;
        assert_eq!(r7["posture_multiplier"], 1.5);
        assert_eq!(r7["ch_hp_mul"], 3.0);
        assert_eq!(r7["castle_mp_mul"], 1.3);
        assert_eq!(r7["weight_regen_pct"], 50);
        assert!(r7["hp_tick"].as_f64().unwrap() > r7["base_hp_tick"].as_f64().unwrap());

        // 8. party_exp_sp_split (2 in-range members share bonus, 3rd at dx=2000 excluded)
        let r8 = &resp.results[8].output;
        assert_eq!(r8["eligible_member_indices"], serde_json::json!([0, 1]));
        assert!((r8["party_bonus_multiplier"].as_f64().unwrap() - 1.30).abs() < 1e-6);
        assert!(r8["member_shares"][0]["exp"].as_i64().unwrap() > 0);
        assert_eq!(r8["member_shares"][2]["in_range"], false);
        assert_eq!(r8["member_shares"][2]["exp"], 0);

        // 9. karma_and_pk
        let r9 = &resp.results[9].output;
        assert!(r9["pk_kill_karma_gain"].as_i64().unwrap() >= 240);
        assert_eq!(r9["karma_wash_for_exp"], 10);
        assert_eq!(r9["karma_lost_for_exp"], 10);
        assert_eq!(r9["death_karma_wash"], 5);

        // 10. enchant_weapon_armor (+4 S-grade 1H sword: 3*5 + 1*10 = 25, safe_max=3 so +4 unsafe)
        let r10 = &resp.results[10].output;
        assert_eq!(r10["is_magic_weapon"], false);
        assert_eq!(r10["is_safe_next_step"], false);
        assert_eq!(r10["p_atk_bonus"], 25);
        assert_eq!(r10["crystal_id"], 1462);
        assert_eq!(r10["scroll_resolved"]["grade"], "S");

        // 11. weight_and_grade_penalty (46000/69000 = 66.66% -> tier 2, A grade rank 4 vs expertise 2 -> penalty 2, 0.22x)
        let r11 = &resp.results[11].output;
        assert_eq!(r11["weight_grade"], 2);
        assert_eq!(r11["canonical_run_spd_pct"], 50);
        assert_eq!(r11["grade_penalty_level"], 2);
        assert_eq!(r11["grade_penalty_active"], true);
        assert!((r11["grade_penalty_multiplier"].as_f64().unwrap() - 0.22).abs() < 1e-9);

        // Negative & finite-guard controls across new kinds.
        let bad_posture = serde_json::json!({
            "queries": [{ "kind": "regen_hp_mp_cp", "posture": "flying" }]
        });
        assert!(eval_formulas_json(&bad_posture.to_string(), Path::new("/nonexistent")).is_err());

        let bad_grade = serde_json::json!({
            "queries": [{ "kind": "enchant_weapon_armor", "grade": "Z" }]
        });
        assert!(eval_formulas_json(&bad_grade.to_string(), Path::new("/nonexistent")).is_err());

        let empty_party = serde_json::json!({
            "queries": [{ "kind": "party_exp_sp_split", "members": [] }]
        });
        assert!(eval_formulas_json(&empty_party.to_string(), Path::new("/nonexistent")).is_err());

        let bad_dispel = serde_json::json!({
            "queries": [{ "kind": "dispel_cancel", "mode": "unknown_op" }]
        });
        assert!(eval_formulas_json(&bad_dispel.to_string(), Path::new("/nonexistent")).is_err());

        // Additional regression checks: armor enchant default + full-body slot 15 + 2H magic/fighter blunt,
        // contradictory enchant kind, invalid equipped_grade, and one-sided regen weight inputs.
        let extra_ok = serde_json::json!({
            "queries": [
                {
                    "id": "armor_full_body_safe3",
                    "kind": "enchant_weapon_armor",
                    "is_weapon": false,
                    "slot": 15,
                    "grade": "A",
                    "enchant_level": 3
                },
                {
                    "id": "armor_chest_unsafe3",
                    "kind": "enchant_weapon_armor",
                    "is_weapon": false,
                    "slot": 10,
                    "grade": "A",
                    "enchant_level": 3
                },
                {
                    "id": "twohand_magic_blunt",
                    "kind": "enchant_weapon_armor",
                    "is_weapon": true,
                    "item_id": 6366,
                    "item_kind": "Weapon.TwoHandBlunt",
                    "slot": 14,
                    "grade": "S",
                    "enchant_level": 4,
                    "base_p_atk": 274.0,
                    "base_m_atk": 175.0
                },
                {
                    "id": "twohand_fighter_blunt",
                    "kind": "enchant_weapon_armor",
                    "is_weapon": true,
                    "item_id": 6369,
                    "item_kind": "Weapon.TwoHandBlunt",
                    "slot": 14,
                    "grade": "S",
                    "enchant_level": 4,
                    "base_p_atk": 342.0,
                    "base_m_atk": 132.0
                }
            ]
        });
        let extra_resp = eval_formulas_json(&extra_ok.to_string(), Path::new("/nonexistent"))
            .expect("evaluate armor + 2H blunt regressions");
        assert_eq!(extra_resp.results[0].output["category"], "armor");
        assert_eq!(extra_resp.results[0].output["is_safe_next_step"], true);
        assert_eq!(extra_resp.results[0].output["p_def_bonus"], 3);
        assert_eq!(extra_resp.results[1].output["is_safe_next_step"], false);
        assert_eq!(extra_resp.results[2].output["is_magic_weapon"], true);
        assert_eq!(extra_resp.results[2].output["enchant_class"], l2_c4_rules_core::ENCHANT_CLASS_TWO_HAND_DUAL_FIST_POLE);
        assert_eq!(extra_resp.results[3].output["is_magic_weapon"], false);
        assert_eq!(extra_resp.results[3].output["enchant_class"], l2_c4_rules_core::ENCHANT_CLASS_TWO_HAND_DUAL_FIST_POLE);

        let bad_enchant_mismatch = serde_json::json!({
            "queries": [{ "kind": "enchant_weapon_armor", "is_weapon": false, "item_kind": "Weapon.Sword" }]
        });
        assert!(eval_formulas_json(&bad_enchant_mismatch.to_string(), Path::new("/nonexistent")).is_err());

        let bad_equipped_grade = serde_json::json!({
            "queries": [{ "kind": "weight_and_grade_penalty", "equipped_grade": "Z" }]
        });
        assert!(eval_formulas_json(&bad_equipped_grade.to_string(), Path::new("/nonexistent")).is_err());

        let one_sided_weight = serde_json::json!({
            "queries": [{ "kind": "regen_hp_mp_cp", "weight_load": 50000.0 }]
        });
        assert!(eval_formulas_json(&one_sided_weight.to_string(), Path::new("/nonexistent")).is_err());

        // Extreme non-finite input guard check on direct EvalFormulasRequest.
        let nan_phys = EvalFormulasRequest {
            queries: vec![EvalQuery {
                id: Some("nan_p".to_string()),
                payload: FormulaQuery::PhysicalDamage {
                    p_atk: f64::NAN,
                    p_atk_rnd: 0.0,
                    p_def: 100.0,
                    critical: false,
                    soulshot: false,
                    skill_power: 0.0,
                    crit_damage_mul: 1.0,
                    crit_damage_add: 0.0,
                    spread_roll: 0.5,
                    is_bow: false,
                    shield_rate: 0.0,
                    shield_p_def: 0.0,
                    target_dex: 30,
                    facing: true,
                    modifier: 1.0,
                    roll_block: None,
                    roll_perfect: None,
                },
            }],
        };
        assert!(eval_formulas_request(&nan_phys, &mut geo).is_err());

        let inf_weight = EvalFormulasRequest {
            queries: vec![EvalQuery {
                id: Some("inf_w".to_string()),
                payload: FormulaQuery::WeightAndGradePenalty {
                    load: f64::INFINITY,
                    max_load: 69_000.0,
                    equipped_grade: "S".to_string(),
                    expertise_level: 5,
                },
            }],
        };
        assert!(eval_formulas_request(&inf_weight, &mut geo).is_err());
    }
}
