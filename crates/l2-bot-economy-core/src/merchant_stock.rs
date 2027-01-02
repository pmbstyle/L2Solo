//! Pure-safe, zero-dependency Rust kernels for:
//! - Section 1: `SupplierRoles` constants, trader seat table, and town selection
//! - Section 2: Unified stateful `MerchantCatalogEngine` (`FixedShotOffers` + `StaticMerchantPricing`)
//! - Section 3: `CrafterStock` supply gating, consignment pricing, restock planning, settlement, and material bids

use std::collections::{BTreeMap, HashMap, HashSet};

pub use crate::price_anchor::Grade;
use crate::price_anchor::{js_round, npc_buy_price, shot_grade};

// ============================================================================
// Shared JS-Parity Float Helpers
// ============================================================================

#[inline]
fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_positive() || b.is_sign_positive() {
            0.0
        } else {
            -0.0
        }
    } else if a > b {
        a
    } else {
        b
    }
}

#[inline]
fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_negative() || b.is_sign_negative() {
            -0.0
        } else {
            0.0
        }
    } else if a < b {
        a
    } else {
        b
    }
}

/// JS-compatible `Math.max(0, Number(value) || 0)` with non-finite clamped to `0.0`.
#[inline]
fn nonneg_finite(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

/// JS-compatible `Math.max(0, Number(value) || 0)` preserving `+Infinity`.
#[inline]
fn nonneg_or_inf(value: f64) -> f64 {
    if value.is_nan() || value <= 0.0 {
        0.0
    } else {
        value
    }
}

#[inline]
fn map_nonneg_floor(map: &HashMap<u32, f64>, key: u32) -> f64 {
    match map.get(&key).copied() {
        Some(v) if v.is_nan() || v <= 0.0 => 0.0,
        Some(v) => v.floor(),
        None => 0.0,
    }
}

#[inline]
fn map_floor_raw(map: &HashMap<u32, f64>, key: u32) -> f64 {
    match map.get(&key).copied() {
        Some(v) if !v.is_nan() => v.floor(),
        _ => 0.0,
    }
}

// ============================================================================
// Section 1: SupplierRoles Constants & Pure Rules
// ============================================================================

/// Supplier consignment cost rate (`SupplierRoles.COST_RATE`).
pub const COST_RATE: f64 = crate::price_anchor::COST_RATE;

/// Crafter class IDs (`Artisan = 56`, `Warsmith = 57`).
pub const CRAFTER_CLASSES: [u32; 2] = [56, 57];

/// Spoiler class IDs (`Scavenger = 54`, `Bounty Hunter = 55`).
pub const SPOILER_CLASSES: [u32; 2] = [54, 55];

/// Fraction of `d`-grade suppliers stationed in `HUB_D`.
pub const HUB_SHARE_D: f64 = 0.25;

/// Fraction of `c+`-grade suppliers stationed in `HUB_C_PLUS`.
pub const HUB_SHARE_C_PLUS: f64 = 0.5;

/// Hub town for `d`-grade suppliers.
pub const HUB_D: &str = "Dion";

/// Hub town for `c+`-grade suppliers.
pub const HUB_C_PLUS: &str = "Giran";

/// Golden-ratio conjugate `(sqrt(5) - 1) / 2` for deterministic supplier seat spread.
pub const SEAT_STEP: f64 = 0.618_033_988_749_894_9;

/// Supplier role kind (`crafter`, `spoiler`, `trader`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SupplierRole {
    Crafter,
    Spoiler,
    Trader,
}

/// Stocking gate kind for a supplier role (`craft`, `wear`, `none`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SupplierGate {
    Craft,
    Wear,
    None,
}

/// Static specification of a supplier role matching `SupplierRoles.ROLES`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoleSpec {
    pub role: SupplierRole,
    pub classes: &'static [u32],
    pub share: f64,
    pub gate: SupplierGate,
    pub shots: bool,
    pub bids: bool,
}

/// All supplier role specifications (`crafter`, `spoiler`, `trader`).
pub const ROLES: [RoleSpec; 3] = [
    RoleSpec {
        role: SupplierRole::Crafter,
        classes: &CRAFTER_CLASSES,
        share: 1.0,
        gate: SupplierGate::Craft,
        shots: true,
        bids: true,
    },
    RoleSpec {
        role: SupplierRole::Spoiler,
        classes: &SPOILER_CLASSES,
        share: 0.75,
        gate: SupplierGate::Wear,
        shots: false,
        bids: false,
    },
    RoleSpec {
        role: SupplierRole::Trader,
        classes: &[],
        share: 0.5,
        gate: SupplierGate::None,
        shots: false,
        bids: false,
    },
];

impl SupplierRole {
    /// Canonical lowercase role name matching JS `SupplierRoles`.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            SupplierRole::Crafter => "crafter",
            SupplierRole::Spoiler => "spoiler",
            SupplierRole::Trader => "trader",
        }
    }

    /// Parses a role name (`"crafter"`, `"spoiler"`, `"trader"`).
    #[inline]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "crafter" => Some(SupplierRole::Crafter),
            "spoiler" => Some(SupplierRole::Spoiler),
            "trader" => Some(SupplierRole::Trader),
            _ => None,
        }
    }

    /// Static role specification from `ROLES`.
    #[inline]
    pub const fn spec(self) -> RoleSpec {
        match self {
            SupplierRole::Crafter => ROLES[0],
            SupplierRole::Spoiler => ROLES[1],
            SupplierRole::Trader => ROLES[2],
        }
    }
}

/// Station trader allocation per town matching `SupplierRoles.TRADER_TOWNS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TraderTownSpec {
    pub town: &'static str,
    pub count: usize,
    pub grades: &'static [Grade],
}

const GRADES_B_A: [Grade; 2] = [Grade::B, Grade::A];
const GRADES_C: [Grade; 1] = [Grade::C];
const GRADES_B: [Grade; 1] = [Grade::B];
const GRADES_A: [Grade; 1] = [Grade::A];

/// Ordered station trader towns and their counts / stocked grades.
pub const TRADER_TOWNS: [TraderTownSpec; 10] = [
    TraderTownSpec {
        town: "Giran",
        count: 3,
        grades: &GRADES_B_A,
    },
    TraderTownSpec {
        town: "Dion",
        count: 3,
        grades: &GRADES_C,
    },
    TraderTownSpec {
        town: "Gludin",
        count: 3,
        grades: &GRADES_C,
    },
    TraderTownSpec {
        town: "Gludio",
        count: 1,
        grades: &GRADES_C,
    },
    TraderTownSpec {
        town: "Oren",
        count: 1,
        grades: &GRADES_B,
    },
    TraderTownSpec {
        town: "Hunter's Village",
        count: 1,
        grades: &GRADES_B,
    },
    TraderTownSpec {
        town: "Heine",
        count: 1,
        grades: &GRADES_B,
    },
    TraderTownSpec {
        town: "Aden",
        count: 1,
        grades: &GRADES_A,
    },
    TraderTownSpec {
        town: "Goddard",
        count: 1,
        grades: &GRADES_A,
    },
    TraderTownSpec {
        town: "Rune",
        count: 1,
        grades: &GRADES_A,
    },
];

/// A single station trader seat (`{ slot, town }`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TraderSeat {
    pub slot: usize,
    pub town: &'static str,
}

/// Fixed-order station trader seats (16 slots total across `TRADER_TOWNS`).
pub const SEATS: [TraderSeat; 16] = [
    TraderSeat { slot: 0, town: "Giran" },
    TraderSeat { slot: 1, town: "Giran" },
    TraderSeat { slot: 2, town: "Giran" },
    TraderSeat { slot: 3, town: "Dion" },
    TraderSeat { slot: 4, town: "Dion" },
    TraderSeat { slot: 5, town: "Dion" },
    TraderSeat { slot: 6, town: "Gludin" },
    TraderSeat { slot: 7, town: "Gludin" },
    TraderSeat { slot: 8, town: "Gludin" },
    TraderSeat { slot: 9, town: "Gludio" },
    TraderSeat { slot: 10, town: "Oren" },
    TraderSeat { slot: 11, town: "Hunter's Village" },
    TraderSeat { slot: 12, town: "Heine" },
    TraderSeat { slot: 13, town: "Aden" },
    TraderSeat { slot: 14, town: "Goddard" },
    TraderSeat { slot: 15, town: "Rune" },
];

/// Supplier town-arrival grade group (`d` or `c+`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GradeGroup {
    D,
    CPlus,
}

impl GradeGroup {
    /// Canonical string representation (`"d"` or `"c+"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            GradeGroup::D => "d",
            GradeGroup::CPlus => "c+",
        }
    }

    /// Parses `"d"` or `"c+"`.
    #[inline]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "d" => Some(GradeGroup::D),
            "c+" => Some(GradeGroup::CPlus),
            _ => None,
        }
    }

    /// Maps an equipment grade to its arrival group (`TownArrivals.gradeGroup`).
    #[inline]
    pub const fn from_grade(grade: Grade) -> Option<Self> {
        match grade {
            Grade::D => Some(GradeGroup::D),
            Grade::C | Grade::B | Grade::A | Grade::S => Some(GradeGroup::CPlus),
            Grade::None => None,
        }
    }
}

/// Hub shares keyed by `GradeGroup`.
pub const HUB_SHARE: [(GradeGroup, f64); 2] = [
    (GradeGroup::D, HUB_SHARE_D),
    (GradeGroup::CPlus, HUB_SHARE_C_PLUS),
];

/// Trade hub towns keyed by `GradeGroup`.
pub const HUBS: [(GradeGroup, &str); 2] = [
    (GradeGroup::D, HUB_D),
    (GradeGroup::CPlus, HUB_C_PLUS),
];

/// Returns the trade hub town for `group`.
#[inline]
pub const fn hub_of(group: GradeGroup) -> &'static str {
    match group {
        GradeGroup::D => HUB_D,
        GradeGroup::CPlus => HUB_C_PLUS,
    }
}

/// Returns the hub supplier share for `group`.
#[inline]
pub const fn hub_share(group: GradeGroup) -> f64 {
    match group {
        GradeGroup::D => HUB_SHARE_D,
        GradeGroup::CPlus => HUB_SHARE_C_PLUS,
    }
}

/// Returns `true` if a bot carries a station trader assignment (`SupplierRoles.isStationTrader`).
#[inline]
pub const fn is_station_trader(has_station_trader: bool) -> bool {
    has_station_trader
}

/// Resolves a bot's supplier role (`SupplierRoles.roleOf`).
#[inline]
pub fn role_of(has_station_trader: bool, role_class_id: Option<u32>) -> Option<SupplierRole> {
    if is_station_trader(has_station_trader) {
        return Some(SupplierRole::Trader);
    }
    match role_class_id {
        Some(cid) if CRAFTER_CLASSES.contains(&cid) => Some(SupplierRole::Crafter),
        Some(cid) if SPOILER_CLASSES.contains(&cid) => Some(SupplierRole::Spoiler),
        _ => None,
    }
}

/// Returns the gear grades stocked by station traders in `town` (`SupplierRoles.traderGrades`).
#[inline]
pub fn trader_grades(town: &str) -> &'static [Grade] {
    for spec in &TRADER_TOWNS {
        if spec.town == town {
            return spec.grades;
        }
    }
    &[]
}

/// Expected wearable gear grade for `level` (`GearGradeRule.gradeForLevel`).
#[inline]
pub fn grade_for_level(level: f64) -> Grade {
    let value = if level.is_nan() || level == 0.0 {
        1.0
    } else {
        level
    };
    if value >= 76.0 {
        Grade::S
    } else if value >= 61.0 {
        Grade::A
    } else if value >= 52.0 {
        Grade::B
    } else if value >= 40.0 {
        Grade::C
    } else if value >= 20.0 {
        Grade::D
    } else {
        Grade::None
    }
}

/// Grade group served by a supplier (`SupplierRoles.gradeGroupOf`).
///
/// `shot_recipe_levels` maps graded shot product `self_id` -> recipe level.
pub fn grade_group_of(
    role: Option<SupplierRole>,
    bot_level: f64,
    craft_level: f64,
    shot_recipe_levels: &HashMap<u32, f64>,
) -> Option<GradeGroup> {
    let role = role?;
    if role == SupplierRole::Spoiler {
        return GradeGroup::from_grade(grade_for_level(bot_level));
    }
    if role != SupplierRole::Crafter {
        return None;
    }
    let level = if craft_level.is_nan() {
        0.0
    } else {
        craft_level
    };
    let mut group: Option<GradeGroup> = None;
    for id in GRADED_SHOTS {
        let recipe_level = shot_recipe_levels.get(&id).copied().unwrap_or(0.0);
        if recipe_level <= 0.0 || recipe_level.is_nan() || recipe_level > level {
            continue;
        }
        if let Some(shot_g) = shot_grade(id as i64) {
            if let Some(next) = GradeGroup::from_grade(shot_g) {
                if next == GradeGroup::CPlus {
                    return Some(GradeGroup::CPlus);
                }
                if group.is_none() {
                    group = Some(next);
                }
            }
        }
    }
    group
}

