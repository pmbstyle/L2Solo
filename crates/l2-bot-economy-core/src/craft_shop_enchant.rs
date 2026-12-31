//! Pure-safe Rust port of `CraftShopService` and `ColdSafeEnchantService`.
//!
//! Covers:
//! - Section A — `CraftShopService`: typed 35-station Giran layout tables,
//!   outer-perimeter stall geometry, slot/station resolution, craft eligibility,
//!   product manufacture fee scaling, top-weapon & published station catalogs,
//!   shop profile normalization, and workshop listing scoring/diffing.
//! - Section B — `ColdSafeEnchantService`: Chronicle 4 enchant scroll table,
//!   grade/slot safe caps (+3 normal, +4 full-body slot 15, Int16LE ceiling
//!   32767), target needs & held scroll scanning, greedy safe-enchant planner,
//!   summary & consumed inventory updates, weapon scroll purchase & spoiler
//!   restock calculators, and warehouse request generation.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::price_belief::{learn, BeliefObservation, PriceBelief, S0};

// ============================================================================
// Shared JS-Parity Helpers
// ============================================================================

/// JS-compatible `Math.round(x)`.
#[inline]
fn js_round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    if (-0.5..0.0).contains(&x) {
        return -0.0;
    }
    let f = x.floor();
    if x - f >= 0.5 {
        f + 1.0
    } else {
        f
    }
}

/// JS-compatible `Number(x || 0)` finite guard: returns `0.0` for `NaN`,
/// `+/-0.0`, or non-finite values? Wait: in JS `Infinity || 0` is `Infinity`,
/// whereas `NaN || 0` is `0`. For bounded quantities we distinguish finite vs
/// `NaN` via `finite_or_zero` when `NaN` or `<= 0` must collapse to `0.0`.
#[inline]
fn finite_or_zero(value: f64) -> f64 {
    if value.is_finite() && value != 0.0 {
        value
    } else {
        0.0
    }
}

#[inline]
fn nonneg_finite(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

#[inline]
fn is_js_safe_nonneg_int(value: f64) -> bool {
    const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
    value.is_finite() && (0.0..=MAX_SAFE_INTEGER).contains(&value) && value.fract() == 0.0
}

fn truncate_utf16(text: &str, max_units: usize) -> String {
    let mut used = 0usize;
    let mut end_byte = 0usize;
    for (idx, ch) in text.char_indices() {
        let len16 = ch.len_utf16();
        if used + len16 > max_units {
            break;
        }
        used += len16;
        end_byte = idx + ch.len_utf8();
    }
    text.get(..end_byte).unwrap_or("").to_string()
}

// ============================================================================
// Section A — CraftShopService Pure Core
// ============================================================================

/// Maximum public recipe entries published by a craft shop or workshop.
pub const MAX_PUBLIC_RECIPES: usize = 16;

/// Maximum workshop title length in UTF-16 code units (`title.slice(0, 52)`).
pub const MAX_SHOP_TITLE_LEN: usize = 52;

/// Reserved slot base index for generated Giran craft station accounts.
pub const SERVICE_SLOT_BASE: u64 = 10_000;

/// Giran plaza Z coordinate (`ShopPlaces.PLAZAS.Giran.locZ`).
pub const CRAFT_LOC_Z: i32 = -3466;

/// Default Giran craft station class ID (Warsmith).
pub const STATION_CRAFTER_CLASS_ID: i32 = 57;

/// Default Giran craft station character level.
pub const STATION_CRAFTER_LEVEL: i32 = 70;

/// Chronicle 4 maximum level (`ProgressionCap.C4_MAX_LEVEL`).
pub const C4_MAX_LEVEL: i32 = 78;

/// Create Item skill ID (`CraftEligibility.CREATE_ITEM_SKILL_ID`).
pub const CREATE_ITEM_SKILL_ID: i32 = 172;

/// Signed 32-bit Adena ceiling (`BotEconomyPricing.MAX_ADENA`).
pub const MAX_ADENA: i64 = 2_147_483_647;

/// Number of Giran craft stations in `STATION_LAYOUT`.
pub const CRAFT_STATION_COUNT: usize = 35;

/// Rectangular plaza boundary inset by store margin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlazaBounds {
    pub min_x: i32,
    pub max_x: i32,
    pub min_y: i32,
    pub max_y: i32,
}

/// Giran plaza outer stall frame (`ShopPlaces.stallBounds('Giran')`).
pub const GIRAN_CRAFT_OUTER: PlazaBounds = PlazaBounds {
    min_x: 80_971,
    max_x: 82_887,
    min_y: 147_722,
    max_y: 149_490,
};

/// 3D world coordinates for a craft stall.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CraftLoc {
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
}

/// Static station specification mirroring `CraftShopService.STATION_LAYOUT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CraftStationSpec {
    pub id: &'static str,
    pub grade: &'static str,
    pub category: &'static str,
    pub title: &'static str,
    pub recipe_ids: Option<&'static [i32]>,
}

/// Resolved craft station with its physical Giran stall coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CraftStation {
    pub id: &'static str,
    pub grade: &'static str,
    pub category: &'static str,
    pub title: &'static str,
    pub recipe_ids: Option<&'static [i32]>,
    pub loc: CraftLoc,
}

/// Static station layout in slot-preserving order (append-only; 35 entries).
pub const STATION_LAYOUT: [CraftStationSpec; CRAFT_STATION_COUNT] = [
    CraftStationSpec {
        id: "d_heavy",
        grade: "d",
        category: "heavy",
        title: "D Heavy: Brigandine Set",
        recipe_ids: Some(&[79, 263, 266, 268, 271]),
    },
    CraftStationSpec {
        id: "d_robe",
        grade: "d",
        category: "robe",
        title: "D Robe: Mithril Set",
        recipe_ids: Some(&[82, 83, 272]),
    },
    CraftStationSpec {
        id: "d_light",
        grade: "d",
        category: "light",
        title: "D Light: Manticore Set",
        recipe_ids: Some(&[80, 81, 267]),
    },
    CraftStationSpec {
        id: "d_weapons",
        grade: "d",
        category: "weapons",
        title: "D Grade Weapons",
        recipe_ids: None,
    },
    CraftStationSpec {
        id: "d_jewelry",
        grade: "d",
        category: "jewelry",
        title: "D Jewelry",
        recipe_ids: Some(&[50, 51, 52]),
    },
    CraftStationSpec {
        id: "c_heavy",
        grade: "c",
        category: "heavy",
        title: "C Heavy: Full Plate Set",
        recipe_ids: Some(&[124, 303, 305, 307]),
    },
    CraftStationSpec {
        id: "c_robe",
        grade: "c",
        category: "robe",
        title: "C Robes: Karmian & Divine",
        recipe_ids: Some(&[100, 92, 282, 288, 126, 127, 302, 309]),
    },
    CraftStationSpec {
        id: "c_light",
        grade: "c",
        category: "light",
        title: "C Light: Plated Leather Set",
        recipe_ids: Some(&[104, 105, 283]),
    },
    CraftStationSpec {
        id: "c_weapons_top",
        grade: "c",
        category: "weapons",
        title: "C Weapons: Top",
        recipe_ids: Some(&[246, 247, 248, 249, 250, 252, 313]),
    },
    CraftStationSpec {
        id: "c_jewelry",
        grade: "c",
        category: "jewelry",
        title: "C Jewelry",
        recipe_ids: Some(&[59, 63, 261]),
    },
    CraftStationSpec {
        id: "b_heavy",
        grade: "b",
        category: "heavy",
        title: "B Heavy: Blue Wolf & Doom",
        recipe_ids: Some(&[386, 390, 406, 410, 422, 392, 408, 412, 428, 384]),
    },
    CraftStationSpec {
        id: "b_robe",
        grade: "b",
        category: "robe",
        title: "B Robes: Avadon/BW/Doom",
        recipe_ids: Some(&[372, 374, 376, 426, 398, 402, 400, 404]),
    },
    CraftStationSpec {
        id: "b_light",
        grade: "b",
        category: "light",
        title: "B Light: Blue Wolf & Doom",
        recipe_ids: Some(&[394, 410, 422, 396, 412, 428]),
    },
    CraftStationSpec {
        id: "b_weapons",
        grade: "b",
        category: "weapons",
        title: "B Weapons: Top",
        recipe_ids: Some(&[439, 459, 461, 463, 465, 467, 469, 471, 473]),
    },
    CraftStationSpec {
        id: "b_jewelry",
        grade: "b",
        category: "jewelry",
        title: "B Jewelry: Black Ore",
        recipe_ids: Some(&[335, 337, 339]),
    },
    CraftStationSpec {
        id: "a_heavy",
        grade: "a",
        category: "heavy",
        title: "A Heavy: DC & Tallum",
        recipe_ids: Some(&[554, 562, 564, 546, 538, 534, 556, 566, 548, 540]),
    },
    CraftStationSpec {
        id: "a_robe",
        grade: "a",
        category: "robe",
        title: "A Robes: DC/Tallum/NM/Maj",
        recipe_ids: Some(&[526, 524, 528, 530]),
    },
    CraftStationSpec {
        id: "a_light",
        grade: "a",
        category: "light",
        title: "A Light: DC/Tallum/NM/Maj",
        recipe_ids: Some(&[514, 516, 518, 520]),
    },
    CraftStationSpec {
        id: "a_weapons",
        grade: "a",
        category: "weapons",
        title: "A Grade: Core Weapons",
        recipe_ids: Some(&[572, 580, 586, 592, 598, 602]),
    },
    CraftStationSpec {
        id: "a_jewelry",
        grade: "a",
        category: "jewelry",
        title: "A Jewelry: Phoenix & Majestic",
        recipe_ids: Some(&[614, 616, 618, 620, 622, 624]),
    },
    CraftStationSpec {
        id: "a_heavy_elite",
        grade: "a",
        category: "heavy",
        title: "A Heavy: Nightmare & Majestic",
        recipe_ids: Some(&[558, 568, 550, 542, 536, 560, 570, 552, 544]),
    },
    CraftStationSpec {
        id: "s_heavy",
        grade: "s",
        category: "heavy",
        title: "S Heavy: Imperial Crusader",
        recipe_ids: Some(&[653, 655, 657, 659, 661, 663]),
    },
    CraftStationSpec {
        id: "s_robe",
        grade: "s",
        category: "robe",
        title: "S Robe: Major Arcana",
        recipe_ids: Some(&[673, 675, 677, 679]),
    },
    CraftStationSpec {
        id: "s_light",
        grade: "s",
        category: "light",
        title: "S Light: Draconic",
        recipe_ids: Some(&[665, 667, 669, 671]),
    },
    CraftStationSpec {
        id: "s_weapons",
        grade: "s",
        category: "weapons",
        title: "S Grade: Core Weapons",
        recipe_ids: Some(&[627, 629, 631, 633, 637, 639, 641, 643, 645, 775]),
    },
    CraftStationSpec {
        id: "s_jewelry",
        grade: "s",
        category: "jewelry",
        title: "S Jewelry: Tateossian",
        recipe_ids: Some(&[647, 649, 651]),
    },
    CraftStationSpec {
        id: "resource_core",
        grade: "resource",
        category: "core",
        title: "Resources: Molds & Alloys",
        recipe_ids: Some(&[27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 497]),
    },
    CraftStationSpec {
        id: "resource_master",
        grade: "resource",
        category: "master",
        title: "Resources: Maestro Components",
        recipe_ids: Some(&[474, 475, 476, 477, 607, 608, 609, 610, 611, 612]),
    },
    CraftStationSpec {
        id: "c_weapons_entry",
        grade: "c",
        category: "weapons",
        title: "C Weapons: Entry",
        recipe_ids: Some(&[191, 192, 198, 199, 201, 205]),
    },
    CraftStationSpec {
        id: "c_weapons_mid",
        grade: "c",
        category: "weapons",
        title: "C Weapons: Mid",
        recipe_ids: Some(&[208, 209, 213, 214, 216, 217, 312]),
    },
    CraftStationSpec {
        id: "c_weapons_late",
        grade: "c",
        category: "weapons",
        title: "C Weapons: Late",
        recipe_ids: Some(&[220, 222, 223, 228, 230, 234, 237, 238, 240]),
    },
    CraftStationSpec {
        id: "b_weapons_entry",
        grade: "b",
        category: "weapons",
        title: "B Weapons: Entry",
        recipe_ids: Some(&[437, 441, 443, 445, 447, 449, 451, 453, 455, 457]),
    },
    CraftStationSpec {
        id: "b_armor_zubei",
        grade: "b",
        category: "armor",
        title: "B Armor: Zubei Sets",
        recipe_ids: Some(&[342, 344, 434, 424, 430, 432, 362, 364, 368, 370]),
    },
    CraftStationSpec {
        id: "b_armor_avadon",
        grade: "b",
        category: "armor",
        title: "B Armor: Avadon Heavy & Light",
        recipe_ids: Some(&[358, 360, 366, 479]),
    },
    CraftStationSpec {
        id: "b_jewelry_entry",
        grade: "b",
        category: "jewelry",
        title: "B Jewelry: Adamantite",
        recipe_ids: Some(&[329, 331, 333]),
    },
];

