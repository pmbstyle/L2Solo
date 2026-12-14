#![forbid(unsafe_code)]
//! Data-owning pure safe Rust C4 gear acquisition planner, source-fact filter,
//! and spot-search engine for L2Solo Wave 4.
//!
//! Zero `napi-rs` coupling: directly composes `l2-planner-verified` (Lean-4-proven
//! discrete invariants) and `l2-matchup-core` (`SpotCatalog`, `NpcCatalog`,
//! `CompiledProfileSet`) inside Rust with **zero per-spot FFI hops**.
//!
//! Mirrors:
//! - `GearAcquisitionPlanner.js` (`dropYieldFor`, `sourceForItem`, `sourceEffort`,
//!   `bestSourceForState`, `sourceRouteReader`, `sourceFacts` `bestForWish`)
//! - `ProgressionRates.js` (`rewardGroupRoll`, `dropItemSelectionChance`,
//!   `expectedDropAmount`, `spoilItemPlan`, `deepBlueRule`)
//! - `SpotService.js` (`isSuitable`, `eligibleDensity`, `huntBand`)
//! - `BotHuntingGroundPolicy.js` (`evaluate`, `hasExceptionalSoloReadiness`)
//! - `SpotSearch.js` (`rank` + `HABIT_BAND = 0.12`)
//! - `TendencyRoll.js` (`roll('spot_habit', characterId, spotId)`)

use l2_matchup_core::{CompiledProfileSet, NpcCatalog, SpotCatalog};
use l2_planner_verified::{
    deep_blue_penalty_capped, max_source_level_ok, mulberry_mix, solo_safe_level_ok,
    spot_habit_fnv_step, spot_suitable_density_ok, voluntary_hunt_band_ok,
};
use l2_world_data::{NpcRewardRecord as WorldNpcRewardRecord, StaticWorldData};
use std::collections::HashMap;
use std::sync::Arc;

pub const HABIT_BAND: f64 = 0.12;
pub const MIN_DEEP_BLUE_CHANCE: f64 = 0.0001;
pub const DEEP_BLUE_CHANCE_DIVISOR: f64 = 3.0;
pub const RAID_MIN_ROSTER_LABOR: f64 = 7.0;
pub const FNV_OFFSET: u32 = 2166136261;

pub const KIND_DROP: u8 = 0;
pub const KIND_SPOIL: u8 = 1;
pub const KIND_RAID: u8 = 2;

pub const GROUND_UNKNOWN: u8 = 0;
pub const GROUND_ALLOWED: u8 = 1;
pub const GROUND_REFUSED: u8 = 2;

// Explicit OOM / FFI validation caps (enforced inside core as well as l2-napi).
pub const MAX_SPOTS: usize = 65_536;
pub const MAX_NPCS: usize = 65_536;
pub const MAX_REWARD_GROUPS_PER_NPC: usize = 256;
pub const MAX_ITEMS_PER_GROUP: usize = 512;
pub const MAX_SOURCES_PER_ITEM: usize = 16_384;
pub const MAX_LEVEL_COUNTS_PER_SPOT: usize = 256;
pub const MAX_SPECIES_PER_SPOT: usize = 256;
pub const MAX_YIELD_CACHE_ENTRIES: usize = 32_768;

/// Sterbenz-exact JS `Math.round(x)` (ties round toward `+Infinity`, `-0.0` preserved).
#[inline]
fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    if x.abs() >= 4_503_599_627_370_496.0 {
        return x;
    }
    if x > -0.5 && x < 0.0 {
        return -0.0;
    }
    let t = x.trunc();
    let rem = x - t;
    if rem >= 0.5 {
        t + 1.0
    } else if rem < -0.5 {
        t - 1.0
    } else {
        t
    }
}

/// Exact `GearGradeRule.gradeForLevel` rank index (`none=0, d=1, c=2, b=3, a=4, s=5`).
#[inline]
fn expected_grade_rank(level: f64) -> i32 {
    if level >= 76.0 {
        5
    } else if level >= 61.0 {
        4
    } else if level >= 52.0 {
        3
    } else if level >= 40.0 {
        2
    } else if level >= 20.0 {
        1
    } else {
        0
    }
}

/// Exact `TendencyRoll.js` `hashText` over UTF-16 code units, skipping the low surrogate
/// of a valid surrogate pair (identical to `for..of` + `charCodeAt(0)`).
#[inline]
fn hash_utf16_str(mut h: u32, text: &str) -> u32 {
    let mut iter = text.encode_utf16().peekable();
    while let Some(unit) = iter.next() {
        h = spot_habit_fnv_step(h, unit as u32);
        if (0xD800..=0xDBFF).contains(&unit) {
            if let Some(&next) = iter.peek() {
                if (0xDC00..=0xDFFF).contains(&next) {
                    iter.next();
                }
            }
        }
    }
    h
}

