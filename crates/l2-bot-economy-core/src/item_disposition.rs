//! Pure-safe Rust item disposition, catalog classification, gnome consignment
//! pricing, bag slot/cleanup accounting, reservation stacking, and sale/warehouse/NPC
//! candidate builders ported from `src/GameServer/Bot/Economy/ItemDisposition.js`.
//!
//! Zero global mutable state: each isolate/worker owns an [`ItemDispositionCatalog`]
//! built once per `DataCache.items` + `C4RecipeItems` + `StarterItemCatalog` +
//! `SkillBookCatalog` revision, with lightweight updates for NPC price rows and
//! acquisition-catalog revisions.

use std::collections::{BTreeMap, HashMap, HashSet};

// ============================================================================
// Constants (matching ItemDisposition.js, ProductionPolicy.js, ArrowStock.js,
// C4EnchantScrolls.js, C4EnchantRules.js, C4BeginnerShots.js, SurvivalFloor.js)
// ============================================================================

/// Default bag slot limit for non-Dwarf characters.
pub const INVENTORY_SLOT_LIMIT: f64 = 80.0;
/// Minimum NPC-only slots triggering forced cleanup trip.
pub const NPC_ONLY_CLEANUP_MIN_SLOTS: f64 = 20.0;
/// Minimum surplus low-grade gear slots (and minimum total bag slots) triggering forced cleanup.
pub const NPC_SURPLUS_GEAR_MIN_SLOTS: f64 = 20.0;
/// Half-full solo hunter bag slot threshold (`SurvivalFloor.SOLO_BAG_SLOTS`).
pub const SOLO_BAG_SLOTS: f64 = 40.0;
/// Default maximum unit base price for NPC liquidation of non-NPC-only items.
pub const NPC_LIQUIDATION_MAX_UNIT_PRICE: f64 = 1000.0;
/// Minimum base price for gear to be eligible for personal warehouse deposit.
pub const WAREHOUSE_GEAR_MIN_BASE_PRICE: f64 = 1000.0;
/// Adena item ID (excluded from sales, warehouse, and spare consumables).
pub const ADENA_ITEM_ID: u32 = 57;
/// Scroll of Escape item ID (`TripPayment.SCROLL_OF_ESCAPE`).
pub const SCROLL_OF_ESCAPE_ID: u32 = 736;
/// Tutorial beginner soulshot (`C4BeginnerShots.SOULSHOT`).
pub const BEGINNER_SOULSHOT_ID: u32 = 5789;
/// Tutorial beginner spiritshot (`C4BeginnerShots.SPIRITSHOT`).
pub const BEGINNER_SPIRITSHOT_ID: u32 = 5790;
/// 30-minute TTL for `shotCraft.preparing` and `wealthCraft` setup reservations.
pub const PRODUCTION_KIT_TTL_MS: f64 = 30.0 * 60.0 * 1000.0;
/// Maximum C4 private store / Adena int32 price (`BotEconomyPricing.MAX_ADENA`).
pub const MAX_ADENA: f64 = 2_147_483_647.0;

/// Sellable item kind prefixes (`SELLABLE_KINDS`).
pub const SELLABLE_KINDS: [&str; 4] = ["Weapon.", "Armor.", "Other.Material", "Other.Shot"];
/// Intrinsically NPC-only kind prefixes (`NPC_ONLY_KINDS`).
pub const NPC_ONLY_KINDS: [&str; 2] = ["Other.Recipe", "Other.Spellbook"];
/// Consumable kinds eligible for `is_spare_consumable` (`CONSUMABLE_KINDS`).
pub const CONSUMABLE_KINDS: [&str; 6] = [
    "Other",
    "Other.None",
    "Other.Arrow",
    "Other.Potion",
    "Other.Scroll",
    "Other.Tattoo",
];
/// Clan progression item IDs (`CLAN_PROGRESSION_ITEM_IDS`: Blood Mark).
pub const CLAN_PROGRESSION_ITEM_IDS: [u32; 1] = [1419];
/// Arrow item IDs (`ArrowStock.BY_RANK` values).
pub const ARROW_IDS: [u32; 6] = [17, 1341, 1342, 1343, 1344, 1345];
/// Grade crystal IDs (`C4EnchantRules.CRYSTAL_IDS` values: D, C, B, A, S).
pub const CRYSTAL_IDS: [u32; 5] = [1458, 1459, 1460, 1461, 1462];
/// Seven Signs event currency item IDs (`holdsEventStock`).
pub const SEVEN_SIGNS_CURRENCY_IDS: [u32; 5] = [6360, 6361, 6362, 5575, 6388];
/// Christmas event exchange inputs + Special Christmas Tree (`ChristmasBots.keepsForEvent`).
pub const CHRISTMAS_KEEP_IDS: [u32; 6] = [5556, 5557, 5558, 5559, 5560, 5561];
/// Default C4 enchant scroll item IDs (`C4EnchantScrolls.ENCHANT_SCROLLS`).
pub const ENCHANT_SCROLL_IDS: [u32; 30] = [
    729, 730, 731, 732, 947, 948, 949, 950, 951, 952, 953, 954, 955, 956, 957, 958, 959, 960, 961,
    962, 6569, 6570, 6571, 6572, 6573, 6574, 6575, 6576, 6577, 6578,
];

/// Graded soulshot/spiritshot/blessed spiritshot IDs and their grade (`ProductionPolicy.SHOT_GRADE`).
pub const GRADED_SHOT_RANKS: [(u32, &str); 15] = [
    (1463, "d"),
    (1464, "c"),
    (1465, "b"),
    (1466, "a"),
    (1467, "s"),
    (2510, "d"),
    (2511, "c"),
    (2512, "b"),
    (2513, "a"),
    (2514, "s"),
    (3948, "d"),
    (3949, "c"),
    (3950, "b"),
    (3951, "a"),
    (3952, "s"),
];

// Healing potion table (canonical C4 5x3s HoT totals, strongest first).
const HOT_POTIONS_STRONGEST_FIRST: [(u32, f64); 3] = [
    (1539, 250.0),
    (1061, 120.0),
    (1060, 40.0),
];
const EMERGENCY_POTION_IDS: [u32; 1] = [1540];

// ============================================================================
// Primitive JS-Parity Helpers
// ============================================================================

#[inline]
fn js_nonneg_finite(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

#[inline]
fn js_nonneg(value: f64) -> f64 {
    if value.is_nan() || value <= 0.0 {
        0.0
    } else {
        value
    }
}

/// Wear grade rank index (`GearGradeRule.rankOf`: `'none'`->0, `'d'`->1, `'c'`->2, `'b'`->3, `'a'`->4, `'s'`->5).
#[inline]
pub fn grade_index(rank: Option<&str>) -> u8 {
    let normalized = rank.unwrap_or("none").trim();
    if normalized.eq_ignore_ascii_case("d") {
        1
    } else if normalized.eq_ignore_ascii_case("c") {
        2
    } else if normalized.eq_ignore_ascii_case("b") {
        3
    } else if normalized.eq_ignore_ascii_case("a") {
        4
    } else if normalized.eq_ignore_ascii_case("s") {
        5
    } else {
        0
    }
}

/// C4 NPC liquidation price (`NpcSellRules.npcBuyPrice` / `C4RulesNative.npcBuyPrice`).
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

/// Returns `true` if `self_id` is a tutorial beginner shot (`C4BeginnerShots.isRestricted`).
#[inline]
pub fn is_beginner_shot_restricted(self_id: u32) -> bool {
    self_id == BEGINNER_SOULSHOT_ID || self_id == BEGINNER_SPIRITSHOT_ID
}

/// Returns `true` if `self_id` is castle regalia (`CastleServices.isRegalia`: `6834..=6841`).
#[inline]
pub fn is_castle_regalia(self_id: u32) -> bool {
    (6834..=6841).contains(&self_id)
}

/// Returns `true` if `self_id` is a graded soulshot/spiritshot (`ProductionPolicy.GRADED_SHOTS`).
#[inline]
pub fn is_graded_shot(self_id: u32) -> bool {
    shot_product_rank(self_id).is_some()
}

/// Returns the grade string (`"d"`..`"s"`) for a graded shot product ID (`ProductionPolicy.SHOT_GRADE`).
#[inline]
pub fn shot_product_rank(self_id: u32) -> Option<&'static str> {
    GRADED_SHOT_RANKS
        .iter()
        .find(|(id, _)| *id == self_id)
        .map(|(_, rank)| *rank)
}

/// Crystal item ID for a trimmed grade rank (`C4EnchantRules.CRYSTAL_IDS`), or `None`.
#[inline]
pub fn crystal_id_for_rank(rank: &str) -> Option<u32> {
    let trimmed = rank.trim();
    if trimmed.eq_ignore_ascii_case("D") {
        Some(1458)
    } else if trimmed.eq_ignore_ascii_case("C") {
        Some(1459)
    } else if trimmed.eq_ignore_ascii_case("B") {
        Some(1460)
    } else if trimmed.eq_ignore_ascii_case("A") {
        Some(1461)
    } else if trimmed.eq_ignore_ascii_case("S") {
        Some(1462)
    } else {
        None
    }
}

/// Matches JS `/^amulet\b/` on an already-lowercased string.
#[inline]
fn starts_with_amulet_word(lower_name: &str) -> bool {
    if let Some(rest) = lower_name.strip_prefix("amulet") {
        match rest.chars().next() {
            None => true,
            Some(ch) => !(ch.is_ascii_alphanumeric() || ch == '_'),
        }
    } else {
        false
    }
}

/// `InventoryLimits.capacity(race, skillLevel)`: `(race == 4 ? 100 : 80) + clamp(skillLevel, 0, 8) * 6`.
#[inline]
pub fn inventory_limit(race: i32, expand_inventory_level: i32) -> f64 {
    let base = if race == 4 { 100 } else { 80 };
    let bonus = expand_inventory_level.clamp(0, 8) * 6;
    (base + bonus) as f64
}

/// `BotEconomyPricing.scalePrice(value, minimum)`:
/// `min(MAX_ADENA, max(minimum, floor(max(0, value) * max(0.01, economy_rate))))`.
#[inline]
pub fn scale_price(value: f64, economy_rate: f64, minimum: f64) -> f64 {
    let rate = if economy_rate.is_finite() && economy_rate > 0.0 {
        economy_rate.max(0.01)
    } else {
        1.0
    };
    let val = js_nonneg_finite(value);
    let price = (val * rate).floor();
    price.max(minimum).min(MAX_ADENA)
}

/// `lowGradeGear(kind, rank, price)` from `ItemDisposition.js`.
#[inline]
pub fn low_grade_gear(kind: &str, rank: Option<&str>, base_price: f64) -> bool {
    (kind.starts_with("Weapon.") || kind.starts_with("Armor."))
        && grade_index(rank) < 2
        && base_price <= 50_000.0
}

// ============================================================================
// Catalog & Static Item Types
// ============================================================================

/// Optional caller-supplied item template override (`template?.template`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TemplateOverride<'a> {
    pub kind: &'a str,
    pub name: &'a str,
    pub price: f64,
}

/// Static template metadata extracted once per `DataCache.items` revision.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogItemTemplate {
    pub self_id: u32,
    pub name: String,
    pub kind: String,
    pub class2: Option<i32>,
    pub price: f64,
    pub mass: f64,
    pub stackable: Option<bool>,
    pub rank: String,
    pub slot: u32,
    pub cristals: f64,
}

/// A recipe ingredient entry.
#[derive(Debug, Clone, PartialEq)]
pub struct RecipeMaterial {
    pub self_id: u32,
    pub amount: f64,
}

/// Recipe kind (`C4RecipeItems`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RecipeType {
    Dwarven,
    Common,
    BlacksmithExchange,
    Other,
}

/// Static recipe metadata extracted once per `C4RecipeItems` revision.
#[derive(Debug, Clone, PartialEq)]
pub struct RecipeEntry {
    pub recipe_id: u32,
    pub recipe_item_id: u32,
    pub product_id: u32,
    pub product_count: f64,
    pub recipe_type: RecipeType,
    pub materials: Vec<RecipeMaterial>,
}

/// Resolved recipe + product metadata (`recipeInfo`).
#[derive(Debug, Clone, PartialEq)]
pub struct RecipeInfo<'a> {
    pub recipe: &'a RecipeEntry,
    pub product: Option<&'a CatalogItemTemplate>,
    pub product_rank: &'a str,
}

/// Event-stock configuration for `holdsEventStock`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EventStockConfig {
    pub is_bot_account: bool,
    pub christmas_event_enabled: bool,
    pub seven_signs_bot_participation: bool,
}

