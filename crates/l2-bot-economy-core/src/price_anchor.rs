//! Pure-safe Rust bot-side price anchor, hunt-band aggregation, and equipment
//! kit Pareto optimization kernels matching `PriceAnchor.js` bit-for-bit.

use std::collections::{BTreeMap, HashMap};

/// Fraction of hourly hunt income allocated to shots in `shotAnchor`.
pub const SHOT_SHARE: f64 = 0.10;
/// Hours of prior-grade hunting income used to price a full kit in `anchor`.
pub const KIT_HOURS: f64 = 2.0;
/// Supplier consignment cost rate (`SupplierRoles.COST_RATE`).
pub const COST_RATE: f64 = 0.6;

/// Chronicle 4 crystal item IDs by grade.
pub const CRYSTAL_ID_D: i64 = 1458;
pub const CRYSTAL_ID_C: i64 = 1459;
pub const CRYSTAL_ID_B: i64 = 1460;
pub const CRYSTAL_ID_A: i64 = 1461;
pub const CRYSTAL_ID_S: i64 = 1462;

/// Paperdoll slots worn in pairs (left/right earrings and rings).
pub const PAIRED_SLOTS: [u32; 4] = [1, 2, 4, 5];
/// Paperdoll slots for main body armor (chest, legs, full-body).
pub const BODY_SLOTS: [u32; 3] = [10, 11, 15];
/// Paperdoll slots for secondary wear armor (head, gloves, feet).
pub const WEAR_SLOTS: [u32; 3] = [6, 9, 12];
/// Paperdoll slots for jewels (earrings, necklace, rings).
pub const JEWEL_SLOTS: [u32; 5] = [1, 2, 3, 4, 5];

const CASTER_WEAPON_PHRASES: [&str; 12] = [
    "branch of the mother tree",
    "heavy doom hammer",
    "heavy doom axe",
    "pa'agrian hammer",
    "pa'agrian axe",
    "arcana mace",
    "spellbook",
    "voodoo",
    "scroll",
    "staff",
    "wand",
    "rod",
];

/// Equipment / hunt grade ordered by wear progression.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Grade {
    None,
    D,
    C,
    B,
    A,
    S,
}

impl Grade {
    /// All grades in wear order from `none` to `s`.
    pub const ALL: [Grade; 6] = [
        Grade::None,
        Grade::D,
        Grade::C,
        Grade::B,
        Grade::A,
        Grade::S,
    ];

    /// Grades whose gear has a bot-side price anchor (`c`, `b`, `a`, `s`).
    pub const PAID: [Grade; 4] = [Grade::C, Grade::B, Grade::A, Grade::S];

    /// Parses an exact grade token case-insensitively without trimming whitespace
    /// (matching `String(rank).toLowerCase()` checks in `anchor` and `kitPrice`).
    #[inline]
    pub fn from_rank_str(rank: &str) -> Option<Grade> {
        if rank.eq_ignore_ascii_case("none") {
            Some(Grade::None)
        } else if rank.eq_ignore_ascii_case("d") {
            Some(Grade::D)
        } else if rank.eq_ignore_ascii_case("c") {
            Some(Grade::C)
        } else if rank.eq_ignore_ascii_case("b") {
            Some(Grade::B)
        } else if rank.eq_ignore_ascii_case("a") {
            Some(Grade::A)
        } else if rank.eq_ignore_ascii_case("s") {
            Some(Grade::S)
        } else {
            None
        }
    }

    /// Parses an item's `etc.rank` for wearable-pool filtering, defaulting an empty
    /// string to `Grade::None` (`String(item?.etc?.rank || 'none').toLowerCase()`).
    #[inline]
    pub fn from_wearable_rank(rank: &str) -> Option<Grade> {
        if rank.is_empty() {
            Some(Grade::None)
        } else {
            Self::from_rank_str(rank)
        }
    }

    /// Parses a trimmed grade token case-insensitively (`grossCrystalValue`).
    #[inline]
    pub fn from_rank_trimmed(rank: &str) -> Option<Grade> {
        Self::from_rank_str(rank.trim())
    }

    /// Canonical lowercase grade name.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Grade::None => "none",
            Grade::D => "d",
            Grade::C => "c",
            Grade::B => "b",
            Grade::A => "a",
            Grade::S => "s",
        }
    }

    /// First character level able to wear this grade (`GearGradeRule.levelForGrade`).
    #[inline]
    pub const fn wear_level(self) -> usize {
        match self {
            Grade::None => 1,
            Grade::D => 20,
            Grade::C => 40,
            Grade::B => 52,
            Grade::A => 61,
            Grade::S => 76,
        }
    }

    /// Prior grade whose hunting band pays for this grade's kit.
    #[inline]
    pub const fn paid_by(self) -> Option<Grade> {
        match self {
            Grade::C => Some(Grade::D),
            Grade::B => Some(Grade::C),
            Grade::A => Some(Grade::B),
            Grade::S => Some(Grade::A),
            Grade::None | Grade::D => None,
        }
    }

    /// Next grade in wear order, or `None` for `Grade::S`.
    #[inline]
    pub const fn next_grade(self) -> Option<Grade> {
        match self {
            Grade::None => Some(Grade::D),
            Grade::D => Some(Grade::C),
            Grade::C => Some(Grade::B),
            Grade::B => Some(Grade::A),
            Grade::A => Some(Grade::S),
            Grade::S => None,
        }
    }

    /// Crystal item ID for `D`..`S` grades (`None` for `Grade::None`).
    #[inline]
    pub const fn crystal_id(self) -> Option<i64> {
        match self {
            Grade::None => None,
            Grade::D => Some(CRYSTAL_ID_D),
            Grade::C => Some(CRYSTAL_ID_C),
            Grade::B => Some(CRYSTAL_ID_B),
            Grade::A => Some(CRYSTAL_ID_A),
            Grade::S => Some(CRYSTAL_ID_S),
        }
    }
}

/// Aggregated hunting metrics for one grade's level band.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HuntBand {
    pub hours: f64,
    pub income: f64,
    pub shot_cost: f64,
}

/// Aggregated hunting metrics for all six C4 grades.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HuntBands {
    pub none: HuntBand,
    pub d: HuntBand,
    pub c: HuntBand,
    pub b: HuntBand,
    pub a: HuntBand,
    pub s: HuntBand,
}

impl HuntBands {
    #[inline]
    pub const fn get(&self, grade: Grade) -> HuntBand {
        match grade {
            Grade::None => self.none,
            Grade::D => self.d,
            Grade::C => self.c,
            Grade::B => self.b,
            Grade::A => self.a,
            Grade::S => self.s,
        }
    }