/// Maps a deterministic `seat` in `[0, 1)` to a shop town (`SupplierRoles.seatTown`).
pub fn seat_town(
    group: GradeGroup,
    seat: f64,
    arrivals: &HashMap<String, f64>,
    towns: &[String],
) -> String {
    let hub = hub_of(group);
    let hub_share_val = hub_share(group);
    let mut total = 0.0_f64;
    for town in towns {
        total += nonneg_or_inf(arrivals.get(town.as_str()).copied().unwrap_or(0.0));
    }
    if total <= 0.0 || !total.is_finite() {
        return hub.to_string();
    }
    let share = |town: &str| -> f64 {
        (1.0 - hub_share_val) * nonneg_or_inf(arrivals.get(town).copied().unwrap_or(0.0)) / total
    };
    let mut reached = hub_share_val + share(hub);
    if seat < reached {
        return hub.to_string();
    }
    for town in towns {
        if town.as_str() == hub {
            continue;
        }
        reached += share(town.as_str());
        if seat < reached {
            return town.clone();
        }
    }
    hub.to_string()
}

/// Selects a crafter's or spoiler's store town from precomputed per-group arrivals
/// (`SupplierRoles.storeTown`). Returns `None` for station traders, non-suppliers,
/// or suppliers not yet serving a grade group.
#[allow(clippy::too_many_arguments)]
pub fn store_town_select(
    has_station_trader: bool,
    role: Option<SupplierRole>,
    bot_level: f64,
    craft_level: f64,
    character_id: f64,
    shot_recipe_levels: &HashMap<u32, f64>,
    arrivals_d: &HashMap<String, f64>,
    arrivals_c_plus: &HashMap<String, f64>,
    shop_towns: &[String],
) -> Option<String> {
    if is_station_trader(has_station_trader) {
        return None;
    }
    let group = grade_group_of(role, bot_level, craft_level, shot_recipe_levels)?;
    let cid = if character_id.is_nan() {
        0.0
    } else {
        character_id.abs()
    };
    let seat = (cid * SEAT_STEP) % 1.0;
    let arrivals = match group {
        GradeGroup::D => arrivals_d,
        GradeGroup::CPlus => arrivals_c_plus,
    };
    Some(seat_town(group, seat, arrivals, shop_towns))
}

// ============================================================================
// Section 2 & 3 Shared Policy & Pricing Constants
// ============================================================================

/// Private store type for sell stores (`BoardIndex.SELL`).
pub const STORE_TYPE_SELL: i32 = 1;
/// Private store type for buy stores (`BoardIndex.BUY`).
pub const STORE_TYPE_BUY: i32 = 3;

/// Maximum ratio of cheapest repeatable supply a standing buy line may bid (`StaticMerchantPricing.BUYBACK_RATIO`).
pub const BUYBACK_RATIO: f64 = 0.9;
/// Fixed buy-line multiplier over NPC buy-back price (`StaticMerchantPricing.BUY_OVER_NPC`).
pub const BUY_OVER_NPC: f64 = 1.5;
/// Maximum 32-bit C4 Adena amount (`BotEconomyPricing.MAX_ADENA`).
pub const MAX_ADENA: f64 = 2_147_483_647.0;

/// Milliseconds in one game/real hour (`FixedShotOffers.HOUR_MS`, `CrafterStock.HOUR_MS`).
pub const HOUR_MS: f64 = 3_600_000.0;
/// Maximum stock buffer in hours (`FixedShotOffers.STOCK_HOURS`, `CrafterStock.STOCK_HOURS`).
pub const STOCK_HOURS: f64 = 2.0;

/// No-grade shot item IDs (`ProductionPolicy.NO_GRADE_SHOTS`).
pub const NO_GRADE_SHOTS: [u32; 3] = [1835, 2509, 3947];

/// Graded soulshot, spiritshot, and blessed spiritshot IDs (`ProductionPolicy.GRADED_SHOTS`).
pub const GRADED_SHOTS: [u32; 15] = [
    1463, 1464, 1465, 1466, 1467, // Soulshots D..S
    2510, 2511, 2512, 2513, 2514, // Spiritshots D..S
    3948, 3949, 3950, 3951, 3952, // Blessed Spiritshots D..S
];

/// Base hourly gear pieces stocked per crafter at x50 (`CrafterStock.PIECES_PER_HOUR`).
pub const PIECES_PER_HOUR: f64 = 6.0;
/// Maximum owed gear pieces per crafter at share = 1.0 (`CrafterStock.OWED_PIECES`).
pub const OWED_PIECES: f64 = 12.0;
/// Maximum owed adena per supplier (`CrafterStock.OWED_MONEY`).
pub const OWED_MONEY: f64 = 60_000_000.0;
/// Group tag for graded shot consignment offers (`CrafterStock.SHOT_GROUP`).
pub const SHOT_GROUP: &str = "Shot";
/// Target units stocked per graded shot lot (`CrafterStock.SHOT_STOCK_UNITS`).
pub const SHOT_STOCK_UNITS: f64 = 20_000.0;
/// Crafter material bid multiplier over NPC buy-back (`CrafterStock.MATERIAL_BID_RATE`).
pub const MATERIAL_BID_RATE: f64 = 1.2;
/// Target held units per crafter material bid (`CrafterStock.MATERIAL_BID_UNITS`).
pub const MATERIAL_BID_UNITS: f64 = 300.0;

/// Returns `true` if `self_id` is a graded shot (`ProductionPolicy.GRADED_SHOTS`).
#[inline]
pub const fn is_graded_shot(self_id: u32) -> bool {
    shot_grade(self_id as i64).is_some()
}

/// Returns `true` if `self_id` is a no-grade shot (`ProductionPolicy.NO_GRADE_SHOTS`).
#[inline]
pub const fn is_no_grade_shot(self_id: u32) -> bool {
    matches!(self_id, 1835 | 2509 | 3947)
}

/// Returns `true` if an NPC shop may sell `self_id` to bots (`ProductionPolicy.allowsNpcShot`).
#[inline]
pub const fn allows_npc_shot(shots_disabled: bool, self_id: u32) -> bool {
    !shots_disabled || !is_graded_shot(self_id)
}

/// Server economy Adena rate (`BotEconomyPricing.economyRate`).
#[inline]
pub fn economy_rate(adena_rate: f64) -> f64 {
    let raw = if adena_rate.is_nan() || adena_rate == 0.0 {
        1.0
    } else {
        adena_rate
    };
    if raw < 0.01 {
        0.01
    } else {
        raw
    }
}

/// Scales a player-side price by the server Adena rate and clamps to `[minimum, MAX_ADENA]`
/// (`BotEconomyPricing.scalePrice`).
#[inline]
pub fn scale_price(value: f64, adena_rate: f64, minimum: f64) -> f64 {
    let base = nonneg_or_inf(value);
    let price = (base * economy_rate(adena_rate)).floor();
    let floored = if price.is_nan() {
        minimum
    } else {
        js_max(minimum, price)
    };
    js_min(MAX_ADENA, floored)
}

// ============================================================================
// Input & Output Data Structures
// ============================================================================

/// Server rate profile relevant to merchant catalog & stock scaling.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RateProfile {
    pub adena: f64,
    pub exp: f64,
    pub supply_scale: f64,
}

impl Default for RateProfile {
    fn default() -> Self {
        Self {
            adena: 1.0,
            exp: 1.0,
            supply_scale: 1.0,
        }
    }
}

/// One configured line inside a `MerchantStoreConfig` store.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MerchantStoreLineConfig {
    pub self_id: u32,
    pub count: Option<f64>,
    pub price: Option<f64>,
    pub price_rate: Option<f64>,
    pub reserve: bool,
    pub npc_rate: Option<f64>,
    pub board_markup: Option<f64>,
    pub buyer_classes: Option<Vec<u32>>,
    pub hourly_stock: Option<f64>,
    pub buyer_role: Option<String>,
    pub consignment: bool,
}

/// One configured merchant store (`MerchantStoreConfigs` entry).
#[derive(Debug, Clone, PartialEq)]
pub struct MerchantStoreConfig {
    pub source_name: String,
    pub store_type: i32,
    pub town: Option<String>,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub items: Vec<MerchantStoreLineConfig>,
}

/// Minimal item template metadata required by merchant pricing & crafter stock.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemCatalogEntry {
    pub self_id: u32,
    pub name: String,
    pub base_price: f64,
    pub mass: f64,
    pub kind: String,
    pub rank: String,
    pub slot: u32,
}

/// Recipe metadata row (`RecipeCatalog.recipeItemRows` / `C4RecipeItems`).
#[derive(Debug, Clone, PartialEq)]
pub struct RecipeCatalogEntry {
    pub product_id: u32,
    pub is_dwarven: bool,
    pub level: f64,
    pub allowed: bool,
    pub material_ids: Vec<u32>,
}

/// Indexed configured seller row (`StaticMerchantPricing.sellersOf`).
#[derive(Debug, Clone, PartialEq)]
pub struct SellerRow {
    pub town: String,
    pub price: f64,
    pub source_name: String,
    pub reserve: bool,
    pub buyer_classes: Option<Vec<u32>>,
    pub hourly_stock: Option<f64>,
    pub buyer_role: Option<String>,
    pub consignment: bool,
    pub board_markup: Option<f64>,
}

/// Indexed reserve offer row (`FixedShotOffers.offers` / `townOffers`).
#[derive(Debug, Clone, PartialEq)]
pub struct FixedOffer {
    pub source_type: &'static str,
    pub source_id: String,
    pub seller_kind: &'static str,
    pub self_id: u32,
    pub item_name: String,
    pub town: String,
    pub price: f64,
    pub source_name: String,
    pub reserve: bool,
    pub buyer_classes: Option<Vec<u32>>,
    pub hourly_stock: Option<f64>,
    pub buyer_role: Option<String>,
    pub consignment: bool,
    pub board_markup: Option<f64>,
    pub count: f64,
    pub available: bool,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

/// Flattened buyer identity context for `ProductionPolicy.allowsFixed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BuyerContext {
    pub raw_class_id: Option<u32>,
    pub role_class_id: Option<u32>,
    pub is_station_trader: bool,
}

/// In-memory hourly stock state for a reserve item (`FixedShotOffers.stocks`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FixedStockEntry {
    pub units: f64,
    pub at: f64,
    pub refused: f64,
}

/// Outcome of `MerchantCatalogEngine::take`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FixedTakeResult {
    pub granted: f64,
    pub refused_delta: f64,
}

/// Display slot of a C/B/A weapon or armor item (`CrafterStock.gearSlot`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GearSlot {
    pub grade: Grade,
    pub group: String,
    pub grade_group: String,
}

/// A supplier's town reserve or shot consignment offer (`CrafterStock.townOffers`).
#[derive(Debug, Clone, PartialEq)]
pub struct CrafterOffer {
    pub self_id: u32,
    pub price: f64,
    pub ceiling: f64,
    pub recipe_level: f64,
    pub grade: Option<Grade>,
    pub group: String,
}

/// Grade allowance bucket (`stats.gnomeAllowance[grade]`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AllowanceEntry {
    pub pieces: f64,
    pub at: f64,
}

/// Consignment debt entry (`stats.gnomeStock[selfId]`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GnomeStockEntry {
    pub cost: f64,
    pub ceiling: f64,
    pub owed: f64,
}

/// Summary of total owed gear pieces and adena (`CrafterStock.owed`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OwedSummary {
    pub pieces: f64,
    pub money: f64,
}

/// One settlement payment row (`CrafterStock.settlement`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SettlementRow {
    pub self_id: u32,
    pub units: f64,
    pub money: f64,
    pub cost: f64,
}

/// Flattened actor state passed to `restock`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RestockActorInput {
    pub role: Option<SupplierRole>,
    pub level: f64,
    pub craft_level: f64,
    pub carry_room: f64,
    pub gnome_allowance: BTreeMap<Grade, AllowanceEntry>,
    pub gnome_stock: BTreeMap<u32, GnomeStockEntry>,
}

/// One planned purchase row from `restock`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RestockRow {
    pub self_id: u32,
    pub amount: f64,
    pub money: f64,
    pub unit: f64,
    pub ceiling: f64,
    pub grade: Option<Grade>,
}

/// Result of `restock`.
#[derive(Debug, Clone, PartialEq)]
pub struct RestockResult {
    pub rows: Vec<RestockRow>,
    pub allowance: Option<BTreeMap<Grade, AllowanceEntry>>,
    pub owed_limit_pieces_hits: u32,
    pub owed_limit_money_hits: u32,
}

/// Pre-ceiling base material price inside a `BidRecipe`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialBidBase {
    pub self_id: u32,
    pub price: f64,
}

/// Material tree for one C/B/A dwarven recipe (`CrafterStock.bidRecipes`).
#[derive(Debug, Clone, PartialEq)]
pub struct BidRecipe {
    pub product_id: u32,
    pub materials: Vec<MaterialBidBase>,
}

/// Standing crafter material buy line (`CrafterStock.materialBids`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialBidLine {
    pub self_id: u32,
    pub count: f64,
    pub price: f64,
}

// ============================================================================
// Pure CrafterStock Helpers (Zero Engine Dependency)
// ============================================================================

/// Returns `true` if `role_class_id` is Artisan or Warsmith (`CrafterStock.isCrafter`).
#[inline]
pub fn is_crafter(role_class_id: Option<u32>) -> bool {
    matches!(role_class_id, Some(cid) if CRAFTER_CLASSES.contains(&cid))
}

/// Computes a C/B/A weapon or armor piece's display slot (`CrafterStock.gearSlot`).
pub fn gear_slot_of(rank: &str, kind: &str, slot: u32) -> Option<GearSlot> {
    let grade = Grade::from_rank_str(rank)?;
    if !matches!(grade, Grade::C | Grade::B | Grade::A) {
        return None;
    }
    let group = if kind.starts_with("Weapon.") {
        kind.to_string()
    } else if kind.starts_with("Armor.") {
        format!("Armor:{slot}")
    } else {
        return None;
    };
    let grade_group = format!("{}|{}", grade.as_str(), group);
    Some(GearSlot {
        grade,
        group,
        grade_group,
    })
}