/// Result of `recipe_disposition`.
#[derive(Debug, Clone, PartialEq)]
pub enum RecipeDispositionAction {
    Keep { reason: &'static str },
    Market { reason: &'static str },
    Npc { reason: &'static str },
    Learn { reason: &'static str, recipe_id: u32 },
}

/// Per-isolate catalog holding indexed item templates, recipes, starter IDs,
/// skill book IDs, enchant scroll IDs, unseal pairs, NPC prices, and acquisition sources.
#[derive(Debug, Clone, Default)]
pub struct ItemDispositionCatalog {
    items: HashMap<u32, CatalogItemTemplate>,
    recipes_by_item_id: HashMap<u32, RecipeEntry>,
    recipes_by_recipe_id: HashMap<u32, RecipeEntry>,
    recipes_by_product_id: HashMap<u32, RecipeEntry>,
    override_recipes_by_item_id: HashMap<u32, RecipeEntry>,
    override_recipes_by_recipe_id: HashMap<u32, RecipeEntry>,
    override_recipes_by_product_id: HashMap<u32, RecipeEntry>,
    recipe_material_ids: HashSet<u32>,
    starter_item_ids: HashSet<u32>,
    skill_book_ids: HashSet<u32>,
    enchant_scroll_ids: HashSet<u32>,
    unseal_pairs: HashSet<(u32, u32)>,
    npc_prices: HashMap<u32, f64>,
    admitted_item_ids: HashSet<u32>,
    allowed_recipe_ids: HashSet<u32>,
}

impl ItemDispositionCatalog {
    /// Builds a new per-isolate catalog from static datapack tables.
    ///
    /// Preserves JS `ItemTemplateIndex.findLast` ("last row wins" on duplicate `self_id`)
    /// and `C4RecipeItems.loadRecipeItems` ("first row wins" per `recipeItemId`,
    /// `recipeId`, and `productId`).
    pub fn new(
        items: impl IntoIterator<Item = CatalogItemTemplate>,
        recipes: impl IntoIterator<Item = RecipeEntry>,
        starter_item_ids: impl IntoIterator<Item = u32>,
        skill_book_ids: impl IntoIterator<Item = u32>,
    ) -> Self {
        let mut items_map = HashMap::new();
        for mut item in items {
            if !item.price.is_finite() {
                item.price = 0.0;
            }
            item.mass = js_nonneg_finite(item.mass);
            item.cristals = js_nonneg_finite(item.cristals);
            items_map.insert(item.self_id, item);
        }

        let mut recipes_by_item_id = HashMap::new();
        let mut recipes_by_recipe_id = HashMap::new();
        let mut recipes_by_product_id = HashMap::new();
        for recipe in recipes {
            recipes_by_item_id
                .entry(recipe.recipe_item_id)
                .or_insert_with(|| recipe.clone());
            recipes_by_recipe_id
                .entry(recipe.recipe_id)
                .or_insert_with(|| recipe.clone());
            recipes_by_product_id
                .entry(recipe.product_id)
                .or_insert(recipe);
        }

        let mut recipe_material_ids = HashSet::new();
        for recipe in recipes_by_item_id.values() {
            for mat in &recipe.materials {
                recipe_material_ids.insert(mat.self_id);
            }
        }

        Self {
            items: items_map,
            recipes_by_item_id,
            recipes_by_recipe_id,
            recipes_by_product_id,
            override_recipes_by_item_id: HashMap::new(),
            override_recipes_by_recipe_id: HashMap::new(),
            override_recipes_by_product_id: HashMap::new(),
            recipe_material_ids,
            starter_item_ids: starter_item_ids.into_iter().collect(),
            skill_book_ids: skill_book_ids.into_iter().collect(),
            enchant_scroll_ids: ENCHANT_SCROLL_IDS.into_iter().collect(),
            unseal_pairs: HashSet::new(),
            npc_prices: HashMap::new(),
            admitted_item_ids: HashSet::new(),
            allowed_recipe_ids: HashSet::new(),
        }
    }

    /// Replaces the cheapest town NPC price index (`BotMarketPricing.npcPriceRows()`).
    pub fn set_npc_prices(&mut self, rows: impl IntoIterator<Item = (u32, f64)>) {
        self.npc_prices.clear();
        for (self_id, price) in rows {
            if price.is_finite() && price > 0.0 {
                let entry = self.npc_prices.entry(self_id).or_insert(f64::INFINITY);
                if price < *entry {
                    *entry = price;
                }
            }
        }
    }

    /// Replaces admitted item and recipe IDs (`ItemAcquisitionCatalog.hasSource` / `allowsRecipe`).
    pub fn set_acquisition_sources(
        &mut self,
        admitted_item_ids: impl IntoIterator<Item = u32>,
        allowed_recipe_ids: impl IntoIterator<Item = u32>,
    ) {
        self.admitted_item_ids = admitted_item_ids.into_iter().collect();
        self.allowed_recipe_ids = allowed_recipe_ids.into_iter().collect();
    }

    /// Replaces valid Mammon unseal `(source_id, product_id)` pairs (`C4Unseal.resolve`).
    pub fn set_unseal_pairs(&mut self, pairs: impl IntoIterator<Item = (u32, u32)>) {
        self.unseal_pairs = pairs.into_iter().collect();
    }

    /// Overrides the enchant scroll ID set (defaults to [`ENCHANT_SCROLL_IDS`]).
    pub fn set_enchant_scroll_ids(&mut self, ids: impl IntoIterator<Item = u32>) {
        self.enchant_scroll_ids = ids.into_iter().collect();
    }

    /// Replaces temporary monkey-patched recipe overrides (`C4RecipeItems.resolve*`).
    pub fn set_override_recipes(&mut self, recipes: Vec<RecipeEntry>) {
        self.override_recipes_by_item_id.clear();
        self.override_recipes_by_recipe_id.clear();
        self.override_recipes_by_product_id.clear();
        for recipe in recipes {
            if recipe.recipe_item_id > 0 {
                self.override_recipes_by_item_id
                    .entry(recipe.recipe_item_id)
                    .or_insert_with(|| recipe.clone());
            }
            if recipe.recipe_id > 0 {
                self.override_recipes_by_recipe_id
                    .entry(recipe.recipe_id)
                    .or_insert_with(|| recipe.clone());
            }
            if recipe.product_id > 0 {
                self.override_recipes_by_product_id
                    .entry(recipe.product_id)
                    .or_insert(recipe);
            }
        }
    }

    /// Looks up the latest template for `self_id` (`templateFor`).
    #[inline]
    pub fn template_for(&self, self_id: u32) -> Option<&CatalogItemTemplate> {
        self.items.get(&self_id)
    }

    /// Looks up a recipe by its recipe scroll item ID (`C4RecipeItems.resolve`).
    #[inline]
    pub fn recipe_by_item_id(&self, self_id: u32) -> Option<&RecipeEntry> {
        self.override_recipes_by_item_id
            .get(&self_id)
            .or_else(|| self.recipes_by_item_id.get(&self_id))
    }

    /// Looks up a recipe by its numeric recipe ID (`C4RecipeItems.resolveByRecipeId`).
    #[inline]
    pub fn recipe_by_recipe_id(&self, recipe_id: u32) -> Option<&RecipeEntry> {
        self.override_recipes_by_recipe_id
            .get(&recipe_id)
            .or_else(|| self.recipes_by_recipe_id.get(&recipe_id))
    }

    /// Looks up a recipe by its product item ID (`C4RecipeItems.resolveByProductId`).
    #[inline]
    pub fn recipe_by_product_id(&self, product_id: u32) -> Option<&RecipeEntry> {
        self.override_recipes_by_product_id
            .get(&product_id)
            .or_else(|| self.recipes_by_product_id.get(&product_id))
    }

    /// Returns `true` if `(source_id, product_id)` is a valid unseal pair (`C4Unseal.resolve`).
    #[inline]
    pub fn has_unseal(&self, source_id: u32, product_id: u32) -> bool {
        self.unseal_pairs.contains(&(source_id, product_id))
    }

    /// Returns `true` if `self_id` has a valid acquisition source (`ItemAcquisitionCatalog.hasSource`).
    #[inline]
    pub fn has_source(&self, self_id: u32) -> bool {
        self.admitted_item_ids.contains(&self_id)
    }

    /// Returns `true` if `recipe_id` is permitted by the acquisition catalog.
    #[inline]
    pub fn allows_recipe(&self, recipe_id: u32) -> bool {
        self.allowed_recipe_ids.contains(&recipe_id)
    }

    /// Returns the cheapest town NPC price for `self_id`, or `None` if no NPC sells it.
    #[inline]
    pub fn npc_price_of(&self, self_id: u32) -> Option<f64> {
        self.npc_prices.get(&self_id).copied()
    }

    #[inline]
    fn eff_template<'a>(
        &'a self,
        self_id: u32,
        template_override: Option<TemplateOverride<'a>>,
    ) -> Option<(&'a str, &'a str, f64)> {
        match template_override {
            Some(o) => Some((o.kind, o.name, js_nonneg_finite(o.price))),
            None => self
                .template_for(self_id)
                .map(|t| (t.kind.as_str(), t.name.as_str(), js_nonneg_finite(t.price))),
        }
    }

    /// `basePrice(item, template)`: `Math.max(0, Number(template?.template?.price || 0))`.
    #[inline]
    pub fn base_price(&self, self_id: u32) -> f64 {
        self.base_price_with(self_id, None)
    }

    /// `basePrice(item, template)` with optional caller-supplied template override.
    #[inline]
    pub fn base_price_with(&self, self_id: u32, ovr: Option<TemplateOverride<'_>>) -> f64 {
        self.eff_template(self_id, ovr)
            .map(|(_, _, p)| p)
            .unwrap_or(0.0)
    }

    /// `kindFor(item, template)`: `item?.kind || template?.template?.kind || ''`.
    #[inline]
    pub fn kind_for<'a>(&'a self, self_id: u32, item_kind: Option<&'a str>) -> &'a str {
        self.kind_for_with(self_id, item_kind, None)
    }

    /// `kindFor(item, template)` with optional caller-supplied template override.
    #[inline]
    pub fn kind_for_with<'a>(
        &'a self,
        self_id: u32,
        item_kind: Option<&'a str>,
        ovr: Option<TemplateOverride<'a>>,
    ) -> &'a str {
        if let Some(k) = item_kind.filter(|s| !s.is_empty()) {
            return k;
        }
        self.eff_template(self_id, ovr)
            .map(|(k, _, _)| k)
            .filter(|s| !s.is_empty())
            .unwrap_or("")
    }

    /// Canonical quest classification (`isQuestItem`).
    #[inline]
    pub fn is_quest_item(
        &self,
        self_id: u32,
        item_kind: Option<&str>,
        item_template_kind: Option<&str>,
    ) -> bool {
        self.is_quest_item_with(self_id, item_kind, item_template_kind, None)
    }

    /// Canonical quest classification (`isQuestItem`) with optional caller-supplied template override.
    #[inline]
    pub fn is_quest_item_with(
        &self,
        self_id: u32,
        item_kind: Option<&str>,
        item_template_kind: Option<&str>,
        ovr: Option<TemplateOverride<'_>>,
    ) -> bool {
        self.eff_template(self_id, ovr)
            .is_some_and(|(k, _, _)| k == "Other.Quest")
            || item_kind == Some("Other.Quest")
            || item_template_kind == Some("Other.Quest")
    }

    /// `isEnchantScroll(item)`.
    #[inline]
    pub fn is_enchant_scroll(&self, self_id: u32) -> bool {
        self.enchant_scroll_ids.contains(&self_id)
    }

    /// `isClanProgressionItem(item)`.
    #[inline]
    pub fn is_clan_progression_item(&self, self_id: u32) -> bool {
        CLAN_PROGRESSION_ITEM_IDS.contains(&self_id)
    }

    /// `isGradeCrystal(item)`.
    #[inline]
    pub fn is_grade_crystal(&self, self_id: u32) -> bool {
        CRYSTAL_IDS.contains(&self_id)
    }

    /// `ArrowStock.isArrow(item)`.
    #[inline]
    pub fn is_arrow(&self, self_id: u32, item_kind: Option<&str>) -> bool {
        ARROW_IDS.contains(&self_id) || item_kind == Some("Other.Arrow")
    }

    /// `isMaterialItem`: `kindFor(item, template).startsWith('Other.Material')`.
    #[inline]
    pub fn is_material_item(&self, self_id: u32, item_kind: Option<&str>) -> bool {
        self.kind_for(self_id, item_kind)
            .starts_with("Other.Material")
    }

    /// `isConsumableItem`: `CONSUMABLE_KINDS.has(kindFor(item, template))`.
    #[inline]
    pub fn is_consumable_item(&self, self_id: u32, item_kind: Option<&str>) -> bool {
        self.is_consumable_item_with(self_id, item_kind, None)
    }

    /// `isConsumableItem` with optional caller-supplied template override.
    #[inline]
    pub fn is_consumable_item_with(
        &self,
        self_id: u32,
        item_kind: Option<&str>,
        ovr: Option<TemplateOverride<'_>>,
    ) -> bool {
        let kind = self.kind_for_with(self_id, item_kind, ovr);
        CONSUMABLE_KINDS.contains(&kind)
    }

    /// `recipeInfo(item)`.
    pub fn recipe_info(&self, self_id: u32) -> Option<RecipeInfo<'_>> {
        let recipe = self.recipe_by_item_id(self_id)?;
        let product = self.template_for(recipe.product_id);
        let product_rank = product
            .map(|p| p.rank.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("none");
        Some(RecipeInfo {
            recipe,
            product,
            product_rank,
        })
    }

    /// `recipeProductRank(item)` (lowercased string, using `SHOT_PRODUCT_RANK` fallback).
    pub fn recipe_product_rank(&self, self_id: u32) -> String {
        let Some(info) = self.recipe_info(self_id) else {
            return "none".to_string();
        };
        let raw = info
            .product
            .map(|p| p.rank.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| shot_product_rank(info.recipe.product_id))
            .unwrap_or("none");
        raw.to_lowercase()
    }

    /// `isRecipeItem(item, template)`.
    pub fn is_recipe_item(
        &self,
        self_id: u32,
        item_kind: Option<&str>,
        item_name: Option<&str>,
    ) -> bool {
        self.is_recipe_item_with(self_id, item_kind, item_name, None)
    }

    /// `isRecipeItem(item, template)` with optional caller-supplied template override.
    pub fn is_recipe_item_with(
        &self,
        self_id: u32,
        item_kind: Option<&str>,
        item_name: Option<&str>,
        ovr: Option<TemplateOverride<'_>>,
    ) -> bool {
        if self.recipe_info(self_id).is_none() {
            return false;
        }
        if self
            .kind_for_with(self_id, item_kind, ovr)
            .starts_with("Other.Recipe")
        {
            return true;
        }
        let name = item_name
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.eff_template(self_id, ovr)
                    .map(|(_, n, _)| n)
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or("");
        name.to_lowercase().starts_with("recipe")
    }

    /// `isEquipmentItem(item, template)`.
    #[inline]
    pub fn is_equipment_item(&self, self_id: u32, item_kind: Option<&str>) -> bool {
        self.is_equipment_item_with(self_id, item_kind, None)
    }

    /// `isEquipmentItem(item, template)` with optional caller-supplied template override.
    #[inline]
    pub fn is_equipment_item_with(
        &self,
        self_id: u32,
        item_kind: Option<&str>,
        ovr: Option<TemplateOverride<'_>>,
    ) -> bool {
        let k1 = self.kind_for_with(self_id, item_kind, ovr);
        let k2 = self
            .eff_template(self_id, ovr)
            .map(|(k, _, _)| k)
            .unwrap_or("");
        k1.starts_with("Weapon.")
            || k1.starts_with("Armor.")
            || k2.starts_with("Weapon.")
            || k2.starts_with("Armor.")
    }

    /// `isStarterEquipment(item, template)`.
    #[inline]
    pub fn is_starter_equipment(&self, self_id: u32, item_kind: Option<&str>) -> bool {
        self.is_starter_equipment_with(self_id, item_kind, None)
    }

    /// `isStarterEquipment(item, template)` with optional caller-supplied template override.
    #[inline]
    pub fn is_starter_equipment_with(
        &self,
        self_id: u32,
        item_kind: Option<&str>,
        ovr: Option<TemplateOverride<'_>>,
    ) -> bool {
        self.starter_item_ids.contains(&self_id)
            && self.is_equipment_item_with(self_id, item_kind, ovr)
    }

    /// `isSkillBookItem(item, template)`.
    pub fn is_skill_book_item(
        &self,
        self_id: u32,
        item_kind: Option<&str>,
        item_name: Option<&str>,
        item_template_kind: Option<&str>,
    ) -> bool {
        self.is_skill_book_item_with(self_id, item_kind, item_name, item_template_kind, None)
    }

    /// `isSkillBookItem(item, template)` with optional caller-supplied template override.
    pub fn is_skill_book_item_with(
        &self,
        self_id: u32,
        item_kind: Option<&str>,
        item_name: Option<&str>,
        item_template_kind: Option<&str>,
        ovr: Option<TemplateOverride<'_>>,
    ) -> bool {
        let tmpl = self.eff_template(self_id, ovr);
        let kind = tmpl
            .map(|(k, _, _)| k)
            .filter(|s| !s.is_empty())
            .or_else(|| item_kind.filter(|s| !s.is_empty()))
            .unwrap_or("");
        let name_raw = tmpl
            .map(|(_, n, _)| n)
            .filter(|s| !s.is_empty())
            .or_else(|| item_name.filter(|s| !s.is_empty()))
            .unwrap_or("");
        if self.is_quest_item_with(self_id, item_kind, item_template_kind, ovr)
            || kind.starts_with("Weapon.")
            || kind.starts_with("Armor.")
        {
            return false;
        }
        let lower_name = name_raw.to_lowercase();
        kind.starts_with("Other.Spellbook")
            || lower_name.contains("spellbook")
            || starts_with_amulet_word(&lower_name)
            || self.skill_book_ids.contains(&self_id)
    }

    /// `isBelowCGrade(item)`.
    #[inline]
    pub fn is_below_c_grade(&self, self_id: u32) -> bool {
        self.recipe_info(self_id)
            .is_some_and(|info| grade_index(Some(info.product_rank)) < 2)
    }

    /// `isShotRecipeItem(item)`.
    pub fn is_shot_recipe_item(
        &self,
        self_id: u32,
        item_kind: Option<&str>,
        item_name: Option<&str>,
    ) -> bool {
        let Some(info) = self.recipe_info(self_id) else {
            return false;
        };
        self.is_recipe_item(self_id, item_kind, item_name)
            && info.product.is_some_and(|p| p.kind == "Other.Shot")
    }

    /// `isMarketRecipeItem(item)`.
    pub fn is_market_recipe_item(
        &self,
        self_id: u32,
        item_kind: Option<&str>,
        item_name: Option<&str>,
    ) -> bool {
        let Some(info) = self.recipe_info(self_id) else {
            return false;
        };
        info.recipe.recipe_type == RecipeType::Dwarven
            && self.is_recipe_item(self_id, item_kind, item_name)
    }

    /// `isSpareConsumable(item, template)`.
    pub fn is_spare_consumable(&self, self_id: u32, item_kind: Option<&str>) -> bool {
        self.is_spare_consumable_with(self_id, item_kind, None)
    }

    /// `isSpareConsumable(item, template)` with optional caller-supplied template override.
    pub fn is_spare_consumable_with(
        &self,
        self_id: u32,
        item_kind: Option<&str>,
        ovr: Option<TemplateOverride<'_>>,
    ) -> bool {
        if self_id == 0
            || self_id == ADENA_ITEM_ID
            || self.is_grade_crystal(self_id)
            || self.is_enchant_scroll(self_id)
            || self.is_clan_progression_item(self_id)
            || self.recipe_material_ids.contains(&self_id)
        {
            return false;
        }
        if !self.is_consumable_item_with(self_id, item_kind, ovr) {
            return false;
        }
        self.base_price_with(self_id, ovr) > 0.0
    }

    /// `isNpcOnlyItem(item, template)`.
    pub fn is_npc_only_item(
        &self,
        self_id: u32,
        item_kind: Option<&str>,
        item_name: Option<&str>,
        item_template_kind: Option<&str>,
    ) -> bool {
        self.is_npc_only_item_with(self_id, item_kind, item_name, item_template_kind, None)
    }

    /// `isNpcOnlyItem(item, template)` with optional caller-supplied template override.
    pub fn is_npc_only_item_with(
        &self,
        self_id: u32,
        item_kind: Option<&str>,
        item_name: Option<&str>,
        item_template_kind: Option<&str>,
        ovr: Option<TemplateOverride<'_>>,
    ) -> bool {
        if self.is_quest_item_with(self_id, item_kind, item_template_kind, ovr) {
            return false;
        }
        if self.is_arrow(self_id, item_kind) {
            return true;
        }
        if self.is_starter_equipment_with(self_id, item_kind, ovr) {
            return true;
        }
        if self.is_skill_book_item_with(self_id, item_kind, item_name, item_template_kind, ovr) {
            return true;
        }
        if self.is_equipment_item_with(self_id, item_kind, ovr) {
            return false;
        }
        if self.is_market_recipe_item(self_id, item_kind, item_name) {
            return false;
        }
        let kind = self.kind_for_with(self_id, item_kind, ovr);
        kind == "Other.Tattoo"
            || NPC_ONLY_KINDS.iter().any(|prefix| kind.starts_with(prefix))
            || self.is_spare_consumable_with(self_id, item_kind, ovr)
            || self.is_recipe_item_with(self_id, item_kind, item_name, ovr)
    }

    /// `holdsEventStock(state, selfId)`: Seven Signs currencies or Christmas exchange items
    /// held on bot accounts when their respective event is enabled.
    pub fn holds_event_stock(&self, cfg: &EventStockConfig, self_id: u32) -> bool {
        let currency = SEVEN_SIGNS_CURRENCY_IDS.contains(&self_id);
        let christmas_keep = cfg.christmas_event_enabled && CHRISTMAS_KEEP_IDS.contains(&self_id);
        if (!currency && !christmas_keep) || !cfg.is_bot_account {
            return false;
        }
        if !currency {
            return true;
        }
        cfg.seven_signs_bot_participation
    }

    /// Returns `true` if an item is intrinsically kept / protected from disposition:
    /// Adena, tutorial beginner shots, quest items, active event stock, or items without
    /// a valid acquisition source (other than skill books that have a catalog template).
    pub fn is_keep_item(
        &self,
        self_id: u32,
        item_kind: Option<&str>,
        item_name: Option<&str>,
        item_template_kind: Option<&str>,
        event_cfg: &EventStockConfig,
    ) -> bool {
        if self_id == 0
            || self_id == ADENA_ITEM_ID
            || is_beginner_shot_restricted(self_id)
            || self.holds_event_stock(event_cfg, self_id)
            || self.is_quest_item(self_id, item_kind, item_template_kind)
        {
            return true;
        }
        let has_template = self.template_for(self_id).is_some();
        !self.has_source(self_id)
            && !(has_template
                && self.is_skill_book_item(self_id, item_kind, item_name, item_template_kind))
    }

    /// `isWarehouseCandidate(item, template)`.
    pub fn is_warehouse_candidate(
        &self,
        self_id: u32,
        amount: f64,
        equipped: bool,
        item_kind: Option<&str>,
        item_name: Option<&str>,
        item_template_kind: Option<&str>,
    ) -> bool {
        self.is_warehouse_candidate_with(
            self_id,
            amount,
            equipped,
            item_kind,
            item_name,
            item_template_kind,
            None,
        )
    }

    /// `isWarehouseCandidate(item, template)` with optional caller-supplied template override.
    #[allow(clippy::too_many_arguments)]
    pub fn is_warehouse_candidate_with(
        &self,
        self_id: u32,
        amount: f64,
        equipped: bool,
        item_kind: Option<&str>,
        item_name: Option<&str>,
        item_template_kind: Option<&str>,
        ovr: Option<TemplateOverride<'_>>,
    ) -> bool {
        if self.is_quest_item_with(self_id, item_kind, item_template_kind, ovr)
            || self.is_arrow(self_id, item_kind)
        {
            return false;
        }
        if self_id == 0 || self_id == ADENA_ITEM_ID || amount <= 0.0 || amount.is_nan() || equipped
        {
            return false;
        }
        if self.is_clan_progression_item(self_id) {
            return true;
        }
        if self.is_npc_only_item_with(self_id, item_kind, item_name, item_template_kind, ovr) {
            return false;
        }
        let kind = self.kind_for_with(self_id, item_kind, ovr);
        if kind.starts_with("Other.Material") {
            return true;
        }
        if self.is_enchant_scroll(self_id) {
            return true;
        }
        (kind.starts_with("Weapon.") || kind.starts_with("Armor."))
            && self.base_price_with(self_id, ovr) > WAREHOUSE_GEAR_MIN_BASE_PRICE
    }

    /// Catalog check for `canLearnRecipe(state, item)` (dwarven recipe + allowed by acquisition catalog).
    #[inline]
    pub fn can_learn_recipe_meta(&self, self_id: u32) -> bool {
        let Some(info) = self.recipe_info(self_id) else {
            return false;
        };
        info.recipe.recipe_type == RecipeType::Dwarven
            && self.allows_recipe(info.recipe.recipe_id)
    }

    /// `recipeDisposition(state, item, knownRecipeIds)`.
    pub fn recipe_disposition(
        &self,
        self_id: u32,
        item_kind: Option<&str>,
        item_name: Option<&str>,
        can_craft: bool,
        known_recipe_ids: &HashSet<u32>,
    ) -> Option<RecipeDispositionAction> {
        let info = self.recipe_info(self_id)?;
        if !self.is_recipe_item(self_id, item_kind, item_name) {
            return None;
        }
        if !self.has_source(self_id) || !self.allows_recipe(info.recipe.recipe_id) {
            return Some(RecipeDispositionAction::Keep {
                reason: "no_acquisition_source",
            });
        }
        let is_market = self.is_market_recipe_item(self_id, item_kind, item_name);
        if !can_craft {
            return Some(if is_market {
                RecipeDispositionAction::Market {
                    reason: "recipe_not_learnable",
                }
            } else {
                RecipeDispositionAction::Npc {
                    reason: "recipe_not_learnable",
                }
            });
        }
        if known_recipe_ids.contains(&info.recipe.recipe_id) {
            return Some(if is_market {
                RecipeDispositionAction::Market {
                    reason: "recipe_already_known",
                }
            } else {
                RecipeDispositionAction::Npc {
                    reason: "recipe_already_known",
                }
            });
        }
        Some(RecipeDispositionAction::Learn {
            reason: "recipe_book",
            recipe_id: info.recipe.recipe_id,
        })
    }

    // ========================================================================
    // Gnome / Supplier Stock Math & Item Nominal Valuation
    // ========================================================================

    /// `grossCrystalValue(template)`: `crystals * npcBuyPrice(crystal_base_price)`.
    pub fn gross_crystal_value(&self, self_id: u32) -> f64 {
        let Some(template) = self.template_for(self_id) else {
            return 0.0;
        };
        if !(template.kind.starts_with("Weapon.") || template.kind.starts_with("Armor.")) {
            return 0.0;
        }
        let crystals = js_nonneg_finite(template.cristals);
        if crystals <= 0.0 || crystals.is_nan() {
            return 0.0;
        }
        let Some(crystal_id) = crystal_id_for_rank(&template.rank) else {
            return 0.0;
        };
        if self.template_for(crystal_id).is_none() {
            return 0.0;
        }
        crystals * npc_buy_price(self.base_price(crystal_id))
    }

    /// `gnomeAsk(state, selfId, price)`: clamps ask to `[floor, ceiling]` or returns
    /// ceiling for finite-ceiling graded shots.
    pub fn gnome_ask(&self, row: Option<&GnomeStockRow>, self_id: u32, price: f64) -> f64 {
        let Some(row) = gnome_stock(row) else {
            return price;
        };
        let template = self.template_for(self_id);
        let base = template.map(|_| self.base_price(self_id)).unwrap_or(0.0);
        let sellable = base > 0.0
            && !is_beginner_shot_restricted(self_id)
            && !is_castle_regalia(self_id)
            && self_id != ADENA_ITEM_ID
            && template.is_none_or(|t| t.kind != "Other.Quest" && t.class2 != Some(3));
        let buyback_floor = if sellable {
            npc_buy_price(base) + 1.0
        } else {
            0.0
        };
        let gross_cryst_val = self.gross_crystal_value(self_id);
        let crystal_floor = if gross_cryst_val > 0.0 {
            gross_cryst_val + 1.0
        } else {
            0.0
        };
        let liquidation_floor = buyback_floor.max(crystal_floor);
        let floor = row.cost.max(liquidation_floor);
        let raw_ceiling = match row.ceiling {
            Some(c) if c.is_finite() && c > 0.0 => c,
            Some(c) if c == f64::INFINITY => f64::INFINITY,
            _ => f64::INFINITY,
        };
        let ceiling = floor.max(raw_ceiling);
        if ceiling.is_finite() && is_graded_shot(self_id) {
            return ceiling;
        }
        let asked = if price.is_nan() { floor } else { price };
        asked.max(floor).min(ceiling)
    }

    /// `gnomeFloor(state, selfId)`: minimum unit price a supplier accepts for consigned stock.
    pub fn gnome_floor(&self, row: Option<&GnomeStockRow>, self_id: u32) -> f64 {
        if gnome_stock(row).is_some() {
            self.gnome_ask(row, self_id, 0.0)
        } else {
            0.0
        }
    }

    /// `BotMarketPricing.npcPrice(item)`: `Infinity` if `npcComparable === false` or `enchant > 0`,
    /// else cheapest town NPC price (`Infinity` if none).
    pub fn npc_price(&self, self_id: u32, npc_comparable: bool, enchant: f64) -> f64 {
        if !npc_comparable || enchant > 0.0 {
            return f64::INFINITY;
        }
        self.npc_price_of(self_id).unwrap_or(f64::INFINITY)
    }

    /// `priceFor(state, item, template)` from `ItemDisposition.js` + `BotMarketPricing.priceAt`.
    pub fn price_for(
        &self,
        character_id: i64,
        shot_craft_product_id: Option<u32>,
        shot_craft_unit_price: f64,
        item: &InventoryItemInput,
        economy_rate: f64,
    ) -> f64 {
        let ovr = item.template_price.map(|price| TemplateOverride {
            kind: item.template_kind.as_deref().unwrap_or(""),
            name: "",
            price,
        });
        let Some((tmpl_kind, _, base_price)) = self.eff_template(item.self_id, ovr) else {
            return 0.0;
        };
        if base_price <= 0.0 {
            return 0.0;
        }
        if tmpl_kind == "Other.Shot"
            && shot_craft_product_id == Some(item.self_id)
            && shot_craft_unit_price.is_finite()
            && shot_craft_unit_price > 0.0
        {
            return shot_craft_unit_price;
        }
        nominal_sale_price(
            character_id,
            item.self_id,
            base_price,
            economy_rate,
            self.npc_price(item.self_id, item.npc_comparable.unwrap_or(true), sale_enchant(item)),
        )
    }
}

/// Price of a physical spare part, with the same stable seller discount
/// whether it is consigned, advertised, or offered to a clan member.
/// Prices from the NPC catalogue are already in final Adena.
pub fn nominal_sale_price(
    character_id: i64,
    self_id: u32,
    base_price: f64,
    economy_rate: f64,
    npc_price: f64,
) -> f64 {
    if !base_price.is_finite() || base_price <= 0.0 {
        return 0.0;
    }
    let seed = character_id
        .wrapping_mul(31)
        .wrapping_add(i64::from(self_id).wrapping_mul(17));
    let percent = 70 + (seed.wrapping_abs() % 21);
    let reference_price = scale_price(base_price, economy_rate, 1.0).min(npc_price);
    (reference_price * (percent as f64 / 100.0)).floor().max(1.0)
}

/// Consignment stock entry (`state.stats.gnomeStock[selfId]`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GnomeStockRow {
    pub cost: f64,
    pub ceiling: Option<f64>,
}

