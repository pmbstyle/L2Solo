#![forbid(unsafe_code)]
//! Static Chronicle 4 world datapack loader for `l2-server`.
//!
//! Reads JSON templates, vitals curves, experience thresholds, starter spawns,
//! starter inventories, and item catalogs from `data/` using [`crate::json`]
//! and populates an [`Arc<StaticWorldData>`] alongside spawn/starter/wire metadata.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use l2_cold_world_core::rng::js_round;
use l2_hot_combat_core::{is_undead_trait, AbnormalResistMods, DamageModifierStats, EffectStatModifiers};
use l2_items_core::equipment_skills::weapon_sa_hp_drain_correction;
use l2_items_core::extractable_items::{parse_extractable_csv, ExtractableEntry};
use l2_items_core::recipe_items::{parse_recipes_csv, RecipeEntry};
use l2_world_data::{
    ClassTemplate, ClassVitals, DropGroup, DropItemEntry, ExperienceTable, ItemTemplate,
    ItemTextMeta, RawNpcRewardInput, RevitalizeTable, StaticWorldData, ADENA_ITEM_ID,
    ITEM_FLAG_CONSUMABLE, ITEM_FLAG_QUEST, ITEM_FLAG_STACKABLE, ITEM_FLAG_STACKABLE_STRICT,
    ITEM_RANK_A, ITEM_RANK_B, ITEM_RANK_C, ITEM_RANK_D, ITEM_RANK_NONE, ITEM_RANK_S,
};

use crate::json::{parse_json, JsonValue};

/// Canonical Chronicle 4 CON percentage modifiers (`index = clamp(floor(CON), 1, 99)`).
const CON_BONUS_PCT: [i16; 100] = [
    -54, -54, -53, -52, -50, -49, -47, -46, -44, -42, -41, -39, -37, -35, -33, -31, -29, -27, -25,
    -23, -20, -18, -15, -13, -10, -7, -5, -2, 1, 4, 7, 10, 14, 17, 21, 24, 28, 32, 36, 40, 44, 48,
    53, 58, 62, 67, 72, 77, 83, 88, 94, 100, 106, 112, 118, 125, 131, 138, 145, 153, 160, 168, 176,
    184, 193, 202, 211, 220, 230, 240, 250, 260, 271, 282, 294, 306, 318, 330, 343, 356, 370, 384,
    399, 414, 429, 445, 461, 478, 496, 513, 532, 551, 570, 590, 611, 633, 654, 677, 700, 724,
];

/// Canonical Chronicle 4 MEN percentage modifiers (`index = clamp(floor(MEN), 1, 99)`).
const MEN_BONUS_PCT: [i16; 100] = [
    1, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 12, 13, 14, 15, 16, 17, 19, 20, 21, 22, 23, 25, 26, 27, 28,
    30, 31, 32, 34, 35, 36, 38, 39, 40, 42, 43, 45, 46, 48, 49, 50, 52, 53, 55, 57, 58, 60, 61, 63,
    65, 66, 68, 70, 71, 73, 75, 76, 78, 80, 82, 84, 85, 87, 89, 91, 93, 95, 97, 99, 101, 103, 105,
    107, 109, 111, 113, 115, 117, 120, 122, 124, 126, 129, 131, 133, 135, 138, 140, 143, 145, 147,
    150, 152, 155, 158, 160, 163, 165, 168,
];

/// 3D world spawn coordinate for a starter class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpawnPoint {
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
}

/// Starter inventory item definition from `Templates/Items/items.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StarterItemSpec {
    pub self_id: u32,
    pub name: String,
    pub amount: i64,
    pub equipped: bool,
}

/// Movement, carry-weight, template vitals, and collision metadata for a character class.
#[derive(Debug, Clone, PartialEq)]
pub struct ClassMotionMeta {
    pub class_name: String,
    pub walk_speed: i32,
    pub run_speed: i32,
    pub swim_speed: i32,
    pub max_hp: f64,
    pub max_mp: f64,
    pub max_load: f64,
    pub radius: f64,
    pub size: f64,
    pub female_radius: f64,
    pub female_size: f64,
    pub is_crafter: bool,
}

impl ClassMotionMeta {
    /// Resolve the collision cylinder `(radius, height)` for the character's sex
    /// (`1` = female, otherwise male).
    #[inline]
    pub fn collision_for_sex(&self, sex: i32) -> (f64, f64) {
        if sex == 1 {
            (self.female_radius, self.female_size)
        } else {
            (self.radius, self.size)
        }
    }
}

/// Per-level numeric attributes for a skill (`data/Skills/*/*.json`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkillLevelDef {
    pub level: i32,
    pub power: f64,
    pub mp: f64,
    pub mp_consume1: f64,
    pub mp_consume2: f64,
    pub hp: f64,
    pub magic_level: Option<i32>,
    pub item_id: i32,
    pub item_count: i32,
    pub item_count_ot: i32,
    pub npc_id: u32,
    pub reuse: Option<i32>,
}

/// Skill definition metadata loaded from `data/Skills/{Active,Passive,Switch}`.
#[derive(Debug, Clone, PartialEq)]
pub struct SkillDef {
    pub self_id: u32,
    pub name: String,
    pub passive: bool,
    pub spell: bool,
    pub distance: i32,
    pub hit_time: i32,
    pub reuse: i32,
    pub buff: i32,
    pub summon_total_life_time: u64,
    pub summon_time_lost_idle: u64,
    pub summon_time_lost_active: u64,
    pub summon_item_id_ot: i32,
    pub summon_item_consume_steps: u32,
    pub summon_is_cubic: bool,
    pub summon_activation_time_s: u32,
    pub summon_activation_chance: u32,
    pub summon_save_cubic_on_exit: bool,
    pub levels: Vec<i32>,
    pub level_defs: Vec<SkillLevelDef>,
}

impl SkillDef {
    /// Resolve the exact matching level or greatest defined level `<= requested`
    /// (mirrors `SkillRankIndex.findOrLastEligible`).
    pub fn resolve_level(&self, requested: i32) -> Option<i32> {
        self.levels
            .iter()
            .copied()
            .filter(|&lv| lv <= requested)
            .max()
    }

    /// Resolve the full level definition for the exact matching level or greatest
    /// defined level `<= requested`.
    pub fn resolve_level_def(&self, requested: i32) -> Option<&SkillLevelDef> {
        self.level_defs
            .iter()
            .filter(|lv| lv.level <= requested)
            .max_by_key(|lv| lv.level)
    }
}

/// Single level entry inside a class skill tree (`data/Skills/Tree/tree.json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkillTreeLevel {
    pub level: i32,
    pub p_level: i32,
    pub sp: i64,
}

/// Skill entry for a class in `data/Skills/Tree/tree.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillTreeEntry {
    pub self_id: u32,
    pub name: String,
    pub levels: Vec<SkillTreeLevel>,
}

/// Starter hotbar shortcut template (`data/Templates/Shortcuts/shortcuts.json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShortcutTemplate {
    pub id: i32,
    pub kind: i32,
    pub slot: i32,
    pub unknown: i32,
}

/// Provisioned level-1 skill row computed from class skill tree + skill definitions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StarterSkillSpec {
    pub self_id: u32,
    pub name: String,
    pub passive: bool,
    pub level: i32,
}

/// Item protocol/wire metadata retained alongside [`ItemTemplate`].
#[derive(Debug, Clone, PartialEq)]
pub struct ItemWireMeta {
    pub self_id: u32,
    pub name: String,
    pub class1: i16,
    pub class2: i16,
    pub slot: u32,
    pub stackable: bool,
    pub mass: f64,
    pub price: f64,
}

/// Passive part of one C4 weapon special ability (`data/Items/weapon_sa.json`).
///
/// Mirrors `C4WeaponSA.effect`: the base passive skill stats plus inline
/// modifiers and conditional blocks (dual-sword +4 bonuses, Rsk. HP thresholds).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WeaponSaDef {
    pub name: String,
    pub passive_skill_id: Option<i32>,
    pub passive_level: Option<i32>,
    pub stats: Vec<(String, f64)>,
    pub conditional_stats: Vec<WeaponSaConditionalStat>,
    /// Optional cone attack angle in degrees (`attackAngle`, e.g., Wide Blow 180°).
    pub attack_angle: Option<f64>,
    /// Optional bow Cheap Shot SA `(reduced_mp, chance_pct)`.
    pub cheap_shot: Option<(i64, f64)>,
}

/// One condition-guarded stat block of a weapon SA passive.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WeaponSaConditionalStat {
    /// Applies while `hp / maxHp * 100 <= hp_at_most`.
    pub hp_at_most: Option<f64>,
    /// Enchant threshold for dual-sword bonuses (`minEnchantLevel`).
    pub min_enchant_level: i32,
    pub stats: Vec<(String, f64)>,
}

/// Shared Chronicle 4 NPC template loaded from `data/Npcs/*.json` (`Arc`-shared across spawns).
#[derive(Debug, Clone, PartialEq)]
pub struct NpcTemplate {
    pub self_id: u32,
    pub display_id: Option<u32>,
    pub kind: String,
    pub name: String,
    pub title: String,
    pub level: i32,
    pub hostile: bool,
    pub raid_boss: bool,
    pub base_str: i32,
    pub base_dex: i32,
    pub base_con: i32,
    pub base_int: i32,
    pub base_wit: i32,
    pub base_men: i32,
    pub p_atk: f64,
    pub p_atk_rnd: f64,
    pub p_def: f64,
    pub m_atk: f64,
    pub m_def: f64,
    pub accur: f64,
    pub evasion: f64,
    pub crit: f64,
    pub atk_spd: i32,
    pub cast_spd: i32,
    pub atk_radius: i32,
    pub walk_spd: i32,
    pub run_spd: i32,
    pub max_hp: f64,
    pub max_mp: f64,
    pub rev_hp: f64,
    pub rev_mp: f64,
    pub corpse_time_ms: u64,
    pub radius: f64,
    pub size: f64,
    pub weapon: i32,
    pub shield: i32,
    pub armor: i32,
    pub reuse_time: i32,
    pub exp: f64,
    pub sp: i64,
    /// Permanent C4 Strong Type `maxHpMul` (1.0 when the NPC has none).
    /// Hot NPC spawn applies it to `max_hp` via [`NpcTemplate::effective_max_hp`];
    /// `Npc.fetchAcquiredExp` / `fetchRewardSp` multiply the template EXP/SP
    /// by this before the level-gap factor is applied.
    pub strong_type_max_hp_mul: f64,
    /// Bound Strong Type passive skill IDs (`4303..=4311`), sorted and deduplicated,
    /// read by `l2_siege_core::manor::harvest_items`.
    pub strong_type_skill_ids: Vec<i32>,
    /// C4 NPC trait race string (`traits.race`, e.g. `undead`, `animal`);
    /// read by `HitRules.raceStat` through `Attack.hitModifier`.
    pub race: String,
    pub undead: bool,
    /// Permanent target/PvP modifier stats resolved from the NPC's passive
    /// skill bindings (`NpcSkills.passiveSkillsFor`): weapon/element
    /// vulnerabilities such as 4274 bluntWpnVuln and 4276 bowWpnVuln, plus any
    /// attacker target bonuses a bound passive carries. Active NPC effects are
    /// merged at hit time.
    pub passive_damage_modifiers: DamageModifierStats,
    /// Permanent abnormal vulnerability and rate-limit flags resolved from the
    /// NPC's passive skill bindings (e.g. `4045`, `4122`).
    pub passive_abnormal_mods: AbnormalResistMods,
}

impl NpcTemplate {
    /// Returns `true` when the NPC is attackable (`Monster` or `Boss`), matching `Model/Npc.js::fetchAttackable`.
    #[inline]
    pub fn is_attackable(&self) -> bool {
        self.kind == "Monster" || self.kind == "Boss"
    }

    /// Returns `true` when the NPC can die (`Monster`, `Boss`, `Summon`, or `Pet`), matching `Model/Npc.js::fetchIsKillable`.
    #[inline]
    pub fn is_killable(&self) -> bool {
        self.is_attackable() || self.kind == "Summon" || self.kind == "Pet"
    }

    /// Pre-cutover `Npc.fetchMaxHp`: `Math.max(1, Math.round(base * maxHpMul + maxHpAdd))`.
    ///
    /// C4 NPC skill bindings carry no permanent `maxHpAdd` (skill 211 is the only
    /// `maxHpAdd` passive and is not bound to an NPC), so the Strong Type rule is
    /// `max(1, Math.round(base * maxHpMul + 0))`. The product is rounded in f64
    /// exactly like JavaScript before the hot `f32` snapshot receives an integer
    /// HP value, so a 0.5x tie such as `1279 * 0.5 = 639.5` becomes `640` instead
    /// of being truncated. Non-positive/non-finite multipliers fall back to 1.0,
    /// matching `NpcSkills.maxHpMultiplierFor`'s positive-only accumulation.
    #[inline]
    pub fn effective_max_hp(&self) -> f64 {
        let max_hp_mul = if self.strong_type_max_hp_mul.is_finite()
            && self.strong_type_max_hp_mul > 0.0
        {
            self.strong_type_max_hp_mul
        } else {
            1.0
        };
        js_round(self.max_hp * max_hp_mul).max(1.0)
    }

    /// C4 client display template ID (`(displayId ?? selfId) + 1_000_000`).
    #[inline]
    pub fn disp_self_id(&self) -> i32 {
        (self.display_id.unwrap_or(self.self_id) as i32).wrapping_add(1_000_000)
    }
}

/// C4 NPC clan metadata (`npcs.json` `clan.clanName` / `clan.helpRadius`)
/// used by social aggro assistance and clan-aware NPC rules.
#[derive(Debug, Clone, Default)]
pub struct NpcClanMeta {
    pub clan_name: String,
    pub help_radius: f64,
}

/// Explicit spawn coordinate from `data/Npcs/Spawns/*.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NpcSpawnCoord {
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub head: i32,
}

/// Polygon vertex and vertical range for territory-bounded NPC spawns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NpcTerritoryBound {
    pub loc_x: i32,
    pub loc_y: i32,
    pub min_z: i32,
    pub max_z: i32,
}

/// Day/night spawn period from `data/Npcs/Spawns/*.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SpawnPeriod {
    #[default]
    Always,
    Day,
    Night,
}

/// Single NPC spawn rule within a territory (`data/Npcs/Spawns/*.json`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcSpawnDef {
    pub self_id: u32,
    pub name: String,
    pub coords: Vec<NpcSpawnCoord>,
    pub total: u32,
    pub respawn_sec: u32,
    pub bias_sec: u32,
    pub period: SpawnPeriod,
}

/// Territory spawn area containing bounds and one or more spawn rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcSpawnArea {
    pub self_id: String,
    pub bounds: Vec<NpcTerritoryBound>,
    pub spawns: Vec<NpcSpawnDef>,
}

/// Mutually exclusive `random_spawn` maker group (`data/Npcs/Spawns/c4_random_spawn_chests.json`).
///
/// Up to `maximum_npc` simultaneous instances are kept alive/pending across `candidates`
/// (e.g. Treasure Box vs Mimic), re-rolling among eligible candidates on respawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RandomSpawnGroupDef {
    pub self_id: String,
    pub maximum_npc: u32,
    pub bounds: Vec<NpcTerritoryBound>,
    pub candidates: Vec<NpcSpawnDef>,
}

/// Static minion spawn group for a Grand Boss, raid boss, or group leader.
#[derive(Debug, Clone)]
pub struct MinionGroupDef {
    pub boss_id: u32,
    pub minion_id: u32,
    pub min: u32,
    pub max: u32,
    pub respawn_ms: u64,
    pub respawn_jitter_ms: u64,
    pub coords: Vec<NpcSpawnCoord>,
    pub offsets: Vec<NpcSpawnCoord>,
    pub passive: bool,
}

/// Error returned while loading static C4 world data from disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataLoadError {
    Io { path: PathBuf, message: String },
    Json { path: PathBuf, message: String },
    InvalidSchema { path: PathBuf, message: String },
}

impl fmt::Display for DataLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, message } => {
                write!(f, "failed to read '{}': {}", path.display(), message)
            }
            Self::Json { path, message } => {
                write!(f, "invalid JSON in '{}': {}", path.display(), message)
            }
            Self::InvalidSchema { path, message } => {
                write!(f, "invalid data schema in '{}': {}", path.display(), message)
            }
        }
    }
}

impl std::error::Error for DataLoadError {}

/// Dimensional Diamond exchange recipe (`data/Items/dimensional_diamond_exchanges.json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiamondExchangeRecipe {
    pub item_id: u32,
    pub cost: i64,
}

/// Per-seed manor configuration loaded from `data/World/c4_castle_services.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManorSeedDef {
    pub seed_id: i32,
    pub crop_id: i32,
    pub mature_id: i32,
    pub reward1_id: i32,
    pub reward2_id: i32,
    pub seed_limit: i64,
    pub crop_limit: i64,
}

/// Per-castle manor catalog loaded from `data/World/c4_castle_services.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManorCastleDef {
    pub castle_id: u32,
    pub manor_npc_ids: Vec<u32>,
    pub seeds: Vec<ManorSeedDef>,
}

impl ManorCastleDef {
    pub fn seed_by_id(&self, seed_id: i32) -> Option<&ManorSeedDef> {
        self.seeds.iter().find(|s| s.seed_id == seed_id)
    }

    pub fn crop_by_id(&self, crop_id: i32) -> Option<&ManorSeedDef> {
        self.seeds.iter().find(|s| s.crop_id == crop_id)
    }
}

/// Per-NPC town gatekeeper destination loaded from `data/World/c4_teleports.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatekeeperDestDef {
    pub id: u32,
    pub name: String,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub price: i64,
    pub list: String,
}

/// Per-NPC Noblesse teleport destination supporting Gate Pass (`6651`) or Adena (`57`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoblesseDestDef {
    pub id: u32,
    pub name: String,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub adena_price: i64,
    pub pass_item_id: u32,
    pub pass_cost: i64,
}

/// Quick Noblesse Gate Pass teleport destination (`noble-1`..`noble-5`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyNoblesseDestDef {
    pub id: u32,
    pub name: String,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub pass_item_id: u32,
    pub pass_cost: i64,
}

/// Town/tower/outpost gatekeeper teleport lists loaded from `data/World/c4_teleports.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TownGatekeeperDef {
    pub npc_id: u32,
    pub destinations: Vec<GatekeeperDestDef>,
    pub noblesse_town: Vec<NoblesseDestDef>,
    pub noblesse_field: Vec<NoblesseDestDef>,
    pub noblesse_ssq: Vec<NoblesseDestDef>,
}

impl TownGatekeeperDef {
    pub fn destination(&self, dest_id: u32) -> Option<&GatekeeperDestDef> {
        self.destinations.iter().find(|d| d.id == dest_id)
    }

    pub fn has_noblesse_lists(&self) -> bool {
        !self.noblesse_town.is_empty()
            || !self.noblesse_field.is_empty()
            || !self.noblesse_ssq.is_empty()
    }

    pub fn noblesse_list(&self, category: &str) -> Option<&[NoblesseDestDef]> {
        match category {
            "town" => Some(&self.noblesse_town),
            "field" => Some(&self.noblesse_field),
            "ssq" => Some(&self.noblesse_ssq),
            _ => None,
        }
    }
}

/// Cruma Tower teleport destination entry loaded from `data/World/c4_teleports.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrumaRouteDestDef {
    pub id: u32,
    pub name: String,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub price: i64,
}

/// Cruma Tower gatekeeper definition loaded from `data/World/c4_teleports.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrumaGatekeeperDef {
    pub npc_id: u32,
    pub title: String,
    pub routes: Vec<CrumaRouteDestDef>,
}

/// Seven Signs Ziggurat teleport endpoint loaded from `data/World/c4_teleports.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZigguratEndpointDef {
    pub npc_id: u32,
    pub dungeon_name: String,
    pub outside: bool,
    pub seal: u8,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
}

/// Grand Boss lair entry portal loaded from `data/World/c4_teleports.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrandBossLairDef {
    pub npc_id: u32,
    pub key: String,
    pub boss_id: u32,
    pub item_id: u32,
    pub item_count: i64,
    pub item_name: String,
    pub npc_title: String,
    pub boss_name: String,
    pub lair_name: String,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
}

/// Single route inside a data-driven special teleporter list (`data/World/c4_teleports.json`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecialTeleportRouteDef {
    pub id: u32,
    pub name: String,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub price: i64,
    pub item_id: Option<u32>,
    pub item_count: i64,
}

/// Special teleporter list (Dimension Vertex, event teleporter, Adventurer's Guide, ally routes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecialTeleporterDef {
    pub npc_id: u32,
    pub category: String,
    pub list: String,
    pub routes: Vec<SpecialTeleportRouteDef>,
}

/// Data-driven C4 teleport catalog loaded from `data/World/c4_teleports.json`.
#[derive(Debug, Clone, Default)]
pub struct TeleportCatalog {
    pub town_gatekeepers: HashMap<u32, TownGatekeeperDef>,
    pub legacy_noblesse: Vec<LegacyNoblesseDestDef>,
    pub cruma_tower: HashMap<u32, CrumaGatekeeperDef>,
    pub ziggurats: HashMap<u32, ZigguratEndpointDef>,
    pub grand_boss_lairs: Vec<GrandBossLairDef>,
    pub special_teleporters: HashMap<u32, Vec<SpecialTeleporterDef>>,
}

impl TeleportCatalog {
    #[inline]
    pub fn town_gatekeeper(&self, npc_id: u32) -> Option<&TownGatekeeperDef> {
        self.town_gatekeepers.get(&npc_id)
    }

    #[inline]
    pub fn cruma_gatekeeper(&self, npc_id: u32) -> Option<&CrumaGatekeeperDef> {
        self.cruma_tower.get(&npc_id)
    }

    #[inline]
    pub fn ziggurat(&self, npc_id: u32) -> Option<&ZigguratEndpointDef> {
        self.ziggurats.get(&npc_id)
    }

    #[inline]
    pub fn legacy_noblesse_by_id(&self, id: u32) -> Option<&LegacyNoblesseDestDef> {
        self.legacy_noblesse.iter().find(|d| d.id == id)
    }

    #[inline]
    pub fn grand_boss_lair_by_npc(&self, npc_id: u32) -> Option<&GrandBossLairDef> {
        self.grand_boss_lairs.iter().find(|g| g.npc_id == npc_id)
    }

    #[inline]
    pub fn special_teleporters_for_npc(&self, npc_id: u32) -> Option<&[SpecialTeleporterDef]> {
        self.special_teleporters.get(&npc_id).map(Vec::as_slice)
    }

    #[inline]
    pub fn special_teleporter(&self, npc_id: u32, list: &str) -> Option<&SpecialTeleporterDef> {
        self.special_teleporters
            .get(&npc_id)?
            .iter()
            .find(|s| s.list == list)
    }

    #[inline]
    pub fn special_route(
        &self,
        npc_id: u32,
        list: &str,
        route_id: u32,
    ) -> Option<(&SpecialTeleporterDef, &SpecialTeleportRouteDef)> {
        let def = self.special_teleporter(npc_id, list)?;
        let route = def.routes.iter().find(|r| r.id == route_id)?;
        Some((def, route))
    }

    #[inline]
    pub fn grand_boss_lair_by_key(&self, npc_id: u32, key: &str) -> Option<&GrandBossLairDef> {
        self.grand_boss_lairs
            .iter()
            .find(|g| g.npc_id == npc_id && g.key == key)
    }
}

/// Gatekeeper Dimensional Diamond exchange catalog (`data/Items/dimensional_diamond_exchanges.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiamondExchangeTable {
    pub npcs: HashSet<u32>,
    pub recipes: Vec<DiamondExchangeRecipe>,
}

/// Per-level C4 pet stats from `data/Pets/c4-stats.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct PetLevelStats {
    pub npc_id: u32,
    pub level: i32,
    pub exp: i64,
    pub max_hp: f64,
    pub max_mp: f64,
    pub p_atk: f64,
    pub p_def: f64,
    pub m_atk: f64,
    pub m_def: f64,
    pub accur: f64,
    pub evasion: f64,
    pub critical: i32,
    pub run_spd: i32,
    pub atk_spd: i32,
    pub cast_spd: i32,
    pub max_feed: i32,
    pub feed_battle: i32,
    pub feed_normal: i32,
    pub rev_hp: f64,
    pub rev_mp: f64,
}

/// Pet collision cylinder dimensions from `data/Pets/c4-collision.json`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PetCollision {
    pub radius: f64,
    pub size: f64,
}

/// Loaded C4 pet level stats, EXP tables, collision radii, and pet skills.
#[derive(Debug, Clone, Default)]
pub struct PetCatalog {
    /// Sorted ascending by level for each pet `npc_id`.
    pub stats_by_npc: HashMap<u32, Vec<PetLevelStats>>,
    /// Sorted `(level, exp)` rows matching `l2_c4_rules_core::pet_rules::*`.
    pub exp_tables: HashMap<u32, Vec<(i64, i64)>>,
    pub collisions: HashMap<u32, PetCollision>,
    /// Pet skill definitions loaded from `data/Pets/c4-skills.json` (4710..=4718).
    pub skills: HashMap<u32, SkillDef>,
}

impl PetCatalog {
    /// Returns true if `npc_id` has stats rows in `data/Pets/c4-stats.json`.
    pub fn is_pet_npc(&self, npc_id: u32) -> bool {
        self.stats_by_npc.contains_key(&npc_id)
    }

    /// Returns stats row for `(npc_id, level)`, clamping to the nearest row.
    pub fn stats_for(&self, npc_id: u32, level: i32) -> Option<&PetLevelStats> {
        let rows = self.stats_by_npc.get(&npc_id)?;
        if rows.is_empty() {
            return None;
        }
        if let Ok(idx) = rows.binary_search_by_key(&level, |r| r.level) {
            return rows.get(idx);
        }
        rows.iter()
            .rev()
            .find(|r| r.level <= level)
            .or_else(|| rows.first())
    }

    /// Returns the sorted `(level, exp)` table for `npc_id`.
    pub fn exp_table(&self, npc_id: u32) -> Option<&[(i64, i64)]> {
        self.exp_tables.get(&npc_id).map(Vec::as_slice)
    }

    /// Returns the EXP threshold for the next level above `level` (or `exp` if max).
    pub fn exp_next(&self, npc_id: u32, level: i32) -> i64 {
        let Some(rows) = self.stats_by_npc.get(&npc_id) else {
            return 0;
        };
        if let Some(next) = rows.iter().find(|r| r.level == level + 1) {
            return next.exp;
        }
        rows.last().map(|r| r.exp).unwrap_or(0)
    }

    /// Returns collision metadata for `npc_id`, if present.
    pub fn collision_for(&self, npc_id: u32) -> Option<PetCollision> {
        self.collisions.get(&npc_id).copied()
    }

    /// Default starting level for newly created pet control items.
    pub fn default_initial_level(npc_id: u32, owner_level: i32) -> i32 {
        match npc_id {
            12077 => 15,
            12311 | 12312 | 12313 => 35,
            12526 | 12527 | 12528 => 55,
            12564 => owner_level.clamp(1, 81),
            12780 | 12781 | 12782 => 24,
            _ => 1,
        }
    }

    /// Canonical C4 pet skill level from the pet's current level.
    pub fn skill_level(pet_level: i32) -> i32 {
        let lvl = pet_level.max(1);
        (lvl / 10 + if lvl >= 70 { (lvl - 65) / 10 } else { 0 }).max(1)
    }

    /// Resolves a pet skill (`data/Pets/c4-skills.json`) at the level matching `pet_level`.
    pub fn skill_def_and_level(
        &self,
        skill_id: u32,
        pet_level: i32,
    ) -> Option<(&SkillDef, &SkillLevelDef)> {
        let def = self.skills.get(&skill_id)?;
        let lv = def.resolve_level_def(Self::skill_level(pet_level))?;
        Some((def, lv))
    }
}

/// Fully loaded static C4 world catalog and protocol metadata.
/// Chronicle 4 first-profession branch map (`starter_class -> [first_prof_classes]`).
pub const FIRST_PROFESSION_OPTIONS: &[(u32, &[u32])] = &[
    (0, &[1, 4, 7]),
    (10, &[11, 15]),
    (18, &[19, 22]),
    (25, &[26, 29]),
    (31, &[32, 35]),
    (38, &[39, 42]),
    (44, &[45, 47]),
    (49, &[50]),
    (53, &[54, 56]),
];

/// Chronicle 4 second-profession branch map (`first_class -> [second_prof_classes]`).
const SECOND_PROFESSION_OPTIONS: &[(u32, &[u32])] = &[
    (1, &[2, 3]),
    (4, &[5, 6]),
    (7, &[8, 9]),
    (11, &[12, 13, 14]),
    (15, &[16, 17]),
    (19, &[20, 21]),
    (22, &[23, 24]),
    (26, &[27, 28]),
    (29, &[30]),
    (32, &[33, 34]),
    (35, &[36, 37]),
    (39, &[40, 41]),
    (42, &[43]),
    (45, &[46]),
    (47, &[48]),
    (50, &[51, 52]),
    (54, &[55]),
    (56, &[57]),
];

/// Parent class lookup walking third -> second -> first -> starter C4 tables.
pub fn parent_profession_class(class_id: u32) -> Option<u32> {
    if let Some(route) = l2_quest_core::third_profession::ROUTES
        .iter()
        .find(|route| u32::try_from(route.class_id).ok() == Some(class_id))
    {
        return u32::try_from(route.parent_class_id).ok();
    }
    for &(parent, options) in SECOND_PROFESSION_OPTIONS {
        if options.contains(&class_id) {
            return Some(parent);
        }
    }
    for &(starter, options) in FIRST_PROFESSION_OPTIONS {
        if options.contains(&class_id) {
            return Some(starter);
        }
    }
    None
}

/// Returns the full C4 class lineage from starter class to `class_id`
/// (root-to-leaf, deduped, max 4 entries). `data/Skills/Tree/tree.json` stores
/// only delta levels added at each profession tier, so skill/passive lookups
/// walk this chain.
pub fn class_lineage(class_id: u32) -> Vec<u32> {
    let mut chain = vec![class_id];
    let mut cur = class_id;
    for _ in 0..3 {
        match parent_profession_class(cur) {
            Some(parent) if !chain.contains(&parent) => {
                chain.push(parent);
                cur = parent;
            }
            _ => break,
        }
    }
    chain.reverse();
    chain
}

/// Canonical Chronicle 4 female PC collision cylinder `(radius, height)` for a
/// base starter class or any class derived from it via [`class_lineage`].
pub fn c4_female_collision_for_class(class_id: u32) -> Option<(f64, f64)> {
    let base_id = class_lineage(class_id).into_iter().next().unwrap_or(class_id);
    match base_id {
        0 => Some((8.0, 23.5)),  // Human Fighter
        10 => Some((6.5, 22.5)), // Human Mystic
        18 => Some((7.5, 23.0)), // Elven Fighter
        25 => Some((7.5, 23.0)), // Elven Mystic
        31 => Some((7.0, 23.5)), // Dark Elven Fighter
        38 => Some((7.0, 23.5)), // Dark Elven Mystic
        44 => Some((7.0, 27.0)), // Orc Fighter
        49 => Some((8.0, 25.5)), // Orc Mystic
        53 => Some((5.0, 19.0)), // Dwarven Fighter
        _ => None,
    }
}

pub struct LoadedWorldData {
    pub static_world: Arc<StaticWorldData>,
    pub class_spawns: HashMap<u32, Vec<SpawnPoint>>,
    pub starter_items: HashMap<u32, Vec<StarterItemSpec>>,
    pub starter_shortcuts: HashMap<u32, Vec<ShortcutTemplate>>,
    pub skill_trees: HashMap<u32, Vec<SkillTreeEntry>>,
    /// Canonical C4 spellbook item id required to learn level 1 of a skill (`data/Skills/c4-skill-books.json`).
    pub skill_books: HashMap<u32, u32>,
    pub skill_defs: HashMap<u32, SkillDef>,
    pub class_motion: HashMap<u32, ClassMotionMeta>,
    pub item_wire: HashMap<u32, ItemWireMeta>,
    pub npc_templates: HashMap<u32, Arc<NpcTemplate>>,
    pub npc_spawns: Vec<NpcSpawnArea>,
    /// Fixed Seven Signs priest/guide/Mammon spawns (spawned only when `[SevenSigns] enabled`).
    pub seven_signs_npcs: Vec<NpcSpawnArea>,
    /// Seven Signs festival arena spawns and Mammon merchant/forge recipes (`data/World/c4_seven_signs.json`).
    pub seven_signs_catalog: SevenSignsCatalog,
    /// Castle manor catalogs (`data/World/c4_castle_services.json`).
    pub manor_castles: Vec<ManorCastleDef>,
    /// Fixed Manor Manager NPC spawns (`data/World/c4_castle_services.json`).
    pub manor_npcs: Vec<NpcSpawnArea>,
    pub html_pages: HashMap<String, String>,
    pub recipes_by_id: HashMap<i32, RecipeEntry>,
    pub recipes_by_item_id: HashMap<i32, RecipeEntry>,
    /// Extractable item containers (`data/ExtractableItems/extractable_items.csv`) keyed by item `selfId`.
    pub extractable_items: HashMap<u32, ExtractableEntry>,
    /// Gatekeeper Dimensional Diamond exchange catalog (`data/Items/dimensional_diamond_exchanges.json`).
    pub diamond_exchanges: DiamondExchangeTable,
    /// Weapon SA passive definitions keyed by item `selfId` (empty when the
    /// data directory has no `weapon_sa.json`).
    pub weapon_sa: HashMap<u32, WeaponSaDef>,
    /// C4 per-NPC aggro range (`data/Npcs/aggro-ranges.json`); missing ids fall
    /// back to the 500-unit default used by `NpcAggroRange`.
    pub npc_aggro_ranges: HashMap<u32, f32>,
    /// C4 NPC template ids excluded from idle wandering (`data/Npcs/wander-exclusions.json`).
    pub npc_wander_exclusions: HashSet<u32>,
    /// C4 per-NPC clan name and help radius (`npcs.json` `clan` block).
    pub npc_clans: HashMap<u32, NpcClanMeta>,
    /// C4 active combat skills bound to each NPC template.
    pub npc_combat_skills: HashMap<u32, Arc<[l2_world_data::NpcCombatSkill]>>,
    /// Raw C4 NPC skill level bindings keyed by `(npc_id, skill_id)` (includes support/ally skills).
    pub npc_skill_levels: HashMap<(u32, u32), i32>,
    /// C4 per-NPC AI class labels (`data/Npcs/ai.json`).
    pub npc_ai_types: HashMap<u32, String>,
    /// Raid-boss and grand-boss minion template ids from `data/Npcs/c4_raid_boss_minions.json`
    /// and `data/RaidBoss/c4_grand_bosses.json#minions` (excludes non-raid group-leader minions).
    pub raid_minion_ids: HashSet<u32>,
    /// Grand Boss, raid boss, and group-leader minion spawn groups keyed by leader template id.
    pub minion_groups: HashMap<u32, Vec<MinionGroupDef>>,
    /// Grand Boss ambient spawns (`data/RaidBoss/c4_grand_bosses.json#ambientSpawns`).
    pub grand_boss_ambient_spawns: Vec<NpcSpawnArea>,
    /// Dimensional Rift dynamic room spawn blueprints (`data/Npcs/Spawns/c4_dimensional_rift.json`).
    pub rift_room_spawns: Vec<NpcSpawnArea>,
    /// Four Sepulchers static keepers/ghosts and dynamic room/wave/boss/treasure blueprints (`data/Npcs/Spawns/c4_four_sepulchers.json`).
    pub sepulcher_spawns: Vec<NpcSpawnArea>,
    /// Seven Signs event-scoped dynamic spawn blueprints (`data/Npcs/Spawns/c4_ssq_dynamic.json`).
    pub ssq_dynamic_spawns: Vec<NpcSpawnArea>,
    /// Mutually exclusive `random_spawn` chest/mimic maker groups (`data/Npcs/Spawns/c4_random_spawn_chests.json`).
    pub random_spawn_chests: Vec<RandomSpawnGroupDef>,
    /// Dynamic siege/agit/on-demand/SSQ-emblem spawn blueprints (`data/Npcs/Spawns/c4_world_town_siege_extras.json`).
    pub dynamic_world_extra_spawns: Vec<NpcSpawnArea>,
    /// Trigger key (`spawnTrigger`) indexed by dynamic area `selfId`.
    pub dynamic_world_extra_triggers: HashMap<String, String>,
    /// C4 town and peace-zone polygons (`data/World/c4_town_zones.json`).
    pub zones: l2_world_data::zones::ZoneIndex,
    /// C4 water zone volumes (`data/World/c4_water_zones.json`).
    pub water_zones: Vec<l2_world_data::zones::WaterZone>,
    /// C4 explicit fishing place polygons (`data/World/c4_fishing_places.json`).
    pub fishing_places: Vec<FishingPlace>,
    /// C4 localized NPC/system string catalog (`data/World/fstrings.json`).
    pub fstrings: BTreeMap<u32, String>,
    /// C4 environmental zones (`data/World/c4_{damage,poison,swamp,mother_tree}_zones.json`).
    pub env_zones: l2_world_data::zones::EnvironmentalZones,
    /// C4 special rule zones (`data/World/c4_{no_restart,ssq,instant_skill}_zones.json`).
    pub special_zones: l2_world_data::zones::SpecialZones,
    /// C4 clan hall catalog (`data/ClanHalls/catalog.json`).
    pub clan_halls: Vec<ClanHallDef>,
    /// C4 clan hall doors catalog (`data/ClanHalls/doors.json`).
    pub clan_hall_doors: Vec<ClanHallDoorDef>,
    /// C4 clan hall support buff tiers (`data/ClanHalls/support.json`).
    pub clan_hall_support: HashMap<i64, Vec<ClanHallSupportBuff>>,
    /// C4 non-castle world doors (`data/World/{cruma,sepulcher,colosseum,valakas}_doors.json`).
    pub world_doors: Vec<WorldDoorDef>,
    /// C4 Garden of Eva timed doors (`data/World/garden_of_eva_doors.json`).
    pub garden_of_eva_doors: Vec<GardenOfEvaDoorDef>,
    /// C4 castle services catalog (`data/World/c4_castle_services.json`).
    pub castle_services: CastleServicesCatalog,
    /// C4 data-driven teleport catalog (`data/World/c4_teleports.json`).
    pub teleports: TeleportCatalog,
    /// C4 pet stats and collision catalog (`data/Pets/c4-stats.json`, `c4-collision.json`).
    pub pet_catalog: PetCatalog,
    /// C4 Henna symbol catalog (`data/Henna/c4-henna.json`).
    pub henna_by_symbol: HashMap<i32, l2_c4_rules_core::henna::HennaSymbol>,
    /// C4 Henna class equip trees (`data/Henna/c4-henna-trees.json`).
    pub henna_trees_by_class: HashMap<i32, Vec<i32>>,
}

/// One 3D polygon vertex of a C4 fishing place (`data/World/c4_fishing_places.json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FishingPlaceVertex {
    pub loc_x: i32,
    pub loc_y: i32,
    pub min_z: i32,
    pub max_z: i32,
}

/// C4 fishing place polygon and distribution metadata (`data/World/c4_fishing_places.json`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FishingPlace {
    pub id: u32,
    pub territory: Vec<FishingPlaceVertex>,
    pub limit_grid: i32,
    pub distribution_id: u32,
    pub place_type: String,
    pub maintain_distribution_time: u32,
}

/// C4 castle support buff entry loaded from `data/World/c4_castle_services.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastleSupportBuffDef {
    pub id: u32,
    pub level: i32,
    pub name: String,
    pub mp: i32,
}

/// C4 castle service NPC spawn entry loaded from `data/World/c4_castle_services.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastleServiceNpcDef {
    pub role: String,
    pub npc_id: u32,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub head: i32,
}

/// C4 castle gate toggle action loaded from `data/World/c4_castle_services.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastleGateActionDef {
    pub open: bool,
    pub door_ids: Vec<u32>,
    pub label: String,
}

/// C4 castle chamberlain teleport destination loaded from `data/World/c4_castle_services.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastleTeleportDestDef {
    pub id: u32,
    pub name: String,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub price: i64,
}

/// Per-castle service definition loaded from `data/World/c4_castle_services.json`.
#[derive(Debug, Clone, Default)]
pub struct CastleServiceDef {
    pub id: u32,
    pub mass_bounds: Option<[f64; 6]>,
    pub mass_arrival: Option<[i32; 5]>,
    pub throne: Option<(u32, i32, i32, i32)>,
    pub npcs: Vec<CastleServiceNpcDef>,
    pub gates: HashMap<u32, Vec<CastleGateActionDef>>,
    pub travel: HashMap<i32, Vec<CastleTeleportDestDef>>,
}

/// Castle services catalog loaded from `data/World/c4_castle_services.json`.
#[derive(Debug, Clone, Default)]
pub struct CastleServicesCatalog {
    pub support: HashMap<i32, Vec<CastleSupportBuffDef>>,
    pub castles: Vec<CastleServiceDef>,
}

impl CastleServicesCatalog {
    pub fn castle(&self, castle_id: u32) -> Option<&CastleServiceDef> {
        self.castles.iter().find(|c| c.id == castle_id)
    }

    pub fn role_castle_id(&self, role: &str, npc_self_id: u32) -> Option<u32> {
        self.castles
            .iter()
            .find(|c| {
                c.npcs
                    .iter()
                    .any(|n| n.role == role && n.npc_id == npc_self_id)
            })
            .map(|c| c.id)
    }
}

/// C4 Clan Hall door catalog entry loaded from `data/ClanHalls/doors.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClanHallDoorDef {
    pub id: u32,
    pub hall_id: i64,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub max_hp: i64,
}

/// Non-castle C4 world door entry (`data/World/{cruma,sepulcher,colosseum,valakas}_doors.json`).
#[derive(Debug, Clone, PartialEq)]
pub struct WorldDoorDef {
    pub id: u32,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub max_hp: i64,
    pub open_by_default: bool,
    pub bounds: Option<[f64; 6]>,
}

/// C4 Garden of Eva timed door definition (`data/World/garden_of_eva_doors.json`).
#[derive(Debug, Clone, PartialEq)]
pub struct GardenOfEvaDoorDef {
    pub id: u32,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub max_hp: i64,
    pub auto_open_delay_ms: u64,
    pub auto_close_delay_ms: u64,
    pub bounds: [f64; 6],
}

/// C4 Clan Hall catalog entry loaded from `data/ClanHalls/catalog.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClanHallDef {
    pub id: i64,
    pub name: String,
    pub town: String,
    pub grade: i64,
    pub auctionable: bool,
    pub minimum_bid: i64,
    pub weekly_rent: i64,
    pub spawn: (i32, i32, i32),
    pub bounds: Option<(i32, i32, i32, i32, i32, i32)>,
    pub manager_ids: Vec<u32>,
    pub doorman_ids: Vec<u32>,
}

/// C4 Clan Hall support buff entry loaded from `data/ClanHalls/support.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClanHallSupportBuff {
    pub id: u32,
    pub level: i32,
    pub name: String,
}

impl fmt::Debug for LoadedWorldData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoadedWorldData")
            .field("items_len", &self.static_world.items_len())
            .field("class_templates_len", &self.static_world.class_templates_len())
            .field("class_vitals_len", &self.static_world.class_vitals_len())
            .field("class_spawns_len", &self.class_spawns.len())
            .field("starter_items_len", &self.starter_items.len())
            .field("starter_shortcuts_len", &self.starter_shortcuts.len())
            .field("skill_trees_len", &self.skill_trees.len())
            .field("skill_books_len", &self.skill_books.len())
            .field("skill_defs_len", &self.skill_defs.len())
            .field("npc_templates_len", &self.npc_templates.len())
            .field("npc_spawns_len", &self.npc_spawns.len())
            .field("random_spawn_chests_len", &self.random_spawn_chests.len())
            .field("dynamic_world_extra_spawns_len", &self.dynamic_world_extra_spawns.len())
            .field("weapon_sa_len", &self.weapon_sa.len())
            .field("water_zones_len", &self.water_zones.len())
            .field("fishing_places_len", &self.fishing_places.len())
            .field("fstrings_len", &self.fstrings.len())
            .field("env_zones_len", &self.env_zones.total_len())
            .field("world_doors_len", &self.world_doors.len())
            .field("garden_of_eva_doors_len", &self.garden_of_eva_doors.len())
            .field("pet_catalog_npcs_len", &self.pet_catalog.stats_by_npc.len())
            .field("henna_symbols_len", &self.henna_by_symbol.len())
            .field("henna_trees_len", &self.henna_trees_by_class.len())
            .field("town_gatekeepers_len", &self.teleports.town_gatekeepers.len())
            .finish_non_exhaustive()
    }
}

impl LoadedWorldData {
    /// Load canonical Chronicle 4 world tables and item catalogs from `data_dir`.
    pub fn load_from_dir(data_dir: &Path) -> Result<Self, DataLoadError> {
        let templates_path = data_dir.join("Templates").join("templates.json");
        let vitals_path = data_dir.join("Templates").join("class-vitals.json");
        let exp_path = data_dir
            .join("Templates")
            .join("Experience")
            .join("experience.json");
        let rev_path = data_dir
            .join("Templates")
            .join("Revitalize")
            .join("revitalize.json");
        let spawns_path = data_dir.join("Templates").join("Spawns").join("spawns.json");
        let starter_items_path = data_dir.join("Templates").join("Items").join("items.json");
        let shortcuts_path = data_dir
            .join("Templates")
            .join("Shortcuts")
            .join("shortcuts.json");
        let skill_tree_path = data_dir.join("Skills").join("Tree").join("tree.json");

        let (class_templates, class_motion) = load_templates(&templates_path)?;
        let class_vitals = load_class_vitals(&vitals_path)?;
        let experience = load_experience(&exp_path)?;
        let revitalize = load_revitalize(&rev_path)?;
        let class_spawns = load_spawns(&spawns_path)?;
        let starter_items = load_starter_items(&starter_items_path)?;
        let starter_shortcuts = load_starter_shortcuts(&shortcuts_path)?;
        let skill_trees = load_skill_trees(&skill_tree_path)?;
        let skill_defs = load_skill_defs(data_dir)?;
        let skill_books = load_skill_books(&data_dir.join("Skills").join("c4-skill-books.json"))?;

        let mut items: HashMap<u32, ItemTemplate> = HashMap::with_capacity(8192);
        let mut item_meta: HashMap<u32, ItemTextMeta> = HashMap::with_capacity(8192);
        let mut item_wire: HashMap<u32, ItemWireMeta> = HashMap::with_capacity(8192);

        for subdir in ["Armors", "Weapons", "Others"] {
            let dir = data_dir.join("Items").join(subdir);
            if dir.exists() {
                load_item_directory(&dir, &mut items, &mut item_meta, &mut item_wire)?;
            }
        }
        // GrandBosses items are appended after the regular item catalogs so
        // first-match-wins matches `DataCache.items.push(...GrandBosses.data.items)`.
        load_grand_boss_items(data_dir, &mut items, &mut item_meta, &mut item_wire)?;

        let (mut npc_templates, mut npc_clans) = load_npc_templates(data_dir)?;
        let npc_aggro_ranges = load_npc_aggro_ranges(data_dir)?;
        let npc_wander_exclusions = load_npc_wander_exclusions(data_dir)?;
        let zones = load_world_zones(data_dir)?;
        let water_zones = load_water_zones(data_dir)?;
        let fishing_places = load_fishing_places(data_dir)?;
        let fstrings = load_fstrings(data_dir)?;
        let npc_spawns = load_npc_spawns(data_dir)?;
        if let Some(area) = npc_spawns
            .iter()
            .find(|a| a.self_id == l2_world_data::zones::GIRAN_ARENA_MANAGER_SPAWN_GROUP)
            && !area.spawns.iter().any(|s| s.self_id == 8225)
        {
            return Err(DataLoadError::InvalidSchema {
                path: data_dir.join("Npcs").join("Spawns").join("spawns.json"),
                message: format!(
                    "spawn group {} missing Giran Arena Manager NPC 8225",
                    l2_world_data::zones::GIRAN_ARENA_MANAGER_SPAWN_GROUP
                ),
            });
        }
        let rift_room_spawns = load_rift_room_spawns(data_dir)?;
        let sepulcher_spawns = load_sepulcher_spawns(data_dir)?;
        let ssq_dynamic_spawns = load_ssq_dynamic_spawns(data_dir)?;
        let random_spawn_chests = load_random_spawn_chests(data_dir)?;
        let dynamic_world_extra_spawns = load_dynamic_world_extra_spawns(data_dir)?;
        let dynamic_world_extra_triggers = load_dynamic_world_extra_triggers(data_dir)?;
        let (seven_signs_npcs, seven_signs_catalog) =
            load_seven_signs_npcs(data_dir, &mut npc_templates, &npc_spawns)?;
        apply_festival_monster_clans(&npc_templates, &mut npc_clans);
        let (manor_castles, manor_npcs) =
            load_manor_services(data_dir, &mut npc_templates, &npc_spawns)?;
        // Pre-cutover `DataCache` appends `GrandBosses.data.npcs` after every
        // base/dynamic NPC source and before the (unported) RaidBossBalance
        // scale; the overlay replaces the 12 placeholder template rows.
        apply_grand_boss_npc_overlay(data_dir, &mut npc_templates, &mut npc_clans)?;
        apply_npc_strong_type_max_hp_muls(data_dir, &mut npc_templates)?;
        apply_npc_passive_damage_modifiers(data_dir, &mut npc_templates)?;
        let npc_skill_bindings = collect_npc_skill_bindings(data_dir)?;
        let mut npc_skill_levels: HashMap<(u32, u32), i32> = HashMap::new();
        for &(npc_id, skill_id, level) in &npc_skill_bindings {
            if skill_id > 0 {
                npc_skill_levels
                    .entry((npc_id, skill_id as u32))
                    .or_insert(level);
            }
        }
        let npc_combat_skills = load_npc_combat_skills(&npc_skill_bindings, &skill_defs)?;
        let npc_ai_types = load_npc_ai_types(data_dir)?;
        let raid_minion_ids = load_raid_minion_ids(data_dir)?;
        let (minion_groups, grand_boss_ambient_spawns) =
            load_minion_groups_and_ambient(data_dir, &npc_spawns)?;
        let html_pages = load_html_pages(data_dir)?;
        let (recipes_by_id, recipes_by_item_id) = load_recipes(data_dir)?;
        let extractable_items = load_extractable_items(data_dir)?;
        let diamond_exchanges = load_diamond_exchanges(data_dir)?;
        let weapon_sa = load_weapon_sa(data_dir)?;
        let pet_catalog = load_pet_catalog(data_dir)?;
        let (henna_by_symbol, henna_trees_by_class) = load_henna_catalog(data_dir)?;
        let wolf_quiz_path = data_dir.join("Pets").join("c4-wolf-quiz.json");
        if wolf_quiz_path.exists() {
            let raw = std::fs::read_to_string(&wolf_quiz_path).map_err(|e| DataLoadError::Io {
                path: wolf_quiz_path.clone(),
                message: e.to_string(),
            })?;
            l2_quest_core::mid_quest::init_wolf_quiz_json(&raw).map_err(|e| {
                DataLoadError::InvalidSchema {
                    path: wolf_quiz_path.clone(),
                    message: e,
                }
            })?;
        }
        let npc_rewards = load_npc_rewards(data_dir)?;
        let clan_halls = load_clan_halls(data_dir)?;
        let clan_hall_doors = load_clan_hall_doors(data_dir)?;
        let clan_hall_support = load_clan_hall_support(data_dir)?;
        let world_doors = load_world_doors(data_dir)?;
        let garden_of_eva_doors = load_garden_of_eva_doors(data_dir)?;
        let env_zones = load_environmental_zones(data_dir)?;
        let special_zones = load_special_zones(data_dir)?;
        let castle_services = load_castle_services(data_dir)?;
        let teleports = load_teleports(data_dir)?;

        let fingerprint = compute_fingerprint(
            items.len(),
            class_templates.len(),
            class_vitals.len(),
            experience.max_level(),
            class_spawns.len(),
        );

        let static_world = Arc::new(StaticWorldData::with_full_data(
            fingerprint,
            items,
            item_meta,
            npc_rewards,
            HashMap::new(),
            HashMap::new(),
            experience,
            class_vitals,
            revitalize,
            class_templates,
            HashMap::new(),
        ));

        Ok(Self {
            static_world,
            class_spawns,
            starter_items,
            starter_shortcuts,
            skill_trees,
            skill_books,
            skill_defs,
            class_motion,
            item_wire,
            npc_templates,
            npc_spawns,
            seven_signs_npcs,
            seven_signs_catalog,
            manor_castles,
            manor_npcs,
            html_pages,
            recipes_by_id,
            recipes_by_item_id,
            extractable_items,
            diamond_exchanges,
            weapon_sa,
            npc_aggro_ranges,
            npc_wander_exclusions,
            npc_clans,
            npc_combat_skills,
            npc_skill_levels,
            npc_ai_types,
            raid_minion_ids,
            minion_groups,
            grand_boss_ambient_spawns,
            rift_room_spawns,
            sepulcher_spawns,
            ssq_dynamic_spawns,
            random_spawn_chests,
            dynamic_world_extra_spawns,
            dynamic_world_extra_triggers,
            zones,
            water_zones,
            fishing_places,
            fstrings,
            env_zones,
            special_zones,
            clan_halls,
            clan_hall_doors,
            clan_hall_support,
            world_doors,
            garden_of_eva_doors,
            castle_services,
            teleports,
            pet_catalog,
            henna_by_symbol,
            henna_trees_by_class,
        })
    }

    /// Construct a lightweight, self-contained Chronicle 4 dataset for the 9
    /// starting classes and their starter items without reading from disk.
    pub fn minimal_builtin() -> Self {
        let mut class_templates = HashMap::new();
        let mut class_motion = HashMap::new();
        let mut class_vitals = HashMap::new();
        let mut class_spawns = HashMap::new();
        let mut starter_items = HashMap::new();

        // (class_id, race, name, crafter, [str, dex, con, int, wit, men], [p_atk, m_atk, p_def, m_def],
        //  [walk, run, swim], max_load, [radius, size], [lv1_hp, lv1_mp, lv1_cp], spawn)
        struct BuiltinClass {
            class_id: u32,
            race: u32,
            name: &'static str,
            crafter: bool,
            base: [f64; 6],
            combat: [f64; 4],
            speed: [i32; 3],
            max_load: f64,
            collision: [f64; 2],
            lv1_vitals: [f64; 3],
            spawn: SpawnPoint,
        }

        let classes = [
            BuiltinClass {
                class_id: 0,
                race: 0,
                name: "Human Fighter",
                crafter: false,
                base: [40.0, 30.0, 43.0, 21.0, 11.0, 25.0],
                combat: [4.0, 6.0, 80.0, 41.0],
                speed: [80, 115, 50],
                max_load: 81900.0,
                collision: [9.0, 23.0],
                lv1_vitals: [80.0, 30.0, 32.0],
                spawn: SpawnPoint { loc_x: -72662, loc_y: 258431, loc_z: -3104 },
            },
            BuiltinClass {
                class_id: 10,
                race: 0,
                name: "Human Mystic",
                crafter: false,
                base: [22.0, 21.0, 27.0, 41.0, 20.0, 39.0],
                combat: [3.0, 6.0, 54.0, 41.0],
                speed: [78, 120, 50],
                max_load: 62500.0,
                collision: [7.5, 22.8],
                lv1_vitals: [101.0, 40.0, 50.5],
                spawn: SpawnPoint { loc_x: -88832, loc_y: 248256, loc_z: -3570 },
            },
            BuiltinClass {
                class_id: 18,
                race: 1,
                name: "Elven Fighter",
                crafter: false,
                base: [36.0, 35.0, 36.0, 23.0, 14.0, 26.0],
                combat: [4.0, 6.0, 80.0, 41.0],
                speed: [90, 125, 50],
                max_load: 73840.0,
                collision: [7.5, 24.0],
                lv1_vitals: [89.0, 30.0, 35.6],
                spawn: SpawnPoint { loc_x: 43648, loc_y: 40352, loc_z: -3440 },
            },
            BuiltinClass {
                class_id: 25,
                race: 1,
                name: "Elven Mystic",
                crafter: false,
                base: [21.0, 24.0, 25.0, 37.0, 23.0, 40.0],
                combat: [3.0, 6.0, 54.0, 41.0],
                speed: [85, 122, 50],
                max_load: 62400.0,
                collision: [7.5, 24.0],
                lv1_vitals: [104.0, 40.0, 52.0],
                spawn: SpawnPoint { loc_x: 43648, loc_y: 40352, loc_z: -3440 },
            },
            BuiltinClass {
                class_id: 31,
                race: 2,
                name: "Dark Elven Fighter",
                crafter: false,
                base: [41.0, 34.0, 32.0, 25.0, 12.0, 26.0],
                combat: [4.0, 6.0, 80.0, 41.0],
                speed: [85, 122, 50],
                max_load: 69000.0,
                collision: [7.5, 24.0],
                lv1_vitals: [94.0, 30.0, 37.6],
                spawn: SpawnPoint { loc_x: 26716, loc_y: 11680, loc_z: -4224 },
            },
            BuiltinClass {
                class_id: 38,
                race: 2,
                name: "Dark Elven Mystic",
                crafter: false,
                base: [23.0, 23.0, 24.0, 44.0, 19.0, 37.0],
                combat: [3.0, 6.0, 54.0, 41.0],
                speed: [85, 122, 50],
                max_load: 61000.0,
                collision: [7.5, 24.0],
                lv1_vitals: [106.0, 40.0, 53.0],
                spawn: SpawnPoint { loc_x: 26716, loc_y: 11680, loc_z: -4224 },
            },
            BuiltinClass {
                class_id: 44,
                race: 3,
                name: "Orc Fighter",
                crafter: false,
                base: [40.0, 26.0, 47.0, 18.0, 12.0, 27.0],
                combat: [4.0, 6.0, 80.0, 41.0],
                speed: [70, 117, 50],
                max_load: 87000.0,
                collision: [11.0, 28.0],
                lv1_vitals: [80.0, 30.0, 40.0],
                spawn: SpawnPoint { loc_x: -56936, loc_y: -112448, loc_z: -679 },
            },
            BuiltinClass {
                class_id: 49,
                race: 3,
                name: "Orc Mystic",
                crafter: false,
                base: [27.0, 24.0, 31.0, 31.0, 15.0, 42.0],
                combat: [3.0, 6.0, 54.0, 41.0],
                speed: [70, 121, 50],
                max_load: 68000.0,
                collision: [7.0, 27.5],
                lv1_vitals: [95.0, 40.0, 47.5],
                spawn: SpawnPoint { loc_x: -56936, loc_y: -112448, loc_z: -679 },
            },
            BuiltinClass {
                class_id: 53,
                race: 4,
                name: "Dwarven Fighter",
                crafter: true,
                base: [39.0, 29.0, 45.0, 20.0, 10.0, 27.0],
                combat: [4.0, 6.0, 80.0, 41.0],
                speed: [80, 115, 50],
                max_load: 83000.0,
                collision: [9.0, 18.0],
                lv1_vitals: [80.0, 30.0, 56.0],
                spawn: SpawnPoint { loc_x: 107520, loc_y: -175808, loc_z: -400 },
            },
        ];

        for c in classes {
            class_templates.insert(
                c.class_id,
                ClassTemplate {
                    class_id: c.class_id,
                    race: c.race,
                    base_str: c.base[0],
                    base_dex: c.base[1],
                    base_con: c.base[2],
                    base_int: c.base[3],
                    base_wit: c.base[4],
                    base_men: c.base[5],
                    p_atk: c.combat[0],
                    m_atk: c.combat[1],
                    p_def: c.combat[2],
                    m_def: c.combat[3],
                    crit: 40.0,
                    atk_spd: 300.0,
                    cast_spd: 333.0,
                    run_spd: c.speed[1] as f64,
                },
            );
            let (female_radius, female_size) =
                c4_female_collision_for_class(c.class_id).unwrap_or((c.collision[0], c.collision[1]));
            class_motion.insert(
                c.class_id,
                ClassMotionMeta {
                    class_name: c.name.to_string(),
                    walk_speed: c.speed[0],
                    run_speed: c.speed[1],
                    swim_speed: c.speed[2],
                    max_hp: c.lv1_vitals[0],
                    max_mp: c.lv1_vitals[1],
                    max_load: c.max_load,
                    radius: c.collision[0],
                    size: c.collision[1],
                    female_radius,
                    female_size,
                    is_crafter: c.crafter,
                },
            );
            let mut hp = Vec::with_capacity(80);
            let mut mp = Vec::with_capacity(80);
            let mut cp = Vec::with_capacity(80);
            for lv in 0..80 {
                let f = lv as f64;
                hp.push(c.lv1_vitals[0] + f * 12.0);
                mp.push(c.lv1_vitals[1] + f * 6.0);
                cp.push(c.lv1_vitals[2] + f * 5.0);
            }
            class_vitals.insert(c.class_id, ClassVitals { hp, mp, cp });
            class_spawns.insert(c.class_id, vec![c.spawn]);
        }

        let fighter_items = vec![
            StarterItemSpec { self_id: 10, name: "Dagger".to_string(), amount: 1, equipped: false },
            StarterItemSpec { self_id: 1146, name: "Squire's Shirt".to_string(), amount: 1, equipped: true },
            StarterItemSpec { self_id: 1147, name: "Squire's Pants".to_string(), amount: 1, equipped: true },
            StarterItemSpec { self_id: 2369, name: "Squire's Sword".to_string(), amount: 1, equipped: true },
        ];
        let mystic_items = vec![
            StarterItemSpec { self_id: 6, name: "Apprentice's Wand".to_string(), amount: 1, equipped: true },
            StarterItemSpec { self_id: 425, name: "Apprentice's Tunic".to_string(), amount: 1, equipped: true },
            StarterItemSpec { self_id: 461, name: "Apprentice's Stockings".to_string(), amount: 1, equipped: true },
        ];
        for cid in [0, 18, 31] {
            starter_items.insert(cid, fighter_items.clone());
        }
        for cid in [10, 25, 38] {
            starter_items.insert(cid, mystic_items.clone());
        }
        starter_items.insert(
            44,
            vec![
                StarterItemSpec { self_id: 1146, name: "Squire's Shirt".to_string(), amount: 1, equipped: true },
                StarterItemSpec { self_id: 1147, name: "Squire's Pants".to_string(), amount: 1, equipped: true },
                StarterItemSpec { self_id: 2369, name: "Squire's Sword".to_string(), amount: 1, equipped: false },
                StarterItemSpec { self_id: 2368, name: "Training Gloves".to_string(), amount: 1, equipped: true },
            ],
        );
        starter_items.insert(
            49,
            vec![
                StarterItemSpec { self_id: 425, name: "Apprentice's Tunic".to_string(), amount: 1, equipped: true },
                StarterItemSpec { self_id: 461, name: "Apprentice's Stockings".to_string(), amount: 1, equipped: true },
                StarterItemSpec { self_id: 2368, name: "Training Gloves".to_string(), amount: 1, equipped: true },
            ],
        );
        starter_items.insert(
            53,
            vec![
                StarterItemSpec { self_id: 1146, name: "Squire's Shirt".to_string(), amount: 1, equipped: true },
                StarterItemSpec { self_id: 1147, name: "Squire's Pants".to_string(), amount: 1, equipped: true },
                StarterItemSpec { self_id: 2369, name: "Squire's Sword".to_string(), amount: 1, equipped: false },
                StarterItemSpec { self_id: 2370, name: "Guild Member's Club".to_string(), amount: 1, equipped: true },
            ],
        );

        let mut items = HashMap::new();
        let mut item_meta = HashMap::new();
        let mut item_wire = HashMap::new();

        struct BuiltinItem {
            id: u32,
            name: &'static str,
            kind: &'static str,
            class1: i16,
            class2: i16,
            slot: u32,
            stackable: bool,
            mass: f64,
            price: f64,
            p_atk: f64,
            p_atk_rnd: f64,
            m_atk: f64,
            p_def: f64,
            atk_spd: f64,
            crit: f64,
            accur: f64,
            max_mp: f64,
            shots: u8,
        }

        let builtin_items = [
            BuiltinItem {
                id: 6, name: "Apprentice's Wand", kind: "Weapon.Blunt",
                class1: 0, class2: 0, slot: 7, stackable: false, mass: 1350.0, price: 138.0,
                p_atk: 5.0, p_atk_rnd: 20.0, m_atk: 7.0, p_def: 0.0, atk_spd: 379.0, crit: 40.0, accur: 4.75, max_mp: 0.0, shots: 1,
            },
            BuiltinItem {
                id: 10, name: "Dagger", kind: "Weapon.Knife",
                class1: 0, class2: 0, slot: 7, stackable: false, mass: 1160.0, price: 138.0,
                p_atk: 5.0, p_atk_rnd: 5.0, m_atk: 5.0, p_def: 0.0, atk_spd: 433.0, crit: 120.0, accur: -3.75, max_mp: 0.0, shots: 1,
            },
            BuiltinItem {
                id: ADENA_ITEM_ID, name: "Adena", kind: "Other.None",
                class1: 4, class2: 4, slot: 0, stackable: true, mass: 0.0, price: 1.0,
                p_atk: 0.0, p_atk_rnd: 0.0, m_atk: 0.0, p_def: 0.0, atk_spd: 0.0, crit: 0.0, accur: 0.0, max_mp: 0.0, shots: 0,
            },
            BuiltinItem {
                id: 425, name: "Apprentice's Tunic", kind: "Armor.Fabric",
                class1: 1, class2: 1, slot: 10, stackable: false, mass: 2150.0, price: 26.0,
                p_atk: 0.0, p_atk_rnd: 0.0, m_atk: 0.0, p_def: 17.0, atk_spd: 0.0, crit: 0.0, accur: 0.0, max_mp: 19.0, shots: 0,
            },
            BuiltinItem {
                id: 461, name: "Apprentice's Stockings", kind: "Armor.Fabric",
                class1: 1, class2: 1, slot: 11, stackable: false, mass: 1100.0, price: 6.0,
                p_atk: 0.0, p_atk_rnd: 0.0, m_atk: 0.0, p_def: 10.0, atk_spd: 0.0, crit: 0.0, accur: 0.0, max_mp: 10.0, shots: 0,
            },
            BuiltinItem {
                id: 1060, name: "Lesser Healing Potion", kind: "Other.Potion",
                class1: 4, class2: 5, slot: 0, stackable: true, mass: 5.0, price: 90.0,
                p_atk: 0.0, p_atk_rnd: 0.0, m_atk: 0.0, p_def: 0.0, atk_spd: 0.0, crit: 0.0, accur: 0.0, max_mp: 0.0, shots: 0,
            },
            BuiltinItem {
                id: 1146, name: "Squire's Shirt", kind: "Armor.Leather",
                class1: 1, class2: 1, slot: 10, stackable: false, mass: 3301.0, price: 26.0,
                p_atk: 0.0, p_atk_rnd: 0.0, m_atk: 0.0, p_def: 33.0, atk_spd: 0.0, crit: 0.0, accur: 0.0, max_mp: 0.0, shots: 0,
            },
            BuiltinItem {
                id: 1147, name: "Squire's Pants", kind: "Armor.Leather",
                class1: 1, class2: 1, slot: 11, stackable: false, mass: 1750.0, price: 6.0,
                p_atk: 0.0, p_atk_rnd: 0.0, m_atk: 0.0, p_def: 20.0, atk_spd: 0.0, crit: 0.0, accur: 0.0, max_mp: 0.0, shots: 0,
            },
            BuiltinItem {
                id: 1835, name: "Soulshot: No Grade", kind: "Other.Shot",
                class1: 4, class2: 5, slot: 0, stackable: true, mass: 4.0, price: 7.0,
                p_atk: 0.0, p_atk_rnd: 0.0, m_atk: 0.0, p_def: 0.0, atk_spd: 0.0, crit: 0.0, accur: 0.0, max_mp: 0.0, shots: 0,
            },
            BuiltinItem {
                id: 2509, name: "Spiritshot: No Grade", kind: "Other.Shot",
                class1: 4, class2: 5, slot: 0, stackable: true, mass: 5.0, price: 15.0,
                p_atk: 0.0, p_atk_rnd: 0.0, m_atk: 0.0, p_def: 0.0, atk_spd: 0.0, crit: 0.0, accur: 0.0, max_mp: 0.0, shots: 0,
            },
            BuiltinItem {
                id: 5789, name: "Soulshot: No Grade for Beginners", kind: "Other.Shot",
                class1: 4, class2: 5, slot: 0, stackable: true, mass: 1.0, price: 0.0,
                p_atk: 0.0, p_atk_rnd: 0.0, m_atk: 0.0, p_def: 0.0, atk_spd: 0.0, crit: 0.0, accur: 0.0, max_mp: 0.0, shots: 0,
            },
            BuiltinItem {
                id: 5790, name: "Spiritshot: No Grade for Beginners", kind: "Other.Shot",
                class1: 4, class2: 5, slot: 0, stackable: true, mass: 1.0, price: 0.0,
                p_atk: 0.0, p_atk_rnd: 0.0, m_atk: 0.0, p_def: 0.0, atk_spd: 0.0, crit: 0.0, accur: 0.0, max_mp: 0.0, shots: 0,
            },
            BuiltinItem {
                id: 2368, name: "Training Gloves", kind: "Weapon.DualFist",
                class1: 0, class2: 0, slot: 14, stackable: false, mass: 1580.0, price: 138.0,
                p_atk: 7.0, p_atk_rnd: 5.0, m_atk: 5.0, p_def: 0.0, atk_spd: 325.0, crit: 40.0, accur: 4.75, max_mp: 0.0, shots: 1,
            },
            BuiltinItem {
                id: 2369, name: "Squire's Sword", kind: "Weapon.Sword",
                class1: 0, class2: 0, slot: 7, stackable: false, mass: 1600.0, price: 138.0,
                p_atk: 6.0, p_atk_rnd: 10.0, m_atk: 5.0, p_def: 0.0, atk_spd: 379.0, crit: 80.0, accur: 0.0, max_mp: 0.0, shots: 1,
            },
            BuiltinItem {
                id: 2370, name: "Guild Member's Club", kind: "Weapon.Blunt",
                class1: 0, class2: 0, slot: 7, stackable: false, mass: 1910.0, price: 138.0,
                p_atk: 6.0, p_atk_rnd: 20.0, m_atk: 5.0, p_def: 0.0, atk_spd: 379.0, crit: 40.0, accur: 4.75, max_mp: 0.0, shots: 1,
            },
        ];

        for it in builtin_items {
            let flags = if it.stackable {
                ITEM_FLAG_STACKABLE | ITEM_FLAG_STACKABLE_STRICT
            } else {
                ITEM_FLAG_STACKABLE
            };
            items.insert(
                it.id,
                ItemTemplate {
                    self_id: it.id,
                    price: it.price,
                    mass: it.mass,
                    p_atk: it.p_atk,
                    p_atk_rnd: it.p_atk_rnd,
                    m_atk: it.m_atk,
                    p_def: it.p_def,
                    m_def: 0.0,
                    crit: it.crit,
                    atk_spd: it.atk_spd,
                    accur: it.accur,
                    evasion: 0.0,
                    attack_range: 0.0,
                    reuse_delay: 0.0,
                    shield_rate: 0.0,
                    max_mp: it.max_mp,
                    bow_mp: 0.0,
                    cristals: 0,
                    slot: it.slot,
                    rank_code: ITEM_RANK_NONE,
                    soulshots: it.shots,
                    spiritshots: it.shots,
                    flags,
                },
            );
            item_meta.insert(
                it.id,
                ItemTextMeta {
                    name: it.name.to_string(),
                    kind: it.kind.to_string(),
                    rank: if it.class1 < 4 {
                        "none".to_string()
                    } else {
                        String::new()
                    },
                },
            );
            item_wire.insert(
                it.id,
                ItemWireMeta {
                    self_id: it.id,
                    name: it.name.to_string(),
                    class1: it.class1,
                    class2: it.class2,
                    slot: it.slot,
                    stackable: it.stackable,
                    mass: it.mass,
                    price: it.price,
                },
            );
        }

        // Jewelry fixture: C4 jewelry rows carry class1 == 0 like weapons but are armor kinds.
        items.insert(
            112,
            ItemTemplate {
                self_id: 112,
                price: 0.0,
                mass: 150.0,
                p_atk: 0.0,
                p_atk_rnd: 0.0,
                m_atk: 0.0,
                p_def: 0.0,
                m_def: 21.0,
                crit: 0.0,
                atk_spd: 0.0,
                accur: 0.0,
                evasion: 0.0,
                attack_range: 0.0,
                reuse_delay: 0.0,
                shield_rate: 0.0,
                max_mp: 0.0,
                bow_mp: 0.0,
                cristals: 0,
                slot: 1,
                rank_code: ITEM_RANK_NONE,
                soulshots: 0,
                spiritshots: 0,
                flags: ITEM_FLAG_STACKABLE,
            },
        );
        item_meta.insert(
            112,
            ItemTextMeta {
                name: "Apprentice's Earring".to_string(),
                kind: "Armor.Jewel".to_string(),
                rank: "none".to_string(),
            },
        );

        let experience = ExperienceTable::new(vec![
            0, 68, 363, 1168, 2884, 6038, 11287, 19423, 31378, 48229, 71201, 101676, 141192,
            191452, 254327, 331864, 426284, 539995, 675590, 835854, 1023775, 1242536, 1495531,
            1786365, 2118860, 2497059, 2925229, 3407873, 3949727, 4555766, 5231213, 5981539,
            6812472, 7729999, 8740372, 9850111, 11066012, 12395149, 13844879, 15422851, 17137002,
            18995573, 21007103, 23180442, 25524751, 28049509, 30764519, 33679907, 36806133,
            40153995, 45524865, 51262204, 57383682, 63907585, 70852742, 80700339, 91162131,
            102265326, 114038008, 126509030, 146307211, 167243291, 189363788, 212716741, 237351413,
            271973532, 308441375, 346825235, 387197529, 429632402, 474205751, 532692055, 606319094,
            696376867, 804219972, 931275828, 1151275834, 1511275834, 2099275834, 4200000000,
        ]);

        let mut rev_hp = Vec::with_capacity(81);
        let mut rev_mp = Vec::with_capacity(81);
        rev_hp.push(0.0);
        rev_mp.push(0.0);
        for lv in 1..=80 {
            rev_hp.push(2.0 + ((lv - 1) as f64) * 0.1);
            rev_mp.push(0.9 + ((lv / 10) as f64) * 0.3);
        }

        let static_world = Arc::new(StaticWorldData::with_full_data(
            compute_fingerprint(items.len(), class_templates.len(), class_vitals.len(), 80, 9),
            items,
            item_meta,
            Vec::new(),
            HashMap::new(),
            HashMap::new(),
            experience,
            class_vitals,
            RevitalizeTable::new(rev_hp, rev_mp),
            class_templates,
            HashMap::new(),
        ));

        let (starter_shortcuts, skill_trees, skill_defs) = builtin_skills_and_shortcuts();

        let mut html_pages = HashMap::new();
        html_pages.insert(
            "noquest".to_string(),
            "<html><body>\n    You are either not on a quest that involves this NPC, or you don't meet this NPC's minimum quest requirements.<br>\n</body></html>".to_string(),
        );

        Self {
            static_world,
            class_spawns,
            starter_items,
            starter_shortcuts,
            skill_trees,
            skill_books: HashMap::new(),
            skill_defs,
            class_motion,
            item_wire,
            npc_templates: HashMap::new(),
            npc_spawns: Vec::new(),
            seven_signs_npcs: Vec::new(),
            seven_signs_catalog: SevenSignsCatalog::default(),
            manor_castles: Vec::new(),
            manor_npcs: Vec::new(),
            html_pages,
            recipes_by_id: HashMap::new(),
            recipes_by_item_id: HashMap::new(),
            extractable_items: HashMap::new(),
            diamond_exchanges: DiamondExchangeTable::default(),
            weapon_sa: HashMap::new(),
            npc_aggro_ranges: HashMap::new(),
            npc_wander_exclusions: HashSet::new(),
            npc_clans: HashMap::new(),
            npc_combat_skills: HashMap::new(),
            npc_skill_levels: HashMap::new(),
            npc_ai_types: HashMap::new(),
            raid_minion_ids: HashSet::new(),
            minion_groups: HashMap::new(),
            grand_boss_ambient_spawns: Vec::new(),
            rift_room_spawns: Vec::new(),
            sepulcher_spawns: Vec::new(),
            ssq_dynamic_spawns: Vec::new(),
            random_spawn_chests: Vec::new(),
            dynamic_world_extra_spawns: Vec::new(),
            dynamic_world_extra_triggers: HashMap::new(),
            zones: l2_world_data::zones::ZoneIndex::default(),
            water_zones: Vec::new(),
            fishing_places: Vec::new(),
            fstrings: BTreeMap::new(),
            env_zones: l2_world_data::zones::EnvironmentalZones::default(),
            special_zones: l2_world_data::zones::SpecialZones::default(),
            clan_halls: Vec::new(),
            clan_hall_doors: Vec::new(),
            clan_hall_support: HashMap::new(),
            world_doors: Vec::new(),
            garden_of_eva_doors: Vec::new(),
            castle_services: CastleServicesCatalog::default(),
            teleports: TeleportCatalog::default(),
            pet_catalog: PetCatalog::default(),
            henna_by_symbol: HashMap::new(),
            henna_trees_by_class: HashMap::new(),
        }
    }

    #[inline]
    pub fn recipe_by_id(&self, recipe_id: i32) -> Option<&RecipeEntry> {
        self.recipes_by_id.get(&recipe_id)
    }

    /// Returns the C4 AI label from `data/Npcs/ai.json` for `npc_id`, if present.
    #[inline]
    pub fn npc_ai_type(&self, npc_id: u32) -> Option<&str> {
        self.npc_ai_types.get(&npc_id).map(String::as_str)
    }

    /// Resolves any skill bound to `npc_id` (including support/ally skills filtered
    /// out of `npc_combat_skills`) to its `SkillDef` and bound `SkillLevelDef`.
    #[inline]
    pub fn npc_skill_def_and_level(
        &self,
        npc_id: u32,
        skill_id: u32,
    ) -> Option<(&SkillDef, &SkillLevelDef)> {
        let level = self.npc_skill_levels.get(&(npc_id, skill_id)).copied()?;
        let def = self.skill_defs.get(&skill_id)?;
        let lv = def.resolve_level_def(level)?;
        Some((def, lv))
    }

    /// Applies the optional `0.75x` RaidBossBalance scaling policy to raid boss
    /// and raid-boss minion templates via `l2_hot_world_core::npc_ai::weaken_raid_stat`
    /// on `p_atk`, `m_atk`, `p_def`, `m_def`, `max_hp`, and `rev_hp`. Default server
    /// boot leaves raw C4 overlay stats untouched unless `[General] raidBossBalance = true`.
    pub fn apply_raid_boss_balance(&mut self) {
        apply_raid_boss_balance_to_templates(&mut self.npc_templates, &self.raid_minion_ids);
    }

    pub fn manor_castle_by_id(&self, castle_id: u32) -> Option<&ManorCastleDef> {
        self.manor_castles.iter().find(|c| c.castle_id == castle_id)
    }

    pub fn manor_castle_by_npc(&self, npc_self_id: u32) -> Option<&ManorCastleDef> {
        self.manor_castles
            .iter()
            .find(|c| c.manor_npc_ids.contains(&npc_self_id))
    }

    #[inline]
    pub fn recipe_by_item_id(&self, self_id: u32) -> Option<&RecipeEntry> {
        i32::try_from(self_id)
            .ok()
            .and_then(|id| self.recipes_by_item_id.get(&id))
    }

    #[inline]
    pub fn extractable_by_item_id(&self, self_id: u32) -> Option<&ExtractableEntry> {
        self.extractable_items.get(&self_id)
    }

    /// Return the template vitals `(max_hp, max_mp)` for `class_id` from `templates.json`.
    pub fn template_vitals_for(&self, class_id: u32) -> (f64, f64) {
        self.class_motion
            .get(&class_id)
            .or_else(|| self.class_motion.get(&0))
            .map(|m| (m.max_hp, m.max_mp))
            .unwrap_or((80.0, 30.0))
    }

    /// Return the starter shortcuts for `class_id` (empty slice if none).
    pub fn starter_shortcuts_for_class(&self, class_id: u32) -> &[ShortcutTemplate] {
        self.starter_shortcuts
            .get(&class_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Required spellbook item id for learning level 1 of `skill_id`, if any.
    pub fn skill_book_for(&self, skill_id: u32) -> Option<u32> {
        self.skill_books.get(&skill_id).copied()
    }

    /// Looks up `(tree_entry, level_spec)` for `(class_id, skill_id, level)`,
    /// walking the full C4 profession lineage leaf-to-root because
    /// `data/Skills/Tree/tree.json` stores only each tier's delta skill levels.
    pub fn skill_tree_level(
        &self,
        class_id: u32,
        skill_id: u32,
        level: i32,
    ) -> Option<(&SkillTreeEntry, SkillTreeLevel)> {
        for cid in class_lineage(class_id).into_iter().rev() {
            let Some(entries) = self.skill_trees.get(&cid) else {
                continue;
            };
            let Some(entry) = entries.iter().find(|e| e.self_id == skill_id) else {
                continue;
            };
            if let Some(lv) = entry.levels.iter().copied().find(|l| l.level == level) {
                return Some((entry, lv));
            }
        }
        None
    }

    /// Compute level-1 starter skills for `class_id` mirroring `CreateNewChar.awardBaseSkills`.
    pub fn base_skills_for_class(&self, class_id: u32) -> Vec<StarterSkillSpec> {
        let Some(entries) = self.skill_trees.get(&class_id) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries {
            let Some(lv1) = entry.levels.iter().find(|lv| lv.p_level == 1) else {
                continue;
            };
            let Some(def) = self.skill_defs.get(&entry.self_id) else {
                continue;
            };
            out.push(StarterSkillSpec {
                self_id: entry.self_id,
                name: entry.name.clone(),
                passive: def.passive,
                level: lv1.level,
            });
        }
        out
    }

    /// Return the skill definition for `self_id`, if loaded.
    pub fn skill_def(&self, self_id: u32) -> Option<&SkillDef> {
        self.skill_defs.get(&self_id)
    }

    /// Registers an NPC template and spawn area on an existing dataset (for isolated unit/TCP tests).
    pub fn add_test_npc(&mut self, template: NpcTemplate, area: NpcSpawnArea) {
        let id = template.self_id;
        self.npc_templates.insert(id, Arc::new(template));
        self.npc_spawns.push(area);
    }

    /// Registers a skill definition on an existing dataset (for isolated unit/TCP tests).
    pub fn add_test_skill(&mut self, def: SkillDef) {
        self.skill_defs.insert(def.self_id, def);
    }

    /// Registers an item wire metadata entry on an existing dataset (for isolated unit/TCP tests).
    pub fn add_test_item_wire(&mut self, wire: ItemWireMeta) {
        self.item_wire.insert(wire.self_id, wire);
    }

    /// Registers deterministic drop/spoil groups for an NPC (for isolated unit/TCP tests).
    ///
    /// The world must still uniquely own its `StaticWorldData` (true for
    /// `minimal_builtin()` and freshly loaded datasets).
    pub fn add_test_reward(
        &mut self,
        self_id: u32,
        rewards: Vec<l2_world_data::DropGroup>,
        spoils: Vec<l2_world_data::DropGroup>,
    ) {
        if let Some(static_world) = Arc::get_mut(&mut self.static_world) {
            static_world.register_reward(self_id, rewards, spoils);
        }
    }

    /// Return the default starter spawn point for `class_id` (falling back to
    /// Human Fighter's Talking Island spawn if the class has no explicit spawns).
    pub fn default_spawn_for_class(&self, class_id: u32) -> SpawnPoint {
        self.class_spawns
            .get(&class_id)
            .and_then(|spawns| spawns.first().copied())
            .or_else(|| {
                self.class_spawns
                    .get(&0)
                    .and_then(|spawns| spawns.first().copied())
            })
            .unwrap_or(SpawnPoint {
                loc_x: -72662,
                loc_y: 258431,
                loc_z: -3104,
            })
    }

    /// Return the starter item slice for `class_id` (empty slice if none).
    pub fn starter_items_for_class(&self, class_id: u32) -> &[StarterItemSpec] {
        self.starter_items
            .get(&class_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Compute Chronicle 4 CON/MEN-scaled `(max_hp, max_mp, max_cp)` for
    /// `class_id` at `level` (1-based).
    pub fn vitals_for(&self, class_id: u32, level: u32) -> (f64, f64, f64) {
        let vitals = self
            .static_world
            .get_class_vitals(class_id)
            .or_else(|| self.static_world.get_class_vitals(0));
        let tmpl = self
            .static_world
            .get_class_template(class_id)
            .or_else(|| self.static_world.get_class_template(0));

        let (base_con, base_men) = tmpl
            .map(|t| (t.base_con, t.base_men))
            .unwrap_or((43.0, 25.0));
        let con_mod = base_stat_mod(&CON_BONUS_PCT, base_con);
        let men_mod = base_stat_mod(&MEN_BONUS_PCT, base_men);

        let Some(v) = vitals else {
            return (80.0 * con_mod, 30.0 * men_mod, 32.0 * con_mod);
        };

        let idx = level.saturating_sub(1) as usize;
        let base_hp = sample_vital(&v.hp, idx, 80.0);
        let base_mp = sample_vital(&v.mp, idx, 30.0);
        let base_cp = sample_vital(&v.cp, idx, 32.0);

        let max_hp = (base_hp * con_mod).max(1.0);
        let max_mp = (base_mp * men_mod).max(1.0);
        let max_cp = (base_cp * con_mod).max(0.0);
        (max_hp, max_mp, max_cp)
    }

    /// Compute Chronicle 4 CON-scaled carrying capacity (`Formulas.calcMaxLoad`).
    pub fn max_load_for(&self, class_id: u32) -> f64 {
        let base_con = self
            .static_world
            .get_class_template(class_id)
            .or_else(|| self.static_world.get_class_template(0))
            .map(|t| t.base_con)
            .unwrap_or(43.0);
        base_stat_mod(&CON_BONUS_PCT, base_con) * 69000.0
    }

    /// Compute Chronicle 4 carrying capacity for an effective `CON` value.
    pub fn max_load_for_con(&self, eff_con: i32) -> f64 {
        base_stat_mod(&CON_BONUS_PCT, f64::from(eff_con)) * 69000.0
    }

    /// Compute Chronicle 4 CON/MEN-scaled `(max_hp, max_mp, max_cp)` with effective CON/MEN.
    pub fn vitals_for_stats(
        &self,
        class_id: u32,
        level: u32,
        eff_con: i32,
        eff_men: i32,
    ) -> (f64, f64, f64) {
        let vitals = self
            .static_world
            .get_class_vitals(class_id)
            .or_else(|| self.static_world.get_class_vitals(0));
        let con_mod = base_stat_mod(&CON_BONUS_PCT, f64::from(eff_con));
        let men_mod = base_stat_mod(&MEN_BONUS_PCT, f64::from(eff_men));
        let Some(v) = vitals else {
            return (80.0 * con_mod, 30.0 * men_mod, 32.0 * con_mod);
        };
        let idx = level.saturating_sub(1) as usize;
        let base_hp = sample_vital(&v.hp, idx, 80.0);
        let base_mp = sample_vital(&v.mp, idx, 30.0);
        let base_cp = sample_vital(&v.cp, idx, 32.0);
        (
            (base_hp * con_mod).max(1.0),
            (base_mp * men_mod).max(1.0),
            (base_cp * con_mod).max(0.0),
        )
    }

    /// Return `true` iff `(class_id, race)` is a valid Chronicle 4 starting class.
    ///
    /// Valid pairs:
    /// - Human (`race = 0`): Fighter (`0`), Mystic (`10`)
    /// - Elf (`race = 1`): Elven Fighter (`18`), Elven Mystic (`25`)
    /// - Dark Elf (`race = 2`): Dark Elven Fighter (`31`), Dark Elven Mystic (`38`)
    /// - Orc (`race = 3`): Orc Fighter (`44`), Orc Mystic (`49`)
    /// - Dwarf (`race = 4`): Dwarven Fighter (`53`)
    pub fn is_starting_class(class_id: i32, race: i32) -> bool {
        matches!(
            (race, class_id),
            (0, 0) | (0, 10)
                | (1, 18) | (1, 25)
                | (2, 31) | (2, 38)
                | (3, 44) | (3, 49)
                | (4, 53)
        )
    }
}

#[inline]
fn base_stat_mod(table: &[i16; 100], val: f64) -> f64 {
    let idx = if !val.is_finite() || val <= 1.0 {
        1usize
    } else if val >= 99.0 {
        99usize
    } else {
        val.floor() as usize
    };
    (100.0 + table[idx] as f64) / 100.0
}

#[inline]
fn sample_vital(curve: &[f64], idx: usize, fallback: f64) -> f64 {
    if curve.is_empty() {
        return fallback;
    }
    let clamped = idx.min(curve.len() - 1);
    let val = curve[clamped];
    if val.is_finite() {
        val
    } else {
        fallback
    }
}

fn read_json_file(path: &Path) -> Result<JsonValue, DataLoadError> {
    let raw = fs::read_to_string(path).map_err(|err| DataLoadError::Io {
        path: path.to_path_buf(),
        message: err.to_string(),
    })?;
    parse_json(&raw).map_err(|err| DataLoadError::Json {
        path: path.to_path_buf(),
        message: err.to_string(),
    })
}

fn get_f64_or(obj: &JsonValue, key: &str, default: f64) -> f64 {
    obj.get(key).and_then(JsonValue::as_f64).unwrap_or(default)
}

type LoadedTemplates = (HashMap<u32, ClassTemplate>, HashMap<u32, ClassMotionMeta>);

fn load_templates(path: &Path) -> Result<LoadedTemplates, DataLoadError> {
    let root = read_json_file(path)?;
    let arr = root.as_array().ok_or_else(|| DataLoadError::InvalidSchema {
        path: path.to_path_buf(),
        message: "expected top-level JSON array".to_string(),
    })?;

    let mut templates = HashMap::with_capacity(arr.len());
    let mut motion = HashMap::with_capacity(arr.len());

    for entry in arr {
        let Some(class_id) = entry.get("classId").and_then(JsonValue::as_u32) else {
            continue;
        };
        let tmpl = entry.get("template");
        let base = entry.get("base");
        let stats = entry.get("stats");
        let vitals = entry.get("vitals");
        let speed = entry.get("speed");
        let collision = entry.get("collision");

        let class_name = tmpl
            .and_then(|t| t.get("class"))
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .to_string();
        let race = tmpl
            .and_then(|t| t.get("race"))
            .and_then(JsonValue::as_u32)
            .unwrap_or(0);
        let is_crafter = tmpl
            .and_then(|t| t.get("crafter"))
            .and_then(JsonValue::as_bool)
            .unwrap_or(false);

        let walk_speed = speed
            .and_then(|s| s.get("walk"))
            .and_then(JsonValue::as_f64)
            .unwrap_or(80.0) as i32;
        let run_speed = speed
            .and_then(|s| s.get("run"))
            .and_then(JsonValue::as_f64)
            .unwrap_or(115.0) as i32;
        let swim_speed = speed
            .and_then(|s| s.get("swim"))
            .and_then(JsonValue::as_f64)
            .unwrap_or(50.0) as i32;

        templates.entry(class_id).or_insert(ClassTemplate {
            class_id,
            race,
            base_str: base.map(|b| get_f64_or(b, "str", 40.0)).unwrap_or(40.0),
            base_dex: base.map(|b| get_f64_or(b, "dex", 30.0)).unwrap_or(30.0),
            base_con: base.map(|b| get_f64_or(b, "con", 43.0)).unwrap_or(43.0),
            base_int: base.map(|b| get_f64_or(b, "int", 21.0)).unwrap_or(21.0),
            base_wit: base.map(|b| get_f64_or(b, "wit", 11.0)).unwrap_or(11.0),
            base_men: base.map(|b| get_f64_or(b, "men", 25.0)).unwrap_or(25.0),
            p_atk: stats.map(|s| get_f64_or(s, "pAtk", 4.0)).unwrap_or(4.0),
            m_atk: stats.map(|s| get_f64_or(s, "mAtk", 6.0)).unwrap_or(6.0),
            p_def: stats.map(|s| get_f64_or(s, "pDef", 80.0)).unwrap_or(80.0),
            m_def: stats.map(|s| get_f64_or(s, "mDef", 41.0)).unwrap_or(41.0),
            crit: stats.map(|s| get_f64_or(s, "crit", 40.0)).unwrap_or(40.0),
            atk_spd: stats.map(|s| get_f64_or(s, "atkSpd", 300.0)).unwrap_or(300.0),
            cast_spd: stats.map(|s| get_f64_or(s, "castSpd", 333.0)).unwrap_or(333.0),
            run_spd: run_speed as f64,
        });

        let radius = collision
            .map(|c| get_f64_or(c, "radius", 9.0))
            .unwrap_or(9.0);
        let size = collision
            .map(|c| get_f64_or(c, "size", 23.0))
            .unwrap_or(23.0);
        let fallback_female = c4_female_collision_for_class(class_id).unwrap_or((radius, size));
        let female_radius = collision
            .map(|c| get_f64_or(c, "femaleRadius", fallback_female.0))
            .unwrap_or(fallback_female.0);
        let female_size = collision
            .map(|c| get_f64_or(c, "femaleSize", fallback_female.1))
            .unwrap_or(fallback_female.1);

        motion.entry(class_id).or_insert(ClassMotionMeta {
            class_name,
            walk_speed,
            run_speed,
            swim_speed,
            max_hp: vitals
                .map(|v| get_f64_or(v, "maxHp", 80.0))
                .unwrap_or(80.0),
            max_mp: vitals
                .map(|v| get_f64_or(v, "maxMp", 30.0))
                .unwrap_or(30.0),
            max_load: vitals
                .map(|v| get_f64_or(v, "maxLoad", 69000.0))
                .unwrap_or(69000.0),
            radius,
            size,
            female_radius,
            female_size,
            is_crafter,
        });
    }

    for route in l2_quest_core::third_profession::ROUTES {
        let Ok(third_id) = u32::try_from(route.class_id) else {
            continue;
        };
        let Ok(parent_id) = u32::try_from(route.parent_class_id) else {
            continue;
        };
        if !templates.contains_key(&third_id) {
            if let Some(parent_tmpl) = templates.get(&parent_id).cloned() {
                templates.insert(
                    third_id,
                    ClassTemplate {
                        class_id: third_id,
                        ..parent_tmpl
                    },
                );
            }
        }
        if !motion.contains_key(&third_id) {
            if let Some(parent_motion) = motion.get(&parent_id).cloned() {
                motion.insert(
                    third_id,
                    ClassMotionMeta {
                        class_name: route.class_name.to_string(),
                        ..parent_motion
                    },
                );
            }
        }
    }

    Ok((templates, motion))
}

fn load_class_vitals(path: &Path) -> Result<HashMap<u32, ClassVitals>, DataLoadError> {
    let root = read_json_file(path)?;
    let classes_obj = root
        .get("classes")
        .and_then(JsonValue::as_object)
        .ok_or_else(|| DataLoadError::InvalidSchema {
            path: path.to_path_buf(),
            message: "expected 'classes' object".to_string(),
        })?;

    let mut out = HashMap::with_capacity(classes_obj.len());
    for (raw_id, entry) in classes_obj {
        let Ok(class_id) = raw_id.parse::<u32>() else {
            continue;
        };
        let hp = parse_f64_array(entry.get("hp"));
        let mp = parse_f64_array(entry.get("mp"));
        let cp = parse_f64_array(entry.get("cp"));
        out.insert(class_id, ClassVitals { hp, mp, cp });
    }
    Ok(out)
}

fn parse_f64_array(val: Option<&JsonValue>) -> Vec<f64> {
    val.and_then(JsonValue::as_array)
        .map(|arr| {
            arr.iter()
                .map(|item| item.as_f64().unwrap_or(0.0))
                .collect()
        })
        .unwrap_or_default()
}

fn load_experience(path: &Path) -> Result<ExperienceTable, DataLoadError> {
    let root = read_json_file(path)?;
    let arr = root.as_array().ok_or_else(|| DataLoadError::InvalidSchema {
        path: path.to_path_buf(),
        message: "expected top-level array of experience thresholds".to_string(),
    })?;
    let mut levels = Vec::with_capacity(arr.len());
    for item in arr {
        let n = item.as_f64().ok_or_else(|| DataLoadError::InvalidSchema {
            path: path.to_path_buf(),
            message: "experience entry must be numeric".to_string(),
        })?;
        if n < 0.0 || n.fract() != 0.0 || n > (u64::MAX as f64) {
            return Err(DataLoadError::InvalidSchema {
                path: path.to_path_buf(),
                message: "experience threshold out of u64 range".to_string(),
            });
        }
        levels.push(n as u64);
    }
    Ok(ExperienceTable::new(levels))
}

fn load_revitalize(path: &Path) -> Result<RevitalizeTable, DataLoadError> {
    let root = read_json_file(path)?;
    let hp = parse_f64_array(root.get("hp"));
    let mp = parse_f64_array(root.get("mp"));
    Ok(RevitalizeTable::new(hp, mp))
}

fn load_spawns(path: &Path) -> Result<HashMap<u32, Vec<SpawnPoint>>, DataLoadError> {
    let root = read_json_file(path)?;
    let arr = root.as_array().ok_or_else(|| DataLoadError::InvalidSchema {
        path: path.to_path_buf(),
        message: "expected top-level array of class spawns".to_string(),
    })?;
    let mut out = HashMap::with_capacity(arr.len());
    for entry in arr {
        let Some(class_id) = entry.get("classId").and_then(JsonValue::as_u32) else {
            continue;
        };
        let Some(spawns_arr) = entry.get("spawns").and_then(JsonValue::as_array) else {
            continue;
        };
        let mut points = Vec::with_capacity(spawns_arr.len());
        for pt in spawns_arr {
            let Some(loc_x) = pt.get("locX").and_then(JsonValue::as_i64) else {
                continue;
            };
            let Some(loc_y) = pt.get("locY").and_then(JsonValue::as_i64) else {
                continue;
            };
            let Some(loc_z) = pt.get("locZ").and_then(JsonValue::as_i64) else {
                continue;
            };
            points.push(SpawnPoint {
                loc_x: loc_x as i32,
                loc_y: loc_y as i32,
                loc_z: loc_z as i32,
            });
        }
        out.entry(class_id).or_insert(points);
    }
    Ok(out)
}

fn load_starter_items(path: &Path) -> Result<HashMap<u32, Vec<StarterItemSpec>>, DataLoadError> {
    let root = read_json_file(path)?;
    let arr = root.as_array().ok_or_else(|| DataLoadError::InvalidSchema {
        path: path.to_path_buf(),
        message: "expected top-level array of starter items".to_string(),
    })?;
    let mut out = HashMap::with_capacity(arr.len());
    for entry in arr {
        let Some(class_id) = entry.get("classId").and_then(JsonValue::as_u32) else {
            continue;
        };
        let Some(items_arr) = entry.get("items").and_then(JsonValue::as_array) else {
            continue;
        };
        let mut specs = Vec::with_capacity(items_arr.len());
        for item in items_arr {
            let Some(self_id) = item.get("selfId").and_then(JsonValue::as_u32) else {
                continue;
            };
            let name = item
                .get("name")
                .and_then(JsonValue::as_str)
                .unwrap_or("")
                .to_string();
            let amount = item.get("amount").and_then(JsonValue::as_i64).unwrap_or(1);
            let equipped = item
                .get("equipped")
                .and_then(JsonValue::as_bool)
                .unwrap_or(false);
            specs.push(StarterItemSpec {
                self_id,
                name,
                amount,
                equipped,
            });
        }
        out.entry(class_id).or_insert(specs);
    }
    Ok(out)
}

fn load_starter_shortcuts(path: &Path) -> Result<HashMap<u32, Vec<ShortcutTemplate>>, DataLoadError> {
    let root = read_json_file(path)?;
    let arr = root.as_array().ok_or_else(|| DataLoadError::InvalidSchema {
        path: path.to_path_buf(),
        message: "expected top-level array of starter shortcuts".to_string(),
    })?;
    let mut out = HashMap::with_capacity(arr.len());
    for entry in arr {
        let Some(class_id) = entry.get("classId").and_then(JsonValue::as_u32) else {
            continue;
        };
        let Some(shortcuts_arr) = entry.get("shortcuts").and_then(JsonValue::as_array) else {
            continue;
        };
        let mut specs = Vec::with_capacity(shortcuts_arr.len());
        for sc in shortcuts_arr {
            let Some(id) = sc.get("id").and_then(JsonValue::as_i64) else {
                continue;
            };
            let Some(kind) = sc.get("kind").and_then(JsonValue::as_i64) else {
                continue;
            };
            let Some(slot) = sc.get("slot").and_then(JsonValue::as_i64) else {
                continue;
            };
            let unknown = sc.get("unknown").and_then(JsonValue::as_i64).unwrap_or(1);
            specs.push(ShortcutTemplate {
                id: id as i32,
                kind: kind as i32,
                slot: slot as i32,
                unknown: unknown as i32,
            });
        }
        out.entry(class_id).or_insert(specs);
    }
    Ok(out)
}

fn load_skill_trees(path: &Path) -> Result<HashMap<u32, Vec<SkillTreeEntry>>, DataLoadError> {
    let root = read_json_file(path)?;
    let arr = root.as_array().ok_or_else(|| DataLoadError::InvalidSchema {
        path: path.to_path_buf(),
        message: "expected top-level array of class skill trees".to_string(),
    })?;
    let mut out = HashMap::with_capacity(arr.len());
    for entry in arr {
        let Some(class_id) = entry.get("classId").and_then(JsonValue::as_u32) else {
            continue;
        };
        let Some(skills_arr) = entry.get("skills").and_then(JsonValue::as_array) else {
            continue;
        };
        let mut skills = Vec::with_capacity(skills_arr.len());
        for sk in skills_arr {
            let Some(self_id) = sk.get("selfId").and_then(JsonValue::as_u32) else {
                continue;
            };
            let name = sk
                .get("name")
                .and_then(JsonValue::as_str)
                .unwrap_or("")
                .to_string();
            let levels = sk
                .get("levels")
                .and_then(JsonValue::as_array)
                .map(|lv_arr| {
                    lv_arr
                        .iter()
                        .filter_map(|lv| {
                            let level = i32::try_from(lv.get("level").and_then(JsonValue::as_i64)?).ok()?;
                            let p_level = i32::try_from(lv.get("pLevel").and_then(JsonValue::as_i64)?).ok()?;
                            let sp = lv.get("sp").and_then(JsonValue::as_i64).unwrap_or(0).max(0);
                            Some(SkillTreeLevel { level, p_level, sp })
                        })
                        .collect()
                })
                .unwrap_or_default();
            skills.push(SkillTreeEntry {
                self_id,
                name,
                levels,
            });
        }
        out.entry(class_id).or_insert(skills);
    }
    Ok(out)
}

fn load_skill_books(path: &Path) -> Result<HashMap<u32, u32>, DataLoadError> {
    if !path.is_file() {
        return Ok(HashMap::new());
    }
    let root = read_json_file(path)?;
    let Some(arr) = root.get("skills").and_then(JsonValue::as_array) else {
        return Ok(HashMap::new());
    };
    let mut out = HashMap::with_capacity(arr.len());
    for pair in arr {
        if let Some(items) = pair.as_array()
            && items.len() >= 2
            && let (Some(skill_id), Some(book_item_id)) = (items[0].as_u32(), items[1].as_u32())
            && skill_id > 0
            && book_item_id > 0
        {
            out.entry(skill_id).or_insert(book_item_id);
        }
    }
    Ok(out)
}

fn parse_skill_def(raw: &JsonValue) -> Option<SkillDef> {
    let self_id = raw.get("selfId").and_then(JsonValue::as_u32)?;
    let tmpl = raw.get("template");
    let name = tmpl
        .and_then(|t| t.get("name"))
        .and_then(JsonValue::as_str)
        .unwrap_or("")
        .to_string();
    let passive = tmpl
        .and_then(|t| t.get("passive"))
        .and_then(JsonValue::as_bool)
        .unwrap_or(false);
    let spell = tmpl
        .and_then(|t| t.get("spell"))
        .and_then(JsonValue::as_bool)
        .unwrap_or(false);
    let distance = tmpl
        .and_then(|t| t.get("distance"))
        .and_then(JsonValue::as_i64)
        .unwrap_or(-1) as i32;
    let time = raw.get("time");
    let hit_time = time
        .and_then(|t| t.get("hitTime"))
        .and_then(JsonValue::as_i64)
        .unwrap_or(0) as i32;
    let reuse = time
        .and_then(|t| t.get("reuse"))
        .and_then(JsonValue::as_i64)
        .unwrap_or(0) as i32;
    let buff = time
        .and_then(|t| t.get("buff"))
        .and_then(JsonValue::as_i64)
        .unwrap_or(0) as i32;
    let summon = raw.get("summon");
    let summon_total_life_time = summon
        .and_then(|s| s.get("totalLifeTime"))
        .and_then(JsonValue::as_i64)
        .unwrap_or(0)
        .max(0) as u64;
    let summon_time_lost_idle = summon
        .and_then(|s| s.get("timeLostIdle"))
        .and_then(JsonValue::as_i64)
        .unwrap_or(0)
        .max(0) as u64;
    let summon_time_lost_active = summon
        .and_then(|s| s.get("timeLostActive"))
        .and_then(JsonValue::as_i64)
        .unwrap_or(0)
        .max(0) as u64;
    let summon_item_id_ot = summon
        .and_then(|s| s.get("itemIdOT"))
        .and_then(JsonValue::as_i64)
        .unwrap_or(0) as i32;
    let summon_item_consume_steps = summon
        .and_then(|s| s.get("itemConsumeSteps"))
        .and_then(JsonValue::as_i64)
        .unwrap_or(0)
        .max(0) as u32;
    let summon_is_cubic = summon
        .and_then(|s| s.get("isCubic"))
        .and_then(JsonValue::as_bool)
        .unwrap_or(false);
    let summon_activation_time_s = u32::try_from(
        summon
            .and_then(|s| s.get("activationTime"))
            .and_then(JsonValue::as_i64)
            .unwrap_or(0)
            .max(0),
    )
    .unwrap_or(u32::MAX);
    let summon_activation_chance = u32::try_from(
        summon
            .and_then(|s| s.get("activationChance"))
            .and_then(JsonValue::as_i64)
            .unwrap_or(0)
            .clamp(0, 100),
    )
    .unwrap_or(0);
    let summon_save_cubic_on_exit = summon
        .and_then(|s| s.get("saveCubicOnExit"))
        .and_then(JsonValue::as_bool)
        .unwrap_or(false);
    let level_defs: Vec<SkillLevelDef> = raw
        .get("levels")
        .and_then(JsonValue::as_array)
        .map(|lv_arr| {
            lv_arr
                .iter()
                .filter_map(|lv| {
                    let level = lv.get("level").and_then(JsonValue::as_i64)? as i32;
                    Some(SkillLevelDef {
                        level,
                        power: lv.get("power").and_then(JsonValue::as_f64).unwrap_or(0.0),
                        mp: lv.get("mp").and_then(JsonValue::as_f64).unwrap_or(0.0),
                        mp_consume1: lv
                            .get("mpConsume1")
                            .and_then(JsonValue::as_f64)
                            .unwrap_or(0.0),
                        mp_consume2: lv
                            .get("mpConsume2")
                            .and_then(JsonValue::as_f64)
                            .unwrap_or(0.0),
                        hp: lv.get("hp").and_then(JsonValue::as_f64).unwrap_or(0.0),
                        magic_level: lv
                            .get("magicLevel")
                            .and_then(JsonValue::as_i64)
                            .map(|v| v as i32),
                        item_id: lv.get("itemId").and_then(JsonValue::as_i64).unwrap_or(0) as i32,
                        item_count: lv
                            .get("itemCount")
                            .and_then(JsonValue::as_i64)
                            .unwrap_or(0) as i32,
                        item_count_ot: lv
                            .get("itemCountOT")
                            .and_then(JsonValue::as_i64)
                            .unwrap_or(0) as i32,
                        npc_id: lv.get("npcId").and_then(JsonValue::as_u32).unwrap_or(0),
                        reuse: lv
                            .get("reuse")
                            .and_then(JsonValue::as_i64)
                            .map(|v| v as i32),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let levels = level_defs.iter().map(|d| d.level).collect();
    Some(SkillDef {
        self_id,
        name,
        passive,
        spell,
        distance,
        hit_time,
        reuse,
        buff,
        summon_total_life_time,
        summon_time_lost_idle,
        summon_time_lost_active,
        summon_item_id_ot,
        summon_item_consume_steps,
        summon_is_cubic,
        summon_activation_time_s,
        summon_activation_chance,
        summon_save_cubic_on_exit,
        levels,
        level_defs,
    })
}

fn load_skill_defs(data_dir: &Path) -> Result<HashMap<u32, SkillDef>, DataLoadError> {
    let mut files = vec![
        data_dir.join("Skills").join("Active").join("active.json"),
        data_dir.join("Skills").join("Passive").join("passive.json"),
        data_dir.join("Skills").join("Switch").join("switch.json"),
        data_dir.join("Npcs").join("Skills").join("active.json"),
    ];
    let npc_skills_dir = data_dir.join("Npcs").join("Skills");
    if npc_skills_dir.is_dir() {
        let mut template_files: Vec<PathBuf> = fs::read_dir(&npc_skills_dir)
            .map_err(|err| DataLoadError::Io {
                path: npc_skills_dir.clone(),
                message: err.to_string(),
            })?
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|path| {
                path.is_file()
                    && path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.ends_with("_templates.json"))
            })
            .collect();
        template_files.sort();
        files.extend(template_files);
    }
    let mut defs = HashMap::with_capacity(2048);
    for (idx, file_path) in files.iter().enumerate() {
        if idx >= 3 && !file_path.is_file() {
            continue;
        }
        let root = read_json_file(file_path)?;
        let arr = root.as_array().ok_or_else(|| DataLoadError::InvalidSchema {
            path: file_path.to_path_buf(),
            message: "expected top-level array of skills".to_string(),
        })?;
        for raw in arr {
            if let Some(def) = parse_skill_def(raw) {
                defs.entry(def.self_id).or_insert(def);
            }
        }
    }
    Ok(defs)
}

fn builtin_skills_and_shortcuts() -> (
    HashMap<u32, Vec<ShortcutTemplate>>,
    HashMap<u32, Vec<SkillTreeEntry>>,
    HashMap<u32, SkillDef>,
) {
    let mut skill_defs = HashMap::new();
    let builtin_defs: &[(u32, &str, bool, bool, i32, i32, i32, i32, &[i32])] = &[
        (118, "Magician's Movement", true, false, -1, 0, 0, 0, &[1]),
        (134, "Toughness", true, false, -1, 0, 0, 0, &[1]),
        (163, "Spellcraft", true, false, -1, 0, 0, 0, &[1]),
        (194, "Lucky", true, false, -1, 0, 0, 0, &[1]),
        (214, "Mana Recovery", true, false, -1, 0, 0, 0, &[1]),
        (1001, "Soul Cry", false, false, -1, 0, 0, 0, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]),
        (1177, "Wind Strike", false, true, 600, 4000, 6000, 0, &[1, 2, 3, 4, 5]),
        (1216, "Self Heal", false, true, -1, 5000, 10000, 0, &[1]),
        (1320, "Create Common Item", true, false, -1, 0, 0, 0, &[1, 2, 3, 4, 5, 6, 7, 8, 9]),
        (1321, "Dwarven Craft", false, false, -1, 0, 0, 0, &[1]),
        (1322, "Common Craft", false, false, -1, 0, 0, 0, &[1]),
    ];
    for &(self_id, name, passive, spell, distance, hit_time, reuse, buff, levels) in builtin_defs {
        let level_defs = levels
            .iter()
            .map(|&lv| match (self_id, lv) {
                (1177, 1) => SkillLevelDef { level: 1, power: 12.0, mp: 9.0, mp_consume1: 2.0, mp_consume2: 7.0, hp: 0.0, magic_level: Some(7), item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None },
                (1177, 2) => SkillLevelDef { level: 2, power: 13.0, mp: 9.0, mp_consume1: 2.0, mp_consume2: 7.0, hp: 0.0, magic_level: Some(7), item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None },
                (1177, 3) => SkillLevelDef { level: 3, power: 15.0, mp: 10.0, mp_consume1: 2.0, mp_consume2: 8.0, hp: 0.0, magic_level: Some(11), item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None },
                (1177, 4) => SkillLevelDef { level: 4, power: 18.0, mp: 14.0, mp_consume1: 3.0, mp_consume2: 11.0, hp: 0.0, magic_level: Some(14), item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None },
                (1177, 5) => SkillLevelDef { level: 5, power: 21.0, mp: 15.0, mp_consume1: 3.0, mp_consume2: 12.0, hp: 0.0, magic_level: Some(17), item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None },
                (1216, 1) => SkillLevelDef { level: 1, power: 42.0, mp: 10.0, mp_consume1: 2.0, mp_consume2: 8.0, hp: 0.0, magic_level: Some(1), item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None },
                _ => SkillLevelDef { level: lv, power: 1.0, mp: 0.0, mp_consume1: 0.0, mp_consume2: 0.0, hp: 0.0, magic_level: None, item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None },
            })
            .collect();
        skill_defs.insert(
            self_id,
            SkillDef {
                self_id,
                name: name.to_string(),
                passive,
                spell,
                distance,
                hit_time,
                reuse,
                buff,
                summon_total_life_time: 0,
                summon_time_lost_idle: 0,
                summon_time_lost_active: 0,
                summon_item_id_ot: 0,
                summon_item_consume_steps: 0,
                summon_is_cubic: false,
                summon_activation_time_s: 0,
                summon_activation_chance: 0,
                summon_save_cubic_on_exit: false,
                levels: levels.to_vec(),
                level_defs,
            },
        );
    }

    let tree_entry = |self_id: u32, name: &str| SkillTreeEntry {
        self_id,
        name: name.to_string(),
        levels: vec![SkillTreeLevel { level: 1, p_level: 1, sp: 0 }],
    };

    let fighter_base = vec![
        tree_entry(194, "Lucky"),
        tree_entry(1322, "Common Craft"),
    ];
    let mystic_base = vec![
        tree_entry(118, "Magicians Movement"),
        tree_entry(163, "Spellcraft"),
        tree_entry(194, "Lucky"),
        tree_entry(214, "Mana Recovery"),
        tree_entry(1177, "Wind Strike"),
        tree_entry(1216, "Self Heal"),
        tree_entry(1322, "Common Craft"),
    ];
    let mut skill_trees = HashMap::new();
    for cid in [0, 18, 31] {
        skill_trees.insert(cid, fighter_base.clone());
    }
    for cid in [10, 25, 38] {
        skill_trees.insert(cid, mystic_base.clone());
    }
    skill_trees.insert(
        44,
        vec![
            tree_entry(134, "Toughness"),
            tree_entry(194, "Lucky"),
            tree_entry(1322, "Common Craft"),
        ],
    );
    skill_trees.insert(
        49,
        vec![
            tree_entry(118, "Magicians Movement"),
            tree_entry(134, "Toughness"),
            tree_entry(163, "Spellcraft"),
            tree_entry(194, "Lucky"),
            tree_entry(214, "Mana Recovery"),
            tree_entry(1001, "Soul Cry"),
            tree_entry(1322, "Common Craft"),
        ],
    );
    skill_trees.insert(
        53,
        vec![
            tree_entry(1321, "Dwarven Craft"),
            tree_entry(194, "Lucky"),
            tree_entry(1322, "Common Craft"),
        ],
    );

    let sc = |id: i32, slot: i32, kind: i32| ShortcutTemplate {
        id,
        kind,
        slot,
        unknown: 1,
    };
    let fighter_sc = vec![sc(2, 0, 3), sc(5, 3, 3), sc(0, 9, 3)];
    let mystic_sc = vec![
        sc(2, 0, 3),
        sc(1177, 1, 2),
        sc(5, 3, 3),
        sc(1216, 8, 2),
        sc(0, 9, 3),
    ];
    let mut starter_shortcuts = HashMap::new();
    for cid in [0, 18, 31, 44, 53] {
        starter_shortcuts.insert(cid, fighter_sc.clone());
    }
    for cid in [10, 25, 38] {
        starter_shortcuts.insert(cid, mystic_sc.clone());
    }
    starter_shortcuts.insert(
        49,
        vec![sc(2, 0, 3), sc(1001, 1, 2), sc(5, 3, 3), sc(0, 9, 3)],
    );

    (starter_shortcuts, skill_trees, skill_defs)
}

fn load_item_directory(
    dir: &Path,
    items: &mut HashMap<u32, ItemTemplate>,
    item_meta: &mut HashMap<u32, ItemTextMeta>,
    item_wire: &mut HashMap<u32, ItemWireMeta>,
) -> Result<(), DataLoadError> {
    let read_dir = fs::read_dir(dir).map_err(|err| DataLoadError::Io {
        path: dir.to_path_buf(),
        message: err.to_string(),
    })?;

    let mut files: Vec<PathBuf> = Vec::new();
    for entry_res in read_dir {
        let entry = entry_res.map_err(|err| DataLoadError::Io {
            path: dir.to_path_buf(),
            message: err.to_string(),
        })?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        // Skip `.schema.json` and any non-JSON or hidden files.
        if file_name.starts_with('.') || !file_name.ends_with(".json") {
            continue;
        }
        files.push(path);
    }

    // Load base catalog files (`armors.json`, `weapons.json`, `others.json`) before `c4_*.json`
    // overrides so first-match-wins matches `DataCache.js`.
    files.sort_by(|a, b| {
        let a_name = a.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let b_name = b.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let a_is_c4 = a_name.starts_with("c4_");
        let b_is_c4 = b_name.starts_with("c4_");
        a_is_c4.cmp(&b_is_c4).then_with(|| a_name.cmp(b_name))
    });

    for file_path in files {
        let root = read_json_file(&file_path)?;
        let Some(arr) = root.as_array() else {
            // Skip non-array JSON files cleanly (e.g. schema/metadata objects).
            continue;
        };
        for raw_item in arr {
            insert_item_row(raw_item, items, item_meta, item_wire);
        }
    }

    Ok(())
}

fn insert_item_row(
    raw_item: &JsonValue,
    items: &mut HashMap<u32, ItemTemplate>,
    item_meta: &mut HashMap<u32, ItemTextMeta>,
    item_wire: &mut HashMap<u32, ItemWireMeta>,
) {
    let Some(self_id) = raw_item.get("selfId").and_then(JsonValue::as_u32) else {
        return;
    };
    if items.contains_key(&self_id) {
        return;
    }
    let tmpl = raw_item.get("template");
    let stats = raw_item.get("stats");
    let etc = raw_item.get("etc");

    let name = tmpl
        .and_then(|t| t.get("name"))
        .and_then(JsonValue::as_str)
        .unwrap_or("")
        .to_string();
    let kind = tmpl
        .and_then(|t| t.get("kind"))
        .and_then(JsonValue::as_str)
        .unwrap_or("")
        .to_string();
    let class1 = tmpl
        .and_then(|t| t.get("class1"))
        .and_then(JsonValue::as_i64)
        .unwrap_or(0) as i16;
    let class2 = tmpl
        .and_then(|t| t.get("class2"))
        .and_then(JsonValue::as_i64)
        .unwrap_or(0) as i16;
    let mass = tmpl.map(|t| get_f64_or(t, "mass", 0.0)).unwrap_or(0.0);
    let price = tmpl.map(|t| get_f64_or(t, "price", 0.0)).unwrap_or(0.0);

    let slot = etc
        .and_then(|e| e.get("slot"))
        .and_then(JsonValue::as_u32)
        .unwrap_or(0);
    let cristals = etc
        .and_then(|e| e.get("cristals"))
        .and_then(JsonValue::as_u32)
        .unwrap_or(0);
    let soulshots = etc
        .and_then(|e| e.get("soulshot"))
        .and_then(JsonValue::as_u32)
        .unwrap_or(0)
        .min(255) as u8;
    let spiritshots = etc
        .and_then(|e| e.get("spiritshot"))
        .and_then(JsonValue::as_u32)
        .unwrap_or(0)
        .min(255) as u8;
    let bow_mp = etc.map(|e| get_f64_or(e, "mp", 0.0)).unwrap_or(0.0);
    let rank_str = etc
        .and_then(|e| e.get("rank"))
        .and_then(JsonValue::as_str)
        .unwrap_or("");
    let rank_code = match rank_str.to_ascii_lowercase().as_str() {
        "d" => ITEM_RANK_D,
        "c" => ITEM_RANK_C,
        "b" => ITEM_RANK_B,
        "a" => ITEM_RANK_A,
        "s" => ITEM_RANK_S,
        _ => ITEM_RANK_NONE,
    };

    let stackable_opt = etc.and_then(|e| e.get("stackable")).and_then(JsonValue::as_bool);
    let consumable = etc
        .and_then(|e| e.get("consumable"))
        .and_then(JsonValue::as_bool)
        .unwrap_or(false);
    let is_quest = kind == "Other.Quest";
    let stackable_strict = stackable_opt == Some(true);

    let mut flags = 0u16;
    if stackable_opt != Some(false) {
        flags |= ITEM_FLAG_STACKABLE;
    }
    if consumable {
        flags |= ITEM_FLAG_CONSUMABLE;
    }
    if is_quest {
        flags |= ITEM_FLAG_QUEST;
    }
    if stackable_strict {
        flags |= ITEM_FLAG_STACKABLE_STRICT;
    }

    items.insert(
        self_id,
        ItemTemplate {
            self_id,
            price,
            mass,
            p_atk: stats.map(|s| get_f64_or(s, "pAtk", 0.0)).unwrap_or(0.0),
            p_atk_rnd: stats.map(|s| get_f64_or(s, "pAtkRnd", 0.0)).unwrap_or(0.0),
            m_atk: stats.map(|s| get_f64_or(s, "mAtk", 0.0)).unwrap_or(0.0),
            p_def: stats.map(|s| get_f64_or(s, "pDef", 0.0)).unwrap_or(0.0),
            m_def: stats.map(|s| get_f64_or(s, "mDef", 0.0)).unwrap_or(0.0),
            crit: stats.map(|s| get_f64_or(s, "crit", 0.0)).unwrap_or(0.0),
            atk_spd: stats.map(|s| get_f64_or(s, "atkSpd", 0.0)).unwrap_or(0.0),
            accur: stats.map(|s| get_f64_or(s, "accur", 0.0)).unwrap_or(0.0),
            evasion: stats.map(|s| get_f64_or(s, "evasion", 0.0)).unwrap_or(0.0),
            attack_range: stats
                .map(|s| get_f64_or(s, "attackRange", 0.0))
                .unwrap_or(0.0),
            reuse_delay: stats
                .map(|s| get_f64_or(s, "reuseDelay", 0.0))
                .unwrap_or(0.0),
            shield_rate: stats
                .map(|s| get_f64_or(s, "shieldRate", 0.0))
                .unwrap_or(0.0),
            max_mp: stats.map(|s| get_f64_or(s, "maxMp", 0.0)).unwrap_or(0.0),
            bow_mp,
            cristals,
            slot,
            rank_code,
            soulshots,
            spiritshots,
            flags,
        },
    );

    item_meta.insert(
        self_id,
        ItemTextMeta {
            name: name.clone(),
            kind,
            rank: rank_str.to_string(),
        },
    );

    item_wire.insert(
        self_id,
        ItemWireMeta {
            self_id,
            name,
            class1,
            class2,
            slot,
            stackable: stackable_strict,
            mass,
            price,
        },
    );
}

/// Appends the `GrandBosses.items` rows (`data/RaidBoss/c4_grand_bosses.json`)
/// after the regular item catalogs, matching `DataCache.items.push(...)`.
fn load_grand_boss_items(
    data_dir: &Path,
    items: &mut HashMap<u32, ItemTemplate>,
    item_meta: &mut HashMap<u32, ItemTextMeta>,
    item_wire: &mut HashMap<u32, ItemWireMeta>,
) -> Result<(), DataLoadError> {
    let path = data_dir.join("RaidBoss").join("c4_grand_bosses.json");
    if !path.is_file() {
        return Ok(());
    }
    let root = read_json_file(&path)?;
    let Some(rows) = root.get("items").and_then(JsonValue::as_array) else {
        return Ok(());
    };
    for raw_item in rows {
        insert_item_row(raw_item, items, item_meta, item_wire);
    }
    Ok(())
}

fn load_recipes(
    data_dir: &Path,
) -> Result<(HashMap<i32, RecipeEntry>, HashMap<i32, RecipeEntry>), DataLoadError> {
    let mut by_id = HashMap::new();
    let mut by_item_id = HashMap::new();
    let csv_path = data_dir.join("Recipes").join("recipes.csv");
    if !csv_path.exists() {
        return Ok((by_id, by_item_id));
    }
    let raw = fs::read_to_string(&csv_path).map_err(|err| DataLoadError::Io {
        path: csv_path.clone(),
        message: err.to_string(),
    })?;
    for recipe in parse_recipes_csv(&raw) {
        if recipe.recipe_item_id > 0 {
            by_item_id
                .entry(recipe.recipe_item_id)
                .or_insert_with(|| recipe.clone());
        }
        if recipe.recipe_id > 0 {
            by_id.entry(recipe.recipe_id).or_insert(recipe);
        }
    }
    Ok((by_id, by_item_id))
}

fn load_extractable_items(
    data_dir: &Path,
) -> Result<HashMap<u32, ExtractableEntry>, DataLoadError> {
    let mut by_item_id = HashMap::new();
    let csv_path = data_dir
        .join("ExtractableItems")
        .join("extractable_items.csv");
    if !csv_path.exists() {
        return Ok(by_item_id);
    }
    let raw = fs::read_to_string(&csv_path).map_err(|err| DataLoadError::Io {
        path: csv_path.clone(),
        message: err.to_string(),
    })?;
    for entry in parse_extractable_csv(&raw) {
        if entry.self_id > 0 {
            by_item_id
                .entry(entry.self_id as u32)
                .or_insert(entry);
        }
    }
    Ok(by_item_id)
}

fn load_henna_catalog(
    data_dir: &Path,
) -> Result<
    (
        HashMap<i32, l2_c4_rules_core::henna::HennaSymbol>,
        HashMap<i32, Vec<i32>>,
    ),
    DataLoadError,
> {
    let mut by_symbol = HashMap::new();
    let mut trees_by_class = HashMap::new();
    let henna_path = data_dir.join("Henna").join("c4-henna.json");
    if henna_path.exists() {
        let root = read_json_file(&henna_path)?;
        if let Some(symbols) = root.get("symbols").and_then(JsonValue::as_array) {
            for s in symbols {
                let (Some(id), Some(dye_id), Some(price)) = (
                    s.get("id").and_then(JsonValue::as_i64),
                    s.get("dyeSelfId").and_then(JsonValue::as_i64),
                    s.get("price").and_then(JsonValue::as_i64),
                ) else {
                    continue;
                };
                let symbol = l2_c4_rules_core::henna::HennaSymbol {
                    symbol_id: id as i32,
                    dye_item_id: dye_id as i32,
                    price,
                    stat_int: s.get("INT").and_then(JsonValue::as_i64).unwrap_or(0) as i32,
                    stat_str: s.get("STR").and_then(JsonValue::as_i64).unwrap_or(0) as i32,
                    stat_con: s.get("CON").and_then(JsonValue::as_i64).unwrap_or(0) as i32,
                    stat_men: s.get("MEN").and_then(JsonValue::as_i64).unwrap_or(0) as i32,
                    stat_dex: s.get("DEX").and_then(JsonValue::as_i64).unwrap_or(0) as i32,
                    stat_wit: s.get("WIT").and_then(JsonValue::as_i64).unwrap_or(0) as i32,
                };
                by_symbol.insert(symbol.symbol_id, symbol);
            }
        }
    }
    let trees_path = data_dir.join("Henna").join("c4-henna-trees.json");
    if trees_path.exists() {
        let root = read_json_file(&trees_path)?;
        if let Some(trees) = root.get("trees").and_then(JsonValue::as_object) {
            for (class_str, arr) in trees {
                let Ok(class_id) = class_str.parse::<i32>() else {
                    continue;
                };
                if let Some(items) = arr.as_array() {
                    let ids: Vec<i32> = items
                        .iter()
                        .filter_map(JsonValue::as_i64)
                        .map(|v| v as i32)
                        .collect();
                    trees_by_class.insert(class_id, ids);
                }
            }
        }
    }
    Ok((by_symbol, trees_by_class))
}

fn load_pet_catalog(data_dir: &Path) -> Result<PetCatalog, DataLoadError> {
    let stats_path = data_dir.join("Pets").join("c4-stats.json");
    let collision_path = data_dir.join("Pets").join("c4-collision.json");
    let mut stats_by_npc: HashMap<u32, Vec<PetLevelStats>> = HashMap::new();
    let mut exp_tables: HashMap<u32, Vec<(i64, i64)>> = HashMap::new();
    let mut collisions: HashMap<u32, PetCollision> = HashMap::new();

    if stats_path.exists() {
        let root = read_json_file(&stats_path)?;
        if let Some(rows) = root.get("rows").and_then(JsonValue::as_array) {
            for r in rows {
                let (Some(npc_id_i), Some(level_i), Some(exp)) = (
                    r.get("npcId").and_then(JsonValue::as_i64),
                    r.get("level").and_then(JsonValue::as_i64),
                    r.get("exp").and_then(JsonValue::as_i64),
                ) else {
                    continue;
                };
                let (Ok(npc_id), Ok(level)) = (u32::try_from(npc_id_i), i32::try_from(level_i))
                else {
                    continue;
                };
                let f = |k: &str| r.get(k).and_then(JsonValue::as_f64).unwrap_or(0.0);
                let i = |k: &str| r.get(k).and_then(JsonValue::as_i64).unwrap_or(0) as i32;
                stats_by_npc.entry(npc_id).or_default().push(PetLevelStats {
                    npc_id,
                    level,
                    exp,
                    max_hp: f("maxHp"),
                    max_mp: f("maxMp"),
                    p_atk: f("pAtk"),
                    p_def: f("pDef"),
                    m_atk: f("mAtk"),
                    m_def: f("mDef"),
                    accur: f("accur"),
                    evasion: f("evasion"),
                    critical: i("critical"),
                    run_spd: i("run"),
                    atk_spd: i("atkSpd"),
                    cast_spd: i("castSpd"),
                    max_feed: i("maxFeed"),
                    feed_battle: i("feedBattle"),
                    feed_normal: i("feedNormal"),
                    rev_hp: f("revHp"),
                    rev_mp: f("revMp"),
                });
            }
            for (npc_id, rows) in &mut stats_by_npc {
                rows.sort_by_key(|r| r.level);
                let table: Vec<(i64, i64)> = rows
                    .iter()
                    .map(|r| (i64::from(r.level), r.exp))
                    .collect();
                exp_tables.insert(*npc_id, table);
            }
        }
    }

    if collision_path.exists() {
        let root = read_json_file(&collision_path)?;
        if let Some(map) = root.get("collision").and_then(JsonValue::as_object) {
            for (key, val) in map {
                let Ok(npc_id) = key.parse::<u32>() else {
                    continue;
                };
                let radius = val.get("radius").and_then(JsonValue::as_f64).unwrap_or(10.0);
                let size = val.get("size").and_then(JsonValue::as_f64).unwrap_or(15.0);
                collisions.insert(npc_id, PetCollision { radius, size });
            }
        }
    }

    let mut skills: HashMap<u32, SkillDef> = HashMap::new();
    let skills_path = data_dir.join("Pets").join("c4-skills.json");
    if skills_path.exists() {
        let root = read_json_file(&skills_path)?;
        if let Some(arr) = root.get("skills").and_then(JsonValue::as_array) {
            for raw in arr {
                if let Some(def) = parse_skill_def(raw) {
                    skills.entry(def.self_id).or_insert(def);
                }
            }
        }
    }

    Ok(PetCatalog {
        stats_by_npc,
        exp_tables,
        collisions,
        skills,
    })
}

fn load_diamond_exchanges(data_dir: &Path) -> Result<DiamondExchangeTable, DataLoadError> {
    let path = data_dir
        .join("Items")
        .join("dimensional_diamond_exchanges.json");
    if !path.exists() {
        return Ok(DiamondExchangeTable::default());
    }
    let root = read_json_file(&path)?;
    let mut npcs = HashSet::new();
    if let Some(arr) = root.get("npcs").and_then(JsonValue::as_array) {
        for v in arr {
            if let Some(id) = v.as_f64().and_then(|n| {
                (n.is_finite() && n > 0.0).then_some(n as u32)
            }) {
                npcs.insert(id);
            }
        }
    }
    let mut recipes = Vec::new();
    if let Some(arr) = root.get("recipes").and_then(JsonValue::as_array) {
        for v in arr {
            let Some(item_id) = v
                .get("itemId")
                .and_then(JsonValue::as_f64)
                .and_then(|n| (n.is_finite() && n > 0.0).then_some(n as u32))
            else {
                continue;
            };
            let Some(cost) = v
                .get("cost")
                .and_then(JsonValue::as_f64)
                .and_then(|n| (n.is_finite() && n > 0.0).then_some(n as i64))
            else {
                continue;
            };
            recipes.push(DiamondExchangeRecipe { item_id, cost });
        }
    }
    Ok(DiamondExchangeTable { npcs, recipes })
}

/// Loads the passive part of `data/Items/weapon_sa.json` (`C4WeaponSA.effect`).
///
/// Only stats and conditions relevant to stat calculation are retained; proc
/// definitions (critical/cast triggers, shot cost modifiers) belong to combat.
fn load_weapon_sa(data_dir: &Path) -> Result<HashMap<u32, WeaponSaDef>, DataLoadError> {
    let path = data_dir.join("Items").join("weapon_sa.json");
    if !path.exists() {
        return Ok(HashMap::new());
    }
    let root = read_json_file(&path)?;
    let Some(weapons) = root.get("weapons").and_then(JsonValue::as_object) else {
        return Err(DataLoadError::InvalidSchema {
            path,
            message: "expected \"weapons\" object".to_string(),
        });
    };
    let mut out = HashMap::with_capacity(weapons.len());
    for (key, raw) in weapons {
        let Ok(self_id) = key.parse::<u32>() else {
            continue;
        };
        let name = raw
            .get("name")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .to_string();
        let passive = raw.get("passive");
        let passive_skill_id = passive
            .and_then(|p| p.get("skillId"))
            .and_then(JsonValue::as_i64)
            .map(|v| v as i32);
        let passive_level = passive
            .and_then(|p| p.get("level"))
            .and_then(JsonValue::as_i64)
            .map(|v| v as i32);
        let mut stats = numeric_stat_pairs(raw.get("stats"));
        if let Some(absorb_dam) = weapon_sa_hp_drain_correction(self_id) {
            if !stats.iter().any(|(key, _)| key == "absorbDam") {
                stats.push(("absorbDam".to_string(), absorb_dam));
            }
        }
        let mut conditional_stats = Vec::new();
        if let Some(entries) = raw.get("conditionalStats").and_then(JsonValue::as_array) {
            for entry in entries {
                let condition = entry.get("condition");
                let hp_at_most = condition
                    .and_then(|c| c.get("actorHpPercentAtMost"))
                    .and_then(JsonValue::as_f64);
                let min_enchant_level = condition
                    .and_then(|c| c.get("minEnchantLevel"))
                    .and_then(JsonValue::as_f64)
                    .map(|v| v as i32)
                    .unwrap_or(0);
                let stats = numeric_stat_pairs(entry.get("stats"));
                if stats.is_empty() {
                    continue;
                }
                conditional_stats.push(WeaponSaConditionalStat {
                    hp_at_most,
                    min_enchant_level,
                    stats,
                });
            }
        }
        let attack_angle = raw
            .get("attackAngle")
            .and_then(JsonValue::as_f64)
            .filter(|v| v.is_finite() && *v > 0.0);
        let cheap_shot = raw.get("cheapShot").and_then(|cs| {
            let mp = cs.get("mp").and_then(JsonValue::as_i64)?;
            let chance = cs.get("chance").and_then(JsonValue::as_f64)?;
            (mp >= 0 && chance.is_finite() && chance > 0.0).then_some((mp, chance))
        });
        out.insert(
            self_id,
            WeaponSaDef {
                name,
                passive_skill_id,
                passive_level,
                stats,
                conditional_stats,
                attack_angle,
                cheap_shot,
            },
        );
    }
    Ok(out)
}

/// Collects finite numeric entries of a JSON stat object as `(key, value)`.
fn numeric_stat_pairs(raw: Option<&JsonValue>) -> Vec<(String, f64)> {
    let Some(map) = raw.and_then(JsonValue::as_object) else {
        return Vec::new();
    };
    map.iter()
        .filter_map(|(key, value)| value.as_f64().map(|v| (key.clone(), v)))
        .collect()
}

fn parse_npc_template(raw: &JsonValue) -> Option<NpcTemplate> {
    let self_id = raw.get("selfId").and_then(JsonValue::as_u32)?;
    let tmpl = raw.get("template")?;
    let base = raw.get("base");
    let stats = raw.get("stats");
    let speed = raw.get("speed");
    let vitals = raw.get("vitals");
    let collision = raw.get("collision");
    let equip = raw.get("equipment");
    let rewards = raw.get("rewards");
    let traits = raw.get("traits");

    let display_id = tmpl.get("displayId").and_then(JsonValue::as_u32);
    let kind = tmpl
        .get("kind")
        .and_then(JsonValue::as_str)
        .unwrap_or("Npc")
        .to_string();
    let name = tmpl
        .get("name")
        .and_then(JsonValue::as_str)
        .unwrap_or("")
        .to_string();
    let title = tmpl
        .get("title")
        .and_then(JsonValue::as_str)
        .unwrap_or("")
        .to_string();
    let level = tmpl.get("level").and_then(JsonValue::as_i64).unwrap_or(1) as i32;
    let hostile = tmpl
        .get("hostile")
        .and_then(JsonValue::as_bool)
        .unwrap_or(false);
    let raid_boss = tmpl
        .get("raidBoss")
        .and_then(JsonValue::as_bool)
        .unwrap_or(false);

    Some(NpcTemplate {
        self_id,
        display_id,
        kind,
        name,
        title,
        level,
        hostile,
        raid_boss,
        base_str: base.and_then(|b| b.get("str")).and_then(JsonValue::as_i64).unwrap_or(40) as i32,
        base_dex: base.and_then(|b| b.get("dex")).and_then(JsonValue::as_i64).unwrap_or(30) as i32,
        base_con: base.and_then(|b| b.get("con")).and_then(JsonValue::as_i64).unwrap_or(43) as i32,
        base_int: base.and_then(|b| b.get("int")).and_then(JsonValue::as_i64).unwrap_or(21) as i32,
        base_wit: base.and_then(|b| b.get("wit")).and_then(JsonValue::as_i64).unwrap_or(20) as i32,
        base_men: base.and_then(|b| b.get("men")).and_then(JsonValue::as_i64).unwrap_or(10) as i32,
        p_atk: stats.map(|s| get_f64_or(s, "pAtk", 4.0)).unwrap_or(4.0),
        p_atk_rnd: stats.map(|s| get_f64_or(s, "pAtkRnd", 10.0)).unwrap_or(10.0),
        p_def: stats.map(|s| get_f64_or(s, "pDef", 40.0)).unwrap_or(40.0),
        m_atk: stats.map(|s| get_f64_or(s, "mAtk", 3.0)).unwrap_or(3.0),
        m_def: stats.map(|s| get_f64_or(s, "mDef", 30.0)).unwrap_or(30.0),
        accur: stats.map(|s| get_f64_or(s, "accur", 0.0)).unwrap_or(0.0),
        evasion: stats.map(|s| get_f64_or(s, "evasion", 0.0)).unwrap_or(0.0),
        crit: stats.map(|s| get_f64_or(s, "crit", 40.0)).unwrap_or(40.0),
        atk_spd: stats
            .and_then(|s| s.get("atkSpd"))
            .and_then(JsonValue::as_i64)
            .unwrap_or(253) as i32,
        cast_spd: stats
            .and_then(|s| s.get("castSpd"))
            .and_then(JsonValue::as_i64)
            .unwrap_or(333) as i32,
        atk_radius: stats
            .and_then(|s| s.get("atkRadius"))
            .and_then(JsonValue::as_i64)
            .unwrap_or(40) as i32,
        walk_spd: speed
            .and_then(|s| s.get("walk"))
            .and_then(JsonValue::as_i64)
            .unwrap_or(20)
            .max(1) as i32,
        run_spd: speed
            .and_then(|s| s.get("run"))
            .and_then(JsonValue::as_i64)
            .unwrap_or(50)
            .max(1) as i32,
        max_hp: vitals.map(|v| get_f64_or(v, "maxHp", 50.0)).unwrap_or(50.0).max(1.0),
        max_mp: vitals.map(|v| get_f64_or(v, "maxMp", 30.0)).unwrap_or(30.0).max(0.0),
        rev_hp: vitals.map(|v| get_f64_or(v, "revHp", 2.0)).unwrap_or(2.0).max(0.0),
        rev_mp: vitals.map(|v| get_f64_or(v, "revMp", 0.9)).unwrap_or(0.9).max(0.0),
        corpse_time_ms: vitals
            .and_then(|v| v.get("corpseTime"))
            .and_then(JsonValue::as_i64)
            .unwrap_or(7000)
            .max(0) as u64,
        radius: collision.map(|c| get_f64_or(c, "radius", 8.0)).unwrap_or(8.0),
        size: collision.map(|c| get_f64_or(c, "size", 16.0)).unwrap_or(16.0),
        weapon: equip
            .and_then(|e| e.get("weapon"))
            .and_then(JsonValue::as_i64)
            .unwrap_or(0) as i32,
        shield: equip
            .and_then(|e| e.get("shield"))
            .and_then(JsonValue::as_i64)
            .unwrap_or(0) as i32,
        armor: equip
            .and_then(|e| e.get("armor"))
            .and_then(JsonValue::as_i64)
            .unwrap_or(0) as i32,
        reuse_time: equip
            .and_then(|e| e.get("reuseTime"))
            .and_then(JsonValue::as_i64)
            .unwrap_or(0) as i32,
        exp: rewards.map(|r| get_f64_or(r, "exp", 0.0)).unwrap_or(0.0),
        sp: rewards
            .and_then(|r| r.get("sp"))
            .and_then(JsonValue::as_i64)
            .unwrap_or(0),
        strong_type_max_hp_mul: 1.0,
        strong_type_skill_ids: Vec::new(),
        race: traits
            .and_then(|t| t.get("race"))
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .to_string(),
        // Pre-cutover NpcTraits.isUndead: the undead flag or race 'undead'.
        undead: is_undead_trait(
            traits
                .and_then(|t| t.get("undead"))
                .and_then(JsonValue::as_bool)
                .unwrap_or(false),
            traits
                .and_then(|t| t.get("race"))
                .and_then(JsonValue::as_str)
                .unwrap_or(""),
        ),
        passive_damage_modifiers: DamageModifierStats::default(),
        passive_abnormal_mods: AbnormalResistMods::default(),
    })
}

fn insert_npc_array(
    arr: &[JsonValue],
    out: &mut HashMap<u32, Arc<NpcTemplate>>,
    clans: &mut HashMap<u32, NpcClanMeta>,
    skip_ids: Option<&HashSet<u32>>,
    skip_135: bool,
) {
    for raw in arr {
        let Some(tmpl) = parse_npc_template(raw) else {
            continue;
        };
        if skip_135 && tmpl.self_id == 135 {
            continue;
        }
        if let Some(skip) = skip_ids {
            if skip.contains(&tmpl.self_id) {
                continue;
            }
        }
        let self_id = tmpl.self_id;
        if let std::collections::hash_map::Entry::Vacant(slot) = out.entry(self_id) {
            slot.insert(Arc::new(tmpl));
            clans.insert(self_id, parse_npc_clan(raw));
        }
    }
}

fn parse_npc_clan(raw: &JsonValue) -> NpcClanMeta {
    let Some(clan) = raw.get("clan") else {
        return NpcClanMeta::default();
    };
    let clan_name = clan
        .get("clanName")
        .and_then(JsonValue::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let help_radius = clan
        .get("helpRadius")
        .and_then(JsonValue::as_f64)
        .unwrap_or(0.0)
        .max(0.0);
    NpcClanMeta {
        clan_name,
        help_radius,
    }
}

/// Loads C4 NPC aggro ranges from `data/Npcs/aggro-ranges.json`. Explicit `0`
/// values are preserved so passive hostile-flagged NPCs do not aggro; missing
/// files or malformed/negative entries leave the 500-unit default in place.
fn load_npc_aggro_ranges(data_dir: &Path) -> Result<HashMap<u32, f32>, DataLoadError> {
    let path = data_dir.join("Npcs").join("aggro-ranges.json");
    let mut out = HashMap::new();
    if !path.exists() {
        return Ok(out);
    }
    let root = read_json_file(&path)?;
    let Some(ranges) = root.get("ranges").and_then(JsonValue::as_object) else {
        return Ok(out);
    };
    for (key, value) in ranges {
        let Ok(self_id) = key.parse::<u32>() else {
            continue;
        };
        let Some(range) = value.as_f64() else {
            continue;
        };
        if range.is_finite() && (0.0..=f64::from(f32::MAX)).contains(&range) {
            out.insert(self_id, range as f32);
        }
    }
    Ok(out)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(crate) fn npc_template_from_siege_def(
    def: &l2_siege_core::catalog_data::SiegeNpcTemplateDef,
) -> NpcTemplate {
    NpcTemplate {
        self_id: def.self_id,
        display_id: None,
        kind: def.kind.to_string(),
        name: def.name.to_string(),
        title: def.title.to_string(),
        level: def.level,
        hostile: def.hostile,
        raid_boss: false,
        base_str: def.str_stat,
        base_dex: def.dex_stat,
        base_con: def.con_stat,
        base_int: def.int_stat,
        base_wit: def.wit_stat,
        base_men: def.men_stat,
        p_atk: def.p_atk,
        p_atk_rnd: def.p_atk_rnd,
        p_def: def.p_def,
        m_atk: def.m_atk,
        m_def: def.m_def,
        accur: def.accur,
        evasion: 0.0,
        crit: 4.0,
        atk_spd: def.atk_spd.round() as i32,
        cast_spd: def.cast_spd.round() as i32,
        atk_radius: def.atk_radius.round() as i32,
        walk_spd: def.walk.round() as i32,
        run_spd: def.run.round() as i32,
        max_hp: def.max_hp,
        max_mp: def.max_mp,
        rev_hp: def.rev_hp,
        rev_mp: def.rev_mp,
        corpse_time_ms: def.corpse_time.max(0.0).round() as u64,
        radius: def.collision_radius,
        size: def.collision_size,
        weapon: def.weapon,
        shield: def.shield,
        armor: 0,
        reuse_time: def.reuse_time,
        exp: def.exp,
        sp: def.sp.round() as i64,
        strong_type_max_hp_mul: 1.0,
        strong_type_skill_ids: Vec::new(),
        race: String::new(),
        undead: false,
        passive_damage_modifiers: Default::default(),
        passive_abnormal_mods: Default::default(),
    }
}

fn apply_festival_monster_clans(
    templates: &HashMap<u32, Arc<NpcTemplate>>,
    clans: &mut HashMap<u32, NpcClanMeta>,
) {
    for &id in templates.keys() {
        if let Some((clan_name, help_radius)) = l2_siege_core::seven_signs::festival_monster_clan(id)
        {
            match clans.entry(id) {
                std::collections::hash_map::Entry::Vacant(slot) => {
                    slot.insert(NpcClanMeta {
                        clan_name: clan_name.to_string(),
                        help_radius,
                    });
                }
                std::collections::hash_map::Entry::Occupied(mut slot) => {
                    if slot.get().clan_name.is_empty() {
                        slot.insert(NpcClanMeta {
                            clan_name: clan_name.to_string(),
                            help_radius,
                        });
                    }
                }
            }
        }
    }
}

/// Loads C4 NPC wander-exclusion template ids from `data/Npcs/wander-exclusions.json`.
/// Missing file leaves an empty set.
fn load_npc_wander_exclusions(data_dir: &Path) -> Result<HashSet<u32>, DataLoadError> {
    let path = data_dir.join("Npcs").join("wander-exclusions.json");
    let mut out = HashSet::new();
    if !path.exists() {
        return Ok(out);
    }
    let root = read_json_file(&path)?;
    let Some(groups) = root.get("groups").and_then(JsonValue::as_object) else {
        return Ok(out);
    };
    for entries in groups.values() {
        let Some(arr) = entries.as_array() else {
            continue;
        };
        for value in arr {
            if let Some(id) = value.as_i64().and_then(|v| u32::try_from(v).ok()) {
                out.insert(id);
            }
        }
    }
    Ok(out)
}

/// Loads C4 town and peace-zone polygons from `data/World/c4_town_zones.json`
/// (missing file leaves an empty index; `isInPeaceZone` is then false).
fn load_world_zones(data_dir: &Path) -> Result<l2_world_data::zones::ZoneIndex, DataLoadError> {
    use l2_world_data::zones::{TownZone, ZoneIndex, ZonePoint};
    let path = data_dir.join("World").join("c4_town_zones.json");
    if !path.exists() {
        return Ok(ZoneIndex::default());
    }
    let root = read_json_file(&path)?;
    let parse_zone = |raw: &JsonValue, force_peace: bool| -> Option<TownZone> {
        let name = raw.get("name").and_then(JsonValue::as_str)?.to_string();
        let town_id = raw
            .get("townId")
            .and_then(JsonValue::as_i64)
            .unwrap_or(0) as i32;
        let peace = force_peace
            || raw
                .get("peace")
                .and_then(JsonValue::as_bool)
                .unwrap_or(false);
        let min_z = raw
            .get("minZ")
            .and_then(JsonValue::as_i64)
            .map(|v| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32);
        let max_z = raw
            .get("maxZ")
            .and_then(JsonValue::as_i64)
            .map(|v| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32);
        let underground = raw
            .get("underground")
            .and_then(JsonValue::as_bool)
            .unwrap_or(false);
        let outline: Vec<ZonePoint> = raw
            .get("outline")
            .and_then(JsonValue::as_array)?
            .iter()
            .filter_map(|node| {
                let x = node.get("x").and_then(JsonValue::as_i64)?;
                let y = node.get("y").and_then(JsonValue::as_i64)?;
                Some(ZonePoint {
                    x: x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
                    y: y.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
                })
            })
            .collect();
        if outline.len() < 3 {
            return None;
        }
        Some(TownZone::new(
            name,
            town_id,
            peace,
            min_z,
            max_z,
            underground,
            outline,
        ))
    };
    let towns = root
        .get("towns")
        .and_then(JsonValue::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|raw| parse_zone(raw, false))
                .collect()
        })
        .unwrap_or_default();
    let mut peace_zones: Vec<TownZone> = root
        .get("peaceZones")
        .and_then(JsonValue::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|raw| parse_zone(raw, true))
                .collect()
        })
        .unwrap_or_default();
    let sub_path = data_dir
        .join("World")
        .join("c4_town_peace_subpolygons.json");
    if sub_path.exists() {
        for raw in load_env_zone_array(&sub_path)? {
            if let Some(zone) = parse_zone(&raw, true) {
                peace_zones.push(zone);
            }
        }
    }
    Ok(ZoneIndex {
        towns,
        peace_zones,
    })
}

/// Loads C4 water-zone volumes from `data/World/c4_water_zones.json`
/// (missing file leaves an empty list; drowning checks then stay inactive).
fn load_clan_halls(data_dir: &Path) -> Result<Vec<ClanHallDef>, DataLoadError> {
    let path = data_dir.join("ClanHalls").join("catalog.json");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let root = read_json_file(&path)?;
    let Some(rows) = root.get("halls").and_then(JsonValue::as_array) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::with_capacity(rows.len());
    for raw in rows {
        let Some(id) = raw.get("id").and_then(JsonValue::as_i64) else {
            continue;
        };
        let name = raw
            .get("name")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .to_string();
        let town = raw
            .get("town")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .to_string();
        let grade = raw.get("grade").and_then(JsonValue::as_i64).unwrap_or(1);
        let auctionable = raw
            .get("auctionable")
            .and_then(JsonValue::as_bool)
            .unwrap_or(true);
        let minimum_bid = raw
            .get("minimumBid")
            .and_then(JsonValue::as_i64)
            .unwrap_or(0);
        let weekly_rent = raw
            .get("weeklyRent")
            .and_then(JsonValue::as_i64)
            .unwrap_or(0);
        let spawn = raw
            .get("spawn")
            .map(|sp| {
                (
                    sp.get("locX").and_then(JsonValue::as_i64).unwrap_or(0) as i32,
                    sp.get("locY").and_then(JsonValue::as_i64).unwrap_or(0) as i32,
                    sp.get("locZ").and_then(JsonValue::as_i64).unwrap_or(0) as i32,
                )
            })
            .unwrap_or((0, 0, 0));
        let bounds = raw.get("bounds").and_then(|b| {
            Some((
                b.get("minX")?.as_i64()? as i32,
                b.get("maxX")?.as_i64()? as i32,
                b.get("minY")?.as_i64()? as i32,
                b.get("maxY")?.as_i64()? as i32,
                b.get("minZ")?.as_i64()? as i32,
                b.get("maxZ")?.as_i64()? as i32,
            ))
        });
        let manager_ids = raw
            .get("managerIds")
            .and_then(JsonValue::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_i64().and_then(|n| u32::try_from(n).ok()))
                    .collect()
            })
            .unwrap_or_default();
        let doorman_ids = raw
            .get("doormanIds")
            .and_then(JsonValue::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_i64().and_then(|n| u32::try_from(n).ok()))
                    .collect()
            })
            .unwrap_or_default();
        out.push(ClanHallDef {
            id,
            name,
            town,
            grade,
            auctionable,
            minimum_bid,
            weekly_rent,
            spawn,
            bounds,
            manager_ids,
            doorman_ids,
        });
    }
    Ok(out)
}

fn load_clan_hall_doors(data_dir: &Path) -> Result<Vec<ClanHallDoorDef>, DataLoadError> {
    let path = data_dir.join("ClanHalls").join("doors.json");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let root = read_json_file(&path)?;
    let Some(rows) = root.as_array() else {
        return Err(DataLoadError::InvalidSchema {
            path,
            message: "expected top-level JSON array of clan hall doors".to_string(),
        });
    };
    let mut out = Vec::with_capacity(rows.len());
    for raw in rows {
        let Some(id_i64) = raw.get("id").and_then(JsonValue::as_i64) else {
            return Err(DataLoadError::InvalidSchema {
                path,
                message: "clan hall door missing integer id".to_string(),
            });
        };
        let Ok(id) = u32::try_from(id_i64) else {
            return Err(DataLoadError::InvalidSchema {
                path,
                message: format!("clan hall door id out of range: {id_i64}"),
            });
        };
        let Some(hall_id) = raw.get("hallId").and_then(JsonValue::as_i64) else {
            return Err(DataLoadError::InvalidSchema {
                path,
                message: format!("clan hall door {id} missing integer hallId"),
            });
        };
        let (Some(loc_x), Some(loc_y), Some(loc_z), Some(max_hp)) = (
            raw.get("locX").and_then(JsonValue::as_i64),
            raw.get("locY").and_then(JsonValue::as_i64),
            raw.get("locZ").and_then(JsonValue::as_i64),
            raw.get("maxHp").and_then(JsonValue::as_i64),
        ) else {
            return Err(DataLoadError::InvalidSchema {
                path,
                message: format!("clan hall door {id} missing coords or maxHp"),
            });
        };
        if max_hp <= 0 {
            return Err(DataLoadError::InvalidSchema {
                path,
                message: format!("clan hall door {id} maxHp must be > 0"),
            });
        }
        out.push(ClanHallDoorDef {
            id,
            hall_id,
            loc_x: loc_x as i32,
            loc_y: loc_y as i32,
            loc_z: loc_z as i32,
            max_hp,
        });
    }
    Ok(out)
}

fn load_clan_hall_support(
    data_dir: &Path,
) -> Result<HashMap<i64, Vec<ClanHallSupportBuff>>, DataLoadError> {
    let path = data_dir.join("ClanHalls").join("support.json");
    if !path.exists() {
        return Ok(HashMap::new());
    }
    let root = read_json_file(&path)?;
    let Some(obj) = root.as_object() else {
        return Err(DataLoadError::InvalidSchema {
            path,
            message: "expected top-level JSON object of support buff tiers".to_string(),
        });
    };
    let mut out = HashMap::with_capacity(obj.len());
    for (tier_key, val) in obj {
        let Ok(tier) = tier_key.parse::<i64>() else {
            return Err(DataLoadError::InvalidSchema {
                path,
                message: format!("invalid clan hall support tier key: {tier_key}"),
            });
        };
        let Some(rows) = val.as_array() else {
            return Err(DataLoadError::InvalidSchema {
                path,
                message: format!("clan hall support tier {tier} must be an array"),
            });
        };
        let mut buffs = Vec::with_capacity(rows.len());
        for raw in rows {
            let (Some(id_i64), Some(lvl_i64)) = (
                raw.get("id").and_then(JsonValue::as_i64),
                raw.get("level").and_then(JsonValue::as_i64),
            ) else {
                return Err(DataLoadError::InvalidSchema {
                    path,
                    message: format!("clan hall support tier {tier} entry missing id/level"),
                });
            };
            let (Ok(id), Ok(level)) = (u32::try_from(id_i64), i32::try_from(lvl_i64)) else {
                return Err(DataLoadError::InvalidSchema {
                    path,
                    message: format!(
                        "clan hall support tier {tier} entry out of range: id={id_i64} level={lvl_i64}"
                    ),
                });
            };
            let name = raw
                .get("name")
                .and_then(JsonValue::as_str)
                .unwrap_or("")
                .to_string();
            buffs.push(ClanHallSupportBuff { id, level, name });
        }
        out.insert(tier, buffs);
    }
    Ok(out)
}

fn load_garden_of_eva_doors(data_dir: &Path) -> Result<Vec<GardenOfEvaDoorDef>, DataLoadError> {
    let path = data_dir.join("World").join("garden_of_eva_doors.json");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let root = read_json_file(&path)?;
    let Some(rows) = root.get("doors").and_then(JsonValue::as_array) else {
        return Err(DataLoadError::InvalidSchema {
            path,
            message: "expected JSON object with doors[] array".to_string(),
        });
    };
    let mut out = Vec::with_capacity(rows.len());
    for raw in rows {
        let (
            Some(id_i64),
            Some(loc_x),
            Some(loc_y),
            Some(loc_z),
            Some(max_hp),
            Some(auto_open_i64),
            Some(auto_close_i64),
            Some(bd),
        ) = (
            raw.get("id").and_then(JsonValue::as_i64),
            raw.get("locX").and_then(JsonValue::as_i64),
            raw.get("locY").and_then(JsonValue::as_i64),
            raw.get("locZ").and_then(JsonValue::as_i64),
            raw.get("maxHp").and_then(JsonValue::as_i64),
            raw.get("autoOpenDelay").and_then(JsonValue::as_i64),
            raw.get("autoCloseDelay").and_then(JsonValue::as_i64),
            raw.get("bounds").and_then(JsonValue::as_object),
        ) else {
            return Err(DataLoadError::InvalidSchema {
                path,
                message: "Garden of Eva door missing id, coords, maxHp, auto delays, or bounds"
                    .to_string(),
            });
        };
        let Ok(id) = u32::try_from(id_i64) else {
            return Err(DataLoadError::InvalidSchema {
                path,
                message: format!("Garden of Eva door id out of range: {id_i64}"),
            });
        };
        if max_hp <= 0 || auto_open_i64 <= 0 || auto_close_i64 <= 0 {
            return Err(DataLoadError::InvalidSchema {
                path,
                message: format!(
                    "Garden of Eva door {id} maxHp/autoOpenDelay/autoCloseDelay must be > 0"
                ),
            });
        }
        let get_f64 = |key: &str| -> Result<f64, DataLoadError> {
            bd.get(key)
                .and_then(JsonValue::as_f64)
                .filter(|v| v.is_finite())
                .ok_or_else(|| DataLoadError::InvalidSchema {
                    path: path.clone(),
                    message: format!("Garden of Eva door {id} bounds missing finite {key}"),
                })
        };
        let bounds = [
            get_f64("minX")?,
            get_f64("minY")?,
            get_f64("minZ")?,
            get_f64("maxX")?,
            get_f64("maxY")?,
            get_f64("maxZ")?,
        ];
        if bounds[0] > bounds[3] || bounds[1] > bounds[4] || bounds[2] > bounds[5] {
            return Err(DataLoadError::InvalidSchema {
                path,
                message: format!("Garden of Eva door {id} bounds inverted"),
            });
        }
        let (Ok(loc_x), Ok(loc_y), Ok(loc_z), Ok(auto_open_delay_ms), Ok(auto_close_delay_ms)) = (
            i32::try_from(loc_x),
            i32::try_from(loc_y),
            i32::try_from(loc_z),
            u64::try_from(auto_open_i64),
            u64::try_from(auto_close_i64),
        ) else {
            return Err(DataLoadError::InvalidSchema {
                path,
                message: format!("Garden of Eva door {id} coord or delay out of range"),
            });
        };
        out.push(GardenOfEvaDoorDef {
            id,
            loc_x,
            loc_y,
            loc_z,
            max_hp,
            auto_open_delay_ms,
            auto_close_delay_ms,
            bounds,
        });
    }
    Ok(out)
}

fn load_world_doors(data_dir: &Path) -> Result<Vec<WorldDoorDef>, DataLoadError> {
    let mut out = Vec::new();
    for filename in [
        "cruma_doors.json",
        "sepulcher_doors.json",
        "colosseum_doors.json",
        "valakas_doors.json",
        "world_doors.json",
    ] {
        let path = data_dir.join("World").join(filename);
        if !path.exists() {
            continue;
        }
        let root = read_json_file(&path)?;
        let Some(rows) = root.get("doors").and_then(JsonValue::as_array) else {
            return Err(DataLoadError::InvalidSchema {
                path,
                message: "expected JSON object with doors[] array".to_string(),
            });
        };
        for raw in rows {
            let (Some(id_i64), Some(loc_x), Some(loc_y), Some(loc_z), Some(max_hp)) = (
                raw.get("id").and_then(JsonValue::as_i64),
                raw.get("locX").and_then(JsonValue::as_i64),
                raw.get("locY").and_then(JsonValue::as_i64),
                raw.get("locZ").and_then(JsonValue::as_i64),
                raw.get("maxHp").and_then(JsonValue::as_i64),
            ) else {
                return Err(DataLoadError::InvalidSchema {
                    path,
                    message: "world door missing id, coords, or maxHp".to_string(),
                });
            };
            let Ok(id) = u32::try_from(id_i64) else {
                return Err(DataLoadError::InvalidSchema {
                    path,
                    message: format!("world door id out of range: {id_i64}"),
                });
            };
            if max_hp <= 0 {
                return Err(DataLoadError::InvalidSchema {
                    path,
                    message: format!("world door {id} maxHp must be > 0"),
                });
            }
            let open_by_default = raw
                .get("openByDefault")
                .and_then(JsonValue::as_bool)
                .unwrap_or(false);
            let bounds = raw.get("bounds").and_then(|b| {
                Some([
                    b.get("minX")?.as_f64()?,
                    b.get("minY")?.as_f64()?,
                    b.get("minZ")?.as_f64()?,
                    b.get("maxX")?.as_f64()?,
                    b.get("maxY")?.as_f64()?,
                    b.get("maxZ")?.as_f64()?,
                ])
            });
            out.push(WorldDoorDef {
                id,
                loc_x: loc_x as i32,
                loc_y: loc_y as i32,
                loc_z: loc_z as i32,
                max_hp,
                open_by_default,
                bounds,
            });
        }
    }
    Ok(out)
}

fn parse_polygon_zone(
    path: &Path,
    raw: &JsonValue,
) -> Result<l2_world_data::zones::PolygonZone, DataLoadError> {
    let (Some(min_z), Some(max_z), Some(pts_raw)) = (
        raw.get("minZ").and_then(JsonValue::as_i64),
        raw.get("maxZ").and_then(JsonValue::as_i64),
        raw.get("outline").and_then(JsonValue::as_array),
    ) else {
        return Err(DataLoadError::InvalidSchema {
            path: path.to_path_buf(),
            message: "zone missing minZ, maxZ, or outline[]".to_string(),
        });
    };
    if pts_raw.len() < 3 {
        return Err(DataLoadError::InvalidSchema {
            path: path.to_path_buf(),
            message: "zone outline must have at least 3 vertices".to_string(),
        });
    }
    let mut outline = Vec::with_capacity(pts_raw.len());
    for pt in pts_raw {
        let (Some(x), Some(y)) = (
            pt.get("x").and_then(JsonValue::as_i64),
            pt.get("y").and_then(JsonValue::as_i64),
        ) else {
            return Err(DataLoadError::InvalidSchema {
                path: path.to_path_buf(),
                message: "zone outline vertex missing integer x/y".to_string(),
            });
        };
        outline.push(l2_world_data::zones::ZonePoint {
            x: x as i32,
            y: y as i32,
        });
    }
    Ok(l2_world_data::zones::PolygonZone::new(
        min_z as i32,
        max_z as i32,
        outline,
    ))
}

fn load_env_zone_array(path: &Path) -> Result<Vec<JsonValue>, DataLoadError> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let root = read_json_file(path)?;
    let Some(rows) = root.get("zones").and_then(JsonValue::as_array) else {
        return Err(DataLoadError::InvalidSchema {
            path: path.to_path_buf(),
            message: "expected JSON object with zones[] array".to_string(),
        });
    };
    Ok(rows.to_vec())
}

fn load_environmental_zones(
    data_dir: &Path,
) -> Result<l2_world_data::zones::EnvironmentalZones, DataLoadError> {
    let world_dir = data_dir.join("World");
    let mut env = l2_world_data::zones::EnvironmentalZones::default();

    let dmg_path = world_dir.join("c4_damage_zones.json");
    for raw in load_env_zone_array(&dmg_path)? {
        let id = raw
            .get("id")
            .and_then(JsonValue::as_i64)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| DataLoadError::InvalidSchema {
                path: dmg_path.clone(),
                message: "damage zone missing valid u32 id".to_string(),
            })?;
        let name = raw
            .get("name")
            .and_then(JsonValue::as_str)
            .unwrap_or_default()
            .to_string();
        let shape = parse_polygon_zone(&dmg_path, &raw)?;
        let dmg_hp_per_sec = raw
            .get("dmgHpSec")
            .and_then(JsonValue::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(0.0);
        let dmg_mp_per_sec = raw
            .get("dmgMpSec")
            .and_then(JsonValue::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(0.0);
        let initial_delay_ms = raw
            .get("initialDelayMs")
            .and_then(JsonValue::as_i64)
            .unwrap_or(10)
            .max(0) as u64;
        let reuse_ms = raw
            .get("reuseMs")
            .and_then(JsonValue::as_i64)
            .unwrap_or(5_000)
            .max(100) as u64;
        let default_enabled = raw
            .get("defaultEnabled")
            .and_then(JsonValue::as_bool)
            .unwrap_or(true);
        env.damage.push(l2_world_data::zones::DamageZoneDef {
            id,
            name,
            shape,
            dmg_hp_per_sec,
            dmg_mp_per_sec,
            initial_delay_ms,
            reuse_ms,
            default_enabled,
        });
    }

    let poison_path = world_dir.join("c4_poison_zones.json");
    for raw in load_env_zone_array(&poison_path)? {
        let id = raw
            .get("id")
            .and_then(JsonValue::as_i64)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| DataLoadError::InvalidSchema {
                path: poison_path.clone(),
                message: "poison zone missing valid u32 id".to_string(),
            })?;
        let skill_id = raw
            .get("skillId")
            .and_then(JsonValue::as_i64)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| DataLoadError::InvalidSchema {
                path: poison_path.clone(),
                message: format!("poison zone {id} missing valid skillId"),
            })?;
        let name = raw
            .get("name")
            .and_then(JsonValue::as_str)
            .unwrap_or_default()
            .to_string();
        let shape = parse_polygon_zone(&poison_path, &raw)?;
        let skill_level = raw
            .get("skillLevel")
            .and_then(JsonValue::as_i64)
            .unwrap_or(1)
            .max(1) as i32;
        let chance_pct = raw
            .get("chance")
            .and_then(JsonValue::as_i64)
            .unwrap_or(100)
            .clamp(0, 100) as u32;
        let initial_delay_ms = raw
            .get("initialDelayMs")
            .and_then(JsonValue::as_i64)
            .unwrap_or(0)
            .max(0) as u64;
        let reuse_ms = raw
            .get("reuseMs")
            .and_then(JsonValue::as_i64)
            .unwrap_or(5_000)
            .max(100) as u64;
        let default_enabled = raw
            .get("defaultEnabled")
            .and_then(JsonValue::as_bool)
            .unwrap_or(true);
        let duration_ms = raw
            .get("durationMs")
            .and_then(JsonValue::as_i64)
            .unwrap_or(6_000)
            .max(1_000) as u64;
        let tick_ms = raw
            .get("tickMs")
            .and_then(JsonValue::as_i64)
            .unwrap_or(0)
            .max(0) as u64;
        let dmg_per_tick = raw
            .get("dmgPerTick")
            .and_then(JsonValue::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(0.0);
        let p_atk_spd_mul = raw
            .get("pAtkSpdMul")
            .and_then(JsonValue::as_f64)
            .filter(|v| v.is_finite() && *v > 0.0);
        let abnormal = raw
            .get("abnormal")
            .and_then(JsonValue::as_str)
            .map(str::to_string);
        let mut extra_skills = Vec::new();
        if let Some(extra_val) = raw.get("extraSkills") {
            let Some(extra_rows) = extra_val.as_array() else {
                return Err(DataLoadError::InvalidSchema {
                    path: poison_path.clone(),
                    message: format!("poison zone {id} extraSkills must be an array"),
                });
            };
            for extra in extra_rows {
                let extra_skill_id = extra
                    .get("skillId")
                    .and_then(JsonValue::as_i64)
                    .and_then(|v| u32::try_from(v).ok())
                    .ok_or_else(|| DataLoadError::InvalidSchema {
                        path: poison_path.clone(),
                        message: format!("poison zone {id} extraSkills entry missing valid skillId"),
                    })?;
                extra_skills.push(l2_world_data::zones::PoisonZoneExtraSkill {
                    skill_id: extra_skill_id,
                    skill_level: extra
                        .get("skillLevel")
                        .and_then(JsonValue::as_i64)
                        .unwrap_or(1)
                        .max(1) as i32,
                    duration_ms: extra
                        .get("durationMs")
                        .and_then(JsonValue::as_i64)
                        .unwrap_or(duration_ms as i64)
                        .max(1_000) as u64,
                    tick_ms: extra
                        .get("tickMs")
                        .and_then(JsonValue::as_i64)
                        .unwrap_or(0)
                        .max(0) as u64,
                    dmg_per_tick: extra
                        .get("dmgPerTick")
                        .and_then(JsonValue::as_f64)
                        .filter(|v| v.is_finite() && *v >= 0.0)
                        .unwrap_or(0.0),
                    p_atk_spd_mul: extra
                        .get("pAtkSpdMul")
                        .and_then(JsonValue::as_f64)
                        .filter(|v| v.is_finite() && *v > 0.0),
                    p_def_mul: extra
                        .get("pDefMul")
                        .and_then(JsonValue::as_f64)
                        .filter(|v| v.is_finite() && *v > 0.0),
                    abnormal: extra
                        .get("abnormal")
                        .and_then(JsonValue::as_str)
                        .map(str::to_string),
                });
            }
        }
        env.poison.push(l2_world_data::zones::PoisonZoneDef {
            id,
            name,
            shape,
            skill_id,
            skill_level,
            chance_pct,
            initial_delay_ms,
            reuse_ms,
            default_enabled,
            duration_ms,
            tick_ms,
            dmg_per_tick,
            p_atk_spd_mul,
            abnormal,
            extra_skills,
        });
    }

    let swamp_path = world_dir.join("c4_swamp_zones.json");
    for raw in load_env_zone_array(&swamp_path)? {
        let id = raw
            .get("id")
            .and_then(JsonValue::as_i64)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| DataLoadError::InvalidSchema {
                path: swamp_path.clone(),
                message: "swamp zone missing valid u32 id".to_string(),
            })?;
        let name = raw
            .get("name")
            .and_then(JsonValue::as_str)
            .unwrap_or_default()
            .to_string();
        let shape = parse_polygon_zone(&swamp_path, &raw)?;
        let move_bonus = raw
            .get("moveBonus")
            .and_then(JsonValue::as_f64)
            .filter(|v| v.is_finite() && *v > 0.0 && *v <= 1.0)
            .unwrap_or(0.5);
        let default_enabled = raw
            .get("defaultEnabled")
            .and_then(JsonValue::as_bool)
            .unwrap_or(true);
        env.swamp.push(l2_world_data::zones::SwampZoneDef {
            id,
            name,
            shape,
            move_bonus,
            default_enabled,
        });
    }

    let mt_path = world_dir.join("c4_mother_tree_zones.json");
    for raw in load_env_zone_array(&mt_path)? {
        let id = raw
            .get("id")
            .and_then(JsonValue::as_i64)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| DataLoadError::InvalidSchema {
                path: mt_path.clone(),
                message: "mother tree zone missing valid u32 id".to_string(),
            })?;
        let name = raw
            .get("name")
            .and_then(JsonValue::as_str)
            .unwrap_or_default()
            .to_string();
        let shape = parse_polygon_zone(&mt_path, &raw)?;
        let affected_race = raw
            .get("affectedRace")
            .and_then(JsonValue::as_i64)
            .map(|v| v as i32);
        let hp_regen_bonus = raw
            .get("hpRegenBonus")
            .and_then(JsonValue::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(2.0);
        let mp_regen_bonus = raw
            .get("mpRegenBonus")
            .and_then(JsonValue::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(1.0);
        let enter_msg_id = raw
            .get("enterMsgId")
            .and_then(JsonValue::as_i64)
            .unwrap_or(114) as i32;
        let leave_msg_id = raw
            .get("leaveMsgId")
            .and_then(JsonValue::as_i64)
            .unwrap_or(115) as i32;
        env.mother_tree
            .push(l2_world_data::zones::MotherTreeZoneDef {
                id,
                name,
                shape,
                affected_race,
                hp_regen_bonus,
                mp_regen_bonus,
                enter_msg_id,
                leave_msg_id,
            });
    }

    Ok(env)
}

fn load_special_zones(
    data_dir: &Path,
) -> Result<l2_world_data::zones::SpecialZones, DataLoadError> {
    let world_dir = data_dir.join("World");
    let mut special = l2_world_data::zones::SpecialZones::default();
    let mut seen_ids = HashSet::new();

    let nr_path = world_dir.join("c4_no_restart_zones.json");
    for raw in load_env_zone_array(&nr_path)? {
        let id = raw
            .get("id")
            .and_then(JsonValue::as_i64)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| DataLoadError::InvalidSchema {
                path: nr_path.clone(),
                message: "no_restart zone missing valid u32 id".to_string(),
            })?;
        if !seen_ids.insert(id) {
            return Err(DataLoadError::InvalidSchema {
                path: nr_path.clone(),
                message: format!("duplicate no_restart zone id {id}"),
            });
        }
        let name = raw
            .get("name")
            .and_then(JsonValue::as_str)
            .unwrap_or_default()
            .to_string();
        let shape = parse_polygon_zone(&nr_path, &raw)?;
        let restart_time_sec = raw
            .get("restartTimeSec")
            .and_then(JsonValue::as_i64)
            .and_then(|v| u64::try_from(v).ok())
            .unwrap_or(0);
        let restart_allowed_time_sec = raw
            .get("restartAllowedTimeSec")
            .and_then(JsonValue::as_i64)
            .and_then(|v| u64::try_from(v).ok())
            .unwrap_or(0);
        let default_enabled = raw
            .get("defaultEnabled")
            .and_then(JsonValue::as_bool)
            .unwrap_or(false);
        special
            .no_restart
            .push(l2_world_data::zones::NoRestartZoneDef {
                id,
                name,
                shape,
                restart_time_sec,
                restart_allowed_time_sec,
                default_enabled,
            });
    }

    seen_ids.clear();
    let ssq_path = world_dir.join("c4_ssq_zones.json");
    for raw in load_env_zone_array(&ssq_path)? {
        let id = raw
            .get("id")
            .and_then(JsonValue::as_i64)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| DataLoadError::InvalidSchema {
                path: ssq_path.clone(),
                message: "ssq zone missing valid u32 id".to_string(),
            })?;
        if !seen_ids.insert(id) {
            return Err(DataLoadError::InvalidSchema {
                path: ssq_path.clone(),
                message: format!("duplicate ssq zone id {id}"),
            });
        }
        let name = raw
            .get("name")
            .and_then(JsonValue::as_str)
            .unwrap_or_default()
            .to_string();
        let shape = parse_polygon_zone(&ssq_path, &raw)?;
        let exp_penalty_pct = raw
            .get("expPenaltyPct")
            .and_then(JsonValue::as_i64)
            .map_or(100, |v| u32::try_from(v.clamp(0, 100)).unwrap_or(0));
        let item_drop = raw
            .get("itemDrop")
            .and_then(JsonValue::as_bool)
            .unwrap_or(true);
        special.ssq.push(l2_world_data::zones::SsqZoneDef {
            id,
            name,
            shape,
            exp_penalty_pct,
            item_drop,
        });
    }

    seen_ids.clear();
    let inst_path = world_dir.join("c4_instant_skill_zones.json");
    for raw in load_env_zone_array(&inst_path)? {
        let id = raw
            .get("id")
            .and_then(JsonValue::as_i64)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| DataLoadError::InvalidSchema {
                path: inst_path.clone(),
                message: "instant_skill zone missing valid u32 id".to_string(),
            })?;
        if !seen_ids.insert(id) {
            return Err(DataLoadError::InvalidSchema {
                path: inst_path.clone(),
                message: format!("duplicate instant_skill zone id {id}"),
            });
        }
        let skill_id = raw
            .get("skillId")
            .and_then(JsonValue::as_i64)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| DataLoadError::InvalidSchema {
                path: inst_path.clone(),
                message: format!("instant_skill zone {id} missing valid skillId"),
            })?;
        let name = raw
            .get("name")
            .and_then(JsonValue::as_str)
            .unwrap_or_default()
            .to_string();
        let shape = parse_polygon_zone(&inst_path, &raw)?;
        let skill_prob = raw
            .get("skillProb")
            .and_then(JsonValue::as_i64)
            .map_or(100, |v| u32::try_from(v.clamp(0, 100)).unwrap_or(0));
        let unit_tick_ms = raw
            .get("unitTickMs")
            .and_then(JsonValue::as_i64)
            .map_or(9_000, |v| u64::try_from(v.max(100)).unwrap_or(100));
        let initial_delay_ms = raw
            .get("initialDelayMs")
            .and_then(JsonValue::as_i64)
            .map_or(1_000, |v| u64::try_from(v.max(0)).unwrap_or(0));
        let default_enabled = raw
            .get("defaultEnabled")
            .and_then(JsonValue::as_bool)
            .unwrap_or(true);
        let dispel_skill_ids = match raw.get("dispelSkillIds") {
            None => Vec::new(),
            Some(val) => {
                let Some(arr) = val.as_array() else {
                    return Err(DataLoadError::InvalidSchema {
                        path: inst_path.clone(),
                        message: format!("instant_skill zone {id} dispelSkillIds must be an array"),
                    });
                };
                let mut ids = Vec::with_capacity(arr.len());
                for item in arr {
                    let Some(sid) = item.as_i64().and_then(|n| u32::try_from(n).ok()) else {
                        return Err(DataLoadError::InvalidSchema {
                            path: inst_path.clone(),
                            message: format!(
                                "instant_skill zone {id} dispelSkillIds entry must be a valid u32"
                            ),
                        });
                    };
                    ids.push(sid);
                }
                ids
            }
        };
        special
            .instant_skill
            .push(l2_world_data::zones::InstantSkillZoneDef {
                id,
                name,
                shape,
                skill_id,
                skill_prob,
                unit_tick_ms,
                initial_delay_ms,
                default_enabled,
                dispel_skill_ids,
            });
    }

    Ok(special)
}

fn load_castle_services(data_dir: &Path) -> Result<CastleServicesCatalog, DataLoadError> {
    let path = data_dir.join("World").join("c4_castle_services.json");
    if !path.exists() {
        return Ok(CastleServicesCatalog::default());
    }
    let root = read_json_file(&path)?;
    let mut support: HashMap<i32, Vec<CastleSupportBuffDef>> = HashMap::new();
    if let Some(sup_obj) = root.get("support").and_then(JsonValue::as_object) {
        for (lvl_key, val) in sup_obj {
            let Ok(lvl) = lvl_key.parse::<i32>() else {
                continue;
            };
            let Some(rows) = val.as_array() else {
                continue;
            };
            let buffs = rows
                .iter()
                .filter_map(|b| {
                    let id = b.get("id").and_then(JsonValue::as_i64).and_then(|v| u32::try_from(v).ok())?;
                    let level = b.get("level").and_then(JsonValue::as_i64).unwrap_or(1) as i32;
                    let name = b.get("name").and_then(JsonValue::as_str).unwrap_or("").to_string();
                    let mp = b.get("mp").and_then(JsonValue::as_i64).unwrap_or(0) as i32;
                    Some(CastleSupportBuffDef { id, level, name, mp })
                })
                .collect();
            support.insert(lvl, buffs);
        }
    }
    let mut castles = Vec::new();
    if let Some(rows) = root.get("castles").and_then(JsonValue::as_array) {
        for raw in rows {
            let Some(id) = raw.get("id").and_then(JsonValue::as_i64).and_then(|v| u32::try_from(v).ok()) else {
                continue;
            };
            let mass_bounds = raw
                .get("mass")
                .and_then(|m| m.get("bounds"))
                .and_then(JsonValue::as_array)
                .filter(|a| a.len() == 6)
                .map(|a| {
                    [
                        a[0].as_f64().unwrap_or(0.0),
                        a[1].as_f64().unwrap_or(0.0),
                        a[2].as_f64().unwrap_or(0.0),
                        a[3].as_f64().unwrap_or(0.0),
                        a[4].as_f64().unwrap_or(0.0),
                        a[5].as_f64().unwrap_or(0.0),
                    ]
                });
            let mass_arrival = raw
                .get("mass")
                .and_then(|m| m.get("arrival"))
                .and_then(JsonValue::as_array)
                .filter(|a| a.len() == 5)
                .map(|a| {
                    [
                        a[0].as_i64().unwrap_or(0) as i32,
                        a[1].as_i64().unwrap_or(0) as i32,
                        a[2].as_i64().unwrap_or(0) as i32,
                        a[3].as_i64().unwrap_or(0) as i32,
                        a[4].as_i64().unwrap_or(0) as i32,
                    ]
                });
            let throne = raw
                .get("throne")
                .and_then(JsonValue::as_array)
                .filter(|a| a.len() >= 4)
                .and_then(|a| {
                    let door_id = a[0].as_i64().and_then(|v| u32::try_from(v).ok())?;
                    Some((
                        door_id,
                        a[1].as_i64().unwrap_or(0) as i32,
                        a[2].as_i64().unwrap_or(0) as i32,
                        a[3].as_i64().unwrap_or(0) as i32,
                    ))
                });
            let mut npcs = Vec::new();
            if let Some(npc_rows) = raw.get("npcs").and_then(JsonValue::as_array) {
                for n in npc_rows {
                    let Some(arr) = n.as_array().filter(|a| a.len() >= 6) else {
                        continue;
                    };
                    let Some(role) = arr[0].as_str() else {
                        continue;
                    };
                    let Some(npc_id) = arr[1].as_i64().and_then(|v| u32::try_from(v).ok()) else {
                        continue;
                    };
                    npcs.push(CastleServiceNpcDef {
                        role: role.to_string(),
                        npc_id,
                        loc_x: arr[2].as_i64().unwrap_or(0) as i32,
                        loc_y: arr[3].as_i64().unwrap_or(0) as i32,
                        loc_z: arr[4].as_i64().unwrap_or(0) as i32,
                        head: arr[5].as_i64().unwrap_or(0) as i32,
                    });
                }
            }
            let mut gates: HashMap<u32, Vec<CastleGateActionDef>> = HashMap::new();
            if let Some(gobj) = raw.get("gates").and_then(JsonValue::as_object) {
                for (npc_key, val) in gobj {
                    let Ok(npc_id) = npc_key.parse::<u32>() else {
                        continue;
                    };
                    let Some(actions) = val.as_array() else {
                        continue;
                    };
                    let parsed = actions
                        .iter()
                        .filter_map(|act| {
                            let arr = act.as_array().filter(|a| a.len() >= 3)?;
                            let open = arr[0].as_bool()?;
                            let door_ids = arr[1]
                                .as_array()?
                                .iter()
                                .filter_map(|v| v.as_i64().and_then(|n| u32::try_from(n).ok()))
                                .collect();
                            let label = arr[2].as_str().unwrap_or("").to_string();
                            Some(CastleGateActionDef {
                                open,
                                door_ids,
                                label,
                            })
                        })
                        .collect();
                    gates.insert(npc_id, parsed);
                }
            }
            let mut travel: HashMap<i32, Vec<CastleTeleportDestDef>> = HashMap::new();
            if let Some(tobj) = raw.get("travel").and_then(JsonValue::as_object) {
                for (stage_key, val) in tobj {
                    let Ok(stage) = stage_key.parse::<i32>() else {
                        continue;
                    };
                    let Some(dests) = val.as_array() else {
                        continue;
                    };
                    let mut parsed = Vec::with_capacity(dests.len());
                    for d in dests {
                        let Some(arr) = d.as_array().filter(|a| a.len() >= 6) else {
                            continue;
                        };
                        let Some(dest_id) = arr[0].as_i64().and_then(|n| u32::try_from(n).ok()) else {
                            continue;
                        };
                        let name = arr[1].as_str().unwrap_or("").to_string();
                        let price = arr[5].as_i64().unwrap_or(0);
                        if price < 0 {
                            return Err(DataLoadError::InvalidSchema {
                                path: path.clone(),
                                message: format!(
                                    "castle {id} travel dest {dest_id} has negative price {price}"
                                ),
                            });
                        }
                        parsed.push(CastleTeleportDestDef {
                            id: dest_id,
                            name,
                            loc_x: arr[2].as_i64().unwrap_or(0) as i32,
                            loc_y: arr[3].as_i64().unwrap_or(0) as i32,
                            loc_z: arr[4].as_i64().unwrap_or(0) as i32,
                            price,
                        });
                    }
                    travel.insert(stage, parsed);
                }
            }
            castles.push(CastleServiceDef {
                id,
                mass_bounds,
                mass_arrival,
                throne,
                npcs,
                gates,
                travel,
            });
        }
    }
    Ok(CastleServicesCatalog { support, castles })
}

fn tp_schema_err(path: &Path, message: impl Into<String>) -> DataLoadError {
    DataLoadError::InvalidSchema {
        path: path.to_path_buf(),
        message: message.into(),
    }
}

fn tp_req_u32(val: &JsonValue, key: &str, path: &Path, ctx: &str) -> Result<u32, DataLoadError> {
    val.get(key)
        .and_then(JsonValue::as_u32)
        .ok_or_else(|| tp_schema_err(path, format!("{ctx}: missing or invalid u32 field '{key}'")))
}

fn tp_req_i32(val: &JsonValue, key: &str, path: &Path, ctx: &str) -> Result<i32, DataLoadError> {
    val.get(key)
        .and_then(JsonValue::as_i64)
        .and_then(|v| i32::try_from(v).ok())
        .ok_or_else(|| tp_schema_err(path, format!("{ctx}: missing or invalid i32 field '{key}'")))
}

fn tp_req_i64(val: &JsonValue, key: &str, path: &Path, ctx: &str) -> Result<i64, DataLoadError> {
    val.get(key)
        .and_then(JsonValue::as_i64)
        .ok_or_else(|| tp_schema_err(path, format!("{ctx}: missing or invalid i64 field '{key}'")))
}

fn tp_req_str(val: &JsonValue, key: &str, path: &Path, ctx: &str) -> Result<String, DataLoadError> {
    let s = val
        .get(key)
        .and_then(JsonValue::as_str)
        .ok_or_else(|| tp_schema_err(path, format!("{ctx}: missing or invalid string field '{key}'")))?;
    if s.is_empty() {
        return Err(tp_schema_err(path, format!("{ctx}: field '{key}' must not be empty")));
    }
    Ok(s.to_string())
}

fn parse_noblesse_entries(
    path: &Path,
    arr: &[JsonValue],
    ctx: &str,
) -> Result<Vec<NoblesseDestDef>, DataLoadError> {
    let mut out = Vec::with_capacity(arr.len());
    let mut seen_ids = HashSet::with_capacity(arr.len());
    for (idx, row) in arr.iter().enumerate() {
        let rctx = format!("{ctx}[{idx}]");
        let id = tp_req_u32(row, "id", path, &rctx)?;
        if !seen_ids.insert(id) {
            return Err(tp_schema_err(path, format!("{rctx}: duplicate noblesse id {id}")));
        }
        let name = tp_req_str(row, "name", path, &rctx)?;
        let loc_x = tp_req_i32(row, "x", path, &rctx)?;
        let loc_y = tp_req_i32(row, "y", path, &rctx)?;
        let loc_z = tp_req_i32(row, "z", path, &rctx)?;
        let adena_price = tp_req_i64(row, "adenaPrice", path, &rctx)?;
        let pass_item_id = tp_req_u32(row, "passItemId", path, &rctx)?;
        let pass_cost = tp_req_i64(row, "passCost", path, &rctx)?;
        if adena_price < 0 {
            return Err(tp_schema_err(path, format!("{rctx}: negative adenaPrice {adena_price}")));
        }
        if pass_item_id != 6651 || pass_cost <= 0 {
            return Err(tp_schema_err(
                path,
                format!("{rctx}: invalid passItemId={pass_item_id} (expected 6651) passCost={pass_cost}"),
            ));
        }
        out.push(NoblesseDestDef {
            id,
            name,
            loc_x,
            loc_y,
            loc_z,
            adena_price,
            pass_item_id,
            pass_cost,
        });
    }
    Ok(out)
}

fn load_teleports(data_dir: &Path) -> Result<TeleportCatalog, DataLoadError> {
    let path = data_dir.join("World").join("c4_teleports.json");
    let root = read_json_file(&path)?;
    let schema_version = tp_req_u32(&root, "schemaVersion", &path, "root")?;
    if schema_version != 1 {
        return Err(tp_schema_err(
            &path,
            format!("unsupported schemaVersion {schema_version}, expected 1"),
        ));
    }

    let gk_rows = root
        .get("townGatekeepers")
        .and_then(JsonValue::as_array)
        .ok_or_else(|| tp_schema_err(&path, "missing or invalid 'townGatekeepers' array"))?;
    if gk_rows.is_empty() {
        return Err(tp_schema_err(&path, "'townGatekeepers' array must not be empty"));
    }
    let mut town_gatekeepers = HashMap::with_capacity(gk_rows.len());
    for (idx, row) in gk_rows.iter().enumerate() {
        let gctx = format!("townGatekeepers[{idx}]");
        let npc_id = tp_req_u32(row, "npcId", &path, &gctx)?;
        if town_gatekeepers.contains_key(&npc_id) {
            return Err(tp_schema_err(&path, format!("{gctx}: duplicate npcId {npc_id}")));
        }
        let dest_rows = row
            .get("destinations")
            .and_then(JsonValue::as_array)
            .ok_or_else(|| tp_schema_err(&path, format!("{gctx}: missing 'destinations' array")))?;
        if dest_rows.is_empty() {
            return Err(tp_schema_err(&path, format!("{gctx}: 'destinations' array must not be empty")));
        }
        let mut destinations = Vec::with_capacity(dest_rows.len());
        let mut seen_dest_ids = HashSet::with_capacity(dest_rows.len());
        for (didx, drow) in dest_rows.iter().enumerate() {
            let dctx = format!("{gctx}.destinations[{didx}]");
            let id = tp_req_u32(drow, "id", &path, &dctx)?;
            if !seen_dest_ids.insert(id) {
                return Err(tp_schema_err(&path, format!("{dctx}: duplicate destination id {id}")));
            }
            let name = tp_req_str(drow, "name", &path, &dctx)?;
            let loc_x = tp_req_i32(drow, "x", &path, &dctx)?;
            let loc_y = tp_req_i32(drow, "y", &path, &dctx)?;
            let loc_z = tp_req_i32(drow, "z", &path, &dctx)?;
            let price = tp_req_i64(drow, "price", &path, &dctx)?;
            if price < 0 {
                return Err(tp_schema_err(&path, format!("{dctx}: negative price {price}")));
            }
            let list = tp_req_str(drow, "list", &path, &dctx)?;
            destinations.push(GatekeeperDestDef {
                id,
                name,
                loc_x,
                loc_y,
                loc_z,
                price,
                list,
            });
        }
        let nob_obj = row
            .get("noblesse")
            .ok_or_else(|| tp_schema_err(&path, format!("{gctx}: missing 'noblesse' object")))?;
        let nob_town = nob_obj
            .get("town")
            .and_then(JsonValue::as_array)
            .ok_or_else(|| tp_schema_err(&path, format!("{gctx}.noblesse: missing 'town' array")))?;
        let nob_field = nob_obj
            .get("field")
            .and_then(JsonValue::as_array)
            .ok_or_else(|| tp_schema_err(&path, format!("{gctx}.noblesse: missing 'field' array")))?;
        let nob_ssq = nob_obj
            .get("ssq")
            .and_then(JsonValue::as_array)
            .ok_or_else(|| tp_schema_err(&path, format!("{gctx}.noblesse: missing 'ssq' array")))?;
        town_gatekeepers.insert(
            npc_id,
            TownGatekeeperDef {
                npc_id,
                destinations,
                noblesse_town: parse_noblesse_entries(&path, nob_town, &format!("{gctx}.noblesse.town"))?,
                noblesse_field: parse_noblesse_entries(&path, nob_field, &format!("{gctx}.noblesse.field"))?,
                noblesse_ssq: parse_noblesse_entries(&path, nob_ssq, &format!("{gctx}.noblesse.ssq"))?,
            },
        );
    }

    let legacy_rows = root
        .get("legacyNoblesse")
        .and_then(JsonValue::as_array)
        .ok_or_else(|| tp_schema_err(&path, "missing or invalid 'legacyNoblesse' array"))?;
    if legacy_rows.is_empty() {
        return Err(tp_schema_err(&path, "'legacyNoblesse' array must not be empty"));
    }
    let mut legacy_noblesse = Vec::with_capacity(legacy_rows.len());
    let mut seen_legacy_ids = HashSet::with_capacity(legacy_rows.len());
    for (idx, row) in legacy_rows.iter().enumerate() {
        let ctx = format!("legacyNoblesse[{idx}]");
        let id = tp_req_u32(row, "id", &path, &ctx)?;
        if !seen_legacy_ids.insert(id) {
            return Err(tp_schema_err(&path, format!("{ctx}: duplicate id {id}")));
        }
        let pass_item_id = tp_req_u32(row, "passItemId", &path, &ctx)?;
        let pass_cost = tp_req_i64(row, "passCost", &path, &ctx)?;
        if pass_item_id != 6651 || pass_cost <= 0 {
            return Err(tp_schema_err(
                &path,
                format!("{ctx}: invalid passItemId={pass_item_id} (expected 6651) passCost={pass_cost}"),
            ));
        }
        legacy_noblesse.push(LegacyNoblesseDestDef {
            id,
            name: tp_req_str(row, "name", &path, &ctx)?,
            loc_x: tp_req_i32(row, "x", &path, &ctx)?,
            loc_y: tp_req_i32(row, "y", &path, &ctx)?,
            loc_z: tp_req_i32(row, "z", &path, &ctx)?,
            pass_item_id,
            pass_cost,
        });
    }

    let cruma_rows = root
        .get("crumaTower")
        .and_then(JsonValue::as_array)
        .ok_or_else(|| tp_schema_err(&path, "missing or invalid 'crumaTower' array"))?;
    if cruma_rows.is_empty() {
        return Err(tp_schema_err(&path, "'crumaTower' array must not be empty"));
    }
    let mut cruma_tower = HashMap::with_capacity(cruma_rows.len());
    for (idx, row) in cruma_rows.iter().enumerate() {
        let ctx = format!("crumaTower[{idx}]");
        let npc_id = tp_req_u32(row, "npcId", &path, &ctx)?;
        if cruma_tower.contains_key(&npc_id) {
            return Err(tp_schema_err(&path, format!("{ctx}: duplicate npcId {npc_id}")));
        }
        let title = tp_req_str(row, "title", &path, &ctx)?;
        let route_rows = row
            .get("routes")
            .and_then(JsonValue::as_array)
            .ok_or_else(|| tp_schema_err(&path, format!("{ctx}: missing 'routes' array")))?;
        if route_rows.is_empty() {
            return Err(tp_schema_err(&path, format!("{ctx}: 'routes' array must not be empty")));
        }
        let mut routes = Vec::with_capacity(route_rows.len());
        let mut seen_route_ids = HashSet::with_capacity(route_rows.len());
        for (ridx, rrow) in route_rows.iter().enumerate() {
            let rctx = format!("{ctx}.routes[{ridx}]");
            let id = tp_req_u32(rrow, "id", &path, &rctx)?;
            if !seen_route_ids.insert(id) {
                return Err(tp_schema_err(&path, format!("{rctx}: duplicate route id {id}")));
            }
            let price = tp_req_i64(rrow, "price", &path, &rctx)?;
            if price != 0 {
                return Err(tp_schema_err(&path, format!("{rctx}: expected free Cruma route (price=0), got {price}")));
            }
            routes.push(CrumaRouteDestDef {
                id,
                name: tp_req_str(rrow, "name", &path, &rctx)?,
                loc_x: tp_req_i32(rrow, "x", &path, &rctx)?,
                loc_y: tp_req_i32(rrow, "y", &path, &rctx)?,
                loc_z: tp_req_i32(rrow, "z", &path, &rctx)?,
                price,
            });
        }
        cruma_tower.insert(npc_id, CrumaGatekeeperDef { npc_id, title, routes });
    }

    let zig_rows = root
        .get("ziggurats")
        .and_then(JsonValue::as_array)
        .ok_or_else(|| tp_schema_err(&path, "missing or invalid 'ziggurats' array"))?;
    if zig_rows.is_empty() {
        return Err(tp_schema_err(&path, "'ziggurats' array must not be empty"));
    }
    let mut ziggurats = HashMap::with_capacity(zig_rows.len());
    for (idx, row) in zig_rows.iter().enumerate() {
        let ctx = format!("ziggurats[{idx}]");
        let npc_id = tp_req_u32(row, "npcId", &path, &ctx)?;
        if ziggurats.contains_key(&npc_id) {
            return Err(tp_schema_err(&path, format!("{ctx}: duplicate npcId {npc_id}")));
        }
        let outside = row
            .get("outside")
            .and_then(JsonValue::as_bool)
            .ok_or_else(|| tp_schema_err(&path, format!("{ctx}: missing 'outside' bool")))?;
        let seal_raw = tp_req_u32(row, "seal", &path, &ctx)?;
        let seal = match seal_raw {
            1 | 2 => seal_raw as u8,
            _ => return Err(tp_schema_err(&path, format!("{ctx}: invalid seal {seal_raw}, expected 1 or 2"))),
        };
        ziggurats.insert(
            npc_id,
            ZigguratEndpointDef {
                npc_id,
                dungeon_name: tp_req_str(row, "dungeonName", &path, &ctx)?,
                outside,
                seal,
                loc_x: tp_req_i32(row, "x", &path, &ctx)?,
                loc_y: tp_req_i32(row, "y", &path, &ctx)?,
                loc_z: tp_req_i32(row, "z", &path, &ctx)?,
            },
        );
    }

    let gb_rows = root
        .get("grandBossLairs")
        .and_then(JsonValue::as_array)
        .ok_or_else(|| tp_schema_err(&path, "missing or invalid 'grandBossLairs' array"))?;
    if gb_rows.is_empty() {
        return Err(tp_schema_err(&path, "'grandBossLairs' array must not be empty"));
    }
    let mut grand_boss_lairs = Vec::with_capacity(gb_rows.len());
    let mut seen_gb_npcs = HashSet::with_capacity(gb_rows.len());
    for (idx, row) in gb_rows.iter().enumerate() {
        let ctx = format!("grandBossLairs[{idx}]");
        let npc_id = tp_req_u32(row, "npcId", &path, &ctx)?;
        if !seen_gb_npcs.insert(npc_id) {
            return Err(tp_schema_err(&path, format!("{ctx}: duplicate npcId {npc_id}")));
        }
        let key = tp_req_str(row, "key", &path, &ctx)?;
        let item_id = tp_req_u32(row, "itemId", &path, &ctx)?;
        let item_count = tp_req_i64(row, "itemCount", &path, &ctx)?;
        if item_id == 0 || item_count <= 0 {
            return Err(tp_schema_err(
                &path,
                format!("{ctx}: invalid itemId={item_id} itemCount={item_count}"),
            ));
        }
        grand_boss_lairs.push(GrandBossLairDef {
            npc_id,
            key,
            boss_id: tp_req_u32(row, "bossId", &path, &ctx)?,
            item_id,
            item_count,
            item_name: tp_req_str(row, "itemName", &path, &ctx)?,
            npc_title: tp_req_str(row, "npcTitle", &path, &ctx)?,
            boss_name: tp_req_str(row, "bossName", &path, &ctx)?,
            lair_name: tp_req_str(row, "lairName", &path, &ctx)?,
            loc_x: tp_req_i32(row, "x", &path, &ctx)?,
            loc_y: tp_req_i32(row, "y", &path, &ctx)?,
            loc_z: tp_req_i32(row, "z", &path, &ctx)?,
        });
    }

    let mut special_teleporters: HashMap<u32, Vec<SpecialTeleporterDef>> = HashMap::new();
    let mut seen_special_keys: HashSet<(u32, String)> = HashSet::new();
    let sp_arr = root
        .get("specialTeleporters")
        .and_then(JsonValue::as_array)
        .ok_or_else(|| tp_schema_err(&path, "missing or invalid 'specialTeleporters' array"))?;
    if sp_arr.is_empty() {
        return Err(tp_schema_err(
            &path,
            "'specialTeleporters' array must not be empty",
        ));
    }
    for (idx, row) in sp_arr.iter().enumerate() {
            let ctx = format!("specialTeleporters[{idx}]");
            let npc_id = tp_req_u32(row, "npcId", &path, &ctx)?;
            let category = tp_req_str(row, "category", &path, &ctx)?;
            let list = tp_req_str(row, "list", &path, &ctx)?;
            if !seen_special_keys.insert((npc_id, list.clone())) {
                return Err(tp_schema_err(
                    &path,
                    format!("{ctx}: duplicate (npcId={npc_id}, list={list})"),
                ));
            }
            let route_rows = row
                .get("routes")
                .and_then(JsonValue::as_array)
                .ok_or_else(|| tp_schema_err(&path, format!("{ctx}: missing 'routes' array")))?;
            if route_rows.is_empty() {
                return Err(tp_schema_err(
                    &path,
                    format!("{ctx}: 'routes' array must not be empty"),
                ));
            }
            let mut routes = Vec::with_capacity(route_rows.len());
            let mut seen_route_ids = HashSet::with_capacity(route_rows.len());
            for (ridx, rrow) in route_rows.iter().enumerate() {
                let rctx = format!("{ctx}.routes[{ridx}]");
                let id = tp_req_u32(rrow, "id", &path, &rctx)?;
                if !seen_route_ids.insert(id) {
                    return Err(tp_schema_err(
                        &path,
                        format!("{rctx}: duplicate route id {id}"),
                    ));
                }
                let price = tp_req_i64(rrow, "price", &path, &rctx)?;
                if price < 0 {
                    return Err(tp_schema_err(
                        &path,
                        format!("{rctx}: negative price {price}"),
                    ));
                }
                let item_id = match rrow.get("itemId") {
                    None | Some(JsonValue::Null) => None,
                    Some(_) => {
                        let iid = tp_req_u32(rrow, "itemId", &path, &rctx)?;
                        if iid == 0 {
                            return Err(tp_schema_err(&path, format!("{rctx}: zero itemId")));
                        }
                        Some(iid)
                    }
                };
                let item_count = if item_id.is_some() {
                    let cnt = tp_req_i64(rrow, "itemCount", &path, &rctx)?;
                    if cnt <= 0 {
                        return Err(tp_schema_err(
                            &path,
                            format!("{rctx}: non-positive itemCount {cnt}"),
                        ));
                    }
                    cnt
                } else {
                    0
                };
                routes.push(SpecialTeleportRouteDef {
                    id,
                    name: tp_req_str(rrow, "name", &path, &rctx)?,
                    loc_x: tp_req_i32(rrow, "x", &path, &rctx)?,
                    loc_y: tp_req_i32(rrow, "y", &path, &rctx)?,
                    loc_z: tp_req_i32(rrow, "z", &path, &rctx)?,
                    price,
                    item_id,
                    item_count,
                });
            }
            special_teleporters
                .entry(npc_id)
                .or_default()
                .push(SpecialTeleporterDef {
                    npc_id,
                    category,
                    list,
                    routes,
                });
    }

    Ok(TeleportCatalog {
        town_gatekeepers,
        legacy_noblesse,
        cruma_tower,
        ziggurats,
        grand_boss_lairs,
        special_teleporters,
    })
}

fn load_water_zones(
    data_dir: &Path,
) -> Result<Vec<l2_world_data::zones::WaterZone>, DataLoadError> {
    use l2_world_data::zones::{WaterZone, WaterZoneShape};
    let path = data_dir.join("World").join("c4_water_zones.json");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let root = read_json_file(&path)?;
    let Some(rows) = root.get("zones").and_then(JsonValue::as_array) else {
        return Ok(Vec::new());
    };
    let mut zones = Vec::with_capacity(rows.len());
    for raw in rows {
        let shape = match raw.get("shape").and_then(JsonValue::as_str) {
            Some("NPoly") => WaterZoneShape::NPoly,
            Some("Cuboid") => WaterZoneShape::Cuboid,
            _ => continue,
        };
        let as_i32 = |key: &str| {
            raw.get(key)
                .and_then(JsonValue::as_i64)
                .map(|v| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
        };
        let (Some(id), Some(min_x), Some(max_x), Some(min_y), Some(max_y), Some(min_z), Some(max_z)) = (
            as_i32("id"),
            as_i32("minX"),
            as_i32("maxX"),
            as_i32("minY"),
            as_i32("maxY"),
            as_i32("minZ"),
            as_i32("maxZ"),
        ) else {
            continue;
        };
        zones.push(WaterZone {
            id,
            shape,
            min_x,
            max_x,
            min_y,
            max_y,
            min_z,
            max_z,
        });
    }
    Ok(zones)
}

/// Reward zone files in the exact pre-cutover load order (`DataCache.npcRewards`):
/// `Pets/c4-quest-npcs.json` rewards, then `rewards.json` (minus selfId 135),
/// then the per-zone files in this order. First row wins per NPC id.
const NPC_REWARD_ZONE_FILES: &[&str] = &[
    "c4_swamp_of_screams.json",
    "c4_garden_of_beasts.json",
    "c4_valley_of_saints.json",
    "c4_forest_of_the_dead.json",
    "c4_devils_isle.json",
    "c4_elmore_northeast_coast.json",
    "c4_devastated_castle.json",
    "c4_ketra_orc_outpost.json",
    "c4_varka_silenos_stronghold.json",
    "c4_hot_springs.json",
    "c4_wall_of_argos.json",
    "c4_shrine_of_loyalty.json",
    "c4_forge_of_the_gods.json",
    "c4_fields_of_silence_and_whispers.json",
    "c4_maille_lizardmen.json",
    "c4_alligator_island.json",
    "c4_heathen_camp.json",
    "c4_imperial_tomb.json",
    "c4_tower_of_insolence.json",
    "c4_blazing_swamp.json",
    "c4_devastated_castle_outskirts.json",
    "c4_antharas_lair.json",
    "c4_devils_isle_elites.json",
    "c4_cemetery.json",
    "c4_forsaken_plains.json",
    "c4_fields_of_massacre.json",
    "c4_ancient_battleground.json",
    "c4_tower_of_insolence_lower_floors.json",
    "c4_skyshadow_meadow.json",
    "c4_beast_farm.json",
    "c4_mobius_monsters.json",
    "c4_remaining_high_level_monsters.json",
    "c4_necropolis_of_sacrifice.json",
    "c4_catacomb_of_the_branded.json",
    "c4_catacomb_of_the_witch.json",
    "c4_necropolis_of_the_disciples.json",
    "c4_necropolis_of_saints.json",
    "c4_necropolis_of_patriots.json",
    "c4_necropolis_of_ascetics.json",
    "c4_necropolis_of_pilgrims.json",
    "c4_necropolis_of_worshipers.json",
    "c4_necropolis_of_martyrs.json",
    "c4_catacomb_of_dark_omen.json",
    "c4_catacomb_of_the_apostate.json",
    "c4_catacomb_of_the_heretics.json",
    "c4_catacomb_of_the_forbidden_path.json",
    "c4_low_level_raid_bosses.json",
    "c4_raid_bosses.json",
    "c4_raid_boss_minions.json",
    "c4_group_leader_minions.json",
    "c4_missing_active_npcs.json",
    "c4_unspawned_npcs.json",
];

fn parse_reward_groups(value: Option<&JsonValue>) -> Vec<DropGroup> {
    let Some(groups) = value.and_then(JsonValue::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(groups.len());
    for group in groups {
        let Some(items_arr) = group.get("items").and_then(JsonValue::as_array) else {
            continue;
        };
        let mut items = Vec::with_capacity(items_arr.len());
        for item in items_arr {
            let Some(item_id) = item.get("selfId").and_then(JsonValue::as_u32) else {
                continue;
            };
            let min = item.get("min").and_then(JsonValue::as_i64).unwrap_or(1).max(0) as u32;
            let max = item
                .get("max")
                .and_then(JsonValue::as_i64)
                .unwrap_or(i64::from(min))
                .max(i64::from(min)) as u32;
            let chance = item.get("chance").and_then(JsonValue::as_f64).unwrap_or(0.0).max(0.0);
            items.push(DropItemEntry {
                item_id,
                min,
                max,
                chance,
            });
        }
        if items.is_empty() {
            continue;
        }
        let overall_raw = group.get("overall").and_then(JsonValue::as_f64);
        let overall = overall_raw.unwrap_or(0.0).max(0.0);
        // JS `Number(group.overall ?? group.chance ?? 100)`; an explicit 0 overall stays 0.
        let stream_overall = overall_raw
            .or_else(|| group.get("chance").and_then(JsonValue::as_f64))
            .unwrap_or(100.0);
        let epic = group.get("epic").and_then(JsonValue::as_bool).unwrap_or(false);
        let has_adena = items.iter().any(|item| item.item_id == ADENA_ITEM_ID);
        out.push(DropGroup {
            overall,
            stream_overall,
            epic,
            has_adena,
            items,
        });
    }
    out
}

fn append_reward_rows(
    rows: &[JsonValue],
    skip_self_id_135: bool,
    out: &mut Vec<RawNpcRewardInput>,
) {
    for row in rows {
        let Some(self_id) = row.get("selfId").and_then(JsonValue::as_u32) else {
            continue;
        };
        if skip_self_id_135 && self_id == 135 {
            continue;
        }
        let name_lower = row
            .get("template")
            .and_then(|t| t.get("name"))
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let rewards = parse_reward_groups(row.get("rewards"));
        let spoils = parse_reward_groups(row.get("spoils"));
        if rewards.is_empty() && spoils.is_empty() && name_lower.is_empty() {
            continue;
        }
        out.push(RawNpcRewardInput {
            npc_id: self_id,
            name_lower,
            rewards,
            spoils,
        });
    }
}

/// Applies the `GrandBosses.epicDrops` overlay (`DataCache.npcRewards` map):
/// an epic jewelry row replaces any existing group carrying that item and is
/// appended as one group with `epic: true` and 100% item chance.
fn apply_epic_drops(data_dir: &Path, rows: &mut [RawNpcRewardInput]) -> Result<(), DataLoadError> {
    let path = data_dir.join("RaidBoss").join("c4_grand_bosses.json");
    if !path.is_file() {
        return Ok(());
    }
    let root = read_json_file(&path)?;
    let Some(drops) = root.get("epicDrops").and_then(JsonValue::as_array) else {
        return Ok(());
    };
    for drop in drops {
        let (Some(npc_id), Some(item_id)) = (
            drop.get("npcId").and_then(JsonValue::as_u32),
            drop.get("itemId").and_then(JsonValue::as_u32),
        ) else {
            continue;
        };
        let min = drop.get("min").and_then(JsonValue::as_i64).unwrap_or(1).max(0) as u32;
        let max = drop
            .get("max")
            .and_then(JsonValue::as_i64)
            .unwrap_or(i64::from(min))
            .max(i64::from(min)) as u32;
        let chance = drop.get("chance").and_then(JsonValue::as_f64).unwrap_or(0.0);
        let group = DropGroup {
            overall: chance,
            stream_overall: chance,
            epic: true,
            has_adena: item_id == ADENA_ITEM_ID,
            items: vec![DropItemEntry {
                item_id,
                min,
                max,
                chance: 100.0,
            }],
        };
        for row in rows.iter_mut().filter(|row| row.npc_id == npc_id) {
            row.rewards
                .retain(|existing| !existing.items.iter().any(|item| item.item_id == item_id));
            row.rewards.push(group.clone());
        }
    }
    Ok(())
}

/// Loads the NPC drop/spoil reward rows in the same order as `DataCache.npcRewards`.
fn load_npc_rewards(data_dir: &Path) -> Result<Vec<RawNpcRewardInput>, DataLoadError> {
    let mut out: Vec<RawNpcRewardInput> = Vec::with_capacity(2600);
    let quest_npcs_path = data_dir.join("Pets").join("c4-quest-npcs.json");
    if quest_npcs_path.is_file() {
        let root = read_json_file(&quest_npcs_path)?;
        if let Some(rows) = root.get("rewards").and_then(JsonValue::as_array) {
            append_reward_rows(rows, false, &mut out);
        }
    }
    let rewards_path = data_dir.join("Npcs").join("Rewards").join("rewards.json");
    let root = read_json_file(&rewards_path)?;
    let rows = root.as_array().ok_or_else(|| DataLoadError::InvalidSchema {
        path: rewards_path.clone(),
        message: "expected top-level array of NPC rewards".to_string(),
    })?;
    append_reward_rows(rows, true, &mut out);
    for file in NPC_REWARD_ZONE_FILES {
        let path = data_dir.join("Npcs").join("Rewards").join(file);
        let root = read_json_file(&path)?;
        let rows = root.as_array().ok_or_else(|| DataLoadError::InvalidSchema {
            path: path.clone(),
            message: "expected top-level array of NPC rewards".to_string(),
        })?;
        append_reward_rows(rows, false, &mut out);
    }
    apply_epic_drops(data_dir, &mut out)?;
    Ok(out)
}


pub fn load_npc_templates(
    data_dir: &Path,
) -> Result<(HashMap<u32, Arc<NpcTemplate>>, HashMap<u32, NpcClanMeta>), DataLoadError> {
    let npcs_dir = data_dir.join("Npcs");
    let mut out: HashMap<u32, Arc<NpcTemplate>> = HashMap::with_capacity(8192);
    let mut clans: HashMap<u32, NpcClanMeta> = HashMap::with_capacity(8192);
    if !npcs_dir.exists() {
        return Ok((out, clans));
    }

    let legacy_path = npcs_dir.join("c4_legacy_monsters.json");
    let legacy_arr = if legacy_path.exists() {
        read_json_file(&legacy_path)?
            .as_array()
            .map(|a| a.to_vec())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let legacy_ids: HashSet<u32> = legacy_arr
        .iter()
        .filter_map(|v| v.get("selfId").and_then(JsonValue::as_u32))
        .collect();

    for name in [
        "c4_christmas.json",
        "c4_heine.json",
        "c4_goddard_rune.json",
        "c4_symbol_makers.json",
    ] {
        let p = npcs_dir.join(name);
        if p.exists() {
            if let Some(arr) = read_json_file(&p)?.as_array() {
                insert_npc_array(arr, &mut out, &mut clans, None, false);
            }
        }
    }

    let quest_npcs_path = data_dir.join("Pets").join("c4-quest-npcs.json");
    if quest_npcs_path.exists() {
        let root = read_json_file(&quest_npcs_path)?;
        if let Some(arr) = root.get("npcs").and_then(JsonValue::as_array) {
            insert_npc_array(arr, &mut out, &mut clans, None, false);
        }
    }

    let npcs_base = npcs_dir.join("npcs.json");
    if npcs_base.exists() {
        if let Some(arr) = read_json_file(&npcs_base)?.as_array() {
            insert_npc_array(arr, &mut out, &mut clans, Some(&legacy_ids), true);
        }
    }

    if !legacy_arr.is_empty() {
        insert_npc_array(&legacy_arr, &mut out, &mut clans, None, false);
    }

    let summons_path = npcs_dir.join("summons.json");
    if summons_path.exists() {
        if let Some(arr) = read_json_file(&summons_path)?.as_array() {
            insert_npc_array(arr, &mut out, &mut clans, None, false);
        }
    }

    let mut extra_c4_files = Vec::new();
    let entries = fs::read_dir(&npcs_dir).map_err(|err| DataLoadError::Io {
        path: npcs_dir.clone(),
        message: err.to_string(),
    })?;
    for entry_res in entries {
        let entry = entry_res.map_err(|err| DataLoadError::Io {
            path: npcs_dir.clone(),
            message: err.to_string(),
        })?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !fname.starts_with("c4_") || !fname.ends_with(".json") {
            continue;
        }
        if matches!(
            fname,
            "c4_christmas.json"
                | "c4_heine.json"
                | "c4_goddard_rune.json"
                | "c4_symbol_makers.json"
                | "c4_legacy_monsters.json"
                | "c4_mobius_monsters.json"
                | "c4_heine_shops.json"
                | "c4_goddard_rune_shops.json"
                | "c4_goddard_rune_source.json"
        ) {
            continue;
        }
        extra_c4_files.push(path);
    }
    extra_c4_files.sort();
    for path in extra_c4_files {
        if let Some(arr) = read_json_file(&path)?.as_array() {
            insert_npc_array(arr, &mut out, &mut clans, None, false);
        }
    }

    for tail_name in ["c4_mobius_monsters.json", "clan_halls.json"] {
        let p = npcs_dir.join(tail_name);
        if p.exists() {
            if let Some(arr) = read_json_file(&p)?.as_array() {
                insert_npc_array(arr, &mut out, &mut clans, None, false);
            }
        }
    }

    append_synthetic_gatekeeper_templates(&mut out);

    Ok((out, clans))
}

/// Applies the `GrandBosses.npcs` overlay (`data/RaidBoss/c4_grand_bosses.json`).
///
/// Pre-cutover `DataCache` removes the overlay NPC ids from the base template
/// array and appends `GrandBosses.data.npcs`, so every overlay row replaces a
/// loaded placeholder row with the same `selfId` and supplies the template,
/// combat stats, vitals, collision, equipment, clan metadata and EXP/SP reward
/// coefficients used by the native NPC template. Rows keep overlay order with
/// first-match-wins semantics, matching `ItemTemplateIndex.find`. The separate
/// pre-cutover `RaidBossBalance` 0.75 template scale (issue 335) is intentionally
/// not applied here; the overlay's raw C4 values are authoritative.
pub fn apply_grand_boss_npc_overlay(
    data_dir: &Path,
    out: &mut HashMap<u32, Arc<NpcTemplate>>,
    clans: &mut HashMap<u32, NpcClanMeta>,
) -> Result<(), DataLoadError> {
    let path = data_dir.join("RaidBoss").join("c4_grand_bosses.json");
    if !path.is_file() {
        return Ok(());
    }
    let root = read_json_file(&path)?;
    let Some(rows) = root.get("npcs").and_then(JsonValue::as_array) else {
        return Ok(());
    };
    let overlay_ids: Vec<u32> = rows
        .iter()
        .filter_map(|row| row.get("selfId").and_then(JsonValue::as_u32))
        .collect();
    for id in &overlay_ids {
        out.remove(id);
        clans.remove(id);
    }
    for raw in rows {
        let Some(tmpl) = parse_npc_template(raw) else {
            continue;
        };
        let self_id = tmpl.self_id;
        if let std::collections::hash_map::Entry::Vacant(slot) = out.entry(self_id) {
            slot.insert(Arc::new(tmpl));
            clans.insert(self_id, parse_npc_clan(raw));
        }
    }
    Ok(())
}

/// Resolves permanent C4 Strong Type `maxHpMul` from `data/Npcs/Skills/*.json`
/// and `data/Pets/c4-quest-npcs.json`'s `skills` array (the same sources the
/// pre-cutover `NpcSkills.js` combines). Assignment rows are
/// `{npcId, skillId, level}` arrays (or an object with a `rows` array);
/// definition arrays such as `active.json` and `*_templates.json` are skipped
/// because they have no `npcId`/`skillId`. `(npcId, skillId, level)` triples
/// are deduplicated across files and only positive finite passive `maxHpMul`
/// values are multiplied.
pub fn load_npc_strong_type_data(
    data_dir: &Path,
) -> Result<(HashMap<u32, f64>, HashMap<u32, Vec<i32>>), DataLoadError> {
    let mut muls: HashMap<u32, f64> = HashMap::new();
    let mut skill_ids: HashMap<u32, Vec<i32>> = HashMap::new();
    let mut cache: HashMap<(i32, i32), Option<f64>> = HashMap::new();
    for (npc_id, skill_id, level) in collect_npc_skill_bindings(data_dir)? {
        if (4303..=4311).contains(&skill_id) {
            let list = skill_ids.entry(npc_id).or_default();
            if !list.contains(&skill_id) {
                list.push(skill_id);
            }
        }
        let max_hp_mul = *cache
            .entry((skill_id, level))
            .or_insert_with(|| resolved_skill_max_hp_mul(skill_id, level));
        let Some(max_hp_mul) = max_hp_mul else {
            continue;
        };
        if max_hp_mul.is_finite() && max_hp_mul > 0.0 {
            *muls.entry(npc_id).or_insert(1.0) *= max_hp_mul;
        }
    }
    muls.retain(|_, value| value.is_finite() && *value > 0.0 && *value != 1.0);
    for list in skill_ids.values_mut() {
        list.sort_unstable();
    }
    Ok((muls, skill_ids))
}

#[cfg(test)]
fn load_npc_strong_type_max_hp_muls(
    data_dir: &Path,
) -> Result<HashMap<u32, f64>, DataLoadError> {
    Ok(load_npc_strong_type_data(data_dir)?.0)
}

/// Collects deduplicated `(npcId, skillId, level)` assignment rows from
/// `data/Npcs/Skills/*.json`, `data/Pets/c4-quest-npcs.json#skills` and
/// `data/RaidBoss/c4_grand_bosses.json#skillRows` in sorted-file order (the
/// sources pre-cutover `NpcSkills.js` combines). As in `NpcSkills.js`,
/// legacy-monster and phantom-summon npc ids are excluded from `skills.json`
/// (replaced by `c4_legacy_monsters.json` and `c4_phantom_summons.json#rows`),
/// regular rows for grand-boss NPC ids are skipped and their `skillRows` are
/// appended afterwards, and the `(npcId, skillId, level)` set dedupes overlap.
pub fn collect_npc_skill_bindings(data_dir: &Path) -> Result<Vec<(u32, i32, i32)>, DataLoadError> {
    let skills_dir = data_dir.join("Npcs").join("Skills");
    let mut out = Vec::new();
    let mut seen: HashSet<(u32, i32, i32)> = HashSet::new();
    let grand_bosses_path = data_dir.join("RaidBoss").join("c4_grand_bosses.json");
    let grand_bosses = if grand_bosses_path.exists() {
        Some(read_json_file(&grand_bosses_path)?)
    } else {
        None
    };
    // `NpcSkills.js` filters regular rows whose npcId belongs to the grand-boss
    // roster (their skills come from `c4_grand_bosses.json#skillRows`).
    let epic_ids: HashSet<u32> = grand_bosses
        .as_ref()
        .and_then(|root| root.get("npcs"))
        .and_then(JsonValue::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|row| row.get("selfId").and_then(JsonValue::as_u32))
                .collect()
        })
        .unwrap_or_default();
    let mut base_skip_ids = epic_ids.clone();
    let legacy_skills_path = skills_dir.join("c4_legacy_monsters.json");
    if legacy_skills_path.is_file() {
        if let Some(arr) = read_json_file(&legacy_skills_path)?.as_array() {
            for row in arr {
                if let Some(id) = row.get("npcId").and_then(JsonValue::as_u32) {
                    base_skip_ids.insert(id);
                }
            }
        }
    }
    let phantom_skills_path = skills_dir.join("c4_phantom_summons.json");
    if phantom_skills_path.is_file() {
        if let Some(rows) = read_json_file(&phantom_skills_path)?
            .get("rows")
            .and_then(JsonValue::as_array)
        {
            for row in rows {
                if let Some(id) = row.get("npcId").and_then(JsonValue::as_u32) {
                    base_skip_ids.insert(id);
                }
            }
        }
    }
    if skills_dir.exists() {
        let entries = fs::read_dir(&skills_dir).map_err(|err| DataLoadError::Io {
            path: skills_dir.clone(),
            message: err.to_string(),
        })?;
        let mut files: Vec<PathBuf> = Vec::new();
        for entry_res in entries {
            let entry = entry_res.map_err(|err| DataLoadError::Io {
                path: skills_dir.clone(),
                message: err.to_string(),
            })?;
            let path = entry.path();
            if path.is_file() && path.extension().and_then(|s| s.to_str()) == Some("json") {
                files.push(path);
            }
        }
        files.sort();
        for path in files {
            let is_base_skills =
                path.file_name().and_then(|s| s.to_str()) == Some("skills.json");
            let skip = if is_base_skills {
                &base_skip_ids
            } else {
                &epic_ids
            };
            let root = read_json_file(&path)?;
            if let Some(arr) = root.as_array() {
                collect_npc_binding_rows(arr, skip, &mut seen, &mut out);
            } else if let Some(rows) = root.get("rows").and_then(JsonValue::as_array) {
                collect_npc_binding_rows(rows, skip, &mut seen, &mut out);
            }
        }
    }
    let quest_npcs_path = data_dir.join("Pets").join("c4-quest-npcs.json");
    if quest_npcs_path.exists() {
        let root = read_json_file(&quest_npcs_path)?;
        if let Some(rows) = root.get("skills").and_then(JsonValue::as_array) {
            collect_npc_binding_rows(rows, &epic_ids, &mut seen, &mut out);
        }
    }
    if let Some(rows) = grand_bosses
        .as_ref()
        .and_then(|root| root.get("skillRows"))
        .and_then(JsonValue::as_array)
    {
        let no_skip: HashSet<u32> = HashSet::new();
        collect_npc_binding_rows(rows, &no_skip, &mut seen, &mut out);
    }
    Ok(out)
}

fn collect_npc_binding_rows(
    rows: &[JsonValue],
    skip_npc_ids: &HashSet<u32>,
    seen: &mut HashSet<(u32, i32, i32)>,
    out: &mut Vec<(u32, i32, i32)>,
) {
    for row in rows {
        let Some(npc_id) = row.get("npcId").and_then(JsonValue::as_u32) else {
            continue;
        };
        if skip_npc_ids.contains(&npc_id) {
            continue;
        }
        let Some(skill_id_raw) = row.get("skillId").and_then(JsonValue::as_i64) else {
            continue;
        };
        if skill_id_raw <= 0 || skill_id_raw > i64::from(i32::MAX) {
            continue;
        }
        let skill_id = skill_id_raw as i32;
        let level = row
            .get("level")
            .and_then(JsonValue::as_i64)
            .map(|value| value.clamp(1, i64::from(i32::MAX)) as i32)
            .unwrap_or(1);
        if seen.insert((npc_id, skill_id, level)) {
            out.push((npc_id, skill_id, level));
        }
    }
}

fn resolved_skill_max_hp_mul(skill_id: i32, level: i32) -> Option<f64> {
    let semantic = l2_skills_core::skill_rules::resolve_rule(
        skill_id, level, "", 0.0, 0.0, false, 0.0,
    );
    if semantic.skill_type != "passive" {
        return None;
    }
    let mut mul = 1.0;
    let mut found = false;
    for (key, value) in &semantic.stats {
        if key != "maxHpMul" {
            continue;
        }
        if let l2_skills_core::skill_rules::StatValue::Num(num) = value {
            if num.is_finite() && *num > 0.0 {
                mul *= *num;
                found = true;
            }
        }
    }
    found.then_some(mul)
}

fn apply_npc_strong_type_max_hp_muls(
    data_dir: &Path,
    templates: &mut HashMap<u32, Arc<NpcTemplate>>,
) -> Result<(), DataLoadError> {
    let (multipliers, skill_ids) = load_npc_strong_type_data(data_dir)?;
    for (self_id, template) in templates.iter_mut() {
        let mul = multipliers.get(self_id).copied();
        let skills = skill_ids.get(self_id);
        if mul.is_some_and(|m| m.is_finite() && m > 0.0) || skills.is_some() {
            let tmpl = Arc::make_mut(template);
            if let Some(m) = mul.filter(|m| m.is_finite() && *m > 0.0) {
                tmpl.strong_type_max_hp_mul = m;
            }
            if let Some(list) = skills {
                tmpl.strong_type_skill_ids = list.clone();
            }
        }
    }
    Ok(())
}

/// Loads active combat skills bound to each NPC template from `data/Npcs/Skills/active.json`.
pub fn load_npc_combat_skills(
    bindings: &[(u32, i32, i32)],
    skill_defs: &HashMap<u32, SkillDef>,
) -> Result<HashMap<u32, Arc<[l2_world_data::NpcCombatSkill]>>, DataLoadError> {
    use l2_world_data::{
        NpcCombatSkill, NPC_SKILL_FLAG_BLOW, NPC_SKILL_FLAG_BUFF_EFFECT, NPC_SKILL_FLAG_DAMAGE_EFFECT,
        NPC_SKILL_FLAG_HAS_DOT, NPC_SKILL_FLAG_HAS_EFFECT, NPC_SKILL_FLAG_MAGIC_FORMULA,
        NPC_SKILL_FLAG_SPELL, SKILL_CAT_DAMAGE,
        SKILL_CAT_DEBUFF, SKILL_CAT_HARD_CONTROL, SKILL_CAT_HEAL, SKILL_CAT_MUTE, SKILL_CAT_ROOT,
        SKILL_CAT_SLEEP, SKILL_TARGET_ENEMY, SKILL_TARGET_FRIENDLY, SKILL_TARGET_SELF,
    };
    let mut per_npc: HashMap<u32, Vec<NpcCombatSkill>> = HashMap::new();
    let mut seen: HashSet<(u32, i32, i32)> = HashSet::new();
    for &(npc_id, skill_id, level) in bindings {
        if skill_id <= 0 {
            continue;
        }
        let Some(def) = skill_defs.get(&(skill_id as u32)) else {
            continue;
        };
        if def.passive {
            continue;
        }
        let Some(lv) = def.resolve_level_def(level) else {
            continue;
        };
        if !seen.insert((npc_id, skill_id, lv.level)) {
            continue;
        }
        let sem = l2_skills_core::skill_rules::resolve_rule(
            skill_id,
            lv.level,
            &def.name,
            lv.power,
            f64::from(def.buff.max(0)),
            def.spell,
            f64::from(def.distance),
        );
        if sem.skill_type == "passive" || sem.skill_type == "notDone" || sem.not_used_in_c4 {
            continue;
        }
        let target_kind = if sem.target == "self" {
            SKILL_TARGET_SELF
        } else if sem.target == "friendly" || sem.target == "clan" {
            SKILL_TARGET_FRIENDLY
        } else if sem.target == "enemy" || sem.target == "area" || sem.target == "enemy_only" {
            SKILL_TARGET_ENEMY
        } else {
            continue;
        };
        let mut flags = 0_u16;
        let is_magic = sem.is_magic.unwrap_or(def.spell);
        if is_magic {
            flags |= NPC_SKILL_FLAG_SPELL;
        }
        if sem.uses_magic_formula_effective(def.spell) {
            flags |= NPC_SKILL_FLAG_MAGIC_FORMULA;
        }
        let effect_name = sem.effect.clone().unwrap_or_default();
        if sem.skill_type == "damageEffect"
            && !matches!(
                effect_name.as_str(),
                "sleep" | "root" | "silence" | "physical_mute" | "magic_mute" | "mute"
            )
        {
            flags |= NPC_SKILL_FLAG_DAMAGE_EFFECT;
        }
        if !effect_name.is_empty() {
            flags |= NPC_SKILL_FLAG_HAS_EFFECT;
        }
        if sem.skill_type == "blow" {
            flags |= NPC_SKILL_FLAG_BLOW;
        }
        if sem.effect_type.as_deref() == Some("buff") {
            flags |= NPC_SKILL_FLAG_BUFF_EFFECT;
        }
        let (dot_count, dot_interval_ms, dot_damage) = match sem.dot {
            Some(d) => {
                flags |= NPC_SKILL_FLAG_HAS_DOT;
                (d.count.max(0) as u32, f64::from(d.interval_ms), d.amount.unwrap_or(0.0))
            }
            None => (0, 0.0, 0.0),
        };
        let category = match effect_name.as_str() {
            "stun" | "paralyze" => SKILL_CAT_HARD_CONTROL,
            "sleep" => SKILL_CAT_SLEEP,
            "root" => SKILL_CAT_ROOT,
            "silence" | "physical_mute" | "magic_mute" | "mute" => SKILL_CAT_MUTE,
            _ if sem.skill_type == "heal"
                && (target_kind == SKILL_TARGET_FRIENDLY || target_kind == SKILL_TARGET_SELF) =>
            {
                SKILL_CAT_HEAL
            }
            _ if sem.skill_type == "damage"
                || sem.skill_type == "drain"
                || sem.skill_type == "blow" =>
            {
                SKILL_CAT_DAMAGE
            }
            _ if sem.effect_type.as_deref() == Some("debuff") => SKILL_CAT_DEBUFF,
            _ if target_kind == SKILL_TARGET_SELF && (flags & NPC_SKILL_FLAG_BUFF_EFFECT) != 0 => {
                SKILL_CAT_DEBUFF
            }
            _ => continue,
        };
        let raw_distance = if def.distance > 0 {
            f64::from(def.distance)
        } else if let Some(r) = sem
            .cast_range
            .filter(|&v| v > 0.0)
            .or_else(|| (sem.radius > 0.0).then_some(sem.radius))
        {
            r
        } else if target_kind == SKILL_TARGET_SELF {
            0.0
        } else {
            40.0
        };
        per_npc.entry(npc_id).or_default().push(NpcCombatSkill {
            self_id: def.self_id,
            level: lv.level.max(1) as u32,
            target_kind,
            category,
            flags,
            vuln_idx: 0,
            resist_stat_code: 0,
            consumed_mp: lv.mp.max(0.0),
            power: lv.power.max(0.0),
            hit_time_ms: f64::from(def.hit_time.max(0)),
            reuse_ms: f64::from(lv.reuse.unwrap_or(def.reuse).max(0)),
            distance: raw_distance,
            raw_distance,
            duration_ms: sem.duration_ms.unwrap_or(f64::from(def.buff.max(0))),
            magic_level: sem.magic_level.unwrap_or(0.0),
            level_depend: sem.level_depend.unwrap_or(0.0),
            eff_level_depend: 0.0,
            base_land_rate: sem.base_land_rate.unwrap_or(100.0),
            dot_count,
            dot_interval_ms,
            dot_damage,
            effect_name,
            resist_stat_name: String::new(),
            vuln_stat_name: String::new(),
            buff_muls: [1.0; 7],
            buff_adds: [0.0; 3],
        });
    }
    Ok(per_npc
        .into_iter()
        .map(|(id, list)| (id, Arc::from(list.into_boxed_slice())))
        .collect())
}

/// Resolves permanent NPC target/PvP/race/undead damage modifiers from the
/// passive skills bound to each NPC template (`NpcSkills.passiveSkillsFor`).
/// Target weakness stats such as 4274 `bluntWpnVuln` 1.1 and 4276
/// `bowWpnVuln` 1.1 are multiplicative across bound passives (default 1.0).
/// Active NPC effects are merged at hit time; the data carries no separate
/// template natural-vulnerability block.
/// Resolves permanent NPC damage modifiers and abnormal resistance/rate-limit
/// modifiers from passive skills bound to each NPC template in a single pass.
pub fn load_npc_passive_damage_and_abnormal_modifiers(
    data_dir: &Path,
) -> Result<(HashMap<u32, DamageModifierStats>, HashMap<u32, AbnormalResistMods>), DataLoadError> {
    let mut dmg_out: HashMap<u32, DamageModifierStats> = HashMap::new();
    let mut abn_out: HashMap<u32, AbnormalResistMods> = HashMap::new();
    let mut cache: HashMap<(i32, i32), Option<(DamageModifierStats, AbnormalResistMods)>> =
        HashMap::new();
    for (npc_id, skill_id, level) in collect_npc_skill_bindings(data_dir)? {
        let resolved = *cache
            .entry((skill_id, level))
            .or_insert_with(|| resolved_passive_damage_and_abnormal_modifiers(skill_id, level));
        let Some((dmg, abn)) = resolved else {
            continue;
        };
        if dmg != DamageModifierStats::default() {
            dmg_out
                .entry(npc_id)
                .or_insert_with(DamageModifierStats::default)
                .merge(&dmg);
        }
        if abn != AbnormalResistMods::default() {
            abn_out
                .entry(npc_id)
                .or_insert_with(AbnormalResistMods::default)
                .merge(&abn);
        }
    }
    Ok((dmg_out, abn_out))
}

pub fn load_npc_passive_damage_modifiers(
    data_dir: &Path,
) -> Result<HashMap<u32, DamageModifierStats>, DataLoadError> {
    Ok(load_npc_passive_damage_and_abnormal_modifiers(data_dir)?.0)
}

/// Applies one bound passive skill's stats to the damage and abnormal snapshots;
/// non-passive skills resolve to `None`.
fn resolved_passive_damage_and_abnormal_modifiers(
    skill_id: i32,
    level: i32,
) -> Option<(DamageModifierStats, AbnormalResistMods)> {
    let semantic = l2_skills_core::skill_rules::resolve_rule(
        skill_id, level, "", 0.0, 0.0, false, 0.0,
    );
    if semantic.skill_type != "passive" {
        return None;
    }
    let mut mods = EffectStatModifiers::default();
    for (key, value) in &semantic.stats {
        if let l2_skills_core::skill_rules::StatValue::Num(num) = value {
            if num.is_finite() {
                mods.apply_stat(key, *num);
            }
        }
    }
    Some((
        DamageModifierStats::from_modifiers(&mods),
        AbnormalResistMods::from_modifiers(&mods),
    ))
}

/// Applies one bound passive skill's stats to the target/PvP modifier
/// snapshot; non-passive skills resolve to `None`.
pub fn resolved_passive_damage_modifiers(skill_id: i32, level: i32) -> Option<DamageModifierStats> {
    resolved_passive_damage_and_abnormal_modifiers(skill_id, level).map(|(dmg, _)| dmg)
}

pub fn apply_npc_passive_damage_modifiers(
    data_dir: &Path,
    templates: &mut HashMap<u32, Arc<NpcTemplate>>,
) -> Result<(), DataLoadError> {
    let (dmg_mods, abn_mods) = load_npc_passive_damage_and_abnormal_modifiers(data_dir)?;
    for (self_id, template) in templates.iter_mut() {
        let dmg = dmg_mods.get(self_id).copied();
        let abn = abn_mods.get(self_id).copied();
        if dmg.is_some() || abn.is_some() {
            let tmpl = Arc::make_mut(template);
            if let Some(m) = dmg {
                tmpl.passive_damage_modifiers = m;
            }
            if let Some(a) = abn {
                tmpl.passive_abnormal_mods = a;
            }
        }
    }
    Ok(())
}

/// Festival monster spawn point from `data/World/c4_seven_signs.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FestivalSpawnPoint {
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub head: i32,
    pub npc_id: u32,
}

/// Merchant of Mammon offer row (`[item_id, cost_id_1, cost_amt_1, ...]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MammonMerchantOffer {
    pub item_id: u32,
    pub costs: Vec<(u32, i64)>,
}

/// Blacksmith of Mammon unseal/upgrade recipe (`[from_id, to_id, count, cost_id?, cost_amt?]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MammonForgeRecipe {
    pub from_id: u32,
    pub to_id: u32,
    pub to_count: i64,
    pub costs: Vec<(u32, i64)>,
}

/// Seven Signs priest hunting-ground travel destination from `data/World/c4_seven_signs.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SevenSignsTravelDest {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub price: i64,
}

/// Seven Signs festival wave coordinates and Mammon shop/forge tables.
#[derive(Clone, Debug, Default)]
pub struct SevenSignsCatalog {
    pub dawn_player_spots: Vec<NpcSpawnCoord>,
    pub dusk_player_spots: Vec<NpcSpawnCoord>,
    pub dawn_primary: Vec<Vec<FestivalSpawnPoint>>,
    pub dusk_primary: Vec<Vec<FestivalSpawnPoint>>,
    pub dawn_secondary: Vec<Vec<FestivalSpawnPoint>>,
    pub dusk_secondary: Vec<Vec<FestivalSpawnPoint>>,
    pub dawn_chests: Vec<Vec<FestivalSpawnPoint>>,
    pub dusk_chests: Vec<Vec<FestivalSpawnPoint>>,
    pub merchant_offers: Vec<MammonMerchantOffer>,
    pub unseal_recipes: Vec<MammonForgeRecipe>,
    pub upgrade_recipes: Vec<MammonForgeRecipe>,
    pub travel_destinations: Vec<SevenSignsTravelDest>,
    pub priest_travel: HashMap<u32, Vec<SevenSignsTravelDest>>,
}

impl SevenSignsCatalog {
    /// Returns per-priest C4 travel destinations when configured, falling back to the global list.
    #[inline]
    pub fn priest_travel_for(&self, npc_id: u32) -> &[SevenSignsTravelDest] {
        self.priest_travel
            .get(&npc_id)
            .filter(|v| !v.is_empty())
            .map(Vec::as_slice)
            .unwrap_or(&self.travel_destinations)
    }
}

fn parse_festival_waves(
    obj: &std::collections::BTreeMap<String, JsonValue>,
    key: &str,
) -> Vec<Vec<FestivalSpawnPoint>> {
    let Some(brackets) = obj.get(key).and_then(JsonValue::as_array) else {
        return Vec::new();
    };
    brackets
        .iter()
        .map(|wave| {
            let Some(entries) = wave.as_array() else {
                return Vec::new();
            };
            entries
                .iter()
                .filter_map(|entry| {
                    let parts = entry.as_array()?;
                    if parts.len() < 5 {
                        return None;
                    }
                    let loc_x = parts[0].as_i64()? as i32;
                    let loc_y = parts[1].as_i64()? as i32;
                    let loc_z = parts[2].as_i64()? as i32;
                    let head = parts[3].as_i64()? as i32;
                    let npc_id = u32::try_from(parts[4].as_i64()?).ok()?;
                    Some(FestivalSpawnPoint {
                        loc_x,
                        loc_y,
                        loc_z,
                        head,
                        npc_id,
                    })
                })
                .collect()
        })
        .collect()
}

fn parse_festival_spots(
    obj: &std::collections::BTreeMap<String, JsonValue>,
    key: &str,
) -> Vec<NpcSpawnCoord> {
    let Some(points) = obj.get(key).and_then(JsonValue::as_array) else {
        return Vec::new();
    };
    points
        .iter()
        .filter_map(|point| {
            let parts = point.as_array()?;
            if parts.len() < 3 {
                return None;
            }
            Some(NpcSpawnCoord {
                loc_x: parts[0].as_i64()? as i32,
                loc_y: parts[1].as_i64()? as i32,
                loc_z: parts[2].as_i64()? as i32,
                head: parts.get(3).and_then(JsonValue::as_i64).unwrap_or(0) as i32,
            })
        })
        .collect()
}

fn parse_mammon_merchant(root: &JsonValue) -> Vec<MammonMerchantOffer> {
    let Some(rows) = root.get("merchant").and_then(JsonValue::as_array) else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| {
            let parts = row.as_array()?;
            if parts.len() < 3 || (parts.len() - 1) % 2 != 0 {
                return None;
            }
            let item_id = u32::try_from(parts[0].as_i64()?).ok()?;
            let mut costs = Vec::new();
            let mut idx = 1usize;
            while idx + 1 < parts.len() {
                let cid = u32::try_from(parts[idx].as_i64()?).ok()?;
                let camt = parts[idx + 1].as_i64()?;
                if camt > 0 {
                    costs.push((cid, camt));
                }
                idx += 2;
            }
            if costs.is_empty() {
                return None;
            }
            Some(MammonMerchantOffer { item_id, costs })
        })
        .collect()
}

fn parse_mammon_forge(root: &JsonValue, key: &str) -> Vec<MammonForgeRecipe> {
    let Some(rows) = root.get(key).and_then(JsonValue::as_array) else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| {
            let parts = row.as_array()?;
            if parts.len() < 3 {
                return None;
            }
            let from_id = u32::try_from(parts[0].as_i64()?).ok()?;
            let to_id = u32::try_from(parts[1].as_i64()?).ok()?;
            let to_count = parts[2].as_i64()?;
            if to_count <= 0 {
                return None;
            }
            let mut costs = Vec::new();
            let mut idx = 3usize;
            while idx + 1 < parts.len() {
                let cid = u32::try_from(parts[idx].as_i64()?).ok()?;
                let camt = parts[idx + 1].as_i64()?;
                if camt > 0 {
                    costs.push((cid, camt));
                }
                idx += 2;
            }
            Some(MammonForgeRecipe {
                from_id,
                to_id,
                to_count,
                costs,
            })
        })
        .collect()
}

/// Seven Signs priests, guides, festival monster templates, and Mammon NPCs
/// are loaded from `data/World/c4_seven_signs.json`.
pub fn load_seven_signs_npcs(
    data_dir: &Path,
    templates: &mut HashMap<u32, Arc<NpcTemplate>>,
    existing_spawns: &[NpcSpawnArea],
) -> Result<(Vec<NpcSpawnArea>, SevenSignsCatalog), DataLoadError> {
    let mut spawns = Vec::new();
    let mut catalog = SevenSignsCatalog::default();
    let existing_ids: HashSet<u32> = existing_spawns
        .iter()
        .flat_map(|area| area.spawns.iter().map(|spawn| spawn.self_id))
        .collect();
    let path = data_dir.join("World").join("c4_seven_signs.json");
    if !path.exists() {
        return Ok((spawns, catalog));
    }
    let root = read_json_file(&path)?;

    if let Some(festival_obj) = root.get("festival").and_then(JsonValue::as_object) {
        catalog.dawn_player_spots = parse_festival_spots(festival_obj, "DawnPlayer");
        catalog.dusk_player_spots = parse_festival_spots(festival_obj, "DuskPlayer");
        catalog.dawn_primary = parse_festival_waves(festival_obj, "DawnPrimary");
        catalog.dusk_primary = parse_festival_waves(festival_obj, "DuskPrimary");
        catalog.dawn_secondary = parse_festival_waves(festival_obj, "DawnSecondary");
        catalog.dusk_secondary = parse_festival_waves(festival_obj, "DuskSecondary");
        catalog.dawn_chests = parse_festival_waves(festival_obj, "DawnChest");
        catalog.dusk_chests = parse_festival_waves(festival_obj, "DuskChest");
    }
    catalog.merchant_offers = parse_mammon_merchant(&root);
    catalog.unseal_recipes = parse_mammon_forge(&root, "unseal");
    catalog.upgrade_recipes = parse_mammon_forge(&root, "upgrade");
    if let Some(travel_rows) = root.get("travel").and_then(JsonValue::as_array) {
        catalog.travel_destinations = travel_rows
            .iter()
            .filter_map(|row| {
                let parts = row.as_array()?;
                if parts.len() < 5 {
                    return None;
                }
                let name = parts[0].as_str()?.to_string();
                let x = parts[1].as_i64()? as i32;
                let y = parts[2].as_i64()? as i32;
                let z = parts[3].as_i64()? as i32;
                let price = parts[4].as_i64()?;
                if price < 0 {
                    return None;
                }
                Some(SevenSignsTravelDest {
                    name,
                    x,
                    y,
                    z,
                    price,
                })
            })
            .collect();
    }
    let pt_obj = root
        .get("priestTravel")
        .and_then(JsonValue::as_object)
        .ok_or_else(|| tp_schema_err(&path, "missing or invalid 'priestTravel' object"))?;
    if pt_obj.is_empty() {
        return Err(tp_schema_err(&path, "'priestTravel' object must not be empty"));
    }
    for (npc_key, rows_val) in pt_obj {
            let npc_id = npc_key.parse::<u32>().map_err(|_| {
                tp_schema_err(&path, format!("priestTravel key '{npc_key}' is not a valid u32"))
            })?;
            let rows = rows_val.as_array().ok_or_else(|| {
                tp_schema_err(&path, format!("priestTravel[{npc_key}] must be an array"))
            })?;
            if rows.is_empty() {
                return Err(tp_schema_err(
                    &path,
                    format!("priestTravel[{npc_key}] must not be empty"),
                ));
            }
            let mut dests = Vec::with_capacity(rows.len());
            for (idx, row) in rows.iter().enumerate() {
                let ctx = format!("priestTravel[{npc_key}][{idx}]");
                let parts = row
                    .as_array()
                    .ok_or_else(|| tp_schema_err(&path, format!("{ctx} must be an array")))?;
                if parts.len() != 5 {
                    return Err(tp_schema_err(
                        &path,
                        format!("{ctx} expected exactly 5 elements"),
                    ));
                }
                let name = parts[0]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        tp_schema_err(&path, format!("{ctx}[0] must be a non-empty string"))
                    })?
                    .to_string();
                let x = parts[1]
                    .as_i64()
                    .and_then(|v| i32::try_from(v).ok())
                    .ok_or_else(|| tp_schema_err(&path, format!("{ctx}[1] invalid i32 x")))?;
                let y = parts[2]
                    .as_i64()
                    .and_then(|v| i32::try_from(v).ok())
                    .ok_or_else(|| tp_schema_err(&path, format!("{ctx}[2] invalid i32 y")))?;
                let z = parts[3]
                    .as_i64()
                    .and_then(|v| i32::try_from(v).ok())
                    .ok_or_else(|| tp_schema_err(&path, format!("{ctx}[3] invalid i32 z")))?;
                let price = parts[4]
                    .as_i64()
                    .filter(|&p| p >= 0)
                    .ok_or_else(|| {
                        tp_schema_err(&path, format!("{ctx}[4] invalid non-negative price"))
                    })?;
                dests.push(SevenSignsTravelDest {
                    name,
                    x,
                    y,
                    z,
                    price,
                });
            }
            catalog.priest_travel.insert(npc_id, dests);
    }

    if let Some(monsters) = root.get("monsters").and_then(JsonValue::as_object) {
        for (key, value) in monsters {
            let Ok(id) = key.parse::<u32>() else {
                continue;
            };
            let Some(parts) = value.as_array() else {
                continue;
            };
            if parts.len() < 15 {
                continue;
            }
            let name = parts[0].as_str().unwrap_or("Festival Offering");
            let mut tmpl = synthetic_town_npc_template(id, name, "", "Monster");
            tmpl.level = parts[1].as_i64().unwrap_or(30) as i32;
            tmpl.hostile = true;
            tmpl.radius = parts[2].as_f64().unwrap_or(12.0);
            tmpl.size = parts[3].as_f64().unwrap_or(24.0);
            tmpl.max_hp = parts[4].as_f64().unwrap_or(500.0).max(1.0);
            tmpl.max_mp = parts[5].as_f64().unwrap_or(200.0).max(0.0);
            tmpl.p_atk = parts[6].as_f64().unwrap_or(100.0).max(0.0);
            tmpl.p_def = parts[7].as_f64().unwrap_or(100.0).max(1.0);
            tmpl.m_atk = parts[8].as_f64().unwrap_or(50.0).max(0.0);
            tmpl.m_def = parts[9].as_f64().unwrap_or(100.0).max(1.0);
            tmpl.atk_spd = parts[10].as_i64().unwrap_or(278) as i32;
            tmpl.cast_spd = parts[12].as_i64().unwrap_or(253) as i32;
            tmpl.walk_spd = parts[13].as_i64().unwrap_or(49).max(1) as i32;
            tmpl.run_spd = parts[14].as_i64().unwrap_or(120).max(tmpl.walk_spd as i64) as i32;
            tmpl.atk_radius = 40;
            tmpl.corpse_time_ms = 3_000;
            templates.entry(id).or_insert_with(|| Arc::new(tmpl));
        }
    }

    let Some(locations) = root.get("locations").and_then(JsonValue::as_object) else {
        return Ok((spawns, catalog));
    };
    let name_for = |id: u32| -> Option<&'static str> {
        if (8078..=8084).contains(&id) || matches!(id, 8168 | 8692 | 8694) {
            Some("Priest of Dawn")
        } else if (8085..=8091).contains(&id) || matches!(id, 8169 | 8693 | 8695) {
            Some("Dusk Priestess")
        } else if (8127..=8131).contains(&id) || (8137..=8141).contains(&id) {
            Some("Festival Guide")
        } else if id == 8092 {
            Some("Black Marketeer of Mammon")
        } else if id == 8093 {
            Some("Preacher of Doom")
        } else if id == 8094 {
            Some("Orator of Revelations")
        } else if id == 8111 {
            Some("Necropolis Gatekeeper")
        } else if id == 8112 {
            Some("Catacomb Gatekeeper")
        } else if id == 8113 {
            Some("Merchant of Mammon")
        } else if id == 8126 {
            Some("Blacksmith of Mammon")
        } else {
            None
        }
    };
    for (key, value) in locations {
        let Ok(id) = key.parse::<u32>() else {
            continue;
        };
        let Some(name) = name_for(id) else {
            continue;
        };
        if existing_ids.contains(&id) {
            continue;
        }
        let Some(points) = value.as_array() else {
            continue;
        };
        let mut coords = Vec::new();
        for point in points {
            let Some(parts) = point.as_array() else {
                continue;
            };
            let nums: Vec<i32> = parts
                .iter()
                .filter_map(JsonValue::as_i64)
                .map(|v| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
                .collect();
            if nums.len() >= 3 {
                coords.push(NpcSpawnCoord {
                    loc_x: nums[0],
                    loc_y: nums[1],
                    loc_z: nums[2],
                    head: nums.get(3).copied().unwrap_or(0),
                });
            }
        }
        if coords.is_empty() {
            continue;
        }
        templates
            .entry(id)
            .or_insert_with(|| Arc::new(synthetic_town_npc_template(id, name, "", "Npc")));
        spawns.push(NpcSpawnArea {
            self_id: format!("seven_signs_{id}"),
            bounds: Vec::new(),
            spawns: vec![NpcSpawnDef {
                self_id: id,
                name: name.to_string(),
                coords,
                total: 1,
                respawn_sec: 0,
                bias_sec: 0,
                period: SpawnPeriod::Always,
            }],
        });
    }
    Ok((spawns, catalog))
}

fn load_manor_services(
    data_dir: &Path,
    templates: &mut HashMap<u32, Arc<NpcTemplate>>,
    existing_spawns: &[NpcSpawnArea],
) -> Result<(Vec<ManorCastleDef>, Vec<NpcSpawnArea>), DataLoadError> {
    let mut manor_castles = Vec::new();
    let mut spawns = Vec::new();
    let path = data_dir.join("World").join("c4_castle_services.json");
    if !path.exists() {
        return Ok((manor_castles, spawns));
    }
    let root = read_json_file(&path)?;
    let Some(castles) = root.get("castles").and_then(JsonValue::as_array) else {
        return Ok((manor_castles, spawns));
    };
    let existing_ids: HashSet<u32> = existing_spawns
        .iter()
        .flat_map(|area| area.spawns.iter().map(|spawn| spawn.self_id))
        .collect();
    for castle in castles {
        let Some(castle_id) = castle
            .get("id")
            .and_then(JsonValue::as_i64)
            .and_then(|v| u32::try_from(v).ok())
        else {
            continue;
        };
        let manor_npc_ids: Vec<u32> = castle
            .get("manorNpcs")
            .and_then(JsonValue::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(JsonValue::as_i64)
                    .filter_map(|v| u32::try_from(v).ok())
                    .collect()
            })
            .unwrap_or_default();
        let seeds: Vec<ManorSeedDef> = castle
            .get("seeds")
            .and_then(JsonValue::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|row| {
                        let cols = row.as_array()?;
                        if cols.len() < 7 {
                            return None;
                        }
                        Some(ManorSeedDef {
                            seed_id: i32::try_from(cols[0].as_i64()?).ok()?,
                            crop_id: i32::try_from(cols[1].as_i64()?).ok()?,
                            mature_id: i32::try_from(cols[2].as_i64()?).ok()?,
                            reward1_id: i32::try_from(cols[3].as_i64()?).ok()?,
                            reward2_id: i32::try_from(cols[4].as_i64()?).ok()?,
                            seed_limit: cols[5].as_i64()?,
                            crop_limit: cols[6].as_i64()?,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let npc_names = castle.get("npcNames").and_then(JsonValue::as_object);
        if let Some(npcs) = castle.get("npcs").and_then(JsonValue::as_array) {
            let mut by_npc: HashMap<(String, u32), Vec<NpcSpawnCoord>> = HashMap::new();
            for entry in npcs {
                let Some(cols) = entry.as_array() else {
                    continue;
                };
                let role = cols.first().and_then(JsonValue::as_str).unwrap_or("");
                if cols.len() < 5
                    || !matches!(role, "manor" | "wyvern" | "chamberlain" | "mass" | "mercenary")
                {
                    continue;
                }
                let Some(npc_id) = cols[1].as_i64().and_then(|v| u32::try_from(v).ok()) else {
                    continue;
                };
                if existing_ids.contains(&npc_id) {
                    continue;
                }
                let (Some(x), Some(y), Some(z)) =
                    (cols[2].as_i64(), cols[3].as_i64(), cols[4].as_i64())
                else {
                    continue;
                };
                let head = cols
                    .get(5)
                    .and_then(JsonValue::as_i64)
                    .unwrap_or(0)
                    .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
                by_npc
                    .entry((role.to_string(), npc_id))
                    .or_default()
                    .push(NpcSpawnCoord {
                        loc_x: x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
                        loc_y: y.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
                        loc_z: z.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
                        head,
                    });
            }
            for ((role, npc_id), coords) in by_npc {
                let (default_name, npc_kind) = match role.as_str() {
                    "wyvern" => ("Wyvern Manager", "Npc"),
                    "chamberlain" => ("Chamberlain", "Chamberlain"),
                    "mass" => ("Mass Gatekeeper", "Citizen"),
                    "mercenary" => ("Mercenary Manager", "Citizen"),
                    _ => ("Manor Manager", "Npc"),
                };
                let (name, title) = npc_names
                    .and_then(|m| m.get(&npc_id.to_string()))
                    .and_then(JsonValue::as_array)
                    .map(|arr| {
                        let nm = arr
                            .first()
                            .and_then(JsonValue::as_str)
                            .filter(|s| !s.is_empty())
                            .unwrap_or(default_name);
                        let tt = arr.get(1).and_then(JsonValue::as_str).unwrap_or("");
                        (nm.to_string(), tt.to_string())
                    })
                    .unwrap_or_else(|| (default_name.to_string(), String::new()));
                templates.entry(npc_id).or_insert_with(|| {
                    let mut tmpl = synthetic_town_npc_template(npc_id, &name, &title, npc_kind);
                    if npc_id == 12_824 {
                        // Canonical C4 Goddard mass gatekeeper stats.
                        tmpl.level = 56;
                        tmpl.max_hp = 2725.0;
                        tmpl.max_mp = 918.8;
                        tmpl.p_atk = 405.96;
                        tmpl.p_def = 228.40;
                        tmpl.m_atk = 277.22;
                        tmpl.m_def = 167.13;
                        tmpl.size = 23.5;
                    }
                    Arc::new(tmpl)
                });
                spawns.push(NpcSpawnArea {
                    self_id: format!("{role}_{castle_id}_{npc_id}"),
                    bounds: Vec::new(),
                    spawns: vec![NpcSpawnDef {
                        self_id: npc_id,
                        name,
                        coords,
                        total: 1,
                        respawn_sec: 0,
                        bias_sec: 0,
                        period: SpawnPeriod::Always,
                    }],
                });
            }
        }
        manor_castles.push(ManorCastleDef {
            castle_id,
            manor_npc_ids,
            seeds,
        });
    }
    // Synthesize any castle siege herald missing from spawns.json (e.g. Innadril 12601,
    // Goddard 12792) from the typed C4 castle catalog so all 7 C4 castle heralds exist live.
    for castle in l2_siege_core::catalog_data::CASTLE_DEFS {
        let herald = castle.herald;
        if existing_ids.contains(&herald.npc_id) {
            continue;
        }
        let tmpl = if let Some(def) = l2_siege_core::catalog_data::SIEGE_NPC_TEMPLATES
            .iter()
            .find(|t| t.self_id == herald.npc_id)
        {
            npc_template_from_siege_def(def)
        } else {
            synthetic_town_npc_template(
                herald.npc_id,
                &format!("{} Herald", castle.name),
                "",
                "Citizen",
            )
        };
        let npc_name = tmpl.name.clone();
        templates
            .entry(herald.npc_id)
            .or_insert_with(|| Arc::new(tmpl));
        spawns.push(NpcSpawnArea {
            self_id: format!("herald_{}_{}", castle.id, herald.npc_id),
            bounds: Vec::new(),
            spawns: vec![NpcSpawnDef {
                self_id: herald.npc_id,
                name: npc_name,
                #[allow(clippy::cast_possible_truncation)]
                coords: vec![NpcSpawnCoord {
                    loc_x: herald.position.loc_x.round() as i32,
                    loc_y: herald.position.loc_y.round() as i32,
                    loc_z: herald.position.loc_z.round() as i32,
                    head: herald.position.head,
                }],
                total: 1,
                respawn_sec: 60,
                bias_sec: 0,
                period: SpawnPeriod::Always,
            }],
        });
    }
    Ok((manor_castles, spawns))
}

fn synthetic_town_npc_template(
    self_id: u32,
    name: &str,
    title: &str,
    kind: &str,
) -> NpcTemplate {
    let (radius, size) = l2_world_data::spawn::synthetic_npc_collision(self_id);
    NpcTemplate {
        self_id,
        display_id: None,
        kind: kind.to_string(),
        name: name.to_string(),
        title: title.to_string(),
        level: 70,
        hostile: false,
        raid_boss: false,
        base_str: 40,
        base_dex: 30,
        base_con: 43,
        base_int: 21,
        base_wit: 20,
        base_men: 10,
        p_atk: 688.863725587608,
        p_atk_rnd: 30.0,
        p_def: 295.91597408024,
        m_atk: 470.404627426724,
        m_def: 216.538467292763,
        accur: 4.75,
        evasion: 0.0,
        crit: 0.0,
        atk_spd: 253,
        cast_spd: 333,
        atk_radius: 40,
        walk_spd: 80,
        run_spd: 120,
        max_hp: 2444.46818899627,
        max_mp: 1345.8,
        rev_hp: 7.5,
        rev_mp: 2.7,
        corpse_time_ms: 7000,
        radius,
        size,
        weapon: 0,
        shield: 0,
        armor: 0,
        reuse_time: 0,
        exp: 0.1,
        sp: 10,
        strong_type_max_hp_mul: 1.0,
        strong_type_skill_ids: Vec::new(),
        race: String::new(),
        undead: false,
        passive_damage_modifiers: Default::default(),
        passive_abnormal_mods: Default::default(),
    }
}

fn synthetic_ziggurat_template(self_id: u32) -> NpcTemplate {
    NpcTemplate {
        self_id,
        display_id: None,
        kind: "Teleporter".to_string(),
        name: "Gatekeeper Ziggurat".to_string(),
        title: String::new(),
        level: 70,
        hostile: false,
        raid_boss: false,
        base_str: 40,
        base_dex: 30,
        base_con: 43,
        base_int: 21,
        base_wit: 20,
        base_men: 10,
        p_atk: 1314.0,
        p_atk_rnd: 30.0,
        p_def: 470.0,
        m_atk: 780.0,
        m_def: 382.0,
        accur: 4.75,
        evasion: 0.0,
        crit: 0.0,
        atk_spd: 278,
        cast_spd: 253,
        atk_radius: 40,
        walk_spd: 55,
        run_spd: 132,
        max_hp: 3862.0,
        max_mp: 1493.0,
        rev_hp: 11.85,
        rev_mp: 2.78,
        corpse_time_ms: 7000,
        radius: 7.0,
        size: 15.0,
        weapon: 0,
        shield: 0,
        armor: 0,
        reuse_time: 0,
        exp: 0.0,
        sp: 0,
        strong_type_max_hp_mul: 1.0,
        strong_type_skill_ids: Vec::new(),
        race: String::new(),
        undead: false,
        passive_damage_modifiers: Default::default(),
        passive_abnormal_mods: Default::default(),
    }
}

const LATE_TOWN_NPC_SPAWNS: &[(u32, &str, &str, &str, i32, i32, i32, i32)] = &[
    (8275, "Tatiana", "Gatekeeper", "Teleporter", 147966, -55228, -2728, 48000),
    (8320, "Ilyana", "Gatekeeper", "Teleporter", 43824, -47664, -792, 50000),
    (8256, "Leon", "Trader", "Merchant", 148832, -58960, -2968, 22000),
    (8300, "Drumond", "Trader", "Merchant", 44692, -47312, -792, 0),
];

const ZIGGURAT_SPAWNS: &[(u32, i32, i32, i32, i32)] = &[
    (8095, -41564, 209356, -5088, 8192),
    (8103, -41571, 210126, -5080, 18318),
    (8096, 45248, 124352, -5408, 16500),
    (8104, 45280, 123504, -5408, 49000),
    (8097, 110848, 174016, -5432, 16384),
    (8105, 111600, 174016, -5432, 16500),
    (8098, -22224, 77376, -5168, 32500),
    (8106, -21392, 77376, -5168, 16500),
    (8099, -52784, 79104, -4736, 33000),
    (8107, -51920, 79104, -4736, 0),
    (8100, 117872, 132800, -4824, 32500),
    (8108, 118640, 132800, -4824, 16500),
    (8101, 171936, -17600, -4899, 32500),
    (8109, 172672, -17600, -4897, 0),
    (8102, 82688, 209216, -5437, 32500),
    (8110, 83440, 209216, -5440, 16500),
    (8114, 42590, 143933, -5376, 16384),
    (8120, 43375, 143937, -5376, 16384),
    (8115, 45800, 170296, -4976, 0),
    (8121, 46578, 170304, -4976, 134),
    (8116, 77250, 78388, -5120, 60891),
    (8122, 78055, 78405, -5120, 30488),
    (8117, 140052, 79682, -5424, 16384),
    (8123, 140771, 79682, -5424, 16384),
    (8118, -19847, 13500, -4896, 624),
    (8124, -19085, 13504, -4896, 64238),
    (8119, 113505, 84534, -6536, 64055),
    (8125, 114286, 84543, -6536, 946),
];

/// Canonical late-town synthetic NPC ids registered by `append_synthetic_gatekeeper_templates`.
pub fn synthetic_late_town_npc_ids() -> Vec<u32> {
    LATE_TOWN_NPC_SPAWNS.iter().map(|&(id, ..)| id).collect()
}

/// Canonical Seven Signs Gatekeeper Ziggurat synthetic NPC ids.
pub fn synthetic_ziggurat_npc_ids() -> Vec<u32> {
    ZIGGURAT_SPAWNS.iter().map(|&(id, ..)| id).collect()
}

fn append_synthetic_gatekeeper_templates(out: &mut HashMap<u32, Arc<NpcTemplate>>) {
    for &(id, name, title, kind, _, _, _, _) in LATE_TOWN_NPC_SPAWNS {
        out.entry(id)
            .or_insert_with(|| Arc::new(synthetic_town_npc_template(id, name, title, kind)));
    }
    for &(id, _, _, _, _) in ZIGGURAT_SPAWNS {
        out.entry(id)
            .or_insert_with(|| Arc::new(synthetic_ziggurat_template(id)));
    }
}

fn append_synthetic_gatekeeper_spawns(out: &mut Vec<NpcSpawnArea>) {
    let static_ids: HashSet<u32> = out
        .iter()
        .flat_map(|a| a.spawns.iter().map(|s| s.self_id))
        .collect();
    let late_spawns = LATE_TOWN_NPC_SPAWNS
        .iter()
        .filter(|&&(self_id, ..)| !static_ids.contains(&self_id))
        .map(|&(self_id, name, _, _, loc_x, loc_y, loc_z, head)| NpcSpawnDef {
            self_id,
            name: name.to_string(),
            coords: vec![NpcSpawnCoord {
                loc_x,
                loc_y,
                loc_z,
                head,
            }],
            total: 1,
            respawn_sec: 60,
            bias_sec: 0,
            period: SpawnPeriod::Always,
        })
        .collect();
    out.push(NpcSpawnArea {
        self_id: "c4_late_town_gatekeepers".to_string(),
        bounds: vec![NpcTerritoryBound {
            loc_x: 43700,
            loc_y: -55300,
            min_z: -2800,
            max_z: -700,
        }],
        spawns: late_spawns,
    });

    let ziggurat_spawns = ZIGGURAT_SPAWNS
        .iter()
        .map(|&(self_id, loc_x, loc_y, loc_z, head)| NpcSpawnDef {
            self_id,
            name: "Gatekeeper Ziggurat".to_string(),
            coords: vec![NpcSpawnCoord {
                loc_x,
                loc_y,
                loc_z,
                head,
            }],
            total: 1,
            respawn_sec: 60,
            bias_sec: 0,
            period: SpawnPeriod::Always,
        })
        .collect();
    out.push(NpcSpawnArea {
        self_id: "c4-seven-signs-gatekeeper-ziggurats".to_string(),
        bounds: Vec::new(),
        spawns: ziggurat_spawns,
    });
    // Giants' Cave Surveyor Mara (90002) for Q1012/Q1013 high-grade recipe contracts.
    out.push(NpcSpawnArea {
        self_id: "c4-service-npcs".to_string(),
        bounds: Vec::new(),
        spawns: vec![NpcSpawnDef {
            self_id: 90002,
            name: "Surveyor Mara".to_string(),
            coords: vec![NpcSpawnCoord {
                loc_x: 174126,
                loc_y: 54022,
                loc_z: -4368,
                head: 0,
            }],
            total: 1,
            respawn_sec: 60,
            bias_sec: 0,
            period: SpawnPeriod::Always,
        }],
    });
}

pub fn load_npc_ai_types(data_dir: &Path) -> Result<HashMap<u32, String>, DataLoadError> {
    let path = data_dir.join("Npcs").join("ai.json");
    if !path.is_file() {
        return Ok(HashMap::new());
    }
    let root = read_json_file(&path)?;
    let mut out = HashMap::new();
    if let Some(obj) = root.as_object() {
        for (k, v) in obj {
            if let (Ok(id), Some(label)) = (k.parse::<u32>(), v.as_str()) {
                out.insert(id, label.to_string());
            }
        }
    }
    Ok(out)
}

/// Applies the optional `0.75x` RaidBossBalance scaling policy directly to a
/// template map using the canonical `l2_hot_world_core::npc_ai::weaken_raid_stat`.
pub fn apply_raid_boss_balance_to_templates(
    npc_templates: &mut HashMap<u32, Arc<NpcTemplate>>,
    raid_minion_ids: &HashSet<u32>,
) {
    const SCALE: f64 = 0.75;
    for (&id, tmpl_arc) in npc_templates.iter_mut() {
        if tmpl_arc.raid_boss || raid_minion_ids.contains(&id) {
            let mut t = (**tmpl_arc).clone();
            for (field, slot) in [
                ("maxHp", &mut t.max_hp),
                ("revHp", &mut t.rev_hp),
                ("pAtk", &mut t.p_atk),
                ("mAtk", &mut t.m_atk),
                ("pDef", &mut t.p_def),
                ("mDef", &mut t.m_def),
            ] {
                if l2_hot_world_core::npc_ai::is_raid_weakened_field(field)
                    && let Some(v) = l2_hot_world_core::npc_ai::weaken_raid_stat(*slot, SCALE)
                {
                    *slot = v as f64;
                }
            }
            *tmpl_arc = Arc::new(t);
        }
    }
}

pub fn load_raid_minion_ids(data_dir: &Path) -> Result<HashSet<u32>, DataLoadError> {
    let mut out = HashSet::new();
    let path = data_dir.join("Npcs").join("c4_raid_boss_minions.json");
    if path.is_file() {
        let root = read_json_file(&path)?;
        if let Some(arr) = root.as_array() {
            for row in arr {
                if let Some(id) = row.get("selfId").and_then(JsonValue::as_u32) {
                    out.insert(id);
                }
            }
        }
    }
    let gb_path = data_dir.join("RaidBoss").join("c4_grand_bosses.json");
    if gb_path.is_file() {
        let root = read_json_file(&gb_path)?;
        if let Some(arr) = root.get("minions").and_then(JsonValue::as_array) {
            for row in arr {
                if let Some(id) = row.get("minionId").and_then(JsonValue::as_u32) {
                    out.insert(id);
                }
            }
        }
    }
    Ok(out)
}

fn parse_spawn_areas(arr: &[JsonValue], out: &mut Vec<NpcSpawnArea>) {
    for area in arr {
        let self_id = area
            .get("selfId")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .to_string();
        let bounds = area
            .get("bounds")
            .and_then(JsonValue::as_array)
            .map(|b_arr| {
                b_arr
                    .iter()
                    .filter_map(|b| {
                        Some(NpcTerritoryBound {
                            loc_x: b.get("locX").and_then(JsonValue::as_i64)? as i32,
                            loc_y: b.get("locY").and_then(JsonValue::as_i64)? as i32,
                            min_z: b.get("minZ").and_then(JsonValue::as_i64).unwrap_or(-32768)
                                as i32,
                            max_z: b.get("maxZ").and_then(JsonValue::as_i64).unwrap_or(32767)
                                as i32,
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        let Some(spawns_arr) = area.get("spawns").and_then(JsonValue::as_array) else {
            continue;
        };
        let mut spawns = Vec::with_capacity(spawns_arr.len());
        for s in spawns_arr {
            let Some(npc_self_id) = s.get("selfId").and_then(JsonValue::as_u32) else {
                continue;
            };
            let name = s
                .get("name")
                .and_then(JsonValue::as_str)
                .unwrap_or("")
                .to_string();
            let coords = s
                .get("coords")
                .and_then(JsonValue::as_array)
                .map(|c_arr| {
                    c_arr
                        .iter()
                        .filter_map(|c| {
                            Some(NpcSpawnCoord {
                                loc_x: c.get("locX").and_then(JsonValue::as_i64)? as i32,
                                loc_y: c.get("locY").and_then(JsonValue::as_i64)? as i32,
                                loc_z: c.get("locZ").and_then(JsonValue::as_i64)? as i32,
                                head: c.get("head").and_then(JsonValue::as_i64).unwrap_or(0) as i32,
                            })
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let total = s.get("total").and_then(JsonValue::as_u32).unwrap_or(1);
            let respawn_sec = s.get("respawn").and_then(JsonValue::as_u32).unwrap_or(0);
            let bias_sec = s.get("bias").and_then(JsonValue::as_u32).unwrap_or(0);
            let period = match s.get("period").and_then(JsonValue::as_str) {
                Some("day") => SpawnPeriod::Day,
                Some("night") => SpawnPeriod::Night,
                _ => SpawnPeriod::Always,
            };
            spawns.push(NpcSpawnDef {
                self_id: npc_self_id,
                name,
                coords,
                total,
                respawn_sec,
                bias_sec,
                period,
            });
        }
        if !spawns.is_empty() {
            out.push(NpcSpawnArea {
                self_id,
                bounds,
                spawns,
            });
        }
    }
}

fn parse_npc_spawn_coord(c: &JsonValue) -> Option<NpcSpawnCoord> {
    let loc_x = i32::try_from(c.get("locX").and_then(JsonValue::as_i64)?).ok()?;
    let loc_y = i32::try_from(c.get("locY").and_then(JsonValue::as_i64)?).ok()?;
    let loc_z = i32::try_from(c.get("locZ").and_then(JsonValue::as_i64)?).ok()?;
    let head = c
        .get("head")
        .and_then(JsonValue::as_i64)
        .and_then(|v| i32::try_from(v).ok())
        .unwrap_or(0);
    Some(NpcSpawnCoord {
        loc_x,
        loc_y,
        loc_z,
        head,
    })
}

fn load_minion_groups_and_ambient(
    data_dir: &Path,
    static_npc_spawns: &[NpcSpawnArea],
) -> Result<(HashMap<u32, Vec<MinionGroupDef>>, Vec<NpcSpawnArea>), DataLoadError> {
    let mut groups: HashMap<u32, Vec<MinionGroupDef>> = HashMap::new();
    let mut ambient: Vec<NpcSpawnArea> = Vec::new();
    let mut static_counts: HashMap<u32, u32> = HashMap::new();
    for area in static_npc_spawns {
        for sp in &area.spawns {
            let count = if sp.coords.is_empty() {
                sp.total
            } else {
                sp.coords.len() as u32
            };
            *static_counts.entry(sp.self_id).or_insert(0) += count;
        }
    }

    let push_simple_file = |rel: &[&str], default_respawn_ms: u64, out: &mut HashMap<u32, Vec<MinionGroupDef>>| -> Result<(), DataLoadError> {
        let mut p = data_dir.to_path_buf();
        for seg in rel {
            p.push(seg);
        }
        if !p.is_file() {
            return Ok(());
        }
        let root = read_json_file(&p)?;
        if let Some(arr) = root.as_array() {
            for row in arr {
                let Some(boss_id) = row.get("bossId").and_then(JsonValue::as_u32) else {
                    continue;
                };
                let Some(minion_id) = row.get("minionId").and_then(JsonValue::as_u32) else {
                    continue;
                };
                let min = row.get("min").and_then(JsonValue::as_u32).unwrap_or(1);
                let max = row.get("max").and_then(JsonValue::as_u32).unwrap_or(min).max(min);
                let respawn_ms = row
                    .get("respawnMs")
                    .and_then(JsonValue::as_i64)
                    .map(|v| v.max(0) as u64)
                    .unwrap_or(default_respawn_ms);
                let passive = row.get("passive").and_then(JsonValue::as_bool).unwrap_or(false);
                out.entry(boss_id).or_default().push(MinionGroupDef {
                    boss_id,
                    minion_id,
                    min,
                    max,
                    respawn_ms,
                    respawn_jitter_ms: 0,
                    coords: Vec::new(),
                    offsets: Vec::new(),
                    passive,
                });
            }
        }
        Ok(())
    };

    let gb_path = data_dir.join("RaidBoss").join("c4_grand_bosses.json");
    if gb_path.is_file() {
        let root = read_json_file(&gb_path)?;
        if let Some(arr) = root.get("minions").and_then(JsonValue::as_array) {
            for row in arr {
                if row.get("ambient").and_then(JsonValue::as_bool).unwrap_or(false) {
                    continue;
                }
                let Some(boss_id) = row.get("bossId").and_then(JsonValue::as_u32) else {
                    continue;
                };
                let Some(minion_id) = row.get("minionId").and_then(JsonValue::as_u32) else {
                    continue;
                };
                let min = row.get("min").and_then(JsonValue::as_u32).unwrap_or(1);
                let max = row.get("max").and_then(JsonValue::as_u32).unwrap_or(min).max(min);
                let respawn_ms = row
                    .get("respawnMs")
                    .and_then(JsonValue::as_i64)
                    .map(|v| v.max(0) as u64)
                    .unwrap_or(0);
                let respawn_jitter_ms = row
                    .get("respawnJitterMs")
                    .and_then(JsonValue::as_i64)
                    .map(|v| v.max(0) as u64)
                    .unwrap_or(0);
                let passive = row.get("passive").and_then(JsonValue::as_bool).unwrap_or(false);
                let coords = row
                    .get("coords")
                    .and_then(JsonValue::as_array)
                    .map(|c_arr| c_arr.iter().filter_map(parse_npc_spawn_coord).collect::<Vec<_>>())
                    .unwrap_or_default();
                let offsets = row
                    .get("offsets")
                    .and_then(JsonValue::as_array)
                    .map(|o_arr| o_arr.iter().filter_map(parse_npc_spawn_coord).collect::<Vec<_>>())
                    .unwrap_or_default();
                groups.entry(boss_id).or_default().push(MinionGroupDef {
                    boss_id,
                    minion_id,
                    min,
                    max,
                    respawn_ms,
                    respawn_jitter_ms,
                    coords,
                    offsets,
                    passive,
                });
            }
        }
        if let Some(arr) = root.get("ambientSpawns").and_then(JsonValue::as_array) {
            let mut spawns = Vec::with_capacity(arr.len());
            for s in arr {
                let Some(npc_self_id) = s.get("selfId").and_then(JsonValue::as_u32) else {
                    continue;
                };
                let name = s
                    .get("name")
                    .and_then(JsonValue::as_str)
                    .unwrap_or("")
                    .to_string();
                let coords = s
                    .get("coords")
                    .and_then(JsonValue::as_array)
                    .map(|c_arr| c_arr.iter().filter_map(parse_npc_spawn_coord).collect::<Vec<_>>())
                    .unwrap_or_default();
                let total = s.get("total").and_then(JsonValue::as_u32).unwrap_or(1);
                let needed = if coords.is_empty() {
                    total
                } else {
                    coords.len() as u32
                };
                // Skip ambient spawns already covered by static data/Npcs/Spawns/*.json.
                let remaining = static_counts.get_mut(&npc_self_id);
                if let Some(cov) = remaining {
                    if *cov >= needed {
                        *cov -= needed;
                        continue;
                    }
                    let skip = *cov as usize;
                    *cov = 0;
                    if !coords.is_empty() {
                        let rest = coords.into_iter().skip(skip).collect::<Vec<_>>();
                        if rest.is_empty() {
                            continue;
                        }
                        let respawn_sec = s.get("respawn").and_then(JsonValue::as_u32).unwrap_or(360);
                        let bias_sec = s.get("bias").and_then(JsonValue::as_u32).unwrap_or(0);
                        spawns.push(NpcSpawnDef {
                            self_id: npc_self_id,
                            name,
                            coords: rest,
                            total,
                            respawn_sec,
                            bias_sec,
                            period: SpawnPeriod::Always,
                        });
                        continue;
                    }
                    let left = needed - skip as u32;
                    if left == 0 {
                        continue;
                    }
                    let respawn_sec = s.get("respawn").and_then(JsonValue::as_u32).unwrap_or(360);
                    let bias_sec = s.get("bias").and_then(JsonValue::as_u32).unwrap_or(0);
                    spawns.push(NpcSpawnDef {
                        self_id: npc_self_id,
                        name,
                        coords,
                        total: left,
                        respawn_sec,
                        bias_sec,
                        period: SpawnPeriod::Always,
                    });
                    continue;
                }
                let respawn_sec = s.get("respawn").and_then(JsonValue::as_u32).unwrap_or(360);
                let bias_sec = s.get("bias").and_then(JsonValue::as_u32).unwrap_or(0);
                spawns.push(NpcSpawnDef {
                    self_id: npc_self_id,
                    name,
                    coords,
                    total,
                    respawn_sec,
                    bias_sec,
                    period: SpawnPeriod::Always,
                });
            }
            if !spawns.is_empty() {
                ambient.push(NpcSpawnArea {
                    self_id: "grand_boss_ambient".to_string(),
                    bounds: Vec::new(),
                    spawns,
                });
            }
        }
    }
    push_simple_file(&["Npcs", "Minions", "c4_raid_bosses.json"], 300_000, &mut groups)?;
    push_simple_file(&["Npcs", "Minions", "c4_group_leaders.json"], 120_000, &mut groups)?;
    Ok((groups, ambient))
}

pub fn load_npc_spawns(data_dir: &Path) -> Result<Vec<NpcSpawnArea>, DataLoadError> {
    let spawns_dir = data_dir.join("Npcs").join("Spawns");
    let mut out = Vec::with_capacity(4096);
    if spawns_dir.exists() {
        for fname in [
            "spawns.json",
            "c4_mobius_monsters.json",
            "c4_low_level_raid_bosses.json",
            "c4_raid_bosses.json",
            "c4_quest_content.json",
            "c4_quest_600_spawns.json",
            "c4_quest_ketra_varka.json",
            "c4_high_quest_npcs.json",
            "c4_epic_rune_quest_npcs.json",
            "c4_tut_fish_quest_npcs.json",
            "clan_halls.json",
            "c4_heine.json",
            "c4_goddard_rune.json",
            "c4_symbol_makers.json",
            "c4_special_teleporters.json",
            "c4_monrace_npcs.json",
        ] {
            let p = spawns_dir.join(fname);
            if p.exists() {
                if let Some(arr) = read_json_file(&p)?.as_array() {
                    parse_spawn_areas(arr, &mut out);
                }
            }
        }
        // Static world/town/quest/doorman/day spawns from `c4_world_town_siege_extras.json`
        // (dynamic siege/agit/on-demand/SSQ-emblem entries load separately).
        let extras_path = spawns_dir.join("c4_world_town_siege_extras.json");
        if extras_path.exists() {
            if let Some(arr) = read_json_file(&extras_path)?.as_array() {
                let static_only: Vec<JsonValue> = arr
                    .iter()
                    .filter(|a| a.get("dynamic").and_then(JsonValue::as_bool) != Some(true))
                    .cloned()
                    .collect();
                parse_spawn_areas(&static_only, &mut out);
            }
        }
        // Non-random night-only chest spawns from `c4_random_spawn_chests.json`
        // (`randomSpawn: true` groups load separately into `random_spawn_chests`).
        let chests_path = spawns_dir.join("c4_random_spawn_chests.json");
        if chests_path.exists() {
            if let Some(arr) = read_json_file(&chests_path)?.as_array() {
                let static_only: Vec<JsonValue> = arr
                    .iter()
                    .filter(|a| {
                        a.get("randomSpawn").and_then(JsonValue::as_bool) != Some(true)
                            && a.get("dynamic").and_then(JsonValue::as_bool) != Some(true)
                    })
                    .cloned()
                    .collect();
                parse_spawn_areas(&static_only, &mut out);
            }
        }
    }
    let quest_npcs_path = data_dir.join("Pets").join("c4-quest-npcs.json");
    if quest_npcs_path.exists() {
        let root = read_json_file(&quest_npcs_path)?;
        if let Some(arr) = root.get("spawns").and_then(JsonValue::as_array) {
            parse_spawn_areas(arr, &mut out);
        }
    }
    append_synthetic_gatekeeper_spawns(&mut out);
    Ok(out)
}

/// Loads dynamic Dimensional Rift room spawn blueprints (`c4_dimensional_rift.json`).
/// Kept separate from static `npc_spawns` so empty Rift chambers do not idle at boot
/// and reset cleanly per party run. Fails loudly if the catalog file is missing or malformed.
pub fn load_rift_room_spawns(data_dir: &Path) -> Result<Vec<NpcSpawnArea>, DataLoadError> {
    let p = data_dir.join("Npcs").join("Spawns").join("c4_dimensional_rift.json");
    if !p.exists() {
        return Err(DataLoadError::Io {
            path: p,
            message: "required Dimensional Rift spawn catalog is missing".to_string(),
        });
    }
    let val = read_json_file(&p)?;
    let Some(arr) = val.as_array() else {
        return Err(DataLoadError::InvalidSchema {
            path: p,
            message: "expected top-level JSON array of spawn areas".to_string(),
        });
    };
    let mut out = Vec::with_capacity(arr.len());
    parse_spawn_areas(arr, &mut out);
    if out.len() != l2_siege_core::rift::RIFT_ROOMS_PER_BRACKET * 6 {
        return Err(DataLoadError::InvalidSchema {
            path: p,
            message: format!(
                "expected {} Dimensional Rift rooms, found {}",
                l2_siege_core::rift::RIFT_ROOMS_PER_BRACKET * 6,
                out.len()
            ),
        });
    }
    Ok(out)
}

/// Loads Four Sepulchers static keeper/ghost areas and dynamic room/wave/boss/treasure
/// spawn blueprints (`c4_four_sepulchers.json`). Kept separate from static `npc_spawns`
/// so empty sepulcher rooms and treasure chests do not idle at boot.
pub fn load_sepulcher_spawns(data_dir: &Path) -> Result<Vec<NpcSpawnArea>, DataLoadError> {
    let p = data_dir
        .join("Npcs")
        .join("Spawns")
        .join("c4_four_sepulchers.json");
    if !p.exists() {
        return Err(DataLoadError::Io {
            path: p,
            message: "required Four Sepulchers spawn catalog is missing".to_string(),
        });
    }
    let val = read_json_file(&p)?;
    let Some(arr) = val.as_array() else {
        return Err(DataLoadError::InvalidSchema {
            path: p,
            message: "expected top-level JSON array of spawn areas".to_string(),
        });
    };
    let mut out = Vec::with_capacity(arr.len());
    parse_spawn_areas(arr, &mut out);
    if out.len() != 119 || out.iter().any(|a| a.spawns.is_empty()) {
        return Err(DataLoadError::InvalidSchema {
            path: p,
            message: format!(
                "expected 119 non-empty Four Sepulchers spawn areas, found {}",
                out.len()
            ),
        });
    }
    Ok(out)
}

/// Loads Seven Signs event-scoped dynamic spawn blueprints (`c4_ssq_dynamic.json`)
/// for Preachers of Doom, Orators of Revelations, and Mammon NPCs. Kept separate from
/// static `npc_spawns` so opposite-cabal NPCs never double-spawn at boot.
pub fn load_ssq_dynamic_spawns(data_dir: &Path) -> Result<Vec<NpcSpawnArea>, DataLoadError> {
    let p = data_dir
        .join("Npcs")
        .join("Spawns")
        .join("c4_ssq_dynamic.json");
    if !p.exists() {
        return Err(DataLoadError::Io {
            path: p,
            message: "required Seven Signs dynamic spawn catalog is missing".to_string(),
        });
    }
    let val = read_json_file(&p)?;
    let Some(arr) = val.as_array() else {
        return Err(DataLoadError::InvalidSchema {
            path: p,
            message: "expected top-level JSON array of spawn areas".to_string(),
        });
    };
    let mut out = Vec::with_capacity(arr.len());
    parse_spawn_areas(arr, &mut out);
    if out.len() != 136 || out.iter().any(|a| a.spawns.is_empty()) {
        return Err(DataLoadError::InvalidSchema {
            path: p,
            message: format!(
                "expected 136 non-empty Seven Signs dynamic spawn areas, found {}",
                out.len()
            ),
        });
    }
    Ok(out)
}

/// Loads mutually exclusive `random_spawn` chest/mimic maker groups from
/// `data/Npcs/Spawns/c4_random_spawn_chests.json`. Kept separate from static
/// `npc_spawns` so Treasure Boxes and Mimics never statically double-spawn.
pub fn load_random_spawn_chests(
    data_dir: &Path,
) -> Result<Vec<RandomSpawnGroupDef>, DataLoadError> {
    let p = data_dir
        .join("Npcs")
        .join("Spawns")
        .join("c4_random_spawn_chests.json");
    if !p.exists() {
        return Err(DataLoadError::Io {
            path: p,
            message: "required random_spawn chests catalog is missing".to_string(),
        });
    }
    let val = read_json_file(&p)?;
    let Some(arr) = val.as_array() else {
        return Err(DataLoadError::InvalidSchema {
            path: p,
            message: "expected top-level JSON array of spawn areas".to_string(),
        });
    };
    let mut out = Vec::new();
    for raw in arr {
        if raw.get("randomSpawn").and_then(JsonValue::as_bool) != Some(true) {
            continue;
        }
        let Some(max_npc) = raw
            .get("maximumNpc")
            .and_then(JsonValue::as_u32)
            .filter(|&n| n > 0)
        else {
            return Err(DataLoadError::InvalidSchema {
                path: p,
                message: "randomSpawn area missing positive maximumNpc".to_string(),
            });
        };
        let mut parsed = Vec::with_capacity(1);
        parse_spawn_areas(std::slice::from_ref(raw), &mut parsed);
        let Some(area) = parsed.into_iter().next() else {
            return Err(DataLoadError::InvalidSchema {
                path: p,
                message: "randomSpawn area has no valid spawn candidates".to_string(),
            });
        };
        if area.spawns.iter().any(|sp| sp.total == 0) {
            return Err(DataLoadError::InvalidSchema {
                path: p,
                message: format!(
                    "randomSpawn area '{}' contains candidate with total == 0",
                    area.self_id
                ),
            });
        }
        if area.bounds.len() < 3 {
            return Err(DataLoadError::InvalidSchema {
                path: p,
                message: format!("randomSpawn area '{}' has fewer than 3 bounds", area.self_id),
            });
        }
        out.push(RandomSpawnGroupDef {
            self_id: area.self_id,
            maximum_npc: max_npc,
            bounds: area.bounds,
            candidates: area.spawns,
        });
    }
    if out.is_empty() {
        return Err(DataLoadError::InvalidSchema {
            path: p,
            message: "expected non-empty randomSpawn chest maker groups".to_string(),
        });
    }
    Ok(out)
}

/// Loads explicit C4 fishing place polygons from `data/World/c4_fishing_places.json`.
pub fn load_fishing_places(data_dir: &Path) -> Result<Vec<FishingPlace>, DataLoadError> {
    let p = data_dir.join("World").join("c4_fishing_places.json");
    if !p.exists() {
        return Ok(Vec::new());
    }
    let val = read_json_file(&p)?;
    let Some(arr) = val.as_array() else {
        return Err(DataLoadError::InvalidSchema {
            path: p,
            message: "expected top-level JSON array of fishing places".to_string(),
        });
    };
    let to_i32 = |v: i64, field: &str, idx: usize| -> Result<i32, DataLoadError> {
        i32::try_from(v).map_err(|_| DataLoadError::InvalidSchema {
            path: p.clone(),
            message: format!("fishing place row {idx} field `{field}`={v} out of i32 range"),
        })
    };
    let mut out = Vec::with_capacity(arr.len());
    for (idx, row) in arr.iter().enumerate() {
        let Some(id) = row.get("id").and_then(JsonValue::as_u32) else {
            return Err(DataLoadError::InvalidSchema {
                path: p,
                message: format!("fishing place row {idx} missing valid u32 `id`"),
            });
        };
        let Some(verts) = row.get("territory").and_then(JsonValue::as_array) else {
            return Err(DataLoadError::InvalidSchema {
                path: p,
                message: format!("fishing place {id} missing `territory` array"),
            });
        };
        let mut territory = Vec::with_capacity(verts.len());
        for (vidx, v) in verts.iter().enumerate() {
            let (Some(loc_x), Some(loc_y), Some(min_z), Some(max_z)) = (
                v.get("locX").and_then(JsonValue::as_i64),
                v.get("locY").and_then(JsonValue::as_i64),
                v.get("minZ").and_then(JsonValue::as_i64),
                v.get("maxZ").and_then(JsonValue::as_i64),
            ) else {
                return Err(DataLoadError::InvalidSchema {
                    path: p,
                    message: format!(
                        "fishing place {id} vertex {vidx} missing valid i64 locX/locY/minZ/maxZ"
                    ),
                });
            };
            territory.push(FishingPlaceVertex {
                loc_x: to_i32(loc_x, "locX", idx)?,
                loc_y: to_i32(loc_y, "locY", idx)?,
                min_z: to_i32(min_z, "minZ", idx)?,
                max_z: to_i32(max_z, "maxZ", idx)?,
            });
        }
        let limit_grid_raw = match row.get("limitGrid") {
            Some(v) => v.as_i64().ok_or_else(|| DataLoadError::InvalidSchema {
                path: p.clone(),
                message: format!("fishing place {id} has non-integer `limitGrid`"),
            })?,
            None => 0,
        };
        out.push(FishingPlace {
            id,
            territory,
            limit_grid: to_i32(limit_grid_raw, "limitGrid", idx)?,
            distribution_id: row
                .get("distributionId")
                .and_then(JsonValue::as_u32)
                .unwrap_or(0),
            place_type: row
                .get("placeType")
                .and_then(JsonValue::as_str)
                .unwrap_or("fishing_place_default")
                .to_string(),
            maintain_distribution_time: row
                .get("maintainDistributionTime")
                .and_then(JsonValue::as_u32)
                .unwrap_or(60),
        });
    }
    Ok(out)
}

/// Loads localized C4 NPC/system string entries from `data/World/fstrings.json`.
pub fn load_fstrings(data_dir: &Path) -> Result<BTreeMap<u32, String>, DataLoadError> {
    let p = data_dir.join("World").join("fstrings.json");
    if !p.exists() {
        return Ok(BTreeMap::new());
    }
    let val = read_json_file(&p)?;
    let Some(arr) = val.as_array() else {
        return Err(DataLoadError::InvalidSchema {
            path: p,
            message: "expected top-level JSON array of fstring entries".to_string(),
        });
    };
    let mut out = BTreeMap::new();
    for row in arr {
        if let (Some(id), Some(text)) = (
            row.get("id").and_then(JsonValue::as_u32),
            row.get("text").and_then(JsonValue::as_str),
        ) {
            out.insert(id, text.to_string());
        }
    }
    Ok(out)
}

/// Loads event/siege/on-demand dynamic spawn blueprints (`"dynamic": true`) from
/// `data/Npcs/Spawns/c4_world_town_siege_extras.json`. Kept separate from static
/// `npc_spawns` so siege guards, exit cubes, and SSQ emblems never spawn at boot.
pub fn load_dynamic_world_extra_spawns(
    data_dir: &Path,
) -> Result<Vec<NpcSpawnArea>, DataLoadError> {
    let p = data_dir
        .join("Npcs")
        .join("Spawns")
        .join("c4_world_town_siege_extras.json");
    if !p.exists() {
        return Err(DataLoadError::Io {
            path: p,
            message: "required world/town/siege extras spawn catalog is missing".to_string(),
        });
    }
    let val = read_json_file(&p)?;
    let Some(arr) = val.as_array() else {
        return Err(DataLoadError::InvalidSchema {
            path: p,
            message: "expected top-level JSON array of spawn areas".to_string(),
        });
    };
    let dynamic_only: Vec<JsonValue> = arr
        .iter()
        .filter(|a| a.get("dynamic").and_then(JsonValue::as_bool) == Some(true))
        .cloned()
        .collect();
    let mut out = Vec::with_capacity(dynamic_only.len());
    parse_spawn_areas(&dynamic_only, &mut out);
    if out.is_empty() || out.iter().any(|a| a.spawns.is_empty()) {
        return Err(DataLoadError::InvalidSchema {
            path: p,
            message: format!(
                "expected non-empty dynamic extra spawn areas, found {}",
                out.len()
            ),
        });
    }
    Ok(out)
}

/// Loads `selfId -> spawnTrigger` mappings for dynamic extra spawn blueprints.
pub fn load_dynamic_world_extra_triggers(
    data_dir: &Path,
) -> Result<HashMap<String, String>, DataLoadError> {
    let p = data_dir
        .join("Npcs")
        .join("Spawns")
        .join("c4_world_town_siege_extras.json");
    if !p.exists() {
        return Ok(HashMap::new());
    }
    let val = read_json_file(&p)?;
    let Some(arr) = val.as_array() else {
        return Err(DataLoadError::InvalidSchema {
            path: p,
            message: "expected top-level JSON array of spawn areas".to_string(),
        });
    };
    let mut out = HashMap::new();
    for area in arr {
        if area.get("dynamic").and_then(JsonValue::as_bool) != Some(true) {
            continue;
        }
        let Some(id) = area.get("selfId").and_then(JsonValue::as_str) else {
            continue;
        };
        let trigger = area
            .get("spawnTrigger")
            .and_then(JsonValue::as_str)
            .unwrap_or("on_demand")
            .trim()
            .to_string();
        out.insert(id.to_string(), trigger);
    }
    Ok(out)
}

fn collect_html_dir(
    root_real: &Path,
    dir: &Path,
    prefix: &str,
    out: &mut HashMap<String, String>,
) -> Result<(), DataLoadError> {
    let entries = fs::read_dir(dir).map_err(|err| DataLoadError::Io {
        path: dir.to_path_buf(),
        message: err.to_string(),
    })?;
    for entry_res in entries {
        let entry = entry_res.map_err(|err| DataLoadError::Io {
            path: dir.to_path_buf(),
            message: err.to_string(),
        })?;
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let Ok(real_path) = fs::canonicalize(&path) else {
            continue;
        };
        if !real_path.starts_with(root_real) {
            continue;
        }
        if real_path.is_dir() {
            let next_prefix = if prefix.is_empty() {
                name.to_string()
            } else {
                format!("{prefix}/{name}")
            };
            collect_html_dir(root_real, &real_path, &next_prefix, out)?;
        } else if real_path.is_file() {
            if let Some(stem) = name.strip_suffix(".html") {
                let key = if prefix.is_empty() {
                    stem.to_string()
                } else {
                    format!("{prefix}/{stem}")
                };
                let contents = fs::read_to_string(&real_path).map_err(|err| DataLoadError::Io {
                    path: real_path,
                    message: err.to_string(),
                })?;
                // Normalize Windows CRLF checkouts so NpcHtml UTF-16LE wire packets match LF golden fixtures.
                let normalized = if contents.contains("\r\n") {
                    contents.replace("\r\n", "\n")
                } else {
                    contents
                };
                out.insert(key, normalized);
            }
        }
    }
    Ok(())
}

fn load_html_pages(data_dir: &Path) -> Result<HashMap<String, String>, DataLoadError> {
    let html_dir = data_dir.join("Html");
    let mut out = HashMap::new();
    if !html_dir.exists() {
        return Ok(out);
    }
    let root_real = fs::canonicalize(&html_dir).map_err(|err| DataLoadError::Io {
        path: html_dir.clone(),
        message: err.to_string(),
    })?;
    collect_html_dir(&root_real, &root_real, "", &mut out)?;
    Ok(out)
}

fn compute_fingerprint(
    items_len: usize,
    templates_len: usize,
    vitals_len: usize,
    exp_len: usize,
    spawns_len: usize,
) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for val in [items_len, templates_len, vitals_len, exp_len, spawns_len] {
        hash ^= val as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_html_pages_normalizes_crlf_to_lf() {
        struct TempDirGuard(std::path::PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let guard = TempDirGuard(std::env::temp_dir().join(format!(
            "l2-html-crlf-{}-{unique}",
            std::process::id()
        )));
        let html_dir = guard.0.join("Html");
        fs::create_dir_all(&html_dir).expect("create temp Html dir");
        fs::write(html_dir.join("crlf.html"), b"<html>\r\n<body>Hello\r\n</body>\r\n</html>")
            .expect("write crlf fixture");
        fs::write(html_dir.join("lf.html"), b"<html>\n<body>World\n</body>\n</html>")
            .expect("write lf fixture");

        let pages = load_html_pages(&guard.0).expect("load_html_pages");

        assert_eq!(
            pages.get("crlf").map(String::as_str),
            Some("<html>\n<body>Hello\n</body>\n</html>")
        );
        assert_eq!(
            pages.get("lf").map(String::as_str),
            Some("<html>\n<body>World\n</body>\n</html>")
        );
    }

    #[test]
    fn loads_real_worktree_data_directory() {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir");

        assert!(world.static_world.items_len() > 1000);
        assert!(world.static_world.class_templates_len() >= 50);
        assert!(world.static_world.class_vitals_len() >= 50);
        assert!(world.static_world.experience().max_level() >= 78);

        // Verify starter spawns and starter items for Human Fighter (0) and Dwarven Fighter (53)
        assert!(!world.class_spawns.get(&0).map(Vec::is_empty).unwrap_or(true));
        assert!(!world.class_spawns.get(&53).map(Vec::is_empty).unwrap_or(true));
        assert!(!world.starter_items_for_class(0).is_empty());
        assert!(!world.starter_items_for_class(53).is_empty());

        let spawn_hf = world.default_spawn_for_class(0);
        assert_eq!(spawn_hf.loc_z, -3104);
        let spawn_df = world.default_spawn_for_class(53);
        assert_eq!(spawn_df.loc_z, -400);

        // Verify Adena and Squire's Sword wire & template metadata
        let adena_wire = world.item_wire.get(&ADENA_ITEM_ID).expect("Adena wire meta");
        assert!(adena_wire.stackable);
        assert_eq!(adena_wire.class1, 4);
        assert_eq!(adena_wire.class2, 4);

        let sword = world.static_world.get_item(2369).expect("Squire's Sword");
        assert_eq!(sword.p_atk, 6.0);
        assert_eq!(sword.slot, 7);

        // Verify NPC templates & spawns (incl. Talking Island Gremlin 5198 with territory bounds)
        assert!(world.npc_templates.len() > 3000);
        assert!(world.npc_spawns.len() > 2000);
        assert!(world.html_pages.contains_key("7001"));
        assert!(world.html_pages.contains_key("noquest"));
        assert!(world.html_pages.contains_key("Admin/main"));
        let gremlin = world.npc_templates.get(&5198).expect("Gremlin template");
        assert_eq!(gremlin.name, "Gremlin");
        assert!(gremlin.is_attackable());
        assert_eq!(gremlin.max_hp, 62.0);
        // Strong Type 4302 only (no maxHpMul) leaves Gremlin rewards unscaled.
        assert_eq!(gremlin.strong_type_max_hp_mul, 1.0);
        // Permanent Strong Type 4303 (`maxHpMul` 2.0) is loaded from
        // data/Npcs/Skills/*.json for hot kill EXP/SP scaling.
        assert_eq!(
            world.npc_templates.get(&794).expect("Blade Stakato template").strong_type_max_hp_mul,
            2.0,
            "Blade Stakato 794 Strong Type 4303 must resolve maxHpMul 2.0"
        );
        assert_eq!(
            world.npc_templates.get(&798).expect("Water Giant template").strong_type_max_hp_mul,
            2.0,
            "Water Giant 798 Strong Type 4303 must resolve maxHpMul 2.0"
        );
        // Quest NPC Strong Type rows live in data/Pets/c4-quest-npcs.json
        // (`skills` array), not under data/Npcs/Skills.
        for (npc_id, name) in [
            (919_u32, "Maille Lizardman"),
            (920, "Maille Lizardman Scout"),
            (921, "Maille Lizardman Guard"),
            (5189, "Soul of Tree Guardian"),
        ] {
            let template = world
                .npc_templates
                .get(&npc_id)
                .unwrap_or_else(|| panic!("{name} {npc_id} template"));
            assert_eq!(
                template.strong_type_max_hp_mul, 0.5,
                "{name} {npc_id} quest Strong Type 4311 must resolve maxHpMul 0.5"
            );
        }
        // Strong Type combat max HP: pre-cutover Npc.fetchMaxHp is
        // max(1, Math.round(base * maxHpMul + 0)); C4 NPC data has no permanent
        // maxHpAdd. 784 is a half-point tie (1279 * 0.5 = 639.5 -> 640).
        for (npc_id, expected_max_hp) in [
            (794_u32, 3186.0_f64),
            (798, 3740.0),
            (5165, 27486.0),
            (5166, 27486.0),
            (5167, 27486.0),
            (784, 640.0),
            (783, 610.0),
            (919, 271.0),
            (920, 306.0),
            (921, 344.0),
            (5189, 1123.0),
            (5198, 62.0),
        ] {
            let template = world
                .npc_templates
                .get(&npc_id)
                .unwrap_or_else(|| panic!("NPC {npc_id} template"));
            assert_eq!(
                template.effective_max_hp(),
                expected_max_hp,
                "NPC {npc_id} Strong Type effective max HP"
            );
        }
        // 953 loaded templates carry a Strong Type maxHpMul: 949 from
        // data/Npcs/Skills (including NPC 860 in c4_missing_active_npcs.json
        // and 99 unspawned templates in c4_unspawned_npcs.json)
        // and 4 quest NPCs from data/Pets/c4-quest-npcs.json.
        let strong: Vec<_> = world
            .npc_templates
            .values()
            .filter(|template| template.strong_type_max_hp_mul != 1.0)
            .collect();
        assert_eq!(strong.len(), 953, "expected 953 Strong Type NPC templates");
        for (mul, expected) in [
            (0.5_f64, 107_usize),
            (2.0, 268),
            (3.0, 119),
            (4.0, 189),
            (5.0, 57),
            (6.0, 178),
            (9.0, 35),
        ] {
            assert_eq!(
                strong
                    .iter()
                    .filter(|template| template.strong_type_max_hp_mul == mul)
                    .count(),
                expected,
                "Strong Type {mul}x template count"
            );
        }
        // Formula boundaries: round-half-up, min-1 clamp and invalid-mul fallback.
        let mut synthetic = world
            .npc_templates
            .get(&5198)
            .expect("Gremlin template")
            .as_ref()
            .clone();
        synthetic.max_hp = 1.0;
        synthetic.strong_type_max_hp_mul = 0.2;
        assert_eq!(synthetic.effective_max_hp(), 1.0, "tiny base clamps to 1");
        synthetic.max_hp = 3.0;
        synthetic.strong_type_max_hp_mul = 0.5;
        assert_eq!(synthetic.effective_max_hp(), 2.0, "1.5 rounds half up to 2");
        synthetic.max_hp = 1277.0;
        assert_eq!(synthetic.effective_max_hp(), 639.0, "638.5 rounds half up to 639");
        synthetic.max_hp = 2.0;
        assert_eq!(synthetic.effective_max_hp(), 1.0, "2 * 0.5 = 1");
        synthetic.max_hp = 100.0;
        synthetic.strong_type_max_hp_mul = 0.0;
        assert_eq!(synthetic.effective_max_hp(), 100.0, "non-positive mul falls back to 1");
        synthetic.strong_type_max_hp_mul = f64::NAN;
        assert_eq!(synthetic.effective_max_hp(), 100.0, "NaN mul falls back to 1");
        synthetic.strong_type_max_hp_mul = f64::INFINITY;
        assert_eq!(synthetic.effective_max_hp(), 100.0, "infinite mul falls back to 1");
        synthetic.strong_type_max_hp_mul = f64::NEG_INFINITY;
        assert_eq!(synthetic.effective_max_hp(), 100.0, "negative infinite mul falls back to 1");
        let gremlin_area = world
            .npc_spawns
            .iter()
            .find(|a| a.self_id == "mobius:Others/Gremlins#gludio32_qm1725_00")
            .expect("Gremlin spawn area");
        assert_eq!(gremlin_area.bounds.len(), 4);
        assert_eq!(gremlin_area.spawns[0].total, 10);

        // Verify the NPC reward catalog is loaded in DataCache.npcRewards order:
        // quest-NPC rewards, rewards.json (minus 135), all 52 per-zone files, and
        // the GrandBosses.epicDrops overlay. The catalog has 3808 unique NPC rows
        // (+3 Grand Bosses: Baium 12372, Zaken 12374, Valakas 12899;
        // +293 c4_missing_active_npcs.json incl. NPC 860; +137 c4_unspawned_npcs.json).
        assert_eq!(world.static_world.reward_rows_len(), 3808);
        assert_eq!(world.static_world.rewards_len(), 3808);
        let gremlin_reward = world.static_world.get_reward(5198).expect("Gremlin reward");
        assert_eq!(gremlin_reward.rewards.len(), 1);
        let gremlin_adena = &gremlin_reward.rewards[0];
        assert!(gremlin_adena.has_adena);
        assert!((gremlin_adena.overall - 100.0).abs() < 1e-9);
        assert!(gremlin_adena
            .items
            .iter()
            .any(|i| i.item_id == 57 && i.min == 7 && i.max == 13 && i.chance == 100.0));
        // The Talking Island Gremlin 5198 row comes from c4_mobius_monsters (7-13 Adena).
        let wolf_reward = world.static_world.get_reward(120).expect("Wolf reward");
        let wolf_adena = wolf_reward
            .rewards
            .iter()
            .find(|g| g.has_adena)
            .expect("Wolf Adena group");
        assert!((wolf_adena.overall - 70.0).abs() < 1e-9);
        assert!(wolf_adena
            .items
            .iter()
            .any(|i| i.item_id == 57 && i.min == 19 && i.max == 29 && i.chance == 100.0));
        // Quest-NPC reward rows are loaded: Maille 919's spoils include item 5220.
        let maille = world.static_world.get_reward(919).expect("Q-NPC reward");
        assert!(maille
            .spoils
            .iter()
            .any(|g| g.items.iter().any(|i| i.item_id == 5220)));
        // GrandBosses.epicDrops overlay: Queen Ant 12001 gains epic item 6660 at 30%,
        // replacing any pre-existing group for that item.
        let queen_ant = world.static_world.get_reward(12001).expect("Queen Ant reward");
        assert_eq!(
            queen_ant
                .rewards
                .iter()
                .filter(|g| g.items.iter().any(|i| i.item_id == 6660))
                .count(),
            1,
            "epic item must appear in exactly one reward group"
        );
        let epic = queen_ant.rewards.iter().find(|g| g.epic).expect("epic drop group");
        assert!((epic.overall - 30.0).abs() < 1e-9);
        assert!(epic
            .items
            .iter()
            .any(|i| i.item_id == 6660 && i.min == 1 && i.max == 1 && i.chance == 100.0));
        // GrandBosses.items are appended to the item catalogs: the epic jewelry must
        // resolve as wearable, non-stackable items rather than fallback 'item 6660'.
        let ring = world.static_world.get_item(6660).expect("Ring of Queen Ant");
        assert_eq!(ring.slot, 4);
        assert_eq!(ring.m_def, 48.0);
        assert_eq!(ring.max_mp, 21.0);
        let ring_wire = world.item_wire.get(&6660).expect("Ring of Queen Ant wire");
        assert_eq!(ring_wire.name, "Ring of Queen Ant");
        assert_eq!(ring_wire.slot, 4);
        assert!(!ring_wire.stackable);
        assert_eq!(ring_wire.mass, 150.0);
        let ring_meta = world
            .static_world
            .get_item_meta(6660)
            .expect("Ring of Queen Ant item meta");
        assert_eq!(ring_meta.kind, "Armor.Jewel");
        for (id, name, slot) in [
            (6661, "Earring of Orfen", 1),
            (6662, "Ring of Core", 4),
        ] {
            let wire = world.item_wire.get(&id).unwrap_or_else(|| panic!("{name} wire"));
            assert_eq!(wire.name, name);
            assert_eq!(wire.slot, slot);
            assert!(!wire.stackable);
            assert!(world.static_world.get_item(id).is_some(), "{name} template");
        }

        // Verify CON/MEN-scaled vitals at level 1 for Human Fighter (base HP=80, CON=43 -> 1.58x)
        let (hp, mp, cp) = world.vitals_for(0, 1);
        assert!((hp - 80.0 * 1.58).abs() < 1e-6);
        assert!((mp - 30.0 * 1.28).abs() < 1e-6);
        assert!((cp - 32.0 * 1.58).abs() < 1e-6);

        // Verify starting class validation
        assert!(LoadedWorldData::is_starting_class(0, 0));
        assert!(LoadedWorldData::is_starting_class(10, 0));
        assert!(LoadedWorldData::is_starting_class(18, 1));
        assert!(LoadedWorldData::is_starting_class(25, 1));
        assert!(LoadedWorldData::is_starting_class(31, 2));
        assert!(LoadedWorldData::is_starting_class(38, 2));
        assert!(LoadedWorldData::is_starting_class(44, 3));
        assert!(LoadedWorldData::is_starting_class(49, 3));
        assert!(LoadedWorldData::is_starting_class(53, 4));
        assert!(!LoadedWorldData::is_starting_class(1, 0));
        assert!(!LoadedWorldData::is_starting_class(0, 1));

        // Verify skill trees, skill definitions, shortcuts, and template vitals
        assert_eq!(world.template_vitals_for(0), (80.0, 30.0));
        assert_eq!(world.template_vitals_for(10), (101.0, 40.0));
        assert_eq!(world.template_vitals_for(53), (80.0, 30.0));
        assert_eq!(
            world
                .base_skills_for_class(0)
                .iter()
                .map(|s| (s.self_id, s.level, s.passive))
                .collect::<Vec<_>>(),
            vec![(194, 1, true), (1322, 1, false)]
        );
        assert_eq!(world.base_skills_for_class(10).len(), 7);
        assert_eq!(world.starter_shortcuts_for_class(0).len(), 3);
        assert_eq!(world.starter_shortcuts_for_class(10).len(), 5);
        assert_eq!(world.skill_def(1320).and_then(|d| d.resolve_level(3)), Some(3));
        assert_eq!(world.skill_def(1322).map(|d| d.passive), Some(false));
        let ws = world.skill_def(1177).expect("Wind Strike skill_def");
        assert!(ws.spell);
        assert_eq!(ws.distance, 600);
        assert_eq!(ws.hit_time, 4000);
        assert_eq!(ws.reuse, 6000);
        let ws_lv1 = ws.resolve_level_def(1).expect("Wind Strike lv1");
        assert_eq!(ws_lv1.power, 12.0);
        assert_eq!(ws_lv1.mp, 9.0);

        let arrow_rec = world.recipe_by_id(1).expect("Wooden Arrow recipe");
        assert_eq!(arrow_rec.recipe_type, "dwarven");
        assert_eq!(arrow_rec.recipe_item_id, 1666);
        assert_eq!(arrow_rec.product_id, 17);
        assert_eq!(arrow_rec.product_count, 500);
        assert_eq!(world.recipe_by_item_id(1666).map(|r| r.recipe_id), Some(1));
    }

    #[test]
    fn loads_grand_boss_overlay_templates_and_replaces_placeholders() {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir");
        // 3,750 base data ids + 32 synthetic gatekeepers (4 late-town + 28
        // ziggurat) + 26 Seven Signs priests/guides + 4 newly added Mammon/dungeon
        // NPCs (8111, 8112, 8113, 8126; 8092 already in base data; 8112 and Festival
        // monster templates 12622..=12671 now load from c4_missing_active_npcs.json
        // before load_seven_signs_npcs runs) + 60 Festival
        // monster templates + 6 synthetic Manor Managers (7996..=8000, 8058; 8402
        // is already in c4_goddard_rune.json) = 3,878. The overlay replaces
        // 12 existing placeholder rows, so the count is unchanged (no duplicate
        // ids appended).
        // + 2 service NPCs (90001, 90002; 8126 now backed by c4_service_npcs.json) = 3,880.
        // + 9 C4 600-series quest NPCs (8388, 8517, 8518, 8519, 8521, 8522, 8539, 8540, 8683) = 3,889.
        // + 7 synthetic Wyvern Managers (8162..=8167, 8446) = 3,896.
        // + 24 net new C4 quest NPCs in c4_quest_content.json (8256 replaces synthetic entry) = 3,920.
        // + 3 Grand Bosses (12372, 12374, 12899) + 8 Innadril/Goddard castle NPCs (12600, 12601, 12606, 12613, 12790, 12791, 12792, 12824) = 3,931.
        // + 2 Seven Signs Gnosis herald NPCs (8093 Preacher of Doom, 8094 Orator of Revelations) = 3,933.
        // + 600 enchanted summon templates (13253..=13852) in summons.json = 4,533.
        // + 1,048 active C4 NPC templates in c4_missing_active_npcs.json = 5,581.
        // + 8 fishing monster templates (13245..=13252) = 5,589.
        // + 33 templates in c4_missing_active_npcs.json (860 Seal Angel + 32 Innadril/Goddard
        //   castle lord/guard/doorman templates) = 5,622.
        // + 711 unspawned/legacy/dynamic C4 templates in c4_unspawned_templates.json = 6,333.
        assert_eq!(world.npc_templates.len(), 6333);
        // Added quest NPCs must carry collision.size (not silently fall back to 16.0).
        for &(id, expected_size) in &[
            (8147_u32, 19.7_f64),
            (8256, 23.0),
            (8371, 29.0),
            (8378, 41.0),
            (8453, 21.0),
            (8508, 45.5),
            (8516, 45.0),
            (8520, 20.5),
            (8661, 46.5),
            (8665, 19.0),
            (8706, 16.0),
        ] {
            let tpl = world
                .npc_templates
                .get(&id)
                .unwrap_or_else(|| panic!("missing quest NPC template {id}"));
            assert_eq!(tpl.size, expected_size, "collision.size mismatch for NPC {id}");
        }

        let overlay = read_json_file(&data_dir.join("RaidBoss").join("c4_grand_bosses.json"))
            .expect("read grand boss overlay");
        let rows = overlay
            .get("npcs")
            .and_then(JsonValue::as_array)
            .expect("overlay npcs array");
        assert_eq!(rows.len(), 12, "overlay must carry 12 NPC rows");

        // Explicit pins from issue 328 / D7-G2: placeholder rows are replaced.
        let queen = world.npc_templates.get(&12001).expect("Queen Ant 12001");
        assert_eq!(queen.kind, "Boss");
        assert_eq!(queen.name, "Queen Ant");
        assert_eq!(queen.level, 40);
        assert!(!queen.hostile);
        assert!(queen.raid_boss, "Queen Ant 12001 must carry template.raidBoss");
        assert_eq!(queen.max_hp, 229898.0);
        assert_eq!(queen.max_mp, 667.0);
        assert_eq!(queen.rev_hp, 495.04);
        assert_eq!(queen.rev_mp, 4.66);
        assert_eq!(queen.p_atk, 329.0);
        assert_eq!(queen.p_atk_rnd, 30.0);
        assert_eq!(queen.p_def, 1615.0);
        assert_eq!(queen.m_atk, 77.0);
        assert_eq!(queen.m_def, 655.0);
        assert_eq!(queen.accur, 4.75);
        assert_eq!(queen.atk_spd, 278);
        assert_eq!(queen.cast_spd, 1972);
        assert_eq!(queen.atk_radius, 40);
        assert_eq!(queen.walk_spd, 129);
        assert_eq!(queen.run_spd, 372);
        assert_eq!((queen.base_str, queen.base_con, queen.base_dex), (60, 57, 73));
        assert_eq!((queen.base_int, queen.base_wit, queen.base_men), (76, 70, 80));
        assert_eq!((queen.radius, queen.size), (45.0, 53.0));
        assert_eq!(queen.corpse_time_ms, 300000);
        assert_eq!((queen.exp, queen.sp), (1362.209375, 140740));
        assert_eq!(queen.strong_type_max_hp_mul, 1.0);
        assert_eq!(queen.effective_max_hp(), 229898.0);
        let queen_clan = world.npc_clans.get(&12001).expect("Queen Ant clan");
        assert_eq!(queen_clan.clan_name, "queen_ant_clan");
        assert_eq!(queen_clan.help_radius, 1000.0);

        let core = world.npc_templates.get(&12052).expect("Core 12052");
        assert_eq!(core.name, "Core");
        assert_eq!(core.level, 50);
        assert_eq!(core.kind, "Boss");
        assert!(core.raid_boss);
        assert_eq!((core.max_hp, core.p_atk, core.p_def), (162561.0, 535.0, 2226.0));
        assert_eq!((core.m_atk, core.m_def), (500.0, 904.0));
        assert_eq!((core.atk_spd, core.cast_spd), (278, 1972));
        assert_eq!((core.exp, core.sp), (816.5628, 153786));
        assert_eq!(core.strong_type_max_hp_mul, 1.0);
        assert_eq!(core.effective_max_hp(), 162561.0);
        // Lisvus stores Core's walk/run speed as 0; the existing native template
        // parser clamps non-positive speeds to 1 (documented in the audit vector).
        assert_eq!((core.walk_spd, core.run_spd), (1, 1));
        assert_eq!(world.npc_clans.get(&12052).expect("Core clan").clan_name, "curma_core_clan");

        let orfen = world.npc_templates.get(&12169).expect("Orfen 12169");
        assert_eq!(orfen.name, "Orfen");
        assert_eq!(orfen.level, 50);
        assert_eq!(orfen.kind, "Boss");
        assert!(orfen.hostile);
        assert!(orfen.raid_boss);
        assert_eq!((orfen.max_hp, orfen.p_atk, orfen.p_def), (325124.0, 553.0, 2226.0));
        assert_eq!((orfen.m_atk, orfen.m_def), (124.0, 904.0));
        assert_eq!((orfen.exp, orfen.sp), (816.5628, 153786));
        assert_eq!(orfen.strong_type_max_hp_mul, 1.0);
        assert_eq!(orfen.effective_max_hp(), 325124.0);
        assert_eq!(world.npc_clans.get(&12169).expect("Orfen clan").clan_name, "orfen_clan");

        // Overlay rows with changed template flags/names/equipment are not
        // limited to the three epic bosses.
        let guard_ant = world.npc_templates.get(&12004).expect("Guard Ant 12004");
        assert_eq!(guard_ant.name, "Guard Ant");
        assert!(guard_ant.hostile, "12004 Guard Ant is hostile in the overlay");
        assert!(!guard_ant.raid_boss);
        assert_eq!((guard_ant.max_hp, guard_ant.p_atk), (6861.0, 269.0));
        let death_knight = world.npc_templates.get(&12054).expect("Death Knight 12054");
        assert_eq!(death_knight.name, "Death Knight");
        assert_eq!(death_knight.kind, "Monster");
        assert!(death_knight.hostile);
        assert_eq!((death_knight.max_hp, death_knight.p_atk), (21830.0, 683.0));
        assert_eq!(death_knight.weapon, 75);
        assert_eq!(death_knight.strong_type_max_hp_mul, 1.0);
        let death_wraith = world.npc_templates.get(&12055).expect("Death Wraith 12055");
        assert_eq!(death_wraith.name, "Death Wraith");
        assert_eq!(death_wraith.kind, "Monster");
        assert_eq!((death_wraith.max_hp, death_wraith.p_atk), (25298.0, 812.0));
        assert_eq!(death_wraith.weapon, 1472);

        // Every overlay row must match the data file on every modeled field and
        // must have displaced its npcs.json placeholder.
        let placeholders = read_json_file(&data_dir.join("Npcs").join("npcs.json"))
            .expect("read npcs.json");
        let placeholders = placeholders.as_array().expect("npcs.json array");
        let placeholder_of = |id: u32| -> &JsonValue {
            placeholders
                .iter()
                .find(|row| row.get("selfId").and_then(JsonValue::as_u32) == Some(id))
                .unwrap_or_else(|| panic!("npcs.json placeholder for {id}"))
        };
        for raw in rows {
            let self_id = raw.get("selfId").and_then(JsonValue::as_u32).expect("selfId");
            let template = raw.get("template").expect("template");
            let base = raw.get("base").expect("base");
            let stats = raw.get("stats").expect("stats");
            let speed = raw.get("speed").expect("speed");
            let vitals = raw.get("vitals").expect("vitals");
            let collision = raw.get("collision").expect("collision");
            let equip = raw.get("equipment").expect("equipment");
            let rewards = raw.get("rewards").expect("rewards");
            let clan = raw.get("clan").expect("clan");
            let loaded = world
                .npc_templates
                .get(&self_id)
                .unwrap_or_else(|| panic!("loaded overlay template {self_id}"));
            assert_eq!(loaded.kind, template.get("kind").and_then(JsonValue::as_str).unwrap());
            assert_eq!(loaded.name, template.get("name").and_then(JsonValue::as_str).unwrap());
            assert_eq!(loaded.title, template.get("title").and_then(JsonValue::as_str).unwrap());
            assert_eq!(loaded.level, template.get("level").and_then(JsonValue::as_i64).unwrap_or(1) as i32);
            assert_eq!(loaded.hostile, template.get("hostile").and_then(JsonValue::as_bool).unwrap_or(false));
            assert_eq!(loaded.raid_boss, template.get("raidBoss").and_then(JsonValue::as_bool).unwrap_or(false));
            assert_eq!(loaded.base_str, base.get("str").and_then(JsonValue::as_i64).unwrap_or(40) as i32);
            assert_eq!(loaded.base_dex, base.get("dex").and_then(JsonValue::as_i64).unwrap_or(30) as i32);
            assert_eq!(loaded.base_con, base.get("con").and_then(JsonValue::as_i64).unwrap_or(43) as i32);
            assert_eq!(loaded.base_int, base.get("int").and_then(JsonValue::as_i64).unwrap_or(21) as i32);
            assert_eq!(loaded.base_wit, base.get("wit").and_then(JsonValue::as_i64).unwrap_or(20) as i32);
            assert_eq!(loaded.base_men, base.get("men").and_then(JsonValue::as_i64).unwrap_or(10) as i32);
            assert_eq!(loaded.p_atk, get_f64_or(stats, "pAtk", 4.0));
            assert_eq!(loaded.p_atk_rnd, get_f64_or(stats, "pAtkRnd", 10.0));
            assert_eq!(loaded.p_def, get_f64_or(stats, "pDef", 40.0));
            assert_eq!(loaded.m_atk, get_f64_or(stats, "mAtk", 3.0));
            assert_eq!(loaded.m_def, get_f64_or(stats, "mDef", 30.0));
            assert_eq!(loaded.accur, get_f64_or(stats, "accur", 0.0));
            assert_eq!(loaded.atk_spd, stats.get("atkSpd").and_then(JsonValue::as_i64).unwrap_or(253) as i32);
            assert_eq!(loaded.cast_spd, stats.get("castSpd").and_then(JsonValue::as_i64).unwrap_or(333) as i32);
            assert_eq!(loaded.atk_radius, stats.get("atkRadius").and_then(JsonValue::as_i64).unwrap_or(40) as i32);
            assert_eq!(loaded.walk_spd, speed.get("walk").and_then(JsonValue::as_i64).unwrap_or(20).max(1) as i32);
            assert_eq!(loaded.run_spd, speed.get("run").and_then(JsonValue::as_i64).unwrap_or(50).max(1) as i32);
            assert_eq!(loaded.max_hp, get_f64_or(vitals, "maxHp", 50.0));
            assert_eq!(loaded.max_mp, get_f64_or(vitals, "maxMp", 30.0));
            assert_eq!(loaded.rev_hp, get_f64_or(vitals, "revHp", 2.0));
            assert_eq!(loaded.rev_mp, get_f64_or(vitals, "revMp", 0.9));
            assert_eq!(
                loaded.corpse_time_ms,
                vitals.get("corpseTime").and_then(JsonValue::as_i64).unwrap_or(7000).max(0) as u64
            );
            assert_eq!(loaded.radius, get_f64_or(collision, "radius", 8.0));
            assert_eq!(loaded.size, get_f64_or(collision, "size", 16.0));
            assert_eq!(loaded.weapon, equip.get("weapon").and_then(JsonValue::as_i64).unwrap_or(0) as i32);
            assert_eq!(loaded.shield, equip.get("shield").and_then(JsonValue::as_i64).unwrap_or(0) as i32);
            assert_eq!(loaded.armor, equip.get("armor").and_then(JsonValue::as_i64).unwrap_or(0) as i32);
            assert_eq!(loaded.reuse_time, equip.get("reuseTime").and_then(JsonValue::as_i64).unwrap_or(0) as i32);
            assert_eq!(loaded.exp, get_f64_or(rewards, "exp", 0.0));
            assert_eq!(loaded.sp, rewards.get("sp").and_then(JsonValue::as_i64).unwrap_or(0));
            // No permanent Strong Type binding covers these ids, so the overlay
            // base max HP must not be scaled a second time.
            assert_eq!(loaded.strong_type_max_hp_mul, 1.0, "{self_id} Strong Type must stay 1.0");
            assert_eq!(loaded.effective_max_hp(), loaded.max_hp, "{self_id} effective HP");
            let overlay_clan = world.npc_clans.get(&self_id).expect("overlay clan meta");
            assert_eq!(overlay_clan.clan_name, clan.get("clanName").and_then(JsonValue::as_str).unwrap());
            assert_eq!(overlay_clan.help_radius, get_f64_or(clan, "helpRadius", 0.0));
            // The overlay wins over the npcs.json placeholder row for every id.
            let placeholder = placeholder_of(self_id);
            let placeholder_hp = placeholder
                .get("vitals")
                .and_then(|v| v.get("maxHp"))
                .and_then(JsonValue::as_f64)
                .unwrap();
            let placeholder_patk = placeholder
                .get("stats")
                .and_then(|s| s.get("pAtk"))
                .and_then(JsonValue::as_f64)
                .unwrap();
            assert_ne!(loaded.max_hp, placeholder_hp, "{self_id} placeholder maxHp must be displaced");
            assert_ne!(loaded.p_atk, placeholder_patk, "{self_id} placeholder pAtk must be displaced");
        }
    }

    #[test]
    fn npc_template_integral_float_fields_parse_and_fractional_values_fall_back() {
        // `JsonValue::Number` is always f64; `as_i64` accepts only finite integral
        // values. The Grand Boss overlay encodes integer fields as `60.0`/`278.0`
        // and must parse exactly, while non-integral values are rejected rather
        // than truncated and fall back to the existing field defaults.
        let integral = parse_json(
            r#"{
                "selfId": 999001,
                "template": {"name": "Integral", "level": 40.0, "hostile": false, "raidBoss": true},
                "base": {"str": 60.0, "con": 57.0, "dex": 73.0, "int": 76.0, "wit": 70.0, "men": 80.0},
                "stats": {"atkSpd": 278.0, "castSpd": 1972.0, "atkRadius": 40.0},
                "speed": {"walk": 129.0, "run": 372.0},
                "vitals": {"corpseTime": 300000.0},
                "equipment": {"weapon": 75.0, "shield": 0.0, "armor": 0.0, "reuseTime": 0.0},
                "rewards": {"exp": 1362.209375, "sp": 140740.0}
            }"#,
        )
        .expect("valid integral-float NPC JSON");
        let tmpl = parse_npc_template(&integral).expect("integral floats parse");
        assert_eq!(tmpl.level, 40);
        assert_eq!((tmpl.base_str, tmpl.base_con, tmpl.base_dex), (60, 57, 73));
        assert_eq!((tmpl.base_int, tmpl.base_wit, tmpl.base_men), (76, 70, 80));
        assert_eq!((tmpl.atk_spd, tmpl.cast_spd, tmpl.atk_radius), (278, 1972, 40));
        assert_eq!((tmpl.walk_spd, tmpl.run_spd), (129, 372));
        assert_eq!(tmpl.corpse_time_ms, 300000);
        assert_eq!((tmpl.weapon, tmpl.shield, tmpl.armor, tmpl.reuse_time), (75, 0, 0, 0));
        assert_eq!((tmpl.exp, tmpl.sp), (1362.209375, 140740));
        assert!(tmpl.raid_boss);
        // Positive control for the existing `as_i64` coercion.
        assert_eq!(JsonValue::Number(278.0).as_i64(), Some(278));
        assert_eq!(JsonValue::Number(278.5).as_i64(), None);

        let fractional = parse_json(
            r#"{
                "selfId": 999002,
                "template": {"name": "Fractional", "level": 29.5},
                "base": {"str": 61.5},
                "stats": {"atkSpd": 282.5, "castSpd": 257.5, "atkRadius": 41.5},
                "speed": {"walk": 44.5, "run": 66.5},
                "vitals": {"corpseTime": 7000.5},
                "equipment": {"weapon": 75.5},
                "rewards": {"sp": 1.5}
            }"#,
        )
        .expect("valid fractional NPC JSON");
        let tmpl = parse_npc_template(&fractional).expect("fractional fields fall back");
        assert_eq!(tmpl.level, 1, "fractional level falls back to 1");
        assert_eq!(tmpl.base_str, 40, "fractional base stat falls back to 40");
        assert_eq!((tmpl.atk_spd, tmpl.cast_spd, tmpl.atk_radius), (253, 333, 40));
        assert_eq!((tmpl.walk_spd, tmpl.run_spd), (20, 50));
        assert_eq!(tmpl.corpse_time_ms, 7000);
        assert_eq!((tmpl.weapon, tmpl.shield, tmpl.armor, tmpl.reuse_time), (0, 0, 0, 0));
        assert_eq!(tmpl.sp, 0, "fractional SP falls back to 0");
        assert_eq!(tmpl.exp, 0.0);
    }

    #[test]
    fn minimal_builtin_provides_valid_c4_defaults() {
        let world = LoadedWorldData::minimal_builtin();
        assert_eq!(world.static_world.class_templates_len(), 9);
        assert_eq!(world.static_world.class_vitals_len(), 9);
        assert!(world.static_world.experience().max_level() >= 78);

        for cid in [0u32, 10, 18, 25, 31, 38, 44, 49, 53] {
            assert!(world.static_world.get_class_template(cid).is_some());
            assert!(world.class_motion.contains_key(&cid));
            assert!(!world.starter_items_for_class(cid).is_empty());
            let (hp, mp, cp) = world.vitals_for(cid, 1);
            assert!(hp > 50.0);
            assert!(mp > 20.0);
            assert!(cp > 10.0);
        }

        for item_id in [10u32, 1146, 1147, 2369, 6, 425, 461, 2368, 2370, 1835, 2509, ADENA_ITEM_ID] {
            assert!(world.static_world.get_item(item_id).is_some());
            assert!(world.item_wire.contains_key(&item_id));
        }
        assert_eq!(world.base_skills_for_class(0).len(), 2);
        assert_eq!(world.base_skills_for_class(10).len(), 7);
        assert_eq!(world.starter_shortcuts_for_class(0).len(), 3);
        assert!(world.skill_def(1320).is_some());
    }

    #[test]
    fn class_motion_collision_matches_c4_table_for_loaded_and_builtin() {
        const BASE_COLLISIONS: &[(u32, (f64, f64), (f64, f64))] = &[
            (0, (9.0, 23.0), (8.0, 23.5)),   // Human Fighter
            (10, (7.5, 22.8), (6.5, 22.5)),  // Human Mystic
            (18, (7.5, 24.0), (7.5, 23.0)),  // Elven Fighter
            (25, (7.5, 24.0), (7.5, 23.0)),  // Elven Mystic
            (31, (7.5, 24.0), (7.0, 23.5)),  // Dark Elven Fighter
            (38, (7.5, 24.0), (7.0, 23.5)),  // Dark Elven Mystic
            (44, (11.0, 28.0), (7.0, 27.0)), // Orc Fighter
            (49, (7.0, 27.5), (8.0, 25.5)),  // Orc Mystic
            (53, (9.0, 18.0), (5.0, 19.0)),  // Dwarven Fighter
        ];

        let templates_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../data/Templates/templates.json");
        let (_templates, loaded) = load_templates(&templates_path).expect("load templates.json");
        let builtin = LoadedWorldData::minimal_builtin();

        for &(base_id, male, female) in BASE_COLLISIONS {
            assert_ne!(male, female, "base class {base_id} male and female must differ");
            for (label, map) in [("templates.json", &loaded), ("minimal_builtin", &builtin.class_motion)] {
                let meta = map
                    .get(&base_id)
                    .unwrap_or_else(|| panic!("{label} missing base class {base_id}"));
                assert_eq!(meta.radius, male.0, "{label} class {base_id} male radius");
                assert_eq!(meta.size, male.1, "{label} class {base_id} male size");
                assert_eq!(meta.female_radius, female.0, "{label} class {base_id} female radius");
                assert_eq!(meta.female_size, female.1, "{label} class {base_id} female size");
                assert_eq!(meta.collision_for_sex(0), male, "{label} class {base_id} sex=0");
                assert_eq!(meta.collision_for_sex(1), female, "{label} class {base_id} sex=1");
                assert_eq!(meta.collision_for_sex(2), male, "{label} class {base_id} sex=2 fallback");
                assert_eq!(meta.collision_for_sex(-1), male, "{label} class {base_id} sex=-1 fallback");
            }
        }

        let expected_for_class = |class_id: u32| -> ((f64, f64), (f64, f64)) {
            let root = class_lineage(class_id).into_iter().next().unwrap_or(class_id);
            let &(_, male, female) = BASE_COLLISIONS
                .iter()
                .find(|&&(base_id, _, _)| base_id == root)
                .unwrap_or_else(|| panic!("class {class_id} mapped to unexpected root {root}"));
            (male, female)
        };

        // Every loaded 0..=57 class and every synthesized 3rd-class route (88..=118).
        for class_id in 0u32..=57 {
            let (male, female) = expected_for_class(class_id);
            let meta = loaded
                .get(&class_id)
                .unwrap_or_else(|| panic!("missing class {class_id}"));
            assert_eq!(meta.collision_for_sex(0), male, "class {class_id} sex=0");
            assert_eq!(meta.collision_for_sex(1), female, "class {class_id} sex=1");
        }
        for route in l2_quest_core::third_profession::ROUTES {
            let third_id = u32::try_from(route.class_id).expect("valid third class id");
            let (male, female) = expected_for_class(third_id);
            let meta = loaded
                .get(&third_id)
                .unwrap_or_else(|| panic!("missing synthesized 3rd class {third_id}"));
            assert_eq!(meta.collision_for_sex(0), male, "3rd class {third_id} ({}) sex=0", route.class_name);
            assert_eq!(meta.collision_for_sex(1), female, "3rd class {third_id} ({}) sex=1", route.class_name);
        }

        // Spot-check key promoted 2nd/3rd professions explicitly.
        assert_eq!(loaded[&16].collision_for_sex(1), (6.5, 22.5));  // Bishop
        assert_eq!(loaded[&34].collision_for_sex(1), (7.0, 23.5));  // Bladedancer
        assert_eq!(loaded[&43].collision_for_sex(1), (7.0, 23.5));  // Shillien Elder
        assert_eq!(loaded[&55].collision_for_sex(1), (5.0, 19.0));  // Bounty Hunter
        assert_eq!(loaded[&97].collision_for_sex(1), (6.5, 22.5));  // Cardinal
        assert_eq!(loaded[&107].collision_for_sex(1), (7.0, 23.5)); // Spectral Dancer
        assert_eq!(loaded[&112].collision_for_sex(1), (7.0, 23.5)); // Shillien Saint
        assert_eq!(loaded[&117].collision_for_sex(1), (5.0, 19.0)); // Fortune Seeker
        assert_eq!(loaded[&118].collision_for_sex(1), (5.0, 19.0)); // Maestro
    }

    #[test]
    fn load_templates_legacy_json_without_female_collision_falls_back_to_c4() {
        struct TempDirGuard(PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let guard = TempDirGuard(std::env::temp_dir().join(format!(
            "l2_legacy_templates_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )));
        fs::create_dir_all(&guard.0).expect("create temp dir");
        let legacy_path = guard.0.join("templates.json");
        fs::write(
            &legacy_path,
            r#"[
                {"classId": 0, "template": {"class": "Human Fighter", "race": 0, "crafter": false}, "collision": {"radius": 9, "size": 23}},
                {"classId": 31, "template": {"class": "Dark Elven Fighter", "race": 2, "crafter": false}, "collision": {"radius": 7.5, "size": 24, "femaleRadius": 6.25, "femaleSize": 21.5}},
                {"classId": 43, "template": {"class": "Shillien Elder", "race": 2, "crafter": false}, "collision": {"radius": 7.5, "size": 24}},
                {"classId": 53, "template": {"class": "Dwarven Fighter", "race": 4, "crafter": true}, "collision": {"radius": 9, "size": 18}},
                {"classId": 55, "template": {"class": "Bounty Hunter", "race": 4, "crafter": true}, "collision": {"radius": 9, "size": 18}},
                {"classId": 999, "template": {"class": "Custom Class", "race": 0, "crafter": false}, "collision": {"radius": 12, "size": 30}}
            ]"#,
        )
        .expect("write legacy templates");

        let (_templates, motion) = load_templates(&legacy_path).expect("load legacy templates");

        // Legacy entries without female fields recover authentic C4 female dimensions.
        assert_eq!(motion[&0].collision_for_sex(0), (9.0, 23.0));
        assert_eq!(motion[&0].collision_for_sex(1), (8.0, 23.5));
        assert_eq!(motion[&43].collision_for_sex(0), (7.5, 24.0));
        assert_eq!(motion[&43].collision_for_sex(1), (7.0, 23.5));
        assert_eq!(motion[&53].collision_for_sex(1), (5.0, 19.0));
        assert_eq!(motion[&55].collision_for_sex(1), (5.0, 19.0));
        // Synthesized 3rd classes inherit the fallback female dimensions from their parent.
        assert_eq!(motion[&112].collision_for_sex(1), (7.0, 23.5)); // Shillien Saint
        assert_eq!(motion[&117].collision_for_sex(1), (5.0, 19.0)); // Fortune Seeker
        // Positive control: explicit JSON female fields override the C4 fallback.
        assert_eq!(motion[&31].collision_for_sex(0), (7.5, 24.0));
        assert_eq!(motion[&31].collision_for_sex(1), (6.25, 21.5));
        // Unknown custom class falls back to its own male dimensions.
        assert_eq!(motion[&999].collision_for_sex(0), (12.0, 30.0));
        assert_eq!(motion[&999].collision_for_sex(1), (12.0, 30.0));
        assert_eq!(c4_female_collision_for_class(999), None);
    }

    #[test]
    fn strong_type_skill_rules_resolve_canonical_max_hp_muls() {
        assert_eq!(resolved_skill_max_hp_mul(4303, 1), Some(2.0));
        assert_eq!(resolved_skill_max_hp_mul(4304, 1), Some(3.0));
        assert_eq!(resolved_skill_max_hp_mul(4305, 1), Some(4.0));
        assert_eq!(resolved_skill_max_hp_mul(4306, 1), Some(5.0));
        assert_eq!(resolved_skill_max_hp_mul(4307, 1), Some(6.0));
        assert_eq!(resolved_skill_max_hp_mul(4310, 1), Some(9.0));
        assert_eq!(resolved_skill_max_hp_mul(4311, 1), Some(0.5));
        // 4302 is only the race trait (no maxHpMul); unknown ids resolve none.
        assert_eq!(resolved_skill_max_hp_mul(4302, 1), None);
        assert_eq!(resolved_skill_max_hp_mul(999_999, 1), None);
    }

    #[test]
    fn npc_strong_type_loader_dedupes_pairs_and_handles_rows_shapes() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "l2_npc_strong_type_loader_{}_{}",
            std::process::id(),
            unique
        ));
        let skills = root.join("Npcs").join("Skills");
        std::fs::create_dir_all(&skills).unwrap();
        std::fs::write(
            skills.join("a.json"),
            r#"[{"npcId":1,"skillId":4303,"level":1},{"npcId":2,"skillId":4304,"level":1}]"#,
        )
        .unwrap();
        std::fs::write(
            skills.join("b.json"),
            r#"[{"npcId":1,"skillId":4303,"level":1},{"npcId":3,"skillId":4302,"level":1},{"npcId":5,"skillId":4311,"level":1},{"npcId":6,"skillId":-1,"level":1},{"npcId":7,"skillId":4303,"level":1},{"npcId":7,"skillId":4303,"level":2}]"#,
        )
        .unwrap();
        std::fs::write(
            skills.join("c_rows.json"),
            r#"{"revision":"x","rows":[{"npcId":4,"skillId":4303,"level":1}]}"#,
        )
        .unwrap();
        std::fs::write(skills.join("active.json"), r#"[{"selfId":4001}]"#).unwrap();
        let pets = root.join("Pets");
        std::fs::create_dir_all(&pets).unwrap();
        std::fs::write(
            pets.join("c4-quest-npcs.json"),
            r#"{"revision":"x","npcs":[],"skills":[{"npcId":8,"skillId":4311,"level":1},{"npcId":8,"skillId":4311,"level":1}],"spawns":[]}"#,
        )
        .unwrap();
        let muls = load_npc_strong_type_max_hp_muls(&root).unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(
            muls.get(&1),
            Some(&2.0),
            "duplicate (npcId, skillId, level) triple must not square"
        );
        assert_eq!(muls.get(&2), Some(&3.0));
        assert_eq!(muls.get(&3), None, "4302 has no maxHpMul");
        assert_eq!(muls.get(&4), Some(&2.0), "rows objects are scanned");
        assert_eq!(muls.get(&5), Some(&0.5));
        assert_eq!(muls.get(&6), None, "invalid skill id is skipped");
        assert_eq!(
            muls.get(&7),
            Some(&4.0),
            "same skill at different levels is not collapsed by the (npcId, skillId, level) key"
        );
        assert_eq!(muls.get(&8), Some(&0.5), "Pets/c4-quest-npcs.json skills array is scanned");
    }

    #[test]
    fn loads_npc_race_undead_and_passive_damage_modifiers() {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir");
        let templates: Vec<&NpcTemplate> =
            world.npc_templates.values().map(|t| t.as_ref()).collect();
        // Data audit (verification/c4/oracle-vectors/damage-modifiers.json):
        // 2,365 loaded templates carry traits.race, 796 map to a player race
        // bonus stat, 365 are undead under NpcTraits.isUndead (348 traits.undead
        // + 17 race 'undead' only) and 960 carry bound passive vulnerability
        // stats, including grand-boss rows from c4_grand_bosses.json#skillRows.
        // Synthetic gatekeeper/Seven Signs templates add none of these.
        // + 9 C4 600-series quest NPCs carrying traits.race = 2,374.
        // + 25 C4 quest NPCs carrying traits.race = 2,399 (incl. +1 animal 8706, +2 undead 8453/8538).
        // + 3 Grand Bosses carrying traits.race (12372 construct, 12374 undead, 12899 dragon) = 2,402.
        // + 600 enchanted summon templates (13253..=13852) carrying traits.race = 3,002
        // (+150 animal, +60 construct -> +210 race bonus stat = 1,009; +90 undead = 458).
        // + 1,048 active C4 NPC templates in c4_missing_active_npcs.json carrying traits.race = 4,050
        // (+229 race bonus stat = 1,238; +586 undead = 1,044).
        // + 8 fishing monster templates (13245..=13252) carrying traits.race = 4,058
        // (+4 race bonus stat: beast/construct/plant = 1,242; +1 undead = 1,045).
        // + 50 Festival monster templates (12622..=12671) carrying traits.race = "humanoid" = 4,108
        // + 1 exit gatekeeper template (8112) carrying traits.race = "undead" = 4,109
        // + 33 templates in c4_missing_active_npcs.json (1 divine + 27 castle_guard + 5 human) = 4,142
        // (race_stat stays 1,242; undead stays 1,046).
        // + 711 templates in c4_unspawned_templates.json (697 non-empty race = 4,839;
        //   +300 race_stat = 1,542; +37 undead = 1,083).
        assert_eq!(
            templates.iter().filter(|t| !t.race.is_empty()).count(),
            4839,
            "templates with traits.race"
        );
        assert_eq!(
            templates
                .iter()
                .filter(|t| l2_hot_combat_core::race_stat(&t.race).is_some())
                .count(),
            1542,
            "templates mapping to a race bonus stat"
        );
        assert_eq!(
            templates.iter().filter(|t| t.undead).count(),
            1083,
            "undead templates under NpcTraits.isUndead"
        );
        // + 244 active C4 NPC templates with bound passive vulnerability/resistance
        // skills from data/Npcs/Skills/c4_missing_active_npcs.json (incl. NPC 860)
        // + 123 unspawned C4 NPC templates from data/Npcs/Skills/c4_unspawned_npcs.json = 1,327.
        assert_eq!(
            templates
                .iter()
                .filter(|t| t.passive_damage_modifiers != DamageModifierStats::default())
                .count(),
            1327,
            "templates with passive target/PvP damage modifiers"
        );

        let template = |self_id: u32| {
            world
                .npc_templates
                .get(&self_id)
                .unwrap_or_else(|| panic!("NPC {self_id} template"))
                .as_ref()
        };
        // Race-only undead: traits.race 'undead' without the undead flag.
        assert_eq!(template(409).name, "Soul Scavenger");
        assert_eq!(template(409).race, "undead");
        assert!(template(409).undead, "race 'undead' marks Soul Scavenger 409 undead");
        assert_eq!(template(10044).race, "undead");
        assert!(template(10044).undead, "Barion 10044 is undead by race");

        // Past Knight 956: undead flag + 4274 bluntWpnVuln 1.1 and 4275 holyVuln 1.2.
        let past_knight = template(956);
        assert_eq!(past_knight.race, "undead");
        assert!(past_knight.undead);
        assert!((past_knight.passive_damage_modifiers.blunt_wpn_vuln_mul - 1.1).abs() < 1e-12);
        assert!((past_knight.passive_damage_modifiers.holy_vuln_mul - 1.2).abs() < 1e-12);

        // Bloody Liviona 1086: construct + 4276 bowWpnVuln 1.1 + 4281 windVuln 1.15.
        let liviona = template(1086);
        assert_eq!(liviona.race, "construct");
        assert!(!liviona.undead);
        assert!((liviona.passive_damage_modifiers.bow_wpn_vuln_mul - 1.1).abs() < 1e-12);
        assert!((liviona.passive_damage_modifiers.wind_vuln_mul - 1.15).abs() < 1e-12);

        // Alligator 135: beast + 4071 lvl 3 bowWpnVuln 0.5.
        let alligator = template(135);
        assert_eq!(alligator.race, "beast");
        assert!(!alligator.undead);
        assert!((alligator.passive_damage_modifiers.bow_wpn_vuln_mul - 0.5).abs() < 1e-12);

        // Maille Lizardman Guard 921: quest-NPC binding 4071 lvl 3 (bowWpnVuln 0.5).
        let guard = template(921);
        assert_eq!(guard.race, "humanoid");
        assert!(!guard.undead);
        assert!((guard.passive_damage_modifiers.bow_wpn_vuln_mul - 0.5).abs() < 1e-12);

        // Gremlin 5198 control: fairy, no undead, no passive damage modifiers.
        let gremlin = template(5198);
        assert_eq!(gremlin.race, "fairy");
        assert!(!gremlin.undead);
        assert_eq!(gremlin.passive_damage_modifiers, DamageModifierStats::default());

        // Grand-boss bindings from c4_grand_bosses.json#skillRows: 12001 Queen
        // Ant (4021 bow 0.2 + fire 1.5), 12169 Orfen (4062 bow 0.2 + fire 2.0),
        // and 12054/12055 (4275 lvl 3 holy 1.2; both race-only undead).
        let queen_ant = template(12001);
        assert_eq!(queen_ant.race, "insect");
        assert!(!queen_ant.undead);
        assert!((queen_ant.passive_damage_modifiers.bow_wpn_vuln_mul - 0.2).abs() < 1e-12);
        assert!((queen_ant.passive_damage_modifiers.fire_vuln_mul - 1.5).abs() < 1e-12);
        let orfen = template(12169);
        assert_eq!(orfen.race, "spirit");
        assert!(!orfen.undead);
        assert!((orfen.passive_damage_modifiers.bow_wpn_vuln_mul - 0.2).abs() < 1e-12);
        assert!((orfen.passive_damage_modifiers.fire_vuln_mul - 2.0).abs() < 1e-12);
        for (self_id, name) in [(12054, "Death Knight"), (12055, "Death Wraith")] {
            let boss = template(self_id);
            assert_eq!(boss.name, name);
            assert_eq!(boss.race, "undead");
            assert!(boss.undead, "{name} {self_id} is race-only undead");
            assert!((boss.passive_damage_modifiers.holy_vuln_mul - 1.2).abs() < 1e-12);
        }
    }

    #[test]
    fn npc_passive_damage_modifiers_merge_and_dedupe_bindings() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "l2_npc_damage_mods_{}_{}",
            std::process::id(),
            unique
        ));
        let skills = root.join("Npcs").join("Skills");
        std::fs::create_dir_all(&skills).unwrap();
        // NPC 1: two different passive weaknesses; NPC 2: duplicate triple;
        // NPC 3: same stat key from two passives multiplies (0.5 * 1.1);
        // NPC 4: non-passive damage skill ignored; NPC 5: non-modifier passive;
        // NPC 6: dagger vulnerability; NPC 7: grand-boss id whose regular rows
        // are skipped and skillRows appended (4274 + 4275 lvl 3, duplicate
        // 4274 deduped; regular 4071 bow 0.5 for the same npc must be ignored).
        std::fs::write(
            skills.join("a.json"),
            r#"[
                {"npcId":1,"skillId":4274,"level":1},
                {"npcId":1,"skillId":4276,"level":1},
                {"npcId":2,"skillId":4071,"level":3},
                {"npcId":2,"skillId":4071,"level":3},
                {"npcId":3,"skillId":4071,"level":3},
                {"npcId":3,"skillId":4276,"level":1},
                {"npcId":4,"skillId":1177,"level":1},
                {"npcId":5,"skillId":4302,"level":1},
                {"npcId":6,"skillId":4273,"level":2},
                {"npcId":7,"skillId":4071,"level":3}
            ]"#,
        )
        .unwrap();
        let raidboss = root.join("RaidBoss");
        std::fs::create_dir_all(&raidboss).unwrap();
        std::fs::write(
            raidboss.join("c4_grand_bosses.json"),
            r#"{"npcs":[{"selfId":7}],"skillRows":[
                {"npcId":7,"skillId":4274,"level":1},
                {"npcId":7,"skillId":4274,"level":1},
                {"npcId":7,"skillId":4275,"level":3}
            ]}"#,
        )
        .unwrap();
        let mods = load_npc_passive_damage_modifiers(&root).unwrap();
        let _ = std::fs::remove_dir_all(&root);
        let close = |actual: f64, expected: f64, label: &str| {
            assert!(
                (actual - expected).abs() < 1e-12,
                "{label}: expected {expected}, got {actual}"
            );
        };
        let npc1 = mods.get(&1).expect("npc 1 modifiers");
        close(npc1.blunt_wpn_vuln_mul, 1.1, "npc1 blunt");
        close(npc1.bow_wpn_vuln_mul, 1.1, "npc1 bow");
        let npc2 = mods.get(&2).expect("npc 2 modifiers");
        close(npc2.bow_wpn_vuln_mul, 0.5, "npc2 duplicate triple must not square");
        let npc3 = mods.get(&3).expect("npc 3 modifiers");
        close(
            npc3.bow_wpn_vuln_mul,
            0.55,
            "npc3 same-key passive vulnerabilities multiply",
        );
        assert!(mods.get(&4).is_none(), "non-passive skill ignored");
        assert!(mods.get(&5).is_none(), "non-modifier passive ignored");
        let npc6 = mods.get(&6).expect("npc 6 modifiers");
        close(npc6.dagger_wpn_vuln_mul, 0.7, "npc6 dagger");
        let npc7 = mods.get(&7).expect("npc 7 grand-boss modifiers");
        close(npc7.blunt_wpn_vuln_mul, 1.1, "npc7 grand-boss blunt");
        close(npc7.holy_vuln_mul, 1.2, "npc7 grand-boss holy");
        close(
            npc7.bow_wpn_vuln_mul,
            1.0,
            "npc7 regular row for a grand-boss id must be skipped",
        );
    }

    #[test]
    fn load_weapon_sa_applies_hp_drain_6584_correction() {
        let root = std::env::temp_dir().join(format!(
            "l2_weapon_sa_6584_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let items = root.join("Items");
        std::fs::create_dir_all(&items).unwrap();
        std::fs::write(
            items.join("weapon_sa.json"),
            r#"{"weapons":{
                "6584":{"name":"Basalt Battlehammer - HP Drain","stats":{"pvpPhysDmg":1.05},"conditionalStats":[],"passive":null},
                "6585":{"name":"Basalt Battlehammer - Health","stats":{"maxHpMul":1.25},"conditionalStats":[],"passive":null}
            }}"#,
        )
        .unwrap();
        let sa_res = load_weapon_sa(&root);
        std::fs::write(
            items.join("weapon_sa.json"),
            r#"{"weapons":{
                "6584":{"name":"Basalt Battlehammer - HP Drain","stats":{"absorbDam":5.0},"conditionalStats":[],"passive":null}
            }}"#,
        )
        .unwrap();
        let sa_override_res = load_weapon_sa(&root);
        let _ = std::fs::remove_dir_all(&root);
        let sa = sa_res.unwrap();
        let hammer = sa.get(&6584).expect("6584 loaded");
        assert!(hammer.stats.iter().any(|(k, v)| k == "absorbDam" && (*v - 3.0).abs() < 1e-12));
        let health = sa.get(&6585).expect("6585 loaded");
        assert!(!health.stats.iter().any(|(k, _)| k == "absorbDam"));
        let sa_override = sa_override_res.unwrap();
        let custom = sa_override.get(&6584).expect("6584 override loaded");
        let custom_absorb: Vec<f64> = custom
            .stats
            .iter()
            .filter(|(k, _)| k == "absorbDam")
            .map(|(_, v)| *v)
            .collect();
        assert_eq!(custom_absorb, vec![5.0]);
    }

    #[test]
    fn load_weapon_sa_parses_attack_angle() {
        let root = std::env::temp_dir().join(format!(
            "l2_weapon_sa_angle_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let items = root.join("Items");
        std::fs::create_dir_all(&items).unwrap();
        std::fs::write(
            items.join("weapon_sa.json"),
            r#"{"weapons":{
                "4842":{"name":"Body Slasher - Wide Blow","stats":{},"conditionalStats":[],"passive":null,"attackAngle":180},
                "4841":{"name":"Body Slasher - Haste","stats":{},"conditionalStats":[],"passive":null},
                "7576":{"name":"Draconic Bow - Cheap Shot","stats":{},"conditionalStats":[],"cheapShot":{"mp":1,"chance":26}}
            }}"#,
        )
        .unwrap();
        let sa = load_weapon_sa(&root).unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(sa.get(&4842).unwrap().attack_angle, Some(180.0));
        assert_eq!(sa.get(&4841).unwrap().attack_angle, None);
        assert_eq!(sa.get(&7576).unwrap().cheap_shot, Some((1, 26.0)));
        assert_eq!(sa.get(&4841).unwrap().cheap_shot, None);
    }

    #[test]
    fn wave2a_recipe_closure_service_npcs_ai_and_raid_balance_flag() {
        let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut world = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");

        // TON14/L2Solo#318: all 782 recipes resolve every item reference in item_wire.
        assert_eq!(world.recipes_by_id.len(), 782);
        let mut missing_refs = Vec::new();
        for (&rid, rec) in &world.recipes_by_id {
            for &id in [rec.recipe_item_id, rec.product_id]
                .iter()
                .chain(rec.materials.iter().map(|m| &m.self_id))
                .chain(rec.npc_fee.iter().map(|m| &m.self_id))
            {
                if !world.item_wire.contains_key(&(id as u32)) {
                    missing_refs.push((rid, id));
                }
            }
        }
        assert!(
            missing_refs.is_empty(),
            "all recipe item refs must resolve in item_wire; missing={missing_refs:?}"
        );
        for id in [5135u32, 5196, 5550, 5554, 5808, 6692, 7696] {
            assert!(world.item_wire.contains_key(&id), "restored/deduped item {id} must load");
        }
        assert_eq!(world.item_wire.get(&5808).unwrap().slot, 16, "Party Mask uses SLOT_HAIR");
        assert!(world.item_wire.get(&5196).unwrap().stackable);

        // TON14/L2Solo#351: service NPCs (8126, 90001, 90002), nested displayId, Mara spawn, and ai.json catalog.
        for id in [8126u32, 90001, 90002] {
            assert!(world.npc_templates.contains_key(&id), "service NPC {id} must exist");
        }
        assert_eq!(world.npc_templates.get(&90001).unwrap().display_id, Some(8126));
        assert_eq!(world.npc_templates.get(&90002).unwrap().display_id, Some(8735));
        assert!(
            world.npc_spawns.iter().any(|a| a.spawns.iter().any(|s| s.self_id == 90002)),
            "Surveyor Mara (90002) spawn must be present for Q1012/Q1013"
        );
        assert!(world.npc_ai_types.len() >= 5800, "ai.json must load, got {}", world.npc_ai_types.len());
        assert_eq!(world.npc_ai_type(1), Some("FIGHTER"));

        // TON14/L2Solo#212: confirm Clan Hall HP 240% fee (3750) and Castle Bless Shield MP costs (200/400).
        assert_eq!(l2_clan_core::clan_hall::clan_hall_function_fee("hp", 240), Some(3750));
        let t2_bs = world.castle_services.support.get(&2).unwrap().iter().find(|b| b.id == 1243).unwrap();
        let t3_bs = world.castle_services.support.get(&3).unwrap().iter().find(|b| b.id == 1243).unwrap();
        assert_eq!(t2_bs.mp, 200);
        assert_eq!(t3_bs.mp, 400);

        // TON14/L2Solo#335: default raw C4 overlay (10001 max_hp == 23712.0); optional 0.75x flag
        // scales raid bosses, raid minions, and grand-boss minions using round().max(1.0).
        assert!(
            world.raid_minion_ids.contains(&10002)
                && world.raid_minion_ids.contains(&10291)
                && world.raid_minion_ids.contains(&13123),
            "raid_minion_ids must load minion templates from c4_raid_boss_minions.json"
        );
        assert!(
            world.raid_minion_ids.contains(&12002),
            "raid_minion_ids must include grand-boss minions from c4_grand_bosses.json"
        );
        let boss_raw = world.npc_templates.get(&10001).unwrap().max_hp;
        let minion_raw = world.npc_templates.get(&10002).unwrap().max_hp;
        let gb_minion_raw = world.npc_templates.get(&12002).unwrap().max_hp;
        let normal_raw = world.npc_templates.get(&1).unwrap().max_hp;
        assert!(minion_raw > 0.0 && gb_minion_raw > 0.0);
        assert!((boss_raw - 23712.0).abs() < 1e-6, "default raw C4 boss max_hp, got {boss_raw}");
        world.apply_raid_boss_balance();
        let b = world.npc_templates.get(&10001).unwrap();
        assert_eq!(b.max_hp, 17784.0);
        assert_eq!(b.rev_hp, 88.0);
        assert_eq!(b.p_atk, 46.0);
        assert_eq!(b.m_atk, 5.0);
        assert_eq!(b.p_def, 643.0);
        assert_eq!(b.m_def, 261.0);
        let minion_scaled = world.npc_templates.get(&10002).unwrap().max_hp;
        let gb_minion_scaled = world.npc_templates.get(&12002).unwrap().max_hp;
        let normal_after = world.npc_templates.get(&1).unwrap().max_hp;
        assert!(minion_scaled < minion_raw && gb_minion_scaled < gb_minion_raw);
        assert_eq!(minion_scaled, (minion_raw * 0.75).round().max(1.0));
        assert_eq!(gb_minion_scaled, (gb_minion_raw * 0.75).round().max(1.0));
        assert!((normal_after - normal_raw).abs() < 1e-6, "normal mob must not be scaled");
    }

    #[test]
    fn skill_tree_level_walks_full_c4_class_lineage() {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load world data");
        assert_eq!(class_lineage(97), vec![10, 15, 16, 97]);
        assert_eq!(class_lineage(16), vec![10, 15, 16]);
        assert_eq!(class_lineage(17), vec![10, 15, 17]);
        assert_eq!(class_lineage(0), vec![0]);

        // Bishop (16) & Cardinal (97) inherit Heal (1011) lv 1..=6 from Human Mystic (10)
        // and lv 7..=18 from Cleric (15), plus Resurrection (1016) lv 1..=2 from Cleric (15).
        let (_, heal_1) = world.skill_tree_level(16, 1011, 1).expect("bishop inherits heal 1");
        assert_eq!((heal_1.level, heal_1.p_level, heal_1.sp), (1, 7, 160));
        let (_, heal_7) = world.skill_tree_level(16, 1011, 7).expect("bishop inherits heal 7");
        assert_eq!(heal_7.p_level, 20);
        let (_, card_heal_1) = world.skill_tree_level(97, 1011, 1).expect("cardinal inherits heal 1");
        assert_eq!(card_heal_1.sp, 160);
        let (_, res_1) = world.skill_tree_level(97, 1016, 1).expect("cardinal inherits res 1");
        assert_eq!(res_1.p_level, 20);
        let (_, res_3) = world.skill_tree_level(16, 1016, 3).expect("bishop owns res 3");
        assert_eq!(res_3.p_level, 40);
        assert!(world.skill_tree_level(17, 1068, 1).is_some(), "prophet inherits might 1");
        assert!(world.skill_tree_level(17, 1068, 2).is_some(), "prophet inherits might 2");
        assert!(world.skill_tree_level(17, 1068, 3).is_some(), "prophet owns might 3");

        // Negative controls: unrelated class and non-existent rank remain rejected.
        assert!(world.skill_tree_level(0, 1011, 1).is_none());
        assert!(world.skill_tree_level(16, 1011, 99).is_none());
    }

    #[test]
    fn loaded_skill_catalog_excludes_placeholder_rows() {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load world data");
        assert!(world.skill_defs.len() >= 1800, "loaded skill_defs={}", world.skill_defs.len());
        for (&sid, def) in &world.skill_defs {
            if sid == 2004 {
                continue; // pre-existing notDone rule entry in skill_rules_data.rs
            }
            let lower = def.name.trim().to_ascii_lowercase();
            assert!(!lower.is_empty(), "empty skill name for {sid}");
            assert!(
                lower != "none" && lower != "null" && lower != "deleted" && !lower.contains("deleted"),
                "placeholder/deleted skill loaded: {sid} {:?}",
                def.name
            );
        }
        assert_eq!(world.skill_defs.get(&4217).map(|d| d.name.as_str()), Some("Zaken Range Teleport PC"));
        assert_eq!(world.skill_defs.get(&4235).map(|d| d.name.as_str()), Some("Devastated Recall"));
        for id in 1316..=1319 {
            assert!(world.skill_defs.contains_key(&id), "missing fishing expertise skill {id}");
        }
        for id in 240..=243 {
            assert!(!world.skill_defs.contains_key(&id));
        }
        assert_eq!(world.skill_defs.get(&1323).map(|d| d.name.as_str()), Some("Blessing of Noblesse"));
        assert_eq!(world.skill_defs.get(&1262).map(|d| d.name.as_str()), Some("Transfer Pain"));
        assert_eq!(world.skill_defs.get(&1283).map(|d| d.name.as_str()), Some("Soul Guard"));
    }

    #[test]
    fn raid_skill_templates_load_blow_strike_and_heal() {
        let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let skill_defs = load_skill_defs(&data_dir).expect("load_skill_defs");
        for sid in [4733u32, 4743, 4783] {
            assert!(skill_defs.contains_key(&sid), "missing raid skill template {sid}");
        }
        let bindings = vec![(10358u32, 4733, 2), (10359, 4783, 2), (10376, 4743, 1)];
        let map = load_npc_combat_skills(&bindings, &skill_defs).expect("load_npc_combat_skills");
        let guard = map.get(&10358).expect("10358 combat skills");
        assert_eq!(guard[0].self_id, 4733);
        assert_eq!(guard[0].category, l2_world_data::SKILL_CAT_DAMAGE);
        let priest = map.get(&10359).expect("10359 combat skills");
        assert_eq!(priest[0].self_id, 4783);
        assert_eq!(priest[0].category, l2_world_data::SKILL_CAT_HEAL);
        assert_eq!(priest[0].target_kind, l2_world_data::SKILL_TARGET_FRIENDLY);
        let warrior = map.get(&10376).expect("10376 combat skills");
        assert_eq!(warrior[0].self_id, 4743);
        assert_eq!(warrior[0].category, l2_world_data::SKILL_CAT_DAMAGE);
    }

    #[test]
    fn load_npc_combat_skills_preserves_distinct_levels_and_dedups_same_level() {
        let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let skill_defs = load_skill_defs(&data_dir).expect("load_skill_defs");
        let bindings = vec![
            (99_001u32, 4691, 1),
            (99_001, 4691, 2),
            (99_001, 4691, 2),
            (99_001, 4691, 3),
            (99_001, 4691, 4),
            (99_001, 4691, 99), // resolves to level 4; must dedup against explicit lv 4
            (99_001, 4032, 7),
            (99_001, 4032, 8),
            (99_002, 4691, 3),
            (99_002, 4691, 3),
        ];
        let map = load_npc_combat_skills(&bindings, &skill_defs).expect("load_npc_combat_skills");

        let npc1 = map.get(&99_001).expect("99_001 combat skills");
        let lvls_4691: Vec<u32> = npc1
            .iter()
            .filter(|s| s.self_id == 4691)
            .map(|s| s.level)
            .collect();
        assert_eq!(lvls_4691, vec![1, 2, 3, 4]);
        let lvls_4032: Vec<u32> = npc1
            .iter()
            .filter(|s| s.self_id == 4032)
            .map(|s| s.level)
            .collect();
        assert_eq!(lvls_4032, vec![7, 8]);

        let npc2 = map.get(&99_002).expect("99_002 combat skills");
        let npc2_lvls: Vec<u32> = npc2
            .iter()
            .filter(|s| s.self_id == 4691)
            .map(|s| s.level)
            .collect();
        assert_eq!(npc2_lvls, vec![3]);
    }

    #[test]
    fn collect_npc_skill_bindings_excludes_legacy_and_phantom_from_base_skills_json() {
        let dir = std::env::temp_dir().join(format!(
            "l2solo_skill_filter_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let skills_dir = dir.join("Npcs").join("Skills");
        fs::create_dir_all(&skills_dir).unwrap();
        fs::write(
            skills_dir.join("skills.json"),
            r#"[
                {"npcId": 1, "skillId": 9999, "level": 1},
                {"npcId": 500, "skillId": 8888, "level": 1},
                {"npcId": 77, "skillId": 4001, "level": 2}
            ]"#,
        )
        .unwrap();
        fs::write(
            skills_dir.join("c4_legacy_monsters.json"),
            r#"[{"npcId": 1, "skillId": 4002, "level": 1}]"#,
        )
        .unwrap();
        fs::write(
            skills_dir.join("c4_phantom_summons.json"),
            r#"{"rows": [{"npcId": 500, "skillId": 4003, "level": 3}]}"#,
        )
        .unwrap();
        let got = collect_npc_skill_bindings(&dir).expect("collect_npc_skill_bindings");
        let _ = fs::remove_dir_all(&dir);
        assert!(got.contains(&(1, 4002, 1)), "legacy replacement row must load");
        assert!(got.contains(&(500, 4003, 3)), "phantom replacement row must load");
        assert!(got.contains(&(77, 4001, 2)), "non-overridden skills.json row must load");
        assert!(!got.contains(&(1, 9999, 1)), "legacy row in skills.json must be excluded");
        assert!(!got.contains(&(500, 8888, 1)), "phantom row in skills.json must be excluded");
        assert_eq!(got.len(), 3);
    }

    #[test]
    fn c4_teleports_loads_per_npc_pricing_and_noblesse() {
        let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let cat = load_teleports(&data_dir).expect("load c4_teleports.json");
        assert_eq!(cat.town_gatekeepers.len(), 28);
        assert_eq!(cat.legacy_noblesse.len(), 5);
        assert_eq!(cat.cruma_tower.len(), 6);
        assert_eq!(cat.ziggurats.len(), 28);
        assert_eq!(cat.grand_boss_lairs.len(), 2);
        assert_eq!(cat.special_teleporters.len(), 88);
        let special_route_total: usize = cat
            .special_teleporters
            .values()
            .flat_map(|lists| lists.iter())
            .map(|list| list.routes.len())
            .sum();
        assert_eq!(special_route_total, 691);
        assert_eq!(
            cat.special_route(8210, "Position", 1).map(|(_, r)| r.price),
            Some(0)
        );
        assert_eq!(
            cat.special_route(7952, "Position", 1)
                .and_then(|(_, r)| r.item_id),
            Some(4402)
        );
        assert_eq!(
            cat.special_route(8219, "Position", 8)
                .map(|(_, r)| r.price),
            Some(1000)
        );
        assert_eq!(
            cat.special_teleporter(8376, "PositionForFriend")
                .map(|s| s.routes.len()),
            Some(5)
        );
        assert_eq!(
            cat.special_teleporter(8775, "Position")
                .map(|s| s.routes.len()),
            Some(4)
        );

        let verona_oren = cat.town_gatekeeper(7727).unwrap().destination(43).unwrap();
        let minevea_oren = cat.town_gatekeeper(7836).unwrap().destination(43).unwrap();
        assert_eq!(verona_oren.price, 4400);
        assert_eq!(minevea_oren.price, 7300);
        assert_eq!(cat.town_gatekeeper(7878).unwrap().destination(59).unwrap().price, 6300);
        assert_eq!(cat.town_gatekeeper(7878).unwrap().destination(65).unwrap().price, 6500);
        assert_eq!(cat.town_gatekeeper(7878).unwrap().destination(70).unwrap().price, 8500);
        assert_eq!(cat.town_gatekeeper(8376).unwrap().destinations.len(), 2);
        assert_eq!(cat.town_gatekeeper(8383).unwrap().destinations.len(), 2);
        assert!(cat.town_gatekeeper(7080).unwrap().has_noblesse_lists());
        assert_eq!(cat.town_gatekeeper(7080).unwrap().noblesse_town.len(), 19);
        assert_eq!(cat.town_gatekeeper(7080).unwrap().noblesse_field.len(), 11);
        assert_eq!(cat.town_gatekeeper(7080).unwrap().noblesse_ssq.len(), 14);
        assert!(cat.cruma_tower.values().all(|c| c.routes.iter().all(|r| r.price == 0)));
    }

    #[test]
    fn c4_teleports_malformed_json_fails_loudly() {
        let dir = std::env::temp_dir().join(format!(
            "l2solo_bad_tp_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let world_dir = dir.join("World");
        fs::create_dir_all(&world_dir).unwrap();
        fs::write(world_dir.join("c4_teleports.json"), "{ invalid json").unwrap();
        let res = load_teleports(&dir);
        let _ = fs::remove_dir_all(&dir);
        assert!(matches!(res, Err(DataLoadError::Json { .. })));

        let dir2 = std::env::temp_dir().join(format!(
            "l2solo_bad_tp_schema_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let world_dir2 = dir2.join("World");
        fs::create_dir_all(&world_dir2).unwrap();
        fs::write(
            world_dir2.join("c4_teleports.json"),
            r#"{"schemaVersion": 99, "townGatekeepers": [], "legacyNoblesse": [], "crumaTower": [], "ziggurats": [], "grandBossLairs": []}"#,
        )
        .unwrap();
        let res2 = load_teleports(&dir2);
        let _ = fs::remove_dir_all(&dir2);
        assert!(matches!(res2, Err(DataLoadError::InvalidSchema { .. })));
    }

    #[test]
    fn load_npc_aggro_ranges_preserves_explicit_zero_and_rejects_negative() {
        struct TempDirGuard(PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let dir = TempDirGuard(std::env::temp_dir().join(format!(
            "l2solo_aggro_zero_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )));
        let npcs_dir = dir.0.join("Npcs");
        fs::create_dir_all(&npcs_dir).unwrap();
        fs::write(
            npcs_dir.join("aggro-ranges.json"),
            r#"{"ranges": {"100": 0, "101": 350, "102": -10, "103": "bad", "104": 1e39, "bad": 200}}"#,
        )
        .unwrap();
        let ranges = load_npc_aggro_ranges(&dir.0).expect("load_npc_aggro_ranges");
        assert_eq!(ranges.len(), 2, "only valid non-negative entries within f32::MAX must load");
        assert_eq!(ranges.get(&100).copied(), Some(0.0));
        assert_eq!(ranges.get(&101).copied(), Some(350.0));
        assert!(!ranges.contains_key(&102), "negative range must be rejected");
        assert!(!ranges.contains_key(&103), "non-numeric range must be rejected");
        assert!(!ranges.contains_key(&104), "range > f32::MAX must be rejected");
        assert!(!ranges.contains_key(&105), "absent id stays absent for caller fallback");
    }

    #[test]
    fn festival_leader_12622_clan_is_wired() {
        let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real world data");
        let clan = world.npc_clans.get(&12622).expect("12622 clan metadata");
        assert_eq!(clan.clan_name, "door_clan, mercenary_siege_clan");
        assert_eq!(clan.help_radius, 500.0);
        assert_eq!(world.npc_aggro_ranges.get(&12623).copied(), Some(0.0));
        assert_eq!(world.npc_aggro_ranges.get(&13245).copied(), Some(0.0));
        assert_eq!(world.npc_aggro_ranges.get(&5189).copied(), Some(0.0));
        assert_eq!(
            world.npc_skill_levels.get(&(12625, 4087)).copied(),
            Some(2),
            "12625 must bind 4087 at level 2"
        );
        assert_eq!(
            world.npc_skill_levels.get(&(1376, 4614)).copied(),
            Some(8),
            "1376 must bind 4614 at level 8"
        );
        assert!(
            world
                .npc_combat_skills
                .get(&12625)
                .is_some_and(|skills| skills.iter().any(|s| s.self_id == 4087 && s.level == 2)),
            "12625 combat skills must include 4087 lv 2"
        );
        assert!(
            world
                .npc_combat_skills
                .get(&1376)
                .is_some_and(|skills| skills.iter().any(|s| s.self_id == 4614 && s.level == 8)),
            "1376 combat skills must include 4614 lv 8"
        );
        // Also ensure empty existing clan_name is overwritten by apply_festival_monster_clans.
        let mut clans = HashMap::new();
        clans.insert(
            12622,
            NpcClanMeta {
                clan_name: String::new(),
                help_radius: 0.0,
            },
        );
        apply_festival_monster_clans(&world.npc_templates, &mut clans);
        assert_eq!(clans[&12622].clan_name, "door_clan, mercenary_siege_clan");
        assert_eq!(clans[&12622].help_radius, 500.0);
    }

    #[test]
    fn sepulcher_and_ssq_dynamic_loaders_reject_empty_catalog() {
        let dir = std::env::temp_dir().join(format!(
            "l2solo-empty-spawn-catalogs-{}",
            std::process::id()
        ));
        let spawns_dir = dir.join("Npcs").join("Spawns");
        std::fs::create_dir_all(&spawns_dir).unwrap();
        std::fs::write(spawns_dir.join("c4_four_sepulchers.json"), "[]").unwrap();
        std::fs::write(spawns_dir.join("c4_ssq_dynamic.json"), "[]").unwrap();
        assert!(matches!(
            load_sepulcher_spawns(&dir),
            Err(DataLoadError::InvalidSchema { .. })
        ));
        assert!(matches!(
            load_ssq_dynamic_spawns(&dir),
            Err(DataLoadError::InvalidSchema { .. })
        ));
        std::fs::write(spawns_dir.join("c4_random_spawn_chests.json"), "[]").unwrap();
        std::fs::write(spawns_dir.join("c4_world_town_siege_extras.json"), "[]").unwrap();
        assert!(matches!(
            load_random_spawn_chests(&dir),
            Err(DataLoadError::InvalidSchema { .. })
        ));
        std::fs::write(
            spawns_dir.join("c4_random_spawn_chests.json"),
            r#"[{"selfId":"random_spawn:zero_total","randomSpawn":true,"maximumNpc":1,"bounds":[{"locX":0,"locY":0,"minZ":-100,"maxZ":100},{"locX":100,"locY":0,"minZ":-100,"maxZ":100},{"locX":0,"locY":100,"minZ":-100,"maxZ":100}],"spawns":[{"selfId":13100,"name":"Treasure Box","coords":[],"total":0,"respawn":60,"bias":0,"period":"always"}]}]"#,
        )
        .unwrap();
        assert!(matches!(
            load_random_spawn_chests(&dir),
            Err(DataLoadError::InvalidSchema { .. })
        ));
        assert!(matches!(
            load_dynamic_world_extra_spawns(&dir),
            Err(DataLoadError::InvalidSchema { .. })
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wave3_world_extras_random_chests_and_handoffs_load_cleanly() {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir");

        assert_eq!(world.random_spawn_chests.len(), 851);
        assert_eq!(world.dynamic_world_extra_spawns.len(), 219);

        // Zero missing templates and normalized heading across all static + dynamic + random spawns.
        let mut count_8530 = 0u32;
        for area in world
            .npc_spawns
            .iter()
            .chain(world.dynamic_world_extra_spawns.iter())
        {
            for sp in &area.spawns {
                if sp.self_id == 8530 {
                    count_8530 += sp.total.max(1);
                }
                if area.self_id.starts_with("c4_extra:") {
                    assert!(
                        world.npc_templates.contains_key(&sp.self_id),
                        "missing template {} in {}",
                        sp.self_id,
                        area.self_id
                    );
                    for c in &sp.coords {
                        assert!(
                            (0..65536).contains(&c.head),
                            "unnormalized head {} for {} in {}",
                            c.head,
                            sp.self_id,
                            area.self_id
                        );
                    }
                }
            }
        }
        assert_eq!(count_8530, 1, "Rust Box1 (8530) must be deduplicated to total == 1");
        for g in &world.random_spawn_chests {
            assert!(g.maximum_npc > 0);
            assert!(g.bounds.len() >= 3);
            for cand in &g.candidates {
                assert!(
                    world.npc_templates.contains_key(&cand.self_id),
                    "missing chest/mimic template {} in {}",
                    cand.self_id,
                    g.self_id
                );
            }
        }

        // Dynamic siege/on-demand/emblem NPCs must NOT leak into static npc_spawns.
        let static_ids: HashSet<u32> = world
            .npc_spawns
            .iter()
            .flat_map(|a| a.spawns.iter().map(|s| s.self_id))
            .collect();
        for dyn_id in [8170_u32, 8171, 8759, 12009, 12038, 12534, 12565, 12572, 12793] {
            assert!(
                !static_ids.contains(&dyn_id),
                "dynamic NPC {dyn_id} must not spawn statically at boot"
            );
        }
        assert!(static_ids.contains(&8387), "day_kurstin (8387) must load into static npc_spawns");
        assert!(static_ids.contains(&8061), "gludio_smith (8061) must load into static npc_spawns");
        assert!(static_ids.contains(&8068), "gludio_keeper (8068) must load into static npc_spawns");

        // Validate unique area selfIds, balanced spawnTrigger parens, valid i16-range Z bounds,
        // and coord locZ containment across both new spawn JSON files.
        for fname in ["c4_world_town_siege_extras.json", "c4_random_spawn_chests.json"] {
            let raw_path = data_dir.join("Npcs").join("Spawns").join(fname);
            let raw = read_json_file(&raw_path).expect("read spawn json");
            let arr = raw.as_array().expect("top-level array");
            let mut seen_area_ids = HashSet::new();
            for area in arr {
                let area_id = area
                    .get("selfId")
                    .and_then(JsonValue::as_str)
                    .expect("area selfId");
                assert!(
                    seen_area_ids.insert(area_id.to_string()),
                    "duplicate area selfId '{area_id}' in {fname}"
                );
                if let Some(trig) = area.get("spawnTrigger").and_then(JsonValue::as_str) {
                    assert!(!trig.is_empty(), "empty spawnTrigger in {area_id}");
                    let opens = trig.chars().filter(|&ch| ch == '(').count();
                    let closes = trig.chars().filter(|&ch| ch == ')').count();
                    assert_eq!(opens, closes, "unbalanced spawnTrigger '{trig}' in {area_id}");
                    assert!(!trig.ends_with(';'), "truncated spawnTrigger '{trig}' in {area_id}");
                }
                let mut min_z_all = i64::MAX;
                let mut max_z_all = i64::MIN;
                let bnds = area
                    .get("bounds")
                    .and_then(JsonValue::as_array)
                    .unwrap_or(&[]);
                for b in bnds {
                    let min_z = b.get("minZ").and_then(JsonValue::as_i64).expect("minZ");
                    let max_z = b.get("maxZ").and_then(JsonValue::as_i64).expect("maxZ");
                    assert!(
                        min_z.abs() <= 32767 && max_z.abs() <= 32767,
                        "wrapped Z bound ({min_z}..{max_z}) in {area_id}"
                    );
                    assert!(min_z <= max_z, "inverted Z bound ({min_z}..{max_z}) in {area_id}");
                    min_z_all = min_z_all.min(min_z);
                    max_z_all = max_z_all.max(max_z);
                }
                if !bnds.is_empty() {
                    if let Some(spawns) = area.get("spawns").and_then(JsonValue::as_array) {
                        for sp in spawns {
                            if let Some(coords) = sp.get("coords").and_then(JsonValue::as_array) {
                                for c in coords {
                                    let z = c.get("locZ").and_then(JsonValue::as_i64).expect("locZ");
                                    assert!(
                                        (min_z_all..=max_z_all).contains(&z),
                                        "coord locZ {z} outside [{min_z_all}, {max_z_all}] in {area_id}"
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }

        // Handoffs: 13187..=13192 carry canonical Monster kind (cloned to Citizen at spawn
        // by sepulchers.rs); 12325..=12341 carry canonical Monster kind (cloned to Citizen
        // at spawn by npc_world.rs); 860 Seal Angel present; Anakazel/Halisha are non-hostile
        // while Sepulcher mobile mobs remain hostile with explicit zero aggro range.
        for id in 13187..=13192_u32 {
            let t = world.npc_templates.get(&id).expect("sepulcher keeper template");
            assert_eq!(t.kind, "Monster", "expected {id} to have canonical Monster kind");
            assert!(!t.hostile, "expected {id} to be non-hostile");
        }
        for id in 12325..=12341_u32 {
            let t = world.npc_templates.get(&id).expect("castle default teleporter template");
            assert_eq!(t.kind, "Monster", "expected {id} to have canonical Monster kind");
            assert!(!t.hostile, "expected {id} to be non-hostile");
        }
        let seal_angel = world.npc_templates.get(&860).expect("860 Seal Angel template");
        assert_eq!(seal_angel.kind, "Monster");
        assert_eq!(seal_angel.level, 73);
        assert!(seal_angel.hostile);
        assert_eq!(seal_angel.race, "divine");
        for id in (10333..=10338_u32).chain([10339, 10342, 10346, 10349]) {
            assert!(
                !world.npc_templates.get(&id).expect("boss template").hostile,
                "expected {id} to be non-hostile"
            );
        }
        for id in [12955_u32, 13047, 13065] {
            assert!(
                world.npc_templates.get(&id).expect("template").hostile,
                "expected {id} to be hostile"
            );
            assert_eq!(
                world.npc_aggro_ranges.get(&id).copied(),
                Some(0.0),
                "expected {id} to have explicit zero aggro range"
            );
        }
        for (id, expected_clan) in [
            (12578_u32, "door_clan, innadrile_siege_clan"),
            (12798, "door_clan, godad_siege_clan"),
            (12722, "door_clan, mercenary_siege_clan"),
        ] {
            let clan = world.npc_clans.get(&id).expect("siege clan metadata");
            assert_eq!(clan.clan_name, expected_clan, "clan for {id}");
            assert_eq!(clan.help_radius, 1200.0, "help_radius for {id}");
        }
        for (npc_id, skill_id, level) in [
            (12672_u32, 4078_u32, 3_u32),
            (12675, 4087, 3),
            (12677, 4244, 3),
            (12681, 4073, 4),
            (12725, 4027, 1),
            (12726, 4026, 1),
            (13226, 4572, 3),
        ] {
            assert!(
                world
                    .npc_combat_skills
                    .get(&npc_id)
                    .is_some_and(|skills| skills.iter().any(|s| s.self_id == skill_id && s.level == level)),
                "expected NPC {npc_id} combat skills to include {skill_id} lv {level}"
            );
        }
        let slash = world.npc_combat_skills[&13226]
            .iter()
            .find(|s| s.self_id == 4572)
            .expect("13226 must carry 4572");
        assert_eq!(slash.power, 438.0, "4572 lv 3 canonical power");
        assert_eq!(slash.reuse_ms, 30_000.0, "4572 canonical reuse_ms");
        assert!(
            !world.npc_templates.get(&13031).expect("controller 13031").hostile,
            "immobile room controller 13031 must stay non-hostile"
        );
        assert!(
            !world.npc_templates.get(&13091).expect("treasure box 13091").hostile,
            "halisha_treasurebox 13091 must stay non-hostile"
        );
    }

    #[test]
    fn loads_fishing_places_fstrings_unspawned_templates_missing_town_npcs_and_siege_skills() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&dir).expect("load world data");
        assert_eq!(world.fishing_places.len(), 35);
        assert!(world.fishing_places.iter().all(|p| p.territory.len() >= 3));
        assert_eq!(world.fstrings.len(), 3046);
        assert_eq!(world.fstrings.get(&3).map(String::as_str), Some("Opening"));
        for id in [12526u32, 12527, 12528, 12563, 12564, 12609] {
            assert!(
                world.npc_templates.contains_key(&id),
                "missing unspawned C4 template {id}"
            );
        }
        for id in [7991u32, 7992, 7993, 7994, 8760] {
            assert!(
                world.npc_spawns.iter().any(|a| a.spawns.iter().any(|s| s.self_id == id)),
                "missing static spawn for {id}"
            );
            assert!(
                world.html_pages.contains_key(&id.to_string()),
                "missing HTML page for {id}"
            );
        }
        assert_eq!(
            world.npc_spawns.iter().flat_map(|a| a.spawns.iter()).filter(|s| s.self_id == 8760).map(|s| s.coords.len()).sum::<usize>(),
            11
        );
        for id in [12575u32, 12588, 12796, 12809] {
            assert_eq!(world.npc_skill_levels.get(&(id, 4026)).copied(), Some(1));
        }
        for id in [12576u32, 12589, 12797, 12810] {
            assert_eq!(world.npc_skill_levels.get(&(id, 4027)).copied(), Some(1));
            assert_eq!(world.npc_aggro_ranges.get(&id).copied(), Some(0.0));
        }
        assert_eq!(world.npc_aggro_ranges.get(&12211).copied(), Some(2048.0));
        assert_eq!(world.npc_aggro_ranges.get(&12899).copied(), Some(2048.0));
        assert_eq!(world.npc_aggro_ranges.get(&12372).copied(), Some(500.0));
        assert_eq!(world.npc_aggro_ranges.get(&12012).copied(), Some(500.0));
    }

    #[test]
    fn na_en_c4_656_npc_display_ids_and_pc_cafe_item_isolation() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&dir).expect("load world data");

        // Every loaded NPC template (spawned or unspawned) must resolve to an effective
        // NA/EN C4 656 client template ID (non-zero, present in npc_templates, never
        // CN/KR-only 8775..=8842 or custom >= 90000), preventing fallback giant white
        // rabbits in clean NA/EN C4 656 clients.
        let mut bad_display: Vec<(u32, u32)> = Vec::new();
        for (&self_id, tmpl) in &world.npc_templates {
            let eff = tmpl.display_id.unwrap_or(self_id);
            if eff == 0
                || !world.npc_templates.contains_key(&eff)
                || (8775..=8842).contains(&eff)
                || eff >= 90_000
            {
                bad_display.push((self_id, eff));
            }
        }
        assert!(
            bad_display.is_empty(),
            "NPC templates must resolve to NA/EN C4 656 client IDs (no fallback rabbits): {bad_display:?}"
        );

        // All 67 town Adventurer Guildsmen (8775..=8841) must use NA/EN models 8729..=8738
        // and kind="Adventurer" so talking opens Raid Boss & Quest info (not PC-Cafe teleports).
        for id in 8775u32..=8841 {
            let tmpl = world
                .npc_templates
                .get(&id)
                .unwrap_or_else(|| panic!("missing Adventurer Guildsman template {id}"));
            let disp = tmpl
                .display_id
                .unwrap_or_else(|| panic!("Adventurer Guildsman {id} missing displayId"));
            assert!(
                (8729..=8738).contains(&disp),
                "Adventurer Guildsman {id} displayId {disp} must be in NA/EN C4 8729..=8738"
            );
            assert_eq!(
                tmpl.kind, "Adventurer",
                "Adventurer Guildsman {id} must have kind=Adventurer"
            );
            assert_eq!(
                tmpl.name, "Adventurer Guildsman",
                "Adventurer Guildsman {id} must use canonical NA name"
            );
        }
        for id in 8833u32..=8841 {
            let html = world
                .html_pages
                .get(&id.to_string())
                .unwrap_or_else(|| panic!("missing Adventurer Guildsman HTML {id}"));
            assert!(
                html.contains("Adventurer Guildsman:") && !html.contains("Adventure Guild Member"),
                "HTML {id} must use Adventurer Guildsman header"
            );
        }
        let miss_queen = world.npc_templates.get(&8760).expect("missing 8760");
        assert_eq!(miss_queen.name, "Miss Queen");
        assert_eq!(miss_queen.title, "Adventurers' Guide");

        // CN/KR PC-Cafe accessories (7839..=7849) absent from NA/EN C4 itemname-e.dat must
        // stay loaded for catalog parity while never being obtainable via mob drops, spoils,
        // starter gear, NPC shops, multisell, extractables, recipes, or admin shop.
        let is_pc_cafe_item = |id: i64| (7839..=7849).contains(&id);
        for id in 7839u32..=7849 {
            assert!(world.item_wire.contains_key(&id), "item {id} must remain loaded");
        }
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let admin_shop_raw = fs::read_to_string(data_dir.join("Admin/Shop/shop.json"))
            .expect("read Admin/Shop/shop.json");
        let admin_shop_json: serde_json::Value =
            serde_json::from_str(&admin_shop_raw).expect("parse Admin/Shop/shop.json");
        fn collect_shop_ids(val: &serde_json::Value, out: &mut Vec<i64>) {
            match val {
                serde_json::Value::Object(map) => {
                    for v in map.values() {
                        collect_shop_ids(v, out);
                    }
                }
                serde_json::Value::Array(arr) => {
                    for v in arr {
                        if let Some(n) = v.as_i64() {
                            out.push(n);
                        } else {
                            collect_shop_ids(v, out);
                        }
                    }
                }
                _ => {}
            }
        }
        let mut admin_shop_ids = Vec::new();
        collect_shop_ids(&admin_shop_json, &mut admin_shop_ids);
        for id in admin_shop_ids {
            assert!(!is_pc_cafe_item(id), "Admin shop exposes CN/KR item {id}");
        }
        for ord in 0..world.static_world.reward_rows_len() {
            let rew = world.static_world.get_reward_by_ordinal(ord).unwrap();
            for g in &rew.rewards {
                for it in &g.items {
                    assert!(
                        !is_pc_cafe_item(i64::from(it.item_id)),
                        "NPC {} drops CN/KR item {}",
                        rew.npc_id,
                        it.item_id
                    );
                }
            }
            for g in &rew.spoils {
                for it in &g.items {
                    assert!(
                        !is_pc_cafe_item(i64::from(it.item_id)),
                        "NPC {} spoils CN/KR item {}",
                        rew.npc_id,
                        it.item_id
                    );
                }
            }
        }
        for (&class_id, items) in &world.starter_items {
            for it in items {
                assert!(
                    !is_pc_cafe_item(i64::from(it.self_id)),
                    "Class {class_id} starter gear includes CN/KR item {}",
                    it.self_id
                );
            }
        }
        for entry in l2_items_core::npc_shop_buy_lists::all_entries() {
            assert!(
                !is_pc_cafe_item(i64::from(entry.self_id)),
                "NPC shop sells CN/KR item {}",
                entry.self_id
            );
        }
        for fb in l2_items_core::npc_shop_buy_lists_data::FALLBACK_SHOPS {
            for entry in l2_items_core::npc_shop_buy_lists::fetch_fallback(fb.key) {
                assert!(
                    !is_pc_cafe_item(i64::from(entry.self_id)),
                    "Fallback shop {} sells CN/KR item {}",
                    fb.key,
                    entry.self_id
                );
            }
        }
        for &list_id in l2_items_core::multisell::CATALOG_LIST_IDS {
            if let Some(list) = l2_items_core::multisell::fetch_list(list_id) {
                for entry in &list.entries {
                    assert!(
                        !is_pc_cafe_item(i64::from(entry.result.self_id)),
                        "Multisell {list_id} produces CN/KR item {}",
                        entry.result.self_id
                    );
                    for it in entry.extra_results.iter().chain(entry.required.iter()) {
                        assert!(
                            !is_pc_cafe_item(i64::from(it.self_id)),
                            "Multisell {list_id} references CN/KR item {}",
                            it.self_id
                        );
                    }
                }
            }
        }
        for entry in l2_items_core::multisell::town_blacksmith_dual_swords() {
            assert!(!is_pc_cafe_item(i64::from(entry.result.self_id)));
            for it in entry.extra_results.iter().chain(entry.required.iter()) {
                assert!(!is_pc_cafe_item(i64::from(it.self_id)));
            }
        }
        for (&rid, rec) in &world.recipes_by_id {
            assert!(
                !is_pc_cafe_item(i64::from(rec.recipe_item_id)),
                "Recipe {rid} uses CN/KR item {}",
                rec.recipe_item_id
            );
            assert!(
                !is_pc_cafe_item(i64::from(rec.product_id)),
                "Recipe {rid} crafts CN/KR item {}",
                rec.product_id
            );
            for mat in rec.materials.iter().chain(rec.npc_fee.iter()) {
                assert!(
                    !is_pc_cafe_item(i64::from(mat.self_id)),
                    "Recipe {rid} material/fee uses CN/KR item {}",
                    mat.self_id
                );
            }
        }
        for (&ext_id, ext) in &world.extractable_items {
            assert!(!is_pc_cafe_item(i64::from(ext_id)), "Extractable item {ext_id} is CN/KR");
            for grp in &ext.products {
                if let Some(s) = &grp.single {
                    assert!(
                        !is_pc_cafe_item(i64::from(s.self_id)),
                        "Extractable {ext_id} yields CN/KR item {}",
                        s.self_id
                    );
                }
                for it in &grp.items {
                    assert!(
                        !is_pc_cafe_item(i64::from(it.self_id)),
                        "Extractable {ext_id} yields CN/KR item {}",
                        it.self_id
                    );
                }
            }
        }
    }

    #[test]
    fn na_c4_equipment_slots_weapon_sa_and_skill_params_match_baseline() {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load C4 world data");

        // All 6 shop-sold fishing rods plus 2H weapons/Chrono instruments use slot 14 (lrhand).
        for id in [
            6529_u32, 6530, 6531, 6532, 6533, 6534, 7560,
            5129, 5133, 5817, 7058, 6719, 6720, 6722, 6723,
            187, 191, 748,
        ] {
            let wire = world.item_wire.get(&id).unwrap_or_else(|| panic!("missing weapon {id}"));
            assert_eq!(wire.slot, 14, "weapon {id} must use lrhand slot 14");
        }
        // One-handed weapons use slot 7 (rhand).
        for id in [5131_u32, 5132, 5802] {
            let wire = world.item_wire.get(&id).unwrap_or_else(|| panic!("missing weapon {id}"));
            assert_eq!(wire.slot, 7, "weapon {id} must use rhand slot 7");
        }
        // Formal Wear uses alldress (slot 17); Sayha's White Mask keeps canonical mass 10.
        assert_eq!(world.item_wire.get(&6408).expect("missing 6408").slot, 17);
        assert_eq!(world.static_world.get_item(7837).expect("missing 7837").mass, 10.0);

        // S-grade HP Drain weapon SAs must reference valid skill 3022 lv <= 6 and include absorbDam = 3.
        let wsa_raw = fs::read_to_string(data_dir.join("Items/weapon_sa.json"))
            .expect("read weapon_sa.json");
        let wsa: serde_json::Value = serde_json::from_str(&wsa_raw).expect("parse weapon_sa.json");
        for id in ["6584", "6591", "6598"] {
            let entry = &wsa["weapons"][id];
            let oncrit = &entry["oncrit"];
            assert_eq!(oncrit["skillId"].as_i64(), Some(3022), "weapon {id} oncrit skillId");
            let lv = oncrit["level"].as_i64().expect("oncrit level");
            assert!((1..=6).contains(&lv), "weapon {id} 3022 level {lv} must be in 1..=6");
            assert_eq!(entry["stats"]["absorbDam"].as_f64(), Some(3.0), "weapon {id} absorbDam");
        }
        assert!(wsa["procs"].get("3022-7").is_none(), "3022-7 must not remain in weapon_sa.json");
        assert!(wsa["procs"].get("3022-6").is_some(), "3022-6 must remain in weapon_sa.json");

        // Skill 4210 (Life Chant) MP in active.json and loaded definitions.
        let active_raw = fs::read_to_string(data_dir.join("Skills/Active/active.json"))
            .expect("read active.json");
        let active: serde_json::Value =
            serde_json::from_str(&active_raw).expect("parse active.json");
        let active_arr = active.as_array().expect("active.json array");
        let find_mp = |sid: i64, lv: i64| -> Option<f64> {
            active_arr
                .iter()
                .find(|r| r.get("selfId").and_then(serde_json::Value::as_i64) == Some(sid))?
                .get("levels")?
                .as_array()?
                .iter()
                .find(|l| l.get("level").and_then(serde_json::Value::as_i64) == Some(lv))?
                .get("mp")?
                .as_f64()
        };
        assert_eq!(find_mp(4210, 2), Some(69.0));
        assert_eq!(find_mp(4210, 7), Some(239.0));
        let s4210 = world.skill_defs.get(&4210).expect("missing skill 4210");
        assert_eq!(s4210.level_defs.iter().find(|l| l.level == 2).unwrap().mp, 69.0);
        assert_eq!(s4210.level_defs.iter().find(|l| l.level == 7).unwrap().mp, 239.0);

        // Verified-absent extra skill levels stay pruned while canonical 4391..=4406 stay loaded.
        let passive_raw = fs::read_to_string(data_dir.join("Skills/Passive/passive.json"))
            .expect("read passive.json");
        let passive: serde_json::Value =
            serde_json::from_str(&passive_raw).expect("parse passive.json");
        let has_level = |arr: &[serde_json::Value], sid: i64, lv: i64| -> bool {
            arr.iter()
                .find(|r| r.get("selfId").and_then(serde_json::Value::as_i64) == Some(sid))
                .and_then(|r| r.get("levels")?.as_array())
                .is_some_and(|lvs| {
                    lvs.iter()
                        .any(|l| l.get("level").and_then(serde_json::Value::as_i64) == Some(lv))
                })
        };
        let passive_arr = passive.as_array().expect("passive.json array");
        assert!(!has_level(active_arr, 3, 10));
        assert!(!has_level(active_arr, 2214, 6));
        assert!(!has_level(active_arr, 3022, 7));
        assert!(!has_level(active_arr, 7006, 1));
        assert!(!has_level(passive_arr, 4267, 2));
        assert!(!has_level(passive_arr, 7004, 1));
        for sid in 4391u32..=4406 {
            assert!(world.skill_defs.contains_key(&sid), "canonical buff skill {sid} must stay loaded");
        }
    }
}
