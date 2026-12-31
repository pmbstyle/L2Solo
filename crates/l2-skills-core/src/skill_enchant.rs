#![forbid(unsafe_code)]
//! Pure Chronicle 4 (Protocol 656) skill enchanting rules.
//!
//! Covers:
//! - C4 level/route encoding (`100 + step` for Power/Time/Chance, `140 + step` for Cost).
//! - Canonical per-`(skill_id, route_id, step)` SP/EXP cost tiers and 30-step level 76/77/78
//!   success-probability table (234 enchantable skills, 440 skill routes × 30 steps = 13,200 rows).
//! - Secret Book of Giants (`6622`) consumption on initial `+0 -> +1` attempt only;
//!   continuation steps require SP/EXP only, and failure resets back to the base max level.
//! - Runtime scaling for enchanted power, duration, land rate, and MP consumption.

/// C4 Secret Book of Giants item ID consumed on initial `+0 -> +1` skill enchant.
pub const SECRET_BOOK_OF_GIANTS_ITEM_ID: u32 = 6622;
/// Minimum character level for C4 skill enchanting (with 3rd class transfer).
pub const MIN_SKILL_ENCHANT_PLAYER_LEVEL: i32 = 76;
/// Route 1 base offset (`101..=130` = Power / Time / Chance).
pub const SKILL_ENCHANT_ROUTE_POWER_BASE: i32 = 100;
/// Route 2 base offset (`141..=170` = Cost / MP reduction).
pub const SKILL_ENCHANT_ROUTE_COST_BASE: i32 = 140;
/// Maximum C4 enchant step per route.
pub const SKILL_ENCHANT_MAX_STEP: i32 = 30;
/// Route bitmask flag for Route 1 (`101..=130`).
const ROUTE_MASK_POWER: u8 = 0x01;
/// Route bitmask flag for Route 2 (`141..=170`).
const ROUTE_MASK_COST: u8 = 0x02;
/// Modal C4 cost tier index (Tier 1: base 3,060,000 EXP / 306,000 SP, 233 of 440 routes),
/// used only when a legacy caller queries costs without a `skill_id`.
const DEFAULT_COST_TIER_IDX: usize = 1;

/// Universal C4 30-step success rate table `[prob_lv76, prob_lv77, prob_lv78]` shared across
/// all 440 canonical `(skill_id, route_id)` routes.
const SKILL_ENCHANT_PROB_TABLE: [[i32; 3]; 30] = [
    [82, 92, 97], [80, 90, 95], [78, 88, 93], [40, 82, 92], [30, 80, 90],
    [20, 78, 88], [14, 40, 82], [10, 30, 80], [6, 20, 78], [2, 14, 40],
    [2, 10, 30], [2, 6, 20], [1, 2, 14], [1, 2, 10], [1, 2, 6],
    [1, 1, 2], [1, 1, 2], [1, 1, 2], [1, 1, 1], [1, 1, 1],
    [1, 1, 1], [1, 1, 1], [1, 1, 1], [0, 1, 1], [0, 1, 1],
    [0, 1, 1], [0, 0, 1], [0, 0, 1], [0, 0, 1], [0, 0, 0],
];