/// Validates a supplier's consignment stock row (`gnomeStock`: `row && Number(row.cost) > 0 ? row : null`).
#[inline]
pub fn gnome_stock(row: Option<&GnomeStockRow>) -> Option<GnomeStockRow> {
    let r = row?;
    if r.cost.is_finite() && r.cost > 0.0 {
        Some(*r)
    } else {
        None
    }
}

/// `saleEnchant(item)`: max of `item.enchant` and unequipped `item.instances[*].enchant`.
pub fn sale_enchant(item: &InventoryItemInput) -> f64 {
    let mut best = js_nonneg_finite(item.enchant);
    if let Some(instances) = &item.instances {
        for inst in instances {
            if !inst.equipped {
                let e = js_nonneg_finite(inst.enchant);
                if e > best {
                    best = e;
                }
            }
        }
    }
    best
}

// ============================================================================
// Inventory, Bag Slots, Cleanup & Clearing Types
// ============================================================================

/// Physical item instance inside a non-stackable inventory row.
#[derive(Debug, Clone, PartialEq)]
pub struct InventoryInstance {
    pub id: i64,
    pub enchant: f64,
    pub amount: f64,
    pub equipped: bool,
}

/// Pre-extracted inventory row from `state.inventory[selfId]`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct InventoryItemInput {
    pub self_id: u32,
    pub name: Option<String>,
    pub kind: Option<String>,
    pub template_kind: Option<String>,
    pub template_price: Option<f64>,
    pub rank: Option<String>,
    pub amount: f64,
    pub enchant: f64,
    pub stackable: Option<bool>,
    pub equipped: bool,
    pub equipped_count: Option<f64>,
    pub instances: Option<Vec<InventoryInstance>>,
    pub npc_comparable: Option<bool>,
    pub starter_mob_loot_amount: f64,
    pub protected: bool,
    pub accepted_customer: bool,
    pub assigned_clan: bool,
    pub available: Option<bool>,
    pub protected_amount: f64,
    pub reserved_amount: f64,
}

impl InventoryItemInput {
    #[inline]
    fn effective_equipped_count(&self) -> f64 {
        let raw = self
            .equipped_count
            .unwrap_or(if self.equipped { 1.0 } else { 0.0 });
        if raw.is_finite() && raw > 0.0 {
            raw
        } else {
            0.0
        }
    }
}

/// `cleanupThresholds` result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CleanupThresholds {
    pub npc_only: bool,
    pub surplus: bool,
}

/// `cleanupThresholds({ slots, npcOnly, surplus })`.
#[inline]
pub fn cleanup_thresholds(slots: f64, npc_only: f64, surplus: f64) -> CleanupThresholds {
    CleanupThresholds {
        npc_only: npc_only >= NPC_ONLY_CLEANUP_MIN_SLOTS,
        surplus: slots >= NPC_SURPLUS_GEAR_MIN_SLOTS && surplus >= NPC_SURPLUS_GEAR_MIN_SLOTS,
    }
}

/// Counts occupied bag slots (`inventorySlotCount(state, skip)`).
pub fn inventory_slot_count<'a>(
    inventory: impl IntoIterator<Item = &'a InventoryItemInput>,
    skip: Option<&HashSet<u32>>,
) -> f64 {
    let mut total = 0.0;
    for item in inventory {
        if skip.is_some_and(|s| s.contains(&item.self_id)) {
            continue;
        }
        let amount = js_nonneg_finite(item.amount);
        if amount <= 0.0 {
            continue;
        }
        if let Some(instances) = &item.instances {
            total += instances.len() as f64;
        } else if item.stackable == Some(false) {
            total += amount;
        } else {
            total += 1.0;
        }
    }
    total
}

/// `saleSlots` output.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SaleSlotsResult {
    pub slots: f64,
    pub load: f64,
}

/// `clearingRows` entry.
#[derive(Debug, Clone, PartialEq)]
pub struct ClearingRow {
    pub self_id: u32,
    pub enchant: f64,
    pub count: f64,
    pub object_ids: Option<Vec<i64>>,
    pub slots: f64,
    pub value: f64,
}

/// `saleSeen` snapshot (`stats.marketSellSeen`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SaleSeen {
    pub items: Vec<u32>,
    pub buyers: Option<Vec<[f64; 2]>>,
}

/// A buy-side AFK trade board line (`storeType === 3`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoardBuyLine {
    pub owner_id: i64,
    pub price: f64,
    pub count: f64,
}

/// Scalar form of ItemDisposition.inventoryCleanupNeed for a live bag.
/// The hot path streams kit rows without allocating an inventory map.
#[derive(Clone, Copy, Debug, Default)]
pub struct CleanupCounts {
    pub slots: f64,
    pub limit: f64,
    pub fresh_slots: f64,
    pub npc_only_slots: f64,
    pub surplus_gear_slots: f64,
    pub has_candidates: bool,
}

impl CleanupCounts {
    pub fn need(self, in_party: bool, retry_holds: bool) -> Option<InventoryCleanupNeed> {
        let Self {
            slots, limit, fresh_slots, npc_only_slots, surplus_gear_slots, has_candidates,
        } = self;
        let over = cleanup_thresholds(slots, npc_only_slots, surplus_gear_slots);
        let over_capacity = slots > limit;
        let retry = !in_party && retry_holds;
        let half_full = has_candidates
            && solo_sale_slot_limit(in_party, retry).is_some_and(|min| fresh_slots >= min);

        if retry && !over_capacity && !over.npc_only {
            return None;
        }
        if !over_capacity && !over.npc_only && !over.surplus && !half_full {
            return None;
        }

        let reason = if over_capacity {
            CleanupReason::InventoryCapacity
        } else if over.npc_only {
            CleanupReason::NpcOnlyInventory
        } else if half_full {
            CleanupReason::InventoryHalfFull
        } else {
            CleanupReason::MarketSurplusInventory
        };
        let surplus_out = if reason == CleanupReason::MarketSurplusInventory {
            Some(surplus_gear_slots)
        } else {
            None
        };
        Some(InventoryCleanupNeed {
            reason,
            slots,
            npc_only_slots,
            surplus_gear_slots: surplus_out,
            limit,
        })
    }
}

/// Reason returned by `inventory_cleanup_need`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanupReason {
    InventoryCapacity,
    NpcOnlyInventory,
    InventoryHalfFull,
    MarketSurplusInventory,
}

impl CleanupReason {
    /// Exact JS string representation.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            CleanupReason::InventoryCapacity => "inventory_capacity",
            CleanupReason::NpcOnlyInventory => "npc_only_inventory",
            CleanupReason::InventoryHalfFull => "inventory_half_full",
            CleanupReason::MarketSurplusInventory => "market_surplus_inventory",
        }
    }
}

/// `inventoryCleanupNeed` output.
#[derive(Debug, Clone, PartialEq)]
pub struct InventoryCleanupNeed {
    pub reason: CleanupReason,
    pub slots: f64,
    pub npc_only_slots: f64,
    pub surplus_gear_slots: Option<f64>,
    pub limit: f64,
}

/// `soloSaleSlotLimit(state, retry)`.
#[inline]
pub fn solo_sale_slot_limit(in_party: bool, retry_holds: bool) -> Option<f64> {
    if !in_party && !retry_holds {
        Some(SOLO_BAG_SLOTS)
    } else {
        None
    }
}

/// `buyersOf(board, ids, characterId)`: per item `[best_bid, units_bid]` above NPC buyback.
pub fn buyers_of(
    catalog: &ItemDispositionCatalog,
    board_buy_lines_by_item: &HashMap<u32, Vec<BoardBuyLine>>,
    ids: &[u32],
    character_id: i64,
) -> Vec<[f64; 2]> {
    ids.iter()
        .map(|&id| {
            let buyback = npc_buy_price(catalog.base_price(id));
            let mut best = 0.0_f64;
            let mut units = 0.0_f64;
            if let Some(lines) = board_buy_lines_by_item.get(&id) {
                for line in lines {
                    if line.owner_id == character_id
                        || line.price <= buyback
                        || line.price.is_nan()
                        || buyback.is_nan()
                    {
                        continue;
                    }
                    let p = js_nonneg_finite(line.price);
                    if p > best {
                        best = p;
                    }
                    units += js_nonneg_finite(line.count);
                }
            }
            [best, units]
        })
        .collect()
}

/// `saleSeen(state)`: builds `{ items, buyers }` from sorted unique `retry_kinds` and optional board.
pub fn sale_seen(
    catalog: &ItemDispositionCatalog,
    retry_kinds: Vec<u32>,
    board_buy_lines_by_item: Option<&HashMap<u32, Vec<BoardBuyLine>>>,
    character_id: i64,
) -> SaleSeen {
    let buyers =
        board_buy_lines_by_item.map(|board| buyers_of(catalog, board, &retry_kinds, character_id));
    SaleSeen {
        items: retry_kinds,
        buyers,
    }
}

/// `openSaleKinds(state, ids)`.
pub fn open_sale_kinds(
    catalog: &ItemDispositionCatalog,
    seen: Option<&SaleSeen>,
    ids: &[u32],
    board_buy_lines_by_item: Option<&HashMap<u32, Vec<BoardBuyLine>>>,
    character_id: i64,
) -> HashSet<u32> {
    let mut kinds_vec = Vec::with_capacity(ids.len());
    let mut seen_kind = HashSet::new();
    for &id in ids {
        if seen_kind.insert(id) {
            kinds_vec.push(id);
        }
    }
    let Some(seen_data) = seen else {
        return seen_kind;
    };
    let mut open = HashSet::new();
    let mut tried = Vec::new();
    for &id in &kinds_vec {
        if !seen_data.items.contains(&id) {
            open.insert(id);
        } else {
            tried.push(id);
        }
    }
    if !tried.is_empty() {
        if let (Some(seen_buyers), Some(board)) = (&seen_data.buyers, board_buy_lines_by_item) {
            let current = buyers_of(catalog, board, &tried, character_id);
            for (at, [best, units]) in current.into_iter().enumerate() {
                let id = tried[at];
                let was = seen_data
                    .items
                    .iter()
                    .position(|&x| x == id)
                    .and_then(|idx| seen_buyers.get(idx))
                    .copied()
                    .unwrap_or([0.0, 0.0]);
                if best > js_nonneg_finite(was[0]) || units > js_nonneg_finite(was[1]) {
                    open.insert(id);
                }
            }
        }
    }
    open
}

/// `saleRetryHolds(state)`.
pub fn sale_retry_holds(
    catalog: &ItemDispositionCatalog,
    seen: Option<&SaleSeen>,
    retry_kinds: &[u32],
    board_buy_lines_by_item: Option<&HashMap<u32, Vec<BoardBuyLine>>>,
    character_id: i64,
) -> bool {
    seen.is_some()
        && open_sale_kinds(catalog, seen, retry_kinds, board_buy_lines_by_item, character_id)
            .is_empty()
}

// ============================================================================
// Reservation Structures & Pure Arithmetic
// ============================================================================

/// Craft provider flags for `ClanCrafting.recipeForProvider`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CraftProviderInput {
    pub public_station: bool,
    pub known: bool,
    pub workshop: bool,
}

/// A material entry inside an equipment plan (`plan.materials`, `crystalPreparation.materials`).
#[derive(Debug, Clone, PartialEq)]
pub struct PlanMaterialInput {
    pub self_id: u32,
    pub amount: f64,
    pub owned: Option<f64>,
}

/// An unseal attachment on an equipment plan (`plan.unseal`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnsealInput {
    pub source_id: u32,
    pub product_id: u32,
}

/// An equipment acquisition plan (`state.stats.equipmentPlan` or `inputPreparation` node).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EquipmentPlanInput {
    pub status: String,
    pub reason: String,
    pub strategy: String,
    pub target_self_id: u32,
    pub recipe_id: u32,
    pub clan_goal_clan_id: u32,
    pub is_luxury_exchange: bool,
    pub has_combine: bool,
    pub combine_result_id: u32,
    pub combine_requirements: Vec<(u32, f64)>,
    pub materials: Vec<PlanMaterialInput>,
    pub crystal_preparation_materials: Vec<(u32, f64)>,
    pub craft_providers: HashMap<u32, CraftProviderInput>,
    pub component_recipes: HashMap<u32, u32>,
    pub held_inputs: Option<HashMap<u32, f64>>,
    pub unseal: Option<UnsealInput>,
}

/// Pre-extracted active production setup (`shotCraft.preparing` / `wealthCraft` / `shotCraft.series` / `shotRecipeDemand`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProductionStateInput {
    pub shot_preparing_at: Option<f64>,
    pub shot_preparing_recipe_id: u32,
    pub shot_preparing_batches: i64,
    pub shot_preparing_crystal_gear: u32,
    pub wealth_craft_buying: bool,
    pub wealth_craft_at: Option<f64>,
    pub wealth_craft_recipe_id: u32,
    pub wealth_craft_batches: i64,
    pub series_recipe_id: u32,
    pub series_retained_batches: i64,
    pub shot_recipe_demand: Option<(u32, u32)>, // (recipe_id, item_id)
}

/// Warehouse row (`PersonalWarehouseIndex.inventory`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StoredWarehouseRow {
    pub amount: f64,
    pub reserved_amount: f64,
}

/// `storedEquipmentAmounts` result.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StoredEquipmentAmounts {
    pub primary: HashMap<u32, f64>,
    pub retained: HashMap<u32, f64>,
}

/// Pre-scored equipment entry for `reserved_upgrade_amounts`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UpgradeCandidateEntry {
    pub self_id: u32,
    pub slot: u32,
    pub rank: u8,
    pub score: f64,
    pub equipped: bool,
    pub amount: f64,
    pub suitable: bool,
}

/// Retained equipment plan entry `(plan, target_eligible, clan_craft_override)`.
pub type RetainedChainEntry = (EquipmentPlanInput, bool, Option<HashMap<u32, f64>>);

/// Full input bundle for `reserved_equipment_amounts`.
#[derive(Debug, Clone)]
pub struct ReservedEquipmentInput<'a> {
    pub inventory: &'a HashMap<u32, InventoryItemInput>,
    pub primary_plan: Option<&'a EquipmentPlanInput>,
    pub primary_target_eligible: bool,
    pub primary_clan_craft_override: Option<&'a HashMap<u32, f64>>,
    pub retained_chain: &'a [RetainedChainEntry],
    pub stored_warehouse: &'a HashMap<u32, StoredWarehouseRow>,
    pub stock_included: bool,
    pub upgrade_entries: &'a [UpgradeCandidateEntry],
    pub henna_dye: Option<(u32, f64)>,
    pub prepared_amounts: &'a HashMap<u32, f64>,
    pub required_book_ids: &'a [u32],
    pub clan_reserved: &'a HashMap<u32, f64>,
    pub include_craft: bool,
    pub include_clan: bool,
}

/// Resolves effective materials for `ClanCrafting.recipeForProvider(component, provider, 1)`.
fn recipe_materials_for_provider(
    recipe: &RecipeEntry,
    provider: Option<&CraftProviderInput>,
) -> Vec<(u32, f64)> {
    let is_station = match provider {
        None => true,
        Some(p) => p.public_station,
    };
    if is_station {
        return recipe
            .materials
            .iter()
            .filter(|m| recipe.recipe_item_id == 0 || m.self_id != recipe.recipe_item_id)
            .map(|m| (m.self_id, m.amount))
            .collect();
    }
    if let Some(p) = provider {
        if p.known || p.workshop {
            return recipe
                .materials
                .iter()
                .map(|m| (m.self_id, m.amount))
                .collect();
        }
    }
    let mut out: Vec<(u32, f64)> = recipe
        .materials
        .iter()
        .map(|m| (m.self_id, m.amount))
        .collect();
    if recipe.recipe_item_id > 0 {
        if let Some(row) = out.iter_mut().find(|(id, _)| *id == recipe.recipe_item_id) {
            row.1 += 1.0;
        } else {
            out.push((recipe.recipe_item_id, 1.0));
        }
    }
    out
}

/// `equipmentInputPlan(state, plan)`: re-activates a `wish_focus`-deferred plan's reservation
/// view when its target is still eligible (`considerable && !equipmentTargetFulfilled`).
pub fn equipment_input_plan(
    catalog: &ItemDispositionCatalog,
    plan: &EquipmentPlanInput,
    target_eligible: bool,
) -> EquipmentPlanInput {
    if plan.status != "deferred" || plan.reason != "wish_focus" {
        return plan.clone();
    }
    let strategy = if plan.is_luxury_exchange {
        "luxury_exchange"
    } else if plan.recipe_id > 0 {
        "craft"
    } else if plan.has_combine {
        "market"
    } else {
        ""
    };
    let target_id = if plan.combine_result_id > 0 {
        plan.combine_result_id
    } else {
        plan.target_self_id
    };
    if strategy.is_empty()
        || plan.target_self_id == 0
        || catalog.template_for(target_id).is_none()
        || !target_eligible
    {
        return plan.clone();
    }
    let mut activated = plan.clone();
    activated.strategy = strategy.to_string();
    activated.status = "active".to_string();
    activated
}

