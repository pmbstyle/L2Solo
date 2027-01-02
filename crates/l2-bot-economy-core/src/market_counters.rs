//! Pure-safe Rust market counters, static item classifier, and trade-demand
//! engines ported from `MarketCounters.js` and `MarketTradeDemand.js`.
//!
//! Zero global mutable state: main and worker threads each own an independent
//! `MarketCountersEngine` and `TradeDemandEngine` instance.

use std::collections::{BTreeMap, HashMap, VecDeque};

/// One hour in milliseconds.
pub const HOUR_MS: f64 = 3_600_000.0;
/// Maximum per-item historical deal prices/sellers/buyers retained.
pub const PRICES_KEPT: usize = 21;
/// Exponential moving average window size for category index and item units.
pub const INDEX_DEALS: usize = 32;
/// Number of per-item deals replayed at startup.
pub const REPLAY_DEALS: usize = if PRICES_KEPT > INDEX_DEALS {
    PRICES_KEPT
} else {
    INDEX_DEALS
};
/// Default hourly index move when no counter has measured one yet.
pub const STARTING_MOVE: f64 = 0.05;
/// Adena item ID (excluded from board market counters and trade demand).
pub const ADENA_ITEM_ID: u32 = 57;
/// Default drop-rate supply scale (1.0 at x50 baseline).
pub const DEFAULT_SUPPLY_SCALE: f64 = 1.0;

const MAX_SAFE_INT_F64: f64 = 9_007_199_254_740_991.0;

/// All 24 category counter keys (`['gear', 'shot', 'recipe', 'material'] x ['none', 'd', 'c', 'b', 'a', 's']`).
pub const COUNTER_KEYS: [&str; 24] = [
    "gear none",
    "gear d",
    "gear c",
    "gear b",
    "gear a",
    "gear s",
    "shot none",
    "shot d",
    "shot c",
    "shot b",
    "shot a",
    "shot s",
    "recipe none",
    "recipe d",
    "recipe c",
    "recipe b",
    "recipe a",
    "recipe s",
    "material none",
    "material d",
    "material c",
    "material b",
    "material a",
    "material s",
];

/// Table row keys (`c:<kind> <grade>`) matching `COUNTER_KEYS` order.
pub const COUNTER_ROW_KEYS: [&str; 24] = [
    "c:gear none",
    "c:gear d",
    "c:gear c",
    "c:gear b",
    "c:gear a",
    "c:gear s",
    "c:shot none",
    "c:shot d",
    "c:shot c",
    "c:shot b",
    "c:shot a",
    "c:shot s",
    "c:recipe none",
    "c:recipe d",
    "c:recipe c",
    "c:recipe b",
    "c:recipe a",
    "c:recipe s",
    "c:material none",
    "c:material d",
    "c:material c",
    "c:material b",
    "c:material a",
    "c:material s",
];

/// Canonical C4 town names recognized by `TradeDemandEngine` (matching `TownRespawn.towns`).
pub const VALID_TOWN_NAMES: [&str; 16] = [
    "Aden",
    "Dark Elven Village",
    "Dion",
    "Dwarven Village",
    "Elven Village",
    "Floran Village",
    "Giran",
    "Gludin",
    "Gludio",
    "Goddard",
    "Heine",
    "Hunter's Village",
    "Orc Village",
    "Oren",
    "Rune",
    "Talking Island",
];

/// Returns `true` if `town` is one of the 16 canonical C4 town names.
#[inline]
pub fn is_valid_town(town: &str) -> bool {
    VALID_TOWN_NAMES.contains(&town)
}

/// JS-exact `Math.round(x)` (half toward `+Infinity`, preserving `-0.0` for `[-0.5, 0)`).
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

/// JS-exact `Uptime.between(from, to, startedAt)`:
/// elapsed server uptime in ms between two timestamps, excluding downtime before `started_at`
/// when a span crosses `started_at`.
#[inline]
pub fn uptime_between(from: f64, to: f64, started_at: f64) -> f64 {
    if to.is_nan() || from.is_nan() || to <= from {
        return 0.0;
    }
    if from < started_at && to >= started_at {
        to - started_at
    } else {
        to - from
    }
}

#[inline]
fn is_safe_positive_int(v: f64) -> bool {
    v.is_finite() && v > 0.0 && v <= MAX_SAFE_INT_F64 && v.fract() == 0.0
}

#[inline]
fn round_decimals(value: f64, scale: f64) -> f64 {
    js_round(value * scale) / scale
}

/// C4 item grade rank (`none`, `d`, `c`, `b`, `a`, `s`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Grade {
    None = 0,
    D = 1,
    C = 2,
    B = 3,
    A = 4,
    S = 5,
}

impl Grade {
    /// All grades in canonical wear order.
    pub const ALL: [Grade; 6] = [
        Grade::None,
        Grade::D,
        Grade::C,
        Grade::B,
        Grade::A,
        Grade::S,
    ];

    /// Canonical lowercase grade string.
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

    /// Parses an exact grade string (case-insensitive, trimmed).
    pub fn parse(s: &str) -> Option<Self> {
        let trimmed = s.trim();
        if trimmed.eq_ignore_ascii_case("none") {
            Some(Grade::None)
        } else if trimmed.eq_ignore_ascii_case("d") {
            Some(Grade::D)
        } else if trimmed.eq_ignore_ascii_case("c") {
            Some(Grade::C)
        } else if trimmed.eq_ignore_ascii_case("b") {
            Some(Grade::B)
        } else if trimmed.eq_ignore_ascii_case("a") {
            Some(Grade::A)
        } else if trimmed.eq_ignore_ascii_case("s") {
            Some(Grade::S)
        } else {
            None
        }
    }

    /// Parses a grade string, defaulting unrecognized values to `Grade::None`.
    #[inline]
    pub fn from_str_lossy(s: &str) -> Self {
        Self::parse(s).unwrap_or(Grade::None)
    }

    #[inline]
    const fn from_index(idx: usize) -> Option<Self> {
        match idx {
            0 => Some(Grade::None),
            1 => Some(Grade::D),
            2 => Some(Grade::C),
            3 => Some(Grade::B),
            4 => Some(Grade::A),
            5 => Some(Grade::S),
            _ => None,
        }
    }
}

/// Market counter item category (`gear`, `shot`, `recipe`, `material`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CounterKind {
    Gear = 0,
    Shot = 1,
    Recipe = 2,
    Material = 3,
}

impl CounterKind {
    /// All four counter kinds in canonical order.
    pub const ALL: [CounterKind; 4] = [
        CounterKind::Gear,
        CounterKind::Shot,
        CounterKind::Recipe,
        CounterKind::Material,
    ];

    /// Canonical lowercase kind string.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            CounterKind::Gear => "gear",
            CounterKind::Shot => "shot",
            CounterKind::Recipe => "recipe",
            CounterKind::Material => "material",
        }
    }

    /// Parses a kind string (case-insensitive).
    pub fn parse(s: &str) -> Option<Self> {
        let trimmed = s.trim();
        if trimmed.eq_ignore_ascii_case("gear") {
            Some(CounterKind::Gear)
        } else if trimmed.eq_ignore_ascii_case("shot") {
            Some(CounterKind::Shot)
        } else if trimmed.eq_ignore_ascii_case("recipe") {
            Some(CounterKind::Recipe)
        } else if trimmed.eq_ignore_ascii_case("material") {
            Some(CounterKind::Material)
        } else {
            None
        }
    }

    #[inline]
    const fn from_index(idx: usize) -> Option<Self> {
        match idx {
            0 => Some(CounterKind::Gear),
            1 => Some(CounterKind::Shot),
            2 => Some(CounterKind::Recipe),
            3 => Some(CounterKind::Material),
            _ => None,
        }
    }
}

/// Composite `(CounterKind, Grade)` counter identifier corresponding to one of the 24 `COUNTER_KEYS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CounterKey {
    pub kind: CounterKind,
    pub grade: Grade,
}

impl CounterKey {
    /// Creates a new `CounterKey`.
    #[inline]
    pub const fn new(kind: CounterKind, grade: Grade) -> Self {
        Self { kind, grade }
    }

    /// Flat index in `0..24` matching `COUNTER_KEYS`.
    #[inline]
    pub const fn index(self) -> usize {
        (self.kind as usize) * 6 + (self.grade as usize)
    }

    /// Constructs a `CounterKey` from an index in `0..24`.
    #[inline]
    pub const fn from_index(index: usize) -> Option<Self> {
        if index >= 24 {
            return None;
        }
        let Some(kind) = CounterKind::from_index(index / 6) else {
            return None;
        };
        let Some(grade) = Grade::from_index(index % 6) else {
            return None;
        };
        Some(Self { kind, grade })
    }

    /// Canonical counter key string, e.g. `"gear d"` or `"material none"`.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        COUNTER_KEYS[self.index()]
    }

    /// Canonical table row key string, e.g. `"c:gear d"`.
    #[inline]
    pub const fn row_key(self) -> &'static str {
        COUNTER_ROW_KEYS[self.index()]
    }

    /// Parses `"<kind> <grade>"` (optionally prefixed with `"c:"`, `"t:"`, or `"f:"`).
    pub fn parse(s: &str) -> Option<Self> {
        let stripped = s
            .strip_prefix("c:")
            .or_else(|| s.strip_prefix("t:"))
            .or_else(|| s.strip_prefix("f:"))
            .unwrap_or(s)
            .trim();
        let (kind_str, grade_str) = stripped.split_once(' ')?;
        let kind = CounterKind::parse(kind_str)?;
        let grade = Grade::parse(grade_str)?;
        Some(Self { kind, grade })
    }
}

/// Extracts grade from an item name matching JS `/(?:^|[\s:])(D|C|B|A|S)(?:[- ]?Grade|\b)/i`.
pub fn grade_in_name(name: &str) -> Grade {
    let bytes = name.as_bytes();
    for (idx, ch) in name.char_indices() {
        let grade = match ch {
            'd' | 'D' => Grade::D,
            'c' | 'C' => Grade::C,
            'b' | 'B' => Grade::B,
            'a' | 'A' => Grade::A,
            's' | 'S' => Grade::S,
            _ => continue,
        };
        let valid_prefix = if idx == 0 {
            true
        } else {
            match name[..idx].chars().next_back() {
                Some(prev) => prev.is_whitespace() || prev == ':',
                None => true,
            }
        };
        if !valid_prefix {
            continue;
        }
        let rest_idx = idx + ch.len_utf8();
        let rest = &name[rest_idx..];
        let matches_grade_suffix = rest
            .get(..5)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("grade"))
            || ((rest.starts_with('-') || rest.starts_with(' '))
                && rest
                    .get(1..6)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("grade")));
        if matches_grade_suffix {
            return grade;
        }
        // JS `\b` after an ASCII letter holds at EOF or when next byte/char is not `[A-Za-z0-9_]`.
        let word_boundary = if rest_idx >= bytes.len() {
            true
        } else {
            match rest.chars().next() {
                Some(next) => !(next.is_ascii_alphanumeric() || next == '_'),
                None => true,
            }
        };
        if word_boundary {
            return grade;
        }
    }
    Grade::None
}

/// String variant of [`grade_in_name`].
#[inline]
pub fn grade_in_name_str(name: &str) -> &'static str {
    grade_in_name(name).as_str()
}

/// Computes a recipe product's grade: its `etc.rank` if non-empty, else [`grade_in_name`] of its name.
#[inline]
pub fn product_grade(rank: Option<&str>, name: Option<&str>) -> Grade {
    if let Some(r) = rank.filter(|s| !s.is_empty()) {
        return Grade::from_str_lossy(r);
    }
    grade_in_name(name.unwrap_or(""))
}

/// Pure stateless item classifier matching `MarketCounters.counterOf`.
pub fn classify_item(
    has_slot: bool,
    rank: Option<&str>,
    kind: &str,
    name: &str,
    recipe_product_grade: Option<Grade>,
    material_part_grade: Option<Grade>,
) -> CounterKey {
    if has_slot {
        let grade = rank
            .filter(|s| !s.is_empty())
            .map(Grade::from_str_lossy)
            .unwrap_or(Grade::None);
        return CounterKey::new(CounterKind::Gear, grade);
    }
    if kind == "Other.Shot" {
        return CounterKey::new(CounterKind::Shot, grade_in_name(name));
    }
    if kind.starts_with("Other.Recipe") {
        if let Some(prod_grade) = recipe_product_grade {
            return CounterKey::new(CounterKind::Recipe, prod_grade);
        }
    }
    let named = if name.starts_with("Crystal") || name.starts_with("Gemstone") {
        grade_in_name(name)
    } else {
        Grade::None
    };
    let grade = if named == Grade::None && kind.starts_with("Other.Material") {
        material_part_grade.unwrap_or(Grade::None)
    } else {
        named
    };
    CounterKey::new(CounterKind::Material, grade)
}