/// Four canonical C4 30-step EXP cost curves. For every entry, `sp_cost == exp_cost / 10`.
const SKILL_ENCHANT_EXP_TIERS: [[i64; 30]; 4] = [
    // Tier 0 (base 1_830_000 EXP / 183_000 SP) — 31 skills, 62 routes
    [
        1_830_000, 1_890_000, 1_950_000, 2_080_000, 2_140_000, 2_210_000,
        2_340_000, 2_410_000, 2_490_000, 3_040_000, 3_130_000, 3_240_000,
        3_950_000, 4_070_000, 4_210_000, 5_140_000, 5_290_000, 5_470_000,
        6_680_000, 6_880_000, 7_110_000, 8_680_000, 8_940_000, 9_240_000,
        11_280_000, 11_620_000, 12_010_000, 14_660_000, 15_110_000, 15_610_000,
    ],
    // Tier 1 (base 3_060_000 EXP / 306_000 SP) — 126 skills, 233 routes
    [
        3_060_000, 3_150_000, 3_250_000, 3_460_000, 3_570_000, 3_680_000,
        3_900_000, 4_020_000, 4_140_000, 5_070_000, 5_230_000, 5_380_000,
        6_590_000, 6_800_000, 6_990_000, 8_570_000, 8_840_000, 9_090_000,
        11_140_000, 11_490_000, 11_820_000, 14_480_000, 14_940_000, 15_370_000,
        18_820_000, 19_420_000, 19_980_000, 24_470_000, 25_250_000, 25_970_000,
    ],
    // Tier 2 (base 4_280_000 EXP / 428_000 SP) — 21 skills, 35 routes
    [
        4_280_000, 4_410_000, 4_550_000, 4_850_000, 5_000_000, 5_150_000,
        5_460_000, 5_630_000, 5_800_000, 7_100_000, 7_320_000, 7_540_000,
        9_230_000, 9_520_000, 9_800_000, 12_000_000, 12_380_000, 12_740_000,
        15_600_000, 16_090_000, 16_560_000, 20_280_000, 20_920_000, 21_530_000,
        26_360_000, 27_200_000, 27_990_000, 34_270_000, 35_360_000, 36_390_000,
    ],
    // Tier 3 (base 5_500_000 EXP / 550_000 SP) — 56 skills, 110 routes
    [
        5_500_000, 5_670_000, 5_850_000, 6_230_000, 6_430_000, 6_620_000,
        7_020_000, 7_240_000, 7_460_000, 9_130_000, 9_410_000, 9_700_000,
        11_870_000, 12_230_000, 12_610_000, 15_430_000, 15_900_000, 16_390_000,
        20_060_000, 20_670_000, 21_310_000, 26_080_000, 26_870_000, 27_700_000,
        33_900_000, 34_930_000, 36_010_000, 44_070_000, 45_410_000, 46_810_000,
    ],
];