/// `reservedCraftAmounts(state, plan)`.
pub fn reserved_craft_amounts(
    catalog: &ItemDispositionCatalog,
    plan: &EquipmentPlanInput,
    inventory: &HashMap<u32, InventoryItemInput>,
    clan_craft_override: Option<&HashMap<u32, f64>>,
) -> HashMap<u32, f64> {
    if !matches!(
        plan.status.as_str(),
        "active" | "component_ready" | "ready_to_craft"
    ) || plan.strategy != "craft"
    {
        return HashMap::new();
    }
    if plan.clan_goal_clan_id > 0 && plan.recipe_id > 0 {
        if let Some(override_map) = clan_craft_override {
            return override_map.clone();
        }
    }
    fn reserve_recursive(
        catalog: &ItemDispositionCatalog,
        plan: &EquipmentPlanInput,
        inventory: &HashMap<u32, InventoryItemInput>,
        materials: &[(u32, f64, Option<f64>)],
        multiplier: f64,
        visited: &HashSet<u32>,
        reserved: &mut HashMap<u32, f64>,
    ) {
        for &(self_id, mat_amount, mat_owned) in materials {
            if self_id == 0 || visited.contains(&self_id) {
                continue;
            }
            let required = js_nonneg_finite(mat_amount) * multiplier;
            let entry = reserved.entry(self_id).or_insert(0.0);
            *entry += required;
            let owned = inventory
                .get(&self_id)
                .map(|i| js_nonneg_finite(i.amount))
                .or(mat_owned.map(js_nonneg_finite))
                .unwrap_or(0.0);
            let missing = (required - owned).max(0.0);
            let component = if missing > 0.0 {
                plan.component_recipes
                    .get(&self_id)
                    .and_then(|&rid| catalog.recipe_by_recipe_id(rid))
                    .or_else(|| catalog.recipe_by_product_id(self_id))
            } else {
                None
            };
            if let Some(comp) = component {
                let provider = plan.craft_providers.get(&comp.recipe_id);
                let sub_mats: Vec<(u32, f64, Option<f64>)> =
                    recipe_materials_for_provider(comp, provider)
                        .into_iter()
                        .map(|(id, amt)| (id, amt, None))
                        .collect();
                let prod_count = comp.product_count.max(1.0);
                let mult = (missing / prod_count).ceil();
                let mut next_visited = visited.clone();
                next_visited.insert(self_id);
                reserve_recursive(
                    catalog,
                    plan,
                    inventory,
                    &sub_mats,
                    mult,
                    &next_visited,
                    reserved,
                );
            }
        }
    }

    let mut reserved = HashMap::new();
    let root_mats: Vec<(u32, f64, Option<f64>)> = plan
        .materials
        .iter()
        .map(|m| (m.self_id, m.amount, m.owned))
        .collect();
    let visited = HashSet::new();
    reserve_recursive(
        catalog,
        plan,
        inventory,
        &root_mats,
        1.0,
        &visited,
        &mut reserved,
    );
    reserved
}

/// `reservedCombinationAmounts(state, plan)`.
pub fn reserved_combination_amounts(plan: &EquipmentPlanInput) -> HashMap<u32, f64> {
    if !plan.has_combine
        || !matches!(
            plan.status.as_str(),
            "active" | "component_ready" | "ready_to_craft" | "blocked"
        )
    {
        return HashMap::new();
    }
    let mut reserved = HashMap::new();
    for &(self_id, amount) in &plan.combine_requirements {
        if self_id == 0 {
            continue;
        }
        let amt = js_nonneg_finite(amount);
        let entry = reserved.entry(self_id).or_insert(0.0);
        if amt > *entry {
            *entry = amt;
        }
    }
    reserved
}

/// `capDeferredInputs(plan, amounts)`.
pub fn cap_deferred_inputs(
    original_status: &str,
    original_reason: &str,
    held_inputs: Option<&HashMap<u32, f64>>,
    amounts: HashMap<u32, f64>,
) -> HashMap<u32, f64> {
    if original_status != "deferred" || original_reason != "wish_focus" {
        return amounts;
    }
    let Some(held) = held_inputs else {
        return amounts;
    };
    amounts
        .into_iter()
        .filter_map(|(id, amount)| {
            let cap = js_nonneg_finite(held.get(&id).copied().unwrap_or(0.0));
            let capped = amount.min(cap);
            if capped > 0.0 {
                Some((id, capped))
            } else {
                None
            }
        })
        .collect()
}

/// `equipmentMaterialAmounts(state, original, options)`.
pub fn equipment_material_amounts(
    catalog: &ItemDispositionCatalog,
    inventory: &HashMap<u32, InventoryItemInput>,
    original: &EquipmentPlanInput,
    target_eligible: bool,
    include_craft: bool,
    clan_craft_override: Option<&HashMap<u32, f64>>,
) -> HashMap<u32, f64> {
    let plan = equipment_input_plan(catalog, original, target_eligible);
    let mut amounts = if include_craft {
        reserved_craft_amounts(catalog, &plan, inventory, clan_craft_override)
    } else {
        HashMap::new()
    };
    for (id, amount) in reserved_combination_amounts(&plan) {
        let entry = amounts.entry(id).or_insert(0.0);
        if amount > *entry {
            *entry = amount;
        }
    }
    if plan.strategy == "luxury_exchange" && plan.status == "active" {
        for mat in &plan.materials {
            let amt = js_nonneg_finite(mat.amount);
            let entry = amounts.entry(mat.self_id).or_insert(0.0);
            if amt > *entry {
                *entry = amt;
            }
        }
    }
    if plan.status == "active" {
        for &(self_id, amount) in &plan.crystal_preparation_materials {
            let amt = js_nonneg_finite(amount);
            let entry = amounts.entry(self_id).or_insert(0.0);
            if amt > *entry {
                *entry = amt;
            }
        }
    }
    cap_deferred_inputs(
        &original.status,
        &original.reason,
        original.held_inputs.as_ref(),
        amounts,
    )
}

/// `collectedEquipmentInputs(state, plan)`.
pub fn collected_equipment_inputs(
    catalog: &ItemDispositionCatalog,
    inventory: &HashMap<u32, InventoryItemInput>,
    plan: &EquipmentPlanInput,
    target_eligible: bool,
    clan_craft_override: Option<&HashMap<u32, f64>>,
) -> HashMap<u32, f64> {
    equipment_material_amounts(
        catalog,
        inventory,
        plan,
        target_eligible,
        true,
        clan_craft_override,
    )
    .into_iter()
    .filter_map(|(id, amount)| {
        let held = inventory
            .get(&id)
            .map(|i| js_nonneg_finite(i.amount))
            .unwrap_or(0.0);
        let collected = amount.min(held);
        if collected > 0.0 {
            Some((id, collected))
        } else {
            None
        }
    })
    .collect()
}

/// `kitGear(state, timestamp)`: crystal donor gear held while `shotCraft.preparing` is live.
#[inline]
pub fn kit_gear(prod: &ProductionStateInput, timestamp: f64) -> u32 {
    match prod.shot_preparing_at {
        Some(at) if at.is_finite() && at + PRODUCTION_KIT_TTL_MS > timestamp => {
            prod.shot_preparing_crystal_gear
        }
        _ => 0,
    }
}

/// `recipeInputAmounts(recipeId, batches)` (`1 <= batches <= 64`).
pub fn recipe_input_amounts(
    catalog: &ItemDispositionCatalog,
    recipe_id: u32,
    batches: i64,
) -> HashMap<u32, f64> {
    if !(1..=64).contains(&batches) {
        return HashMap::new();
    }
    let Some(recipe) = catalog.recipe_by_recipe_id(recipe_id) else {
        return HashMap::new();
    };
    let mult = batches as f64;
    let mut out = HashMap::new();
    for mat in &recipe.materials {
        out.insert(mat.self_id, js_nonneg_finite(mat.amount) * mult);
    }
    out
}

/// `productionInputAmounts(state, timestamp)`.
pub fn production_input_amounts(
    catalog: &ItemDispositionCatalog,
    prod: &ProductionStateInput,
    timestamp: f64,
) -> HashMap<u32, f64> {
    let shot_live = prod
        .shot_preparing_at
        .is_some_and(|at| at.is_finite() && at + PRODUCTION_KIT_TTL_MS > timestamp);
    let (setup_live, setup_recipe_id, setup_batches) = if shot_live {
        (
            true,
            prod.shot_preparing_recipe_id,
            prod.shot_preparing_batches,
        )
    } else if prod.wealth_craft_buying {
        let wealth_live = prod
            .wealth_craft_at
            .is_some_and(|at| at.is_finite() && at + PRODUCTION_KIT_TTL_MS > timestamp);
        (
            wealth_live,
            prod.wealth_craft_recipe_id,
            prod.wealth_craft_batches,
        )
    } else {
        (false, 0, 0)
    };

    let mut inputs = if setup_live {
        recipe_input_amounts(catalog, setup_recipe_id, setup_batches)
    } else {
        HashMap::new()
    };

    if prod.series_recipe_id > 0 && prod.series_retained_batches > 0 {
        for (id, amount) in
            recipe_input_amounts(catalog, prod.series_recipe_id, prod.series_retained_batches)
        {
            let entry = inputs.entry(id).or_insert(0.0);
            if amount > *entry {
                *entry = amount;
            }
        }
    }

    if let Some((wanted_recipe_id, wanted_item_id)) = prod.shot_recipe_demand {
        if let Some(recipe) = catalog.recipe_by_recipe_id(wanted_recipe_id) {
            if is_graded_shot(recipe.product_id) && recipe.recipe_item_id == wanted_item_id {
                let entry = inputs.entry(recipe.recipe_item_id).or_insert(0.0);
                if 1.0 > *entry {
                    *entry = 1.0;
                }
            }
        }
    }

    let gear = kit_gear(prod, timestamp);
    if gear > 0 {
        *inputs.entry(gear).or_insert(0.0) += 1.0;
    }

    inputs
}

/// `retainedEquipmentAmounts(state)`: sums `equipmentMaterialAmounts` over active
/// `inputPreparation` chain nodes (empty if `owner.reason === 'cancelled'`).
pub fn retained_equipment_amounts(
    catalog: &ItemDispositionCatalog,
    owner_cancelled: bool,
    retained_chain: &[RetainedChainEntry],
    inventory: &HashMap<u32, InventoryItemInput>,
) -> HashMap<u32, f64> {
    if owner_cancelled {
        return HashMap::new();
    }
    let mut result = HashMap::new();
    for (raw_plan, target_eligible, clan_override) in retained_chain {
        let plan = equipment_input_plan(catalog, raw_plan, *target_eligible);
        if plan.strategy == "none" || plan.status != "active" {
            continue;
        }
        for (id, amount) in equipment_material_amounts(
            catalog,
            inventory,
            raw_plan,
            *target_eligible,
            true,
            clan_override.as_ref(),
        ) {
            *result.entry(id).or_insert(0.0) += amount;
        }
    }
    result
}

/// One row of ItemDisposition.storedEquipmentAmounts. Callers with a
/// cached recipe bill can reprice a moving stack without rebuilding
/// inventory maps or walking the component tree.
pub fn stored_equipment_row(
    bank: f64,
    bag: f64,
    needed: f64,
    retained: f64,
    paused: bool,
) -> (f64, f64) {
    let primary = bank.min(if paused {
        needed
    } else {
        (needed - bag).max(0.0)
    });
    (primary, (bank - primary).max(0.0).min(retained))
}

/// `storedEquipmentAmounts(state, stored)`.
pub fn stored_equipment_amounts(
    catalog: &ItemDispositionCatalog,
    inventory: &HashMap<u32, InventoryItemInput>,
    stored: &HashMap<u32, StoredWarehouseRow>,
    primary_plan: Option<&EquipmentPlanInput>,
    primary_target_eligible: bool,
    primary_clan_override: Option<&HashMap<u32, f64>>,
    retained_chain: &[RetainedChainEntry],
) -> StoredEquipmentAmounts {
    let primary = match primary_plan {
        Some(p) => equipment_material_amounts(
            catalog,
            inventory,
            p,
            primary_target_eligible,
            true,
            primary_clan_override,
        ),
        None => HashMap::new(),
    };
    let owner_cancelled = primary_plan.is_some_and(|p| p.reason == "cancelled");
    let retained = retained_equipment_amounts(catalog, owner_cancelled, retained_chain, inventory);
    let paused = primary_plan.is_some_and(|p| p.status == "deferred");

    let mut all_ids: HashSet<u32> = primary.keys().copied().collect();
    all_ids.extend(retained.keys().copied());

    let mut out = StoredEquipmentAmounts::default();
    for id in all_ids {
        let bank = stored
            .get(&id)
            .map(|row| (js_nonneg_finite(row.amount) - js_nonneg_finite(row.reserved_amount)).max(0.0))
            .unwrap_or(0.0);
        let needed = primary.get(&id).copied().unwrap_or(0.0);
        let bag = inventory
            .get(&id)
            .map(|i| js_nonneg_finite(i.amount))
            .unwrap_or(0.0);
        let ret_needed = retained.get(&id).copied().unwrap_or(0.0);
        let (prim_alloc, ret_alloc) =
            stored_equipment_row(bank, bag, needed, ret_needed, paused);
        out.primary.insert(id, prim_alloc);
        out.retained.insert(id, ret_alloc);
    }
    out
}

/// `reservedUpgradeAmounts(state)` over armor slots `[6, 9, 10, 11, 12, 15]`.
pub fn reserved_upgrade_amounts(entries: &[UpgradeCandidateEntry]) -> HashMap<u32, f64> {
    let mut equipped_by_slot: HashMap<u32, UpgradeCandidateEntry> = HashMap::new();
    let mut staged_by_slot: HashMap<u32, UpgradeCandidateEntry> = HashMap::new();

    for &entry in entries {
        if !matches!(entry.slot, 6 | 9 | 10 | 11 | 12 | 15) {
            continue;
        }
        if entry.equipped {
            equipped_by_slot.insert(entry.slot, entry);
            continue;
        }
        if entry.amount < 1.0 || !entry.suitable {
            continue;
        }
        let replace = match staged_by_slot.get(&entry.slot) {
            None => true,
            Some(cur) => {
                entry.rank > cur.rank
                    || (entry.rank == cur.rank && entry.score > cur.score)
            }
        };
        if replace {
            staged_by_slot.insert(entry.slot, entry);
        }
    }

    let mut reserved = HashMap::new();
    for (slot, candidate) in staged_by_slot {
        let worn = if slot == 15 {
            let mut candidates: Vec<UpgradeCandidateEntry> = [15_u32, 10, 11]
                .into_iter()
                .filter_map(|s| equipped_by_slot.get(&s).copied())
                .collect();
            candidates.sort_by(|left, right| {
                right
                    .rank
                    .cmp(&left.rank)
                    .then_with(|| right.score.total_cmp(&left.score))
            });
            candidates.into_iter().next()
        } else {
            equipped_by_slot.get(&slot).copied().or_else(|| {
                if matches!(slot, 10 | 11) {
                    equipped_by_slot.get(&15).copied()
                } else {
                    None
                }
            })
        };

        let is_upgrade = match worn {
            None => true,
            Some(w) => {
                candidate.rank > w.rank
                    || (candidate.rank == w.rank && candidate.score > w.score)
            }
        };
        if is_upgrade {
            reserved.insert(candidate.self_id, 1.0);
        }
    }
    reserved
}

/// `reservedEquipmentAmounts(state, options)`: combines `inputs`, `upgrades`, `unseal`,
/// `henna`, `retained`, `prepared`, `requiredBooks`, `target`, and `clan` using
/// `max(inputs[id], upgrades[id]) + retained[id] + clan[id]`.
pub fn reserved_equipment_amounts(
    catalog: &ItemDispositionCatalog,
    input: &ReservedEquipmentInput<'_>,
) -> HashMap<u32, f64> {
    let exchange = input
        .primary_plan
        .map(|p| equipment_input_plan(catalog, p, input.primary_target_eligible));
    let mut inputs = match input.primary_plan {
        Some(p) => equipment_material_amounts(
            catalog,
            input.inventory,
            p,
            input.primary_target_eligible,
            input.include_craft,
            input.primary_clan_craft_override,
        ),
        None => HashMap::new(),
    };
    let stored = if input.stock_included {
        None
    } else {
        Some(stored_equipment_amounts(
            catalog,
            input.inventory,
            input.stored_warehouse,
            input.primary_plan,
            input.primary_target_eligible,
            input.primary_clan_craft_override,
            input.retained_chain,
        ))
    };
    if let (Some(st), Some(p)) = (&stored, input.primary_plan) {
        if p.status == "deferred" {
            for (&id, &amount) in &st.primary {
                let entry = inputs.entry(id).or_insert(0.0);
                *entry = (*entry - amount).max(0.0);
            }
        }
    }

    let mut upgrades = reserved_upgrade_amounts(input.upgrade_entries);
    if let Some(ex) = &exchange {
        if let Some(unseal) = ex.unseal {
            if ex.target_self_id == unseal.product_id
                && catalog.has_unseal(unseal.source_id, unseal.product_id)
                && matches!(
                    ex.status.as_str(),
                    "active" | "component_ready" | "ready_to_craft" | "deferred"
                )
            {
                let entry = upgrades.entry(unseal.source_id).or_insert(0.0);
                if 1.0 > *entry {
                    *entry = 1.0;
                }
            }
        }
    }

    if let Some((dye_id, dye_amt)) = input.henna_dye {
        let amt = js_nonneg_finite(dye_amt);
        let entry = upgrades.entry(dye_id).or_insert(0.0);
        if amt > *entry {
            *entry = amt;
        }
    }

    let owner_cancelled = input.primary_plan.is_some_and(|p| p.reason == "cancelled");
    let raw_retained =
        retained_equipment_amounts(catalog, owner_cancelled, input.retained_chain, input.inventory);
    let mut retained = HashMap::new();
    for (id, amount) in raw_retained {
        let parked = stored
            .as_ref()
            .and_then(|s| s.retained.get(&id).copied())
            .unwrap_or(0.0);
        retained.insert(id, (amount - parked).max(0.0));
    }

    for (&id, &amount) in input.prepared_amounts {
        let amt = js_nonneg_finite(amount);
        let entry = upgrades.entry(id).or_insert(0.0);
        if amt > *entry {
            *entry = amt;
        }
    }

    for &book_id in input.required_book_ids {
        let entry = upgrades.entry(book_id).or_insert(0.0);
        if 1.0 > *entry {
            *entry = 1.0;
        }
    }

    if let Some(p) = input.primary_plan {
        let target_id = p.target_self_id;
        if target_id > 0 {
            if let Some(row) = input.inventory.get(&target_id) {
                if js_nonneg_finite(row.amount) > 0.0 && !row.equipped {
                    upgrades.insert(target_id, 1.0);
                }
            }
        }
    }

    let mut all_ids: HashSet<u32> = inputs.keys().copied().collect();
    all_ids.extend(upgrades.keys().copied());
    all_ids.extend(retained.keys().copied());
    if input.include_clan {
        all_ids.extend(input.clan_reserved.keys().copied());
    }

    let mut reserved = HashMap::new();
    for id in all_ids {
        let inp = inputs.get(&id).copied().unwrap_or(0.0);
        let upg = upgrades.get(&id).copied().unwrap_or(0.0);
        let ret = retained.get(&id).copied().unwrap_or(0.0);
        let cln = if input.include_clan {
            input.clan_reserved.get(&id).copied().unwrap_or(0.0)
        } else {
            0.0
        };
        reserved.insert(id, inp.max(upg) + ret + cln);
    }
    reserved
}

/// `saleReservations(state, reserved, timestamp, plannedKit)`:
/// `reserved[id] + max(productionInputAmounts[id], plannedKit[id])`.
pub fn sale_reservations(
    catalog: &ItemDispositionCatalog,
    reserved_equipment: &HashMap<u32, f64>,
    prod: &ProductionStateInput,
    timestamp: f64,
    planned_kit: Option<&HashMap<u32, f64>>,
) -> HashMap<u32, f64> {
    let mut result = reserved_equipment.clone();
    let mut kit = production_input_amounts(catalog, prod, timestamp);
    if let Some(pk) = planned_kit {
        for (&id, &amount) in pk {
            let amt = js_nonneg_finite(amount);
            let entry = kit.entry(id).or_insert(0.0);
            if amt > *entry {
                *entry = amt;
            }
        }
    }
    for (id, amount) in kit {
        *result.entry(id).or_insert(0.0) += amount;
    }
    result
}