    #[inline]
    pub fn set(&mut self, grade: Grade, band: HuntBand) {
        match grade {
            Grade::None => self.none = band,
            Grade::D => self.d = band,
            Grade::C => self.c = band,
            Grade::B => self.b = band,
            Grade::A => self.a = band,
            Grade::S => self.s = band,
        }
    }
}

/// One role's best hunting spot sample at a level (`SpotValueTable.best`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HuntRoleSample {
    pub exp: f64,
    pub adena: f64,
    pub loot: f64,
    pub shots: f64,
    pub shot_datapack_price: f64,
}

/// All role samples for a single character level.
#[derive(Debug, Clone, PartialEq)]
pub struct HuntLevelSamples {
    pub level: usize,
    pub samples: Vec<HuntRoleSample>,
}

/// Flattened wearable item record serialized from `DataCache.items` + `ItemAcquisitionCatalog`.
#[derive(Debug, Clone, PartialEq)]
pub struct KitItemInput {
    pub self_id: i64,
    pub name: String,
    pub kind: String,
    pub slot: u32,
    pub rank: String,
    pub price: f64,
    pub p_atk: Option<f64>,
    pub m_atk: Option<f64>,
    pub p_def: Option<f64>,
    pub m_def: Option<f64>,
    pub atk_spd: Option<f64>,
    pub crit: Option<f64>,
    pub shield_rate: Option<f64>,
    pub has_source: bool,
}

/// Armor set definition with its pre-resolved `pDefMul` / `pDefAdd` set-skill bonuses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArmorSetInput {
    pub chest: i64,
    pub legs: i64,
    pub head: i64,
    pub gloves: i64,
    pub feet: i64,
    pub shield: i64,
    pub p_def_mul: Option<f64>,
    pub p_def_add: Option<f64>,
    pub shield_p_def_mul: Option<f64>,
    pub shield_p_def_add: Option<f64>,
}

/// Equipment compatibility profile for one class line from `SpotValueTable.roles()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassLineSpec {
    pub is_caster: bool,
    pub uses_shield: bool,
    pub armor_kind: String,
    pub weapon_kinds: Vec<String>,
    pub two_handed_weapon_kinds: Vec<String>,
    pub starter_weapon_kinds: Vec<String>,
}

/// Computed median kit datapack prices across all paid grades.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct KitPrices {
    pub c: f64,
    pub b: f64,
    pub a: f64,
    pub s: f64,
}

impl KitPrices {
    #[inline]
    pub const fn get(&self, grade: Grade) -> f64 {
        match grade {
            Grade::C => self.c,
            Grade::B => self.b,
            Grade::A => self.a,
            Grade::S => self.s,
            Grade::None | Grade::D => 0.0,
        }
    }

    /// Matches `kitPrice(grade)` string normalization (`c`, `b`, `a`, `s`, case-insensitive).
    #[inline]
    pub fn get_by_str(&self, grade: &str) -> f64 {
        match Grade::from_rank_str(grade) {
            Some(g) => self.get(g),
            None => 0.0,
        }
    }
}

/// Scored equipment candidate on a class line's Pareto ladder.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KitPiece {
    pub self_id: i64,
    pub slot: u32,
    pub rank: Grade,
    pub price: f64,
    pub wear_level: usize,
    pub score: f64,
    pub p_def: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum GroupKey {
    Weapon,
    Slot(u32),
}

/// Exact ECMAScript `Math.round(x)` semantics:
/// - `NaN`, `±Infinity`, `0.0`, `-0.0` are returned unchanged.
/// - `|x| >= 2^52` is already an exact integer in `f64`, returned unchanged.
/// - Halfway values (`x - floor(x) == 0.5`) round toward `+Infinity`, preserving `-0.0`
///   for `[-0.5, 0.0)`.
#[inline]
pub fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    if x.abs() >= 4_503_599_627_370_496.0 {
        return x;
    }
    let f = x.floor();
    if x - f >= 0.5 {
        let r = f + 1.0;
        if r == 0.0 && x < 0.0 {
            -0.0
        } else {
            r
        }
    } else {
        f
    }
}

/// JS-compatible `Math.max(a, b)` propagating `NaN` and preferring `+0.0` over `-0.0`.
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

/// Lower median of `values` (`sorted[(len - 1) >> 1]`), returning `0.0` when empty.
pub fn median(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[(sorted.len() - 1) >> 1]
}

/// Returns `v` if finite and `>= 0.0`, else `fallback` (`PriceAnchor.nonNegativeFinite`).
#[inline]
pub fn non_negative_finite(value: Option<f64>, fallback: f64) -> f64 {
    match value {
        Some(v) if v.is_finite() && v >= 0.0 => v,
        _ => fallback,
    }
}

/// C4 NPC liquidation price matching `C4RulesNative.npcBuyPrice`:
/// `0.0` for non-finite or `<= 0.0` prices (or `< 1.0` after `floor()`), else `max(1, floor(price) / 2)`.
#[inline]
pub fn npc_buy_price(base_price: f64) -> f64 {
    if !base_price.is_finite() || base_price <= 0.0 {
        return 0.0;
    }
    let bp = base_price.floor().min(i64::MAX as f64) as i64;
    if bp <= 0 {
        0.0
    } else {
        (bp / 2).max(1) as f64
    }
}

/// Filters out blank, `'0'`, and underscore-only placeholder datapack names (`BotGear.isNamedItem`).
#[inline]
pub fn is_named_item(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty() && trimmed != "0" && !trimmed.bytes().all(|b| b == b'_')
}

#[inline]
fn is_js_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn contains_caster_weapon_phrase(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let hay = lower.as_bytes();
    for phrase in CASTER_WEAPON_PHRASES {
        let needle = phrase.as_bytes();
        if needle.len() > hay.len() {
            continue;
        }
        let mut start = 0;
        while start + needle.len() <= hay.len() {
            if &hay[start..start + needle.len()] == needle {
                let left_ok = start == 0 || !is_js_word_byte(hay[start - 1]);
                let right_idx = start + needle.len();
                let right_ok = right_idx == hay.len() || !is_js_word_byte(hay[right_idx]);
                if left_ok && right_ok {
                    return true;
                }
            }
            start += 1;
        }
    }
    false
}

