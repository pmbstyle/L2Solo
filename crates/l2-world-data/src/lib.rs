#![forbid(unsafe_code)]

//! Immutable process-shared static C4 world datapack store (`Arc<StaticWorldData>`).
//!
//! Pure-safe Rust crate (`#![forbid(unsafe_code)]`, zero `napi-rs` or external
//! dependencies) serving as the single canonical owner of static C4 items, NPCs,
//! NPC drop/spoil rewards, drop streams, and experience tables across all Rust
//! simulation crates (`l2-matchup-core`, `l2-spot-eval-core`, `l2-planner-core`,
//! `l2-stat-core`, and future `l2-cold-world-core`) and across Node.js worker
//! threads in the same process.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock, RwLockReadGuard};

pub mod movement;
pub mod restart;
pub mod spawn;
pub mod zones;

/// Vulnerability vector length matching C4 combat stat table:
/// [bowWpnVuln, bluntWpnVuln, daggerWpnVuln, fireVuln, waterVuln,
///  windVuln, earthVuln, holyVuln, darkVuln].
pub const NUM_VULNS: usize = 9;
pub const MAX_SKILLS_PER_NPC: usize = 128;
pub const MAX_DROP_STREAMS: usize = 512;
pub const MAX_SHARED_WORLDS: usize = 4;
pub const MAX_WORLD_NPCS: usize = 100_000;
pub const MAX_WORLD_CLASSES: usize = 4096;
pub const MAX_WORLD_REVITALIZE_LEN: usize = 1024;
pub const MAX_WORLD_SKILL_TREE_ENTRIES: usize = 200_000;
pub const MAX_WORLD_SKILL_TREE_ROWS: usize = 1_000_000;
pub const ADENA_ITEM_ID: u32 = 57;
pub const UNKNOWN_NPC_SENTINEL: u32 = 0xFFFF_FFFF;
pub const UNKNOWN_CLASS_SENTINEL: u32 = 0xFFFF_FFFF;
pub const NO_REWARD_ORDINAL: u32 = 0xFFFF_FFFF;

// NPC flags packed into u32 across FFI (huntable is implicit for registered NPCs;
// unhuntable NPCs are registered via `register_unhuntable`).
pub const NPC_FLAG_MELEE_ONLY: u32 = 1 << 0;
pub const NPC_FLAG_IS_BOW: u32 = 1 << 1;
pub const NPC_FLAG_UNDEAD: u32 = 1 << 2;
pub const NPC_FLAG_PROTECTED_RAID: u32 = 1 << 3;
pub const NPC_FLAG_BOSS: u32 = 1 << 4;

// AI type codes for NPC combat spell share & archetype classification.
pub const AI_TYPE_FIGHTER: u8 = 0;
pub const AI_TYPE_MAGE: u8 = 1;
pub const AI_TYPE_MYSTIC: u8 = 2;
pub const AI_TYPE_PRIEST: u8 = 3;
pub const AI_TYPE_HEALER: u8 = 4;
pub const AI_TYPE_OTHER: u8 = 5;

// Item flags bitmask (derived from canonical `DataCache.items` rows).
pub const ITEM_FLAG_STACKABLE: u16 = 1 << 0;
pub const ITEM_FLAG_CONSUMABLE: u16 = 1 << 1;
pub const ITEM_FLAG_QUEST: u16 = 1 << 2;
pub const ITEM_FLAG_STACKABLE_STRICT: u16 = 1 << 3;

// Canonical NPC combat skill target kinds (`NpcCombatChoice`).
pub const SKILL_TARGET_OTHER: u8 = 0;
pub const SKILL_TARGET_SELF: u8 = 1;
pub const SKILL_TARGET_ENEMY: u8 = 2;
pub const SKILL_TARGET_FRIENDLY: u8 = 3;

// Canonical NPC combat skill categories (`NpcCombatChoice.category`).
pub const SKILL_CAT_HARD_CONTROL: u8 = 0;
pub const SKILL_CAT_SLEEP: u8 = 1;
pub const SKILL_CAT_ROOT: u8 = 2;
pub const SKILL_CAT_MUTE: u8 = 3;
pub const SKILL_CAT_DEBUFF: u8 = 4;
pub const SKILL_CAT_DAMAGE: u8 = 5;
pub const SKILL_CAT_HEAL: u8 = 6;

// Canonical NPC combat skill bitmask flags.
pub const NPC_SKILL_FLAG_SPELL: u16 = 1 << 0;
pub const NPC_SKILL_FLAG_HOT: u16 = 1 << 1;
pub const NPC_SKILL_FLAG_BLOW: u16 = 1 << 2;
pub const NPC_SKILL_FLAG_ROLLS_MAGIC_LEVEL: u16 = 1 << 3;
pub const NPC_SKILL_FLAG_HAS_EFFECT: u16 = 1 << 4;
pub const NPC_SKILL_FLAG_BUFF_EFFECT: u16 = 1 << 5;
pub const NPC_SKILL_FLAG_HAS_DOT: u16 = 1 << 6;
pub const NPC_SKILL_FLAG_DAMAGE_EFFECT: u16 = 1 << 7;
/// Routes damage/scaling through the magic formula (`M.Atk` vs `M.Def`) even when
/// `NPC_SKILL_FLAG_SPELL` (`is_magic = 1`, silenced by `magicMute`) is clear.
pub const NPC_SKILL_FLAG_MAGIC_FORMULA: u16 = 1 << 8;

// Canonical debuff resist base stat codes (`HitRules.debuffResistStat`).
pub const RESIST_STAT_NONE: u8 = 0;
pub const RESIST_STAT_CON: u8 = 1;
pub const RESIST_STAT_MEN: u8 = 2;
pub const RESIST_STAT_WIT: u8 = 3;

// Canonical NPC AI type enum matching `NpcCombatChoice.AI_TYPES`.
pub const CHOICE_AI_FIGHTER: u8 = 0;
pub const CHOICE_AI_MAGE: u8 = 1;
pub const CHOICE_AI_BALANCED: u8 = 2;
pub const CHOICE_AI_ARCHER: u8 = 3;
pub const CHOICE_AI_NONE: u8 = 255;

/// Encode a drop-name override key (`reward_ordinal`, `is_spoil`, `group_idx`, `item_idx`).
#[inline]
pub fn drop_name_override_key(
    reward_ordinal: u32,
    is_spoil: bool,
    group_idx: usize,
    item_idx: usize,
) -> Option<u64> {
    if group_idx > 0x0FFF || item_idx > 0x07FF {
        return None;
    }
    let slot = ((is_spoil as u32) << 23) | ((group_idx as u32) << 11) | (item_idx as u32);
    Some(((reward_ordinal as u64) << 24) | (slot as u64))
}

// Item crystal/grade ranks matching `etc.rank`.
pub const ITEM_RANK_NONE: u8 = 0;
pub const ITEM_RANK_D: u8 = 1;
pub const ITEM_RANK_C: u8 = 2;
pub const ITEM_RANK_B: u8 = 3;
pub const ITEM_RANK_A: u8 = 4;
pub const ITEM_RANK_S: u8 = 5;

/// Canonical static C4 item template owned inside `StaticWorldData`.
/// Preserves exact `DataCache.items` nested fields (`template`, `stats`, `etc`)
/// using first-match-wins indexing (`ItemTemplateIndex.find` semantics).
#[derive(Debug, Clone, Copy)]
pub struct ItemTemplate {
    pub self_id: u32,
    pub price: f64,
    pub mass: f64,
    pub p_atk: f64,
    pub p_atk_rnd: f64,
    pub m_atk: f64,
    pub p_def: f64,
    pub m_def: f64,
    pub crit: f64,
    pub atk_spd: f64,
    pub accur: f64,
    pub evasion: f64,
    pub attack_range: f64,
    pub reuse_delay: f64,
    pub shield_rate: f64,
    pub max_mp: f64,
    pub bow_mp: f64,
    pub cristals: u32,
    pub slot: u32,
    pub rank_code: u8,
    pub soulshots: u8,
    pub spiritshots: u8,
    pub flags: u16,
}