/// `CraftInputReservations.holdAmounts(state)`: per item, largest need across held roots,
/// capped by bag amount.
pub fn hold_amounts(
    inventory: &HashMap<u32, InventoryItemInput>,
    craft_hold: &[Vec<(u32, f64)>],
) -> HashMap<u32, f64> {
    let mut reserved = HashMap::new();
    for needs in craft_hold {
        for &(id, need) in needs {
            let held = inventory
                .get(&id)
                .map(|i| js_nonneg_finite(i.amount))
                .unwrap_or(0.0);
            let amount = held.min(js_nonneg_finite(need));
            if amount > 0.0 {
                let entry = reserved.entry(id).or_insert(0.0);
                if amount > *entry {
                    *entry = amount;
                }
            }
        }
    }
    reserved
}

/// `keptStock` (potions + shots + Scroll of Escape) computed over bag inventory.
///
/// Mirrors `HealingPotionStock.keptAmounts`, `ShotStock.keptAmounts` (supplied in `shot_kept`),
/// and `ScrollStock.keptAmounts` (keeps all held Scroll of Escape `736`).
pub fn kept_stock(
    inventory: &HashMap<u32, InventoryItemInput>,
    level: u32,
    potion_target: f64,
    shot_kept: &HashMap<u32, f64>,
) -> HashMap<u32, f64> {
    let mut kept = HashMap::new();
    let min_heal = if level <= 19 { 40.0 } else { 120.0 };
    let mut left = js_nonneg(potion_target);
    for (id, heal) in HOT_POTIONS_STRONGEST_FIRST {
        if heal < min_heal || left <= 0.0 {
            break;
        }
        let held = inventory
            .get(&id)
            .map(|i| js_nonneg_finite(i.amount))
            .unwrap_or(0.0);
        let amt = left.min(held);
        if amt > 0.0 {
            kept.insert(id, amt);
        }
        left -= amt;
    }
    for id in EMERGENCY_POTION_IDS {
        let held = inventory
            .get(&id)
            .map(|i| js_nonneg_finite(i.amount))
            .unwrap_or(0.0);
        if held > 0.0 {
            kept.insert(id, held);
        }
    }
    for (&id, &amt) in shot_kept {
        let a = js_nonneg(amt);
        if a > 0.0 || shot_kept.contains_key(&id) {
            kept.insert(id, a);
        }
    }
    let scrolls = inventory
        .get(&SCROLL_OF_ESCAPE_ID)
        .map(|i| js_nonneg_finite(i.amount))
        .unwrap_or(0.0);
    if scrolls > 0.0 {
        kept.insert(SCROLL_OF_ESCAPE_ID, scrolls);
    }
    kept
}

// ============================================================================
// Actor Unreserved Items, Free Amount & Sale/Liquidation/Warehouse Candidates
// ============================================================================

/// An actor backpack item entry (`unreservedActorItems`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActorItemInput {
    pub self_id: u32,
    pub amount: f64,
    pub equipped: bool,
}

/// `unreservedActorItems(state, items)`: returns the indices (in original slice order)
/// of actor backpack items that are not consumed by `reserved`.
pub fn unreserved_actor_item_indices(
    catalog: &ItemDispositionCatalog,
    event_cfg: &EventStockConfig,
    reserved_in: &HashMap<u32, f64>,
    items: &[ActorItemInput],
) -> Vec<usize> {
    let mut reserved = reserved_in.clone();
    for item in items {
        if item.equipped {
            let entry = reserved.entry(item.self_id).or_insert(0.0);
            *entry = (*entry - js_nonneg_finite(item.amount)).max(0.0);
        }
    }
    let mut kept = Vec::with_capacity(items.len());
    for (idx, item) in items.iter().enumerate() {
        if item.equipped {
            kept.push(idx);
            continue;
        }
        if catalog.holds_event_stock(event_cfg, item.self_id) {
            continue;
        }
        let avail_res = js_nonneg(reserved.get(&item.self_id).copied().unwrap_or(0.0));
        let protected_amount = js_nonneg_finite(item.amount).min(avail_res);
        reserved.insert(item.self_id, (avail_res - protected_amount).max(0.0));
        if protected_amount <= 0.0 {
            kept.push(idx);
        }
    }
    kept
}

/// `protectedStarterLootAmount(item, kind)`.
pub fn protected_starter_loot_amount(
    catalog: &ItemDispositionCatalog,
    item: &InventoryItemInput,
    kind: &str,
) -> f64 {
    if kind.starts_with("Other.Material") {
        return 0.0;
    }
    if kind.starts_with("Weapon.") || kind.starts_with("Armor.") {
        let rank = item
            .rank
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                catalog
                    .template_for(item.self_id)
                    .map(|t| t.rank.as_str())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or("none");
        if grade_index(Some(rank)) < 2 {
            return 0.0;
        }
    }
    let amt = js_nonneg_finite(item.amount);
    let loot = js_nonneg_finite(item.starter_mob_loot_amount);
    amt.min(loot).max(0.0)
}

/// `WealthCraftDecision.freeUnits(state, item, reserved, equippedCount, starterMobLootAmount)`.
pub fn wealth_free_units(
    item: &InventoryItemInput,
    reserved_for_id: f64,
    clan_material_demand_for_id: f64,
    equipped_count: f64,
    starter_mob_loot_amount: f64,
) -> f64 {
    if item.protected
        || item.accepted_customer
        || item.assigned_clan
        || item.available == Some(false)
    {
        return 0.0;
    }
    let amt_floor = js_nonneg_finite(item.amount).floor();
    let eq_eff = if equipped_count > 0.0 {
        js_nonneg_finite(equipped_count)
    } else if item.equipped {
        js_nonneg_finite(item.amount)
    } else {
        0.0
    };
    let guard = eq_eff
        .max(js_nonneg(reserved_for_id))
        .max(js_nonneg_finite(clan_material_demand_for_id))
        .max(js_nonneg_finite(item.protected_amount))
        .max(js_nonneg_finite(starter_mob_loot_amount))
        .max(js_nonneg_finite(item.reserved_amount));
    (amt_floor - guard).max(0.0)
}

/// `saleFreeAmount(state, item, reserved, known)`.
pub fn sale_free_amount(
    catalog: &ItemDispositionCatalog,
    event_cfg: &EventStockConfig,
    item: &InventoryItemInput,
    reserved: &HashMap<u32, f64>,
    clan_material_demand: &HashMap<u32, f64>,
) -> f64 {
    if catalog.holds_event_stock(event_cfg, item.self_id) {
        return 0.0;
    }
    let kind = catalog.kind_for(item.self_id, item.kind.as_deref());
    let npc_only = catalog.is_npc_only_item(
        item.self_id,
        item.kind.as_deref(),
        item.name.as_deref(),
        item.template_kind.as_deref(),
    );
    let protected_amount = if npc_only {
        0.0
    } else {
        protected_starter_loot_amount(catalog, item, kind)
    };
    let equipped_count = item.effective_equipped_count();
    let res_for_id = js_nonneg(reserved.get(&item.self_id).copied().unwrap_or(0.0));
    let clan_for_id = js_nonneg_finite(
        clan_material_demand
            .get(&item.self_id)
            .copied()
            .unwrap_or(0.0),
    );
    let item_amt = js_nonneg_finite(item.amount);
    let lhs = (item_amt - equipped_count - res_for_id - protected_amount).max(0.0);
    let rhs = wealth_free_units(
        item,
        res_for_id,
        clan_for_id,
        equipped_count,
        protected_amount,
    );
    lhs.min(rhs)
}

/// Options controlling `sale_candidates`.
#[derive(Debug, Clone, Default)]
pub struct SaleOptions {
    pub unlimited: bool,
    pub limit: Option<usize>,
    pub only_npc: bool,
    pub presence_only: bool,
    pub now_ms: f64,
    pub prepared_reservations: Option<HashMap<u32, f64>>,
    pub production_kit: Option<HashMap<u32, f64>>,
    pub extra_reserved: Option<HashMap<u32, f64>>,
    pub kept_amounts: Option<HashMap<u32, f64>>,
}

/// State projection required by `sale_candidates`.
#[derive(Debug, Clone)]
pub struct SaleStateInput<'a> {
    pub character_id: i64,
    pub in_siege: bool,
    pub level: u32,
    pub economy_rate: f64,
    pub blood_mark_max_price: f64,
    pub event_cfg: EventStockConfig,
    pub inventory: &'a HashMap<u32, InventoryItemInput>,
    pub personal_shot_id: u32,
    pub shot_craft_product_id: Option<u32>,
    pub shot_craft_unit_price: f64,
    pub clan_market_demand: Option<(u32, f64)>,
    pub clan_material_demand: &'a HashMap<u32, f64>,
    pub clan_reserved: &'a HashMap<u32, f64>,
    pub henna_dye: Option<(u32, f64)>,
    pub craft_hold: &'a [Vec<(u32, f64)>],
    pub arrow_sales: &'a HashMap<u32, f64>,
    pub potion_target: f64,
    pub shot_kept: &'a HashMap<u32, f64>,
    pub production: ProductionStateInput,
    pub reserved_equipment_input: Option<ReservedEquipmentInput<'a>>,
}

/// A candidate entry produced by `sale_candidates`.
#[derive(Debug, Clone, PartialEq)]
pub struct SaleCandidate {
    pub self_id: u32,
    pub name: String,
    pub kind: String,
    pub rank: String,
    pub count: f64,
    pub enchant: f64,
    pub npc_comparable: bool,
    pub price: f64,
    pub base_price: f64,
    pub object_id: Option<i64>,
    pub object_ids: Option<Vec<i64>>,
}

/// Output of `sale_candidates` (supports `presence_only` short-circuit as well as full list).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SaleCandidatesOutcome {
    pub candidates: Vec<SaleCandidate>,
    pub has_any: bool,
}

/// `saleSummary` result.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SaleSummary {
    pub items: Vec<SaleCandidate>,
    pub item_count: f64,
    pub market_value: f64,
}

/// Candidate with `npcPrice` (`npcLiquidationCandidates`, `unusedArrowCandidates`,
/// `skillBookSaleCandidates`).
#[derive(Debug, Clone, PartialEq)]
pub struct LiquidationCandidate {
    pub candidate: SaleCandidate,
    pub npc_price: f64,
}

/// Builds the merged reservation map used by `sale_candidates`.
pub fn merged_sale_reservations(
    catalog: &ItemDispositionCatalog,
    state: &SaleStateInput<'_>,
    options: &SaleOptions,
) -> HashMap<u32, f64> {
    let base_reserved = match (&options.prepared_reservations, &state.reserved_equipment_input) {
        (Some(prep), _) => prep.clone(),
        (None, Some(req)) => reserved_equipment_amounts(catalog, req),
        (None, None) => HashMap::new(),
    };
    let mut reserved = sale_reservations(
        catalog,
        &base_reserved,
        &state.production,
        options.now_ms,
        options.production_kit.as_ref(),
    );

    let clan_of = |id: u32| -> f64 {
        js_nonneg_finite(state.clan_reserved.get(&id).copied().unwrap_or(0.0))
    };

    if let Some((dye_id, dye_amt)) = state.henna_dye {
        let val = js_nonneg_finite(dye_amt) + clan_of(dye_id);
        let entry = reserved.entry(dye_id).or_insert(0.0);
        if val > *entry {
            *entry = val;
        }
    }
    if let Some(extra) = &options.extra_reserved {
        for (&id, &amt) in extra {
            let val = js_nonneg(amt) + clan_of(id);
            let entry = reserved.entry(id).or_insert(0.0);
            if val > *entry {
                *entry = val;
            }
        }
    }
    for (id, amt) in hold_amounts(state.inventory, state.craft_hold) {
        let val = amt + clan_of(id);
        let entry = reserved.entry(id).or_insert(0.0);
        if val > *entry {
            *entry = val;
        }
    }
    let kept = match &options.kept_amounts {
        Some(k) => k.clone(),
        None => kept_stock(
            state.inventory,
            state.level,
            state.potion_target,
            state.shot_kept,
        ),
    };
    for (id, amt) in kept {
        let val = js_nonneg(amt) + clan_of(id);
        let entry = reserved.entry(id).or_insert(0.0);
        if val > *entry {
            *entry = val;
        }
    }
    reserved
}

/// `saleCandidates(state, options)` (`walkSale`).
pub fn sale_candidates(
    catalog: &ItemDispositionCatalog,
    state: &SaleStateInput<'_>,
    options: &SaleOptions,
) -> SaleCandidatesOutcome {
    if state.in_siege {
        return SaleCandidatesOutcome::default();
    }
    let limit = if options.unlimited {
        usize::MAX
    } else {
        match options.limit {
            Some(n) if n > 0 => n.clamp(1, 20),
            _ => 8,
        }
    };
    let reserved = merged_sale_reservations(catalog, state, options);
    let blood_mark_max = if state.blood_mark_max_price.is_finite()
        && state.blood_mark_max_price > 0.0
    {
        state.blood_mark_max_price
    } else {
        1.0
    };

    // Walk in BTreeMap key order so deterministic across platforms (matches JS integer key order).
    let sorted_inv: BTreeMap<u32, &InventoryItemInput> =
        state.inventory.iter().map(|(&k, v)| (k, v)).collect();

    let mut all_candidates = Vec::new();
    for item in sorted_inv.values() {
        let self_id = item.self_id;
        if state.personal_shot_id != 0 && self_id == state.personal_shot_id {
            continue;
        }
        let template = catalog.template_for(self_id);
        let npc_only = catalog.is_npc_only_item(
            self_id,
            item.kind.as_deref(),
            item.name.as_deref(),
            item.template_kind.as_deref(),
        );
        let free = sale_free_amount(
            catalog,
            &state.event_cfg,
            item,
            &reserved,
            state.clan_material_demand,
        );
        let sellable_amount = if catalog.is_arrow(self_id, item.kind.as_deref()) {
            free.min(js_nonneg_finite(
                state.arrow_sales.get(&self_id).copied().unwrap_or(0.0),
            ))
        } else {
            free
        };
        if self_id == 0
            || self_id == ADENA_ITEM_ID
            || is_beginner_shot_restricted(self_id)
            || sellable_amount <= 0.0
            || sellable_amount.is_nan()
        {
            continue;
        }
        if catalog.is_quest_item(
            self_id,
            item.kind.as_deref(),
            item.template_kind.as_deref(),
        ) || (!catalog.has_source(self_id)
            && !(template.is_some()
                && catalog.is_skill_book_item(
                    self_id,
                    item.kind.as_deref(),
                    item.name.as_deref(),
                    item.template_kind.as_deref(),
                )))
        {
            continue;
        }
        let kind = catalog
            .kind_for(self_id, item.kind.as_deref())
            .to_string();
        if options.only_npc && !npc_only {
            continue;
        }
        let clan_progression = catalog.is_clan_progression_item(self_id);
        if !npc_only
            && !clan_progression
            && !catalog.is_market_recipe_item(self_id, item.kind.as_deref(), item.name.as_deref())
            && !catalog.is_enchant_scroll(self_id)
            && !catalog.is_grade_crystal(self_id)
            && !SELLABLE_KINDS.iter().any(|p| kind.starts_with(p))
        {
            continue;
        }

        let base = catalog.base_price(self_id);
        let price = if clan_progression {
            let demand_price = match state.clan_market_demand {
                Some((did, max_p)) if did == self_id => js_nonneg_finite(max_p),
                _ => blood_mark_max,
            };
            demand_price.max(1.0)
        } else {
            let p = catalog.price_for(
                state.character_id,
                state.shot_craft_product_id,
                state.shot_craft_unit_price,
                item,
                state.economy_rate,
            );
            if npc_only {
                p.max(npc_buy_price(base))
            } else {
                p
            }
        };
        if price <= 0.0 || price.is_nan() {
            continue;
        }
        if options.presence_only {
            return SaleCandidatesOutcome {
                candidates: Vec::new(),
                has_any: true,
            };
        }

        let name = item
            .name
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| template.map(|t| t.name.as_str()).filter(|s| !s.is_empty()))
            .map(str::to_string)
            .unwrap_or_else(|| format!("Item {self_id}"));
        let rank = if catalog.is_market_recipe_item(
            self_id,
            item.kind.as_deref(),
            item.name.as_deref(),
        ) {
            catalog.recipe_product_rank(self_id)
        } else {
            item.rank
                .as_deref()
                .filter(|s| !s.is_empty())
                .or_else(|| template.map(|t| t.rank.as_str()).filter(|s| !s.is_empty()))
                .unwrap_or("none")
                .to_string()
        };

        let instances = item.instances.as_deref().unwrap_or(&[]);
        if instances.is_empty() {
            let enchant = js_nonneg_finite(item.enchant);
            all_candidates.push(SaleCandidate {
                self_id,
                name,
                kind,
                rank,
                count: sellable_amount,
                enchant,
                npc_comparable: enchant == 0.0,
                price,
                base_price: base,
                object_id: None,
                object_ids: None,
            });
            continue;
        }

        let mut groups: Vec<SaleCandidate> = Vec::new();
        let mut left = sellable_amount;
        for inst in instances {
            if inst.equipped || left <= 0.0 {
                continue;
            }
            let inst_amt = if inst.amount.is_finite() && inst.amount > 0.0 {
                inst.amount
            } else {
                1.0
            };
            let count = left.min(inst_amt);
            let enchant = js_nonneg_finite(inst.enchant);
            if let Some(existing) = groups.iter_mut().find(|g| g.enchant == enchant) {
                existing.count += count;
                if let Some(ids) = existing.object_ids.as_mut() {
                    ids.push(inst.id);
                }
            } else {
                groups.push(SaleCandidate {
                    self_id,
                    name: name.clone(),
                    kind: kind.clone(),
                    rank: rank.clone(),
                    count,
                    enchant,
                    npc_comparable: enchant == 0.0,
                    price,
                    base_price: base,
                    object_id: Some(inst.id),
                    object_ids: Some(vec![inst.id]),
                });
            }
            left -= count;
        }
        if left > 0.0 {
            if let Some(existing) = groups.iter_mut().find(|g| g.enchant == 0.0) {
                existing.count += left;
            } else {
                groups.push(SaleCandidate {
                    self_id,
                    name,
                    kind,
                    rank,
                    count: left,
                    enchant: 0.0,
                    npc_comparable: true,
                    price,
                    base_price: base,
                    object_id: None,
                    object_ids: None,
                });
            }
        }
        all_candidates.extend(groups);
    }

    if options.presence_only {
        return SaleCandidatesOutcome {
            candidates: Vec::new(),
            has_any: false,
        };
    }

    let crafted_shot_id = state.shot_craft_product_id.unwrap_or(0);
    all_candidates.sort_by(|a, b| {
        let a_crafted = u8::from(crafted_shot_id != 0 && a.self_id == crafted_shot_id);
        let b_crafted = u8::from(crafted_shot_id != 0 && b.self_id == crafted_shot_id);
        b_crafted
            .cmp(&a_crafted)
            .then_with(|| b.price.total_cmp(&a.price))
            .then_with(|| a.self_id.cmp(&b.self_id))
    });
    all_candidates.truncate(limit);
    let has_any = !all_candidates.is_empty();
    SaleCandidatesOutcome {
        candidates: all_candidates,
        has_any,
    }
}

/// `saleSummary` over pre-built candidates.
pub fn sale_summary(items: Vec<SaleCandidate>) -> SaleSummary {
    let item_count = items.iter().map(|i| js_nonneg_finite(i.count)).sum();
    let market_value = items
        .iter()
        .map(|i| js_nonneg_finite(i.count) * js_nonneg_finite(i.price))
        .sum();
    SaleSummary {
        items,
        item_count,
        market_value,
    }
}

/// `npcLiquidationCandidates`: filters unlimited `sale_candidates` to NPC-only items,
/// below-C gear, or items with `base_price <= max_unit_price`, excluding clan progression
/// items and grade crystals.
pub fn npc_liquidation_candidates(
    catalog: &ItemDispositionCatalog,
    unlimited_candidates: &[SaleCandidate],
    max_unit_price: Option<f64>,
) -> Vec<LiquidationCandidate> {
    let raw = max_unit_price.unwrap_or(NPC_LIQUIDATION_MAX_UNIT_PRICE);
    let max_price = if raw.is_finite() && raw > 0.0 {
        raw.max(1.0)
    } else {
        NPC_LIQUIDATION_MAX_UNIT_PRICE
    };
    unlimited_candidates
        .iter()
        .filter(|item| {
            if catalog.is_clan_progression_item(item.self_id)
                || catalog.is_grade_crystal(item.self_id)
            {
                return false;
            }
            let gear = item.kind.starts_with("Weapon.") || item.kind.starts_with("Armor.");
            let is_low_grade_gear = gear && grade_index(Some(&item.rank)) < 2;
            catalog.is_npc_only_item(
                item.self_id,
                Some(&item.kind),
                Some(&item.name),
                None,
            ) || is_low_grade_gear
                || item.base_price <= max_price
        })
        .map(|item| LiquidationCandidate {
            npc_price: npc_buy_price(item.base_price),
            candidate: item.clone(),
        })
        .collect()
}