/// Static item metadata needed for market counter classification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemDescriptor {
    pub self_id: u32,
    pub name: String,
    pub kind: String,
    pub has_slot: bool,
    pub rank: Option<String>,
}

/// Static recipe metadata needed for recipe and part-grade classification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeDescriptor {
    pub recipe_item_id: u32,
    pub product_id: u32,
    pub material_ids: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MaterialGradeState {
    Single(Grade),
    Mixed,
}

/// Computes `partGrade` for a single material ID given precomputed material grades.
#[inline]
pub fn part_grade(self_id: u32, product_grades_by_material: &HashMap<u32, Grade>) -> Grade {
    product_grades_by_material
        .get(&self_id)
        .copied()
        .unwrap_or(Grade::None)
}

/// Builds a map of `material_id -> Grade` for materials exclusively used by a single product grade.
pub fn compute_part_grades(
    items: &HashMap<u32, ItemDescriptor>,
    recipes: &[RecipeDescriptor],
) -> HashMap<u32, Grade> {
    let mut states: HashMap<u32, MaterialGradeState> = HashMap::new();
    for recipe in recipes {
        let grade = match items.get(&recipe.product_id) {
            Some(prod) => product_grade(prod.rank.as_deref(), Some(&prod.name)),
            None => Grade::None,
        };
        for &mat_id in &recipe.material_ids {
            match states.get_mut(&mat_id) {
                None => {
                    states.insert(mat_id, MaterialGradeState::Single(grade));
                }
                Some(state @ MaterialGradeState::Single(_)) => {
                    if *state != MaterialGradeState::Single(grade) {
                        *state = MaterialGradeState::Mixed;
                    }
                }
                Some(MaterialGradeState::Mixed) => {}
            }
        }
    }
    let mut out = HashMap::with_capacity(states.len());
    for (mat_id, state) in states {
        if let MaterialGradeState::Single(grade) = state {
            out.insert(mat_id, grade);
        }
    }
    out
}

/// Catalog-backed static item classifier with memoized `counter_of` lookups.
#[derive(Debug, Clone, Default)]
pub struct ItemClassifier {
    items: HashMap<u32, ItemDescriptor>,
    recipes_by_item: HashMap<u32, RecipeDescriptor>,
    part_grades: HashMap<u32, Grade>,
    counter_cache: HashMap<u32, CounterKey>,
}

impl ItemClassifier {
    /// Creates an empty classifier.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a classifier from item and recipe catalogs (preserving first-match-wins semantics).
    pub fn from_catalog(items: &[ItemDescriptor], recipes: &[RecipeDescriptor]) -> Self {
        let mut classifier = Self::new();
        classifier.load_catalog(items, recipes);
        classifier
    }

    /// Replaces the catalog and rebuilds part-grade mappings.
    pub fn load_catalog(&mut self, items: &[ItemDescriptor], recipes: &[RecipeDescriptor]) {
        self.clear();
        for item in items {
            self.items
                .entry(item.self_id)
                .or_insert_with(|| item.clone());
        }
        let mut unique_recipes = Vec::new();
        for recipe in recipes {
            if let std::collections::hash_map::Entry::Vacant(slot) =
                self.recipes_by_item.entry(recipe.recipe_item_id)
            {
                slot.insert(recipe.clone());
                unique_recipes.push(recipe.clone());
            }
        }
        self.part_grades = compute_part_grades(&self.items, &unique_recipes);
    }

    /// Registers an item (first-match-wins) and invalidates derived caches.
    pub fn register_item(&mut self, item: ItemDescriptor) {
        if let std::collections::hash_map::Entry::Vacant(slot) = self.items.entry(item.self_id) {
            slot.insert(item);
            self.rebuild_part_grades();
            self.counter_cache.clear();
        }
    }

    /// Registers a recipe (first-match-wins) and invalidates derived caches.
    pub fn register_recipe(&mut self, recipe: RecipeDescriptor) {
        if let std::collections::hash_map::Entry::Vacant(slot) =
            self.recipes_by_item.entry(recipe.recipe_item_id)
        {
            slot.insert(recipe);
            self.rebuild_part_grades();
            self.counter_cache.clear();
        }
    }

    /// Clears all items, recipes, and caches.
    pub fn clear(&mut self) {
        self.items.clear();
        self.recipes_by_item.clear();
        self.part_grades.clear();
        self.counter_cache.clear();
    }

    fn rebuild_part_grades(&mut self) {
        let unique: Vec<RecipeDescriptor> = self.recipes_by_item.values().cloned().collect();
        self.part_grades = compute_part_grades(&self.items, &unique);
    }

    /// Returns the exclusive product grade for a material part, or `Grade::None`.
    #[inline]
    pub fn part_grade(&self, self_id: u32) -> Grade {
        part_grade(self_id, &self.part_grades)
    }

    /// Classifies an item without mutating the internal lookup cache.
    pub fn classify(&self, self_id: u32) -> CounterKey {
        let Some(item) = self.items.get(&self_id) else {
            return CounterKey::new(CounterKind::Material, Grade::None);
        };
        let recipe_prod_grade = if item.kind.starts_with("Other.Recipe") {
            self.recipes_by_item.get(&self_id).map(|recipe| {
                self.items
                    .get(&recipe.product_id)
                    .map(|p| product_grade(p.rank.as_deref(), Some(&p.name)))
                    .unwrap_or(Grade::None)
            })
        } else {
            None
        };
        let mat_grade = if item.kind.starts_with("Other.Material") {
            Some(self.part_grade(self_id))
        } else {
            None
        };
        classify_item(
            item.has_slot,
            item.rank.as_deref(),
            &item.kind,
            &item.name,
            recipe_prod_grade,
            mat_grade,
        )
    }

    /// Classifies an item and caches the result.
    pub fn counter_of(&mut self, self_id: u32) -> CounterKey {
        if let Some(&cached) = self.counter_cache.get(&self_id) {
            return cached;
        }
        let key = self.classify(self_id);
        self.counter_cache.insert(self_id, key);
        key
    }

    /// Returns the canonical counter key string, e.g. `"gear d"`.
    #[inline]
    pub fn counter_of_str(&mut self, self_id: u32) -> &'static str {
        self.counter_of(self_id).as_str()
    }

    /// Returns the grade part of an item's counter.
    #[inline]
    pub fn grade_of(&mut self, self_id: u32) -> Grade {
        self.counter_of(self_id).grade
    }

    /// Returns the canonical grade string (`"none"`, `"d"`, `"c"`, `"b"`, `"a"`, `"s"`).
    #[inline]
    pub fn grade_of_str(&mut self, self_id: u32) -> &'static str {
        self.grade_of(self_id).as_str()
    }
}

#[derive(Debug, Clone, PartialEq)]
struct CounterState {
    deals: u64,
    rate: f64,
    at: f64,
    index: f64,
    indexed: bool,
    move_rate: Option<f64>,
    hour_at: Option<f64>,
    hour_index: f64,
}

