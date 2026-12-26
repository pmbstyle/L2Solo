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
    base_stat_mod, calc_resurrect_restore_pct, calc_skill_effect_success_rate,
    debuff_resist_stat_code, debuff_stat_resist_multiplier, plan_npc_death_drop,
    resolve_effect_level_depend, NpcDeathDropCandidate, NpcDeathDropInput,
    DEFAULT_PLAYER_DROP_LIMIT, DEFAULT_PLAYER_RATE_DROP_PCT, STAT_CON, STAT_DEX, STAT_MEN,
    STAT_NONE, STAT_WIT,
};
use l2_cold_world_core::death::c4_death_exp_loss_half_bps;
use l2_cold_world_core::hit_rules::{
    blow_land_chance, melee_reflection, trait_resist_modifier, COND_BEHIND, COND_CRIT,
};
use l2_cold_world_core::pk_drop::{
    pk_death_drop_allowed, pk_drop_configured_chance, pk_drop_enabled, pk_drop_item_chance,
    roll_pk_drop_plan, PkDeathDropContext, PkDropCandidate, PK_DROP_DEFAULT_CHANCE,
    PK_DROP_MAX_DROPS, PK_DROP_MIN_PK,
};
use l2_cold_world_core::resurrect::{
    clamp_resurrection_percent, pet_resurrect_recovery_percent, resurrect_recovery_percent,
};
use l2_cold_world_core::rng::SliceRng;
use l2_combat_verified::melee_reflection_split;
use l2_geodata_core::{
    region_x_of, region_y_of, DynamicBarriers, GeodataWorld, LosOutcome, RegionData,
    WalkStraightOutcome,
};
use l2_hot_combat_core::effects::{
    check_effect_displacement, included_in_buff_count, select_slot_evictions, EffectKind,
    EffectStackMeta, BUFF_LIMIT, DEBUFF_RESERVED_SLOTS,
};
use l2_hot_combat_core::{
    c4_additive_melee_reflection, c4_blow_crit_chance_pct, c4_blow_land_chance_with_mode,
    c4_blow_raw_damage, c4_blow_roll_shield, c4_blow_shield_chances, cast_break_chance_pct,
    cast_break_rolls, is_behind_target, is_facing, position_context,
};
use l2_items_core::multisell::{is_taxable_ingredient, ADENA_ITEM_ID};
use l2_siege_core::tax::{
    display_price, effective_tax_pct, purchase_charge, tax_limit_pct, tax_quote,
};
use l2_skills_core::skill_enchant::{
    enchant_scaling, enchant_step_learn_level, skill_enchant_exp_cost, skill_enchant_sp_cost,
    skill_enchant_success_rate_pct, SkillEnchantRoute, MIN_SKILL_ENCHANT_PLAYER_LEVEL,
    SECRET_BOOK_OF_GIANTS_ITEM_ID, SKILL_ENCHANT_MAX_STEP,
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
    PK_DROP_DEFAULT_CHANCE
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
fn default_route() -> String {
    "power".to_string()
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
        #[serde(default = "default_route")]
        route: String,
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
            is_crit,
            is_magic,
            cancel_add,
            men,
            roll,
        } => {
            require_finite("damage", *damage)?;
            require_finite("target_max_hp", *target_max_hp)?;
            require_finite("cancel_add", *cancel_add)?;
            if let Some(r) = *roll {
                require_finite("roll", r)?;
            }
            let c4_chance_pct = c4_cast_break_chance_pct(
                *damage,
                *target_max_hp,
                *target_level,
                *attacker_level,
                *is_crit,
                *is_magic,
                *cancel_add,
            );
            let hot_chance_pct = cast_break_chance_pct(*damage, *men, *cancel_add);
            require_finite("c4_chance_pct", c4_chance_pct)?;
            require_finite("hot_chance_pct", hot_chance_pct)?;
            // `roll` is standardized in unit [0.0, 1.0); c4_cast_break_rolls expects [0.0, 100.0).
            let c4_rolls = roll.map(|r| {
                c4_cast_break_rolls(
                    *damage,
                    *target_max_hp,
                    *target_level,
                    *attacker_level,
                    *is_crit,
                    *is_magic,
                    *cancel_add,
                    r * 100.0,
                )
            });
            let hot_rolls = roll.map(|r| cast_break_rolls(*damage, *men, *cancel_add, r));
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
            let eff_pk_chance = pk_drop_configured_chance(*pk_drop_chance);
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
                let picked = roll_pk_drop_plan(&pk_cands, eff_pk_chance, &mut rng);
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
                    "bag": pk_drop_item_chance(false, false),
                    "equipped_armor": pk_drop_item_chance(true, false),
                    "equipped_weapon": pk_drop_item_chance(true, true),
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
            const PET_RESURRECT_2179_EFFECT_POWER: f64 = 200.0;
            let wit_scaled_pct = calc_resurrect_restore_pct(*base_restore_pct, *wit);
            let pet_wit_scaled_pct = pet_resurrect_recovery_percent(*base_restore_pct, *wit);
            let skill_recovery_pct = match *skill_id {
                Some(2179) if *skill_level == 1 => Some(pet_resurrect_recovery_percent(
                    PET_RESURRECT_2179_EFFECT_POWER,
                    *wit,
                )),
                Some(sid) => {
                    let resolved = resurrect_recovery_percent(sid, *skill_level, *wit).ok_or_else(
                        || format!("unknown resurrect skill_id={sid} level={skill_level}"),
                    )?;
                    Some(resolved)
                }
                None => None,
            };
            let restore_pct = if let Some(pct) = skill_recovery_pct {
                pct
            } else if *is_scroll {
                clamp_resurrection_percent(*base_restore_pct)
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
            let stat_resist_multiplier =
                debuff_stat_resist_multiplier(resist_stat_code, *target_base_stat);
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
                        displaced_indices = disp;
                        let disp_set: HashSet<usize> = displaced_indices.iter().copied().collect();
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
                display_price(*base_price, *tax_rate_pct, limit)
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
        } => {
            let parsed_route = match route.trim().to_ascii_lowercase().as_str() {
                "power" | "time" | "chance" => SkillEnchantRoute::Power,
                "cost" => SkillEnchantRoute::Cost,
                other => {
                    return Err(format!(
                        "invalid skill_enchant_prob route '{other}' (expected power or cost)"
                    ));
                }
            };
            let eligible_level = *player_level >= MIN_SKILL_ENCHANT_PLAYER_LEVEL
                && (1..=SKILL_ENCHANT_MAX_STEP).contains(enchant_level);
            let learn_tier_level = enchant_step_learn_level(*enchant_level);
            let raw_clamped_success_rate_pct =
                skill_enchant_success_rate_pct(*enchant_level, *player_level);
            let success_rate_pct = if eligible_level {
                raw_clamped_success_rate_pct
            } else {
                0
            };
            let sp_cost = skill_enchant_sp_cost(*enchant_level);
            let exp_cost = skill_enchant_exp_cost(*enchant_level);
            let wire_level =
                parsed_route.wire_level((*enchant_level).clamp(1, SKILL_ENCHANT_MAX_STEP));
            let scaling = enchant_scaling(wire_level);
            Ok(serde_json::json!({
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
        assert_eq!(ds_melee["cold_target_damage"], 800.0);
        assert_eq!(ds_melee["cold_reflected"], 150.0);
        assert_eq!(ds_melee["verified_out_damage"], 800);
        assert_eq!(ds_melee["verified_reflected"], 150);
        let ds_bow = &resp.results[1].output;
        assert_eq!(ds_bow["hot_reflected"], 0);
        assert_eq!(ds_bow["verified_reflected"], 0);

        // 2. cast_break
        assert!(resp.results[2].output["c4_chance_pct"].as_f64().unwrap() > 30.0);
        assert!(resp.results[2].output["hot_chance_pct"].as_f64().unwrap() > 20.0);
        assert_eq!(resp.results[3].output["c4_chance_pct"], 0.0);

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
        assert_eq!(resp.results[17].output["success_rate_pct"], 97);
        assert_eq!(resp.results[17].output["sp_cost"], 250_000);
        assert_eq!(resp.results[17].output["exp_cost"], 3_060_000);
        assert_eq!(resp.results[18].output["eligible_level"], false);
        assert_eq!(resp.results[18].output["success_rate_pct"], 0);
    }

    #[test]
    fn regression_fixes_cast_break_damage_shield_death_drop_resurrect_debuff_buff_and_non_finite() {
        let dir = Path::new(".");

        // CastBreak unit [0.0, 1.0) roll scale for both c4_cast_break_rolls and hot cast_break_rolls.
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
        assert_eq!(cb_resp.results[0].output["c4_chance_pct"], 36.0);
        assert_eq!(cb_resp.results[0].output["c4_rolls"], false);
        assert_eq!(cb_resp.results[0].output["hot_rolls"], false);
        assert_eq!(cb_resp.results[1].output["c4_rolls"], true);
        assert_eq!(cb_resp.results[1].output["hot_rolls"], true);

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
        assert_eq!(ds_resp.results[0].output["verified_out_damage"], 0);
        assert_eq!(ds_resp.results[0].output["verified_reflected"], 1_000_000);
        assert_eq!(ds_resp.results[0].output["hot_reflected"], i32::MAX);

        // DeathDrop maps pk_dropped_indices back to original candidates indices + emits pk_dropped_item_ids.
        let dd_req = serde_json::json!({
            "queries": [{
                "id": "dd_ineligible_first",
                "kind": "death_drop",
                "karma": 500,
                "pk_count": 6,
                "level": 50,
                "candidates": [
                    { "item_id": 2001, "eligible": false, "equipped": false, "is_weapon": false },
                    { "item_id": 2002, "eligible": true, "equipped": false, "is_weapon": false }
                ],
                "rolls": [0.01, 0.01]
            }]
        });
        let dd_resp = eval_formulas_json(&dd_req.to_string(), dir).expect("dd eval");
        assert_eq!(dd_resp.results[0].output["pk_dropped_indices"], serde_json::json!([1]));
        assert_eq!(dd_resp.results[0].output["pk_dropped_item_ids"], serde_json::json!([2002]));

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
}