/// `unusedArrowCandidates`: filters `sale_candidates(..., { unlimited: true, keptAmounts: {} })`
/// to arrows when `has_unused_arrows` is true.
pub fn unused_arrow_candidates(
    catalog: &ItemDispositionCatalog,
    unlimited_empty_kept_candidates: &[SaleCandidate],
    has_unused_arrows: bool,
) -> Vec<LiquidationCandidate> {
    if !has_unused_arrows {
        return Vec::new();
    }
    unlimited_empty_kept_candidates
        .iter()
        .filter(|item| catalog.is_arrow(item.self_id, Some(&item.kind)))
        .map(|item| LiquidationCandidate {
            npc_price: npc_buy_price(item.base_price),
            candidate: item.clone(),
        })
        .collect()
}

/// `skillBookSaleCandidates`: filters `sale_candidates(..., { unlimited: true, onlyNpc: true })`
/// to skill books when any inventory row with `amount > 0` is a skill book.
pub fn skill_book_sale_candidates(
    catalog: &ItemDispositionCatalog,
    inventory: &HashMap<u32, InventoryItemInput>,
    unlimited_only_npc_candidates: &[SaleCandidate],
) -> Vec<LiquidationCandidate> {
    let any_book = inventory.values().any(|item| {
        js_nonneg_finite(item.amount) > 0.0
            && catalog.is_skill_book_item(
                item.self_id,
                item.kind.as_deref(),
                item.name.as_deref(),
                item.template_kind.as_deref(),
            )
    });
    if !any_book {
        return Vec::new();
    }
    unlimited_only_npc_candidates
        .iter()
        .filter(|item| {
            catalog.is_skill_book_item(item.self_id, Some(&item.kind), Some(&item.name), None)
        })
        .map(|item| LiquidationCandidate {
            npc_price: npc_buy_price(item.base_price),
            candidate: item.clone(),
        })
        .collect()
}

/// Active personal craft warehouse deposit context (`CraftWarehousePolicy.planFor`).
#[derive(Debug, Clone, Default)]
pub struct ActiveWarehousePlan {
    pub target_self_id: u32,
    pub paused: bool,
    pub stage_ready: bool,
    pub key_input_ids: HashSet<u32>,
    pub equipment_plan: EquipmentPlanInput,
    pub equipment_target_eligible: bool,
    pub clan_craft_override: Option<HashMap<u32, f64>>,
}

/// Deposit tag on an adventurer's craft warehouse candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CraftDepositKind {
    Active,
    Retained,
}

/// Output row of `warehouse_candidates`.
#[derive(Debug, Clone, PartialEq)]
pub struct WarehouseCandidate {
    pub self_id: u32,
    pub amount: f64,
    pub craft_deposit_target: Option<u32>,
    pub craft_deposit_kind: Option<CraftDepositKind>,
}

/// Full input bundle for `warehouse_candidates`.
#[derive(Debug, Clone)]
pub struct WarehouseCandidatesInput<'a> {
    pub adventurer: bool,
    pub warehouse_ready: bool,
    pub event_cfg: EventStockConfig,
    pub inventory: &'a HashMap<u32, InventoryItemInput>,
    pub stored_warehouse: &'a HashMap<u32, StoredWarehouseRow>,
    pub active_plan: Option<&'a ActiveWarehousePlan>,
    pub primary_plan: Option<&'a EquipmentPlanInput>,
    pub primary_target_eligible: bool,
    pub primary_clan_craft_override: Option<&'a HashMap<u32, f64>>,
    pub retained_chain: &'a [RetainedChainEntry],
    pub production: ProductionStateInput,
    pub now_ms: f64,
    pub clan_reserved: &'a HashMap<u32, f64>,
    pub clan_material_demand: &'a HashMap<u32, f64>,
    pub gnome_stocks: &'a HashMap<u32, GnomeStockRow>,
    pub reserved_equipment_input: Option<ReservedEquipmentInput<'a>>,
}

/// `warehouseCandidates(state)`.
pub fn warehouse_candidates(
    catalog: &ItemDispositionCatalog,
    input: &WarehouseCandidatesInput<'_>,
) -> Vec<WarehouseCandidate> {
    if input.adventurer {
        let owner_cancelled = input
            .primary_plan
            .is_some_and(|p| p.reason == "cancelled");
        let retained = retained_equipment_amounts(
            catalog,
            owner_cancelled,
            input.retained_chain,
            input.inventory,
        );
        if input.active_plan.is_none() && retained.is_empty() {
            return Vec::new();
        }
        if !input.warehouse_ready {
            return Vec::new();
        }

        let primary = match input.primary_plan {
            Some(p) => equipment_material_amounts(
                catalog,
                input.inventory,
                p,
                input.primary_target_eligible,
                true,
                input.primary_clan_craft_override,
            ),
            None => HashMap::new(),
        };
        let production = production_input_amounts(catalog, &input.production, input.now_ms);
        let mut rows: Vec<WarehouseCandidate> = Vec::new();

        if let Some(active) = input.active_plan {
            if !active.stage_ready {
                // CraftWarehousePolicy.available(state, stored_rows)
                let stored_amounts: HashMap<u32, StoredWarehouseRow> = input
                    .stored_warehouse
                    .iter()
                    .map(|(&id, &r)| {
                        (
                            id,
                            StoredWarehouseRow {
                                amount: (js_nonneg_finite(r.amount)
                                    - js_nonneg_finite(r.reserved_amount))
                                .max(0.0),
                                reserved_amount: 0.0,
                            },
                        )
                    })
                    .collect();
                let parked = stored_equipment_amounts(
                    catalog,
                    input.inventory,
                    &stored_amounts,
                    input.primary_plan,
                    input.primary_target_eligible,
                    input.primary_clan_craft_override,
                    input.retained_chain,
                )
                .retained;

                let mut all_ids: HashSet<u32> = input.inventory.keys().copied().collect();
                all_ids.extend(stored_amounts.keys().copied());

                let mut bag_free: HashMap<u32, f64> = HashMap::new();
                let mut wh_free: HashMap<u32, f64> = HashMap::new();
                let mut combined_inv: HashMap<u32, InventoryItemInput> = HashMap::new();

                for id in all_ids {
                    let item = input.inventory.get(&id).cloned().unwrap_or(InventoryItemInput {
                        self_id: id,
                        ..InventoryItemInput::default()
                    });
                    let ret_id = retained.get(&id).copied().unwrap_or(0.0);
                    let parked_id = parked.get(&id).copied().unwrap_or(0.0);
                    let held = (ret_id - parked_id).max(0.0)
                        + production.get(&id).copied().unwrap_or(0.0)
                        + js_nonneg_finite(input.clan_reserved.get(&id).copied().unwrap_or(0.0));
                    let physical = js_nonneg_finite(item.amount);
                    let clan_dem = js_nonneg_finite(
                        input.clan_material_demand.get(&id).copied().unwrap_or(0.0),
                    );
                    let free = wealth_free_units(
                        &item,
                        held,
                        clan_dem,
                        item.equipped_count.unwrap_or(0.0),
                        item.starter_mob_loot_amount,
                    );
                    let priority = held
                        .max(js_nonneg_finite(item.protected_amount))
                        .max(js_nonneg_finite(item.reserved_amount))
                        .max(js_nonneg_finite(item.starter_mob_loot_amount))
                        .max(clan_dem);
                    let blocked = item.protected
                        || item.accepted_customer
                        || item.assigned_clan
                        || item.available == Some(false);
                    let stored_avail = stored_amounts
                        .get(&id)
                        .map(|r| r.amount)
                        .unwrap_or(0.0);
                    let bank = if blocked {
                        0.0
                    } else {
                        (stored_avail - parked_id - (priority - physical).max(0.0)).max(0.0)
                    };
                    bag_free.insert(id, free);
                    wh_free.insert(id, bank);
                    combined_inv.insert(
                        id,
                        InventoryItemInput {
                            self_id: id,
                            amount: free + bank,
                            equipped: false,
                            equipped_count: Some(0.0),
                            protected: false,
                            ..item
                        },
                    );
                }

                let demand = equipment_material_amounts(
                    catalog,
                    &combined_inv,
                    &active.equipment_plan,
                    active.equipment_target_eligible,
                    true,
                    active.clan_craft_override.as_ref(),
                );
                let mut sorted_demand: Vec<(u32, f64)> = demand.into_iter().collect();
                sorted_demand.sort_by_key(|(id, _)| *id);

                for (id, needed) in sorted_demand {
                    let Some(item) = input.inventory.get(&id) else {
                        continue;
                    };
                    if item.equipped
                        || active.key_input_ids.contains(&id)
                        || catalog.holds_event_stock(&input.event_cfg, id)
                        || !(catalog.is_warehouse_candidate(
                            id,
                            item.amount,
                            item.equipped,
                            item.kind.as_deref(),
                            item.name.as_deref(),
                            item.template_kind.as_deref(),
                        ) || catalog.is_grade_crystal(id))
                    {
                        continue;
                    }
                    let free = bag_free.get(&id).copied().unwrap_or(0.0);
                    let bank = wh_free.get(&id).copied().unwrap_or(0.0);
                    let amount = free.min((needed - bank).max(0.0));
                    if amount > 0.0 {
                        rows.push(WarehouseCandidate {
                            self_id: id,
                            amount,
                            craft_deposit_target: Some(active.target_self_id),
                            craft_deposit_kind: Some(CraftDepositKind::Active),
                        });
                    }
                }
            }
        }

        let retained_target = input
            .retained_chain
            .first()
            .map(|(p, _, _)| p.target_self_id)
            .unwrap_or(0);
        let mut sorted_retained: Vec<(u32, f64)> = retained.into_iter().collect();
        sorted_retained.sort_by_key(|(id, _)| *id);
        for (id, held) in sorted_retained {
            let Some(item) = input.inventory.get(&id) else {
                continue;
            };
            if item.equipped
                || catalog.holds_event_stock(&input.event_cfg, id)
                || !(catalog.is_warehouse_candidate(
                    id,
                    item.amount,
                    item.equipped,
                    item.kind.as_deref(),
                    item.name.as_deref(),
                    item.template_kind.as_deref(),
                ) || catalog.is_grade_crystal(id))
            {
                continue;
            }
            let other = primary.get(&id).copied().unwrap_or(0.0)
                + production.get(&id).copied().unwrap_or(0.0)
                + js_nonneg_finite(input.clan_reserved.get(&id).copied().unwrap_or(0.0));
            let clan_dem =
                js_nonneg_finite(input.clan_material_demand.get(&id).copied().unwrap_or(0.0));
            let free = wealth_free_units(
                item,
                other,
                clan_dem,
                item.equipped_count.unwrap_or(0.0),
                item.starter_mob_loot_amount,
            );
            let stored_amt = input
                .stored_warehouse
                .get(&id)
                .map(|r| js_nonneg_finite(r.amount))
                .unwrap_or(0.0);
            let amount = free.min((held - stored_amt).max(0.0));
            if amount > 0.0 && !rows.iter().any(|r| r.self_id == id) {
                rows.push(WarehouseCandidate {
                    self_id: id,
                    amount,
                    craft_deposit_target: Some(retained_target),
                    craft_deposit_kind: Some(CraftDepositKind::Retained),
                });
            }
        }
        return rows;
    }

    // Non-adventurer (service crafter / station trader).
    let reserved_eq = match &input.reserved_equipment_input {
        Some(req) => reserved_equipment_amounts(catalog, req),
        None => HashMap::new(),
    };
    let reserved = sale_reservations(catalog, &reserved_eq, &input.production, input.now_ms, None);
    let sorted_inv: BTreeMap<u32, &InventoryItemInput> =
        input.inventory.iter().map(|(&k, v)| (k, v)).collect();

    let mut rows = Vec::new();
    for item in sorted_inv.values() {
        if catalog.holds_event_stock(&input.event_cfg, item.self_id) {
            continue;
        }
        let equipped = item.effective_equipped_count();
        let item_amt = js_nonneg_finite(item.amount);
        let keep = if gnome_stock(input.gnome_stocks.get(&item.self_id)).is_some() {
            item_amt
        } else {
            equipped.max(reserved.get(&item.self_id).copied().unwrap_or(0.0))
        };
        let amount = (item_amt - keep).max(0.0);
        if amount > 0.0
            && catalog.is_warehouse_candidate(
                item.self_id,
                amount,
                false,
                item.kind.as_deref(),
                item.name.as_deref(),
                item.template_kind.as_deref(),
            )
        {
            rows.push(WarehouseCandidate {
                self_id: item.self_id,
                amount,
                craft_deposit_target: None,
                craft_deposit_kind: None,
            });
        }
    }
    rows
}

// ============================================================================
// Catalog Bag / Slot / Cleanup / Clearing Methods
// ============================================================================

impl ItemDispositionCatalog {
    /// `freedSlots(state, selfId, count)`.
    pub fn freed_slots(
        &self,
        row: Option<&InventoryItemInput>,
        self_id: u32,
        count: f64,
    ) -> f64 {
        let stackable = row
            .and_then(|r| r.stackable)
            .or_else(|| self.template_for(self_id).and_then(|t| t.stackable));
        if row.is_some_and(|r| r.instances.is_some()) || stackable == Some(false) {
            count
        } else {
            let row_amt = row.map(|r| js_nonneg_finite(r.amount)).unwrap_or(0.0);
            if count >= row_amt {
                1.0
            } else {
                0.0
            }
        }
    }

    /// `saleSlots(state, candidates)`.
    pub fn sale_slots(
        &self,
        inventory: &HashMap<u32, InventoryItemInput>,
        tried_items: &HashSet<u32>,
        candidates: &[SaleCandidate],
    ) -> SaleSlotsResult {
        let mut sold: BTreeMap<u32, f64> = BTreeMap::new();
        for item in candidates {
            if !tried_items.contains(&item.self_id) {
                *sold.entry(item.self_id).or_insert(0.0) += js_nonneg_finite(item.count);
            }
        }
        let mut slots = 0.0;
        let mut load = 0.0;
        for (self_id, count) in sold {
            slots += self.freed_slots(inventory.get(&self_id), self_id, count);
            let mass = self
                .template_for(self_id)
                .map(|t| js_nonneg_finite(t.mass))
                .unwrap_or(0.0);
            load += count * mass;
        }
        SaleSlotsResult { slots, load }
    }

    /// `liquidationSlotCount` specialized to `isNpcOnlyItem` (`npcOnlySlotCount`).
    pub fn npc_only_slot_count(
        &self,
        inventory: &HashMap<u32, InventoryItemInput>,
        candidates: &[SaleCandidate],
    ) -> f64 {
        let mut total = 0.0;
        for item in candidates {
            if !self.is_npc_only_item(item.self_id, Some(&item.kind), Some(&item.name), None) {
                continue;
            }
            let source = inventory.get(&item.self_id);
            if source.is_some_and(|s| s.stackable == Some(false) || s.instances.is_some()) {
                total += js_nonneg_finite(item.count);
            } else {
                total += 1.0;
            }
        }
        total
    }

    /// `clearingRows(state)` mirroring `RoundLoot.removeFrom` slot deltas.
    pub fn clearing_rows(
        &self,
        inventory: &HashMap<u32, InventoryItemInput>,
        unlimited_candidates: &[SaleCandidate],
    ) -> Vec<ClearingRow> {
        let mut rows = Vec::new();
        for item in unlimited_candidates {
            let Some(source) = inventory.get(&item.self_id) else {
                continue;
            };
            let before = inventory_slot_count(std::iter::once(source), None);
            let mut after_row = source.clone();
            let mut count = js_nonneg_finite(item.count);
            if let Some(instances) = &source.instances {
                if !instances.is_empty() {
                    let named: Option<HashSet<i64>> = item
                        .object_ids
                        .as_ref()
                        .filter(|ids| !ids.is_empty())
                        .map(|ids| ids.iter().copied().collect());
                    let mut kept_instances = Vec::with_capacity(instances.len());
                    for inst in instances {
                        let enchant_matches =
                            js_nonneg_finite(inst.enchant) == js_nonneg_finite(item.enchant);
                        let named_matches =
                            named.as_ref().is_none_or(|set| set.contains(&inst.id));
                        if count <= 0.0 || inst.equipped || !enchant_matches || !named_matches {
                            kept_instances.push(inst.clone());
                        } else {
                            count -= 1.0;
                        }
                    }
                    let removed = (instances.len() - kept_instances.len()) as f64;
                    after_row.amount = js_nonneg_finite(source.amount) - removed;
                    after_row.instances = Some(kept_instances);
                } else {
                    let eq = source.effective_equipped_count();
                    let removable = count.min((js_nonneg_finite(source.amount) - eq).max(0.0));
                    after_row.amount = js_nonneg_finite(source.amount) - removable;
                }
            } else {
                let eq = source.effective_equipped_count();
                let removable = count.min((js_nonneg_finite(source.amount) - eq).max(0.0));
                after_row.amount = js_nonneg_finite(source.amount) - removable;
            }
            let after = inventory_slot_count(std::iter::once(&after_row), None);
            let slots = before - after;
            if slots > 0.0 {
                rows.push(ClearingRow {
                    self_id: item.self_id,
                    enchant: item.enchant,
                    count: item.count,
                    object_ids: item.object_ids.clone(),
                    slots,
                    value: item.price * item.count,
                });
            }
        }
        rows
    }