impl CounterState {
    fn new(at: f64) -> Self {
        Self {
            deals: 0,
            rate: 0.0,
            at,
            index: 0.0,
            indexed: false,
            move_rate: None,
            hour_at: None,
            hour_index: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct ItemDealsState {
    deals: u64,
    units: f64,
    prices: VecDeque<f64>,
    sellers: VecDeque<i64>,
    buyers: VecDeque<i64>,
    cached_evidence: Option<(u64, usize, Option<f64>)>,
}

impl ItemDealsState {
    fn new(units: f64) -> Self {
        Self {
            deals: 0,
            units,
            prices: VecDeque::with_capacity(PRICES_KEPT),
            sellers: VecDeque::with_capacity(PRICES_KEPT),
            buyers: VecDeque::with_capacity(PRICES_KEPT),
            cached_evidence: None,
        }
    }

    fn compute_log_median(&self) -> Option<f64> {
        let mut sorted: Vec<f64> = self.prices.iter().copied().collect();
        let kept = sorted.len();
        if kept == 0 {
            return None;
        }
        sorted.sort_by(f64::total_cmp);
        let log_val = sorted[kept / 2].ln();
        if log_val.is_finite() {
            Some(log_val)
        } else {
            None
        }
    }

    fn to_view(&self) -> ItemDealsView {
        ItemDealsView {
            deals: self.deals,
            units: self.units,
            prices: self.prices.iter().copied().collect(),
            sellers: self.sellers.iter().copied().collect(),
            buyers: self.buyers.iter().copied().collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct TownRateState {
    rate: f64,
    at: f64,
}

/// Public view of a category counter at a query timestamp (`MarketCounters.counter`).
#[derive(Debug, Clone, PartialEq)]
pub struct CounterView {
    pub key: &'static str,
    pub deals: u64,
    pub per_hour: f64,
    pub index: Option<f64>,
    pub move_rate: Option<f64>,
}

/// Public view of an item's deal history (`MarketCounters.itemDeals`).
#[derive(Debug, Clone, PartialEq)]
pub struct ItemDealsView {
    pub deals: u64,
    pub units: f64,
    pub prices: Vec<f64>,
    pub sellers: Vec<i64>,
    pub buyers: Vec<i64>,
}

impl ItemDealsView {
    /// Empty item-deals sentinel matching `NO_DEALS` in JS (`units: 1`).
    pub fn empty() -> Self {
        Self {
            deals: 0,
            units: 1.0,
            prices: Vec::new(),
            sellers: Vec::new(),
            buyers: Vec::new(),
        }
    }
}

/// Cached log-median price evidence for an item (`MarketCounters.itemPriceEvidence`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ItemPriceEvidence {
    pub deals: u64,
    pub log_median: Option<f64>,
}

impl ItemPriceEvidence {
    /// Empty sentinel matching `NO_PRICE_EVIDENCE` in JS.
    pub const fn empty() -> Self {
        Self {
            deals: 0,
            log_median: None,
        }
    }
}

/// Decayed buyers-per-hour of a category counter in a specific town (`MarketCounters.townDemand`).
#[derive(Debug, Clone, PartialEq)]
pub struct TownDemandView {
    pub town: String,
    pub per_hour: f64,
}

/// Serializable counter mirror row matching `counterRow` (`c:<key>`).
#[derive(Debug, Clone, PartialEq)]
pub struct CounterSnapshotRow {
    pub key: String,
    pub deals: u64,
    pub rate: f64,
    pub at: f64,
    pub index: f64,
    pub indexed: bool,
    pub move_rate: Option<f64>,
}

/// Serializable item mirror row matching `itemRow` (`i:<selfId>`).
#[derive(Debug, Clone, PartialEq)]
pub struct ItemSnapshotRow {
    pub self_id: u32,
    pub deals: u64,
    pub units: f64,
    pub prices: Vec<f64>,
    pub sellers: Vec<i64>,
    pub buyers: Vec<i64>,
}

/// Serializable per-town rate entry inside `townRow`.
#[derive(Debug, Clone, PartialEq)]
pub struct TownRateEntry {
    pub town: String,
    pub rate: f64,
    pub at: f64,
}

/// Serializable counter town-rate mirror row matching `townRow` (`t:<key>`).
#[derive(Debug, Clone, PartialEq)]
pub struct TownSnapshotRow {
    pub key: String,
    pub entries: Vec<TownRateEntry>,
}

/// Serializable flow count mirror row matching `flowRow` (`f:<key>`).
#[derive(Debug, Clone, PartialEq)]
pub struct FlowSnapshotRow {
    pub key: String,
    pub count: u64,
}

/// Full serializable snapshot of `MarketCountersEngine`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MarketCountersSnapshot {
    pub counters: Vec<CounterSnapshotRow>,
    pub items: Vec<ItemSnapshotRow>,
    pub towns: Vec<TownSnapshotRow>,
    pub flows: Vec<FlowSnapshotRow>,
}

fn compute_counter_view(
    key: CounterKey,
    state: &CounterState,
    timestamp: f64,
    server_started_at: f64,
) -> CounterView {
    let elapsed = if timestamp.is_finite() {
        uptime_between(state.at, timestamp, server_started_at)
    } else {
        0.0
    };
    CounterView {
        key: key.as_str(),
        deals: state.deals,
        per_hour: state.rate * (-elapsed / HOUR_MS).exp(),
        index: if state.indexed { Some(state.index) } else { None },
        move_rate: state.move_rate,
    }
}

fn parse_counter_snapshot(row: &CounterSnapshotRow) -> Option<(CounterKey, CounterState)> {
    let key = CounterKey::parse(&row.key)?;
    if !row.rate.is_finite() || !row.at.is_finite() || !row.index.is_finite() {
        return None;
    }
    Some((
        key,
        CounterState {
            deals: row.deals,
            rate: row.rate,
            at: row.at,
            index: row.index,
            indexed: row.indexed,
            move_rate: row.move_rate.filter(|m| m.is_finite()),
            hour_at: None,
            hour_index: 0.0,
        },
    ))
}

fn parse_item_snapshot(row: &ItemSnapshotRow) -> Option<ItemDealsState> {
    if row.self_id == 0 || row.self_id == ADENA_ITEM_ID || !row.units.is_finite() {
        return None;
    }
    let len = row
        .prices
        .len()
        .min(row.sellers.len())
        .min(row.buyers.len());
    let start = len.saturating_sub(PRICES_KEPT);
    let mut state = ItemDealsState::new(row.units);
    state.deals = row.deals;
    for idx in start..len {
        let price = row.prices[idx];
        if price.is_finite() && price > 0.0 {
            state.prices.push_back(price);
            state.sellers.push_back(row.sellers[idx]);
            state.buyers.push_back(row.buyers[idx]);
        }
    }
    Some(state)
}

fn parse_town_snapshot(row: &TownSnapshotRow) -> Option<(CounterKey, BTreeMap<String, TownRateState>)> {
    let key = CounterKey::parse(&row.key)?;
    let mut by_town = BTreeMap::new();
    for entry in &row.entries {
        if !entry.town.is_empty() && entry.rate.is_finite() && entry.at.is_finite() {
            by_town.insert(
                entry.town.clone(),
                TownRateState {
                    rate: entry.rate,
                    at: entry.at,
                },
            );
        }
    }
    Some((key, by_town))
}

fn compute_town_demand(
    by_town: &BTreeMap<String, TownRateState>,
    timestamp: f64,
    server_started_at: f64,
) -> Vec<TownDemandView> {
    let mut out = Vec::with_capacity(by_town.len());
    for (town, state) in by_town {
        let elapsed = if timestamp.is_finite() {
            uptime_between(state.at, timestamp, server_started_at)
        } else {
            0.0
        };
        out.push(TownDemandView {
            town: town.clone(),
            per_hour: state.rate * (-elapsed / HOUR_MS).exp(),
        });
    }
    out
}

/// Statelessly reads a category counter's decayed view from a mirror snapshot row.
/// Returns `None` if `row.key` is invalid or any required numeric field is non-finite.
pub fn read_counter_snapshot(
    row: &CounterSnapshotRow,
    timestamp: f64,
    server_started_at: f64,
) -> Option<CounterView> {
    let (key, state) = parse_counter_snapshot(row)?;
    Some(compute_counter_view(
        key,
        &state,
        timestamp,
        server_started_at,
    ))
}

/// Statelessly reads per-town decayed demand from a town-rate mirror snapshot row.
/// Returns an empty `Vec` if `row.key` is invalid or no valid entries exist.
pub fn read_town_demand_snapshot(
    row: &TownSnapshotRow,
    timestamp: f64,
    server_started_at: f64,
) -> Vec<TownDemandView> {
    let Some((_, by_town)) = parse_town_snapshot(row) else {
        return Vec::new();
    };
    compute_town_demand(&by_town, timestamp, server_started_at)
}

/// Statelessly reads an item's deal history from a mirror snapshot row.
/// Returns `None` if `self_id` is invalid (`0` or `57`) or `units` is non-finite.
pub fn read_item_deals_snapshot(row: &ItemSnapshotRow) -> Option<ItemDealsView> {
    parse_item_snapshot(row).map(|state| state.to_view())
}

/// Statelessly computes log-median price evidence from an item mirror snapshot row.
/// Returns `None` if `self_id` is invalid (`0` or `57`) or `units` is non-finite.
pub fn read_item_price_evidence_snapshot(row: &ItemSnapshotRow) -> Option<ItemPriceEvidence> {
    let state = parse_item_snapshot(row)?;
    Some(ItemPriceEvidence {
        deals: state.deals,
        log_median: state.compute_log_median(),
    })
}

/// Thread-local stateful market counters engine (`MarketCounters.js`).
#[derive(Debug, Clone)]
pub struct MarketCountersEngine {
    server_started_at: f64,
    classifier: ItemClassifier,
    counters: [Option<CounterState>; 24],
    items: HashMap<u32, ItemDealsState>,
    towns: [BTreeMap<String, TownRateState>; 24],
    flow_counts: [u64; 24],
    mean_move: Option<f64>,
    resets: u64,
}

impl Default for MarketCountersEngine {
    fn default() -> Self {
        Self::new(f64::NEG_INFINITY)
    }
}

impl MarketCountersEngine {
    /// Creates a new engine anchored to `server_started_at` (pass `f64::NEG_INFINITY` for no downtime cutoff).
    pub fn new(server_started_at: f64) -> Self {
        Self {
            server_started_at,
            classifier: ItemClassifier::new(),
            counters: std::array::from_fn(|_| None),
            items: HashMap::new(),
            towns: std::array::from_fn(|_| BTreeMap::new()),
            flow_counts: [0; 24],
            mean_move: None,
            resets: 0,
        }
    }

    /// Creates a new engine with a pre-built `ItemClassifier`.
    pub fn with_classifier(server_started_at: f64, classifier: ItemClassifier) -> Self {
        let mut engine = Self::new(server_started_at);
        engine.classifier = classifier;
        engine
    }

    /// Updates the `server_started_at` uptime boundary.
    #[inline]
    pub fn set_server_started_at(&mut self, server_started_at: f64) {
        self.server_started_at = server_started_at;
    }

    /// Returns the configured `server_started_at` uptime boundary.
    #[inline]
    pub fn server_started_at(&self) -> f64 {
        self.server_started_at
    }

    /// Replaces the static item and recipe catalogs used by `counter_of` / `grade_of`.
    pub fn set_catalog(&mut self, items: &[ItemDescriptor], recipes: &[RecipeDescriptor]) {
        self.classifier.load_catalog(items, recipes);
    }

    /// Returns a reference to the static item classifier.
    #[inline]
    pub fn classifier(&self) -> &ItemClassifier {
        &self.classifier
    }

    /// Returns a mutable reference to the static item classifier.
    #[inline]
    pub fn classifier_mut(&mut self) -> &mut ItemClassifier {
        &mut self.classifier
    }

    /// Classifies an item using the internal catalog (and caches the mapping).
    #[inline]
    pub fn counter_of(&mut self, self_id: u32) -> CounterKey {
        self.classifier.counter_of(self_id)
    }

    /// Returns the grade part of an item's counter.
    #[inline]
    pub fn grade_of(&mut self, self_id: u32) -> Grade {
        self.classifier.grade_of(self_id)
    }

    /// Records a board deal, updating category counter, per-item 21-deal ring, and per-town rate.
    /// Returns `Some(CounterKey)` if valid and recorded, or `None` if rejected by input guards.
    #[allow(clippy::too_many_arguments)]
    pub fn record_deal(
        &mut self,
        self_id: u32,
        unit_price: f64,
        quantity: f64,
        timestamp: f64,
        seller_id: i64,
        town: Option<&str>,
        buyer_id: i64,
        first_price: Option<f64>,
    ) -> Option<CounterKey> {
        if self_id == 0
            || self_id == ADENA_ITEM_ID
            || !(unit_price.is_finite() && unit_price > 0.0)
            || !(quantity.is_finite() && quantity > 0.0)
            || !timestamp.is_finite()
        {
            return None;
        }
        let key = self.classifier.counter_of(self_id);
        self.record_deal_for_key(
            key,
            self_id,
            unit_price,
            quantity,
            timestamp,
            seller_id,
            town,
            buyer_id,
            first_price,
        );
        Some(key)
    }

    /// Records a board deal for an explicitly supplied `CounterKey`.
    /// Returns `false` if rejected by input guards.
    #[allow(clippy::too_many_arguments)]
    pub fn record_deal_for_key(
        &mut self,
        key: CounterKey,
        self_id: u32,
        unit_price: f64,
        quantity: f64,
        timestamp: f64,
        seller_id: i64,
        town: Option<&str>,
        buyer_id: i64,
        first_price: Option<f64>,
    ) -> bool {
        if self_id == 0
            || self_id == ADENA_ITEM_ID
            || !(unit_price.is_finite() && unit_price > 0.0)
            || !(quantity.is_finite() && quantity > 0.0)
            || !timestamp.is_finite()
        {
            return false;
        }
        self.record_category_deal(key, unit_price, timestamp, first_price);
        self.record_item_deal_unchecked(self_id, unit_price, quantity, seller_id, buyer_id);
        if let Some(town_name) = town.filter(|s| !s.is_empty()) {
            self.record_town_deal_unchecked(key, town_name, timestamp);
        }
        true
    }

    fn record_category_deal(
        &mut self,
        key: CounterKey,
        unit_price: f64,
        timestamp: f64,
        first_price: Option<f64>,
    ) {
        let slot = &mut self.counters[key.index()];
        let counter = slot.get_or_insert_with(|| CounterState::new(timestamp));
        let elapsed = uptime_between(counter.at, timestamp, self.server_started_at);
        counter.rate = counter.rate * (-elapsed / HOUR_MS).exp() + 1.0;
        counter.at = timestamp;
        counter.deals += 1;

        if let Some(first) = first_price.filter(|f| f.is_finite() && *f > 0.0) {
            let value = (unit_price / first).ln();
            if value.is_finite() {
                counter.index = if counter.indexed {
                    counter.index + (value - counter.index) / (INDEX_DEALS as f64)
                } else {
                    value
                };
                counter.indexed = true;
                match counter.hour_at {
                    None => {
                        counter.hour_at = Some(timestamp);
                        counter.hour_index = counter.index;
                    }
                    Some(hour_at) => {
                        let span = uptime_between(hour_at, timestamp, self.server_started_at);
                        if span >= HOUR_MS {
                            let hours = span / HOUR_MS;
                            let step = (counter.index - counter.hour_index).abs() / hours;
                            counter.move_rate = Some(match counter.move_rate {
                                None => step,
                                Some(prev) => (prev + step) / 2.0,
                            });
                            self.mean_move = None;
                            counter.hour_at = Some(timestamp);
                            counter.hour_index = counter.index;
                        }
                    }
                }
            }
        }
    }

    /// Updates only the per-item 21-deal rolling ring buffer and units EMA.
    pub fn record_item_deal(
        &mut self,
        self_id: u32,
        unit_price: f64,
        quantity: f64,
        seller_id: i64,
        buyer_id: i64,
    ) -> bool {
        if self_id == 0
            || self_id == ADENA_ITEM_ID
            || !(unit_price.is_finite() && unit_price > 0.0)
            || !(quantity.is_finite() && quantity > 0.0)
        {
            return false;
        }
        self.record_item_deal_unchecked(self_id, unit_price, quantity, seller_id, buyer_id);
        true
    }

    fn record_item_deal_unchecked(
        &mut self,
        self_id: u32,
        unit_price: f64,
        quantity: f64,
        seller_id: i64,
        buyer_id: i64,
    ) {
        let item = self
            .items
            .entry(self_id)
            .or_insert_with(|| ItemDealsState::new(quantity));
        item.deals += 1;
        item.units += (quantity - item.units) / (INDEX_DEALS as f64);
        if item.prices.len() >= PRICES_KEPT {
            item.prices.pop_front();
            item.sellers.pop_front();
            item.buyers.pop_front();
        }
        item.prices.push_back(unit_price);
        item.sellers.push_back(seller_id);
        item.buyers.push_back(buyer_id);
        item.cached_evidence = None;
    }

    /// Updates only the per-town exponential deal rate tracker for `key`.
    pub fn record_town_deal(&mut self, key: CounterKey, town: &str, timestamp: f64) -> bool {
        if town.is_empty() || !timestamp.is_finite() {
            return false;
        }
        self.record_town_deal_unchecked(key, town, timestamp);
        true
    }

    fn record_town_deal_unchecked(&mut self, key: CounterKey, town: &str, timestamp: f64) {
        let by_town = &mut self.towns[key.index()];
        match by_town.get_mut(town) {
            Some(existing) => {
                let elapsed = uptime_between(existing.at, timestamp, self.server_started_at);
                existing.rate = existing.rate * (-elapsed / HOUR_MS).exp() + 1.0;
                existing.at = timestamp;
            }
            None => {
                by_town.insert(
                    town.to_string(),
                    TownRateState {
                        rate: 1.0,
                        at: timestamp,
                    },
                );
            }
        }
    }

    /// Reconciles durable per-item deal totals after bounded tail replay (`loadRows` in JS).
    pub fn apply_item_deal_totals(&mut self, totals: &[(u32, u64)]) {
        if totals.is_empty() {
            return;
        }
        for &(self_id, deals) in totals {
            if self_id == 0 || self_id == ADENA_ITEM_ID {
                continue;
            }
            let item = self
                .items
                .entry(self_id)
                .or_insert_with(|| ItemDealsState::new(1.0));
            item.deals = deals;
            item.cached_evidence = None;
        }
        for counter in self.counters.iter_mut().flatten() {
            counter.deals = 0;
        }
        let item_counts: Vec<(u32, u64)> = self.items.iter().map(|(&id, s)| (id, s.deals)).collect();
        for (self_id, deals) in item_counts {
            let key = self.classifier.counter_of(self_id);
            let slot = &mut self.counters[key.index()];
            let counter = slot.get_or_insert_with(|| CounterState::new(0.0));
            counter.deals += deals;
        }
    }

    /// Increments the public item-flow revision counter for `key`.
    #[inline]
    pub fn record_flow(&mut self, key: CounterKey) {
        self.flow_counts[key.index()] = self.flow_counts[key.index()].saturating_add(1);
    }

    /// Sets the public item-flow revision counter for `key`.
    #[inline]
    pub fn set_flow(&mut self, key: CounterKey, count: u64) {
        self.flow_counts[key.index()] = count;
    }

    /// Returns the current public item-flow count for `key`.
    #[inline]
    pub fn flow_count(&self, key: CounterKey) -> u64 {
        self.flow_counts[key.index()]
    }

    /// Reads a category counter's decayed `per_hour`, `deals`, `index`, and `move_rate` at `timestamp`.
    pub fn read_counter(&self, key: CounterKey, timestamp: f64) -> CounterView {
        match &self.counters[key.index()] {
            Some(kept) => compute_counter_view(key, kept, timestamp, self.server_started_at),
            None => CounterView {
                key: key.as_str(),
                deals: 0,
                per_hour: 0.0,
                index: None,
                move_rate: None,
            },
        }
    }

    /// Returns the market index of `key` (`None` before a deal with a first price).
    #[inline]
    pub fn index_of(&self, key: CounterKey) -> Option<f64> {
        self.counters[key.index()]
            .as_ref()
            .filter(|c| c.indexed)
            .map(|c| c.index)
    }

    /// Returns the counter's own measured hourly move, or `None` if unmeasured.
    #[inline]
    pub fn measured_move(&self, key: CounterKey) -> Option<f64> {
        self.counters[key.index()]
            .as_ref()
            .and_then(|c| c.move_rate)
    }

    fn compute_mean_move(&self) -> f64 {
        let mut sum = 0.0;
        let mut count = 0_usize;
        for counter in self.counters.iter().flatten() {
            if let Some(mv) = counter.move_rate {
                sum += mv;
                count += 1;
            }
        }
        if count > 0 {
            sum / (count as f64)
        } else {
            STARTING_MOVE
        }
    }

    /// Returns `true` when `mean_move` is currently cached (no hourly move change since last read).
    #[inline]
    pub fn has_cached_mean_move(&self) -> bool {
        self.mean_move.is_some()
    }

    /// Returns the cached mean of measured counter moves (or `STARTING_MOVE`), recomputing if stale.
    pub fn mean_move(&mut self) -> f64 {
        if let Some(cached) = self.mean_move {
            return cached;
        }
        let mean = self.compute_mean_move();
        self.mean_move = Some(mean);
        mean
    }

    /// Returns the hourly move of `key`: its own if measured, else cached `mean_move`, else `STARTING_MOVE`.
    pub fn move_of(&mut self, key: CounterKey) -> f64 {
        if let Some(own) = self.measured_move(key) {
            return own;
        }
        self.mean_move()
    }

    /// Read-only variant of [`move_of`](Self::move_of) that uses the cached `mean_move` if present.
    pub fn move_of_readonly(&self, key: CounterKey) -> f64 {
        if let Some(own) = self.measured_move(key) {
            return own;
        }
        self.mean_move.unwrap_or_else(|| self.compute_mean_move())
    }

    /// Invalidates the cached `mean_move` (matching `MarketCounters.movesChanged`).
    #[inline]
    pub fn moves_changed(&mut self) {
        self.mean_move = None;
    }

    /// Returns all towns with deals for `key`, with decayed buyers-per-hour at `timestamp`.
    pub fn town_demand(&self, key: CounterKey, timestamp: f64) -> Vec<TownDemandView> {
        compute_town_demand(&self.towns[key.index()], timestamp, self.server_started_at)
    }

    /// Returns the decayed buyers-per-hour for a single `(key, town)` at `timestamp` (`0.0` if absent).
    pub fn town_rate(&self, key: CounterKey, town: &str, timestamp: f64) -> f64 {
        match self.towns[key.index()].get(town) {
            Some(state) => {
                let elapsed = if timestamp.is_finite() {
                    uptime_between(state.at, timestamp, self.server_started_at)
                } else {
                    0.0
                };
                state.rate * (-elapsed / HOUR_MS).exp()
            }
            None => 0.0,
        }
    }

    /// Returns an item's deal count, EMA units per deal, and last `PRICES_KEPT` deals (oldest first).
    pub fn item_deals(&self, self_id: u32) -> ItemDealsView {
        match self.items.get(&self_id) {
            Some(item) => item.to_view(),
            None => ItemDealsView::empty(),
        }
    }

    /// Returns cached `(deals, log_median)` price evidence for `self_id`, computing and caching on miss.
    pub fn item_price_evidence(&mut self, self_id: u32) -> ItemPriceEvidence {
        let Some(item) = self.items.get_mut(&self_id) else {
            return ItemPriceEvidence::empty();
        };
        let kept = item.prices.len();
        if let Some((cached_deals, cached_kept, cached_log)) = item.cached_evidence {
            if cached_deals == item.deals && cached_kept == kept {
                return ItemPriceEvidence {
                    deals: item.deals,
                    log_median: cached_log,
                };
            }
        }
        let log_median = item.compute_log_median();
        item.cached_evidence = Some((item.deals, kept, log_median));
        ItemPriceEvidence {
            deals: item.deals,
            log_median,
        }
    }

    /// Read-only variant of [`item_price_evidence`](Self::item_price_evidence).
    pub fn item_price_evidence_readonly(&self, self_id: u32) -> ItemPriceEvidence {
        let Some(item) = self.items.get(&self_id) else {
            return ItemPriceEvidence::empty();
        };
        let kept = item.prices.len();
        if let Some((cached_deals, cached_kept, cached_log)) = item.cached_evidence {
            if cached_deals == item.deals && cached_kept == kept {
                return ItemPriceEvidence {
                    deals: item.deals,
                    log_median: cached_log,
                };
            }
        }
        ItemPriceEvidence {
            deals: item.deals,
            log_median: item.compute_log_median(),
        }
    }

    /// Returns `<resets>.<deals>` revision token for `key`.
    #[inline]
    pub fn revision_of(&self, key: CounterKey) -> String {
        let deals = self.counters[key.index()]
            .as_ref()
            .map(|c| c.deals)
            .unwrap_or(0);
        format!("{}.{}", self.resets, deals)
    }

    /// Returns `<deals>:<flow>` meeting revision token for `key`.
    #[inline]
    pub fn meeting_revision_of(&self, key: CounterKey) -> String {
        let deals = self.counters[key.index()]
            .as_ref()
            .map(|c| c.deals)
            .unwrap_or(0);
        let flow = self.flow_counts[key.index()];
        format!("{}:{}", deals, flow)
    }

    /// Returns the number of `reset` / snapshot-reload epochs seen by this engine.
    #[inline]
    pub fn resets(&self) -> u64 {
        self.resets
    }

    /// Exports one category counter snapshot row matching JS `counterRow` rounding.
    pub fn counter_snapshot(&self, key: CounterKey) -> Option<CounterSnapshotRow> {
        self.counters[key.index()]
            .as_ref()
            .map(|c| CounterSnapshotRow {
                key: key.as_str().to_string(),
                deals: c.deals,
                rate: round_decimals(c.rate, 1000.0),
                at: c.at,
                index: round_decimals(c.index, 10_000.0),
                indexed: c.indexed,
                move_rate: c.move_rate.map(|m| round_decimals(m, 10_000.0)),
            })
    }

    /// Exports all populated category counter snapshot rows in canonical order.
    pub fn counters_snapshot(&self) -> Vec<CounterSnapshotRow> {
        let mut rows = Vec::new();
        for idx in 0..24 {
            if let Some(key) = CounterKey::from_index(idx) {
                if let Some(row) = self.counter_snapshot(key) {
                    rows.push(row);
                }
            }
        }
        rows
    }

    /// Replaces all category counters from a mirror snapshot and bumps `resets`.
    pub fn load_counters_snapshot(&mut self, rows: &[CounterSnapshotRow]) {
        self.resets += 1;
        self.mean_move = None;
        self.counters = std::array::from_fn(|_| None);
        for row in rows {
            self.apply_counter_row_inner(row);
        }
    }

    /// Applies a single counter snapshot row (`c:<key>`), invalidating `mean_move`.
    pub fn apply_counter_row(&mut self, row: CounterSnapshotRow) -> bool {
        self.apply_counter_row_inner(&row)
    }

    fn apply_counter_row_inner(&mut self, row: &CounterSnapshotRow) -> bool {
        let Some((key, state)) = parse_counter_snapshot(row) else {
            return false;
        };
        self.counters[key.index()] = Some(state);
        self.mean_move = None;
        true
    }

    /// Exports one item snapshot row matching JS `itemRow` rounding.
    pub fn item_snapshot(&self, self_id: u32) -> Option<ItemSnapshotRow> {
        self.items.get(&self_id).map(|item| ItemSnapshotRow {
            self_id,
            deals: item.deals,
            units: round_decimals(item.units, 100.0),
            prices: item.prices.iter().copied().collect(),
            sellers: item.sellers.iter().copied().collect(),
            buyers: item.buyers.iter().copied().collect(),
        })
    }

    /// Exports all item snapshot rows sorted by `self_id`.
    pub fn items_snapshot(&self) -> Vec<ItemSnapshotRow> {
        let mut ids: Vec<u32> = self.items.keys().copied().collect();
        ids.sort_unstable();
        ids.into_iter()
            .filter_map(|id| self.item_snapshot(id))
            .collect()
    }

    /// Replaces all item price tails from a mirror snapshot.
    pub fn load_items_snapshot(&mut self, rows: &[ItemSnapshotRow]) {
        self.items.clear();
        for row in rows {
            self.apply_item_row_inner(row);
        }
    }

    /// Applies a single item snapshot row (`i:<selfId>`).
    pub fn apply_item_row(&mut self, row: ItemSnapshotRow) -> bool {
        self.apply_item_row_inner(&row)
    }

    fn apply_item_row_inner(&mut self, row: &ItemSnapshotRow) -> bool {
        let Some(state) = parse_item_snapshot(row) else {
            return false;
        };
        self.items.insert(row.self_id, state);
        true
    }

    /// Exports one town-rate snapshot row matching JS `townRow` rounding.
    pub fn town_snapshot(&self, key: CounterKey) -> Option<TownSnapshotRow> {
        let by_town = &self.towns[key.index()];
        if by_town.is_empty() {
            return None;
        }
        let entries = by_town
            .iter()
            .map(|(town, state)| TownRateEntry {
                town: town.clone(),
                rate: round_decimals(state.rate, 1000.0),
                at: state.at,
            })
            .collect();
        Some(TownSnapshotRow {
            key: key.as_str().to_string(),
            entries,
        })
    }

    /// Exports all populated town-rate snapshot rows in canonical counter order.
    pub fn towns_snapshot(&self) -> Vec<TownSnapshotRow> {
        let mut rows = Vec::new();
        for idx in 0..24 {
            if let Some(key) = CounterKey::from_index(idx) {
                if let Some(row) = self.town_snapshot(key) {
                    rows.push(row);
                }
            }
        }
        rows
    }

    /// Replaces all town rates from a mirror snapshot.
    pub fn load_towns_snapshot(&mut self, rows: &[TownSnapshotRow]) {
        for by_town in &mut self.towns {
            by_town.clear();
        }
        for row in rows {
            self.apply_town_row_inner(row);
        }
    }

    /// Applies a single town-rate snapshot row (`t:<key>`).
    pub fn apply_town_row(&mut self, row: TownSnapshotRow) -> bool {
        self.apply_town_row_inner(&row)
    }

    fn apply_town_row_inner(&mut self, row: &TownSnapshotRow) -> bool {
        let Some((key, by_town)) = parse_town_snapshot(row) else {
            return false;
        };
        self.towns[key.index()] = by_town;
        true
    }

    /// Exports all 24 flow count rows in canonical order.
    pub fn flows_snapshot(&self) -> Vec<FlowSnapshotRow> {
        let mut rows = Vec::with_capacity(24);
        for (idx, &count) in self.flow_counts.iter().enumerate() {
            if let Some(key) = CounterKey::from_index(idx) {
                rows.push(FlowSnapshotRow {
                    key: key.as_str().to_string(),
                    count,
                });
            }
        }
        rows
    }

    /// Replaces flow counts from a mirror snapshot.
    pub fn load_flows_snapshot(&mut self, rows: &[FlowSnapshotRow]) {
        self.flow_counts = [0; 24];
        for row in rows {
            self.apply_flow_row_inner(row);
        }
    }

    /// Applies a single flow snapshot row (`f:<key>`).
    pub fn apply_flow_row(&mut self, row: FlowSnapshotRow) -> bool {
        self.apply_flow_row_inner(&row)
    }

    fn apply_flow_row_inner(&mut self, row: &FlowSnapshotRow) -> bool {
        let Some(key) = CounterKey::parse(&row.key) else {
            return false;
        };
        self.flow_counts[key.index()] = row.count;
        true
    }

    /// Exports a full snapshot of counters, items, towns, and flows.
    pub fn export_snapshot(&self) -> MarketCountersSnapshot {
        MarketCountersSnapshot {
            counters: self.counters_snapshot(),
            items: self.items_snapshot(),
            towns: self.towns_snapshot(),
            flows: self.flows_snapshot(),
        }
    }

    /// Replaces all dynamic state from a full snapshot and bumps `resets`.
    pub fn load_snapshot(&mut self, snapshot: &MarketCountersSnapshot) {
        self.load_counters_snapshot(&snapshot.counters);
        self.load_items_snapshot(&snapshot.items);
        self.load_towns_snapshot(&snapshot.towns);
        self.load_flows_snapshot(&snapshot.flows);
    }

    /// Clears all counter, item, town, and flow state (preserving static catalog) and bumps `resets`.
    pub fn reset(&mut self) {
        self.resets += 1;
        self.mean_move = None;
        self.counters = std::array::from_fn(|_| None);
        self.items.clear();
        for by_town in &mut self.towns {
            by_town.clear();
        }
        self.flow_counts = [0; 24];
    }
}

#[derive(Debug, Clone, PartialEq)]
struct TradeDemandTownState {
    units: f64,
    arrivals: f64,
    at: f64,
}

#[derive(Debug, Clone, PartialEq)]
struct TradeDemandItemState {
    deals: u64,
    towns: BTreeMap<String, TradeDemandTownState>,
}

/// Serializable per-town aggregate inside `TradeDemandRow`.
#[derive(Debug, Clone, PartialEq)]
pub struct TradeDemandTownRow {
    pub town: String,
    pub units: f64,
    pub arrivals: f64,
    pub at: f64,
}

/// Serializable public item trade-demand row (`h:<selfId>`).
#[derive(Debug, Clone, PartialEq)]
pub struct TradeDemandRow {
    pub self_id: u32,
    pub deals: u64,
    pub towns: Vec<TradeDemandTownRow>,
}

/// Decayed observed trade demand for one town.
#[derive(Debug, Clone, PartialEq)]
pub struct ObservedTownDemand {
    pub town: String,
    pub units: f64,
    pub arrivals: f64,
}

/// Observed trade-demand evidence for an item at a timestamp (`MarketTradeDemand.observed`).
#[derive(Debug, Clone, PartialEq)]
pub struct ObservedTradeDemand {
    pub revision: u64,
    pub towns: Vec<ObservedTownDemand>,
}

/// Conservative half-window item trade-demand forecast (`MarketTradeDemand.forecast`).
#[derive(Debug, Clone, PartialEq)]
pub struct TradeForecast {
    pub known: bool,
    pub self_id: u32,
    pub enchant: i32,
    pub town: Option<String>,
    pub origin: &'static str,
    pub authority_self_id: u32,
    pub authority_revision: u64,
    pub applicable_units: u64,
    pub arrivals_per_hour: f64,
    pub delay_hours: f64,
    pub observed_at: f64,
    pub availability_from: f64,
    pub availability_until: f64,
    pub guaranteed: bool,
    pub repeatable: bool,
}

/// Replay receipt input for [`TradeDemandEngine::load`] and [`TradeDemandEngine::load_replay_window`].
#[derive(Debug, Clone, PartialEq)]
pub struct TradeDemandReceipt {
    pub self_id: u32,
    pub quantity: f64,
    pub town: String,
    pub occurred_at: f64,
    pub enchant: Option<i32>,
}

fn trade_demand_window_ms(supply_scale: f64) -> Option<f64> {
    if !supply_scale.is_finite() || supply_scale <= 0.0 {
        return None;
    }
    let window = HOUR_MS / supply_scale;
    if window.is_finite() && window > 0.0 {
        Some(window)
    } else {
        None
    }
}

fn parse_trade_demand_row(row: &TradeDemandRow) -> Option<(u32, TradeDemandItemState)> {
    if row.self_id == 0 || row.self_id == ADENA_ITEM_ID {
        return None;
    }
    let mut towns = BTreeMap::new();
    for entry in &row.towns {
        if !entry.town.is_empty()
            && entry.units.is_finite()
            && entry.arrivals.is_finite()
            && entry.at.is_finite()
        {
            towns.insert(
                entry.town.clone(),
                TradeDemandTownState {
                    units: entry.units,
                    arrivals: entry.arrivals,
                    at: entry.at,
                },
            );
        }
    }
    Some((
        row.self_id,
        TradeDemandItemState {
            deals: row.deals,
            towns,
        },
    ))
}

fn observed_item_demand(
    self_id: u32,
    item: &TradeDemandItemState,
    timestamp: f64,
    server_started_at: f64,
    window: f64,
) -> Option<ObservedTradeDemand> {
    if self_id == 0 || self_id == ADENA_ITEM_ID || !timestamp.is_finite() || item.deals < 2 {
        return None;
    }
    let mut towns = Vec::new();
    for (town, state) in &item.towns {
        let decay = (-uptime_between(state.at, timestamp, server_started_at) / window).exp();
        let units = state.units * decay;
        let arrivals = state.arrivals * decay;
        if units >= 1.0 && arrivals >= 0.1 {
            towns.push(ObservedTownDemand {
                town: town.clone(),
                units,
                arrivals,
            });
        }
    }
    Some(ObservedTradeDemand {
        revision: item.deals,
        towns,
    })
}

fn forecast_from_observed(
    self_id: u32,
    evidence: &ObservedTradeDemand,
    town: Option<&str>,
    timestamp: f64,
    window: f64,
) -> Option<TradeForecast> {
    let filter_town = town.filter(|s| !s.is_empty());
    let mut units = 0.0;
    let mut arrivals = 0.0;
    for entry in &evidence.towns {
        if filter_town.is_none_or(|t| entry.town == t) {
            units += entry.units;
            arrivals += entry.arrivals;
        }
    }
    let applicable = (units / 2.0).floor();
    if !applicable.is_finite() || applicable <= 0.0 {
        return None;
    }
    let window_hours = window / HOUR_MS;
    Some(TradeForecast {
        known: true,
        self_id,
        enchant: 0,
        town: filter_town.map(str::to_string),
        origin: "public_item_trades",
        authority_self_id: self_id,
        authority_revision: evidence.revision,
        applicable_units: applicable as u64,
        arrivals_per_hour: arrivals / window_hours,
        delay_hours: window_hours / 2.0,
        observed_at: timestamp,
        availability_from: timestamp,
        availability_until: timestamp,
        guaranteed: false,
        repeatable: false,
    })
}

/// Statelessly computes a conservative half-window trade-demand forecast from a mirror row.
pub fn forecast_trade_demand_row(
    row: &TradeDemandRow,
    town: Option<&str>,
    timestamp: f64,
    server_started_at: f64,
    supply_scale: f64,
) -> Option<TradeForecast> {
    let (self_id, item) = parse_trade_demand_row(row)?;
    let window = trade_demand_window_ms(supply_scale)?;
    let evidence = observed_item_demand(self_id, &item, timestamp, server_started_at, window)?;
    forecast_from_observed(self_id, &evidence, town, timestamp, window)
}

/// Statelessly lists towns with active observed trade demand from a mirror row.
pub fn towns_trade_demand_row(
    row: &TradeDemandRow,
    timestamp: f64,
    server_started_at: f64,
    supply_scale: f64,
) -> Vec<String> {
    let Some((self_id, item)) = parse_trade_demand_row(row) else {
        return Vec::new();
    };
    let Some(window) = trade_demand_window_ms(supply_scale) else {
        return Vec::new();
    };
    observed_item_demand(self_id, &item, timestamp, server_started_at, window)
        .map(|obs| obs.towns.into_iter().map(|t| t.town).collect())
        .unwrap_or_default()
}

/// Thread-local stateful public item trade-demand engine (`MarketTradeDemand.js`).
#[derive(Debug, Clone)]
pub struct TradeDemandEngine {
    server_started_at: f64,
    supply_scale: f64,
    history: HashMap<u32, TradeDemandItemState>,
}

impl Default for TradeDemandEngine {
    fn default() -> Self {
        Self::new(f64::NEG_INFINITY, DEFAULT_SUPPLY_SCALE)
    }
}

impl TradeDemandEngine {
    /// Creates a new `TradeDemandEngine` with `server_started_at` and `supply_scale` (`1.0` at x50).
    pub fn new(server_started_at: f64, supply_scale: f64) -> Self {
        let valid_scale = if supply_scale.is_finite() && supply_scale > 0.0 {
            supply_scale
        } else {
            DEFAULT_SUPPLY_SCALE
        };
        Self {
            server_started_at,
            supply_scale: valid_scale,
            history: HashMap::new(),
        }
    }

    /// Updates the `server_started_at` uptime boundary.
    #[inline]
    pub fn set_server_started_at(&mut self, server_started_at: f64) {
        self.server_started_at = server_started_at;
    }

    /// Returns the configured `server_started_at` uptime boundary.
    #[inline]
    pub fn server_started_at(&self) -> f64 {
        self.server_started_at
    }

    /// Updates `supply_scale` (`RateScale.supplyScale()`, i.e. `dropRate / 50.0`).
    #[inline]
    pub fn set_supply_scale(&mut self, supply_scale: f64) {
        if supply_scale.is_finite() && supply_scale > 0.0 {
            self.supply_scale = supply_scale;
        }
    }

    /// Returns the current `supply_scale`.
    #[inline]
    pub fn supply_scale(&self) -> f64 {
        self.supply_scale
    }

    /// Trade-demand decay window in ms (`HOUR_MS / supply_scale`).
    #[inline]
    pub fn window_ms(&self) -> f64 {
        HOUR_MS / self.supply_scale
    }

    /// Startup receipt replay window in ms (`24 * window_ms()`).
    #[inline]
    pub fn replay_ms(&self) -> f64 {
        24.0 * self.window_ms()
    }

    /// Records a completed public purchase of plain (`enchant == Some(0)`) stock in a canonical town.
    /// Returns the updated `TradeDemandRow`, or `None` if rejected by validation guards.
    pub fn deal(
        &mut self,
        self_id: u32,
        quantity: f64,
        town: &str,
        timestamp: f64,
        enchant: Option<i32>,
    ) -> Option<TradeDemandRow> {
        self.observe(self_id, quantity, town, timestamp, enchant)
            .then(|| Self::build_row(self_id, &self.history[&self_id]))
    }

    /// Apply one receipt without materializing all towns for the item's subscribers.
    pub fn observe(
        &mut self,
        self_id: u32,
        quantity: f64,
        town: &str,
        timestamp: f64,
        enchant: Option<i32>,
    ) -> bool {
        if self_id == 0
            || self_id == ADENA_ITEM_ID
            || !is_valid_town(town)
            || !is_safe_positive_int(quantity)
            || !timestamp.is_finite()
            || enchant != Some(0)
        {
            return false;
        }
        let window = self.window_ms();
        if !window.is_finite() || window <= 0.0 {
            return false;
        }

        let item = self
            .history
            .entry(self_id)
            .or_insert_with(|| TradeDemandItemState {
                deals: 0,
                towns: BTreeMap::new(),
            });

        if let Some(prev) = item.towns.get_mut(town) {
            let at = prev.at.max(timestamp);
            let decay = (-uptime_between(prev.at, at, self.server_started_at) / window).exp();
            let receipt_decay =
                (-uptime_between(timestamp, at, self.server_started_at) / window).exp();
            prev.units = prev.units * decay + quantity * receipt_decay;
            prev.arrivals = prev.arrivals * decay + receipt_decay;
            prev.at = at;
        } else {
            item.towns.insert(
                town.to_string(),
                TradeDemandTownState {
                    units: quantity,
                    arrivals: 1.0,
                    at: timestamp,
                },
            );
        }
        item.deals = item.deals.saturating_add(1);
        true
    }

    fn build_row(self_id: u32, item: &TradeDemandItemState) -> TradeDemandRow {
        let towns = item
            .towns
            .iter()
            .map(|(town, state)| TradeDemandTownRow {
                town: town.clone(),
                units: state.units,
                arrivals: state.arrivals,
                at: state.at,
            })
            .collect();
        TradeDemandRow {
            self_id,
            deals: item.deals,
            towns,
        }
    }

    /// Returns the snapshot row for `self_id`, if present.
    pub fn row(&self, self_id: u32) -> Option<TradeDemandRow> {
        self.history
            .get(&self_id)
            .map(|item| Self::build_row(self_id, item))
    }

    /// Exports all item trade-demand rows sorted by `self_id`.
    pub fn export(&self) -> Vec<TradeDemandRow> {
        let mut ids: Vec<u32> = self.history.keys().copied().collect();
        ids.sort_unstable();
        ids.into_iter()
            .filter_map(|id| self.history.get(&id).map(|item| Self::build_row(id, item)))
            .collect()
    }

    /// Observes active town demand at `timestamp` (`deals >= 2` and decayed `units >= 1`, `arrivals >= 0.1`).
    pub fn observed(&self, self_id: u32, timestamp: f64) -> Option<ObservedTradeDemand> {
        let item = self.history.get(&self_id)?;
        let window = trade_demand_window_ms(self.supply_scale)?;
        observed_item_demand(self_id, item, timestamp, self.server_started_at, window)
    }

    /// Produces a conservative half-window demand forecast for `self_id` (optionally filtered to `town`).
    pub fn forecast(
        &self,
        self_id: u32,
        town: Option<&str>,
        timestamp: f64,
    ) -> Option<TradeForecast> {
        let window = trade_demand_window_ms(self.supply_scale)?;
        let evidence = self.observed(self_id, timestamp)?;
        forecast_from_observed(self_id, &evidence, town, timestamp, window)
    }

    /// Lists towns with active observed trade demand for `self_id` at `timestamp`.
    pub fn towns(&self, self_id: u32, timestamp: f64) -> Vec<String> {
        self.observed(self_id, timestamp)
            .map(|obs| obs.towns.into_iter().map(|t| t.town).collect())
            .unwrap_or_default()
    }

    /// Replays receipts in the provided slice order (`MarketTradeDemand.load`).
    pub fn load(&mut self, receipts: &[TradeDemandReceipt]) {
        for receipt in receipts {
            self.deal(
                receipt.self_id,
                receipt.quantity,
                &receipt.town,
                receipt.occurred_at,
                receipt.enchant,
            );
        }
    }

    /// Resets and replays only receipts within `latest - replay_ms()`, sorted by `occurred_at`.
    pub fn load_replay_window(&mut self, receipts: &[TradeDemandReceipt]) {
        self.reset();
        let latest = receipts
            .iter()
            .filter(|r| r.occurred_at.is_finite())
            .map(|r| r.occurred_at)
            .fold(0.0_f64, f64::max);
        let cutoff = latest - self.replay_ms();
        let mut window_receipts: Vec<&TradeDemandReceipt> = receipts
            .iter()
            .filter(|r| r.occurred_at.is_finite() && r.occurred_at >= cutoff)
            .collect();
        window_receipts.sort_by(|a, b| a.occurred_at.total_cmp(&b.occurred_at));
        for receipt in window_receipts {
            self.deal(
                receipt.self_id,
                receipt.quantity,
                &receipt.town,
                receipt.occurred_at,
                receipt.enchant,
            );
        }
    }

    /// Replaces internal history from mirror snapshot rows.
    pub fn load_snapshot(&mut self, rows: &[TradeDemandRow]) {
        self.history.clear();
        for row in rows {
            self.apply_row_inner(row);
        }
    }

    /// Applies a single `TradeDemandRow` mirror update (`h:<selfId>`).
    pub fn apply_row(&mut self, row: TradeDemandRow) -> bool {
        self.apply_row_inner(&row)
    }

    fn apply_row_inner(&mut self, row: &TradeDemandRow) -> bool {
        let Some((self_id, state)) = parse_trade_demand_row(row) else {
            return false;
        };
        self.history.insert(self_id, state);
        true
    }

    /// Prunes decayed `(self_id, town)` entries whose `units < 1.0` or `arrivals < 0.1` at `timestamp`.
    /// Returns the number of town entries removed.
    pub fn prune(&mut self, timestamp: f64) -> usize {
        self.prune_with(timestamp, |_| {})
    }

    /// Reports only changed IDs so a checkpoint can also remove stale
    /// demand from disk without copying the entire catalogue.
    pub fn prune_with(&mut self, timestamp: f64, mut removed_from: impl FnMut(u32)) -> usize {
        if !timestamp.is_finite() {
            return 0;
        }
        let window = self.window_ms();
        if !window.is_finite() || window <= 0.0 {
            return 0;
        }
        let mut removed = 0_usize;
        let started_at = self.server_started_at;
        self.history.retain(|&id, item| {
            let before = item.towns.len();
            item.towns.retain(|_, state| {
                let decay = (-uptime_between(state.at, timestamp, started_at) / window).exp();
                state.units * decay >= 1.0 && state.arrivals * decay >= 0.1
            });
            if before != item.towns.len() {
                removed_from(id);
                removed += before - item.towns.len();
            }
            !item.towns.is_empty()
        });
        removed
    }

    /// Clears all observed trade-demand history.
    #[inline]
    pub fn reset(&mut self) {
        self.history.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    fn item(self_id: u32, name: &str, kind: &str, has_slot: bool, rank: Option<&str>) -> ItemDescriptor {
        ItemDescriptor {
            self_id,
            name: name.to_string(),
            kind: kind.to_string(),
            has_slot,
            rank: rank.map(str::to_string),
        }
    }

    fn recipe(recipe_item_id: u32, product_id: u32, material_ids: &[u32]) -> RecipeDescriptor {
        RecipeDescriptor {
            recipe_item_id,
            product_id,
            material_ids: material_ids.to_vec(),
        }
    }

    #[test]
    fn counter_keys_and_grades_cover_all_24_combinations() {
        assert_eq!(COUNTER_KEYS.len(), 24);
        assert_eq!(COUNTER_ROW_KEYS.len(), 24);
        let mut idx = 0;
        for kind in CounterKind::ALL {
            for grade in Grade::ALL {
                let key = CounterKey::new(kind, grade);
                assert_eq!(key.index(), idx);
                assert_eq!(CounterKey::from_index(idx), Some(key));
                assert_eq!(key.as_str(), COUNTER_KEYS[idx]);
                assert_eq!(key.row_key(), COUNTER_ROW_KEYS[idx]);
                assert_eq!(CounterKey::parse(key.as_str()), Some(key));
                assert_eq!(CounterKey::parse(key.row_key()), Some(key));
                idx += 1;
            }
        }
        assert_eq!(CounterKey::from_index(24), None);
        assert_eq!(CounterKey::parse("invalid d"), None);
        assert_eq!(CounterKey::parse("gear x"), None);
    }

    #[test]
    fn grade_in_name_matches_js_regex_semantics() {
        assert_eq!(grade_in_name("Soulshot: D-Grade"), Grade::D);
        assert_eq!(grade_in_name("Spiritshot: C-grade"), Grade::C);
        assert_eq!(grade_in_name("Blessed Spiritshot: B Grade"), Grade::B);
        assert_eq!(grade_in_name("Crystal: A-Grade"), Grade::A);
        assert_eq!(grade_in_name("Crystal: SGrade"), Grade::S);
        assert_eq!(grade_in_name("Gemstone D"), Grade::D);
        assert_eq!(grade_in_name("Gemstone C"), Grade::C);
        assert_eq!(grade_in_name("Gemstone B"), Grade::B);
        assert_eq!(grade_in_name("Gemstone A"), Grade::A);
        assert_eq!(grade_in_name("Gemstone S"), Grade::S);
        assert_eq!(grade_in_name("Soulshot: No Grade"), Grade::None);
        assert_eq!(grade_in_name("Dark Crystal"), Grade::None);
        assert_eq!(grade_in_name("Scroll: Enchant Weapon (D)"), Grade::None);
        assert_eq!(grade_in_name("D_Grade"), Grade::None);
        assert_eq!(grade_in_name("S-Grade D-Grade"), Grade::S);
        assert_eq!(grade_in_name("A"), Grade::A);
        assert_eq!(grade_in_name("Sword:B"), Grade::B);
        assert_eq!(grade_in_name(""), Grade::None);
    }

    #[test]
    fn item_classifier_covers_every_category_and_grade() {
        let items = vec![
            // Gear across all 6 grades (weapons, armor, jewelry -> has_slot = true)
            item(1, "Short Sword", "Weapon.Sword", true, Some("none")),
            item(123, "Saber", "Weapon.Sword", true, Some("d")),
            item(76, "Sword of Delusion", "Weapon.Sword", true, Some("c")),
            item(2500, "Dark Legion's Edge", "Weapon.Sword", true, Some("a")),
            item(356, "Full Plate Armor", "Armor.Heavy", true, Some("c")),
            item(2392, "Avadon Leather Armor", "Armor.Light", true, Some("b")),
            item(6379, "Draconic Leather Armor", "Armor.Light", true, Some("s")),
            item(9001, "Ring of Weird", "Armor.Ring", true, Some("invalid_rank")),
            // Shots across all 6 grades
            item(1835, "Soulshot: No Grade", "Other.Shot", false, None),
            item(1463, "Soulshot: D-Grade", "Other.Shot", false, None),
            item(1464, "Soulshot: C-Grade", "Other.Shot", false, None),
            item(1465, "Soulshot: B-Grade", "Other.Shot", false, None),
            item(1466, "Soulshot: A-Grade", "Other.Shot", false, None),
            item(1467, "Soulshot: S-Grade", "Other.Shot", false, None),
            // Recipes (grade comes from product rank or product name)
            item(1804, "Recipe: Soulshot: D-Grade", "Other.Recipe", false, None),
            item(1805, "Recipe: Soulshot: C-Grade", "Other.Recipe.Dwarven", false, None),
            item(2275, "Recipe: Saber", "Other.Recipe", false, None),
            item(2276, "Recipe: Avadon", "Other.Recipe", false, None),
            item(2277, "Recipe: Dark Legion", "Other.Recipe", false, None),
            item(2278, "Recipe: Draconic", "Other.Recipe", false, None),
            item(2279, "Recipe: Short Sword", "Other.Recipe", false, None),
            item(2280, "Recipe: Missing Product", "Other.Recipe", false, None),
            // Crystals & Gemstones
            item(1458, "Crystal: D-Grade", "Other.Material", false, None),
            item(1459, "Crystal: C-Grade", "Other.Material", false, None),
            item(1460, "Crystal: B-Grade", "Other.Material", false, None),
            item(1461, "Crystal: A-Grade", "Other.Material", false, None),
            item(1462, "Crystal: S-Grade", "Other.Material", false, None),
            item(2130, "Gemstone D", "Other.Material", false, None),
            item(2131, "Gemstone C", "Other.Material", false, None),
            item(2132, "Gemstone B", "Other.Material", false, None),
            item(2133, "Gemstone A", "Other.Material", false, None),
            item(2134, "Gemstone S", "Other.Material", false, None),
            // Keymats / parts (single-grade vs shared vs generic material)
            item(4001, "Moonstone Earring Wire", "Other.Material", false, None),
            item(4002, "Draconic Leather Armor Part", "Other.Material", false, None),
            item(1864, "Stem", "Other.Material", false, None),
            item(1872, "Animal Bone", "Other.Material", false, None),
            // Enchants, Scrolls, Spellbooks, Dyes (all fall into material none)
            item(955, "Scroll: Enchant Weapon (D)", "Other.Enchant", false, None),
            item(736, "Scroll of Escape", "Other.Scroll", false, None),
            item(1050, "Spellbook: Aura Burn", "Other.Spellbook", false, None),
            item(4595, "Greater Dye of STR <Str+4 Con-4>", "Other.Dye", false, None),
        ];
        let recipes = vec![
            recipe(1804, 1463, &[1458, 1872]),
            recipe(1805, 1464, &[1459, 1864]),
            recipe(2275, 123, &[1864, 1872]),
            recipe(2276, 2392, &[4001]),
            recipe(2277, 2500, &[]),
            recipe(2278, 6379, &[4002]),
            recipe(2279, 1, &[1864]),
            // Note: recipe 2280 intentionally missing from RecipeDescriptor list -> falls back to material none
        ];

        let mut clf = ItemClassifier::from_catalog(&items, &recipes);
        assert_eq!(clf.counter_of_str(1), "gear none");
        assert_eq!(clf.counter_of_str(123), "gear d");
        assert_eq!(clf.counter_of_str(76), "gear c");
        assert_eq!(clf.counter_of_str(2392), "gear b");
        assert_eq!(clf.counter_of_str(2500), "gear a");
        assert_eq!(clf.counter_of_str(6379), "gear s");
        assert_eq!(clf.counter_of_str(9001), "gear none");

        assert_eq!(clf.counter_of_str(1835), "shot none");
        assert_eq!(clf.counter_of_str(1463), "shot d");
        assert_eq!(clf.counter_of_str(1464), "shot c");
        assert_eq!(clf.counter_of_str(1465), "shot b");
        assert_eq!(clf.counter_of_str(1466), "shot a");
        assert_eq!(clf.counter_of_str(1467), "shot s");

        assert_eq!(clf.counter_of_str(2279), "recipe none");
        assert_eq!(clf.counter_of_str(1804), "recipe d");
        assert_eq!(clf.counter_of_str(1805), "recipe c");
        assert_eq!(clf.counter_of_str(2275), "recipe d");
        assert_eq!(clf.counter_of_str(2276), "recipe b");
        assert_eq!(clf.counter_of_str(2277), "recipe a");
        assert_eq!(clf.counter_of_str(2278), "recipe s");
        assert_eq!(clf.counter_of_str(2280), "material none");

        assert_eq!(clf.counter_of_str(1458), "material d");
        assert_eq!(clf.counter_of_str(1459), "material c");
        assert_eq!(clf.counter_of_str(1460), "material b");
        assert_eq!(clf.counter_of_str(1461), "material a");
        assert_eq!(clf.counter_of_str(1462), "material s");
        assert_eq!(clf.counter_of_str(2130), "material d");
        assert_eq!(clf.counter_of_str(2131), "material c");
        assert_eq!(clf.counter_of_str(2132), "material b");
        assert_eq!(clf.counter_of_str(2133), "material a");
        assert_eq!(clf.counter_of_str(2134), "material s");

        // Keymats: 4001 only in recipe 2276 (B), 4002 only in recipe 2278 (S),
        // 1872 only in D-grade recipes (1804, 2275 -> material d), 1864 shared across C/D/None -> material none.
        assert_eq!(clf.counter_of_str(4001), "material b");
        assert_eq!(clf.counter_of_str(4002), "material s");
        assert_eq!(clf.counter_of_str(1864), "material none");
        assert_eq!(clf.counter_of_str(1872), "material d");

        // Enchants, scrolls, spellbooks, dyes
        assert_eq!(clf.counter_of_str(955), "material none");
        assert_eq!(clf.counter_of_str(736), "material none");
        assert_eq!(clf.counter_of_str(1050), "material none");
        assert_eq!(clf.counter_of_str(4595), "material none");
        assert_eq!(clf.counter_of_str(999_999), "material none");

        assert_eq!(clf.grade_of_str(1463), "d");
        assert_eq!(clf.grade_of_str(4002), "s");
    }

    #[test]
    fn category_counter_ema_decay_hourly_move_mean_move_and_snapshot_roundtrip() {
        let mut engine = MarketCountersEngine::default();
        engine.set_catalog(
            &[item(1864, "Stem", "Other.Material", false, None)],
            &[],
        );

        let mat_none = CounterKey::new(CounterKind::Material, Grade::None);
        let gear_s = CounterKey::new(CounterKind::Gear, Grade::S);
        assert_eq!(engine.move_of(gear_s), STARTING_MOVE);

        let t0 = 1_800_000_000_000.0;
        let first = 100.0;
        // 30 deals over 1 hour at 2x first price, then 60 deals over 2 hours at 3x first price.
        for i in 0..30 {
            engine.record_deal(
                1864,
                first * 2.0,
                5.0,
                t0 + (i as f64) * 2.0 * 60_000.0,
                7,
                Some("Dion"),
                11,
                Some(first),
            );
        }
        for i in 0..60 {
            let town = if i % 3 != 0 { "Giran" } else { "Dion" };
            engine.record_deal(
                1864,
                first * 3.0,
                5.0,
                t0 + HOUR_MS + (i as f64) * 2.0 * 60_000.0,
                0,
                Some(town),
                12,
                Some(first),
            );
        }

        let end = t0 + 2.0 * HOUR_MS + 58.0 * 60_000.0;
        let counter = engine.read_counter(mat_none, end);
        assert_eq!(counter.deals, 90);
        assert!(counter.per_hour > 20.0 && counter.per_hour < 35.0);
        let idx = counter.index.unwrap();
        assert!(idx > 2.0_f64.ln() && idx < 3.0_f64.ln());
        let mv = counter.move_rate.unwrap();
        assert!(mv > 0.05 && mv < 3.0_f64.ln());

        // Decays without deals.
        let decayed = engine.read_counter(mat_none, end + 3.0 * HOUR_MS);
        assert!(decayed.per_hour < counter.per_hour / 15.0);

        // Unmeasured counter falls back to mean_move and caches it.
        assert_eq!(engine.move_of(gear_s), mv);
        assert_eq!(engine.mean_move, Some(mv));
        assert_eq!(engine.move_of(gear_s), mv);

        // Snapshot roundtrip into a second worker engine preserves rounded values & town rates.
        let snap = engine.export_snapshot();
        let mut worker = MarketCountersEngine::default();
        worker.load_snapshot(&snap);
        assert_eq!(worker.resets(), 1);
        let mirrored = worker.read_counter(mat_none, end);
        assert_eq!(mirrored.deals, counter.deals);
        assert!(approx_eq(mirrored.per_hour, counter.per_hour, 0.01));
        assert!(approx_eq(mirrored.index.unwrap(), idx, 0.001));
        assert!(approx_eq(mirrored.move_rate.unwrap(), mv, 0.001));

        let worker_towns = worker.town_demand(mat_none, end);
        assert_eq!(worker_towns.len(), 2);
        assert_eq!(worker_towns[0].town, "Dion");
        assert_eq!(worker_towns[1].town, "Giran");
        assert!(worker_towns[1].per_hour > 1.6 * worker_towns[0].per_hour);
        assert!(approx_eq(
            worker_towns[0].per_hour + worker_towns[1].per_hour,
            mirrored.per_hour,
            0.01
        ));

        worker.reset();
        assert_eq!(worker.resets(), 2);
        assert_eq!(worker.read_counter(mat_none, end).deals, 0);
        assert_eq!(worker.move_of(gear_s), STARTING_MOVE);
    }

    #[test]
    fn item_21_deal_ring_overflow_log_median_and_snapshot_roundtrip() {
        let mut engine = MarketCountersEngine::default();
        assert_eq!(engine.item_deals(1872), ItemDealsView::empty());
        assert_eq!(engine.item_price_evidence(1872), ItemPriceEvidence::empty());

        for i in 0..40 {
            assert!(engine.record_item_deal(1872, 1000.0 + (i as f64), 4.0, 100 + i, 200 + i));
        }

        let view = engine.item_deals(1872);
        assert_eq!(view.deals, 40);
        assert_eq!(view.prices.len(), PRICES_KEPT);
        assert_eq!(view.prices[0], 1019.0);
        assert_eq!(view.prices[20], 1039.0);
        assert_eq!(view.sellers[0], 119);
        assert_eq!(view.buyers[20], 239);
        assert_eq!(view.units, 4.0);

        let ev = engine.item_price_evidence(1872);
        assert_eq!(ev.deals, 40);
        assert!(approx_eq(ev.log_median.unwrap(), 1029.0_f64.ln(), 1e-12));
        // Second call hits cache.
        assert_eq!(engine.item_price_evidence(1872), ev);

        // Even-length ring median matches JS Math.floor(kept / 2).
        engine.reset();
        engine.record_item_deal(1872, 10.0, 1.0, 1, 2);
        engine.record_item_deal(1872, 100.0, 1.0, 1, 2);
        let even_ev = engine.item_price_evidence(1872);
        assert!(approx_eq(even_ev.log_median.unwrap(), 100.0_f64.ln(), 1e-12));

        // Durable deal-total reconciliation.
        engine.apply_item_deal_totals(&[(1872, 105)]);
        assert_eq!(engine.item_deals(1872).deals, 105);
        assert_eq!(
            engine.read_counter(CounterKey::new(CounterKind::Material, Grade::None), 0.0).deals,
            105
        );

        let snap = engine.items_snapshot();
        let mut worker = MarketCountersEngine::default();
        worker.load_items_snapshot(&snap);
        assert_eq!(worker.item_deals(1872), engine.item_deals(1872));
        assert_eq!(worker.item_price_evidence(1872), engine.item_price_evidence(1872));
    }

    #[test]
    fn uptime_between_handles_restart_boundary() {
        let started_at = 1_000_000.0;
        // Pre-restart journal span: full duration.
        assert_eq!(uptime_between(500_000.0, 600_000.0, started_at), 100_000.0);
        // Span crossing restart: counts only post-restart uptime.
        assert_eq!(uptime_between(500_000.0, 1_050_000.0, started_at), 50_000.0);
        // Post-restart span: full duration.
        assert_eq!(uptime_between(1_010_000.0, 1_050_000.0, started_at), 40_000.0);
        // Reversed or NaN: 0.
        assert_eq!(uptime_between(1_050_000.0, 1_010_000.0, started_at), 0.0);
        assert_eq!(uptime_between(f64::NAN, 1_010_000.0, started_at), 0.0);
    }

    #[test]
    fn trade_demand_engine_deal_pruning_observed_forecast_towns_and_load_reset() {
        let mut td = TradeDemandEngine::new(f64::NEG_INFINITY, 1.0);
        let now = 1_800_000_000_000.0;

        // First deal alone does not satisfy deals >= 2.
        assert!(td.deal(1881, 100.0, "Giran", now - 1000.0, Some(0)).is_some());
        assert_eq!(td.observed(1881, now), None);
        assert_eq!(td.forecast(1881, Some("Giran"), now), None);
        assert!(td.towns(1881, now).is_empty());

        // Second deal enables observed & forecast.
        assert!(td.deal(1881, 100.0, "Giran", now, Some(0)).is_some());
        let obs = td.observed(1881, now).unwrap();
        assert_eq!(obs.revision, 2);
        assert_eq!(obs.towns.len(), 1);
        assert_eq!(td.towns(1881, now), vec!["Giran".to_string()]);

        let fc = td.forecast(1881, Some("Giran"), now).unwrap();
        assert!(fc.known);
        assert_eq!(fc.origin, "public_item_trades");
        assert_eq!(fc.authority_revision, 2);
        assert!(fc.applicable_units >= 99);
        assert_eq!(td.forecast(1881, Some("Dion"), now), None);

        // Decays out at x50 after 24h, still active at x1 (supply_scale = 0.02), then decays at 50d.
        assert_eq!(td.forecast(1881, Some("Giran"), now + 24.0 * HOUR_MS), None);
        td.set_supply_scale(0.02);
        assert_eq!(td.replay_ms(), 50.0 * 24.0 * HOUR_MS);
        assert!(td.forecast(1881, Some("Giran"), now + 24.0 * HOUR_MS).is_some());
        assert_eq!(
            td.forecast(1881, Some("Giran"), now + 50.0 * 24.0 * HOUR_MS),
            None
        );

        // Snapshot export / load roundtrip.
        td.set_supply_scale(1.0);
        let exported = td.export();
        let mut worker = TradeDemandEngine::default();
        worker.load_snapshot(&exported);
        assert_eq!(worker.forecast(1881, Some("Giran"), now), Some(fc));

        // Explicit prune removes stale entries; replay window drops obsolete items.
        assert_eq!(worker.prune(now + 24.0 * HOUR_MS), 1);
        assert!(worker.export().is_empty());

        // Replay window excludes 2-day-old receipts when recent receipts exist.
        let receipts = vec![
            TradeDemandReceipt {
                self_id: 2275,
                quantity: 100.0,
                town: "Giran".to_string(),
                occurred_at: now - 2.0 * 24.0 * HOUR_MS,
                enchant: Some(0),
            },
            TradeDemandReceipt {
                self_id: 2275,
                quantity: 100.0,
                town: "Giran".to_string(),
                occurred_at: now - 3.0 * 24.0 * HOUR_MS,
                enchant: Some(0),
            },
            TradeDemandReceipt {
                self_id: 1464,
                quantity: 1000.0,
                town: "Giran".to_string(),
                occurred_at: now - 600_000.0,
                enchant: Some(0),
            },
            TradeDemandReceipt {
                self_id: 1464,
                quantity: 2000.0,
                town: "Giran".to_string(),
                occurred_at: now - 300_000.0,
                enchant: Some(0),
            },
        ];
        td.load_replay_window(&receipts);
        assert!(td.forecast(1464, Some("Giran"), now).is_some());
        assert_eq!(td.forecast(2275, Some("Giran"), now), None);

        td.reset();
        assert!(td.export().is_empty());
    }

    #[test]
    fn edge_cases_nan_invalid_inputs_and_out_of_order_timestamps() {
        let mut counters = MarketCountersEngine::default();
        let now = 1_800_000_000_000.0;

        // Invalid deal inputs rejected cleanly.
        assert_eq!(counters.record_deal(0, 100.0, 1.0, now, 1, None, 2, None), None);
        assert_eq!(counters.record_deal(57, 100.0, 1.0, now, 1, None, 2, None), None);
        assert_eq!(counters.record_deal(1864, f64::NAN, 1.0, now, 1, None, 2, None), None);
        assert_eq!(counters.record_deal(1864, 0.0, 1.0, now, 1, None, 2, None), None);
        assert_eq!(counters.record_deal(1864, -5.0, 1.0, now, 1, None, 2, None), None);
        assert_eq!(counters.record_deal(1864, 100.0, f64::NAN, now, 1, None, 2, None), None);
        assert_eq!(counters.record_deal(1864, 100.0, 0.0, now, 1, None, 2, None), None);
        assert_eq!(counters.record_deal(1864, 100.0, -2.0, now, 1, None, 2, None), None);
        assert_eq!(counters.record_deal(1864, 100.0, 1.0, f64::NAN, 1, None, 2, None), None);

        // Zero and negative finite timestamps are accepted without NaN poisoning.
        assert!(counters.record_deal(1864, 100.0, 1.0, 0.0, 1, Some(""), 2, Some(100.0)).is_some());
        assert!(counters.record_deal(1864, 100.0, 1.0, -500.0, 1, Some("Giran"), 2, Some(100.0)).is_some());
        let mat_none = CounterKey::new(CounterKind::Material, Grade::None);
        assert_eq!(counters.read_counter(mat_none, 0.0).deals, 2);
        assert!(counters.town_demand(mat_none, 0.0).len() == 1);

        // TradeDemandEngine invalid inputs and out-of-order timestamps.
        let mut td = TradeDemandEngine::default();
        assert_eq!(td.deal(0, 10.0, "Giran", now, Some(0)), None);
        assert_eq!(td.deal(57, 10.0, "Giran", now, Some(0)), None);
        assert_eq!(td.deal(1464, 10.0, "UnknownTown", now, Some(0)), None);
        assert_eq!(td.deal(1464, 10.5, "Giran", now, Some(0)), None);
        assert_eq!(td.deal(1464, 0.0, "Giran", now, Some(0)), None);
        assert_eq!(td.deal(1464, -1.0, "Giran", now, Some(0)), None);
        assert_eq!(td.deal(1464, f64::NAN, "Giran", now, Some(0)), None);
        assert_eq!(td.deal(1464, 10.0, "Giran", f64::NAN, Some(0)), None);
        assert_eq!(td.deal(1464, 10.0, "Giran", now, None), None);
        assert_eq!(td.deal(1464, 10.0, "Giran", now, Some(5)), None);

        // Out-of-order receipts match chronological order.
        let ordered_receipts = vec![
            TradeDemandReceipt { self_id: 1464, quantity: 100.0, town: "Giran".to_string(), occurred_at: now + 1000.0, enchant: Some(0) },
            TradeDemandReceipt { self_id: 1464, quantity: 1000.0, town: "Giran".to_string(), occurred_at: now + 2000.0, enchant: Some(0) },
            TradeDemandReceipt { self_id: 1464, quantity: 2000.0, town: "Giran".to_string(), occurred_at: now + 3000.0, enchant: Some(0) },
        ];
        td.load(&ordered_receipts);
        let ordered_fc = td.forecast(1464, Some("Giran"), now + 3000.0).unwrap();

        td.reset();
        let reversed_receipts: Vec<TradeDemandReceipt> = ordered_receipts.into_iter().rev().collect();
        td.load(&reversed_receipts);
        let late_fc = td.forecast(1464, Some("Giran"), now + 3000.0).unwrap();
        assert_eq!(late_fc.applicable_units, ordered_fc.applicable_units);
        assert!(approx_eq(late_fc.arrivals_per_hour, ordered_fc.arrivals_per_hour, 1e-12));

        // js_round edge cases.
        assert_eq!(js_round(0.49999999999999994), 0.0);
        assert_eq!(js_round(0.5), 1.0);
        let neg_zero = js_round(-0.5);
        assert_eq!(neg_zero, 0.0);
        assert!(neg_zero.is_sign_negative());
        assert!(js_round(f64::NAN).is_nan());
    }

    #[test]
    fn stateless_snapshot_readers_parity_and_dirty_inputs() {
        let mut engine = MarketCountersEngine::new(1_000_000.0);
        engine.set_catalog(
            &[item(1864, "Stem", "Other.Material", false, None)],
            &[],
        );
        let mat_none = CounterKey::new(CounterKind::Material, Grade::None);
        let t0 = 1_800_000_000_000.0;
        engine.record_deal(1864, 100.0, 2.0, t0, 7, Some("Giran"), 11, Some(100.0));
        engine.record_deal(1864, 200.0, 4.0, t0 + HOUR_MS, 8, Some("Dion"), 12, Some(100.0));

        let query_at = t0 + HOUR_MS + 60_000.0;
        let c_snap = engine.counter_snapshot(mat_none).unwrap();
        let t_snap = engine.town_snapshot(mat_none).unwrap();
        let i_snap = engine.item_snapshot(1864).unwrap();

        let mut mirror_engine = MarketCountersEngine::new(1_000_000.0);
        mirror_engine.load_counters_snapshot(std::slice::from_ref(&c_snap));
        mirror_engine.load_towns_snapshot(std::slice::from_ref(&t_snap));
        mirror_engine.load_items_snapshot(std::slice::from_ref(&i_snap));

        assert_eq!(
            read_counter_snapshot(&c_snap, query_at, 1_000_000.0),
            Some(mirror_engine.read_counter(mat_none, query_at))
        );
        assert_eq!(
            read_town_demand_snapshot(&t_snap, query_at, 1_000_000.0),
            mirror_engine.town_demand(mat_none, query_at)
        );
        assert_eq!(
            read_item_deals_snapshot(&i_snap),
            Some(mirror_engine.item_deals(1864))
        );
        assert_eq!(
            read_item_price_evidence_snapshot(&i_snap),
            Some(mirror_engine.item_price_evidence(1864))
        );

        // Dirty counter rows return None without mutating or leaking stale state.
        let mut dirty_c = c_snap.clone();
        dirty_c.key = "invalid key".to_string();
        assert_eq!(read_counter_snapshot(&dirty_c, query_at, 1_000_000.0), None);
        let mut nan_rate = c_snap.clone();
        nan_rate.rate = f64::NAN;
        assert_eq!(read_counter_snapshot(&nan_rate, query_at, 1_000_000.0), None);
        let mut nan_at = c_snap.clone();
        nan_at.at = f64::INFINITY;
        assert_eq!(read_counter_snapshot(&nan_at, query_at, 1_000_000.0), None);
        let mut nan_index = c_snap.clone();
        nan_index.index = f64::NAN;
        assert_eq!(read_counter_snapshot(&nan_index, query_at, 1_000_000.0), None);
        let mut nan_move = c_snap;
        nan_move.move_rate = Some(f64::NAN);
        assert_eq!(
            read_counter_snapshot(&nan_move, query_at, 1_000_000.0)
                .unwrap()
                .move_rate,
            None
        );

        // Dirty town rows ignore non-finite/empty entries and return empty on invalid key.
        let mut dirty_t = t_snap.clone();
        dirty_t.key = "bad".to_string();
        assert!(read_town_demand_snapshot(&dirty_t, query_at, 1_000_000.0).is_empty());
        let mixed_t = TownSnapshotRow {
            key: mat_none.as_str().to_string(),
            entries: vec![
                TownRateEntry { town: String::new(), rate: 1.0, at: t0 },
                TownRateEntry { town: "Giran".to_string(), rate: f64::NAN, at: t0 },
                TownRateEntry { town: "Dion".to_string(), rate: 2.0, at: f64::INFINITY },
                TownRateEntry { town: "Aden".to_string(), rate: 3.0, at: query_at },
            ],
        };
        let mixed_views = read_town_demand_snapshot(&mixed_t, query_at, 1_000_000.0);
        assert_eq!(mixed_views.len(), 1);
        assert_eq!(mixed_views[0].town, "Aden");

        // Dirty item rows return None on invalid id/units and filter invalid prices.
        assert_eq!(
            read_item_deals_snapshot(&ItemSnapshotRow {
                self_id: 0,
                deals: 1,
                units: 1.0,
                prices: vec![100.0],
                sellers: vec![1],
                buyers: vec![2],
            }),
            None
        );
        assert_eq!(
            read_item_price_evidence_snapshot(&ItemSnapshotRow {
                self_id: 57,
                deals: 1,
                units: 1.0,
                prices: vec![100.0],
                sellers: vec![1],
                buyers: vec![2],
            }),
            None
        );
        assert_eq!(
            read_item_deals_snapshot(&ItemSnapshotRow {
                self_id: 1864,
                deals: 1,
                units: f64::NAN,
                prices: vec![100.0],
                sellers: vec![1],
                buyers: vec![2],
            }),
            None
        );
        let filtered_item = ItemSnapshotRow {
            self_id: 1864,
            deals: 3,
            units: 2.0,
            prices: vec![f64::NAN, -5.0, 150.0],
            sellers: vec![1, 2, 3],
            buyers: vec![4, 5, 6],
        };
        let filtered_deals = read_item_deals_snapshot(&filtered_item).unwrap();
        assert_eq!(filtered_deals.prices, vec![150.0]);
        let filtered_ev = read_item_price_evidence_snapshot(&filtered_item).unwrap();
        assert!(approx_eq(filtered_ev.log_median.unwrap(), 150.0_f64.ln(), 1e-12));

        // TradeDemand stateless snapshot parity & dirty rows.
        let mut td = TradeDemandEngine::new(1_000_000.0, 1.0);
        td.deal(1881, 100.0, "Giran", t0, Some(0));
        td.deal(1881, 100.0, "Giran", t0 + 1000.0, Some(0));
        let td_row = td.row(1881).unwrap();
        assert_eq!(
            forecast_trade_demand_row(&td_row, Some("Giran"), t0 + 2000.0, 1_000_000.0, 1.0),
            td.forecast(1881, Some("Giran"), t0 + 2000.0)
        );
        assert_eq!(
            towns_trade_demand_row(&td_row, t0 + 2000.0, 1_000_000.0, 1.0),
            td.towns(1881, t0 + 2000.0)
        );
        let dirty_td = TradeDemandRow {
            self_id: 1881,
            deals: 1,
            towns: td_row.towns.clone(),
        };
        assert_eq!(
            forecast_trade_demand_row(&dirty_td, Some("Giran"), t0 + 2000.0, 1_000_000.0, 1.0),
            None
        );
        assert!(towns_trade_demand_row(&dirty_td, t0 + 2000.0, 1_000_000.0, 1.0).is_empty());
        let nan_td = TradeDemandRow {
            self_id: 1881,
            deals: 3,
            towns: vec![TradeDemandTownRow {
                town: "Giran".to_string(),
                units: f64::NAN,
                arrivals: 1.0,
                at: t0,
            }],
        };
        assert_eq!(
            forecast_trade_demand_row(&nan_td, Some("Giran"), t0 + 2000.0, 1_000_000.0, 1.0),
            None
        );
        assert_eq!(
            forecast_trade_demand_row(&td_row, Some("Giran"), f64::NAN, 1_000_000.0, 1.0),
            None
        );
    }

    #[test]
    fn has_cached_mean_move_tracks_hourly_move_updates() {
        let mut engine = MarketCountersEngine::default();
        engine.set_catalog(
            &[item(1864, "Stem", "Other.Material", false, None)],
            &[],
        );
        let t0 = 1_800_000_000_000.0;
        engine.record_deal(1864, 100.0, 1.0, t0, 1, None, 2, Some(100.0));
        assert!(!engine.has_cached_mean_move());

        // Populates mean_move cache.
        let _ = engine.mean_move();
        assert!(engine.has_cached_mean_move());

        // Deal < HOUR_MS later does NOT update hourly move, so cached mean_move stays true.
        engine.record_deal(1864, 150.0, 1.0, t0 + HOUR_MS - 1000.0, 1, None, 2, Some(100.0));
        assert!(engine.has_cached_mean_move());

        // Deal >= HOUR_MS later updates hourly move and invalidates cached mean_move.
        engine.record_deal(1864, 200.0, 1.0, t0 + HOUR_MS, 1, None, 2, Some(100.0));
        assert!(!engine.has_cached_mean_move());

        let _ = engine.mean_move();
        assert!(engine.has_cached_mean_move());
        engine.moves_changed();
        assert!(!engine.has_cached_mean_move());
    }
}