impl ItemTemplate {
    #[inline]
    pub fn is_stackable(&self) -> bool {
        (self.flags & ITEM_FLAG_STACKABLE) != 0
    }

    #[inline]
    pub fn is_consumable(&self) -> bool {
        (self.flags & ITEM_FLAG_CONSUMABLE) != 0
    }

    #[inline]
    pub fn is_quest(&self) -> bool {
        (self.flags & ITEM_FLAG_QUEST) != 0
    }

    /// Strict `etc.stackable === true` matching `BackgroundDropResolver.itemSnapshot`.
    #[inline]
    pub fn is_stackable_strict(&self) -> bool {
        (self.flags & ITEM_FLAG_STACKABLE_STRICT) != 0
    }
}

/// Textual item template metadata stored alongside `ItemTemplate` in `StaticWorldData`
/// so `ItemTemplate` remains `Copy` while `BackgroundDropResolver` / `ColdKillRewards`
/// can construct item snapshots directly from Rust without scanning `DataCache.items`.
#[derive(Debug, Clone, Default)]
pub struct ItemTextMeta {
    pub name: String,
    pub kind: String,
    pub rank: String,
}

/// Lightweight eager base NPC metadata loaded once for every `DataCache.npcs` row
/// (first-match-wins), serving `npcLevel`, `progressionForFight`, and name matching.
#[derive(Debug, Clone, Default)]
pub struct NpcBaseMeta {
    pub level: f64,
    pub exp_mod: f64,
    pub sp: f64,
    pub has_exact_rewards: bool,
    pub name_lower: String,
}

/// Complete canonical C4 NPC combat skill entry stored once per NPC inside
/// `StaticWorldData`, replacing per-worker `ColdMobAction.mobSkillLists` V8 caches.
#[derive(Debug, Clone)]
pub struct NpcCombatSkill {
    pub self_id: u32,
    pub level: u32,
    pub target_kind: u8,
    pub category: u8,
    pub flags: u16,
    pub vuln_idx: u8,
    pub resist_stat_code: u8,
    pub consumed_mp: f64,
    pub power: f64,
    pub hit_time_ms: f64,
    pub reuse_ms: f64,
    pub distance: f64,
    pub raw_distance: f64,
    pub duration_ms: f64,
    pub magic_level: f64,
    pub level_depend: f64,
    pub eff_level_depend: f64,
    pub base_land_rate: f64,
    pub dot_count: u32,
    pub dot_interval_ms: f64,
    pub dot_damage: f64,
    pub effect_name: String,
    pub resist_stat_name: String,
    pub vuln_stat_name: String,
    /// `[pAtkMul, pDefMul, mAtkMul, mDefMul, pAtkSpdMul, castSpdMul, mCritRateMul]`
    pub buff_muls: [f64; 7],
    /// `[pEvasionRateAdd, pAccuracyCombatAdd, reflectDam]`
    pub buff_adds: [f64; 3],
}

/// Lazily-populated process-shared cold combat extras for an NPC (`max_hp_mul`
/// from `NpcSkills.templateMaxHpMultiplierFor` + full combat skill list).
/// `combat_skills` is stored as `Arc<[NpcCombatSkill]>` so callers can snapshot
/// out of the `RwLock` in O(1) with zero heap allocation before JS callbacks.
#[derive(Debug, Clone)]
pub struct NpcColdRecord {
    pub max_hp_mul: f64,
    pub combat_skills: Arc<[NpcCombatSkill]>,
}

/// Canonical C4 NPC damage skill entry shared between `l2-matchup-core`,
/// `l2-spot-eval-core`, and `l2-world-data`.
#[derive(Debug, Clone, Copy)]
pub struct NpcDamageSkill {
    pub spell: bool,
    pub blow: bool,
    pub rolls_magic_level: bool,
    pub vuln_idx: u8, // 0=none, 1..=9 index into defender_vuln
    pub power: f64,
    pub cast_ms: f64,
    pub reuse_ms: f64,
    pub chance_pct: f64,
    pub magic_level: f64,
    pub level_depend: f64,
}

/// Canonical NPC matchup record shared zero-copy with `l2-matchup-core`.
#[derive(Debug, Clone)]
pub struct NpcMatchupRecord {
    pub huntable: bool,
    pub level: f64,
    pub max_hp: f64,
    pub p_atk: f64,
    pub m_atk: f64,
    pub p_def: f64,
    pub base_p_def: f64,
    pub m_def: f64,
    pub base_m_def: f64,
    pub eff_base_p_def: f64,
    pub eff_base_m_def: f64,
    pub p_def_ratio: f64,
    pub m_def_ratio: f64,
    pub accur: f64,
    pub evasion: f64,
    pub crit_rate: f64,
    pub crit_damage_mul: f64,
    pub m_crit_rate: f64,
    pub dex: f64,
    pub shield_p_def: f64,
    pub shield_rate: f64,
    pub atk_radius: f64,
    pub run_spd: f64,
    pub melee_ms: f64,
    pub melee_only: bool,
    pub is_bow: bool,
    pub undead: bool,
    pub race_idx: u8,
    pub mob_weapon_vuln_idx: u8,
    pub vuln: [f64; NUM_VULNS],
    pub max_vuln: f64,
    pub skills: Vec<NpcDamageSkill>,
}

impl NpcMatchupRecord {
    pub fn unhuntable() -> Self {
        Self {
            huntable: false,
            level: 1.0,
            max_hp: 0.0,
            p_atk: 0.0,
            m_atk: 0.0,
            p_def: 1.0,
            base_p_def: 1.0,
            m_def: 1.0,
            base_m_def: 1.0,
            eff_base_p_def: 1.0,
            eff_base_m_def: 1.0,
            p_def_ratio: 1.0,
            m_def_ratio: 1.0,
            accur: f64::NAN,
            evasion: f64::NAN,
            crit_rate: 0.0,
            crit_damage_mul: 1.0,
            m_crit_rate: 0.0,
            dex: 0.0,
            shield_p_def: 0.0,
            shield_rate: 0.0,
            atk_radius: 0.0,
            run_spd: 0.0,
            melee_ms: 1000.0,
            melee_only: true,
            is_bow: false,
            undead: false,
            race_idx: 0,
            mob_weapon_vuln_idx: 0,
            vuln: [1.0; NUM_VULNS],
            max_vuln: 1.0,
            skills: Vec::new(),
        }
    }
}

/// Companion spot-evaluation & economic reward metadata for a C4 NPC,
/// derived once alongside `NpcMatchupRecord` so `l2-spot-eval-core` never
/// re-packs `MobSpec` or re-scans `NpcSkills`.
#[derive(Debug, Clone, Copy)]
pub struct NpcSpotMeta {
    pub protected_raid: bool,
    pub boss: bool,
    pub p_atk_rnd: f64,
    pub ai_type_code: u8,
    pub spot_exp: f64,
    pub spot_sp: f64,
    pub spell_share: f64,
    pub spell_power: f64,
    pub spell_cast_ms: f64,
    pub spell_magic_level: f64,
    pub spell_level_depend: f64,
}

impl NpcSpotMeta {
    pub fn unhuntable() -> Self {
        Self {
            protected_raid: false,
            boss: false,
            p_atk_rnd: 10.0,
            ai_type_code: AI_TYPE_FIGHTER,
            spot_exp: 0.0,
            spot_sp: 0.0,
            spell_share: 0.0,
            spell_power: 0.0,
            spell_cast_ms: 2000.0,
            spell_magic_level: 1.0,
            spell_level_depend: 0.0,
        }
    }