/// Strictly sorted table of `(skill_id, cost_tier_idx, route_mask)` for all 234 canonical C4
/// enchantable skills (`route_mask`: `1` = Route 1 only, `3` = Routes 1 and 2).
const SKILL_ENCHANT_TABLE: &[(u32, u8, u8)] = &[
    (1, 3, 3), (5, 3, 3), (6, 3, 3), (7, 3, 3), (9, 3, 3), (13, 3, 1),
    (17, 3, 3), (18, 1, 3), (19, 3, 3), (24, 3, 3), (25, 2, 1), (28, 1, 3),
    (30, 3, 3), (35, 3, 3), (36, 3, 3), (42, 1, 3), (46, 3, 3), (48, 2, 3),
    (49, 3, 3), (51, 1, 1), (54, 3, 3), (58, 3, 3), (69, 3, 3), (70, 2, 3),
    (72, 1, 3), (81, 3, 3), (84, 1, 3), (86, 1, 3), (92, 1, 3), (95, 1, 3),
    (96, 1, 1), (97, 1, 3), (99, 1, 3), (101, 2, 3), (102, 1, 3), (105, 2, 3),
    (107, 1, 3), (110, 1, 3), (111, 1, 3), (112, 1, 3), (115, 1, 3), (116, 1, 3),
    (121, 1, 1), (122, 1, 3), (123, 1, 3), (127, 1, 3), (130, 1, 1), (131, 1, 1),
    (190, 3, 3), (205, 1, 3), (211, 1, 3), (223, 2, 3), (230, 1, 3), (254, 2, 3),
    (256, 1, 1), (260, 2, 3), (261, 3, 3), (262, 3, 3), (263, 3, 3), (264, 1, 3),
    (265, 1, 3), (266, 1, 3), (267, 1, 3), (268, 1, 3), (269, 1, 3), (270, 1, 3),
    (271, 1, 3), (272, 1, 3), (273, 1, 3), (274, 1, 3), (275, 1, 3), (276, 1, 3),
    (277, 1, 3), (279, 2, 3), (280, 3, 3), (281, 2, 3), (283, 2, 1), (284, 3, 3),
    (288, 1, 3), (289, 2, 3), (299, 3, 1), (301, 2, 1), (302, 1, 3), (303, 1, 1),
    (304, 1, 3), (305, 1, 3), (306, 1, 3), (307, 1, 3), (308, 1, 3), (309, 1, 3),
    (310, 1, 3), (311, 1, 3), (312, 1, 3), (313, 1, 3), (314, 3, 3), (315, 3, 3),
    (318, 1, 1), (320, 3, 3), (322, 1, 3), (1002, 1, 3), (1003, 1, 3), (1004, 1, 3),
    (1005, 1, 3), (1006, 1, 3), (1007, 1, 3), (1008, 1, 3), (1009, 1, 3), (1010, 0, 3),
    (1013, 3, 3), (1020, 3, 3), (1028, 3, 3), (1032, 0, 3), (1033, 0, 3), (1035, 0, 3),
    (1036, 0, 3), (1040, 0, 3), (1042, 1, 3), (1043, 0, 3), (1044, 0, 3), (1045, 0, 3),
    (1048, 0, 3), (1059, 0, 3), (1062, 0, 3), (1064, 1, 3), (1068, 0, 3), (1069, 1, 3),
    (1071, 1, 3), (1072, 1, 3), (1073, 0, 3), (1074, 1, 3), (1077, 0, 3), (1078, 0, 3),
    (1083, 1, 3), (1085, 0, 3), (1086, 0, 3), (1087, 0, 3), (1096, 1, 3), (1097, 1, 3),
    (1099, 1, 3), (1104, 1, 3), (1111, 1, 1), (1126, 3, 3), (1127, 3, 3), (1128, 1, 1),
    (1129, 1, 1), (1139, 1, 3), (1140, 1, 3), (1141, 1, 3), (1144, 1, 3), (1145, 1, 3),
    (1146, 1, 3), (1148, 3, 3), (1151, 3, 3), (1154, 1, 1), (1155, 3, 3), (1159, 3, 3),
    (1160, 1, 3), (1164, 1, 3), (1170, 1, 3), (1171, 3, 3), (1174, 3, 3), (1176, 3, 3),
    (1182, 0, 3), (1189, 0, 3), (1191, 0, 3), (1201, 1, 3), (1204, 0, 3), (1206, 1, 3),
    (1208, 1, 3), (1217, 3, 3), (1218, 3, 3), (1219, 3, 3), (1222, 1, 3), (1223, 1, 3),
    (1224, 1, 3), (1225, 1, 1), (1226, 1, 1), (1227, 1, 1), (1228, 1, 1), (1229, 3, 3),
    (1230, 3, 3), (1231, 3, 3), (1232, 1, 3), (1234, 2, 3), (1235, 3, 3), (1236, 2, 3),
    (1237, 2, 3), (1238, 1, 3), (1239, 3, 3), (1240, 0, 3), (1242, 0, 3), (1243, 0, 3),
    (1245, 2, 3), (1246, 1, 3), (1247, 1, 3), (1248, 1, 3), (1249, 1, 3), (1250, 1, 3),
    (1251, 1, 3), (1252, 1, 3), (1253, 1, 3), (1256, 3, 3), (1257, 0, 3), (1259, 0, 3),
    (1260, 1, 3), (1261, 1, 3), (1263, 1, 3), (1265, 3, 3), (1267, 3, 3), (1268, 0, 3),
    (1269, 1, 3), (1275, 3, 3), (1276, 1, 1), (1277, 1, 1), (1278, 1, 1), (1282, 1, 3),
    (1284, 1, 3), (1295, 3, 3), (1296, 3, 3), (1298, 1, 3), (1299, 1, 3), (1303, 0, 3),
    (1304, 0, 3), (1305, 3, 3), (1306, 3, 3), (1307, 1, 3), (1308, 1, 3), (1309, 1, 3),
    (1310, 1, 3), (1311, 1, 3), (1331, 2, 1), (1332, 2, 1), (1333, 2, 1), (1334, 2, 1),
];

/// C4 skill enchant route (`+Power/+Time/+Chance` vs `+Cost`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillEnchantRoute {
    Power,
    Cost,
}

impl SkillEnchantRoute {
    #[inline]
    pub const fn level_base(self) -> i32 {
        match self {
            Self::Power => SKILL_ENCHANT_ROUTE_POWER_BASE,
            Self::Cost => SKILL_ENCHANT_ROUTE_COST_BASE,
        }
    }

    #[inline]
    pub const fn route_id(self) -> i32 {
        match self {
            Self::Power => 1,
            Self::Cost => 2,
        }
    }