/// Visible market perimeter ordering (`CraftShopService.STATION_LOCATION_ORDER`).
pub const STATION_LOCATION_ORDER: [&str; CRAFT_STATION_COUNT] = [
    "d_heavy",
    "d_robe",
    "d_light",
    "d_weapons",
    "d_jewelry",
    "c_heavy",
    "c_robe",
    "c_light",
    "c_weapons_entry",
    "c_weapons_mid",
    "c_weapons_late",
    "c_weapons_top",
    "c_jewelry",
    "b_armor_zubei",
    "b_armor_avadon",
    "b_heavy",
    "b_robe",
    "b_light",
    "b_weapons_entry",
    "b_weapons",
    "b_jewelry_entry",
    "b_jewelry",
    "a_heavy",
    "a_robe",
    "a_light",
    "a_weapons",
    "a_jewelry",
    "a_heavy_elite",
    "s_heavy",
    "s_robe",
    "s_light",
    "s_weapons",
    "s_jewelry",
    "resource_core",
    "resource_master",
];

/// Station crafter template (`CraftShopService.STATION_CRAFTER`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StationCrafter {
    pub class_id: i32,
    pub level: i32,
}

/// Default station crafter descriptor.
pub const STATION_CRAFTER: StationCrafter = StationCrafter {
    class_id: STATION_CRAFTER_CLASS_ID,
    level: STATION_CRAFTER_LEVEL,
};

/// Returns `STATION_CRAFTER` with level clamped to `[1, min(max_level, content_cap)]`.
pub fn station_crafter(max_level: i32, content_cap: i32) -> StationCrafter {
    let cap = max_level.min(content_cap).clamp(1, C4_MAX_LEVEL);
    StationCrafter {
        class_id: STATION_CRAFTER.class_id,
        level: STATION_CRAFTER.level.clamp(1, cap),
    }
}

/// Computes a single perimeter stall coordinate at `index` of `count` around `bounds`.
pub fn perimeter_stall_at(
    bounds: PlazaBounds,
    count: usize,
    index: usize,
    loc_z: i32,
) -> CraftLoc {
    if count == 0 {
        return CraftLoc {
            loc_x: bounds.min_x,
            loc_y: bounds.min_y,
            loc_z,
        };
    }
    let width = f64::from(bounds.max_x - bounds.min_x);
    let height = f64::from(bounds.max_y - bounds.min_y);
    let perimeter = 2.0 * (width + height);
    let distance = (perimeter * (index as f64)) / (count as f64);
    if distance < width {
        CraftLoc {
            loc_x: js_round(f64::from(bounds.min_x) + distance) as i32,
            loc_y: bounds.min_y,
            loc_z,
        }
    } else if distance < width + height {
        CraftLoc {
            loc_x: bounds.max_x,
            loc_y: js_round(f64::from(bounds.min_y) + distance - width) as i32,
            loc_z,
        }
    } else if distance < 2.0 * width + height {
        CraftLoc {
            loc_x: js_round(f64::from(bounds.max_x) - (distance - width - height)) as i32,
            loc_y: bounds.max_y,
            loc_z,
        }
    } else {
        CraftLoc {
            loc_x: bounds.min_x,
            loc_y: js_round(f64::from(bounds.max_y) - (distance - 2.0 * width - height)) as i32,
            loc_z,
        }
    }
}

/// Generates `count` evenly spaced stall coordinates around the outer `bounds` perimeter.
pub fn perimeter_stalls(bounds: PlazaBounds, count: usize, loc_z: i32) -> Vec<CraftLoc> {
    (0..count)
        .map(|index| perimeter_stall_at(bounds, count, index, loc_z))
        .collect()
}

/// Returns all 35 outer-frame Giran craft stall coordinates (`GiranCraftStalls`).
pub fn giran_craft_stalls() -> [CraftLoc; CRAFT_STATION_COUNT] {
    let mut out = [CraftLoc {
        loc_x: 0,
        loc_y: 0,
        loc_z: CRAFT_LOC_Z,
    }; CRAFT_STATION_COUNT];
    for (index, slot) in out.iter_mut().enumerate() {
        *slot = perimeter_stall_at(GIRAN_CRAFT_OUTER, CRAFT_STATION_COUNT, index, CRAFT_LOC_Z);
    }
    out
}

/// Computes the Giran stall coordinate for `STATION_LAYOUT[index]`.
pub fn station_loc_for_index(index: usize) -> CraftLoc {
    let clamped_idx = if index < CRAFT_STATION_COUNT {
        index
    } else {
        index % CRAFT_STATION_COUNT
    };
    let id = STATION_LAYOUT[clamped_idx].id;
    let order_idx = STATION_LOCATION_ORDER
        .iter()
        .position(|&candidate| candidate == id)
        .unwrap_or(clamped_idx);
    perimeter_stall_at(
        GIRAN_CRAFT_OUTER,
        CRAFT_STATION_COUNT,
        order_idx,
        CRAFT_LOC_Z,
    )
}

/// Builds a [`CraftStation`] from `STATION_LAYOUT[index]`.
pub fn craft_station_at(index: usize) -> CraftStation {
    let clamped_idx = index % CRAFT_STATION_COUNT;
    let spec = STATION_LAYOUT[clamped_idx];
    CraftStation {
        id: spec.id,
        grade: spec.grade,
        category: spec.category,
        title: spec.title,
        recipe_ids: spec.recipe_ids,
        loc: station_loc_for_index(clamped_idx),
    }
}

/// Returns all 35 [`CraftStation`] entries in slot order (`CraftStations`).
pub fn craft_stations() -> Vec<CraftStation> {
    (0..CRAFT_STATION_COUNT).map(craft_station_at).collect()
}

/// Resolves a numeric slot (including reserved `10000..10035` service slots) to a station.
pub fn station_for_slot(slot: f64) -> CraftStation {
    let raw_slot = if slot.is_finite() {
        slot.abs().floor()
    } else {
        0.0
    };
    let len = CRAFT_STATION_COUNT as f64;
    let service_slot = if raw_slot >= (SERVICE_SLOT_BASE as f64)
        && raw_slot < (SERVICE_SLOT_BASE as f64) + len
    {
        raw_slot - (SERVICE_SLOT_BASE as f64)
    } else {
        raw_slot
    };
    let index = if service_slot.is_finite() && service_slot >= 0.0 {
        ((service_slot as u64) % (CRAFT_STATION_COUNT as u64)) as usize
    } else {
        0
    };
    craft_station_at(index)
}

/// Extracts the 0-based station slot from `bot_craft_<N>` account name or
/// `generated_index` in `10000..10035` (`CraftShopService.serviceStationSlot`).
pub fn service_station_slot(
    account_name: Option<&str>,
    username: Option<&str>,
    generated_index: Option<f64>,
) -> Option<usize> {
    let name = account_name
        .filter(|s| !s.is_empty())
        .or(username)
        .unwrap_or("");
    const PREFIX: &[u8] = b"bot_craft_";
    if name
        .as_bytes()
        .get(..PREFIX.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(PREFIX))
    {
        if let Some(suffix) = name.get(PREFIX.len()..) {
            if !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()) {
                if let Ok(parsed) = suffix.parse::<usize>() {
                    return Some(parsed.saturating_sub(1));
                }
            }
        }
    }
    if let Some(gen_idx) = generated_index {
        let len = CRAFT_STATION_COUNT as f64;
        if gen_idx.is_finite()
            && gen_idx >= (SERVICE_SLOT_BASE as f64)
            && gen_idx < (SERVICE_SLOT_BASE as f64) + len
        {
            return Some((gen_idx - (SERVICE_SLOT_BASE as f64)) as usize);
        }
    }
    None
}

/// Minimal bot/crafter state inputs required by `CraftShopService` pure helpers.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CraftShopState {
    pub character_id: f64,
    pub name: String,
    pub account_name: Option<String>,
    pub username: Option<String>,
    pub class_id: i32,
    pub level: i32,
    pub craft_level: Option<f64>,
    pub dwarven_craft_level: Option<f64>,
    pub tree_craft_level: Option<f64>,
    pub generated_index: Option<f64>,
    pub craft_station_id: Option<String>,
    pub current_region: Option<String>,
    pub loc: Option<CraftLoc>,
    pub custom_shop: Option<CustomCraftShop>,
    pub workshop: Option<WorkshopListing>,
}

/// Persisted custom `stats.craftShop` snapshot.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CustomCraftShop {
    pub title: Option<String>,
    pub loc: Option<CraftLoc>,
    pub entries: Vec<CraftShopEntry>,
}

/// A single manufactured recipe entry in a craft shop profile.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CraftShopEntry {
    pub recipe_id: i32,
    pub price: f64,
}

/// Normalized craft shop profile returned by [`profile_for`].
#[derive(Debug, Clone, PartialEq)]
pub struct CraftShopProfile {
    pub shop_type: &'static str,
    pub title: String,
    pub town: &'static str,
    pub loc: CraftLoc,
    pub station_id: &'static str,
    pub entries: Vec<CraftShopEntry>,
}

/// Pure recipe + product metadata needed for pricing, eligibility, and catalogs.
#[derive(Debug, Clone, PartialEq)]
pub struct CraftRecipe {
    pub recipe_id: i32,
    pub level: f64,
    pub product_id: i32,
    pub product_count: f64,
    pub mp_cost: f64,
    pub success_rate: f64,
    pub product_price: f64,
    pub product_kind: String,
    pub product_rank: String,
}

/// Workshop listing entry (`stats.workshop.entries[]`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorkshopEntry {
    pub recipe_id: i32,
    pub price: i64,
    pub first_price: i64,
    pub earned: f64,
    pub fills: f64,
}

/// Workshop listing (`stats.workshop`).
#[derive(Debug, Clone, PartialEq)]
pub struct WorkshopListing {
    pub title: String,
    pub entries: Vec<WorkshopEntry>,
    pub town: Option<String>,
    pub loc: Option<CraftLoc>,
}

/// Result of [`listing`].
#[derive(Debug, Clone, PartialEq)]
pub enum ListingOutcome {
    Unchanged,
    Updated(WorkshopListing),
}

/// Returns `true` when `state` represents a Giran station service bot.
pub fn is_station_service(state: &CraftShopState) -> bool {
    let has_station_id = state
        .craft_station_id
        .as_deref()
        .is_some_and(|s| !s.is_empty());
    has_station_id
        || service_station_slot(
            state.account_name.as_deref(),
            state.username.as_deref(),
            state.generated_index,
        )
        .is_some()
}

/// Resolves the physical station assigned to `state` (`CraftShopService.stationFor`).
pub fn station_for(state: &CraftShopState) -> CraftStation {
    if let Some(service_slot) = service_station_slot(
        state.account_name.as_deref(),
        state.username.as_deref(),
        state.generated_index,
    ) {
        return station_for_slot(service_slot as f64);
    }
    if let Some(station_id) = state.craft_station_id.as_deref() {
        if let Some(idx) = STATION_LAYOUT.iter().position(|spec| spec.id == station_id) {
            return craft_station_at(idx);
        }
    }
    let fallback_slot = state.generated_index.unwrap_or(state.character_id);
    station_for_slot(fallback_slot)
}

/// Resolves the station stall coordinates for `character_id` (`CraftShopService.locationFor`).
pub fn location_for(character_id: f64) -> CraftLoc {
    station_for_slot(character_id).loc
}

/// Computes effective Create Item craft level (`CraftEligibility.craftLevelFor`).
pub fn craft_level_of(state: &CraftShopState) -> f64 {
    if let Some(learned) = state.craft_level.or(state.dwarven_craft_level) {
        return finite_or_zero(learned);
    }
    finite_or_zero(state.tree_craft_level.unwrap_or(0.0))
}

/// Returns `true` when `state` has a positive finite craft level (`isServiceCrafter`).
pub fn is_service_crafter(state: &CraftShopState) -> bool {
    let level = craft_level_of(state);
    level.is_finite() && level > 0.0
}

/// Returns `true` when `state` can craft `recipe` (`CraftEligibility.canCraft`).
pub fn can_craft(state: &CraftShopState, recipe_level: f64) -> bool {
    let level = craft_level_of(state);
    level.is_finite() && recipe_level.is_finite() && recipe_level > 0.0 && level >= recipe_level
}

/// Station whose recipes seed a non-station crafter's default portfolio (`portfolioStationFor`).
pub fn portfolio_station_for(state: &CraftShopState) -> CraftStation {
    if is_station_service(state) {
        return station_for(state);
    }
    let craft_level = craft_level_of(state);
    let grade = if craft_level >= 9.0 {
        "s"
    } else if craft_level >= 7.0 {
        "a"
    } else if craft_level >= 5.0 {
        "b"
    } else if craft_level >= 4.0 {
        "c"
    } else {
        "d"
    };
    let idx = STATION_LAYOUT
        .iter()
        .position(|spec| spec.grade == grade && spec.category == "heavy")
        .unwrap_or(0);
    craft_station_at(idx)
}