/// Computes a grade's hourly restock allowance at `now` (`CrafterStock.allowance`).
pub fn allowance(
    role: Option<SupplierRole>,
    supply_scale: f64,
    held: Option<AllowanceEntry>,
    now: f64,
) -> AllowanceEntry {
    let share = match role {
        Some(r) => r.spec().share,
        None => 1.0,
    };
    let scale = if supply_scale.is_nan() {
        0.0
    } else {
        supply_scale
    };
    let pace = PIECES_PER_HOUR * share * scale;
    let Some(prev) = held else {
        return AllowanceEntry {
            pieces: pace,
            at: now,
        };
    };
    let prev_at = if prev.at.is_finite() { prev.at } else { 0.0 };
    let prev_pieces = if prev.pieces.is_finite() {
        prev.pieces
    } else {
        0.0
    };
    let raw_hours = (now - prev_at) / HOUR_MS;
    let hours = if raw_hours.is_nan() || raw_hours <= 0.0 {
        0.0
    } else {
        raw_hours
    };
    let cap = js_max(1.0, pace * STOCK_HOURS);
    let pieces = js_min(cap, prev_pieces + pace * hours);
    AllowanceEntry { pieces, at: now }
}

/// Summarizes gear units and adena owed across `gnome_stock` (`CrafterStock.owed`).
pub fn owed(gnome_stock: &BTreeMap<u32, GnomeStockEntry>) -> OwedSummary {
    let mut pieces = 0.0_f64;
    let mut money = 0.0_f64;
    for (&id, row) in gnome_stock {
        let units = nonneg_or_inf(row.owed);
        if !is_graded_shot(id) {
            pieces += units;
        }
        let cost = if row.cost.is_nan() { 0.0 } else { row.cost };
        money += units * cost;
    }
    OwedSummary { pieces, money }
}

/// Builds the updated `gnomeStock` entry after purchasing `units` on consignment
/// (`CrafterStock.consignPatch`).
pub fn consign_patch(
    existing_owed: Option<f64>,
    offer: &CrafterOffer,
    units: f64,
) -> GnomeStockEntry {
    let prev_owed = match existing_owed {
        Some(v) => nonneg_or_inf(v),
        None => 0.0,
    };
    let added = if units.is_nan() { 0.0 } else { units };
    let ceiling = if offer.ceiling.is_nan() || offer.ceiling == 0.0 {
        offer.price
    } else {
        offer.ceiling
    };
    GnomeStockEntry {
        cost: offer.price,
        ceiling,
        owed: prev_owed + added,
    }
}

/// Computes consignment settlement payments for one town visit (`CrafterStock.settlement`).
pub fn settlement(
    adena: f64,
    gnome_stock: &BTreeMap<u32, GnomeStockEntry>,
    held: &HashMap<u32, f64>,
) -> Vec<SettlementRow> {
    let mut remaining = nonneg_or_inf(adena);
    let mut rows = Vec::new();
    for (&id, row) in gnome_stock {
        let cost = if row.cost.is_finite() && row.cost > 0.0 {
            row.cost
        } else {
            0.0
        };
        let owed_units = nonneg_or_inf(row.owed);
        let held_units = nonneg_or_inf(held.get(&id).copied().unwrap_or(0.0));
        let gone = owed_units - held_units;
        let units = if cost > 0.0 {
            js_min(gone, (remaining / cost).floor())
        } else {
            0.0
        };
        if units <= 0.0 || units.is_nan() {
            continue;
        }
        let money = units * cost;
        rows.push(SettlementRow {
            self_id: id,
            units,
            money,
            cost,
        });
        remaining -= money;
    }
    rows
}

// ============================================================================
// Section 2 & 3: Unified Stateful MerchantCatalogEngine
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FixedBuildKey {
    adena_bits: u64,
    exp_bits: u64,
    config_rev: u64,
    items_rev: u64,
    anchors_rev: u64,
}

/// Unified stateful engine owning indexed `MerchantStoreConfig` pricing,
/// `FixedShotOffers` reserve rows & hourly stocks, and `CrafterStock` supply rules.
#[derive(Debug, Clone)]
pub struct MerchantCatalogEngine {
    stores: Vec<MerchantStoreConfig>,
    store_locs: HashMap<String, (f64, f64, f64)>,
    items: HashMap<u32, ItemCatalogEntry>,
    rates: RateProfile,
    shots_disabled: bool,
    anchors: HashMap<u32, f64>,
    shot_anchors: HashMap<u32, f64>,
    npc_prices: HashMap<u32, f64>,
    recipe_item_rows: Vec<RecipeCatalogEntry>,
    recipes_by_product: HashMap<u32, RecipeCatalogEntry>,
    recipe_levels: HashMap<u32, f64>,

    config_rev: u64,
    items_rev: u64,
    anchors_rev: u64,

    // StaticMerchantPricing indexed state
    sellers: HashMap<u32, Vec<SellerRow>>,
    fixed_minimums: BTreeMap<u32, f64>,

    // FixedShotOffers indexed state
    fixed_built: bool,
    fixed_built_key: FixedBuildKey,
    fixed_version: u64,
    fixed_rows: Vec<FixedOffer>,
    fixed_by_item: HashMap<u32, Vec<FixedOffer>>,
    fixed_by_town: HashMap<String, Vec<FixedOffer>>,
    fixed_lowest: HashMap<u32, f64>,
    fixed_has_markup: HashSet<u32>,
    fixed_has_restricted: HashSet<u32>,
    stocks: HashMap<u32, FixedStockEntry>,
}

impl Default for MerchantCatalogEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl MerchantCatalogEngine {
    /// Creates an empty `MerchantCatalogEngine` with default `1.0` rates.
    pub fn new() -> Self {
        Self {
            stores: Vec::new(),
            store_locs: HashMap::new(),
            items: HashMap::new(),
            rates: RateProfile::default(),
            shots_disabled: false,
            anchors: HashMap::new(),
            shot_anchors: HashMap::new(),
            npc_prices: HashMap::new(),
            recipe_item_rows: Vec::new(),
            recipes_by_product: HashMap::new(),
            recipe_levels: HashMap::new(),
            config_rev: 0,
            items_rev: 0,
            anchors_rev: 0,
            sellers: HashMap::new(),
            fixed_minimums: BTreeMap::new(),
            fixed_built: false,
            fixed_built_key: FixedBuildKey {
                adena_bits: 0,
                exp_bits: 0,
                config_rev: 0,
                items_rev: 0,
                anchors_rev: 0,
            },
            fixed_version: 0,
            fixed_rows: Vec::new(),
            fixed_by_item: HashMap::new(),
            fixed_by_town: HashMap::new(),
            fixed_lowest: HashMap::new(),
            fixed_has_markup: HashSet::new(),
            fixed_has_restricted: HashSet::new(),
            stocks: HashMap::new(),
        }
    }

    /// Bulk-loads all catalog tables and rebuilds indices in a single pass.
    #[allow(clippy::too_many_arguments)]
    pub fn load_all(
        &mut self,
        stores: Vec<MerchantStoreConfig>,
        items: Vec<ItemCatalogEntry>,
        rates: RateProfile,
        shots_disabled: bool,
        anchors: HashMap<u32, f64>,
        shot_anchors: HashMap<u32, f64>,
        npc_prices: HashMap<u32, f64>,
        recipe_item_rows: Vec<RecipeCatalogEntry>,
        by_product_overrides: Option<Vec<RecipeCatalogEntry>>,
    ) {
        self.apply_stores(stores);
        self.apply_items(items);
        self.rates = rates;
        self.shots_disabled = shots_disabled;
        self.anchors = anchors;
        self.shot_anchors = shot_anchors;
        self.anchors_rev = self.anchors_rev.wrapping_add(1);
        self.npc_prices = npc_prices;
        self.apply_recipes(recipe_item_rows, by_product_overrides);
        self.rebuild_indices();
    }

    /// Updates the server rate profile (`adena`, `exp`, `supply_scale`).
    pub fn set_rates(&mut self, rates: RateProfile) {
        let pricing_changed = self.rates.adena.to_bits() != rates.adena.to_bits()
            || self.rates.exp.to_bits() != rates.exp.to_bits();
        self.rates = rates;
        if pricing_changed {
            self.rebuild_indices();
        }
    }

    /// Returns the current rate profile.
    #[inline]
    pub const fn rates(&self) -> RateProfile {
        self.rates
    }

    /// Toggles `ProductionPolicy.shotsDisabled`.
    pub fn set_shots_disabled(&mut self, disabled: bool) {
        if self.shots_disabled != disabled {
            self.shots_disabled = disabled;
            self.rebuild_fixed_offers_if_needed();
        }
    }

    /// Returns `true` when static/crafter graded shots & reserve are disabled.
    #[inline]
    pub const fn shots_disabled(&self) -> bool {
        self.shots_disabled
    }

    /// Replaces the configured `MerchantStoreConfigs` stores and rebuilds indices.
    pub fn set_stores(&mut self, stores: Vec<MerchantStoreConfig>) {
        self.apply_stores(stores);
        self.rebuild_indices();
    }

    /// Replaces the item template table and rebuilds indices.
    pub fn set_items(&mut self, items: Vec<ItemCatalogEntry>) {
        self.apply_items(items);
        self.rebuild_indices();
    }

    /// Replaces `PriceAnchor` gear & shot anchor tables and rebuilds indices.
    pub fn set_anchors(&mut self, anchors: HashMap<u32, f64>, shot_anchors: HashMap<u32, f64>) {
        self.anchors = anchors;
        self.shot_anchors = shot_anchors;
        self.anchors_rev = self.anchors_rev.wrapping_add(1);
        self.rebuild_indices();
    }

    /// Replaces `BotMarketPricing.npcPriceOf` table.
    pub fn set_npc_prices(&mut self, npc_prices: HashMap<u32, f64>) {
        self.npc_prices = npc_prices;
    }

    /// Replaces recipe catalog tables (`recipeItemRows` + `resolveByProductId` index).
    pub fn set_recipes(
        &mut self,
        recipe_item_rows: Vec<RecipeCatalogEntry>,
        by_product_overrides: Option<Vec<RecipeCatalogEntry>>,
    ) {
        self.apply_recipes(recipe_item_rows, by_product_overrides);
    }

    /// Clears all in-memory hourly fixed-offer stocks (`FixedShotOffers.stocks`).
    pub fn clear_stocks(&mut self) {
        self.stocks.clear();
    }

    fn apply_stores(&mut self, stores: Vec<MerchantStoreConfig>) {
        self.store_locs.clear();
        for store in &stores {
            self.store_locs.insert(
                store.source_name.clone(),
                (store.loc_x, store.loc_y, store.loc_z),
            );
        }
        self.stores = stores;
        self.config_rev = self.config_rev.wrapping_add(1);
    }

    fn apply_items(&mut self, items: Vec<ItemCatalogEntry>) {
        self.items.clear();
        for item in items {
            self.items.insert(item.self_id, item);
        }
        self.items_rev = self.items_rev.wrapping_add(1);
    }

    fn apply_recipes(
        &mut self,
        recipe_item_rows: Vec<RecipeCatalogEntry>,
        by_product_overrides: Option<Vec<RecipeCatalogEntry>>,
    ) {
        self.recipes_by_product.clear();
        self.recipe_levels.clear();
        let by_product_source = by_product_overrides
            .as_deref()
            .unwrap_or(recipe_item_rows.as_slice());
        for recipe in by_product_source {
            self.recipes_by_product
                .entry(recipe.product_id)
                .or_insert_with(|| {
                    if !recipe.level.is_nan() {
                        self.recipe_levels.insert(recipe.product_id, recipe.level);
                    }
                    recipe.clone()
                });
        }
        self.recipe_item_rows = recipe_item_rows;
    }

    fn current_fixed_key(&self) -> FixedBuildKey {
        FixedBuildKey {
            adena_bits: self.rates.adena.to_bits(),
            exp_bits: self.rates.exp.to_bits(),
            config_rev: self.config_rev,
            items_rev: self.items_rev,
            anchors_rev: self.anchors_rev,
        }
    }

    fn rebuild_indices(&mut self) {
        self.rebuild_static_pricing();
        self.rebuild_fixed_offers_if_needed();
    }

    fn rebuild_static_pricing(&mut self) {
        self.sellers.clear();
        self.fixed_minimums.clear();

        for store in &self.stores {
            if store.store_type != STORE_TYPE_SELL {
                continue;
            }
            for line in &store.items {
                let count = line.count.unwrap_or(1.0);
                if count <= 0.0 || count.is_nan() {
                    continue;
                }
                let id = line.self_id;
                let price = self.configured_price(line);
                let next_min = match self.fixed_minimums.get(&id).copied() {
                    Some(prev) => js_min(prev, price),
                    None => price,
                };
                self.fixed_minimums.insert(id, next_min);

                if let Some(town) = store.town.as_deref().filter(|t| !t.is_empty()) {
                    let has_classes = line.buyer_classes.is_some();
                    let hourly_stock = if has_classes { line.hourly_stock } else { None };
                    let board_markup = line.board_markup.filter(|m| *m != 0.0 && !m.is_nan());
                    let buyer_role = line.buyer_role.as_ref().filter(|r| !r.is_empty()).cloned();
                    self.sellers.entry(id).or_default().push(SellerRow {
                        town: town.to_string(),
                        price,
                        source_name: store.source_name.clone(),
                        reserve: line.reserve,
                        buyer_classes: line.buyer_classes.clone(),
                        hourly_stock,
                        buyer_role,
                        consignment: line.consignment,
                        board_markup,
                    });
                }
            }
        }
    }