    /// Derive expected-value spot-eval spell summary directly from canonical
    /// NPC damage skills and raw skill hit times (parity with `SpotValueNativeEvaluator`).
    pub fn from_skills(
        protected_raid: bool,
        boss: bool,
        p_atk_rnd: f64,
        ai_type_code: u8,
        mob_level: f64,
        spot_exp: f64,
        spot_sp: f64,
        skills: &[NpcDamageSkill],
        raw_hit_times: &[f64],
    ) -> Self {
        let mut has_best = false;
        let mut best_power = 0.0_f64;
        let mut best_cast_ms = 2000.0_f64;
        let mut best_magic_level = mob_level;
        let mut best_level_depend = 0.0_f64;

        for (i, sk) in skills.iter().enumerate() {
            if !sk.spell {
                continue;
            }
            let power = if sk.power.is_finite() { sk.power } else { 0.0 };
            if power > 0.0 && (!has_best || power > best_power) {
                has_best = true;
                best_power = power;
                let raw_hit = raw_hit_times.get(i).copied().unwrap_or(0.0);
                let hit_or_default = if raw_hit.is_finite() && raw_hit != 0.0 {
                    raw_hit
                } else {
                    1500.0
                };
                best_cast_ms = hit_or_default.max(250.0);
                best_magic_level = if sk.magic_level.is_finite() && sk.magic_level != 0.0 {
                    sk.magic_level
                } else {
                    mob_level
                };
                best_level_depend = if sk.level_depend.is_finite() {
                    sk.level_depend
                } else {
                    0.0
                };
            }
        }

        let spell_share = if has_best {
            match ai_type_code {
                AI_TYPE_MAGE | AI_TYPE_MYSTIC => 0.75,
                AI_TYPE_PRIEST | AI_TYPE_HEALER => 0.35,
                _ => 0.15,
            }
        } else {
            0.0
        };

        Self {
            protected_raid,
            boss,
            p_atk_rnd: if p_atk_rnd.is_finite() && p_atk_rnd != 0.0 {
                p_atk_rnd
            } else {
                10.0
            },
            ai_type_code,
            spot_exp: if spot_exp.is_finite() && spot_exp > 0.0 {
                spot_exp
            } else {
                0.0
            },
            spot_sp: if spot_sp.is_finite() && spot_sp > 0.0 {
                spot_sp
            } else {
                0.0
            },
            spell_share,
            spell_power: best_power,
            spell_cast_ms: best_cast_ms,
            spell_magic_level: best_magic_level,
            spell_level_depend: best_level_depend,
        }
    }
}

/// Unified canonical NPC entry stored once inside `StaticWorldData`.
#[derive(Debug, Clone)]
pub struct NpcEntry {
    pub self_id: u32,
    pub matchup: NpcMatchupRecord,
    pub spot: NpcSpotMeta,
}

impl NpcEntry {
    pub fn unhuntable(self_id: u32) -> Self {
        Self {
            self_id,
            matchup: NpcMatchupRecord::unhuntable(),
            spot: NpcSpotMeta::unhuntable(),
        }
    }

    /// True iff this NPC is eligible for solo spot-value evaluation
    /// (huntable, not a protected raid/grand boss entity, and `max_hp > 0`).
    #[inline]
    pub fn is_spot_huntable(&self) -> bool {
        self.matchup.huntable
            && !self.spot.protected_raid
            && self.matchup.max_hp.is_finite()
            && self.matchup.max_hp > 0.0
    }
}

/// Single drop or spoil item row inside an NPC reward group.
/// `chance` is a canonical C4 floating-point percentage (`0.0..=100.0`).
#[derive(Debug, Clone, Copy)]
pub struct DropItemEntry {
    pub item_id: u32,
    pub min: u32,
    pub max: u32,
    pub chance: f64,
}

/// Canonical C4 drop or spoil group.
/// - `overall`: exact `Number(group.overall) || 0` used by `GearAcquisitionPlanner` / `ProgressionRates`.
/// - `stream_overall`: `Number(group.overall ?? group.chance ?? 100)` used by `SpotValueTable` drop streams.
#[derive(Debug, Clone)]
pub struct DropGroup {
    pub overall: f64,
    pub stream_overall: f64,
    pub epic: bool,
    pub has_adena: bool,
    pub items: Vec<DropItemEntry>,
}

/// Precomputed per-NPC drop/spoil stream used by `SpotValueTable` stack estimation.
#[derive(Debug, Clone, Copy)]
pub struct NpcDropStream {
    pub item_id: u32,
    pub group_chance: f64,
    pub item_share: f64,
    pub stackable: bool,
    pub is_spoil: bool,
}

/// Rate-adjusted combined drop stream across a spot's kill mix.
#[derive(Debug, Clone, Copy)]
pub struct CombinedDropStream {
    pub chance_per_kill: f64,
    pub stackable: bool,
}

/// Canonical NPC reward table (`rewards` drop groups + `spoils` groups + precomputed streams).
#[derive(Debug, Clone)]
pub struct NpcRewardRecord {
    pub npc_id: u32,
    pub name_lower: String,
    pub rewards: Vec<DropGroup>,
    pub spoils: Vec<DropGroup>,
    pub drop_streams: Vec<NpcDropStream>,
}

/// Raw reward input row passed into `StaticWorldData::with_full_data`.
#[derive(Debug, Clone)]
pub struct RawNpcRewardInput {
    pub npc_id: u32,
    pub name_lower: String,
    pub rewards: Vec<DropGroup>,
    pub spoils: Vec<DropGroup>,
}

/// Canonical C4 experience threshold table (`levels[level - 1]`, `u64` for Lv 80 = 4,200,000,000).
#[derive(Debug, Clone, Default)]
pub struct ExperienceTable {
    pub levels: Vec<u64>,
}

impl ExperienceTable {
    pub fn new(levels: Vec<u64>) -> Self {
        Self { levels }
    }

    #[inline]
    pub fn max_level(&self) -> usize {
        self.levels.len()
    }

    #[inline]
    pub fn exp_for_level(&self, level: u32) -> Option<u64> {
        if level == 0 {
            return None;
        }
        self.levels.get((level - 1) as usize).copied()
    }
}

/// Per-class C4 max HP, MP, and CP curves (`data/Templates/class-vitals.json`).
#[derive(Debug, Clone)]
pub struct ClassVitals {
    pub hp: Vec<f64>,
    pub mp: Vec<f64>,
    pub cp: Vec<f64>,
}

/// C4 per-level base HP and MP regeneration tables (`DataCache.revitalize`, 1-indexed).
#[derive(Debug, Clone, Default)]
pub struct RevitalizeTable {
    pub hp: Vec<f64>,
    pub mp: Vec<f64>,
}

impl RevitalizeTable {
    pub fn new(hp: Vec<f64>, mp: Vec<f64>) -> Self {
        Self { hp, mp }
    }

    #[inline]
    fn lookup(values: &[f64], level: f64) -> f64 {
        if level.is_finite() && level >= 0.0 && level.fract() == 0.0 {
            let v = values.get(level as usize).copied().unwrap_or(0.0);
            if v.is_finite() { v } else { 0.0 }
        } else {
            0.0
        }
    }

    #[inline]
    pub fn hp_at(&self, level: f64) -> f64 {
        Self::lookup(&self.hp, level)
    }

    #[inline]
    pub fn mp_at(&self, level: f64) -> f64 {
        Self::lookup(&self.mp, level)
    }
}

/// Canonical C4 class template row (`DataCache.classTemplates`, first-match-wins).
#[derive(Debug, Clone, Copy, Default)]
pub struct ClassTemplate {
    pub class_id: u32,
    pub race: u32,
    pub base_str: f64,
    pub base_dex: f64,
    pub base_con: f64,
    pub base_int: f64,
    pub base_wit: f64,
    pub base_men: f64,
    pub p_atk: f64,
    pub m_atk: f64,
    pub p_def: f64,
    pub m_def: f64,
    pub crit: f64,
    pub atk_spd: f64,
    pub cast_spd: f64,
    pub run_spd: f64,
}

/// Single learnable rank inside a class's merged cold skill tree entry.
#[derive(Debug, Clone, Copy)]
pub struct SkillTreeRow {
    pub p_level: f64,
    pub skill_level: u32,
    pub passive_valid: bool,
    pub level_missing: bool,
}