/// Scales a base Adena price by `adena_rate` (`BotEconomyPricing.scalePrice`).
pub fn scale_price(value: f64, adena_rate: f64, minimum: i64) -> i64 {
    let rate = if adena_rate.is_finite() && adena_rate != 0.0 {
        adena_rate.max(0.01)
    } else {
        1.0
    };
    let raw = nonneg_finite(value);
    let scaled = (raw * rate).floor();
    let floored = if scaled.is_finite() {
        scaled.max(minimum as f64)
    } else {
        minimum as f64
    };
    (floored.min(MAX_ADENA as f64)) as i64
}

/// Computes the base manufacture fee for `recipe` (`CraftShopService.productPrice`).
pub fn product_price(recipe: &CraftRecipe, adena_rate: f64) -> i64 {
    let count = if recipe.product_count.is_finite() && recipe.product_count > 1.0 {
        recipe.product_count
    } else {
        1.0
    };
    let unit_price = finite_or_zero(recipe.product_price);
    let value = unit_price * count;
    let mp_cost = finite_or_zero(recipe.mp_cost);
    let base = js_round(value * 0.03) + mp_cost * 10.0;
    let clamped = if base.is_finite() {
        base.clamp(100.0, 1_000_000.0)
    } else {
        0.0
    };
    scale_price(clamped, adena_rate, 1)
}

/// Filters `dwarven_recipes` down to those craftable by `state` (`availableRecipes`).
pub fn available_recipes<'a>(
    state: &CraftShopState,
    dwarven_recipes: &'a [CraftRecipe],
) -> Vec<&'a CraftRecipe> {
    if !is_service_crafter(state) {
        return Vec::new();
    }
    dwarven_recipes
        .iter()
        .filter(|recipe| can_craft(state, recipe.level))
        .collect()
}

fn compare_weapon_score(left: &[f64; 4], right: &[f64; 4]) -> std::cmp::Ordering {
    for idx in 0..4 {
        let ord = left[idx].total_cmp(&right[idx]);
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    std::cmp::Ordering::Equal
}

/// Selects the top craftable weapon recipe per `Weapon.*` kind for `grade`, sorted by `recipe_id`.
pub fn top_weapon_recipes<'a>(
    grade: &str,
    allowed_recipes: &[&'a CraftRecipe],
) -> Vec<&'a CraftRecipe> {
    let mut best_by_kind: HashMap<&str, (&CraftRecipe, [f64; 4])> = HashMap::new();
    for &recipe in allowed_recipes {
        if !recipe.product_rank.eq_ignore_ascii_case(grade)
            || !recipe.product_kind.starts_with("Weapon.")
        {
            continue;
        }
        let score = [
            finite_or_zero(recipe.level),
            finite_or_zero(recipe.product_price),
            finite_or_zero(recipe.success_rate),
            f64::from(recipe.recipe_id),
        ];
        match best_by_kind.get(recipe.product_kind.as_str()) {
            Some((_, cur_score))
                if compare_weapon_score(&score, cur_score) != std::cmp::Ordering::Greater => {}
            _ => {
                best_by_kind.insert(recipe.product_kind.as_str(), (recipe, score));
            }
        }
    }
    let mut out: Vec<&'a CraftRecipe> = best_by_kind.into_values().map(|(r, _)| r).collect();
    out.sort_by_key(|a| a.recipe_id);
    out
}

/// Returns the ordered subset of `allowed_recipes` published by `station` (`stationRecipes`).
pub fn station_recipes<'a>(
    station: &CraftStationSpec,
    allowed_recipes: &[&'a CraftRecipe],
) -> Vec<&'a CraftRecipe> {
    if let Some(recipe_ids) = station.recipe_ids {
        let by_id: HashMap<i32, &CraftRecipe> = allowed_recipes
            .iter()
            .copied()
            .map(|r| (r.recipe_id, r))
            .collect();
        return recipe_ids
            .iter()
            .filter_map(|id| by_id.get(id).copied())
            .collect();
    }
    if station.category == "weapons" {
        top_weapon_recipes(station.grade, allowed_recipes)
    } else {
        Vec::new()
    }
}

/// Deduplicated Giran station publication record (`publishedStationRecipes`).
#[derive(Debug, Clone, PartialEq)]
pub struct PublishedStationRecipes<'a> {
    pub recipes: Vec<&'a CraftRecipe>,
    pub recipe_ids: HashSet<i32>,
    pub station_by_recipe_id: HashMap<i32, usize>,
}

/// Computes the global deduplicated list of recipes published across all 35 Giran stations.
pub fn published_station_recipes<'a>(
    allowed_for_station_crafter: &[&'a CraftRecipe],
) -> PublishedStationRecipes<'a> {
    let mut station_by_recipe_id: HashMap<i32, usize> = HashMap::new();
    let mut recipes: Vec<&'a CraftRecipe> = Vec::new();
    let mut recipe_ids: HashSet<i32> = HashSet::new();
    for (station_idx, spec) in STATION_LAYOUT.iter().enumerate() {
        for recipe in station_recipes(spec, allowed_for_station_crafter) {
            if station_by_recipe_id.contains_key(&recipe.recipe_id) {
                continue;
            }
            station_by_recipe_id.insert(recipe.recipe_id, station_idx);
            recipe_ids.insert(recipe.recipe_id);
            recipes.push(recipe);
        }
    }
    PublishedStationRecipes {
        recipes,
        recipe_ids,
        station_by_recipe_id,
    }
}

/// Generates up to `MAX_PUBLIC_RECIPES` default entries for `state`'s portfolio station.
pub fn generated_entries(
    state: &CraftShopState,
    dwarven_recipes: &[CraftRecipe],
    adena_rate: f64,
) -> Vec<CraftShopEntry> {
    let allowed = available_recipes(state, dwarven_recipes);
    let station = portfolio_station_for(state);
    let spec = STATION_LAYOUT
        .iter()
        .find(|s| s.id == station.id)
        .unwrap_or(&STATION_LAYOUT[0]);
    station_recipes(spec, &allowed)
        .into_iter()
        .take(MAX_PUBLIC_RECIPES)
        .map(|recipe| CraftShopEntry {
            recipe_id: recipe.recipe_id,
            price: product_price(recipe, adena_rate) as f64,
        })
        .collect()
}

/// Validates and deduplicates persisted custom shop entries against `available_recipes`.
pub fn normalize_entries(
    entries: &[CraftShopEntry],
    state: &CraftShopState,
    dwarven_recipes: &[CraftRecipe],
) -> Vec<CraftShopEntry> {
    let allowed: HashSet<i32> = available_recipes(state, dwarven_recipes)
        .into_iter()
        .map(|r| r.recipe_id)
        .collect();
    let mut seen: HashSet<i32> = HashSet::new();
    let mut out = Vec::new();
    for entry in entries {
        if out.len() >= MAX_PUBLIC_RECIPES {
            break;
        }
        if !allowed.contains(&entry.recipe_id)
            || seen.contains(&entry.recipe_id)
            || !is_js_safe_nonneg_int(entry.price)
        {
            continue;
        }
        seen.insert(entry.recipe_id);
        out.push(*entry);
    }
    out
}

/// Computes the complete craft shop profile (`CraftShopService.profileFor`).
pub fn profile_for(
    state: &CraftShopState,
    dwarven_recipes: &[CraftRecipe],
    adena_rate: f64,
) -> CraftShopProfile {
    let station = station_for(state);
    let preserve_custom = !is_station_service(state);
    let custom = state.custom_shop.as_ref();
    let entries = if preserve_custom {
        custom
            .map(|c| normalize_entries(&c.entries, state, dwarven_recipes))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let published = if !entries.is_empty() {
        entries
    } else {
        generated_entries(state, dwarven_recipes, adena_rate)
    };
    let raw_title = if preserve_custom {
        custom
            .and_then(|c| c.title.as_deref())
            .filter(|t| !t.is_empty())
            .unwrap_or(station.title)
    } else {
        station.title
    };
    let loc = if preserve_custom {
        custom.and_then(|c| c.loc).unwrap_or(station.loc)
    } else {
        station.loc
    };
    CraftShopProfile {
        shop_type: "dwarven",
        title: truncate_utf16(raw_title, MAX_SHOP_TITLE_LEN),
        town: "Giran",
        loc,
        station_id: station.id,
        entries: published,
    }
}

/// Computes the market-adjusted crafter service fee for a single recipe (`MarketPricing.serviceFee`).
pub fn fee_for(
    first_price: i64,
    previous: Option<&WorkshopEntry>,
    rival_fees: &[f64],
) -> i64 {
    let mut belief = PriceBelief {
        self_id: 0,
        mu: (first_price.max(1) as f64).ln(),
        k: S0,
        bias: 0.0,
    };
    let mut observations: Vec<BeliefObservation> = rival_fees
        .iter()
        .copied()
        .filter(|price| price.is_finite() && *price > 0.0)
        .map(|price| BeliefObservation {
            value: price.ln(),
            weight: 1.0,
        })
        .collect();
    if let Some(prev) = previous {
        let paid = finite_or_zero(prev.earned);
        let filled = finite_or_zero(prev.fills);
        if paid > 0.0 && filled > 0.0 {
            observations.push(BeliefObservation {
                value: (paid / filled).ln(),
                weight: filled,
            });
        }
    }
    learn(&mut belief, &observations);
    let raw = belief.mu.exp();
    if !raw.is_finite() {
        return first_price.max(1);
    }
    let rounded = js_round(raw);
    if rounded <= 1.0 {
        1
    } else if rounded >= i64::MAX as f64 {
        i64::MAX
    } else {
        rounded as i64
    }
}

/// Computes or retains a crafter's workshop listing (`CraftShopService.listing`),
/// accepting a precomputed `rival_fees` map (`recipeId -> &[f64]`) so zero JS callbacks are needed.
pub fn listing(
    state: &CraftShopState,
    book_recipes: &[Option<CraftRecipe>],
    dwarven_recipes: &[CraftRecipe],
    rival_fees: &HashMap<i32, Vec<f64>>,
    adena_rate: f64,
) -> ListingOutcome {
    let previous = state
        .workshop
        .as_ref()
        .map(|w| w.entries.as_slice())
        .unwrap_or(&[]);
    let mut prior: HashMap<i32, &WorkshopEntry> = HashMap::new();
    for entry in previous {
        prior.insert(entry.recipe_id, entry);
    }
    let station_fees: Option<HashMap<i32, i64>> = if is_station_service(state) {
        let profile = profile_for(state, dwarven_recipes, adena_rate);
        Some(
            profile
                .entries
                .into_iter()
                .map(|e| (e.recipe_id, e.price as i64))
                .collect(),
        )
    } else {
        None
    };

    let entries: Vec<WorkshopEntry> = book_recipes
        .iter()
        .filter_map(|opt| opt.as_ref())
        .filter(|recipe| {
            can_craft(state, recipe.level)
                && station_fees
                    .as_ref()
                    .is_none_or(|fees| fees.contains_key(&recipe.recipe_id))
        })
        .take(MAX_PUBLIC_RECIPES)
        .map(|recipe| {
            let prev = prior.get(&recipe.recipe_id).copied();
            let station_fee = station_fees
                .as_ref()
                .and_then(|fees| fees.get(&recipe.recipe_id).copied());
            let first_price = station_fee.unwrap_or_else(|| product_price(recipe, adena_rate));
            let price = station_fee.unwrap_or_else(|| {
                let rivals = rival_fees
                    .get(&recipe.recipe_id)
                    .map(|v| v.as_slice())
                    .unwrap_or(&[]);
                fee_for(first_price, prev, rivals)
            });
            WorkshopEntry {
                recipe_id: recipe.recipe_id,
                price,
                first_price,
                earned: prev.map_or(0.0, |p| finite_or_zero(p.earned)),
                fills: prev.map_or(0.0, |p| finite_or_zero(p.fills)),
            }
        })
        .collect();

    if entries.is_empty() && previous.is_empty() {
        return ListingOutcome::Unchanged;
    }
    if entries.len() == previous.len()
        && entries.iter().zip(previous.iter()).all(|(cur, prev)| {
            cur.recipe_id == prev.recipe_id
                && cur.price == prev.price
                && cur.first_price == prev.first_price
                && finite_or_zero(cur.earned) == finite_or_zero(prev.earned)
                && finite_or_zero(cur.fills) == finite_or_zero(prev.fills)
        })
    {
        return ListingOutcome::Unchanged;
    }

    ListingOutcome::Updated(WorkshopListing {
        title: format!("{}'s workshop", state.name),
        entries,
        town: state.current_region.clone(),
        loc: state.loc,
    })
}

/// Extracts unique recipe IDs from `entries` in insertion order (`ensureRecipes`).
pub fn unique_recipe_ids(entries: &[CraftShopEntry]) -> Vec<i32> {
    let mut seen = HashSet::new();
    let mut ids = Vec::new();
    for entry in entries {
        if seen.insert(entry.recipe_id) {
            ids.push(entry.recipe_id);
        }
    }
    ids
}

// ============================================================================
// Section B — ColdSafeEnchantService Pure Core
// ============================================================================

/// Maximum safe-enchant operations emitted per `plan` call.
pub const MAX_OPERATIONS: usize = 64;

/// Number of weapon replacement prices kept as wallet floor when buying scrolls.
pub const ENCHANT_WALLET_WEAPONS: i64 = 3;

/// Target held count per scroll grade for spoiler reserve restocking.
pub const RESTOCK_HELD: i64 = 3;

/// Wallet multiplier reserved above purchase cost when restocking scrolls.
pub const RESTOCK_WALLET_COSTS: i64 = 2;

/// Paperdoll slot index for full-body armor (C4 safe limit +4).
pub const FULL_BODY_SLOT: i32 = 15;

/// Default normal safe enchant cap (`C4EnchantRules.DEFAULTS.safeMax`).
pub const DEFAULT_SAFE_MAX: i32 = 3;

/// Default full-body armor safe enchant cap (`C4EnchantRules.DEFAULTS.safeMaxFull`).
pub const DEFAULT_SAFE_MAX_FULL: i32 = 4;

/// Chronicle 4 signed 16-bit enchant level ceiling (`WireH.MAX_SIGNED_H`).
pub const MAX_ENCHANT_LEVEL: i32 = 0x7fff;

/// Equipment grade for enchant rules (`None`, `D`, `C`, `B`, `A`, `S`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EnchantGrade {
    None,
    D,
    C,
    B,
    A,
    S,
}