    fn rebuild_fixed_offers_if_needed(&mut self) {
        if self.shots_disabled {
            return;
        }
        let key = self.current_fixed_key();
        if self.fixed_built && self.fixed_built_key == key {
            return;
        }
        self.fixed_built = true;
        self.fixed_built_key = key;
        self.fixed_version = self.fixed_version.wrapping_add(1);

        self.fixed_rows.clear();
        self.fixed_by_item.clear();
        self.fixed_by_town.clear();
        self.fixed_lowest.clear();
        self.fixed_has_markup.clear();
        self.fixed_has_restricted.clear();

        // Collect unique reserve IDs in first-seen store order.
        let mut seen_ids = HashSet::new();
        let mut reserve_ids = Vec::new();
        for store in &self.stores {
            for line in &store.items {
                if line.reserve && seen_ids.insert(line.self_id) {
                    reserve_ids.push(line.self_id);
                }
            }
        }

        for id in reserve_ids {
            let item_name = self
                .items
                .get(&id)
                .map(|entry| entry.name.as_str())
                .filter(|name| !name.is_empty())
                .map_or_else(|| format!("Item {id}"), ToString::to_string);

            let mut sources = Vec::new();
            if let Some(seller_rows) = self.sellers.get(&id) {
                for row in seller_rows {
                    if row.price <= 0.0 || row.price.is_nan() || !row.reserve {
                        continue;
                    }
                    let (loc_x, loc_y, loc_z) = self
                        .store_locs
                        .get(&row.source_name)
                        .copied()
                        .unwrap_or((0.0, 0.0, 0.0));
                    sources.push(FixedOffer {
                        source_type: "configured_store",
                        source_id: row.source_name.clone(),
                        seller_kind: "fixed",
                        self_id: id,
                        item_name: item_name.clone(),
                        town: row.town.clone(),
                        price: row.price,
                        source_name: row.source_name.clone(),
                        reserve: row.reserve,
                        buyer_classes: row.buyer_classes.clone(),
                        hourly_stock: row.hourly_stock,
                        buyer_role: row.buyer_role.clone(),
                        consignment: row.consignment,
                        board_markup: row.board_markup,
                        count: f64::INFINITY,
                        available: true,
                        loc_x,
                        loc_y,
                        loc_z,
                    });
                }
            }

            let mut any_markup = false;
            let mut any_restricted = false;
            for s in &sources {
                if s.board_markup.is_some() {
                    any_markup = true;
                }
                if is_restricted_offer(s) {
                    any_restricted = true;
                }
                if !s.town.is_empty() {
                    self.fixed_by_town
                        .entry(s.town.clone())
                        .or_default()
                        .push(s.clone());
                }
            }
            if any_markup {
                self.fixed_has_markup.insert(id);
            }
            if any_restricted {
                self.fixed_has_restricted.insert(id);
            }

            if !sources.is_empty() {
                let mut open_min = f64::INFINITY;
                let mut has_open = false;
                let mut all_min = f64::INFINITY;
                for s in &sources {
                    all_min = js_min(all_min, s.price);
                    if !any_restricted || !is_restricted_offer(s) {
                        has_open = true;
                        open_min = js_min(open_min, s.price);
                    }
                }
                let lowest = if any_restricted && has_open {
                    open_min
                } else {
                    all_min
                };
                self.fixed_lowest.insert(id, lowest);
            }

            self.fixed_rows.extend(sources.iter().cloned());
            self.fixed_by_item.insert(id, sources);
        }
    }

    // ------------------------------------------------------------------------
    // Catalog Lookup Helpers
    // ------------------------------------------------------------------------

    #[inline]
    fn base_price(&self, self_id: u32) -> f64 {
        self.items
            .get(&self_id)
            .map(|e| if e.base_price.is_nan() { 0.0 } else { e.base_price })
            .unwrap_or(0.0)
    }

    #[inline]
    fn item_mass(&self, self_id: u32) -> f64 {
        self.items
            .get(&self_id)
            .map(|e| nonneg_finite(e.mass))
            .unwrap_or(0.0)
    }

    #[inline]
    fn anchor(&self, self_id: u32) -> f64 {
        self.anchors
            .get(&self_id)
            .copied()
            .filter(|v| !v.is_nan())
            .unwrap_or(0.0)
    }

    #[inline]
    fn shot_anchor(&self, self_id: u32) -> f64 {
        self.shot_anchors
            .get(&self_id)
            .copied()
            .filter(|v| !v.is_nan())
            .unwrap_or(0.0)
    }

    /// Returns the NPC shop price of `self_id`, or `f64::INFINITY` if not sold by an NPC.
    #[inline]
    pub fn npc_price_of(&self, self_id: u32) -> f64 {
        self.npc_prices
            .get(&self_id)
            .copied()
            .filter(|v| !v.is_nan())
            .unwrap_or(f64::INFINITY)
    }

    #[inline]
    fn recipe_level(&self, product_id: u32) -> f64 {
        self.recipe_levels
            .get(&product_id)
            .copied()
            .filter(|v| !v.is_nan())
            .unwrap_or(0.0)
    }

    #[inline]
    fn safe_supply_scale(&self) -> f64 {
        nonneg_finite(self.rates.supply_scale)
    }

    // ------------------------------------------------------------------------
    // FixedShotOffers API
    // ------------------------------------------------------------------------

    /// Returns the fixed-offer catalog version, or `-1` when `shots_disabled` is true
    /// (`FixedShotOffers.version`).
    #[inline]
    pub fn version(&self) -> i64 {
        if self.shots_disabled {
            -1
        } else {
            self.fixed_version as i64
        }
    }

    /// Evaluates `ProductionPolicy.allowsFixed` for a fixed reserve offer.
    pub fn allows_fixed(&self, row: &FixedOffer, buyer: BuyerContext, consignment: bool) -> bool {
        if row.consignment && !consignment {
            return false;
        }
        if let Some(classes) = row.buyer_classes.as_ref() {
            let role_ok = buyer
                .role_class_id
                .is_some_and(|cid| classes.contains(&cid));
            let raw_ok = buyer
                .raw_class_id
                .is_some_and(|cid| classes.contains(&cid));
            if !role_ok && !raw_ok {
                return false;
            }
        }
        if row.buyer_role.as_deref() == Some("trader") && !buyer.is_station_trader {
            return false;
        }
        !self.shots_disabled && row.reserve
    }

    /// Applies `FixedShotOffers.priced` markup using `log_median` when present.
    fn priced_offer(&self, mut row: FixedOffer, log_median: Option<f64>) -> FixedOffer {
        if let (Some(markup), Some(median)) = (row.board_markup, log_median) {
            if median.is_finite() {
                row.price = js_max(1.0, js_round(median.exp() * markup));
            }
        }
        row
    }

    /// Returns all reserve rows (`FixedShotOffers.offers(null, buyer, options)`).
    pub fn all_offers(&self, buyer: Option<BuyerContext>, consignment: bool) -> Vec<FixedOffer> {
        if self.shots_disabled || !self.fixed_built {
            return Vec::new();
        }
        match buyer {
            Some(ctx) if !self.fixed_has_restricted.is_empty() => self
                .fixed_rows
                .iter()
                .filter(|row| self.allows_fixed(row, ctx, consignment))
                .cloned()
                .collect(),
            _ => self.fixed_rows.clone(),
        }
    }