/// One skill entry in a class's merged cold lineage skill tree.
#[derive(Debug, Clone)]
pub struct SkillTreeEntry {
    pub self_id: u32,
    pub rows: Vec<SkillTreeRow>,
}

impl SkillTreeEntry {
    /// Exact parity with `ColdSkillTree.learnedTreeRow`: last row with `p_level <= level`.
    #[inline]
    pub fn learned_row(&self, level: f64) -> Option<SkillTreeRow> {
        let mut last = None;
        for &row in &self.rows {
            if row.p_level <= level {
                last = Some(row);
            }
        }
        last
    }
}

/// Spot-level upper-bound aggregate computed directly over `StaticWorldData`.
#[derive(Debug, Clone, Copy)]
pub struct SpotUpperStats {
    pub max_mob_exp: f64,
    pub max_mob_level: f64,
    pub min_mob_hp: f64,
    pub min_mob_p_def: f64,
    pub min_mob_m_def: f64,
    pub max_pull: u32,
    pub max_mob_vuln: f64,
    pub has_all_production: bool,
    pub sum_production: f64,
    pub max_density_mul: f64,
}

/// Process-shareable immutable static C4 world data store with a thread-safe
/// lazily-populated NPC combat table shared zero-copy across all worker threads.
pub struct StaticWorldData {
    id: u64,
    fingerprint: u64,
    items: HashMap<u32, ItemTemplate>,
    item_meta: HashMap<u32, ItemTextMeta>,
    reward_rows: Vec<NpcRewardRecord>,
    reward_index_by_id: HashMap<u32, usize>,
    reward_ordinals_by_name: HashMap<String, Vec<usize>>,
    drop_name_overrides: HashMap<u64, String>,
    npc_base: HashMap<u32, NpcBaseMeta>,
    experience: ExperienceTable,
    class_vitals: HashMap<u32, ClassVitals>,
    revitalize: RevitalizeTable,
    class_templates: HashMap<u32, ClassTemplate>,
    skill_trees: HashMap<u32, Vec<SkillTreeEntry>>,
    npcs: RwLock<HashMap<u32, NpcEntry>>,
    npc_cold: RwLock<HashMap<u32, NpcColdRecord>>,
}

static NEXT_WORLD_DATA_ID: AtomicU64 = AtomicU64::new(1);
static SHARED_WORLD_DATA: RwLock<Vec<Arc<StaticWorldData>>> = RwLock::new(Vec::new());

impl StaticWorldData {
    /// Construct a fresh `StaticWorldData` instance from canonical static tables
    /// (with empty character class/revitalize/skill-tree tables).
    pub fn new(
        fingerprint: u64,
        items: HashMap<u32, ItemTemplate>,
        raw_rewards: Vec<(u32, Vec<DropGroup>, Vec<DropGroup>)>,
        experience: ExperienceTable,
    ) -> Self {
        Self::with_character_data(
            fingerprint,
            items,
            raw_rewards,
            experience,
            HashMap::new(),
            RevitalizeTable::default(),
            HashMap::new(),
            HashMap::new(),
        )
    }

    /// Construct a `StaticWorldData` including process-shared class vitals,
    /// revitalize curves, class templates, and merged cold-lineage skill trees.
    /// Precomputes per-NPC drop/spoil streams using `items` stackability (first-match-wins).
    #[allow(clippy::too_many_arguments)]
    pub fn with_character_data(
        fingerprint: u64,
        items: HashMap<u32, ItemTemplate>,
        raw_rewards: Vec<(u32, Vec<DropGroup>, Vec<DropGroup>)>,
        experience: ExperienceTable,
        class_vitals: HashMap<u32, ClassVitals>,
        revitalize: RevitalizeTable,
        class_templates: HashMap<u32, ClassTemplate>,
        skill_trees: HashMap<u32, Vec<SkillTreeEntry>>,
    ) -> Self {
        let converted = raw_rewards
            .into_iter()
            .map(|(npc_id, rewards, spoils)| RawNpcRewardInput {
                npc_id,
                name_lower: String::new(),
                rewards,
                spoils,
            })
            .collect();
        Self::with_full_data(
            fingerprint,
            items,
            HashMap::new(),
            converted,
            HashMap::new(),
            HashMap::new(),
            experience,
            class_vitals,
            revitalize,
            class_templates,
            skill_trees,
        )
    }

    /// Construct a complete `StaticWorldData` including textual item metadata,
    /// reward name indices, eager NPC base metadata, and character tables.
    #[allow(clippy::too_many_arguments)]
    pub fn with_full_data(
        fingerprint: u64,
        items: HashMap<u32, ItemTemplate>,
        item_meta: HashMap<u32, ItemTextMeta>,
        raw_rewards: Vec<RawNpcRewardInput>,
        drop_name_overrides: HashMap<u64, String>,
        npc_base: HashMap<u32, NpcBaseMeta>,
        experience: ExperienceTable,
        class_vitals: HashMap<u32, ClassVitals>,
        revitalize: RevitalizeTable,
        class_templates: HashMap<u32, ClassTemplate>,
        skill_trees: HashMap<u32, Vec<SkillTreeEntry>>,
    ) -> Self {
        let mut reward_rows: Vec<NpcRewardRecord> = Vec::with_capacity(raw_rewards.len());
        let mut reward_index_by_id: HashMap<u32, usize> = HashMap::with_capacity(raw_rewards.len());
        let mut reward_ordinals_by_name: HashMap<String, Vec<usize>> =
            HashMap::with_capacity(raw_rewards.len());
        for (ordinal, row) in raw_rewards.into_iter().enumerate() {
            let RawNpcRewardInput {
                npc_id,
                name_lower,
                rewards: drop_groups,
                spoils: spoil_groups,
            } = row;
            // Index all non-empty rows by normalized name with exact source ordinal
            // (matching `SourceCatalog.rewardRowsForName`), even when a `selfId` repeats.
            if (!drop_groups.is_empty() || !spoil_groups.is_empty()) && !name_lower.is_empty() {
                reward_ordinals_by_name
                    .entry(name_lower.clone())
                    .or_default()
                    .push(ordinal);
            }
            // Preserve first-match-wins semantics (`ItemTemplateIndex.find`) for ID lookup
            // while retaining every source row at its exact ordinal for name-alias resolution.
            let is_first = !reward_index_by_id.contains_key(&npc_id);
            let drop_streams = if is_first {
                reward_index_by_id.insert(npc_id, ordinal);
                build_drop_streams(&drop_groups, &spoil_groups, &items)
            } else {
                Vec::new()
            };
            reward_rows.push(NpcRewardRecord {
                npc_id,
                name_lower,
                rewards: drop_groups,
                spoils: spoil_groups,
                drop_streams,
            });
        }
        Self {
            id: NEXT_WORLD_DATA_ID.fetch_add(1, Ordering::Relaxed),
            fingerprint,
            items,
            item_meta,
            reward_rows,
            reward_index_by_id,
            reward_ordinals_by_name,
            drop_name_overrides,
            npc_base,
            experience,
            class_vitals,
            revitalize,
            class_templates,
            skill_trees,
            npcs: RwLock::new(HashMap::with_capacity(2048)),
            npc_cold: RwLock::new(HashMap::with_capacity(2048)),
        }
    }

    #[inline]
    pub fn class_vitals_len(&self) -> usize {
        self.class_vitals.len()
    }

    #[inline]
    pub fn get_class_vitals(&self, class_id: u32) -> Option<&ClassVitals> {
        self.class_vitals.get(&class_id)
    }

    #[inline]
    pub fn revitalize(&self) -> &RevitalizeTable {
        &self.revitalize
    }

    #[inline]
    pub fn class_templates_len(&self) -> usize {
        self.class_templates.len()
    }

    #[inline]
    pub fn get_class_template(&self, class_id: u32) -> Option<&ClassTemplate> {
        self.class_templates.get(&class_id)
    }

    #[inline]
    pub fn skill_trees_len(&self) -> usize {
        self.skill_trees.len()
    }