/// Classifies whether a weapon is a caster weapon (`BotWeaponCompatibility.isCasterWeapon`).
pub fn is_caster_weapon(kind: &str, name: &str, p_atk: Option<f64>, m_atk: Option<f64>) -> bool {
    if kind == "Weapon.Etc" {
        return true;
    }
    if kind != "Weapon.Sword" && kind != "Weapon.Blunt" {
        return false;
    }
    if contains_caster_weapon_phrase(name) {
        return true;
    }
    let raw_p = match p_atk {
        Some(v) if !v.is_nan() => v,
        _ => 0.0,
    };
    let raw_m = match m_atk {
        Some(v) if !v.is_nan() => v,
        _ => 0.0,
    };
    let physical = js_max(0.0, raw_p);
    let magical = js_max(0.0, raw_m);
    magical > 0.0 && (magical >= physical || (physical >= 40.0 && magical >= physical * 0.8))
}

/// Returns the grade of a graded soulshot / spiritshot / blessed spiritshot (`ProductionPolicy.SHOT_GRADE`).
#[inline]
pub const fn shot_grade(self_id: i64) -> Option<Grade> {
    match self_id {
        1463 | 2510 | 3948 => Some(Grade::D),
        1464 | 2511 | 3949 => Some(Grade::C),
        1465 | 2512 | 3950 => Some(Grade::B),
        1466 | 2513 | 3951 => Some(Grade::A),
        1467 | 2514 | 3952 => Some(Grade::S),
        _ => None,
    }
}

/// Inclusive `(first_level, last_level)` range for `grade` given `experience.len()`.
#[inline]
pub fn grade_level_range(grade: Grade, exp_len: usize) -> Option<(usize, usize)> {
    if exp_len == 0 {
        return None;
    }
    let first = grade.wear_level();
    let last = match grade.next_grade() {
        Some(next) => next.wear_level().saturating_sub(1),
        None => exp_len - 1,
    };
    if first <= last && first < exp_len {
        Some((first, last.min(exp_len - 1)))
    } else {
        None
    }
}

/// Aggregates a single grade's hunting band (`PriceAnchor.hunt(grade)`).
pub fn aggregate_hunt_band(
    grade: Grade,
    experience: &[f64],
    level_samples: &[HuntLevelSamples],
) -> HuntBand {
    let Some((first, last)) = grade_level_range(grade, experience.len()) else {
        return HuntBand::default();
    };
    let mut by_level: HashMap<usize, &[HuntRoleSample]> = HashMap::with_capacity(level_samples.len());
    for entry in level_samples {
        by_level.insert(entry.level, entry.samples.as_slice());
    }

    let mut hours = 0.0;
    let mut money = 0.0;
    let mut shots = 0.0;

    let mut exps = Vec::new();
    let mut incomes = Vec::new();
    let mut shot_costs = Vec::new();

    for level in first..=last {
        let Some(&samples) = by_level.get(&level) else {
            continue;
        };
        exps.clear();
        incomes.clear();
        shot_costs.clear();

        for row in samples {
            if row.exp > 0.0 {
                exps.push(row.exp);
                incomes.push(row.adena + row.loot);
                shot_costs.push(row.shots * row.shot_datapack_price);
            }
        }
        if exps.is_empty() {
            continue;
        }
        let exp_delta = experience[level] - experience[level - 1];
        let spent = exp_delta / median(&exps);
        hours += spent;
        money += spent * median(&incomes);
        shots += spent * median(&shot_costs);
    }

    HuntBand {
        hours,
        income: if hours > 0.0 { money / hours } else { 0.0 },
        shot_cost: if hours > 0.0 { shots / hours } else { 0.0 },
    }
}

/// Aggregates all six grades' hunting bands in one pass.
pub fn aggregate_hunt_bands(
    experience: &[f64],
    level_samples: &[HuntLevelSamples],
) -> HuntBands {
    let mut out = HuntBands::default();
    for grade in Grade::ALL {
        out.set(grade, aggregate_hunt_band(grade, experience, level_samples));
    }
    out
}

#[inline]
fn is_weapon_slot(slot: u32) -> bool {
    slot == 7 || slot == 14
}

#[inline]
fn is_body_slot(slot: u32) -> bool {
    BODY_SLOTS.contains(&slot)
}

#[inline]
fn is_wear_slot(slot: u32) -> bool {
    WEAR_SLOTS.contains(&slot)
}

#[inline]
fn is_jewel_slot(slot: u32) -> bool {
    JEWEL_SLOTS.contains(&slot)
}

#[inline]
fn is_paired_slot(slot: u32) -> bool {
    PAIRED_SLOTS.contains(&slot)
}

fn suitable_kit_piece(item: &KitItemInput, class_line: &ClassLineSpec) -> bool {
    let slot = item.slot;
    if is_weapon_slot(slot) {
        if !class_line.weapon_kinds.iter().any(|k| k == &item.kind) {
            return false;
        }
        let suitable_weapon = class_line
            .starter_weapon_kinds
            .iter()
            .any(|k| k == &item.kind)
            || (class_line.is_caster
                == is_caster_weapon(&item.kind, &item.name, item.p_atk, item.m_atk));
        if !suitable_weapon {
            return false;
        }
        return slot == 7
            || class_line
                .two_handed_weapon_kinds
                .iter()
                .any(|k| k == &item.kind);
    }
    if slot == 8 {
        return class_line.uses_shield && item.kind == "Armor.Shield";
    }
    if is_body_slot(slot) {
        return item.kind == class_line.armor_kind;
    }
    if is_wear_slot(slot) {
        return item.kind == "Armor.Wear";
    }
    is_jewel_slot(slot) && item.kind == "Armor.Jewel"
}

/// Pareto-undominated pieces on `(score desc, wear_level asc, price asc, self_id asc)`.
pub fn undominated_pieces(pieces: &[KitPiece]) -> Vec<KitPiece> {
    let mut out = Vec::with_capacity(pieces.len());
    for (i, a) in pieces.iter().enumerate() {
        let dominated = pieces.iter().enumerate().any(|(j, b)| {
            i != j
                && b.score >= a.score
                && b.wear_level <= a.wear_level
                && b.price <= a.price
                && (b.score > a.score
                    || b.wear_level < a.wear_level
                    || b.price < a.price
                    || b.self_id < a.self_id)
        });
        if !dominated {
            out.push(*a);
        }
    }
    out
}