impl EnchantGrade {
    /// Parses a rank string case-insensitively with trimming (`C4EnchantRules.gradeOf`).
    pub fn from_rank_str(rank: &str) -> Self {
        let trimmed = rank.trim();
        if trimmed.eq_ignore_ascii_case("d") {
            Self::D
        } else if trimmed.eq_ignore_ascii_case("c") {
            Self::C
        } else if trimmed.eq_ignore_ascii_case("b") {
            Self::B
        } else if trimmed.eq_ignore_ascii_case("a") {
            Self::A
        } else if trimmed.eq_ignore_ascii_case("s") {
            Self::S
        } else {
            Self::None
        }
    }

    /// Uppercase grade label (`"D"`, `"C"`, `"B"`, `"A"`, `"S"`, `"NONE"`).
    pub const fn as_upper(self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::D => "D",
            Self::C => "C",
            Self::B => "B",
            Self::A => "A",
            Self::S => "S",
        }
    }

    /// Minimum character level that wears this grade (`GearGradeRule.levelForGrade`).
    pub const fn level_for_grade(self) -> i32 {
        match self {
            Self::None => 1,
            Self::D => 20,
            Self::C => 40,
            Self::B => 52,
            Self::A => 61,
            Self::S => 76,
        }
    }
}

/// Grades whose worn weapons are safe-enchanted and purchased on the board (`C`, `B`, `A`).
pub const BOUGHT_WEAPON_GRADES: [EnchantGrade; 3] = [
    EnchantGrade::C,
    EnchantGrade::B,
    EnchantGrade::A,
];

/// Normal weapon enchant scroll item IDs for C/B/A (`NORMAL_WEAPON_SCROLL`).
pub const NORMAL_WEAPON_SCROLLS: [(EnchantGrade, i32); 3] = [
    (EnchantGrade::C, 951),
    (EnchantGrade::B, 947),
    (EnchantGrade::A, 729),
];

/// Scroll target equipment group (`weapon` or `armor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ScrollTarget {
    Weapon,
    Armor,
}

impl ScrollTarget {
    /// Canonical lowercase key suffix (`"weapon"` or `"armor"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Weapon => "weapon",
            Self::Armor => "armor",
        }
    }
}

/// Scroll rarity/behavior variant (`normal`, `crystal`, `blessed`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScrollType {
    Normal,
    Crystal,
    Blessed,
}

impl ScrollType {
    /// Warehouse withdrawal priority (`normal: 0, crystal: 1, blessed: 2`).
    pub const fn warehouse_priority(self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::Crystal => 1,
            Self::Blessed => 2,
        }
    }
}

/// Equipment category for enchant limits and sorting (`weapon`, `armor`, `accessory`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItemCategory {
    Weapon,
    Armor,
    Accessory,
}

impl ItemCategory {
    /// Target priority in `plan` (`weapon: 0, armor: 1, accessory: 2`).
    pub const fn plan_priority(self) -> u8 {
        match self {
            Self::Weapon => 0,
            Self::Armor => 1,
            Self::Accessory => 2,
        }
    }
}

/// Static Chronicle 4 enchant scroll specification (`C4EnchantScrolls`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnchantScrollSpec {
    pub self_id: i32,
    pub grade: EnchantGrade,
    pub target: ScrollTarget,
    pub scroll_type: ScrollType,
}

/// All 30 Chronicle 4 enchant scrolls (`C4EnchantScrolls.ENCHANT_SCROLLS`).
pub const ENCHANT_SCROLLS: [EnchantScrollSpec; 30] = [
    EnchantScrollSpec { self_id: 729, grade: EnchantGrade::A, target: ScrollTarget::Weapon, scroll_type: ScrollType::Normal },
    EnchantScrollSpec { self_id: 730, grade: EnchantGrade::A, target: ScrollTarget::Armor, scroll_type: ScrollType::Normal },
    EnchantScrollSpec { self_id: 731, grade: EnchantGrade::A, target: ScrollTarget::Weapon, scroll_type: ScrollType::Crystal },
    EnchantScrollSpec { self_id: 732, grade: EnchantGrade::A, target: ScrollTarget::Armor, scroll_type: ScrollType::Crystal },
    EnchantScrollSpec { self_id: 947, grade: EnchantGrade::B, target: ScrollTarget::Weapon, scroll_type: ScrollType::Normal },
    EnchantScrollSpec { self_id: 948, grade: EnchantGrade::B, target: ScrollTarget::Armor, scroll_type: ScrollType::Normal },
    EnchantScrollSpec { self_id: 949, grade: EnchantGrade::B, target: ScrollTarget::Weapon, scroll_type: ScrollType::Crystal },
    EnchantScrollSpec { self_id: 950, grade: EnchantGrade::B, target: ScrollTarget::Armor, scroll_type: ScrollType::Crystal },
    EnchantScrollSpec { self_id: 951, grade: EnchantGrade::C, target: ScrollTarget::Weapon, scroll_type: ScrollType::Normal },
    EnchantScrollSpec { self_id: 952, grade: EnchantGrade::C, target: ScrollTarget::Armor, scroll_type: ScrollType::Normal },
    EnchantScrollSpec { self_id: 953, grade: EnchantGrade::C, target: ScrollTarget::Weapon, scroll_type: ScrollType::Crystal },
    EnchantScrollSpec { self_id: 954, grade: EnchantGrade::C, target: ScrollTarget::Armor, scroll_type: ScrollType::Crystal },
    EnchantScrollSpec { self_id: 955, grade: EnchantGrade::D, target: ScrollTarget::Weapon, scroll_type: ScrollType::Normal },
    EnchantScrollSpec { self_id: 956, grade: EnchantGrade::D, target: ScrollTarget::Armor, scroll_type: ScrollType::Normal },
    EnchantScrollSpec { self_id: 957, grade: EnchantGrade::D, target: ScrollTarget::Weapon, scroll_type: ScrollType::Crystal },
    EnchantScrollSpec { self_id: 958, grade: EnchantGrade::D, target: ScrollTarget::Armor, scroll_type: ScrollType::Crystal },
    EnchantScrollSpec { self_id: 959, grade: EnchantGrade::S, target: ScrollTarget::Weapon, scroll_type: ScrollType::Normal },
    EnchantScrollSpec { self_id: 960, grade: EnchantGrade::S, target: ScrollTarget::Armor, scroll_type: ScrollType::Normal },
    EnchantScrollSpec { self_id: 961, grade: EnchantGrade::S, target: ScrollTarget::Weapon, scroll_type: ScrollType::Crystal },
    EnchantScrollSpec { self_id: 962, grade: EnchantGrade::S, target: ScrollTarget::Armor, scroll_type: ScrollType::Crystal },
    EnchantScrollSpec { self_id: 6569, grade: EnchantGrade::A, target: ScrollTarget::Weapon, scroll_type: ScrollType::Blessed },
    EnchantScrollSpec { self_id: 6570, grade: EnchantGrade::A, target: ScrollTarget::Armor, scroll_type: ScrollType::Blessed },
    EnchantScrollSpec { self_id: 6571, grade: EnchantGrade::B, target: ScrollTarget::Weapon, scroll_type: ScrollType::Blessed },
    EnchantScrollSpec { self_id: 6572, grade: EnchantGrade::B, target: ScrollTarget::Armor, scroll_type: ScrollType::Blessed },
    EnchantScrollSpec { self_id: 6573, grade: EnchantGrade::C, target: ScrollTarget::Weapon, scroll_type: ScrollType::Blessed },
    EnchantScrollSpec { self_id: 6574, grade: EnchantGrade::C, target: ScrollTarget::Armor, scroll_type: ScrollType::Blessed },
    EnchantScrollSpec { self_id: 6575, grade: EnchantGrade::D, target: ScrollTarget::Weapon, scroll_type: ScrollType::Blessed },
    EnchantScrollSpec { self_id: 6576, grade: EnchantGrade::D, target: ScrollTarget::Armor, scroll_type: ScrollType::Blessed },
    EnchantScrollSpec { self_id: 6577, grade: EnchantGrade::S, target: ScrollTarget::Weapon, scroll_type: ScrollType::Blessed },
    EnchantScrollSpec { self_id: 6578, grade: EnchantGrade::S, target: ScrollTarget::Armor, scroll_type: ScrollType::Blessed },
];

/// Resolves an item template ID to its C4 enchant scroll spec (`C4EnchantScrolls.resolve`).
pub fn resolve_scroll(self_id: i32) -> Option<EnchantScrollSpec> {
    ENCHANT_SCROLLS
        .iter()
        .copied()
        .find(|spec| spec.self_id == self_id)
}

/// Returns the expected equipment grade for `level` (`GearGradeRule.gradeForLevel`).
pub fn grade_for_level(level: f64) -> EnchantGrade {
    let value = if level.is_finite() && level != 0.0 {
        level
    } else {
        1.0
    };
    if value >= 76.0 {
        EnchantGrade::S
    } else if value >= 61.0 {
        EnchantGrade::A
    } else if value >= 52.0 {
        EnchantGrade::B
    } else if value >= 40.0 {
        EnchantGrade::C
    } else if value >= 20.0 {
        EnchantGrade::D
    } else {
        EnchantGrade::None
    }
}

/// Maps `grade_for_level(level)` to kit weapon grade (`S` maps to `A`).
pub fn kit_grade_for_level(level: f64) -> EnchantGrade {
    match grade_for_level(level) {
        EnchantGrade::S => EnchantGrade::A,
        other => other,
    }
}

/// Returns `true` when cold safe-enchanting covers `(grade, kind)`.
pub fn enchantable(grade: EnchantGrade, kind: &str) -> bool {
    match grade {
        EnchantGrade::D => kind.starts_with("Weapon.") || kind.starts_with("Armor."),
        EnchantGrade::C | EnchantGrade::B | EnchantGrade::A => kind.starts_with("Weapon."),
        EnchantGrade::None | EnchantGrade::S => false,
    }
}

/// Returns `true` when cold safe-enchanting consumes `scroll`.
pub fn scroll_enchants(scroll: Option<EnchantScrollSpec>) -> bool {
    let Some(s) = scroll else {
        return false;
    };
    match s.grade {
        EnchantGrade::D => true,
        EnchantGrade::C | EnchantGrade::B | EnchantGrade::A => s.target == ScrollTarget::Weapon,
        EnchantGrade::None | EnchantGrade::S => false,
    }
}

/// Classifies item `kind` into [`ItemCategory`] (`C4EnchantRules.categoryOf`).
pub fn category_of_kind(kind: &str) -> Option<ItemCategory> {
    if kind.starts_with("Weapon.") {
        Some(ItemCategory::Weapon)
    } else if kind.starts_with("Armor.") {
        if kind.to_ascii_lowercase().contains("jewel") {
            Some(ItemCategory::Accessory)
        } else {
            Some(ItemCategory::Armor)
        }
    } else {
        None
    }
}

/// Clamps an enchant level to `[0, 32767]` (`WireH.bounded` / `EnchantLimits.clampLevel`).
pub fn clamp_enchant_level(value: f64) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    let floored = value.floor();
    if floored <= 0.0 {
        0
    } else if floored >= f64::from(MAX_ENCHANT_LEVEL) {
        MAX_ENCHANT_LEVEL
    } else {
        floored as i32
    }
}