    #[inline]
    pub const fn from_route_id(route_id: i32) -> Option<Self> {
        match route_id {
            1 => Some(Self::Power),
            2 => Some(Self::Cost),
            _ => None,
        }
    }

    #[inline]
    const fn route_mask(self) -> u8 {
        match self {
            Self::Power => ROUTE_MASK_POWER,
            Self::Cost => ROUTE_MASK_COST,
        }
    }

    #[inline]
    pub const fn wire_level(self, step: i32) -> i32 {
        self.level_base() + step
    }
}

/// Canonical C4 cost and probability row for one `(skill_id, route, step)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkillEnchantCostEntry {
    pub exp_cost: i64,
    pub sp_cost: i32,
    pub prob_76: i32,
    pub prob_77: i32,
    pub prob_78: i32,
    pub requires_book: bool,
}

impl SkillEnchantCostEntry {
    #[inline]
    pub const fn prob_for_level(self, player_level: i32) -> i32 {
        if player_level <= MIN_SKILL_ENCHANT_PLAYER_LEVEL {
            self.prob_76
        } else if player_level == 77 {
            self.prob_77
        } else {
            self.prob_78
        }
    }
}

/// Complete C4 metadata for one next skill-enchant step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkillEnchantStepInfo {
    pub skill_id: u32,
    pub target_level: i32,
    pub base_max_level: i32,
    pub route: SkillEnchantRoute,
    pub step: i32,
    pub sp_cost: i32,
    pub exp_cost: i64,
    pub success_rate_pct: i32,
    pub requires_book: bool,
}

/// Live runtime scaling multipliers/bonuses for an enchanted skill level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkillEnchantScaling {
    pub power_mul: f64,
    pub mp_cost_mul: f64,
    pub duration_mul: f64,
    pub land_rate_add_pct: f64,
}

impl Default for SkillEnchantScaling {
    fn default() -> Self {
        Self {
            power_mul: 1.0,
            mp_cost_mul: 1.0,
            duration_mul: 1.0,
            land_rate_add_pct: 0.0,
        }
    }
}

/// Decodes a wire skill level into `(route, step)` when it lies in a C4 enchant range.
#[inline]
pub fn decode_enchant_level(skill_level: i32) -> Option<(SkillEnchantRoute, i32)> {
    if skill_level > SKILL_ENCHANT_ROUTE_POWER_BASE
        && skill_level <= SKILL_ENCHANT_ROUTE_POWER_BASE + SKILL_ENCHANT_MAX_STEP
    {
        return Some((
            SkillEnchantRoute::Power,
            skill_level - SKILL_ENCHANT_ROUTE_POWER_BASE,
        ));
    }
    if skill_level > SKILL_ENCHANT_ROUTE_COST_BASE
        && skill_level <= SKILL_ENCHANT_ROUTE_COST_BASE + SKILL_ENCHANT_MAX_STEP
    {
        return Some((
            SkillEnchantRoute::Cost,
            skill_level - SKILL_ENCHANT_ROUTE_COST_BASE,
        ));
    }
    None
}

/// Returns `true` when `skill_level` is an enchanted C4 level (`101..=130` or `141..=170`).
#[inline]
pub fn is_enchanted_skill_level(skill_level: i32) -> bool {
    decode_enchant_level(skill_level).is_some()
}

/// Maps any skill level (base or enchanted) back to its unenchanted base level.
#[inline]
pub fn enchant_base_level(skill_level: i32, base_max_level: i32) -> i32 {
    if is_enchanted_skill_level(skill_level) {
        base_max_level
    } else {
        skill_level
    }
}

/// Canonical C4 learn-tier level for a 1-based enchant step (`1..=3` -> 76, `4..=6` -> 77, ...).
#[inline]
pub fn enchant_step_learn_level(step: i32) -> i32 {
    let clamped = step.clamp(1, SKILL_ENCHANT_MAX_STEP);
    MIN_SKILL_ENCHANT_PLAYER_LEVEL + (clamped - 1) / 3
}

/// Returns `true` when `(skill_id, route)` exists in the canonical C4 skill-enchant catalog.
#[inline]
pub fn supports_enchant_route(skill_id: u32, route: SkillEnchantRoute) -> bool {
    SKILL_ENCHANT_TABLE
        .binary_search_by_key(&skill_id, |&(id, _, _)| id)
        .ok()
        .is_some_and(|idx| (SKILL_ENCHANT_TABLE[idx].2 & route.route_mask()) != 0)
}