/// Effective armor P.Def including active C4 armor-set `pDefMul` and `pDefAdd` bonuses
/// (`PriceAnchor.effectiveArmorDef`). Shields (slot 8) do not contribute to `base_def`.
pub fn effective_armor_def(pieces: &[KitPiece], armor_sets: &[ArmorSetInput]) -> f64 {
    let mut base_def = 0.0;
    let mut ids: Vec<i64> = Vec::with_capacity(pieces.len());
    for piece in pieces {
        if !ids.contains(&piece.self_id) {
            ids.push(piece.self_id);
        }
        if piece.slot != 8 {
            base_def += piece.p_def;
        }
    }
    let mut mul = 1.0;
    let mut add = 0.0;
    for &chest_id in &ids {
        if chest_id <= 0 {
            continue;
        }
        for set in armor_sets {
            if set.chest != chest_id {
                continue;
            }
            let parts = [set.chest, set.legs, set.head, set.gloves, set.feet];
            if !parts.iter().all(|&id| id <= 0 || ids.contains(&id)) {
                continue;
            }
            if let Some(m) = set.p_def_mul.filter(|v| v.is_finite()) {
                mul *= m;
            }
            if let Some(a) = set.p_def_add.filter(|v| v.is_finite()) {
                add += a;
            }
            if set.shield > 0 && ids.contains(&set.shield) {
                if let Some(m) = set.shield_p_def_mul.filter(|v| v.is_finite()) {
                    mul *= m;
                }
                if let Some(a) = set.shield_p_def_add.filter(|v| v.is_finite()) {
                    add += a;
                }
            }
        }
    }
    base_def * mul + add
}

fn best_of_grade(ladder: &[KitPiece], rank: Grade, slots: &[u32]) -> Option<KitPiece> {
    let mut best: Option<KitPiece> = None;
    for &entry in ladder {
        if entry.rank != rank || !slots.contains(&entry.slot) {
            continue;
        }
        let wins = match best {
            None => true,
            Some(b) => {
                entry.score > b.score
                    || (entry.score == b.score
                        && (entry.price < b.price
                            || (entry.price == b.price && entry.self_id < b.self_id)))
            }
        };
        if wins {
            best = Some(entry);
        }
    }
    best
}

#[inline]
fn slot_conflicts_with_taken(slot: u32, taken: &[u32]) -> bool {
    if slot == 15 {
        taken.contains(&10) || taken.contains(&11) || taken.contains(&15)
    } else {
        taken.contains(&slot)
    }
}

/// Computes the median datapack kit price for each paid grade (`c`, `b`, `a`, `s`)
/// across all class lines (`PriceAnchor.computeAllKitPrices`).
pub fn compute_all_kit_prices(
    items: &[KitItemInput],
    armor_sets: &[ArmorSetInput],
    class_lines: &[ClassLineSpec],
) -> KitPrices {
    if class_lines.is_empty() || items.is_empty() {
        return KitPrices::default();
    }

    let mut all_wearable: Vec<(&KitItemInput, Grade)> = Vec::new();
    let mut any_obtainable = false;
    for item in items {
        if !(item.kind.starts_with("Weapon.") || item.kind.starts_with("Armor."))
            || item.kind.ends_with(".Pet")
            || !is_named_item(&item.name)
            || !item.price.is_finite()
            || item.price <= 0.0
        {
            continue;
        }
        let Some(rank) = Grade::from_wearable_rank(&item.rank) else {
            continue;
        };
        if item.has_source {
            any_obtainable = true;
        }
        all_wearable.push((item, rank));
    }

    if all_wearable.is_empty() {
        return KitPrices::default();
    }

    let pool: Vec<(&KitItemInput, Grade)> = if any_obtainable {
        all_wearable
            .into_iter()
            .filter(|(item, _)| item.has_source)
            .collect()
    } else {
        all_wearable
    };

    let mut by_grade_prices: [Vec<f64>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];

    for class_line in class_lines {
        let mut groups: BTreeMap<GroupKey, Vec<KitPiece>> = BTreeMap::new();
        let mut suitable_by_id: HashMap<i64, KitPiece> = HashMap::new();

        for &(item, rank) in &pool {
            if !suitable_kit_piece(item, class_line) {
                continue;
            }
            let slot = item.slot;
            let price = non_negative_finite(Some(item.price), 0.0);
            let p_def = non_negative_finite(item.p_def, 0.0);
            let is_weapon = is_weapon_slot(slot);
            let score = if is_weapon {
                if class_line.is_caster {
                    non_negative_finite(item.m_atk, 0.0)
                } else {
                    non_negative_finite(item.p_atk, 0.0)
                        * non_negative_finite(item.atk_spd, 300.0).max(1.0)
                        * (1.0 + non_negative_finite(item.crit, 0.0) / 1000.0)
                }
            } else if slot == 8 {
                p_def * non_negative_finite(item.shield_rate, 20.0) / 100.0
            } else if is_jewel_slot(slot) {
                non_negative_finite(item.m_def, 0.0)
            } else {
                p_def
            };

            let entry = KitPiece {
                self_id: item.self_id,
                slot,
                rank,
                price,
                wear_level: rank.wear_level(),
                score,
                p_def,
            };
            suitable_by_id.insert(entry.self_id, entry);
            let group_key = if is_weapon {
                GroupKey::Weapon
            } else if slot == 2 {
                GroupKey::Slot(1)
            } else if slot == 5 {
                GroupKey::Slot(4)
            } else {
                GroupKey::Slot(slot)
            };
            groups.entry(group_key).or_default().push(entry);
        }

        let mut ladder: Vec<KitPiece> = Vec::new();
        for list in groups.values() {
            ladder.extend(undominated_pieces(list));
        }

        for (grade_idx, &rank) in Grade::PAID.iter().enumerate() {
            let weapon = best_of_grade(&ladder, rank, &[7, 14]);
            let include_shield = class_line.uses_shield && weapon.is_none_or(|w| w.slot != 14);
            let chest = best_of_grade(&ladder, rank, &[10]);
            let legs = best_of_grade(&ladder, rank, &[11]);
            let full = best_of_grade(&ladder, rank, &[15]);

            let mut rest_slots: Vec<KitPiece> = Vec::with_capacity(4);
            for slot in [6, 9, 12] {
                if let Some(piece) = best_of_grade(&ladder, rank, &[slot]) {
                    rest_slots.push(piece);
                }
            }
            if include_shield {
                if let Some(piece) = best_of_grade(&ladder, rank, &[8]) {
                    rest_slots.push(piece);
                }
            }

            let mut split: Vec<KitPiece> = Vec::with_capacity(2 + rest_slots.len());
            if let Some(c) = chest {
                split.push(c);
            }
            if let Some(l) = legs {
                split.push(l);
            }
            split.extend_from_slice(&rest_slots);

            let base_armor: Vec<KitPiece> = if let Some(f) = full {
                let mut whole = Vec::with_capacity(1 + rest_slots.len());
                whole.push(f);
                whole.extend_from_slice(&rest_slots);
                if effective_armor_def(&whole, armor_sets)
                    >= effective_armor_def(&split, armor_sets)
                {
                    whole
                } else {
                    split
                }
            } else {
                split
            };

            let mut best_armor = base_armor.clone();
            let mut best_def = effective_armor_def(&base_armor, armor_sets);

            let mut set_parts: Vec<KitPiece> = Vec::with_capacity(6);
            let mut taken_slots: Vec<u32> = Vec::with_capacity(8);
            let mut candidate: Vec<KitPiece> = Vec::with_capacity(10);

            for set in armor_sets {
                let Some(&chest_piece) = suitable_by_id.get(&set.chest) else {
                    continue;
                };
                if chest_piece.rank != rank {
                    continue;
                }
                set_parts.clear();
                let mut all_present = true;
                let mut part_ids = [set.chest, set.legs, set.head, set.gloves, set.feet, 0];
                let part_count = if include_shield {
                    part_ids[5] = set.shield;
                    6
                } else {
                    5
                };
                for &id in &part_ids[..part_count] {
                    if id <= 0 {
                        continue;
                    }
                    if let Some(&piece) = suitable_by_id.get(&id) {
                        set_parts.push(piece);
                    } else {
                        all_present = false;
                        break;
                    }
                }
                if !all_present {
                    continue;
                }

                taken_slots.clear();
                for part in &set_parts {
                    if part.slot == 15 {
                        taken_slots.push(10);
                        taken_slots.push(11);
                        taken_slots.push(15);
                    } else {
                        taken_slots.push(part.slot);
                    }
                }

                candidate.clear();
                candidate.extend_from_slice(&set_parts);
                for &part in &base_armor {
                    if !slot_conflicts_with_taken(part.slot, &taken_slots) {
                        candidate.push(part);
                    }
                }
                let def = effective_armor_def(&candidate, armor_sets);
                if def > best_def {
                    best_armor.clear();
                    best_armor.extend_from_slice(&candidate);
                    best_def = def;
                }
            }

            let mut total = 0.0;
            if let Some(w) = weapon {
                total += w.price * if is_paired_slot(w.slot) { 2.0 } else { 1.0 };
            }
            for part in &best_armor {
                total += part.price * if is_paired_slot(part.slot) { 2.0 } else { 1.0 };
            }
            for jewel_slots in [&[3u32][..], &[1u32, 2][..], &[4u32, 5][..]] {
                if let Some(j) = best_of_grade(&ladder, rank, jewel_slots) {
                    total += j.price * if is_paired_slot(j.slot) { 2.0 } else { 1.0 };
                }
            }

            if total > 0.0 {
                by_grade_prices[grade_idx].push(total);
            }
        }
    }

    KitPrices {
        c: median(&by_grade_prices[0]),
        b: median(&by_grade_prices[1]),
        a: median(&by_grade_prices[2]),
        s: median(&by_grade_prices[3]),
    }
}