/// Enchant safe-cap and hard-max configuration (`C4EnchantRules.configWith`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SafeEnchantConfig {
    pub safe_max: f64,
    pub safe_max_full: f64,
    pub max_weapon: f64,
    pub max_armor: f64,
    pub max_accessory: f64,
}

impl Default for SafeEnchantConfig {
    fn default() -> Self {
        Self {
            safe_max: f64::from(DEFAULT_SAFE_MAX),
            safe_max_full: f64::from(DEFAULT_SAFE_MAX_FULL),
            max_weapon: 0.0,
            max_armor: 0.0,
            max_accessory: 0.0,
        }
    }
}

/// Hard enchant ceiling for `category` (`EnchantLimits.maxFor`).
pub fn max_for(category: ItemCategory, config: &SafeEnchantConfig) -> i32 {
    let raw = match category {
        ItemCategory::Weapon => config.max_weapon,
        ItemCategory::Armor => config.max_armor,
        ItemCategory::Accessory => config.max_accessory,
    };
    if !raw.is_finite() || raw < 1.0 {
        MAX_ENCHANT_LEVEL
    } else {
        let floored = raw.floor();
        if floored >= f64::from(MAX_ENCHANT_LEVEL) {
            MAX_ENCHANT_LEVEL
        } else {
            (floored as i32).min(MAX_ENCHANT_LEVEL)
        }
    }
}

/// Safe enchant target cap used by `target_needs` (`safeMax` / `safeMaxFull` + `maxFor`).
pub fn safe_cap(category: ItemCategory, slot: i32, config: &SafeEnchantConfig) -> i32 {
    let raw_safe = if category == ItemCategory::Armor && slot == FULL_BODY_SLOT {
        if config.safe_max_full.is_finite() && config.safe_max_full != 0.0 {
            config.safe_max_full
        } else {
            f64::from(DEFAULT_SAFE_MAX_FULL)
        }
    } else if config.safe_max.is_finite() && config.safe_max != 0.0 {
        config.safe_max
    } else {
        f64::from(DEFAULT_SAFE_MAX)
    };
    let safe = if raw_safe.is_finite() {
        raw_safe.floor().max(0.0)
    } else {
        0.0
    };
    let safe_i32 = if safe >= f64::from(MAX_ENCHANT_LEVEL) {
        MAX_ENCHANT_LEVEL
    } else {
        safe as i32
    };
    max_for(category, config).min(safe_i32)
}

/// Returns `true` if enchanting an item at `level` is safe (`C4EnchantRules.isSafe`).
pub fn is_safe_level(
    category: ItemCategory,
    slot: i32,
    level: i32,
    config: &SafeEnchantConfig,
) -> bool {
    let safe_max = if config.safe_max.is_finite() {
        config.safe_max as i32
    } else {
        0
    };
    if level < safe_max {
        return true;
    }
    let safe_max_full = if config.safe_max_full.is_finite() {
        config.safe_max_full as i32
    } else {
        0
    };
    category == ItemCategory::Armor && slot == FULL_BODY_SLOT && level < safe_max_full
}

/// Upper safe enchant limit for `plan` (`min(max_for, effective_safe_limit)`).
pub fn safe_limit_for(category: ItemCategory, slot: i32, config: &SafeEnchantConfig) -> i32 {
    let safe_max = if config.safe_max.is_finite() {
        (config.safe_max as i32).max(0)
    } else {
        0
    };
    let safe_max_full = if config.safe_max_full.is_finite() {
        (config.safe_max_full as i32).max(0)
    } else {
        0
    };
    let safe_bound = if category == ItemCategory::Armor && slot == FULL_BODY_SLOT {
        safe_max.max(safe_max_full)
    } else {
        safe_max
    };
    max_for(category, config).min(safe_bound)
}

/// Returns `true` when `self_id` is a C4 fishing rod or hero/restricted enchant-immune item.
pub fn is_enchant_immune_item(self_id: i32) -> bool {
    matches!(self_id, 6529..=6534 | 7560) || (7816..=7831).contains(&self_id)
}

/// Checks whether a DB item row is a valid target for `scroll` (`C4EnchantRules.validTarget`).
pub fn valid_enchant_target(
    category: Option<ItemCategory>,
    item_grade: EnchantGrade,
    self_id: i32,
    amount: f64,
    scroll: EnchantScrollSpec,
) -> bool {
    let Some(cat) = category else {
        return false;
    };
    let expected_target = match cat {
        ItemCategory::Weapon => ScrollTarget::Weapon,
        ItemCategory::Armor | ItemCategory::Accessory => ScrollTarget::Armor,
    };
    if scroll.target != expected_target {
        return false;
    }
    if item_grade != scroll.grade {
        return false;
    }
    if is_enchant_immune_item(self_id) {
        return false;
    }
    amount == 1.0
}

/// Key identifying `(grade, target)` in `target_needs` and `inventory_scrolls`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ScrollNeedKey {
    pub grade: EnchantGrade,
    pub target: ScrollTarget,
}

impl ScrollNeedKey {
    /// Formats as `${grade}:${target}`, e.g. `"D:weapon"` or `"C:weapon"`.
    pub fn format_key(self) -> String {
        format!("{}:{}", self.grade.as_upper(), self.target.as_str())
    }
}

/// Single equipped item instance inside an inventory summary entry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EquippedInstance {
    pub equipped: bool,
    pub enchant: f64,
    pub slot: i32,
}

/// Inventory summary item (`state.inventory[key]`) used by `has_potential`,
/// `target_needs`, `inventory_scrolls`, `scroll_purchase`, `scroll_restock`,
/// `warehouse_requests`, and `consumed_inventory`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct InventorySummaryItem {
    pub self_id: i32,
    pub amount: f64,
    pub enchant: f64,
    pub equipped: bool,
    pub slot: i32,
    pub equipped_slots: Vec<i32>,
    pub equipped_count: f64,
    pub instances: Option<Vec<EquippedInstance>>,
    pub kind: String,
    pub rank: String,
}

/// Pure bot state inputs for `ColdSafeEnchantService`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SafeEnchantState {
    pub character_id: i64,
    pub phase: String,
    pub level: f64,
    pub adena: f64,
    pub inventory: Vec<InventorySummaryItem>,
}

/// Physical database item row passed to [`plan`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct InventoryItemRow {
    pub id: i64,
    pub self_id: i32,
    pub amount: f64,
    pub enchant: f64,
    pub equipped: i32,
    pub slot: i32,
    pub kind: String,
    pub rank: String,
    pub base_price: f64,
}

/// Single planned safe-enchant operation (`ColdSafeEnchantService.plan`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnchantOperation {
    pub scroll_id: i64,
    pub scroll_self_id: i32,
    pub target_id: i64,
    pub target_self_id: i32,
    pub expected_enchant: i32,
    pub enchant_level: i32,
}

/// Per-item summary of executed safe-enchant operations (`ColdSafeEnchantService.summary`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnchantSummaryItem {
    pub self_id: i32,
    pub from: i32,
    pub to: i32,
    pub scrolls: usize,
}

/// Weapon scroll board-purchase plan (`ColdSafeEnchantService.scrollPurchase`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrollPurchasePlan {
    pub self_id: i32,
    pub amount: i64,
    pub money: i64,
    pub weapon_self_id: i32,
}

/// Spoiler reserve restock plan (`ColdSafeEnchantService.scrollRestock`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrollRestockPlan {
    pub self_id: i32,
    pub amount: i64,
    pub money: i64,
}

/// Warehouse item row passed into [`warehouse_requests`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WarehouseItemRow {
    pub self_id: i32,
    pub amount: f64,
}

/// Withdrawal reason emitted by [`warehouse_requests`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WarehouseRequestReason {
    Enchant,
    Craft,
}

impl WarehouseRequestReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Enchant => "enchant",
            Self::Craft => "craft",
        }
    }
}

/// Planned warehouse withdrawal request (`ColdSafeEnchantService.warehouseRequests`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WarehouseRequest {
    pub self_id: i32,
    pub amount: i64,
    pub reason: WarehouseRequestReason,
}

/// Pure guard matching the entry check in `ColdSafeEnchantService.enchantSafe`.
pub fn can_attempt_safe_enchant(state: &SafeEnchantState) -> bool {
    state.phase != "hot" && state.character_id > 0 && has_potential(state)
}

/// Returns `true` when `state` holds at least one usable scroll and an equipped
/// enchantable item of the same grade (`ColdSafeEnchantService.hasPotential`).
pub fn has_potential(state: &SafeEnchantState) -> bool {
    let mut grades: HashSet<EnchantGrade> = HashSet::new();
    for item in &state.inventory {
        if nonneg_finite(item.amount) <= 0.0 {
            continue;
        }
        if let Some(scroll) = resolve_scroll(item.self_id) {
            if scroll_enchants(Some(scroll)) {
                grades.insert(scroll.grade);
            }
        }
    }
    if grades.is_empty() {
        return false;
    }
    state.inventory.iter().any(|item| {
        if !item.equipped {
            return false;
        }
        let rank = EnchantGrade::from_rank_str(&item.rank);
        grades.contains(&rank) && enchantable(rank, &item.kind)
    })
}

/// Computes remaining safe-enchant tries needed by worn gear, keyed by `(grade, target)`.
pub fn target_needs(
    state: &SafeEnchantState,
    config: &SafeEnchantConfig,
) -> BTreeMap<ScrollNeedKey, i64> {
    let kit_grade = kit_grade_for_level(state.level);
    let mut needs: BTreeMap<ScrollNeedKey, i64> = BTreeMap::new();
    for item in &state.inventory {
        let rank = EnchantGrade::from_rank_str(&item.rank);
        if !item.equipped || !enchantable(rank, &item.kind) {
            continue;
        }
        if rank != EnchantGrade::D && rank != kit_grade {
            continue;
        }
        let target = if item.kind.starts_with("Weapon.") {
            ScrollTarget::Weapon
        } else {
            ScrollTarget::Armor
        };
        let key = ScrollNeedKey {
            grade: rank,
            target,
        };
        let category = if item.kind.to_ascii_lowercase().contains("jewel") {
            ItemCategory::Accessory
        } else if target == ScrollTarget::Weapon {
            ItemCategory::Weapon
        } else {
            ItemCategory::Armor
        };

        let resolved_instances: Vec<EquippedInstance> = if let Some(instances) = &item.instances {
            instances.iter().copied().filter(|i| i.equipped).collect()
        } else {
            let count = if item.equipped_count.is_finite() && item.equipped_count > 1.0 {
                item.equipped_count as usize
            } else {
                1
            };
            let slots: Vec<i32> = if !item.equipped_slots.is_empty() {
                item.equipped_slots.iter().copied().take(count).collect()
            } else {
                vec![item.slot]
            };
            slots
                .into_iter()
                .map(|slot| EquippedInstance {
                    equipped: true,
                    enchant: item.enchant,
                    slot: if slot != 0 { slot } else { item.slot },
                })
                .collect()
        };

        for instance in resolved_instances {
            let slot = if instance.slot != 0 {
                instance.slot
            } else {
                item.slot
            };
            let cap = safe_cap(category, slot, config);
            let current = clamp_enchant_level(instance.enchant);
            let delta = i64::from((cap - current).max(0));
            *needs.entry(key).or_insert(0) += delta;
        }
    }
    needs
}

/// Counts held safe-enchantable scrolls in `state.inventory` by `(grade, target)`.
pub fn inventory_scrolls(state: &SafeEnchantState) -> BTreeMap<ScrollNeedKey, f64> {
    let mut amounts: BTreeMap<ScrollNeedKey, f64> = BTreeMap::new();
    for item in &state.inventory {
        if let Some(scroll) = resolve_scroll(item.self_id) {
            if scroll_enchants(Some(scroll)) {
                let key = ScrollNeedKey {
                    grade: scroll.grade,
                    target: scroll.target,
                };
                let add = nonneg_finite(item.amount);
                *amounts.entry(key).or_insert(0.0) += add;
            }
        }
    }
    amounts
}