/// Returns the canonical C4 cost and probability row for `(skill_id, route, step)`.
#[inline]
pub fn skill_enchant_cost_entry(
    skill_id: u32,
    route: SkillEnchantRoute,
    step: i32,
) -> Option<SkillEnchantCostEntry> {
    if !(1..=SKILL_ENCHANT_MAX_STEP).contains(&step) {
        return None;
    }
    let idx = SKILL_ENCHANT_TABLE
        .binary_search_by_key(&skill_id, |&(id, _, _)| id)
        .ok()?;
    let (_, tier_idx, route_mask) = SKILL_ENCHANT_TABLE[idx];
    if (route_mask & route.route_mask()) == 0 {
        return None;
    }
    let step_idx = usize::try_from(step - 1).ok()?;
    let exp_cost = SKILL_ENCHANT_EXP_TIERS[usize::from(tier_idx)][step_idx];
    let sp_cost = i32::try_from(exp_cost / 10).ok()?;
    let [prob_76, prob_77, prob_78] = SKILL_ENCHANT_PROB_TABLE[step_idx];
    Some(SkillEnchantCostEntry {
        exp_cost,
        sp_cost,
        prob_76,
        prob_77,
        prob_78,
        requires_book: step == 1,
    })
}

/// Returns the canonical C4 EXP cost for `(skill_id, route, step)`.
#[inline]
pub fn skill_enchant_exp_cost_for(
    skill_id: u32,
    route: SkillEnchantRoute,
    step: i32,
) -> Option<i64> {
    skill_enchant_cost_entry(skill_id, route, step).map(|e| e.exp_cost)
}

/// Returns the canonical C4 SP cost for `(skill_id, route, step)`.
#[inline]
pub fn skill_enchant_sp_cost_for(
    skill_id: u32,
    route: SkillEnchantRoute,
    step: i32,
) -> Option<i32> {
    skill_enchant_cost_entry(skill_id, route, step).map(|e| e.sp_cost)
}

/// Canonical C4 skill-enchant success rate percentage (`0..=97`) for `(step, player_level)`.
/// Identical across all 440 canonical `(skill_id, route_id)` routes.
#[inline]
pub fn skill_enchant_success_rate_pct(step: i32, player_level: i32) -> i32 {
    let step_idx = usize::try_from(step.clamp(1, SKILL_ENCHANT_MAX_STEP) - 1).unwrap_or(0);
    let [prob_76, prob_77, prob_78] = SKILL_ENCHANT_PROB_TABLE[step_idx];
    if player_level <= MIN_SKILL_ENCHANT_PLAYER_LEVEL {
        prob_76
    } else if player_level == 77 {
        prob_77
    } else {
        prob_78
    }
}

/// Canonical C4 SP cost for the modal cost tier (Tier 1: 306,000..2,597,000 SP).
/// Prefer [`skill_enchant_sp_cost_for`] whenever `skill_id` and `route` are known.
#[inline]
pub fn skill_enchant_sp_cost(step: i32) -> i32 {
    i32::try_from(skill_enchant_exp_cost(step) / 10).unwrap_or(0)
}

/// Canonical C4 EXP cost for the modal cost tier (Tier 1: 3,060,000..25,970,000 EXP).
/// Prefer [`skill_enchant_exp_cost_for`] whenever `skill_id` and `route` are known.
#[inline]
pub fn skill_enchant_exp_cost(step: i32) -> i64 {
    let step_idx = usize::try_from(step.clamp(1, SKILL_ENCHANT_MAX_STEP) - 1).unwrap_or(0);
    SKILL_ENCHANT_EXP_TIERS[DEFAULT_COST_TIER_IDX][step_idx]
}