/// Computes gross crystal liquidation value of an item (`PriceAnchor.grossCrystalValue`).
pub fn compute_gross_crystal_value(
    kind: &str,
    rank: &str,
    cristals: Option<f64>,
    crystal_datapack_price: Option<f64>,
) -> f64 {
    if !kind.starts_with("Weapon.") && !kind.starts_with("Armor.") {
        return 0.0;
    }
    let raw_crystals = match cristals {
        Some(v) if !v.is_nan() => v,
        _ => 0.0,
    };
    let crystals = js_max(0.0, raw_crystals);
    if crystals.is_nan() || crystals <= 0.0 {
        return 0.0;
    }
    let Some(grade) = Grade::from_rank_trimmed(rank) else {
        return 0.0;
    };
    if grade.crystal_id().is_none() {
        return 0.0;
    }
    let Some(crystal_price) = crystal_datapack_price else {
        return 0.0;
    };
    let sanitized_crystal_price = if crystal_price.is_nan() {
        0.0
    } else {
        crystal_price
    };
    crystals * npc_buy_price(sanitized_crystal_price)
}

/// Computes a C/B/A/S item's bot-side price anchor (`PriceAnchor.anchor`).
/// Returns `0.0` for non-paid grades or when `kit_price <= 0.0`.
pub fn compute_anchor(
    datapack_price: Option<f64>,
    grade: &str,
    paid_by_hunt: HuntBand,
    kit_price: f64,
    gross_crystal_value: f64,
) -> f64 {
    let Some(parsed) = Grade::from_rank_str(grade) else {
        return 0.0;
    };
    if parsed.paid_by().is_none() {
        return 0.0;
    }
    if kit_price.is_nan() || kit_price <= 0.0 {
        return 0.0;
    }
    let dp = match datapack_price {
        Some(v) if !v.is_nan() => v,
        _ => 0.0,
    };
    let earned = js_max(
        1.0,
        js_round(dp * KIT_HOURS * paid_by_hunt.hours * paid_by_hunt.income / kit_price),
    );
    let buyback = if dp > 0.0 { npc_buy_price(dp) } else { 0.0 };
    let liquidation = js_max(buyback, gross_crystal_value);
    if liquidation.is_nan() || liquidation <= 0.0 {
        return earned;
    }
    let mut min_anchor = ((liquidation + 0.5) / COST_RATE).ceil();
    while min_anchor.is_finite()
        && min_anchor < 9_007_199_254_740_991.0
        && js_round(COST_RATE * min_anchor) <= liquidation
    {
        min_anchor += 1.0;
    }
    js_max(js_max(dp, min_anchor), earned)
}

/// Convenience wrapper over `compute_anchor` using precomputed `HuntBands` and `KitPrices`.
pub fn compute_anchor_with_tables(
    rank: &str,
    datapack_price: Option<f64>,
    gross_crystal_value: f64,
    hunts: &HuntBands,
    kits: &KitPrices,
) -> f64 {
    let Some(parsed) = Grade::from_rank_str(rank) else {
        return 0.0;
    };
    let Some(paid_by) = parsed.paid_by() else {
        return 0.0;
    };
    compute_anchor(
        datapack_price,
        rank,
        hunts.get(paid_by),
        kits.get(parsed),
        gross_crystal_value,
    )
}

/// Computes a graded shot's bot-side price anchor from its grade's `HuntBand`
/// (`PriceAnchor.shotAnchor`). Returns `0.0` for non-graded items.
pub fn compute_shot_anchor_from_band(
    self_id: i64,
    datapack_price: Option<f64>,
    hunt: HuntBand,
) -> f64 {
    if shot_grade(self_id).is_none() {
        return 0.0;
    }
    let dp = match datapack_price {
        Some(v) if !v.is_nan() => v,
        _ => 0.0,
    };
    let ratio = if hunt.shot_cost > 0.0 {
        SHOT_SHARE * hunt.income / hunt.shot_cost
    } else {
        1.0
    };
    js_max(1.0, js_round(dp * js_max(1.0, ratio)))
}