/// Computes the town weapon scroll purchase plan (`ColdSafeEnchantService.scrollPurchase`),
/// accepting a precomputed `weapon_prices` map (`weaponSelfId -> price`) so zero callbacks are needed.
pub fn scroll_purchase(
    state: &SafeEnchantState,
    weapon_prices: &HashMap<i32, f64>,
    config: &SafeEnchantConfig,
) -> Option<ScrollPurchasePlan> {
    let needs = target_needs(state, config);
    let held = inventory_scrolls(state);
    for (grade, scroll_self_id) in NORMAL_WEAPON_SCROLLS {
        let key = ScrollNeedKey {
            grade,
            target: ScrollTarget::Weapon,
        };
        let need = needs.get(&key).copied().unwrap_or(0) as f64;
        let have = held.get(&key).copied().unwrap_or(0.0);
        let missing = (need - have).max(0.0);
        if missing <= 0.0 {
            continue;
        }
        let weapon = state.inventory.iter().find(|item| {
            item.equipped
                && EnchantGrade::from_rank_str(&item.rank) == grade
                && item.kind.starts_with("Weapon.")
        });
        let weapon_self_id = weapon.map_or(0, |w| w.self_id);
        let unit_price = weapon
            .and_then(|w| weapon_prices.get(&w.self_id).copied())
            .map(finite_or_zero)
            .unwrap_or(0.0);
        let floor = (ENCHANT_WALLET_WEAPONS as f64) * unit_price;
        let adena = finite_or_zero(state.adena);
        let money = (adena - floor - 1.0).floor();
        if floor > 0.0 && money > 0.0 && money.is_finite() {
            return Some(ScrollPurchasePlan {
                self_id: scroll_self_id,
                amount: missing.floor() as i64,
                money: money as i64,
                weapon_self_id,
            });
        }
        return None;
    }
    None
}

/// Computes spoiler reserve scroll restocking orders (`ColdSafeEnchantService.scrollRestock`),
/// accepting precomputed `sold_scrolls` and `scroll_prices` maps instead of callbacks.
pub fn scroll_restock(
    state: &SafeEnchantState,
    sold_scrolls: &HashSet<i32>,
    scroll_prices: &HashMap<i32, f64>,
) -> Vec<ScrollRestockPlan> {
    let adena = nonneg_finite(state.adena);
    let level = finite_or_zero(state.level);
    let mut out = Vec::new();
    for (grade, self_id) in NORMAL_WEAPON_SCROLLS {
        let unit = scroll_prices
            .get(&self_id)
            .copied()
            .map(finite_or_zero)
            .unwrap_or(0.0);
        if unit <= 0.0 || unit.is_nan()
            || level < f64::from(grade.level_for_grade())
            || !sold_scrolls.contains(&self_id)
        {
            continue;
        }
        let held = state
            .inventory
            .iter()
            .rfind(|item| item.self_id == self_id)
            .map_or(0.0, |item| nonneg_finite(item.amount));
        let missing = (RESTOCK_HELD as f64) - held;
        let affordable = (adena / (((1 + RESTOCK_WALLET_COSTS) as f64) * unit)).floor();
        let amount = missing.min(affordable);
        if amount > 0.0 && amount.is_finite() {
            let amount_i64 = amount as i64;
            let money = (amount * unit) as i64;
            out.push(ScrollRestockPlan {
                self_id,
                amount: amount_i64,
                money,
            });
        }
    }
    out
}

/// Computes warehouse withdrawal requests (`ColdSafeEnchantService.warehouseRequests`).
///
/// For `state.phase == "cold"`, pass precomputed `cold_materials` from
/// `ColdEconomyDecision`. For non-cold phases, `cold_materials` is ignored and
/// missing safe-enchant scrolls are withdrawn in `normal -> crystal -> blessed`,
/// then `self_id` order.
pub fn warehouse_requests(
    state: &SafeEnchantState,
    warehouse_items: &[WarehouseItemRow],
    cold_materials: &[(i32, f64)],
    config: &SafeEnchantConfig,
) -> Vec<WarehouseRequest> {
    if state.phase == "cold" {
        let mut out = Vec::new();
        for &(self_id, missing) in cold_materials {
            let missing_clean = nonneg_finite(missing);
            let held = warehouse_items
                .iter()
                .find(|row| row.self_id == self_id)
                .map_or(0.0, |row| nonneg_finite(row.amount));
            let amount = missing_clean.min(held);
            if amount > 0.0 && amount.is_finite() {
                let reason = if resolve_scroll(self_id).is_some() {
                    WarehouseRequestReason::Enchant
                } else {
                    WarehouseRequestReason::Craft
                };
                out.push(WarehouseRequest {
                    self_id,
                    amount: amount as i64,
                    reason,
                });
            }
        }
        return out;
    }

    let needs = target_needs(state, config);
    let held = inventory_scrolls(state);
    let mut missing: BTreeMap<ScrollNeedKey, f64> = needs
        .into_iter()
        .map(|(key, need)| {
            let have = held.get(&key).copied().unwrap_or(0.0);
            (key, (need as f64 - have).max(0.0))
        })
        .collect();

    let mut candidates: Vec<(WarehouseItemRow, EnchantScrollSpec)> = warehouse_items
        .iter()
        .copied()
        .filter_map(|row| {
            let rule = resolve_scroll(row.self_id)?;
            if !scroll_enchants(Some(rule)) || nonneg_finite(row.amount) <= 0.0 {
                return None;
            }
            let key = ScrollNeedKey {
                grade: rule.grade,
                target: rule.target,
            };
            if missing.get(&key).copied().unwrap_or(0.0) <= 0.0 {
                return None;
            }
            Some((row, rule))
        })
        .collect();

    candidates.sort_by(|(l_row, l_rule), (r_row, r_rule)| {
        l_rule
            .scroll_type
            .warehouse_priority()
            .cmp(&r_rule.scroll_type.warehouse_priority())
            .then_with(|| l_row.self_id.cmp(&r_row.self_id))
    });

    let mut out = Vec::new();
    for (row, rule) in candidates {
        let key = ScrollNeedKey {
            grade: rule.grade,
            target: rule.target,
        };
        let rem = missing.get(&key).copied().unwrap_or(0.0);
        let take = rem.min(nonneg_finite(row.amount));
        if let Some(slot) = missing.get_mut(&key) {
            *slot -= take;
        }
        if take > 0.0 && take.is_finite() {
            out.push(WarehouseRequest {
                self_id: row.self_id,
                amount: take as i64,
                reason: WarehouseRequestReason::Enchant,
            });
        }
    }
    out
}

/// Plans greedy safe-enchant operations over DB inventory rows (`ColdSafeEnchantService.plan`).
///
/// Candidates are ordered by:
/// 1. Current enchant level ascending
/// 2. Category priority (`weapon: 0`, `armor: 1`, `accessory: 2`)
/// 3. Base template price descending (via `f64::total_cmp`)
/// 4. Target row ID ascending
/// 5. Scroll row ID ascending
pub fn plan(
    rows: &[InventoryItemRow],
    max_operations: Option<f64>,
    config: &SafeEnchantConfig,
) -> Vec<EnchantOperation> {
    let raw_limit = max_operations.unwrap_or(MAX_OPERATIONS as f64);
    let limit = if raw_limit.is_finite() && raw_limit != 0.0 {
        raw_limit.min(MAX_OPERATIONS as f64).max(1.0) as usize
    } else {
        MAX_OPERATIONS
    };

    struct ScrollState {
        id: i64,
        self_id: i32,
        amount: f64,
        rule: EnchantScrollSpec,
    }
    struct TargetState {
        id: i64,
        self_id: i32,
        amount: f64,
        enchant: i32,
        slot: i32,
        grade: EnchantGrade,
        category: ItemCategory,
        base_price: f64,
    }

    let mut scrolls: Vec<ScrollState> = rows
        .iter()
        .filter_map(|row| {
            let amount = nonneg_finite(row.amount);
            let rule = resolve_scroll(row.self_id)?;
            if !scroll_enchants(Some(rule)) || amount <= 0.0 {
                return None;
            }
            Some(ScrollState {
                id: row.id,
                self_id: row.self_id,
                amount,
                rule,
            })
        })
        .collect();

    let mut targets: Vec<TargetState> = rows
        .iter()
        .filter_map(|row| {
            if row.equipped != 1 || row.amount != 1.0 {
                return None;
            }
            let grade = EnchantGrade::from_rank_str(&row.rank);
            if !enchantable(grade, &row.kind) {
                return None;
            }
            let category = category_of_kind(&row.kind)?;
            Some(TargetState {
                id: row.id,
                self_id: row.self_id,
                amount: row.amount,
                enchant: clamp_enchant_level(row.enchant),
                slot: row.slot,
                grade,
                category,
                base_price: finite_or_zero(row.base_price),
            })
        })
        .collect();

    let mut operations = Vec::new();
    while operations.len() < limit {
        struct Candidate {
            scroll_idx: usize,
            target_idx: usize,
            level: i32,
            priority: u8,
            base_price: f64,
            target_id: i64,
            scroll_id: i64,
        }
        let mut candidates: Vec<Candidate> = Vec::new();
        for (scroll_idx, scroll) in scrolls.iter().enumerate() {
            if scroll.amount <= 0.0 {
                continue;
            }
            for (target_idx, target) in targets.iter().enumerate() {
                let level = target.enchant;
                if !valid_enchant_target(
                    Some(target.category),
                    target.grade,
                    target.self_id,
                    target.amount,
                    scroll.rule,
                ) || level >= max_for(target.category, config)
                    || !is_safe_level(target.category, target.slot, level, config)
                {
                    continue;
                }
                candidates.push(Candidate {
                    scroll_idx,
                    target_idx,
                    level,
                    priority: target.category.plan_priority(),
                    base_price: target.base_price,
                    target_id: target.id,
                    scroll_id: scroll.id,
                });
            }
        }
        candidates.sort_by(|left, right| {
            left.level
                .cmp(&right.level)
                .then_with(|| left.priority.cmp(&right.priority))
                .then_with(|| right.base_price.total_cmp(&left.base_price))
                .then_with(|| left.target_id.cmp(&right.target_id))
                .then_with(|| left.scroll_id.cmp(&right.scroll_id))
        });

        let Some(selected) = candidates.first() else {
            break;
        };
        let scroll = &mut scrolls[selected.scroll_idx];
        let target = &mut targets[selected.target_idx];
        let expected_enchant = target.enchant;
        operations.push(EnchantOperation {
            scroll_id: scroll.id,
            scroll_self_id: scroll.self_id,
            target_id: target.id,
            target_self_id: target.self_id,
            expected_enchant,
            enchant_level: expected_enchant + 1,
        });
        scroll.amount -= 1.0;
        target.enchant = expected_enchant + 1;
    }
    operations
}

/// Aggregates executed safe-enchant operations by target item (`ColdSafeEnchantService.summary`).
pub fn summary(operations: &[EnchantOperation]) -> Vec<EnchantSummaryItem> {
    let mut index_by_target: HashMap<i64, usize> = HashMap::new();
    let mut items: Vec<EnchantSummaryItem> = Vec::new();
    for op in operations {
        if let Some(&idx) = index_by_target.get(&op.target_id) {
            items[idx].to = op.enchant_level;
            items[idx].scrolls += 1;
        } else {
            index_by_target.insert(op.target_id, items.len());
            items.push(EnchantSummaryItem {
                self_id: op.target_self_id,
                from: op.expected_enchant,
                to: op.enchant_level,
                scrolls: 1,
            });
        }
    }
    items
}