/// Returns live runtime scaling for `skill_level` (identity for unenchanted levels).
#[inline]
pub fn enchant_scaling(skill_level: i32) -> SkillEnchantScaling {
    let Some((route, step)) = decode_enchant_level(skill_level) else {
        return SkillEnchantScaling::default();
    };
    let s = f64::from(step);
    match route {
        SkillEnchantRoute::Power => SkillEnchantScaling {
            power_mul: 1.0 + 0.02 * s,
            mp_cost_mul: 1.0,
            duration_mul: 1.0 + 0.10 * s,
            land_rate_add_pct: 2.0 * s,
        },
        SkillEnchantRoute::Cost => SkillEnchantScaling {
            power_mul: 1.0,
            mp_cost_mul: (1.0 - 0.02 * s).max(0.40),
            duration_mul: 1.0,
            land_rate_add_pct: 0.0,
        },
    }
}

/// Validates and builds the exact step metadata for a requested `(skill_id, target_level)`
/// given the character's `current_level`, the skill's `base_max_level`, `player_level`,
/// and whether the skill spends MP (gating the Cost route).
pub fn resolve_enchant_step(
    skill_id: u32,
    current_level: i32,
    target_level: i32,
    base_max_level: i32,
    player_level: i32,
    has_mp_cost: bool,
) -> Option<SkillEnchantStepInfo> {
    if player_level < MIN_SKILL_ENCHANT_PLAYER_LEVEL || base_max_level <= 0 {
        return None;
    }
    let (route, target_step) = decode_enchant_level(target_level)?;
    if route == SkillEnchantRoute::Cost && !has_mp_cost {
        return None;
    }
    let requires_book = if current_level == base_max_level {
        if target_step != 1 {
            return None;
        }
        true
    } else if let Some((cur_route, cur_step)) = decode_enchant_level(current_level) {
        if cur_route != route || target_step != cur_step + 1 {
            return None;
        }
        false
    } else {
        return None;
    };
    let entry = skill_enchant_cost_entry(skill_id, route, target_step)?;
    Some(SkillEnchantStepInfo {
        skill_id,
        target_level,
        base_max_level,
        route,
        step: target_step,
        sp_cost: entry.sp_cost,
        exp_cost: entry.exp_cost,
        success_rate_pct: entry.prob_for_level(player_level),
        requires_book,
    })
}

/// Enumerates all legal next enchant steps for one learned skill.
pub fn next_enchant_options(
    skill_id: u32,
    current_level: i32,
    base_max_level: i32,
    player_level: i32,
    has_mp_cost: bool,
) -> Vec<SkillEnchantStepInfo> {
    let mut out = Vec::with_capacity(2);
    if player_level < MIN_SKILL_ENCHANT_PLAYER_LEVEL || base_max_level <= 0 {
        return out;
    }
    if current_level == base_max_level {
        if let Some(p) = resolve_enchant_step(
            skill_id,
            current_level,
            SkillEnchantRoute::Power.wire_level(1),
            base_max_level,
            player_level,
            has_mp_cost,
        ) {
            out.push(p);
        }
        if has_mp_cost
            && let Some(c) = resolve_enchant_step(
                skill_id,
                current_level,
                SkillEnchantRoute::Cost.wire_level(1),
                base_max_level,
                player_level,
                has_mp_cost,
            )
        {
            out.push(c);
        }
    } else if let Some((route, cur_step)) = decode_enchant_level(current_level)
        && cur_step < SKILL_ENCHANT_MAX_STEP
        && let Some(next) = resolve_enchant_step(
            skill_id,
            current_level,
            route.wire_level(cur_step + 1),
            base_max_level,
            player_level,
            has_mp_cost,
        )
    {
        out.push(next);
    }
    out
}