    /// `cleanupCounted(state)`: pure template-only bag threshold check (no reservations, no board).
    pub fn cleanup_counted<'a>(
        &self,
        inventory: impl IntoIterator<Item = &'a InventoryItemInput>,
        in_party: bool,
    ) -> bool {
        let mut slots = 0.0;
        let mut npc_only = 0.0;
        let mut surplus = 0.0;
        for item in inventory {
            let amount = js_nonneg_finite(item.amount);
            if amount <= 0.0 {
                continue;
            }
            let held = if let Some(instances) = &item.instances {
                instances.len() as f64
            } else if item.stackable == Some(false) {
                amount
            } else {
                1.0
            };
            slots += held;
            let loose = held - held.min(item.effective_equipped_count());
            if loose <= 0.0
                || loose.is_nan()
                || self.is_quest_item(
                    item.self_id,
                    item.kind.as_deref(),
                    item.template_kind.as_deref(),
                )
            {
                continue;
            }
            if self.is_npc_only_item(
                item.self_id,
                item.kind.as_deref(),
                item.name.as_deref(),
                item.template_kind.as_deref(),
            ) {
                npc_only += loose;
            }
            let tmpl_rank = self.template_for(item.self_id).map(|t| t.rank.as_str());
            if low_grade_gear(
                self.kind_for(item.self_id, item.kind.as_deref()),
                tmpl_rank,
                self.base_price(item.self_id),
            ) {
                surplus += loose;
            }
        }
        let over = cleanup_thresholds(slots, npc_only, surplus);
        (!in_party && slots >= SOLO_BAG_SLOTS) || over.npc_only || over.surplus
    }

    /// `inventoryCleanupNeed(state)`.
    #[allow(clippy::too_many_arguments)]
    pub fn inventory_cleanup_need(
        &self,
        inventory: &HashMap<u32, InventoryItemInput>,
        unlimited_candidates: &[SaleCandidate],
        limit: f64,
        in_party: bool,
        retry_holds: bool,
        seen_items: Option<&HashSet<u32>>,
    ) -> Option<InventoryCleanupNeed> {
        let slots = inventory_slot_count(inventory.values(), None);
        let npc_only_slots = self.npc_only_slot_count(inventory, unlimited_candidates);
        let surplus_gear_slots = if slots >= NPC_SURPLUS_GEAR_MIN_SLOTS {
            unlimited_candidates.iter().fold(0.0, |total, item| {
                if item.npc_comparable
                    && low_grade_gear(&item.kind, Some(&item.rank), item.base_price)
                {
                    total + js_nonneg_finite(item.count)
                } else {
                    total
                }
            })
        } else {
            0.0
        };
        let fresh_slots = match seen_items {
            Some(tried) if !in_party && !retry_holds && !unlimited_candidates.is_empty() => {
                inventory_slot_count(inventory.values(), Some(tried))
            }
            _ => slots,
        };
        CleanupCounts {
            slots,
            limit,
            fresh_slots,
            npc_only_slots,
            surplus_gear_slots,
            has_candidates: !unlimited_candidates.is_empty(),
        }
        .need(in_party, retry_holds)
    }
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    #[test]
    fn spare_gear_scales_seller_prices_but_never_the_town_limit() {
        // Seller 17, item 45 yields a deterministic ratio in both adapters.
        let price = |rate, limit| super::nominal_sale_price(17, 45, 10_000., rate, limit);
        let single = price(1., f64::INFINITY);
        assert!((7000.0..=9000.0).contains(&single));
        assert_eq!(price(50., f64::INFINITY), single * 50.);
        assert_eq!(price(50., 10_000.), single);
        assert_eq!(price(0.5, 10_000.), single * 0.5);
    }

    use super::*;
    use std::sync::OnceLock;

    fn empty_inv() -> &'static HashMap<u32, InventoryItemInput> {
        static MAP: OnceLock<HashMap<u32, InventoryItemInput>> = OnceLock::new();
        MAP.get_or_init(HashMap::new)
    }

    fn empty_f64_map() -> &'static HashMap<u32, f64> {
        static MAP: OnceLock<HashMap<u32, f64>> = OnceLock::new();
        MAP.get_or_init(HashMap::new)
    }

    fn empty_wh_map() -> &'static HashMap<u32, StoredWarehouseRow> {
        static MAP: OnceLock<HashMap<u32, StoredWarehouseRow>> = OnceLock::new();
        MAP.get_or_init(HashMap::new)
    }

    impl<'a> Default for ReservedEquipmentInput<'a> {
        fn default() -> Self {
            Self {
                inventory: empty_inv(),
                primary_plan: None,
                primary_target_eligible: false,
                primary_clan_craft_override: None,
                retained_chain: &[],
                stored_warehouse: empty_wh_map(),
                stock_included: false,
                upgrade_entries: &[],
                henna_dye: None,
                prepared_amounts: empty_f64_map(),
                required_book_ids: &[],
                clan_reserved: empty_f64_map(),
                include_craft: false,
                include_clan: false,
            }
        }
    }

    impl<'a> Default for SaleStateInput<'a> {
        fn default() -> Self {
            Self {
                character_id: 0,
                in_siege: false,
                level: 0,
                economy_rate: 0.0,
                blood_mark_max_price: 0.0,
                event_cfg: EventStockConfig::default(),
                inventory: empty_inv(),
                personal_shot_id: 0,
                shot_craft_product_id: None,
                shot_craft_unit_price: 0.0,
                clan_market_demand: None,
                clan_material_demand: empty_f64_map(),
                clan_reserved: empty_f64_map(),
                henna_dye: None,
                craft_hold: &[],
                arrow_sales: empty_f64_map(),
                potion_target: 0.0,
                shot_kept: empty_f64_map(),
                production: ProductionStateInput::default(),
                reserved_equipment_input: None,
            }
        }
    }

    fn sample_catalog() -> ItemDispositionCatalog {
        let items = vec![
            // Adena
            CatalogItemTemplate {
                self_id: 57,
                name: "Adena".into(),
                kind: "Other".into(),
                class2: None,
                price: 1.0,
                mass: 0.0,
                stackable: Some(true),
                rank: "".into(),
                slot: 0,
                cristals: 0.0,
            },
            // Quest item
            CatalogItemTemplate {
                self_id: 7000,
                name: "Quest Badge".into(),
                kind: "Other.Quest".into(),
                class2: Some(3),
                price: 500.0,
                mass: 10.0,
                stackable: Some(true),
                rank: "".into(),
                slot: 0,
                cristals: 0.0,
            },
            // Starter weapon (NG Sword)
            CatalogItemTemplate {
                self_id: 2369,
                name: "Squire's Sword".into(),
                kind: "Weapon.Sword".into(),
                class2: None,
                price: 100.0,
                mass: 1600.0,
                stackable: Some(false),
                rank: "none".into(),
                slot: 7,
                cristals: 0.0,
            },
            // C-grade weapon with crystals
            CatalogItemTemplate {
                self_id: 2500,
                name: "Samurai Longsword".into(),
                kind: "Weapon.Sword".into(),
                class2: None,
                price: 3_000_000.0,
                mass: 1380.0,
                stackable: Some(false),
                rank: "c".into(),
                slot: 7,
                cristals: 1000.0,
            },
            // D-grade armor (low grade gear <= 50000)
            CatalogItemTemplate {
                self_id: 350,
                name: "Mithril Tunic".into(),
                kind: "Armor.Chain".into(),
                class2: None,
                price: 40_000.0,
                mass: 2000.0,
                stackable: Some(false),
                rank: "d".into(),
                slot: 10,
                cristals: 50.0,
            },
            // Crystal C (1459)
            CatalogItemTemplate {
                self_id: 1459,
                name: "Crystal: C-Grade".into(),
                kind: "Other.Material".into(),
                class2: None,
                price: 3000.0,
                mass: 10.0,
                stackable: Some(true),
                rank: "c".into(),
                slot: 0,
                cristals: 0.0,
            },
            // Crystal D (1458)
            CatalogItemTemplate {
                self_id: 1458,
                name: "Crystal: D-Grade".into(),
                kind: "Other.Material".into(),
                class2: None,
                price: 600.0,
                mass: 10.0,
                stackable: Some(true),
                rank: "d".into(),
                slot: 0,
                cristals: 0.0,
            },
            // Material (Animal Bone)
            CatalogItemTemplate {
                self_id: 1872,
                name: "Animal Bone".into(),
                kind: "Other.Material".into(),
                class2: None,
                price: 150.0,
                mass: 2.0,
                stackable: Some(true),
                rank: "".into(),
                slot: 0,
                cristals: 0.0,
            },
            // Recipe material (Varnish, used in recipe below)
            CatalogItemTemplate {
                self_id: 1865,
                name: "Varnish".into(),
                kind: "Other.None".into(),
                class2: None,
                price: 200.0,
                mass: 2.0,
                stackable: Some(true),
                rank: "".into(),
                slot: 0,
                cristals: 0.0,
            },
            // Spare consumable (Scroll of Resurrection)
            CatalogItemTemplate {
                self_id: 737,
                name: "Scroll of Resurrection".into(),
                kind: "Other.Scroll".into(),
                class2: None,
                price: 2000.0,
                mass: 120.0,
                stackable: Some(true),
                rank: "".into(),
                slot: 0,
                cristals: 0.0,
            },
            // Scroll of Escape (736)
            CatalogItemTemplate {
                self_id: 736,
                name: "Scroll of Escape".into(),
                kind: "Other.Scroll".into(),
                class2: None,
                price: 400.0,
                mass: 120.0,
                stackable: Some(true),
                rank: "".into(),
                slot: 0,
                cristals: 0.0,
            },
            // Healing Potion (1061)
            CatalogItemTemplate {
                self_id: 1061,
                name: "Healing Potion".into(),
                kind: "Other.Potion".into(),
                class2: None,
                price: 330.0,
                mass: 180.0,
                stackable: Some(true),
                rank: "".into(),
                slot: 0,
                cristals: 0.0,
            },
            // Wooden Arrow (17)
            CatalogItemTemplate {
                self_id: 17,
                name: "Wooden Arrow".into(),
                kind: "Other.Arrow".into(),
                class2: None,
                price: 2.0,
                mass: 6.0,
                stackable: Some(true),
                rank: "".into(),
                slot: 0,
                cristals: 0.0,
            },
            // Dwarven recipe scroll
            CatalogItemTemplate {
                self_id: 3001,
                name: "Recipe: Samurai Longsword".into(),
                kind: "Other.Recipe".into(),
                class2: None,
                price: 10000.0,
                mass: 30.0,
                stackable: Some(true),
                rank: "".into(),
                slot: 0,
                cristals: 0.0,
            },
            // Common recipe scroll
            CatalogItemTemplate {
                self_id: 3002,
                name: "Recipe: Healing Potion".into(),
                kind: "Other.Recipe".into(),
                class2: None,
                price: 500.0,
                mass: 30.0,
                stackable: Some(true),
                rank: "".into(),
                slot: 0,
                cristals: 0.0,
            },
            // Enchant Scroll C weapon (951)
            CatalogItemTemplate {
                self_id: 951,
                name: "Scroll: Enchant Weapon (C)".into(),
                kind: "Other.Scroll".into(),
                class2: None,
                price: 110_000.0,
                mass: 120.0,
                stackable: Some(false),
                rank: "".into(),
                slot: 0,
                cristals: 0.0,
            },
            // Skill book with generic kind (Amulet: Chant of Fury)
            CatalogItemTemplate {
                self_id: 1525,
                name: "Amulet: Chant of Fury".into(),
                kind: "Other.None".into(),
                class2: None,
                price: 5000.0,
                mass: 120.0,
                stackable: Some(true),
                rank: "".into(),
                slot: 0,
                cristals: 0.0,
            },
            // Graded Soulshot C (1464)
            CatalogItemTemplate {
                self_id: 1464,
                name: "Soulshot: C-grade".into(),
                kind: "Other.Shot".into(),
                class2: None,
                price: 15.0,
                mass: 4.0,
                stackable: Some(true),
                rank: "".into(),
                slot: 0,
                cristals: 0.0,
            },
            // Blood Mark (1419)
            CatalogItemTemplate {
                self_id: 1419,
                name: "Blood Mark".into(),
                kind: "Other.None".into(),
                class2: None,
                price: 0.0,
                mass: 0.0,
                stackable: Some(true),
                rank: "".into(),
                slot: 0,
                cristals: 0.0,
            },
        ];

        let recipes = vec![
            RecipeEntry {
                recipe_id: 501,
                recipe_item_id: 3001,
                product_id: 2500,
                product_count: 1.0,
                recipe_type: RecipeType::Dwarven,
                materials: vec![
                    RecipeMaterial {
                        self_id: 1865,
                        amount: 5.0,
                    },
                    RecipeMaterial {
                        self_id: 1872,
                        amount: 10.0,
                    },
                ],
            },
            RecipeEntry {
                recipe_id: 502,
                recipe_item_id: 3002,
                product_id: 1061,
                product_count: 1.0,
                recipe_type: RecipeType::Common,
                materials: vec![RecipeMaterial {
                    self_id: 1865,
                    amount: 1.0,
                }],
            },
            RecipeEntry {
                recipe_id: 503,
                recipe_item_id: 3003,
                product_id: 1464,
                product_count: 476.0,
                recipe_type: RecipeType::Dwarven,
                materials: vec![
                    RecipeMaterial {
                        self_id: 1459,
                        amount: 1.0,
                    },
                    RecipeMaterial {
                        self_id: 1785,
                        amount: 15.0,
                    },
                ],
            },
        ];

        let mut catalog = ItemDispositionCatalog::new(items, recipes, [2369], [9999]);
        catalog.set_acquisition_sources(
            [
                2369, 2500, 350, 1459, 1458, 1872, 1865, 737, 736, 1061, 17, 3001, 3002, 951,
                1464, 1419,
            ],
            [501],
        );
        catalog.set_unseal_pairs([(554, 2439)]);
        catalog
    }

    #[test]
    fn static_predicates_and_classifications() {
        let cat = sample_catalog();

        assert!(cat.is_quest_item(7000, None, None));
        assert!(cat.is_quest_item(99999, Some("Other.Quest"), None));
        assert!(cat.is_quest_item(99999, None, Some("Other.Quest")));
        assert!(!cat.is_quest_item(2500, None, None));

        assert!(cat.is_starter_equipment(2369, None));
        assert!(!cat.is_starter_equipment(2500, None));
        assert!(cat.is_npc_only_item(2369, None, None, None));

        assert!(cat.is_grade_crystal(1459));
        assert!(!cat.is_grade_crystal(1872));
        assert!(cat.is_material_item(1872, None));
        assert!(cat.is_enchant_scroll(951));
        assert!(!cat.is_spare_consumable(951, None)); // enchant scroll excluded
        assert!(!cat.is_spare_consumable(1865, None)); // recipe material excluded
        assert!(!cat.is_spare_consumable(57, None)); // adena excluded
        assert!(!cat.is_spare_consumable(1419, None)); // clan progression excluded
        assert!(cat.is_consumable_item(737, None));
        assert!(cat.is_spare_consumable(737, None));
        assert!(cat.is_npc_only_item(737, None, None, None));

        // Skill book detection: generic kind + "amulet" word boundary, quest excluded
        assert!(cat.is_skill_book_item(1525, None, None, None));
        assert!(!cat.is_skill_book_item(
            1525,
            None,
            Some("Amulet: Chant"),
            Some("Other.Quest")
        ));
        assert!(cat.is_skill_book_item(9999, None, None, None));
        assert!(!cat.is_skill_book_item(8888, None, Some("Amulets Box"), None));

        // Recipe classification
        assert!(cat.is_recipe_item(3001, None, None));
        assert!(cat.is_market_recipe_item(3001, None, None));
        assert!(!cat.is_npc_only_item(3001, None, None, None));
        assert!(!cat.is_market_recipe_item(3002, None, None));
        assert!(cat.is_npc_only_item(3002, None, None, None));
        assert_eq!(cat.recipe_product_rank(3001), "c");
        assert!(!cat.is_below_c_grade(3001));
        assert!(cat.is_below_c_grade(3002));

        // Keep item & warehouse candidate
        let bot_ev = EventStockConfig {
            is_bot_account: true,
            christmas_event_enabled: true,
            seven_signs_bot_participation: true,
        };
        assert!(cat.is_keep_item(57, None, None, None, &bot_ev));
        assert!(cat.is_keep_item(5789, None, None, None, &bot_ev));
        assert!(cat.is_keep_item(6360, None, None, None, &bot_ev));
        assert!(cat.is_keep_item(5556, None, None, None, &bot_ev));
        assert!(!cat.is_keep_item(2500, None, None, None, &bot_ev));
        assert!(cat.is_warehouse_candidate(2500, 1.0, false, None, None, None));
        assert!(cat.is_warehouse_candidate(951, 1.0, false, None, None, None));
        assert!(cat.is_warehouse_candidate(1419, 1.0, false, None, None, None));
        assert!(!cat.is_warehouse_candidate(17, 100.0, false, None, None, None));
    }

    #[test]
    fn gnome_stock_floor_and_ask_clamping() {
        let cat = sample_catalog();
        // Samurai Longsword (2500): base=3,000,000 -> buyback=1,500,000 -> +1 = 1,500,001
        // cristals=1000 C-grade (1459 price=3000 -> buyback=1500) -> grossCrystalValue=1,500,000 -> +1 = 1,500,001
        let row = GnomeStockRow {
            cost: 1_200_000.0,
            ceiling: Some(2_000_000.0),
        };
        assert_eq!(cat.gnome_floor(Some(&row), 2500), 1_500_001.0);
        assert_eq!(cat.gnome_ask(Some(&row), 2500, 1_000_000.0), 1_500_001.0);
        assert_eq!(cat.gnome_ask(Some(&row), 2500, 1_750_000.0), 1_750_000.0);
        assert_eq!(cat.gnome_ask(Some(&row), 2500, 3_000_000.0), 2_000_000.0);
        assert_eq!(cat.gnome_ask(Some(&row), 2500, f64::NAN), 1_500_001.0);

        // Graded shot (1464) with finite ceiling always returns ceiling
        let shot_row = GnomeStockRow {
            cost: 10.0,
            ceiling: Some(25.0),
        };
        assert_eq!(cat.gnome_ask(Some(&shot_row), 1464, 15.0), 25.0);

        // Non-positive or NaN cost -> gnome_stock None -> passthrough
        let bad_row = GnomeStockRow {
            cost: f64::NAN,
            ceiling: Some(100.0),
        };
        assert_eq!(gnome_stock(Some(&bad_row)), None);
        assert_eq!(cat.gnome_floor(Some(&bad_row), 2500), 0.0);
        assert_eq!(cat.gnome_ask(Some(&bad_row), 2500, 42.0), 42.0);
    }

    #[test]
    fn slot_counting_and_cleanup_thresholds() {
        let cat = sample_catalog();
        let mut inv = HashMap::new();
        inv.insert(
            1872,
            InventoryItemInput {
                self_id: 1872,
                amount: 10.0,
                stackable: Some(true),
                ..InventoryItemInput::default()
            },
        );
        inv.insert(
            2369,
            InventoryItemInput {
                self_id: 2369,
                amount: 20.0,
                stackable: Some(false),
                equipped: false,
                ..InventoryItemInput::default()
            },
        );
        inv.insert(
            999,
            InventoryItemInput {
                self_id: 999,
                amount: f64::NAN,
                ..InventoryItemInput::default()
            },
        );
        // 1 stackable slot + 20 unstackable slots = 21; NaN skipped
        assert_eq!(inventory_slot_count(inv.values(), None), 21.0);
        let skip: HashSet<u32> = [1872].into_iter().collect();
        assert_eq!(inventory_slot_count(inv.values(), Some(&skip)), 20.0);

        let state = SaleStateInput {
            character_id: 1,
            level: 10,
            economy_rate: 1.0,
            inventory: &inv,
            ..SaleStateInput::default()
        };
        let cands = sale_candidates(
            &cat,
            &state,
            &SaleOptions {
                unlimited: true,
                ..SaleOptions::default()
            },
        );
        let need = cat
            .inventory_cleanup_need(&inv, &cands.candidates, 80.0, false, false, None)
            .expect("should trigger npc_only_inventory at 20 starter weapon slots");
        assert_eq!(need.reason, CleanupReason::NpcOnlyInventory);
        assert_eq!(need.npc_only_slots, 20.0);
        assert_eq!(need.surplus_gear_slots, None);
    }

    #[test]
    fn reservation_stacking_max_vs_sum() {
        let cat = sample_catalog();
        let mut inv = HashMap::new();
        inv.insert(
            1872,
            InventoryItemInput {
                self_id: 1872,
                amount: 50.0,
                stackable: Some(true),
                ..InventoryItemInput::default()
            },
        );
        inv.insert(
            2500,
            InventoryItemInput {
                self_id: 2500,
                amount: 1.0,
                stackable: Some(false),
                ..InventoryItemInput::default()
            },
        );

        let plan = EquipmentPlanInput {
            status: "active".into(),
            strategy: "craft".into(),
            target_self_id: 2500,
            recipe_id: 501,
            materials: vec![
                PlanMaterialInput {
                    self_id: 1872,
                    amount: 10.0,
                    owned: None,
                },
                PlanMaterialInput {
                    self_id: 1865,
                    amount: 5.0,
                    owned: None,
                },
            ],
            ..EquipmentPlanInput::default()
        };
        let retained_plan = EquipmentPlanInput {
            status: "active".into(),
            strategy: "luxury_exchange".into(),
            target_self_id: 2501,
            materials: vec![PlanMaterialInput {
                self_id: 1872,
                amount: 4.0,
                owned: None,
            }],
            ..EquipmentPlanInput::default()
        };
        let mut clan_res = HashMap::new();
        clan_res.insert(1872, 3.0);
        let mut prepared = HashMap::new();
        prepared.insert(2500, 1.0);
        let req = ReservedEquipmentInput {
            inventory: &inv,
            primary_plan: Some(&plan),
            primary_target_eligible: true,
            retained_chain: &[(retained_plan, true, None)],
            clan_reserved: &clan_res,
            prepared_amounts: &prepared,
            include_craft: true,
            include_clan: true,
            ..ReservedEquipmentInput::default()
        };
        let eq_res = reserved_equipment_amounts(&cat, &req);
        // 1872: max(inputs=10, upgrades=0) + retained=4 + clan=3 = 17
        assert_eq!(eq_res.get(&1872).copied(), Some(17.0));
        // 2500: target in inventory unequipped -> upgrades[2500] = 1
        assert_eq!(eq_res.get(&2500).copied(), Some(1.0));

        // saleReservations adds production kit (summing across purposes)
        let prod = ProductionStateInput {
            shot_preparing_at: Some(1000.0),
            shot_preparing_recipe_id: 503,
            shot_preparing_batches: 2,
            shot_preparing_crystal_gear: 2500,
            ..ProductionStateInput::default()
        };
        let mut planned_kit = HashMap::new();
        planned_kit.insert(1459, 5.0);
        let total = sale_reservations(&cat, &eq_res, &prod, 2000.0, Some(&planned_kit));
        // 1459: max(2, 5) = 5
        assert_eq!(total.get(&1459).copied(), Some(5.0));
        // 2500: eq_res(1) + kit_gear(1) = 2
        assert_eq!(total.get(&2500).copied(), Some(2.0));
    }

    #[test]
    fn sale_candidates_sorting_instances_and_guards() {
        let cat = sample_catalog();
        let mut inv = HashMap::new();
        // Protected item must yield 0
        inv.insert(
            1872,
            InventoryItemInput {
                self_id: 1872,
                amount: 10.0,
                protected: true,
                ..InventoryItemInput::default()
            },
        );
        // Instanced weapon: 1 equipped, 2 unequipped (+0 and +3)
        inv.insert(
            2500,
            InventoryItemInput {
                self_id: 2500,
                amount: 3.0,
                stackable: Some(false),
                equipped: true,
                equipped_count: Some(1.0),
                instances: Some(vec![
                    InventoryInstance {
                        id: 101,
                        enchant: 0.0,
                        amount: 1.0,
                        equipped: true,
                    },
                    InventoryInstance {
                        id: 102,
                        enchant: 0.0,
                        amount: 1.0,
                        equipped: false,
                    },
                    InventoryInstance {
                        id: 103,
                        enchant: 3.0,
                        amount: 1.0,
                        equipped: false,
                    },
                ]),
                ..InventoryItemInput::default()
            },
        );
        // Crafted shot should sort first regardless of price
        inv.insert(
            1464,
            InventoryItemInput {
                self_id: 1464,
                amount: 100.0,
                stackable: Some(true),
                ..InventoryItemInput::default()
            },
        );
        // D-grade armor with starterMobLootAmount (should NOT protect <C gear)
        inv.insert(
            350,
            InventoryItemInput {
                self_id: 350,
                amount: 1.0,
                stackable: Some(false),
                starter_mob_loot_amount: 1.0,
                ..InventoryItemInput::default()
            },
        );

        let state = SaleStateInput {
            character_id: 7,
            level: 45,
            economy_rate: 1.0,
            inventory: &inv,
            shot_craft_product_id: Some(1464),
            shot_craft_unit_price: 20.0,
            ..SaleStateInput::default()
        };
        let out = sale_candidates(
            &cat,
            &state,
            &SaleOptions {
                unlimited: true,
                ..SaleOptions::default()
            },
        );
        assert!(out.has_any);
        assert_eq!(out.candidates.len(), 4);
        assert_eq!(out.candidates[0].self_id, 1464); // crafted shot priority
        assert_eq!(out.candidates[1].self_id, 2500);
        assert_eq!(out.candidates[1].enchant, 0.0);
        assert_eq!(out.candidates[1].object_ids, Some(vec![102]));
        assert!(out.candidates[1].npc_comparable);
        assert_eq!(out.candidates[2].self_id, 2500);
        assert_eq!(out.candidates[2].enchant, 3.0);
        assert_eq!(out.candidates[2].object_ids, Some(vec![103]));
        assert!(!out.candidates[2].npc_comparable);
        assert_eq!(out.candidates[3].self_id, 350);

        // NPC liquidation keeps 350 (low-grade gear) and excludes 2500 (C-grade, price 3M)
        let liq = npc_liquidation_candidates(&cat, &out.candidates, None);
        assert!(liq.iter().any(|r| r.candidate.self_id == 350));
        assert!(!liq.iter().any(|r| r.candidate.self_id == 2500));

        // Clearing rows removes unequipped instances accurately
        let cleared = cat.clearing_rows(&inv, &out.candidates);
        assert_eq!(cleared.len(), 4);
        assert_eq!(cleared[1].slots, 1.0);
        assert_eq!(cleared[2].slots, 1.0);
    }

    #[test]
    fn warehouse_and_unreserved_actor_items() {
        let cat = sample_catalog();
        let mut inv = HashMap::new();
        inv.insert(
            1872,
            InventoryItemInput {
                self_id: 1872,
                amount: 20.0,
                stackable: Some(true),
                ..InventoryItemInput::default()
            },
        );
        inv.insert(
            2500,
            InventoryItemInput {
                self_id: 2500,
                amount: 2.0,
                stackable: Some(false),
                equipped: true,
                equipped_count: Some(1.0),
                ..InventoryItemInput::default()
            },
        );
        let mut gnome_stocks = HashMap::new();
        gnome_stocks.insert(
            2500,
            GnomeStockRow {
                cost: 1_500_000.0,
                ceiling: Some(2_500_000.0),
            },
        );
        let wh = warehouse_candidates(
            &cat,
            &WarehouseCandidatesInput {
                adventurer: false,
                warehouse_ready: true,
                event_cfg: EventStockConfig::default(),
                inventory: &inv,
                stored_warehouse: &HashMap::new(),
                active_plan: None,
                primary_plan: None,
                primary_target_eligible: false,
                primary_clan_craft_override: None,
                retained_chain: &[],
                production: ProductionStateInput::default(),
                now_ms: 0.0,
                clan_reserved: &HashMap::new(),
                clan_material_demand: &HashMap::new(),
                gnome_stocks: &gnome_stocks,
                reserved_equipment_input: None,
            },
        );
        // 2500 is consigned in gnomeStock -> kept whole; 1872 material -> 20
        assert_eq!(wh.len(), 1);
        assert_eq!(wh[0].self_id, 1872);
        assert_eq!(wh[0].amount, 20.0);

        // unreservedActorItems: equipped row consumes reservation first, then unequipped
        let mut res = HashMap::new();
        res.insert(2500, 1.0);
        res.insert(1872, 5.0);
        let actor_items = [
            ActorItemInput {
                self_id: 2500,
                amount: 1.0,
                equipped: true,
            },
            ActorItemInput {
                self_id: 2500,
                amount: 1.0,
                equipped: false,
            },
            ActorItemInput {
                self_id: 1872,
                amount: 10.0,
                equipped: false,
            },
        ];
        let kept = unreserved_actor_item_indices(&cat, &EventStockConfig::default(), &res, &actor_items);
        // Equipped 2500 consumed res[2500]=1 -> unequipped 2500 is unreserved (kept); 1872 partially reserved (dropped)
        assert_eq!(kept, vec![0, 1]);
    }

    #[test]
    fn override_recipes_resolve_without_rebuilding_catalog() {
        let make_tpl = |self_id: u32, name: &str, kind: &str, rank: &str, slot: u32| {
            CatalogItemTemplate {
                self_id,
                name: name.into(),
                kind: kind.into(),
                class2: None,
                price: 5000.0,
                mass: 10.0,
                stackable: Some(kind.starts_with("Other.")),
                rank: rank.into(),
                slot,
                cristals: 0.0,
            }
        };
        let items = vec![
            make_tpl(300, "Great Axe", "Weapon.Blunt", "b", 14),
            make_tpl(4191, "Recipe: Great Axe", "Other.Recipe", "", 0),
            make_tpl(4113, "Great Axe Head", "Other.Material", "", 0),
            make_tpl(1890, "Mithril Alloy", "Other.Material", "", 0),
            make_tpl(1459, "Crystal: C-Grade", "Other.Material", "c", 0),
            make_tpl(4120, "Edge", "Other.Material", "", 0),
            make_tpl(1864, "Stem", "Other.Material", "", 0),
            make_tpl(1869, "Iron Ore", "Other.Material", "", 0),
            make_tpl(1872, "Animal Bone", "Other.Material", "", 0),
        ];
        let base_recipes = vec![RecipeEntry {
            recipe_id: 38,
            recipe_item_id: 2145,
            product_id: 1890,
            product_count: 1.0,
            recipe_type: RecipeType::Dwarven,
            materials: vec![RecipeMaterial {
                self_id: 1872,
                amount: 5.0,
            }],
        }];
        let mut cat = ItemDispositionCatalog::new(items, base_recipes, [], []);

        let root_materials = vec![
            PlanMaterialInput {
                self_id: 4191,
                amount: 1.0,
                owned: None,
            },
            PlanMaterialInput {
                self_id: 4113,
                amount: 2.0,
                owned: None,
            },
            PlanMaterialInput {
                self_id: 1890,
                amount: 3.0,
                owned: None,
            },
            PlanMaterialInput {
                self_id: 1459,
                amount: 4.0,
                owned: None,
            },
        ];
        let mut craft_providers = HashMap::new();
        craft_providers.insert(
            99001,
            CraftProviderInput {
                public_station: true,
                known: false,
                workshop: false,
            },
        );
        craft_providers.insert(
            99002,
            CraftProviderInput {
                public_station: true,
                known: false,
                workshop: false,
            },
        );
        let mut component_recipes = HashMap::new();
        component_recipes.insert(1890, 99002);

        let plan = EquipmentPlanInput {
            status: "active".into(),
            reason: String::new(),
            strategy: "craft".into(),
            target_self_id: 300,
            recipe_id: 99001,
            materials: root_materials,
            craft_providers,
            component_recipes,
            ..EquipmentPlanInput::default()
        };

        let mut inv = HashMap::new();
        for (id, amt) in [(4113, 2.0), (1864, 2.0), (1869, 2.0)] {
            inv.insert(
                id,
                InventoryItemInput {
                    self_id: id,
                    amount: amt,
                    stackable: Some(true),
                    ..InventoryItemInput::default()
                },
            );
        }

        let mut key_input_ids = HashSet::new();
        key_input_ids.insert(4113);
        let active_plan = ActiveWarehousePlan {
            target_self_id: 300,
            paused: false,
            stage_ready: false,
            key_input_ids,
            equipment_plan: plan.clone(),
            equipment_target_eligible: true,
            clan_craft_override: None,
        };
        let wh_input = WarehouseCandidatesInput {
            adventurer: true,
            warehouse_ready: true,
            event_cfg: EventStockConfig::default(),
            inventory: &inv,
            stored_warehouse: &HashMap::new(),
            active_plan: Some(&active_plan),
            primary_plan: Some(&plan),
            primary_target_eligible: true,
            primary_clan_craft_override: None,
            retained_chain: &[],
            production: ProductionStateInput::default(),
            now_ms: 0.0,
            clan_reserved: &HashMap::new(),
            clan_material_demand: &HashMap::new(),
            gnome_stocks: &HashMap::new(),
            reserved_equipment_input: None,
        };

        // Base catalog: 99002 is unknown so 1890 falls back to base recipe 38 (1872), not 1864/1869.
        let base_mats = equipment_material_amounts(&cat, &inv, &plan, true, true, None);
        assert_eq!(base_mats.get(&1872), Some(&15.0));
        assert!(!base_mats.contains_key(&1864));
        assert!(warehouse_candidates(&cat, &wh_input).is_empty());

        // Inject synthetic 99001 + 99002 without rebuilding the catalog.
        let root_recipe = RecipeEntry {
            recipe_id: 99001,
            recipe_item_id: 4191,
            product_id: 300,
            product_count: 1.0,
            recipe_type: RecipeType::Other,
            materials: vec![
                RecipeMaterial {
                    self_id: 4191,
                    amount: 1.0,
                },
                RecipeMaterial {
                    self_id: 4113,
                    amount: 2.0,
                },
                RecipeMaterial {
                    self_id: 1890,
                    amount: 3.0,
                },
                RecipeMaterial {
                    self_id: 1459,
                    amount: 4.0,
                },
            ],
        };
        let component_recipe = RecipeEntry {
            recipe_id: 99002,
            recipe_item_id: 4120,
            product_id: 1890,
            product_count: 1.0,
            recipe_type: RecipeType::Other,
            materials: vec![
                RecipeMaterial {
                    self_id: 1864,
                    amount: 2.0,
                },
                RecipeMaterial {
                    self_id: 1869,
                    amount: 3.0,
                },
            ],
        };
        cat.set_override_recipes(vec![root_recipe, component_recipe]);

        let ovr_mats = equipment_material_amounts(&cat, &inv, &plan, true, true, None);
        assert_eq!(ovr_mats.get(&1864), Some(&6.0));
        assert_eq!(ovr_mats.get(&1869), Some(&9.0));
        assert!(!ovr_mats.contains_key(&1872));

        // Product-ID fallback also resolves 99002 when component_recipes is absent.
        let plan_no_comp = EquipmentPlanInput {
            component_recipes: HashMap::new(),
            ..plan.clone()
        };
        let prod_mats = equipment_material_amounts(&cat, &inv, &plan_no_comp, true, true, None);
        assert_eq!(prod_mats.get(&1864), Some(&6.0));
        assert_eq!(prod_mats.get(&1869), Some(&9.0));

        let wh = warehouse_candidates(&cat, &wh_input);
        assert_eq!(
            wh,
            vec![
                WarehouseCandidate {
                    self_id: 1864,
                    amount: 2.0,
                    craft_deposit_target: Some(300),
                    craft_deposit_kind: Some(CraftDepositKind::Active),
                },
                WarehouseCandidate {
                    self_id: 1869,
                    amount: 2.0,
                    craft_deposit_target: Some(300),
                    craft_deposit_kind: Some(CraftDepositKind::Active),
                },
            ]
        );
        assert_eq!(cat.recipe_by_recipe_id(99001).map(|r| r.product_id), Some(300));
        assert_eq!(cat.recipe_by_item_id(4120).map(|r| r.recipe_id), Some(99002));

        // Clearing overrides restores base catalog behavior.
        cat.set_override_recipes(vec![]);
        let restored_mats = equipment_material_amounts(&cat, &inv, &plan, true, true, None);
        assert_eq!(restored_mats.get(&1872), Some(&15.0));
        assert!(!restored_mats.contains_key(&1864));
        assert!(warehouse_candidates(&cat, &wh_input).is_empty());
        assert!(cat.recipe_by_recipe_id(99001).is_none());
    }

    #[test]
    fn kept_stock_preserves_infinity_and_caps_finite_targets() {
        let mut inv = HashMap::new();
        for (id, amt) in [
            (1539, 4.0), // Greater Healing Potion (heal 700)
            (1061, 8.0), // Healing Potion (heal 336)
            (1060, 6.0), // Lesser Healing Potion (heal 112)
            (1540, 2.0), // Quick Healing Potion (emergency)
            (736, 3.0),  // Scroll of Escape
        ] {
            inv.insert(
                id,
                InventoryItemInput {
                    self_id: id,
                    amount: amt,
                    stackable: Some(true),
                    ..InventoryItemInput::default()
                },
            );
        }
        let mut shot_kept = HashMap::new();
        shot_kept.insert(1463, 250.0);

        // +Infinity keeps all hot potions at or above level minimum heal (level 25 -> >= 336),
        // plus emergency potions, shots, and Scroll of Escape.
        let inf_kept = kept_stock(&inv, 25, f64::INFINITY, &shot_kept);
        assert_eq!(inf_kept.get(&1539), Some(&4.0));
        assert_eq!(inf_kept.get(&1061), Some(&8.0));
        assert!(!inf_kept.contains_key(&1060));
        assert_eq!(inf_kept.get(&1540), Some(&2.0));
        assert_eq!(inf_kept.get(&1463), Some(&250.0));
        assert_eq!(inf_kept.get(&736), Some(&3.0));

        // Low-level bot with +Infinity also keeps Lesser Healing Potions (heal 112).
        let low_inf = kept_stock(&inv, 10, f64::INFINITY, &shot_kept);
        assert_eq!(low_inf.get(&1060), Some(&6.0));

        // Finite target caps strongest-first (4 from 1539 + 2 from 1061 = 6).
        let finite_kept = kept_stock(&inv, 25, 6.0, &shot_kept);
        assert_eq!(finite_kept.get(&1539), Some(&4.0));
        assert_eq!(finite_kept.get(&1061), Some(&2.0));
        assert_eq!(finite_kept.get(&1540), Some(&2.0));

        // Zero, NaN, and -Infinity keep 0 hot healing potions while preserving emergency/shots/SoE.
        for target in [0.0, f64::NAN, f64::NEG_INFINITY, -3.0] {
            let zero_kept = kept_stock(&inv, 25, target, &shot_kept);
            assert!(!zero_kept.contains_key(&1539));
            assert!(!zero_kept.contains_key(&1061));
            assert!(!zero_kept.contains_key(&1060));
            assert_eq!(zero_kept.get(&1540), Some(&2.0));
            assert_eq!(zero_kept.get(&1463), Some(&250.0));
            assert_eq!(zero_kept.get(&736), Some(&3.0));
        }
    }

    #[test]
    fn custom_template_override_and_override_recipe_approval() {
        let mut cat = sample_catalog();

        // Custom template overrides price & kind for both cataloged and uncataloged items.
        let uncataloged_item = InventoryItemInput {
            self_id: 987654,
            template_kind: Some("Weapon.Sword".into()),
            template_price: Some(10_000.0),
            ..InventoryItemInput::default()
        };
        assert!(cat.price_for(1, None, 0.0, &uncataloged_item, 1.0) >= 7000.0);

        let override_price_item = InventoryItemInput {
            self_id: 2500, // catalog price is 3,000,000
            template_kind: Some("Weapon.Sword".into()),
            template_price: Some(1_000.0),
            ..InventoryItemInput::default()
        };
        let overridden_price = cat.price_for(1, None, 0.0, &override_price_item, 1.0);
        assert!((700.0..=900.0).contains(&overridden_price));

        let zero_price_item = InventoryItemInput {
            self_id: 2500,
            template_kind: Some("Weapon.Sword".into()),
            template_price: Some(0.0),
            ..InventoryItemInput::default()
        };
        assert_eq!(cat.price_for(1, None, 0.0, &zero_price_item, 1.0), 0.0);

        // Custom template override for shotCraft shortcut requires template_kind == "Other.Shot".
        let shot_as_mat = InventoryItemInput {
            self_id: 1464,
            template_kind: Some("Other.Material".into()),
            template_price: Some(100.0),
            ..InventoryItemInput::default()
        };
        assert_ne!(cat.price_for(1, Some(1464), 42.0, &shot_as_mat, 1.0), 42.0);
        let shot_as_shot = InventoryItemInput {
            self_id: 1464,
            template_kind: Some("Other.Shot".into()),
            template_price: Some(100.0),
            ..InventoryItemInput::default()
        };
        assert_eq!(cat.price_for(1, Some(1464), 42.0, &shot_as_shot, 1.0), 42.0);

        // Custom template overrides in is_warehouse_candidate_with & is_spare_consumable_with.
        let cheap_gear_ovr = TemplateOverride {
            kind: "Weapon.Sword",
            name: "Cheap Sword",
            price: 500.0,
        };
        assert!(!cat.is_warehouse_candidate_with(2500, 1.0, false, None, None, None, Some(cheap_gear_ovr)));
        let pricey_gear_ovr = TemplateOverride {
            kind: "Weapon.Sword",
            name: "Custom Sword",
            price: 2_500.0,
        };
        assert!(cat.is_warehouse_candidate_with(987654, 1.0, false, None, None, None, Some(pricey_gear_ovr)));
        let potion_ovr = TemplateOverride {
            kind: "Other.Potion",
            name: "Custom Potion",
            price: 120.0,
        };
        assert!(cat.is_spare_consumable_with(987654, None, Some(potion_ovr)));
        let free_potion_ovr = TemplateOverride {
            kind: "Other.Potion",
            name: "Free Potion",
            price: 0.0,
        };
        assert!(!cat.is_spare_consumable_with(1061, None, Some(free_potion_ovr)));

        // Override recipe approval in can_learn_recipe_meta and recipe_disposition.
        let custom_recipe_item = 77701;
        let custom_recipe_id = 88801;
        cat.set_override_recipes(vec![RecipeEntry {
            recipe_id: custom_recipe_id,
            recipe_item_id: custom_recipe_item,
            product_id: 2500,
            product_count: 1.0,
            recipe_type: RecipeType::Dwarven,
            materials: vec![RecipeMaterial {
                self_id: 1872,
                amount: 1.0,
            }],
        }]);
        let known = HashSet::new();
        // Before acquisition approval, recipe is blocked as no_acquisition_source.
        assert!(!cat.can_learn_recipe_meta(custom_recipe_item));
        assert_eq!(
            cat.recipe_disposition(
                custom_recipe_item,
                Some("Other.Recipe"),
                Some("Recipe: Custom"),
                true,
                &known
            ),
            Some(RecipeDispositionAction::Keep {
                reason: "no_acquisition_source"
            })
        );
        // Once acquisition sources admit item + recipe, both approve learning.
        cat.set_acquisition_sources([custom_recipe_item], [custom_recipe_id]);
        assert!(cat.can_learn_recipe_meta(custom_recipe_item));
        assert_eq!(
            cat.recipe_disposition(
                custom_recipe_item,
                Some("Other.Recipe"),
                Some("Recipe: Custom"),
                true,
                &known
            ),
            Some(RecipeDispositionAction::Learn {
                reason: "recipe_book",
                recipe_id: custom_recipe_id,
            })
        );
    }
}