/// Returns updated inventory summary map with consumed scrolls deducted/removed
/// (`ColdSafeEnchantService.consumedInventory`).
pub fn consumed_inventory(
    inventory: &BTreeMap<i32, InventorySummaryItem>,
    operations: &[EnchantOperation],
) -> BTreeMap<i32, InventorySummaryItem> {
    let mut consumed: HashMap<i32, f64> = HashMap::new();
    for op in operations {
        if op.scroll_self_id > 0 {
            *consumed.entry(op.scroll_self_id).or_insert(0.0) += 1.0;
        }
    }
    let mut next = inventory.clone();
    for (self_id, used) in consumed {
        if let Some(item) = next.get_mut(&self_id) {
            let remaining = (nonneg_finite(item.amount) - used).max(0.0);
            if remaining <= 0.0 {
                next.remove(&self_id);
            } else {
                item.amount = remaining;
            }
        }
    }
    next
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_recipe(
        recipe_id: i32,
        level: f64,
        product_price: f64,
        product_kind: &str,
        product_rank: &str,
    ) -> CraftRecipe {
        CraftRecipe {
            recipe_id,
            level,
            product_id: 10_000 + recipe_id,
            product_count: 1.0,
            mp_cost: 50.0,
            success_rate: 100.0,
            product_price,
            product_kind: product_kind.to_string(),
            product_rank: product_rank.to_string(),
        }
    }

    fn mk_crafter(craft_level: f64) -> CraftShopState {
        CraftShopState {
            character_id: 42.0,
            name: "Smith".to_string(),
            class_id: 57,
            level: 70,
            craft_level: Some(craft_level),
            current_region: Some("Giran".to_string()),
            loc: Some(CraftLoc {
                loc_x: 81_500,
                loc_y: 148_500,
                loc_z: CRAFT_LOC_Z,
            }),
            ..Default::default()
        }
    }

    #[test]
    fn station_layout_and_giran_perimeter_geometry() {
        assert_eq!(STATION_LAYOUT.len(), 35);
        assert_eq!(STATION_LOCATION_ORDER.len(), 35);

        let stations = craft_stations();
        assert_eq!(stations.len(), 35);

        // Every station ID in layout matches location order 1-to-1.
        let layout_ids: HashSet<&str> = STATION_LAYOUT.iter().map(|s| s.id).collect();
        let order_ids: HashSet<&str> = STATION_LOCATION_ORDER.iter().copied().collect();
        assert_eq!(layout_ids.len(), 35);
        assert_eq!(layout_ids, order_ids);

        // Every stall has unique coordinates on the Giran outer perimeter.
        let stalls = giran_craft_stalls();
        let unique_stalls: HashSet<(i32, i32, i32)> =
            stalls.iter().map(|l| (l.loc_x, l.loc_y, l.loc_z)).collect();
        assert_eq!(unique_stalls.len(), 35);
        for loc in stalls {
            assert_eq!(loc.loc_z, CRAFT_LOC_Z);
            assert!(
                loc.loc_x >= GIRAN_CRAFT_OUTER.min_x && loc.loc_x <= GIRAN_CRAFT_OUTER.max_x
            );
            assert!(
                loc.loc_y >= GIRAN_CRAFT_OUTER.min_y && loc.loc_y <= GIRAN_CRAFT_OUTER.max_y
            );
            let on_edge = loc.loc_x == GIRAN_CRAFT_OUTER.min_x
                || loc.loc_x == GIRAN_CRAFT_OUTER.max_x
                || loc.loc_y == GIRAN_CRAFT_OUTER.min_y
                || loc.loc_y == GIRAN_CRAFT_OUTER.max_y;
            assert!(on_edge, "stall must lie on outer frame: {loc:?}");
        }

        // Adjacent stalls around the outer perimeter are evenly spaced (~210-211 units).
        let width = GIRAN_CRAFT_OUTER.max_x - GIRAN_CRAFT_OUTER.min_x;
        let height = GIRAN_CRAFT_OUTER.max_y - GIRAN_CRAFT_OUTER.min_y;
        let perimeter = 2 * (width + height);
        let perimeter_pos = |loc: CraftLoc| -> i32 {
            if loc.loc_y == GIRAN_CRAFT_OUTER.min_y {
                loc.loc_x - GIRAN_CRAFT_OUTER.min_x
            } else if loc.loc_x == GIRAN_CRAFT_OUTER.max_x {
                width + loc.loc_y - GIRAN_CRAFT_OUTER.min_y
            } else if loc.loc_y == GIRAN_CRAFT_OUTER.max_y {
                width + height + GIRAN_CRAFT_OUTER.max_x - loc.loc_x
            } else {
                2 * width + height + GIRAN_CRAFT_OUTER.max_y - loc.loc_y
            }
        };
        let positions: Vec<i32> = stalls.iter().copied().map(perimeter_pos).collect();
        let mut min_dist = i32::MAX;
        let mut max_dist = i32::MIN;
        for i in 0..positions.len() {
            let next = positions[(i + 1) % positions.len()];
            let delta = (next - positions[i] + perimeter) % perimeter;
            min_dist = min_dist.min(delta);
            max_dist = max_dist.max(delta);
        }
        assert!(max_dist - min_dist <= 2);

        // C weapons progression stations sit consecutively on the perimeter (< 250 units apart).
        let c_ids = [
            "c_weapons_entry",
            "c_weapons_mid",
            "c_weapons_late",
            "c_weapons_top",
        ];
        let c_locs: Vec<CraftLoc> = c_ids
            .iter()
            .map(|id| {
                stations
                    .iter()
                    .find(|s| s.id == *id)
                    .expect("missing c weapon station")
                    .loc
            })
            .collect();
        for pair in c_locs.windows(2) {
            let dx = f64::from(pair[1].loc_x - pair[0].loc_x);
            let dy = f64::from(pair[1].loc_y - pair[0].loc_y);
            assert!(dx.hypot(dy) < 250.0);
        }
    }

    #[test]
    fn station_slot_selection_and_repair() {
        for (idx, station) in STATION_LAYOUT.iter().enumerate().take(CRAFT_STATION_COUNT) {
            assert_eq!(station_for_slot(10_000.0 + idx as f64).id, station.id);
            let state = CraftShopState {
                account_name: Some(format!("BOT_CRAFT_{:02}", idx + 1)),
                generated_index: Some(10_000.0 + idx as f64),
                craft_station_id: Some("d_heavy".to_string()),
                ..Default::default()
            };
            assert_eq!(station_for(&state).id, station.id);
            assert!(is_station_service(&state));
        }

        // Dirty/out-of-range slots wrap cleanly without panicking.
        assert_eq!(station_for_slot(f64::NAN).id, "d_heavy");
        assert_eq!(station_for_slot(-36.0).id, STATION_LAYOUT[1].id);
        assert_eq!(
            service_station_slot(Some("bot_craft_0"), None, None),
            Some(0)
        );
        assert_eq!(
            service_station_slot(Some("bot_craft_1"), None, None),
            Some(0)
        );
        assert_eq!(
            service_station_slot(Some("BOT_CRAFT_01"), None, None),
            Some(0)
        );
        assert_eq!(
            service_station_slot(Some("BOT_CRAFT_12"), None, None),
            Some(11)
        );
        assert_eq!(
            service_station_slot(Some("bot_craft_"), None, None),
            None
        );
        assert_eq!(
            service_station_slot(Some("aбвгде"), None, None),
            None
        );
        assert_eq!(
            service_station_slot(None, Some("🎉🎉🎉🎉"), None),
            None
        );
        assert_eq!(
            service_station_slot(Some("bot_craft_1🎉"), None, None),
            None
        );
        assert_eq!(
            service_station_slot(Some("bot_craft_abc"), None, Some(1_791_543_604_756.0)),
            None
        );

        let ordinary_bot = CraftShopState {
            generated_index: Some(1_791_543_604_756.0),
            ..Default::default()
        };
        assert!(!is_station_service(&ordinary_bot));
        assert_eq!(location_for(42.0), station_for_slot(42.0).loc);
    }

    #[test]
    fn craft_eligibility_product_price_and_catalog_filtering() {
        let artisan = mk_crafter(3.0);
        assert!(is_service_crafter(&artisan));
        assert_eq!(craft_level_of(&artisan), 3.0);
        assert!(can_craft(&artisan, 3.0));
        assert!(!can_craft(&artisan, 4.0));
        assert!(!can_craft(&artisan, 0.0));
        assert!(!can_craft(&artisan, f64::NAN));
        assert!(!can_craft(&artisan, f64::INFINITY));

        let invalid = mk_crafter(f64::NAN);
        assert!(!is_service_crafter(&invalid));
        assert!(!can_craft(&invalid, 1.0));

        // Product price formula + adena rate scaling + C4 ceiling.
        let r = mk_recipe(198, 4.0, 1_000_000.0, "Weapon.Staff", "c");
        // round(1_000_000 * 0.03) + 50 * 10 = 30_500
        assert_eq!(product_price(&r, 1.0), 30_500);
        assert_eq!(product_price(&r, 2.0), 61_000);
        assert_eq!(product_price(&r, 0.0), 30_500); // rate 0 -> defaults to 1
        assert_eq!(
            product_price(
                &CraftRecipe {
                    mp_cost: 0.0,
                    ..mk_recipe(1, 1.0, 1.0, "Etc", "none")
                },
                1.0
            ),
            100
        ); // floor 100
        assert_eq!(
            product_price(&mk_recipe(2, 1.0, 1e12, "Weapon.Sword", "s"), 1.0),
            1_000_000
        ); // base clamped to 1_000_000

        // Top weapon selection picks highest [level, price, successRate, recipeId] per kind.
        let low_sword = mk_recipe(10, 2.0, 500_000.0, "Weapon.Sword", "d");
        let high_sword = mk_recipe(11, 2.0, 900_000.0, "Weapon.Sword", "d");
        let bow = mk_recipe(12, 2.0, 700_000.0, "Weapon.Bow", "d");
        let c_sword = mk_recipe(13, 4.0, 2_000_000.0, "Weapon.Sword", "c");
        let d_recipes = [&low_sword, &high_sword, &bow, &c_sword];
        let top_d = top_weapon_recipes("d", &d_recipes);
        assert_eq!(
            top_d.iter().map(|r| r.recipe_id).collect::<Vec<_>>(),
            vec![11, 12]
        );
    }

    #[test]
    fn profile_normalization_fee_scoring_and_listing_diff() {
        let mut r198 = mk_recipe(198, 4.0, 1_000_000.0, "Weapon.Staff", "c");
        r198.mp_cost = 50.0;
        let r79 = mk_recipe(79, 2.0, 100_000.0, "Armor.Heavy", "d");
        let r999 = mk_recipe(999, 9.0, 5_000_000.0, "Weapon.Sword", "s");
        let dwarven = vec![r79.clone(), r198.clone(), r999.clone()];

        let mut smith = mk_crafter(6.0);
        smith.custom_shop = Some(CustomCraftShop {
            title: Some("Custom smith".to_string()),
            loc: Some(CraftLoc {
                loc_x: 1,
                loc_y: 2,
                loc_z: 3,
            }),
            entries: vec![
                CraftShopEntry {
                    recipe_id: 999,
                    price: 50.0,
                },
                CraftShopEntry {
                    recipe_id: 79,
                    price: -10.0,
                },
                CraftShopEntry {
                    recipe_id: 79,
                    price: 1200.0,
                },
                CraftShopEntry {
                    recipe_id: 79,
                    price: 1500.0,
                },
            ],
        });
        let prof = profile_for(&smith, &dwarven, 1.0);
        assert_eq!(prof.title, "Custom smith");
        assert_eq!(prof.entries.len(), 1);
        assert_eq!(prof.entries[0].recipe_id, 79);
        assert_eq!(prof.entries[0].price, 1200.0);

        // Station service ignores custom_shop snapshot and enforces station catalog/title.
        let mut station_bot = smith.clone();
        station_bot.craft_level = Some(9.0);
        station_bot.craft_station_id = Some("d_heavy".to_string());
        station_bot.generated_index = Some(10_000.0);
        let station_prof = profile_for(&station_bot, &dwarven, 1.0);
        assert_eq!(station_prof.title, "D Heavy: Brigandine Set");
        assert_eq!(station_prof.entries.len(), 1);
        assert_eq!(station_prof.entries[0].recipe_id, 79);

        // Listing: no rivals -> productPrice, cheaper rival lowers fee, higher paid fills raise fee.
        let smith_plain = mk_crafter(6.0);
        let book = vec![Some(r198.clone())];
        let base_fee = product_price(&r198, 1.0);
        let rivals = HashMap::new();
        let listed = match listing(&smith_plain, &book, &dwarven, &rivals, 1.0) {
            ListingOutcome::Updated(l) => l,
            ListingOutcome::Unchanged => panic!("expected updated listing"),
        };
        assert_eq!(listed.entries[0].price, base_fee);

        let mut smith_held = smith_plain.clone();
        smith_held.workshop = Some(listed.clone());
        assert_eq!(
            listing(&smith_held, &book, &dwarven, &rivals, 1.0),
            ListingOutcome::Unchanged
        );

        let mut cheaper_rivals = HashMap::new();
        cheaper_rivals.insert(198, vec![(base_fee / 2) as f64, f64::NAN, -5.0]);
        let lowered = match listing(&smith_held, &book, &dwarven, &cheaper_rivals, 1.0) {
            ListingOutcome::Updated(l) => l,
            ListingOutcome::Unchanged => panic!("expected lowered fee"),
        };
        assert!(lowered.entries[0].price < base_fee);

        let mut filled = smith_held.clone();
        if let Some(ws) = filled.workshop.as_mut() {
            ws.entries[0].fills = 4.0;
            ws.entries[0].earned = (8 * base_fee) as f64;
        }
        let raised = match listing(&filled, &book, &dwarven, &rivals, 1.0) {
            ListingOutcome::Updated(l) => l,
            ListingOutcome::Unchanged => panic!("expected raised fee"),
        };
        assert!(raised.entries[0].price > base_fee);
    }

    #[test]
    fn safe_enchant_caps_needs_and_greedy_plan_ordering() {
        let cfg = SafeEnchantConfig::default();
        assert_eq!(safe_cap(ItemCategory::Weapon, 7, &cfg), 3);
        assert_eq!(safe_cap(ItemCategory::Armor, 10, &cfg), 3);
        assert_eq!(safe_cap(ItemCategory::Armor, FULL_BODY_SLOT, &cfg), 4);
        assert_eq!(safe_cap(ItemCategory::Accessory, 1, &cfg), 3);

        let huge_cfg = SafeEnchantConfig {
            safe_max: 50_000.0,
            max_weapon: 0.0,
            ..Default::default()
        };
        assert_eq!(safe_cap(ItemCategory::Weapon, 7, &huge_cfg), MAX_ENCHANT_LEVEL);

        let max2_cfg = SafeEnchantConfig {
            safe_max: 3.0,
            max_weapon: 2.0,
            ..Default::default()
        };
        assert_eq!(safe_cap(ItemCategory::Weapon, 7, &max2_cfg), 2);

        // Greedy planner orders weapon before armor, lower enchant before higher,
        // higher base_price before lower, and stops at safe limits.
        let rows = vec![
            InventoryItemRow {
                id: 1,
                self_id: 2001,
                amount: 1.0,
                enchant: 0.0,
                equipped: 1,
                slot: 7,
                kind: "Weapon.Sword".to_string(),
                rank: "D".to_string(),
                base_price: 500_000.0,
            },
            InventoryItemRow {
                id: 2,
                self_id: 2002,
                amount: 1.0,
                enchant: 2.0,
                equipped: 1,
                slot: 10,
                kind: "Armor.Heavy".to_string(),
                rank: "D".to_string(),
                base_price: 200_000.0,
            },
            InventoryItemRow {
                id: 3,
                self_id: 2003,
                amount: 1.0,
                enchant: 3.0,
                equipped: 1,
                slot: FULL_BODY_SLOT,
                kind: "Armor.Heavy".to_string(),
                rank: "D".to_string(),
                base_price: 400_000.0,
            },
            InventoryItemRow {
                id: 4,
                self_id: 2004,
                amount: 1.0,
                enchant: 0.0,
                equipped: 1,
                slot: 1,
                kind: "Armor.Jewel".to_string(),
                rank: "D".to_string(),
                base_price: 100_000.0,
            },
            // Unequipped spare armor must be ignored.
            InventoryItemRow {
                id: 5,
                self_id: 2005,
                amount: 1.0,
                enchant: 0.0,
                equipped: 0,
                slot: 10,
                kind: "Armor.Heavy".to_string(),
                rank: "D".to_string(),
                base_price: 900_000.0,
            },
            // Fishing rod must be rejected.
            InventoryItemRow {
                id: 6,
                self_id: 6530,
                amount: 1.0,
                enchant: 0.0,
                equipped: 1,
                slot: 7,
                kind: "Weapon.Rod".to_string(),
                rank: "D".to_string(),
                base_price: 999_999.0,
            },
            InventoryItemRow {
                id: 10,
                self_id: 955,
                amount: 5.0,
                enchant: 0.0,
                equipped: 0,
                slot: 0,
                kind: "Etc".to_string(),
                rank: "D".to_string(),
                base_price: 0.0,
            },
            InventoryItemRow {
                id: 11,
                self_id: 956,
                amount: 8.0,
                enchant: 0.0,
                equipped: 0,
                slot: 0,
                kind: "Etc".to_string(),
                rank: "D".to_string(),
                base_price: 0.0,
            },
        ];

        let ops = plan(&rows, None, &cfg);
        assert_eq!(ops.len(), 8);
        // Weapon goes 0->1, Jewel goes 0->1 (level 0 before 1), then Weapon 1->2, Jewel 1->2,
        // then Weapon 2->3, Armor 2->3, Jewel 2->3, then FullBody 3->4.
        assert_eq!(ops[0].target_id, 1);
        assert_eq!(ops[0].enchant_level, 1);
        assert_eq!(ops[1].target_id, 4);
        assert_eq!(ops[1].enchant_level, 1);

        let sum = summary(&ops);
        assert_eq!(sum.len(), 4);
        let full_sum = sum.iter().find(|s| s.self_id == 2003).expect("full body summary");
        assert_eq!((full_sum.from, full_sum.to, full_sum.scrolls), (3, 4, 1));

        // C4 Int16LE ceiling 32767 test.
        let capped_rows = vec![
            InventoryItemRow {
                id: 1,
                self_id: 300,
                amount: 1.0,
                enchant: 32766.0,
                equipped: 1,
                slot: 7,
                kind: "Weapon.Sword".to_string(),
                rank: "C".to_string(),
                base_price: 100.0,
            },
            InventoryItemRow {
                id: 2,
                self_id: 951,
                amount: 5.0,
                enchant: 0.0,
                equipped: 0,
                slot: 0,
                kind: "Etc".to_string(),
                rank: "C".to_string(),
                base_price: 0.0,
            },
        ];
        let capped_ops = plan(&capped_rows, None, &huge_cfg);
        assert_eq!(capped_ops.len(), 1);
        assert_eq!(
            (capped_ops[0].expected_enchant, capped_ops[0].enchant_level),
            (32766, 32767)
        );

        // NaN base_price must sort without panicking.
        let nan_rows = vec![
            InventoryItemRow {
                id: 1,
                self_id: 300,
                amount: 1.0,
                enchant: 0.0,
                equipped: 1,
                slot: 7,
                kind: "Weapon.Sword".to_string(),
                rank: "C".to_string(),
                base_price: f64::NAN,
            },
            InventoryItemRow {
                id: 2,
                self_id: 301,
                amount: 1.0,
                enchant: 0.0,
                equipped: 1,
                slot: 7,
                kind: "Weapon.Bow".to_string(),
                rank: "C".to_string(),
                base_price: 10.0,
            },
            InventoryItemRow {
                id: 3,
                self_id: 951,
                amount: 1.0,
                enchant: 0.0,
                equipped: 0,
                slot: 0,
                kind: "Etc".to_string(),
                rank: "C".to_string(),
                base_price: 0.0,
            },
        ];
        let nan_ops = plan(&nan_rows, None, &cfg);
        assert_eq!(nan_ops.len(), 1);
        assert_eq!(nan_ops[0].target_id, 2);
    }

    #[test]
    fn scroll_purchase_restock_warehouse_and_consumed_inventory() {
        let cfg = SafeEnchantConfig::default();
        let c_weapon_id = 2500;
        let mut inv = BTreeMap::new();
        inv.insert(
            c_weapon_id,
            InventorySummaryItem {
                self_id: c_weapon_id,
                amount: 1.0,
                enchant: 0.0,
                equipped: true,
                slot: 7,
                kind: "Weapon.Sword".to_string(),
                rank: "C".to_string(),
                ..Default::default()
            },
        );
        inv.insert(
            951,
            InventorySummaryItem {
                self_id: 951,
                amount: 1.0,
                ..Default::default()
            },
        );
        let floor = 3 * 3_000_000;
        let mut state = SafeEnchantState {
            character_id: 77,
            phase: "cold".to_string(),
            level: 45.0,
            adena: (floor + 500_000) as f64,
            inventory: inv.values().cloned().collect(),
        };
        assert!(has_potential(&state));
        assert!(can_attempt_safe_enchant(&state));

        let mut weapon_prices = HashMap::new();
        weapon_prices.insert(c_weapon_id, 3_000_000.0);
        let buy = scroll_purchase(&state, &weapon_prices, &cfg).expect("expected purchase");
        assert_eq!(
            buy,
            ScrollPurchasePlan {
                self_id: 951,
                amount: 2,
                money: 499_999,
                weapon_self_id: c_weapon_id,
            }
        );

        state.adena = (floor + 1) as f64;
        assert_eq!(scroll_purchase(&state, &weapon_prices, &cfg), None);

        // Consumed inventory deletes exhausted scroll stack.
        let used = consumed_inventory(
            &inv,
            &[EnchantOperation {
                scroll_id: 2,
                scroll_self_id: 951,
                target_id: 1,
                target_self_id: c_weapon_id,
                expected_enchant: 0,
                enchant_level: 1,
            }],
        );
        assert!(!used.contains_key(&951));

        // Duplicate synthetic inventory entries must accumulate rather than overwrite.
        let dup_state = SafeEnchantState {
            character_id: 78,
            phase: "cold".to_string(),
            level: 25.0,
            adena: 0.0,
            inventory: vec![
                InventorySummaryItem {
                    self_id: 0,
                    amount: 1.0,
                    enchant: 0.0,
                    equipped: true,
                    slot: 7,
                    kind: "Weapon.Sword".to_string(),
                    rank: "D".to_string(),
                    ..Default::default()
                },
                InventorySummaryItem {
                    self_id: 0,
                    amount: 1.0,
                    enchant: 1.0,
                    equipped: true,
                    slot: 10,
                    kind: "Armor.Heavy".to_string(),
                    rank: "D".to_string(),
                    ..Default::default()
                },
                InventorySummaryItem {
                    self_id: 955,
                    amount: 1.0,
                    ..Default::default()
                },
                InventorySummaryItem {
                    self_id: 955,
                    amount: 2.0,
                    ..Default::default()
                },
            ],
        };
        assert!(has_potential(&dup_state));
        let dup_needs = target_needs(&dup_state, &cfg);
        assert_eq!(
            dup_needs.get(&ScrollNeedKey {
                grade: EnchantGrade::D,
                target: ScrollTarget::Weapon,
            }),
            Some(&3)
        );
        assert_eq!(
            dup_needs.get(&ScrollNeedKey {
                grade: EnchantGrade::D,
                target: ScrollTarget::Armor,
            }),
            Some(&2)
        );
        let dup_scrolls = inventory_scrolls(&dup_state);
        assert_eq!(
            dup_scrolls.get(&ScrollNeedKey {
                grade: EnchantGrade::D,
                target: ScrollTarget::Weapon,
            }),
            Some(&3.0)
        );

        // Spoiler restock: level 53 holds 1x951, buys 2x951 + 3x947 at 4.5M adena.
        let restocker = SafeEnchantState {
            character_id: 88,
            phase: "cold".to_string(),
            level: 53.0,
            adena: 4_500_000.0,
            inventory: vec![InventorySummaryItem {
                self_id: 951,
                amount: 1.0,
                ..Default::default()
            }],
        };
        let sold: HashSet<i32> = [951, 947].into_iter().collect();
        let prices: HashMap<i32, f64> =
            [(951, 100_000.0), (947, 500_000.0), (729, 2_000_000.0)]
                .into_iter()
                .collect();
        assert_eq!(
            scroll_restock(&restocker, &sold, &prices),
            vec![
                ScrollRestockPlan {
                    self_id: 951,
                    amount: 2,
                    money: 200_000,
                },
                ScrollRestockPlan {
                    self_id: 947,
                    amount: 3,
                    money: 1_500_000,
                },
            ]
        );

        // Warehouse requests in hot phase prioritize normal before crystal before blessed.
        let mut wh_state = SafeEnchantState {
            character_id: 99,
            phase: "hot".to_string(),
            level: 45.0,
            adena: 0.0,
            inventory: vec![InventorySummaryItem {
                self_id: c_weapon_id,
                amount: 1.0,
                enchant: 0.0,
                equipped: true,
                slot: 7,
                kind: "Weapon.Sword".to_string(),
                rank: "C".to_string(),
                ..Default::default()
            }],
        };
        let wh_items = vec![
            WarehouseItemRow {
                self_id: 6573,
                amount: 5.0,
            },
            WarehouseItemRow {
                self_id: 953,
                amount: 1.0,
            },
            WarehouseItemRow {
                self_id: 951,
                amount: 1.0,
            },
        ];
        assert_eq!(
            warehouse_requests(&wh_state, &wh_items, &[], &cfg),
            vec![
                WarehouseRequest {
                    self_id: 951,
                    amount: 1,
                    reason: WarehouseRequestReason::Enchant,
                },
                WarehouseRequest {
                    self_id: 953,
                    amount: 1,
                    reason: WarehouseRequestReason::Enchant,
                },
                WarehouseRequest {
                    self_id: 6573,
                    amount: 1,
                    reason: WarehouseRequestReason::Enchant,
                },
            ]
        );

        // Cold-phase warehouse requests read precomputed cold_materials.
        wh_state.phase = "cold".to_string();
        assert_eq!(
            warehouse_requests(
                &wh_state,
                &[
                    WarehouseItemRow {
                        self_id: 951,
                        amount: 2.0
                    },
                    WarehouseItemRow {
                        self_id: 1880,
                        amount: 5.0
                    },
                ],
                &[(951, 3.0), (1880, 4.0)],
                &cfg,
            ),
            vec![
                WarehouseRequest {
                    self_id: 951,
                    amount: 2,
                    reason: WarehouseRequestReason::Enchant,
                },
                WarehouseRequest {
                    self_id: 1880,
                    amount: 4,
                    reason: WarehouseRequestReason::Craft,
                },
            ]
        );
    }

    #[test]
    fn all_craft_station_titles_fit_private_store_limit() {
        for station in STATION_LAYOUT {
            assert!(
                !station.title.is_empty(),
                "craft station {} title must not be empty",
                station.id
            );
            assert!(
                station.title.is_ascii(),
                "craft station {} title {:?} must be ASCII",
                station.id,
                station.title
            );
            let len = station.title.chars().count();
            assert!(
                len <= 29,
                "craft station {} title {:?} exceeds 29 chars ({len})",
                station.id,
                station.title
            );
            assert_eq!(
                station.title,
                station.title.trim(),
                "craft station {} title {:?} has leading/trailing whitespace",
                station.id,
                station.title
            );
            assert!(
                !station.title.ends_with("..."),
                "craft station {} title {:?} appears truncated",
                station.id,
                station.title
            );
        }
    }
}