/// Evaluates whether a skill-enchant attempt succeeds (`roll_0_1` in `[0, 1)`).
#[inline]
pub fn roll_skill_enchant(success_rate_pct: i32, roll_0_1: f64) -> bool {
    if success_rate_pct <= 0 || !roll_0_1.is_finite() || roll_0_1 < 0.0 {
        return false;
    }
    if success_rate_pct >= 100 {
        return true;
    }
    roll_0_1 * 100.0 < f64::from(success_rate_pct)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_encoding_progression_and_book_rules() {
        assert_eq!(decode_enchant_level(28), None);
        assert_eq!(decode_enchant_level(101), Some((SkillEnchantRoute::Power, 1)));
        assert_eq!(decode_enchant_level(130), Some((SkillEnchantRoute::Power, 30)));
        assert_eq!(decode_enchant_level(131), None);
        assert_eq!(decode_enchant_level(141), Some((SkillEnchantRoute::Cost, 1)));
        assert_eq!(decode_enchant_level(170), Some((SkillEnchantRoute::Cost, 30)));
        assert_eq!(decode_enchant_level(171), None);
        assert_eq!(enchant_base_level(101, 28), 28);
        assert_eq!(enchant_base_level(14, 28), 14);

        // Below 76 or below base max level offers no options.
        assert!(next_enchant_options(1230, 28, 28, 75, true).is_empty());
        assert!(next_enchant_options(1230, 27, 28, 76, true).is_empty());

        // At base max level: both Power (101) and Cost (141) require Secret Book of Giants.
        // Prominence (1230) is in Tier 3 (base 5,500,000 EXP / 550,000 SP).
        let opts = next_enchant_options(1230, 28, 28, 76, true);
        assert_eq!(opts.len(), 2);
        assert_eq!(opts[0].target_level, 101);
        assert!(opts[0].requires_book);
        assert_eq!(opts[0].sp_cost, 550_000);
        assert_eq!(opts[0].exp_cost, 5_500_000);
        assert_eq!(opts[0].success_rate_pct, 82);
        assert_eq!(opts[1].target_level, 141);
        assert!(opts[1].requires_book);
        assert_eq!(opts[1].sp_cost, 550_000);
        assert_eq!(opts[1].exp_cost, 5_500_000);

        // At +1 Power (101): only 102 is legal, no book required, no route switch to 142.
        let cont = next_enchant_options(1230, 101, 28, 77, true);
        assert_eq!(cont.len(), 1);
        assert_eq!(cont[0].target_level, 102);
        assert!(!cont[0].requires_book);
        assert_eq!(cont[0].sp_cost, 567_000);
        assert_eq!(cont[0].exp_cost, 5_670_000);
        assert_eq!(cont[0].success_rate_pct, 90);
        assert!(resolve_enchant_step(1230, 101, 142, 28, 77, true).is_none());
        assert!(resolve_enchant_step(1230, 101, 103, 28, 77, true).is_none());

        // Route-1-only skill (1111 Summon Kat the Cat, Tier 1) rejects route 2 even when has_mp_cost=true.
        let kat_opts = next_enchant_options(1111, 8, 8, 77, true);
        assert_eq!(kat_opts.len(), 1);
        assert_eq!(kat_opts[0].target_level, 101);
        assert_eq!(kat_opts[0].sp_cost, 306_000);
        assert_eq!(kat_opts[0].exp_cost, 3_060_000);
        assert!(resolve_enchant_step(1111, 8, 141, 8, 77, true).is_none());
        assert!(next_enchant_options(99_999, 10, 10, 78, true).is_empty());

        // Scaling & rates including step 24/27/30 zero-prob boundaries.
        assert_eq!(skill_enchant_success_rate_pct(1, 78), 97);
        assert_eq!(skill_enchant_success_rate_pct(4, 76), 40);
        assert_eq!(skill_enchant_success_rate_pct(23, 76), 1);
        assert_eq!(skill_enchant_success_rate_pct(24, 76), 0);
        assert_eq!(skill_enchant_success_rate_pct(24, 77), 1);
        assert_eq!(skill_enchant_success_rate_pct(26, 77), 1);
        assert_eq!(skill_enchant_success_rate_pct(27, 77), 0);
        assert_eq!(skill_enchant_success_rate_pct(27, 78), 1);
        assert_eq!(skill_enchant_success_rate_pct(29, 78), 1);
        assert_eq!(skill_enchant_success_rate_pct(30, 78), 0);
        let ps = enchant_scaling(105);
        assert!((ps.power_mul - 1.10).abs() < 1e-12);
        assert!((ps.duration_mul - 1.50).abs() < 1e-12);
        assert!((ps.land_rate_add_pct - 10.0).abs() < 1e-12);
        let cs = enchant_scaling(145);
        assert!((cs.mp_cost_mul - 0.90).abs() < 1e-12);
        assert!((cs.power_mul - 1.0).abs() < 1e-12);

        // Roll boundaries.
        assert!(roll_skill_enchant(82, 0.8199));
        assert!(!roll_skill_enchant(82, 0.82));
        assert!(!roll_skill_enchant(0, 0.0));
        assert!(roll_skill_enchant(100, 0.9999));
    }

    #[test]
    fn canonical_table_invariants_and_all_four_cost_tiers() {
        assert_eq!(SKILL_ENCHANT_TABLE.len(), 234);
        let mut prev_id = 0u32;
        let mut tier_skills = [0usize; 4];
        let mut tier_routes = [0usize; 4];
        let mut total_rows = 0usize;

        for (i, &(sid, tier_idx, mask)) in SKILL_ENCHANT_TABLE.iter().enumerate() {
            if i > 0 {
                assert!(sid > prev_id, "table must be strictly sorted at {sid}");
            }
            prev_id = sid;
            assert!(usize::from(tier_idx) < 4);
            assert!(matches!(mask, ROUTE_MASK_POWER | 3));
            tier_skills[usize::from(tier_idx)] += 1;

            for route in [SkillEnchantRoute::Power, SkillEnchantRoute::Cost] {
                let expected = (mask & route.route_mask()) != 0;
                assert_eq!(supports_enchant_route(sid, route), expected);
                if !expected {
                    assert!(skill_enchant_cost_entry(sid, route, 1).is_none());
                    continue;
                }
                tier_routes[usize::from(tier_idx)] += 1;
                let mut prev_exp = 0i64;
                for step in 1..=SKILL_ENCHANT_MAX_STEP {
                    let e = skill_enchant_cost_entry(sid, route, step).expect("entry");
                    assert_eq!(e.exp_cost % 10, 0);
                    assert_eq!(i64::from(e.sp_cost), e.exp_cost / 10);
                    assert!(e.exp_cost > prev_exp);
                    prev_exp = e.exp_cost;
                    assert_eq!(e.requires_book, step == 1);
                    assert_eq!(e.prob_for_level(75), e.prob_76);
                    assert_eq!(e.prob_for_level(76), e.prob_76);
                    assert_eq!(e.prob_for_level(77), e.prob_77);
                    assert_eq!(e.prob_for_level(78), e.prob_78);
                    assert_eq!(e.prob_for_level(80), e.prob_78);
                    total_rows += 1;
                }
                assert!(skill_enchant_cost_entry(sid, route, 0).is_none());
                assert!(skill_enchant_cost_entry(sid, route, 31).is_none());
            }
        }
        assert_eq!(tier_skills, [31, 126, 21, 56]);
        assert_eq!(tier_routes, [62, 233, 35, 110]);
        assert_eq!(total_rows, 13_200);

        // Spot-check all 4 tiers + default Tier 1 fallback.
        assert_eq!(skill_enchant_exp_cost_for(1040, SkillEnchantRoute::Power, 1), Some(1_830_000));
        assert_eq!(skill_enchant_sp_cost_for(1040, SkillEnchantRoute::Cost, 30), Some(1_561_000));
        assert_eq!(skill_enchant_exp_cost_for(28, SkillEnchantRoute::Power, 1), Some(3_060_000));
        assert_eq!(skill_enchant_sp_cost_for(28, SkillEnchantRoute::Power, 1), Some(306_000));
        assert_eq!(skill_enchant_exp_cost_for(1234, SkillEnchantRoute::Power, 1), Some(4_280_000));
        assert_eq!(skill_enchant_sp_cost_for(1234, SkillEnchantRoute::Cost, 30), Some(3_639_000));
        assert_eq!(skill_enchant_exp_cost_for(1230, SkillEnchantRoute::Power, 1), Some(5_500_000));
        assert_eq!(skill_enchant_sp_cost_for(1230, SkillEnchantRoute::Cost, 30), Some(4_681_000));
        assert_eq!(skill_enchant_exp_cost(1), 3_060_000);
        assert_eq!(skill_enchant_sp_cost(1), 306_000);
        assert_eq!(skill_enchant_exp_cost(30), 25_970_000);
        assert_eq!(skill_enchant_sp_cost(30), 2_597_000);
        assert_eq!(SkillEnchantRoute::from_route_id(1), Some(SkillEnchantRoute::Power));
        assert_eq!(SkillEnchantRoute::from_route_id(2), Some(SkillEnchantRoute::Cost));
        assert_eq!(SkillEnchantRoute::from_route_id(3), None);
    }
}