/// Computes a graded shot's bot-side price anchor from `HuntBands` (`PriceAnchor.shotAnchor`).
pub fn compute_shot_anchor(self_id: i64, datapack_price: Option<f64>, hunts: &HuntBands) -> f64 {
    let Some(grade) = shot_grade(self_id) else {
        return 0.0;
    };
    compute_shot_anchor_from_band(self_id, datapack_price, hunts.get(grade))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_item(
        self_id: i64,
        name: &str,
        kind: &str,
        slot: u32,
        rank: &str,
        price: f64,
    ) -> KitItemInput {
        KitItemInput {
            self_id,
            name: name.to_string(),
            kind: kind.to_string(),
            slot,
            rank: rank.to_string(),
            price,
            p_atk: None,
            m_atk: None,
            p_def: None,
            m_def: None,
            atk_spd: None,
            crit: None,
            shield_rate: None,
            has_source: true,
        }
    }

    fn dagger_line() -> ClassLineSpec {
        ClassLineSpec {
            is_caster: false,
            uses_shield: false,
            armor_kind: "Armor.Leather".to_string(),
            weapon_kinds: vec!["Weapon.Knife".to_string()],
            two_handed_weapon_kinds: vec![],
            starter_weapon_kinds: vec![],
        }
    }

    #[test]
    fn js_round_matches_ecma_semantics() {
        assert_eq!(js_round(0.0), 0.0);
        assert!(js_round(-0.0).is_sign_negative());
        assert_eq!(js_round(0.5), 1.0);
        assert_eq!(js_round(0.499_999_999_999_999_94), 0.0);
        assert_eq!(js_round(1.5), 2.0);
        assert_eq!(js_round(-0.5), -0.0);
        assert!(js_round(-0.5).is_sign_negative());
        assert_eq!(js_round(-0.500_000_000_000_000_1), -1.0);
        assert_eq!(js_round(-1.5), -1.0);
        assert_eq!(js_round(-1.51), -2.0);
        assert!(js_round(f64::NAN).is_nan());
        assert_eq!(js_round(f64::INFINITY), f64::INFINITY);
        assert_eq!(js_round(f64::NEG_INFINITY), f64::NEG_INFINITY);
        assert_eq!(js_round(4_503_599_627_370_496.5), 4_503_599_627_370_496.5);
    }

    #[test]
    fn median_handles_empty_odd_even_and_unsorted() {
        assert_eq!(median(&[]), 0.0);
        assert_eq!(median(&[42.0]), 42.0);
        assert_eq!(median(&[30.0, 10.0, 20.0]), 20.0);
        // Lower median on even count: index (4 - 1) >> 1 == 1
        assert_eq!(median(&[40.0, 10.0, 30.0, 20.0]), 20.0);
        assert_eq!(median(&[200.0, 100.0]), 100.0);
    }

    #[test]
    fn pareto_frontier_pruning_and_tie_breaking() {
        let pieces = vec![
            // Dominated by b (higher score, same level, same price)
            KitPiece {
                self_id: 10,
                slot: 7,
                rank: Grade::C,
                price: 1000.0,
                wear_level: 40,
                score: 50.0,
                p_def: 0.0,
            },
            // Dominates 10
            KitPiece {
                self_id: 11,
                slot: 7,
                rank: Grade::C,
                price: 1000.0,
                wear_level: 40,
                score: 60.0,
                p_def: 0.0,
            },
            // Undominated trade-off: higher score but higher price
            KitPiece {
                self_id: 12,
                slot: 7,
                rank: Grade::C,
                price: 2000.0,
                wear_level: 40,
                score: 80.0,
                p_def: 0.0,
            },
            // Identical stats to 12 but higher self_id => dominated by 12
            KitPiece {
                self_id: 13,
                slot: 7,
                rank: Grade::C,
                price: 2000.0,
                wear_level: 40,
                score: 80.0,
                p_def: 0.0,
            },
            // Undominated: lower wear_level despite lower score
            KitPiece {
                self_id: 14,
                slot: 7,
                rank: Grade::D,
                price: 1500.0,
                wear_level: 20,
                score: 40.0,
                p_def: 0.0,
            },
        ];

        let frontier = undominated_pieces(&pieces);
        let ids: Vec<i64> = frontier.iter().map(|p| p.self_id).collect();
        assert_eq!(ids, vec![11, 12, 14]);
    }

    #[test]
    fn kit_prices_preserve_immutable_base_armor_and_edge_guards() {
        // Mirrors test_check_tables.js synthetic DataCache check:
        // - rank 'toString' ignored
        // - Infinity price ignored
        // - negative crit clamped to 0
        // - Wooden (23, 2386, 43) vs Theca (400, 420, 2436) + Best Helm (2417) = 6,300,000
        let mut proto = mk_item(90001, "Proto Knife", "Weapon.Knife", 7, "toString", 100_000.0);
        proto.p_atk = Some(100.0);
        proto.atk_spd = Some(433.0);
        proto.crit = Some(12.0);

        let mut inf_wpn = mk_item(233, "Inf Dark Screamer", "Weapon.Knife", 7, "c", f64::INFINITY);
        inf_wpn.p_atk = Some(9999.0);
        inf_wpn.atk_spd = Some(433.0);
        inf_wpn.crit = Some(12.0);

        let mut neg_wpn = mk_item(224, "Neg Stat Maingauche", "Weapon.Knife", 7, "c", 1_000_000.0);
        neg_wpn.p_atk = Some(100.0);
        neg_wpn.atk_spd = Some(433.0);
        neg_wpn.crit = Some(-2000.0);

        let mut w_chest = mk_item(23, "Wooden Breastplate", "Armor.Leather", 10, "c", 1_000_000.0);
        w_chest.p_def = Some(150.0);
        let mut w_legs = mk_item(2386, "Wooden Gaiters", "Armor.Leather", 11, "c", 1_000_000.0);
        w_legs.p_def = Some(100.0);
        let mut w_helm = mk_item(43, "Wooden Helmet", "Armor.Wear", 6, "c", 210_000.0);
        w_helm.p_def = Some(95.0);

        let mut t_chest = mk_item(400, "Theca Leather Armor", "Armor.Leather", 10, "c", 2_000_000.0);
        t_chest.p_def = Some(145.0);
        let mut t_legs = mk_item(420, "Theca Leather Gaiters", "Armor.Leather", 11, "c", 2_000_000.0);
        t_legs.p_def = Some(95.0);
        let mut t_boots = mk_item(2436, "Theca Leather Boots", "Armor.Wear", 12, "c", 300_000.0);
        t_boots.p_def = Some(9.0);
        let mut best_helm = mk_item(2417, "Best Helm", "Armor.Wear", 6, "c", 1_000_000.0);
        best_helm.p_def = Some(100.0);

        let items = vec![
            proto, inf_wpn, neg_wpn, w_chest, w_legs, w_helm, t_chest, t_legs, t_boots, best_helm,
        ];
        let armor_sets = vec![
            ArmorSetInput {
                chest: 23,
                legs: 2386,
                head: 43,
                gloves: 0,
                feet: 0,
                shield: 0,
                p_def_mul: Some(1.02),
                p_def_add: None,
                shield_p_def_mul: None,
                shield_p_def_add: None,
            },
            ArmorSetInput {
                chest: 400,
                legs: 420,
                head: 0,
                gloves: 0,
                feet: 2436,
                shield: 0,
                p_def_mul: Some(1.0524),
                p_def_add: None,
                shield_p_def_mul: None,
                shield_p_def_add: None,
            },
        ];

        let kits = compute_all_kit_prices(&items, &armor_sets, &[dagger_line()]);
        assert_eq!(kits.c, 6_300_000.0);
        assert_eq!(kits.b, 0.0);
        assert_eq!(kits.get_by_str("C"), 6_300_000.0);
        assert_eq!(kits.get_by_str("d"), 0.0);
        assert_eq!(kits.get_by_str("toString"), 0.0);

        // Empty items => 0
        assert_eq!(compute_all_kit_prices(&[], &armor_sets, &[dagger_line()]), KitPrices::default());
        // Empty class lines => 0
        assert_eq!(compute_all_kit_prices(&items, &armor_sets, &[]), KitPrices::default());
    }

    #[test]
    fn kit_prices_paired_jewels_and_full_armor_vs_split() {
        let mut wpn = mk_item(71, "Flamberge", "Weapon.Sword", 7, "c", 1_000_000.0);
        wpn.p_atk = Some(100.0);
        let mut full = mk_item(1001, "Full Plate", "Armor.Chain", 15, "c", 500_000.0);
        full.p_def = Some(200.0);
        let mut chest = mk_item(1002, "Chain Chest", "Armor.Chain", 10, "c", 300_000.0);
        chest.p_def = Some(120.0);
        let mut legs = mk_item(1003, "Chain Legs", "Armor.Chain", 11, "c", 200_000.0);
        legs.p_def = Some(80.0); // 120 + 80 == 200: tie favors full!
        let mut earring = mk_item(850, "Earring", "Armor.Jewel", 1, "c", 10_000.0);
        earring.m_def = Some(30.0);
        let mut ring = mk_item(880, "Ring", "Armor.Jewel", 4, "c", 5_000.0);
        ring.m_def = Some(20.0);
        let mut neck = mk_item(910, "Necklace", "Armor.Jewel", 3, "c", 15_000.0);
        neck.m_def = Some(40.0);

        let tank_line = ClassLineSpec {
            is_caster: false,
            uses_shield: true,
            armor_kind: "Armor.Chain".to_string(),
            weapon_kinds: vec!["Weapon.Sword".to_string()],
            two_handed_weapon_kinds: vec![],
            starter_weapon_kinds: vec![],
        };

        let kits = compute_all_kit_prices(
            &[wpn, full, chest, legs, earring, ring, neck],
            &[],
            &[tank_line],
        );
        // 1_000_000 + 500_000 + 2*10_000 + 2*5_000 + 15_000 = 1_545_000
        assert_eq!(kits.c, 1_545_000.0);
    }

    #[test]
    fn hunt_band_aggregation_weighted_and_fallbacks() {
        let mut exp = vec![0.0; 80];
        // D band is 20..=39: populate levels 20 and 21 only.
        exp[19] = 1_000.0;
        exp[20] = 3_000.0; // delta 2000
        exp[21] = 9_000.0; // delta 6000
        let levels = vec![
            HuntLevelSamples {
                level: 20,
                samples: vec![
                    HuntRoleSample { exp: 1000.0, adena: 100.0, loot: 50.0, shots: 10.0, shot_datapack_price: 5.0 },
                    HuntRoleSample { exp: 2000.0, adena: 200.0, loot: 100.0, shots: 20.0, shot_datapack_price: 5.0 },
                    HuntRoleSample { exp: 0.0, adena: 9999.0, loot: 9999.0, shots: 9999.0, shot_datapack_price: 999.0 }, // filtered out
                ],
            },
            HuntLevelSamples {
                level: 21,
                samples: vec![
                    HuntRoleSample { exp: 3000.0, adena: 300.0, loot: 150.0, shots: 30.0, shot_datapack_price: 5.0 },
                ],
            },
        ];
        // Level 20: median exp=1000 => spent=2.0h; median income=150; median shot=50
        // Level 21: median exp=3000 => spent=2.0h; median income=450; median shot=150
        // Total: hours=4.0, income=(2*150 + 2*450)/4 = 300, shotCost=(2*50 + 2*150)/4 = 100
        let bands = aggregate_hunt_bands(&exp, &levels);
        assert_eq!(bands.d, HuntBand { hours: 4.0, income: 300.0, shot_cost: 100.0 });
        assert_eq!(bands.c, HuntBand::default());
        assert_eq!(bands.none, HuntBand::default());
        assert_eq!(aggregate_hunt_band(Grade::D, &[], &levels), HuntBand::default());
    }

    #[test]
    fn anchor_shot_anchor_and_gross_crystal_value_edge_cases() {
        // Crystal value: C-grade item with 100 crystals, crystal dp=3000 => npcBuyPrice=1500 => 150_000
        assert_eq!(
            compute_gross_crystal_value("Weapon.Sword", " c ", Some(100.0), Some(3000.0)),
            150_000.0
        );
        assert_eq!(
            compute_gross_crystal_value("Other.Etc", "c", Some(100.0), Some(3000.0)),
            0.0
        );
        assert_eq!(
            compute_gross_crystal_value("Weapon.Sword", "none", Some(100.0), Some(3000.0)),
            0.0
        );
        assert_eq!(
            compute_gross_crystal_value("Weapon.Sword", "c", Some(f64::NAN), Some(3000.0)),
            0.0
        );
        assert_eq!(
            compute_gross_crystal_value("Weapon.Sword", "c", Some(-5.0), Some(3000.0)),
            0.0
        );
        assert_eq!(
            compute_gross_crystal_value("Weapon.Sword", "c", Some(10.0), None),
            0.0
        );

        // Anchor: D-grade or unknown => 0
        let d_hunt = HuntBand { hours: 10.0, income: 10_000.0, shot_cost: 500.0 };
        assert_eq!(compute_anchor(Some(1000.0), "d", d_hunt, 100_000.0, 0.0), 0.0);
        assert_eq!(compute_anchor(Some(1000.0), "none", d_hunt, 100_000.0, 0.0), 0.0);
        assert_eq!(compute_anchor(Some(1000.0), "toString", d_hunt, 100_000.0, 0.0), 0.0);
        // kit_price <= 0 or NaN => 0
        assert_eq!(compute_anchor(Some(1000.0), "c", d_hunt, 0.0, 0.0), 0.0);
        assert_eq!(compute_anchor(Some(1000.0), "c", d_hunt, f64::NAN, 0.0), 0.0);

        // Liquidation floor strictly above gross crystal value under COST_RATE=0.6
        // crystal=150_000 => minAnchor must satisfy Math.round(0.6 * minAnchor) > 150_000
        // (150_000 + 0.5) / 0.6 = 250_000.833... => ceil = 250_001 => round(0.6 * 250_001) = 150_001 > 150_000.
        let anchored = compute_anchor(Some(100.0), "C", d_hunt, 1_000_000.0, 150_000.0);
        assert_eq!(anchored, 250_001.0);
        assert!(js_round(COST_RATE * anchored) > 150_000.0);

        // Zero dp and zero crystal value => returns earned (min 1)
        assert_eq!(compute_anchor(Some(0.0), "c", d_hunt, 1_000_000.0, 0.0), 1.0);
        assert_eq!(compute_anchor(Some(f64::NAN), "c", d_hunt, 1_000_000.0, 0.0), 1.0);

        // Shot anchor: no-grade returns 0, graded scales by SHOT_SHARE * income / shot_cost
        let hunts = HuntBands {
            d: HuntBand { hours: 10.0, income: 10_000.0, shot_cost: 500.0 },
            ..HuntBands::default()
        };
        // ratio = 0.10 * 10000 / 500 = 2.0 => 7 * 2.0 = 14
        assert_eq!(compute_shot_anchor(1463, Some(7.0), &hunts), 14.0);
        assert_eq!(compute_shot_anchor(1835, Some(7.0), &hunts), 0.0); // NG soulshot
        // Fallback when shot_cost <= 0 => multiplier 1
        assert_eq!(
            compute_shot_anchor_from_band(1463, Some(7.0), HuntBand { hours: 1.0, income: 1000.0, shot_cost: 0.0 }),
            7.0
        );
        // Zero/NaN datapack price => floor at 1
        assert_eq!(compute_shot_anchor(1463, Some(0.0), &hunts), 1.0);
        assert_eq!(compute_shot_anchor(1463, Some(f64::NAN), &hunts), 1.0);
    }

    #[test]
    fn caster_weapon_detection_matches_js_rules() {
        assert!(is_caster_weapon("Weapon.Etc", "Spellbook", Some(5.0), Some(1.0)));
        assert!(is_caster_weapon("Weapon.Sword", "Homunkulus's Sword", Some(111.0), Some(101.0)));
        assert!(is_caster_weapon("Weapon.Blunt", "Branch of the Mother Tree", Some(200.0), Some(100.0)));
        assert!(!is_caster_weapon("Weapon.Sword", "Broadsword", Some(11.0), Some(9.0)));
        assert!(!is_caster_weapon("Weapon.Knife", "Staff Dagger", Some(10.0), Some(100.0)));
        assert!(!is_caster_weapon("Weapon.Blunt", "Prod", Some(100.0), Some(10.0)));
    }

    #[test]
    fn median_and_aggregate_hunt_band_handle_mixed_nan_and_finite_40_elements() {
        // 40+ elements triggers pattern-defeating/drift sort which panics if the
        // comparator is not a strict total order on f64 (e.g. partial_cmp + Equal on NaN).
        let mut mixed = Vec::with_capacity(40);
        for i in 0..40 {
            if i % 3 == 0 {
                mixed.push(f64::NAN);
            } else if i == 5 {
                mixed.push(f64::INFINITY);
            } else if i == 11 {
                mixed.push(f64::NEG_INFINITY);
            } else if i == 17 {
                mixed.push(-0.0);
            } else {
                mixed.push(((i * 17) % 40) as f64 + 1.0);
            }
        }
        let _ = median(&mixed);

        // Positive control: finite 40-element slice returns exact lower median (index 19).
        let finite_40: Vec<f64> = (0..40).rev().map(|i| (i + 1) as f64 * 10.0).collect();
        assert_eq!(median(&finite_40), 200.0);

        let mut exp = vec![0.0; 40];
        exp[19] = 1_000.0;
        exp[20] = 3_000.0;

        let mixed_samples: Vec<HuntRoleSample> = (0..40)
            .map(|i| HuntRoleSample {
                exp: 1_000.0,
                adena: if i % 4 == 0 { f64::NAN } else { (i + 1) as f64 * 10.0 },
                loot: if i % 5 == 0 { f64::NAN } else { 5.0 },
                shots: if i % 6 == 0 { f64::NAN } else { 2.0 },
                shot_datapack_price: 3.0,
            })
            .collect();
        let mixed_band = aggregate_hunt_band(
            Grade::D,
            &exp,
            &[HuntLevelSamples {
                level: 20,
                samples: mixed_samples,
            }],
        );
        assert_eq!(mixed_band.hours, 2.0);

        // Positive control: finite 40-element hunt band returns deterministic finite metrics.
        let finite_samples: Vec<HuntRoleSample> = (0..40)
            .map(|i| HuntRoleSample {
                exp: 1_000.0,
                adena: (i + 1) as f64 * 10.0,
                loot: 5.0,
                shots: 2.0,
                shot_datapack_price: 3.0,
            })
            .collect();
        let finite_band = aggregate_hunt_band(
            Grade::D,
            &exp,
            &[HuntLevelSamples {
                level: 20,
                samples: finite_samples,
            }],
        );
        // Lower median of 1..=40 is 20 -> income = 20*10 + 5 = 205, shot_cost = 2*3 = 6.
        assert_eq!(
            finite_band,
            HuntBand {
                hours: 2.0,
                income: 205.0,
                shot_cost: 6.0,
            }
        );
    }
}