    /// Exact parity with `ColdSkillTree.treeSkillLevel(classId, level, skillId)`.
    pub fn tree_skill_level(&self, class_id: u32, level: f64, skill_id: u32) -> u32 {
        let Some(entries) = self.skill_trees.get(&class_id) else {
            return 0;
        };
        let lv = if level.is_finite() { level } else { 0.0 };
        for entry in entries {
            if entry.self_id == skill_id {
                return entry.learned_row(lv).map(|r| r.skill_level).unwrap_or(0);
            }
        }
        0
    }

    /// Collect all learned passive `(self_id, skill_level)` pairs for `class_id` at `level`
    /// in exact `ColdCombatProfile.skillsFromTree` order without JS allocations.
    pub fn tree_passives_into(
        &self,
        class_id: u32,
        level: f64,
        out_ids: &mut Vec<u32>,
        out_levels: &mut Vec<u32>,
    ) {
        out_ids.clear();
        out_levels.clear();
        let Some(entries) = self.skill_trees.get(&class_id) else {
            return;
        };
        let lv = if level.is_finite() { level } else { 0.0 };
        for entry in entries {
            if let Some(row) = entry.learned_row(lv) {
                if row.passive_valid {
                    out_ids.push(entry.self_id);
                    out_levels.push(if row.level_missing { 1 } else { row.skill_level });
                }
            }
        }
    }

    #[inline]
    pub fn instance_id(&self) -> u64 {
        self.id
    }

    #[inline]
    pub fn fingerprint(&self) -> u64 {
        self.fingerprint
    }

    #[inline]
    pub fn items_len(&self) -> usize {
        self.items.len()
    }

    #[inline]
    pub fn rewards_len(&self) -> usize {
        self.reward_index_by_id.len()
    }

    #[inline]
    pub fn reward_rows_len(&self) -> usize {
        self.reward_rows.len()
    }

    #[inline]
    pub fn experience(&self) -> &ExperienceTable {
        &self.experience
    }

    #[inline]
    pub fn get_item(&self, item_id: u32) -> Option<&ItemTemplate> {
        self.items.get(&item_id)
    }

    #[inline]
    pub fn get_item_meta(&self, item_id: u32) -> Option<&ItemTextMeta> {
        self.item_meta.get(&item_id)
    }

    #[inline]
    pub fn get_npc_base(&self, npc_id: u32) -> Option<&NpcBaseMeta> {
        self.npc_base.get(&npc_id)
    }

    #[inline]
    pub fn npc_base_len(&self) -> usize {
        self.npc_base.len()
    }

    #[inline]
    pub fn reward_ordinals_for_name(&self, name_lower: &str) -> &[usize] {
        self.reward_ordinals_by_name
            .get(name_lower)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    #[inline]
    pub fn get_reward_ordinal(&self, npc_id: u32) -> Option<usize> {
        self.reward_index_by_id.get(&npc_id).copied()
    }

    #[inline]
    pub fn get_reward_by_ordinal(&self, ordinal: usize) -> Option<&NpcRewardRecord> {
        self.reward_rows.get(ordinal)
    }

    #[inline]
    pub fn drop_name_override(
        &self,
        reward_ordinal: usize,
        is_spoil: bool,
        group_idx: usize,
        item_idx: usize,
    ) -> Option<&str> {
        let ord_u32 = u32::try_from(reward_ordinal).ok()?;
        let key = drop_name_override_key(ord_u32, is_spoil, group_idx, item_idx)?;
        self.drop_name_overrides.get(&key).map(String::as_str)
    }

    #[inline]
    pub fn read_npc_cold(&self) -> RwLockReadGuard<'_, HashMap<u32, NpcColdRecord>> {
        self.npc_cold.read().unwrap_or_else(|e| e.into_inner())
    }

    pub fn has_npc_cold(&self, npc_id: u32) -> bool {
        self.read_npc_cold().contains_key(&npc_id)
    }