    /// Returns reserve offers for `self_id` (`FixedShotOffers.offers(selfId, buyer, options)`).
    pub fn offers(
        &self,
        self_id: u32,
        buyer: Option<BuyerContext>,
        consignment: bool,
        log_median: Option<f64>,
    ) -> Vec<FixedOffer> {
        if self.shots_disabled || !self.fixed_built {
            return Vec::new();
        }
        let Some(rows) = self.fixed_by_item.get(&self_id) else {
            return Vec::new();
        };
        if rows.is_empty() {
            return Vec::new();
        }
        let apply_markup = self.fixed_has_markup.contains(&self_id);
        let check_restricted = buyer.is_some() && self.fixed_has_restricted.contains(&self_id);
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let priced = if apply_markup {
                self.priced_offer(row.clone(), log_median)
            } else {
                row.clone()
            };
            if check_restricted {
                if let Some(ctx) = buyer {
                    if !self.allows_fixed(&priced, ctx, consignment) {
                        continue;
                    }
                }
            }
            out.push(priced);
        }
        out
    }

    /// Returns reserve offers in `town` (`FixedShotOffers.townOffers`).
    pub fn town_offers(
        &self,
        town: &str,
        buyer: Option<BuyerContext>,
        consignment: bool,
    ) -> Vec<FixedOffer> {
        if self.shots_disabled || !self.fixed_built {
            return Vec::new();
        }
        let Some(rows) = self.fixed_by_town.get(town) else {
            return Vec::new();
        };
        match buyer {
            None => rows.clone(),
            Some(ctx) => rows
                .iter()
                .filter(|row| self.allows_fixed(row, ctx, consignment))
                .cloned()
                .collect(),
        }
    }

    /// Lowest configured reserve price for `self_id` (`FixedShotOffers.lowestPrice`).
    pub fn lowest_price(&self, self_id: u32, log_median: Option<f64>) -> f64 {
        if self.shots_disabled || !self.fixed_built {
            return f64::INFINITY;
        }
        if self.fixed_has_markup.contains(&self_id) {
            if let Some(rows) = self.fixed_by_item.get(&self_id) {
                if !rows.is_empty() && rows.iter().all(is_restricted_offer) {
                    let mut min_price = f64::INFINITY;
                    for row in rows {
                        let p = self.priced_offer(row.clone(), log_median).price;
                        min_price = js_min(min_price, p);
                    }
                    return min_price;
                }
            }
        }
        self.fixed_lowest
            .get(&self_id)
            .copied()
            .unwrap_or(f64::INFINITY)
    }

    fn first_hourly_stock(&self, self_id: u32) -> f64 {
        if self.shots_disabled || !self.fixed_built {
            return 0.0;
        }
        let Some(rows) = self.fixed_by_item.get(&self_id) else {
            return 0.0;
        };
        for row in rows {
            if let Some(h) = row.hourly_stock {
                if h > 0.0 && h.is_finite() {
                    return h;
                }
            }
        }
        0.0
    }

    fn stock_of_mut(&mut self, self_id: u32, now: f64) -> Option<&mut FixedStockEntry> {
        let cap = self.first_hourly_stock(self_id) * self.safe_supply_scale();
        if !cap.is_finite() || cap <= 0.0 {
            return None;
        }
        let entry = self.stocks.entry(self_id).or_insert(FixedStockEntry {
            units: cap,
            at: now,
            refused: 0.0,
        });
        let raw_hours = (now - entry.at) / HOUR_MS;
        let hours = if raw_hours.is_finite() {
            raw_hours.floor()
        } else {
            0.0
        };
        if hours > 0.0 {
            let max_units = js_max(1.0, cap * STOCK_HOURS);
            entry.units = js_min(max_units, entry.units + hours * cap);
            entry.at += hours * HOUR_MS;
        }
        Some(entry)
    }

    /// Grants up to `amount` units from bounded hourly stock (`FixedShotOffers.take`).
    pub fn take(&mut self, self_id: u32, amount: f64, now: f64) -> FixedTakeResult {
        let wanted = if amount.is_nan() || amount <= 0.0 {
            0.0
        } else {
            amount.floor()
        };
        let Some(stock) = self.stock_of_mut(self_id, now) else {
            return FixedTakeResult {
                granted: wanted,
                refused_delta: 0.0,
            };
        };
        let available = if stock.units.is_nan() || stock.units <= 0.0 {
            0.0
        } else {
            stock.units.floor()
        };
        let granted = js_min(wanted, available);
        stock.units -= granted;
        let refused_delta = if granted < wanted {
            let delta = wanted - granted;
            stock.refused += delta;
            delta
        } else {
            0.0
        };
        FixedTakeResult {
            granted,
            refused_delta,
        }
    }

    /// Restores `amount` units back into hourly stock after a failed purchase (`FixedShotOffers.restore`).
    pub fn restore(&mut self, self_id: u32, amount: f64, now: f64) {
        let restored = if amount.is_finite() && amount > 0.0 {
            amount.floor()
        } else {
            0.0
        };
        if let Some(stock) = self.stock_of_mut(self_id, now) {
            stock.units += restored;
        }
    }

    /// Total units refused so far due to empty hourly stock (`FixedShotOffers.refused`).
    #[inline]
    pub fn refused(&self, self_id: u32) -> f64 {
        self.stocks.get(&self_id).map_or(0.0, |s| s.refused)
    }

    /// Inspects the raw stock entry for `self_id` if initialized.
    #[inline]
    pub fn stock_entry(&self, self_id: u32) -> Option<FixedStockEntry> {
        self.stocks.get(&self_id).copied()
    }

    // ------------------------------------------------------------------------
    // StaticMerchantPricing API
    // ------------------------------------------------------------------------

    /// Configured sell-line unit price (`StaticMerchantPricing.configuredPrice`).
    pub fn configured_price(&self, line: &MerchantStoreLineConfig) -> f64 {
        if let Some(explicit) = line.price {
            return explicit;
        }
        let base = self.base_price(line.self_id);
        if line.reserve {
            if let Some(npc_rate) = line.npc_rate {
                let has_markup = matches!(line.board_markup, Some(m) if m != 0.0 && !m.is_nan());
                let reference = if has_markup {
                    base
                } else {
                    self.anchor(line.self_id)
                };
                return js_max(1.0, js_round(npc_rate * reference));
            }
        }
        let price_rate = line.price_rate.unwrap_or(1.0);
        let raw = if base > 0.0 {
            js_round(base * price_rate)
        } else {
            1.0
        };
        scale_price(js_max(1.0, raw), self.rates.adena, 1.0)
    }

    /// Standing-bid price ceiling for `self_id` (`StaticMerchantPricing.buyCeiling`).
    pub fn buy_ceiling(&self, self_id: u32) -> f64 {
        let mut supply = self.cheapest_purchase(self_id, false, None);
        if is_graded_shot(self_id) {
            supply = js_min(supply, self.shot_ceiling(self_id));
        }
        (supply * BUYBACK_RATIO).floor()
    }

    /// Configured buy-line unit price (`StaticMerchantPricing.buyLinePrice`).
    pub fn buy_line_price(&self, line: &MerchantStoreLineConfig) -> f64 {
        let base = self.base_price(line.self_id);
        let price = match line.price {
            Some(explicit) => explicit,
            None => scale_price(
                (npc_buy_price(base) * BUY_OVER_NPC).floor(),
                self.rates.adena,
                1.0,
            ),
        };
        js_min(price, self.buy_ceiling(line.self_id))
    }

    /// Configured price a bot pays/receives for a store line (`StaticMerchantPricing.botPriceFor`).
    #[inline]
    pub fn bot_price_for(&self, store_type: i32, line: &MerchantStoreLineConfig) -> f64 {
        if store_type == STORE_TYPE_BUY {
            self.buy_line_price(line)
        } else {
            self.configured_price(line)
        }
    }

    /// Cheapest repeatable supply of `self_id` (`StaticMerchantPricing.cheapestPurchase`).
    pub fn cheapest_purchase(
        &self,
        self_id: u32,
        for_bot: bool,
        log_median: Option<f64>,
    ) -> f64 {
        if for_bot && is_graded_shot(self_id) {
            return self.shot_ceiling(self_id);
        }
        let minimum = if for_bot {
            self.lowest_price(self_id, log_median)
        } else {
            self.fixed_minimum(self_id)
        };
        if for_bot && minimum.is_finite() && self.anchor(self_id) > 0.0 {
            return self.ask_ceiling(self_id);
        }
        if for_bot && !allows_npc_shot(self.shots_disabled, self_id) {
            minimum
        } else {
            js_min(minimum, self.npc_price_of(self_id))
        }
    }

    /// NPC shop price of `self_id` for a bot (`StaticMerchantPricing.botNpcListPrice`).
    #[inline]
    pub fn bot_npc_list_price(&self, self_id: u32) -> f64 {
        if allows_npc_shot(self.shots_disabled, self_id) {
            self.npc_price_of(self_id)
        } else {
            f64::INFINITY
        }
    }

    /// Graded shot replacement cost (`StaticMerchantPricing.shotPrice`).
    pub fn shot_price(
        &self,
        self_id: u32,
        ceiling: f64,
        board_best_ask: Option<f64>,
        log_median: Option<f64>,
        first_price: Option<f64>,
    ) -> f64 {
        let ask_price = match board_best_ask {
            Some(p) if p.is_finite() && p > 0.0 => p,
            _ => f64::INFINITY,
        };
        let quoted = js_min(ceiling, ask_price);
        if quoted.is_finite() {
            return quoted;
        }
        if let Some(m) = log_median {
            if m.is_finite() {
                return js_max(1.0, js_round(m.exp()));
            }
        }
        if let Some(made) = first_price {
            if made.is_finite() && made > 0.0 {
                return made;
            }
        }
        scale_price(self.base_price(self_id), self.rates.adena, 1.0)
    }

    /// Common consumable/item valuation (`StaticMerchantPricing.botBuyPrice`).
    pub fn bot_buy_price(
        &self,
        self_id: u32,
        board_best_ask: Option<f64>,
        log_median: Option<f64>,
        first_price: Option<f64>,
    ) -> f64 {
        let npc = self.cheapest_purchase(self_id, true, log_median);
        let price = if is_graded_shot(self_id) {
            self.shot_price(self_id, npc, board_best_ask, log_median, first_price)
        } else {
            npc
        };
        if price.is_finite() {
            price
        } else {
            nonneg_finite(self.base_price(self_id))
        }
    }

    /// Indexed configured city merchants selling `self_id` (`StaticMerchantPricing.sellersOf`).
    #[inline]
    pub fn sellers_of(&self, self_id: u32) -> &[SellerRow] {
        self.sellers.get(&self_id).map_or(&[], Vec::as_slice)
    }

    /// Lowest configured sell-store price for `self_id`, or `f64::INFINITY` if none.
    #[inline]
    pub fn fixed_minimum(&self, self_id: u32) -> f64 {
        self.fixed_minimums
            .get(&self_id)
            .copied()
            .unwrap_or(f64::INFINITY)
    }

    /// All indexed minimum configured sell-store prices by `self_id`.
    #[inline]
    pub const fn fixed_minimums(&self) -> &BTreeMap<u32, f64> {
        &self.fixed_minimums
    }

    // ------------------------------------------------------------------------
    // SupplierRoles & CrafterStock Integrated API
    // ------------------------------------------------------------------------

    /// Grade group served by a supplier using the engine's recipe levels (`SupplierRoles.gradeGroupOf`).
    #[inline]
    pub fn grade_group_of(
        &self,
        role: Option<SupplierRole>,
        bot_level: f64,
        craft_level: f64,
    ) -> Option<GradeGroup> {
        grade_group_of(role, bot_level, craft_level, &self.recipe_levels)
    }

    /// Selects a crafter's or spoiler's store town using the engine's recipe levels
    /// (`SupplierRoles.storeTown`).
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn store_town_select(
        &self,
        has_station_trader: bool,
        role: Option<SupplierRole>,
        bot_level: f64,
        craft_level: f64,
        character_id: f64,
        arrivals_d: &HashMap<String, f64>,
        arrivals_c_plus: &HashMap<String, f64>,
        shop_towns: &[String],
    ) -> Option<String> {
        store_town_select(
            has_station_trader,
            role,
            bot_level,
            craft_level,
            character_id,
            &self.recipe_levels,
            arrivals_d,
            arrivals_c_plus,
            shop_towns,
        )
    }

    /// Maximum ask price a supplier sets for a gear piece (`CrafterStock.askCeiling`).
    #[inline]
    pub fn ask_ceiling(&self, self_id: u32) -> f64 {
        self.anchor(self_id)
    }

    /// Maximum ask price a crafter sets for a graded shot (`CrafterStock.shotCeiling`).
    #[inline]
    pub fn shot_ceiling(&self, self_id: u32) -> f64 {
        if self.shots_disabled {
            return f64::INFINITY;
        }
        let price = self.shot_anchor(self_id);
        if price > 0.0 {
            price
        } else {
            f64::INFINITY
        }
    }

    /// Display slot `{ grade, group, grade_group }` for `self_id` (`CrafterStock.gearSlot`).
    pub fn gear_slot(&self, self_id: u32) -> Option<GearSlot> {
        let item = self.items.get(&self_id)?;
        gear_slot_of(&item.rank, &item.kind, item.slot)
    }

    /// Computes a supplier's hourly gear allowance at `now` using engine `supply_scale`.
    #[inline]
    pub fn allowance(
        &self,
        role: Option<SupplierRole>,
        held: Option<AllowanceEntry>,
        now: f64,
    ) -> AllowanceEntry {
        allowance(role, self.rates.supply_scale, held, now)
    }

    /// Builds a supplier's consignment gear and shot offers in `region` (`CrafterStock.townOffers`).
    pub fn crafter_town_offers(
        &self,
        role: SupplierRole,
        region: &str,
        buyer: BuyerContext,
    ) -> Vec<CrafterOffer> {
        let fixed = self.town_offers(region, Some(buyer), true);
        let mut gear = Vec::new();
        for row in fixed {
            let own_row = if role == SupplierRole::Trader {
                row.buyer_role.as_deref() == Some("trader")
            } else {
                row.buyer_classes.is_some()
            };
            if !own_row {
                continue;
            }
            let Some(slot) = self.gear_slot(row.self_id) else {
                continue;
            };
            gear.push(CrafterOffer {
                self_id: row.self_id,
                price: row.price,
                ceiling: self.ask_ceiling(row.self_id),
                recipe_level: self.recipe_level(row.self_id),
                grade: Some(slot.grade),
                group: slot.group,
            });
        }

        if role.spec().shots && !self.shots_disabled {
            for id in GRADED_SHOTS {
                let anchor = self.shot_anchor(id);
                if anchor <= 0.0 || anchor.is_nan() {
                    continue;
                }
                gear.push(CrafterOffer {
                    self_id: id,
                    price: js_max(1.0, (anchor * COST_RATE).floor()),
                    ceiling: self.shot_ceiling(id),
                    recipe_level: self.recipe_level(id),
                    grade: None,
                    group: SHOT_GROUP.to_string(),
                });
            }
        }
        gear
    }

    /// Finds the matching consignment offer for `(self_id, unit_price)` (`CrafterStock.consignOffer`).
    pub fn consign_offer(
        &self,
        role: SupplierRole,
        region: &str,
        buyer: BuyerContext,
        self_id: u32,
        unit_price: f64,
    ) -> Option<CrafterOffer> {
        self.crafter_town_offers(role, region, buyer)
            .into_iter()
            .find(|offer| offer.self_id == self_id && offer.price == unit_price)
    }

    /// Plans one town visit's consignment gear and shot restock (`CrafterStock.restock`).
    ///
    /// Flattened `demand`, `held`, `parked`, `listed`, and `shown` maps avoid JS callbacks.
    #[allow(clippy::too_many_arguments)]
    pub fn restock(
        &self,
        actor: &RestockActorInput,
        offers: &[CrafterOffer],
        demand: &HashMap<u32, f64>,
        held: &HashMap<u32, f64>,
        parked: &HashMap<u32, f64>,
        listed: &HashMap<u32, f64>,
        shown: &HashSet<String>,
        now: f64,
    ) -> RestockResult {
        self.restock_with_shot_targets(
            actor, offers, demand, held, parked, listed, shown, now, &HashMap::new(),
        )
    }

    /// Apply the same consignment limits to an adaptive display. Missing
    /// targets retain the reference lot size. Larger targets cannot raise it.
    #[allow(clippy::too_many_arguments)]
    pub fn restock_with_shot_targets(
        &self,
        actor: &RestockActorInput,
        offers: &[CrafterOffer],
        demand: &HashMap<u32, f64>,
        held: &HashMap<u32, f64>,
        parked: &HashMap<u32, f64>,
        listed: &HashMap<u32, f64>,
        shown: &HashSet<String>,
        now: f64,
        shot_targets: &HashMap<u32, f64>,
    ) -> RestockResult {
        let Some(role) = actor.role else {
            return RestockResult {
                rows: Vec::new(),
                allowance: None,
                owed_limit_pieces_hits: 0,
                owed_limit_money_hits: 0,
            };
        };
        let terms = role.spec();
        let worn = grade_for_level(actor.level);
        let craft_level = if actor.craft_level.is_nan() {
            0.0
        } else {
            actor.craft_level
        };

        let mut reached: Vec<&CrafterOffer> = Vec::new();
        for offer in offers {
            if offer.price <= 0.0 || offer.price.is_nan() {
                continue;
            }
            if offer.group == SHOT_GROUP && !terms.shots {
                continue;
            }
            let gated_ok = match terms.gate {
                SupplierGate::Craft => offer.recipe_level > 0.0 && offer.recipe_level <= craft_level,
                SupplierGate::Wear => offer.grade.unwrap_or(Grade::None) <= worn,
                SupplierGate::None => true,
            };
            if gated_ok {
                reached.push(offer);
            }
        }

        let mut targets: Vec<(&CrafterOffer, f64)> = Vec::new();
        let mut wanted_slots: HashSet<String> = HashSet::new();

        for &offer in &reached {
            if offer.group == SHOT_GROUP {
                continue;
            }
            let d = map_floor_raw(demand, offer.self_id);
            let l = map_nonneg_floor(listed, offer.self_id);
            let units = d - l;
            if units > 0.0 {
                targets.push((offer, units));
                wanted_slots.insert(offer_slot_key(terms.gate, offer));
            }
        }

        targets.sort_by(|(oa, ua), (ob, ub)| {
            let aa = if oa.group.starts_with("Weapon.") { 0u8 } else { 1u8 };
            let ab = if ob.group.starts_with("Weapon.") { 0u8 } else { 1u8 };
            aa.cmp(&ab)
                .then_with(|| ub.total_cmp(ua))
                .then_with(|| oa.self_id.cmp(&ob.self_id))
        });

        let mut top: HashMap<String, &CrafterOffer> = HashMap::new();
        for &offer in &reached {
            if offer.group == SHOT_GROUP {
                continue;
            }
            let slot = offer_slot_key(terms.gate, offer);
            if wanted_slots.contains(&slot) || shown.contains(&slot) {
                continue;
            }
            let replace = match top.get(&slot).copied() {
                None => true,
                Some(held_offer) => {
                    offer.recipe_level > held_offer.recipe_level
                        || (offer.recipe_level == held_offer.recipe_level
                            && (offer.price > held_offer.price
                                || (offer.price == held_offer.price
                                    && offer.self_id < held_offer.self_id)))
                }
            };
            if replace {
                top.insert(slot, offer);
            }
        }

        let mut display_offers: Vec<&CrafterOffer> = top.into_values().collect();
        display_offers.sort_by(|a, b| {
            let aa = u8::from(a.group.starts_with("Armor:"));
            let ab = u8::from(b.group.starts_with("Armor:"));
            aa.cmp(&ab).then_with(|| a.self_id.cmp(&b.self_id))
        });
        for offer in display_offers {
            targets.push((offer, 1.0));
        }

        let initial_owed = owed(&actor.gnome_stock);
        let mut acc = RestockAccumulator {
            room: if terms.shots {
                nonneg_or_inf(actor.carry_room)
            } else {
                f64::INFINITY
            },
            allowances: BTreeMap::new(),
            pieces: initial_owed.pieces,
            money: initial_owed.money,
            rows: Vec::new(),
            owed_limit_pieces_hits: 0,
            owed_limit_money_hits: 0,
        };

        for (offer, units) in targets {
            let h = map_nonneg_floor(held, offer.self_id);
            self.apply_restock_take(&mut acc, actor, role, offer, units - h, now);
        }

        let mut shots: Vec<(&CrafterOffer, f64)> = reached
            .iter()
            .copied()
            .filter(|offer| {
                let p = parked.get(&offer.self_id).copied().unwrap_or(0.0);
                offer.group == SHOT_GROUP && (p <= 0.0 || p.is_nan())
            })
            .map(|offer| {
                let h = map_nonneg_floor(held, offer.self_id);
                let lot = shot_targets.get(&offer.self_id).copied()
                    .filter(|x| x.is_finite()).unwrap_or(SHOT_STOCK_UNITS)
                    .clamp(0.0, SHOT_STOCK_UNITS);
                let missing = js_max(0.0, lot - h);
                (offer, missing)
            })
            .collect();
        shots.sort_by_key(|(a, _)| a.self_id);

        let mut missing_mass = 0.0_f64;
        for &(offer, missing) in &shots {
            missing_mass += missing * self.item_mass(offer.self_id);
        }
        let share = if missing_mass > 0.0 {
            js_min(1.0, acc.room / missing_mass)
        } else {
            1.0
        };
        for (offer, missing) in shots {
            let wanted = (missing * share).floor();
            self.apply_restock_take(&mut acc, actor, role, offer, wanted, now);
        }

        let mut merged_allowances = actor.gnome_allowance.clone();
        for (grade, entry) in acc.allowances {
            merged_allowances.insert(grade, entry);
        }

        RestockResult {
            rows: acc.rows,
            allowance: Some(merged_allowances),
            owed_limit_pieces_hits: acc.owed_limit_pieces_hits,
            owed_limit_money_hits: acc.owed_limit_money_hits,
        }
    }

    fn apply_restock_take(
        &self,
        acc: &mut RestockAccumulator,
        actor: &RestockActorInput,
        role: SupplierRole,
        offer: &CrafterOffer,
        mut wanted: f64,
        now: f64,
    ) {
        let terms = role.spec();
        let shot = offer.group == SHOT_GROUP;
        let grade_key = offer.grade.unwrap_or(Grade::None);
        if !shot {
            let supply_scale = self.rates.supply_scale;
            let pool = acc.allowances.entry(grade_key).or_insert_with(|| {
                allowance(
                    Some(role),
                    supply_scale,
                    actor.gnome_allowance.get(&grade_key).copied(),
                    now,
                )
            });
            wanted = js_min(wanted, pool.pieces.floor());
        }

        let pieces_room = if shot {
            f64::INFINITY
        } else {
            (OWED_PIECES * terms.share).floor() - acc.pieces
        };
        let money_room = ((OWED_MONEY - acc.money) / offer.price).floor();
        let mass = if terms.shots {
            self.item_mass(offer.self_id)
        } else {
            0.0
        };
        let debt_room = js_min(pieces_room, money_room);
        let mass_room = if mass > 0.0 {
            (acc.room / mass).floor()
        } else {
            f64::INFINITY
        };
        let amount = js_min(wanted, js_min(debt_room, mass_room));

        if wanted > 0.0 && debt_room < wanted {
            if money_room < pieces_room {
                acc.owed_limit_money_hits = acc.owed_limit_money_hits.saturating_add(1);
            } else {
                acc.owed_limit_pieces_hits = acc.owed_limit_pieces_hits.saturating_add(1);
            }
        }
        if amount <= 0.0 || amount.is_nan() {
            return;
        }

        let money_delta = amount * offer.price;
        acc.rows.push(RestockRow {
            self_id: offer.self_id,
            amount,
            money: money_delta,
            unit: offer.price,
            ceiling: offer.ceiling,
            grade: offer.grade,
        });
        acc.money += money_delta;
        if mass > 0.0 {
            acc.room -= amount * mass;
        }
        if !shot {
            if let Some(pool) = acc.allowances.get_mut(&grade_key) {
                pool.pieces -= amount;
            }
            acc.pieces += amount;
        }
    }

    /// Expands C/B/A dwarven recipes reachable at `craft_level` down to `Other.Material`
    /// inputs (`CrafterStock.bidRecipes`).
    pub fn bid_recipes(&self, craft_level: f64) -> Vec<BidRecipe> {
        let level = if craft_level.is_nan() {
            0.0
        } else {
            craft_level
        };
        if level <= 0.0 || level.is_nan() {
            return Vec::new();
        }
        let mut rows = Vec::new();
        for recipe in &self.recipe_item_rows {
            if !recipe.is_dwarven
                || recipe.level <= 0.0
                || recipe.level.is_nan()
                || recipe.level > level
                || !recipe.allowed
            {
                continue;
            }
            let product_gear = self
                .items
                .get(&recipe.product_id)
                .and_then(|item| Grade::from_rank_str(&item.rank))
                .is_some_and(|g| matches!(g, Grade::C | Grade::B | Grade::A));
            if !product_gear {
                continue;
            }

            let mut seen: HashSet<u32> = HashSet::new();
            let mut open: Vec<u32> = recipe.material_ids.clone();
            let mut materials: Vec<MaterialBidBase> = Vec::new();

            while let Some(id) = open.pop() {
                if !seen.insert(id) {
                    continue;
                }
                if let Some(item) = self.items.get(&id) {
                    if item.kind.starts_with("Other.Material") {
                        let base_p = if item.base_price.is_nan() {
                            0.0
                        } else {
                            item.base_price
                        };
                        let price = (MATERIAL_BID_RATE * npc_buy_price(base_p)).floor();
                        if price > 0.0 {
                            materials.push(MaterialBidBase { self_id: id, price });
                        }
                    }
                }
                if let Some(own) = self.recipes_by_product.get(&id) {
                    if own.is_dwarven && own.level <= level {
                        open.extend(own.material_ids.iter().copied());
                    }
                }
            }

            if !materials.is_empty() {
                rows.push(BidRecipe {
                    product_id: recipe.product_id,
                    materials,
                });
            }
        }
        rows
    }

    /// Builds a crafter's standing material buy lines rotated by `character_id`
    /// (`CrafterStock.materialBids`).
    pub fn material_bids(
        &self,
        role: Option<SupplierRole>,
        craft_level: f64,
        character_id: f64,
        gnome_stock: &BTreeMap<u32, GnomeStockEntry>,
        demanded_products: &HashSet<u32>,
        inventory: &HashMap<u32, f64>,
    ) -> Vec<MaterialBidLine> {
        if !role.is_some_and(|r| r.spec().bids) {
            return Vec::new();
        }
        let level = if craft_level.is_nan() {
            0.0
        } else {
            craft_level
        };
        if level <= 0.0 || level.is_nan() {
            return Vec::new();
        }

        self.material_bids_for_recipes(
            &self.bid_recipes(level),
            character_id,
            gnome_stock,
            demanded_products,
            inventory,
        )
    }

    /// The character, wallet and outstanding requests change at each market
    /// review. The transitive recipe tree only changes with the datapack.
    pub fn material_bids_for_recipes(
        &self,
        recipes: &[BidRecipe],
        character_id: f64,
        gnome_stock: &BTreeMap<u32, GnomeStockEntry>,
        demanded_products: &HashSet<u32>,
        inventory: &HashMap<u32, f64>,
    ) -> Vec<MaterialBidLine> {
        struct UseCount {
            self_id: u32,
            price: f64,
            count: usize,
        }

        let mut uses: HashMap<u32, UseCount> = HashMap::new();
        for recipe in recipes {
            let stocked = gnome_stock
                .get(&recipe.product_id)
                .is_some_and(|entry| entry.cost > 0.0);
            if !stocked && !demanded_products.contains(&recipe.product_id) {
                continue;
            }
            for mat in &recipe.materials {
                let entry = uses.entry(mat.self_id).or_insert(UseCount {
                    self_id: mat.self_id,
                    price: mat.price,
                    count: 0,
                });
                entry.count += 1;
            }
        }

        if uses.is_empty() {
            return Vec::new();
        }

        let mut rows: Vec<UseCount> = uses.into_values().collect();
        rows.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then_with(|| a.self_id.cmp(&b.self_id))
        });

        let cid = if character_id.is_finite() {
            character_id.abs().trunc() as u64
        } else {
            0
        };
        let start = (cid % (rows.len() as u64)) as usize;

        let mut out = Vec::with_capacity(rows.len());
        for entry in rows[start..].iter().chain(rows[..start].iter()) {
            let inv_amt = nonneg_or_inf(inventory.get(&entry.self_id).copied().unwrap_or(0.0));
            let count = MATERIAL_BID_UNITS - inv_amt;
            if count > 0.0 {
                let ceiling = self.buy_ceiling(entry.self_id);
                out.push(MaterialBidLine {
                    self_id: entry.self_id,
                    count,
                    price: js_min(entry.price, ceiling),
                });
            }
        }
        out
    }
}