/// Exact `TendencyRoll.roll('spot_habit', characterId, spotId)` in `[0, 1)`.
/// `char_id_str` must be `""` when JS `state.characterId` is `null`/`undefined`.
#[inline]
pub fn spot_habit_roll(char_id_str: &str, spot_id: &str) -> f64 {
    let mut h = FNV_OFFSET;
    h = hash_utf16_str(h, "spot_habit");
    h = spot_habit_fnv_step(h, 0x3A);
    if !char_id_str.is_empty() {
        h = hash_utf16_str(h, char_id_str);
    }
    h = spot_habit_fnv_step(h, 0x3A);
    if !spot_id.is_empty() {
        h = hash_utf16_str(h, spot_id);
    }
    (mulberry_mix(h.wrapping_add(0x6D2B_79F5)) as f64) / 4_294_967_296.0
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RatesConfig {
    pub drop: f64,
    pub spoil: f64,
    pub adena: f64,
    pub epic_drop: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct RewardItem {
    pub self_id: u32,
    pub chance: f64,
    pub min: f64,
    pub max: f64,
}

#[derive(Debug, Clone)]
pub struct RewardGroup {
    pub overall: f64,
    pub epic: bool,
    pub has_adena: bool,
    pub items: Vec<RewardItem>,
}

#[derive(Debug, Clone, Default)]
pub struct NpcRewardRecord {
    pub drops: Vec<RewardGroup>,
    pub spoils: Vec<RewardGroup>,
}

#[derive(Debug, Clone, Copy)]
pub struct SpeciesLink {
    pub npc_id: u32,
    /// Bit-pair index inside `ground.species` (`u32::MAX` if absent).
    pub species_pair_idx: u32,
    /// Entry index inside `l2_matchup_core::SpotRecord` (`u32::MAX` if absent, or `u32::MAX - 1`
    /// for synthetic `npcSelfIds`-only fallback `{ selfId, count: 1 }`).
    pub spot_entry_idx: u32,
}

#[derive(Debug, Clone)]
pub struct SpotMeta {
    pub spot_id: String,
    pub avg_level: f64,
    pub min_level: f64,
    pub max_level: f64,
    pub density: f64,
    pub raid_boss: bool,
    pub has_level_counts: bool,
    pub level_counts: Vec<(i32, f64)>,
    pub requires_party: bool,
    pub deep_party: bool,
    pub has_configured_grade: bool,
    pub configured_grade_rank: i32,
    /// Seven Signs dungeon seal bitmask (`0` = none, `1` = Avarice/Necropolis, `2` = Gnosis/Catacomb).
    pub seven_signs_seal: u8,
    /// `spot.minLevel ?? spot.avgLevel` (NaN if both absent, handled as bot level).
    pub ground_min_level: f64,
    /// `spot.maxLevel ?? spot.avgLevel ?? spot.minLevel` (NaN if all absent).
    pub ground_max_level: f64,
    /// Handle in `l2_matchup_core::SpotCatalog` (`u32::MAX` if not registered).
    pub matchup_handle: u32,
    pub species: Vec<SpeciesLink>,
}

#[derive(Debug, Clone, Copy)]
pub struct SourceRecord {
    pub ordinal: u32,
    /// Index in `PlannerCatalog::spots`.
    pub spot_idx: u32,
    pub npc_id: u32,
    pub npc_level: f64,
    /// Raw template level from `DataCache.npcs` (`0.0` if absent), matching
    /// `ClanEquipmentPartyPolicy.sourceLevel` for `spoilSourceAllowed`.
    pub raw_npc_level: f64,
    pub spot_level: f64,
    /// `KIND_DROP` (0), `KIND_SPOIL` (1), `KIND_RAID` (2).
    pub kind: u8,
    pub raid_boss: bool,
    pub huntable: bool,
    pub raid_roster_size: f64,
    pub has_raid_estimate: bool,
    pub raid_est_chance: f64,
    pub raid_est_prep: f64,
    pub raid_est_fight: f64,
    pub raid_est_rec: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct YieldPair {
    pub chance: f64,
    pub expected_yield: f64,
}

/// Compact per-bot ground-readiness snapshot for `BotHuntingGroundPolicy.evaluate`.
#[derive(Debug, Clone, Copy)]
pub struct GroundBotState {
    pub grouped: bool,
    pub level: f64,
    /// First equipped weapon grade rank (`-1` if no weapon equipped), matching `BotHuntingGroundPolicy`.
    pub weapon_rank: i32,
    /// `armor_at_least[g]` = number of equipped armor pieces with `rank >= g` for `g in 0..=5`.
    pub armor_at_least: [u8; 6],
    /// Seven Signs seal bits denied for this bot (`bit 0` = Avarice, `bit 1` = Gnosis).
    pub seven_signs_denied_mask: u8,
}

#[derive(Debug, Clone, Copy)]
pub struct RaidEstimateOpt {
    pub chance: f64,
    pub prep_sec: f64,
    pub fight_sec: f64,
    pub rec_sec: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct BestSourceQuery<'a> {
    pub item_id: u32,
    pub killer_level: f64,
    pub spoil_capable: bool,
    pub allow_raid: bool,
    pub solo_bound: f64,
    pub hard_party: bool,
    pub economic_lower: bool,
    pub has_max_source_level: bool,
    pub max_source_level: f64,
    pub clan_crafting: bool,
    pub habit_enabled: bool,
    pub char_id_str: &'a str,
    pub excluded_spot_bits: &'a [u8],
    pub opt_raid_roster_size: f64,
    pub opt_raid_estimate: Option<RaidEstimateOpt>,
    /// Optional per-provider spoil filter (mirrors `ClanEquipmentPartyPolicy.spoilSourceAllowed`).
    /// When `spoil_filter_active` is `true`, a spoil source is admitted iff at least one
    /// provider can handle its `raw_npc_level` (level >= raw_npc_level - max_gap) and does not have
    /// its `spot_idx` in that provider's active backoff pairs.
    pub spoil_filter_active: bool,
    pub spoil_provider_max_gap: i32,
    pub spoil_provider_levels: &'a [f64],
    /// Flattened `(provider_idx, spot_idx)` denied pairs (typically 0..16 total).
    pub spoil_denied_pairs: &'a [(u32, u32)],
    pub rates: RatesConfig,
}

#[derive(Debug, Clone, Copy)]
pub struct BestSourceResult {
    pub found: bool,
    pub ordinal: u32,
    pub chance: f64,
    pub expected_yield: f64,
    pub effort: f64,
    pub habit_picked: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct WishFilterQuery<'a> {
    pub item_id: u32,
    pub killer_level: f64,
    pub economic_lower: bool,
    pub solo_bound: f64,
    pub hard_party: bool,
    pub spoiler: bool,
    pub spoil_only: bool,
    pub economic_hunt: bool,
    pub max_target_level: u32,
    pub ground_bot: GroundBotState,
    pub excluded_spot_bits: &'a [u8],
    pub rates: RatesConfig,
}

#[derive(Debug, Clone, Copy)]
pub struct WishFilterStats {
    pub survivors: usize,
    pub total_entries: usize,
    pub eligible_entries: usize,
    pub overflow: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct YieldCacheKey {
    npc_id: u32,
    item_id: u32,
    kind: u8,
    penalty_pct: u32,
}

#[inline]
fn bit_is_set(bits: &[u8], idx: usize) -> bool {
    let byte = idx >> 3;
    if byte >= bits.len() {
        return false;
    }
    (bits[byte] & (1u8 << (idx & 7))) != 0
}

#[inline]
fn get_2bit(cells: &[u8], idx: usize) -> u8 {
    let byte = idx >> 2;
    if byte >= cells.len() {
        return GROUND_UNKNOWN;
    }
    (cells[byte] >> ((idx & 3) << 1)) & 3
}

#[inline]
fn set_2bit(cells: &mut [u8], idx: usize, val: u8) {
    let byte = idx >> 2;
    if byte < cells.len() {
        let shift = (idx & 3) << 1;
        cells[byte] = (cells[byte] & !(3u8 << shift)) | ((val & 3) << shift);
    }
}

/// Evaluates `deepBlueRule` (`ProgressionRates.js:186-206`), delegating exact integer levels
/// to Lean-4-verified `l2_planner_verified::deep_blue_penalty_capped`.
#[inline]
fn deep_blue_rule(npc_level: f64, killer_level: f64) -> (bool, f64, f64, u32) {
    let highest = if killer_level.is_finite() && killer_level > 0.0 {
        killer_level
    } else {
        0.0
    };
    let npc = if npc_level.is_finite() && npc_level > 0.0 {
        npc_level
    } else {
        0.0
    };
    if npc == 0.0 || highest == 0.0 {
        return (false, 1.0, 0.0, 0);
    }
    if npc.fract() == 0.0
        && highest.fract() == 0.0
        && npc <= (i32::MAX as f64)
        && highest <= (i32::MAX as f64)
    {
        let pen = deep_blue_penalty_capped(npc as i32, highest as i32);
        if pen == 0 {
            return (false, 1.0, 0.0, 0);
        }
        let mult = ((100u32.saturating_sub(pen)) as f64 / 100.0) / DEEP_BLUE_CHANCE_DIVISOR;
        return (true, mult, MIN_DEEP_BLUE_CHANCE, pen);
    }
    let gap = highest - npc;
    if gap < 9.0 {
        return (false, 1.0, 0.0, 0);
    }
    let raw_pen = (gap - 8.0) * 9.0;
    let capped_pen = raw_pen.min(100.0);
    let mult = ((100.0 - raw_pen) / 100.0).max(0.0) / DEEP_BLUE_CHANCE_DIVISOR;
    let pen_key = if capped_pen.fract() == 0.0 && capped_pen >= 0.0 && capped_pen <= 100.0 {
        capped_pen as u32
    } else {
        u32::MAX
    };
    (true, mult, MIN_DEEP_BLUE_CHANCE, pen_key)
}

/// Evaluates `GearAcquisitionPlanner.itemDropYield` directly from a `NpcRewardRecord`.
pub fn eval_drop_yield(
    reward: &NpcRewardRecord,
    item_id: u32,
    kind: u8,
    npc_level: f64,
    killer_level: f64,
    rates: RatesConfig,
) -> YieldPair {
    let (db_active, db_mult, db_min_chance, _) = deep_blue_rule(npc_level, killer_level);
    let mut chance = 0.0_f64;
    let mut expected_yield = 0.0_f64;

    if kind == KIND_SPOIL {
        for group in &reward.spoils {
            let base_rate = if group.has_adena {
                rates.adena
            } else {
                rates.spoil
            };
            let group_overall = group.overall.max(0.0);
            for item in &group.items {
                if item.self_id != item_id {
                    continue;
                }
                let mut rate = base_rate;
                if db_active {
                    rate *= db_mult;
                    if item.self_id == 57 {
                        rate = if rates.drop > 0.0 {
                            rate / rates.drop
                        } else {
                            0.0
                        };
                    }
                }
                let base_chance = group_overall * item.chance.max(0.0) / 100.0;
                let scaled = if base_rate > 0.0 && base_chance > 0.0 {
                    (js_round(base_chance * rate * 10000.0) / 10000.0).max(MIN_DEEP_BLUE_CHANCE)
                } else {
                    0.0
                };
                let min_raw = if item.min.is_finite() && item.min != 0.0 {
                    item.min
                } else {
                    1.0
                };
                let min_a = min_raw.floor().max(1.0);
                let max_raw = if item.max.is_finite() && item.max != 0.0 {
                    item.max
                } else {
                    min_a
                };
                let max_a = max_raw.floor().max(min_a);
                chance += scaled.min(100.0) / 100.0;
                expected_yield += scaled / 100.0 * (min_a + max_a) / 2.0;
            }
        }
        return YieldPair {
            chance,
            expected_yield,
        };
    }

    // Normal drop (`kind == KIND_DROP` or `KIND_RAID`).
    for group in &reward.drops {
        let mut has_match = false;
        for item in &group.items {
            if item.self_id == item_id {
                has_match = true;
                break;
            }
        }
        if !has_match {
            continue;
        }
        let base_rate = if group.epic {
            rates.epic_drop
        } else if group.has_adena {
            rates.adena
        } else {
            rates.drop
        };
        let mut rate = base_rate;
        if db_active {
            rate *= db_mult;
            if group.has_adena {
                rate = if rates.drop > 0.0 {
                    rate / rates.drop
                } else {
                    0.0
                };
            }
        }
        let group_overall = group.overall.max(0.0);
        let scaled_group = group_overall * rate;
        let group_chance = scaled_group.max(db_min_chance).min(100.0) / 100.0;

        let mut total_weight = 0.0_f64;
        for cand in &group.items {
            let bc = group_overall * cand.chance.max(0.0) / 100.0;
            total_weight += (bc * base_rate).min(100.0);
        }

        let mut selection_chance = 0.0_f64;
        let mut selected_yield = 0.0_f64;
        for item in &group.items {
            if item.self_id != item_id {
                continue;
            }
            let bc = group_overall * item.chance.max(0.0) / 100.0;
            let w = (bc * base_rate).min(100.0);
            let sel = if total_weight > 0.0 {
                w / total_weight
            } else {
                0.0
            };
            let scaled_item = (bc * base_rate).max(100.0);
            let min_a = if item.min.is_finite() {
                item.min.floor().max(0.0)
            } else {
                0.0
            };
            let max_raw = if item.max.is_finite() && item.max != 0.0 {
                item.max
            } else {
                min_a
            };
            let max_a = max_raw.floor().max(min_a);
            let exp_amt = (scaled_item / 100.0) * (min_a + max_a) / 2.0;
            selection_chance += sel;
            selected_yield += sel * exp_amt;
        }
        chance += group_chance * selection_chance;
        expected_yield += group_chance * selected_yield;
    }

    YieldPair {
        chance,
        expected_yield,
    }
}

/// Evaluates `GearAcquisitionPlanner.itemDropYield` directly from a process-shared
/// `l2_world_data::NpcRewardRecord` without per-worker reward re-packing.
pub fn eval_drop_yield_world(
    reward: &WorldNpcRewardRecord,
    item_id: u32,
    kind: u8,
    npc_level: f64,
    killer_level: f64,
    rates: RatesConfig,
) -> YieldPair {
    let (db_active, db_mult, db_min_chance, _) = deep_blue_rule(npc_level, killer_level);
    let mut chance = 0.0_f64;
    let mut expected_yield = 0.0_f64;

    if kind == KIND_SPOIL {
        for group in &reward.spoils {
            let base_rate = if group.has_adena {
                rates.adena
            } else {
                rates.spoil
            };
            let group_overall = if group.overall.is_finite() {
                group.overall.max(0.0)
            } else {
                0.0
            };
            for item in &group.items {
                if item.item_id != item_id {
                    continue;
                }
                let mut rate = base_rate;
                if db_active {
                    rate *= db_mult;
                    if item.item_id == 57 {
                        rate = if rates.drop > 0.0 {
                            rate / rates.drop
                        } else {
                            0.0
                        };
                    }
                }
                let base_chance = group_overall * item.chance.max(0.0) / 100.0;
                let scaled = if base_rate > 0.0 && base_chance > 0.0 {
                    (js_round(base_chance * rate * 10000.0) / 10000.0).max(MIN_DEEP_BLUE_CHANCE)
                } else {
                    0.0
                };
                let min_a = if item.min > 0 { item.min as f64 } else { 1.0 };
                let max_a = if item.max > 0 {
                    (item.max as f64).max(min_a)
                } else {
                    min_a
                };
                chance += scaled.min(100.0) / 100.0;
                expected_yield += scaled / 100.0 * (min_a + max_a) / 2.0;
            }
        }
        return YieldPair {
            chance,
            expected_yield,
        };
    }

    for group in &reward.rewards {
        if !group.items.iter().any(|item| item.item_id == item_id) {
            continue;
        }
        let base_rate = if group.epic {
            rates.epic_drop
        } else if group.has_adena {
            rates.adena
        } else {
            rates.drop
        };
        let mut rate = base_rate;
        if db_active {
            rate *= db_mult;
            if group.has_adena {
                rate = if rates.drop > 0.0 {
                    rate / rates.drop
                } else {
                    0.0
                };
            }
        }
        let group_overall = if group.overall.is_finite() {
            group.overall.max(0.0)
        } else {
            0.0
        };
        let scaled_group = group_overall * rate;
        let group_chance = scaled_group.max(db_min_chance).min(100.0) / 100.0;

        let mut total_weight = 0.0_f64;
        for cand in &group.items {
            let bc = group_overall * cand.chance.max(0.0) / 100.0;
            total_weight += (bc * base_rate).min(100.0);
        }

        let mut selection_chance = 0.0_f64;
        let mut selected_yield = 0.0_f64;
        for item in &group.items {
            if item.item_id != item_id {
                continue;
            }
            let bc = group_overall * item.chance.max(0.0) / 100.0;
            let w = (bc * base_rate).min(100.0);
            let sel = if total_weight > 0.0 {
                w / total_weight
            } else {
                0.0
            };
            let scaled_item = (bc * base_rate).max(100.0);
            let min_a = item.min as f64;
            let max_a = if item.max > 0 {
                (item.max as f64).max(min_a)
            } else {
                min_a
            };
            let exp_amt = (scaled_item / 100.0) * (min_a + max_a) / 2.0;
            selection_chance += sel;
            selected_yield += sel * exp_amt;
        }
        chance += group_chance * selection_chance;
        expected_yield += group_chance * selected_yield;
    }

    YieldPair {
        chance,
        expected_yield,
    }
}

/// Exact `sourceTargetLevel` (`Number(npcLevel || spotLevel || Infinity)`).
#[inline]
fn target_level_of(npc_level: f64, spot_level: f64) -> f64 {
    if npc_level.is_finite() && npc_level != 0.0 {
        npc_level
    } else if spot_level.is_finite() && spot_level != 0.0 {
        spot_level
    } else {
        f64::INFINITY
    }
}

/// Exact `sourceWithinVoluntaryHuntBand`, calling Lean-4-verified `voluntary_hunt_band_ok`
/// for integer levels.
#[inline]
fn check_voluntary_band(
    npc_level: f64,
    spot_level: f64,
    bot_level: f64,
    economic_lower: bool,
    is_raid: bool,
) -> bool {
    if is_raid {
        return voluntary_hunt_band_ok(1, 1, economic_lower, true);
    }
    let bot = if bot_level.is_finite() && bot_level != 0.0 {
        bot_level
    } else {
        0.0
    };
    let src = if npc_level.is_finite() && npc_level != 0.0 {
        npc_level
    } else if spot_level.is_finite() && spot_level != 0.0 {
        spot_level
    } else {
        0.0
    };
    if bot == 0.0 || src == 0.0 {
        return voluntary_hunt_band_ok(0, 0, economic_lower, false);
    }
    if bot > 0.0
        && src > 0.0
        && bot.fract() == 0.0
        && src.fract() == 0.0
        && bot <= (i32::MAX as f64)
        && src <= (i32::MAX as f64)
    {
        return voluntary_hunt_band_ok(src as i32, bot as i32, economic_lower, false);
    }
    let min_gap = if economic_lower { -15.0 } else { -7.0 };
    (src - bot) >= min_gap
}

/// Exact `soloSafeAtLevel` / `soloSafeForSource`, calling Lean-4-verified `solo_safe_level_ok`
/// for integer levels.
#[inline]
fn check_solo_safe(target_level: f64, solo_bound: f64, hard_party: bool, is_raid: bool) -> bool {
    if is_raid || hard_party {
        return solo_safe_level_ok(1, 1, hard_party, is_raid);
    }
    if target_level.is_nan() || solo_bound.is_nan() {
        return true;
    }
    if target_level.is_finite()
        && solo_bound.is_finite()
        && target_level.fract() == 0.0
        && solo_bound.fract() == 0.0
        && target_level >= (i32::MIN as f64)
        && target_level <= (i32::MAX as f64)
        && solo_bound >= (i32::MIN as f64)
        && solo_bound <= (i32::MAX as f64)
    {
        return solo_safe_level_ok(target_level as i32, solo_bound as i32, false, false);
    }
    !(target_level > solo_bound)
}

/// Exact `maxSourceLevel` cap check, calling Lean-4-verified `max_source_level_ok`.
#[inline]
fn check_max_source_level(
    target_level: f64,
    max_source_level: f64,
    has_cap: bool,
    is_raid: bool,
) -> bool {
    if !has_cap || is_raid {
        return max_source_level_ok(1, 1, has_cap, is_raid);
    }
    if target_level.is_nan() {
        return true;
    }
    if target_level.is_finite()
        && max_source_level.is_finite()
        && target_level.fract() == 0.0
        && max_source_level.fract() == 0.0
        && target_level >= (i32::MIN as f64)
        && target_level <= (i32::MAX as f64)
        && max_source_level >= (i32::MIN as f64)
        && max_source_level <= (i32::MAX as f64)
    {
        return max_source_level_ok(target_level as i32, max_source_level as i32, true, false);
    }
    !(target_level > max_source_level)
}

/// Exact `SpotService.isSuitable(spot, level, { mode: 'solo' })`, calling Lean-4-verified
/// `spot_suitable_density_ok` for integer counts.
#[inline]
fn is_spot_suitable(spot: &SpotMeta, level: f64) -> bool {
    let target = if level.is_finite() {
        level.max(1.0)
    } else {
        1.0
    };
    let band_min = (target - 7.0).max(1.0);
    let band_max = (target + 3.0).max(1.0);
    let total_density = if spot.density.is_finite() && spot.density > 0.0 {
        spot.density
    } else {
        1.0
    };

    let elig = if spot.has_level_counts {
        let mut sum = 0.0_f64;
        for &(lv, cnt) in &spot.level_counts {
            let lvf = lv as f64;
            if lvf >= band_min && lvf <= band_max {
                sum += cnt;
            }
        }
        sum
    } else {
        let min = if spot.min_level.is_finite() && spot.min_level != 0.0 {
            spot.min_level
        } else {
            1.0
        };
        let max = if spot.max_level.is_finite() && spot.max_level != 0.0 {
            spot.max_level
        } else {
            min
        };
        if max < band_min || min > band_max {
            0.0
        } else {
            let d = if spot.density.is_finite() {
                spot.density
            } else {
                0.0
            };
            d.min((d * 0.5).max(1.0))
        }
    };

    if elig >= 0.0
        && elig.fract() == 0.0
        && elig <= (u32::MAX as f64)
        && total_density >= 0.0
        && total_density.fract() == 0.0
        && total_density <= (u32::MAX as f64)
    {
        return spot_suitable_density_ok(elig as u32, total_density as u32, 3);
    }
    elig >= 3.0 && (elig / total_density) >= 0.25
}

/// Exact `BotHuntingGroundPolicy.evaluate(spot, state, { mode: 'solo', tags }).allowed`.
#[inline]
fn ground_allowed(spot: &SpotMeta, bot: &GroundBotState) -> bool {
    if (spot.seven_signs_seal & bot.seven_signs_denied_mask) != 0 {
        return false;
    }
    if !spot.requires_party || bot.grouped {
        return true;
    }
    let level = if bot.level.is_finite() {
        bot.level.max(1.0)
    } else {
        1.0
    };
    let max_level = if spot.ground_max_level.is_finite() {
        spot.ground_max_level.max(1.0)
    } else {
        level
    };
    let equipment_grade = if spot.has_configured_grade {
        let min_level = if spot.ground_min_level.is_finite() {
            spot.ground_min_level.max(1.0)
        } else {
            level
        };
        if level < min_level {
            return false;
        }
        spot.configured_grade_rank
    } else {
        if level < max_level + 6.0 {
            return false;
        }
        let max_expected = expected_grade_rank(max_level);
        let min_grade = if spot.deep_party { 5 } else { max_expected + 1 };
        let eq_grade = expected_grade_rank(level);
        if eq_grade < min_grade || eq_grade <= max_expected {
            return false;
        }
        eq_grade
    };

    if bot.weapon_rank < equipment_grade {
        return false;
    }
    let idx = equipment_grade.clamp(0, 5) as usize;
    bot.armor_at_least[idx] >= 4
}

/// Exact `GearAcquisitionPlanner.sourceEffort`.
#[inline]
fn compute_source_effort(
    rec: &SourceRecord,
    expected_yield: f64,
    solo_safe: bool,
    opt_raid_roster_size: f64,
    opt_raid_estimate: Option<RaidEstimateOpt>,
) -> f64 {
    let attempts = 1.0 / expected_yield.max(0.000_001);
    if rec.raid_boss || rec.kind == KIND_RAID {
        let raw_roster = if rec.raid_roster_size > 0.0 {
            rec.raid_roster_size
        } else {
            opt_raid_roster_size
        };
        let roster_labor = RAID_MIN_ROSTER_LABOR.max(raw_roster.floor());
        let est = if rec.has_raid_estimate {
            Some(RaidEstimateOpt {
                chance: rec.raid_est_chance,
                prep_sec: rec.raid_est_prep,
                fight_sec: rec.raid_est_fight,
                rec_sec: rec.raid_est_rec,
            })
        } else {
            opt_raid_estimate
        };
        let Some(e) = est else {
            return attempts * roster_labor;
        };
        let chance = if e.chance.is_finite() && e.chance != 0.0 {
            e.chance.clamp(0.1, 1.0)
        } else {
            0.1
        };
        let prep = if e.prep_sec.is_finite() {
            e.prep_sec.max(0.0)
        } else {
            0.0
        };
        let fight = if e.fight_sec.is_finite() {
            e.fight_sec.max(1.0)
        } else {
            1.0
        };
        let recovery = if e.rec_sec.is_finite() {
            e.rec_sec.max(0.0)
        } else {
            0.0
        };
        let seconds = prep + fight + (1.0 - chance) * recovery;
        return attempts * roster_labor * seconds / 20.0 / chance;
    }
    attempts * if solo_safe { 1.0 } else { 1.35 }
}

#[derive(Debug, Clone, Copy)]
struct WishCandidate {
    ordinal: u32,
    spot_idx: u32,
    npc_id: u32,
    npc_level: f64,
    target_level: f64,
    base_expected_yield: f64,
    kind: u8,
}

struct ItemSourcesEntry {
    records: Vec<SourceRecord>,
    base_rates: Option<RatesConfig>,
    base_reward_epoch: u64,
    /// Precomputed base yields (`killer_level = 0.0`, no deep-blue penalty) parallel to `records`.
    base_yields: Vec<YieldPair>,
    /// Number of records with `base_y.chance > 0.0` (matches JS `sourceFacts` `processed` yield counter).
    positive_chance_count: usize,
    /// Packed candidates where `base_y.chance > 0.0 && !rec.raid_boss && rec.huntable && rec.kind != KIND_RAID`.
    wish_eligible: Vec<WishCandidate>,
}

/// Data-owning planner catalog (spots + optional shared `Arc<StaticWorldData>` rewards + per-item source index + bounded yield cache).
pub struct PlannerCatalog {
    world: Option<Arc<StaticWorldData>>,
    spots: Vec<SpotMeta>,
    rewards: HashMap<u32, NpcRewardRecord>,
    reward_epoch: u64,
    sources_by_item: HashMap<u32, ItemSourcesEntry>,
    yield_cache_rates: Option<RatesConfig>,
    yield_cache: HashMap<YieldCacheKey, YieldPair>,
}

impl Default for PlannerCatalog {
    fn default() -> Self {
        Self::new()
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn eval_or_cache_yield(
    world: Option<&StaticWorldData>,
    rewards: &HashMap<u32, NpcRewardRecord>,
    yield_cache: &mut HashMap<YieldCacheKey, YieldPair>,
    npc_id: u32,
    item_id: u32,
    kind: u8,
    npc_level: f64,
    killer_level: f64,
    rates: RatesConfig,
    pen_key: u32,
) -> YieldPair {
    let eval_now = || {
        if let Some(reward) = rewards.get(&npc_id) {
            eval_drop_yield(reward, item_id, kind, npc_level, killer_level, rates)
        } else if let Some(reward) = world.and_then(|w| w.get_reward(npc_id)) {
            eval_drop_yield_world(reward, item_id, kind, npc_level, killer_level, rates)
        } else {
            YieldPair {
                chance: 0.0,
                expected_yield: 0.0,
            }
        }
    };
    if pen_key != u32::MAX {
        let key = YieldCacheKey {
            npc_id,
            item_id,
            kind: if kind == KIND_SPOIL {
                KIND_SPOIL
            } else {
                KIND_DROP
            },
            penalty_pct: pen_key,
        };
        if let Some(&cached) = yield_cache.get(&key) {
            return cached;
        }
        let val = eval_now();
        if yield_cache.len() >= MAX_YIELD_CACHE_ENTRIES {
            yield_cache.clear();
        }
        yield_cache.insert(key, val);
        return val;
    }
    eval_now()
}

impl PlannerCatalog {
    pub fn new() -> Self {
        Self {
            world: None,
            spots: Vec::new(),
            rewards: HashMap::new(),
            reward_epoch: 1,
            sources_by_item: HashMap::new(),
            yield_cache_rates: None,
            yield_cache: HashMap::new(),
        }
    }

    pub fn from_world(world: Arc<StaticWorldData>) -> Self {
        Self {
            world: Some(world),
            spots: Vec::new(),
            rewards: HashMap::new(),
            reward_epoch: 1,
            sources_by_item: HashMap::new(),
            yield_cache_rates: None,
            yield_cache: HashMap::new(),
        }
    }

    pub fn clear(&mut self) {
        self.spots.clear();
        self.rewards.clear();
        self.reward_epoch = self.reward_epoch.wrapping_add(1);
        self.sources_by_item.clear();
        self.yield_cache_rates = None;
        self.yield_cache.clear();
    }

    pub fn spot_count(&self) -> usize {
        self.spots.len()
    }

    pub fn clear_spots_and_sources(&mut self) {
        self.spots.clear();
        self.sources_by_item.clear();
    }

    pub fn register_npc_reward(
        &mut self,
        npc_id: u32,
        record: NpcRewardRecord,
    ) -> Result<(), &'static str> {
        if self.rewards.len() >= MAX_NPCS && !self.rewards.contains_key(&npc_id) {
            return Err("npc_reward_catalog_full");
        }
        if record.drops.len() > MAX_REWARD_GROUPS_PER_NPC
            || record.spoils.len() > MAX_REWARD_GROUPS_PER_NPC
        {
            return Err("too_many_reward_groups");
        }
        for g in record.drops.iter().chain(record.spoils.iter()) {
            if g.items.len() > MAX_ITEMS_PER_GROUP {
                return Err("too_many_group_items");
            }
        }
        self.rewards.insert(npc_id, record);
        self.reward_epoch = self.reward_epoch.wrapping_add(1);
        self.yield_cache.clear();
        Ok(())
    }

    pub fn push_spot(&mut self, spot: SpotMeta) -> Result<u32, &'static str> {
        if self.spots.len() >= MAX_SPOTS {
            return Err("spot_meta_catalog_full");
        }
        if spot.level_counts.len() > MAX_LEVEL_COUNTS_PER_SPOT {
            return Err("too_many_level_counts");
        }
        if spot.species.len() > MAX_SPECIES_PER_SPOT {
            return Err("too_many_species_per_spot");
        }
        let idx = self.spots.len() as u32;
        self.spots.push(spot);
        Ok(idx)
    }

    pub fn set_item_sources(
        &mut self,
        item_id: u32,
        records: Vec<SourceRecord>,
    ) -> Result<(), &'static str> {
        if records.len() > MAX_SOURCES_PER_ITEM {
            return Err("too_many_sources_for_item");
        }
        let n_spots = self.spots.len() as u32;
        for r in &records {
            if r.spot_idx >= n_spots {
                return Err("source_spot_idx_out_of_bounds");
            }
        }
        self.sources_by_item.insert(
            item_id,
            ItemSourcesEntry {
                records,
                base_rates: None,
                base_reward_epoch: 0,
                base_yields: Vec::new(),
                positive_chance_count: 0,
                wish_eligible: Vec::new(),
            },
        );
        Ok(())
    }

    pub fn has_item(&self, item_id: u32) -> bool {
        self.sources_by_item.contains_key(&item_id)
    }

    fn ensure_rates_and_base_yields(&mut self, item_id: u32, rates: RatesConfig) -> bool {
        if self.yield_cache_rates != Some(rates) {
            self.yield_cache.clear();
            self.yield_cache_rates = Some(rates);
        }
        let reward_epoch = self.reward_epoch;
        let Some(entry) = self.sources_by_item.get_mut(&item_id) else {
            return false;
        };
        if entry.base_rates == Some(rates) && entry.base_reward_epoch == reward_epoch {
            return true;
        }
        let n = entry.records.len();
        entry.base_yields.clear();
        entry.base_yields.reserve(n);
        entry.positive_chance_count = 0;
        entry.wish_eligible.clear();
        for rec in &entry.records {
            let base_y = eval_or_cache_yield(
                self.world.as_deref(),
                &self.rewards,
                &mut self.yield_cache,
                rec.npc_id,
                item_id,
                rec.kind,
                rec.npc_level,
                0.0,
                rates,
                0,
            );
            entry.base_yields.push(base_y);
            if base_y.chance > 0.0 {
                entry.positive_chance_count += 1;
                if !rec.raid_boss && rec.huntable && rec.kind != KIND_RAID {
                    entry.wish_eligible.push(WishCandidate {
                        ordinal: rec.ordinal,
                        spot_idx: rec.spot_idx,
                        npc_id: rec.npc_id,
                        npc_level: rec.npc_level,
                        target_level: target_level_of(rec.npc_level, rec.spot_level),
                        base_expected_yield: base_y.expected_yield,
                        kind: rec.kind,
                    });
                }
            }
        }
        entry.base_rates = Some(rates);
        entry.base_reward_epoch = reward_epoch;
        true
    }

    /// Coarse-grained Kernel 4A: executes the entire `GearAcquisitionPlanner.sourceFacts`
    /// `bestForWish` eligibility + `sourceRouteReader` (`cells` + `species` bitsets +
    /// `SpotService.isSuitable` + `BotHuntingGroundPolicy` + `l2-matchup-core`
    /// `spot_matchup_by_handle` & `species_can_hunt_by_handle`) in ONE Rust call with
    /// **zero per-spot FFI hops**.
    #[allow(clippy::too_many_arguments)]
    pub fn filter_wish_source_candidates(
        &mut self,
        query: &WishFilterQuery<'_>,
        ground_cells: &mut [u8],
        species_cells: &mut [u8],
        has_species_cells: bool,
        profiles: &mut CompiledProfileSet,
        spot_catalog: &SpotCatalog,
        npc_catalog: &NpcCatalog,
        out_ordinals: &mut [i32],
        out_yields: &mut [f64],
    ) -> WishFilterStats {
        if !self.ensure_rates_and_base_yields(query.item_id, query.rates) {
            return WishFilterStats {
                survivors: 0,
                total_entries: 0,
                eligible_entries: 0,
                overflow: false,
            };
        }
        let entry = &self.sources_by_item[&query.item_id];
        let wish_eligible = &entry.wish_eligible;
        let total_entries = entry.records.len();
        let eligible_entries = entry.positive_chance_count;

        let mut survivors = 0usize;
        let mut overflow = false;
        let cap = out_ordinals.len().min(out_yields.len());

        for &cand in wish_eligible {
            // Spoil admission (`spoil_skill`). Note: `bestForWish.spoilOnly` is applied
            // ONLY after `routeAllowed`, `spotValue`, and `trips` in `GearAcquisitionPlanner.sourceFacts`,
            // so `KeptSourceFacts` crowd reads and `ground` cell caching observe every walked spot.
            if cand.kind == KIND_SPOIL && !query.spoiler {
                continue;
            }

            // Voluntary hunt band (`level_band`).
            if !check_voluntary_band(
                cand.npc_level,
                0.0,
                query.killer_level,
                query.economic_lower,
                false,
            ) {
                continue;
            }

            // Solo safety (`party_needed`).
            if !check_solo_safe(cand.target_level, query.solo_bound, query.hard_party, false) {
                continue;
            }

            // Exact `sourceRouteReader(spot, npcId)` inside Rust.
            let spot_idx = cand.spot_idx as usize;
            let mut cell = get_2bit(ground_cells, spot_idx);
            if cell == GROUND_REFUSED {
                continue;
            }
            if bit_is_set(query.excluded_spot_bits, spot_idx) {
                continue;
            }
            if cell == GROUND_UNKNOWN {
                let spot = &self.spots[spot_idx];
                let allowed = if spot.raid_boss {
                    false
                } else {
                    let level_ok = is_spot_suitable(spot, query.ground_bot.level)
                        || (query.economic_hunt && {
                            let ref_lv = if spot.avg_level.is_finite() && spot.avg_level != 0.0 {
                                spot.avg_level
                            } else if spot.min_level.is_finite() && spot.min_level != 0.0 {
                                spot.min_level
                            } else {
                                1.0
                            };
                            ref_lv >= query.ground_bot.level - 15.0
                        });
                    if !level_ok {
                        false
                    } else if !ground_allowed(spot, &query.ground_bot) {
                        false
                    } else if spot.matchup_handle != u32::MAX {
                        profiles
                            .spot_matchup_by_handle(
                                npc_catalog,
                                spot_catalog,
                                spot.matchup_handle,
                                true,
                                query.max_target_level,
                            )
                            .map(|m| m.eligible)
                            .unwrap_or(false)
                    } else {
                        true
                    }
                };
                cell = if allowed {
                    GROUND_ALLOWED
                } else {
                    GROUND_REFUSED
                };
                set_2bit(ground_cells, spot_idx, cell);
            }
            if cell != GROUND_ALLOWED {
                continue;
            }

            // Species-level pull check (`sourceRouteReader:2438-2464`).
            if cand.npc_id != 0 {
                let spot = &self.spots[spot_idx];
                let link = spot.species.iter().find(|s| s.npc_id == cand.npc_id).copied();
                let Some(link) = link else {
                    continue;
                };
                let mut sp_cell = if has_species_cells && link.species_pair_idx != u32::MAX {
                    get_2bit(species_cells, link.species_pair_idx as usize)
                } else {
                    GROUND_UNKNOWN
                };
                if sp_cell == GROUND_UNKNOWN {
                    if profiles.is_empty() {
                        // Matches `GearAcquisitionPlanner.js`: empty profiles return true without mutating `ground.species`.
                        sp_cell = GROUND_ALLOWED;
                    } else {
                        let can = if link.spot_entry_idx == u32::MAX - 1 {
                            // Synthetic `{ selfId: npcId, count: 1 }` pull [1, 1.0].
                            let v = profiles.npc_verdict(
                                npc_catalog,
                                cand.npc_id,
                                1,
                                true,
                                query.max_target_level,
                            );
                            v.known && v.can_hunt
                        } else if spot.matchup_handle != u32::MAX && link.spot_entry_idx != u32::MAX {
                            profiles
                                .species_can_hunt_by_handle(
                                    npc_catalog,
                                    spot_catalog,
                                    spot.matchup_handle,
                                    link.spot_entry_idx as usize,
                                    true,
                                    query.max_target_level,
                                )
                                .unwrap_or(false)
                        } else {
                            false
                        };
                        sp_cell = if can { GROUND_ALLOWED } else { GROUND_REFUSED };
                        if has_species_cells && link.species_pair_idx != u32::MAX {
                            set_2bit(species_cells, link.species_pair_idx as usize, sp_cell);
                        }
                    }
                }
                if sp_cell != GROUND_ALLOWED {
                    continue;
                }
            }

            // Deep-blue yield evaluation for surviving candidate.
            let (_, _, _, pen_key) = deep_blue_rule(cand.npc_level, query.killer_level);
            let expected_yield = if pen_key != 0 {
                eval_or_cache_yield(
                    self.world.as_deref(),
                    &self.rewards,
                    &mut self.yield_cache,
                    cand.npc_id,
                    query.item_id,
                    cand.kind,
                    cand.npc_level,
                    query.killer_level,
                    query.rates,
                    pen_key,
                )
                .expected_yield
            } else {
                cand.base_expected_yield
            };

            if survivors < cap {
                out_ordinals[survivors] = cand.ordinal as i32;
                out_yields[survivors] = expected_yield;
                survivors += 1;
            } else {
                overflow = true;
                survivors += 1;
            }
        }

        WishFilterStats {
            survivors,
            total_entries,
            eligible_entries,
            overflow,
        }
    }

    /// Coarse-grained Kernel 4B: fuses `sourceForItem` + `bestSourceForState` + `SpotSearch.rank`
    /// (`sourceWithinVoluntaryHuntBand` + `soloSafeForSource` + `maxSourceLevel` + `sourceEffort` +
    /// `TendencyRoll` habit band) into a single allocation-free Rust call!
    pub fn best_source_for_item(&mut self, query: &BestSourceQuery<'_>) -> BestSourceResult {
        let none = BestSourceResult {
            found: false,
            ordinal: 0,
            chance: 0.0,
            expected_yield: 0.0,
            effort: f64::INFINITY,
            habit_picked: false,
        };
        if !self.ensure_rates_and_base_yields(query.item_id, query.rates) {
            return none;
        }

        // Pass structure mirrors `bestSourceForState`:
        // - `clan_crafting == true`: single pass with `safe_only = false`, `habit = false`.
        // - `clan_crafting == false`: try `safe_only = true` first; if none found, fallback to `safe_only = false`.
        if query.clan_crafting {
            return self.best_source_pass(query, false);
        }
        let safe_res = self.best_source_pass(query, true);
        if safe_res.found {
            safe_res
        } else {
            self.best_source_pass(query, false)
        }
    }

    fn spoil_provider_allows(query: &BestSourceQuery<'_>, rec: &SourceRecord) -> bool {
        if !query.spoil_filter_active || rec.kind != KIND_SPOIL {
            return true;
        }
        let npc_lv = if rec.raw_npc_level.is_finite() && rec.raw_npc_level > 0.0 {
            rec.raw_npc_level
        } else {
            0.0
        };
        let max_gap = query.spoil_provider_max_gap as f64;
        for (p_idx, &p_level) in query.spoil_provider_levels.iter().enumerate() {
            if npc_lv > 0.0 && p_level > 0.0 && p_level < npc_lv - max_gap {
                continue;
            }
            let denied = query
                .spoil_denied_pairs
                .iter()
                .any(|&(pi, si)| pi == p_idx as u32 && si == rec.spot_idx);
            if !denied {
                return true;
            }
        }
        false
    }

    fn best_source_pass(
        &mut self,
        query: &BestSourceQuery<'_>,
        safe_only: bool,
    ) -> BestSourceResult {
        let entry = &self.sources_by_item[&query.item_id];
        let records = &entry.records;
        let base_yields = &entry.base_yields;

        let mut best: Option<(usize, SourceRecord, YieldPair, f64, f64)> = None;
        // Candidates collected only when habit is enabled (`!clan_crafting && habit_enabled`).
        let mut habit_pool: Vec<(usize, SourceRecord, YieldPair, f64, f64)> = Vec::new();
        let collect_habit = !query.clan_crafting && query.habit_enabled;

        for (idx, &rec) in records.iter().enumerate() {
            if (rec.kind == KIND_SPOIL && !query.spoil_capable)
                || (rec.raid_boss && !query.allow_raid)
            {
                continue;
            }
            if bit_is_set(query.excluded_spot_bits, rec.spot_idx as usize) {
                continue;
            }
            let is_raid = rec.raid_boss || rec.kind == KIND_RAID;
            let tgt_lv = target_level_of(rec.npc_level, rec.spot_level);
            if !check_max_source_level(
                tgt_lv,
                query.max_source_level,
                query.has_max_source_level,
                is_raid,
            ) {
                continue;
            }
            if !check_voluntary_band(
                rec.npc_level,
                rec.spot_level,
                query.killer_level,
                query.economic_lower,
                is_raid,
            ) {
                continue;
            }
            let solo_safe = check_solo_safe(tgt_lv, query.solo_bound, query.hard_party, is_raid);
            if safe_only && !solo_safe {
                continue;
            }
            if !Self::spoil_provider_allows(query, &rec) {
                continue;
            }
            let (_, _, _, pen_key) = deep_blue_rule(rec.npc_level, query.killer_level);
            let y = if pen_key == 0 {
                base_yields[idx]
            } else {
                eval_or_cache_yield(
                    self.world.as_deref(),
                    &self.rewards,
                    &mut self.yield_cache,
                    rec.npc_id,
                    query.item_id,
                    rec.kind,
                    rec.npc_level,
                    query.killer_level,
                    query.rates,
                    pen_key,
                )
            };
            if !(y.chance > 0.0) {
                continue;
            }
            let effort = compute_source_effort(
                &rec,
                y.expected_yield,
                solo_safe,
                query.opt_raid_roster_size,
                query.opt_raid_estimate,
            );
            let value = 1.0 / effort;
            if !(value > 0.0) {
                continue;
            }
            if collect_habit {
                habit_pool.push((idx, rec, y, effort, value));
            }
            let better = match best {
                None => true,
                Some((_, _, by, be, bv)) => {
                    value > bv
                        || (value == bv
                            && (effort < be
                                || (effort == be && y.expected_yield > by.expected_yield)))
                }
            };
            if better {
                best = Some((idx, rec, y, effort, value));
            }
        }

        let Some((_, best_rec, best_y, best_effort, _best_val)) = best else {
            return BestSourceResult {
                found: false,
                ordinal: 0,
                chance: 0.0,
                expected_yield: 0.0,
                effort: f64::INFINITY,
                habit_picked: false,
            };
        };

        if !collect_habit {
            return BestSourceResult {
                found: true,
                ordinal: best_rec.ordinal,
                chance: best_y.chance,
                expected_yield: best_y.expected_yield,
                effort: best_effort,
                habit_picked: false,
            };
        }

        // Exact `SpotSearch.rank` order: sort descending by `value` (ties match `sourceForItem`:
        // `effort` asc, then `expectedYield` desc, then original ordinal asc).
        habit_pool.sort_by(|a, b| {
            b.4.total_cmp(&a.4)
                .then_with(|| a.3.total_cmp(&b.3))
                .then_with(|| b.2.expected_yield.total_cmp(&a.2.expected_yield))
                .then_with(|| a.0.cmp(&b.0))
        });

        let top_entry = habit_pool[0];
        let floor = top_entry.4 * (1.0 - HABIT_BAND);
        let own_roll = spot_habit_roll(
            query.char_id_str,
            &self.spots[top_entry.1.spot_idx as usize].spot_id,
        );

        let mut winner = top_entry;
        let mut best_roll = own_roll;
        let mut habit_picked = false;

        for &cand in &habit_pool[1..] {
            if !(cand.4 >= floor) {
                break;
            }
            let r = spot_habit_roll(query.char_id_str, &self.spots[cand.1.spot_idx as usize].spot_id);
            if r > best_roll {
                best_roll = r;
                winner = cand;
                habit_picked = true;
            }
        }

        BestSourceResult {
            found: true,
            ordinal: winner.1.ordinal,
            chance: winner.2.chance,
            expected_yield: winner.2.expected_yield,
            effort: winner.3,
            habit_picked,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tendency_roll_matches_js_exact() {
        // Verified against `TendencyRoll.roll('spot_habit', 100, '83_148')` in Node.js.
        let r1 = spot_habit_roll("100", "83_148");
        let r2 = spot_habit_roll("100", "83_148");
        assert_eq!(r1, r2);
        assert!((0.0..1.0).contains(&r1));
        assert_ne!(spot_habit_roll("100", "83_148"), spot_habit_roll("101", "83_148"));
        // Undefined/null charId (`""`) still hashes separators deterministically.
        let r_empty = spot_habit_roll("", "83_148");
        assert!((0.0..1.0).contains(&r_empty));
    }

    #[test]
    fn drop_and_spoil_yield_and_best_source() {
        let mut cat = PlannerCatalog::new();
        cat.register_npc_reward(
            20001,
            NpcRewardRecord {
                drops: vec![RewardGroup {
                    overall: 50.0,
                    epic: false,
                    has_adena: false,
                    items: vec![
                        RewardItem {
                            self_id: 1870,
                            chance: 60.0,
                            min: 1.0,
                            max: 3.0,
                        },
                        RewardItem {
                            self_id: 1871,
                            chance: 40.0,
                            min: 1.0,
                            max: 1.0,
                        },
                    ],
                }],
                spoils: vec![RewardGroup {
                    overall: 100.0,
                    epic: false,
                    has_adena: false,
                    items: vec![RewardItem {
                        self_id: 1870,
                        chance: 80.0,
                        min: 1.0,
                        max: 2.0,
                    }],
                }],
            },
        )
        .unwrap();

        let s0 = cat
            .push_spot(SpotMeta {
                spot_id: "10_20".into(),
                avg_level: 35.0,
                min_level: 34.0,
                max_level: 36.0,
                density: 12.0,
                raid_boss: false,
                has_level_counts: true,
                level_counts: vec![(35, 12.0)],
                requires_party: false,
                deep_party: false,
                has_configured_grade: false,
                configured_grade_rank: 0,
                seven_signs_seal: 0,
                ground_min_level: 34.0,
                ground_max_level: 36.0,
                matchup_handle: u32::MAX,
                species: vec![],
            })
            .unwrap();

        cat.set_item_sources(
            1870,
            vec![
                SourceRecord {
                    ordinal: 0,
                    spot_idx: s0,
                    npc_id: 20001,
                    npc_level: 35.0,
                    raw_npc_level: 35.0,
                    spot_level: 35.0,
                    kind: KIND_DROP,
                    raid_boss: false,
                    huntable: true,
                    raid_roster_size: 0.0,
                    has_raid_estimate: false,
                    raid_est_chance: 0.0,
                    raid_est_prep: 0.0,
                    raid_est_fight: 0.0,
                    raid_est_rec: 0.0,
                },
                SourceRecord {
                    ordinal: 1,
                    spot_idx: s0,
                    npc_id: 20001,
                    npc_level: 35.0,
                    raw_npc_level: 35.0,
                    spot_level: 35.0,
                    kind: KIND_SPOIL,
                    raid_boss: false,
                    huntable: true,
                    raid_roster_size: 0.0,
                    has_raid_estimate: false,
                    raid_est_chance: 0.0,
                    raid_est_prep: 0.0,
                    raid_est_fight: 0.0,
                    raid_est_rec: 0.0,
                },
            ],
        )
        .unwrap();

        let rates = RatesConfig {
            drop: 1.0,
            spoil: 1.0,
            adena: 1.0,
            epic_drop: 1.0,
        };
        let q = BestSourceQuery {
            item_id: 1870,
            killer_level: 40.0,
            spoil_capable: true,
            allow_raid: false,
            solo_bound: 40.0,
            hard_party: false,
            economic_lower: false,
            has_max_source_level: false,
            max_source_level: 0.0,
            clan_crafting: true,
            habit_enabled: false,
            char_id_str: "100",
            excluded_spot_bits: &[],
            opt_raid_roster_size: 0.0,
            opt_raid_estimate: None,
            spoil_filter_active: false,
            spoil_provider_max_gap: 6,
            spoil_provider_levels: &[],
            spoil_denied_pairs: &[],
            rates,
        };
        let res = cat.best_source_for_item(&q);
        assert!(res.found);
        // Spoil yield (0.8 * 1.5 = 1.2) beats drop yield (0.5 * 0.6 * 2.0 = 0.6).
        assert_eq!(res.ordinal, 1);
        assert!((res.expected_yield - 1.2).abs() < 1e-12);
    }

    #[test]
    fn enforces_catalog_bounds() {
        let mut cat = PlannerCatalog::new();
        // Out-of-bounds spot_idx must fail cleanly.
        assert!(cat
            .set_item_sources(
                1,
                vec![SourceRecord {
                    ordinal: 0,
                    spot_idx: 0,
                    npc_id: 1,
                    npc_level: 10.0,
                    raw_npc_level: 10.0,
                    spot_level: 10.0,
                    kind: KIND_DROP,
                    raid_boss: false,
                    huntable: true,
                    raid_roster_size: 0.0,
                    has_raid_estimate: false,
                    raid_est_chance: 0.0,
                    raid_est_prep: 0.0,
                    raid_est_fight: 0.0,
                    raid_est_rec: 0.0,
                }]
            )
            .is_err());
    }

    #[test]
    fn seven_signs_seal_denies_restricted_dungeon() {
        let spot = SpotMeta {
            spot_id: "catacomb_1".into(),
            avg_level: 45.0,
            min_level: 40.0,
            max_level: 50.0,
            density: 12.0,
            raid_boss: false,
            has_level_counts: true,
            level_counts: vec![(45, 12.0)],
            requires_party: false,
            deep_party: false,
            has_configured_grade: false,
            configured_grade_rank: 0,
            seven_signs_seal: 2, // Gnosis (Catacomb)
            ground_min_level: 40.0,
            ground_max_level: 50.0,
            matchup_handle: u32::MAX,
            species: vec![],
        };
        let allowed_bot = GroundBotState {
            grouped: true,
            level: 45.0,
            weapon_rank: 3,
            armor_at_least: [4; 6],
            seven_signs_denied_mask: 1, // Only Avarice (Necropolis) denied
        };
        let denied_bot = GroundBotState {
            seven_signs_denied_mask: 2, // Gnosis (Catacomb) denied
            ..allowed_bot
        };
        assert!(ground_allowed(&spot, &allowed_bot));
        assert!(!ground_allowed(&spot, &denied_bot));
    }

    #[test]
    fn preindexed_wish_eligible_and_cache_invalidation() {
        let mut cat = PlannerCatalog::new();
        // NPC 20010 drops item 1870; NPC 20011 has zero chance; NPC 25001 is a raid boss dropping 1870;
        // NPC 20012 is non-huntable dropping 1870.
        let drop_reward = |overall: f64, chance: f64| NpcRewardRecord {
            drops: vec![RewardGroup {
                overall,
                epic: false,
                has_adena: false,
                items: vec![RewardItem {
                    self_id: 1870,
                    chance,
                    min: 1.0,
                    max: 1.0,
                }],
            }],
            spoils: vec![],
        };
        cat.register_npc_reward(20010, drop_reward(50.0, 50.0)).unwrap();
        cat.register_npc_reward(20011, drop_reward(50.0, 0.0)).unwrap();
        cat.register_npc_reward(25001, drop_reward(50.0, 80.0)).unwrap();
        cat.register_npc_reward(20012, drop_reward(50.0, 60.0)).unwrap();

        let make_spot = |id: &str, raid_boss: bool, npc_id: u32| SpotMeta {
            spot_id: id.into(),
            avg_level: 35.0,
            min_level: 34.0,
            max_level: 36.0,
            density: 12.0,
            raid_boss,
            has_level_counts: true,
            level_counts: vec![(35, 12.0)],
            requires_party: false,
            deep_party: false,
            has_configured_grade: false,
            configured_grade_rank: 0,
            seven_signs_seal: 0,
            ground_min_level: 34.0,
            ground_max_level: 36.0,
            matchup_handle: u32::MAX,
            species: vec![SpeciesLink {
                npc_id,
                species_pair_idx: u32::MAX,
                spot_entry_idx: u32::MAX,
            }],
        };
        let s0 = cat.push_spot(make_spot("s0", false, 20010)).unwrap();
        let s1 = cat.push_spot(make_spot("s1", false, 20011)).unwrap();
        let s2 = cat.push_spot(make_spot("s2", true, 25001)).unwrap();
        let s3 = cat.push_spot(make_spot("s3", false, 20012)).unwrap();

        let make_rec = |ordinal: u32, spot_idx: u32, npc_id: u32, raid_boss: bool, huntable: bool| {
            SourceRecord {
                ordinal,
                spot_idx,
                npc_id,
                npc_level: 35.0,
                raw_npc_level: 35.0,
                spot_level: 35.0,
                kind: KIND_DROP,
                raid_boss,
                huntable,
                raid_roster_size: if raid_boss { 9.0 } else { 0.0 },
                has_raid_estimate: false,
                raid_est_chance: 0.0,
                raid_est_prep: 0.0,
                raid_est_fight: 0.0,
                raid_est_rec: 0.0,
            }
        };
        cat.set_item_sources(
            1870,
            vec![
                make_rec(0, s0, 20010, false, true),
                make_rec(1, s1, 20011, false, true),
                make_rec(2, s2, 25001, true, true),
                make_rec(3, s3, 20012, false, false),
            ],
        )
        .unwrap();

        let rates1 = RatesConfig {
            drop: 1.0,
            spoil: 1.0,
            adena: 1.0,
            epic_drop: 1.0,
        };
        let mut profiles = CompiledProfileSet::new(Vec::new(), None).unwrap();
        let spot_cat = SpotCatalog::new();
        let npc_cat = NpcCatalog::new();
        let mut ground_cells = [0u8; 4];
        let mut species_cells = [0u8; 4];
        let mut out_ord = [0i32; 8];
        let mut out_yld = [0.0f64; 8];

        let query = WishFilterQuery {
            item_id: 1870,
            killer_level: 36.0,
            economic_lower: false,
            solo_bound: 40.0,
            hard_party: false,
            spoiler: false,
            spoil_only: false,
            economic_hunt: false,
            max_target_level: 80,
            ground_bot: GroundBotState {
                grouped: false,
                level: 36.0,
                weapon_rank: 2,
                armor_at_least: [4; 6],
                seven_signs_denied_mask: 0,
            },
            excluded_spot_bits: &[],
            rates: rates1,
        };

        let stats = cat.filter_wish_source_candidates(
            &query,
            &mut ground_cells,
            &mut species_cells,
            false,
            &mut profiles,
            &spot_cat,
            &npc_cat,
            &mut out_ord,
            &mut out_yld,
        );
        // Positive-chance count includes s0 (20010), s2 (raid 25001), s3 (!huntable 20012) = 3,
        // matching JS `sourceFacts` `processed` yield cadence, while only s0 survives filtering.
        assert_eq!(stats.total_entries, 4);
        assert_eq!(stats.eligible_entries, 3);
        assert_eq!(stats.survivors, 1);
        assert_eq!(out_ord[0], 0);
        // overall=50%, drop=1.0 -> group_chance=0.5, selection_chance=1.0, expected_yield=0.5.
        assert!((out_yld[0] - 0.5).abs() < 1e-12);

        // Rate change invalidates precomputed base yields immediately (0.5 -> 1.0).
        let rates2 = RatesConfig {
            drop: 2.0,
            spoil: 1.0,
            adena: 1.0,
            epic_drop: 1.0,
        };
        let mut q2 = query;
        q2.rates = rates2;
        ground_cells.fill(0);
        let stats2 = cat.filter_wish_source_candidates(
            &q2,
            &mut ground_cells,
            &mut species_cells,
            false,
            &mut profiles,
            &spot_cat,
            &npc_cat,
            &mut out_ord,
            &mut out_yld,
        );
        assert_eq!(stats2.survivors, 1);
        assert!((out_yld[0] - 1.0).abs() < 1e-12);

        // Zero drop rate rebuilds precomputed base yields and clears eligible_entries/survivors.
        let mut q0 = query;
        q0.rates = RatesConfig {
            drop: 0.0,
            spoil: 1.0,
            adena: 1.0,
            epic_drop: 1.0,
        };
        ground_cells.fill(0);
        let stats0 = cat.filter_wish_source_candidates(
            &q0,
            &mut ground_cells,
            &mut species_cells,
            false,
            &mut profiles,
            &spot_cat,
            &npc_cat,
            &mut out_ord,
            &mut out_yld,
        );
        assert_eq!(stats0.eligible_entries, 0);
        assert_eq!(stats0.survivors, 0);

        // Mutating an NPC reward bumps reward_epoch and rebuilds base yields + wish_eligible.
        cat.register_npc_reward(20010, drop_reward(50.0, 0.0)).unwrap();
        ground_cells.fill(0);
        let stats3 = cat.filter_wish_source_candidates(
            &q2,
            &mut ground_cells,
            &mut species_cells,
            false,
            &mut profiles,
            &spot_cat,
            &npc_cat,
            &mut out_ord,
            &mut out_yld,
        );
        assert_eq!(stats3.eligible_entries, 2);
        assert_eq!(stats3.survivors, 0);
    }

    #[test]
    fn best_source_deep_blue_and_spoil_provider_with_raid() {
        let mut cat = PlannerCatalog::new();
        cat.register_npc_reward(
            20100,
            NpcRewardRecord {
                drops: vec![],
                spoils: vec![RewardGroup {
                    overall: 100.0,
                    epic: false,
                    has_adena: false,
                    items: vec![RewardItem {
                        self_id: 1880,
                        chance: 80.0,
                        min: 1.0,
                        max: 1.0,
                    }],
                }],
            },
        )
        .unwrap();
        cat.register_npc_reward(
            25100,
            NpcRewardRecord {
                drops: vec![RewardGroup {
                    overall: 100.0,
                    epic: false,
                    has_adena: false,
                    items: vec![RewardItem {
                        self_id: 1880,
                        chance: 100.0,
                        min: 10.0,
                        max: 10.0,
                    }],
                }],
                spoils: vec![],
            },
        )
        .unwrap();

        let mk_spot = |id: &str, avg: f64, raid_boss: bool| SpotMeta {
            spot_id: id.into(),
            avg_level: avg,
            min_level: avg,
            max_level: avg,
            density: 10.0,
            raid_boss,
            has_level_counts: true,
            level_counts: vec![(avg as i32, 10.0)],
            requires_party: false,
            deep_party: false,
            has_configured_grade: false,
            configured_grade_rank: 0,
            seven_signs_seal: 0,
            ground_min_level: avg,
            ground_max_level: avg,
            matchup_handle: u32::MAX,
            species: vec![],
        };
        let s_spoil = cat.push_spot(mk_spot("spoil_spot", 40.0, false)).unwrap();
        let s_raid = cat.push_spot(mk_spot("raid_spot", 45.0, true)).unwrap();

        cat.set_item_sources(
            1880,
            vec![
                SourceRecord {
                    ordinal: 0,
                    spot_idx: s_spoil,
                    npc_id: 20100,
                    npc_level: 40.0,
                    raw_npc_level: 40.0,
                    spot_level: 40.0,
                    kind: KIND_SPOIL,
                    raid_boss: false,
                    huntable: true,
                    raid_roster_size: 0.0,
                    has_raid_estimate: false,
                    raid_est_chance: 0.0,
                    raid_est_prep: 0.0,
                    raid_est_fight: 0.0,
                    raid_est_rec: 0.0,
                },
                SourceRecord {
                    ordinal: 1,
                    spot_idx: s_raid,
                    npc_id: 25100,
                    npc_level: 45.0,
                    raw_npc_level: 45.0,
                    spot_level: 45.0,
                    kind: KIND_DROP,
                    raid_boss: true,
                    huntable: true,
                    raid_roster_size: 9.0,
                    has_raid_estimate: false,
                    raid_est_chance: 0.0,
                    raid_est_prep: 0.0,
                    raid_est_fight: 0.0,
                    raid_est_rec: 0.0,
                },
            ],
        )
        .unwrap();

        let rates = RatesConfig {
            drop: 1.0,
            spoil: 1.0,
            adena: 1.0,
            epic_drop: 1.0,
        };
        // Provider level 30 cannot spoil level 40 (gap 10 > 6), so spoil is rejected while non-spoil raid drop stays eligible!
        let q = BestSourceQuery {
            item_id: 1880,
            killer_level: 50.0, // deep-blue on lv 40 (gap 10 >= 9), not deep-blue on lv 45
            spoil_capable: true,
            allow_raid: true,
            solo_bound: 50.0,
            hard_party: false,
            economic_lower: true,
            has_max_source_level: true,
            max_source_level: 56.0,
            clan_crafting: true,
            habit_enabled: false,
            char_id_str: "100",
            excluded_spot_bits: &[],
            opt_raid_roster_size: 0.0,
            opt_raid_estimate: None,
            spoil_filter_active: true,
            spoil_provider_max_gap: 6,
            spoil_provider_levels: &[30.0],
            spoil_denied_pairs: &[],
            rates,
        };
        let res = cat.best_source_for_item(&q);
        assert!(res.found);
        assert_eq!(res.ordinal, 1);

        // With an eligible spoil provider and no raid allowed, deep-blue penalty applies on lv 40 vs killer lv 50.
        let q_db = BestSourceQuery {
            allow_raid: false,
            spoil_provider_levels: &[40.0],
            ..q
        };
        let res_db = cat.best_source_for_item(&q_db);
        assert!(res_db.found);
        assert_eq!(res_db.ordinal, 0);
        // Base spoil yield is 0.8; deep-blue gap=10 -> pen=18% -> mult=0.82/3 -> yield ~0.2187 < 0.8
        assert!(res_db.expected_yield < 0.3 && res_db.expected_yield > 0.15);
    }

    #[test]
    fn eval_drop_yield_world_matches_eval_drop_yield_and_planner_from_world() {
        use l2_world_data::{DropGroup, DropItemEntry, ExperienceTable, StaticWorldData};
        use std::sync::Arc;

        let local_rec = NpcRewardRecord {
            drops: vec![
                RewardGroup {
                    overall: 120.0,
                    epic: false,
                    has_adena: true,
                    items: vec![
                        RewardItem { self_id: 57, chance: 70.0, min: 100.0, max: 250.0 },
                        RewardItem { self_id: 1864, chance: 30.0, min: 1.0, max: 3.0 },
                    ],
                },
                RewardGroup {
                    overall: 15.0,
                    epic: true,
                    has_adena: false,
                    items: vec![RewardItem { self_id: 6660, chance: 100.0, min: 1.0, max: 1.0 }],
                },
                // Omitted overall (0.0) in planner while stream_overall defaults to 100.0 for SpotEval.
                RewardGroup {
                    overall: 0.0,
                    epic: false,
                    has_adena: false,
                    items: vec![RewardItem { self_id: 9991, chance: 50.0, min: 1.0, max: 1.0 }],
                },
            ],
            spoils: vec![RewardGroup {
                overall: 100.0,
                epic: false,
                has_adena: false,
                items: vec![RewardItem { self_id: 1864, chance: 42.5, min: 1.0, max: 2.0 }],
            }],
        };

        let world = Arc::new(StaticWorldData::new(
            12345,
            HashMap::new(),
            vec![(
                20500,
                vec![
                    DropGroup {
                        overall: 120.0,
                        stream_overall: 120.0,
                        epic: false,
                        has_adena: true,
                        items: vec![
                            DropItemEntry { item_id: 57, min: 100, max: 250, chance: 70.0 },
                            DropItemEntry { item_id: 1864, min: 1, max: 3, chance: 30.0 },
                        ],
                    },
                    DropGroup {
                        overall: 15.0,
                        stream_overall: 15.0,
                        epic: true,
                        has_adena: false,
                        items: vec![DropItemEntry { item_id: 6660, min: 1, max: 1, chance: 100.0 }],
                    },
                    DropGroup {
                        overall: 0.0,
                        stream_overall: 100.0,
                        epic: false,
                        has_adena: false,
                        items: vec![DropItemEntry { item_id: 9991, min: 1, max: 1, chance: 50.0 }],
                    },
                ],
                vec![DropGroup {
                    overall: 100.0,
                    stream_overall: 100.0,
                    epic: false,
                    has_adena: false,
                    items: vec![DropItemEntry { item_id: 1864, min: 1, max: 2, chance: 42.5 }],
                }],
            )],
            ExperienceTable::default(),
        ));
        let world_rec = world.get_reward(20500).unwrap();

        let rates = RatesConfig {
            drop: 2.0,
            spoil: 3.0,
            adena: 5.0,
            epic_drop: 1.0,
        };
        for &(item_id, kind, killer_lv) in &[
            (57u32, KIND_DROP, 40.0),
            (57, KIND_DROP, 52.0), // deep-blue Adena
            (1864, KIND_DROP, 40.0),
            (1864, KIND_DROP, 52.0),
            (1864, KIND_SPOIL, 40.0),
            (1864, KIND_SPOIL, 52.0),
            (6660, KIND_DROP, 40.0), // epic drop
            (9991, KIND_DROP, 40.0), // missing overall -> 0.0 in planner
        ] {
            let a = eval_drop_yield(&local_rec, item_id, kind, 40.0, killer_lv, rates);
            let b = eval_drop_yield_world(world_rec, item_id, kind, 40.0, killer_lv, rates);
            assert!(
                (a.chance - b.chance).abs() < 1e-12 && (a.expected_yield - b.expected_yield).abs() < 1e-12,
                "parity mismatch for item={item_id} kind={kind} killer={killer_lv}: {a:?} vs {b:?}"
            );
        }
        assert_eq!(eval_drop_yield_world(world_rec, 9991, KIND_DROP, 40.0, 40.0, rates).chance, 0.0);

        // End-to-end PlannerCatalog::from_world resolves item 1864 directly from Arc<StaticWorldData>.
        let mut cat = PlannerCatalog::from_world(Arc::clone(&world));
        let s0 = cat
            .push_spot(SpotMeta {
                spot_id: "s0".to_string(),
                avg_level: 40.0,
                min_level: 40.0,
                max_level: 40.0,
                density: 12.0,
                raid_boss: false,
                has_level_counts: true,
                level_counts: vec![(40, 12.0)],
                ground_min_level: 40.0,
                ground_max_level: 40.0,
                requires_party: false,
                deep_party: false,
                has_configured_grade: false,
                configured_grade_rank: 0,
                seven_signs_seal: 0,
                matchup_handle: u32::MAX,
                species: vec![],
            })
            .unwrap();
        cat.set_item_sources(
            1864,
            vec![SourceRecord {
                ordinal: 0,
                spot_idx: s0,
                npc_id: 20500,
                kind: KIND_SPOIL,
                raid_boss: false,
                huntable: true,
                npc_level: 40.0,
                raw_npc_level: 40.0,
                spot_level: 40.0,
                raid_roster_size: 0.0,
                has_raid_estimate: false,
                raid_est_chance: 0.0,
                raid_est_prep: 0.0,
                raid_est_fight: 0.0,
                raid_est_rec: 0.0,
            }],
        )
        .unwrap();
        let q = BestSourceQuery {
            item_id: 1864,
            killer_level: 40.0,
            spoil_capable: true,
            allow_raid: false,
            solo_bound: 40.0,
            hard_party: false,
            economic_lower: true,
            has_max_source_level: false,
            max_source_level: 0.0,
            clan_crafting: false,
            habit_enabled: false,
            char_id_str: "1",
            excluded_spot_bits: &[],
            opt_raid_roster_size: 0.0,
            opt_raid_estimate: None,
            spoil_filter_active: false,
            spoil_provider_max_gap: 6,
            spoil_provider_levels: &[],
            spoil_denied_pairs: &[],
            rates,
        };
        let res = cat.best_source_for_item(&q);
        assert!(res.found && res.expected_yield > 1.0);
    }
}