    pub fn register_npc_cold(
        &self,
        npc_id: u32,
        record: NpcColdRecord,
    ) -> Result<(), &'static str> {
        let mut guard = self.npc_cold.write().unwrap_or_else(|e| e.into_inner());
        if guard.len() >= MAX_WORLD_NPCS && !guard.contains_key(&npc_id) {
            return Err("npc_cold table exceeds MAX_WORLD_NPCS");
        }
        guard.insert(npc_id, record);
        Ok(())
    }

    /// Matches JS `tmpl?.etc?.stackable !== false`: unknown items default to stackable.
    #[inline]
    pub fn is_item_stackable(&self, item_id: u32) -> bool {
        self.items
            .get(&item_id)
            .map(ItemTemplate::is_stackable)
            .unwrap_or(true)
    }

    #[inline]
    pub fn get_reward(&self, npc_id: u32) -> Option<&NpcRewardRecord> {
        self.reward_index_by_id
            .get(&npc_id)
            .and_then(|&ord| self.reward_rows.get(ord))
    }

    /// Registers or replaces the drop/spoil groups for one NPC id.
    ///
    /// Production worlds build reward rows through [`with_full_data`]; this
    /// entry point lets isolated tests and custom worlds install a deterministic
    /// reward table without rebuilding the whole catalog.
    pub fn register_reward(&mut self, npc_id: u32, rewards: Vec<DropGroup>, spoils: Vec<DropGroup>) {
        let drop_streams = build_drop_streams(&rewards, &spoils, &self.items);
        if let Some(&ordinal) = self.reward_index_by_id.get(&npc_id) {
            if let Some(row) = self.reward_rows.get_mut(ordinal) {
                row.rewards = rewards;
                row.spoils = spoils;
                row.drop_streams = drop_streams;
                return;
            }
        }
        let ordinal = self.reward_rows.len();
        self.reward_rows.push(NpcRewardRecord {
            npc_id,
            name_lower: String::new(),
            rewards,
            spoils,
            drop_streams,
        });
        self.reward_index_by_id.insert(npc_id, ordinal);
    }

    #[inline]
    pub fn read_npcs(&self) -> RwLockReadGuard<'_, HashMap<u32, NpcEntry>> {
        self.npcs.read().unwrap_or_else(|e| e.into_inner())
    }

    pub fn npc_len(&self) -> usize {
        self.read_npcs().len()
    }

    pub fn has_npc(&self, self_id: u32) -> bool {
        self.read_npcs().contains_key(&self_id)
    }

    /// Filter a batch of requested NPC IDs down to those not yet populated in `npcs`,
    /// preserving order and deduplicating. Acquires the read lock only once.
    pub fn missing_npc_ids(&self, self_ids: &[u32]) -> Vec<u32> {
        let guard = self.read_npcs();
        let mut missing = Vec::new();
        for &sid in self_ids {
            if sid == UNKNOWN_NPC_SENTINEL || guard.contains_key(&sid) {
                continue;
            }
            if !missing.contains(&sid) {
                missing.push(sid);
            }
        }
        missing
    }

    pub fn register_npc(&self, entry: NpcEntry) -> Result<(), &'static str> {
        let mut guard = self.npcs.write().unwrap_or_else(|e| e.into_inner());
        if guard.len() >= MAX_WORLD_NPCS && !guard.contains_key(&entry.self_id) {
            return Err("npc table exceeds MAX_WORLD_NPCS");
        }
        guard.insert(entry.self_id, entry);
        Ok(())
    }

    pub fn register_unhuntable(&self, self_id: u32) -> Result<(), &'static str> {
        let mut guard = self.npcs.write().unwrap_or_else(|e| e.into_inner());
        if guard.len() >= MAX_WORLD_NPCS && !guard.contains_key(&self_id) {
            return Err("npc table exceeds MAX_WORLD_NPCS");
        }
        guard.insert(self_id, NpcEntry::unhuntable(self_id));
        Ok(())
    }

    /// Combine stackable and non-stackable drop/spoil streams across a spot's kill mix.
    /// Preserves exact insertion-order deduplication (`1 - (1 - p1)(1 - p2)`) and
    /// `MAX_DROP_STREAMS` cap matching `SpotValueNativeEvaluator.buildCombinedDropStreams`.
    pub fn combine_drop_streams(
        &self,
        kill_mix_pairs: &[f64],
        drop_rate: f64,
        spoil_rate: f64,
        db_factor: f64,
        max_streams: usize,
    ) -> Vec<CombinedDropStream> {
        let cap = max_streams.min(MAX_DROP_STREAMS);
        if cap == 0 || kill_mix_pairs.len() < 2 {
            return Vec::new();
        }
        let d_rate = if drop_rate.is_finite() && drop_rate > 0.0 {
            drop_rate
        } else {
            0.0
        };
        let s_rate = if spoil_rate.is_finite() && spoil_rate > 0.0 {
            spoil_rate
        } else {
            0.0
        };
        let db = if db_factor.is_finite() && db_factor > 0.0 {
            db_factor
        } else {
            0.0
        };
        if !(db > 0.0) || (!(d_rate > 0.0) && !(s_rate > 0.0)) {
            return Vec::new();
        }

        let mut stackable_idx: HashMap<u32, usize> = HashMap::new();
        let mut stackable_probs: Vec<f64> = Vec::new();
        let mut non_stackable: Vec<f64> = Vec::new();

        for chunk in kill_mix_pairs.chunks_exact(2) {
            let raw_id = chunk[0];
            let share = chunk[1];
            if !raw_id.is_finite() || raw_id < 0.0 || raw_id > (u32::MAX as f64) {
                continue;
            }
            if !share.is_finite() || !(share > 0.0) {
                continue;
            }
            let npc_id = raw_id as u32;
            let Some(reward) = self.get_reward(npc_id) else {
                continue;
            };
            for s in &reward.drop_streams {
                let rate = if s.is_spoil { s_rate } else { d_rate };
                if !(rate > 0.0) {
                    continue;
                }
                let capped_group = (s.group_chance * rate * db).min(1.0);
                let eff_chance = capped_group * s.item_share * share;
                if !eff_chance.is_finite() || !(eff_chance > 0.0) {
                    continue;
                }
                if s.stackable {
                    if let Some(&idx) = stackable_idx.get(&s.item_id) {
                        let prev = stackable_probs[idx];
                        stackable_probs[idx] = 1.0 - (1.0 - prev) * (1.0 - eff_chance.min(1.0));
                    } else {
                        let idx = stackable_probs.len();
                        stackable_idx.insert(s.item_id, idx);
                        stackable_probs.push(eff_chance.min(1.0));
                    }
                } else if non_stackable.len() < cap {
                    non_stackable.push(eff_chance);
                }
            }
        }

        let total = (stackable_probs.len() + non_stackable.len()).min(cap);
        let mut combined = Vec::with_capacity(total);
        for p in stackable_probs {
            if combined.len() >= cap {
                break;
            }
            combined.push(CombinedDropStream {
                chance_per_kill: p,
                stackable: true,
            });
        }
        for p in non_stackable {
            if combined.len() >= cap {
                break;
            }
            combined.push(CombinedDropStream {
                chance_per_kill: p,
                stackable: false,
            });
        }
        combined
    }

    /// Compute spot upper-bound aggregates over packed spot entries directly from `self.npcs`.
    /// Acquires `self.npcs` read lock once for the entire spot.
    #[allow(clippy::too_many_arguments)]
    pub fn compute_spot_upper_stats(
        &self,
        entry_self_ids: &[u32],
        entry_counts: &[f64],
        entry_productions: &[f64],
        pull_starts: &[u32],
        pull_lens: &[u32],
        pull_sizes: &[u32],
        pull_parts: &[f64],
    ) -> SpotUpperStats {
        let n = entry_self_ids.len();
        let npcs = self.read_npcs();

        let mut max_exp = 0.0_f64;
        let mut max_lvl = 1.0_f64;
        let mut min_hp = f64::INFINITY;
        let mut min_p_def = f64::INFINITY;
        let mut min_m_def = f64::INFINITY;
        let mut max_pull: u32 = 1;
        let mut max_vuln = 1.0_f64;
        let mut has_all_production = n > 0;
        let mut sum_production = 0.0_f64;
        let mut total_entry_count = 0.0_f64;
        let mut max_admitted_count = 0.0_f64;

        for i in 0..n {
            let raw_count = entry_counts.get(i).copied().unwrap_or(1.0);
            let count = if raw_count.is_finite() && raw_count > 1.0 {
                raw_count
            } else {
                1.0
            };
            total_entry_count += count;

            let p_start = pull_starts.get(i).copied().unwrap_or(0) as usize;
            let p_len = pull_lens.get(i).copied().unwrap_or(0) as usize;
            let mut pull_part_sum = 0.0_f64;
            let mut entry_max_pull: u32 = 1;
            if p_len > 0 && p_start.saturating_add(p_len) <= pull_sizes.len() {
                for off in 0..p_len {
                    let idx = p_start + off;
                    let sz = pull_sizes[idx].clamp(1, 32);
                    if sz > entry_max_pull {
                        entry_max_pull = sz;
                    }
                    let part = pull_parts.get(idx).copied().unwrap_or(0.0);
                    if part.is_finite() && part > 0.0 {
                        pull_part_sum += part;
                    }
                }
            }
            let max_share = pull_part_sum.max(1.0);
            max_admitted_count += count * max_share;

            let prod = entry_productions.get(i).copied().unwrap_or(f64::NAN);
            if prod.is_finite() && prod > 0.0 {
                sum_production += prod * max_share;
            } else {
                has_all_production = false;
            }

            let sid = entry_self_ids[i];
            if sid == UNKNOWN_NPC_SENTINEL {
                continue;
            }
            let Some(entry) = npcs.get(&sid) else {
                continue;
            };
            if !entry.is_spot_huntable() {
                continue;
            }
            if entry_max_pull > max_pull {
                max_pull = entry_max_pull;
            }
            if entry.spot.spot_exp > max_exp {
                max_exp = entry.spot.spot_exp;
            }
            if entry.matchup.level > max_lvl {
                max_lvl = entry.matchup.level;
            }
            if entry.matchup.max_hp < min_hp {
                min_hp = entry.matchup.max_hp;
            }
            let p_def = if entry.matchup.p_def.is_finite() && entry.matchup.p_def > 1.0 {
                entry.matchup.p_def
            } else {
                1.0
            };
            let m_def = if entry.matchup.m_def.is_finite() && entry.matchup.m_def > 1.0 {
                entry.matchup.m_def
            } else {
                1.0
            };
            if p_def < min_p_def {
                min_p_def = p_def;
            }
            if m_def < min_m_def {
                min_m_def = m_def;
            }
            if entry.matchup.max_vuln > max_vuln {
                max_vuln = entry.matchup.max_vuln;
            }
        }

        let max_density_mul = if total_entry_count > 0.0 {
            (max_admitted_count / total_entry_count).max(1.0)
        } else {
            1.0
        };

        SpotUpperStats {
            max_mob_exp: max_exp,
            max_mob_level: max_lvl,
            min_mob_hp: if min_hp.is_finite() && min_hp > 0.0 {
                min_hp
            } else {
                1.0
            },
            min_mob_p_def: if min_p_def.is_finite() && min_p_def > 0.0 {
                min_p_def
            } else {
                1.0
            },
            min_mob_m_def: if min_m_def.is_finite() && min_m_def > 0.0 {
                min_m_def
            } else {
                1.0
            },
            max_pull,
            max_mob_vuln: max_vuln,
            has_all_production,
            sum_production,
            max_density_mul,
        }
    }
}