struct RestockAccumulator {
    room: f64,
    allowances: BTreeMap<Grade, AllowanceEntry>,
    pieces: f64,
    money: f64,
    rows: Vec<RestockRow>,
    owed_limit_pieces_hits: u32,
    owed_limit_money_hits: u32,
}

#[inline]
fn is_restricted_offer(row: &FixedOffer) -> bool {
    row.buyer_classes.is_some() || row.buyer_role.is_some()
}

#[inline]
fn offer_slot_key(gate: SupplierGate, offer: &CrafterOffer) -> String {
    if gate == SupplierGate::Craft {
        offer.group.clone()
    } else {
        format!(
            "{}|{}",
            offer.grade.map_or("none", Grade::as_str),
            offer.group
        )
    }
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_items() -> Vec<ItemCatalogEntry> {
        vec![
            ItemCatalogEntry {
                self_id: 1464,
                name: "Soulshot: C-grade".to_string(),
                base_price: 30.0,
                mass: 3.0,
                kind: "Other.Shot".to_string(),
                rank: "".to_string(),
                slot: 0,
            },
            ItemCatalogEntry {
                self_id: 2511,
                name: "Spiritshot: C-grade".to_string(),
                base_price: 40.0,
                mass: 2.0,
                kind: "Other.Shot".to_string(),
                rank: "".to_string(),
                slot: 0,
            },
            ItemCatalogEntry {
                self_id: 1835,
                name: "Soulshot: No Grade".to_string(),
                base_price: 7.0,
                mass: 3.0,
                kind: "Other.Shot".to_string(),
                rank: "".to_string(),
                slot: 0,
            },
            ItemCatalogEntry {
                self_id: 135,
                name: "Samurai Longsword".to_string(),
                base_price: 8_680_000.0,
                mass: 1380.0,
                kind: "Weapon.Sword".to_string(),
                rank: "B".to_string(),
                slot: 0,
            },
            ItemCatalogEntry {
                self_id: 72,
                name: "Stormbringer".to_string(),
                base_price: 1_900_000.0,
                mass: 1400.0,
                kind: "Weapon.Sword".to_string(),
                rank: "C".to_string(),
                slot: 0,
            },
            ItemCatalogEntry {
                self_id: 357,
                name: "Zubei's Breastplate".to_string(),
                base_price: 2_100_000.0,
                mass: 7500.0,
                kind: "Armor.Heavy".to_string(),
                rank: "B".to_string(),
                slot: 10,
            },
            ItemCatalogEntry {
                self_id: 959,
                name: "Scroll: Enchant Weapon (S)".to_string(),
                base_price: 5_000_000.0,
                mass: 120.0,
                kind: "Other.Scroll".to_string(),
                rank: "S".to_string(),
                slot: 0,
            },
            ItemCatalogEntry {
                self_id: 1864,
                name: "Stem".to_string(),
                base_price: 100.0,
                mass: 2.0,
                kind: "Other.Material".to_string(),
                rank: "none".to_string(),
                slot: 0,
            },
            ItemCatalogEntry {
                self_id: 1865,
                name: "Varnish".to_string(),
                base_price: 200.0,
                mass: 2.0,
                kind: "Other.Material".to_string(),
                rank: "none".to_string(),
                slot: 0,
            },
            ItemCatalogEntry {
                self_id: 1872,
                name: "Animal Bone".to_string(),
                base_price: 150.0,
                mass: 2.0,
                kind: "Other.Material".to_string(),
                rank: "none".to_string(),
                slot: 0,
            },
            ItemCatalogEntry {
                self_id: 1875,
                name: "Stone of Purity".to_string(),
                base_price: 3000.0,
                mass: 2.0,
                kind: "Other.Material".to_string(),
                rank: "none".to_string(),
                slot: 0,
            },
            ItemCatalogEntry {
                self_id: 1895,
                name: "Metallic Fiber".to_string(),
                base_price: 700.0,
                mass: 2.0,
                kind: "Other.Composite".to_string(), // non-Other.Material intermediate
                rank: "none".to_string(),
                slot: 0,
            },
        ]
    }

    fn sample_engine() -> MerchantCatalogEngine {
        let mut engine = MerchantCatalogEngine::new();
        let stores = vec![
            MerchantStoreConfig {
                source_name: "Giran Crafter Reserve".to_string(),
                store_type: STORE_TYPE_SELL,
                town: Some("Giran".to_string()),
                loc_x: 82000.0,
                loc_y: 148000.0,
                loc_z: -3460.0,
                items: vec![
                    MerchantStoreLineConfig {
                        self_id: 135,
                        reserve: true,
                        npc_rate: Some(COST_RATE),
                        buyer_classes: Some(vec![56, 57, 54, 55]),
                        hourly_stock: Some(4.0),
                        consignment: true,
                        ..Default::default()
                    },
                    MerchantStoreLineConfig {
                        self_id: 357,
                        reserve: true,
                        npc_rate: Some(COST_RATE),
                        buyer_classes: Some(vec![56, 57, 54, 55]),
                        hourly_stock: Some(4.0),
                        consignment: true,
                        ..Default::default()
                    },
                    MerchantStoreLineConfig {
                        self_id: 72,
                        reserve: true,
                        npc_rate: Some(COST_RATE),
                        buyer_classes: Some(vec![56, 57, 54, 55]),
                        hourly_stock: Some(4.0),
                        consignment: true,
                        ..Default::default()
                    },
                ],
            },
            MerchantStoreConfig {
                source_name: "Giran Station Trader Reserve".to_string(),
                store_type: STORE_TYPE_SELL,
                town: Some("Giran".to_string()),
                loc_x: 82100.0,
                loc_y: 148100.0,
                loc_z: -3460.0,
                items: vec![MerchantStoreLineConfig {
                    self_id: 135,
                    reserve: true,
                    npc_rate: Some(COST_RATE),
                    buyer_role: Some("trader".to_string()),
                    consignment: true,
                    ..Default::default()
                }],
            },
            MerchantStoreConfig {
                source_name: "Giran Spoiler Scrolls".to_string(),
                store_type: STORE_TYPE_SELL,
                town: Some("Giran".to_string()),
                loc_x: 82200.0,
                loc_y: 148200.0,
                loc_z: -3460.0,
                items: vec![MerchantStoreLineConfig {
                    self_id: 959,
                    reserve: true,
                    npc_rate: Some(1.0),
                    board_markup: Some(1.15),
                    buyer_classes: Some(vec![54, 55]),
                    hourly_stock: Some(2.0),
                    ..Default::default()
                }],
            },
            MerchantStoreConfig {
                source_name: "Giran Player Consumables".to_string(),
                store_type: STORE_TYPE_SELL,
                town: Some("Giran".to_string()),
                loc_x: 82300.0,
                loc_y: 148300.0,
                loc_z: -3460.0,
                items: vec![
                    MerchantStoreLineConfig {
                        self_id: 1864,
                        price_rate: Some(1.5),
                        ..Default::default()
                    },
                    MerchantStoreLineConfig {
                        self_id: 1835,
                        price_rate: Some(1.0),
                        ..Default::default()
                    },
                ],
            },
        ];

        let mut anchors = HashMap::new();
        anchors.insert(135, 10_000_000.0);
        anchors.insert(357, 4_000_000.0);
        anchors.insert(72, 2_000_000.0);

        let mut shot_anchors = HashMap::new();
        shot_anchors.insert(1464, 50.0);
        shot_anchors.insert(2511, 75.0);

        let mut npc_prices = HashMap::new();
        npc_prices.insert(1835, 7.0);
        npc_prices.insert(1464, 35.0);
        npc_prices.insert(1864, 110.0);

        let recipes = vec![
            RecipeCatalogEntry {
                product_id: 1464,
                is_dwarven: true,
                level: 3.0,
                allowed: true,
                material_ids: vec![1864],
            },
            RecipeCatalogEntry {
                product_id: 2511,
                is_dwarven: true,
                level: 3.0,
                allowed: true,
                material_ids: vec![1865],
            },
            RecipeCatalogEntry {
                product_id: 72,
                is_dwarven: true,
                level: 4.0,
                allowed: true,
                material_ids: vec![1864, 1895],
            },
            RecipeCatalogEntry {
                product_id: 135,
                is_dwarven: true,
                level: 6.0,
                allowed: true,
                material_ids: vec![1864, 1865, 1875],
            },
            RecipeCatalogEntry {
                product_id: 357,
                is_dwarven: true,
                level: 6.0,
                allowed: true,
                material_ids: vec![1865, 1872],
            },
            // Composite intermediate crafted at dwarven level 2 -> expands to 1864 & 1872
            RecipeCatalogEntry {
                product_id: 1895,
                is_dwarven: true,
                level: 2.0,
                allowed: true,
                material_ids: vec![1864, 1872],
            },
        ];

        engine.load_all(
            stores,
            sample_items(),
            RateProfile {
                adena: 50.0,
                exp: 50.0,
                supply_scale: 1.0,
            },
            false,
            anchors,
            shot_anchors,
            npc_prices,
            recipes,
            None,
        );
        engine
    }

    // ------------------------------------------------------------------------
    // Section 1: SupplierRoles Tests
    // ------------------------------------------------------------------------

    #[test]
    fn test_supplier_roles_constants_and_seats() {
        assert_eq!(COST_RATE, 0.6);
        assert_eq!(ROLES[0].role, SupplierRole::Crafter);
        assert_eq!(ROLES[0].share, 1.0);
        assert_eq!(ROLES[1].role, SupplierRole::Spoiler);
        assert_eq!(ROLES[1].share, 0.75);
        assert_eq!(ROLES[2].role, SupplierRole::Trader);
        assert_eq!(ROLES[2].share, 0.5);

        assert!((SEAT_STEP - (5.0_f64.sqrt() - 1.0) / 2.0).abs() == 0.0);

        let total_seats: usize = TRADER_TOWNS.iter().map(|t| t.count).sum();
        assert_eq!(total_seats, SEATS.len());
        assert_eq!(SEATS[0], TraderSeat { slot: 0, town: "Giran" });
        assert_eq!(SEATS[2], TraderSeat { slot: 2, town: "Giran" });
        assert_eq!(SEATS[3], TraderSeat { slot: 3, town: "Dion" });
        assert_eq!(SEATS[15], TraderSeat { slot: 15, town: "Rune" });

        assert_eq!(trader_grades("Giran"), &[Grade::B, Grade::A]);
        assert_eq!(trader_grades("Dion"), &[Grade::C]);
        assert_eq!(trader_grades("Talking Island"), &[]);
    }

    #[test]
    fn test_role_of_and_grade_group() {
        assert_eq!(role_of(true, Some(57)), Some(SupplierRole::Trader));
        assert_eq!(role_of(false, Some(56)), Some(SupplierRole::Crafter));
        assert_eq!(role_of(false, Some(57)), Some(SupplierRole::Crafter));
        assert_eq!(role_of(false, Some(54)), Some(SupplierRole::Spoiler));
        assert_eq!(role_of(false, Some(55)), Some(SupplierRole::Spoiler));
        assert_eq!(role_of(false, Some(2)), None);
        assert_eq!(role_of(false, None), None);

        let mut shot_recipes = HashMap::new();
        shot_recipes.insert(1463, 2.0); // SSD
        shot_recipes.insert(1464, 3.0); // SSC

        assert_eq!(
            grade_group_of(Some(SupplierRole::Spoiler), 19.0, 0.0, &shot_recipes),
            None
        );
        assert_eq!(
            grade_group_of(Some(SupplierRole::Spoiler), 20.0, 0.0, &shot_recipes),
            Some(GradeGroup::D)
        );
        assert_eq!(
            grade_group_of(Some(SupplierRole::Spoiler), 52.0, 0.0, &shot_recipes),
            Some(GradeGroup::CPlus)
        );
        assert_eq!(
            grade_group_of(Some(SupplierRole::Crafter), 20.0, 1.0, &shot_recipes),
            None
        );
        assert_eq!(
            grade_group_of(Some(SupplierRole::Crafter), 20.0, 2.0, &shot_recipes),
            Some(GradeGroup::D)
        );
        assert_eq!(
            grade_group_of(Some(SupplierRole::Crafter), 40.0, 3.0, &shot_recipes),
            Some(GradeGroup::CPlus)
        );
        assert_eq!(
            grade_group_of(Some(SupplierRole::Crafter), 40.0, f64::NAN, &shot_recipes),
            None
        );
    }

    #[test]
    fn test_seat_town_distribution_and_edge_cases() {
        let towns = vec![
            "Dion".to_string(),
            "Giran".to_string(),
            "Gludio".to_string(),
            "Aden".to_string(),
        ];
        // No arrivals -> always hub
        let empty = HashMap::new();
        assert_eq!(seat_town(GradeGroup::D, 0.99, &empty, &towns), "Dion");
        assert_eq!(seat_town(GradeGroup::CPlus, 0.99, &empty, &towns), "Giran");

        // NaN / negative arrivals treated as 0; seat NaN falls back to hub
        let mut bad = HashMap::new();
        bad.insert("Gludio".to_string(), f64::NAN);
        bad.insert("Aden".to_string(), -10.0);
        assert_eq!(seat_town(GradeGroup::CPlus, 0.7, &bad, &towns), "Giran");

        // Equal arrivals across Giran (50) and Aden (50):
        // C+ hub_share = 0.5, Giran share = 0.25 => Giran covers [0, 0.75), Aden covers [0.75, 1.0)
        let mut arrivals = HashMap::new();
        arrivals.insert("Giran".to_string(), 50.0);
        arrivals.insert("Aden".to_string(), 50.0);
        assert_eq!(seat_town(GradeGroup::CPlus, 0.0, &arrivals, &towns), "Giran");
        assert_eq!(seat_town(GradeGroup::CPlus, 0.74, &arrivals, &towns), "Giran");
        assert_eq!(seat_town(GradeGroup::CPlus, 0.76, &arrivals, &towns), "Aden");
        assert_eq!(seat_town(GradeGroup::CPlus, f64::NAN, &arrivals, &towns), "Giran");

        // store_town_select returns None for station trader
        let mut shot_recipes = HashMap::new();
        shot_recipes.insert(1464, 3.0);
        assert_eq!(
            store_town_select(
                true,
                Some(SupplierRole::Trader),
                50.0,
                5.0,
                100.0,
                &shot_recipes,
                &empty,
                &arrivals,
                &towns
            ),
            None
        );
        let picked = store_town_select(
            false,
            Some(SupplierRole::Crafter),
            50.0,
            5.0,
            100.0,
            &shot_recipes,
            &empty,
            &arrivals,
            &towns,
        );
        assert!(picked.as_deref() == Some("Giran") || picked.as_deref() == Some("Aden"));
    }

    // ------------------------------------------------------------------------
    // Section 2: MerchantCatalogEngine (FixedShotOffers + StaticMerchantPricing)
    // ------------------------------------------------------------------------

    #[test]
    fn test_fixed_offers_filtering_markup_and_lowest_price() {
        let mut engine = sample_engine();
        assert_eq!(engine.version(), 1);

        // No buyer => all reserve rows returned (3 crafter + 1 trader + 1 scroll = 5)
        assert_eq!(engine.all_offers(None, false).len(), 5);

        // Crafter without consignment sees 0 consignment rows; with consignment sees 3 crafter rows
        let crafter = BuyerContext {
            raw_class_id: Some(57),
            role_class_id: Some(57),
            is_station_trader: false,
        };
        assert_eq!(engine.offers(135, Some(crafter), false, None).len(), 0);
        let crafter_135 = engine.offers(135, Some(crafter), true, None);
        assert_eq!(crafter_135.len(), 1);
        assert_eq!(crafter_135[0].price, 6_000_000.0);

        // Station trader sees only buyer_role == "trader" row on 135
        let trader = BuyerContext {
            raw_class_id: Some(5),
            role_class_id: Some(5),
            is_station_trader: true,
        };
        let trader_135 = engine.offers(135, Some(trader), true, None);
        assert_eq!(trader_135.len(), 1);
        assert_eq!(trader_135[0].buyer_role.as_deref(), Some("trader"));

        // Spoiler scroll boardMarkup with and without log_median
        let spoiler = BuyerContext {
            raw_class_id: Some(55),
            role_class_id: Some(55),
            is_station_trader: false,
        };
        // No median -> configured price 1.0 * 5_000_000 = 5_000_000
        assert_eq!(
            engine.offers(959, Some(spoiler), false, None)[0].price,
            5_000_000.0
        );
        assert_eq!(engine.lowest_price(959, None), 5_000_000.0);

        // With log_median = ln(2_000_000) -> round(2_000_000 * 1.15) = 2_300_000
        let log_med = 2_000_000.0_f64.ln();
        assert_eq!(
            engine.offers(959, Some(spoiler), false, Some(log_med))[0].price,
            2_300_000.0
        );
        assert_eq!(engine.lowest_price(959, Some(log_med)), 2_300_000.0);

        // shotsDisabled disables FixedShotOffers
        engine.set_shots_disabled(true);
        assert_eq!(engine.version(), -1);
        assert!(engine.all_offers(None, false).is_empty());
        assert_eq!(engine.lowest_price(959, Some(log_med)), f64::INFINITY);
        assert_eq!(engine.shot_ceiling(1464), f64::INFINITY);
    }

    #[test]
    fn test_fixed_stock_replenishment_take_restore_refused() {
        let mut engine = sample_engine();
        let t0 = 10_000_000.0;

        // Item 135 has hourlyStock = 4, supplyScale = 1.0 -> starts with 4 units, max 8 units (2h)
        let r1 = engine.take(135, 3.0, t0);
        assert_eq!(
            r1,
            FixedTakeResult {
                granted: 3.0,
                refused_delta: 0.0
            }
        );

        // Ask for 3 more at t0 -> only 1 available, 2 refused
        let r2 = engine.take(135, 3.0, t0);
        assert_eq!(
            r2,
            FixedTakeResult {
                granted: 1.0,
                refused_delta: 2.0
            }
        );
        assert_eq!(engine.refused(135), 2.0);

        // Restore 2 units at t0
        engine.restore(135, 2.0, t0);
        assert_eq!(engine.stock_entry(135).unwrap().units, 2.0);

        // Advance 3 full hours -> refills capped at max(1, 4 * 2) = 8
        let r3 = engine.take(135, 10.0, t0 + 3.0 * HOUR_MS);
        assert_eq!(r3.granted, 8.0);
        assert_eq!(r3.refused_delta, 2.0);
        assert_eq!(engine.refused(135), 4.0);

        // Edge cases: NaN / negative / zero amounts
        let r4 = engine.take(135, f64::NAN, t0 + 3.0 * HOUR_MS);
        assert_eq!(r4.granted, 0.0);
        let r5 = engine.take(135, -5.0, t0 + 3.0 * HOUR_MS);
        assert_eq!(r5.granted, 0.0);

        // Item without hourlyStock -> always grants full wanted
        let r_unbounded = engine.take(99999, 12.7, t0);
        assert_eq!(r_unbounded.granted, 12.0);
        assert_eq!(r_unbounded.refused_delta, 0.0);
    }

    #[test]
    fn test_static_merchant_pricing_buy_ceiling_and_cheapest_purchase() {
        let engine = sample_engine();

        // Player store line: Stem (1864) base_price 100 * priceRate 1.5 * adena 50 = 7500
        let stem_sell = MerchantStoreLineConfig {
            self_id: 1864,
            price_rate: Some(1.5),
            ..Default::default()
        };
        assert_eq!(engine.configured_price(&stem_sell), 7500.0);

        // Stem cheapestPurchase(forBot=false): min(fixedMinimums=7500, npc=110) = 110
        assert_eq!(engine.cheapest_purchase(1864, false, None), 110.0);
        // buyCeiling(1864) = floor(110 * 0.9) = 99
        assert_eq!(engine.buy_ceiling(1864), 99.0);

        // Fixed buy line for Stem: npcBuyPrice(100)=50 * 1.5=75 * adena 50 = 3750, capped by buyCeiling(99) -> 99
        let stem_buy = MerchantStoreLineConfig {
            self_id: 1864,
            ..Default::default()
        };
        assert_eq!(engine.buy_line_price(&stem_buy), 99.0);
        assert_eq!(engine.bot_price_for(STORE_TYPE_BUY, &stem_buy), 99.0);
        assert_eq!(engine.bot_price_for(STORE_TYPE_SELL, &stem_sell), 7500.0);

        // Graded shot (1464):
        // cheapestPurchase(forBot=true) returns shotCeiling = 50
        assert_eq!(engine.cheapest_purchase(1464, true, None), 50.0);
        // buyCeiling(1464) = floor(min(Inf, npc=35, shotCeiling=50) * 0.9) = floor(35 * 0.9) = 31
        assert_eq!(engine.buy_ceiling(1464), 31.0);
        // botBuyPrice uses board ask if lower than ceiling
        assert_eq!(engine.bot_buy_price(1464, Some(40.0), None, None), 40.0);
        assert_eq!(engine.bot_buy_price(1464, Some(80.0), None, None), 50.0);

        // Reserve gear item 135: forBot=true returns askCeiling (10_000_000), NEVER consignment cost (6_000_000)
        assert_eq!(engine.cheapest_purchase(135, true, None), 10_000_000.0);
        // forBot=false returns fixedMinimum = 6_000_000
        assert_eq!(engine.cheapest_purchase(135, false, None), 6_000_000.0);
        // buyCeiling(135) = floor(6_000_000 * 0.9) = 5_400_000
        assert_eq!(engine.buy_ceiling(135), 5_400_000.0);

        // botNpcListPrice respects shots_disabled for graded shots
        assert_eq!(engine.bot_npc_list_price(1464), 35.0);
        assert_eq!(engine.bot_npc_list_price(1835), 7.0);
    }

    // ------------------------------------------------------------------------
    // Section 3: CrafterStock Tests
    // ------------------------------------------------------------------------

    #[test]
    fn test_crafter_allowance_owed_consign_patch_and_settlement() {
        assert!(is_crafter(Some(56)));
        assert!(is_crafter(Some(57)));
        assert!(!is_crafter(Some(55)));
        assert!(!is_crafter(None));

        // Allowance at x1 (supplyScale = 0.02): pace = 6 * 1 * 0.02 = 0.12, cap = max(1, 0.24) = 1.0
        let t0 = 1_000_000.0;
        let a0 = allowance(Some(SupplierRole::Crafter), 0.02, None, t0);
        assert!((a0.pieces - 0.12).abs() < 1e-12);
        let a1 = allowance(Some(SupplierRole::Crafter), 0.02, Some(a0), t0 + 10.0 * HOUR_MS);
        assert_eq!(a1.pieces, 1.0);

        // Owed counts gear pieces + all money (shots count in money only)
        let mut stock = BTreeMap::new();
        stock.insert(
            135,
            GnomeStockEntry {
                cost: 6_000_000.0,
                ceiling: 10_000_000.0,
                owed: 2.0,
            },
        );
        stock.insert(
            1464,
            GnomeStockEntry {
                cost: 30.0,
                ceiling: 50.0,
                owed: 1000.0,
            },
        );
        let summary = owed(&stock);
        assert_eq!(summary.pieces, 2.0);
        assert_eq!(summary.money, 12_030_000.0);

        // consign_patch adds units and preserves fallback ceiling
        let offer = CrafterOffer {
            self_id: 135,
            price: 6_000_000.0,
            ceiling: 0.0,
            recipe_level: 6.0,
            grade: Some(Grade::B),
            group: "Weapon.Sword".to_string(),
        };
        let patched = consign_patch(Some(2.0), &offer, 3.0);
        assert_eq!(patched.owed, 5.0);
        assert_eq!(patched.ceiling, 6_000_000.0);

        // settlement pays only sold units (owed - held), limited by adena
        let mut held = HashMap::new();
        held.insert(135, 1.0); // 1 gone on 135 -> 6_000_000
        held.insert(1464, 500.0); // 500 gone on 1464 -> 15_000
        let rows = settlement(6_006_000.0, &stock, &held);
        // Key 135 comes before 1464 in BTreeMap (numeric order):
        // pays 1 unit of 135 (6_000_000), leaving 6_000 adena -> pays 200 units of 1464 (6_000)
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].self_id, 135);
        assert_eq!(rows[0].units, 1.0);
        assert_eq!(rows[1].self_id, 1464);
        assert_eq!(rows[1].units, 200.0);
        assert_eq!(rows[1].money, 6_000.0);
    }

    #[test]
    fn test_crafter_town_offers_and_restock_caps_and_weights() {
        let engine = sample_engine();
        let crafter = BuyerContext {
            raw_class_id: Some(57),
            role_class_id: Some(57),
            is_station_trader: false,
        };
        let offers = engine.crafter_town_offers(SupplierRole::Crafter, "Giran", crafter);
        // 3 gear offers (135, 357, 72) + 2 shot offers (1464, 2511)
        assert_eq!(offers.len(), 5);
        assert!(engine
            .consign_offer(SupplierRole::Crafter, "Giran", crafter, 1464, 30.0)
            .is_some());
        assert!(engine
            .consign_offer(SupplierRole::Crafter, "Giran", crafter, 1464, 31.0)
            .is_none());

        // Station trader gets only trader rows and no shots
        let trader = BuyerContext {
            raw_class_id: Some(5),
            role_class_id: Some(5),
            is_station_trader: true,
        };
        let trader_offers = engine.crafter_town_offers(SupplierRole::Trader, "Giran", trader);
        assert_eq!(trader_offers.len(), 1);
        assert_eq!(trader_offers[0].self_id, 135);

        // Restock with demand on armor 357 (5 units) and weapon 72 (2 units), plus carry_room weight cap on shots
        let mut demand = HashMap::new();
        demand.insert(357, 5.0);
        demand.insert(72, 2.0);
        let held = HashMap::new();
        let mut parked = HashMap::new();
        parked.insert(2511, 100.0); // 2511 parked -> excluded from shot restock
        let listed = HashMap::new();
        let shown = HashSet::new();

        let actor = RestockActorInput {
            role: Some(SupplierRole::Crafter),
            level: 65.0,
            craft_level: 6.0,
            carry_room: 50_000.0,
            gnome_allowance: BTreeMap::new(),
            gnome_stock: BTreeMap::new(),
        };

        let res = engine.restock(&actor, &offers, &demand, &held, &parked, &listed, &shown, 1_000_000.0);
        // Weapons before armor: 72 (demand 2, mass 1400 -> 2800), then 357 (demand 5, mass 7500 -> 37500),
        // leaving room = 50000 - 2800 - 37500 = 9700 for shot 1464 (mass 3 -> 3233 units).
        // (135 is in same Weapon.Sword slot as wanted 72, so 135 is NOT added as a display piece!)
        assert_eq!(res.rows.len(), 3);
        assert_eq!(res.rows[0].self_id, 72);
        assert_eq!(res.rows[0].amount, 2.0);
        assert_eq!(res.rows[1].self_id, 357);
        assert_eq!(res.rows[1].amount, 5.0);
        assert_eq!(res.rows[2].self_id, 1464);
        assert_eq!(res.rows[2].amount, 3233.0);

        // Test OWED_MONEY limit: actor already owes 55_000_000, offers 135 costs 6_000_000 -> hit money limit
        let mut high_debt = BTreeMap::new();
        high_debt.insert(
            72,
            GnomeStockEntry {
                cost: 1_140_000.0,
                ceiling: 2_000_000.0,
                owed: 49.0, // 55_860_000 owed -> 4_140_000 money room (< 6_000_000 for 135)
            },
        );
        let debt_actor = RestockActorInput {
            role: Some(SupplierRole::Crafter),
            level: 65.0,
            craft_level: 6.0,
            carry_room: 100_000.0,
            gnome_allowance: BTreeMap::new(),
            gnome_stock: high_debt,
        };
        let mut demand_135 = HashMap::new();
        demand_135.insert(135, 2.0);
        let debt_res = engine.restock(
            &debt_actor,
            &offers,
            &demand_135,
            &held,
            &parked,
            &listed,
            &shown,
            1_000_000.0,
        );
        assert!(debt_res.owed_limit_pieces_hits > 0 || debt_res.owed_limit_money_hits > 0);
        assert!(!debt_res.rows.iter().any(|r| r.self_id == 135));
    }

    #[test]
    fn test_material_bids_tree_expansion_rotation_and_ceiling() {
        let engine = sample_engine();
        // Level 4 crafter can craft 72 (Stormbringer), whose tree uses 1864 (Stem) and 1895 (Metallic Fiber -> 1864, 1872).
        // 1895 itself has kind Other.Composite so it is skipped as a direct bid, while 1864 and 1872 are Other.Material!
        let mut demanded = HashSet::new();
        demanded.insert(72);
        let gnome_stock = BTreeMap::new();
        let mut inventory = HashMap::new();
        inventory.insert(1864, 50.0); // 300 - 50 = 250 wanted

        // Stem (1864) buyCeiling = 99; base bid = floor(1.2 * 50) = 60 <= 99
        // Animal Bone (1872): no fixed/npc seller -> buyCeiling = Infinity; base bid = floor(1.2 * 75) = 90
        let bids = engine.material_bids(
            Some(SupplierRole::Crafter),
            4.0,
            0.0,
            &gnome_stock,
            &demanded,
            &inventory,
        );
        assert_eq!(bids.len(), 2);
        assert_eq!(
            bids[0],
            MaterialBidLine {
                self_id: 1864,
                count: 250.0,
                price: 60.0
            }
        );
        assert_eq!(
            bids[1],
            MaterialBidLine {
                self_id: 1872,
                count: 300.0,
                price: 90.0
            }
        );

        // Rotation by character_id = 1 swaps order
        let rotated = engine.material_bids(
            Some(SupplierRole::Crafter),
            4.0,
            1.0,
            &gnome_stock,
            &demanded,
            &inventory,
        );
        assert_eq!(rotated[0].self_id, 1872);
        assert_eq!(rotated[1].self_id, 1864);

        // Non-crafter gets no material bids
        assert!(engine
            .material_bids(
                Some(SupplierRole::Spoiler),
                4.0,
                0.0,
                &gnome_stock,
                &demanded,
                &inventory
            )
            .is_empty());
    }
}