/// Build per-NPC drop/spoil streams matching `SpotValueNativeEvaluator.getNpcDropStreams`.
pub fn build_drop_streams(
    rewards: &[DropGroup],
    spoils: &[DropGroup],
    items: &HashMap<u32, ItemTemplate>,
) -> Vec<NpcDropStream> {
    let mut streams = Vec::new();
    let is_stackable = |item_id: u32| -> bool {
        items
            .get(&item_id)
            .map(ItemTemplate::is_stackable)
            .unwrap_or(true)
    };

    // Drops first, then spoils (exact order of JS `for (const kind of ['drop', 'spoil'])`).
    for group in rewards {
        if group.items.is_empty() {
            continue;
        }
        let group_chance = (group.stream_overall / 100.0).clamp(0.0, 1.0);
        if !(group_chance > 0.0) {
            continue;
        }
        let mut total_weight = 0.0_f64;
        for item in &group.items {
            if item.chance.is_finite() && item.chance > 0.0 {
                total_weight += item.chance;
            }
        }
        if !(total_weight > 0.0) {
            continue;
        }
        for item in &group.items {
            if item.item_id == ADENA_ITEM_ID {
                continue;
            }
            let weight = if item.chance.is_finite() && item.chance > 0.0 {
                item.chance
            } else {
                0.0
            };
            let item_share = weight / total_weight;
            if !(item_share > 0.0) {
                continue;
            }
            streams.push(NpcDropStream {
                item_id: item.item_id,
                group_chance,
                item_share,
                stackable: is_stackable(item.item_id),
                is_spoil: false,
            });
        }
    }

    for group in spoils {
        if group.items.is_empty() {
            continue;
        }
        let group_chance = (group.stream_overall / 100.0).clamp(0.0, 1.0);
        if !(group_chance > 0.0) {
            continue;
        }
        for item in &group.items {
            if item.item_id == ADENA_ITEM_ID {
                continue;
            }
            let item_chance = if item.chance.is_finite() {
                (item.chance / 100.0).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let p = group_chance * item_chance;
            if !(p > 0.0) {
                continue;
            }
            streams.push(NpcDropStream {
                item_id: item.item_id,
                group_chance: p,
                item_share: 1.0,
                stackable: is_stackable(item.item_id),
                is_spoil: true,
            });
        }
    }

    streams
}

/// Attach to a process-wide shared `Arc<StaticWorldData>` if already published
/// with the exact matching 64-bit canonical datapack + hook fingerprint.
pub fn try_attach_shared(fingerprint: u64) -> Option<Arc<StaticWorldData>> {
    let guard = SHARED_WORLD_DATA.read().unwrap_or_else(|e| e.into_inner());
    guard
        .iter()
        .find(|w| w.fingerprint == fingerprint)
        .map(Arc::clone)
}

/// Publish `world` into the bounded process-wide shared store (`MAX_SHARED_WORLDS`).
/// If another thread already published an instance with the exact same `fingerprint`,
/// returns the existing shared `Arc` so all matching worker threads converge onto one
/// single immutable allocation. Distinct fingerprints coexist up to `MAX_SHARED_WORLDS`
/// so a monkey-patched test worker booting first cannot block clean workers from sharing.
pub fn publish_shared(world: Arc<StaticWorldData>) -> Arc<StaticWorldData> {
    let mut guard = SHARED_WORLD_DATA.write().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = guard.iter().find(|w| w.fingerprint == world.fingerprint) {
        return Arc::clone(existing);
    }
    if guard.len() < MAX_SHARED_WORLDS {
        guard.push(Arc::clone(&world));
    }
    world
}

/// Clear the process-wide shared `StaticWorldData` store (intended for tests).
pub fn clear_shared() {
    let mut guard = SHARED_WORLD_DATA.write().unwrap_or_else(|e| e.into_inner());
    guard.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_item(self_id: u32, price: f64, stackable: bool) -> ItemTemplate {
        ItemTemplate {
            self_id,
            price,
            mass: 10.0,
            p_atk: 0.0,
            p_atk_rnd: 0.0,
            m_atk: 0.0,
            p_def: 0.0,
            m_def: 0.0,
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
            slot: 0,
            rank_code: ITEM_RANK_NONE,
            soulshots: 0,
            spiritshots: 0,
            flags: if stackable { ITEM_FLAG_STACKABLE } else { 0 },
        }
    }

    fn sample_npc(self_id: u32, level: f64, max_hp: f64, exp: f64, protected_raid: bool) -> NpcEntry {
        let mut matchup = NpcMatchupRecord::unhuntable();
        matchup.huntable = true;
        matchup.level = level;
        matchup.max_hp = max_hp;
        matchup.p_def = 200.0;
        matchup.m_def = 150.0;
        matchup.max_vuln = 1.2;
        let skills = vec![
            NpcDamageSkill {
                spell: true,
                blow: false,
                rolls_magic_level: true,
                vuln_idx: 4,
                power: 45.0,
                cast_ms: 1400.0,
                reuse_ms: 5000.0,
                chance_pct: 25.0,
                magic_level: 0.0,
                level_depend: 1.0,
            },
            NpcDamageSkill {
                spell: true,
                blow: false,
                rolls_magic_level: true,
                vuln_idx: 4,
                power: 80.0,
                cast_ms: 1800.0,
                reuse_ms: 6000.0,
                chance_pct: 25.0,
                magic_level: 42.0,
                level_depend: 2.0,
            },
        ];
        let spot = NpcSpotMeta::from_skills(
            protected_raid,
            protected_raid,
            10.0,
            AI_TYPE_MAGE,
            level,
            exp,
            exp * 0.1,
            &skills,
            &[1200.0, 2000.0],
        );
        matchup.skills = skills;
        NpcEntry {
            self_id,
            matchup,
            spot,
        }
    }

    #[test]
    fn drop_streams_exclude_adena_keep_over_100_groups_and_deduplicate_stackables() {
        let mut items = HashMap::new();
        items.insert(1864, sample_item(1864, 50.0, true)); // Stem (stackable)
        items.insert(129, sample_item(129, 50000.0, false)); // Sword (non-stackable)
        // First-match-wins check: duplicate reward entry for npc 20100 must not overwrite first.
        let world = StaticWorldData::new(
            42,
            items,
            vec![
                (
                    20100,
                    vec![
                        DropGroup {
                            overall: 120.0, // >100% preserved in raw group, clamped in stream
                            stream_overall: 120.0,
                            epic: false,
                            has_adena: true,
                            items: vec![
                                DropItemEntry { item_id: 57, min: 100, max: 200, chance: 70.0 },
                                DropItemEntry { item_id: 1864, min: 1, max: 1, chance: 30.0 },
                            ],
                        },
                        DropGroup {
                            overall: 10.0,
                            stream_overall: 10.0,
                            epic: true,
                            has_adena: false,
                            items: vec![
                                DropItemEntry { item_id: 129, min: 1, max: 1, chance: 100.0 },
                            ],
                        },
                    ],
                    vec![DropGroup {
                        overall: 100.0,
                        stream_overall: 100.0,
                        epic: false,
                        has_adena: false,
                        items: vec![
                            DropItemEntry { item_id: 1864, min: 1, max: 2, chance: 50.0 },
                        ],
                    }],
                ),
                (
                    20100,
                    vec![], // duplicate row: must be ignored (first-match-wins)
                    vec![],
                ),
            ],
            ExperienceTable::new(vec![0, 68, 4_200_000_000]),
        );

        let reward = world.get_reward(20100).unwrap();
        assert_eq!(reward.rewards.len(), 2);
        assert_eq!(reward.rewards[0].overall, 120.0, "raw >100 overall preserved");
        assert!(reward.rewards[1].epic, "epic flag preserved");
        assert_eq!(reward.drop_streams.len(), 3, "Adena excluded; 1864 drop + 129 drop + 1864 spoil");

        // Verify combined drop streams deduplicate stackable 1864 across drop & spoil:
        // drop 1864: group=1.0, share=0.3 -> p_drop = 0.3
        // spoil 1864: group=0.5, share=1.0 -> p_spoil = 0.5
        // combined = 1 - (1 - 0.3) * (1 - 0.5) = 0.65
        // non-stack 129: group=0.1, share=1.0 -> 0.1
        let combined = world.combine_drop_streams(&[20100.0, 1.0], 1.0, 1.0, 1.0, MAX_DROP_STREAMS);
        assert_eq!(combined.len(), 2);
        assert!(combined[0].stackable);
        assert!((combined[0].chance_per_kill - 0.65).abs() < 1e-12);
        assert!(!combined[1].stackable);
        assert!((combined[1].chance_per_kill - 0.10).abs() < 1e-12);

        // Experience table u64 Lv 80 threshold check (no 32-bit overflow).
        assert_eq!(world.experience().exp_for_level(3), Some(4_200_000_000));
        assert_eq!(world.experience().exp_for_level(0), None);
    }

    #[test]
    fn npc_spot_meta_and_spot_upper_stats_exclude_protected_raids() {
        let world = StaticWorldData::new(99, HashMap::new(), vec![], ExperienceTable::default());
        let mob = sample_npc(20100, 40.0, 1500.0, 3200.0, false);
        let raid = sample_npc(25001, 45.0, 200000.0, 999999.0, true);
        assert!(mob.is_spot_huntable());
        assert!(!raid.is_spot_huntable(), "protected raid excluded from solo spot-eval");
        assert!(raid.matchup.huntable, "raid remains huntable for matchup checks");
        assert_eq!(mob.spot.spell_share, 0.75);
        assert_eq!(mob.spot.spell_power, 80.0);
        assert_eq!(mob.spot.spell_cast_ms, 2000.0);
        assert_eq!(mob.spot.spell_magic_level, 42.0);
        assert_eq!(mob.spot.spell_level_depend, 2.0);

        world.register_npc(mob).unwrap();
        world.register_npc(raid).unwrap();
        assert_eq!(world.missing_npc_ids(&[20100, 25001, 0, 20101, 20101, UNKNOWN_NPC_SENTINEL]), vec![0, 20101]);

        let upper = world.compute_spot_upper_stats(
            &[20100, 25001],
            &[4.0, 1.0],
            &[120.0, 10.0],
            &[0, 1],
            &[1, 1],
            &[2, 1],
            &[1.0, 1.0],
        );
        assert_eq!(upper.max_mob_exp, 3200.0, "raid exp must not leak into solo upper bound");
        assert_eq!(upper.max_mob_level, 40.0);
        assert_eq!(upper.min_mob_hp, 1500.0);
        assert_eq!(upper.min_mob_p_def, 200.0);
        assert_eq!(upper.min_mob_m_def, 150.0);
        assert_eq!(upper.max_pull, 2);
        assert!((upper.max_mob_vuln - 1.2).abs() < 1e-12);
        assert!(upper.has_all_production);
        assert!((upper.sum_production - 130.0).abs() < 1e-12);
    }

    #[test]
    fn shared_world_deduplicates_matching_fingerprint_across_threads() {
        clear_shared();
        let fp = 0xCAFE_BABE_1234_5678;
        assert!(try_attach_shared(fp).is_none());
        let w1 = Arc::new(StaticWorldData::new(fp, HashMap::new(), vec![], ExperienceTable::default()));
        let w2 = Arc::new(StaticWorldData::new(fp, HashMap::new(), vec![], ExperienceTable::default()));
        let pub1 = publish_shared(Arc::clone(&w1));
        let pub2 = publish_shared(Arc::clone(&w2));
        assert_eq!(pub1.instance_id(), pub2.instance_id(), "same fingerprint converges to one Arc");
        let attached = try_attach_shared(fp).expect("shared world attached");
        assert_eq!(attached.instance_id(), pub1.instance_id());
        assert!(try_attach_shared(fp ^ 1).is_none(), "different fingerprint must not attach");

        // Cross-thread visibility of lazily registered NPC inside shared Arc.
        let handle = std::thread::spawn({
            let shared = Arc::clone(&attached);
            move || {
                shared.register_npc(sample_npc(20777, 50.0, 2500.0, 4100.0, false)).unwrap();
            }
        });
        handle.join().unwrap();
        assert!(pub1.has_npc(20777), "NPC registered on worker thread is visible to main Arc");
        clear_shared();
    }

    #[test]
    fn character_tables_and_skill_tree_queries_match_c4_semantics() {
        let mut class_vitals = HashMap::new();
        class_vitals.insert(
            12,
            ClassVitals {
                hp: vec![100.0, 120.0],
                mp: vec![50.0, 65.0],
                cp: vec![40.0, 48.0],
            },
        );
        let revitalize = RevitalizeTable::new(vec![0.0, 2.0, 2.05], vec![0.0, 0.9, 0.95]);
        let mut class_templates = HashMap::new();
        class_templates.insert(
            12,
            ClassTemplate {
                class_id: 12,
                race: 0,
                base_str: 22.0,
                base_dex: 21.0,
                base_con: 27.0,
                base_int: 41.0,
                base_wit: 20.0,
                base_men: 39.0,
                p_atk: 3.0,
                m_atk: 6.0,
                p_def: 54.0,
                m_def: 41.0,
                crit: 40.0,
                atk_spd: 300.0,
                cast_spd: 333.0,
                run_spd: 120.0,
            },
        );
        let mut skill_trees = HashMap::new();
        skill_trees.insert(
            12,
            vec![
                SkillTreeEntry {
                    self_id: 214,
                    rows: vec![SkillTreeRow {
                        p_level: 20.0,
                        skill_level: 1,
                        passive_valid: true,
                        level_missing: false,
                    }],
                },
                SkillTreeEntry {
                    self_id: 1297,
                    rows: vec![
                        SkillTreeRow {
                            p_level: 40.0,
                            skill_level: 1,
                            passive_valid: true,
                            level_missing: false,
                        },
                        SkillTreeRow {
                            p_level: 48.0,
                            skill_level: 2,
                            passive_valid: true,
                            level_missing: false,
                        },
                    ],
                },
                SkillTreeEntry {
                    self_id: 172,
                    rows: vec![
                        SkillTreeRow {
                            p_level: 5.0,
                            skill_level: 1,
                            passive_valid: false,
                            level_missing: false,
                        },
                        SkillTreeRow {
                            p_level: 20.0,
                            skill_level: 2,
                            passive_valid: false,
                            level_missing: false,
                        },
                    ],
                },
                SkillTreeEntry {
                    self_id: 9001,
                    rows: vec![SkillTreeRow {
                        p_level: 1.0,
                        skill_level: 0,
                        passive_valid: true,
                        level_missing: true,
                    }],
                },
            ],
        );

        let world = StaticWorldData::with_character_data(
            777,
            HashMap::new(),
            vec![],
            ExperienceTable::default(),
            class_vitals,
            revitalize,
            class_templates,
            skill_trees,
        );

        assert_eq!(world.class_vitals_len(), 1);
        assert_eq!(world.get_class_vitals(12).unwrap().mp[1], 65.0);
        assert_eq!(world.revitalize().hp_at(2.0), 2.05);
        assert_eq!(world.revitalize().mp_at(1.0), 0.9);
        assert_eq!(world.revitalize().mp_at(1.5), 0.0, "non-integer level yields 0");
        assert_eq!(world.revitalize().mp_at(99.0), 0.0, "out-of-bounds level yields 0");
        assert_eq!(world.get_class_template(12).unwrap().run_spd, 120.0);
        assert_eq!(world.tree_skill_level(12, 19.0, 172), 1);
        assert_eq!(world.tree_skill_level(12, 20.0, 172), 2);
        assert_eq!(world.tree_skill_level(12, 50.0, 1297), 2);
        assert_eq!(world.tree_skill_level(12, 50.0, 9999), 0);
        assert_eq!(world.tree_skill_level(12, 50.0, 9001), 0, "non-finite level yields 0 in tree_skill_level");
        assert!(world.get_class_template(UNKNOWN_CLASS_SENTINEL).is_none());

        let mut ids = Vec::new();
        let mut lvs = Vec::new();
        world.tree_passives_into(12, 45.0, &mut ids, &mut lvs);
        assert_eq!(ids, vec![214, 1297, 9001]);
        assert_eq!(lvs, vec![1, 1, 1], "level_missing falls back to 1 in tree_passives_into");
        world.tree_passives_into(12, 50.0, &mut ids, &mut lvs);
        assert_eq!(ids, vec![214, 1297, 9001]);
        assert_eq!(lvs, vec![1, 2, 1]);
    }
}
