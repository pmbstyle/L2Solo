//! Native living-world simulation for `l2-server`.
//!
//! A compact, single-process replacement for the JS cold-simulation workers:
//! bots seed from `l2-cold-resolver-core` starter pools, resolve kills on a
//! `rayon` pool using `l2-cold-world-core` reward math, form clans/parties,
//! run raids and castle sieges (`l2-siege-core`), keep an AFK market
//! (`l2-bot-economy-core` + `l2-trade-core`), and persist life state into the
//! shared SQLite WAL (`bot_life_state`).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use l2_bot_ai_core::combat_policy::rest_limits;
use l2_bot_economy_core::craft_shop_enchant::{
    can_attempt_safe_enchant, category_of_kind, craft_station_at, is_safe_level, resolve_scroll,
    scroll_enchants, valid_enchant_target, EnchantGrade, EquippedInstance,
    InventorySummaryItem, ItemCategory, SafeEnchantConfig, SafeEnchantState, ScrollTarget,
    ScrollType, CRAFT_STATION_COUNT, ENCHANT_SCROLLS, MAX_PUBLIC_RECIPES,
};
use l2_bot_economy_core::market_counters::is_valid_town;
use l2_bot_economy_core::market_town_policy::{
    is_starter_village, target_town_for_bot, town_matches_grade_tier,
};
use l2_bot_economy_core::merchant_stock::SEATS as STATION_TRADER_SEATS;
use l2_bot_economy_core::price_anchor::npc_buy_price;
use l2_bot_ops_core::bot_roles::{infer_role, ActorRoleInput};
use l2_bot_party_core::party_rules::{comp_choose_leader, LeaderCandidate};
use l2_bot_ops_core::leveling_routes::regional_town;
use l2_bot_ops_core::shop_places::{
    candidates_for_town, find_plaza, is_on_square, is_stall_area, ShopPlacesRegistry,
};
use l2_bot_policy_core::name_gen::{name_for, BotNameBase};
use l2_bot_travel_core::cold_trip_safety::{
    trip_position_at, trip_run_ms, trip_town_plan, TownPlanOut,
};
use l2_bot_population_core::clan_party_rules::intake_parse_mix;
use l2_clan_core::clan_hall::{
    clan_hall_bid_allowed, clan_hall_multi_bid_blocked, evaluate_clan_hall_reserve,
    ClanHallBidInput, CLAN_HALL_MIN_LEVEL,
};
use l2_clan_core::lifecycle::{check_clan_level_up, clan_level_requirement, CLAN_MAX_LEVEL};
use l2_clan_core::rules::{member_limit, validate_clan_name};
use l2_cold_resolver_core::cold_seeder_gov::base_for_index;
use l2_population_state_core::party_status_retention::normalize_membership;
use l2_spot_eval_core::town_ways::flat_dist;
use l2_c4_rules_core::is_magic_weapon;
use l2_cold_world_core::clan_war_pvp::{
    resolve_clan_war_skirmish, ColdWarCombatant, ColdWarSkirmishInput, BASE_POWER_BPS,
    DEFAULT_MAX_LEVEL_GAP,
};
use l2_cold_world_core::rewards::{calc_acquired_exp, mob_experience_rewards};
use l2_cold_world_core::rng::{ColdRng, FastRng};
use l2_items_core::enchant_rules::{
    break_crystal_yield, crystal_id_for_grade, enchant_category, enchant_chance, is_safe_enchant,
    max_enchant_for, EnchantScrollType,
};
use l2_progression_verified::resolve_exp_progression;
use l2_trade_core::board_index::{compare_lines, BoardLine};
use l2_world_data::ADENA_ITEM_ID;
use rayon::prelude::*;
use serde_json::{json, Value};

use crate::data_loader::{ClanHallDef, LoadedWorldData};
use crate::persistence::{
    AddItemSpec, AfkShopPlacement, AfkTradeLineRow, BotEnchantOutcome, BotEnchantRequest,
    BotLifeRow, ClanHallRow, ColdAfkSellSettlement, EquipStateChange, ItemRecord,
    NewAfkTradeLineSpec, NewAfkTradeShopSpec, WarehouseLineSpec, WorldStore,
    WAREHOUSE_DEPOSIT_FEE_PER_SLOT,
};
use crate::warehouse_limits::CLAN_WAREHOUSE_SHARED_CAPACITY;

use super::bot_visibility::{BotVisibility, BOT_REVIVE_MS};
use crate::game_server::geodata::NativeGeodata;
use crate::game_server::siege::CastleState;
use crate::game_server::SimulationConfig;

const REGIONS: [&str; 5] = ["human", "elf", "dark_elf", "orc", "dwarf"];
const DEFAULT_CLASS_MIX: &str = "humanFighter:18,humanMystic:4,elfFighter:16,elfMystic:6,darkFighter:17,darkMystic:6,orcFighter:16,orcMystic:5,dwarf:12";

fn region_and_race_for_base_class(class_id: u32) -> (&'static str, i32) {
    match class_id {
        0 | 10 => ("human", 0),
        18 | 25 => ("elf", 1),
        31 | 38 => ("dark_elf", 2),
        44 | 49 => ("orc", 3),
        53 => ("dwarf", 4),
        _ => ("human", 0),
    }
}

/// Deterministically selects `(region, base_class_id)` according to `BotPopulation.classMix`.
/// Falls back to `DEFAULT_CLASS_MIX` when the configured mix is empty or invalid.
fn pick_weighted_class_and_region(class_mix: &str, seq: u64) -> (&'static str, u32) {
    let weights = intake_parse_mix(class_mix)
        .or_else(|_| intake_parse_mix(DEFAULT_CLASS_MIX))
        .unwrap_or_default();
    let total: f64 = weights
        .iter()
        .filter(|w| w.weight.is_finite() && w.weight > 0.0)
        .map(|w| w.weight)
        .sum();
    if total <= 0.0 {
        let region = REGIONS[(seq % REGIONS.len() as u64) as usize];
        return (
            region,
            match region {
                "elf" => 18,
                "dark_elf" => 31,
                "orc" => 44,
                "dwarf" => 53,
                _ => 0,
            },
        );
    }
    // Use low-discrepancy golden-ratio sampling so small populations mirror weights closely.
    let u = ((seq as f64 + 0.5) * 0.618_033_988_749_895).fract();
    let target = u * total;
    let mut acc = 0.0;
    let mut chosen = weights
        .iter()
        .find(|w| w.weight.is_finite() && w.weight > 0.0)
        .map_or(0, |w| w.class_id);
    for w in &weights {
        if !(w.weight.is_finite() && w.weight > 0.0) {
            continue;
        }
        acc += w.weight;
        chosen = w.class_id;
        if target < acc {
            break;
        }
    }
    (region_and_race_for_base_class(chosen).0, chosen)
}
pub(super) const RESOLVE_MS: i64 = 5_000;
const PERSIST_INTERVAL_MS: i64 = 15_000;
const CWH_REVIEW_INTERVAL_MS: i64 = 120_000;
const CH_REVIEW_INTERVAL_MS: i64 = 180_000;
const PVP_REVIEW_INTERVAL_MS: i64 = 120_000;
const MAX_PVP_SKIRMISHES_PER_REVIEW: usize = 4;
const MAX_PVP_PROBES_PER_PAIR: usize = 64;
const ENCHANT_REVIEW_INTERVAL_MS: i64 = 180_000;
const BOT_ENCHANT_MAX_PER_REVIEW: usize = 24;
const BOT_ENCHANT_OVER_STEPS: i32 = 3;
const BOT_ENCHANT_MIN_ADENA_TO_SCAN: i64 = 16_000;

/// Returns the authentic C4 enchant scroll price from loaded `data/Items/Others/others.json`
/// templates, falling back to the matching explicit reference table only when a minimal
/// test fixture omits template prices (`price <= 0`).
fn bot_enchant_scroll_price(world: &LoadedWorldData, scroll_self_id: i32) -> i64 {
    if let Ok(id) = u32::try_from(scroll_self_id)
        && let Some(tmpl) = world.static_world.get_item(id)
        && tmpl.price.is_finite()
        && tmpl.price >= 1.0
    {
        #[allow(clippy::cast_possible_truncation)]
        return tmpl.price.round().clamp(1.0, i32::MAX as f64) as i64;
    }
    match scroll_self_id {
        955 => 50_000,    // Scroll: Enchant Weapon (Grade D)
        956 => 6_000,     // Scroll: Enchant Armor (Grade D)
        951 => 110_000,   // Scroll: Enchant Weapon (Grade C)
        952 => 15_000,    // Scroll: Enchant Armor (Grade C)
        947 => 500_000,   // Scroll: Enchant Weapon (Grade B)
        948 => 80_000,    // Scroll: Enchant Armor (Grade B)
        729 => 1_800_000, // Scroll: Enchant Weapon (Grade A)
        730 => 240_000,   // Scroll: Enchant Armor (Grade A)
        959 => 5_000_000, // Scroll: Enchant Weapon (Grade S)
        960 => 500_000,   // Scroll: Enchant Armor (Grade S)
        _ => 0,
    }
}

/// Returns the authentic C4 replacement cost for an equipped item from loaded item
/// templates, with an explicit grade/category fallback only for minimal fixtures.
fn bot_item_replacement_price(
    world: &LoadedWorldData,
    self_id: u32,
    grade: EnchantGrade,
    is_weapon: bool,
) -> i64 {
    if let Some(tmpl) = world.static_world.get_item(self_id)
        && tmpl.price.is_finite()
        && tmpl.price >= 1.0
    {
        #[allow(clippy::cast_possible_truncation)]
        return tmpl.price.round().clamp(1.0, i32::MAX as f64) as i64;
    }
    match (grade, is_weapon) {
        (EnchantGrade::D, true) => 200_000,
        (EnchantGrade::D, false) => 50_000,
        (EnchantGrade::C, true) => 1_000_000,
        (EnchantGrade::C, false) => 200_000,
        (EnchantGrade::B, true) => 4_000_000,
        (EnchantGrade::B, false) => 800_000,
        (EnchantGrade::A, true) => 12_000_000,
        (EnchantGrade::A, false) => 2_500_000,
        (EnchantGrade::S, true) => 40_000_000,
        (EnchantGrade::S, false) => 8_000_000,
        (EnchantGrade::None, _) => 0,
    }
}

/// Small grade-tiered personal Adena reserve kept by bots when enchanting so
/// enchanting never drains a bot down to 0 Adena.
fn bot_enchant_personal_reserve(grade: EnchantGrade) -> i64 {
    match grade {
        EnchantGrade::D => 10_000,
        EnchantGrade::C => 50_000,
        EnchantGrade::B | EnchantGrade::A | EnchantGrade::S => 200_000,
        EnchantGrade::None => i64::MAX,
    }
}

/// Selects the highest-priority valid equipped item enchant action for `bot`:
/// safe enchants before over-enchants, weapons before armor before accessories,
/// and lowest current enchant level first. Reuses `craft_shop_enchant` for scroll
/// lookup/target validation/safe-enchant guards and `l2_items_core::enchant_rules`
/// for canonical C4 rates and crystallization yields.
fn plan_bot_enchant_request(
    world: &LoadedWorldData,
    enchant_cfg: &l2_items_core::enchant_rules::EnchantConfig,
    bot: &BotState,
    items: &[ItemRecord],
    extra_reserve: i64,
    now_ms: i64,
    rng_seq: &mut u64,
) -> Option<BotEnchantRequest> {
    let safe_cfg = SafeEnchantConfig {
        safe_max: f64::from(enchant_cfg.safe_max),
        safe_max_full: f64::from(enchant_cfg.safe_max_full),
        max_weapon: f64::from(enchant_cfg.max_weapon),
        max_armor: f64::from(enchant_cfg.max_armor),
        max_accessory: f64::from(enchant_cfg.max_accessory),
    };
    let mut best: Option<((u8, u8, i32, i64), BotEnchantRequest)> = None;
    for item in items {
        if !item.equipped || item.amount != 1 {
            continue;
        }
        if crate::game_server::olympiad::is_hero_weapon_unenchantable(item.self_id)
            || crate::game_server::olympiad::is_hero_circlet(item.self_id)
            || crate::game_server::olympiad::is_noblesse_tiara(item.self_id)
        {
            continue;
        }
        let Some(tmpl) = world.static_world.get_item(item.self_id) else {
            continue;
        };
        let Some(meta) = world.static_world.get_item_meta(item.self_id) else {
            continue;
        };
        let Some(cat) = category_of_kind(&meta.kind) else {
            continue;
        };
        let Some(ecat) = enchant_category(&meta.kind) else {
            continue;
        };
        let grade = EnchantGrade::from_rank_str(&meta.rank);
        if grade == EnchantGrade::None {
            continue;
        }
        let expected_target = match cat {
            ItemCategory::Weapon => ScrollTarget::Weapon,
            ItemCategory::Armor | ItemCategory::Accessory => ScrollTarget::Armor,
        };
        let Some(scroll) = ENCHANT_SCROLLS
            .iter()
            .copied()
            .find(|s| {
                s.scroll_type == ScrollType::Normal
                    && s.grade == grade
                    && s.target == expected_target
            })
            .and_then(|s| resolve_scroll(s.self_id))
        else {
            continue;
        };
        if !valid_enchant_target(
            Some(cat),
            grade,
            item.self_id as i32,
            item.amount as f64,
            scroll,
        ) {
            continue;
        }
        let canonical_slot = crate::game_server::items::item_canonical_slot(world, item);
        let hard_max = max_enchant_for(ecat, enchant_cfg);
        let raw_safe = if cat == ItemCategory::Armor && canonical_slot == 15 {
            enchant_cfg.safe_max_full
        } else {
            enchant_cfg.safe_max
        };
        let safe_limit = raw_safe.max(0).min(hard_max);
        let target_cap = safe_limit
            .saturating_add(BOT_ENCHANT_OVER_STEPS)
            .min(hard_max);
        let cur_enchant = i32::from(item.enchant.max(0));
        if cur_enchant >= target_cap || cur_enchant >= hard_max {
            continue;
        }
        let is_safe = is_safe_level(cat, canonical_slot, cur_enchant, &safe_cfg)
            && is_safe_enchant(
                Some(ecat.as_str()),
                canonical_slot,
                cur_enchant,
                enchant_cfg.safe_max,
                enchant_cfg.safe_max_full,
            );
        if is_safe && scroll_enchants(Some(scroll)) {
            let safe_state = SafeEnchantState {
                character_id: bot.id,
                phase: bot.phase.clone(),
                level: f64::from(bot.level),
                adena: bot.adena as f64,
                inventory: vec![
                    InventorySummaryItem {
                        self_id: item.self_id as i32,
                        amount: item.amount as f64,
                        enchant: f64::from(cur_enchant),
                        equipped: true,
                        slot: canonical_slot,
                        equipped_slots: vec![canonical_slot],
                        equipped_count: 1.0,
                        instances: Some(vec![EquippedInstance {
                            equipped: true,
                            enchant: f64::from(cur_enchant),
                            slot: canonical_slot,
                        }]),
                        kind: meta.kind.clone(),
                        rank: meta.rank.clone(),
                    },
                    InventorySummaryItem {
                        self_id: scroll.self_id,
                        amount: 1.0,
                        enchant: 0.0,
                        equipped: false,
                        slot: 0,
                        equipped_slots: Vec::new(),
                        equipped_count: 0.0,
                        instances: None,
                        kind: "Other.Scroll".to_string(),
                        rank: String::new(),
                    },
                ],
            };
            if !can_attempt_safe_enchant(&safe_state) {
                continue;
            }
        }
        let scroll_cost = bot_enchant_scroll_price(world, scroll.self_id);
        if scroll_cost <= 0 {
            continue;
        }
        let is_weapon = cat == ItemCategory::Weapon;
        let replacement_cost = bot_item_replacement_price(world, item.self_id, grade, is_weapon);
        let required_cost = if is_safe {
            scroll_cost
        } else {
            if replacement_cost <= 0 {
                continue;
            }
            scroll_cost.saturating_add(replacement_cost)
        };
        let personal_reserve = bot_enchant_personal_reserve(grade).max(extra_reserve);
        if bot.adena < personal_reserve.saturating_add(required_cost) {
            continue;
        }
        let is_magic = is_weapon
            && is_magic_weapon(
                item.self_id,
                crate::game_server::packets::rules_weapon_kind_id(&meta.kind),
                tmpl.p_atk,
                tmpl.m_atk,
            );
        let grade_id = match grade {
            EnchantGrade::D => 1,
            EnchantGrade::C => 2,
            EnchantGrade::B => 3,
            EnchantGrade::A => 4,
            EnchantGrade::S => 5,
            EnchantGrade::None => 0,
        };
        let is_full_body = cat == ItemCategory::Armor && canonical_slot == 15;
        let chance_pct = if is_safe {
            100.0
        } else {
            enchant_chance(
                ecat,
                EnchantScrollType::Normal,
                is_magic,
                grade_id,
                is_full_body,
                cur_enchant,
                enchant_cfg,
            )
        };
        if !(chance_pct.is_finite() && chance_pct > 0.0) {
            continue;
        }
        let crystal_self_id = crystal_id_for_grade(grade.as_upper()).unwrap_or(0);
        let crystal_amount = if is_safe || crystal_self_id == 0 {
            0
        } else {
            i64::from(break_crystal_yield(
                tmpl.cristals,
                grade.as_upper(),
                is_weapon,
                is_full_body,
                cur_enchant,
            ))
        };
        let crystal_name = if crystal_amount > 0 {
            world
                .item_wire
                .get(&crystal_self_id)
                .map(|w| w.name.clone())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let rank_key = (u8::from(!is_safe), cat.plan_priority(), cur_enchant, item.id);
        let max_enchant = target_cap.min(i32::from(i16::MAX)) as i16;
        if best.as_ref().is_none_or(|(best_key, _)| rank_key < *best_key) {
            let seq = *rng_seq;
            *rng_seq = rng_seq.wrapping_add(1);
            let h = hash64(
                (bot.id as u64)
                    .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    ^ (item.id as u64).rotate_left(17)
                    ^ (now_ms as u64).rotate_left(31)
                    ^ seq,
            );
            let roll_pct = ((h >> 11) as f64) / ((1u64 << 53) as f64) * 100.0;
            best = Some((
                rank_key,
                BotEnchantRequest {
                    character_id: bot.id,
                    target_item_id: item.id,
                    target_self_id: item.self_id,
                    expected_enchant: item.enchant.max(0),
                    scroll_cost,
                    replacement_cost,
                    is_safe,
                    roll_pct,
                    chance_pct,
                    max_enchant,
                    crystal_self_id,
                    crystal_name,
                    crystal_amount,
                    live_adena_snapshot: None,
                    now_ms,
                },
            ));
        }
    }
    best.map(|(_, req)| req)
}
const CH_RENT_PREFUND_SEC: i64 = 86_400;
const BOT_LEADER_PERSONAL_RESERVE: i64 = 1_000_000;
const BASE_OWNED_CASTLE_GARRISON_POWER: f64 = 60.0;

fn cold_siege_score_delta(attacker_power: f64, defender_power: f64, current_score: f64) -> f64 {
    let att = if attacker_power.is_finite() {
        attacker_power.max(0.0)
    } else {
        0.0
    };
    let def = if defender_power.is_finite() {
        defender_power.max(0.0)
    } else {
        0.0
    };
    if att <= 0.0 {
        return if def > 0.0 || current_score > 0.0 {
            -1.0
        } else {
            0.0
        };
    }
    let denom = att.max(def);
    ((att - def) / denom).clamp(-1.0, 1.0)
}

const BOT_CWH_MIN_DEPOSIT: i64 = 100_000;
const BOT_CWH_MAX_DEPOSIT_PER_REVIEW: i64 = 25_000_000;
const BOT_CWH_ADENA_CAP: i64 = 100_000_000;
const BOT_CWH_DEPOSIT_SHARE_PCT: i64 = 50;
const BOT_CH_OVERBID_MIN_STEP: i64 = 500_000;
const BOT_CLAN_OP_BACKOFF_MS: i64 = 900_000;
const MAX_DT_MS: i64 = 300_000;
const MARKET_ITEMS: [(u32, &str); 4] = [
    (1835, "Soulshot: No Grade"),
    (2509, "Spiritshot: No Grade"),
    (1060, "Lesser Healing Potion"),
    (1463, "Soulshot: D-Grade"),
];

#[derive(Clone, Debug)]
pub(in crate::game_server) struct BotSpot {
    pub key: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub npc_id: u32,
    pub npc_name: String,
    pub npc_level: f64,
    pub npc_exp: f64,
    pub npc_sp: f64,
    pub npc_max_hp: f64,
}

/// Active persisted `afk_trade_shops` projection attached to a bot merchant.
#[derive(Clone, Debug)]
pub(in crate::game_server) struct AfkBotShop {
    pub shop_id: i64,
    pub store_type: u8,
    pub title: String,
    pub package_sale: bool,
    pub escrow_adena: i64,
    pub revision: u64,
    pub lines: Vec<AfkTradeLineRow>,
}

#[derive(Clone, Debug)]
pub(in crate::game_server) struct BotState {
    pub id: i64,
    pub account: String,
    pub name: String,
    pub class_id: u32,
    pub race: i32,
    pub sex: i32,
    pub level: i32,
    pub exp: i64,
    pub sp: i64,
    pub adena: i64,
    pub hp: f64,
    pub max_hp: f64,
    pub mp: f64,
    pub max_mp: f64,
    pub home_region: String,
    pub current_region: String,
    pub spot_id: String,
    pub spot_x: i32,
    pub spot_y: i32,
    pub spot_z: i32,
    pub mob_id: u32,
    pub mob_name: String,
    pub mob_level: f64,
    pub mob_exp: f64,
    pub mob_sp: f64,
    pub mob_max_hp: f64,
    pub activity: String,
    pub phase: String,
    pub role: String,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub target_x: i32,
    pub target_y: i32,
    pub target_z: i32,
    pub kill_progress: f64,
    pub next_resolve_ms: i64,
    pub last_resolved_ms: i64,
    pub activity_started_ms: i64,
    pub clan_id: i64,
    pub karma: i32,
    pub pvp: i32,
    pub party_id: Option<String>,
    /// Slain by a player; stays visible as a corpse until `respawn_at_ms`.
    pub dead: bool,
    /// Epoch-ms timestamp when a dead bot revives in place.
    pub respawn_at_ms: i64,
    /// PvE mob kill tally only (mutual clan-war PvP kills increment `pvp`).
    pub kills: u64,
    pub deaths: u64,
    pub town: String,
    pub merchant_title: Option<String>,
    /// Remaining AFK store stock (`None` = deterministic per-bot default).
    pub market_stock: Option<i64>,
    /// Store revision bumped when the listing becomes stale (e.g. sold out).
    pub market_revision: u64,
    pub move_started_ms: i64,
    pub move_ends_ms: i64,
    pub move_from: (i32, i32, i32),
    /// Progress-sampling state matching JS `MoveTo.js` stuck detection.
    pub move_progress_sample_ms: i64,
    pub move_progress_loc: (i32, i32, i32),
    pub move_stalled_samples: u8,
    pub observing_raid: Option<u32>,
    pub route: Vec<(i32, i32, i32)>,
    /// Next timestamp when a stationary hot idle/resting/shopping bot may start
    /// a bounded ambient stroll inside its town plaza.
    pub next_ambient_move_ms: i64,
    /// True after cold->hot promotion until the bot's geodata region is loaded
    /// and a one-time floor/obstacle stand-point snap completes.
    pub needs_geo_snap: bool,
    /// Monotonic counter incremented on every floor/obstacle snap so stale
    /// pre-snap `GeodataResult` responses are discarded cleanly.
    pub geo_snap_epoch: u32,
    /// Preserved unknown keys from `bot_life_state.statsJson` (e.g. `craftShop`,
    /// `equipmentPlan`, `travel`, `tradeMeeting`, `partyRequest`) so periodic
    /// persistence never wipes fields owned by other subsystems or virtual columns.
    pub extra_stats: serde_json::Map<String, Value>,
    /// Active persisted `afk_trade_shops` projection (sell type 1 / buy type 3).
    pub afk_shop: Option<AfkBotShop>,
    /// Epoch-ms timestamp before which `ensure_bot_afk_trade_shops` skips retrying this bot.
    pub afk_shop_backoff_until_ms: i64,
}

#[derive(Clone, Debug, Default)]
pub(in crate::game_server) struct SimClan {
    pub id: i64,
    pub name: String,
    pub level: i32,
    pub leader_id: i64,
    pub members: Vec<i64>,
    pub founded_at: i64,
    pub at_war_with: Vec<i64>,
}

#[derive(Clone, Debug)]
pub(in crate::game_server) struct SimParty {
    pub id: String,
    pub members: Vec<i64>,
}

/// Companion metadata for a `SimParty`, kept in `LivingWorld::party_meta` so
/// `SimParty` keeps its two-field literal shape for existing callers and tests.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::game_server) struct SimPartyMeta {
    pub leader_id: i64,
    pub spot_id: String,
    pub anchor: (i32, i32, i32),
    pub loot_cursor: usize,
}

const MAX_COLD_PARTY_SIZE: usize = 6;

pub(super) const MARKET_SOURCE_AFK_TRADE: &str = "afk_trade";
pub(super) const MARKET_SOURCE_BOT_MERCHANT_FALLBACK: &str = "bot_merchant_fallback";

#[inline]
fn is_siege_activity(activity: &str) -> bool {
    matches!(activity, "siege" | "siege_defend")
}

#[inline]
fn is_castle_defender_clan(castle: &CastleState, clan_id: i64) -> bool {
    clan_id > 0
        && castle.attacker_clan_id != Some(clan_id)
        && (castle.owner_clan_id == Some(clan_id)
            || castle
                .registrations
                .iter()
                .any(|(reg_id, side)| *reg_id == clan_id && side == "defender"))
}

#[derive(Clone, Debug)]
pub(in crate::game_server) struct MarketListing {
    pub id: i64,
    pub afk_line_id: Option<i64>,
    pub source: &'static str,
    pub owner_id: i64,
    pub owner_name: String,
    pub self_id: u32,
    pub name: String,
    pub count: i64,
    pub price: i64,
    pub enchant: i32,
    pub town: String,
    pub store_type: i32,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
}

#[derive(Clone, Debug)]
pub(in crate::game_server) struct RaidBossSim {
    pub npc_id: u32,
    pub name: String,
    pub level: i32,
    pub max_hp: f64,
    pub hp: f64,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub alive: bool,
    pub respawn_at_ms: i64,
    pub respawn_ms: i64,
}

#[derive(Clone, Debug)]
pub(in crate::game_server) struct RaidFight {
    pub boss_idx: usize,
    pub party_id: String,
    pub finish_at_ms: i64,
}

#[derive(Clone, Debug)]
struct BotDelta {
    exp: i64,
    sp: i64,
    adena: i64,
    kills: u64,
    level: i32,
    /// Resolved C4 profession after the level gain (base/first/second/third).
    class_id: u32,
    max_hp: f64,
    max_mp: f64,
    hp: f64,
    mp: f64,
    progress: f64,
    last_resolved_ms: i64,
    next_resolve_ms: i64,
}

#[derive(Clone, Debug)]
struct PendingSpawn {
    seq: u64,
    region: &'static str,
    local_index: u64,
    level_hint: Option<i32>,
    class_id_override: Option<u32>,
}

/// Movement stall-detection constants matching `src/GameServer/Actor/Generics/MoveTo.js`.
pub(super) const MOVE_PROGRESS_SAMPLE_MS: i64 = 750;
pub(super) const MOVE_PROGRESS_DISTANCE: f64 = 8.0;
pub(super) const MOVE_STALL_SAMPLES: u8 = 3;
const INITIAL_WAYPOINT_SKIP_DISTANCE: f64 = 24.0;
const GEODATA_QUEUE_CAP: usize = 256;
const GEODATA_RETRY_BACKOFF_MS: i64 = 15_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SegmentCheck {
    Clear,
    Blocked,
    NeedsRegion,
}

#[derive(Debug)]
enum GeodataTarget {
    Castle(u32),
    Bot { bot_id: i64, goal: (i32, i32, i32) },
}

#[derive(Debug)]
struct GeodataRequest {
    target: GeodataTarget,
    from: (i32, i32, i32),
    to: (i32, i32, i32),
    /// When true, `to` is an intermediate town/progressive segment toward
    /// the bot's final goal (worker snaps `to` onto walkable floor before A*).
    segmented: bool,
    /// Bot's `geo_snap_epoch` at dispatch time (`0` for castle requests).
    snap_epoch: u32,
}

#[derive(Debug)]
struct GeodataResult {
    target: GeodataTarget,
    route: Option<Vec<(i32, i32, i32)>>,
    missing_regions: Vec<(i32, i32)>,
    /// Snapped segment endpoint when the request was segmented (`Some(seg)`).
    segment_to: Option<(i32, i32, i32)>,
    /// Bot's `geo_snap_epoch` captured at dispatch time (`0` for castle requests).
    snap_epoch: u32,
}

fn scan_available_geo_regions(dir: &std::path::Path) -> HashSet<(i32, i32)> {
    let mut regions = HashSet::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return regions;
    };
    for entry in entries.flatten() {
        // Use `path().is_file()` (follows symlinks) to match `fs::read` in NativeGeodata.
        if !entry.path().is_file() {
            continue;
        }
        let name = entry.file_name();
        let Some(stem) = name.to_str().and_then(|s| s.strip_suffix(".l2j")) else {
            continue;
        };
        let Some((rx_s, ry_s)) = stem.split_once('_') else {
            continue;
        };
        if let (Ok(rx), Ok(ry)) = (rx_s.parse::<i32>(), ry_s.parse::<i32>()) {
            if (0..=40).contains(&rx) && (0..=40).contains(&ry) {
                regions.insert((rx, ry));
            }
        }
    }
    regions
}

fn reset_move_progress(bot: &mut BotState, now_ms: i64) {
    bot.move_progress_sample_ms = now_ms;
    bot.move_progress_loc = (bot.loc_x, bot.loc_y, bot.loc_z);
    bot.move_stalled_samples = 0;
}

fn stop_bot_movement(bot: &mut BotState, now_ms: i64) {
    bot.target_x = bot.loc_x;
    bot.target_y = bot.loc_y;
    bot.target_z = bot.loc_z;
    bot.move_from = (bot.loc_x, bot.loc_y, bot.loc_z);
    bot.move_started_ms = now_ms;
    bot.move_ends_ms = now_ms;
    bot.route.clear();
    reset_move_progress(bot, now_ms);
}

fn hold_or_stop_bot(bot: &mut BotState, now_ms: i64) {
    if bot.activity == "siege" {
        // Keep siege herald target/route intact across transient geodata failures
        // so clear-path retries and >64-cap bots are never permanently stranded.
        bot.move_from = (bot.loc_x, bot.loc_y, bot.loc_z);
        bot.move_started_ms = now_ms;
        bot.move_ends_ms = now_ms;
        reset_move_progress(bot, now_ms);
    } else {
        stop_bot_movement(bot, now_ms);
    }
}

pub(super) fn start_bot_leg_with_speed(bot: &mut BotState, now_ms: i64, hot_run_speed: Option<f64>) {
    let run_ms = if let Some(speed) = hot_run_speed.filter(|s| s.is_finite() && *s > 0.0) {
        let dist = flat_dist(
            f64::from(bot.loc_x),
            f64::from(bot.loc_y),
            f64::from(bot.target_x),
            f64::from(bot.target_y),
        );
        (dist / speed * 1_000.0).ceil().max(1.0)
    } else {
        trip_run_ms(
            f64::from(bot.loc_x),
            f64::from(bot.loc_y),
            f64::from(bot.target_x),
            f64::from(bot.target_y),
        )
        .max(1_000.0)
    };
    bot.move_from = (bot.loc_x, bot.loc_y, bot.loc_z);
    bot.move_started_ms = now_ms;
    bot.move_ends_ms = now_ms.saturating_add(run_ms as i64);
    reset_move_progress(bot, now_ms);
}

/// Samples active hot-bot displacement against `MOVE_PROGRESS_DISTANCE`.
/// Returns `true` when the bot has stalled for `MOVE_STALL_SAMPLES` consecutive samples.
fn sample_move_progress_stalled(bot: &mut BotState, now_ms: i64) -> bool {
    if now_ms.saturating_sub(bot.move_progress_sample_ms) < MOVE_PROGRESS_SAMPLE_MS {
        return false;
    }
    let progressed = flat_dist(
        f64::from(bot.loc_x),
        f64::from(bot.loc_y),
        f64::from(bot.move_progress_loc.0),
        f64::from(bot.move_progress_loc.1),
    ) >= MOVE_PROGRESS_DISTANCE;
    bot.move_progress_sample_ms = now_ms;
    if progressed {
        bot.move_progress_loc = (bot.loc_x, bot.loc_y, bot.loc_z);
        bot.move_stalled_samples = 0;
        return false;
    }
    bot.move_stalled_samples = bot.move_stalled_samples.saturating_add(1);
    bot.move_stalled_samples >= MOVE_STALL_SAMPLES
}

fn bot_final_goal(bot: &BotState) -> (i32, i32, i32) {
    bot.route
        .last()
        .copied()
        .unwrap_or((bot.target_x, bot.target_y, bot.target_z))
}

/// Relocates a newly promoted hot bot onto a nearby walkable geodata stand
/// point (or snaps its Z to the floor) when its current region is loaded and
/// its position is unwalkable or inside a virtual obstacle. Leaves coordinates
/// untouched when the region is not loaded (graceful no-geodata fallback).
fn snap_bot_to_walkable_stand_point(
    bot: &mut BotState,
    gw: &l2_geodata_core::GeodataWorld,
    loaded_regions: &HashSet<(i32, i32)>,
) -> bool {
    let key = (
        l2_geodata_core::region_x_of(bot.loc_x),
        l2_geodata_core::region_y_of(bot.loc_y),
    );
    let in_virtual = gw.is_in_virtual_obstacle(bot.loc_x, bot.loc_y);
    let region_loaded = loaded_regions.contains(&key);
    if !in_virtual && !region_loaded {
        return false;
    }
    if !in_virtual
        && gw.stand_point_walkable(bot.loc_x, bot.loc_y, bot.loc_z, 128) == Some(true)
    {
        if let Some(fz) = gw.floor_z(bot.loc_x, bot.loc_y, bot.loc_z) {
            if fz != bot.loc_z {
                bot.loc_z = fz;
                bot.move_from.2 = fz;
                return true;
            }
        }
        return false;
    }
    const DIRS: [(i32, i32); 8] = [
        (1, 0),
        (-1, 0),
        (0, 1),
        (0, -1),
        (1, 1),
        (1, -1),
        (-1, 1),
        (-1, -1),
    ];
    for radius in [32i32, 64, 96, 128, 160, 224, 288] {
        for (dx, dy) in DIRS {
            let cx = bot.loc_x.saturating_add(dx.saturating_mul(radius));
            let cy = bot.loc_y.saturating_add(dy.saturating_mul(radius));
            if gw.is_in_virtual_obstacle(cx, cy) {
                continue;
            }
            let ckey = (
                l2_geodata_core::region_x_of(cx),
                l2_geodata_core::region_y_of(cy),
            );
            if !loaded_regions.contains(&ckey) {
                if !region_loaded {
                    bot.loc_x = cx;
                    bot.loc_y = cy;
                    bot.move_from = (cx, cy, bot.loc_z);
                    return true;
                }
                continue;
            }
            if gw.stand_point_walkable(cx, cy, bot.loc_z, 128) == Some(true) {
                let cz = gw.floor_z(cx, cy, bot.loc_z).unwrap_or(bot.loc_z);
                bot.loc_x = cx;
                bot.loc_y = cy;
                bot.loc_z = cz;
                bot.move_from = (cx, cy, cz);
                return true;
            }
        }
    }
    false
}

/// Picks a short bounded ambient stroll point inside the bot's town plaza
/// (respecting margin, holes, virtual obstacles, and loaded geodata).
fn pick_ambient_town_point(
    bot: &BotState,
    now_ms: i64,
    geo_world: Option<&l2_geodata_core::GeodataWorld>,
    available_regions: &HashSet<(i32, i32)>,
    loaded_regions: &HashSet<(i32, i32)>,
    barriers: Option<&crate::game_server::geodata::SharedDynamicBarriers>,
) -> Option<(i32, i32, i32)> {
    let plaza = find_plaza(&bot.town).or_else(|| find_plaza(&bot.current_region))?;
    let cur = (bot.loc_x, bot.loc_y, bot.loc_z);
    for attempt in 0..8u64 {
        let seed = hash64(
            (bot.id as u64).wrapping_mul(0x9e37_79b9) ^ (now_ms as u64) ^ (attempt << 13),
        );
        let angle = ((seed & 0xffff) as f64 / 65536.0) * std::f64::consts::TAU;
        let dist = 120.0 + (((seed >> 16) & 0xff) as f64 / 255.0) * 240.0;
        let tx = (f64::from(bot.loc_x) + angle.cos() * dist).round() as i32;
        let ty = (f64::from(bot.loc_y) + angle.sin() * dist).round() as i32;
        if !l2_bot_ops_core::shop_places::is_stall_area_at(plaza, f64::from(tx), f64::from(ty)) {
            continue;
        }
        let mut tz = plaza.loc_z;
        if let Some(gw) = geo_world {
            if gw.is_in_virtual_obstacle(tx, ty) {
                continue;
            }
            let key = (
                l2_geodata_core::region_x_of(tx),
                l2_geodata_core::region_y_of(ty),
            );
            if loaded_regions.contains(&key) {
                tz = gw.floor_z(tx, ty, bot.loc_z).unwrap_or(tz);
            }
            if check_bot_segment_with_world(gw, available_regions, loaded_regions, barriers, cur, (tx, ty, tz))
                != SegmentCheck::Clear
            {
                continue;
            }
        }
        return Some((tx, ty, tz));
    }
    None
}

/// Computes the next bounded town/gate or progressive geodata segment target
/// from `from` toward `goal`, reusing `l2-bot-ops-core::town_nav` and
/// `l2-bot-travel-core::travel_ways` so hot bots never ask A* to pathfind
/// 20,000+ units across town walls and multiple regions in a single query.
fn next_geodata_segment_target(from: (i32, i32, i32), goal: (i32, i32, i32)) -> (i32, i32, i32) {
    use l2_bot_ops_core::town_nav::{
        self, FastRouteStep, Gate, Loc, RouteStep, PROGRESSIVE_SEGMENT_DISTANCE,
        PROGRESSIVE_SEGMENT_MIN_REMAINDER,
    };
    use l2_bot_travel_core::travel_ways;

    let from_loc = Loc::new(f64::from(from.0), f64::from(from.1), f64::from(from.2));
    let goal_loc = Loc::new(f64::from(goal.0), f64::from(goal.1), f64::from(goal.2));
    let to_gate = |town_idx: usize, entering: bool| -> Option<Gate> {
        let town_name = town_nav::TOWNS.get(town_idx)?.name;
        let idx = travel_ways::best_gate_idx(
            town_name,
            from_loc.loc_x,
            from_loc.loc_y,
            goal_loc.loc_x,
            goal_loc.loc_y,
            entering,
        );
        if idx < 0 {
            return None;
        }
        let spec = travel_ways::gates_for(town_name).get(idx as usize)?;
        Some(Gate {
            inside: Loc::new(spec.inside[0], spec.inside[1], spec.inside[2]),
            passage: Loc::new(spec.passage[0], spec.passage[1], spec.passage[2]),
            outside: Loc::new(spec.outside[0], spec.outside[1], spec.outside[2]),
        })
    };
    let resolve_step = |step: RouteStep, target_loc: Loc, gate: Option<Gate>| -> Loc {
        match step {
            RouteStep::Target => target_loc,
            RouteStep::GateInside => gate.map_or(target_loc, |g| g.inside),
            RouteStep::GatePassage => gate.map_or(target_loc, |g| g.passage),
            RouteStep::GateOutside => gate.map_or(target_loc, |g| g.outside),
            RouteStep::Point(pt) => pt,
        }
    };
    let mut step_loc = match town_nav::route_step_fast(from_loc, goal_loc) {
        FastRouteStep::NeedExitGate(fi) => {
            let gate = to_gate(fi, false);
            let raw = resolve_step(
                town_nav::route_step_with_towns(from_loc, goal_loc, Some(fi), None, gate),
                goal_loc,
                gate,
            );
            let d = flat_dist(from_loc.loc_x, from_loc.loc_y, raw.loc_x, raw.loc_y);
            if d > 1_500.0 {
                // Keep `raw` (the selected gate waypoint) when no better interior
                // street node exists; substituting `goal_loc` would cut across walls.
                if let Some(town) = town_nav::TOWNS.get(fi) {
                    resolve_step(
                        town_nav::choose_next_town_step(town, from_loc, raw),
                        raw,
                        gate,
                    )
                } else {
                    raw
                }
            } else {
                raw
            }
        }
        FastRouteStep::NeedEntryGate(ti) => {
            let gate = to_gate(ti, true);
            // From outside the town, step straight toward the entry gate (never
            // search interior walled street nodes); progressive_waypoint below
            // bounds long exterior approaches.
            resolve_step(
                town_nav::route_step_with_towns(from_loc, goal_loc, None, Some(ti), gate),
                goal_loc,
                gate,
            )
        }
        FastRouteStep::Point(pt) => pt,
        FastRouteStep::Target => goal_loc,
    };
    let step_dist = flat_dist(from_loc.loc_x, from_loc.loc_y, step_loc.loc_x, step_loc.loc_y);
    if step_dist > PROGRESSIVE_SEGMENT_DISTANCE + PROGRESSIVE_SEGMENT_MIN_REMAINDER {
        step_loc = town_nav::progressive_waypoint(from_loc, step_loc);
    }
    (
        step_loc.loc_x.round() as i32,
        step_loc.loc_y.round() as i32,
        step_loc.loc_z.round() as i32,
    )
}

/// Advances one gate step when a bot is already standing at a snapped gate
/// waypoint (within `nearest_walkable_point` diagonal radius + A* `goal_radius`
/// = `229u`, bounded at `240u`) so snapped gate waypoints never stall behind
/// `town_nav`'s tighter unsnapped gate-advancement radii (`80u` / `140u`).
fn next_gate_step_after_snapped(cur: (i32, i32, i32), goal: (i32, i32, i32)) -> Option<(i32, i32, i32)> {
    use l2_bot_ops_core::town_nav::{self, FastRouteStep, Loc};
    use l2_bot_travel_core::travel_ways;

    const SNAP_ADVANCE_RADIUS: f64 = 240.0;
    let from_loc = Loc::new(f64::from(cur.0), f64::from(cur.1), f64::from(cur.2));
    let goal_loc = Loc::new(f64::from(goal.0), f64::from(goal.1), f64::from(goal.2));
    let (town_idx, entering) = match town_nav::route_step_fast(from_loc, goal_loc) {
        FastRouteStep::NeedExitGate(fi) => (fi, false),
        FastRouteStep::NeedEntryGate(ti) => (ti, true),
        _ => return None,
    };
    let town_name = town_nav::TOWNS.get(town_idx)?.name;
    let gate_idx = travel_ways::best_gate_idx(
        town_name,
        from_loc.loc_x,
        from_loc.loc_y,
        goal_loc.loc_x,
        goal_loc.loc_y,
        entering,
    );
    if gate_idx < 0 {
        return None;
    }
    let spec = travel_ways::gates_for(town_name).get(gate_idx as usize)?;
    let ordered = if entering {
        [spec.outside, spec.passage, spec.inside]
    } else {
        [spec.inside, spec.passage, spec.outside]
    };
    // Match the closest gate waypoint within SNAP_ADVANCE_RADIUS and return the
    // strictly following step (or `goal` after the final step of the gate).
    let mut matched: Option<(usize, f64)> = None;
    for (i, pt) in ordered.iter().enumerate() {
        let d = flat_dist(from_loc.loc_x, from_loc.loc_y, pt[0], pt[1]);
        if d <= SNAP_ADVANCE_RADIUS && matched.is_none_or(|(_, best)| d < best) {
            matched = Some((i, d));
        }
    }
    let (step_idx, _) = matched?;
    let next = if step_idx + 1 < ordered.len() {
        let p = ordered[step_idx + 1];
        (p[0].round() as i32, p[1].round() as i32, p[2].round() as i32)
    } else {
        // Use progressive segmentation instead of validating a raw distant goal
        // straight-line when leaving the final gate waypoint.
        let wp = town_nav::progressive_waypoint(from_loc, goal_loc);
        (
            wp.loc_x.round() as i32,
            wp.loc_y.round() as i32,
            wp.loc_z.round() as i32,
        )
    };
    if flat_dist(f64::from(cur.0), f64::from(cur.1), f64::from(next.0), f64::from(next.1)) > 48.0 {
        Some(next)
    } else {
        None
    }
}

/// Shared handler for non-progressing segmented `GeodataResult` responses:
/// attempts to advance one snapped gate step (matching `Clear`/`NeedsRegion`/
/// `Blocked`) before falling back to `GEODATA_RETRY_BACKOFF_MS`.
#[allow(clippy::too_many_arguments)]
fn handle_non_progressing_segmented_bot(
    bot: &mut BotState,
    bot_id: i64,
    cur: (i32, i32, i32),
    goal: (i32, i32, i32),
    now_ms: i64,
    hot_run_speed: Option<f64>,
    gw: Option<&l2_geodata_core::GeodataWorld>,
    avail: &HashSet<(i32, i32)>,
    loaded: &HashSet<(i32, i32)>,
    barriers: Option<&crate::game_server::geodata::SharedDynamicBarriers>,
    geo_failed_until: &mut HashMap<i64, ((i32, i32, i32), i64)>,
) {
    if let Some(next_gate) = next_gate_step_after_snapped(cur, goal) {
        let seg = match gw {
            Some(w) => check_bot_segment_with_world(w, avail, loaded, barriers, cur, next_gate),
            None => SegmentCheck::Clear,
        };
        match seg {
            SegmentCheck::Clear => {
                geo_failed_until.remove(&bot_id);
                bot.target_x = next_gate.0;
                bot.target_y = next_gate.1;
                bot.target_z = next_gate.2;
                bot.route.clear();
                if next_gate != goal {
                    bot.route.push(goal);
                }
                start_bot_leg_with_speed(bot, now_ms, hot_run_speed);
                return;
            }
            SegmentCheck::NeedsRegion => {
                bot.move_from = cur;
                bot.move_started_ms = now_ms;
                bot.move_ends_ms = now_ms;
                reset_move_progress(bot, now_ms);
                return;
            }
            SegmentCheck::Blocked => {}
        }
    }
    geo_failed_until.insert(
        bot_id,
        (goal, now_ms.saturating_add(GEODATA_RETRY_BACKOFF_MS)),
    );
    hold_or_stop_bot(bot, now_ms);
}

fn check_bot_segment_with_world(
    geo_world: &l2_geodata_core::GeodataWorld,
    available_regions: &HashSet<(i32, i32)>,
    loaded_regions: &HashSet<(i32, i32)>,
    barriers: Option<&crate::game_server::geodata::SharedDynamicBarriers>,
    from: (i32, i32, i32),
    to: (i32, i32, i32),
) -> SegmentCheck {
    if geo_world.is_in_virtual_obstacle(to.0, to.1) {
        return SegmentCheck::Blocked;
    }
    if available_regions.is_empty() && loaded_regions.is_empty() {
        return SegmentCheck::Clear;
    }
    let start_key = (
        l2_geodata_core::region_x_of(from.0),
        l2_geodata_core::region_y_of(from.1),
    );
    let end_key = (
        l2_geodata_core::region_x_of(to.0),
        l2_geodata_core::region_y_of(to.1),
    );
    if (available_regions.contains(&start_key) && !loaded_regions.contains(&start_key))
        || (available_regions.contains(&end_key) && !loaded_regions.contains(&end_key))
    {
        return SegmentCheck::NeedsRegion;
    }
    if loaded_regions.contains(&end_key)
        && geo_world.stand_point_walkable(to.0, to.1, to.2, 128) == Some(false)
    {
        return SegmentCheck::Blocked;
    }
    let (garden_closed, siege_masks, clan_hall_closed_mask) = barriers.map_or((false, [0i32; crate::game_server::geodata::SIEGE_CASTLE_COUNT], 0u128), |b| b.snapshot());
    let barriers = l2_geodata_core::DynamicBarriers {
        garden_closed,
        siege_masks: &siege_masks,
        clan_hall_closed_mask,
    };
    match geo_world.walk_straight(
        f64::from(from.0),
        f64::from(from.1),
        f64::from(from.2),
        f64::from(to.0),
        f64::from(to.1),
        f64::from(to.2),
        barriers,
    ) {
        l2_geodata_core::WalkStraightOutcome::Result { reached: true, .. } => SegmentCheck::Clear,
        l2_geodata_core::WalkStraightOutcome::Result { reached: false, .. } => {
            SegmentCheck::Blocked
        }
        l2_geodata_core::WalkStraightOutcome::NeedRegion(rx, ry) => {
            if available_regions.contains(&(rx, ry)) {
                SegmentCheck::NeedsRegion
            } else {
                SegmentCheck::Clear
            }
        }
    }
}

enum PersistCmd {
    Upsert(Vec<BotLifeRow>),
    Barrier(std::sync::mpsc::SyncSender<()>),
}

#[derive(Default)]
pub(in crate::game_server) struct LivingWorld {
    pub initialized: bool,
    pub started_ms: i64,
    pub bots: Vec<BotState>,
    /// Bot actor visibility/AoI state (hot bots, cached views, retaliation).
    pub bot_visibility: BotVisibility,
    pub by_id: HashMap<i64, usize>,
    pub spots: Vec<BotSpot>,
    pub clans: Vec<SimClan>,
    pub parties: Vec<SimParty>,
    party_by_id: HashMap<String, usize>,
    bot_to_party: HashMap<i64, String>,
    party_meta: HashMap<String, SimPartyMeta>,
    pub market: Vec<MarketListing>,
    pub market_trades: u64,
    pub market_adena: i64,
    pub market_volume: u64,
    pub market_recent: Vec<Value>,
    pub market_by_item: HashMap<u32, (u64, u64, u64, String)>,
    #[cfg(test)]
    pub sieges: Vec<CastleState>,
    pub raid_bosses: Vec<RaidBossSim>,
    pub raid_fights: Vec<RaidFight>,
    pub events: Vec<Value>,
    pub next_wave_ms: i64,
    pub next_persist_ms: i64,
    pub next_clan_review_ms: i64,
    pub next_pvp_review_ms: i64,
    pvp_review_cursor: usize,
    pvp_rng_seq: u64,
    pub next_cwh_review_ms: i64,
    pub next_ch_review_ms: i64,
    pub next_enchant_review_ms: i64,
    enchant_review_cursor: usize,
    enchant_rng_seq: u64,
    pub next_cold_economy_review_ms: i64,
    cold_economy_cursor: usize,
    cold_loot_cursor: usize,
    pending_cold_loot: HashMap<i64, super::cold_economy::PendingColdKills>,
    cold_gear_catalog: Option<super::cold_economy::ColdGearCatalog>,
    pub next_cold_manor_review_ms: i64,
    cold_manor_cursor: usize,
    cold_manor_rng_seq: u64,
    pub next_cold_seven_signs_review_ms: i64,
    pub(super) cold_seven_signs_cursor: usize,
    pub(super) cold_epics: super::cold_epics::ColdEpicState,
    pub(super) cold_olympiad: super::cold_olympiad::ColdOlympiadState,
    pub next_siege_tick_ms: i64,
    #[cfg(test)]
    pub cleared_siege_registrations: Vec<u32>,
    /// Maps rallied defender `bot_id -> castle_id` while `bot.activity == "siege_defend"`.
    /// Keeps defender power castle-bound so multi-castle sieges never double-count bots.
    siege_defenders: HashMap<i64, u32>,
    pub next_raid_review_ms: i64,
    pub next_market_ms: i64,
    pub next_party_ms: i64,
    pub bot_seq: u64,
    pub party_seq: u32,
    pub revision: u64,
    pub last_tick_ms: i64,
    pending_spawns: Vec<PendingSpawn>,
    pending_rb_deletes: HashSet<u32>,
    pending_rb_saves: HashMap<u32, (i64, i64)>,
    geodata_tx: Option<std::sync::mpsc::SyncSender<GeodataRequest>>,
    geodata_rx: Option<std::sync::mpsc::Receiver<GeodataResult>>,
    available_geo_regions: HashSet<(i32, i32)>,
    pending_geo_bots: HashSet<i64>,
    geo_failed_until: HashMap<i64, ((i32, i32, i32), i64)>,
    castle_route_retry_after: HashMap<u32, i64>,
    castle_route_attempts: HashMap<u32, usize>,
    cwh_backoff_until_ms: HashMap<i64, i64>,
    ch_backoff_until_ms: HashMap<i64, i64>,
    tick_geo_world: Option<l2_geodata_core::GeodataWorld>,
    tick_geo_loaded: HashSet<(i32, i32)>,
    tick_geo_failed: HashSet<(i32, i32)>,
    tick_geo_ch_barriers_synced: bool,
    tick_geo_goe_barriers_synced: bool,
    persist_tx: Option<std::sync::mpsc::Sender<PersistCmd>>,
    shutdown_flushed: bool,
    pub(super) geodata_cache: Option<crate::game_server::geodata::SharedRegionCache>,
    pub(super) geodata_barriers: Option<crate::game_server::geodata::SharedDynamicBarriersHandle>,
    pub(super) shop_places: ShopPlacesRegistry,
    pub(super) crest_pack: super::bot_visuals::BotCrestPack,
    pub(super) clan_crest_cache: HashMap<i64, (i32, i64, i32)>,
}

fn hash64(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Finds a single valid opponent pair across level-sorted bot rosters within
/// `DEFAULT_MAX_LEVEL_GAP`, strictly bounded by `probes_left`.
fn find_bounded_level_match(
    bots: &[BotState],
    roster_a: &[usize],
    roster_b: &[usize],
    used: &HashSet<usize>,
    seq: u64,
    probes_left: &mut usize,
) -> Option<(usize, usize)> {
    if roster_a.is_empty() || roster_b.is_empty() || *probes_left == 0 {
        return None;
    }
    let len_a_u64 = u64::try_from(roster_a.len()).unwrap_or(1);
    let off_a = usize::try_from(seq % len_a_u64).unwrap_or(0);
    for ia in 0..roster_a.len() {
        if *probes_left == 0 {
            break;
        }
        let idx_a = roster_a[(off_a + ia) % roster_a.len()];
        if used.contains(&idx_a) {
            *probes_left = probes_left.saturating_sub(1);
            continue;
        }
        let level_a = bots[idx_a].level;
        let lo = level_a.saturating_sub(DEFAULT_MAX_LEVEL_GAP);
        let hi = level_a.saturating_add(DEFAULT_MAX_LEVEL_GAP);
        let start_b = roster_b.partition_point(|&i| bots[i].level < lo);
        let end_b = roster_b.partition_point(|&i| bots[i].level <= hi);
        if start_b >= end_b {
            *probes_left = probes_left.saturating_sub(1);
            continue;
        }
        let span = end_b - start_b;
        let span_u64 = u64::try_from(span).unwrap_or(1);
        let off_b = usize::try_from(seq.wrapping_mul(31).wrapping_add(7) % span_u64).unwrap_or(0);
        for ib in 0..span {
            if *probes_left == 0 {
                break;
            }
            *probes_left = probes_left.saturating_sub(1);
            let idx_b = roster_b[start_b + (off_b + ib) % span];
            if !used.contains(&idx_b) && idx_a != idx_b {
                return Some((idx_a, idx_b));
            }
        }
    }
    None
}

pub(super) fn preset_multiplier(preset: &str) -> f64 {
    let trimmed = preset.trim();
    if let Some(rest) = trimmed.strip_prefix('x') {
        if let Ok(v) = rest.parse::<f64>() {
            if v.is_finite() && v > 0.0 {
                return v;
            }
        }
    }
    1.0
}

fn territory_spot_coord(bounds: &[crate::data_loader::NpcTerritoryBound]) -> Option<(i32, i32, i32)> {
    let first = bounds.first()?;
    let z = l2_world_data::spawn::resolve_territory_spawn_z(first.max_z, None);
    let pick_if_valid = |x: i32, y: i32| {
        if x == 0 && y == 0 {
            None
        } else {
            Some((x, y, z))
        }
    };
    if bounds.len() < 3 {
        return pick_if_valid(first.loc_x, first.loc_y);
    }
    let mut sum_x: i64 = 0;
    let mut sum_y: i64 = 0;
    let mut min_x = first.loc_x;
    let mut max_x = first.loc_x;
    let mut min_y = first.loc_y;
    let mut max_y = first.loc_y;
    for b in bounds {
        sum_x += i64::from(b.loc_x);
        sum_y += i64::from(b.loc_y);
        min_x = min_x.min(b.loc_x);
        max_x = max_x.max(b.loc_x);
        min_y = min_y.min(b.loc_y);
        max_y = max_y.max(b.loc_y);
    }
    let count = bounds.len() as i64;
    let cx = (sum_x / count) as i32;
    let cy = (sum_y / count) as i32;
    if crate::game_server::npc_world::point_in_polygon(f64::from(cx), f64::from(cy), bounds) {
        if let Some(pt) = pick_if_valid(cx, cy) {
            return Some(pt);
        }
    }
    // Concave territory polygons can put the vertex centroid outside bounds;
    // probe a deterministic interior grid before falling back to a vertex.
    let span_x = i64::from(max_x) - i64::from(min_x);
    let span_y = i64::from(max_y) - i64::from(min_y);
    for gx in 1..=5i64 {
        for gy in 1..=5i64 {
            let px = (i64::from(min_x) + (span_x * gx) / 6) as i32;
            let py = (i64::from(min_y) + (span_y * gy) / 6) as i32;
            if crate::game_server::npc_world::point_in_polygon(f64::from(px), f64::from(py), bounds)
            {
                if let Some(pt) = pick_if_valid(px, py) {
                    return Some(pt);
                }
            }
        }
    }
    pick_if_valid(first.loc_x, first.loc_y)
}

fn build_spots(world: &LoadedWorldData) -> Vec<BotSpot> {
    let mut spots = Vec::new();
    for area in &world.npc_spawns {
        let mut territory_coord_cache: Option<Option<(i32, i32, i32)>> = None;
        for spawn in &area.spawns {
            let Some(tmpl) = world.npc_templates.get(&spawn.self_id) else {
                continue;
            };
            if !tmpl.is_attackable()
                || crate::game_server::npc_world::is_castle_default_teleporter(spawn.self_id)
                || tmpl.raid_boss
                || tmpl.level <= 0
                || !tmpl.exp.is_finite()
                || tmpl.exp <= 0.0
            {
                continue;
            }
            let (loc_x, loc_y, loc_z) = if let Some(coord) = spawn.coords.first() {
                (coord.loc_x, coord.loc_y, coord.loc_z)
            } else {
                let cached = *territory_coord_cache
                    .get_or_insert_with(|| territory_spot_coord(&area.bounds));
                let Some(pt) = cached else {
                    continue;
                };
                pt
            };
            // Cold bots hunt the same Strong Type-adjusted NPC values as the
            // hot-player path: apply the C4 level^2 factor (`calc_acquired_exp`)
            // once when building the spot so `mob_experience_rewards` receives
            // full base EXP rather than the raw per-level^2 coefficient.
            let max_hp_mul = tmpl.strong_type_max_hp_mul;
            spots.push(BotSpot {
                key: format!("native_spot_{}_{}", spawn.self_id, spots.len()),
                x: loc_x,
                y: loc_y,
                z: loc_z,
                npc_id: spawn.self_id,
                npc_name: tmpl.name.clone(),
                npc_level: f64::from(tmpl.level),
                npc_exp: calc_acquired_exp(tmpl.level, tmpl.exp) * max_hp_mul,
                npc_sp: tmpl.sp as f64 * max_hp_mul,
                npc_max_hp: tmpl.effective_max_hp(),
            });
        }
    }
    spots
}

fn is_mainland_spot(spot: &BotSpot) -> bool {
    let town = regional_town(f64::from(spot.x), f64::from(spot.y), f64::from(spot.z))
        .town
        .name;
    !is_starter_village(town)
}

fn home_town_for_region(region: &str) -> Option<&'static str> {
    match region {
        "human" => Some("Talking Island"),
        "elf" => Some("Elven Village"),
        "dark_elf" => Some("Dark Elven Village"),
        "orc" => Some("Orc Village"),
        "dwarf" => Some("Dwarven Village"),
        _ => None,
    }
}

fn spot_matches_home_region(spot: &BotSpot, home_region: &str) -> bool {
    let Some(expected_town) = home_town_for_region(home_region) else {
        return false;
    };
    let in_starter_circle = l2_bot_ops_core::leveling_routes::derive_starter_regions(
        f64::from(spot.x),
        f64::from(spot.y),
    )
    .first()
    .copied()
        == Some(home_region);
    if !in_starter_circle {
        return false;
    }
    regional_town(f64::from(spot.x), f64::from(spot.y), f64::from(spot.z))
        .town
        .name
        == expected_town
}

fn pick_spot(spots: &[BotSpot], level: i32, salt: u64) -> Option<&BotSpot> {
    pick_spot_for_region(spots, level, None, salt)
}

fn pick_spot_for_region<'a>(
    spots: &'a [BotSpot],
    level: i32,
    home_region: Option<&str>,
    salt: u64,
) -> Option<&'a BotSpot> {
    if spots.is_empty() {
        return None;
    }
    let level_f = level as f64;
    let band = if level < 10 { 3.0 } else { 4.0 };
    let scoped_region = home_region.filter(|r| level < 20 && home_town_for_region(r).is_some());
    let select_from_pool = |pool: &[&'a BotSpot]| -> Option<&'a BotSpot> {
        if pool.is_empty() {
            return None;
        }
        if level >= 20 {
            let mainland: Vec<&'a BotSpot> = pool
                .iter()
                .copied()
                .filter(|s| is_mainland_spot(s))
                .collect();
            if !mainland.is_empty() {
                let idx = usize::try_from(hash64(salt) % (mainland.len() as u64)).unwrap_or(0);
                return Some(mainland[idx]);
            }
        }
        Some(pool[(hash64(salt) % pool.len() as u64) as usize])
    };
    let candidates: Vec<&BotSpot> = spots
        .iter()
        .filter(|s| (s.npc_level - level_f).abs() <= band)
        .collect();
    if let Some(region) = scoped_region {
        let local_band: Vec<&BotSpot> = candidates
            .iter()
            .copied()
            .filter(|s| spot_matches_home_region(s, region))
            .collect();
        if let Some(spot) = select_from_pool(&local_band) {
            return Some(spot);
        }
    } else if let Some(spot) = select_from_pool(&candidates) {
        return Some(spot);
    }
    let near: Vec<&BotSpot> = spots
        .iter()
        .filter(|s| s.npc_level <= level_f + 8.0 && s.npc_level >= (level_f - 8.0).max(1.0))
        .collect();
    if let Some(region) = scoped_region {
        let local_near: Vec<&BotSpot> = near
            .iter()
            .copied()
            .filter(|s| spot_matches_home_region(s, region))
            .collect();
        if let Some(spot) = select_from_pool(&local_near) {
            return Some(spot);
        }
        let local_any: Vec<&BotSpot> = spots
            .iter()
            .filter(|s| s.npc_level <= 20.0 && spot_matches_home_region(s, region))
            .collect();
        if let Some(spot) = select_from_pool(&local_any) {
            return Some(spot);
        }
    } else if let Some(spot) = select_from_pool(&near) {
        return Some(spot);
    }
    if let Some(spot) = select_from_pool(&candidates) {
        return Some(spot);
    }
    if let Some(spot) = select_from_pool(&near) {
        return Some(spot);
    }
    Some(&spots[(hash64(salt) % spots.len() as u64) as usize])
}

fn base_dps(level: i32, role: &str) -> f64 {
    let lv = f64::from(level.max(1));
    let mult = match role {
        "mage" | "buffer" | "healer" => 0.85,
        "dagger" | "archer" => 1.15,
        _ => 1.0,
    };
    (8.0 + lv * 3.0) * mult
}

fn class_is_mage(class_id: u32) -> bool {
    matches!(class_id, 10 | 25 | 38 | 49)
}

use crate::data_loader::FIRST_PROFESSION_OPTIONS;

fn first_profession_options(class_id: u32) -> &'static [u32] {
    FIRST_PROFESSION_OPTIONS
        .iter()
        .find(|(id, _)| *id == class_id)
        .map_or(&[], |(_, options)| *options)
}

/// JS BotClassProgression.stableNumber: FNV-1a 32-bit over the seed string
/// followed by the same avalanche finalizer.
fn stable_branch_hash(value: &str) -> u32 {
    let mut hash: u32 = 2_166_136_261;
    for byte in value.as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    hash = (hash ^ (hash >> 16)).wrapping_mul(2_246_822_507);
    hash = (hash ^ (hash >> 13)).wrapping_mul(3_266_489_909);
    hash ^ (hash >> 16)
}

/// Deterministic branch index matching BotClassProgression.pick(options, seed, stage, classId).
fn profession_pick_index(seed: i64, stage: &str, class_id: u32, len: usize) -> usize {
    let branch_seed = format!("{seed}:{stage}:{class_id}");
    (stable_branch_hash(&branch_seed) as usize) % len
}

/// Next C4 profession for class_id at level, mirroring
/// BotClassProgression.nextClass: first profession at Lv20, second at Lv40,
/// and the class's third-profession route at Lv76.
fn next_profession_class(class_id: u32, level: i32, seed: i64) -> Option<u32> {
    let level = level.max(1);
    if level >= 20 {
        let options = first_profession_options(class_id);
        if !options.is_empty() {
            return Some(options[profession_pick_index(seed, "first", class_id, options.len())]);
        }
    }
    if level >= 40 {
        let options = l2_bot_ops_core::bot_roles::second_prof_options(i64::from(class_id));
        if !options.is_empty() {
            return Some(options[profession_pick_index(seed, "second", class_id, options.len())] as u32);
        }
    }
    if level >= 76 {
        // thirdClasses insertion order is ascending class id; ROUTES is in the
        // same order and each second class has exactly one third-class child.
        if let Some(route) = l2_quest_core::third_profession::ROUTES
            .iter()
            .find(|route| route.parent_class_id == class_id as i32)
        {
            return Some(route.class_id as u32);
        }
    }
    None
}

/// Walk every profession threshold already passed (Lv20/Lv40/Lv76), returning
/// the resolved final C4 class id. Matches BotClassProgression.plan.
pub(super) fn resolve_profession_class(class_id: u32, level: i32, seed: i64) -> u32 {
    let mut current = class_id;
    for _ in 0..3 {
        match next_profession_class(current, level, seed) {
            Some(next) if next != current => current = next,
            _ => break,
        }
    }
    current
}

pub(super) use crate::data_loader::class_lineage;

fn region_town_for_race(race: i32) -> &'static str {
    match race {
        0 => "Talking Island",
        1 => "Elven Village",
        2 => "Dark Elven Village",
        3 => "Orc Village",
        4 => "Dwarven Village",
        _ => "Talking Island",
    }
}

fn spawn_point_for(world: &LoadedWorldData, class_id: u32, race: i32, salt: u64) -> (i32, i32, i32) {
    if let Some(points) = world.class_spawns.get(&class_id) {
        if !points.is_empty() {
            let p = &points[(hash64(salt) % points.len() as u64) as usize];
            let ox = (hash64(salt ^ 0x51) % 301) as i32 - 150;
            let oy = (hash64(salt ^ 0xa7) % 301) as i32 - 150;
            return (p.loc_x + ox, p.loc_y + oy, p.loc_z);
        }
    }
    let town = region_town_for_race(race);
    let t = l2_bot_ops_core::leveling_routes::TOWNS
        .iter()
        .find(|t| t.name == town)
        .unwrap_or(&l2_bot_ops_core::leveling_routes::TOWNS[0]);
    (t.loc_x as i32, t.loc_y as i32, t.loc_z as i32)
}

fn held_store_town(bot: &BotState) -> Option<&str> {
    bot.extra_stats
        .get("storeTown")
        .and_then(|v| v.get("town"))
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
}

/// Returns `(town, is_station_trader)` so station traders assigned to
/// Dion/Gludio/etc. persist `storeTown` and are not evicted by tier migration.
fn select_merchant_market_town(
    seed: u64,
    level: i32,
    karma: i32,
    origin_xy: (f64, f64),
) -> (String, bool) {
    if karma > 0 {
        return (
            l2_bot_economy_core::market_town_policy::KARMA_TOWN_NAME.to_string(),
            false,
        );
    }
    if level >= 20 && seed.is_multiple_of(5) {
        let seat_idx = ((seed / 5) as usize) % STATION_TRADER_SEATS.len();
        return (STATION_TRADER_SEATS[seat_idx].town.to_string(), true);
    }
    // Route half of starter/non-karma merchants (< Lv 20) to Giran (central world trade hub)
    // so fresh worlds immediately populate all four Giran plaza quadrants while keeping
    // the other half (including non-dwarf merchants whose seq is always divisible by 12)
    // in their race's own starter village plaza.
    if level < 20 && (hash64(seed ^ 0x4749_5241) & 1) == 0 && find_plaza("Giran").is_some() {
        return ("Giran".to_string(), true);
    }
    (
        target_town_for_bot(
            (seed & (i64::MAX as u64)) as i64,
            level,
            karma,
            None,
            Some(origin_xy),
        ),
        false,
    )
}

fn sync_bot_spot_location(bot: &mut BotState, spot: &BotSpot, relocate_cold: bool) {
    bot.spot_id = spot.key.clone();
    bot.spot_x = spot.x;
    bot.spot_y = spot.y;
    bot.spot_z = spot.z;
    bot.mob_id = spot.npc_id;
    bot.mob_name = spot.npc_name.clone();
    bot.mob_level = spot.npc_level;
    bot.mob_exp = spot.npc_exp;
    bot.mob_sp = spot.npc_sp;
    bot.mob_max_hp = spot.npc_max_hp;
    bot.target_x = spot.x;
    bot.target_y = spot.y;
    bot.target_z = spot.z;
    let should_relocate = relocate_cold
        && bot.phase == "cold"
        && !is_non_hunting_town_activity(&bot.activity)
        && !bot.dead
        && bot.activity != "dead"
        && !is_siege_activity(&bot.activity)
        && bot.activity != "party_companion"
        && bot.observing_raid.is_none()
        && !l2_world_data::restart::closes_towns(bot.karma);
    if should_relocate {
        let spot_region = l2_bot_ops_core::leveling_routes::regional_town(
            f64::from(spot.x),
            f64::from(spot.y),
            f64::from(spot.z),
        )
        .town
        .name
        .to_string();
        bot.loc_x = spot.x;
        bot.loc_y = spot.y;
        bot.loc_z = spot.z;
        bot.move_from = (spot.x, spot.y, spot.z);
        bot.move_progress_loc = (spot.x, spot.y, spot.z);
        bot.current_region = spot_region.clone();
        bot.town = spot_region;
    } else if bot.current_region.is_empty() || bot.current_region == "unknown" {
        let cur_region = l2_bot_ops_core::leveling_routes::regional_town(
            f64::from(bot.loc_x),
            f64::from(bot.loc_y),
            f64::from(bot.loc_z),
        )
        .town
        .name
        .to_string();
        bot.current_region = cur_region;
    }
}

#[derive(Clone, Debug)]
struct SharedSpotSpec {
    spot_id: String,
    spot_x: i32,
    spot_y: i32,
    spot_z: i32,
    mob_id: u32,
    mob_name: String,
    mob_level: f64,
    mob_exp: f64,
    mob_sp: f64,
    mob_max_hp: f64,
    anchor: (i32, i32, i32),
}

impl SharedSpotSpec {
    fn from_bot_spot(spot: &BotSpot) -> Self {
        Self {
            spot_id: spot.key.clone(),
            spot_x: spot.x,
            spot_y: spot.y,
            spot_z: spot.z,
            mob_id: spot.npc_id,
            mob_name: spot.npc_name.clone(),
            mob_level: spot.npc_level,
            mob_exp: spot.npc_exp,
            mob_sp: spot.npc_sp,
            mob_max_hp: spot.npc_max_hp,
            anchor: (spot.x, spot.y, spot.z),
        }
    }

    fn from_bot(bot: &BotState, anchor: (i32, i32, i32)) -> Self {
        Self {
            spot_id: bot.spot_id.clone(),
            spot_x: anchor.0,
            spot_y: anchor.1,
            spot_z: anchor.2,
            mob_id: bot.mob_id,
            mob_name: bot.mob_name.clone(),
            mob_level: bot.mob_level,
            mob_exp: bot.mob_exp,
            mob_sp: bot.mob_sp,
            mob_max_hp: bot.mob_max_hp,
            anchor,
        }
    }
}

#[inline]
fn is_party_retaining_activity(activity: &str) -> bool {
    matches!(
        activity,
        "hunting" | "town" | "unload" | "supply" | "shopping" | "resting" | "traveling"
    )
}

#[inline]
fn is_party_slot_retained(bot: &BotState) -> bool {
    is_party_retaining_activity(&bot.activity)
        && !is_seated_bot(bot)
        && bot.merchant_title.is_none()
}

fn bot_preferred_anchor(bot: &BotState) -> (i32, i32, i32) {
    if bot.activity == "hunting" && !bot.dead {
        let loc = (bot.loc_x, bot.loc_y, bot.loc_z);
        let spot = (bot.spot_x, bot.spot_y, bot.spot_z);
        if loc == (0, 0, 0) && spot != (0, 0, 0) {
            spot
        } else {
            loc
        }
    } else {
        (bot.spot_x, bot.spot_y, bot.spot_z)
    }
}

fn select_party_leader_id(
    bots: &[BotState],
    by_id: &HashMap<i64, usize>,
    members: &[i64],
) -> Option<i64> {
    if members.is_empty() {
        return None;
    }
    let mut positions: Vec<usize> = Vec::with_capacity(members.len());
    let mut candidates: Vec<LeaderCandidate> = Vec::with_capacity(members.len());
    let collect = |only_hunting: bool, out_pos: &mut Vec<usize>, out_cands: &mut Vec<LeaderCandidate>| {
        out_pos.clear();
        out_cands.clear();
        for (pos, mid) in members.iter().enumerate() {
            let Some(&bidx) = by_id.get(mid) else {
                continue;
            };
            let b = &bots[bidx];
            if !is_party_slot_retained(b) {
                continue;
            }
            if only_hunting && (b.activity != "hunting" || b.dead) {
                continue;
            }
            out_pos.push(pos);
            out_cands.push(LeaderCandidate {
                is_spoiler: b.role.eq_ignore_ascii_case("spoiler"),
                explicit_role: (!b.role.is_empty()).then(|| b.role.clone()),
                level: f64::from(b.level.max(1)),
                character_id: b.id as f64,
            });
        }
    };
    collect(true, &mut positions, &mut candidates);
    if candidates.is_empty() {
        collect(false, &mut positions, &mut candidates);
    }
    let chosen = comp_choose_leader(&candidates)?;
    members.get(positions[chosen]).copied()
}

fn derive_party_meta(
    bots: &[BotState],
    by_id: &HashMap<i64, usize>,
    spots: &[BotSpot],
    members: &[i64],
    leader_id: i64,
) -> SimPartyMeta {
    let source = by_id
        .get(&leader_id)
        .and_then(|&idx| bots.get(idx))
        .filter(|b| b.activity == "hunting" && !b.dead && !b.spot_id.is_empty())
        .or_else(|| {
            members.iter().find_map(|id| {
                let b = bots.get(*by_id.get(id)?)?;
                (b.activity == "hunting" && !b.dead && !b.spot_id.is_empty()).then_some(b)
            })
        })
        .or_else(|| by_id.get(&leader_id).and_then(|&idx| bots.get(idx)));
    let Some(src) = source else {
        return SimPartyMeta {
            leader_id,
            spot_id: String::new(),
            anchor: (0, 0, 0),
            loot_cursor: 0,
        };
    };
    let mut anchor = bot_preferred_anchor(src);
    if anchor == (0, 0, 0) && !src.spot_id.is_empty() {
        if let Some(s) = spots.iter().find(|sp| sp.key == src.spot_id) {
            anchor = (s.x, s.y, s.z);
        }
    }
    SimPartyMeta {
        leader_id,
        spot_id: src.spot_id.clone(),
        anchor,
        loot_cursor: 0,
    }
}

const PARTY_CO_PROMOTION_RANGE_SQ: f64 = 1_500.0 * 1_500.0;

#[inline]
fn is_party_copromote_eligible(bot: &BotState) -> bool {
    !bot.dead
        && bot.activity != "dead"
        && bot.activity != "party_companion"
        && !is_non_hunting_town_activity(&bot.activity)
        && !is_seated_bot(bot)
        && bot.merchant_title.is_none()
        && bot.party_id.is_some()
}

fn sync_bot_to_shared_spot(
    bot: &mut BotState,
    spec: &SharedSpotSpec,
    relocate_cold: bool,
    hot_move_owned: bool,
    now_ms: i64,
) {
    if is_non_hunting_town_activity(&bot.activity)
        || bot.dead
        || bot.activity == "dead"
        || is_siege_activity(&bot.activity)
        || bot.activity == "party_companion"
        || bot.observing_raid.is_some()
    {
        return;
    }
    if !spec.spot_id.is_empty() {
        bot.spot_id = spec.spot_id.clone();
    }
    bot.spot_x = spec.spot_x;
    bot.spot_y = spec.spot_y;
    bot.spot_z = spec.spot_z;
    if spec.mob_id != 0 {
        bot.mob_id = spec.mob_id;
        bot.mob_name = spec.mob_name.clone();
        bot.mob_level = spec.mob_level;
        bot.mob_exp = spec.mob_exp;
        bot.mob_sp = spec.mob_sp;
        bot.mob_max_hp = spec.mob_max_hp;
    }
    if hot_move_owned || spec.anchor == (0, 0, 0) {
        return;
    }
    bot.target_x = spec.anchor.0;
    bot.target_y = spec.anchor.1;
    bot.target_z = spec.anchor.2;
    let should_relocate =
        relocate_cold && bot.phase == "cold" && !l2_world_data::restart::closes_towns(bot.karma);
    if should_relocate {
        let spot_region = l2_bot_ops_core::leveling_routes::regional_town(
            f64::from(spec.anchor.0),
            f64::from(spec.anchor.1),
            f64::from(spec.anchor.2),
        )
        .town
        .name
        .to_string();
        bot.loc_x = spec.anchor.0;
        bot.loc_y = spec.anchor.1;
        bot.loc_z = spec.anchor.2;
        bot.move_from = spec.anchor;
        bot.move_started_ms = now_ms;
        bot.move_ends_ms = now_ms;
        bot.route.clear();
        reset_move_progress(bot, now_ms);
        bot.current_region = spot_region.clone();
        bot.town = spot_region;
    } else if bot.current_region.is_empty() || bot.current_region == "unknown" {
        let cur_region = l2_bot_ops_core::leveling_routes::regional_town(
            f64::from(bot.loc_x),
            f64::from(bot.loc_y),
            f64::from(bot.loc_z),
        )
        .town
        .name
        .to_string();
        bot.current_region = cur_region;
    }
}

fn apply_spot(bot: &mut BotState, spots: &[BotSpot], salt: u64, relocate_cold: bool) {
    if let Some(spot) =
        pick_spot_for_region(spots, bot.level, Some(bot.home_region.as_str()), salt)
    {
        sync_bot_spot_location(bot, spot, relocate_cold);
    }
}

pub(super) fn ensure_town_shop_places(
    shop_places: &mut ShopPlacesRegistry,
    town: &str,
    geodata_cache: Option<&crate::game_server::geodata::SharedRegionCache>,
) {
    if shop_places.is_town_built(town) {
        return;
    }
    let Some(plaza) = find_plaza(town) else {
        return;
    };
    let raw_xy = candidates_for_town(town);
    // Always construct a GeodataWorld with static virtual obstacles, then attach
    // any cached .l2j regions covering this plaza.
    let mut tmp_geo = l2_geodata_core::GeodataWorld::new();
    crate::game_server::geodata::register_default_virtual_obstacles(&mut tmp_geo);
    if let Some(cache) = geodata_cache {
        let mut needed: HashSet<(i32, i32)> = HashSet::new();
        for pair in raw_xy.chunks_exact(2) {
            needed.insert((
                l2_geodata_core::region_x_of(pair[0]),
                l2_geodata_core::region_y_of(pair[1]),
            ));
        }
        let regions: Vec<((i32, i32), Arc<l2_geodata_core::RegionData>)> = match cache.lock() {
            Ok(map) => needed
                .into_iter()
                .filter_map(|key| map.get(&key).map(|r| (key, Arc::clone(r))))
                .collect(),
            Err(err) => {
                eprintln!("[shop-places] failed to lock geodata cache for {town}: {err}");
                Vec::new()
            }
        };
        for ((rx, ry), region) in regions {
            if let Err(err) = tmp_geo.register_shared_region(rx, ry, region) {
                eprintln!("[shop-places] failed to register region ({rx}_{ry}) for {town}: {err}");
            }
        }
    }
    let mut xyz = Vec::with_capacity((raw_xy.len() / 2) * 3);
    for pair in raw_xy.chunks_exact(2) {
        let x = pair[0];
        let y = pair[1];
        let mut z = plaza.loc_z;
        if tmp_geo.stand_point_walkable(x, y, plaza.loc_z, 128) == Some(false) {
            continue;
        }
        if let Some(fz) = tmp_geo.floor_z(x, y, plaza.loc_z) {
            z = fz;
        }
        xyz.push(x);
        xyz.push(y);
        xyz.push(z);
    }
    if let Err(err) = shop_places.init_town(town, &xyz) {
        eprintln!("[shop-places] failed to initialize plaza slots for {town}: {err}");
    }
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn make_bot(
    world: &LoadedWorldData,
    spots: &[BotSpot],
    store: &Arc<Mutex<WorldStore>>,
    seq: u64,
    region: &str,
    local_index: u64,
    level_hint: Option<i32>,
    now_ms: i64,
    max_level: u32,
) -> Option<BotState> {
    make_bot_with_class(
        world,
        spots,
        store,
        seq,
        region,
        local_index,
        level_hint,
        now_ms,
        max_level,
        None,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn make_bot_with_class(
    world: &LoadedWorldData,
    spots: &[BotSpot],
    store: &Arc<Mutex<WorldStore>>,
    seq: u64,
    region: &str,
    local_index: u64,
    level_hint: Option<i32>,
    now_ms: i64,
    max_level: u32,
    class_id_override: Option<u32>,
    shop_places: Option<&mut ShopPlacesRegistry>,
    geodata_cache: Option<&crate::game_server::geodata::SharedRegionCache>,
) -> Option<BotState> {
    let base = base_for_index(local_index as f64, &format!("bot_{seq}"), Some(region))?;
    let base_class_id = class_id_override.unwrap_or(base.class_id.max(0) as u32);
    let race = if class_id_override.is_some() {
        region_and_race_for_base_class(base_class_id).1
    } else {
        base.race
    };
    let is_dwarf = race == 4;
    let level = level_hint
        .unwrap_or_else(|| 1 + (hash64(seq) % 8) as i32)
        .clamp(1, max_level.max(1) as i32);
    // Resolve 1st/2nd/3rd professions for freshly seeded high-level bots immediately.
    let class_id = resolve_profession_class(base_class_id, level, seq as i64);
    let role = infer_role(&ActorRoleInput {
        class_id: Some(i64::from(class_id)),
        level: None,
        bot_character_id: Some(seq as i64),
    })
    .to_string();
    let service_crafter = is_dwarf && matches!(role.as_str(), "crafter" | "spoiler" | "vendor");
    let name_base = BotNameBase {
        class_id: f64::from(class_id),
        race_is_dwarf: is_dwarf,
        role_lower: role.as_str(),
        service_crafter,
    };
    // Match JS GeneratedColdSeeder: a bot at level L starts with the cumulative
    // EXP threshold for L, so ProgressionCap levelForExperience preserves L.
    let baseline_exp = world
        .static_world
        .experience()
        .exp_for_level(level.max(1) as u32)
        .unwrap_or(0) as i64;
    let (max_hp, max_mp, _) = world.vitals_for(class_id, level.max(1) as u32);
    let spawn = spawn_point_for(world, class_id, race, seq);
    let town = l2_bot_ops_core::leveling_routes::regional_town(
        f64::from(spawn.0),
        f64::from(spawn.1),
        f64::from(spawn.2),
    )
    .town
    .name
    .to_string();
    let account = format!("bot_pop_{seq}");
    let mut chosen = None;
    for attempt in 0..64u64 {
        let seed = seq as f64 + (attempt as f64) * 7919.0 + 1.0;
        let candidate = name_for(seed, Some(&name_base));
        let taken = store
            .lock()
            .ok()
            .map(|st| st.character_name_taken(&candidate))
            .unwrap_or(true);
        if !taken {
            chosen = Some(candidate);
            break;
        }
    }
    let name = chosen?;
    let mut bot = BotState {
        id: 0,
        account: account.clone(),
        name: name.clone(),
        class_id,
        race,
        sex: base.sex as i32,
        level,
        exp: baseline_exp,
        sp: 0,
        adena: 0,
        hp: max_hp,
        max_hp,
        mp: max_mp,
        max_mp,
        home_region: region.to_string(),
        current_region: town.clone(),
        spot_id: String::new(),
        spot_x: spawn.0,
        spot_y: spawn.1,
        spot_z: spawn.2,
        mob_id: 0,
        mob_name: String::new(),
        mob_level: 1.0,
        mob_exp: 0.0,
        mob_sp: 0.0,
        mob_max_hp: 1.0,
        activity: "hunting".to_string(),
        phase: "cold".to_string(),
        role: role.clone(),
        loc_x: spawn.0,
        loc_y: spawn.1,
        loc_z: spawn.2,
        target_x: spawn.0,
        target_y: spawn.1,
        target_z: spawn.2,
        kill_progress: 0.0,
        next_resolve_ms: now_ms + (hash64(seq) % 5_000) as i64,
        last_resolved_ms: now_ms,
        activity_started_ms: now_ms,
        clan_id: 0,
        karma: 0,
        pvp: 0,
        party_id: None,
        dead: false,
        respawn_at_ms: 0,
        kills: 0,
        deaths: 0,
        town: town.clone(),
        merchant_title: None,
        market_stock: None,
        market_revision: 1,
        move_started_ms: now_ms,
        move_ends_ms: now_ms,
        move_from: spawn,
        move_progress_sample_ms: now_ms,
        move_progress_loc: spawn,
        move_stalled_samples: 0,
        observing_raid: None,
        route: Vec::new(),
        next_ambient_move_ms: now_ms,
        needs_geo_snap: false,
        geo_snap_epoch: 0,
        extra_stats: serde_json::Map::new(),
        afk_shop: None,
        afk_shop_backoff_until_ms: 0,
    };
    // Keep freshly created Lv1 bots at their race's canonical C4 starting temple
    // (with a nearby home-region spot assigned) so fresh Lv1 players meet peers
    // right at spawn; Lv2+ hunters relocate onto their home-region hunting spot.
    let relocate_cold = bot.level > 1;
    apply_spot(&mut bot, spots, seq ^ 0x9e37, relocate_cold);
    // Merchants: ~1/3 of dwarves and ~1/12 of non-dwarves run an AFK store in
    // town; the remaining dwarves hunt, level, and advance into 1st/2nd professions.
    let merchant = if is_dwarf {
        seq.is_multiple_of(3)
    } else {
        seq.is_multiple_of(12)
    };
    let mut temp_shop_key: Option<String> = None;
    let mut shop_places = shop_places;
    let mut seated_town = town;
    if merchant {
        let (target_town, is_station_trader) = select_merchant_market_town(
            seq,
            bot.level,
            bot.karma,
            (f64::from(spawn.0), f64::from(spawn.1)),
        );
        let fallback_slice: &[&str] = if l2_world_data::restart::closes_towns(bot.karma) {
            &[l2_bot_economy_core::market_town_policy::KARMA_TOWN_NAME]
        } else if is_station_trader {
            &[target_town.as_str()]
        } else {
            &[target_town.as_str(), "Giran", "Dion", "Gludio"]
        };
        let mut seated: Option<(String, l2_bot_ops_core::shop_places::Loc3)> = None;
        for &cand in fallback_slice {
            if find_plaza(cand).is_none() {
                continue;
            }
            let slot = if let Some(reg) = shop_places.as_deref_mut() {
                ensure_town_shop_places(reg, cand, geodata_cache);
                let owner = format!("spawn:{seq}");
                let taken = reg.take(cand, &owner);
                if taken.is_some() {
                    temp_shop_key = Some(owner);
                }
                taken
            } else {
                let mut tmp = ShopPlacesRegistry::new();
                ensure_town_shop_places(&mut tmp, cand, geodata_cache);
                tmp.take(cand, &format!("spawn:{seq}"))
            };
            if let Some(loc) = slot {
                seated = Some((cand.to_string(), loc));
                break;
            }
        }
        if let Some((cand_town, loc)) = seated {
            bot.activity = "merchant".to_string();
            bot.town = cand_town.clone();
            bot.current_region = cand_town.clone();
            seated_town = cand_town.clone();
            if is_station_trader {
                bot.extra_stats
                    .insert("storeTown".to_string(), json!({ "town": cand_town }));
            }
            bot.loc_x = loc.loc_x;
            bot.loc_y = loc.loc_y;
            bot.loc_z = loc.loc_z;
            bot.spot_x = loc.loc_x;
            bot.spot_y = loc.loc_y;
            bot.spot_z = loc.loc_z;
            bot.target_x = loc.loc_x;
            bot.target_y = loc.loc_y;
            bot.target_z = loc.loc_z;
            bot.move_from = (loc.loc_x, loc.loc_y, loc.loc_z);
            bot.move_progress_loc = (loc.loc_x, loc.loc_y, loc.loc_z);
        } else if let Some(town_def) = l2_bot_ops_core::leveling_routes::TOWNS
            .iter()
            .find(|t| t.name == target_town)
        {
            bot.activity = "merchant".to_string();
            bot.town = target_town.clone();
            bot.current_region = target_town.clone();
            seated_town = target_town.clone();
            if is_station_trader {
                bot.extra_stats
                    .insert("storeTown".to_string(), json!({ "town": target_town }));
            }
            bot.loc_x = town_def.loc_x as i32;
            bot.loc_y = town_def.loc_y as i32;
            bot.loc_z = town_def.loc_z as i32;
            bot.spot_x = bot.loc_x;
            bot.spot_y = bot.loc_y;
            bot.spot_z = bot.loc_z;
            bot.target_x = bot.loc_x;
            bot.target_y = bot.loc_y;
            bot.target_z = bot.loc_z;
            bot.move_from = (bot.loc_x, bot.loc_y, bot.loc_z);
            bot.move_progress_loc = (bot.loc_x, bot.loc_y, bot.loc_z);
        }
    }
    let created = store.lock().ok().and_then(|mut st| {
        st.create_bot_character(
            &account,
            &name,
            bot.race,
            bot.sex,
            bot.class_id as i32,
            bot.level,
            (bot.loc_x, bot.loc_y, bot.loc_z),
            bot.hp,
            bot.max_hp,
            bot.mp,
            bot.max_mp,
        )
        .ok()
    });
    let Some(id) = created else {
        if let (Some(reg), Some(key)) = (shop_places, temp_shop_key.as_deref()) {
            reg.release(key);
        }
        return None;
    };
    if let (Some(reg), Some(key)) = (shop_places, temp_shop_key.as_deref()) {
        reg.release(key);
        reg.occupy(
            &format!("bot:{id}"),
            &seated_town,
            f64::from(bot.loc_x),
            f64::from(bot.loc_y),
        );
    }
    bot.id = id;
    if bot.activity == "merchant" {
        bot.merchant_title = Some(market_item_for_bot(id).1.to_string());
    }
    // Native-created bots get starter gear at Lv 1–19 and canonical C4
    // grade-appropriate equipment at Lv 20+ persisted so their CharInfo
    // carries real C4 display gear.
    provision_bot_starter_gear(world, store, id, bot.class_id, bot.level);
    Some(bot)
}

/// Persists a bot's starter or level-appropriate C4 grade gear (equipped where
/// the loadout says so), mirroring player character equipment rules.
fn provision_bot_starter_gear(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    character_id: i64,
    class_id: u32,
    level: i32,
) {
    let specs = super::bot_visibility::bot_grade_gear_specs(world, class_id, level);
    if specs.is_empty() {
        return;
    }
    let has_two_handed = specs.iter().any(|spec| {
        spec.equipped
            && world
                .item_wire
                .get(&spec.self_id)
                .is_some_and(|w| w.slot == 14)
            && world
                .static_world
                .get_item_meta(spec.self_id)
                .is_some_and(|m| m.kind.starts_with("Weapon."))
    });
    let Ok(mut st) = store.lock() else {
        return;
    };
    let mut equip: Vec<EquipStateChange> = Vec::new();
    for spec in specs {
        let wire = world.item_wire.get(&spec.self_id);
        let slot = wire.map(|w| w.slot as i32).unwrap_or(0);
        let stackable = wire.map(|w| w.stackable).unwrap_or(false);
        let name = wire
            .map(|w| w.name.clone())
            .unwrap_or_else(|| spec.name.clone());
        let Ok(created) = st.add_item(
            character_id,
            AddItemSpec {
                self_id: spec.self_id,
                name,
                amount: spec.amount,
                enchant: 0,
                slot: 0,
                stackable,
            },
        ) else {
            continue;
        };
        if spec.equipped && !(has_two_handed && slot == 8) {
            if let Some(item) = created.first() {
                equip.push(EquipStateChange {
                    item_id: item.id,
                    equipped: true,
                    slot,
                });
            }
        }
    }
    if !equip.is_empty() {
        let _ = st.apply_equip_changes(character_id, &equip);
    }
}

/// Remaining AFK store stock for a merchant bot: the mutable remaining count
/// once a sale happened, otherwise the deterministic per-bot opening stock.
pub(super) fn market_stock_for_bot(bot: &BotState) -> i64 {
    bot.market_stock
        .unwrap_or_else(|| 20 + (hash64(bot.id as u64 ^ 0x1234) % 80) as i64)
        .max(0)
}

/// Deterministic market item for a bot merchant, derived from its character id
/// so the advertised store title and the listing always describe the same item.
fn market_item_for_bot(bot_id: i64) -> (u32, &'static str) {
    MARKET_ITEMS[(hash64(bot_id as u64) % MARKET_ITEMS.len() as u64) as usize]
}

/// Resets a bot's cold-resolution window so dead time never catches up in one
/// burst after a death/revive transition.
pub(super) fn reset_bot_resolve_window(bot: &mut BotState, now_ms: i64) {
    bot.last_resolved_ms = now_ms;
    bot.next_resolve_ms = now_ms.saturating_add(RESOLVE_MS);
}

/// Deterministic AFK market listing for a merchant bot, shared by the
/// periodic market rebuild and the player-facing bot store window.
pub(super) fn market_listing_for_bot(
    world: &LoadedWorldData,
    bot: &BotState,
) -> Option<MarketListing> {
    if let Some(shop) = &bot.afk_shop {
        if shop.store_type != 1 {
            return None;
        }
        let line = shop.lines.iter().find(|l| l.count > 0 && l.price > 0)?;
        let town = if is_valid_town(&bot.town) {
            bot.town.clone()
        } else {
            "Giran".to_string()
        };
        return Some(MarketListing {
            id: bot.id,
            afk_line_id: Some(line.id),
            source: MARKET_SOURCE_AFK_TRADE,
            owner_id: bot.id,
            owner_name: bot.name.clone(),
            self_id: line.self_id,
            name: line.name.clone(),
            count: line.count,
            price: line.price,
            enchant: line.enchant.max(0),
            town,
            store_type: 1,
            loc_x: bot.loc_x,
            loc_y: bot.loc_y,
            loc_z: bot.loc_z,
        });
    }
    bot.merchant_title.as_ref()?;
    let stock = market_stock_for_bot(bot);
    if stock <= 0 {
        return None;
    }
    let (self_id, name) = market_item_for_bot(bot.id);
    let base_price = world
        .static_world
        .get_item(self_id)
        .map(|it| it.price)
        .unwrap_or(100.0)
        .max(1.0);
    let jitter = 0.9 + (hash64(bot.id as u64 ^ 0x5A5A) % 21) as f64 / 100.0;
    let price = (npc_buy_price(base_price * jitter).round() as i64).max(1);
    let town = if is_valid_town(&bot.town) {
        bot.town.clone()
    } else {
        "Giran".to_string()
    };
    Some(MarketListing {
        id: bot.id,
        afk_line_id: None,
        source: MARKET_SOURCE_BOT_MERCHANT_FALLBACK,
        owner_id: bot.id,
        owner_name: bot.name.clone(),
        self_id,
        name: name.to_string(),
        count: stock,
        price,
        enchant: 0,
        town,
        store_type: 1,
        loc_x: bot.loc_x,
        loc_y: bot.loc_y,
        loc_z: bot.loc_z,
    })
}

fn build_raid_bosses(world: &LoadedWorldData, now_ms: i64) -> Vec<RaidBossSim> {
    let mut spawn_locs: HashMap<u32, (i32, i32, i32)> = HashMap::new();
    for area in &world.npc_spawns {
        for spawn in &area.spawns {
            if let Some(coord) = spawn.coords.first() {
                spawn_locs
                    .entry(spawn.self_id)
                    .or_insert((coord.loc_x, coord.loc_y, coord.loc_z));
            }
        }
    }
    let mut out = Vec::new();
    let mut ids: Vec<&u32> = world.npc_templates.keys().collect();
    ids.sort_unstable();
    for id in ids {
        if l2_world_data::spawn::grand_boss_respawn_hours(*id).is_some() {
            continue;
        }
        let tmpl = &world.npc_templates[id];
        if !tmpl.raid_boss {
            continue;
        }
        let Some(&(x, y, z)) = spawn_locs.get(id) else {
            continue;
        };
        let max_hp = tmpl.max_hp.max(1.0);
        out.push(RaidBossSim {
            npc_id: *id,
            name: tmpl.name.clone(),
            level: tmpl.level,
            max_hp,
            hp: max_hp,
            x,
            y,
            z,
            alive: true,
            respawn_at_ms: now_ms,
            respawn_ms: 18_000_000,
        });
    }
    out
}

const MANAGED_STATS_KEYS: &[&str] = &[
    "native",
    "role",
    "town",
    "kills",
    "deaths",
    "clanId",
    "karma",
    "mobId",
    "merchantTitle",
];

#[inline]
pub(super) fn has_open_craft_shop(bot: &BotState) -> bool {
    bot.activity == "crafting"
        && bot
            .extra_stats
            .get("craftShop")
            .and_then(Value::as_object)
            .is_some_and(|cs| cs.get("open").and_then(Value::as_bool).unwrap_or(true))
}

#[inline]
pub(super) fn is_seated_bot(bot: &BotState) -> bool {
    bot.activity == "merchant" || bot.afk_shop.is_some() || has_open_craft_shop(bot)
}

#[inline]
pub(in crate::game_server) fn is_non_hunting_town_activity(activity: &str) -> bool {
    matches!(
        activity,
        "merchant"
            | "crafting"
            | "shopping"
            | "town"
            | "unload"
            | "supply"
            | "resting"
            | "traveling"
            | "grouped"
            | "olympiad"
    )
}

pub(super) fn bot_life_row(bot: &BotState, now_ms: i64) -> BotLifeRow {
    let mut stats_map = bot.extra_stats.clone();
    stats_map.insert("native".to_string(), json!(true));
    stats_map.insert("role".to_string(), json!(bot.role));
    stats_map.insert("town".to_string(), json!(bot.town));
    stats_map.insert("kills".to_string(), json!(bot.kills));
    stats_map.insert("deaths".to_string(), json!(bot.deaths));
    stats_map.insert("clanId".to_string(), json!(bot.clan_id));
    stats_map.insert("karma".to_string(), json!(bot.karma));
    stats_map.insert("mobId".to_string(), json!(bot.mob_id));
    stats_map.insert("merchantTitle".to_string(), json!(bot.merchant_title));
    BotLifeRow {
        character_id: bot.id,
        account_name: bot.account.clone(),
        character_name: bot.name.clone(),
        level: bot.level,
        class_id: bot.class_id as i32,
        pvp: bot.pvp.max(0),
        exp: bot.exp,
        sp: bot.sp,
        adena: bot.adena,
        home_region: Some(bot.home_region.clone()),
        current_region: Some(bot.current_region.clone()),
        spot_id: Some(bot.spot_id.clone()),
        activity: bot.activity.clone(),
        phase: bot.phase.clone(),
        loc_x: bot.loc_x,
        loc_y: bot.loc_y,
        loc_z: bot.loc_z,
        hp: bot.hp,
        max_hp: bot.max_hp,
        mp: bot.mp,
        max_mp: bot.max_mp,
        party_id: bot.party_id.clone(),
        stats_json: Value::Object(stats_map).to_string(),
        activity_started_at: Some(bot.activity_started_ms),
        next_resolve_at: Some(bot.next_resolve_ms),
        last_resolved_at: Some(bot.last_resolved_ms),
        updated_at: now_ms,
    }
}

impl LivingWorld {
    pub(super) fn bench_counts(&self) -> (usize, usize, usize, usize) {
        let hot = self.bots.iter().filter(|b| b.phase == "hot").count();
        (
            self.bots.len(),
            hot,
            self.bot_visibility.tracked_len(),
            self.tick_geo_loaded.len(),
        )
    }

    pub(in crate::game_server) fn add_bot(&mut self, bot: BotState) {
        self.by_id.insert(bot.id, self.bots.len());
        self.bots.push(bot);
    }

    /// Returns the bot-only `SimParty` id containing `bot_id` in O(1).
    pub(in crate::game_server) fn party_id_for_bot(&self, bot_id: i64) -> Option<&str> {
        self.bot_to_party.get(&bot_id).map(String::as_str)
    }

    /// Returns the bot-only `SimParty` containing `bot_id` in O(1).
    #[cfg(test)]
    pub(in crate::game_server) fn party_for_bot(&self, bot_id: i64) -> Option<&SimParty> {
        let pid = self.bot_to_party.get(&bot_id)?;
        self.party_by_id(pid)
    }

    /// Returns the `SimParty` for `party_id` in O(1).
    pub(in crate::game_server) fn party_by_id(&self, party_id: &str) -> Option<&SimParty> {
        let &idx = self.party_by_id.get(party_id)?;
        self.parties.get(idx)
    }

    /// Returns metadata (`leader_id`, `spot_id`, `anchor`) for `party_id` in O(1).
    #[cfg(test)]
    pub(in crate::game_server) fn party_meta(&self, party_id: &str) -> Option<&SimPartyMeta> {
        self.party_meta.get(party_id)
    }

    /// Returns the current leader character id for `party_id` in O(1).
    pub(in crate::game_server) fn party_leader(&self, party_id: &str) -> Option<i64> {
        self.party_meta
            .get(party_id)
            .map(|m| m.leader_id)
            .filter(|&id| id != 0)
            .or_else(|| self.party_by_id(party_id).and_then(|p| p.members.first().copied()))
    }

    /// Returns the shared hunting anchor `(x, y, z)` for `party_id` in O(1).
    pub(in crate::game_server) fn party_anchor(&self, party_id: &str) -> Option<(i32, i32, i32)> {
        self.party_meta.get(party_id).map(|m| m.anchor)
    }

    /// Returns the shared hunting `spot_id` for `party_id` in O(1).
    #[cfg(test)]
    pub(in crate::game_server) fn party_spot_id(&self, party_id: &str) -> Option<&str> {
        self.party_meta
            .get(party_id)
            .map(|m| m.spot_id.as_str())
    }

    /// Returns the member slice of the bot-only party containing `bot_id` in O(1).
    #[cfg(test)]
    pub(in crate::game_server) fn party_members_of_bot(&self, bot_id: i64) -> Option<&[i64]> {
        self.party_for_bot(bot_id).map(|p| p.members.as_slice())
    }

    /// Updates the shared anchor `(x, y, z)` for `party_id` in O(1).
    pub(in crate::game_server) fn set_party_anchor(
        &mut self,
        party_id: &str,
        loc: (i32, i32, i32),
    ) -> bool {
        if !self.party_by_id.contains_key(party_id) {
            return false;
        }
        let meta = self.party_meta.entry(party_id.to_string()).or_default();
        meta.anchor = loc;
        true
    }

    /// Returns the round-robin loot cursor for `party_id` in O(1).
    pub(in crate::game_server) fn party_loot_cursor(&self, party_id: &str) -> usize {
        self.party_meta.get(party_id).map_or(0, |m| m.loot_cursor)
    }

    /// Updates the round-robin loot cursor for `party_id` in O(1).
    pub(in crate::game_server) fn set_party_loot_cursor(
        &mut self,
        party_id: &str,
        cursor: usize,
    ) -> bool {
        if !self.party_by_id.contains_key(party_id) {
            return false;
        }
        let meta = self.party_meta.entry(party_id.to_string()).or_default();
        meta.loot_cursor = cursor;
        true
    }

    /// Deterministically re-elects the leader of `party_id` using
    /// `l2_bot_party_core::party_rules::comp_choose_leader` and keeps
    /// `party.members[0] == leader_id`.
    pub(in crate::game_server) fn refresh_party_leader(&mut self, party_id: &str) -> Option<i64> {
        let party_idx = *self.party_by_id.get(party_id)?;
        let leader_id = {
            let party = self.parties.get(party_idx)?;
            select_party_leader_id(&self.bots, &self.by_id, &party.members)
                .or_else(|| party.members.first().copied())?
        };
        if let Some(party) = self.parties.get_mut(party_idx) {
            if let Some(pos) = party.members.iter().position(|&id| id == leader_id) {
                party.members.swap(0, pos);
            }
        }
        let existing_spot_empty = self
            .party_meta
            .get(party_id)
            .is_none_or(|m| m.spot_id.is_empty());
        if existing_spot_empty {
            let prev_loot_cursor = self.party_meta.get(party_id).map_or(0, |m| m.loot_cursor);
            let mut meta = derive_party_meta(
                &self.bots,
                &self.by_id,
                &self.spots,
                &self.parties[party_idx].members,
                leader_id,
            );
            meta.loot_cursor = prev_loot_cursor;
            self.party_meta.insert(party_id.to_string(), meta);
        } else if let Some(meta) = self.party_meta.get_mut(party_id) {
            meta.leader_id = leader_id;
        }
        Some(leader_id)
    }

    /// Rebuilds `party_by_id`, `bot_to_party`, and missing/stale `party_meta`
    /// entries from `self.parties`.
    pub(super) fn rebuild_party_indexes(&mut self) {
        self.party_by_id.clear();
        self.bot_to_party.clear();
        let valid_ids: HashSet<String> = self.parties.iter().map(|p| p.id.clone()).collect();
        self.party_meta.retain(|id, _| valid_ids.contains(id));
        for idx in 0..self.parties.len() {
            let pid = self.parties[idx].id.clone();
            self.party_by_id.insert(pid.clone(), idx);
            let members = self.parties[idx].members.clone();
            for &mid in &members {
                self.bot_to_party.insert(mid, pid.clone());
            }
            let leader_valid = self
                .party_meta
                .get(&pid)
                .is_some_and(|m| m.leader_id != 0 && members.contains(&m.leader_id));
            if !leader_valid {
                let leader_id = select_party_leader_id(&self.bots, &self.by_id, &members)
                    .or_else(|| members.first().copied())
                    .unwrap_or(0);
                if let Some(meta) = self.party_meta.get_mut(&pid) {
                    meta.leader_id = leader_id;
                    if meta.spot_id.is_empty() {
                        let derived =
                            derive_party_meta(&self.bots, &self.by_id, &self.spots, &members, leader_id);
                        meta.spot_id = derived.spot_id;
                        if meta.anchor == (0, 0, 0) {
                            meta.anchor = derived.anchor;
                        }
                    }
                } else {
                    let meta =
                        derive_party_meta(&self.bots, &self.by_id, &self.spots, &members, leader_id);
                    self.party_meta.insert(pid, meta);
                }
            }
        }
    }

    fn insert_party(&mut self, party: SimParty, meta: SimPartyMeta) -> usize {
        let idx = self.parties.len();
        let pid = party.id.clone();
        self.party_by_id.insert(pid.clone(), idx);
        for &mid in &party.members {
            self.bot_to_party.insert(mid, pid.clone());
        }
        self.party_meta.insert(pid, meta);
        self.parties.push(party);
        idx
    }

    fn remove_party_at(&mut self, party_idx: usize) -> SimParty {
        let removed = self.parties.swap_remove(party_idx);
        self.party_by_id.remove(&removed.id);
        self.party_meta.remove(&removed.id);
        for &mid in &removed.members {
            if self.bot_to_party.get(&mid).map(String::as_str) == Some(removed.id.as_str()) {
                self.bot_to_party.remove(&mid);
            }
        }
        if let Some(swapped) = self.parties.get(party_idx) {
            self.party_by_id.insert(swapped.id.clone(), party_idx);
        }
        removed
    }

    fn dissolve_party_at(&mut self, party_idx: usize) {
        let removed = self.remove_party_at(party_idx);
        for member_id in removed.members {
            if let Some(&bidx) = self.by_id.get(&member_id) {
                let member = &mut self.bots[bidx];
                if member.party_id.as_deref() == Some(removed.id.as_str()) {
                    member.party_id = None;
                }
                member.observing_raid = None;
            }
        }
    }

    fn add_member_to_party_at(&mut self, party_idx: usize, bot_id: i64) -> Option<String> {
        let party = self.parties.get_mut(party_idx)?;
        let pid = party.id.clone();
        if !party.members.contains(&bot_id) {
            party.members.push(bot_id);
        }
        self.bot_to_party.insert(bot_id, pid.clone());
        if let Some(&bidx) = self.by_id.get(&bot_id) {
            self.bots[bidx].party_id = Some(pid.clone());
        }
        Some(pid)
    }

    fn shared_spot_spec_for_party(&self, party_id: &str) -> Option<SharedSpotSpec> {
        let meta = self.party_meta.get(party_id)?;
        let anchor = meta.anchor;
        if let Some(leader) = self.by_id.get(&meta.leader_id).and_then(|&i| self.bots.get(i)) {
            if !meta.spot_id.is_empty() && leader.spot_id == meta.spot_id && leader.mob_id != 0 {
                return Some(SharedSpotSpec::from_bot(leader, anchor));
            }
        }
        if !meta.spot_id.is_empty() {
            if let Some(spot) = self.spots.iter().find(|s| s.key == meta.spot_id) {
                let mut spec = SharedSpotSpec::from_bot_spot(spot);
                if anchor != (0, 0, 0) {
                    spec.anchor = anchor;
                    spec.spot_x = anchor.0;
                    spec.spot_y = anchor.1;
                    spec.spot_z = anchor.2;
                }
                return Some(spec);
            }
            if let Some(party) = self.party_by_id(party_id) {
                for &mid in &party.members {
                    if let Some(m) = self.by_id.get(&mid).and_then(|&i| self.bots.get(i)) {
                        if m.spot_id == meta.spot_id && m.mob_id != 0 {
                            return Some(SharedSpotSpec::from_bot(m, anchor));
                        }
                    }
                }
            }
        }
        Some(SharedSpotSpec {
            spot_id: meta.spot_id.clone(),
            spot_x: anchor.0,
            spot_y: anchor.1,
            spot_z: anchor.2,
            mob_id: 0,
            mob_name: String::new(),
            mob_level: 1.0,
            mob_exp: 0.0,
            mob_sp: 0.0,
            mob_max_hp: 1.0,
            anchor,
        })
    }

    fn align_bot_to_party_spot(&mut self, bot_idx: usize, now_ms: i64, relocate_cold: bool) -> bool {
        let Some(party_id) = self.bots.get(bot_idx).and_then(|b| b.party_id.clone()) else {
            return false;
        };
        let Some(spec) = self.shared_spot_spec_for_party(&party_id) else {
            return false;
        };
        let bot_id = self.bots[bot_idx].id;
        let hot_move_owned = self.bot_visibility.is_hot_movement_owned(bot_id);
        sync_bot_to_shared_spot(&mut self.bots[bot_idx], &spec, relocate_cold, hot_move_owned, now_ms);
        true
    }

    fn align_party_members_to_meta(&mut self, party_id: &str, now_ms: i64, relocate_cold: bool) {
        let Some(spec) = self.shared_spot_spec_for_party(party_id) else {
            return;
        };
        let Some(party_idx) = self.party_by_id.get(party_id).copied() else {
            return;
        };
        let members = self.parties[party_idx].members.clone();
        for mid in members {
            if let Some(&bidx) = self.by_id.get(&mid) {
                let hot_move_owned = self.bot_visibility.is_hot_movement_owned(mid);
                sync_bot_to_shared_spot(
                    &mut self.bots[bidx],
                    &spec,
                    relocate_cold,
                    hot_move_owned,
                    now_ms,
                );
            }
        }
    }

    /// Rebuilds `SimParty` state and O(1) indexes from persisted `bot.party_id`
    /// fields on restart, advances `party_seq` past the highest
    /// `native_party_<N>` suffix seen, clears empty/zombie/singleton/seated
    /// `party_id`s, elects deterministic leaders via `comp_choose_leader`, and
    /// aligns hunting members to their party's shared spot and anchor.
    pub(super) fn hydrate_parties_from_bots(&mut self) {
        self.parties.clear();
        self.party_by_id.clear();
        self.bot_to_party.clear();
        self.party_meta.clear();

        let mut max_seq = self.party_seq;
        let mut groups: std::collections::BTreeMap<String, Vec<usize>> =
            std::collections::BTreeMap::new();
        for (idx, bot) in self.bots.iter_mut().enumerate() {
            let Some(raw_pid) = bot.party_id.take() else {
                continue;
            };
            let pid = raw_pid.trim();
            if pid.is_empty() {
                continue;
            }
            if let Some(suffix) = pid.strip_prefix("native_party_") {
                if let Ok(n) = suffix.parse::<u32>() {
                    max_seq = max_seq.max(n);
                }
            }
            if !is_party_slot_retained(bot) {
                bot.observing_raid = None;
                continue;
            }
            let pid_owned = pid.to_string();
            bot.party_id = Some(pid_owned.clone());
            groups.entry(pid_owned).or_default().push(idx);
        }
        self.party_seq = max_seq;

        let now_ms = self.last_tick_ms;
        for (pid, mut bot_indices) in groups {
            bot_indices.sort_by_key(|&idx| self.bots[idx].id);
            if bot_indices.len() < 2 {
                for idx in bot_indices {
                    self.bots[idx].party_id = None;
                    self.bots[idx].observing_raid = None;
                }
                continue;
            }
            let raw_member_ids: Vec<i64> = bot_indices.iter().map(|&idx| self.bots[idx].id).collect();
            let leader_id = select_party_leader_id(&self.bots, &self.by_id, &raw_member_ids)
                .unwrap_or(raw_member_ids[0]);
            let normalized = normalize_membership(
                leader_id as f64,
                &raw_member_ids.iter().map(|&v| v as f64).collect::<Vec<_>>(),
            );
            let mut members: Vec<i64> = normalized.member_ids.iter().map(|&v| v as i64).collect();
            if let Some(pos) = members.iter().position(|&id| id == leader_id) {
                members.swap(0, pos);
            }
            if members.len() > MAX_COLD_PARTY_SIZE {
                for &dropped_id in &members[MAX_COLD_PARTY_SIZE..] {
                    if let Some(&bidx) = self.by_id.get(&dropped_id) {
                        self.bots[bidx].party_id = None;
                        self.bots[bidx].observing_raid = None;
                    }
                }
                members.truncate(MAX_COLD_PARTY_SIZE);
            }
            if members.len() < 2 {
                for member_id in members {
                    if let Some(&bidx) = self.by_id.get(&member_id) {
                        self.bots[bidx].party_id = None;
                        self.bots[bidx].observing_raid = None;
                    }
                }
                continue;
            }
            let kept: HashSet<i64> = members.iter().copied().collect();
            for &idx in &bot_indices {
                if !kept.contains(&self.bots[idx].id) {
                    self.bots[idx].party_id = None;
                    self.bots[idx].observing_raid = None;
                } else {
                    self.bots[idx].party_id = Some(pid.clone());
                }
            }
            let resolved_leader = members[0];
            let meta = derive_party_meta(&self.bots, &self.by_id, &self.spots, &members, resolved_leader);
            self.insert_party(
                SimParty {
                    id: pid.clone(),
                    members,
                },
                meta,
            );
            self.align_party_members_to_meta(&pid, now_ms, false);
        }
    }

    pub(super) fn push_event(&mut self, kind: &str, summary: String, now_ms: i64, weight: i64) {
        self.events.push(json!({
            "type": kind,
            "summary": summary,
            "createdAt": now_ms,
            "weight": weight,
        }));
        if self.events.len() > 100 {
            let excess = self.events.len() - 100;
            self.events.drain(0..excess);
        }
    }

    pub(super) fn initialize(
        &mut self,
        world: &LoadedWorldData,
        config: &SimulationConfig,
        store: &Arc<Mutex<WorldStore>>,
        now_ms: i64,
    ) {
        if self.initialized {
            return;
        }
        self.started_ms = now_ms;
        self.initialized = true;
        self.spots = build_spots(world);
        self.raid_bosses = build_raid_bosses(world, now_ms);
        self.hydrate_raid_boss_respawns(store, now_ms);
        self.next_clan_review_ms = now_ms + config.clan_simulation.resolve_interval_ms.max(1_000) as i64;
        self.next_pvp_review_ms = now_ms + PVP_REVIEW_INTERVAL_MS;
        self.next_cwh_review_ms = now_ms + CWH_REVIEW_INTERVAL_MS;
        self.next_ch_review_ms = now_ms + CH_REVIEW_INTERVAL_MS;
        self.next_enchant_review_ms = now_ms + ENCHANT_REVIEW_INTERVAL_MS;
        self.next_cold_economy_review_ms =
            now_ms + super::cold_economy::COLD_ECONOMY_REVIEW_INTERVAL_MS;
        self.next_cold_manor_review_ms =
            now_ms + super::cold_manor::COLD_MANOR_REVIEW_INTERVAL_MS;
        self.next_cold_seven_signs_review_ms =
            now_ms + super::cold_seven_signs::COLD_SEVEN_SIGNS_REVIEW_INTERVAL_MS;
        self.cold_epics.next_review_ms =
            now_ms + super::cold_epics::COLD_EPIC_REVIEW_INTERVAL_MS;
        self.cold_olympiad.next_review_ms =
            now_ms + super::cold_olympiad::COLD_OLYMPIAD_REVIEW_INTERVAL_MS;
        self.next_party_ms = now_ms + 10_000;
        self.next_siege_tick_ms = now_ms + 1_000;
        self.next_raid_review_ms = now_ms + 30_000;
        // Populate AFK merchant listings on the first living tick so players
        // logging in immediately see store titles and open-store windows.
        self.next_market_ms = now_ms;
        self.next_persist_ms = now_ms + PERSIST_INTERVAL_MS;

        if !config.bot_population.enabled {
            return;
        }
        self.cold_gear_catalog = Some(super::cold_economy::ColdGearCatalog::build(world));

        self.crest_pack = super::bot_visuals::BotCrestPack::from_data_dir(&config.data_dir);
        if let Ok(mut st) = store.lock() {
            if let Err(err) = st.backfill_legacy_bot_appearances(
                super::bot_visuals::deterministic_bot_appearance,
            ) {
                eprintln!("l2-server: failed to backfill legacy bot appearances: {err}");
            }
        }

        // Restore persisted bots first; seed a starter wave only on an empty population.
        let rows = store
            .lock()
            .map(|st| st.load_bot_life_states())
            .unwrap_or_default();
        let basics: HashMap<i64, (String, i32, i32, i32)> = store
            .lock()
            .map(|st| {
                st.bot_character_basics()
                    .into_iter()
                    .map(|(id, name, class_id, race, sex)| (id, (name, class_id, race, sex)))
                    .collect()
            })
            .unwrap_or_default();
        let bot_clan_ids = store
            .lock()
            .map(|st| st.bot_clan_ids())
            .unwrap_or_default();
        let spots = &self.spots;
        let cap_level = config.effective_max_level().max(1);
        let bot_thresholds = &world.static_world.experience().levels;
        let max_allowed_bot_exp = bot_thresholds
            .get(cap_level as usize)
            .map(|upper| upper.saturating_sub(1))
            .unwrap_or(0);
        let mut reconciled_ids: HashSet<i64> = HashSet::new();
        for row in rows {
            let Some((name, class_id, race, sex)) = basics.get(&row.character_id).cloned() else {
                continue;
            };
            let level = row.level.max(1).min(cap_level as i32);
            // Legacy rows were seeded at level 2..45 with exp=0; normalize them to
            // the cumulative threshold for their level so the next kill cannot
            // demote them, and clamp any over-cap stored EXP.
            let baseline_exp = world
                .static_world
                .experience()
                .exp_for_level(level.max(1) as u32)
                .unwrap_or(0) as i64;
            let stored_exp = row
                .exp
                .max(baseline_exp)
                .min(max_allowed_bot_exp.min(i64::MAX as u64) as i64);
            let stored_class = class_id.max(0) as u32;
            // Reconcile bots that gained levels while the server was down (or
            // were seeded at a high level) with their deterministic C4 branch.
            let resolved_class = resolve_profession_class(stored_class, level, row.character_id);
            let promoted = resolved_class != stored_class;
            let (max_hp, max_mp, _) = world.vitals_for(resolved_class, level as u32);
            // Match JS BotRoles.inferRole({ classId, characterId }): the character
            // id selects split-kit futures and no level is passed (a level would
            // turn Dwarf Artisan/Warsmith into spoilers).
            let role = infer_role(&ActorRoleInput {
                class_id: Some(i64::from(resolved_class)),
                level: None,
                bot_character_id: Some(row.character_id),
            })
            .to_string();
            let restored_town = row
                .current_region
                .clone()
                .unwrap_or_else(|| region_town_for_race(race).to_string());
            let restored_merchant = row.activity == "merchant";
            let converted_from_transient = matches!(
                row.activity.as_str(),
                "siege" | "siege_defend" | "raid" | "party_companion" | "olympiad"
            );
            let restored_activity = if converted_from_transient {
                "hunting".to_string()
            } else {
                row.activity.clone()
            };
            let restored_activity_started_ms = if converted_from_transient {
                now_ms
            } else {
                row.activity_started_at.unwrap_or(now_ms)
            };
            let restored_dead = restored_activity == "dead";
            let mut restored_extra_stats = match serde_json::from_str::<serde_json::Value>(&row.stats_json) {
                Ok(Value::Object(map)) => map,
                _ => serde_json::Map::new(),
            };
            let restored_karma = restored_extra_stats
                .get("karma")
                .and_then(|k| k.as_i64())
                .map(|k| k.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
                .unwrap_or(0);
            let restored_kills = restored_extra_stats
                .get("kills")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let restored_deaths = restored_extra_stats
                .get("deaths")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            for key in MANAGED_STATS_KEYS {
                restored_extra_stats.remove(*key);
            }
            let mut bot = BotState {
                id: row.character_id,
                account: row.account_name.clone(),
                name,
                class_id: resolved_class,
                race,
                sex,
                level,
                exp: stored_exp,
                sp: row.sp,
                adena: row.adena,
                hp: if promoted && !restored_dead {
                    max_hp
                } else if restored_dead {
                    row.hp.min(max_hp)
                } else if row.hp <= 0.0 || row.max_hp <= 0.0 {
                    max_hp
                } else {
                    row.hp.min(max_hp)
                },
                max_hp,
                mp: if (promoted && !restored_dead) || row.max_mp <= 0.0 {
                    max_mp
                } else {
                    row.mp.min(max_mp)
                },
                max_mp,
                home_region: row.home_region.unwrap_or_else(|| "human".to_string()),
                current_region: restored_town.clone(),
                spot_id: row.spot_id.unwrap_or_default(),
                spot_x: row.loc_x,
                spot_y: row.loc_y,
                spot_z: row.loc_z,
                mob_id: 0,
                mob_name: String::new(),
                mob_level: 1.0,
                mob_exp: 0.0,
                mob_sp: 0.0,
                mob_max_hp: 1.0,
                activity: restored_activity,
                phase: row.phase,
                role,
                loc_x: row.loc_x,
                loc_y: row.loc_y,
                loc_z: row.loc_z,
                target_x: row.loc_x,
                target_y: row.loc_y,
                target_z: row.loc_z,
                kill_progress: 0.0,
                next_resolve_ms: now_ms + (hash64(row.character_id as u64) % 5_000) as i64,
                last_resolved_ms: now_ms,
                activity_started_ms: restored_activity_started_ms,
                clan_id: bot_clan_ids.get(&row.character_id).copied().unwrap_or(0),
                karma: restored_karma,
                pvp: row.pvp.max(0),
                party_id: row.party_id,
                dead: false,
                respawn_at_ms: 0,
                kills: restored_kills,
                deaths: restored_deaths,
                town: restored_town,
                merchant_title: if restored_merchant {
                    Some(market_item_for_bot(row.character_id).1.to_string())
                } else {
                    None
                },
                market_stock: None,
                market_revision: 1,
                move_started_ms: now_ms,
                move_ends_ms: now_ms,
                move_from: (row.loc_x, row.loc_y, row.loc_z),
                move_progress_sample_ms: now_ms,
                move_progress_loc: (row.loc_x, row.loc_y, row.loc_z),
                move_stalled_samples: 0,
                observing_raid: None,
                route: Vec::new(),
                next_ambient_move_ms: now_ms,
                needs_geo_snap: false,
                geo_snap_epoch: 0,
                extra_stats: restored_extra_stats,
                afk_shop: None,
                afk_shop_backoff_until_ms: 0,
            };
            if !is_non_hunting_town_activity(&bot.activity) {
                if let Some(saved_spot) = bot
                    .party_id
                    .as_ref()
                    .filter(|_| !bot.spot_id.is_empty())
                    .and_then(|_| spots.iter().find(|s| s.key == bot.spot_id))
                {
                    sync_bot_spot_location(&mut bot, saved_spot, false);
                } else {
                    apply_spot(&mut bot, spots, row.character_id.unsigned_abs(), false);
                }
            }
            let id = bot.id;
            if promoted {
                reconciled_ids.insert(id);
            }
            self.by_id.insert(id, self.bots.len());
            self.bots.push(bot);
        }
        if !reconciled_ids.is_empty() {
            // Persist reconciled classId immediately through the same batched
            // bot-life upsert (characters.classId + bot_life_state) so a restart
            // cannot lose a restored promotion.
            let rows: Vec<BotLifeRow> = self
                .bots
                .iter()
                .filter(|bot| reconciled_ids.contains(&bot.id))
                .map(|bot| bot_life_row(bot, now_ms))
                .collect();
            let promoted_count = rows.len();
            if let Ok(mut st) = store.lock() {
                let _ = st.upsert_bot_life_states(&rows);
            }
            self.push_event(
                "profession",
                format!("Promoted {promoted_count} restored bot(s)"),
                now_ms,
                2,
            );
        }

        self.shop_places.reset();
        if self.geodata_cache.is_none() && config.geodata_dir.is_dir() {
            let shared = Arc::new(Mutex::new(HashMap::new()));
            let mut preload = NativeGeodata::new_with_cache(config.geodata_dir.clone(), Arc::clone(&shared));
            // Best-effort cache warm-up for Giran plaza geodata; missing region falls back cleanly.
            let _ = preload.has_region_for(81_920, 148_000);
            self.geodata_cache = Some(shared);
        }
        let mut active_shops = match store.lock() {
            Ok(st) => match st.load_active_afk_trade_shops() {
                Ok(shops) => shops,
                Err(err) => {
                    eprintln!("[afk-trade] failed to load active AFK trade shops: {err}");
                    Vec::new()
                }
            },
            Err(err) => {
                eprintln!("[afk-trade] failed to lock WorldStore for AFK trade shops: {err}");
                Vec::new()
            }
        };
        if !active_shops.is_empty() {
            const GIRAN_DIST_KEY: &str = "giranShopDistributionV1";
            let needs_giran_dist = match store.lock() {
                Ok(st) => match st.has_world_meta(GIRAN_DIST_KEY) {
                    Ok(present) => !present,
                    Err(err) => {
                        eprintln!("[afk-trade] failed to check {GIRAN_DIST_KEY} in world_meta: {err}");
                        false
                    }
                },
                Err(err) => {
                    eprintln!("[afk-trade] failed to lock WorldStore for {GIRAN_DIST_KEY}: {err}");
                    false
                }
            };
            if needs_giran_dist {
                ensure_town_shop_places(&mut self.shop_places, "Giran", self.geodata_cache.as_ref());
                let active_owners: HashSet<i64> = active_shops.iter().map(|s| s.owner_id).collect();
                for shop in &active_shops {
                    if shop.lines.is_empty() && !shop.corrupt {
                        continue;
                    }
                    let shop_town = shop
                        .town
                        .as_deref()
                        .filter(|t| !t.is_empty())
                        .unwrap_or("Giran");
                    self.shop_places.occupy(
                        &format!("afk:{}", shop.owner_id),
                        shop_town,
                        f64::from(shop.loc_x),
                        f64::from(shop.loc_y),
                    );
                }
                // Reserve existing synthetic Giran merchants before relocating AFK shops.
                for bot in &self.bots {
                    if bot.activity == "merchant"
                        && !active_owners.contains(&bot.id)
                        && bot.town == "Giran"
                        && is_stall_area("Giran", f64::from(bot.loc_x), f64::from(bot.loc_y))
                    {
                        self.shop_places.occupy(
                            &format!("bot:{}", bot.id),
                            "Giran",
                            f64::from(bot.loc_x),
                            f64::from(bot.loc_y),
                        );
                    }
                }
                let mut moving_indices: Vec<usize> = active_shops
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| {
                        let norm_town = s
                            .town
                            .as_deref()
                            .filter(|t| !t.is_empty())
                            .unwrap_or("Giran");
                        !s.corrupt
                            && !s.lines.is_empty()
                            && norm_town == "Giran"
                            && s.owner_account.starts_with("bot_")
                    })
                    .map(|(i, _)| i)
                    .collect();
                let moving_owners: HashSet<i64> = moving_indices
                    .iter()
                    .map(|&i| active_shops[i].owner_id)
                    .collect();
                for bot in &self.bots {
                    if moving_owners.contains(&bot.id) {
                        continue;
                    }
                    if let Some(craft_shop) =
                        bot.extra_stats.get("craftShop").and_then(Value::as_object)
                    {
                        let is_open = craft_shop
                            .get("open")
                            .and_then(Value::as_bool)
                            .unwrap_or(true);
                        let craft_town = craft_shop
                            .get("town")
                            .and_then(Value::as_str)
                            .filter(|t| !t.is_empty())
                            .unwrap_or(&bot.town);
                        if bot.activity == "crafting" && is_open && craft_town == "Giran" {
                            self.shop_places.occupy(
                                &format!("state:{}", bot.id),
                                "Giran",
                                f64::from(bot.loc_x),
                                f64::from(bot.loc_y),
                            );
                        }
                    }
                }
                moving_indices.sort_by_key(|&i| active_shops[i].id);
                for &idx in &moving_indices {
                    let owner_id = active_shops[idx].owner_id;
                    self.shop_places.release(&format!("afk:{owner_id}"));
                }
                let mut placements = Vec::with_capacity(moving_indices.len());
                let mut all_placed = true;
                for &idx in &moving_indices {
                    let shop = &active_shops[idx];
                    let owner_key = format!("afk:{}", shop.owner_id);
                    let Some(loc) = self.shop_places.take("Giran", &owner_key) else {
                        all_placed = false;
                        break;
                    };
                    placements.push(AfkShopPlacement {
                        id: shop.id,
                        owner_id: shop.owner_id,
                        expected_revision: shop.revision,
                        loc_x: loc.loc_x,
                        loc_y: loc.loc_y,
                        loc_z: loc.loc_z,
                    });
                }
                let mut committed = false;
                if all_placed {
                    match store.lock() {
                        Ok(mut st) => match st.relocate_bot_afk_trade_shops(
                            "Giran",
                            &placements,
                            GIRAN_DIST_KEY,
                            now_ms,
                        ) {
                            Ok((skipped, moved)) => {
                                if !skipped {
                                    committed = true;
                                    for (idx, p) in moving_indices.iter().zip(placements.iter()) {
                                        let shop = &mut active_shops[*idx];
                                        shop.loc_x = p.loc_x;
                                        shop.loc_y = p.loc_y;
                                        shop.loc_z = p.loc_z;
                                        shop.revision = shop.revision.saturating_add(1);
                                    }
                                    if moved > 0 {
                                        self.push_event(
                                            "market",
                                            format!("Distributed {moved} Giran bot shop(s) across plaza"),
                                            now_ms,
                                            1,
                                        );
                                    }
                                }
                            }
                            Err(err) => {
                                eprintln!(
                                    "[afk-trade] failed to persist {GIRAN_DIST_KEY} relocation: {err}"
                                );
                            }
                        },
                        Err(err) => {
                            eprintln!(
                                "[afk-trade] failed to lock WorldStore for {GIRAN_DIST_KEY} relocation: {err}"
                            );
                        }
                    }
                }
                if !committed {
                    for &idx in &moving_indices {
                        let shop = &active_shops[idx];
                        self.shop_places.occupy(
                            &format!("afk:{}", shop.owner_id),
                            "Giran",
                            f64::from(shop.loc_x),
                            f64::from(shop.loc_y),
                        );
                    }
                }
            }
            let mut seen_owners = HashSet::new();
            for shop in active_shops {
                if !seen_owners.insert(shop.owner_id) {
                    continue;
                }
                if shop.corrupt || shop.lines.is_empty() {
                    if shop.corrupt {
                        let shop_town = shop
                            .town
                            .as_deref()
                            .filter(|t| !t.is_empty())
                            .unwrap_or("Giran");
                        self.shop_places.occupy(
                            &format!("afk:{}", shop.owner_id),
                            shop_town,
                            f64::from(shop.loc_x),
                            f64::from(shop.loc_y),
                        );
                    }
                    if let Some(&idx) = self.by_id.get(&shop.owner_id) {
                        let bot = &mut self.bots[idx];
                        bot.merchant_title = None;
                        bot.afk_shop = None;
                        if bot.activity == "merchant" {
                            bot.activity = "resting".to_string();
                            bot.loc_x = shop.loc_x;
                            bot.loc_y = shop.loc_y;
                            bot.loc_z = shop.loc_z;
                            bot.spot_x = shop.loc_x;
                            bot.spot_y = shop.loc_y;
                            bot.spot_z = shop.loc_z;
                            bot.target_x = shop.loc_x;
                            bot.target_y = shop.loc_y;
                            bot.target_z = shop.loc_z;
                            bot.move_from = (shop.loc_x, shop.loc_y, shop.loc_z);
                        }
                    }
                    continue;
                }
                let shop_town = shop
                    .town
                    .clone()
                    .filter(|t| !t.is_empty())
                    .unwrap_or_else(|| "Giran".to_string());
                self.shop_places.occupy(
                    &format!("afk:{}", shop.owner_id),
                    &shop_town,
                    f64::from(shop.loc_x),
                    f64::from(shop.loc_y),
                );
                if let Some(&idx) = self.by_id.get(&shop.owner_id) {
                    let bot = &mut self.bots[idx];
                    bot.activity = "merchant".to_string();
                    bot.town = shop_town.clone();
                    bot.current_region = shop_town;
                    bot.loc_x = shop.loc_x;
                    bot.loc_y = shop.loc_y;
                    bot.loc_z = shop.loc_z;
                    bot.spot_x = shop.loc_x;
                    bot.spot_y = shop.loc_y;
                    bot.spot_z = shop.loc_z;
                    bot.target_x = shop.loc_x;
                    bot.target_y = shop.loc_y;
                    bot.target_z = shop.loc_z;
                    bot.move_from = (shop.loc_x, shop.loc_y, shop.loc_z);
                    bot.merchant_title = Some(shop.title.clone());
                    bot.afk_shop = Some(AfkBotShop {
                        shop_id: shop.id,
                        store_type: shop.store_type,
                        title: shop.title,
                        package_sale: shop.package_sale,
                        escrow_adena: shop.escrow_adena,
                        revision: shop.revision,
                        lines: shop.lines,
                    });
                }
            }
        }
        // Pass 1: reserve all open crafting stations and already-valid synthetic
        // merchants before any relocation takes slots.
        let mut to_relocate = Vec::new();
        for (idx, bot) in self.bots.iter().enumerate() {
            if bot.afk_shop.is_some()
                || (bot.activity == "merchant" && bot.merchant_title.is_none())
            {
                continue;
            }
            if bot.activity == "crafting" {
                if let Some(craft_shop) = bot.extra_stats.get("craftShop").and_then(Value::as_object) {
                    if craft_shop.get("open").and_then(Value::as_bool).unwrap_or(true) {
                        let craft_town = craft_shop
                            .get("town")
                            .and_then(Value::as_str)
                            .filter(|t| !t.is_empty())
                            .unwrap_or(&bot.town);
                        if find_plaza(craft_town).is_some() {
                            ensure_town_shop_places(
                                &mut self.shop_places,
                                craft_town,
                                self.geodata_cache.as_ref(),
                            );
                        }
                        self.shop_places.occupy(
                            &format!("state:{}", bot.id),
                            craft_town,
                            f64::from(bot.loc_x),
                            f64::from(bot.loc_y),
                        );
                    }
                }
            } else if bot.activity == "merchant" && find_plaza(&bot.town).is_some() {
                ensure_town_shop_places(
                    &mut self.shop_places,
                    &bot.town,
                    self.geodata_cache.as_ref(),
                );
                if is_stall_area(&bot.town, f64::from(bot.loc_x), f64::from(bot.loc_y)) {
                    self.shop_places.occupy(
                        &format!("bot:{}", bot.id),
                        &bot.town,
                        f64::from(bot.loc_x),
                        f64::from(bot.loc_y),
                    );
                } else if is_on_square(&bot.town, f64::from(bot.loc_x), f64::from(bot.loc_y)) {
                    // Only relocate synthetic merchants stranded inside the town square
                    // (e.g. plaza hole, terrace, or margin) so field/spawn merchants stay put.
                    to_relocate.push(idx);
                }
            }
        }
        // Pass 2: relocate out-of-stall synthetic merchants onto free plaza slots.
        for idx in to_relocate {
            let bot = &mut self.bots[idx];
            if let Some(loc) = self
                .shop_places
                .take(&bot.town, &format!("bot:{}", bot.id))
            {
                bot.loc_x = loc.loc_x;
                bot.loc_y = loc.loc_y;
                bot.loc_z = loc.loc_z;
                bot.spot_x = loc.loc_x;
                bot.spot_y = loc.loc_y;
                bot.spot_z = loc.loc_z;
                bot.target_x = loc.loc_x;
                bot.target_y = loc.loc_y;
                bot.target_z = loc.loc_z;
                bot.move_from = (loc.loc_x, loc.loc_y, loc.loc_z);
            }
        }

        if self.bots.is_empty() {
            let cap = config
                .bot_population
                .max_bots
                .min(config.bot_population.max_playing_population.max(1))
                .min(crate::config::HARD_MAX_BOT_POPULATION) as u64;
            let total_starters =
                (config.bot_population.starter_bots_per_race.min(200) as u64 * 5).min(cap);
            let class_mix = &config.bot_population.class_mix;
            let mut queued = 0u64;
            for i in 0..total_starters {
                let seq = self.bot_seq;
                self.bot_seq += 1;
                let (region, class_id) = pick_weighted_class_and_region(class_mix, seq);
                self.pending_spawns.push(PendingSpawn {
                    seq,
                    region,
                    local_index: i,
                    level_hint: None,
                    class_id_override: Some(class_id),
                });
                queued += 1;
            }
            self.push_event("population", format!("Seeded {queued} bots"), now_ms, 1);
            self.next_wave_ms = now_ms + config.bot_population.generated_cold_seed_delay_ms.max(1_000) as i64;
        } else {
            self.bot_seq = self.bots.len() as u64;
            self.next_wave_ms = now_ms + config.bot_population.generated_cold_seed_delay_ms.max(1_000) as i64;
        }
        self.hydrate_parties_from_bots();
        // Delay the first market tick to match the normal 5s cadence so freshly
        // restored cold bots near towns are not hijacked before players connect.
        // Still project already-hydrated AFK/merchant shops immediately so the
        // observer serves real stores (never synthetic fallback rows) on boot.
        self.market.clear();
        for bot in &self.bots {
            if let Some(listing) = market_listing_for_bot(world, bot) {
                self.market.push(listing);
            }
        }
        self.next_market_ms = now_ms.saturating_add(5_000);
        self.start_worker_threads(config, store);
        // Rebuild clan membership from persisted clan rows; player clans stay
        // outside the autonomous bot simulation.
        let bot_ids: std::collections::HashSet<i64> = basics.keys().copied().collect();
        let clans = store.lock().map(|st| st.fetch_clans()).unwrap_or_default();
        for clan in clans {
            if !bot_ids.contains(&clan.leader_id) {
                continue;
            }
            let members: Vec<i64> = store
                .lock()
                .map(|st| st.fetch_clan_members(clan.id))
                .unwrap_or_default()
                .into_iter()
                .map(|m| m.id)
                .collect();
            for m in &members {
                if let Some(&idx) = self.by_id.get(m) {
                    self.bots[idx].clan_id = clan.id;
                }
            }
            self.clan_crest_cache
                .insert(clan.id, (clan.crest_id, clan.ally_id, clan.ally_crest_id));
            self.clans.push(SimClan {
                id: clan.id,
                name: clan.name,
                level: clan.level,
                leader_id: clan.leader_id,
                members,
                founded_at: now_ms,
                at_war_with: Vec::new(),
            });
        }
        self.crest_pack.ensure_bot_clan_crests(
            &self.clans,
            &mut self.clan_crest_cache,
            store,
            now_ms,
            true,
        );
        self.hydrate_clan_wars(store);
    }

    fn hydrate_raid_boss_respawns(&mut self, store: &Arc<Mutex<WorldStore>>, now_ms: i64) {
        let rows = match store.lock() {
            Ok(st) => match st.load_raid_boss_respawns() {
                Ok(rows) => rows,
                Err(err) => {
                    eprintln!("l2-server: failed to hydrate raid_boss_state: {err}");
                    return;
                }
            },
            Err(_) => {
                eprintln!("l2-server: store lock poisoned while hydrating raid_boss_state");
                return;
            }
        };
        let mut expired_ids = Vec::new();
        for (boss_id, respawn_at_ms) in rows {
            if l2_world_data::spawn::grand_boss_respawn_hours(boss_id).is_some() {
                continue;
            }
            let Some(boss) = self.raid_bosses.iter_mut().find(|b| b.npc_id == boss_id) else {
                continue;
            };
            if respawn_at_ms > now_ms {
                boss.alive = false;
                boss.hp = 0.0;
                boss.respawn_at_ms = respawn_at_ms;
            } else {
                expired_ids.push(boss_id);
            }
        }
        if !expired_ids.is_empty() {
            match store.lock() {
                Ok(st) => {
                    for boss_id in expired_ids {
                        if let Err(err) = st.delete_raid_boss_respawn(boss_id) {
                            eprintln!(
                                "l2-server: failed to clear expired raid_boss_state for {boss_id}: {err}"
                            );
                        }
                    }
                }
                Err(_) => {
                    eprintln!(
                        "l2-server: store lock poisoned while clearing expired raid_boss_state"
                    );
                }
            }
        }
    }

    fn hydrate_clan_wars(&mut self, store: &Arc<Mutex<WorldStore>>) {
        let mut wars = match store.lock() {
            Ok(st) => match st.fetch_all_clan_wars() {
                Ok(wars) => wars,
                Err(err) => {
                    eprintln!("l2-server: failed to hydrate clan_wars into living world: {err}");
                    return;
                }
            },
            Err(_) => {
                eprintln!("l2-server: store lock poisoned while hydrating clan_wars");
                return;
            }
        };
        wars.sort_unstable();
        for (attacker_id, defender_id) in wars {
            if attacker_id == defender_id {
                continue;
            }
            if let Some(clan) = self.clans.iter_mut().find(|c| c.id == attacker_id) {
                if !clan.at_war_with.contains(&defender_id) {
                    clan.at_war_with.push(defender_id);
                }
            }
        }
    }

    pub(in crate::game_server) fn remove_clan_war_edge(
        &mut self,
        attacker_id: i64,
        defender_id: i64,
    ) {
        if let Some(clan) = self.clans.iter_mut().find(|c| c.id == attacker_id) {
            clan.at_war_with.retain(|&id| id != defender_id);
        }
    }

    pub(in crate::game_server) fn remove_clan_wars_for_clan(&mut self, clan_id: i64) {
        self.clans.retain(|c| c.id != clan_id);
        self.clan_crest_cache.remove(&clan_id);
        for clan in &mut self.clans {
            clan.at_war_with.retain(|&id| id != clan_id);
        }
    }

    fn start_worker_threads(
        &mut self,
        config: &SimulationConfig,
        store: &Arc<Mutex<WorldStore>>,
    ) {
        // Off-tick bot life persistence.
        if self.persist_tx.is_none() {
            let (tx, rx) = std::sync::mpsc::channel::<PersistCmd>();
            let store_bg = Arc::clone(store);
            let spawned = std::thread::Builder::new()
                .name("l2-bot-persist".to_string())
                .spawn(move || {
                    while let Ok(cmd) = rx.recv() {
                        match cmd {
                            PersistCmd::Upsert(batch) => {
                                if let Ok(mut st) = store_bg.lock() {
                                    let _ = st.upsert_bot_life_states(&batch);
                                }
                            }
                            PersistCmd::Barrier(ack) => {
                                let _ = ack.send(());
                            }
                        }
                    }
                })
                .is_ok();
            if spawned {
                self.persist_tx = Some(tx);
            }
        }
        // Off-tick geodata loading/pathfinding for siege attackers and hot bots.
        if self.geodata_tx.is_none() {
            let geodata_dir = config.geodata_dir.clone();
            if geodata_dir.is_dir() {
                let scanned = scan_available_geo_regions(&geodata_dir);
                if self.geodata_cache.is_none() {
                    self.geodata_cache = Some(Arc::new(Mutex::new(HashMap::new())));
                }
                let (req_tx, req_rx) =
                    std::sync::mpsc::sync_channel::<GeodataRequest>(GEODATA_QUEUE_CAP);
                let (res_tx, res_rx) = std::sync::mpsc::channel::<GeodataResult>();
                if self.geodata_barriers.is_none() {
                    let (_, default_masks) = crate::game_server::geodata::build_siege_castle_barriers();
                    self.geodata_barriers = Some(Arc::new(
                        crate::game_server::geodata::SharedDynamicBarriers::from_defaults(default_masks),
                    ));
                }
                let cache = self.geodata_cache.clone();
                let barriers = self.geodata_barriers.clone();
                match std::thread::Builder::new()
                    .name("l2-geodata".to_string())
                    .spawn(move || {
                        let mut geo = match (cache, barriers) {
                            (Some(shared), Some(shared_barriers)) => {
                                NativeGeodata::new_with_shared(geodata_dir, shared, shared_barriers)
                            }
                            (Some(shared), None) => NativeGeodata::new_with_cache(geodata_dir, shared),
                            _ => NativeGeodata::new(geodata_dir),
                        };
                        let mut reported_missing = HashSet::new();
                        while let Ok(request) = req_rx.recv() {
                            let (route, segment_to) = if request.segmented {
                                match geo.nearest_walkable_point(
                                    request.to.0,
                                    request.to.1,
                                    request.to.2,
                                ) {
                                    Some(snapped) => (
                                        geo.find_path(request.from, snapped),
                                        Some(snapped),
                                    ),
                                    // Fast-reject unwalkable segmented waypoints instead of
                                    // exhausting 24k A* nodes into a solid obstacle interior.
                                    None => (None, Some(request.to)),
                                }
                            } else {
                                (geo.find_path(request.from, request.to), None)
                            };
                            let missing_regions = geo.drain_new_missing_regions(&mut reported_missing);
                            if res_tx
                                .send(GeodataResult {
                                    target: request.target,
                                    route,
                                    missing_regions,
                                    segment_to,
                                    snap_epoch: request.snap_epoch,
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                    }) {
                    Ok(_) => {
                        self.available_geo_regions = scanned;
                        self.geodata_tx = Some(req_tx);
                        self.geodata_rx = Some(res_rx);
                    }
                    Err(err) => {
                        eprintln!("[living-world] failed to spawn l2-geodata worker: {err}");
                    }
                }
            }
        }
    }

    #[cfg(test)]
    pub(super) fn set_test_geo_world(&mut self, gw: l2_geodata_core::GeodataWorld, loaded: (i32, i32)) {
        self.tick_geo_world = Some(gw);
        self.tick_geo_loaded.insert(loaded);
        self.available_geo_regions.insert(loaded);
    }

    fn sync_tick_geo_world(&mut self) {
        let world = self.tick_geo_world.get_or_insert_with(|| {
            let mut w = l2_geodata_core::GeodataWorld::new();
            crate::game_server::geodata::register_default_virtual_obstacles(&mut w);
            let (castles, _) = crate::game_server::geodata::build_siege_castle_barriers();
            let _ = w.set_siege_castles(castles);
            w
        });
        if !self.tick_geo_ch_barriers_synced
            && let Some(halls) = self.geodata_barriers.as_ref().and_then(|b| b.clan_hall_barriers())
        {
            match world.set_clan_hall_barriers(halls.to_vec()) {
                Ok(()) => self.tick_geo_ch_barriers_synced = true,
                Err(err) => eprintln!("[living-world] failed to sync clan hall barriers: {err}"),
            }
        }
        if !self.tick_geo_goe_barriers_synced
            && let Some(doors) = self.geodata_barriers.as_ref().and_then(|b| b.garden_doors())
        {
            match world.set_garden_of_eva_doors(doors.to_vec()) {
                Ok(()) => self.tick_geo_goe_barriers_synced = true,
                Err(err) => eprintln!("[living-world] failed to sync Garden of Eva barriers: {err}"),
            }
        }
        let Some(cache) = &self.geodata_cache else {
            return;
        };
        let new_regions: Vec<((i32, i32), Arc<l2_geodata_core::RegionData>)> = match cache.lock() {
            Ok(map) => map
                .iter()
                .filter(|(k, _)| {
                    !self.tick_geo_loaded.contains(k) && !self.tick_geo_failed.contains(k)
                })
                .map(|(k, v)| (*k, Arc::clone(v)))
                .collect(),
            Err(err) => {
                eprintln!("[living-world] failed to lock geodata cache: {err}");
                return;
            }
        };
        for ((rx, ry), region) in new_regions {
            if let Err(err) = world.register_shared_region(rx, ry, region) {
                eprintln!("[living-world] failed to register region ({rx}_{ry}): {err}");
                self.tick_geo_failed.insert((rx, ry));
                self.available_geo_regions.remove(&(rx, ry));
            } else {
                self.tick_geo_loaded.insert((rx, ry));
            }
        }
    }

    /// Fences queued async bot-life persistence batches so a synchronous
    /// SQLite transaction cannot be overwritten by a stale in-flight snapshot.
    pub(super) fn flush_persist_barrier(&self) {
        if let Some(tx) = &self.persist_tx {
            let (ack_tx, ack_rx) = std::sync::mpsc::sync_channel(1);
            if tx.send(PersistCmd::Barrier(ack_tx)).is_ok() {
                let _ = ack_rx.recv();
            }
        }
    }

    /// Drains pending async bot-life batches, drops the persistence worker
    /// channel, and synchronously flushes the final live snapshot on shutdown.
    /// Idempotent across repeated `close()` / `drop()` calls.
    pub(super) fn flush_on_shutdown(&mut self, store: &Arc<Mutex<WorldStore>>) {
        if self.shutdown_flushed {
            return;
        }
        self.shutdown_flushed = true;
        self.flush_persist_barrier();
        drop(self.persist_tx.take());
        if !self.initialized || self.bots.is_empty() {
            return;
        }
        let now_ms = if self.last_tick_ms > 0 {
            self.last_tick_ms
        } else {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
                .unwrap_or(0)
        };
        let rows: Vec<BotLifeRow> = self
            .bots
            .iter()
            .map(|bot| bot_life_row(bot, now_ms))
            .collect();
        match store.lock() {
            Ok(mut st) => {
                if let Err(err) = st.upsert_bot_life_states(&rows) {
                    eprintln!(
                        "[living-world] failed to persist final bot_life_state batch ({} bot(s)): {err}",
                        rows.len()
                    );
                }
            }
            Err(_) => {
                eprintln!(
                    "[living-world] store lock poisoned while flushing final bot_life_state batch ({} bot(s))",
                    rows.len()
                );
            }
        }
    }

    fn drain_pending_spawns(
        &mut self,
        world: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        now_ms: i64,
        max_level: u32,
    ) {
        const MAX_SPAWNS_PER_TICK: usize = 8;
        let take = self.pending_spawns.len().min(MAX_SPAWNS_PER_TICK);
        let mut new_life_rows = Vec::with_capacity(take);
        for _ in 0..take {
            let pending = self.pending_spawns.remove(0);
            if let Some(bot) = make_bot_with_class(
                world,
                &self.spots,
                store,
                pending.seq,
                pending.region,
                pending.local_index,
                pending.level_hint,
                now_ms,
                max_level,
                pending.class_id_override,
                Some(&mut self.shop_places),
                self.geodata_cache.as_ref(),
            ) {
                // Persist initial bot_life_state rows immediately so newly spawned
                // bots are visible to synchronous SQLite transactions (e.g.
                // open_bot_afk_trade_shop and cold AFK settlements) before the next
                // periodic persist flush.
                new_life_rows.push(bot_life_row(&bot, now_ms));
                self.add_bot(bot);
            }
        }
        if !new_life_rows.is_empty() {
            match store.lock() {
                Ok(mut st) => {
                    if let Err(err) = st.upsert_bot_life_states(&new_life_rows) {
                        eprintln!(
                            "[living-world] failed to persist initial bot_life_state batch ({} bot(s)): {err}",
                            new_life_rows.len()
                        );
                    }
                }
                Err(err) => {
                    eprintln!(
                        "[living-world] WorldStore lock poisoned while persisting initial bot_life_state batch ({} bot(s)): {err}",
                        new_life_rows.len()
                    );
                }
            }
        }
        if take > 0 {
            self.push_event(
                "population",
                format!("Spawned {take} bots ({} live)", self.bots.len()),
                now_ms,
                1,
            );
        }
    }

    fn schedule_wave(&mut self, config: &SimulationConfig, now_ms: i64) {
        let pop = &config.bot_population;
        let cap = pop
            .max_bots
            .min(pop.max_playing_population.max(1))
            .min(crate::config::HARD_MAX_BOT_POPULATION) as usize;
        let batch = pop.generated_cold_batch_size.max(1) as usize;
        let mut queued = 0usize;
        let class_mix = &pop.class_mix;
        for _ in 0..batch {
            if self.bots.len() + self.pending_spawns.len() >= cap {
                break;
            }
            let seq = self.bot_seq;
            let (region, class_id) = pick_weighted_class_and_region(class_mix, seq);
            let local_index = seq;
            let level_hint = Some(1 + (hash64(seq ^ 0xABCD) % 45) as i32);
            self.bot_seq += 1;
            self.pending_spawns.push(PendingSpawn {
                seq,
                region,
                local_index,
                level_hint,
                class_id_override: Some(class_id),
            });
            queued += 1;
        }
        if queued > 0 {
            self.push_event(
                "population",
                format!("Queued {queued} bot wave"),
                now_ms,
                1,
            );
        }
    }

    pub(super) fn clear_castle_route_state(&mut self, cleared_ids: &[u32]) {
        for &id in cleared_ids {
            self.castle_route_retry_after.remove(&id);
            self.castle_route_attempts.remove(&id);
        }
    }

    /// Test-only convenience wrapper around [`Self::tick_with_sieges`].
    /// Uses an ephemeral empty `player_clan_wars` set and drops any mutations;
    /// production code must call [`Self::tick_with_sieges`] with live war state.
    #[cfg(test)]
    pub(super) fn tick(
        &mut self,
        world: &LoadedWorldData,
        config: &SimulationConfig,
        store: &Arc<Mutex<WorldStore>>,
        now_ms: i64,
        players: &[(i64, f64, f64)],
    ) {
        let mut sieges = std::mem::take(&mut self.sieges);
        let mut cleared = std::mem::take(&mut self.cleared_siege_registrations);
        let newly_activated = if config.sieges.enabled {
            let mut act = Vec::new();
            for castle in &mut sieges {
                if !castle.active && now_ms >= castle.ends_at {
                    let interval = castle.interval_ms.max(1);
                    let lead = castle.lead_ms;
                    let duration = castle.duration_ms.max(1);
                    let next = l2_siege_core::rules::next_start_at(
                        castle.starts_at as f64,
                        now_ms as f64,
                        interval as f64,
                        lead as f64,
                    ) as i64;
                    castle.starts_at = next;
                    castle.ends_at = next + duration;
                    castle.route = None;
                    castle.route_requested = false;
                    castle.registrations.clear();
                    cleared.push(castle.id);
                } else if !castle.active && now_ms >= castle.starts_at && now_ms < castle.ends_at {
                    castle.active = true;
                    castle.score = 0.0;
                    act.push(castle.id);
                }
            }
            act
        } else {
            Vec::new()
        };
        let mut player_clan_wars = HashSet::new();
        self.tick_with_sieges(
            world,
            config,
            store,
            now_ms,
            players,
            &mut sieges,
            &mut cleared,
            &newly_activated,
            &mut player_clan_wars,
        );
        self.sieges = sieges;
        self.cleared_siege_registrations = cleared;
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::game_server) fn tick_with_sieges(
        &mut self,
        world: &LoadedWorldData,
        config: &SimulationConfig,
        store: &Arc<Mutex<WorldStore>>,
        now_ms: i64,
        players: &[(i64, f64, f64)],
        sieges: &mut [CastleState],
        cleared_siege_registrations: &mut Vec<u32>,
        newly_activated_sieges: &[u32],
        player_clan_wars: &mut HashSet<(i64, i64)>,
    ) {
        if !self.initialized {
            self.initialize(world, config, store, now_ms);
        }
        self.last_tick_ms = now_ms;
        // Staged spawning: queue generated cold waves and drain a bounded
        // number of bot creations per tick.
        if config.bot_population.enabled && now_ms >= self.next_wave_ms {
            self.schedule_wave(config, now_ms);
            self.next_wave_ms =
                now_ms + config.bot_population.generated_cold_seed_delay_ms.max(1_000) as i64;
        }
        if !self.pending_spawns.is_empty() {
            self.drain_pending_spawns(world, store, now_ms, config.effective_max_level());
        }

        // Refresh cached geodata view once per tick before cold->hot activation
        // and hot-bot movement so both share the same loaded region snapshot.
        self.sync_tick_geo_world();

        // Hot/cold "flashlight": players promote nearby bots to hot actors, and
        // single-hop co-promote eligible hunting party mates within 1500u (3D)
        // so cold-sim and hot-sim never split a co-promoted party.
        let activation = config.bot_population.activation_radius.max(0.0);
        let activation_sq = activation * activation;
        let mut hot_near = vec![false; self.bots.len()];
        let mut co_promote_triggers: Vec<usize> = Vec::new();
        for (idx, bot) in self.bots.iter().enumerate() {
            let bx = f64::from(bot.loc_x);
            let by = f64::from(bot.loc_y);
            let mut near = false;
            for &(_, px, py) in players {
                let dx = bx - px;
                let dy = by - py;
                if dx * dx + dy * dy <= activation_sq {
                    near = true;
                    break;
                }
            }
            if near {
                hot_near[idx] = true;
                if is_party_copromote_eligible(bot) {
                    co_promote_triggers.push(idx);
                }
            }
        }
        if !co_promote_triggers.is_empty() {
            if self.party_by_id.len() != self.parties.len() {
                self.rebuild_party_indexes();
            }
            for trigger_idx in co_promote_triggers {
                let trigger_bot = &self.bots[trigger_idx];
                if players.iter().any(|&(pid, _, _)| pid == trigger_bot.id) {
                    continue;
                }
                let Some(pid) = self.party_id_for_bot(trigger_bot.id) else {
                    continue;
                };
                if trigger_bot.party_id.as_deref() != Some(pid) {
                    continue;
                }
                let Some(party) = self.party_by_id(pid) else {
                    continue;
                };
                let (tx, ty, tz) = (
                    f64::from(trigger_bot.loc_x),
                    f64::from(trigger_bot.loc_y),
                    f64::from(trigger_bot.loc_z),
                );
                for &mate_id in &party.members {
                    let Some(&mate_idx) = self.by_id.get(&mate_id) else {
                        continue;
                    };
                    if hot_near[mate_idx] || players.iter().any(|&(pid, _, _)| pid == mate_id) {
                        continue;
                    }
                    let mate = &self.bots[mate_idx];
                    if !is_party_copromote_eligible(mate)
                        || mate.party_id.as_deref() != Some(pid)
                    {
                        continue;
                    }
                    let dx = f64::from(mate.loc_x) - tx;
                    let dy = f64::from(mate.loc_y) - ty;
                    let dz = f64::from(mate.loc_z) - tz;
                    if dx * dx + dy * dy + dz * dz < PARTY_CO_PROMOTION_RANGE_SQ {
                        hot_near[mate_idx] = true;
                    }
                }
            }
        }
        let act_geo_world = self.tick_geo_world.as_ref();
        let act_loaded = &self.tick_geo_loaded;
        for (idx, bot) in self.bots.iter_mut().enumerate() {
            let near = hot_near[idx];
            let was_hot = bot.phase == "hot";
            let now_hot = near || bot.activity == "party_companion";
            let want_phase = if now_hot { "hot" } else { "cold" };
            if bot.phase != want_phase {
                bot.phase.clear();
                bot.phase.push_str(want_phase);
            }
            // On cold->hot promotion, arm a one-time floor/obstacle snap (retried
            // automatically once the bot's `.l2j` region finishes loading into
            // `tick_geo_loaded`) and clear unvalidated cold leg timers.
            if !was_hot && now_hot {
                bot.needs_geo_snap = !bot.dead
                    && !is_seated_bot(bot)
                    && bot.activity != "party_companion"
                    && bot.activity != "olympiad";
                bot.move_from = (bot.loc_x, bot.loc_y, bot.loc_z);
                bot.move_started_ms = now_ms;
                bot.move_ends_ms = now_ms;
                reset_move_progress(bot, now_ms);
            } else if !now_hot {
                bot.needs_geo_snap = false;
            }
            if now_hot
                && bot.needs_geo_snap
                && !bot.dead
                && !is_seated_bot(bot)
                && bot.activity != "party_companion"
                && bot.activity != "olympiad"
            {
                if let Some(gw) = act_geo_world {
                    let key = (
                        l2_geodata_core::region_x_of(bot.loc_x),
                        l2_geodata_core::region_y_of(bot.loc_y),
                    );
                    let old_loc = (bot.loc_x, bot.loc_y);
                    let region_loaded = act_loaded.contains(&key);
                    let in_virtual = gw.is_in_virtual_obstacle(bot.loc_x, bot.loc_y);
                    if region_loaded || in_virtual {
                        if snap_bot_to_walkable_stand_point(bot, gw, act_loaded) {
                            bot.geo_snap_epoch = bot.geo_snap_epoch.wrapping_add(1);
                            let move_owned = self.bot_visibility.is_hot_movement_owned(bot.id);
                            if (bot.target_x, bot.target_y) == old_loc || move_owned {
                                bot.target_x = bot.loc_x;
                                bot.target_y = bot.loc_y;
                                bot.target_z = bot.loc_z;
                            }
                            if move_owned {
                                bot.route.clear();
                            }
                            bot.move_from = (bot.loc_x, bot.loc_y, bot.loc_z);
                            bot.move_started_ms = now_ms;
                            bot.move_ends_ms = now_ms;
                            reset_move_progress(bot, now_ms);
                        }
                        let post_key = (
                            l2_geodata_core::region_x_of(bot.loc_x),
                            l2_geodata_core::region_y_of(bot.loc_y),
                        );
                        if act_loaded.contains(&post_key)
                            || !self.available_geo_regions.contains(&post_key)
                        {
                            bot.needs_geo_snap = false;
                        }
                    } else if !self.available_geo_regions.contains(&key) {
                        // Missing region / no-geodata mode: stop polling every tick.
                        bot.needs_geo_snap = false;
                    }
                } else {
                    bot.needs_geo_snap = false;
                }
            }
        }

        // Parallel cold resolution: only non-dead hunting bots whose resolve
        // timer is due. AFK merchants stand in town with an open store and must
        // not resolve cold kills (their stale or placeholder mob fields are not
        // a hunting spot).
        let preset = preset_multiplier(&config.general.progression_preset);
        let exp_mult = (preset * config.general.exp_rate).max(0.0);
        let sp_mult = (preset * config.general.sp_rate).max(0.0);
        let adena_mult = (preset * config.general.adena_rate).max(0.0);
        let due_indices: Vec<usize> = self
            .bots
            .iter()
            .enumerate()
            .filter_map(|(i, b)| {
                (!b.dead
                    && b.phase != "hot"
                    && !is_non_hunting_town_activity(&b.activity)
                    && !is_seated_bot(b)
                    && b.activity != "party_companion"
                    && now_ms >= b.next_resolve_ms)
                    .then_some(i)
            })
            .collect();
        if !due_indices.is_empty() {
            let max_level = config.effective_max_level();
            let bots_ref = &self.bots;
            let deltas: Vec<BotDelta> = due_indices
                .par_iter()
                .map(|&i| {
                    simulate_cold_bot(
                        &bots_ref[i],
                        world,
                        now_ms,
                        exp_mult,
                        sp_mult,
                        adena_mult,
                        max_level,
                    )
                })
                .collect();
            let mut rehunt: Vec<usize> = Vec::new();
            for (slot, delta) in due_indices.into_iter().zip(deltas) {
                let bot = &mut self.bots[slot];
                let level_changed = delta.level != bot.level;
                let class_changed = delta.class_id != bot.class_id;
                let kills_this_round = delta.kills;
                let is_live_player = players.iter().any(|&(pid, _, _)| pid == bot.id);
                if kills_this_round > 0 && !is_live_player {
                    super::cold_economy::record_pending_cold_kills(
                        &mut self.pending_cold_loot,
                        bot,
                        kills_this_round,
                        now_ms,
                    );
                }
                bot.exp = delta.exp;
                bot.sp = delta.sp;
                bot.adena = delta.adena;
                bot.kills = bot.kills.saturating_add(kills_this_round);
                bot.level = delta.level;
                bot.class_id = delta.class_id;
                if class_changed {
                    // JS BotRoles.inferRole({ classId, characterId }): pass the
                    // bot id for split-kit futures and omit level.
                    bot.role = infer_role(&ActorRoleInput {
                        class_id: Some(i64::from(bot.class_id)),
                        level: None,
                        bot_character_id: Some(bot.id),
                    })
                    .to_string();
                }
                bot.max_hp = delta.max_hp;
                bot.max_mp = delta.max_mp;
                bot.hp = delta.hp;
                bot.mp = delta.mp;
                bot.kill_progress = delta.progress;
                bot.last_resolved_ms = delta.last_resolved_ms;
                bot.next_resolve_ms = delta.next_resolve_ms;
                if level_changed
                    && !is_non_hunting_town_activity(&bot.activity)
                    && !is_siege_activity(&bot.activity)
                {
                    rehunt.push(slot);
                }
            }
            for slot in rehunt {
                if let Some(party_id) = self.bots[slot].party_id.clone() {
                    if self.party_by_id.contains_key(&party_id) {
                        let bot_id = self.bots[slot].id;
                        if self.party_leader(&party_id) == Some(bot_id) {
                            let salt = bot_id as u64 ^ 0x9e37;
                            let level = self.bots[slot].level;
                            let home_region = self.bots[slot].home_region.clone();
                            if let Some(spot) = pick_spot_for_region(
                                &self.spots,
                                level,
                                Some(home_region.as_str()),
                                salt,
                            )
                            .cloned()
                            {
                                if let Some(meta) = self.party_meta.get_mut(&party_id) {
                                    meta.spot_id = spot.key.clone();
                                    meta.anchor = (spot.x, spot.y, spot.z);
                                }
                                let spec = SharedSpotSpec::from_bot_spot(&spot);
                                let members = self
                                    .party_by_id
                                    .get(&party_id)
                                    .and_then(|&pi| self.parties.get(pi))
                                    .map(|p| p.members.clone())
                                    .unwrap_or_default();
                                for mid in members {
                                    if let Some(&midx) = self.by_id.get(&mid) {
                                        let hot_move_owned =
                                            self.bot_visibility.is_hot_movement_owned(mid);
                                        sync_bot_to_shared_spot(
                                            &mut self.bots[midx],
                                            &spec,
                                            true,
                                            hot_move_owned,
                                            now_ms,
                                        );
                                    }
                                }
                            }
                        } else {
                            self.align_bot_to_party_spot(slot, now_ms, true);
                        }
                        continue;
                    }
                }
                let salt = self.bots[slot].id as u64 ^ 0x9e37;
                let level = self.bots[slot].level;
                let home_region = self.bots[slot].home_region.clone();
                let spot =
                    pick_spot_for_region(&self.spots, level, Some(home_region.as_str()), salt)
                        .cloned();
                if let Some(spot) = spot {
                    let bot = &mut self.bots[slot];
                    sync_bot_spot_location(bot, &spot, true);
                    bot.route.clear();
                    bot.move_from = (bot.loc_x, bot.loc_y, bot.loc_z);
                    bot.move_started_ms = now_ms;
                    bot.move_ends_ms = now_ms;
                    reset_move_progress(bot, now_ms);
                }
            }
        }

        // Migrate cold merchants whose level crossed into D-grade (Lv 20+) or
        // C-grade+ (Lv 40+) out of starter villages onto mainland markets.
        self.migrate_cold_merchants_to_market_towns(now_ms);

        // Karma-carrying bots are barred from regular towns (`closes_towns`) and
        // must route on foot to Floran Village via `trip_town_plan`. We only
        // update `bot.town`/`bot.current_region` once the bot actually reaches
        // Floran Village (never logically teleporting it on departure).
        if let Some(floran) = l2_world_data::restart::town("floran_village") {
            let floran_coords = (floran.loc_x, floran.loc_y, floran.loc_z);
            for bot in &mut self.bots {
                if let Some(vis_karma) = self.bot_visibility.view_karma_opt(bot.id) {
                    if bot.karma != vis_karma {
                        bot.karma = vis_karma;
                    }
                }
                if bot.dead
                    || is_seated_bot(bot)
                    || is_siege_activity(&bot.activity)
                    || bot.activity == "party_companion"
                    || bot.activity == "olympiad"
                {
                    continue;
                }
                if !l2_world_data::restart::closes_towns(bot.karma) {
                    continue;
                }
                let already_floran = bot.town.eq_ignore_ascii_case("floran_village")
                    || bot.town.eq_ignore_ascii_case(floran.name);
                if already_floran {
                    continue;
                }
                let dist_to_floran = flat_dist(
                    f64::from(bot.loc_x),
                    f64::from(bot.loc_y),
                    f64::from(floran_coords.0),
                    f64::from(floran_coords.1),
                );
                if dist_to_floran <= l2_bot_travel_core::cold_trip_safety::TOWN_RADIUS {
                    bot.town = floran.name.to_string();
                    bot.current_region = floran.key.to_string();
                    continue;
                }
                let floran_backoff = self
                    .geo_failed_until
                    .get(&bot.id)
                    .is_some_and(|&(failed_goal, until)| {
                        now_ms < until
                            && flat_dist(
                                f64::from(failed_goal.0),
                                f64::from(failed_goal.1),
                                f64::from(floran_coords.0),
                                f64::from(floran_coords.1),
                            ) <= 64.0
                    });
                if floran_backoff {
                    continue;
                }
                let final_goal = bot_final_goal(bot);
                let goal_near_floran = flat_dist(
                    f64::from(final_goal.0),
                    f64::from(final_goal.1),
                    f64::from(floran_coords.0),
                    f64::from(floran_coords.1),
                ) <= 64.0;
                let already_heading_to_floran = goal_near_floran
                    && (bot.move_ends_ms > now_ms
                        || !bot.route.is_empty()
                        || self.pending_geo_bots.contains(&bot.id));
                if already_heading_to_floran {
                    continue;
                }
                let start_town =
                    l2_world_data::restart::closest_town(bot.loc_x, bot.loc_y, Some(bot.loc_z));
                let start_coords = (start_town.loc_x, start_town.loc_y, start_town.loc_z);
                // First evaluate the requested town; `trip_town_plan` refuses non-Floran
                // destinations when `closes_towns(bot.karma)` is true.
                let requested = plan_bot_town_trip(
                    bot,
                    &bot.town,
                    (bot.target_x, bot.target_y, bot.target_z),
                    start_coords,
                    true,
                    1.0,
                    false,
                );
                if requested.is_none() {
                    if let Some(fallback) = plan_bot_town_trip(
                        bot,
                        floran.key,
                        floran_coords,
                        start_coords,
                        false,
                        0.0,
                        false,
                    ) {
                        bot.target_x = floran_coords.0;
                        bot.target_y = floran_coords.1;
                        bot.target_z = floran_coords.2;
                        bot.move_from = (bot.loc_x, bot.loc_y, bot.loc_z);
                        bot.move_started_ms = now_ms;
                        bot.move_ends_ms = if bot.phase == "hot" {
                            now_ms
                        } else {
                            now_ms + fallback.duration_ms.max(1_000.0) as i64
                        };
                        bot.route.clear();
                        reset_move_progress(bot, now_ms);
                    }
                }
            }
        }

        // Drain completed async routes and dispatch due shared castle route requests
        // BEFORE the per-bot hot loop so siege routing is never starved by 256+ blocked hot bots.
        self.drain_geodata_results_with_sieges(sieges);
        let siege_due = now_ms >= self.next_siege_tick_ms
            || !newly_activated_sieges.is_empty()
            || sieges.iter().any(|c| c.active && now_ms >= c.ends_at);
        if siege_due {
            self.tick_sieges_with_castles(
                config,
                Some(store),
                now_ms,
                sieges,
                cleared_siege_registrations,
                newly_activated_sieges,
            );
            self.next_siege_tick_ms = now_ms + 1_000;
        }

        // Hot bots (and siege attackers on a geodata route) move using the
        // travel core's run timing, geodata wall checks, and JS MoveTo.js stuck recovery.
        let in_flight_castle_goals: Vec<(i64, i32, i32)> = sieges
            .iter()
            .filter_map(|c| {
                // Suppress per-bot herald requests whenever an active castle has no
                // shared route yet (whether in flight, queue-full, or awaiting retry).
                if c.active && c.route.is_none() {
                    Some((c.attacker_clan_id?, c.herald_x, c.herald_y))
                } else {
                    None
                }
            })
            .collect();
        let mut geo_disconnected = false;
        let geo_world = self.tick_geo_world.as_ref();
        let geo_barriers = self.geodata_barriers.as_deref();
        let avail_regions = &self.available_geo_regions;
        let loaded_regions = &self.tick_geo_loaded;
        let geo_tx = &self.geodata_tx;
        let pending_geo = &mut self.pending_geo_bots;
        let geo_failed = &mut self.geo_failed_until;
        let pve_active_ref = &self.bot_visibility;
        for bot in &mut self.bots {
            if bot.dead
                || is_seated_bot(bot)
                || bot.activity == "party_companion"
                || bot.activity == "olympiad"
                || pve_active_ref.is_hot_movement_owned(bot.id)
                || pve_active_ref.is_retaliating(bot.id)
            {
                continue;
            }
            if bot.phase != "hot" && bot.activity != "siege" {
                continue;
            }
            let tgt = (bot.target_x, bot.target_y, bot.target_z);
            if now_ms < bot.move_ends_ms && now_ms >= bot.move_started_ms {
                // Approved legs run to completion without re-running Bresenham
                // `walk_straight` on linearly interpolated un-snapped coords;
                // only reject if the destination enters a virtual obstacle.
                if geo_world.is_some_and(|gw| gw.is_in_virtual_obstacle(tgt.0, tgt.1)) {
                    hold_or_stop_bot(bot, now_ms);
                    continue;
                }
                let pos = trip_position_at(
                    true,
                    bot.move_started_ms as f64,
                    bot.move_ends_ms as f64,
                    bot.move_ends_ms as f64,
                    f64::from(bot.move_from.0),
                    f64::from(bot.move_from.1),
                    f64::from(bot.move_from.2),
                    f64::from(bot.target_x),
                    f64::from(bot.target_y),
                    f64::from(bot.target_z),
                    now_ms as f64,
                );
                bot.loc_x = pos.loc_x as i32;
                bot.loc_y = pos.loc_y as i32;
                let stepped_z = pos.loc_z as i32;
                bot.loc_z = geo_world
                    .and_then(|gw| gw.floor_z(bot.loc_x, bot.loc_y, stepped_z))
                    .unwrap_or(stepped_z);
                if sample_move_progress_stalled(bot, now_ms) {
                    stop_bot_movement(bot, now_ms);
                    bot.route.clear();
                }
            } else {
                // Snap finished leg to its validated target so short legs do not
                // leave a non-zero residual and re-arm move_ends_ms indefinitely.
                let leg_finished =
                    now_ms >= bot.move_ends_ms && bot.move_ends_ms > bot.move_started_ms;
                if leg_finished {
                    bot.loc_x = bot.target_x;
                    bot.loc_y = bot.target_y;
                    bot.loc_z = bot.target_z;
                    bot.move_from = (bot.loc_x, bot.loc_y, bot.loc_z);
                    bot.move_started_ms = now_ms;
                    bot.move_ends_ms = now_ms;
                    reset_move_progress(bot, now_ms);
                }
                // Advance route waypoints only after completing the current leg or
                // when already standing on the target waypoint, so held/pending legs
                // never erode queued waypoints while awaiting A*, regions, or backoff.
                if (leg_finished || (bot.loc_x, bot.loc_y) == (bot.target_x, bot.target_y))
                    && !bot.route.is_empty()
                {
                    let next = bot.route.remove(0);
                    bot.target_x = next.0;
                    bot.target_y = next.1;
                    bot.target_z = next.2;
                }
                if (bot.loc_x, bot.loc_y) == (bot.target_x, bot.target_y)
                    && bot.route.is_empty()
                    && matches!(bot.activity.as_str(), "idle" | "resting" | "shopping")
                    && !l2_world_data::restart::closes_towns(bot.karma)
                    && now_ms >= bot.next_ambient_move_ms
                {
                    let cur_key = (
                        l2_geodata_core::region_x_of(bot.loc_x),
                        l2_geodata_core::region_y_of(bot.loc_y),
                    );
                    if geo_world.is_some()
                        && avail_regions.contains(&cur_key)
                        && !loaded_regions.contains(&cur_key)
                    {
                        // Trigger lazy loading of the bot's geodata region instead of
                        // spinning forever when no movement A* request has touched it yet.
                        if let Some(tx) = geo_tx {
                            if pending_geo.insert(bot.id) {
                                let cur = (bot.loc_x, bot.loc_y, bot.loc_z);
                                let req = GeodataRequest {
                                    target: GeodataTarget::Bot {
                                        bot_id: bot.id,
                                        goal: cur,
                                    },
                                    from: cur,
                                    to: cur,
                                    segmented: false,
                                    snap_epoch: bot.geo_snap_epoch,
                                };
                                match tx.try_send(req) {
                                    Ok(()) => {}
                                    Err(std::sync::mpsc::TrySendError::Full(_)) => {
                                        pending_geo.remove(&bot.id);
                                    }
                                    Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                                        pending_geo.remove(&bot.id);
                                        geo_disconnected = true;
                                    }
                                }
                            }
                        }
                        bot.next_ambient_move_ms = now_ms.saturating_add(250);
                        continue;
                    }
                    if let Some((tx, ty, tz)) = pick_ambient_town_point(
                        bot,
                        now_ms,
                        geo_world,
                        avail_regions,
                        loaded_regions,
                        geo_barriers,
                    ) {
                        let cooldown =
                            6_000 + (hash64(bot.id.unsigned_abs() ^ now_ms.unsigned_abs()) % 6_001) as i64;
                        bot.next_ambient_move_ms = now_ms.saturating_add(cooldown);
                        bot.target_x = tx;
                        bot.target_y = ty;
                        bot.target_z = tz;
                        let hot_speed = (bot.phase == "hot")
                            .then(|| pve_active_ref.view_run_speed(bot.id).map(f64::from))
                            .flatten();
                        start_bot_leg_with_speed(bot, now_ms, hot_speed);
                        continue;
                    }
                    bot.next_ambient_move_ms = now_ms.saturating_add(1_000);
                }
                if (bot.loc_x, bot.loc_y) != (bot.target_x, bot.target_y) {
                    let cur = (bot.loc_x, bot.loc_y, bot.loc_z);
                    let next_tgt = (bot.target_x, bot.target_y, bot.target_z);
                    let seg = match geo_world {
                        Some(gw) => check_bot_segment_with_world(
                            gw,
                            avail_regions,
                            loaded_regions,
                            geo_barriers,
                            cur,
                            next_tgt,
                        ),
                        None => SegmentCheck::Clear,
                    };
                    if seg == SegmentCheck::Clear {
                        let hot_speed = (bot.phase == "hot")
                            .then(|| pve_active_ref.view_run_speed(bot.id).map(f64::from))
                            .flatten();
                        start_bot_leg_with_speed(bot, now_ms, hot_speed);
                    } else if let Some(tx) = geo_tx {
                        let goal = bot_final_goal(bot);
                        // Wait for shared castle A* routing instead of flooding the queue
                        // with duplicate per-bot requests toward the same castle herald.
                        if bot.activity == "siege"
                            && in_flight_castle_goals
                                .iter()
                                .any(|&(cid, hx, hy)| cid == bot.clan_id && (goal.0, goal.1) == (hx, hy))
                        {
                            continue;
                        }
                        if geo_failed
                            .get(&bot.id)
                            .is_some_and(|&(fg, until)| fg == goal && now_ms < until)
                        {
                            hold_or_stop_bot(bot, now_ms);
                            continue;
                        }
                        if pending_geo.insert(bot.id) {
                            let seg_to = next_geodata_segment_target(cur, goal);
                            let segmented = seg_to != goal;
                            let req = GeodataRequest {
                                target: GeodataTarget::Bot {
                                    bot_id: bot.id,
                                    goal,
                                },
                                from: cur,
                                to: seg_to,
                                segmented,
                                snap_epoch: bot.geo_snap_epoch,
                            };
                            match tx.try_send(req) {
                                Ok(()) => {}
                                Err(std::sync::mpsc::TrySendError::Full(_)) => {
                                    pending_geo.remove(&bot.id);
                                }
                                Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                                    pending_geo.remove(&bot.id);
                                    geo_disconnected = true;
                                    hold_or_stop_bot(bot, now_ms);
                                }
                            }
                        }
                    } else {
                        hold_or_stop_bot(bot, now_ms);
                    }
                }
            }
        }
        if geo_disconnected {
            self.disable_geodata_worker_with_sieges(sieges);
        }

        // Slain bots revive in place once the respawn delay elapses; the
        // visibility layer detects the dead -> alive transition on its next
        // sync and broadcasts Revive/SocialAction/StatusUpdate to viewers.
        let mut revived_party_bots: Vec<usize> = Vec::new();
        for (idx, bot) in self.bots.iter_mut().enumerate() {
            if bot.dead && now_ms >= bot.respawn_at_ms {
                bot.dead = false;
                bot.hp = bot.max_hp;
                bot.mp = bot.max_mp;
                bot.move_from = (bot.loc_x, bot.loc_y, bot.loc_z);
                bot.move_started_ms = now_ms;
                bot.move_ends_ms = now_ms;
                bot.route.clear();
                reset_bot_resolve_window(bot, now_ms);
                if bot.party_id.is_some() && !is_non_hunting_town_activity(&bot.activity) {
                    revived_party_bots.push(idx);
                }
            }
        }
        for idx in revived_party_bots {
            self.align_bot_to_party_spot(idx, now_ms, true);
        }

        if now_ms >= self.next_party_ms {
            if config.bot_population.enabled && config.bot_population.background_party_enabled {
                self.form_parties();
            }
            self.next_party_ms = now_ms + 15_000;
        }
        if now_ms >= self.next_clan_review_ms {
            self.review_clans(world, config, store, player_clan_wars, now_ms);
            self.next_clan_review_ms =
                now_ms + config.clan_simulation.resolve_interval_ms.max(1_000) as i64;
        }
        if now_ms >= self.next_pvp_review_ms {
            self.review_clan_war_pvp(config, now_ms);
            self.next_pvp_review_ms = now_ms + PVP_REVIEW_INTERVAL_MS;
        }
        if now_ms >= self.next_cwh_review_ms {
            self.review_clan_warehouses(world, config, store, now_ms);
            self.next_cwh_review_ms = now_ms + CWH_REVIEW_INTERVAL_MS;
        }
        if now_ms >= self.next_ch_review_ms {
            self.review_clan_halls(world, config, store, now_ms);
            self.next_ch_review_ms = now_ms + CH_REVIEW_INTERVAL_MS;
        }
        if now_ms >= self.next_enchant_review_ms {
            self.review_bot_enchanting(world, config, store, now_ms);
            self.next_enchant_review_ms = now_ms + ENCHANT_REVIEW_INTERVAL_MS;
        }
        if now_ms >= self.next_cold_economy_review_ms {
            self.review_cold_gear_economy(world, config, store, players, now_ms);
            self.next_cold_economy_review_ms =
                now_ms + super::cold_economy::COLD_ECONOMY_REVIEW_INTERVAL_MS;
        }
        if now_ms >= self.next_cold_manor_review_ms {
            self.flush_persist_barrier();
            self.cold_manor_rng_seq = self.cold_manor_rng_seq.wrapping_add(1);
            let rng_seed = hash64(self.cold_manor_rng_seq ^ (now_ms as u64));
            let summary = super::cold_manor::tick_cold_manor(
                world,
                config,
                store,
                &mut self.bots,
                &self.clans,
                sieges,
                self.cold_manor_cursor,
                now_ms,
                rng_seed,
                super::cold_manor::ColdManorPolicy::default(),
            );
            self.cold_manor_cursor = summary.next_cursor;
            self.next_cold_manor_review_ms =
                now_ms + super::cold_manor::COLD_MANOR_REVIEW_INTERVAL_MS;
            for ev in summary.castles_configured {
                self.push_event(
                    "manor",
                    format!(
                        "Clan {} configured manor for castle {} ({} seeds, {} crops)",
                        ev.clan_id, ev.castle_id, ev.seeds_configured, ev.crops_configured
                    ),
                    now_ms,
                    1,
                );
            }
        }
        if now_ms >= self.next_raid_review_ms {
            self.review_raids(world, config, store, now_ms);
            self.next_raid_review_ms = now_ms + 30_000;
        }
        if now_ms >= self.next_market_ms {
            self.tick_market(world, config, store, now_ms);
            self.next_market_ms = now_ms + 5_000;
        }
        if now_ms >= self.next_persist_ms {
            let rows: Vec<BotLifeRow> = self
                .bots
                .iter()
                .map(|bot| bot_life_row(bot, now_ms))
                .collect();
            if let Some(tx) = &self.persist_tx {
                let _ = tx.send(PersistCmd::Upsert(rows));
            } else if let Ok(mut st) = store.lock() {
                let _ = st.upsert_bot_life_states(&rows);
            }
            self.next_persist_ms = now_ms + PERSIST_INTERVAL_MS;
        }
        self.revision = self.revision.wrapping_add(1);
    }

    pub(super) fn form_parties(&mut self) {
        if self.party_by_id.len() != self.parties.len() {
            self.rebuild_party_indexes();
        }
        let now_ms = self.last_tick_ms;
        if !self.parties.is_empty() {
            // Prune members that permanently left (merchant/crafting/seated/missing),
            // dissolve parties with < 2 active members, and refresh leaders if lost.
            let mut kept = Vec::with_capacity(self.parties.len());
            let mut needs_leader_refresh: Vec<String> = Vec::new();
            for mut party in self.parties.drain(..) {
                let prev_leader = self
                    .party_meta
                    .get(&party.id)
                    .map(|m| m.leader_id)
                    .filter(|&id| id != 0)
                    .or_else(|| party.members.first().copied());
                let mut seen: HashSet<i64> = HashSet::with_capacity(party.members.len());
                let mut retained: Vec<i64> = Vec::with_capacity(party.members.len());
                let mut dropped: Vec<i64> = Vec::new();
                for id in party.members {
                    let active = self
                        .by_id
                        .get(&id)
                        .and_then(|&idx| self.bots.get(idx))
                        .is_some_and(is_party_slot_retained);
                    if active && seen.insert(id) {
                        retained.push(id);
                    } else {
                        dropped.push(id);
                    }
                }
                if retained.len() < 2 {
                    self.party_meta.remove(&party.id);
                    for id in retained.into_iter().chain(dropped) {
                        if let Some(&idx) = self.by_id.get(&id) {
                            let bot = &mut self.bots[idx];
                            if bot.party_id.as_deref() == Some(party.id.as_str()) {
                                bot.party_id = None;
                            }
                            if bot.observing_raid.is_some() {
                                bot.observing_raid = None;
                            }
                        }
                    }
                } else {
                    for id in dropped {
                        if let Some(&idx) = self.by_id.get(&id) {
                            let bot = &mut self.bots[idx];
                            if bot.party_id.as_deref() == Some(party.id.as_str()) {
                                bot.party_id = None;
                            }
                            if bot.observing_raid.is_some() {
                                bot.observing_raid = None;
                            }
                        }
                    }
                    let lost_leader = prev_leader.is_none_or(|lid| !retained.contains(&lid));
                    if lost_leader {
                        needs_leader_refresh.push(party.id.clone());
                    }
                    party.members = retained;
                    kept.push(party);
                }
            }
            self.parties = kept;
            self.rebuild_party_indexes();
            for pid in needs_leader_refresh {
                self.refresh_party_leader(&pid);
            }
        }
        let mut candidates: Vec<(usize, i64, i64, String)> = self
            .bots
            .iter()
            .enumerate()
            .filter(|(_, b)| {
                !b.dead
                    && b.activity == "hunting"
                    && !b.spot_id.is_empty()
                    && b.party_id.is_none()
                    && b.observing_raid.is_none()
                    && b.phase == "cold"
                    && !is_seated_bot(b)
                    && b.merchant_title.is_none()
            })
            .map(|(i, b)| (i, b.id, b.clan_id, b.spot_id.clone()))
            .collect();
        candidates.sort_by_key(|(i, _, _, _)| *i);
        let mut used = vec![false; candidates.len()];
        let mut to_align: Vec<usize> = Vec::new();

        // Top up existing non-raid parties (< 6 members) from compatible free candidates at
        // the same spot so staggered spawns do not leave bots fragmented in 2-bot pairs.
        let top_up_meta: Vec<(bool, Option<(i64, String)>)> = self
            .parties
            .iter()
            .map(|party| {
                let in_raid = self.raid_fights.iter().any(|f| f.party_id == party.id)
                    || party.members.iter().any(|id| {
                        self.by_id
                            .get(id)
                            .and_then(|&idx| self.bots.get(idx))
                            .is_some_and(|b| b.observing_raid.is_some())
                    });
                let leader_id = self
                    .party_meta
                    .get(&party.id)
                    .map(|m| m.leader_id)
                    .filter(|&id| id != 0)
                    .or_else(|| party.members.first().copied());
                let leader = leader_id.and_then(|id| {
                    let &idx = self.by_id.get(&id)?;
                    let b = self.bots.get(idx)?;
                    (b.phase == "cold"
                        && b.activity == "hunting"
                        && !b.spot_id.is_empty()
                        && b.observing_raid.is_none()
                        && !is_seated_bot(b)
                        && b.merchant_title.is_none())
                    .then(|| (b.clan_id, b.spot_id.clone()))
                });
                (in_raid, leader)
            })
            .collect();
        for (pi, (in_raid, leader)) in top_up_meta.iter().enumerate() {
            if *in_raid || self.parties[pi].members.len() >= MAX_COLD_PARTY_SIZE {
                continue;
            }
            let Some((clan_id, spot_id)) = leader.as_ref() else {
                continue;
            };
            for (j, cand) in candidates.iter().enumerate() {
                if self.parties[pi].members.len() >= MAX_COLD_PARTY_SIZE {
                    break;
                }
                if used[j] || self.parties[pi].members.contains(&cand.1) {
                    continue;
                }
                if &cand.3 == spot_id && (*clan_id == 0 || cand.2 == *clan_id) {
                    used[j] = true;
                    self.add_member_to_party_at(pi, cand.1);
                    to_align.push(cand.0);
                }
            }
        }

        for i in 0..candidates.len() {
            if used[i] {
                continue;
            }
            let (_, first_id, clan_id, spot_id) = candidates[i].clone();
            let mut raw_members = vec![first_id];
            for j in (i + 1)..candidates.len() {
                if raw_members.len() >= MAX_COLD_PARTY_SIZE {
                    break;
                }
                if used[j] {
                    continue;
                }
                if candidates[j].3 == spot_id && (clan_id == 0 || candidates[j].2 == clan_id) {
                    used[j] = true;
                    raw_members.push(candidates[j].1);
                }
            }
            if raw_members.len() >= 2 {
                used[i] = true;
                let leader_id = select_party_leader_id(&self.bots, &self.by_id, &raw_members)
                    .unwrap_or(first_id);
                let normalized = normalize_membership(
                    leader_id as f64,
                    &raw_members.iter().map(|v| *v as f64).collect::<Vec<_>>(),
                );
                let mut members: Vec<i64> =
                    normalized.member_ids.iter().map(|v| *v as i64).collect();
                if let Some(pos) = members.iter().position(|&id| id == leader_id) {
                    members.swap(0, pos);
                }
                let id = loop {
                    self.party_seq = self.party_seq.wrapping_add(1);
                    let candidate = format!("native_party_{}", self.party_seq);
                    if !self.party_by_id.contains_key(&candidate) {
                        break candidate;
                    }
                };
                for member in &members {
                    if let Some(&idx) = self.by_id.get(member) {
                        self.bots[idx].party_id = Some(id.clone());
                        to_align.push(idx);
                    }
                }
                let meta = derive_party_meta(
                    &self.bots,
                    &self.by_id,
                    &self.spots,
                    &members,
                    members[0],
                );
                self.insert_party(SimParty { id, members }, meta);
            }
        }

        // Consolidate compatible non-raid parties sharing the same spot and clan when their
        // combined size fits within the 6-member cold-party cap.
        let merge_meta: Vec<(bool, Option<(i64, String)>)> = self
            .parties
            .iter()
            .map(|party| {
                let in_raid = self.raid_fights.iter().any(|f| f.party_id == party.id)
                    || party.members.iter().any(|id| {
                        self.by_id
                            .get(id)
                            .and_then(|&idx| self.bots.get(idx))
                            .is_some_and(|b| b.observing_raid.is_some())
                    });
                let leader_id = self
                    .party_meta
                    .get(&party.id)
                    .map(|m| m.leader_id)
                    .filter(|&id| id != 0)
                    .or_else(|| party.members.first().copied());
                let leader = leader_id.and_then(|id| {
                    let &idx = self.by_id.get(&id)?;
                    let b = self.bots.get(idx)?;
                    (b.phase == "cold"
                        && b.activity == "hunting"
                        && !b.spot_id.is_empty()
                        && b.observing_raid.is_none()
                        && !is_seated_bot(b)
                        && b.merchant_title.is_none())
                    .then(|| (b.clan_id, b.spot_id.clone()))
                });
                (in_raid, leader)
            })
            .collect();
        let mut absorbed = vec![false; self.parties.len()];
        for i in 0..self.parties.len() {
            if absorbed[i] || merge_meta[i].0 || self.parties[i].members.len() >= MAX_COLD_PARTY_SIZE {
                continue;
            }
            let Some((clan_i, spot_i)) = merge_meta[i].1.clone() else {
                continue;
            };
            for j in (i + 1)..self.parties.len() {
                if absorbed[j] || merge_meta[j].0 {
                    continue;
                }
                let Some((clan_j, spot_j)) = merge_meta[j].1.as_ref() else {
                    continue;
                };
                if *spot_j != spot_i || *clan_j != clan_i {
                    continue;
                }
                if self.parties[i].members.len() + self.parties[j].members.len() > MAX_COLD_PARTY_SIZE {
                    continue;
                }
                let target_id = self.parties[i].id.clone();
                let moved = std::mem::take(&mut self.parties[j].members);
                for mid in moved {
                    if !self.parties[i].members.contains(&mid) {
                        self.parties[i].members.push(mid);
                    }
                    self.bot_to_party.insert(mid, target_id.clone());
                    if let Some(&idx) = self.by_id.get(&mid) {
                        self.bots[idx].party_id = Some(target_id.clone());
                        to_align.push(idx);
                    }
                }
                self.party_meta.remove(&self.parties[j].id);
                absorbed[j] = true;
                if self.parties[i].members.len() >= MAX_COLD_PARTY_SIZE {
                    break;
                }
            }
        }
        let mut keep_idx = 0usize;
        self.parties.retain(|_| {
            let keep = !absorbed[keep_idx];
            keep_idx += 1;
            keep
        });
        self.rebuild_party_indexes();
        for idx in to_align {
            self.align_bot_to_party_spot(idx, now_ms, true);
        }
    }

    fn review_clans(
        &mut self,
        _world: &LoadedWorldData,
        config: &SimulationConfig,
        store: &Arc<Mutex<WorldStore>>,
        player_clan_wars: &mut HashSet<(i64, i64)>,
        now_ms: i64,
    ) {
        let clan_cfg = &config.clan_simulation;
        if !clan_cfg.enabled {
            return;
        }
        // Monotonic C4 clan level-up via `l2_clan_core::lifecycle::check_clan_level_up`
        // (capped at CLAN_MAX_LEVEL = 5; never decreases when low-level members join).
        let mut level_up_events: Vec<String> = Vec::new();
        let mut barrier_flushed = false;
        for clan in &mut self.clans {
            if clan.level >= CLAN_MAX_LEVEL {
                continue;
            }
            let Some(&leader_idx) = self.by_id.get(&clan.leader_id) else {
                continue;
            };
            let Some(req) = clan_level_requirement(clan.level) else {
                continue;
            };
            let leader = &self.bots[leader_idx];
            // Cold-sim proof item eligibility: clans earn proof items once the
            // leader reaches the corresponding C4 quest/hunt tier.
            let proof_item_id = match clan.level {
                2 if leader.level >= 35 => req.item_id,
                3 if leader.level >= 40 => req.item_id,
                4 if leader.level >= 50 => req.item_id,
                _ => None,
            };
            if let Ok(outcome) = check_clan_level_up(
                clan.level,
                true,
                false,
                leader.sp,
                leader.adena,
                proof_item_id,
            ) {
                // Fence queued async bot-life batches before writing leader SP/Adena
                // synchronously so stale snapshots cannot overwrite the debit.
                if !barrier_flushed {
                    if let Some(tx) = &self.persist_tx {
                        let (ack_tx, ack_rx) = std::sync::mpsc::sync_channel(1);
                        if tx.send(PersistCmd::Barrier(ack_tx)).is_ok() {
                            let _ = ack_rx.recv();
                        }
                    }
                    barrier_flushed = true;
                }
                let committed = store
                    .lock()
                    .ok()
                    .and_then(|mut st| {
                        st.level_up_bot_clan_atomic(
                            clan.id,
                            clan.level,
                            outcome.next_level,
                            clan.leader_id,
                            outcome.sp_after,
                            outcome.adena_after,
                        )
                        .ok()
                    })
                    .unwrap_or(false);
                if committed {
                    let leader = &mut self.bots[leader_idx];
                    leader.sp = outcome.sp_after;
                    leader.adena = outcome.adena_after;
                    clan.level = outcome.next_level;
                    level_up_events.push(format!("Clan {} leveled up to {}", clan.name, clan.level));
                }
            }
        }
        for msg in level_up_events {
            self.push_event("clan", msg, now_ms, 2);
        }
        self.crest_pack.ensure_bot_clan_crests(
            &self.clans,
            &mut self.clan_crest_cache,
            store,
            now_ms,
            false,
        );
        let quorum = clan_cfg.founder_quorum.max(2) as usize;
        let mut candidates: Vec<usize> = self
            .bots
            .iter()
            .enumerate()
            .filter(|(_, b)| {
                b.clan_id == 0
                    && b.level >= clan_cfg.founder_min_level as i32
                    && !is_seated_bot(b)
                    && b.activity != "party_companion"
                    && b.activity != "olympiad"
            })
            .map(|(i, _)| i)
            .collect();
        candidates.sort_by_key(|&i| self.bots[i].id);
        const MAX_FOUNDINGS_PER_REVIEW: usize = 2;
        let mut founded_this_review = 0usize;
        while candidates.len() >= quorum
            && self.clans.len() < clan_cfg.max_bot_clans as usize
            && founded_this_review < MAX_FOUNDINGS_PER_REVIEW
        {
            let leader_idx = candidates.remove(0);
            let leader_id = self.bots[leader_idx].id;
            let leader_name = self.bots[leader_idx].name.clone();
            let mut members = vec![leader_id];
            while members.len() < quorum.max(5).min(member_limit(0.0) as usize) && !candidates.is_empty()
            {
                let idx = candidates.remove(0);
                members.push(self.bots[idx].id);
            }
            if members.len() < quorum {
                break;
            }
            let mut base_name: String = leader_name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .take(10)
                .collect();
            if base_name.len() < 4 {
                base_name = format!("Native{}", self.clans.len() + 1);
            }
            let mut clan_name = String::new();
            for suffix in 0..32 {
                let candidate = if suffix == 0 {
                    format!("{base_name}Legion")
                } else {
                    format!("{base_name}L{suffix}")
                };
                let Ok(valid) = validate_clan_name(&candidate) else {
                    continue;
                };
                let exists = store
                    .lock()
                    .map(|st| st.clan_by_name(&valid).is_some())
                    .unwrap_or(true);
                if !exists {
                    clan_name = valid;
                    break;
                }
            }
            if clan_name.is_empty() {
                break;
            }
            let created = store
                .lock()
                .ok()
                .and_then(|mut st| st.create_clan(&clan_name, leader_id).ok())
                .map(|c| c.id);
            let Some(clan_id) = created else {
                continue;
            };
            let extra_members: Vec<i64> = members.iter().skip(1).copied().collect();
            let results = store
                .lock()
                .ok()
                .and_then(|mut st| st.add_clan_members_batch(clan_id, &extra_members).ok())
                .unwrap_or_default();
            let applied_members: Vec<i64> = std::iter::once(leader_id)
                .chain(
                    extra_members
                        .iter()
                        .zip(results.iter())
                        .filter(|(_, ok)| **ok)
                        .map(|(member, _)| *member),
                )
                .collect();
            founded_this_review += 1;
            for member in &applied_members {
                if let Some(&idx) = self.by_id.get(member) {
                    self.bots[idx].clan_id = clan_id;
                }
            }
            self.clans.push(SimClan {
                id: clan_id,
                name: clan_name.clone(),
                level: 0,
                leader_id,
                members: applied_members,
                founded_at: now_ms,
                at_war_with: Vec::new(),
            });
            self.push_event("clan", format!("Clan {clan_name} founded"), now_ms, 2);
        }

        // Grow existing clans up to their C4 member limit while respecting the
        // configured share of the bot population that may live in clans.
        if !self.clans.is_empty() && !self.bots.is_empty() {
            let total_bots = self.bots.len();
            let max_members = ((total_bots as f64) * clan_cfg.max_bot_member_share.max(0.0))
                .floor() as usize;
            let mut current_members: usize = self.clans.iter().map(|c| c.members.len()).sum();
            let mut unclanned: Vec<usize> = self
                .bots
                .iter()
                .enumerate()
                .filter(|(_, b)| {
                    b.clan_id == 0
                        && !is_seated_bot(b)
                        && b.activity != "party_companion"
                        && b.activity != "olympiad"
                })
                .map(|(i, _)| i)
                .collect();
            unclanned.sort_by_key(|&i| self.bots[i].id);
            // Collect at most a bounded batch of additions per review and apply
            // them in a single transaction (no per-member autocommit on the tick).
            const MAX_CLAN_GROWTH_PER_REVIEW: usize = 40;
            let mut planned: Vec<(usize, usize, i64, i64)> = Vec::new();
            let mut temp_counts: Vec<usize> =
                self.clans.iter().map(|c| c.members.len()).collect();
            if current_members < max_members {
                for clan_index in 0..self.clans.len() {
                    while current_members < max_members
                        && planned.len() < MAX_CLAN_GROWTH_PER_REVIEW
                    {
                        let Some(pop_idx) = unclanned.pop() else {
                            break;
                        };
                        let limit = member_limit(self.clans[clan_index].level as f64) as usize;
                        if temp_counts[clan_index] >= limit {
                            unclanned.push(pop_idx);
                            break;
                        }
                        temp_counts[clan_index] += 1;
                        let bot_id = self.bots[pop_idx].id;
                        let clan_id = self.clans[clan_index].id;
                        planned.push((clan_index, pop_idx, bot_id, clan_id));
                        current_members += 1;
                    }
                    if unclanned.is_empty()
                        || current_members >= max_members
                        || planned.len() >= MAX_CLAN_GROWTH_PER_REVIEW
                    {
                        break;
                    }
                }
            }
            if !planned.is_empty() {
                let assignments: Vec<(i64, i64)> = planned
                    .iter()
                    .map(|&(_, _, bot_id, clan_id)| (bot_id, clan_id))
                    .collect();
                let results = store
                    .lock()
                    .ok()
                    .and_then(|mut st| st.assign_clan_members_batch(&assignments).ok())
                    .unwrap_or_default();
                for ((clan_index, pop_idx, bot_id, clan_id), ok) in
                    planned.into_iter().zip(results.into_iter())
                {
                    if ok {
                        self.bots[pop_idx].clan_id = clan_id;
                        self.clans[clan_index].members.push(bot_id);
                    }
                }
            }
        }

        // Clan wars: pair distinct clans when enabled and persist both directed edges atomically.
        const BOT_MAX_OUTGOING_WARS: usize = 2;
        const C4_MAX_OUTGOING_WARS: usize = 30;
        let outgoing_cap = BOT_MAX_OUTGOING_WARS.min(C4_MAX_OUTGOING_WARS);
        let outgoing_count = |clan: &SimClan, wars: &HashSet<(i64, i64)>| -> usize {
            let mut count = clan.at_war_with.len();
            for &(att, def) in wars {
                if att == clan.id && def != clan.id && !clan.at_war_with.contains(&def) {
                    count += 1;
                }
            }
            count
        };
        if config.clan_wars.enabled && self.clans.len() >= 2 {
            for a in 0..self.clans.len() {
                if outgoing_count(&self.clans[a], player_clan_wars) >= outgoing_cap {
                    continue;
                }
                if let Some(b) = (a + 1..self.clans.len()).find(|&b| {
                    let ca = &self.clans[a];
                    let cb = &self.clans[b];
                    ca.id != cb.id
                        && outgoing_count(cb, player_clan_wars) < outgoing_cap
                        && !ca.at_war_with.contains(&cb.id)
                        && !cb.at_war_with.contains(&ca.id)
                        && !player_clan_wars.contains(&(ca.id, cb.id))
                        && !player_clan_wars.contains(&(cb.id, ca.id))
                }) {
                    let id_a = self.clans[a].id;
                    let id_b = self.clans[b].id;
                    let name_a = self.clans[a].name.clone();
                    let name_b = self.clans[b].name.clone();
                    let persisted = match store.lock() {
                        Ok(mut st) => st.declare_clan_war_pair(id_a, id_b, now_ms),
                        Err(_) => {
                            eprintln!(
                                "l2-server: store lock poisoned while persisting clan war pair ({id_a}, {id_b})"
                            );
                            continue;
                        }
                    };
                    match persisted {
                        Ok((ab_inserted, ba_inserted)) => {
                            if !self.clans[a].at_war_with.contains(&id_b) {
                                self.clans[a].at_war_with.push(id_b);
                            }
                            if !self.clans[b].at_war_with.contains(&id_a) {
                                self.clans[b].at_war_with.push(id_a);
                            }
                            player_clan_wars.insert((id_a, id_b));
                            player_clan_wars.insert((id_b, id_a));
                            if ab_inserted || ba_inserted {
                                self.push_event(
                                    "clan_war",
                                    format!("{name_a} declared war on {name_b}"),
                                    now_ms,
                                    3,
                                );
                            }
                        }
                        Err(err) => {
                            eprintln!(
                                "l2-server: failed to persist clan war pair ({id_a}, {id_b}): {err}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// Periodic calm cold clan-war PvP skirmish resolver between mutually
    /// warring bot clans whose eligible cold hunting members overlap in level
    /// band (`|level_a - level_b| <= DEFAULT_MAX_LEVEL_GAP`).
    ///
    /// Authentic C4 rule: mutual clan-war kills grant `+1` PvP with `0` PK and
    /// `0` karma. The loser enters the standard short death/respawn recovery
    /// state (`BOT_REVIVE_MS`) so cold hunting never catches up on dead time.
    fn review_clan_war_pvp(&mut self, config: &SimulationConfig, now_ms: i64) {
        if !config.clan_wars.enabled || !config.bot_population.enabled || self.clans.len() < 2 {
            return;
        }
        let clan_war_sets: HashMap<i64, HashSet<i64>> = self
            .clans
            .iter()
            .filter(|c| c.id > 0 && !c.at_war_with.is_empty())
            .map(|c| (c.id, c.at_war_with.iter().copied().collect()))
            .collect();
        let clan_names: HashMap<i64, String> = self
            .clans
            .iter()
            .filter(|c| c.id > 0)
            .map(|c| (c.id, c.name.clone()))
            .collect();
        let mut mutual_pairs: Vec<(i64, i64)> = Vec::new();
        for (&a_id, a_wars) in &clan_war_sets {
            for &b_id in a_wars {
                if a_id < b_id
                    && clan_war_sets
                        .get(&b_id)
                        .is_some_and(|b_wars| b_wars.contains(&a_id))
                {
                    mutual_pairs.push((a_id, b_id));
                }
            }
        }
        if mutual_pairs.is_empty() {
            return;
        }
        mutual_pairs.sort_unstable();

        let warring_clan_ids: HashSet<i64> = mutual_pairs
            .iter()
            .flat_map(|&(a, b)| [a, b])
            .collect();
        let mut eligible_by_clan: HashMap<i64, Vec<usize>> = HashMap::new();
        let mut eligible_by_clan_region: HashMap<i64, HashMap<&str, Vec<usize>>> = HashMap::new();
        for (idx, bot) in self.bots.iter().enumerate() {
            if warring_clan_ids.contains(&bot.clan_id)
                && bot.phase != "hot"
                && !bot.dead
                && bot.activity != "dead"
                && !is_siege_activity(&bot.activity)
                && bot.activity != "raid"
                && bot.activity != "party_companion"
                && bot.observing_raid.is_none()
                && !is_seated_bot(bot)
                && !is_non_hunting_town_activity(&bot.activity)
            {
                eligible_by_clan.entry(bot.clan_id).or_default().push(idx);
                if !bot.current_region.is_empty() {
                    eligible_by_clan_region
                        .entry(bot.clan_id)
                        .or_default()
                        .entry(bot.current_region.as_str())
                        .or_default()
                        .push(idx);
                }
            }
        }
        if eligible_by_clan.is_empty() {
            return;
        }
        for roster in eligible_by_clan.values_mut() {
            roster.sort_unstable_by_key(|&idx| self.bots[idx].level);
        }
        for by_region in eligible_by_clan_region.values_mut() {
            for roster in by_region.values_mut() {
                roster.sort_unstable_by_key(|&idx| self.bots[idx].level);
            }
        }

        let pair_count = mutual_pairs.len();
        let start = self.pvp_review_cursor % pair_count;
        let mut used: HashSet<usize> = HashSet::new();
        let mut selected_pairs: Vec<(usize, usize)> = Vec::new();
        let mut last_offset = 0usize;
        for offset in 0..pair_count {
            if selected_pairs.len() >= MAX_PVP_SKIRMISHES_PER_REVIEW {
                break;
            }
            last_offset = offset;
            let (clan_a_id, clan_b_id) = mutual_pairs[(start + offset) % pair_count];
            let (Some(roster_a), Some(roster_b)) = (
                eligible_by_clan.get(&clan_a_id),
                eligible_by_clan.get(&clan_b_id),
            ) else {
                continue;
            };
            if roster_a.is_empty() || roster_b.is_empty() {
                continue;
            }
            let mut probes_left = MAX_PVP_PROBES_PER_PAIR;
            let mut matched: Option<(usize, usize)> = None;
            if let (Some(reg_a), Some(reg_b)) = (
                eligible_by_clan_region.get(&clan_a_id),
                eligible_by_clan_region.get(&clan_b_id),
            ) {
                let smaller = if reg_a.len() <= reg_b.len() { reg_a } else { reg_b };
                let mut shared_regions: Vec<&str> = smaller
                    .keys()
                    .copied()
                    .filter(|r| reg_a.contains_key(r) && reg_b.contains_key(r))
                    .collect();
                if !shared_regions.is_empty() {
                    shared_regions.sort_unstable();
                    let reg_len_u64 = u64::try_from(shared_regions.len()).unwrap_or(1);
                    let reg_off = usize::try_from(self.pvp_rng_seq % reg_len_u64).unwrap_or(0);
                    for ri in 0..shared_regions.len() {
                        if probes_left == 0 {
                            break;
                        }
                        let region = shared_regions[(reg_off + ri) % shared_regions.len()];
                        if let (Some(ra), Some(rb)) = (reg_a.get(region), reg_b.get(region)) {
                            matched = find_bounded_level_match(
                                &self.bots,
                                ra,
                                rb,
                                &used,
                                self.pvp_rng_seq,
                                &mut probes_left,
                            );
                            if matched.is_some() {
                                break;
                            }
                        }
                    }
                }
            }
            if matched.is_none() && probes_left > 0 {
                matched = find_bounded_level_match(
                    &self.bots,
                    roster_a,
                    roster_b,
                    &used,
                    self.pvp_rng_seq,
                    &mut probes_left,
                );
            }
            if let Some((idx_a, idx_b)) = matched {
                used.insert(idx_a);
                used.insert(idx_b);
                selected_pairs.push((idx_a, idx_b));
            }
        }
        drop(eligible_by_clan_region);
        drop(eligible_by_clan);

        for (idx_a, idx_b) in selected_pairs {
            let bot_a = &self.bots[idx_a];
            let bot_b = &self.bots[idx_b];
            let seq = self.pvp_rng_seq;
            self.pvp_rng_seq = self.pvp_rng_seq.wrapping_add(1);
            let seed = hash64(
                now_ms.cast_unsigned()
                    ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    ^ bot_a.id.cast_unsigned().rotate_left(19)
                    ^ bot_b.id.cast_unsigned().rotate_left(37),
            );
            let Ok(outcome) = resolve_clan_war_skirmish(ColdWarSkirmishInput {
                a: ColdWarCombatant {
                    id: bot_a.id,
                    clan_id: bot_a.clan_id,
                    level: bot_a.level,
                    karma: bot_a.karma,
                    pvp: bot_a.pvp,
                    pk: 0,
                    power_bps: BASE_POWER_BPS,
                },
                b: ColdWarCombatant {
                    id: bot_b.id,
                    clan_id: bot_b.clan_id,
                    level: bot_b.level,
                    karma: bot_b.karma,
                    pvp: bot_b.pvp,
                    pk: 0,
                    power_bps: BASE_POWER_BPS,
                },
                a_at_war_with_b: true,
                b_at_war_with_a: true,
                max_level_gap: DEFAULT_MAX_LEVEL_GAP,
                seed,
            }) else {
                continue;
            };
            debug_assert_eq!(outcome.pk_delta, 0);
            debug_assert_eq!(outcome.karma_delta, 0);
            let (win_idx, lose_idx) = if outcome.winner_id == bot_a.id {
                (idx_a, idx_b)
            } else {
                (idx_b, idx_a)
            };
            let winner_name = {
                // `kills` tracks PvE mob kills only; mutual clan-war PvP kills update `pvp`.
                let winner = &mut self.bots[win_idx];
                winner.pvp = winner.pvp.saturating_add(outcome.pvp_delta);
                winner.name.clone()
            };
            let loser_name = {
                let loser = &mut self.bots[lose_idx];
                loser.dead = true;
                loser.hp = 0.0;
                loser.respawn_at_ms =
                    now_ms.saturating_add(i64::try_from(BOT_REVIVE_MS).unwrap_or(8_000));
                loser.deaths = loser.deaths.saturating_add(1);
                reset_bot_resolve_window(loser, now_ms);
                loser.name.clone()
            };
            let win_clan = clan_names
                .get(&outcome.winner_clan_id)
                .map(String::as_str)
                .unwrap_or("Unknown");
            let lose_clan = clan_names
                .get(&outcome.loser_clan_id)
                .map(String::as_str)
                .unwrap_or("Unknown");
            self.push_event(
                "pvp",
                format!("{winner_name} ({win_clan}) defeated {loser_name} ({lose_clan}) in clan war"),
                now_ms,
                2,
            );
        }
        self.pvp_review_cursor = (start + last_offset + 1) % pair_count;
    }

    /// Periodic bot clan warehouse (CWH) contribution review.
    /// Moves surplus Adena honestly from non-hot clan leaders' `bot_life_state.adena`
    /// through `items(selfId = 57)` into `clan_warehouse_items` via the real
    /// `WorldStore::clan_warehouse_deposit_batch` (charging the C4 fee per slot).
    fn review_clan_warehouses(
        &mut self,
        world: &LoadedWorldData,
        config: &SimulationConfig,
        store: &Arc<Mutex<WorldStore>>,
        now_ms: i64,
    ) {
        if !config.clan_simulation.enabled || self.clans.is_empty() {
            return;
        }
        let mut eligible = Vec::new();
        for clan in &self.clans {
            if i64::from(clan.level) < CLAN_HALL_MIN_LEVEL {
                continue;
            }
            let Some(&leader_idx) = self.by_id.get(&clan.leader_id) else {
                continue;
            };
            let leader = &self.bots[leader_idx];
            if leader.phase == "hot" || is_seated_bot(leader) {
                continue;
            }
            if self
                .cwh_backoff_until_ms
                .get(&clan.id)
                .is_some_and(|&until| now_ms < until)
            {
                continue;
            }
            let level_up_reserve = clan_level_requirement(clan.level)
                .map(|req| req.adena)
                .unwrap_or(0);
            let reserve = BOT_LEADER_PERSONAL_RESERVE.max(level_up_reserve);
            let surplus = leader
                .adena
                .saturating_sub(reserve.saturating_add(WAREHOUSE_DEPOSIT_FEE_PER_SLOT));
            if surplus < BOT_CWH_MIN_DEPOSIT {
                continue;
            }
            eligible.push((clan.id, clan.name.clone(), leader_idx, leader.id, surplus));
        }
        if eligible.is_empty() {
            return;
        }
        let now_sec = now_ms / 1000;
        let auctionable_ids: HashSet<i64> = world
            .clan_halls
            .iter()
            .filter(|d| d.auctionable)
            .map(|d| d.id)
            .collect();
        let plans: Vec<(i64, String, usize, i64, i64)> = {
            let Ok(st) = store.lock() else {
                return;
            };
            let halls = st.fetch_clan_halls();
            let rent_imminent: HashSet<i64> = halls
                .iter()
                .filter(|h| {
                    h.owner_clan_id > 0
                        && auctionable_ids.contains(&h.hall_id)
                        && h.rent_due_at > 0
                        && h.rent_due_at <= now_sec.saturating_add(CH_RENT_PREFUND_SEC)
                })
                .map(|h| h.owner_clan_id)
                .collect();
            let mut out = Vec::new();
            for (clan_id, clan_name, leader_idx, leader_id, surplus) in eligible {
                if rent_imminent.contains(&clan_id) {
                    continue;
                }
                let existing_cwh = st.bot_cwh_adena_row(clan_id).map_or(0, |(_, _, total)| total);
                let headroom = BOT_CWH_ADENA_CAP
                    .saturating_sub(existing_cwh)
                    .min((i32::MAX as i64).saturating_sub(existing_cwh));
                if headroom < BOT_CWH_MIN_DEPOSIT {
                    continue;
                }
                let deposit = (surplus / 100)
                    .saturating_mul(BOT_CWH_DEPOSIT_SHARE_PCT)
                    .min(BOT_CWH_MAX_DEPOSIT_PER_REVIEW)
                    .min(headroom);
                if deposit < BOT_CWH_MIN_DEPOSIT {
                    continue;
                }
                out.push((clan_id, clan_name, leader_idx, leader_id, deposit));
            }
            out
        };
        if plans.is_empty() {
            return;
        }
        self.flush_persist_barrier();
        let mut events = Vec::new();
        {
            let Ok(mut st) = store.lock() else {
                return;
            };
            for (clan_id, clan_name, leader_idx, leader_id, deposit) in plans {
                match st.reconcile_bot_items_adena_to_life_atomic(leader_id, now_ms) {
                    Ok(Some((_, drained))) if drained > 0 => {
                        self.bots[leader_idx].adena =
                            self.bots[leader_idx].adena.saturating_add(drained);
                    }
                    Ok(_) => {}
                    Err(err) => {
                        eprintln!(
                            "[living-world] bot CWH pre-deposit reconcile failed for clan {clan_id} leader {leader_id}: {err}"
                        );
                    }
                }
                let total_needed = deposit.saturating_add(WAREHOUSE_DEPOSIT_FEE_PER_SLOT);
                if self.bots[leader_idx].adena < total_needed {
                    continue;
                }
                let snapshot = self.bots[leader_idx].adena;
                match st.transfer_bot_adena_to_items_atomic(
                    leader_id,
                    total_needed,
                    Some(snapshot),
                    now_ms,
                ) {
                    Ok(Some(post_db_adena)) => {
                        self.bots[leader_idx].adena = post_db_adena;
                    }
                    Ok(None) => continue,
                    Err(err) => {
                        eprintln!(
                            "[living-world] CWH transfer_bot_adena_to_items_atomic failed for clan {clan_id} leader {leader_id}: {err}"
                        );
                        self.cwh_backoff_until_ms
                            .insert(clan_id, now_ms.saturating_add(BOT_CLAN_OP_BACKOFF_MS));
                        continue;
                    }
                }
                let Some((adena_row_id, _)) =
                    st.bot_items_adena_row_for_deposit(leader_id, total_needed)
                else {
                    eprintln!(
                        "[living-world] bot CWH deposit row missing after transfer for clan {clan_id} leader {leader_id}"
                    );
                    match st.reconcile_bot_items_adena_to_life_atomic(leader_id, now_ms) {
                        Ok(Some((_, drained))) if drained > 0 => {
                            self.bots[leader_idx].adena =
                                self.bots[leader_idx].adena.saturating_add(drained);
                        }
                        Ok(_) => {}
                        Err(err) => {
                            eprintln!(
                                "[living-world] bot CWH rollback reconcile failed for clan {clan_id} leader {leader_id}: {err}"
                            );
                        }
                    }
                    self.cwh_backoff_until_ms
                        .insert(clan_id, now_ms.saturating_add(BOT_CLAN_OP_BACKOFF_MS));
                    continue;
                };
                let lines = [WarehouseLineSpec {
                    item_id: adena_row_id,
                    self_id: ADENA_ITEM_ID,
                    amount: deposit,
                    stackable: true,
                }];
                match st.clan_warehouse_deposit_batch(
                    leader_id,
                    clan_id,
                    &lines,
                    CLAN_WAREHOUSE_SHARED_CAPACITY,
                    WAREHOUSE_DEPOSIT_FEE_PER_SLOT,
                    now_ms,
                ) {
                    Ok(_) => {
                        self.cwh_backoff_until_ms.remove(&clan_id);
                        events.push(format!(
                            "Clan {clan_name} deposited {deposit} Adena to clan warehouse"
                        ));
                    }
                    Err(err) => {
                        eprintln!(
                            "[living-world] bot CWH deposit failed for clan {clan_id} leader {leader_id}: {err}"
                        );
                        self.cwh_backoff_until_ms
                            .insert(clan_id, now_ms.saturating_add(BOT_CLAN_OP_BACKOFF_MS));
                        match st.reconcile_bot_items_adena_to_life_atomic(leader_id, now_ms) {
                            Ok(Some((_, drained))) if drained > 0 => {
                                self.bots[leader_idx].adena =
                                    self.bots[leader_idx].adena.saturating_add(drained);
                            }
                            Ok(_) => {}
                            Err(rec_err) => {
                                eprintln!(
                                    "[living-world] bot CWH rollback reconcile failed for clan {clan_id} leader {leader_id}: {rec_err}"
                                );
                            }
                        }
                    }
                }
            }
        }
        for msg in events {
            self.push_event("clan", msg, now_ms, 1);
        }
    }

    /// Periodic bot equipment enchanting review.
    ///
    /// Selects a bounded round-robin batch of non-hot, non-seated Lv 20+ bots with
    /// surplus Adena and attempts up to one authentic C4 enchant per bot using
    /// `craft_shop_enchant` scroll/target validation, `l2_items_core::enchant_rules`
    /// success curves and break crystal yields, real `data/Items/Others/others.json`
    /// scroll prices, and `WorldStore::bot_enchant_equipped_item_atomic` (zero-mint,
    /// single `IMMEDIATE` transaction with atomic replacement on break).
    fn review_bot_enchanting(
        &mut self,
        world: &LoadedWorldData,
        config: &SimulationConfig,
        store: &Arc<Mutex<WorldStore>>,
        now_ms: i64,
    ) {
        if !config.bot_population.enabled || self.bots.is_empty() {
            return;
        }
        let n = self.bots.len();
        let start = self.enchant_review_cursor % n;
        let mut scanned = 0usize;
        let mut candidates = Vec::new();
        while scanned < n && candidates.len() < BOT_ENCHANT_MAX_PER_REVIEW {
            let idx = (start + scanned) % n;
            scanned += 1;
            let bot = &self.bots[idx];
            if bot.phase == "hot"
                || is_seated_bot(bot)
                || bot.dead
                || bot.activity == "olympiad"
                || bot.level < 20
                || bot.adena < BOT_ENCHANT_MIN_ADENA_TO_SCAN
            {
                continue;
            }
            candidates.push(idx);
        }
        self.enchant_review_cursor = (start + scanned) % n;
        if candidates.is_empty() {
            return;
        }

        let leader_reserves: HashMap<i64, i64> = self
            .clans
            .iter()
            .map(|clan| {
                let level_up_reserve = clan_level_requirement(clan.level)
                    .map(|req| req.adena)
                    .unwrap_or(0);
                (
                    clan.leader_id,
                    BOT_LEADER_PERSONAL_RESERVE.max(level_up_reserve),
                )
            })
            .collect();
        let enchant_cfg = &config.enchant;
        let planned: Vec<(usize, String, BotEnchantRequest)> = {
            let Ok(st) = store.lock() else {
                return;
            };
            let mut out = Vec::new();
            for idx in candidates {
                let bot = &self.bots[idx];
                let items = st.bot_equipped_enchant_items(bot.id);
                if items.is_empty() {
                    continue;
                }
                let extra_reserve = leader_reserves.get(&bot.id).copied().unwrap_or(0);
                if let Some(req) = plan_bot_enchant_request(
                    world,
                    enchant_cfg,
                    bot,
                    &items,
                    extra_reserve,
                    now_ms,
                    &mut self.enchant_rng_seq,
                ) {
                    out.push((idx, bot.name.clone(), req));
                }
            }
            out
        };
        if planned.is_empty() {
            return;
        }

        self.flush_persist_barrier();
        let mut events = Vec::new();
        {
            let Ok(mut st) = store.lock() else {
                return;
            };
            for (idx, bot_name, mut req) in planned {
                let bot = &self.bots[idx];
                if bot.phase == "hot" || is_seated_bot(bot) || bot.dead {
                    continue;
                }
                req.live_adena_snapshot = Some(bot.adena);
                match st.bot_enchant_equipped_item_atomic(&req) {
                    Ok(Some(BotEnchantOutcome::Success {
                        self_id,
                        new_enchant,
                        post_db_adena,
                        ..
                    })) => {
                        self.bots[idx].adena = post_db_adena;
                        if new_enchant >= 4 {
                            events.push(format!(
                                "{bot_name} enchanted item {self_id} to +{new_enchant}"
                            ));
                        }
                    }
                    Ok(Some(BotEnchantOutcome::BrokenReplaced {
                        self_id,
                        old_enchant,
                        crystal_amount,
                        post_db_adena,
                        ..
                    })) => {
                        self.bots[idx].adena = post_db_adena;
                        events.push(format!(
                            "{bot_name} broke +{old_enchant} item {self_id} ({crystal_amount} crystals) and replaced it"
                        ));
                    }
                    Ok(None) => {}
                    Err(err) if err.kind() == std::io::ErrorKind::InvalidInput
                        || err.kind() == std::io::ErrorKind::NotFound => {}
                    Err(err) => {
                        eprintln!(
                            "[living-world] bot enchant failed for char {} item {}: {err}",
                            req.character_id, req.target_item_id
                        );
                    }
                }
            }
        }
        for msg in events {
            self.push_event("enchant", msg, now_ms, 1);
        }
    }

    /// Periodic autonomous cold-bot crafting, Luxury Shop, dual-sword forging,
    /// and NPC-shop gear progression backed by `l2_wish_core::admit::admit_gear`
    /// and atomic SQLite item/Adena transitions.
    fn review_cold_gear_economy(
        &mut self,
        world: &LoadedWorldData,
        config: &SimulationConfig,
        store: &Arc<Mutex<WorldStore>>,
        players: &[(i64, f64, f64)],
        now_ms: i64,
    ) {
        if !config.bot_population.enabled || self.bots.is_empty() {
            return;
        }
        if self.cold_gear_catalog.is_none() {
            self.cold_gear_catalog = Some(super::cold_economy::ColdGearCatalog::build(world));
        }
        let Some(catalog) = self.cold_gear_catalog.as_ref() else {
            return;
        };
        let mut unavailable_ids =
            super::cold_olympiad::active_and_hvb_match_participants(&self.cold_olympiad);
        unavailable_ids.extend(players.iter().map(|&(pid, _, _)| pid));
        let rates = crate::game_server::kill_rewards::reward_rate_profile(&config.general);
        let leader_reserves: HashMap<i64, i64> = self
            .clans
            .iter()
            .map(|clan| {
                let level_up_reserve = clan_level_requirement(clan.level)
                    .map(|req| req.adena)
                    .unwrap_or(0);
                (
                    clan.leader_id,
                    BOT_LEADER_PERSONAL_RESERVE.max(level_up_reserve),
                )
            })
            .collect();
        self.flush_persist_barrier();
        let _loot_report = super::cold_economy::flush_cold_hunting_loot(
            world,
            &mut self.pending_cold_loot,
            &self.bots,
            &self.by_id,
            &unavailable_ids,
            &rates,
            store,
            &mut self.cold_loot_cursor,
            super::cold_economy::COLD_LOOT_MAX_BOTS_PER_FLUSH,
        );
        let summary = super::cold_economy::tick_cold_gear_economy(
            world,
            catalog,
            &mut self.bots,
            store,
            self.cold_economy_cursor,
            now_ms,
            super::cold_economy::ColdEconomyPolicy::default(),
            super::cold_economy::COLD_ECONOMY_MAX_PER_REVIEW,
            &leader_reserves,
            &unavailable_ids,
        );
        self.cold_economy_cursor = summary.next_cursor;
        for tr in summary.transitions {
            self.push_event(
                "economy",
                format!(
                    "{} acquired {} ({}) via {} for {} Adena",
                    tr.bot_name,
                    tr.item_name,
                    tr.target_grade.as_upper(),
                    tr.channel.as_str(),
                    tr.adena_spent
                ),
                now_ms,
                1,
            );
        }
    }

    /// Periodic bot clan hall bidding and imminent weekly-rent prefund review.
    /// Bids are placed atomically straight from `clan_warehouse_items` Adena via
    /// `place_clan_hall_bid_from_cwh_atomic` against untouched 7-day C4 auctions
    /// (zero personal-wallet staging on failure), enforcing `CLAN_HALL_MIN_LEVEL`,
    /// `clan_hall_bid_allowed`, `clan_hall_multi_bid_blocked`, and
    /// `evaluate_clan_hall_reserve`.
    fn review_clan_halls(
        &mut self,
        world: &LoadedWorldData,
        config: &SimulationConfig,
        store: &Arc<Mutex<WorldStore>>,
        now_ms: i64,
    ) {
        if !config.clan_simulation.enabled || self.clans.is_empty() || world.clan_halls.is_empty() {
            return;
        }
        let mut eligible = Vec::new();
        for clan in &self.clans {
            if i64::from(clan.level) < CLAN_HALL_MIN_LEVEL {
                continue;
            }
            if self
                .ch_backoff_until_ms
                .get(&clan.id)
                .is_some_and(|&until| now_ms < until)
            {
                continue;
            }
            let Some(&leader_idx) = self.by_id.get(&clan.leader_id) else {
                continue;
            };
            let leader = &self.bots[leader_idx];
            if leader.phase == "hot" {
                continue;
            }
            eligible.push((
                clan.id,
                clan.name.clone(),
                clan.level,
                leader_idx,
                leader.id,
                leader.class_id,
            ));
        }
        if eligible.is_empty() {
            return;
        }
        let now_sec = now_ms / 1000;
        let defs_by_id: HashMap<i64, &ClanHallDef> = world
            .clan_halls
            .iter()
            .filter(|d| d.auctionable)
            .map(|d| (d.id, d))
            .collect();
        if defs_by_id.is_empty() {
            return;
        }

        let (rent_plans, bid_plans) = {
            let Ok(st) = store.lock() else {
                return;
            };
            let halls = st.fetch_clan_halls();
            // Track ALL owned clan halls (including contestable halls) so an owning
            // clan is never planned to bid on a second hall.
            let owned_by_clan: HashMap<i64, &ClanHallRow> = halls
                .iter()
                .filter(|h| h.owner_clan_id > 0)
                .map(|h| (h.owner_clan_id, h))
                .collect();
            let mut open_halls: Vec<(ClanHallRow, i64, i64, i64, usize)> = halls
                .iter()
                .filter(|h| h.state == 1 && h.auction_end_at > now_sec)
                .filter_map(|h| {
                    let def = defs_by_id.get(&h.hall_id)?;
                    let bids = st.clan_hall_bids(h.hall_id);
                    let top_bid = bids.first().map_or(0, |b| b.amount);
                    let min_bid = h.minimum_bid.max(def.minimum_bid);
                    Some((h.clone(), min_bid, def.weekly_rent, top_bid, bids.len()))
                })
                .collect();

            let mut rent_plans: Vec<(i64, i64, usize, i64, u32)> = Vec::new();
            let mut bid_plans: Vec<(i64, String, usize, i64, i64, i64, i64, i64, i64)> = Vec::new();
            for (clan_id, clan_name, _clan_level, leader_idx, leader_id, leader_class_id) in
                eligible
            {
                let Some(db_clan) = st.clan_by_id(clan_id) else {
                    continue;
                };
                if db_clan.leader_id != leader_id {
                    continue;
                }
                if let Some(owned) = owned_by_clan.get(&clan_id) {
                    if let Some(def) = defs_by_id.get(&owned.hall_id)
                        && owned.rent_due_at > 0
                        && owned.rent_due_at <= now_sec.saturating_add(CH_RENT_PREFUND_SEC)
                    {
                        let items_adena = st.bot_items_adena_total(leader_id);
                        if def.weekly_rent > items_adena {
                            rent_plans.push((
                                clan_id,
                                owned.hall_id,
                                leader_idx,
                                leader_id,
                                leader_class_id,
                            ));
                        }
                    }
                    continue;
                }
                if i64::from(db_clan.level) < CLAN_HALL_MIN_LEVEL
                    || db_clan.dissolving_expiry_time > 0
                    || clan_hall_multi_bid_blocked(0, st.clan_hall_has_bid_for_clan(clan_id))
                {
                    continue;
                }
                let Some((wh_id, cwh_available, _)) = st.bot_cwh_adena_row(clan_id) else {
                    continue;
                };
                if cwh_available <= 0 {
                    continue;
                }
                open_halls.sort_by_key(|(h, min_bid, _, top_bid, bid_count)| {
                    (usize::from(*bid_count > 0), (*top_bid).max(*min_bid), h.hall_id)
                });
                let chosen = open_halls.iter_mut().find_map(
                    |(h, min_bid, weekly_rent, top_bid, bid_count)| {
                        let next_bid = if *bid_count == 0 {
                            *min_bid
                        } else {
                            let step = BOT_CH_OVERBID_MIN_STEP.max(*top_bid / 20);
                            top_bid.saturating_add(step)
                        };
                        if next_bid <= 0 || next_bid > i64::from(i32::MAX) {
                            return None;
                        }
                        let (reserve_short, _) =
                            evaluate_clan_hall_reserve(cwh_available, next_bid, *weekly_rent);
                        if reserve_short {
                            return None;
                        }
                        let allowed = clan_hall_bid_allowed(&ClanHallBidInput {
                            level: i64::from(db_clan.level),
                            has_clan: true,
                            is_leader: true,
                            dissolving: db_clan.dissolving_expiry_time > 0,
                            already_owns: false,
                            auction_open: true,
                            amount: next_bid,
                            minimum: *min_bid,
                            previous: 0,
                        });
                        if !allowed {
                            return None;
                        }
                        *top_bid = next_bid;
                        *bid_count = bid_count.saturating_add(1);
                        Some((h.hall_id, *min_bid, *weekly_rent, next_bid))
                    },
                );
                if let Some((hall_id, def_min_bid, weekly_rent, bid_amount)) = chosen {
                    bid_plans.push((
                        clan_id,
                        clan_name,
                        leader_idx,
                        leader_id,
                        wh_id,
                        hall_id,
                        def_min_bid,
                        weekly_rent,
                        bid_amount,
                    ));
                }
            }
            (rent_plans, bid_plans)
        };
        if rent_plans.is_empty() && bid_plans.is_empty() {
            return;
        }
        self.flush_persist_barrier();
        let mut events = Vec::new();
        {
            let Ok(mut st) = store.lock() else {
                return;
            };
            for (clan_id, hall_id, leader_idx, leader_id, leader_class_id) in rent_plans {
                let Some(def) = defs_by_id.get(&hall_id) else {
                    continue;
                };
                let Some(db_clan) = st.clan_by_id(clan_id) else {
                    continue;
                };
                if db_clan.leader_id != leader_id {
                    continue;
                }
                let Some(row) = st.clan_hall_by_id(hall_id) else {
                    continue;
                };
                if row.owner_clan_id != clan_id
                    || row.rent_due_at <= 0
                    || row.rent_due_at > now_sec.saturating_add(CH_RENT_PREFUND_SEC)
                {
                    continue;
                }
                let mut shortfall = def
                    .weekly_rent
                    .saturating_sub(st.bot_items_adena_total(leader_id));
                if shortfall <= 0 {
                    continue;
                }
                let mut cwh_failed = false;
                if let Some((wh_id, avail, _)) = st.bot_cwh_adena_row(clan_id) {
                    let take = shortfall.min(avail).min(i64::from(i32::MAX));
                    if take > 0 {
                        let lines = [WarehouseLineSpec {
                            item_id: wh_id,
                            self_id: ADENA_ITEM_ID,
                            amount: take,
                            stackable: true,
                        }];
                        let max_load = world.max_load_for(leader_class_id);
                        match st.clan_warehouse_withdraw_batch(
                            leader_id, clan_id, &lines, max_load, now_ms,
                        ) {
                            Ok(_) => {
                                shortfall = shortfall.saturating_sub(take);
                            }
                            Err(err) => {
                                cwh_failed = true;
                                eprintln!(
                                    "[living-world] bot CH rent CWH withdraw failed for clan {clan_id} hall {hall_id}: {err}"
                                );
                                self.ch_backoff_until_ms.insert(
                                    clan_id,
                                    now_ms.saturating_add(BOT_CLAN_OP_BACKOFF_MS),
                                );
                            }
                        }
                    }
                }
                if !cwh_failed
                    && shortfall > 0
                    && self.bots[leader_idx].phase != "hot"
                    && !is_seated_bot(&self.bots[leader_idx])
                    && self.bots[leader_idx].adena >= shortfall
                {
                    let snapshot = self.bots[leader_idx].adena;
                    match st.transfer_bot_adena_to_items_atomic(
                        leader_id,
                        shortfall,
                        Some(snapshot),
                        now_ms,
                    ) {
                        Ok(Some(post_db_adena)) => {
                            self.bots[leader_idx].adena = post_db_adena;
                            self.ch_backoff_until_ms.remove(&clan_id);
                        }
                        Ok(None) => {}
                        Err(err) => {
                            eprintln!(
                                "[living-world] bot CH rent transfer failed for clan {clan_id} leader {leader_id}: {err}"
                            );
                            self.ch_backoff_until_ms
                                .insert(clan_id, now_ms.saturating_add(BOT_CLAN_OP_BACKOFF_MS));
                        }
                    }
                }
            }

            for (
                clan_id,
                clan_name,
                _leader_idx,
                leader_id,
                wh_id,
                hall_id,
                def_min_bid,
                weekly_rent,
                bid_amount,
            ) in bid_plans
            {
                let Some(def) = defs_by_id.get(&hall_id) else {
                    continue;
                };
                match st.place_clan_hall_bid_from_cwh_atomic(
                    hall_id,
                    def_min_bid,
                    weekly_rent,
                    clan_id,
                    leader_id,
                    wh_id,
                    bid_amount,
                    now_sec,
                    now_ms,
                ) {
                    Ok(()) => {
                        self.ch_backoff_until_ms.remove(&clan_id);
                        events.push(format!(
                            "Clan {clan_name} bid {bid_amount} Adena on {}",
                            def.name
                        ));
                    }
                    Err(err) => {
                        eprintln!(
                            "[living-world] bot CH atomic bid failed for clan {clan_id} hall {hall_id}: {err}"
                        );
                        self.ch_backoff_until_ms
                            .insert(clan_id, now_ms.saturating_add(BOT_CLAN_OP_BACKOFF_MS));
                    }
                }
            }
        }
        for msg in events {
            self.push_event("clan", msg, now_ms, 2);
        }
    }

    /// Reconciles any outbid refunds or leftover `items(selfId = 57)` back into
    /// `bot_life_state.adena` (and `bot.adena`) for non-hot bot clan leaders after
    /// `tick_clan_halls` runs, while preserving imminent weekly-rent prefunds.
    pub(super) fn on_clan_hall_tick(
        &mut self,
        world: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        now_ms: i64,
    ) {
        if self.clans.is_empty() {
            return;
        }
        let candidates: Vec<(usize, i64, i64)> = self
            .clans
            .iter()
            .filter_map(|clan| {
                let &leader_idx = self.by_id.get(&clan.leader_id)?;
                if self.bots[leader_idx].phase == "hot" {
                    return None;
                }
                Some((leader_idx, clan.leader_id, clan.id))
            })
            .collect();
        if candidates.is_empty() {
            return;
        }
        let now_sec = now_ms / 1000;
        let auctionable_ids: HashSet<i64> = world
            .clan_halls
            .iter()
            .filter(|d| d.auctionable)
            .map(|d| d.id)
            .collect();
        let leaders_to_reconcile: Vec<(usize, i64)> = {
            let Ok(st) = store.lock() else {
                return;
            };
            let halls = st.fetch_clan_halls();
            let rent_imminent: HashSet<i64> = halls
                .iter()
                .filter(|h| {
                    h.owner_clan_id > 0
                        && auctionable_ids.contains(&h.hall_id)
                        && h.rent_due_at > 0
                        && h.rent_due_at <= now_sec.saturating_add(CH_RENT_PREFUND_SEC)
                })
                .map(|h| h.owner_clan_id)
                .collect();
            let leader_ids: Vec<i64> = candidates
                .iter()
                .filter(|&&(_, _, cid)| !rent_imminent.contains(&cid))
                .map(|&(_, lid, _)| lid)
                .collect();
            if leader_ids.is_empty() {
                return;
            }
            let with_adena: HashSet<i64> = st
                .bot_leaders_with_items_adena(&leader_ids)
                .into_iter()
                .collect();
            if with_adena.is_empty() {
                return;
            }
            candidates
                .into_iter()
                .filter(|&(_, lid, _)| with_adena.contains(&lid))
                .map(|(idx, lid, _)| (idx, lid))
                .collect()
        };
        if leaders_to_reconcile.is_empty() {
            return;
        }
        self.flush_persist_barrier();
        let Ok(mut st) = store.lock() else {
            return;
        };
        for (leader_idx, leader_id) in leaders_to_reconcile {
            if let Ok(Some((_, drained))) =
                st.reconcile_bot_items_adena_to_life_atomic(leader_id, now_ms)
                && drained > 0
            {
                self.bots[leader_idx].adena = self.bots[leader_idx].adena.saturating_add(drained);
            }
        }
    }

    fn review_raids(
        &mut self,
        world: &LoadedWorldData,
        config: &SimulationConfig,
        store: &Arc<Mutex<WorldStore>>,
        now_ms: i64,
    ) {
        // Respawn fallen bosses.
        for boss in &mut self.raid_bosses {
            if !boss.alive && now_ms >= boss.respawn_at_ms {
                boss.alive = true;
                boss.hp = boss.max_hp;
                self.pending_rb_saves.remove(&boss.npc_id);
                self.pending_rb_deletes.insert(boss.npc_id);
            }
        }
        // Finish scheduled fights.
        let mut finished = Vec::new();
        self.raid_fights.retain_mut(|fight| {
            if now_ms >= fight.finish_at_ms {
                finished.push(fight.clone());
                false
            } else {
                true
            }
        });
        for fight in finished {
            let Some(boss) = self.raid_bosses.get_mut(fight.boss_idx) else {
                continue;
            };
            if !boss.alive {
                continue;
            }
            boss.alive = false;
            boss.hp = 0.0;
            boss.respawn_at_ms = now_ms + boss.respawn_ms;
            self.pending_rb_deletes.remove(&boss.npc_id);
            self.pending_rb_saves
                .insert(boss.npc_id, (boss.respawn_at_ms, now_ms));
            let boss_name = boss.name.clone();
            let boss_level = boss.level;
            let boss_x = boss.x;
            let boss_y = boss.y;
            let boss_z = boss.z;
            let members: Vec<i64> = self
                .parties
                .iter()
                .find(|p| p.id == fight.party_id)
                .map(|p| p.members.clone())
                .unwrap_or_default();
            let max_level = config.effective_max_level().max(1);
            for id in &members {
                if let Some(&idx) = self.by_id.get(id) {
                    let bot = &mut self.bots[idx];
                    let (exp, sp) = mob_experience_rewards(
                        f64::from(boss_level) * 40.0,
                        f64::from(boss_level) * 2.0,
                        f64::from(bot.level),
                        f64::from(boss_level),
                    );
                    let requested_exp = (exp * 2.0).max(1.0) as u64;
                    let (new_level, new_exp) =
                        resolve_bot_exp_award(world, bot.level, bot.exp, requested_exp, max_level);
                    bot.exp = new_exp;
                    if new_level != bot.level {
                        bot.level = new_level;
                        let new_class =
                            resolve_profession_class(bot.class_id, bot.level, bot.id);
                        if new_class != bot.class_id {
                            bot.class_id = new_class;
                            bot.role = infer_role(&ActorRoleInput {
                                class_id: Some(i64::from(bot.class_id)),
                                level: None,
                                bot_character_id: Some(bot.id),
                            })
                            .to_string();
                        }
                        let (hp, mp, _) = world.vitals_for(bot.class_id, bot.level as u32);
                        bot.max_hp = hp;
                        bot.max_mp = mp;
                        bot.hp = hp;
                        bot.mp = mp;
                    }
                    bot.sp = bot.sp.saturating_add((sp * 2.0).max(1.0) as i64);
                    bot.adena = bot.adena.saturating_add(i64::from(boss_level) * 50);
                    bot.observing_raid = None;
                }
            }
            self.push_event(
                "raid",
                format!("{boss_name} ({boss_level}) defeated at {boss_x},{boss_y},{boss_z}"),
                now_ms,
                4,
            );
        }
        if !self.pending_rb_deletes.is_empty() || !self.pending_rb_saves.is_empty() {
            match store.lock() {
                Ok(st) => {
                    let mut deletes: Vec<u32> = self.pending_rb_deletes.iter().copied().collect();
                    deletes.sort_unstable();
                    for boss_id in deletes {
                        match st.delete_raid_boss_respawn(boss_id) {
                            Ok(()) => {
                                self.pending_rb_deletes.remove(&boss_id);
                            }
                            Err(err) => {
                                eprintln!(
                                    "l2-server: failed to clear raid_boss_state for {boss_id}: {err}"
                                );
                            }
                        }
                    }
                    let mut saves: Vec<(u32, (i64, i64))> =
                        self.pending_rb_saves.iter().map(|(&k, &v)| (k, v)).collect();
                    saves.sort_unstable_by_key(|&(id, _)| id);
                    for (boss_id, (respawn_at_ms, updated_at_ms)) in saves {
                        match st.save_raid_boss_respawn(boss_id, respawn_at_ms, updated_at_ms) {
                            Ok(()) => {
                                self.pending_rb_saves.remove(&boss_id);
                            }
                            Err(err) => {
                                eprintln!(
                                    "l2-server: failed to persist raid_boss_state for {boss_id}: {err}"
                                );
                            }
                        }
                    }
                }
                Err(_) => {
                    eprintln!("l2-server: store lock poisoned while persisting raid_boss_state");
                }
            }
        }
        if !config.bot_population.opportunistic_raids_enabled {
            return;
        }
        if self.raid_fights.len() >= 2 {
            return;
        }
        // Scan every alive raid boss not currently engaged and match an eligible party within +-12 levels.
        let mut chosen: Option<(usize, SimParty)> = None;
        for (boss_idx, boss) in self.raid_bosses.iter().enumerate() {
            if !boss.alive || self.raid_fights.iter().any(|f| f.boss_idx == boss_idx) {
                continue;
            }
            let boss_level = f64::from(boss.level);
            if let Some(party) = self.parties.iter().find(|p| {
                !self.raid_fights.iter().any(|f| f.party_id == p.id)
                    && p.members.iter().all(|id| {
                        self.by_id.get(id).is_some_and(|&i| {
                            let b = &self.bots[i];
                            (f64::from(b.level) - boss_level).abs() <= 12.0
                                && !is_non_hunting_town_activity(&b.activity)
                                && !is_siege_activity(&b.activity)
                                && b.observing_raid.is_none()
                        })
                    })
            }) {
                chosen = Some((boss_idx, party.clone()));
                break;
            }
        }
        let Some((boss_idx, party)) = chosen else {
            return;
        };
        let boss = &self.raid_bosses[boss_idx];
        let dps: f64 = party
            .members
            .iter()
            .filter_map(|id| self.by_id.get(id).map(|&i| &self.bots[i]))
            .map(|b| base_dps(b.level, &b.role))
            .sum::<f64>()
            .max(1.0);
        let fight_ms = (boss.max_hp / dps * 1000.0).clamp(5_000.0, 300_000.0);
        for id in &party.members {
            if let Some(&idx) = self.by_id.get(id) {
                self.bots[idx].observing_raid = Some(self.raid_bosses[boss_idx].npc_id);
            }
        }
        self.raid_fights.push(RaidFight {
            boss_idx,
            party_id: party.id,
            finish_at_ms: now_ms + fight_ms as i64,
        });
    }

    fn disable_geodata_worker_with_sieges(&mut self, sieges: &mut [CastleState]) {
        eprintln!("[living-world] l2-geodata worker disconnected; disabling async pathfinding");
        self.geodata_tx = None;
        self.geodata_rx = None;
        self.available_geo_regions.clear();
        self.pending_geo_bots.clear();
        for castle in sieges {
            castle.route_requested = false;
        }
    }

    #[cfg(test)]
    fn drain_geodata_results(&mut self) {
        let mut sieges = std::mem::take(&mut self.sieges);
        self.drain_geodata_results_with_sieges(&mut sieges);
        self.sieges = sieges;
    }

    fn drain_geodata_results_with_sieges(&mut self, sieges: &mut [CastleState]) {
        let mut results = Vec::new();
        let mut disconnected = false;
        if let Some(rx) = &self.geodata_rx {
            loop {
                match rx.try_recv() {
                    Ok(result) => results.push(result),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        if !results.is_empty() {
            // Pull any regions inserted into geodata_cache right before the worker
            // pushed results so segment checks below see them immediately.
            self.sync_tick_geo_world();
        }
        let mut castle_updated_bots: HashSet<i64> = HashSet::new();
        for result in results {
            for missing_key in result.missing_regions {
                self.available_geo_regions.remove(&missing_key);
                self.tick_geo_failed.insert(missing_key);
            }
            match result.target {
                GeodataTarget::Castle(castle_id) => {
                    let Some(castle) = sieges.iter_mut().find(|c| c.id == castle_id) else {
                        continue;
                    };
                    castle.route_requested = false;
                    let (hx, hy, hz) = (castle.herald_x, castle.herald_y, castle.herald_z);
                    let Some(clan_id) = castle.attacker_clan_id else {
                        continue;
                    };
                    let now_ms = self.last_tick_ms;
                    let Some(route) = result.route else {
                        self.castle_route_retry_after
                            .insert(castle_id, now_ms.saturating_add(GEODATA_RETRY_BACKOFF_MS));
                        let attempts = self.castle_route_attempts.entry(castle_id).or_insert(0);
                        *attempts = attempts.saturating_add(1);
                        let gw = self.tick_geo_world.as_ref();
                    let geo_barriers = self.geodata_barriers.as_deref();
                        let avail = &self.available_geo_regions;
                        let loaded = &self.tick_geo_loaded;
                        for bot in &mut self.bots {
                            if bot.clan_id != clan_id || bot.activity != "siege" || bot.dead || is_seated_bot(bot) {
                                continue;
                            }
                            let cur = (bot.loc_x, bot.loc_y, bot.loc_z);
                            let clear = gw.is_none_or(|w| {
                                check_bot_segment_with_world(w, avail, loaded, geo_barriers, cur, (hx, hy, hz))
                                    == SegmentCheck::Clear
                            });
                            if !clear {
                                // Keep the herald target intact while backing off blocked bots
                                // so clear-path bots and >64 cap bots are never permanently stranded.
                                self.geo_failed_until.insert(
                                    bot.id,
                                    ((hx, hy, hz), now_ms.saturating_add(GEODATA_RETRY_BACKOFF_MS)),
                                );
                                bot.move_from = cur;
                                bot.move_started_ms = now_ms;
                                bot.move_ends_ms = now_ms;
                                reset_move_progress(bot, now_ms);
                            }
                        }
                        continue;
                    };
                    self.castle_route_retry_after.remove(&castle_id);
                    self.castle_route_attempts.remove(&castle_id);
                    castle.route = Some(route.clone());
                    let mut pathed = 0usize;
                    let gw = self.tick_geo_world.as_ref();
                    let geo_barriers = self.geodata_barriers.as_deref();
                    let avail = &self.available_geo_regions;
                    let loaded = &self.tick_geo_loaded;
                    for bot in &mut self.bots {
                        if bot.clan_id != clan_id
                            || bot.activity != "siege"
                            || bot.dead
                            || is_seated_bot(bot)
                            || self.bot_visibility.is_hot_movement_owned(bot.id)
                            || self.bot_visibility.is_retaliating(bot.id)
                        {
                            continue;
                        }
                        if pathed >= 64 {
                            break;
                        }
                        bot.route = route.clone();
                        let first = if let Some(wp) = bot.route.first().copied() {
                            bot.route.remove(0);
                            wp
                        } else {
                            (hx, hy, hz)
                        };
                        bot.target_x = first.0;
                        bot.target_y = first.1;
                        bot.target_z = first.2;
                        let cur = (bot.loc_x, bot.loc_y, bot.loc_z);
                        let clear = gw.is_none_or(|w| {
                            check_bot_segment_with_world(w, avail, loaded, geo_barriers, cur, first)
                                == SegmentCheck::Clear
                        });
                        if clear {
                            let hot_speed = (bot.phase == "hot")
                                .then(|| self.bot_visibility.view_run_speed(bot.id).map(f64::from))
                                .flatten();
                            start_bot_leg_with_speed(bot, now_ms, hot_speed);
                            castle_updated_bots.insert(bot.id);
                        } else {
                            // Scattered clan member cannot walk straight to the shared route
                            // entry; leave leg unapproved so its own geodata request reroutes it.
                            bot.move_from = cur;
                            bot.move_started_ms = now_ms;
                            bot.move_ends_ms = now_ms;
                            reset_move_progress(bot, now_ms);
                        }
                        pathed += 1;
                    }
                }
                GeodataTarget::Bot { bot_id, goal } => {
                    self.pending_geo_bots.remove(&bot_id);
                    // Ignore stale per-bot results for bots already updated by a
                    // Castle route in the same drain batch.
                    if castle_updated_bots.contains(&bot_id) {
                        continue;
                    }
                    let Some(&idx) = self.by_id.get(&bot_id) else {
                        continue;
                    };
                    let now_ms = self.last_tick_ms;
                    let bot = &mut self.bots[idx];
                    if bot.dead
                        || is_seated_bot(bot)
                        || bot.activity == "party_companion"
                        || bot.activity == "olympiad"
                        || self.bot_visibility.is_hot_movement_owned(bot_id)
                        || self.bot_visibility.is_retaliating(bot_id)
                        || (bot.phase != "hot" && bot.activity != "siege")
                    {
                        continue;
                    }
                    if bot_final_goal(bot) != goal || result.snap_epoch != bot.geo_snap_epoch {
                        continue;
                    }
                    let Some(mut pts) = result.route else {
                        self.geo_failed_until
                            .insert(bot_id, (goal, now_ms.saturating_add(GEODATA_RETRY_BACKOFF_MS)));
                        hold_or_stop_bot(bot, now_ms);
                        continue;
                    };
                    let cur = (bot.loc_x, bot.loc_y, bot.loc_z);
                    let gw = self.tick_geo_world.as_ref();
                    let geo_barriers = self.geodata_barriers.as_deref();
                    let avail = &self.available_geo_regions;
                    let loaded = &self.tick_geo_loaded;
                    // Only skip a near leading waypoint when the segment straight to the
                    // following waypoint stays clear (avoids clipping 16u wall corners).
                    while pts.len() >= 2 {
                        let wp = pts[0];
                        let next_wp = pts[1];
                        let near = flat_dist(
                            f64::from(cur.0),
                            f64::from(cur.1),
                            f64::from(wp.0),
                            f64::from(wp.1),
                        ) <= INITIAL_WAYPOINT_SKIP_DISTANCE;
                        let skip_clear = near
                            && gw.is_none_or(|w| {
                                check_bot_segment_with_world(w, avail, loaded, geo_barriers, cur, next_wp)
                                    == SegmentCheck::Clear
                            });
                        if skip_clear {
                            pts.remove(0);
                        } else {
                            break;
                        }
                    }
                    if !pts.is_empty() {
                        let is_segmented = result.segment_to.is_some_and(|seg_to| seg_to != goal);
                        let non_progressing = is_segmented
                            && pts.len() == 1
                            && flat_dist(
                                f64::from(cur.0),
                                f64::from(cur.1),
                                f64::from(pts[0].0),
                                f64::from(pts[0].1),
                            ) <= 48.0;
                        if non_progressing {
                            let hot_speed = (bot.phase == "hot")
                                .then(|| self.bot_visibility.view_run_speed(bot.id).map(f64::from))
                                .flatten();
                            handle_non_progressing_segmented_bot(
                                bot,
                                bot_id,
                                cur,
                                goal,
                                now_ms,
                                hot_speed,
                                gw,
                                avail,
                                loaded,
                                geo_barriers,
                                &mut self.geo_failed_until,
                            );
                            continue;
                        }
                        if is_segmented && pts.last() != Some(&goal) {
                            pts.push(goal);
                        }
                        let first = pts.remove(0);
                        let seg = match gw {
                            Some(w) => check_bot_segment_with_world(w, avail, loaded, geo_barriers, cur, first),
                            None => SegmentCheck::Clear,
                        };
                        match seg {
                            SegmentCheck::Clear => {
                                self.geo_failed_until.remove(&bot_id);
                                bot.target_x = first.0;
                                bot.target_y = first.1;
                                bot.target_z = first.2;
                                bot.route = pts;
                                let hot_speed = (bot.phase == "hot")
                                    .then(|| self.bot_visibility.view_run_speed(bot.id).map(f64::from))
                                    .flatten();
                                start_bot_leg_with_speed(bot, now_ms, hot_speed);
                            }
                            SegmentCheck::NeedsRegion => {
                                bot.move_from = cur;
                                bot.move_started_ms = now_ms;
                                bot.move_ends_ms = now_ms;
                                reset_move_progress(bot, now_ms);
                            }
                            SegmentCheck::Blocked => {
                                self.geo_failed_until.insert(
                                    bot_id,
                                    (goal, now_ms.saturating_add(GEODATA_RETRY_BACKOFF_MS)),
                                );
                                hold_or_stop_bot(bot, now_ms);
                            }
                        }
                    } else if let Some(w) = gw {
                        let leg_target = result.segment_to.unwrap_or(goal);
                        let is_segmented = leg_target != goal;
                        let non_progressing = is_segmented
                            && flat_dist(
                                f64::from(cur.0),
                                f64::from(cur.1),
                                f64::from(leg_target.0),
                                f64::from(leg_target.1),
                            ) <= 48.0;
                        if non_progressing {
                            let hot_speed = (bot.phase == "hot")
                                .then(|| self.bot_visibility.view_run_speed(bot.id).map(f64::from))
                                .flatten();
                            handle_non_progressing_segmented_bot(
                                bot,
                                bot_id,
                                cur,
                                goal,
                                now_ms,
                                hot_speed,
                                gw,
                                avail,
                                loaded,
                                geo_barriers,
                                &mut self.geo_failed_until,
                            );
                            continue;
                        }
                        match check_bot_segment_with_world(w, avail, loaded, geo_barriers, cur, leg_target) {
                            SegmentCheck::Clear => {
                                self.geo_failed_until.remove(&bot_id);
                                bot.target_x = leg_target.0;
                                bot.target_y = leg_target.1;
                                bot.target_z = leg_target.2;
                                bot.route.clear();
                                if is_segmented {
                                    bot.route.push(goal);
                                }
                                let hot_speed = (bot.phase == "hot")
                                    .then(|| self.bot_visibility.view_run_speed(bot.id).map(f64::from))
                                    .flatten();
                                start_bot_leg_with_speed(bot, now_ms, hot_speed);
                            }
                            SegmentCheck::NeedsRegion => {
                                // Leave goal intact without starting an unapproved leg so
                                // the next tick retries once the region finishes registering.
                                bot.move_from = cur;
                                bot.move_started_ms = now_ms;
                                bot.move_ends_ms = now_ms;
                                reset_move_progress(bot, now_ms);
                            }
                            SegmentCheck::Blocked => {
                                self.geo_failed_until.insert(
                                    bot_id,
                                    (goal, now_ms.saturating_add(GEODATA_RETRY_BACKOFF_MS)),
                                );
                                hold_or_stop_bot(bot, now_ms);
                            }
                        }
                    } else {
                        let leg_target = result.segment_to.unwrap_or(goal);
                        self.geo_failed_until.remove(&bot_id);
                        bot.target_x = leg_target.0;
                        bot.target_y = leg_target.1;
                        bot.target_z = leg_target.2;
                        bot.route.clear();
                        if leg_target != goal {
                            bot.route.push(goal);
                        }
                        let hot_speed = (bot.phase == "hot")
                            .then(|| self.bot_visibility.view_run_speed(bot.id).map(f64::from))
                            .flatten();
                        start_bot_leg_with_speed(bot, now_ms, hot_speed);
                    }
                }
            }
        }
        if disconnected {
            self.disable_geodata_worker_with_sieges(sieges);
        }
    }

    fn pick_castle_seed_loc(
        &self,
        castle_id: u32,
        clan_id: i64,
        hx: i32,
        hy: i32,
    ) -> Option<(i32, i32, i32)> {
        let mut eligible: Vec<(i64, (i32, i32, i32))> = self
            .bots
            .iter()
            .filter(|b| {
                b.clan_id == clan_id
                    && !b.dead
                    && !is_seated_bot(b)
                    && b.activity != "party_companion"
                    && b.activity != "olympiad"
            })
            .map(|b| {
                let dx = i64::from(b.loc_x) - i64::from(hx);
                let dy = i64::from(b.loc_y) - i64::from(hy);
                (dx * dx + dy * dy, (b.loc_x, b.loc_y, b.loc_z))
            })
            .collect();
        if eligible.is_empty() {
            return None;
        }
        eligible.sort_by_key(|&(d2, _)| d2);
        let attempt = *self.castle_route_attempts.get(&castle_id).unwrap_or(&0);
        Some(eligible[attempt % eligible.len()].1)
    }

    #[cfg(test)]
    fn tick_sieges(&mut self, config: &SimulationConfig, now_ms: i64) {
        let mut sieges = std::mem::take(&mut self.sieges);
        let mut cleared = std::mem::take(&mut self.cleared_siege_registrations);
        let mut newly_activated = Vec::new();
        if config.sieges.enabled {
            for castle in &mut sieges {
                if !castle.active && now_ms >= castle.ends_at {
                    let interval = castle.interval_ms.max(1);
                    let lead = castle.lead_ms;
                    let duration = castle.duration_ms.max(1);
                    let next = l2_siege_core::rules::next_start_at(
                        castle.starts_at as f64,
                        now_ms as f64,
                        interval as f64,
                        lead as f64,
                    ) as i64;
                    castle.starts_at = next;
                    castle.ends_at = next + duration;
                    castle.route = None;
                    castle.route_requested = false;
                    castle.registrations.clear();
                    self.castle_route_retry_after.remove(&castle.id);
                    self.castle_route_attempts.remove(&castle.id);
                    cleared.push(castle.id);
                } else if !castle.active && now_ms >= castle.starts_at && now_ms < castle.ends_at {
                    castle.active = true;
                    castle.score = 0.0;
                    newly_activated.push(castle.id);
                }
            }
        }
        self.tick_sieges_with_castles(config, None, now_ms, &mut sieges, &mut cleared, &newly_activated);
        if config.sieges.enabled {
            for castle in &mut sieges {
                if castle.active && now_ms >= castle.ends_at {
                    let interval = castle.interval_ms.max(1);
                    let lead = castle.lead_ms;
                    let duration = castle.duration_ms.max(1);
                    let next = l2_siege_core::rules::next_start_at(
                        castle.starts_at as f64,
                        now_ms as f64,
                        interval as f64,
                        lead as f64,
                    ) as i64;
                    castle.active = false;
                    castle.attacker_clan_id = None;
                    castle.score = 0.0;
                    castle.registrations.clear();
                    self.castle_route_retry_after.remove(&castle.id);
                    self.castle_route_attempts.remove(&castle.id);
                    cleared.push(castle.id);
                    castle.starts_at = next;
                    castle.ends_at = next + duration;
                    castle.route = None;
                    castle.route_requested = false;
                }
            }
        }
        self.sieges = sieges;
        self.cleared_siege_registrations = cleared;
    }

    fn rally_castle_defenders(&mut self, castle: &CastleState, now_ms: i64) {
        let stale: Vec<i64> = self
            .siege_defenders
            .iter()
            .filter_map(|(&bot_id, &cid)| {
                if cid != castle.id {
                    return None;
                }
                let keep = self.by_id.get(&bot_id).is_some_and(|&idx| {
                    let bot = &self.bots[idx];
                    is_castle_defender_clan(castle, bot.clan_id)
                        && !bot.dead
                        && bot.activity != "dead"
                        && !is_seated_bot(bot)
                        && bot.activity != "party_companion"
                        && bot.activity != "olympiad"
                        && bot.activity != "siege"
                        && bot.activity != "crafting"
                        && bot.activity != "shopping"
                        && bot.observing_raid.is_none()
                });
                (!keep).then_some(bot_id)
            })
            .collect();
        for bot_id in stale {
            self.siege_defenders.remove(&bot_id);
            if let Some(&idx) = self.by_id.get(&bot_id) {
                let bot = &mut self.bots[idx];
                if bot.activity == "siege_defend" && !is_seated_bot(bot) {
                    bot.activity = "hunting".to_string();
                    bot.activity_started_ms = now_ms;
                    bot.route.clear();
                }
            }
        }
        let mut rallied_by_clan: std::collections::BTreeMap<i64, usize> =
            std::collections::BTreeMap::new();
        for bot in &mut self.bots {
            if !is_castle_defender_clan(castle, bot.clan_id)
                || bot.dead
                || bot.activity == "dead"
                || is_seated_bot(bot)
                || bot.activity == "party_companion"
                || bot.activity == "olympiad"
                || bot.activity == "siege"
                || bot.activity == "crafting"
                || bot.activity == "shopping"
                || bot.observing_raid.is_some()
            {
                continue;
            }
            if self
                .siege_defenders
                .get(&bot.id)
                .is_some_and(|&bound_id| bound_id != castle.id)
            {
                continue;
            }
            let newly_rallied = bot.activity != "siege_defend"
                || self.siege_defenders.get(&bot.id) != Some(&castle.id);
            if newly_rallied {
                if bot.activity != "siege_defend" {
                    bot.activity = "siege_defend".to_string();
                    bot.activity_started_ms = now_ms;
                }
                self.siege_defenders.insert(bot.id, castle.id);
                *rallied_by_clan.entry(bot.clan_id).or_insert(0) += 1;
            }
        }
        for (def_clan_id, count) in rallied_by_clan {
            self.push_event(
                "siege",
                format!(
                    "Clan {} rallied {} defenders for castle {}",
                    self.clan_name(def_clan_id),
                    count,
                    castle.name
                ),
                now_ms,
                4,
            );
        }
    }

    fn release_castle_defenders(&mut self, castle_id: u32, now_ms: i64) {
        let released: Vec<i64> = self
            .siege_defenders
            .iter()
            .filter_map(|(&bot_id, &cid)| (cid == castle_id).then_some(bot_id))
            .collect();
        for bot_id in released {
            self.siege_defenders.remove(&bot_id);
            if let Some(&idx) = self.by_id.get(&bot_id) {
                let bot = &mut self.bots[idx];
                if bot.activity == "siege_defend" {
                    bot.activity = "hunting".to_string();
                    bot.activity_started_ms = now_ms;
                    bot.route.clear();
                }
            }
        }
    }

    fn tick_sieges_with_castles(
        &mut self,
        config: &SimulationConfig,
        store: Option<&Arc<Mutex<WorldStore>>>,
        now_ms: i64,
        sieges: &mut [CastleState],
        _cleared_siege_registrations: &mut Vec<u32>,
        newly_activated_sieges: &[u32],
    ) {
        if !config.sieges.enabled {
            return;
        }
        // Advance castle schedules and resolve active battles.
        // Clans already assaulting (or holding) another castle are not picked
        // again, so concurrent sieges get distinct attackers like the JS
        // BotSiege selector; if too few clans are eligible we fall back.
        let mut engaged: Vec<i64> = sieges
            .iter()
            .filter(|c| c.active)
            .filter_map(|c| c.attacker_clan_id)
            .collect();
        let mut owners: Vec<i64> = sieges
            .iter()
            .filter_map(|c| c.owner_clan_id)
            .collect();
        for index in 0..sieges.len() {
            let (active, ends, id) = {
                let c = &sieges[index];
                (c.active, c.ends_at, c.id)
            };
            if active && newly_activated_sieges.contains(&id) {
                if config.sieges.bot_sieges {
                    let owner = sieges[index].owner_clan_id;
                    let is_defender = |cid: i64| -> bool {
                        sieges[index].registrations.iter().any(|(reg_id, side)| {
                            *reg_id == cid
                                && matches!(side.as_str(), "defender" | "defender_pending")
                        })
                    };
                    let pick = |skip: &[i64]| -> Option<i64> {
                        self.clans
                            .iter()
                            .filter(|c| {
                                Some(c.id) != owner
                                    && c.level >= 4
                                    && !skip.contains(&c.id)
                                    && !is_defender(c.id)
                            })
                            .filter(|c| !owners.contains(&c.id))
                            .map(|c| (c.id, c.level, c.members.len()))
                            .max_by_key(|&(id, level, members)| (level, members, id))
                            .map(|(id, _, _)| id)
                    };
                    let attacker = pick(&engaged).or_else(|| pick(&[]));
                    let prev_attacker = sieges[index].attacker_clan_id;
                    if let Some(clan_id) = attacker {
                        let mut reg_added = false;
                        if !sieges[index]
                            .registrations
                            .iter()
                            .any(|(reg_id, _)| *reg_id == clan_id)
                        {
                            sieges[index]
                                .registrations
                                .push((clan_id, "attacker".to_string()));
                            reg_added = true;
                            if let Some(store) = store {
                                let persist_res = store
                                    .lock()
                                    .map_err(|_| std::io::Error::other("store lock poisoned"))
                                    .and_then(|mut st| {
                                        st.save_castle_siege_registrations(
                                            i64::from(id),
                                            &sieges[index].registrations,
                                        )
                                    });
                                if let Err(err) = persist_res {
                                    sieges[index].registrations.pop();
                                    sieges[index].attacker_clan_id = prev_attacker;
                                    eprintln!(
                                        "l2-server: failed to persist siege registrations for castle {id}: {err}"
                                    );
                                    continue;
                                }
                            }
                        }
                        let _ = reg_added;
                        sieges[index].attacker_clan_id = Some(clan_id);
                        if !engaged.contains(&clan_id) {
                            engaged.push(clan_id);
                        }
                        if !owners.contains(&clan_id) {
                            owners.push(clan_id);
                        }
                        let (hx, hy, hz, castle_id) = {
                            let c = &sieges[index];
                            (c.herald_x, c.herald_y, c.herald_z, c.id)
                        };
                        let first_loc = self.pick_castle_seed_loc(castle_id, clan_id, hx, hy);
                        if let (Some(tx), Some(from)) = (&self.geodata_tx, first_loc) {
                            if !sieges[index].route_requested {
                                match tx.try_send(GeodataRequest {
                                    target: GeodataTarget::Castle(castle_id),
                                    from,
                                    to: (hx, hy, hz),
                                    segmented: false,
                                    snap_epoch: 0,
                                }) {
                                    Ok(()) => {
                                        sieges[index].route_requested = true;
                                    }
                                    Err(std::sync::mpsc::TrySendError::Full(_)) => {}
                                    Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                                        self.disable_geodata_worker_with_sieges(sieges);
                                    }
                                }
                            }
                        }
                        for bot in &mut self.bots {
                            if bot.clan_id != clan_id
                                || is_seated_bot(bot)
                                || bot.activity == "party_companion"
                                || bot.activity == "olympiad"
                                || bot.activity == "siege_defend"
                                || self.siege_defenders.contains_key(&bot.id)
                            {
                                continue;
                            }
                            if bot.activity != "siege" {
                                bot.activity = "siege".to_string();
                                bot.activity_started_ms = now_ms;
                            }
                            bot.target_x = hx;
                            bot.target_y = hy;
                            bot.target_z = hz;
                            bot.route.clear();
                            bot.move_from = (bot.loc_x, bot.loc_y, bot.loc_z);
                            bot.move_started_ms = now_ms;
                            bot.move_ends_ms = now_ms;
                            reset_move_progress(bot, now_ms);
                        }
                        self.push_event(
                            "siege",
                            format!(
                                "Clan {} attacks castle {}",
                                self.clan_name(clan_id),
                                sieges[index].name
                            ),
                            now_ms,
                            5,
                        );
                    }
                }
                if now_ms < ends {
                    self.rally_castle_defenders(&sieges[index], now_ms);
                }
            } else if active && now_ms < ends {
                // Retry shared castle route request after queue-full or backoff expiry.
                let retry_at = *self.castle_route_retry_after.get(&id).unwrap_or(&0);
                if sieges[index].route.is_none()
                    && !sieges[index].route_requested
                    && now_ms >= retry_at
                {
                    if let (Some(clan_id), Some(tx)) =
                        (sieges[index].attacker_clan_id, &self.geodata_tx)
                    {
                        let (hx, hy, hz, castle_id) = {
                            let c = &sieges[index];
                            (c.herald_x, c.herald_y, c.herald_z, c.id)
                        };
                        if let Some(from) = self.pick_castle_seed_loc(castle_id, clan_id, hx, hy) {
                            match tx.try_send(GeodataRequest {
                                target: GeodataTarget::Castle(castle_id),
                                from,
                                to: (hx, hy, hz),
                                segmented: false,
                                snap_epoch: 0,
                            }) {
                                Ok(()) => {
                                    sieges[index].route_requested = true;
                                }
                                Err(std::sync::mpsc::TrySendError::Full(_)) => {}
                                Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                                    self.disable_geodata_worker_with_sieges(sieges);
                                }
                            }
                        }
                    }
                }
                // Rally owning clan and approved defender-allied bots into castle-bound
                // `siege_defend` state before scoring so defender power reflects real
                // living defenders (never `defender_pending` or multi-castle double-counts).
                self.rally_castle_defenders(&sieges[index], now_ms);
                // Each tick attackers press the castle based on living fighter power vs
                // living defenders (or owned castle base garrison when defenders are absent).
                // Zero living attackers never increase siege score.
                let attacker = sieges[index].attacker_clan_id;
                if let Some(clan_id) = attacker {
                    let owner = sieges[index].owner_clan_id;
                    let attacker_power: f64 = self
                        .bots
                        .iter()
                        .filter(|b| {
                            b.clan_id == clan_id
                                && !b.dead
                                && !is_seated_bot(b)
                                && b.activity == "siege"
                                && !self.siege_defenders.contains_key(&b.id)
                        })
                        .map(|b| f64::from(b.level.max(1)))
                        .sum();
                    let defender_bot_power: f64 = self
                        .bots
                        .iter()
                        .filter(|b| {
                            !b.dead
                                && !is_seated_bot(b)
                                && b.activity == "siege_defend"
                                && b.clan_id != clan_id
                                && self.siege_defenders.get(&b.id) == Some(&id)
                                && is_castle_defender_clan(&sieges[index], b.clan_id)
                        })
                        .map(|b| f64::from(b.level.max(1)))
                        .sum();
                    let defender_power = if owner.is_some() {
                        defender_bot_power.max(BASE_OWNED_CASTLE_GARRISON_POWER)
                    } else {
                        defender_bot_power
                    };
                    let delta = cold_siege_score_delta(
                        attacker_power,
                        defender_power,
                        sieges[index].score,
                    );
                    sieges[index].score = if attacker_power <= 0.0 {
                        if sieges[index].score > 0.0 {
                            (sieges[index].score + delta).max(0.0)
                        } else {
                            sieges[index].score
                        }
                    } else {
                        sieges[index].score + delta
                    };
                }
            } else if active && now_ms >= ends {
                // Finish siege: attackers capture when they out-score the garrison.
                let attacker = sieges[index].attacker_clan_id;
                let score = sieges[index].score;
                if let Some(clan_id) = attacker {
                    if score > 0.0 && sieges[index].owner_clan_id != Some(clan_id) {
                        let persisted = match store {
                            Some(store) => {
                                let res = store
                                    .lock()
                                    .map_err(|_| std::io::Error::other("store lock poisoned"))
                                    .and_then(|mut st| {
                                        st.save_castle_ownership_atomic(
                                            i64::from(id),
                                            clan_id,
                                            &[],
                                            None,
                                            None,
                                            true,
                                        )
                                    });
                                if let Err(ref err) = res {
                                    eprintln!(
                                        "l2-server: failed to persist castle {id} ownership transfer: {err}"
                                    );
                                }
                                res.is_ok()
                            }
                            None => true,
                        };
                        if persisted {
                            sieges[index].owner_clan_id = Some(clan_id);
                            self.push_event(
                                "siege",
                                format!(
                                    "Clan {} captured castle {}",
                                    self.clan_name(clan_id),
                                    sieges[index].name
                                ),
                                now_ms,
                                6,
                            );
                        }
                    } else if sieges[index].owner_clan_id != Some(clan_id) {
                        let summary = if let Some(owner_id) = sieges[index].owner_clan_id {
                            format!(
                                "Clan {} defended castle {} against {}",
                                self.clan_name(owner_id),
                                sieges[index].name,
                                self.clan_name(clan_id)
                            )
                        } else {
                            format!(
                                "Siege of castle {} ended without capture",
                                sieges[index].name
                            )
                        };
                        self.push_event("siege", summary, now_ms, 4);
                    }
                    for bot in &mut self.bots {
                        if bot.clan_id == clan_id && bot.activity == "siege" {
                            bot.activity = "hunting".to_string();
                            bot.activity_started_ms = now_ms;
                        }
                        if bot.clan_id == clan_id {
                            bot.route.clear();
                        }
                    }
                }
                self.release_castle_defenders(id, now_ms);
            }
        }
        let stale_castles: BTreeSet<u32> = self
            .siege_defenders
            .values()
            .copied()
            .filter(|&cid| {
                !sieges
                    .iter()
                    .any(|c| c.id == cid && c.active && now_ms < c.ends_at)
            })
            .collect();
        for cid in stale_castles {
            self.release_castle_defenders(cid, now_ms);
        }
    }

    fn clan_name(&self, clan_id: i64) -> String {
        self.clans
            .iter()
            .find(|c| c.id == clan_id)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "unknown".to_string())
    }

    fn migrate_cold_merchants_to_market_towns(&mut self, now_ms: i64) {
        let mut candidates: Vec<(usize, String)> = Vec::new();
        for (idx, bot) in self.bots.iter().enumerate() {
            if bot.phase != "cold"
                || bot.dead
                || bot.activity != "merchant"
                || bot.afk_shop.is_some()
            {
                continue;
            }
            let held = held_store_town(bot);
            if town_matches_grade_tier(&bot.town, bot.level, bot.karma, held) {
                continue;
            }
            let target = target_town_for_bot(
                bot.id,
                bot.level,
                bot.karma,
                held,
                Some((f64::from(bot.loc_x), f64::from(bot.loc_y))),
            );
            if target != bot.town {
                candidates.push((idx, target));
            }
        }
        for (idx, target_town) in candidates {
            let bot_id = self.bots[idx].id;
            let owner_key = format!("bot:{bot_id}");
            let temp_key = format!("migrate:{bot_id}");
            if find_plaza(&target_town).is_none() {
                continue;
            }
            ensure_town_shop_places(
                &mut self.shop_places,
                &target_town,
                self.geodata_cache.as_ref(),
            );
            // Reserve a slot in target_town BEFORE releasing the bot's existing
            // slot so a saturated target plaza never thrashes or drops occupancy.
            // Karma-carrying bots never fall back into guarded regular towns.
            let Some(loc) = self.shop_places.take(&target_town, &temp_key) else {
                continue;
            };
            self.shop_places.release(&owner_key);
            self.shop_places.release(&temp_key);
            self.shop_places.occupy(
                &owner_key,
                &target_town,
                f64::from(loc.loc_x),
                f64::from(loc.loc_y),
            );
            let bot = &mut self.bots[idx];
            bot.town = target_town.clone();
            bot.current_region = target_town;
            bot.loc_x = loc.loc_x;
            bot.loc_y = loc.loc_y;
            bot.loc_z = loc.loc_z;
            bot.spot_x = loc.loc_x;
            bot.spot_y = loc.loc_y;
            bot.spot_z = loc.loc_z;
            bot.target_x = loc.loc_x;
            bot.target_y = loc.loc_y;
            bot.target_z = loc.loc_z;
            bot.route.clear();
            bot.move_from = (loc.loc_x, loc.loc_y, loc.loc_z);
            bot.move_started_ms = now_ms;
            bot.move_ends_ms = now_ms;
            reset_move_progress(bot, now_ms);
        }
    }

    pub(super) fn detach_bot_from_party(&mut self, bot_idx: usize) {
        let Some(party_id) = self.bots[bot_idx].party_id.take() else {
            return;
        };
        let bot_id = self.bots[bot_idx].id;
        if !self.party_by_id.contains_key(&party_id) {
            self.rebuild_party_indexes();
        }
        let Some(party_idx) = self.party_by_id.get(&party_id).copied() else {
            return;
        };
        let was_leader = self
            .party_meta
            .get(&party_id)
            .is_some_and(|m| m.leader_id == bot_id)
            || self.parties[party_idx].members.first().copied() == Some(bot_id);
        self.parties[party_idx].members.retain(|&id| id != bot_id);
        if self.bot_to_party.get(&bot_id).map(String::as_str) == Some(party_id.as_str()) {
            self.bot_to_party.remove(&bot_id);
        }
        if self.parties[party_idx].members.len() < 2 {
            self.dissolve_party_at(party_idx);
        } else if was_leader {
            self.refresh_party_leader(&party_id);
        }
    }

    fn take_verified_town_stall_slot(
        &mut self,
        town: &str,
        owner_key: &str,
    ) -> Option<l2_bot_ops_core::shop_places::Loc3> {
        find_plaza(town)?;
        ensure_town_shop_places(
            &mut self.shop_places,
            town,
            self.geodata_cache.as_ref(),
        );
        let mut rejected_keys: Vec<String> = Vec::new();
        let mut chosen: Option<l2_bot_ops_core::shop_places::Loc3> = None;
        for attempt in 0..16usize {
            let tmp_key = format!("__tmp_slot:{owner_key}:{attempt}");
            let Some(loc) = self.shop_places.take(town, &tmp_key) else {
                break;
            };
            let in_stall = is_stall_area(town, f64::from(loc.loc_x), f64::from(loc.loc_y));
            let region_ok = regional_town(
                f64::from(loc.loc_x),
                f64::from(loc.loc_y),
                f64::from(loc.loc_z),
            )
            .town
            .name == town;
            if in_stall && region_ok {
                self.shop_places.release(&tmp_key);
                self.shop_places
                    .occupy(owner_key, town, f64::from(loc.loc_x), f64::from(loc.loc_y));
                chosen = Some(loc);
                break;
            }
            rejected_keys.push(tmp_key);
        }
        for key in rejected_keys {
            self.shop_places.release(&key);
        }
        chosen
    }

    fn ensure_bot_afk_trade_shops(
        &mut self,
        world: &LoadedWorldData,
        config: &SimulationConfig,
        store: &Arc<Mutex<WorldStore>>,
        now_ms: i64,
    ) {
        if !config.bot_population.enabled || self.bots.len() < 2 {
            return;
        }
        let target_shops = (self.bots.len() / 4).clamp(8, 48).min(self.bots.len() / 2);
        let mut active_total = 0usize;
        let mut active_sell = 0usize;
        let mut active_buy = 0usize;
        let mut active_giran = 0usize;
        let mut giran_buy = 0usize;
        let mut active_dion_gludio = 0usize;
        let mut legacy_merchants: Vec<usize> = Vec::new();
        let mut eligible_c_plus: Vec<usize> = Vec::new();
        let mut eligible_d: Vec<usize> = Vec::new();
        for (idx, bot) in self.bots.iter().enumerate() {
            if let Some(shop) = &bot.afk_shop {
                if shop.lines.iter().any(|l| l.count > 0) {
                    active_total += 1;
                    if shop.store_type == 1 {
                        active_sell += 1;
                    } else if shop.store_type == 3 {
                        active_buy += 1;
                        if bot.town == "Giran" {
                            giran_buy += 1;
                        }
                    }
                    if bot.town == "Giran" {
                        active_giran += 1;
                    } else if bot.town == "Dion" || bot.town == "Gludio" {
                        active_dion_gludio += 1;
                    }
                    continue;
                }
            }
            if bot.phase != "cold"
                || bot.dead
                || bot.afk_shop.is_some()
                || bot.afk_shop_backoff_until_ms > now_ms
                || has_open_craft_shop(bot)
                || bot.activity == "crafting"
                || is_siege_activity(&bot.activity)
                || bot.activity == "party_companion"
                || bot.observing_raid.is_some()
                || l2_world_data::restart::closes_towns(bot.karma)
            {
                continue;
            }
            if bot.activity == "merchant" {
                // Only convert town-square legacy merchants; keep stationary field/spawn
                // synthetic merchants at their original coordinates.
                if is_on_square(&bot.town, f64::from(bot.loc_x), f64::from(bot.loc_y)) {
                    legacy_merchants.push(idx);
                }
            } else if bot.activity == "hunting"
                && !matches!(bot.class_id, 56 | 57)
                && bot.level >= 40
            {
                eligible_c_plus.push(idx);
            } else if bot.activity == "hunting"
                && !matches!(bot.class_id, 56 | 57)
                && bot.level >= 20
            {
                eligible_d.push(idx);
            }
        }
        // Prefer Dwarves (non-crafters) first when promoting hunters to keep
        // class identity aligned with L2Solo world rules.
        let dwarf_first = |a: &usize, b: &usize| {
            let ba = &self.bots[*a];
            let bb = &self.bots[*b];
            let a_pref = u8::from(!(ba.race == 4 && !matches!(ba.class_id, 56 | 57)));
            let b_pref = u8::from(!(bb.race == 4 && !matches!(bb.class_id, 56 | 57)));
            a_pref.cmp(&b_pref).then_with(|| ba.id.cmp(&bb.id))
        };
        legacy_merchants.sort_by_key(|&i| self.bots[i].id);
        eligible_c_plus.sort_by(dwarf_first);
        eligible_d.sort_by(dwarf_first);

        let mut candidates: Vec<(usize, bool, bool)> = Vec::new();
        for idx in legacy_merchants {
            candidates.push((idx, true, false));
        }
        let mut hunting_count = self
            .bots
            .iter()
            .filter(|b| !b.dead && b.activity == "hunting")
            .count();
        // Only promote hunting bots in populated worlds (>= 16 bots) and always
        // preserve at least 4 active hunters. Keep a healthy Giran market (6..=16
        // active shops spread across all plaza quadrants) rather than capping at 2.
        let giran_target = target_shops.saturating_sub(2).min(16).max(2);
        if self.bots.len() >= 16 && hunting_count > 4 {
            // Preserve active Lv 40+ hunters: leave at least 2 Lv 40+ hunters if Giran
            // already meets `giran_target`, otherwise allow filling Giran's market.
            let c_plus_promote_cap = if active_giran >= giran_target {
                eligible_c_plus.len().saturating_sub(2)
            } else {
                (giran_target - active_giran).min(eligible_c_plus.len())
            };
            let c_plus_allowed: Vec<usize> = eligible_c_plus
                .into_iter()
                .take(c_plus_promote_cap)
                .collect();
            // Ensure Giran has at least one genuinely funded buy shop (from real
            // earned bot Adena — zero minting). Prefer a funded Lv 40+ allowed
            // bot first, falling back to the wealthiest eligible Lv 20+ hunter.
            if giran_buy == 0 && find_plaza("Giran").is_some() {
                let funded_giran_pick = c_plus_allowed
                    .iter()
                    .copied()
                    .filter(|&i| self.bots[i].adena >= 1_000)
                    .max_by_key(|&i| (self.bots[i].adena, std::cmp::Reverse(self.bots[i].id)))
                    .or_else(|| {
                        eligible_d
                            .iter()
                            .copied()
                            .filter(|&i| self.bots[i].adena >= 1_000)
                            .max_by_key(|&i| (self.bots[i].adena, std::cmp::Reverse(self.bots[i].id)))
                    });
                if let Some(pick) = funded_giran_pick {
                    candidates.push((pick, false, true));
                }
            }
            if active_giran < giran_target {
                for &idx in &c_plus_allowed {
                    if !candidates.iter().any(|&(c, _, _)| c == idx) {
                        candidates.push((idx, false, false));
                    }
                }
            }
            if active_dion_gludio < 2 {
                for idx in eligible_d.iter().copied().take(2) {
                    if !candidates.iter().any(|&(c, _, _)| c == idx) {
                        candidates.push((idx, false, false));
                    }
                }
            }
            for idx in c_plus_allowed.into_iter().chain(eligible_d) {
                if !candidates.iter().any(|&(c, _, _)| c == idx) {
                    candidates.push((idx, false, false));
                }
            }
        }

        let mut opened = 0usize;
        let mut attempts = 0usize;
        let mut flushed_barrier = false;
        let open_cap = if active_giran < giran_target { 20 } else { 12 };
        for (idx, is_existing_merchant, force_giran_buy) in candidates {
            if opened >= open_cap || attempts >= open_cap {
                break;
            }
            if !is_existing_merchant
                && (hunting_count <= 4
                    || (!force_giran_buy && active_total >= target_shops))
            {
                break;
            }
            let (bot_id, bot_level, bot_karma, bot_town, bot_x, bot_y, bot_z, held_opt, is_valid_existing_stall) = {
                let bot = &self.bots[idx];
                let held = held_store_town(bot).map(str::to_string);
                let town_ok = town_matches_grade_tier(
                    &bot.town,
                    bot.level,
                    bot.karma,
                    held.as_deref(),
                );
                let stall_crowded = self.bots.iter().any(|other| {
                    other.id != bot.id
                        && is_seated_bot(other)
                        && other.town == bot.town
                        && flat_dist(
                            f64::from(bot.loc_x),
                            f64::from(bot.loc_y),
                            f64::from(other.loc_x),
                            f64::from(other.loc_y),
                        ) < f64::from(l2_bot_ops_core::shop_places::SPACING)
                });
                let stall_ok = is_existing_merchant
                    && town_ok
                    && !stall_crowded
                    && find_plaza(&bot.town).is_some()
                    && is_stall_area(&bot.town, f64::from(bot.loc_x), f64::from(bot.loc_y))
                    && regional_town(
                        f64::from(bot.loc_x),
                        f64::from(bot.loc_y),
                        f64::from(bot.loc_z),
                    )
                    .town
                    .name == bot.town;
                (
                    bot.id,
                    bot.level,
                    bot.karma,
                    bot.town.clone(),
                    bot.loc_x,
                    bot.loc_y,
                    bot.loc_z,
                    held,
                    stall_ok,
                )
            };
            let target_town = if force_giran_buy {
                "Giran".to_string()
            } else if is_valid_existing_stall {
                bot_town
            } else {
                target_town_for_bot(
                    bot_id,
                    bot_level,
                    bot_karma,
                    held_opt.as_deref(),
                    Some((f64::from(bot_x), f64::from(bot_y))),
                )
            };
            if find_plaza(&target_town).is_none() {
                continue;
            }
            let afk_key = format!("afk:{bot_id}");
            let bot_key = format!("bot:{bot_id}");
            // Never release `bot:{bot_id}` before `open_bot_afk_trade_shop` succeeds:
            // newly spawned merchants not yet flushed to `bot_life_state` will fail
            // that insert, and releasing early would leak their plaza slot.
            let loc = if is_valid_existing_stall {
                l2_bot_ops_core::shop_places::Loc3 {
                    loc_x: bot_x,
                    loc_y: bot_y,
                    loc_z: bot_z,
                }
            } else {
                let Some(slot) = self.take_verified_town_stall_slot(&target_town, &afk_key) else {
                    continue;
                };
                slot
            };

            let want_buy = force_giran_buy
                || (active_sell > 0
                    && ((active_buy < 2 && active_total >= 2)
                        || active_buy.saturating_mul(10)
                            < active_total.saturating_add(1).saturating_mul(3)));
            let bot_adena = self.bots[idx].adena.max(0);
            // Buy shops must be strictly funded from real earned bot Adena (zero minting).
            let store_type: u8 = if want_buy && bot_adena >= 100 { 3 } else { 1 };
            let salt = hash64(bot_id.unsigned_abs() ^ now_ms.unsigned_abs() ^ 0xA4F1_5409);
            let (title, lines, escrow_adena) =
                build_bot_afk_shop_lines(world, bot_level, store_type, salt, bot_adena);
            if lines.is_empty() || (store_type == 3 && escrow_adena <= 0) {
                if !is_valid_existing_stall {
                    self.shop_places.release(&afk_key);
                }
                continue;
            }
            if !flushed_barrier {
                // Fence queued l2-bot-persist upserts before synchronous SQLite writes.
                self.flush_persist_barrier();
                flushed_barrier = true;
            }
            attempts += 1;
            let spec = NewAfkTradeShopSpec {
                owner_id: bot_id,
                store_type,
                title,
                town: target_town.clone(),
                loc_x: loc.loc_x,
                loc_y: loc.loc_y,
                loc_z: loc.loc_z,
                head: 0,
                package_sale: false,
                escrow_adena,
                owner_adena_snapshot: Some(bot_adena),
                lines,
            };
            let opened_res = match store.lock() {
                Ok(mut st) => match st.open_bot_afk_trade_shop(&spec, now_ms) {
                    Ok(res) => Some(res),
                    Err(err) => {
                        let backoff_ms = if err.kind() == std::io::ErrorKind::AlreadyExists {
                            300_000
                        } else {
                            eprintln!("[living-world] open_bot_afk_trade_shop failed for bot {bot_id}: {err}");
                            60_000
                        };
                        self.bots[idx].afk_shop_backoff_until_ms =
                            now_ms.saturating_add(backoff_ms);
                        None
                    }
                },
                Err(err) => {
                    eprintln!("[living-world] WorldStore lock poisoned while opening AFK shop for bot {bot_id}: {err}");
                    self.bots[idx].afk_shop_backoff_until_ms = now_ms.saturating_add(60_000);
                    None
                }
            };
            let Some(opened_shop) = opened_res else {
                if !is_valid_existing_stall {
                    self.shop_places.release(&afk_key);
                }
                continue;
            };
            let row = opened_shop.shop;
            self.bots[idx].adena = opened_shop.owner_adena;
            self.bots[idx].afk_shop_backoff_until_ms = 0;
            self.detach_bot_from_party(idx);
            self.shop_places.release(&bot_key);
            if is_valid_existing_stall {
                self.shop_places.occupy(
                    &afk_key,
                    &target_town,
                    f64::from(row.loc_x),
                    f64::from(row.loc_y),
                );
            }
            let was_hunting = self.bots[idx].activity == "hunting";
            let bot = &mut self.bots[idx];
            bot.activity = "merchant".to_string();
            bot.activity_started_ms = now_ms;
            bot.town = target_town.clone();
            bot.current_region = target_town.clone();
            bot.loc_x = row.loc_x;
            bot.loc_y = row.loc_y;
            bot.loc_z = row.loc_z;
            bot.spot_x = row.loc_x;
            bot.spot_y = row.loc_y;
            bot.spot_z = row.loc_z;
            bot.target_x = row.loc_x;
            bot.target_y = row.loc_y;
            bot.target_z = row.loc_z;
            bot.move_from = (row.loc_x, row.loc_y, row.loc_z);
            bot.move_started_ms = now_ms;
            bot.move_ends_ms = now_ms;
            bot.route.clear();
            reset_move_progress(bot, now_ms);
            bot.merchant_title = Some(row.title.clone());
            bot.afk_shop = Some(AfkBotShop {
                shop_id: row.id,
                store_type: row.store_type,
                title: row.title,
                package_sale: row.package_sale,
                escrow_adena: row.escrow_adena,
                revision: row.revision,
                lines: row.lines,
            });
            active_total += 1;
            if store_type == 1 {
                active_sell += 1;
            } else {
                active_buy += 1;
            }
            if was_hunting {
                hunting_count = hunting_count.saturating_sub(1);
            }
            opened += 1;
        }
    }

    fn ensure_bot_craft_shops(
        &mut self,
        world: &LoadedWorldData,
        config: &SimulationConfig,
        now_ms: i64,
    ) {
        if !config.bot_population.enabled || self.bots.len() < 16 {
            return;
        }
        const MAX_CRAFT_WORKSHOPS: usize = 12;
        let mut open_count = 0usize;
        let mut hunting_count = 0usize;
        let mut candidates: Vec<usize> = Vec::new();
        for (idx, bot) in self.bots.iter().enumerate() {
            if !bot.dead && bot.activity == "hunting" {
                hunting_count += 1;
            }
            if has_open_craft_shop(bot) {
                open_count += 1;
                continue;
            }
            if bot.phase != "cold"
                || bot.dead
                || bot.afk_shop.is_some()
                || held_store_town(bot).is_some()
                || bot.activity == "crafting"
                || is_siege_activity(&bot.activity)
                || bot.activity == "party_companion"
                || bot.activity == "olympiad"
                || bot.observing_raid.is_some()
                || l2_world_data::restart::closes_towns(bot.karma)
                || bot.level < 20
                || bot.race != 4
                || !matches!(bot.class_id, 56 | 57)
            {
                continue;
            }
            candidates.push(idx);
        }
        if open_count >= MAX_CRAFT_WORKSHOPS || candidates.is_empty() {
            return;
        }
        // Prefer non-merchant crafters first so active trade stalls stay put.
        candidates.sort_by_key(|&i| {
            let b = &self.bots[i];
            (u8::from(b.activity == "merchant"), u8::from(b.class_id != 57), b.id)
        });
        let mut opened = 0usize;
        for idx in candidates {
            if open_count >= MAX_CRAFT_WORKSHOPS || opened >= 6 {
                break;
            }
            let was_hunting = self.bots[idx].activity == "hunting";
            if was_hunting && hunting_count <= 4 {
                continue;
            }
            let (bot_id, bot_level) = (self.bots[idx].id, self.bots[idx].level);
            let entries_and_title = build_craft_shop_entries(world, bot_id, bot_level);
            let Some((title, entries)) = entries_and_title else {
                continue;
            };
            let state_key = format!("state:{bot_id}");
            let bot_key = format!("bot:{bot_id}");
            let Some(loc) = self.take_verified_town_stall_slot("Giran", &state_key) else {
                break;
            };
            self.detach_bot_from_party(idx);
            self.shop_places.release(&bot_key);
            let bot = &mut self.bots[idx];
            bot.activity = "crafting".to_string();
            bot.activity_started_ms = now_ms;
            bot.town = "Giran".to_string();
            bot.current_region = "Giran".to_string();
            bot.loc_x = loc.loc_x;
            bot.loc_y = loc.loc_y;
            bot.loc_z = loc.loc_z;
            bot.spot_x = loc.loc_x;
            bot.spot_y = loc.loc_y;
            bot.spot_z = loc.loc_z;
            bot.target_x = loc.loc_x;
            bot.target_y = loc.loc_y;
            bot.target_z = loc.loc_z;
            bot.move_from = (loc.loc_x, loc.loc_y, loc.loc_z);
            bot.move_started_ms = now_ms;
            bot.move_ends_ms = now_ms;
            bot.route.clear();
            reset_move_progress(bot, now_ms);
            bot.merchant_title = None;
            bot.afk_shop = None;
            bot.extra_stats.insert(
                "craftShop".to_string(),
                json!({
                    "open": true,
                    "town": "Giran",
                    "title": title,
                    "loc": {
                        "locX": loc.loc_x,
                        "locY": loc.loc_y,
                        "locZ": loc.loc_z,
                    },
                    "entries": entries,
                }),
            );
            if was_hunting {
                hunting_count = hunting_count.saturating_sub(1);
            }
            open_count += 1;
            opened += 1;
        }
    }

    fn ensure_plaza_visitors(&mut self, config: &SimulationConfig, now_ms: i64) {
        if !config.bot_population.enabled || self.bots.len() < 16 {
            return;
        }
        const TARGET_GIRAN_VISITORS: usize = 5;
        const VISITOR_DWELL_MS: i64 = 180_000;
        let mut giran_visitors = 0usize;
        let mut to_release: Vec<usize> = Vec::new();
        for (idx, bot) in self.bots.iter().enumerate() {
            if bot.activity == "shopping" && bot.town == "Giran" {
                if bot.phase == "cold" && now_ms.saturating_sub(bot.activity_started_ms) >= VISITOR_DWELL_MS {
                    to_release.push(idx);
                } else {
                    giran_visitors += 1;
                }
            }
        }
        let mut released_indices: HashSet<usize> = HashSet::with_capacity(to_release.len());
        for idx in to_release {
            released_indices.insert(idx);
            let bot_id = self.bots[idx].id;
            let salt = bot_id.unsigned_abs() ^ now_ms.unsigned_abs();
            let bot = &mut self.bots[idx];
            bot.activity = "hunting".to_string();
            bot.activity_started_ms = now_ms;
            if !self.align_bot_to_party_spot(idx, now_ms, true) {
                let bot = &mut self.bots[idx];
                apply_spot(bot, &self.spots, salt, true);
            }
            let bot = &mut self.bots[idx];
            bot.route.clear();
            bot.move_started_ms = now_ms;
            bot.move_ends_ms = now_ms;
            reset_move_progress(bot, now_ms);
            reset_bot_resolve_window(bot, now_ms);
        }
        if giran_visitors >= TARGET_GIRAN_VISITORS {
            return;
        }
        let Some(plaza) = find_plaza("Giran") else {
            return;
        };
        let raw_xy = candidates_for_town("Giran");
        if raw_xy.len() < 2 {
            return;
        }
        // Reuse the tick-synced GeodataWorld (never lock/clone the global region cache).
        let geo_floor = self.tick_geo_world.as_ref();
        let loaded_regions = &self.tick_geo_loaded;
        let needed = TARGET_GIRAN_VISITORS - giran_visitors;
        let pair_count = raw_xy.len() / 2;
        let mut hunting_count = self
            .bots
            .iter()
            .filter(|b| !b.dead && b.activity == "hunting")
            .count();
        let bot_len = self.bots.len();
        let start_idx = usize::try_from(now_ms.max(0) / 5_000).unwrap_or(0) % bot_len;
        let mut added = 0usize;
        let mut scanned = 0usize;
        let mut picked_visitors: Vec<(usize, i32, i32, i32)> = Vec::new();
        for offset in 0..bot_len {
            if added >= needed || hunting_count <= 4 || scanned >= 16 {
                break;
            }
            let idx = (start_idx + offset) % bot_len;
            if released_indices.contains(&idx) {
                continue;
            }
            let eligible = {
                let b = &self.bots[idx];
                b.phase == "cold"
                    && !b.dead
                    && b.activity == "hunting"
                    && b.afk_shop.is_none()
                    && !has_open_craft_shop(b)
                    && b.observing_raid.is_none()
                    && b.level >= 20
                    && !l2_world_data::restart::closes_towns(b.karma)
            };
            if !eligible {
                continue;
            }
            scanned += 1;
            let seed = hash64(self.bots[idx].id.unsigned_abs() ^ now_ms.unsigned_abs() ^ 0x51A2_A110);
            let mut picked: Option<(i32, i32, i32)> = None;
            for step in 0..16 {
                let p_idx = usize::try_from(seed % (pair_count as u64))
                    .unwrap_or(0)
                    .wrapping_add(step * 17)
                    % pair_count;
                let x = raw_xy[p_idx * 2];
                let y = raw_xy[p_idx * 2 + 1];
                if !is_stall_area("Giran", f64::from(x), f64::from(y)) {
                    continue;
                }
                let mut z = plaza.loc_z;
                if let Some(gw) = geo_floor {
                    if gw.is_in_virtual_obstacle(x, y) {
                        continue;
                    }
                    let key = (
                        l2_geodata_core::region_x_of(x),
                        l2_geodata_core::region_y_of(y),
                    );
                    if loaded_regions.contains(&key) {
                        if gw.stand_point_walkable(x, y, plaza.loc_z, 128) == Some(false) {
                            continue;
                        }
                        if let Some(fz) = gw.floor_z(x, y, plaza.loc_z) {
                            z = fz;
                        }
                    }
                }
                if regional_town(f64::from(x), f64::from(y), f64::from(z))
                    .town
                    .name
                    != "Giran"
                {
                    continue;
                }
                picked = Some((x, y, z));
                break;
            }
            let Some((x, y, z)) = picked else {
                continue;
            };
            picked_visitors.push((idx, x, y, z));
            hunting_count = hunting_count.saturating_sub(1);
            added += 1;
        }
        for (idx, x, y, z) in picked_visitors {
            // Bot-only parties retain their party slot during temporary town errands.
            let bot = &mut self.bots[idx];
            bot.activity = "shopping".to_string();
            bot.activity_started_ms = now_ms;
            bot.town = "Giran".to_string();
            bot.current_region = "Giran".to_string();
            bot.loc_x = x;
            bot.loc_y = y;
            bot.loc_z = z;
            bot.spot_x = x;
            bot.spot_y = y;
            bot.spot_z = z;
            bot.target_x = x;
            bot.target_y = y;
            bot.target_z = z;
            bot.move_from = (x, y, z);
            bot.move_started_ms = now_ms;
            bot.move_ends_ms = now_ms;
            bot.next_ambient_move_ms = now_ms;
            bot.route.clear();
            reset_move_progress(bot, now_ms);
        }
    }

    fn tick_market(
        &mut self,
        world: &LoadedWorldData,
        config: &SimulationConfig,
        store: &Arc<Mutex<WorldStore>>,
        now_ms: i64,
    ) {
        self.ensure_bot_afk_trade_shops(world, config, store, now_ms);
        self.ensure_bot_craft_shops(world, config, now_ms);
        self.ensure_plaza_visitors(config, now_ms);

        // Rebuild AFK listings from merchant bots deterministically.
        self.market.clear();
        for bot in &self.bots {
            if let Some(listing) = market_listing_for_bot(world, bot) {
                self.market.push(listing);
            }
        }
        // Sort the board deterministically with the trade-core comparator.
        let line = |l: &MarketListing| BoardLine {
            record_id: l.id,
            revision: None,
            custody_policy: 0,
            line_id: l.id,
            kind: "shop".to_string(),
            store_type: l.store_type,
            owner_id: l.owner_id,
            town: Some(l.town.clone()),
            bot_owned: true,
            self_id: l.self_id as i32,
            enchant: l.enchant,
            count: l.count,
            price: l.price as f64,
            pricing_json: None,
            fills: 0,
            group: None,
        };
        let lines: Vec<BoardLine> = self.market.iter().map(line).collect();
        // The trade-core comparator is only used as an advisory consistency
        // check: a sort comparator must be a strict total order, and the live
        // board is ordered by immutable listing keys below.
        let _ordering_consistent = lines
            .windows(2)
            .all(|pair| compare_lines(&pair[0], &pair[1]) != std::cmp::Ordering::Greater);
        let mut order: Vec<usize> = (0..self.market.len()).collect();
        order.sort_by_key(|&i| {
            let listing = &self.market[i];
            (listing.store_type, listing.self_id, listing.price, listing.id)
        });

        let sell_listings: Vec<usize> = order
            .iter()
            .copied()
            .filter(|&i| self.market[i].store_type == 1)
            .collect();
        // Simulate strictly conservative AFK trades: a real buyer must afford
        // the purchase (verified via l2_economy_verified::transfer_adena),
        // Adena transfers buyer -> seller with zero minting, and seller stock
        // decrements (closing the shop when sold out).
        if !sell_listings.is_empty() && self.bots.len() >= 2 {
            let seed = hash64((now_ms as u64) ^ 0xC0FFEE);
            let target_idx = sell_listings[(seed % sell_listings.len() as u64) as usize];
            let listing = self.market[target_idx].clone();
            let seller_id = listing.owner_id;
            let Some(&seller_idx) = self.by_id.get(&seller_id) else {
                return;
            };
            let is_afk_shop = self.bots[seller_idx].afk_shop.is_some();
            if is_afk_shop && self.bots[seller_idx].phase == "hot" {
                return;
            }
            let current_stock = if let Some(shop) = &self.bots[seller_idx].afk_shop {
                shop.lines
                    .iter()
                    .find(|l| Some(l.id) == listing.afk_line_id)
                    .map_or(0, |l| l.count.max(0))
            } else {
                market_stock_for_bot(&self.bots[seller_idx])
            };
            let raw_count = current_stock.min(5 + (seed % 10) as i64).max(0);
            let count = if is_afk_shop {
                raw_count.min((current_stock / 4).max(1))
            } else {
                raw_count
            };
            if count <= 0 || listing.price <= 0 {
                return;
            }
            let Some(adena) = count.checked_mul(listing.price) else {
                return;
            };
            let seller_adena = self.bots[seller_idx].adena;
            if seller_adena < 0 {
                return;
            }
            let start = usize::try_from(
                hash64(now_ms.unsigned_abs() ^ (self.market_trades << 8))
                    % (self.bots.len() as u64),
            )
            .unwrap_or(0);
            let scan = self.bots.len().min(128);
            let buyer_opt = (0..scan).find_map(|offset| {
                let idx = (start + offset) % self.bots.len();
                let b = &self.bots[idx];
                if b.id == seller_id || is_seated_bot(b) || b.adena < adena || b.adena < 0 {
                    return None;
                }
                let next = l2_economy_verified::transfer_adena(
                    b.adena.unsigned_abs(),
                    seller_adena.unsigned_abs(),
                    adena.unsigned_abs(),
                )?;
                Some((idx, next))
            });
            let Some((buyer_idx, next)) = buyer_opt else {
                return;
            };
            let remaining_stock = current_stock.saturating_sub(count);
            // Atomically settle real afk_trade_lines + buyer/seller bot_life_state
            // wallets (and seller hunting transition on fill) BEFORE mutating memory.
            let buyer_id_for_db = self.bots[buyer_idx].id;
            let buyer_adena_snapshot = self.bots[buyer_idx].adena;
            let seller_adena_snapshot = self.bots[seller_idx].adena;
            let afk_update = if let Some(shop) = self.bots[seller_idx].afk_shop.as_ref() {
                let Some(afk_line_id) = listing.afk_line_id else {
                    return;
                };
                let (shop_id, expected_rev) = (shop.shop_id, shop.revision);
                self.flush_persist_barrier();
                let settlement = ColdAfkSellSettlement {
                    shop_id,
                    owner_id: seller_id,
                    buyer_id: buyer_id_for_db,
                    line_id: afk_line_id,
                    new_count: remaining_stock,
                    adena,
                    expected_revision: expected_rev,
                    buyer_adena_snapshot: Some(buyer_adena_snapshot),
                    seller_adena_snapshot: Some(seller_adena_snapshot),
                    now_ms,
                };
                let res = match store.lock() {
                    Ok(mut st) => match st.settle_cold_bot_afk_sell_line(&settlement) {
                        Ok(outcome) => outcome,
                        Err(err) => {
                            eprintln!("[living-world] settle_cold_bot_afk_sell_line failed for shop {shop_id}: {err}");
                            None
                        }
                    },
                    Err(err) => {
                        eprintln!("[living-world] WorldStore lock poisoned during cold AFK sell for shop {shop_id}: {err}");
                        None
                    }
                };
                let Some((new_rev, filled)) = res else {
                    return;
                };
                Some((new_rev, filled))
            } else {
                None
            };
            self.bots[buyer_idx].adena = next.from_adena as i64;
            self.bots[seller_idx].adena = next.to_adena as i64;
            let buyer_id = self.bots[buyer_idx].id;
            let buyer_name = self.bots[buyer_idx].name.clone();
            let shop_closed = if let Some((new_rev, filled)) = afk_update {
                if let Some(shop) = self.bots[seller_idx].afk_shop.as_mut() {
                    shop.revision = new_rev;
                    if let Some(line) = shop
                        .lines
                        .iter_mut()
                        .find(|l| Some(l.id) == listing.afk_line_id)
                    {
                        line.count = remaining_stock;
                    }
                }
                if filled {
                    self.bots[seller_idx].afk_shop = None;
                }
                filled
            } else {
                self.bots[seller_idx].market_stock = Some(remaining_stock);
                self.bots[seller_idx].market_revision =
                    self.bots[seller_idx].market_revision.saturating_add(1);
                remaining_stock == 0
            };
            if shop_closed {
                self.bots[seller_idx].merchant_title = None;
                self.bots[seller_idx].activity = "hunting".to_string();
                self.bots[seller_idx].activity_started_ms = now_ms;
                if !self.align_bot_to_party_spot(seller_idx, now_ms, true) {
                    let salt = (seller_id as u64) ^ (now_ms as u64);
                    apply_spot(&mut self.bots[seller_idx], &self.spots, salt, true);
                }
                let seller = &mut self.bots[seller_idx];
                seller.route.clear();
                seller.move_started_ms = now_ms;
                seller.move_ends_ms = now_ms;
                reset_move_progress(seller, now_ms);
                reset_bot_resolve_window(seller, now_ms);
                self.market.retain(|l| l.owner_id != seller_id);
                self.shop_places.release(&format!("bot:{seller_id}"));
                self.shop_places.release(&format!("afk:{seller_id}"));
            } else if let Some(l) = self
                .market
                .iter_mut()
                .find(|l| l.owner_id == seller_id && l.afk_line_id == listing.afk_line_id)
            {
                l.count = remaining_stock;
            }

            let item_id = listing.self_id;
            let item_name = listing.name;
            let town = listing.town;
            let entry = self
                .market_by_item
                .entry(item_id)
                .or_insert_with(|| (0, 0, 0, item_name.clone()));
            entry.0 = entry.0.saturating_add(1);
            entry.1 = entry.1.saturating_add(count.unsigned_abs());
            entry.2 = entry.2.saturating_add(adena.unsigned_abs());
            self.market_trades = self.market_trades.saturating_add(1);
            self.market_volume = self.market_volume.saturating_add(count.unsigned_abs());
            self.market_adena = self.market_adena.saturating_add(adena);
            let trade_id = self.market_trades;
            let seller_name = listing.owner_name;
            self.market_recent.push(json!({
                "id": trade_id,
                "eventKey": format!("native:{trade_id}"),
                "at": now_ms,
                "channel": "afk_trade",
                "sourceType": "afk_trade",
                "selfId": item_id,
                "enchant": Value::Null,
                "itemName": item_name,
                "quantity": count,
                "unitPrice": listing.price,
                "adena": adena,
                "town": town,
                "seller": {"characterId": seller_id, "name": seller_name},
                "buyer": {"characterId": buyer_id, "name": buyer_name},
            }));
            if self.market_recent.len() > 60 {
                let excess = self.market_recent.len() - 60;
                self.market_recent.drain(0..excess);
            }
        }
    }
}

fn build_bot_afk_shop_lines(
    world: &LoadedWorldData,
    level: i32,
    store_type: u8,
    salt: u64,
    available_adena: i64,
) -> (String, Vec<NewAfkTradeLineSpec>, i64) {
    const NO_GRADE_SELL: &[(u32, &str, i64)] = &[
        (1835, "Soulshot: No Grade", 8),
        (2509, "Spiritshot: No Grade", 18),
        (3947, "Blessed Spiritshot: No Grade", 40),
        (1060, "Lesser Healing Potion", 35),
    ];
    const NO_GRADE_BUY: &[(u32, &str, i64)] = &[
        (1864, "Stem", 80),
        (1865, "Varnish", 160),
        (1866, "Suede", 240),
        (1867, "Animal Skin", 120),
        (1868, "Thread", 80),
        (1869, "Iron Ore", 160),
    ];
    const D_GRADE_SELL: &[(u32, &str, i64)] = &[
        (1463, "Soulshot: D-Grade", 12),
        (2510, "Spiritshot: D-Grade", 28),
        (3948, "Blessed Spiritshot: D-Grade", 85),
        (1458, "Crystal: D-Grade", 650),
        (1061, "Healing Potion", 100),
    ];
    const D_GRADE_BUY: &[(u32, &str, i64)] = &[
        (1870, "Coal", 160),
        (1871, "Charcoal", 160),
        (1872, "Animal Bone", 120),
        (1873, "Silver Nugget", 400),
        (1878, "Braided Hemp", 400),
        (1879, "Cokes", 960),
        (1458, "Crystal: D-Grade", 600),
    ];
    const C_PLUS_SELL: &[(u32, &str, i64)] = &[
        (1464, "Soulshot: C-Grade", 18),
        (2511, "Spiritshot: C-Grade", 42),
        (3949, "Blessed Spiritshot: C-Grade", 180),
        (1459, "Crystal: C-Grade", 3000),
        (1539, "Greater Healing Potion", 400),
        (951, "Scroll: Enchant Weapon (C)", 110_000),
        (952, "Scroll: Enchant Armor (C)", 15_000),
    ];
    const C_PLUS_BUY: &[(u32, &str, i64)] = &[
        (1874, "Oriharukon Ore", 2400),
        (1875, "Stone of Purity", 2400),
        (1876, "Mithril Ore", 800),
        (1877, "Adamantite Nugget", 4000),
        (1880, "Steel", 1600),
        (1881, "Coarse Bone Powder", 1200),
        (1882, "Leather", 720),
        (1884, "Compound Braid", 2400),
        (1885, "High Grade Suede", 1920),
        (1459, "Crystal: C-Grade", 2800),
    ];

    let (pool, title) = match (level >= 40, level >= 20, store_type) {
        (true, _, 3) => (C_PLUS_BUY, "WTB C+ Craft Materials"),
        (true, _, _) => (C_PLUS_SELL, "WTS C-Grade Shots"),
        (false, true, 3) => (D_GRADE_BUY, "WTB D-Grade Materials"),
        (false, true, _) => (D_GRADE_SELL, "WTS D-Grade Shots"),
        (false, false, 3) => (NO_GRADE_BUY, "WTB Starter Materials"),
        (false, false, _) => (NO_GRADE_SELL, "WTS Shots & Potions"),
    };
    let line_count = (2 + usize::from((salt & 1) != 0)).min(pool.len());
    let start = usize::try_from(salt % (pool.len() as u64)).unwrap_or(0);
    let max_escrow = available_adena.clamp(0, 2_000_000);
    let mut lines = Vec::with_capacity(line_count);
    let mut escrow_adena = 0i64;
    for slot in 0..line_count {
        // Step by 1 so even 4-element pools (NO_GRADE_SELL) never emit duplicate self_id lines.
        let (self_id, fallback_name, fallback_price) = pool[(start + slot) % pool.len()];
        let wire = world.item_wire.get(&self_id);
        let name = wire
            .map(|w| w.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| fallback_name.to_string());
        let stackable = wire.map_or(true, |w| w.stackable);
        let base_price = world
            .static_world
            .get_item(self_id)
            .map(|it| it.price)
            .filter(|&p| p.is_finite() && p >= 1.0)
            .unwrap_or(fallback_price as f64);
        let h = hash64(salt.wrapping_add(slot as u64 * 0x9E37));
        let jitter = 0.92 + ((h % 17) as f64) / 100.0;
        let price = if store_type == 3 {
            #[allow(clippy::cast_possible_truncation)]
            let p = (base_price * 0.7 * jitter).round().clamp(1.0, 500_000.0) as i64;
            p
        } else {
            #[allow(clippy::cast_possible_truncation)]
            let p = npc_buy_price(base_price * jitter)
                .round()
                .clamp(1.0, 1_000_000.0) as i64;
            p
        };
        let mut count = if store_type == 3 {
            let max_by_budget = (80_000i64 / price.max(1)).max(1);
            (5 + (h % 20) as i64).min(max_by_budget).max(1)
        } else if price >= 10_000 {
            (2 + (h % 5) as i64).max(1)
        } else {
            (20 + (h % 80) as i64).max(1)
        };
        if store_type == 3 {
            let remaining_budget = max_escrow.saturating_sub(escrow_adena);
            if remaining_budget < price {
                continue;
            }
            let max_affordable = remaining_budget / price.max(1);
            count = count.min(max_affordable);
            if count <= 0 {
                continue;
            }
            escrow_adena = escrow_adena.saturating_add(count.saturating_mul(price));
        }
        lines.push(NewAfkTradeLineSpec {
            self_id,
            name,
            count,
            price,
            enchant: 0,
            slot: i32::try_from(slot).unwrap_or(0),
            stackable,
        });
    }
    (title.to_string(), lines, escrow_adena)
}

fn build_craft_shop_entries(
    world: &LoadedWorldData,
    bot_id: i64,
    level: i32,
) -> Option<(String, Vec<Value>)> {
    let target_grades: &[&str] = if level >= 40 {
        &["c", "d", "resource"]
    } else {
        &["d", "resource"]
    };
    let start = usize::try_from(bot_id.unsigned_abs() % (CRAFT_STATION_COUNT as u64)).unwrap_or(0);
    let mut chosen_station = None;
    for offset in 0..CRAFT_STATION_COUNT {
        let st = craft_station_at((start + offset) % CRAFT_STATION_COUNT);
        if target_grades.contains(&st.grade) {
            chosen_station = Some(st);
            break;
        }
    }
    let station = chosen_station.unwrap_or_else(|| craft_station_at(0));
    let mut entries = Vec::new();
    let fee_for = |recipe_level: i32| -> i64 {
        (500 + i64::from(recipe_level.max(1)) * 100).clamp(500, 50_000)
    };
    if let Some(ids) = station.recipe_ids {
        for &rid in ids {
            if entries.len() >= MAX_PUBLIC_RECIPES {
                break;
            }
            if let Some(recipe) = world.recipes_by_id.get(&rid) {
                entries.push(json!({
                    "recipeId": recipe.recipe_id,
                    "price": fee_for(recipe.level),
                }));
            }
        }
    }
    if entries.is_empty() {
        let max_craft_lv = if level >= 40 { 6 } else { 4 };
        let mut rids: Vec<i32> = world
            .recipes_by_id
            .values()
            .filter(|r| r.recipe_id > 0 && r.level <= max_craft_lv)
            .map(|r| r.recipe_id)
            .collect();
        rids.sort_unstable();
        for rid in rids.into_iter().take(MAX_PUBLIC_RECIPES.min(8)) {
            if let Some(recipe) = world.recipes_by_id.get(&rid) {
                entries.push(json!({
                    "recipeId": recipe.recipe_id,
                    "price": fee_for(recipe.level),
                }));
            }
        }
    }
    if entries.is_empty() {
        return None;
    }
    let title = station.title.chars().take(29).collect::<String>();
    Some((title, entries))
}

/// Resolves one bot EXP award through the effective cap without ever lowering
/// the bot's current level or EXP (legacy rows may carry exp=0 at a high level).
pub(super) fn resolve_bot_exp_award(
    world: &LoadedWorldData,
    level: i32,
    exp: i64,
    requested_exp: u64,
    max_level: u32,
) -> (i32, i64) {
    let thresholds = &world.static_world.experience().levels;
    let progression = resolve_exp_progression(
        exp.max(0) as u64,
        requested_exp,
        level.max(1) as u32,
        max_level.max(1),
        thresholds,
    );
    (
        level.max(i32::try_from(progression.level).unwrap_or(level)),
        i64::try_from(progression.total_exp).unwrap_or(i64::MAX),
    )
}

fn simulate_cold_bot(
    bot: &BotState,
    world: &LoadedWorldData,
    now_ms: i64,
    exp_mult: f64,
    sp_mult: f64,
    adena_mult: f64,
    max_level: u32,
) -> BotDelta {
    let dt = (now_ms - bot.last_resolved_ms).clamp(0, MAX_DT_MS);
    let mut rng = FastRng::from_seed(
        (bot.id as u64)
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .wrapping_add(bot.last_resolved_ms as u64),
    );
    let mut level = bot.level.max(1);
    let mut exp = bot.exp;
    let mut sp = bot.sp;
    let mut adena = bot.adena;
    let mut kills = 0u64;
    let mut max_hp = bot.max_hp;
    let mut max_mp = bot.max_mp;
    let mut progress = bot.kill_progress;

    if dt > 0 && bot.mob_max_hp > 0.0 && bot.mob_level > 0.0 {
        let dps = base_dps(level, &bot.role);
        let kill_ms = (bot.mob_max_hp / dps * 1000.0).max(1_200.0);
        let total = progress + dt as f64 / kill_ms;
        let whole = total.floor().clamp(0.0, 100_000.0) as u64;
        progress = total - whole as f64;
        let rest = rest_limits(false, false);
        for _ in 0..whole {
            // MobExperience.rewards already applies the C4 level-gap factor
            // once; Deep Blue scales drop/spoil chance, not EXP.
            let (gain_exp, gain_sp) = mob_experience_rewards(
                bot.mob_exp,
                bot.mob_sp,
                f64::from(level),
                bot.mob_level,
            );
            let gain_exp = gain_exp * exp_mult;
            let gain_sp = gain_sp * sp_mult;
            let requested_exp = gain_exp.max(0.0).round() as u64;
            let (resolved_level, resolved_exp) =
                resolve_bot_exp_award(world, level, exp, requested_exp, max_level);
            level = resolved_level;
            exp = resolved_exp;
            sp = sp.saturating_add(gain_sp.round() as i64);
            if bot.mob_exp > 0.0 {
                let base_adena = (bot.mob_level * 10.0 + rng.next_f64() * bot.mob_level * 4.0)
                    * adena_mult;
                adena = adena.saturating_add(base_adena.round() as i64);
            }
            kills += 1;
            let _ = rest;
        }
    }
    // Deterministic C4 promotion at Lv20/40/76 (seed = character id, like the
    // JS BotClassProgression.reconcile path). A large virtual dt can cross
    // several thresholds in one resolve; resolve_profession_class walks them all.
    let class_id = resolve_profession_class(bot.class_id, level, bot.id);
    let class_changed = class_id != bot.class_id;
    if level != bot.level || class_changed {
        let (hp, mp, _) = world.vitals_for(class_id, level as u32);
        max_hp = hp;
        max_mp = mp;
    }
    let hp = if level != bot.level || class_changed {
        max_hp
    } else {
        (bot.hp + (dt as f64 / 1000.0) * 2.0).min(max_hp)
    };
    let mp = if level != bot.level || class_changed {
        max_mp
    } else {
        (bot.mp + (dt as f64 / 1000.0) * 1.0).min(max_mp)
    };
    let next_resolve_ms = now_ms + RESOLVE_MS;
    BotDelta {
        exp,
        sp,
        adena,
        kills,
        level,
        class_id,
        max_hp,
        max_mp,
        hp,
        mp,
        progress,
        last_resolved_ms: now_ms,
        next_resolve_ms,
    }
}

/// Plans a cold/hot bot trip to `dest_town` through `l2_bot_travel_core::cold_trip_safety::trip_town_plan`.
/// Karma-carrying bots (`closes_towns(bot.karma) == true`) are refused any town other than
/// Floran Village and must walk when falling back to Floran.
pub(super) fn plan_bot_town_trip(
    bot: &BotState,
    dest_town: &str,
    dest_coords: (i32, i32, i32),
    start_coords: (i32, i32, i32),
    has_route: bool,
    route_hops: f64,
    has_scroll: bool,
) -> Option<TownPlanOut> {
    let closes = l2_world_data::restart::closes_towns(bot.karma);
    let dest_key = dest_town.trim().to_ascii_lowercase();
    let dest_is_karma_town = dest_key == "floran_village" || dest_key == "floran village";
    let same_town_key = bot.current_region.eq_ignore_ascii_case(&dest_key)
        || bot.town.eq_ignore_ascii_case(dest_town.trim());
    trip_town_plan(
        f64::from(bot.loc_x),
        f64::from(bot.loc_y),
        f64::from(dest_coords.0),
        f64::from(dest_coords.1),
        !bot.current_region.is_empty(),
        f64::from(start_coords.0),
        f64::from(start_coords.1),
        !dest_key.is_empty(),
        same_town_key,
        dest_is_karma_town,
        f64::from(dest_coords.0),
        f64::from(dest_coords.1),
        has_route,
        route_hops,
        closes,
        has_scroll,
        20_000.0,
    )
}

/// `trip_position_at` returns a rounded location; keep the f64 fields accessible.
#[allow(dead_code)]
fn _trip_position_fields(pos: l2_bot_travel_core::cold_trip_safety::TripPositionOut) -> (f64, f64, f64) {
    (pos.loc_x, pos.loc_y, pos.loc_z)
}

/// Uses `class_is_mage` for future cast-speed modelling.
#[allow(dead_code)]
fn _is_mage(class_id: u32) -> bool {
    class_is_mage(class_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{
        BotPopulationConfig, ClanSimulationConfig, ClanWarsConfig, GeneralConfig,
        SevenSignsConfig, SiegesConfig,
    };
    use crate::data_loader::LoadedWorldData;
    use std::path::PathBuf;

    fn temp_dir(tag: &str) -> (PathBuf, Arc<Mutex<WorldStore>>, Arc<LoadedWorldData>) {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "l2-living-test-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let world = Arc::new(LoadedWorldData::minimal_builtin());
        let (mut store, _) = WorldStore::open(&dir.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world));
        (dir, Arc::new(Mutex::new(store)), world)
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn living_world_seeds_promotes_hot_bots_forms_clans_and_persists() {
        let (dir, store, world) = temp_dir("smoke");
        let mut config = SimulationConfig::default();
        config.general = GeneralConfig::default();
        config.seven_signs = SevenSignsConfig {
            enabled: false,
            ..SevenSignsConfig::default()
        };
        config.bot_population = BotPopulationConfig {
            enabled: true,
            starter_bots_per_race: 1,
            max_playing_population: 10,
            max_bots: 10,
            generated_cold_batch_size: 2,
            generated_cold_seed_delay_ms: 1_000,
            ..BotPopulationConfig::default()
        };
        config.clan_simulation = ClanSimulationConfig {
            enabled: true,
            founder_min_level: 1,
            founder_quorum: 2,
            max_bot_clans: 3,
            resolve_interval_ms: 1_000,
            ..ClanSimulationConfig::default()
        };
        config.sieges = SiegesConfig {
            enabled: true,
            ..SiegesConfig::default()
        };
        config.clan_wars = ClanWarsConfig { enabled: true };

        let mut living = LivingWorld::default();
        let now = 1_000_000i64;
        living.initialize(&world, &config, &store, now);
        assert!(living.initialized);
        living.tick(&world, &config, &store, now + 100, &[]);
        assert_eq!(living.bots.len(), 5, "one starter bot per race");

        // A player beside the first bot promotes it to a hot actor.
        let (px, py) = {
            let bot = &living.bots[0];
            (f64::from(bot.loc_x), f64::from(bot.loc_y))
        };
        living.tick(&world, &config, &store, now + 7_000, &[(1, px, py)]);
        assert!(living.bots.iter().any(|b| b.phase == "hot"));

        // Waves add bots and the periodic flush writes bot_life_state rows in
        // the background worker.
        living.tick(&world, &config, &store, now + 30_000, &[]);
        assert!(living.bots.len() >= 5, "generated wave spawned bots");
        assert!(!living.clans.is_empty(), "clan review founded a bot clan");
        let mut rows = Vec::new();
        for _ in 0..100 {
            rows = store.lock().unwrap().load_bot_life_states();
            if rows.len() == living.bots.len() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(rows.len(), living.bots.len());
        assert!(!living.market.is_empty(), "merchant bots list AFK stores");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Reviving a bot resets its cold-resolution window so dead time is not
    // resolved in one catch-up burst.
    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn revive_resets_bot_resolve_window() {
        let (dir, store, world) = temp_dir("revive-window");
        let mut config = SimulationConfig::default();
        config.bot_population = BotPopulationConfig {
            enabled: true,
            starter_bots_per_race: 1,
            max_playing_population: 10,
            max_bots: 10,
            generated_cold_batch_size: 2,
            generated_cold_seed_delay_ms: 600_000,
            ..BotPopulationConfig::default()
        };
        config.seven_signs = SevenSignsConfig {
            enabled: false,
            ..SevenSignsConfig::default()
        };
        config.clan_simulation = ClanSimulationConfig {
            enabled: false,
            ..ClanSimulationConfig::default()
        };
        config.sieges = SiegesConfig {
            enabled: false,
            ..SiegesConfig::default()
        };

        let mut living = LivingWorld::default();
        let now = 2_000_000i64;
        living.initialize(&world, &config, &store, now);
        living.tick(&world, &config, &store, now + 100, &[]);
        assert!(!living.bots.is_empty(), "starter bots spawned");
        let revive_at = now + 10_000;
        {
            let bot = &mut living.bots[0];
            bot.dead = true;
            bot.hp = 0.0;
            bot.respawn_at_ms = revive_at - 1_000;
            bot.last_resolved_ms = now - 60_000;
            bot.next_resolve_ms = now - 60_000;
        }
        living.tick(&world, &config, &store, revive_at, &[]);
        let bot = &living.bots[0];
        assert!(!bot.dead, "bot should revive at respawn time");
        assert_eq!(bot.last_resolved_ms, revive_at);
        assert_eq!(bot.next_resolve_ms, revive_at + RESOLVE_MS);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn profession_plan_matches_js_class_progression() {
        // Expected values generated from the reference JS ClassProgression maps +
        // BotClassProgression.plan (ref 559c85a0b and pre-cutover b7df731ac are identical).
        let cases: &[(u32, i32, i64, u32)] = &[
            (0, 1, 2_000_000, 0),
            (0, 19, 2_000_000, 0),
            (0, 20, 2_000_000, 7),
            (0, 40, 2_000_000, 9),
            (0, 76, 2_000_000, 92),
            (10, 20, 2_000_005, 11),
            (10, 40, 2_000_005, 14),
            (10, 76, 2_000_005, 96),
            (18, 20, 2_000_001, 22),
            (25, 20, 2_000_006, 26),
            (31, 20, 2_000_002, 35),
            (38, 20, 2_000_007, 42),
            (44, 20, 2_000_003, 47),
            (49, 20, 2_000_008, 50),
            (53, 20, 2_000_004, 56),
            (1, 39, 2_000_000, 1),
            (1, 40, 2_000_000, 3),
            (2, 75, 2_000_000, 2),
            (2, 76, 2_000_000, 88),
            (88, 80, 2_000_000, 88),
        ];
        for &(class_id, level, seed, expected) in cases {
            assert_eq!(
                resolve_profession_class(class_id, level, seed),
                expected,
                "class={class_id} level={level} seed={seed}"
            );
            // Deterministic: a repeated call picks the same branch.
            assert_eq!(resolve_profession_class(class_id, level, seed), expected);
        }

        // Every C4 branch resolves to the right tier at Lv20/40/76.
        let base_ids: Vec<u32> = FIRST_PROFESSION_OPTIONS.iter().map(|(id, _)| *id).collect();
        let first_ids: HashSet<u32> = FIRST_PROFESSION_OPTIONS
            .iter()
            .flat_map(|(_, options)| options.iter().copied())
            .collect();
        let second_ids: HashSet<u32> = l2_quest_core::third_profession::ROUTES
            .iter()
            .map(|route| route.parent_class_id as u32)
            .collect();
        let third_ids: HashSet<u32> = l2_quest_core::third_profession::ROUTES
            .iter()
            .map(|route| route.class_id as u32)
            .collect();
        assert_eq!(base_ids.len(), 9);
        assert_eq!(first_ids.len(), 18);
        assert_eq!(second_ids.len(), 31);
        assert_eq!(third_ids.len(), 31);
        for base in base_ids {
            let at_20 = resolve_profession_class(base, 20, 2_000_000);
            assert!(first_ids.contains(&at_20) && at_20 != base);
            let at_40 = resolve_profession_class(base, 40, 2_000_000);
            assert!(second_ids.contains(&at_40), "base {base} at 40 -> {at_40}");
            let at_76 = resolve_profession_class(base, 76, 2_000_000);
            assert!(third_ids.contains(&at_76), "base {base} at 76 -> {at_76}");
        }
        for first in &first_ids {
            assert!(second_ids.contains(&resolve_profession_class(*first, 40, 7)));
            assert!(third_ids.contains(&resolve_profession_class(*first, 76, 7)));
        }
        for second in &second_ids {
            assert!(third_ids.contains(&resolve_profession_class(*second, 76, 7)));
        }
    }

    #[test]
    fn profession_roles_match_js_bot_roles() {
        // Expected roles from reference JS BotRoles.inferRole({ classId, characterId })
        // (no level argument; characterId drives split-kit future classes).
        let cases: &[(u32, i64, &str)] = &[
            // Split-kit first classes: the seed picks the future second-class kit.
            (7, 2_000_000, "archer"),
            (7, 2_000_003, "archer"),
            (22, 2_000_001, "dagger"),
            (22, 2_000_011, "archer"),
            (35, 2_000_002, "archer"),
            (35, 2_000_006, "dagger"),
            (11, 2_000_005, "mage"),
            // Dwarves: JS omits level, so Artisan/Warsmith/Maestro stay crafters
            // and Spoilers stay spoilers at every level.
            (56, 2_000_000, "crafter"),
            (56, 2_000_005, "crafter"),
            (57, 2_000_000, "crafter"),
            (118, 2_000_005, "crafter"),
            (53, 2_000_000, "spoiler"),
            (54, 2_000_000, "spoiler"),
            // Non-split and third classes.
            (0, 2_000_000, "dps"),
            (10, 2_000_000, "mage"),
            (8, 2_000_000, "dagger"),
            (9, 2_000_000, "archer"),
            (28, 2_000_006, "mage"),
            (92, 2_000_000, "archer"),
            (94, 2_000_002, "mage"),
        ];
        for &(class_id, character_id, expected) in cases {
            let actual = infer_role(&ActorRoleInput {
                class_id: Some(i64::from(class_id)),
                level: None,
                bot_character_id: Some(character_id),
            });
            assert_eq!(
                actual, expected,
                "class={class_id} character={character_id}"
            );
        }
    }

    #[allow(clippy::field_reassign_with_default)]
    fn profession_config() -> SimulationConfig {
        let mut config = SimulationConfig::default();
        config.general = GeneralConfig::default();
        config.seven_signs = SevenSignsConfig {
            enabled: false,
            ..SevenSignsConfig::default()
        };
        config.bot_population = BotPopulationConfig {
            enabled: true,
            starter_bots_per_race: 1,
            max_playing_population: 32,
            max_bots: 32,
            generated_cold_batch_size: 2,
            generated_cold_seed_delay_ms: 600_000,
            ..BotPopulationConfig::default()
        };
        config.clan_simulation = ClanSimulationConfig {
            enabled: false,
            ..ClanSimulationConfig::default()
        };
        config.sieges = SiegesConfig {
            enabled: false,
            ..SiegesConfig::default()
        };
        config.clan_wars = ClanWarsConfig { enabled: false };
        config
    }

    fn seed_bot_life(
        store: &Arc<Mutex<WorldStore>>,
        seq: u64,
        class_id: i32,
        level: i32,
        exp: i64,
        loc_x: i32,
    ) -> i64 {
        let account = format!("bot_pop_{seq}");
        let name = format!("ProfBot{seq}");
        let id = store
            .lock()
            .unwrap()
            .create_bot_character(
                &account,
                &name,
                0,
                0,
                class_id,
                level,
                (loc_x, 251_000, -3_100),
                80.0,
                80.0,
                30.0,
                30.0,
            )
            .unwrap();
        let row = BotLifeRow {
            character_id: id,
            account_name: account,
            character_name: name,
            level,
            class_id,
            pvp: 0,
            exp,
            sp: 0,
            adena: 0,
            home_region: Some("human".to_string()),
            current_region: Some("Talking Island".to_string()),
            spot_id: Some("native_spot_test".to_string()),
            activity: "hunting".to_string(),
            phase: "cold".to_string(),
            loc_x,
            loc_y: 251_000,
            loc_z: -3_100,
            hp: 80.0,
            max_hp: 80.0,
            mp: 30.0,
            max_mp: 30.0,
            party_id: None,
            stats_json: "{}".to_string(),
            activity_started_at: None,
            next_resolve_at: None,
            last_resolved_at: None,
            updated_at: 1,
        };
        store
            .lock()
            .unwrap()
            .upsert_bot_life_states(std::slice::from_ref(&row))
            .unwrap();
        id
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn profession_promotion_reconciles_restores_and_persists_across_restart() {
        let (dir, store, world) = temp_dir("profession");
        let db_path = dir.join("world.sqlite");
        let config = profession_config();
        let now = 5_000_000i64;

        // Fresh-DB character ids start at 2_000_000 (sqlite.sql seeds the characters
        // sequence at 1_999_999), so the profession branch seeds are deterministic.
        // Expected classes/roles are golden values from reference JS ClassProgression +
        // BotClassProgression + BotRoles.inferRole({classId, characterId}) (no level):
        //   base 0 @ Lv20, seed 2_000_000 -> 7 archer; seed 2_000_004 -> 4/6/91 tank
        //   base 0 @ Lv40, seed 2_000_001 -> 5 tank
        //   base 10 @ Lv76, seed 2_000_002 -> 94 mage
        //   Artisan 56 @ Lv29, seed 2_000_005 -> 56 crafter (not spoiler)
        let id_20 = seed_bot_life(&store, 0, 0, 20, 0, -80_000);
        let id_40 = seed_bot_life(&store, 1, 0, 40, 0, -80_010);
        let id_76 = seed_bot_life(&store, 2, 10, 76, 0, -80_020);
        let id_19 = seed_bot_life(&store, 3, 0, 19, 0, -80_030);
        let id_tick = seed_bot_life(&store, 4, 0, 19, 0, -80_040);
        let id_artisan = seed_bot_life(&store, 5, 56, 29, 0, -80_050);
        assert_eq!(
            (id_20, id_40, id_76, id_19, id_tick, id_artisan),
            (2_000_000, 2_000_001, 2_000_002, 2_000_003, 2_000_004, 2_000_005),
            "fresh DB bot ids seed golden profession branches"
        );

        let mut living = LivingWorld::default();
        living.tick(&world, &config, &store, now, &[]);
        assert_eq!(living.bots.len(), 6, "all persisted bots restored");
        let bot_of = |living: &LivingWorld, id: i64| -> BotState {
            living.bots[*living.by_id.get(&id).unwrap()].clone()
        };

        // (id, expected class, level, JS-expected role)
        for (id, expected_class, level, expected_role) in [
            (id_20, 7u32, 20, "archer"),
            (id_40, 5u32, 40, "tank"),
            (id_76, 94u32, 76, "mage"),
        ] {
            let bot = bot_of(&living, id);
            assert_eq!(bot.class_id, expected_class, "restored bot {id}");
            assert_eq!(bot.role, expected_role, "restored bot {id} role");
            let (max_hp, max_mp, _) = world.vitals_for(expected_class, level as u32);
            assert_eq!(bot.max_hp, max_hp);
            assert_eq!(bot.max_mp, max_mp);
            assert_eq!(bot.hp, max_hp);
            assert_eq!(bot.mp, max_mp);
            assert_eq!(
                store.lock().unwrap().character_by_id(id).unwrap().class_id,
                expected_class as i32,
                "restored promotion persisted immediately"
            );
        }
        // Artisan 56 is below its Lv40 second profession; JS inferRole without a
        // level keeps it a crafter (passing level=29 made native report spoiler).
        let artisan = bot_of(&living, id_artisan);
        assert_eq!(artisan.class_id, 56);
        assert_eq!(artisan.role, "crafter");
        assert_eq!(
            store.lock().unwrap().character_by_id(id_artisan).unwrap().class_id,
            56
        );
        assert_eq!(bot_of(&living, id_19).class_id, 0, "Lv19 must stay base");
        assert_eq!(bot_of(&living, id_19).role, "dps");
        assert_eq!(bot_of(&living, id_tick).class_id, 0);
        assert_eq!(bot_of(&living, id_tick).role, "dps");
        assert_eq!(
            store.lock().unwrap().character_by_id(id_19).unwrap().class_id,
            0
        );

        // Force the second Lv19 bot across Lv20 in one tick resolve.
        {
            let idx = *living.by_id.get(&id_tick).unwrap();
            let bot = &mut living.bots[idx];
            bot.mob_level = 19.0;
            bot.mob_exp = 1_000_000.0;
            bot.mob_sp = 500.0;
            bot.mob_max_hp = 1.0;
            bot.next_resolve_ms = now + 5_000;
            bot.last_resolved_ms = now;
        }
        living.tick(&world, &config, &store, now + 5_000, &[]);
        let levelled = bot_of(&living, id_tick);
        assert!(
            levelled.level >= 20,
            "tick resolve must cross Lv20, got {}",
            levelled.level
        );
        // JS golden for base 0 / seed 2_000_004: 4 at Lv20-39, 6 at Lv40-75, 91 at
        // Lv76+; all three are tank roles.
        let expected_tick_class = if levelled.level >= 76 {
            91u32
        } else if levelled.level >= 40 {
            6
        } else if levelled.level >= 20 {
            4
        } else {
            0
        };
        assert_eq!(levelled.class_id, expected_tick_class);
        assert_ne!(levelled.class_id, 0, "Lv20+ bot must promote");
        let expected_tick_role = "tank";
        assert_eq!(levelled.role, expected_tick_role);

        // The regular batched persistence flush (now + 15s) commits the new
        // classId to characters.classId via the async bot-persist worker.
        let mut persisted_class = 0;
        for _ in 0..100 {
            living.tick(&world, &config, &store, now + 16_000, &[]);
            let current = bot_of(&living, id_tick);
            persisted_class = store
                .lock()
                .unwrap()
                .character_by_id(id_tick)
                .unwrap()
                .class_id;
            if persisted_class == current.class_id as i32 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let final_class = bot_of(&living, id_tick).class_id;
        assert_ne!(final_class, 0);
        assert_eq!(
            persisted_class, final_class as i32,
            "tick promotion persisted to characters.classId"
        );

        // Restart: reopen the DB and restore. Promoted classes must survive,
        // including the bot promoted during a tick.
        drop(living);
        std::thread::sleep(std::time::Duration::from_millis(50));
        let (mut store2, _) = WorldStore::open(&db_path).unwrap();
        store2.set_world_data(Arc::clone(&world));
        let store2 = Arc::new(Mutex::new(store2));
        drop(store);
        let mut living2 = LivingWorld::default();
        living2.tick(&world, &config, &store2, now + 40_000, &[]);
        let restored = |id: i64| -> BotState {
            living2.bots[*living2.by_id.get(&id).unwrap()].clone()
        };
        assert_eq!(restored(id_20).class_id, 7);
        assert_eq!(restored(id_20).role, "archer");
        assert_eq!(restored(id_40).class_id, 5);
        assert_eq!(restored(id_40).role, "tank");
        assert_eq!(restored(id_76).class_id, 94);
        assert_eq!(restored(id_76).role, "mage");
        assert_eq!(restored(id_artisan).class_id, 56);
        assert_eq!(restored(id_artisan).role, "crafter");
        assert_eq!(restored(id_19).class_id, 0);
        assert_eq!(restored(id_tick).class_id, final_class);
        assert_eq!(restored(id_tick).role, expected_tick_role);
        assert_eq!(
            store2.lock().unwrap().character_by_id(id_tick).unwrap().class_id,
            final_class as i32
        );
        let life = store2.lock().unwrap().load_bot_life_states();
        let tick_row = life.iter().find(|row| row.character_id == id_tick).unwrap();
        assert_eq!(tick_row.class_id, final_class as i32);

        drop(living2);
        drop(store2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn cold_progress_bot(level: i32, mob_level: f64, mob_exp: f64, mob_sp: f64) -> BotState {
        BotState {
            id: 2_000_000,
            account: "bot_pop_test".to_string(),
            name: "ExpBot".to_string(),
            class_id: 0,
            race: 0,
            sex: 0,
            level,
            exp: 0,
            sp: 0,
            adena: 0,
            hp: 80.0,
            max_hp: 80.0,
            mp: 30.0,
            max_mp: 30.0,
            home_region: "human".to_string(),
            current_region: "Talking Island".to_string(),
            spot_id: "native_spot_test".to_string(),
            spot_x: 0,
            spot_y: 0,
            spot_z: 0,
            mob_id: 100,
            mob_name: "TestMob".to_string(),
            mob_level,
            mob_exp,
            mob_sp,
            mob_max_hp: 1.0,
            activity: "hunting".to_string(),
            phase: "cold".to_string(),
            role: "dps".to_string(),
            loc_x: 0,
            loc_y: 0,
            loc_z: 0,
            target_x: 0,
            target_y: 0,
            target_z: 0,
            kill_progress: 0.0,
            next_resolve_ms: 1_200,
            last_resolved_ms: 0,
            activity_started_ms: 0,
            clan_id: 0,
            karma: 0,
            pvp: 0,
            party_id: None,
            dead: false,
            respawn_at_ms: 0,
            kills: 0,
            deaths: 0,
            town: "Talking Island".to_string(),
            merchant_title: None,
            market_stock: None,
            market_revision: 1,
            move_started_ms: 0,
            move_ends_ms: 0,
            move_from: (0, 0, 0),
            move_progress_sample_ms: 0,
            move_progress_loc: (0, 0, 0),
            move_stalled_samples: 0,
            observing_raid: None,
            route: Vec::new(),
            next_ambient_move_ms: 0,
            needs_geo_snap: false,
            geo_snap_epoch: 0,
            extra_stats: serde_json::Map::new(),
            afk_shop: None,
            afk_shop_backoff_until_ms: 0,
        }
    }

    // Kill EXP applies the C4 level-gap factor once, and Deep Blue (mob 9+
    // levels below) scales drop/spoil chance only, never EXP.
    #[test]
    fn cold_bot_exp_penalizes_level_gap_once_and_never_applies_deep_blue_to_exp() {
        let world = LoadedWorldData::minimal_builtin();
        // dt = 1200 ms and mob_max_hp = 1.0 resolves exactly one kill (kill_ms
        // clamps to 1200 ms), so the expected EXP is a single kill reward.
        let now = 1_200i64;
        let expected = |killer: i32, mob: f64| {
            let (exp, sp) =
                mob_experience_rewards(100.0, 20.0, f64::from(killer), mob);
            (exp.round() as i64, sp.round() as i64)
        };

        // Positive control: a gap of 3 has no gap factor in either formula.
        let close = cold_progress_bot(15, 12.0, 100.0, 20.0);
        let close_delta = simulate_cold_bot(&close, &world, now, 1.0, 1.0, 1.0, 78);
        assert_eq!(close_delta.kills, 1, "fixture must resolve exactly one kill");
        assert_eq!(close_delta.level, 15, "a level-15/exp-0 fixture must not demote");
        assert_eq!((close_delta.exp, close_delta.sp), (100, 20), "gap 3 literals");
        assert_eq!(
            (close_delta.exp, close_delta.sp),
            expected(15, 12.0),
            "gap 3 exp/sp must equal MobExperience.rewards once"
        );

        // Gap 7: MobExperience.rewards already applies (5/6)^(gap-5); the same
        // factor must not be applied a second time.
        let far = cold_progress_bot(15, 8.0, 100.0, 20.0);
        let far_delta = simulate_cold_bot(&far, &world, now, 1.0, 1.0, 1.0, 78);
        assert_eq!(far_delta.kills, 1, "fixture must resolve exactly one kill");
        assert_eq!(far_delta.level, 15, "gap 7 must not demote the level-15 bot");
        // Literal golden values for one 100 EXP / 20 SP kill at gap 7:
        // exp 100*(5/6)^2 -> 69, sp 20*(5/6)^2 -> 14.
        assert_eq!((far_delta.exp, far_delta.sp), (69, 14), "gap 7 literals");
        assert_eq!(
            (far_delta.exp, far_delta.sp),
            expected(15, 8.0),
            "gap 7 exp/sp must apply the level-gap factor exactly once"
        );

        // Gap 10 (Deep Blue): the Deep Blue rule scales drop/spoil chance, not EXP.
        let deep = cold_progress_bot(20, 10.0, 100.0, 20.0);
        let deep_delta = simulate_cold_bot(&deep, &world, now, 1.0, 1.0, 1.0, 78);
        assert_eq!(deep_delta.kills, 1, "fixture must resolve exactly one kill");
        assert_eq!(deep_delta.level, 20, "gap 10 must keep the level-20 bot");
        // Literal golden values at gap 10: exp 100*(5/6)^5 -> 40, sp 20*(5/6)^5 -> 8.
        assert_eq!((deep_delta.exp, deep_delta.sp), (40, 8), "gap 10 literals");
        assert_eq!(
            (deep_delta.exp, deep_delta.sp),
            expected(20, 10.0),
            "Deep Blue must not apply a drop-chance penalty to EXP/SP"
        );
    }

    // A merchant's advertised title must describe the item its store sells.
    #[test]
    fn merchant_store_title_matches_listed_item() {
        let (dir, store, world) = temp_dir("merchant-title");
        // Dwarf Fighter with seq % 3 == 0 is a merchant; the title and listing must agree
        // for every character id, not only when seq and id indices coincide.
        for (seq, level) in [(0u64, 5i32), (3u64, 5i32)] {
            let bot = make_bot(&world, &[], &store, seq, "dwarf", 0, Some(level), 1_000, 78)
                .expect("create dwarf merchant");
            let title = bot.merchant_title.clone().expect("dwarf merchant title");
            let listing = market_listing_for_bot(&world, &bot).expect("merchant listing");
            assert_eq!(
                listing.name, title,
                "bot store title must match the item sold (seq {seq}, id {})",
                bot.id
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Restoring a persisted merchant keeps its advertised title consistent with
    // the listing instead of collapsing every store to "WTS".
    #[test]
    fn restored_merchant_title_matches_listed_item() {
        let (dir, store, world) = temp_dir("merchant-title-restore");
        let now = 5_000_000i64;
        let bot = make_bot(&world, &[], &store, 0, "dwarf", 0, Some(5), now, 78)
            .expect("create dwarf merchant");
        let title = bot.merchant_title.clone().expect("merchant title");
        store
            .lock()
            .unwrap()
            .upsert_bot_life_states(&[bot_life_row(&bot, now)])
            .expect("persist bot life row");

        let mut living = LivingWorld::default();
        living.tick(&world, &profession_config(), &store, now + 1_000, &[]);
        let restored = living
            .bots
            .iter()
            .find(|b| b.id == bot.id)
            .expect("merchant restored");
        assert_eq!(restored.merchant_title.as_deref(), Some(title.as_str()));
        let listing = market_listing_for_bot(&world, restored).expect("restored merchant listing");
        assert_eq!(listing.name, title);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[allow(clippy::field_reassign_with_default)]
    fn single_bot_living(
        tag: &str,
        region: &str,
        level: i32,
        activity: &str,
        now: i64,
    ) -> (
        PathBuf,
        Arc<Mutex<WorldStore>>,
        Arc<LoadedWorldData>,
        SimulationConfig,
        LivingWorld,
    ) {
        let (dir, store, world) = temp_dir(tag);
        let config = profession_config();
        let mut living = LivingWorld::default();
        living.initialized = true;
        living.spots = build_spots(&world);
        living.next_wave_ms = now + 1_000_000;
        living.next_party_ms = now + 1_000_000;
        living.next_clan_review_ms = now + 1_000_000;
        living.next_raid_review_ms = now + 1_000_000;
        living.next_siege_tick_ms = now + 1_000_000;
        living.next_market_ms = now + 1_000_000;
        living.next_persist_ms = now + 1_000_000;
        let mut bot = make_bot(&world, &[], &store, 0, region, 0, Some(level), now, 78)
            .expect("create single bot");
        bot.activity = activity.to_string();
        bot.merchant_title = if activity == "merchant" {
            Some("WTS".to_string())
        } else {
            None
        };
        // Placeholder mob fields that a restored merchant keeps because restore
        // skips apply_spot for merchants.
        bot.mob_level = 1.0;
        bot.mob_exp = 0.0;
        bot.mob_sp = 0.0;
        bot.mob_max_hp = 1.0;
        bot.kill_progress = 0.0;
        bot.last_resolved_ms = now - 5_000;
        bot.next_resolve_ms = now;
        bot.kills = 0;
        bot.deaths = 0;
        bot.exp = 0;
        bot.adena = 0;
        let id = bot.id;
        living.by_id.insert(id, 0);
        living.bots.push(bot);
        (dir, store, world, config, living)
    }

    // AFK merchants stand in town with a private store; they must not cold-hunt
    // (restored merchants carry placeholder mob stats and would otherwise report
    // phantom 0-EXP kills and Adena every resolve).
    #[test]
    fn afk_merchant_does_not_cold_hunt_or_gain_phantom_kills() {
        let now = 5_000_000i64;
        let (dir, store, world, config, mut living) =
            single_bot_living("merchant-cold", "dwarf", 10, "merchant", now);
        living.tick(&world, &config, &store, now + 5_000, &[]);
        assert_eq!(
            living.bots[0].kills, 0,
            "AFK merchant must not resolve cold kills"
        );
        assert_eq!(
            living.bots[0].adena, 0,
            "AFK merchant must not gain phantom kill Adena"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Positive control: the same placeholder mob stats resolve kills for a hunter.
    #[test]
    fn hunter_with_placeholder_mob_stats_resolves_kills_positive_control() {
        let now = 5_000_000i64;
        let (dir, store, world, config, mut living) =
            single_bot_living("hunter-cold-pc", "human", 5, "hunting", now);
        living.tick(&world, &config, &store, now + 5_000, &[]);
        assert!(
            living.bots[0].kills > 0,
            "hunting bot resolves its cold kills"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cold_spots_apply_strong_type_max_hp_mul() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let spots = build_spots(&world);
        let spot_for = |npc_id: u32| spots.iter().find(|spot| spot.npc_id == npc_id);
        // Pre-cutover JS cold bots read the Strong Type-adjusted NPC max HP and
        // reward scale (ColdCombatProfile.adjustedNpcStat + NpcColdRecord
        // max_hp_mul); `BotSpot.npc_exp` now applies the C4 level^2 factor
        // (`calc_acquired_exp`) scaled by Strong Type.
        // Zero-EXP quest/event NPCs such as 5165 and 5199 are excluded from cold hunting spots (TON14/L2Solo#303).
        assert!(spot_for(5165).is_none(), "zero-EXP NPC 5165 must be excluded from spots");
        assert!(spot_for(5199).is_none(), "zero-EXP NPC 5199 must be excluded from spots");
        for (npc_id, expected_max_hp) in [
            (794_u32, 3186.0_f64),
            (798, 3740.0),
        ] {
            let spot = spot_for(npc_id).unwrap_or_else(|| panic!("cold spot {npc_id}"));
            let tmpl = world.npc_templates.get(&npc_id).expect("npc template");
            assert!(tmpl.strong_type_max_hp_mul != 1.0);
            assert_eq!(spot.npc_max_hp, expected_max_hp, "cold spot {npc_id} max HP");
            assert_eq!(
                spot.npc_exp,
                calc_acquired_exp(tmpl.level, tmpl.exp) * tmpl.strong_type_max_hp_mul,
                "cold spot {npc_id} reward EXP"
            );
            assert_eq!(
                spot.npc_sp,
                tmpl.sp as f64 * tmpl.strong_type_max_hp_mul,
                "cold spot {npc_id} base SP"
            );
        }
        // Positive 1.0x control: a real hunting mob without Strong Type scaling keeps 1.0x stats.
        let control = spots
            .iter()
            .find(|s| {
                world
                    .npc_templates
                    .get(&s.npc_id)
                    .is_some_and(|t| t.strong_type_max_hp_mul == 1.0 && t.exp > 0.0)
            })
            .expect("must have 1.0x positive-EXP control spot");
        let ctmpl = world.npc_templates.get(&control.npc_id).unwrap();
        assert_eq!(control.npc_max_hp, ctmpl.effective_max_hp());
        assert_eq!(control.npc_exp, calc_acquired_exp(ctmpl.level, ctmpl.exp));
        assert_eq!(control.npc_sp, ctmpl.sp as f64);
    }

    // New merchants created by make_bot and merchants restored through
    // bot_life_state must not resolve cold kills or Adena on due resolves.
    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn new_and_restored_merchants_do_not_cold_hunt() {
        let (dir, store, world) = temp_dir("merchant-cold-natural");
        let config = profession_config();
        let now = 5_000_000i64;
        let mut living = LivingWorld::default();
        living.initialized = true;
        living.spots = build_spots(&world);
        living.next_wave_ms = now + 1_000_000;
        living.next_party_ms = now + 1_000_000;
        living.next_clan_review_ms = now + 1_000_000;
        living.next_raid_review_ms = now + 1_000_000;
        living.next_siege_tick_ms = now + 1_000_000;
        living.next_market_ms = now + 1_000_000;
        living.next_persist_ms = now + 1_000_000;

        // New merchant: make_bot leaves the hunting-spot mob stats on the bot.
        let mut bot = make_bot(&world, &[], &store, 0, "dwarf", 0, Some(10), now, 78)
            .expect("create new merchant");
        assert_eq!(bot.activity, "merchant");
        assert!(bot.mob_max_hp > 0.0 && bot.mob_level > 0.0);
        bot.last_resolved_ms = now - 60_000;
        bot.next_resolve_ms = now;
        bot.kills = 0;
        bot.adena = 0;
        let id = bot.id;
        living.by_id.insert(id, 0);
        living.bots.push(bot);
        living.tick(&world, &config, &store, now + 5_000, &[]);
        let new_merchant = &living.bots[0];
        assert_eq!(
            new_merchant.kills, 0,
            "new merchant must not cold-hunt its stale spot"
        );
        assert_eq!(
            new_merchant.adena, 0,
            "new merchant must not gain cold kill Adena"
        );

        // Restore the merchant from bot_life_state and hit due resolves.
        store
            .lock()
            .unwrap()
            .upsert_bot_life_states(&[bot_life_row(new_merchant, now + 5_000)])
            .expect("persist merchant life row");
        let mut restored = LivingWorld::default();
        restored.tick(&world, &config, &store, now + 10_000, &[]);
        restored.tick(&world, &config, &store, now + 20_000, &[]);
        let restored_merchant = restored
            .bots
            .iter()
            .find(|b| b.id == id)
            .expect("merchant restored");
        assert_eq!(restored_merchant.activity, "merchant");
        assert_eq!(
            restored_merchant.kills, 0,
            "restored merchant must not resolve phantom cold kills"
        );
        assert_eq!(
            restored_merchant.adena, 0,
            "restored merchant must not gain phantom Adena"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bot_spawn_and_progression_respect_effective_content_cap() {
        let (_dir, store, world) = temp_dir("bot-cap");
        let config = SimulationConfig {
            general: GeneralConfig {
                max_level: 50,
                ..GeneralConfig::default()
            },
            progression: crate::config::ProgressionConfig {
                content_cap: Some(40),
            },
            bot_population: BotPopulationConfig {
                enabled: true,
                starter_bots_per_race: 1,
                max_playing_population: 8,
                max_bots: 8,
                ..BotPopulationConfig::default()
            },
            ..SimulationConfig::default()
        };
        let mut living = LivingWorld::default();
        living.initialize(&world, &config, &store, 1_000);
        living.tick(&world, &config, &store, 1_100, &[]);
        assert!(!living.bots.is_empty());
        let max_allowed_40 = world.static_world.experience().levels[40] - 1;

        // A spawn hint above the effective cap is clamped to 40.
        let high = make_bot(
            &world,
            &living.spots,
            &store,
            999_999,
            "human",
            0,
            Some(45),
            1_000,
            40,
        )
        .expect("bot");
        assert_eq!(high.level, 40, "bot spawn level clamps to contentCap");

        // A bot at the cap accumulates EXP only up to maximumAllowedExperience(40)
        // and cannot level past 40 even with a huge kill award.
        let mut bot = living.bots[0].clone();
        bot.level = 40;
        bot.exp = (max_allowed_40 - 1) as i64;
        bot.mob_level = 40.0;
        bot.mob_max_hp = 1.0;
        bot.mob_exp = 10_000_000.0;
        bot.mob_sp = 0.0;
        bot.kill_progress = 0.0;
        bot.last_resolved_ms = 0;
        let delta = simulate_cold_bot(&bot, &world, 100_000, 1.0, 1.0, 1.0, 40);
        assert!(delta.kills >= 1);
        assert_eq!(delta.level, 40, "bot must not level past contentCap");
        assert_eq!(
            delta.exp as u64, max_allowed_40,
            "bot EXP clamps to maximumAllowedExperience(40)"
        );

        // A bot just below the cap reaches 40 but stops there.
        let mut below = bot.clone();
        below.level = 39;
        below.exp = 0;
        let delta_below = simulate_cold_bot(&below, &world, 100_000, 1.0, 1.0, 1.0, 40);
        assert_eq!(delta_below.level, 40);
        assert_eq!(delta_below.exp as u64, max_allowed_40);
    }

    #[test]
    fn legacy_exp_zero_bot_keeps_level_on_small_kill() {
        // Legacy rows and test fixtures can carry exp=0 at a high level. The
        // resolver must not demote them when a small kill resolves to level 2.
        let world = LoadedWorldData::minimal_builtin();
        let bot = cold_progress_bot(15, 12.0, 100.0, 20.0);
        let delta = simulate_cold_bot(&bot, &world, 1_200, 1.0, 1.0, 1.0, 78);
        assert_eq!(delta.kills, 1);
        assert_eq!(delta.level, 15, "exp=0 legacy bot must keep its level");
        assert_eq!((delta.exp, delta.sp), (100, 20));
    }

    #[test]
    fn make_bot_uses_level_baseline_exp_and_restore_normalizes_legacy_rows() {
        let (_dir, store, world) = temp_dir("bot-legacy-exp");
        let now = 1_000i64;
        let config = SimulationConfig {
            general: GeneralConfig {
                max_level: 50,
                ..GeneralConfig::default()
            },
            progression: crate::config::ProgressionConfig {
                content_cap: Some(40),
            },
            bot_population: BotPopulationConfig {
                enabled: true,
                starter_bots_per_race: 0,
                max_playing_population: 8,
                max_bots: 8,
                ..BotPopulationConfig::default()
            },
            ..SimulationConfig::default()
        };
        let baseline_15 = world.static_world.experience().exp_for_level(15).unwrap() as i64;
        let bot = make_bot(&world, &[], &store, 77, "human", 0, Some(15), now, 40)
            .expect("create bot");
        assert_eq!(bot.level, 15);
        assert_eq!(bot.exp, baseline_15, "make_bot must seed the level baseline EXP");

        // Persist a legacy-style row (exp=0 at level 15) and restore it.
        let id = bot.id;
        let mut legacy = bot.clone();
        legacy.exp = 0;
        store
            .lock()
            .unwrap()
            .upsert_bot_life_states(&[bot_life_row(&legacy, now)])
            .unwrap();
        let mut restored = LivingWorld::default();
        restored.initialize(&world, &config, &store, now);
        let restored_bot = restored
            .bots
            .iter()
            .find(|b| b.id == id)
            .expect("legacy bot restored");
        assert_eq!(restored_bot.level, 15);
        assert_eq!(
            restored_bot.exp, baseline_15,
            "restore must normalize legacy exp=0 to the level baseline"
        );

        // The restored bot's next small kill keeps it at 15 and adds to baseline EXP.
        let mut next = restored_bot.clone();
        next.mob_level = 15.0;
        next.mob_exp = 100.0;
        next.mob_sp = 20.0;
        next.mob_max_hp = 1.0;
        next.kill_progress = 0.0;
        next.last_resolved_ms = now;
        let delta = simulate_cold_bot(&next, &world, now + 1_200, 1.0, 1.0, 1.0, 40);
        assert_eq!(delta.level, 15, "restored legacy bot must not demote");
        assert_eq!(delta.exp, baseline_15 + 100);
    }

    #[test]
    fn raid_reward_at_cap_clamps_level_and_exp() {
        let (_dir, store, world) = temp_dir("raid-cap");
        let config = SimulationConfig {
            general: GeneralConfig {
                max_level: 50,
                ..GeneralConfig::default()
            },
            progression: crate::config::ProgressionConfig {
                content_cap: Some(40),
            },
            ..SimulationConfig::default()
        };
        let max_allowed_40 = world.static_world.experience().levels[40] - 1;
        let mut bot = make_bot(&world, &[], &store, 7, "human", 0, Some(40), 1_000, 40)
            .expect("create bot");
        let id = bot.id;
        bot.level = 40;
        bot.exp = (max_allowed_40 - 1) as i64;
        bot.hp = bot.max_hp;
        bot.mp = bot.max_mp;

        let mut living = LivingWorld::default();
        living.by_id.insert(id, 0);
        living.bots.push(bot);
        living.parties.push(SimParty {
            id: "raid-party".to_string(),
            members: vec![id],
        });
        living.raid_bosses.push(RaidBossSim {
            npc_id: 1,
            name: "Cap Raid Boss".to_string(),
            level: 40,
            max_hp: 100.0,
            hp: 100.0,
            x: 0,
            y: 0,
            z: 0,
            alive: true,
            respawn_at_ms: 0,
            respawn_ms: 18_000_000,
        });
        living.raid_fights.push(RaidFight {
            boss_idx: 0,
            party_id: "raid-party".to_string(),
            finish_at_ms: 1_000,
        });
        living.review_raids(&world, &config, &store, 2_000);
        let after = &living.bots[0];
        assert_eq!(after.level, 40, "raid reward must not exceed contentCap");
        assert_eq!(
            after.exp as u64, max_allowed_40,
            "raid reward must clamp to maximumAllowedExperience(40)"
        );
        assert!(!living.raid_bosses[0].alive);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn bots_disabled_ignores_persisted_bots_and_never_seeds_clans_or_merchants() {
        let (dir, store, world) = temp_dir("no-bots");
        let legacy_id = seed_bot_life(&store, 1, 0, 10, 500, -71_000);
        let before = store.lock().unwrap().load_bot_life_states();
        assert_eq!(before.len(), 1);
        let mut config = SimulationConfig::default();
        config.general = GeneralConfig::default();
        config.seven_signs = SevenSignsConfig {
            enabled: false,
            ..SevenSignsConfig::default()
        };
        config.bot_population = BotPopulationConfig {
            enabled: false,
            ..BotPopulationConfig::default()
        };
        config.clan_simulation = ClanSimulationConfig {
            enabled: false,
            ..ClanSimulationConfig::default()
        };
        config.clan_wars = ClanWarsConfig { enabled: false };
        config.sieges = SiegesConfig {
            enabled: false,
            bot_sieges: false,
            ..SiegesConfig::default()
        };
        let mut living = LivingWorld::default();
        let now = 3_000_000i64;
        living.initialize(&world, &config, &store, now);
        living.tick(&world, &config, &store, now + 1_000, &[]);
        living.tick(&world, &config, &store, now + 600_000, &[]);
        assert!(living.bots.is_empty(), "disabled population must not restore persisted bots");
        assert!(living.clans.is_empty());
        assert!(living.parties.is_empty());
        assert!(living.market.is_empty());
        assert!(
            living.events.iter().all(|event| {
                event.get("type").and_then(serde_json::Value::as_str) != Some("population")
            }),
            "disabled population must not queue bot waves"
        );
        let after = store.lock().unwrap().load_bot_life_states();
        assert_eq!(after.len(), 1, "legacy bot rows must be preserved, not deleted or migrated");
        assert_eq!(after[0].character_id, legacy_id);
        assert_eq!(after[0].exp, 500);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn karma_bot_is_refused_regular_town_and_walks_to_floran() {
        let mut bot = cold_progress_bot(40, 40.0, 100.0, 10.0);
        bot.town = "Giran".to_string();
        bot.current_region = "giran_town".to_string();
        bot.loc_x = 83_396;
        bot.loc_y = 147_904;

        // Positive control: karma 0 bot can route to Giran.
        let clean = plan_bot_town_trip(
            &bot,
            "giran_town",
            (83_396, 147_904, -3_400),
            (83_396, 147_904, -3_400),
            true,
            1.0,
            false,
        )
        .expect("clean bot should route to giran");
        assert!(!clean.karma_walk);

        // Negative control: karma > 0 bot is refused Giran.
        bot.karma = 500;
        let refused = plan_bot_town_trip(
            &bot,
            "giran_town",
            (83_396, 147_904, -3_400),
            (83_396, 147_904, -3_400),
            true,
            1.0,
            false,
        );
        assert!(refused.is_none(), "karma bot must be refused non-Floran town");

        // Positive control: karma > 0 bot walks to Floran Village.
        let floran = l2_world_data::restart::town("floran_village").unwrap();
        let fallback = plan_bot_town_trip(
            &bot,
            floran.key,
            (floran.loc_x, floran.loc_y, floran.loc_z),
            (83_396, 147_904, -3_400),
            false,
            0.0,
            false,
        )
        .expect("karma bot must fall back to Floran");
        assert!(fallback.karma_walk);
        assert_eq!(fallback.method, "walk");

        // Tick integration: LivingWorld::tick starts walking toward Floran WITHOUT
        // falsely overwriting bot.town before arrival.
        let mut clean_bot = cold_progress_bot(40, 40.0, 100.0, 10.0);
        clean_bot.id = 2;
        clean_bot.town = "Giran".to_string();
        clean_bot.current_region = "giran_town".to_string();
        clean_bot.karma = 0;

        let (dir, store, world) = temp_dir("karma_travel");
        let mut living = LivingWorld::default();
        living.initialized = true;
        living.add_bot(bot);
        living.add_bot(clean_bot);
        let config = profession_config();
        living.tick(&world, &config, &store, 50_000, &[]);
        assert_eq!(living.bots[0].town, "Giran", "must not logically teleport before arrival");
        assert_eq!(living.bots[0].target_x, floran.loc_x);
        assert_eq!(living.bots[0].target_y, floran.loc_y);
        assert!(living.bots[0].move_ends_ms > 50_000);
        assert_eq!(living.bots[1].town, "Giran", "clean bot must not be redirected");

        // Once the karma bot arrives within TOWN_RADIUS of Floran, town updates.
        living.bots[0].loc_x = floran.loc_x;
        living.bots[0].loc_y = floran.loc_y;
        living.tick(&world, &config, &store, 51_000, &[]);
        assert_eq!(living.bots[0].town, "Floran Village");
        assert_eq!(living.bots[0].current_region, floran.key);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wave21_spots_filter_zero_exp_and_apply_level_squared_exp() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real data");
        let spots = build_spots(&world);
        assert!(!spots.is_empty(), "must build spots");
        assert!(
            spots.iter().all(|s| s.npc_exp > 0.0 && s.npc_exp.is_finite()),
            "zero-EXP event NPCs must be excluded (TON14/L2Solo#303)"
        );
        // Positive control: a mid/high-level spot carries level^2-scaled calc_acquired_exp.
        let sample = spots
            .iter()
            .find(|s| s.npc_level >= 40.0)
            .expect("must have Lv40+ hunting spot");
        let tmpl = world.npc_templates.get(&sample.npc_id).unwrap();
        let expected = calc_acquired_exp(tmpl.level, tmpl.exp) * tmpl.strong_type_max_hp_mul;
        assert!(
            (sample.npc_exp - expected).abs() < 1e-6 && sample.npc_exp > tmpl.exp * 100.0,
            "cold spot EXP must include level^2 factor (TON14/L2Solo#302): got {}, raw {}",
            sample.npc_exp,
            tmpl.exp
        );
        // Zero-EXP guard in simulate_cold_bot: no phantom Adena granted.
        let mut zero_bot = cold_progress_bot(10, 10.0, 0.0, 0.0);
        zero_bot.mob_max_hp = 1.0;
        zero_bot.adena = 100;
        let delta = simulate_cold_bot(&zero_bot, &world, 10_000, 1.0, 1.0, 1.0, 78);
        assert!(delta.kills >= 1);
        assert_eq!(delta.adena, 100, "0-EXP spot must not mint phantom Adena");
        // Paired positive control on the same fixture: mob_exp > 0 grants Adena.
        let mut pos_bot = cold_progress_bot(10, 10.0, 100.0, 10.0);
        pos_bot.mob_max_hp = 1.0;
        pos_bot.adena = 100;
        let pos_delta = simulate_cold_bot(&pos_bot, &world, 10_000, 1.0, 1.0, 1.0, 78);
        assert!(pos_delta.kills >= 1);
        assert!(pos_delta.adena > 100, "positive-EXP spot must grant Adena");
    }

    #[test]
    fn wave21_upsert_mirrors_level_exp_sp_into_characters() {
        let (dir, store, world) = temp_dir("wave21_mirror");
        let now = 2_000_000i64;
        let mut bot = make_bot(&world, &[], &store, 0, "human", 0, Some(5), now, 78)
            .expect("seed bot");
        bot.level = 25;
        bot.exp = 123_456;
        bot.sp = 78_910;
        bot.class_id = resolve_profession_class(bot.class_id, 25, bot.id);
        store
            .lock()
            .unwrap()
            .upsert_bot_life_states(&[bot_life_row(&bot, now)])
            .expect("upsert");
        let ch = store.lock().unwrap().character_by_id(bot.id).expect("char row");
        assert_eq!(ch.level, 25);
        assert_eq!(ch.exp, 123_456);
        assert_eq!(ch.sp, 78_910);
        assert_eq!(ch.class_id, bot.class_id as i32);
        // Unchanged classId with updated level/exp/sp must still mirror via OR guards.
        bot.level = 26;
        bot.exp = 234_567;
        bot.sp = 89_012;
        store
            .lock()
            .unwrap()
            .upsert_bot_life_states(&[bot_life_row(&bot, now + 1_000)])
            .expect("upsert unchanged classId");
        let ch2 = store.lock().unwrap().character_by_id(bot.id).expect("char row 2");
        assert_eq!(ch2.level, 26);
        assert_eq!(ch2.exp, 234_567);
        assert_eq!(ch2.sp, 89_012);
        assert_eq!(ch2.class_id, bot.class_id as i32);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wave21_class_mix_and_seeded_dwarf_professions_work() {
        let (dir, store, world) = temp_dir("wave21_classmix");
        let mix = "humanFighter:70,dwarf:30";
        let mut counts = [0usize; 5];
        for seq in 0..100u64 {
            let (region, cid) = pick_weighted_class_and_region(mix, seq);
            let race = region_and_race_for_base_class(cid).1 as usize;
            counts[race] += 1;
            assert!(matches!(region, "human" | "dwarf"));
        }
        assert!(counts[0] >= 60 && counts[0] <= 80, "human ~70%: {:?}", counts);
        assert!(counts[4] >= 20 && counts[4] <= 40, "dwarf ~30%: {:?}", counts);
        assert_eq!(counts[1] + counts[2] + counts[3], 0);

        // High-level freshly seeded dwarf resolves 2nd profession and non-multiples-of-3 hunt.
        let mut merchants = 0;
        let mut hunters = 0;
        for seq in 0..6u64 {
            let bot = make_bot_with_class(
                &world,
                &[],
                &store,
                seq,
                "dwarf",
                seq,
                Some(45),
                1_000,
                78,
                Some(53),
                None,
                None,
            )
            .expect("seeded dwarf");
            assert!(
                matches!(bot.class_id, 55 | 57),
                "Lv45 dwarf must resolve to 2nd prof (got {})",
                bot.class_id
            );
            if bot.activity == "merchant" {
                merchants += 1;
            } else {
                hunters += 1;
            }
        }
        assert_eq!(merchants, 2, "only 1/3 of dwarves start as merchants");
        assert_eq!(hunters, 4, "2/3 of dwarves hunt and level");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wave21_review_raids_skips_blocked_boss_for_eligible_one() {
        let (dir, store, world) = temp_dir("wave21_raids");
        let mut living = LivingWorld::default();
        living.initialized = true;
        let mut b = make_bot(&world, &[], &store, 1, "human", 0, Some(25), 1_000, 78)
            .expect("bot");
        b.level = 25;
        let bid = b.id;
        living.add_bot(b);
        living.parties.push(SimParty {
            id: "p1".to_string(),
            members: vec![bid],
        });
        living.raid_bosses = vec![
            RaidBossSim {
                npc_id: 10010,
                name: "HighBoss".to_string(),
                level: 55,
                max_hp: 50_000.0,
                hp: 50_000.0,
                x: 0,
                y: 0,
                z: 0,
                alive: true,
                respawn_at_ms: 0,
                respawn_ms: 60_000,
            },
            RaidBossSim {
                npc_id: 10020,
                name: "LowBoss".to_string(),
                level: 25,
                max_hp: 10_000.0,
                hp: 10_000.0,
                x: 0,
                y: 0,
                z: 0,
                alive: true,
                respawn_at_ms: 0,
                respawn_ms: 60_000,
            },
        ];
        let mut cfg = profession_config();
        cfg.bot_population.opportunistic_raids_enabled = true;
        living.review_raids(&world, &cfg, &store, 10_000);
        assert_eq!(living.raid_fights.len(), 1, "must skip Lv55 boss and fight Lv25 boss");
        assert_eq!(living.raid_fights[0].boss_idx, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wave21_market_conserves_adena_and_depletes_stock() {
        let (dir, store, world) = temp_dir("wave21_market");
        let mut living = LivingWorld::default();
        living.initialized = true;
        let mut seller = make_bot(&world, &[], &store, 0, "dwarf", 0, Some(10), 1_000, 78)
            .expect("seller");
        seller.activity = "merchant".to_string();
        seller.merchant_title = Some("Shop".to_string());
        seller.market_stock = Some(3);
        seller.adena = 100;
        let mut buyer = make_bot(&world, &[], &store, 1, "human", 1, Some(10), 1_000, 78)
            .expect("buyer");
        buyer.activity = "hunting".to_string();
        buyer.merchant_title = None;
        buyer.adena = 0;
        let seller_id = seller.id;
        let buyer_id = buyer.id;
        living.spots.push(BotSpot {
            key: "test_spot".to_string(),
            x: 100,
            y: 200,
            z: 0,
            npc_id: 1,
            npc_name: "TestMob".to_string(),
            npc_level: 10.0,
            npc_exp: 500.0,
            npc_sp: 50.0,
            npc_max_hp: 100.0,
        });
        living.add_bot(seller);
        living.add_bot(buyer);

        // Negative control: buyer has 0 Adena -> no trade, no phantom Adena minted.
        let mut market_cfg = SimulationConfig::default();
        market_cfg.bot_population.enabled = false;
        living.tick_market(&world, &market_cfg, &store, 10_000);
        assert_eq!(living.market_trades, 0);
        assert_eq!(
            living.bots.iter().map(|b| b.adena).sum::<i64>(),
            100,
            "total adena conserved on empty buyer"
        );

        // Positive control: fund buyer -> trade executes, Adena conserved, exact wallet deltas,
        // stock hits 0, shop closes, market listing is pruned, and hunting spot is assigned.
        living.bots[living.by_id[&buyer_id]].adena = 100_000;
        let buyer_before = living.bots[living.by_id[&buyer_id]].adena;
        let seller_before = living.bots[living.by_id[&seller_id]].adena;
        let total_before = living.bots.iter().map(|b| b.adena).sum::<i64>();
        living.tick_market(&world, &market_cfg, &store, 20_000);
        assert_eq!(living.market_trades, 1);
        let traded = living.market_adena;
        assert!(traded > 0);
        assert_eq!(living.bots[living.by_id[&buyer_id]].adena, buyer_before - traded);
        assert_eq!(living.bots[living.by_id[&seller_id]].adena, seller_before + traded);
        let total_after = living.bots.iter().map(|b| b.adena).sum::<i64>();
        assert_eq!(total_after, total_before, "AFK market must strictly conserve Adena (TON14/L2Solo#308)");
        let s = &living.bots[living.by_id[&seller_id]];
        assert_eq!(s.market_stock, Some(0));
        assert!(s.merchant_title.is_none(), "sold-out shop must close");
        assert_eq!(s.activity, "hunting");
        assert_eq!(s.spot_id, "test_spot", "sold-out merchant must be assigned a hunting spot");
        assert_eq!(
            s.last_resolved_ms, 20_000,
            "sold-out merchant must reset resolve window to avoid a MAX_DT_MS hunting burst"
        );
        assert!(s.next_resolve_ms > 20_000);
        assert!(living.market.is_empty(), "sold-out listing must be pruned from self.market");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wave21_review_clans_is_monotonic_and_caps_at_c4_max() {
        let (dir, store, world) = temp_dir("wave21_clans");
        let mut living = LivingWorld::default();
        living.initialized = true;
        let mut leader = make_bot(&world, &[], &store, 1, "human", 0, Some(50), 1_000, 78)
            .expect("leader");
        leader.sp = 50_000;
        leader.adena = 1_000_000;
        let lid = leader.id;
        store
            .lock()
            .unwrap()
            .upsert_bot_life_states(&[bot_life_row(&leader, 1_000)])
            .expect("seed leader bot_life_state row");
        let clan_id = store
            .lock()
            .unwrap()
            .create_clan("WaveClan", lid)
            .unwrap()
            .id;
        leader.clan_id = clan_id;
        living.add_bot(leader);
        let mut low = make_bot(&world, &[], &store, 2, "human", 1, Some(1), 1_000, 78)
            .expect("low");
        low.clan_id = clan_id;
        let low_id = low.id;
        living.add_bot(low);
        living.clans.push(SimClan {
            id: clan_id,
            name: "WaveClan".to_string(),
            level: 0,
            leader_id: lid,
            members: vec![lid, low_id],
            founded_at: 1_000,
            at_war_with: Vec::new(),
        });
        let mut cfg = profession_config();
        cfg.clan_simulation.enabled = true;
        cfg.clan_simulation.max_bot_clans = 1;
        let mut player_clan_wars = HashSet::new();
        living.review_clans(&world, &cfg, &store, &mut player_clan_wars, 2_000);
        assert_eq!(living.clans[0].level, 1, "clan levels 0->1 with sufficient SP+Adena");
        assert_eq!(living.bots[living.by_id[&lid]].sp, 20_000);
        assert_eq!(living.bots[living.by_id[&lid]].adena, 350_000);
        // Verify all 3 SQLite tables committed atomically and stale expected_level returns Ok(false).
        {
            let mut st = store.lock().unwrap();
            assert_eq!(st.clan_by_id(clan_id).unwrap().level, 1);
            assert_eq!(st.character_by_id(lid).unwrap().sp, 20_000);
            let bls = st
                .load_bot_life_states()
                .into_iter()
                .find(|r| r.character_id == lid)
                .unwrap();
            assert_eq!(bls.sp, 20_000);
            assert_eq!(bls.adena, 350_000);
            assert!(
                !st.level_up_bot_clan_atomic(clan_id, 0, 2, lid, 0, 0).unwrap(),
                "stale expected_level must not mutate clan or leader resources"
            );
            assert_eq!(st.clan_by_id(clan_id).unwrap().level, 1);
            assert_eq!(st.character_by_id(lid).unwrap().sp, 20_000);
        }
        // Must NEVER regress even with low-level member and 0 SP/Adena.
        living.bots[living.by_id[&lid]].sp = 0;
        living.bots[living.by_id[&lid]].adena = 0;
        living.review_clans(&world, &cfg, &store, &mut player_clan_wars, 3_000);
        assert_eq!(living.clans[0].level, 1, "clan level must never decrease (TON14/L2Solo#309)");
        // Must NEVER exceed CLAN_MAX_LEVEL (5).
        living.clans[0].level = CLAN_MAX_LEVEL;
        living.bots[living.by_id[&lid]].sp = 10_000_000;
        living.bots[living.by_id[&lid]].adena = 100_000_000;
        living.review_clans(&world, &cfg, &store, &mut player_clan_wars, 4_000);
        assert_eq!(living.clans[0].level, CLAN_MAX_LEVEL);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn short_leg_completes_cleanly_and_stall_recovery_stops_after_three_samples() {
        struct RmGuard(std::path::PathBuf);
        impl Drop for RmGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let world = LoadedWorldData::minimal_builtin();
        let dir = std::env::temp_dir().join(format!(
            "l2_bot_move_stall_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _guard = RmGuard(dir.clone());
        let _ = std::fs::create_dir_all(&dir);
        let (store, _) = WorldStore::open(&dir.join("test.sqlite")).unwrap();
        let store = Arc::new(Mutex::new(store));
        let cfg = profession_config();

        let mut living = LivingWorld::default();
        living.initialized = true;
        living.next_wave_ms = i64::MAX;
        living.next_persist_ms = i64::MAX;
        living.next_party_ms = i64::MAX;
        living.next_clan_review_ms = i64::MAX;
        living.next_raid_review_ms = i64::MAX;
        living.next_siege_tick_ms = i64::MAX;
        living.next_market_ms = i64::MAX;

        let mut short_bot = cold_progress_bot(40, 40.0, 100.0, 10.0);
        short_bot.id = 1;
        short_bot.phase = "hot".to_string();
        short_bot.loc_x = 100;
        short_bot.loc_y = 100;
        short_bot.loc_z = -200;
        short_bot.target_x = 140;
        short_bot.target_y = 100;
        short_bot.target_z = -200;
        short_bot.route = vec![(170, 100, -200)];
        short_bot.move_from = (100, 100, -200);
        short_bot.move_started_ms = 1_000;
        short_bot.move_ends_ms = 2_000;
        short_bot.next_resolve_ms = i64::MAX;
        living.bots.push(short_bot);
        living.by_id.insert(1, 0);

        let observer = vec![(999_999i64, 100.0, 100.0)];
        // Leg 1 completes at t=2_000 -> snaps to (140, 100), starts leg 2 to (170, 100).
        living.tick(&world, &cfg, &store, 2_000, &observer);
        assert_eq!((living.bots[0].loc_x, living.bots[0].loc_y), (140, 100));
        assert_eq!((living.bots[0].target_x, living.bots[0].target_y), (170, 100));
        assert!(living.bots[0].move_ends_ms > 2_000);

        // Leg 2 completes at move_ends_ms -> snaps to (170, 100) and stops without re-arming.
        let leg2_end = living.bots[0].move_ends_ms;
        living.tick(&world, &cfg, &store, leg2_end, &observer);
        assert_eq!((living.bots[0].loc_x, living.bots[0].loc_y), (170, 100));
        assert_eq!((living.bots[0].target_x, living.bots[0].target_y), (170, 100));
        assert!(living.bots[0].route.is_empty());
        assert_eq!(living.bots[0].move_ends_ms, leg2_end);

        // Tick-level stall recovery: a hot bot moving < 8u across 3 samples via
        // LivingWorld::tick stops moving via stop_bot_movement; progressing control stays active.
        let mut stalled = cold_progress_bot(40, 40.0, 100.0, 10.0);
        stalled.id = 2;
        stalled.phase = "hot".to_string();
        stalled.loc_x = 100;
        stalled.loc_y = 100;
        stalled.loc_z = -200;
        stalled.target_x = 105; // total distance 5u < MOVE_PROGRESS_DISTANCE (8u)
        stalled.target_y = 100;
        stalled.target_z = -200;
        stalled.route = vec![(300, 100, -200)];
        stalled.move_from = (100, 100, -200);
        stalled.move_started_ms = 0;
        stalled.move_ends_ms = 10_000;
        stalled.move_progress_loc = (100, 100, -200);
        stalled.move_progress_sample_ms = 0;
        stalled.next_resolve_ms = i64::MAX;

        let mut moving = cold_progress_bot(40, 40.0, 100.0, 10.0);
        moving.id = 3;
        moving.phase = "hot".to_string();
        moving.loc_x = 100;
        moving.loc_y = 100;
        moving.loc_z = -200;
        moving.target_x = 1_000; // moves 90u/s >> 8u
        moving.target_y = 100;
        moving.target_z = -200;
        moving.move_from = (100, 100, -200);
        moving.move_started_ms = 0;
        moving.move_ends_ms = 10_000;
        moving.move_progress_loc = (100, 100, -200);
        moving.move_progress_sample_ms = 0;
        moving.next_resolve_ms = i64::MAX;

        let mut stall_world = LivingWorld::default();
        stall_world.initialized = true;
        stall_world.next_wave_ms = i64::MAX;
        stall_world.next_persist_ms = i64::MAX;
        stall_world.next_party_ms = i64::MAX;
        stall_world.next_clan_review_ms = i64::MAX;
        stall_world.next_raid_review_ms = i64::MAX;
        stall_world.next_siege_tick_ms = i64::MAX;
        stall_world.next_market_ms = i64::MAX;
        stall_world.bots.push(stalled);
        stall_world.by_id.insert(2, 0);
        stall_world.bots.push(moving);
        stall_world.by_id.insert(3, 1);

        stall_world.tick(&world, &cfg, &store, 750, &observer);
        assert_eq!(stall_world.bots[0].move_stalled_samples, 1);
        assert_eq!(stall_world.bots[1].move_stalled_samples, 0);
        stall_world.tick(&world, &cfg, &store, 1_500, &observer);
        assert_eq!(stall_world.bots[0].move_stalled_samples, 2);
        stall_world.tick(&world, &cfg, &store, 2_250, &observer);
        assert_eq!(
            (stall_world.bots[0].target_x, stall_world.bots[0].target_y),
            (stall_world.bots[0].loc_x, stall_world.bots[0].loc_y),
            "tick-level stall recovery must call stop_bot_movement after 3 samples"
        );
        assert!(stall_world.bots[0].route.is_empty());
        assert_eq!(stall_world.bots[0].move_ends_ms, 2_250);
        assert_eq!(
            stall_world.bots[1].move_ends_ms, 10_000,
            "positive control: progressing bot must keep walking"
        );
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn geodata_guard_branches_and_disconnect_cleanup_work() {
        struct RmGuard(std::path::PathBuf);
        impl Drop for RmGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = std::env::temp_dir().join(format!(
            "l2_geo_guards_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _guard = RmGuard(dir.clone());
        let geo_dir = dir.join("geo");
        let _ = std::fs::create_dir_all(&geo_dir);

        // 1. scan_available_geo_regions follows symlinks and filters out-of-range/invalid names/dirs.
        let target_l2j = dir.join("real_21_18.l2j");
        std::fs::write(&target_l2j, b"x").unwrap();
        std::fs::write(geo_dir.join("20_18.l2j"), b"x").unwrap();
        std::fs::write(geo_dir.join("99_99.l2j"), b"x").unwrap();
        std::fs::write(geo_dir.join("bad.l2j"), b"x").unwrap();
        std::fs::create_dir(geo_dir.join("22_18.l2j")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target_l2j, geo_dir.join("21_18.l2j")).unwrap();
        let scanned = scan_available_geo_regions(&geo_dir);
        assert!(scanned.contains(&(20, 18)));
        #[cfg(unix)]
        assert!(scanned.contains(&(21, 18)), "symlinked .l2j files must be discovered");
        assert!(!scanned.contains(&(99, 99)));
        assert!(!scanned.contains(&(22, 18)), "directory named XX_YY.l2j must be ignored");
        #[cfg(unix)]
        assert_eq!(scanned.len(), 2);
        #[cfg(not(unix))]
        assert_eq!(scanned.len(), 1);

        // 2. drain_new_missing_regions reports each missing region once (non-vacuous).
        let mut geo = NativeGeodata::new(geo_dir.clone());
        assert!(!geo.has_region_for(18 * 32_768 + 10, 18 * 32_768 + 10)); // triggers missing insert for (38, 36)
        let mut seen = HashSet::new();
        let first = geo.drain_new_missing_regions(&mut seen);
        let second = geo.drain_new_missing_regions(&mut seen);
        assert_eq!(first, vec![(38, 36)], "first drain must return the newly missing region");
        assert!(second.is_empty(), "drain_new_missing_regions must deduplicate");

        // 3. Connected-worker positive control + final buffered result drained
        //    before disconnect cleanup clears channels, regions, and flags.
        let world = LoadedWorldData::minimal_builtin();
        let (store, _) = WorldStore::open(&dir.join("test.sqlite")).unwrap();
        let store = Arc::new(Mutex::new(store));
        let cfg = profession_config();
        let (req_tx, req_rx) = std::sync::mpsc::sync_channel::<GeodataRequest>(4);
        let (res_tx, res_rx) = std::sync::mpsc::channel::<GeodataResult>();
        let mut living = LivingWorld::default();
        living.initialized = true;
        living.last_tick_ms = 500;
        living.geodata_tx = Some(req_tx);
        living.geodata_rx = Some(res_rx);
        living.available_geo_regions.insert((20, 18));
        living.pending_geo_bots.insert(7);
        living.sieges.push(CastleState {
            id: 1,
            name: "Gludio".to_string(),
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            starts_at: 0,
            ends_at: 100_000,
            interval_ms: 100_000,
            lead_ms: 0,
            duration_ms: 100_000,
            active: true,
            score: 0.0,
            owner_clan_id: None,
            attacker_clan_id: Some(1),
            registrations: Vec::new(),
            route: None,
            route_requested: true,
            tax_percent: 0,
            treasury: 0,
        });
        // Positive control: connected empty channel preserves all worker state.
        living.drain_geodata_results();
        assert!(living.geodata_tx.is_some());
        assert!(living.geodata_rx.is_some());
        assert!(living.available_geo_regions.contains(&(20, 18)));
        assert!(living.pending_geo_bots.contains(&7));
        assert!(living.sieges[0].route_requested);

        // Buffer a final Castle result BEFORE dropping res_tx; verify it applies
        // using pre-disconnect state and disconnect cleanup runs afterward.
        res_tx
            .send(GeodataResult {
                target: GeodataTarget::Castle(1),
                route: Some(vec![(120, 120, -200)]),
                missing_regions: Vec::new(),
                segment_to: None,
                snap_epoch: 0,
            })
            .unwrap();
        drop(req_rx);
        drop(res_tx);
        living.drain_geodata_results();
        assert_eq!(
            living.sieges[0].route,
            Some(vec![(120, 120, -200)]),
            "final buffered result must be applied before disconnect cleanup"
        );
        assert!(living.geodata_tx.is_none());
        assert!(living.geodata_rx.is_none());
        assert!(living.available_geo_regions.is_empty());
        assert!(living.pending_geo_bots.is_empty());
        assert!(!living.sieges[0].route_requested);

        // 4. Cold -> hot promotion clears unvalidated cold leg timer while keeping already-hot bots moving.
        let mut cold_b = cold_progress_bot(40, 40.0, 100.0, 10.0);
        cold_b.id = 10;
        cold_b.phase = "cold".to_string();
        cold_b.loc_x = 100;
        cold_b.loc_y = 100;
        cold_b.target_x = 500;
        cold_b.target_y = 100;
        cold_b.move_started_ms = 0;
        cold_b.move_ends_ms = 10_000;
        cold_b.next_resolve_ms = i64::MAX;

        let mut already_hot = cold_progress_bot(40, 40.0, 100.0, 10.0);
        already_hot.id = 12;
        already_hot.phase = "hot".to_string();
        already_hot.loc_x = 100;
        already_hot.loc_y = 100;
        already_hot.target_x = 500;
        already_hot.target_y = 100;
        already_hot.move_started_ms = 0;
        already_hot.move_ends_ms = 10_000;
        already_hot.next_resolve_ms = i64::MAX;

        living.bots.push(cold_b);
        living.by_id.insert(10, 0);
        living.bots.push(already_hot);
        living.by_id.insert(12, 1);
        living.next_wave_ms = i64::MAX;
        living.next_persist_ms = i64::MAX;
        living.next_party_ms = i64::MAX;
        living.next_clan_review_ms = i64::MAX;
        living.next_raid_review_ms = i64::MAX;
        living.next_siege_tick_ms = i64::MAX;
        living.next_market_ms = i64::MAX;
        let obs = vec![(999_999i64, 100.0, 100.0)];
        living.tick(&world, &cfg, &store, 500, &obs);
        assert_eq!(living.bots[0].phase, "hot");
        assert!(
            living.bots[0].move_ends_ms > 500 && living.bots[0].move_started_ms == 500,
            "newly promoted hot bot must re-start leg cleanly at promotion tick (no unvalidated cold timer)"
        );
        assert_eq!(
            (living.bots[1].move_started_ms, living.bots[1].move_ends_ms),
            (0, 10_000),
            "positive control: already-hot bot must keep its in-flight leg untouched"
        );

        // 5. Floran detour goal within 64u is preserved outside TOWN_RADIUS (6000u),
        //    paired with a negative control whose goal is > 64u away from Floran.
        let floran = l2_world_data::restart::town("floran_village").expect("Floran Village town");
        let far_x = floran.loc_x - 8_000;
        let floran_obs = vec![(999_999i64, f64::from(far_x), f64::from(floran.loc_y))];
        let mut kbot_keep = cold_progress_bot(40, 40.0, 100.0, 10.0);
        kbot_keep.id = 11;
        kbot_keep.phase = "hot".to_string();
        kbot_keep.karma = 100;
        kbot_keep.town = "Giran".to_string();
        kbot_keep.loc_x = far_x;
        kbot_keep.loc_y = floran.loc_y;
        kbot_keep.target_x = far_x + 300;
        kbot_keep.target_y = floran.loc_y + 100;
        kbot_keep.route = vec![(floran.loc_x + 32, floran.loc_y, floran.loc_z)];
        kbot_keep.move_started_ms = 500;
        kbot_keep.move_ends_ms = 5_000;
        kbot_keep.next_resolve_ms = i64::MAX;

        let mut kbot_redirect = cold_progress_bot(40, 40.0, 100.0, 10.0);
        kbot_redirect.id = 13;
        kbot_redirect.phase = "hot".to_string();
        kbot_redirect.karma = 100;
        kbot_redirect.town = "Giran".to_string();
        kbot_redirect.loc_x = far_x;
        kbot_redirect.loc_y = floran.loc_y;
        kbot_redirect.target_x = 83_396;
        kbot_redirect.target_y = 147_904;
        kbot_redirect.route = vec![(83_396, 147_904, -3_400)];
        kbot_redirect.move_started_ms = 500;
        kbot_redirect.move_ends_ms = 5_000;
        kbot_redirect.next_resolve_ms = i64::MAX;

        living.bots.push(kbot_keep);
        living.by_id.insert(11, 2);
        living.bots.push(kbot_redirect);
        living.by_id.insert(13, 3);
        living.tick(&world, &cfg, &store, 1_000, &floran_obs);
        assert_eq!(
            living.bots[2].route,
            vec![(floran.loc_x + 32, floran.loc_y, floran.loc_z)],
            "karma detour route ending within 64u of Floran must not be wiped"
        );
        assert!(
            living.bots[3].route.is_empty()
                && (living.bots[3].target_x, living.bots[3].target_y) == (floran.loc_x, floran.loc_y),
            "negative control: karma bot >6000u away heading elsewhere must redirect to Floran"
        );
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn siege_and_bot_geodata_guards_cover_retry_scoring_and_corner_skip() {
        let mut living = LivingWorld::default();
        living.initialized = true;
        living.last_tick_ms = 1_000;
        let mut cfg = profession_config();
        cfg.sieges.enabled = true;
        cfg.sieges.bot_sieges = true;

        // Build a minimal region (20, 18) with a wall block at (900, 900).
        let (idx, bytes) =
            crate::game_server::geodata::NativeGeodata::test_region_with_wall_block(-200, 200, 900, 900);
        let region = Arc::new(l2_geodata_core::RegionData::new(idx, bytes).unwrap());
        let mut gw = l2_geodata_core::GeodataWorld::new();
        gw.register_shared_region(20, 18, region).unwrap();
        living.tick_geo_world = Some(gw);
        living.tick_geo_loaded.insert((20, 18));
        living.available_geo_regions.insert((20, 18));

        // 1. Active siege scoring + shared castle route retry after queue-full.
        // Capacity > 1 ensures duplicate per-bot herald requests would be observed
        // rather than silently dropped as channel-full.
        let (req_tx, req_rx) = std::sync::mpsc::sync_channel::<GeodataRequest>(16);
        let (res_tx, res_rx) = std::sync::mpsc::channel::<GeodataResult>();
        living.geodata_tx = Some(req_tx);
        living.geodata_rx = Some(res_rx);
        living.sieges.push(CastleState {
            id: 7,
            name: "Giran".to_string(),
            herald_x: 1_100,
            herald_y: 900,
            herald_z: -200,
            starts_at: 0,
            ends_at: 100_000,
            interval_ms: 100_000,
            lead_ms: 0,
            duration_ms: 100_000,
            active: true,
            score: 0.0,
            owner_clan_id: None,
            attacker_clan_id: Some(42),
            registrations: Vec::new(),
            route: None,
            route_requested: false,
            tax_percent: 0,
            treasury: 0,
        });

        // Clear bot (unobstructed straight path to 1100,900), blocked bot (behind wall 900,900),
        // and dead bot (must be skipped).
        let mut clear_b = cold_progress_bot(40, 40.0, 100.0, 10.0);
        clear_b.id = 1;
        clear_b.clan_id = 42;
        clear_b.activity = "siege".to_string();
        clear_b.phase = "hot".to_string();
        clear_b.loc_x = 1_050;
        clear_b.loc_y = 900;
        clear_b.loc_z = -200;
        clear_b.target_x = 1_100;
        clear_b.target_y = 900;
        clear_b.target_z = -200;

        let mut blocked_b = clear_b.clone();
        blocked_b.id = 2;
        blocked_b.loc_x = 700;
        blocked_b.loc_y = 900;
        blocked_b.target_x = 1_100;
        blocked_b.target_y = 900;

        let mut dead_b = clear_b.clone();
        dead_b.id = 3;
        dead_b.dead = true;

        living.bots.push(clear_b);
        living.by_id.insert(1, 0);
        living.bots.push(blocked_b);
        living.by_id.insert(2, 1);
        living.bots.push(dead_b);
        living.by_id.insert(3, 2);

        // First tick_sieges sends shared castle route and increments score.
        living.tick_sieges(&cfg, 1_000);
        assert_eq!(living.sieges[0].score, 1.0, "active siege must keep scoring");
        assert!(living.sieges[0].route_requested, "shared castle route must be requested");
        let queued = req_rx.try_recv().expect("shared Castle request queued");
        assert!(matches!(queued.target, GeodataTarget::Castle(7)));
        assert_eq!(queued.from.0, 1_050, "attempt=0 must pick closest siege member (1050)");

        // Castle route: None sets backoff, backs off blocked bot WITHOUT wiping herald target,
        // and leaves clear bot's herald target intact.
        res_tx
            .send(GeodataResult {
                target: GeodataTarget::Castle(7),
                route: None,
                missing_regions: Vec::new(),
                segment_to: None,
                snap_epoch: 0,
            })
            .unwrap();
        living.drain_geodata_results();
        assert!(living.castle_route_retry_after.contains_key(&7));
        assert_eq!((living.bots[1].target_x, living.bots[1].target_y), (1_100, 900));
        assert!(living.geo_failed_until.contains_key(&2));
        assert!(!living.geo_failed_until.contains_key(&1));

        // Castle route: Some stores castle.route, skips dead bot, starts clear bot, holds blocked bot.
        res_tx
            .send(GeodataResult {
                target: GeodataTarget::Castle(7),
                route: Some(vec![(1_050, 900, -200)]),
                missing_regions: Vec::new(),
                segment_to: None,
                snap_epoch: 0,
            })
            .unwrap();
        living.drain_geodata_results();
        assert_eq!(living.sieges[0].route, Some(vec![(1_050, 900, -200)]));
        assert_eq!(living.bots[2].move_ends_ms, 0, "dead bot must be skipped");
        assert!(living.bots[0].move_ends_ms > 1_000, "clear bot must start leg");
        assert_eq!(living.bots[1].move_ends_ms, 1_000, "blocked bot must be held");

        // 2. GeodataTarget::Bot corner-safe waypoint skip + Blocked backoff + NeedsRegion preserve.
        let bot = &mut living.bots[1];
        bot.activity = "hunting".to_string();
        bot.loc_x = 800;
        bot.loc_y = 900;
        bot.loc_z = -200;
        bot.target_x = 1_100;
        bot.target_y = 900;
        bot.target_z = -200;
        bot.route.clear();
        // Leading waypoint (800, 884) is 16u <= 24u away, but cur->(1100, 900) crosses wall (900, 900):
        // must NOT skip (800, 884).
        res_tx
            .send(GeodataResult {
                target: GeodataTarget::Bot {
                    bot_id: 2,
                    goal: (1_100, 900, -200),
                },
                route: Some(vec![(800, 884, -200), (1_100, 900, -200)]),
                missing_regions: Vec::new(),
                segment_to: None,
                snap_epoch: 0,
            })
            .unwrap();
        living.drain_geodata_results();
        assert_eq!(
            (living.bots[1].target_x, living.bots[1].target_y),
            (800, 884),
            "corner-safe guard must keep near waypoint when skipping would cross a wall"
        );

        // Positive control: clear cur->next_wp DOES skip the near waypoint.
        living.bots[1].target_x = 800;
        living.bots[1].target_y = 700;
        living.bots[1].route.clear();
        res_tx
            .send(GeodataResult {
                target: GeodataTarget::Bot {
                    bot_id: 2,
                    goal: (800, 700, -200),
                },
                route: Some(vec![(800, 884, -200), (800, 700, -200)]),
                missing_regions: Vec::new(),
                segment_to: None,
                snap_epoch: 0,
            })
            .unwrap();
        living.drain_geodata_results();
        assert_eq!(
            (living.bots[1].target_x, living.bots[1].target_y),
            (800, 700),
            "positive control: clear segment must skip near leading waypoint"
        );

        // Empty pts with Blocked goal sets geo_failed_until backoff AND stops non-siege bot.
        living.bots[1].target_x = 1_100;
        living.bots[1].target_y = 900;
        living.bots[1].route.clear();
        living.geo_failed_until.remove(&2);
        res_tx
            .send(GeodataResult {
                target: GeodataTarget::Bot {
                    bot_id: 2,
                    goal: (1_100, 900, -200),
                },
                route: Some(vec![]),
                missing_regions: Vec::new(),
                segment_to: None,
                snap_epoch: 0,
            })
            .unwrap();
        living.drain_geodata_results();
        assert!(living.geo_failed_until.contains_key(&2), "blocked direct goal must record backoff");
        assert_eq!(
            (living.bots[1].target_x, living.bots[1].target_y),
            (living.bots[1].loc_x, living.bots[1].loc_y),
            "non-siege blocked direct goal must reset target to loc"
        );

        // Positive control: empty pts with Clear goal starts leg directly.
        living.bots[1].target_x = 800;
        living.bots[1].target_y = 700;
        living.bots[1].route.clear();
        res_tx
            .send(GeodataResult {
                target: GeodataTarget::Bot {
                    bot_id: 2,
                    goal: (800, 700, -200),
                },
                route: Some(vec![]),
                missing_regions: Vec::new(),
                segment_to: None,
                snap_epoch: 0,
            })
            .unwrap();
        living.drain_geodata_results();
        assert!(living.bots[1].move_ends_ms > 1_000, "clear empty-pts goal must start leg");
        assert!(!living.geo_failed_until.contains_key(&2), "clear empty-pts goal must clear backoff");

        // Siege bot receiving GeodataTarget::Bot failure/Blocked preserves herald target,
        // and NeedsRegion leaves goal intact without setting backoff.
        living.bots[1].activity = "siege".to_string();
        living.bots[1].loc_x = 700;
        living.bots[1].loc_y = 900;
        living.bots[1].target_x = 1_100;
        living.bots[1].target_y = 900;
        living.bots[1].move_ends_ms = 5_000;
        living.bots[1].route.clear();
        living.geo_failed_until.remove(&2);
        res_tx
            .send(GeodataResult {
                target: GeodataTarget::Bot {
                    bot_id: 2,
                    goal: (1_100, 900, -200),
                },
                route: None,
                missing_regions: Vec::new(),
                segment_to: None,
                snap_epoch: 0,
            })
            .unwrap();
        living.drain_geodata_results();
        assert_eq!(
            (living.bots[1].target_x, living.bots[1].target_y),
            (1_100, 900),
            "siege bot must keep herald target on GeodataTarget::Bot route: None"
        );
        assert_eq!(living.bots[1].move_ends_ms, 1_000, "siege bot failure must hold leg");
        assert!(living.geo_failed_until.contains_key(&2), "siege bot failure must record backoff");

        // NeedsRegion preserves goal without starting a leg or adding backoff.
        // Use activity="hunting" so target preservation also distinguishes NeedsRegion from Blocked.
        living.available_geo_regions.insert((21, 18));
        living.bots[1].activity = "hunting".to_string();
        living.bots[1].target_x = 32_768 + 100;
        living.bots[1].target_y = 900;
        living.bots[1].move_ends_ms = 5_000;
        living.geo_failed_until.remove(&2);
        res_tx
            .send(GeodataResult {
                target: GeodataTarget::Bot {
                    bot_id: 2,
                    goal: (32_768 + 100, 900, -200),
                },
                route: Some(vec![]),
                missing_regions: Vec::new(),
                segment_to: None,
                snap_epoch: 0,
            })
            .unwrap();
        living.drain_geodata_results();
        assert_eq!(living.bots[1].target_x, 32_768 + 100, "NeedsRegion must preserve goal");
        assert_eq!(living.bots[1].move_ends_ms, 1_000, "NeedsRegion must hold leg (not start)");
        assert!(!living.geo_failed_until.contains_key(&2), "NeedsRegion must not trigger backoff");
        living.available_geo_regions.remove(&(21, 18));

        // 3. LivingWorld::tick at castle_route_retry_after expiry suppresses duplicate
        //    per-bot herald requests, prioritizes the shared Castle retry before the
        //    hot-bot loop, and rotates seed bot away from the failed origin.
        struct RmGuard(std::path::PathBuf);
        impl Drop for RmGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let world = LoadedWorldData::minimal_builtin();
        let dir = std::env::temp_dir().join(format!(
            "l2_siege_retry_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _rm_guard = RmGuard(dir.clone());
        let _ = std::fs::create_dir_all(&dir);
        let (store, _) = WorldStore::open(&dir.join("test.sqlite")).unwrap();
        let store = Arc::new(Mutex::new(store));
        living.sieges[0].route = None;
        living.sieges[0].route_requested = false;
        living.castle_route_retry_after.insert(7, 1_000 + GEODATA_RETRY_BACKOFF_MS);
        living.castle_route_attempts.insert(7, 1); // rotate away from closest bot onto second member
        living.bots[1].activity = "siege".to_string();
        living.bots[1].target_x = 1_100;
        living.bots[1].target_y = 900;
        living.bots[1].move_started_ms = 1_000;
        living.bots[1].move_ends_ms = 1_000;
        living.geo_failed_until.insert(2, ((1_100, 900, -200), 1_000 + GEODATA_RETRY_BACKOFF_MS));
        living.next_wave_ms = i64::MAX;
        living.next_persist_ms = i64::MAX;
        living.next_party_ms = i64::MAX;
        living.next_clan_review_ms = i64::MAX;
        living.next_raid_review_ms = i64::MAX;
        living.next_market_ms = i64::MAX;
        living.next_siege_tick_ms = 1_000 + GEODATA_RETRY_BACKOFF_MS;
        let obs = vec![(999_999i64, 700.0, 900.0)];
        living.tick(&world, &cfg, &store, 1_000 + GEODATA_RETRY_BACKOFF_MS, &obs);
        let retried = req_rx.try_recv().expect("shared Castle retry must fire on expiry");
        assert!(matches!(retried.target, GeodataTarget::Castle(7)), "first queued request must be Castle(7), not per-bot flood");
        assert_eq!(retried.from.0, 700, "retry attempt=1 must rotate from closest bot (1050) to second member (700)");
        assert!(req_rx.try_recv().is_err(), "no duplicate per-bot herald requests allowed while Castle route is absent");

        // 4. floran_backoff 64u guard skips redirect even when bot.target == bot.loc,
        //    paired with a sibling control whose failed_goal is >64u from Floran.
        let floran = l2_world_data::restart::town("floran_village").expect("Floran Village town");
        let far_x = floran.loc_x - 8_000;
        living.bots[1].activity = "hunting".to_string();
        living.bots[1].karma = 100;
        living.bots[1].town = "Giran".to_string();
        living.bots[1].loc_x = far_x;
        living.bots[1].loc_y = floran.loc_y;
        living.bots[1].target_x = far_x;
        living.bots[1].target_y = floran.loc_y;
        living.bots[1].next_resolve_ms = i64::MAX;
        living.geo_failed_until.insert(
            2,
            ((floran.loc_x + 30, floran.loc_y, floran.loc_z), 1_000 + GEODATA_RETRY_BACKOFF_MS + 10_000),
        );
        let mut control = living.bots[1].clone();
        control.id = 99;
        living.bots.push(control);
        living.by_id.insert(99, living.bots.len() - 1);
        living.geo_failed_until.insert(
            99,
            ((floran.loc_x + 200, floran.loc_y, floran.loc_z), 1_000 + GEODATA_RETRY_BACKOFF_MS + 10_000),
        );
        living.tick(&world, &cfg, &store, 1_000 + GEODATA_RETRY_BACKOFF_MS + 1_000, &obs);
        assert_eq!(
            (living.bots[1].target_x, living.bots[1].target_y),
            (far_x, floran.loc_y),
            "floran_backoff within 64u must skip karma redirect"
        );
        let ctrl_idx = living.by_id[&99];
        assert_eq!(
            (living.bots[ctrl_idx].target_x, living.bots[ctrl_idx].target_y),
            (floran.loc_x, floran.loc_y),
            "positive control: failed_goal >64u from Floran must redirect to Floran"
        );

        // 4b. Held/uncompleted leg within 64u awaiting A* must not erode queued
        //     route waypoints, paired with a positive control whose leg finished.
        let t_hold = 1_000 + GEODATA_RETRY_BACKOFF_MS + 2_000;
        living.bots[1].karma = 0;
        living.bots[1].phase = "hot".to_string();
        living.bots[1].activity = "hunting".to_string();
        living.bots[1].loc_x = 860;
        living.bots[1].loc_y = 900;
        living.bots[1].target_x = 910; // 50u <= 64u away, blocked by wall (900, 900)
        living.bots[1].target_y = 900;
        living.bots[1].move_started_ms = t_hold;
        living.bots[1].move_ends_ms = t_hold; // held (uncompleted) leg
        living.bots[1].route = vec![(1_100, 900, -200)];
        living.bots[1].next_resolve_ms = i64::MAX;
        living.geo_failed_until.remove(&2);
        living.pending_geo_bots.insert(2);
        living.bots[ctrl_idx].karma = 0;
        living.bots[ctrl_idx].phase = "hot".to_string();
        living.bots[ctrl_idx].activity = "hunting".to_string();
        living.bots[ctrl_idx].loc_x = 860;
        living.bots[ctrl_idx].loc_y = 900;
        living.bots[ctrl_idx].target_x = 910;
        living.bots[ctrl_idx].target_y = 900;
        living.bots[ctrl_idx].move_started_ms = t_hold - 500;
        living.bots[ctrl_idx].move_ends_ms = t_hold; // completed leg
        living.bots[ctrl_idx].route = vec![(1_100, 900, -200)];
        living.bots[ctrl_idx].next_resolve_ms = i64::MAX;
        living.geo_failed_until.remove(&99);
        living.pending_geo_bots.insert(99);
        living.tick(&world, &cfg, &store, t_hold, &obs);
        assert_eq!(
            (living.bots[1].target_x, living.bots[1].target_y),
            (910, 900),
            "held leg within 64u must not pop queued route waypoint"
        );
        assert_eq!(living.bots[1].route.len(), 1, "held leg must preserve queued route");
        assert_eq!(
            (living.bots[ctrl_idx].target_x, living.bots[ctrl_idx].target_y),
            (1_100, 900),
            "positive control: finished leg must advance queued route waypoint"
        );
        assert!(living.bots[ctrl_idx].route.is_empty());
        living.pending_geo_bots.clear();

        // 5. TrySendError::Disconnected on tick_sieges retry clears worker state.
        living.sieges[0].route = None;
        living.sieges[0].route_requested = false;
        living.castle_route_retry_after.remove(&7);
        drop(req_rx);
        living.tick_sieges(&cfg, 2_000);
        assert!(living.geodata_tx.is_none(), "TrySendError::Disconnected must clear geodata_tx");
        assert!(living.geodata_rx.is_none());
        assert!(living.available_geo_regions.is_empty());
        assert!(living.pending_geo_bots.is_empty());
        assert!(!living.sieges[0].route_requested);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn cold_to_hot_activation_snaps_floor_and_nudges_out_of_obstacles() {
        let (idx, bytes) =
            crate::game_server::geodata::NativeGeodata::test_region_with_wall_block(-200, 200, 900, 900);
        let region = Arc::new(l2_geodata_core::RegionData::new(idx, bytes).unwrap());
        let mut gw = l2_geodata_core::GeodataWorld::new();
        crate::game_server::geodata::register_default_virtual_obstacles(&mut gw);
        gw.register_shared_region(20, 18, region).unwrap();
        let mut loaded = HashSet::new();
        loaded.insert((20, 18));

        // Wall-blocked stand point (ground z=-200 inside wall block at z=200) ->
        // nudged off (900, 900) to nearest walkable cell at z=-200.
        let mut walled = cold_progress_bot(10, 10.0, 10.0, 1.0);
        walled.loc_x = 900;
        walled.loc_y = 900;
        walled.loc_z = -200;
        assert_eq!(gw.stand_point_walkable(walled.loc_x, walled.loc_y, walled.loc_z, 128), Some(false));
        assert!(snap_bot_to_walkable_stand_point(&mut walled, &gw, &loaded));
        assert_eq!(gw.stand_point_walkable(walled.loc_x, walled.loc_y, walled.loc_z, 128), Some(true));
        assert_eq!(walled.loc_z, -200);
        assert_eq!(walled.move_from, (walled.loc_x, walled.loc_y, walled.loc_z));

        // Full LivingWorld::tick cold->hot promotion updates stationary target
        // alongside loc, while leaving a seated merchant untouched.
        let mut living = LivingWorld::default();
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = false;
        cfg.clan_simulation.enabled = false;
        cfg.sieges.enabled = false;
        cfg.seven_signs.enabled = false;
        cfg.clan_wars.enabled = false;
        let world = LoadedWorldData::minimal_builtin();
        let (dir, store, _) = temp_dir("cold_hot_snap");
        living.tick_geo_world = Some(gw);
        // Intentionally leave (20, 18) unloaded on the promotion tick to verify
        // deferred snapping runs once the worker finishes loading the region.
        living.available_geo_regions.insert((20, 18));
        living.initialized = true;
        living.next_wave_ms = i64::MAX;
        living.next_persist_ms = i64::MAX;
        living.next_party_ms = i64::MAX;
        living.next_clan_review_ms = i64::MAX;
        living.next_raid_review_ms = i64::MAX;
        living.next_market_ms = i64::MAX;
        living.next_siege_tick_ms = i64::MAX;
        let mut promo = cold_progress_bot(10, 10.0, 10.0, 1.0);
        promo.id = 1;
        promo.phase = "cold".to_string();
        promo.activity = "idle".to_string();
        promo.town = "Nowhere".to_string();
        promo.loc_x = 900;
        promo.loc_y = 900;
        promo.loc_z = -200;
        promo.target_x = 900;
        promo.target_y = 900;
        promo.target_z = -200;
        promo.next_resolve_ms = i64::MAX;
        let mut seated = promo.clone();
        seated.id = 2;
        seated.activity = "merchant".to_string();
        let mut missing_reg = promo.clone();
        missing_reg.id = 3;
        missing_reg.loc_x = 170_000;
        missing_reg.loc_y = 170_000;
        missing_reg.loc_z = -3_000;
        missing_reg.target_x = 170_000;
        missing_reg.target_y = 170_000;
        missing_reg.target_z = -3_000;
        living.bots.push(promo);
        living.bots.push(seated);
        living.bots.push(missing_reg);
        living.by_id.insert(1, 0);
        living.by_id.insert(2, 1);
        living.by_id.insert(3, 2);
        living.tick(
            &world,
            &cfg,
            &store,
            5_000,
            &[(999_999, 900.0, 900.0), (999_998, 170_000.0, 170_000.0)],
        );
        assert_eq!(living.bots[0].phase, "hot");
        assert!(living.bots[0].needs_geo_snap, "deferred snap must stay armed until region loads");
        assert_eq!((living.bots[0].loc_x, living.bots[0].loc_y), (900, 900));
        assert_eq!(living.bots[2].phase, "hot");
        assert!(
            !living.bots[2].needs_geo_snap,
            "missing-region bot outside virtual obstacles must clear needs_geo_snap immediately"
        );
        // Now mark region (20, 18) loaded and tick again -> deferred snap executes and bumps epoch.
        living.tick_geo_loaded.insert((20, 18));
        living.tick(
            &world,
            &cfg,
            &store,
            5_500,
            &[(999_999, 900.0, 900.0), (999_998, 170_000.0, 170_000.0)],
        );
        assert!(!living.bots[0].needs_geo_snap, "snap flag must clear once region is loaded and snapped");
        assert_eq!(living.bots[0].geo_snap_epoch, 1, "relocation must bump geo_snap_epoch");
        assert_ne!((living.bots[0].loc_x, living.bots[0].loc_y), (900, 900));
        assert_eq!(living.bots[0].loc_z, -200);
        assert_eq!(
            living
                .tick_geo_world
                .as_ref()
                .unwrap()
                .stand_point_walkable(living.bots[0].loc_x, living.bots[0].loc_y, living.bots[0].loc_z, 128),
            Some(true)
        );
        assert_eq!(
            (living.bots[0].target_x, living.bots[0].target_y),
            (living.bots[0].loc_x, living.bots[0].loc_y),
            "stationary promoted bot must update target alongside nudged loc"
        );
        assert_eq!((living.bots[1].loc_x, living.bots[1].loc_y), (900, 900), "seated merchant must not be relocated on promotion");
        assert_eq!(living.bots[1].phase, "hot");
        assert!(!living.bots[1].needs_geo_snap);
        let _ = std::fs::remove_dir_all(dir);
        let gw = living.tick_geo_world.as_ref().unwrap();

        // Walkable (x, y) with stale Z -> snaps Z only.
        let mut stale_z = cold_progress_bot(10, 10.0, 10.0, 1.0);
        stale_z.loc_x = 700;
        stale_z.loc_y = 900;
        stale_z.loc_z = -150;
        assert!(snap_bot_to_walkable_stand_point(&mut stale_z, &gw, &loaded));
        assert_eq!((stale_z.loc_x, stale_z.loc_y, stale_z.loc_z), (700, 900, -200));

        // Positive control: valid walkable floor point is untouched.
        let mut valid = cold_progress_bot(10, 10.0, 10.0, 1.0);
        valid.loc_x = 700;
        valid.loc_y = 900;
        valid.loc_z = -200;
        assert!(!snap_bot_to_walkable_stand_point(&mut valid, &gw, &loaded));
        assert_eq!((valid.loc_x, valid.loc_y, valid.loc_z), (700, 900, -200));

        // Missing region fallback leaves coordinates untouched.
        let mut unloaded = cold_progress_bot(10, 10.0, 10.0, 1.0);
        unloaded.loc_x = 170_000;
        unloaded.loc_y = 170_000;
        unloaded.loc_z = -3000;
        assert!(!snap_bot_to_walkable_stand_point(&mut unloaded, &gw, &loaded));
        assert_eq!((unloaded.loc_x, unloaded.loc_y, unloaded.loc_z), (170_000, 170_000, -3000));

        // Virtual obstacle (Talking Island Obelisk) with no .l2j loaded -> nudged outside.
        let mut obelisk = cold_progress_bot(10, 10.0, 10.0, 1.0);
        obelisk.loc_x = -84_220;
        obelisk.loc_y = 243_000;
        obelisk.loc_z = -3_730;
        assert!(gw.is_in_virtual_obstacle(obelisk.loc_x, obelisk.loc_y));
        assert!(snap_bot_to_walkable_stand_point(&mut obelisk, &gw, &loaded));
        assert!(!gw.is_in_virtual_obstacle(obelisk.loc_x, obelisk.loc_y));
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn bounded_town_ambient_navigation_moves_idle_bots_inside_plaza_only() {
        let mut living = LivingWorld::default();
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = false;
        cfg.clan_simulation.enabled = false;
        cfg.sieges.enabled = false;
        cfg.seven_signs.enabled = false;
        cfg.clan_wars.enabled = false;
        let world = LoadedWorldData::minimal_builtin();
        let (dir, store, _) = temp_dir("ambient");
        // Load a real geodata region (22, 22) covering Giran plaza with floor
        // z=-3450 (distinct from plaza.loc_z=-3466) so assertions prove
        // pick_ambient_town_point actually snapped Z from geodata.
        let (idx, bytes) = crate::game_server::geodata::NativeGeodata::test_region_with_wall_block(
            -3_450, -2_000, 81_350, 148_000,
        );
        let region = Arc::new(l2_geodata_core::RegionData::new(idx, bytes).unwrap());
        let mut gw = l2_geodata_core::GeodataWorld::new();
        crate::game_server::geodata::register_default_virtual_obstacles(&mut gw);
        gw.register_shared_region(22, 22, region).unwrap();
        living.tick_geo_world = Some(gw);
        living.tick_geo_loaded.insert((22, 22));
        living.available_geo_regions.insert((22, 22));
        living.initialized = true;
        living.next_wave_ms = i64::MAX;
        living.next_persist_ms = i64::MAX;
        living.next_party_ms = i64::MAX;
        living.next_clan_review_ms = i64::MAX;
        living.next_raid_review_ms = i64::MAX;
        living.next_market_ms = i64::MAX;
        living.next_siege_tick_ms = i64::MAX;

        let make_bot = |id: i64, activity: &str, town: &str, merchant: bool| {
            let mut b = cold_progress_bot(40, 40.0, 100.0, 10.0);
            b.id = id;
            b.phase = "hot".to_string();
            b.activity = activity.to_string();
            b.town = town.to_string();
            b.current_region = town.to_string();
            b.loc_x = 81_200;
            b.loc_y = 148_000;
            b.loc_z = -3_450;
            b.target_x = 81_200;
            b.target_y = 148_000;
            b.target_z = -3_450;
            b.next_resolve_ms = i64::MAX;
            b.next_ambient_move_ms = 0;
            if merchant {
                b.activity = "merchant".to_string();
                b.merchant_title = Some("Shop".to_string());
            }
            b
        };
        let mut karma_bot = make_bot(5, "idle", "Giran", false);
        karma_bot.karma = 100;
        let mut cooldown_bot = make_bot(6, "idle", "Giran", false);
        cooldown_bot.next_ambient_move_ms = 20_000;
        living.bots.push(make_bot(1, "resting", "Giran", false));
        living.bots.push(make_bot(2, "resting", "Giran", true));
        living.bots.push(make_bot(3, "hunting", "Giran", false));
        living.bots.push(make_bot(4, "idle", "Nowhere", false));
        living.bots.push(karma_bot);
        living.bots.push(cooldown_bot);
        living.bots.push(make_bot(7, "idle", "Giran", false));
        living.bots.push(make_bot(8, "shopping", "Giran", false));
        for (i, b) in living.bots.iter().enumerate() {
            living.by_id.insert(b.id, i);
        }

        let obs = vec![(999_999i64, 81_200.0, 148_000.0)];
        living.tick(&world, &cfg, &store, 10_000, &obs);

        // Positive controls: resting, idle, and shopping bots in Giran start clear plaza strolls
        // with geodata-snapped floor Z (-3450, NOT plaza default -3466).
        let gw_ref = living.tick_geo_world.as_ref().unwrap();
        for idx in [0usize, 6, 7] {
            let b = &living.bots[idx];
            let d = flat_dist(81_200.0, 148_000.0, f64::from(b.target_x), f64::from(b.target_y));
            assert!(
                (119.0..=361.0).contains(&d),
                "bot idx={idx} ambient stroll dist out of bounds: {d}"
            );
            assert_eq!(b.target_z, -3_450, "bot idx={idx} must snap ambient target Z from geodata floor (-3450 != plaza -3466)");
            assert!(b.move_ends_ms > 10_000, "bot idx={idx} ambient stroll must start a movement leg");
            assert!(b.next_ambient_move_ms >= 16_000, "bot idx={idx} ambient stroll must arm cooldown");
            assert!(
                l2_bot_ops_core::shop_places::is_stall_area("Giran", f64::from(b.target_x), f64::from(b.target_y)),
                "bot idx={idx} ambient stroll destination must stay inside Giran stall area"
            );
            assert_eq!(
                check_bot_segment_with_world(
                    gw_ref,
                    &living.available_geo_regions,
                    &living.tick_geo_loaded,
                    living.geodata_barriers.as_deref(),
                    (81_200, 148_000, -3_450),
                    (b.target_x, b.target_y, b.target_z),
                ),
                SegmentCheck::Clear,
                "bot idx={idx} ambient stroll must stay clear of loaded walls"
            );
        }

        // Deterministic wall-rejection check: a bot boxed inside closed walls
        // must get None from pick_ambient_town_point.
        let mut wall_idx = vec![0i32; 256 * 256];
        let fz_bytes = (-3_450i16).to_le_bytes();
        let mut wall_bytes = vec![0u8, fz_bytes[0], fz_bytes[1]];
        let closed_off = wall_bytes.len() as i32;
        wall_bytes.push(1u8);
        let closed_cell: i16 = (-3_450i16) << 1;
        for _ in 0..64 {
            wall_bytes.extend_from_slice(&closed_cell.to_le_bytes());
        }
        // Surround (81200, 148000) in region (22, 22) with closed 3x3 blocks (128u each).
        let base_bx = (81_200i32.rem_euclid(32_768) >> 7) as usize;
        let base_by = (148_000i32.rem_euclid(32_768) >> 7) as usize;
        for bx in (base_bx.saturating_sub(3))..=(base_bx + 3) {
            for by in (base_by.saturating_sub(3))..=(base_by + 3) {
                if bx < 256 && by < 256 {
                    wall_idx[(bx << 8) + by] = closed_off;
                }
            }
        }
        let boxed_region = Arc::new(l2_geodata_core::RegionData::new(wall_idx, wall_bytes).unwrap());
        let mut boxed_gw = l2_geodata_core::GeodataWorld::new();
        boxed_gw.register_shared_region(22, 22, boxed_region).unwrap();
        assert_eq!(
            pick_ambient_town_point(
                &living.bots[0],
                10_000,
                Some(&boxed_gw),
                &living.available_geo_regions,
                &living.tick_geo_loaded,
                None,
            ),
            None,
            "ambient stroll must reject all candidates blocked by closed walls"
        );
        // Positive control on the exact same boxed_gw fixture outside the 7x7 closed patch.
        let mut open_bot = make_bot(90, "resting", "Giran", false);
        open_bot.loc_x = 82_600;
        open_bot.loc_y = 148_000;
        open_bot.loc_z = -3_450;
        assert!(
            pick_ambient_town_point(
                &open_bot,
                10_000,
                Some(&boxed_gw),
                &living.available_geo_regions,
                &living.tick_geo_loaded,
                None,
            )
            .is_some(),
            "positive control: open plaza bot on boxed_gw must still find an ambient stroll"
        );

        // Negative controls: seated merchant, hunting bot, unknown town, and cooldown bot
        // must not move at all; karma bot must NOT take a Giran ambient stroll (it is
        // redirected toward Floran Village instead, with an unapproved leg timer).
        for idx in [1usize, 2, 3, 5] {
            assert_eq!(
                (living.bots[idx].target_x, living.bots[idx].target_y),
                (81_200, 148_000),
                "bot idx={idx} must not receive an ambient town stroll"
            );
            assert_eq!(living.bots[idx].move_ends_ms, 0);
        }
        assert!(
            !l2_bot_ops_core::shop_places::is_stall_area(
                "Giran",
                f64::from(living.bots[4].target_x),
                f64::from(living.bots[4].target_y),
            ),
            "karma bot must not take an ambient stroll in Giran"
        );
        assert_eq!(
            living.bots[4].next_ambient_move_ms, 0,
            "karma bot must not enter ambient Giran stroll logic"
        );
        let floran = l2_world_data::restart::town("floran_village").unwrap();
        assert_eq!(
            (living.bots[4].target_x, living.bots[4].target_y),
            (floran.loc_x, floran.loc_y),
            "karma bot should be redirected to Floran Village"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn next_geodata_segment_target_routes_giran_exit_and_keeps_short_targets() {
        let giran_sq = (82_000, 148_000, -3_466);
        let far_goal = (40_000, 148_000, -3_500);
        let seg = next_geodata_segment_target(giran_sq, far_goal);
        assert_ne!(seg, far_goal, "far cross-town goal must be segmented");
        let seg_dist = flat_dist(
            f64::from(giran_sq.0),
            f64::from(giran_sq.1),
            f64::from(seg.0),
            f64::from(seg.1),
        );
        assert!(
            seg_dist > 0.0 && seg_dist <= 1_901.0,
            "segment distance must be bounded (got {seg_dist})"
        );
        let goal_dist_before = flat_dist(
            f64::from(giran_sq.0),
            f64::from(giran_sq.1),
            f64::from(far_goal.0),
            f64::from(far_goal.1),
        );
        let goal_dist_after = flat_dist(
            f64::from(seg.0),
            f64::from(seg.1),
            f64::from(far_goal.0),
            f64::from(far_goal.1),
        );
        assert!(
            goal_dist_after < goal_dist_before,
            "segment must move closer to goal ({goal_dist_after} vs {goal_dist_before})"
        );

        // Regression (a): NeedExitGate where choose_next_town_step returns Target must
        // keep progressing toward the east gate.inside (90248, 147214) instead of
        // cutting toward far goal_loc (120000, 155000) which exited at (88669, 147770).
        let east_corridor = (87_500, 147_500, -3_500);
        let east_far = (120_000, 155_000, -3_500);
        let east_seg = next_geodata_segment_target(east_corridor, east_far);
        assert_eq!(
            (east_seg.0, east_seg.1),
            (88_694, 147_376),
            "must progress along ray to east gate.inside (90248, 147214), not toward goal_loc"
        );

        // Regression (b): NeedEntryGate from outside town must step progressively
        // toward gate.outside rather than searching interior walled street nodes.
        let outside = (88_800, 154_500, -3_500);
        let inside_nw = (81_000, 151_000, -3_500);
        let entry_seg = next_geodata_segment_target(outside, inside_nw);
        let d_out_before = flat_dist(88_800.0, 154_500.0, 81_599.0, 153_018.0);
        let d_out_after = flat_dist(f64::from(entry_seg.0), f64::from(entry_seg.1), 81_599.0, 153_018.0);
        assert!(
            d_out_after < d_out_before && entry_seg.0 > 86_000,
            "exterior entry approach must progress toward nw gate.outside (got {entry_seg:?})"
        );
        assert_ne!(
            (entry_seg.0, entry_seg.1),
            (85_832, 153_208),
            "must not route outside bot through interior town node"
        );

        // Positive control: short intra-town target returns goal unchanged.
        let near_goal = (82_200, 148_100, -3_466);
        assert_eq!(next_geodata_segment_target(giran_sq, near_goal), near_goal);
    }

    #[test]
    fn segmented_geodata_results_append_goal_and_backoff_non_progressing() {
        let mut living = LivingWorld::default();
        living.last_tick_ms = 10_000;
        let (idx, bytes) =
            crate::game_server::geodata::NativeGeodata::test_region_with_wall_block(-200, 200, 900, 900);
        let region = Arc::new(l2_geodata_core::RegionData::new(idx, bytes).unwrap());
        let mut gw = l2_geodata_core::GeodataWorld::new();
        gw.register_shared_region(20, 18, region).unwrap();
        living.tick_geo_world = Some(gw);
        living.tick_geo_loaded.insert((20, 18));
        living.available_geo_regions.insert((20, 18));
        let (res_tx, res_rx) = std::sync::mpsc::channel::<GeodataResult>();
        living.geodata_rx = Some(res_rx);

        let mut bot = cold_progress_bot(40, 40.0, 100.0, 10.0);
        bot.id = 1;
        bot.phase = "hot".to_string();
        bot.activity = "hunting".to_string();
        bot.loc_x = 700;
        bot.loc_y = 900;
        bot.loc_z = -200;
        let goal = (5_000, 900, -200);
        bot.target_x = goal.0;
        bot.target_y = goal.1;
        bot.target_z = goal.2;
        living.bots.push(bot);
        living.by_id.insert(1, 0);

        // 1. Non-empty segmented route appends final goal after intermediate waypoints.
        res_tx
            .send(GeodataResult {
                target: GeodataTarget::Bot { bot_id: 1, goal },
                route: Some(vec![(750, 900, -200), (800, 900, -200)]),
                missing_regions: Vec::new(),
                segment_to: Some((800, 900, -200)),
                snap_epoch: 0,
            })
            .unwrap();
        living.drain_geodata_results();
        assert_eq!((living.bots[0].target_x, living.bots[0].target_y), (750, 900));
        assert_eq!(living.bots[0].route, vec![(800, 900, -200), goal]);
        assert!(!living.geo_failed_until.contains_key(&1));

        // 2. Empty segmented route with clear straight segment targets segment_to and queues goal.
        living.bots[0].route = vec![goal];
        living.bots[0].move_ends_ms = 10_000;
        res_tx
            .send(GeodataResult {
                target: GeodataTarget::Bot { bot_id: 1, goal },
                route: Some(vec![]),
                missing_regions: Vec::new(),
                segment_to: Some((800, 900, -200)),
                snap_epoch: 0,
            })
            .unwrap();
        living.drain_geodata_results();
        assert_eq!((living.bots[0].target_x, living.bots[0].target_y), (800, 900));
        assert_eq!(living.bots[0].route, vec![goal]);
        assert!(living.bots[0].move_ends_ms > 10_000);

        // 3. Non-progressing segmented result ([cur] within 48u of cur) triggers backoff.
        living.bots[0].route = vec![goal];
        living.bots[0].move_ends_ms = 10_000;
        res_tx
            .send(GeodataResult {
                target: GeodataTarget::Bot { bot_id: 1, goal },
                route: Some(vec![(710, 900, -200)]),
                missing_regions: Vec::new(),
                segment_to: Some((710, 900, -200)),
                snap_epoch: 0,
            })
            .unwrap();
        living.drain_geodata_results();
        assert!(
            living.geo_failed_until.contains_key(&1),
            "non-progressing segmented route [cur] must apply backoff"
        );
        assert_eq!(living.bots[0].move_ends_ms, 10_000);

        // 4. Non-progressing empty segmented result (segment_to within 48u of cur) triggers backoff.
        living.geo_failed_until.remove(&1);
        living.bots[0].target_x = goal.0;
        living.bots[0].target_y = goal.1;
        living.bots[0].route.clear();
        living.bots[0].move_ends_ms = 10_000;
        res_tx
            .send(GeodataResult {
                target: GeodataTarget::Bot { bot_id: 1, goal },
                route: Some(vec![]),
                missing_regions: Vec::new(),
                segment_to: Some((716, 900, -200)),
                snap_epoch: 0,
            })
            .unwrap();
        living.drain_geodata_results();
        assert!(
            living.geo_failed_until.contains_key(&1),
            "non-progressing empty segmented route must apply backoff"
        );
        assert_eq!(living.bots[0].move_ends_ms, 10_000);

        // 5. Snapped gate.passage outside unsnapped GATE_PASSAGE_REACHED (80u)
        //    with synthetic loaded Giran region (22, 22) advances strictly to gate.outside
        //    on non_progressing instead of stranding.
        let (g_idx, g_bytes) = crate::game_server::geodata::NativeGeodata::test_region_with_wall_block(
            -3_528, -2_000, 82_500, 148_000,
        );
        let g_region = Arc::new(l2_geodata_core::RegionData::new(g_idx, g_bytes).unwrap());
        living
            .tick_geo_world
            .as_mut()
            .unwrap()
            .register_shared_region(22, 22, g_region)
            .unwrap();
        living.tick_geo_loaded.insert((22, 22));
        living.available_geo_regions.insert((22, 22));
        let mut gate_bot = cold_progress_bot(40, 40.0, 100.0, 10.0);
        gate_bot.id = 2;
        gate_bot.phase = "hot".to_string();
        gate_bot.activity = "hunting".to_string();
        // Giran NW gate: inside=(81599, 152634), passage=(81599, 152826), outside=(81599, 153018).
        gate_bot.loc_x = 81_599;
        gate_bot.loc_y = 152_733;
        gate_bot.loc_z = -3_528;
        let far_nw = (81_599, 165_000, -3_528);
        gate_bot.target_x = far_nw.0;
        gate_bot.target_y = far_nw.1;
        gate_bot.target_z = far_nw.2;
        living.bots.push(gate_bot);
        living.by_id.insert(2, 1);
        res_tx
            .send(GeodataResult {
                target: GeodataTarget::Bot { bot_id: 2, goal: far_nw },
                route: Some(vec![]),
                missing_regions: Vec::new(),
                segment_to: Some((81_599, 152_745, -3_528)), // <=48u from cur -> non_progressing
                snap_epoch: 0,
            })
            .unwrap();
        living.drain_geodata_results();
        assert!(
            !living.geo_failed_until.contains_key(&2),
            "snapped gate.passage must advance to gate.outside instead of backing off"
        );
        assert_eq!(
            (living.bots[1].target_x, living.bots[1].target_y),
            (81_599, 153_018),
            "must advance strictly to Giran NW gate.outside"
        );
        assert_eq!(living.bots[1].route, vec![far_nw]);
        assert!(living.bots[1].move_ends_ms > 10_000);

        // 5b. NeedsRegion on snapped gate advancement holds WITHOUT backoff or wiping goal.
        living.tick_geo_loaded.remove(&(22, 22));
        living.bots[1].target_x = far_nw.0;
        living.bots[1].target_y = far_nw.1;
        living.bots[1].route.clear();
        living.bots[1].move_ends_ms = 20_000;
        res_tx
            .send(GeodataResult {
                target: GeodataTarget::Bot { bot_id: 2, goal: far_nw },
                route: Some(vec![]),
                missing_regions: Vec::new(),
                segment_to: Some((81_599, 152_745, -3_528)),
                snap_epoch: 0,
            })
            .unwrap();
        living.drain_geodata_results();
        assert!(
            !living.geo_failed_until.contains_key(&2),
            "NeedsRegion on gate advance must not trigger backoff"
        );
        assert_eq!((living.bots[1].target_x, living.bots[1].target_y), (far_nw.0, far_nw.1));
        assert_eq!(living.bots[1].move_ends_ms, 10_000);

        // 5c. Blocked negative control: wall at gate.outside (81599, 153018) triggers backoff.
        let (bw_idx, bw_bytes) = crate::game_server::geodata::NativeGeodata::test_region_with_wall_block(
            -3_528, -2_000, 81_599, 153_018,
        );
        let bw_region = Arc::new(l2_geodata_core::RegionData::new(bw_idx, bw_bytes).unwrap());
        living
            .tick_geo_world
            .as_mut()
            .unwrap()
            .register_shared_region(22, 22, bw_region)
            .unwrap();
        living.tick_geo_loaded.insert((22, 22));
        living.bots[1].target_x = far_nw.0;
        living.bots[1].target_y = far_nw.1;
        living.bots[1].route.clear();
        living.bots[1].move_ends_ms = 20_000;
        res_tx
            .send(GeodataResult {
                target: GeodataTarget::Bot { bot_id: 2, goal: far_nw },
                route: Some(vec![]),
                missing_regions: Vec::new(),
                segment_to: Some((81_599, 152_745, -3_528)),
                snap_epoch: 0,
            })
            .unwrap();
        living.drain_geodata_results();
        assert!(living.geo_failed_until.contains_key(&2), "blocked gate.outside must apply backoff");

        // 5d. Non-empty single-waypoint segmented route (pts.len() == 1) uses the
        //     shared helper and advances strictly to gate.outside when clear.
        living
            .tick_geo_world
            .as_mut()
            .unwrap()
            .register_shared_region(
                22,
                22,
                Arc::new(l2_geodata_core::RegionData::new(
                    crate::game_server::geodata::NativeGeodata::test_region_with_wall_block(
                        -3_528, -2_000, 82_500, 148_000,
                    )
                    .0,
                    crate::game_server::geodata::NativeGeodata::test_region_with_wall_block(
                        -3_528, -2_000, 82_500, 148_000,
                    )
                    .1,
                )
                .unwrap()),
            )
            .unwrap();
        living.geo_failed_until.remove(&2);
        living.bots[1].target_x = far_nw.0;
        living.bots[1].target_y = far_nw.1;
        living.bots[1].route.clear();
        living.bots[1].move_ends_ms = 10_000;
        res_tx
            .send(GeodataResult {
                target: GeodataTarget::Bot { bot_id: 2, goal: far_nw },
                route: Some(vec![(81_599, 152_745, -3_528)]),
                missing_regions: Vec::new(),
                segment_to: Some((81_599, 152_745, -3_528)),
                snap_epoch: 0,
            })
            .unwrap();
        living.drain_geodata_results();
        assert!(!living.geo_failed_until.contains_key(&2));
        assert_eq!((living.bots[1].target_x, living.bots[1].target_y), (81_599, 153_018));
        assert_eq!(living.bots[1].route, vec![far_nw]);
        assert!(living.bots[1].move_ends_ms > 10_000);

        // 6. Stale pre-snap GeodataResult (snap_epoch mismatch) is discarded without
        //    backing off or wiping post-snap target; matching epoch positive control applies.
        living.geo_failed_until.remove(&2);
        living.bots[1].geo_snap_epoch = 1;
        living.bots[1].target_x = far_nw.0;
        living.bots[1].target_y = far_nw.1;
        living.bots[1].route.clear();
        res_tx
            .send(GeodataResult {
                target: GeodataTarget::Bot { bot_id: 2, goal: far_nw },
                route: None,
                missing_regions: Vec::new(),
                segment_to: None,
                snap_epoch: 0,
            })
            .unwrap();
        living.drain_geodata_results();
        assert!(!living.geo_failed_until.contains_key(&2), "stale pre-snap failure must be discarded");
        assert_eq!((living.bots[1].target_x, living.bots[1].target_y), (far_nw.0, far_nw.1));
        res_tx
            .send(GeodataResult {
                target: GeodataTarget::Bot { bot_id: 2, goal: far_nw },
                route: None,
                missing_regions: Vec::new(),
                segment_to: None,
                snap_epoch: 1,
            })
            .unwrap();
        living.drain_geodata_results();
        assert!(living.geo_failed_until.contains_key(&2), "positive control: matching epoch failure must apply backoff");
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn cold_hunter_spot_sync_and_merchant_market_town_migration_work() {
        let (dir, store, world) = temp_dir("market-town-sync");
        let spots = vec![
            BotSpot {
                key: "ti_low".to_string(),
                x: -84_108,
                y: 244_604,
                z: -3_728,
                npc_id: 20_001,
                npc_name: "Gremlin".to_string(),
                npc_level: 3.0,
                npc_exp: 100.0,
                npc_sp: 10.0,
                npc_max_hp: 50.0,
            },
            BotSpot {
                key: "dion_mid".to_string(),
                x: 15_631,
                y: 142_885,
                z: -2_704,
                npc_id: 20_040,
                npc_name: "Monster Eye".to_string(),
                npc_level: 25.0,
                npc_exp: 600.0,
                npc_sp: 40.0,
                npc_max_hp: 400.0,
            },
            BotSpot {
                key: "giran_high".to_string(),
                x: 83_396,
                y: 147_904,
                z: -3_400,
                npc_id: 20_550,
                npc_name: "Breka Orc".to_string(),
                npc_level: 45.0,
                npc_exp: 1_500.0,
                npc_sp: 100.0,
                npc_max_hp: 1_200.0,
            },
        ];
        let now = 1_700_000_000_000i64;
        let mut reg = ShopPlacesRegistry::new();

        // Spawn Lv 5 hunter -> stays at low-level Talking Island spot.
        let low_h = make_bot_with_class(
            &world, &spots, &store, 1, "human", 1, Some(5), now, 78, Some(0), Some(&mut reg), None,
        )
        .expect("low hunter");
        assert_eq!(low_h.activity, "hunting");
        assert_eq!((low_h.loc_x, low_h.loc_y), (-84_108, 244_604));
        assert_eq!(low_h.current_region, "Talking Island");

        // Spawn Lv 25 hunter -> synced directly to mainland Dion spot.
        let mid_h = make_bot_with_class(
            &world, &spots, &store, 2, "human", 2, Some(25), now, 78, Some(0), Some(&mut reg), None,
        )
        .expect("mid hunter");
        assert_eq!(mid_h.activity, "hunting");
        assert_eq!((mid_h.loc_x, mid_h.loc_y), (15_631, 142_885));
        assert_eq!(mid_h.current_region, "Dion");

        // Spawn Lv 45 hunter -> synced directly to mainland Giran spot.
        let high_h = make_bot_with_class(
            &world, &spots, &store, 4, "human", 4, Some(45), now, 78, Some(0), Some(&mut reg), None,
        )
        .expect("high hunter");
        assert_eq!(high_h.activity, "hunting");
        assert_eq!((high_h.loc_x, high_h.loc_y), (83_396, 147_904));
        assert_eq!(high_h.current_region, "Giran");

        // Spawn Lv 45 merchant (seq=12, non-dwarf -> merchant) -> Giran Plaza stall area.
        let m45 = make_bot_with_class(
            &world, &spots, &store, 12, "human", 12, Some(45), now, 78, Some(0), Some(&mut reg), None,
        )
        .expect("lv45 merchant");
        assert_eq!(m45.activity, "merchant");
        assert_eq!(m45.town, "Giran");
        assert_eq!(m45.current_region, "Giran");
        assert!(is_stall_area("Giran", f64::from(m45.loc_x), f64::from(m45.loc_y)));

        // Restored hunter keeps its seeded coordinates even when living.spots
        // contains a matching mainland Dion mob (non-vacuous negative control).
        let mut restore_world = LoadedWorldData::minimal_builtin();
        restore_world.add_test_npc(
            crate::data_loader::NpcTemplate {
                self_id: 20_040,
                display_id: None,
                kind: "Monster".to_string(),
                name: "DionTestMob".to_string(),
                title: String::new(),
                level: 25,
                hostile: true,
                raid_boss: false,
                base_str: 40,
                base_dex: 30,
                base_con: 43,
                base_int: 21,
                base_wit: 20,
                base_men: 10,
                p_atk: 9.0,
                p_atk_rnd: 30.0,
                p_def: 39.0,
                m_atk: 3.0,
                m_def: 32.0,
                accur: 4.75,
                evasion: 0.0,
                crit: 40.0,
                atk_spd: 278,
                cast_spd: 253,
                atk_radius: 40,
                walk_spd: 22,
                run_spd: 55,
                max_hp: 400.0,
                max_mp: 44.0,
                rev_hp: 3.16,
                rev_mp: 0.91,
                corpse_time_ms: 1000,
                radius: 10.0,
                size: 15.0,
                weapon: 0,
                shield: 0,
                armor: 0,
                reuse_time: 0,
                exp: 600.0,
                sp: 40,
                strong_type_max_hp_mul: 1.0,
                strong_type_skill_ids: Vec::new(),
                race: String::new(),
                undead: false,
                passive_damage_modifiers: Default::default(),
                passive_abnormal_mods: Default::default(),
            },
            crate::data_loader::NpcSpawnArea {
                self_id: "dion_restore_test".to_string(),
                bounds: vec![crate::data_loader::NpcTerritoryBound {
                    loc_x: 15_631,
                    loc_y: 142_885,
                    min_z: -2_704,
                    max_z: -2_704,
                }],
                spawns: vec![crate::data_loader::NpcSpawnDef {
                    self_id: 20_040,
                    name: "DionTestMob".to_string(),
                    coords: vec![crate::data_loader::NpcSpawnCoord {
                        loc_x: 15_631,
                        loc_y: 142_885,
                        loc_z: -2_704,
                        head: 0,
                    }],
                    total: 1,
                    respawn_sec: 1,
                    bias_sec: 0,
                    period: crate::data_loader::SpawnPeriod::Always,
                }],
            },
        );
        let mut restored_row = bot_life_row(&mid_h, now);
        restored_row.spot_id = None;
        restored_row.loc_x = -84_108;
        restored_row.loc_y = 244_604;
        restored_row.loc_z = -3_728;
        restored_row.current_region = Some("Talking Island".to_string());
        store.lock().unwrap().upsert_bot_life_states(&[restored_row.clone()]).unwrap();
        // Isolate coord-only WHERE guard: classId/level/exp/sp now match characters;
        // mutate only loc_x, then loc_y, then loc_z individually.
        for (dx, dy, dz) in [(10, 0, 0), (10, 20, 0), (10, 20, -15)] {
            let mut moved = restored_row.clone();
            moved.loc_x = -84_108 + dx;
            moved.loc_y = 244_604 + dy;
            moved.loc_z = -3_728 + dz;
            store.lock().unwrap().upsert_bot_life_states(&[moved]).unwrap();
            let ch = store.lock().unwrap().character_by_id(mid_h.id).unwrap();
            assert_eq!(
                (ch.loc_x, ch.loc_y, ch.loc_z),
                (-84_108 + dx, 244_604 + dy, -3_728 + dz),
                "upsert must mirror coord-only changes into characters"
            );
        }
        store.lock().unwrap().upsert_bot_life_states(&[restored_row]).unwrap();
        let mut living = LivingWorld::default();
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = true;
        cfg.bot_population.starter_bots_per_race = 0;
        cfg.clan_simulation.enabled = false;
        cfg.sieges.enabled = false;
        living.initialize(&restore_world, &cfg, &store, now);
        assert!(!living.spots.is_empty(), "non-vacuous restore check requires populated spots");
        let restored = living.bots.iter().find(|b| b.id == mid_h.id).expect("restored bot");
        assert!(
            restored.spot_id.contains("20040"),
            "apply_spot must have assigned DionTestMob spot (got {:?})",
            restored.spot_id
        );
        assert_eq!((restored.spot_x, restored.spot_y), (15_631, 142_885));
        assert_eq!((restored.loc_x, restored.loc_y), (-84_108, 244_604), "initialize must never teleport restored bots");

        // Lv 45 station-trader merchant (seq=15 -> seat 3 "Dion") persists storeTown
        // and survives migrate_cold_merchants_to_market_towns without eviction to Giran.
        let st_dwarf = make_bot_with_class(
            &world, &spots, &store, 15, "dwarf", 15, Some(45), now, 78, Some(53), Some(&mut reg), None,
        )
        .expect("lv45 station trader");
        assert_eq!(st_dwarf.activity, "merchant");
        assert_eq!(st_dwarf.town, "Dion");
        assert_eq!(held_store_town(&st_dwarf), Some("Dion"));
        let st_id = st_dwarf.id;
        living.add_bot(st_dwarf);
        living.migrate_cold_merchants_to_market_towns(now);
        let st_after = living.bots.iter().find(|b| b.id == st_id).unwrap();
        assert_eq!(st_after.town, "Dion", "station trader must stay in held storeTown");

        // Cold merchant migration: starter village -> Gludio (id=999_001, %100=1 < 15) -> Giran (Lv 45).
        let mut m = m45;
        m.id = 999_001;
        m.account = "headless-account-mig-1".to_string();
        m.name = "headless-char-mig-1".to_string();
        m.level = 10;
        m.town = "Talking Island".to_string();
        m.current_region = "Talking Island".to_string();
        m.loc_x = -84_700;
        m.loc_y = 244_200;
        m.loc_z = -3_730;
        living.add_bot(m);
        living.migrate_cold_merchants_to_market_towns(now);
        let after_lv10 = living.bots.iter().find(|b| b.id == 999_001).unwrap();
        assert_eq!(after_lv10.town, "Talking Island", "Lv 10 merchant stays in starter village");

        let idx = *living.by_id.get(&999_001).unwrap();
        living.bots[idx].level = 25;
        living.migrate_cold_merchants_to_market_towns(now + 1_000);
        assert_eq!(living.bots[idx].town, "Gludio", "id=999_001 Lv 25 merchant maps deterministically to Gludio");
        assert_eq!(living.bots[idx].current_region, "Gludio");
        assert!(is_stall_area("Gludio", f64::from(living.bots[idx].loc_x), f64::from(living.bots[idx].loc_y)));

        // Negative controls for migration guards: hot, dead, and non-merchant skip migration.
        living.bots[idx].level = 45;
        living.bots[idx].phase = "hot".to_string();
        living.migrate_cold_merchants_to_market_towns(now + 1_500);
        assert_eq!(living.bots[idx].town, "Gludio", "hot merchant must not be migrated");
        living.bots[idx].phase = "cold".to_string();
        living.bots[idx].dead = true;
        living.migrate_cold_merchants_to_market_towns(now + 1_600);
        assert_eq!(living.bots[idx].town, "Gludio", "dead merchant must not be migrated");
        living.bots[idx].dead = false;
        living.bots[idx].activity = "hunting".to_string();
        living.migrate_cold_merchants_to_market_towns(now + 1_700);
        assert_eq!(living.bots[idx].town, "Gludio", "non-merchant must not be migrated");
        living.bots[idx].activity = "merchant".to_string();

        living.migrate_cold_merchants_to_market_towns(now + 2_000);
        assert_eq!(living.bots[idx].town, "Giran", "Lv 45 merchant must migrate to Giran");
        assert_eq!(living.bots[idx].current_region, "Giran");
        assert!(is_stall_area("Giran", f64::from(living.bots[idx].loc_x), f64::from(living.bots[idx].loc_y)));

        // Karma merchant moves strictly to Floran Village (never guarded towns).
        living.bots[idx].karma = 100;
        living.migrate_cold_merchants_to_market_towns(now + 3_000);
        assert_eq!(living.bots[idx].town, "Floran Village", "karma merchant must relocate to Floran Village");

        // Cold karma hunter must not be teleported by sync_bot_spot_location.
        let mut kh = high_h;
        kh.karma = 100;
        kh.loc_x = 17_144;
        kh.loc_y = 170_156;
        kh.loc_z = -3_504;
        kh.current_region = "Floran Village".to_string();
        kh.town = "Floran Village".to_string();
        sync_bot_spot_location(&mut kh, &spots[2], true);
        assert_eq!((kh.loc_x, kh.loc_y), (17_144, 170_156), "karma hunter must not teleport away from Floran");
        // Positive control on the same fixture: clearing karma allows cold spot relocation.
        kh.karma = 0;
        sync_bot_spot_location(&mut kh, &spots[2], true);
        assert_eq!((kh.loc_x, kh.loc_y), (spots[2].x, spots[2].y));

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn pick_spot_prefers_mainland_for_lv20_plus_and_falls_back() {
        let starter = BotSpot {
            key: "starter_25".to_string(),
            x: -84_108,
            y: 244_604,
            z: -3_728,
            npc_id: 20_001,
            npc_name: "StarterMob".to_string(),
            npc_level: 25.0,
            npc_exp: 100.0,
            npc_sp: 10.0,
            npc_max_hp: 200.0,
        };
        let mainland = BotSpot {
            key: "dion_25".to_string(),
            x: 15_631,
            y: 142_885,
            z: -2_704,
            npc_id: 20_002,
            npc_name: "DionMob".to_string(),
            npc_level: 25.0,
            npc_exp: 100.0,
            npc_sp: 10.0,
            npc_max_hp: 200.0,
        };
        let both = [starter.clone(), mainland.clone()];
        for salt in 0..32u64 {
            assert_eq!(pick_spot(&both, 25, salt).unwrap().key, "dion_25");
        }
        let starter_40 = BotSpot {
            key: "starter_40".to_string(),
            npc_level: 40.0,
            ..starter.clone()
        };
        let mainland_40 = BotSpot {
            key: "dion_40".to_string(),
            npc_level: 40.0,
            ..mainland.clone()
        };
        let both_40 = [starter_40, mainland_40];
        for salt in 0..32u64 {
            assert_eq!(pick_spot(&both_40, 40, salt + 100).unwrap().key, "dion_40");
        }
        // Fallback when only starter-village spots exist in band.
        assert_eq!(pick_spot(&[starter.clone()], 25, 0).unwrap().key, "starter_25");
        // Under Lv 20, starter spots remain eligible.
        let low_starter = BotSpot {
            npc_level: 5.0,
            ..starter
        };
        let low_mainland = BotSpot {
            npc_level: 5.0,
            ..mainland
        };
        let saw_starter = (0..32u64).any(|s| pick_spot(&[low_starter.clone(), low_mainland.clone()], 5, s).unwrap().key == "starter_25");
        assert!(saw_starter, "Lv < 20 bots should remain eligible for starter spots");
    }

    #[test]
    fn native_afk_craft_and_visitor_orchestration_controls() {
        struct DropDir(std::path::PathBuf);
        impl Drop for DropDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = std::env::temp_dir().join(format!(
            "l2-native-shops-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _guard = DropDir(dir.clone());
        std::fs::create_dir_all(&dir).unwrap();
        let (ws, _) = WorldStore::open(&dir.join("nodel2.sqlite")).unwrap();
        let store = Arc::new(Mutex::new(ws));
        let mut world = LoadedWorldData::minimal_builtin();
        world.recipes_by_id.insert(
            79,
            l2_items_core::recipe_items::RecipeEntry {
                recipe_type: "dwarven",
                recipe_id: 79,
                recipe_item_id: 2175,
                level: 2,
                materials: Vec::new(),
                product_id: 352,
                product_count: 1,
                npc_fee: Vec::new(),
                mp_cost: 60,
                success_rate: 100,
            },
        );
        let spots = vec![BotSpot {
            key: "dion_spot".to_string(),
            x: 15_631,
            y: 142_885,
            z: -2_704,
            npc_id: 20_040,
            npc_name: "DionMob".to_string(),
            npc_level: 25.0,
            npc_exp: 100.0,
            npc_sp: 10.0,
            npc_max_hp: 200.0,
        }];
        let now = 1_700_000_000_000i64;
        let mut living = LivingWorld::default();
        living.spots = spots.clone();
        for seq in 0..20u64 {
            let class_id = if seq == 0 {
                56
            } else if seq % 4 == 0 {
                53
            } else {
                0
            };
            let lv = if seq % 3 == 0 { 45 } else { 25 };
            let mut b = make_bot_with_class(
                &world,
                &spots,
                &store,
                seq,
                if seq % 4 == 0 { "dwarf" } else { "human" },
                seq,
                Some(lv),
                now,
                78,
                Some(class_id),
                Some(&mut living.shop_places),
                None,
            )
            .expect("seeded test bot");
            b.activity = "hunting".to_string();
            b.merchant_title = None;
            b.afk_shop = None;
            b.adena = 500_000;
            store
                .lock()
                .unwrap()
                .upsert_bot_life_states(&[bot_life_row(&b, now)])
                .unwrap();
            living.add_bot(b);
        }

        // Negative control: disabled bot_population opens nothing.
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = false;
        living.ensure_bot_afk_trade_shops(&world, &cfg, &store, now);
        living.ensure_bot_craft_shops(&world, &cfg, now);
        living.ensure_plaza_visitors(&cfg, now);
        assert!(store.lock().unwrap().load_active_afk_trade_shops().unwrap().is_empty());
        assert!(!living.bots.iter().any(has_open_craft_shop));
        assert!(!living.bots.iter().any(|b| b.activity == "shopping"));

        // Positive control: enabled bot_population opens persisted sell+buy shops,
        // a Giran craftShop workshop for the Artisan, and Giran plaza visitors.
        cfg.bot_population.enabled = true;
        living.ensure_bot_afk_trade_shops(&world, &cfg, &store, now + 1_000);
        living.ensure_bot_craft_shops(&world, &cfg, now + 1_000);
        living.ensure_plaza_visitors(&cfg, now + 1_000);
        let persisted = store.lock().unwrap().load_active_afk_trade_shops().unwrap();
        assert!(persisted.iter().any(|s| s.store_type == 1), "must open persisted sell shop");
        assert!(persisted.iter().any(|s| s.store_type == 3), "must open persisted buy shop");
        assert!(
            living.bots.iter().any(|b| has_open_craft_shop(b) && b.town == "Giran"),
            "must open Giran craftShop for Dwarf Artisan"
        );
        assert!(
            living.bots.iter().any(|b| b.activity == "shopping" && b.town == "Giran"),
            "must maintain Giran shopping visitors"
        );

        // Regression test: an unpersisted merchant (missing from bot_life_state)
        // failing open_bot_afk_trade_shop must NOT leak its bot:{id} plaza slot and
        // must enter backoff so subsequent ticks do not spin on it.
        let m1 = make_bot_with_class(
            &world,
            &spots,
            &store,
            120,
            "human",
            120,
            Some(45),
            now + 2_000,
            78,
            Some(0),
            Some(&mut living.shop_places),
            None,
        )
        .expect("unpersisted merchant 1");
        assert_eq!(m1.activity, "merchant", "seq=120 human must spawn as merchant");
        let m1_id = m1.id;
        let (m1_x, m1_y) = (m1.loc_x, m1.loc_y);
        let m1_town = m1.town.clone();
        let m1_snapshot = m1.clone();
        living.add_bot(m1);
        living.ensure_bot_afk_trade_shops(&world, &cfg, &store, now + 2_000);
        let m1_after_fail = living.bots.iter().find(|b| b.id == m1_id).unwrap();
        assert!(
            m1_after_fail.afk_shop.is_none(),
            "unpersisted merchant must fail open_bot_afk_trade_shop cleanly"
        );
        assert!(
            m1_after_fail.afk_shop_backoff_until_ms > now + 2_000,
            "failed open_bot_afk_trade_shop must set retry backoff on m1"
        );
        // Slot retention assertion: while bot:{m1_id} is held, a new slot stays >= 40 away.
        let probe = living
            .shop_places
            .take(&m1_town, "probe:m1-guard")
            .expect("free slot in m1 town");
        let probe_dist = flat_dist(
            f64::from(m1_x),
            f64::from(m1_y),
            f64::from(probe.loc_x),
            f64::from(probe.loc_y),
        );
        assert!(
            probe_dist >= 40.0,
            "m1 slot leaked after failed open_bot_afk_trade_shop (probe_dist={probe_dist})"
        );
        living.shop_places.release("probe:m1-guard");
        // Positive control for the slot check: releasing bot:{m1_id} frees the exact cell
        // (< 40.0), proving the guard above actually depended on bot:{m1_id} remaining held.
        let m1_held_key = format!("bot:{m1_id}");
        living.shop_places.release(&m1_held_key);
        let freed = living
            .shop_places
            .take(&m1_town, "probe:after-release")
            .expect("slot after releasing m1");
        let freed_dist = flat_dist(
            f64::from(m1_x),
            f64::from(m1_y),
            f64::from(freed.loc_x),
            f64::from(freed.loc_y),
        );
        assert!(
            freed_dist < 40.0,
            "releasing bot:{m1_id} must allow reclaiming its stall (freed_dist={freed_dist})"
        );
        living.shop_places.release("probe:after-release");
        living
            .shop_places
            .occupy(&m1_held_key, &m1_town, f64::from(m1_x), f64::from(m1_y));
        // Positive control for retry: persisting m1 and clearing backoff lets it open cleanly.
        store
            .lock()
            .unwrap()
            .upsert_bot_life_states(&[bot_life_row(&m1_snapshot, now + 2_100)])
            .unwrap();
        if let Some(b) = living.bots.iter_mut().find(|b| b.id == m1_id) {
            b.afk_shop_backoff_until_ms = 0;
        }
        living.ensure_bot_afk_trade_shops(&world, &cfg, &store, now + 2_100);
        assert!(
            living.bots.iter().find(|b| b.id == m1_id).unwrap().afk_shop.is_some(),
            "persisted m1 must open AFK shop once backoff clears"
        );

        // Regression test: active non-'shop' ('sell_ad') row enters long backoff
        // without starving another eligible merchant in the same call.
        let ad_bot = make_bot_with_class(
            &world,
            &spots,
            &store,
            132,
            "human",
            132,
            Some(45),
            now + 3_000,
            78,
            Some(0),
            Some(&mut living.shop_places),
            None,
        )
        .expect("sell_ad bot");
        let ad_bot_id = ad_bot.id;
        store
            .lock()
            .unwrap()
            .upsert_bot_life_states(&[bot_life_row(&ad_bot, now + 3_000)])
            .unwrap();
        {
            let conn = rusqlite::Connection::open(dir.join("nodel2.sqlite")).unwrap();
            conn.execute(
                "INSERT INTO afk_trade_shops (ownerId, storeType, status, title, town, locX, locY, locZ, head, appearanceJson, packageSale, escrowAdena, revision, createdAt, updatedAt, kind, expiresAt)
                 VALUES (?1, 1, 'active', 'AdRow', 'Giran', 81920, 148000, -3466, 0, '{}', 0, 0, 1, ?2, ?2, 'sell_ad', 0)",
                rusqlite::params![ad_bot_id, now + 3_000],
            )
            .unwrap();
        }
        living.add_bot(ad_bot);
        living.ensure_bot_afk_trade_shops(&world, &cfg, &store, now + 3_000);
        let ad_after = living.bots.iter().find(|b| b.id == ad_bot_id).unwrap();
        assert!(ad_after.afk_shop.is_none());
        assert!(
            ad_after.afk_shop_backoff_until_ms >= now + 3_000 + 300_000,
            "active non-'shop' owner must receive 300s backoff"
        );
    }

    #[test]
    fn newly_spawned_bots_open_afk_shops_before_persist_flush_and_missing_owner_rejected() {
        struct DropDir(std::path::PathBuf);
        impl Drop for DropDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = std::env::temp_dir().join(format!(
            "l2-afk-spawn-race-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _dir_guard = DropDir(dir.clone());
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("nodel2.sqlite");
        let (ws, _) = WorldStore::open(&db_path).unwrap();
        let store = Arc::new(Mutex::new(ws));
        let world = LoadedWorldData::minimal_builtin();
        let spots = vec![BotSpot {
            key: "giran_spot".to_string(),
            x: 81_920,
            y: 148_000,
            z: -3_466,
            npc_id: 20_040,
            npc_name: "GiranMob".to_string(),
            npc_level: 45.0,
            npc_exp: 100.0,
            npc_sp: 10.0,
            npc_max_hp: 200.0,
        }];
        let now = 1_700_000_000_000i64;
        let mut living = LivingWorld::default();
        living.spots = spots;
        living.next_persist_ms = i64::MAX;

        // Queue freshly spawned merchants without running the periodic 15s persist flush.
        for &seq in &[120u64, 132u64] {
            living.pending_spawns.push(PendingSpawn {
                seq,
                region: "human",
                local_index: seq,
                level_hint: Some(45),
                class_id_override: Some(0),
            });
        }
        living.drain_pending_spawns(&world, &store, now, 78);
        assert_eq!(living.bots.len(), 2);
        let spawned_ids: Vec<i64> = living.bots.iter().map(|b| b.id).collect();
        for bot in &living.bots {
            assert_eq!(bot.activity, "merchant", "seq={} must spawn as merchant", bot.id);
        }

        // Positive control 1: bot_life_state rows are persisted immediately on spawn,
        // before next_persist_ms fires.
        let persisted_life = store.lock().unwrap().load_bot_life_states();
        for &id in &spawned_ids {
            assert!(
                persisted_life.iter().any(|r| r.character_id == id),
                "newly spawned bot {id} must have a bot_life_state row immediately"
            );
        }

        // Positive control 2: ensure_bot_afk_trade_shops opens & persists AFK shops
        // immediately on those newly spawned merchants with zero backoff errors.
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = true;
        living.ensure_bot_afk_trade_shops(&world, &cfg, &store, now + 5_000);
        let active_shops = store.lock().unwrap().load_active_afk_trade_shops().unwrap();
        for &id in &spawned_ids {
            let bot = living.bots.iter().find(|b| b.id == id).unwrap();
            assert!(
                bot.afk_shop.is_some(),
                "newly spawned merchant {id} must open AFK shop before periodic persist flush"
            );
            assert_eq!(bot.afk_shop_backoff_until_ms, 0);
            let shop_id = bot.afk_shop.as_ref().unwrap().shop_id;
            assert!(
                active_shops
                    .iter()
                    .any(|s| s.id == shop_id && s.owner_id == id && !s.lines.is_empty()),
                "persisted AFK shop {shop_id} for bot {id} must exist with lines"
            );
        }

        // Negative control: a genuinely deleted character (and a nonexistent owner id)
        // must still be rejected cleanly without panic or partial shop rows.
        living.pending_spawns.push(PendingSpawn {
            seq: 144,
            region: "human",
            local_index: 144,
            level_hint: Some(45),
            class_id_override: Some(0),
        });
        living.drain_pending_spawns(&world, &store, now + 5_500, 78);
        let deleted_id = living.bots.last().unwrap().id;
        assert_eq!(living.bots.last().unwrap().activity, "merchant");
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute("PRAGMA foreign_keys = ON", []).unwrap();
            let deleted = conn
                .execute("DELETE FROM characters WHERE id = ?1", rusqlite::params![deleted_id])
                .unwrap();
            assert_eq!(deleted, 1);
            let life_left: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM bot_life_state WHERE characterId = ?1",
                    rusqlite::params![deleted_id],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(life_left, 0, "ON DELETE CASCADE must remove bot_life_state");
        }
        living.ensure_bot_afk_trade_shops(&world, &cfg, &store, now + 6_000);
        let deleted_after = living.bots.iter().find(|b| b.id == deleted_id).unwrap();
        assert!(deleted_after.afk_shop.is_none());
        assert!(
            deleted_after.afk_shop_backoff_until_ms > now + 6_000,
            "deleted merchant must hit open_bot_afk_trade_shop error path and enter backoff"
        );
        for missing_id in [deleted_id, i64::MAX / 2] {
            let err = store
                .lock()
                .unwrap()
                .open_bot_afk_trade_shop(
                    &NewAfkTradeShopSpec {
                        owner_id: missing_id,
                        store_type: 1,
                        title: "Ghost Shop".to_string(),
                        town: "Giran".to_string(),
                        loc_x: 81_920,
                        loc_y: 148_000,
                        loc_z: -3_466,
                        head: 0,
                        package_sale: false,
                        escrow_adena: 0,
                        owner_adena_snapshot: None,
                        lines: vec![NewAfkTradeLineSpec {
                            self_id: 1463,
                            name: "Soulshot: D-Grade".to_string(),
                            count: 10,
                            price: 15,
                            enchant: 0,
                            slot: 0,
                            stackable: true,
                        }],
                    },
                    now + 6_000,
                )
                .unwrap_err();
            assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
            assert!(
                err.to_string()
                    .contains("AFK shop owner missing from characters or bot_life_state"),
                "unexpected error for missing owner {missing_id}: {err}"
            );
        }
        let shops_after = store.lock().unwrap().load_active_afk_trade_shops().unwrap();
        assert!(
            !shops_after
                .iter()
                .any(|s| s.owner_id == deleted_id || s.owner_id == i64::MAX / 2),
            "no AFK shop row may exist for deleted or nonexistent owners"
        );
    }

    #[test]
    fn tick_market_settles_persisted_afk_sell_shop_and_conserves_adena() {
        struct DropDir(std::path::PathBuf);
        impl Drop for DropDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = std::env::temp_dir().join(format!(
            "l2-afk-tick-market-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _dir_guard = DropDir(dir.clone());
        std::fs::create_dir_all(&dir).unwrap();
        let (ws, _) = WorldStore::open(&dir.join("nodel2.sqlite")).unwrap();
        let store = Arc::new(Mutex::new(ws));
        let world = LoadedWorldData::minimal_builtin();
        let spots = vec![BotSpot {
            key: "giran_spot".to_string(),
            x: 81_920,
            y: 148_000,
            z: -3_466,
            npc_id: 20_040,
            npc_name: "GiranMob".to_string(),
            npc_level: 30.0,
            npc_exp: 100.0,
            npc_sp: 10.0,
            npc_max_hp: 200.0,
        }];
        let now = 1_700_000_000_000i64;
        let mut living = LivingWorld::default();
        living.spots = spots.clone();
        let mut seller = make_bot_with_class(
            &world, &spots, &store, 1, "dwarf", 1, Some(30), now, 78, Some(53), None, None,
        )
        .expect("seller");
        let mut buyer = make_bot_with_class(
            &world, &spots, &store, 2, "human", 2, Some(30), now, 78, Some(0), None, None,
        )
        .expect("buyer");
        seller.adena = 1_000;
        buyer.adena = 50_000;
        buyer.activity = "hunting".to_string();
        buyer.merchant_title = None;
        store
            .lock()
            .unwrap()
            .upsert_bot_life_states(&[bot_life_row(&seller, now), bot_life_row(&buyer, now)])
            .unwrap();
        let opened = store
            .lock()
            .unwrap()
            .open_bot_afk_trade_shop(
                &NewAfkTradeShopSpec {
                    owner_id: seller.id,
                    store_type: 1,
                    title: "AFK Shots".to_string(),
                    town: "Giran".to_string(),
                    loc_x: 81_920,
                    loc_y: 148_000,
                    loc_z: -3_466,
                    head: 0,
                    package_sale: false,
                    escrow_adena: 0,
                    owner_adena_snapshot: None,
                    lines: vec![NewAfkTradeLineSpec {
                        self_id: 1463,
                        name: "Soulshot: D-Grade".to_string(),
                        count: 2,
                        price: 100,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    }],
                },
                now,
            )
            .unwrap();
        let line_id = opened.shop.lines[0].id;
        seller.activity = "merchant".to_string();
        seller.town = "Giran".to_string();
        seller.merchant_title = Some(opened.shop.title.clone());
        seller.afk_shop = Some(AfkBotShop {
            shop_id: opened.shop.id,
            store_type: 1,
            title: opened.shop.title.clone(),
            package_sale: false,
            escrow_adena: 0,
            revision: opened.shop.revision,
            lines: opened.shop.lines,
        });
        // Negative control: MarketListing.id stays bot.id (not afk_line_id) to avoid collisions.
        let listing = market_listing_for_bot(&world, &seller).expect("afk listing");
        assert_eq!(listing.id, seller.id);
        assert_eq!(listing.afk_line_id, Some(line_id));

        // Simulate unsaved in-memory Adena gain on buyer since last 15s persist flush.
        buyer.adena = 60_000;
        let seller_id = seller.id;
        let buyer_id = buyer.id;
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = false;
        living.add_bot(seller);
        living.add_bot(buyer);

        // Negative control: hot seller is skipped by cold tick_market.
        living.bots[0].phase = "hot".to_string();
        living.tick_market(&world, &cfg, &store, now + 100);
        assert_eq!(living.market_trades, 0);
        assert_eq!(living.bots[0].afk_shop.as_ref().unwrap().lines[0].count, 2);

        // Positive control 1: partial cold trade (count 2 -> 1, capped to max(1, 2/4)).
        living.bots[0].phase = "cold".to_string();
        living.tick_market(&world, &cfg, &store, now + 200);
        assert_eq!(living.market_trades, 1);
        assert_eq!(living.bots[0].adena, 1_100);
        assert_eq!(living.bots[1].adena, 59_900);
        assert_eq!(living.bots[0].afk_shop.as_ref().unwrap().lines[0].count, 1);
        let life_mid = store.lock().unwrap().load_bot_life_states();
        assert_eq!(life_mid.iter().find(|r| r.character_id == seller_id).unwrap().adena, 1_100);
        assert_eq!(life_mid.iter().find(|r| r.character_id == buyer_id).unwrap().adena, 59_900);

        // Positive control 2: final trade fills the shop and returns seller to hunting in both memory & SQLite.
        living.tick_market(&world, &cfg, &store, now + 300);
        assert_eq!(living.market_trades, 2);
        assert_eq!(living.bots[0].adena, 1_200);
        assert_eq!(living.bots[1].adena, 59_800);
        assert!(living.bots[0].afk_shop.is_none());
        assert_eq!(living.bots[0].activity, "hunting");
        assert!(store.lock().unwrap().load_active_afk_trade_shops().unwrap().is_empty());
        let life_end = store.lock().unwrap().load_bot_life_states();
        let seller_db = life_end.iter().find(|r| r.character_id == seller_id).unwrap();
        assert_eq!(seller_db.activity, "hunting");
        assert_eq!(seller_db.adena, 1_200);
        assert_eq!(life_end.iter().find(|r| r.character_id == buyer_id).unwrap().adena, 59_800);
    }

    #[test]
    fn boot_tick_activates_bot_siege_attacker_immediately_and_captures_before_finalize() {
        let dir = std::env::temp_dir().join(format!(
            "l2-boot-siege-regression-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        struct RmGuard(std::path::PathBuf);
        impl Drop for RmGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _rm_guard = RmGuard(dir.clone());
        let _ = std::fs::create_dir_all(&dir);
        let (mut st, _) = WorldStore::open(&dir.join("test.sqlite")).unwrap();
        let leader_id = {
            let id = st
                .create_bot_character(
                    "bot_siege_lead",
                    "SiegeLead",
                    0,
                    0,
                    0,
                    50,
                    (1_000, 1_000, -200),
                    1_000.0,
                    1_000.0,
                    500.0,
                    500.0,
                )
                .unwrap();
            let clan = st.create_clan("BootSiegeClan", id).unwrap();
            st.set_clan_level(clan.id, 4).unwrap();
            st.upsert_bot_life_states(&[BotLifeRow {
                character_id: id,
                account_name: "bot_siege_lead".to_string(),
                character_name: "SiegeLead".to_string(),
                level: 50,
                class_id: 0,
                pvp: 0,
                exp: 0,
                sp: 0,
                adena: 0,
                home_region: Some("human".to_string()),
                current_region: Some("Gludio".to_string()),
                spot_id: None,
                activity: "hunting".to_string(),
                phase: "cold".to_string(),
                loc_x: 1_000,
                loc_y: 1_000,
                loc_z: -200,
                hp: 1_000.0,
                max_hp: 1_000.0,
                mp: 500.0,
                max_mp: 500.0,
                party_id: None,
                stats_json: "{}".to_string(),
                activity_started_at: None,
                next_resolve_at: None,
                last_resolved_at: None,
                updated_at: 1,
            }])
            .unwrap();
            id
        };
        let store = Arc::new(Mutex::new(st));
        let world = LoadedWorldData::minimal_builtin();
        let now_ms = 1_700_000_000_000i64;
        // Boot strictly inside Gludio's active window.
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = true;
        cfg.bot_population.starter_bots_per_race = 0;
        cfg.bot_population.max_bots = 0;
        cfg.bot_population.max_playing_population = 0;
        cfg.sieges = SiegesConfig {
            enabled: true,
            bot_sieges: true,
            first_start_at: "2023-11-14T22:13:00Z".to_string(),
            duration_minutes: 120.0,
            ..SiegesConfig::default()
        };
        let mut sim = crate::game_server::simulation::WorldSim::new(cfg, 0);
        crate::game_server::siege::ensure_castles_initialized(&mut sim, &store, now_ms);
        // Ensure Gludio (castle id 1) has an active window spanning now_ms.
        {
            let gludio = sim.sieges.iter_mut().find(|c| c.id == 1).unwrap();
            gludio.starts_at = now_ms - 1_000;
            gludio.ends_at = now_ms + 60_000;
            gludio.active = false;
        }
        let newly_activated =
            crate::game_server::siege::tick_base_siege_start_and_missed(&mut sim, now_ms);
        assert!(newly_activated.contains(&1), "Gludio must activate on boot tick 0");
        crate::game_server::bots::tick_living_world(
            &world,
            &store,
            &mut sim,
            now_ms,
            &[],
            &newly_activated,
        );
        let clan_id = sim.living.clans.iter().find(|c| c.leader_id == leader_id).unwrap().id;
        let gludio = sim.sieges.iter().find(|c| c.id == 1).unwrap();
        assert_eq!(
            gludio.attacker_clan_id,
            Some(clan_id),
            "boot tick 0 must NOT drop newly_activated siege attacker selection"
        );
        assert!(
            gludio.registrations.iter().any(|(id, side)| *id == clan_id && side == "attacker"),
            "bot attacker clan must be registered on boot tick 0"
        );

        // End-of-siege capture must run BEFORE finalize_ended_sieges even when
        // living.next_siege_tick_ms is still in the future.
        let end_ms = gludio.ends_at;
        sim.living.next_siege_tick_ms = end_ms + 60_000;
        {
            let gludio = sim.sieges.iter_mut().find(|c| c.id == 1).unwrap();
            gludio.score = 5.0;
        }
        crate::game_server::bots::tick_living_world(&world, &store, &mut sim, end_ms, &[], &[]);
        let cleared = crate::game_server::siege::finalize_ended_sieges(&mut sim, end_ms);
        assert!(cleared.contains(&1));
        let gludio = sim.sieges.iter().find(|c| c.id == 1).unwrap();
        assert_eq!(gludio.owner_clan_id, Some(clan_id), "attacker must capture castle before finalize resets active");
        assert!(!gludio.active);
        assert!(gludio.attacker_clan_id.is_none());
        assert!(gludio.registrations.is_empty());
        assert_eq!(
            sim.living.bots.iter().find(|b| b.id == leader_id).unwrap().activity,
            "hunting",
            "bot attacker must exit siege activity on end"
        );
    }

    #[test]
    fn seeded_lv20_plus_bots_equip_grade_gear_while_lv1_keeps_starter() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load real C4 world data");
        let dir = std::env::temp_dir().join(format!(
            "l2solo_bot_gear_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("test.sqlite");
        let (store, _) = WorldStore::open(&db_path).expect("open store");
        let store = Arc::new(Mutex::new(store));

        // Seed a Lv 39 Dark Mystic -> auto-promotes to Dark Wizard (39) and must
        // persist D-grade mage weapon & robe (NOT Lv 1 Apprentice gear).
        let lv39 = make_bot_with_class(
            &world,
            &[],
            &store,
            10_001,
            "dark_elf",
            1,
            Some(39),
            1_700_000_000_000,
            80,
            Some(38),
            None,
            None,
        )
        .expect("seed Lv39 Dark Mystic");
        assert_eq!(lv39.level, 39);
        assert!(
            matches!(lv39.class_id, 39 | 42),
            "expected Dark Wizard (39) or Shillien Oracle (42), got {}",
            lv39.class_id
        );
        let starter_ids: std::collections::HashSet<u32> = world
            .starter_items_for_class(38)
            .iter()
            .map(|s| s.self_id)
            .collect();
        let lv39_record = store
            .lock()
            .unwrap()
            .character_by_id(lv39.id)
            .expect("Lv39 bot DB record");
        let equipped_39: Vec<&crate::persistence::ItemRecord> =
            lv39_record.items.iter().filter(|it| it.equipped).collect();
        assert!(
            !equipped_39.is_empty(),
            "Lv39 bot must have persisted equipped gear"
        );
        let wpn_39 = equipped_39
            .iter()
            .find(|it| it.slot == 7 || it.slot == 14)
            .expect("Lv39 bot must equip a weapon");
        assert!(
            !starter_ids.contains(&wpn_39.self_id),
            "Lv39 bot must NOT equip Lv1 starter weapon ({} / {})",
            wpn_39.self_id,
            wpn_39.name
        );
        let wpn_meta_39 = world
            .static_world
            .get_item_meta(wpn_39.self_id)
            .expect("Lv39 weapon item meta");
        assert_eq!(
            wpn_meta_39.rank, "d",
            "Lv39 Dark Wizard weapon must be D-grade, got {} ({})",
            wpn_meta_39.rank, wpn_39.name
        );
        let body_39 = equipped_39
            .iter()
            .find(|it| it.slot == 10 || it.slot == 15)
            .expect("Lv39 bot must equip body armor");
        assert!(
            !starter_ids.contains(&body_39.self_id),
            "Lv39 bot must NOT equip Lv1 starter tunic ({} / {})",
            body_39.self_id,
            body_39.name
        );
        let body_meta_39 = world
            .static_world
            .get_item_meta(body_39.self_id)
            .expect("Lv39 body item meta");
        assert_eq!(
            body_meta_39.rank, "d",
            "Lv39 Dark Wizard robe must be D-grade, got {} ({})",
            body_meta_39.rank, body_39.name
        );
        assert_eq!(
            body_meta_39.kind, "Armor.Fabric",
            "Lv39 Dark Wizard body armor must be robe (Armor.Fabric), got {}",
            body_meta_39.kind
        );

        // Positive control: Lv 1 Dark Mystic starter must keep exact Lv 1 starter gear.
        let lv1 = make_bot_with_class(
            &world,
            &[],
            &store,
            10_002,
            "dark_elf",
            2,
            Some(1),
            1_700_000_000_000,
            80,
            Some(38),
            None,
            None,
        )
        .expect("seed Lv1 Dark Mystic");
        assert_eq!(lv1.level, 1);
        assert_eq!(lv1.class_id, 38);
        let lv1_record = store
            .lock()
            .unwrap()
            .character_by_id(lv1.id)
            .expect("Lv1 bot DB record");
        let lv1_equipped_ids: std::collections::HashSet<u32> = lv1_record
            .items
            .iter()
            .filter(|it| it.equipped)
            .map(|it| it.self_id)
            .collect();
        let expected_lv1_equipped: std::collections::HashSet<u32> = world
            .starter_items_for_class(38)
            .iter()
            .filter(|s| s.equipped)
            .map(|s| s.self_id)
            .collect();
        assert_eq!(
            lv1_equipped_ids, expected_lv1_equipped,
            "Lv1 starter bot must keep exact class starter gear"
        );

        // Verify all grade tiers for Dark Wizard -> Spellhowler -> Storm Screamer lineage
        // and confirm epic raid-boss jewels (6656..=6662) are never seeded onto bots.
        for (cid, level, expected_rank) in [
            (39u32, 25i32, "d"),
            (39, 39, "d"),
            (40, 45, "c"),
            (40, 55, "b"),
            (40, 68, "a"),
            (110, 78, "s"),
        ] {
            let specs =
                crate::game_server::bots::bot_visibility::bot_grade_gear_specs(&world, cid, level);
            assert!(
                !specs.iter().any(|s| (6656..=6662).contains(&s.self_id)),
                "class {cid} Lv{level} must never seed epic boss jewels (6656..=6662)"
            );
            let wpn = specs
                .iter()
                .find(|s| {
                    world
                        .item_wire
                        .get(&s.self_id)
                        .is_some_and(|w| w.slot == 7 || w.slot == 14)
                })
                .unwrap_or_else(|| panic!("expected weapon for class {cid} Lv{level}"));
            let meta = world.static_world.get_item_meta(wpn.self_id).unwrap();
            assert_eq!(
                meta.rank, expected_rank,
                "class {cid} Lv{level} weapon {} expected {expected_rank}-grade, got {}",
                wpn.name, meta.rank
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn build_spots_excludes_castle_default_teleporters() {
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load world data");
        let spots = build_spots(&world);
        assert!(
            !spots
                .iter()
                .any(|s| crate::game_server::npc_world::is_castle_default_teleporter(s.npc_id)),
            "castle default teleporters 12325..=12341 must never be listed as huntable bot spots"
        );
        // Positive control: regular level-56 monsters remain present.
        assert!(
            spots.iter().any(|s| (s.npc_level - 56.0).abs() < 1e-6),
            "expected regular level-56 monster spots to remain in build_spots"
        );
    }

    #[test]
    fn l2_1_castle_bot_registration_and_capture_persist_preserving_residence() {
        let (dir, store, _world) = temp_dir("l2_1_castle_persist");
        let mut cfg = SimulationConfig::default();
        cfg.sieges = SiegesConfig {
            enabled: true,
            bot_sieges: true,
            ..SiegesConfig::default()
        };
        let castle_id = 1u32;
        let clan_a = 101i64;
        let clan_b = 102i64;
        // Seed existing residence finance so capture + finalize must preserve it.
        store
            .lock()
            .unwrap()
            .save_castle_finance(&[crate::persistence::CastleFinanceUpdate {
                castle_id: i64::from(castle_id),
                tax_percent: 12,
                treasury: 543_210,
            }])
            .expect("seed castle finance");
        store
            .lock()
            .unwrap()
            .save_castle_ownership_atomic(i64::from(castle_id), clan_a, &[], None, None, false)
            .expect("seed initial owner");
        store
            .lock()
            .unwrap()
            .upsert_castle_function(&crate::persistence::CastleFunctionRow {
                castle_id: i64::from(castle_id),
                func_type: 1,
                level: 1,
                lease: 1000,
                rate: 10,
                end_time: 999_999,
            })
            .expect("seed castle function");

        let mut living = LivingWorld::default();
        let clan_defender = 103i64;
        living.clans.push(SimClan {
            id: clan_a,
            name: "Holder".to_string(),
            level: 4,
            leader_id: 1,
            members: vec![1, 2],
            founded_at: 1_000,
            at_war_with: Vec::new(),
        });
        living.clans.push(SimClan {
            id: clan_b,
            name: "Challenger".to_string(),
            level: 5,
            leader_id: 3,
            members: vec![3, 4, 5],
            founded_at: 1_000,
            at_war_with: Vec::new(),
        });
        living.clans.push(SimClan {
            id: clan_defender,
            name: "RegisteredDefender".to_string(),
            level: 5,
            leader_id: 6,
            members: vec![6, 7, 8, 9],
            founded_at: 1_000,
            at_war_with: Vec::new(),
        });
        let mut sieges = vec![CastleState {
            id: castle_id,
            name: "Gludio".to_string(),
            starts_at: 10_000,
            ends_at: 20_000,
            active: true,
            owner_clan_id: Some(clan_a),
            attacker_clan_id: None,
            tax_percent: 12,
            treasury: 543_210,
            registrations: vec![(clan_defender, "defender".to_string())],
            score: 0.0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            interval_ms: 100_000,
            lead_ms: 10_000,
            duration_ms: 10_000,
            route: None,
            route_requested: false,
        }];
        let mut cleared = Vec::new();
        living.tick_sieges_with_castles(&cfg, Some(&store), 10_000, &mut sieges, &mut cleared, &[castle_id]);
        assert_eq!(
            sieges[0].attacker_clan_id,
            Some(clan_b),
            "registered defender clan must be skipped even with higher member count"
        );
        {
            let st = store.lock().unwrap();
            let regs = st.load_castle_siege_registrations().unwrap();
            assert_eq!(
                regs.get(&castle_id).map(Vec::as_slice),
                Some(
                    &[
                        (clan_defender, "defender".to_string()),
                        (clan_b, "attacker".to_string())
                    ][..]
                ),
                "bot attacker registration must persist on activation"
            );
        }

        // End of siege transfers ownership to Challenger, clears castle_functions,
        // and preserves residence tax/treasury.
        sieges[0].score = 3.0;
        living.tick_sieges_with_castles(&cfg, Some(&store), 20_000, &mut sieges, &mut cleared, &[]);
        assert_eq!(sieges[0].owner_clan_id, Some(clan_b));
        assert!(
            store
                .lock()
                .unwrap()
                .fetch_castle_functions(i64::from(castle_id))
                .unwrap()
                .is_empty(),
            "capture must clear old owner's castle_functions"
        );

        // Running finalize_ended_sieges + registration/battle-owner clear must NOT clobber owner or residence.
        let mut sim = crate::game_server::WorldSim::new(cfg.clone(), 0);
        sim.sieges = sieges;
        let ended = crate::game_server::siege::finalize_ended_sieges(&mut sim, 20_000);
        assert_eq!(ended, vec![castle_id]);
        assert_eq!(sim.sieges[0].owner_clan_id, Some(clan_b));
        assert_eq!(sim.sieges[0].tax_percent, 12);
        assert_eq!(sim.sieges[0].treasury, 543_210);
        {
            let mut st = store.lock().unwrap();
            st.save_castle_siege_registrations(i64::from(castle_id), &[]).unwrap();
            st.clear_castle_battle_owners(i64::from(castle_id)).unwrap();
            assert!(
                st.load_castle_siege_registrations().unwrap().is_empty(),
                "registrations must be cleared after finalize_ended_sieges"
            );
        }

        // Boot hydration into fresh WorldSim restores exact owner and residence.
        let mut reboot_sim = crate::game_server::WorldSim::new(cfg, 0);
        crate::game_server::siege::ensure_castles_initialized(&mut reboot_sim, &store, 25_000);
        let gludio = reboot_sim.sieges.iter().find(|c| c.id == castle_id).unwrap();
        assert_eq!(gludio.owner_clan_id, Some(clan_b));
        assert_eq!(gludio.tax_percent, 12);
        assert_eq!(gludio.treasury, 543_210);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn l2_1_clan_wars_persist_sync_and_hydrate_directionally() {
        let (dir, store, world) = temp_dir("l2_1_clan_wars");
        let mut cfg = profession_config();
        cfg.clan_simulation.enabled = true;
        cfg.clan_wars.enabled = true;
        let mut living = LivingWorld::default();
        living.clans = vec![
            SimClan {
                id: 501,
                name: "Alpha".to_string(),
                level: 1,
                leader_id: 1,
                members: vec![1],
                founded_at: 1_000,
                at_war_with: Vec::new(),
            },
            SimClan {
                id: 502,
                name: "Beta".to_string(),
                level: 1,
                leader_id: 2,
                members: vec![2],
                founded_at: 1_000,
                at_war_with: Vec::new(),
            },
            SimClan {
                id: 503,
                name: "Gamma".to_string(),
                level: 1,
                leader_id: 3,
                members: vec![3],
                founded_at: 1_000,
                at_war_with: Vec::new(),
            },
        ];
        // Pre-seed a one-sided war (900 -> 503) to verify strict directionality on hydration
        // and that review_clans does not invent a reverse edge.
        let mut player_clan_wars = HashSet::new();
        store.lock().unwrap().declare_clan_war(900, 503, 1_500).unwrap();
        player_clan_wars.insert((900, 503));
        living.review_clans(&world, &cfg, &store, &mut player_clan_wars, 2_000);

        let db_wars: std::collections::BTreeSet<(i64, i64)> = store
            .lock()
            .unwrap()
            .fetch_all_clan_wars()
            .unwrap()
            .into_iter()
            .collect();
        assert!(db_wars.contains(&(501, 502)));
        assert!(db_wars.contains(&(502, 501)));
        assert!(db_wars.contains(&(900, 503)));
        assert!(!db_wars.contains(&(503, 900)), "one-sided war must stay directional");
        assert!(player_clan_wars.contains(&(501, 502)));
        assert!(player_clan_wars.contains(&(502, 501)));

        // Rehydrate into a fresh LivingWorld and confirm exact directional war lists.
        let mut reboot = LivingWorld::default();
        reboot.clans = vec![
            SimClan { id: 501, name: "Alpha".to_string(), level: 1, leader_id: 1, members: vec![1], founded_at: 1_000, at_war_with: Vec::new() },
            SimClan { id: 502, name: "Beta".to_string(), level: 1, leader_id: 2, members: vec![2], founded_at: 1_000, at_war_with: Vec::new() },
            SimClan { id: 503, name: "Gamma".to_string(), level: 1, leader_id: 3, members: vec![3], founded_at: 1_000, at_war_with: Vec::new() },
        ];
        reboot.hydrate_clan_wars(&store);
        assert!(reboot.clans[0].at_war_with.contains(&502));
        assert!(reboot.clans[1].at_war_with.contains(&501));
        assert!(
            !reboot.clans[2].at_war_with.contains(&900),
            "hydration must not mirror (900, 503) onto defender 503"
        );
        reboot.remove_clan_war_edge(501, 502);
        assert!(!reboot.clans[0].at_war_with.contains(&502));
        assert!(reboot.clans[1].at_war_with.contains(&501));
        reboot.remove_clan_wars_for_clan(501);
        assert!(reboot.clans.iter().all(|c| c.id != 501));
        assert!(
            reboot.clans.iter().all(|c| !c.at_war_with.contains(&501)),
            "dissolved clan must be removed from surviving clans' at_war_with"
        );
        // Target clan cap: a clan already at 2 outgoing wars must not be selected as cb.
        let mut capped = LivingWorld::default();
        capped.clans = vec![
            SimClan { id: 601, name: "A".to_string(), level: 1, leader_id: 1, members: vec![1], founded_at: 1_000, at_war_with: vec![700] },
            SimClan { id: 602, name: "B".to_string(), level: 1, leader_id: 2, members: vec![2], founded_at: 1_000, at_war_with: vec![701, 702] },
        ];
        let mut capped_wars = HashSet::new();
        capped.review_clans(&world, &cfg, &store, &mut capped_wars, 3_000);
        assert!(capped.clans[0].at_war_with.len() == 1 && capped.clans[1].at_war_with.len() == 2);
        assert!(capped_wars.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn l2_1_raid_bosses_exclude_grand_bosses_and_persist_respawns() {
        let (dir, store, _world) = temp_dir("l2_1_raid_bosses");
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load world data");
        let bosses = build_raid_bosses(&world, 10_000);
        assert!(!bosses.is_empty(), "expected cold raid bosses in C4 data");
        let grand_collisions: Vec<u32> = bosses
            .iter()
            .map(|b| b.npc_id)
            .filter(|&id| l2_world_data::spawn::grand_boss_respawn_hours(id).is_some())
            .collect();
        assert!(
            grand_collisions.is_empty(),
            "build_raid_bosses must exclude all 7 hot Grand Bosses: {grand_collisions:?}"
        );

        let cold_boss_a = bosses[0].npc_id;
        let cold_boss_b = bosses[1].npc_id;
        let grand_boss_id = l2_world_data::spawn::QUEEN_ANT_SELF_ID;

        // Kill cold_boss_a via review_raids -> persists exact respawn_at_ms.
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.opportunistic_raids_enabled = false;
        let mut living = LivingWorld::default();
        living.raid_bosses = vec![
            RaidBossSim {
                npc_id: cold_boss_a,
                name: "ColdA".to_string(),
                level: 30,
                max_hp: 100.0,
                hp: 100.0,
                x: 0,
                y: 0,
                z: 0,
                alive: true,
                respawn_at_ms: 0,
                respawn_ms: 60_000,
            },
            RaidBossSim {
                npc_id: cold_boss_b,
                name: "ColdB".to_string(),
                level: 30,
                max_hp: 100.0,
                hp: 100.0,
                x: 0,
                y: 0,
                z: 0,
                alive: true,
                respawn_at_ms: 0,
                respawn_ms: 60_000,
            },
        ];
        living.raid_fights.push(RaidFight {
            boss_idx: 0,
            party_id: "none".to_string(),
            finish_at_ms: 5_000,
        });
        living.review_raids(&world, &cfg, &store, 10_000);
        assert!(!living.raid_bosses[0].alive);
        assert_eq!(living.raid_bosses[0].respawn_at_ms, 70_000);
        {
            let st = store.lock().unwrap();
            assert_eq!(st.load_raid_boss_respawns().unwrap(), vec![(cold_boss_a, 70_000)]);
            // Seed an expired cold boss row and a Grand Boss row.
            st.save_raid_boss_respawn(cold_boss_b, 9_000, 1_000).unwrap();
            st.save_raid_boss_respawn(grand_boss_id, 999_999, 1_000).unwrap();
        }

        // Hydrate into a fresh LivingWorld at now=10_000:
        // - cold_boss_a stays dead with exact respawn_at_ms=70_000
        // - cold_boss_b stays alive and its expired row is deleted
        // - Queen Ant row is left untouched for hot npc_world
        let mut reboot = LivingWorld::default();
        reboot.raid_bosses = build_raid_bosses(&world, 10_000);
        reboot.hydrate_raid_boss_respawns(&store, 10_000);
        let a = reboot.raid_bosses.iter().find(|b| b.npc_id == cold_boss_a).unwrap();
        assert!(!a.alive);
        assert_eq!(a.hp, 0.0);
        assert_eq!(a.respawn_at_ms, 70_000);
        let b = reboot.raid_bosses.iter().find(|b| b.npc_id == cold_boss_b).unwrap();
        assert!(b.alive);
        let rows: std::collections::BTreeMap<u32, i64> = store
            .lock()
            .unwrap()
            .load_raid_boss_respawns()
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(rows.get(&cold_boss_a), Some(&70_000));
        assert!(!rows.contains_key(&cold_boss_b), "expired cold boss row must be pruned");
        assert_eq!(rows.get(&grand_boss_id), Some(&999_999), "Grand Boss row must remain owned by hot world");

        // Respawning cold_boss_a via review_raids deletes its persisted row.
        reboot.review_raids(&world, &cfg, &store, 70_000);
        let a_after = reboot.raid_bosses.iter().find(|b| b.npc_id == cold_boss_a).unwrap();
        assert!(a_after.alive);
        assert!(reboot.pending_rb_deletes.is_empty());
        assert!(reboot.pending_rb_saves.is_empty());
        let rows_after: std::collections::BTreeMap<u32, i64> = store
            .lock()
            .unwrap()
            .load_raid_boss_respawns()
            .unwrap()
            .into_iter()
            .collect();
        assert!(!rows_after.contains_key(&cold_boss_a));
        assert_eq!(rows_after.get(&grand_boss_id), Some(&999_999));

        // Retry queue: queued save/delete survives a transient failure and drains on the next tick.
        reboot.pending_rb_saves.insert(cold_boss_a, (140_000, 80_000));
        reboot.review_raids(&world, &cfg, &store, 80_000);
        assert!(reboot.pending_rb_saves.is_empty());
        let rows_retry: std::collections::BTreeMap<u32, i64> = store
            .lock()
            .unwrap()
            .load_raid_boss_respawns()
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(rows_retry.get(&cold_boss_a), Some(&140_000));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn make_test_bot_clan_in_db(
        world: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        living: &mut LivingWorld,
        seq: u64,
        clan_name: &str,
        clan_level: i32,
        adena: i64,
        phase: &str,
        now_ms: i64,
    ) -> (i64, i64) {
        let mut leader = make_bot(world, &[], store, seq, "human", 0, Some(50), now_ms, 78)
            .expect("create bot leader");
        leader.adena = adena;
        leader.phase = phase.to_string();
        let lid = leader.id;
        let clan_id = {
            let mut st = store.lock().unwrap();
            st.upsert_bot_life_states(&[bot_life_row(&leader, now_ms)])
                .expect("seed bot_life_state");
            let cid = st.create_clan(clan_name, lid).expect("create clan").id;
            if clan_level > 0 {
                assert!(
                    st.level_up_bot_clan_atomic(cid, 0, clan_level, lid, leader.sp, adena)
                        .unwrap()
                );
            }
            cid
        };
        leader.clan_id = clan_id;
        living.add_bot(leader);
        living.clans.push(SimClan {
            id: clan_id,
            name: clan_name.to_string(),
            level: clan_level,
            leader_id: lid,
            members: vec![lid],
            founded_at: now_ms,
            at_war_with: Vec::new(),
        });
        (clan_id, lid)
    }

    fn make_test_clan_hall_def(id: i64, name: &str, minimum_bid: i64, weekly_rent: i64) -> ClanHallDef {
        ClanHallDef {
            id,
            name: name.to_string(),
            town: "Dion".to_string(),
            grade: 1,
            auctionable: true,
            minimum_bid,
            weekly_rent,
            spawn: (0, 0, 0),
            bounds: None,
            manager_ids: Vec::new(),
            doorman_ids: Vec::new(),
        }
    }

    fn open_test_hall_row(hall_id: i64, minimum_bid: i64, auction_end_at: i64) -> ClanHallRow {
        ClanHallRow {
            hall_id,
            owner_clan_id: 0,
            state: 1,
            auction_end_at,
            minimum_bid,
            deposit: 0,
            rent_due_at: 0,
            cost_fail: 0,
            auto_sell_flag: false,
            auto_sell_at: 0,
            last_cancel_at: 0,
            round: 0,
            door_open: false,
            hp_level: 0,
            mp_level: 0,
            exp_level: 0,
            support_level: 0,
            teleport_level: 0,
            item_level: 0,
            service_due_at: 0,
            next_rent_retry_at: 0,
        }
    }

    fn bot_life_adena_in_db(store: &Arc<Mutex<WorldStore>>, char_id: i64) -> i64 {
        store
            .lock()
            .unwrap()
            .load_bot_life_states()
            .into_iter()
            .find(|r| r.character_id == char_id)
            .expect("bot_life_state row")
            .adena
    }

    fn count_cwh_adena_rows_in_db(db_path: &std::path::Path, clan_id: i64) -> (i64, i64) {
        let conn = rusqlite::Connection::open_with_flags(
            db_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(amount), 0) FROM clan_warehouse_items \
             WHERE clanId = ?1 AND selfId = 57 AND amount > 0",
            [clan_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    }

    #[test]
    fn l2_2_bot_adena_transfer_reconcile_and_cwh_conservation() {
        let (dir, store, world) = temp_dir("l2_2_cwh_conserve");
        let db_path = dir.join("world.sqlite");
        let mut living = LivingWorld::default();
        living.initialized = true;
        let now_ms = 1_700_000_000_000_i64;
        let start_adena = 30_000_000_i64;
        let (clan_id, lid) = make_test_bot_clan_in_db(
            &world,
            &store,
            &mut living,
            1,
            "CwhAlpha",
            2,
            start_adena,
            "cold",
            now_ms,
        );
        let (lv1_clan_id, lv1_lid) = make_test_bot_clan_in_db(
            &world,
            &store,
            &mut living,
            2,
            "CwhLvOne",
            1,
            30_000_000,
            "cold",
            now_ms,
        );
        let (_hot_clan_id, hot_lid) = make_test_bot_clan_in_db(
            &world,
            &store,
            &mut living,
            3,
            "CwhHotOne",
            2,
            30_000_000,
            "hot",
            now_ms,
        );

        // Zero-mint check: over-transfer fails cleanly and leaves balances unchanged.
        {
            let mut st = store.lock().unwrap();
            assert!(
                st.transfer_bot_adena_to_items_atomic(lid, start_adena + 1, None, now_ms)
                    .is_err()
            );
            assert_eq!(st.bot_items_adena_total(lid), 0);
            // Persist-window snapshot check: live cold-hunt earnings not yet flushed to SQLite
            // sync safely inside the same IMMEDIATE transaction before debiting.
            let snap_post = st
                .transfer_bot_adena_to_items_atomic(lid, 10_000, Some(start_adena + 50_000), now_ms)
                .unwrap()
                .unwrap();
            assert_eq!(snap_post, start_adena + 40_000);
            assert_eq!(st.bot_items_adena_total(lid), 10_000);
            let (snap_reconciled, snap_drained) = st
                .reconcile_bot_items_adena_to_life_atomic(lid, now_ms)
                .unwrap()
                .unwrap();
            assert_eq!(snap_drained, 10_000);
            assert_eq!(snap_reconciled, start_adena + 50_000);
            // Reset DB back to start_adena for the deterministic fee-conservation check below.
            st.upsert_bot_life_states(&[bot_life_row(&living.bots[living.by_id[&lid]], now_ms)])
                .unwrap();
            // Stale-phase guard: DB phase="hot" with snapshot must defer (Ok(None))
            // without debiting stale DB adena or overwriting memory (both higher and lower).
            let hot_db_before = bot_life_adena_in_db_conn(&st, hot_lid);
            for live_snap in [hot_db_before + 500_000, hot_db_before.saturating_sub(500_000)] {
                assert_eq!(
                    st.transfer_bot_adena_to_items_atomic(hot_lid, 50_000, Some(live_snap), now_ms)
                        .unwrap(),
                    None,
                    "snapshot transfer while DB phase=='hot' must defer cleanly"
                );
                assert_eq!(bot_life_adena_in_db_conn(&st, hot_lid), hot_db_before);
                assert_eq!(st.bot_items_adena_total(hot_lid), 0);
            }
            // Hot bot items(57) are never drained by reconcile.
            let _ = st
                .transfer_bot_adena_to_items_atomic(hot_lid, 50_000, None, now_ms)
                .unwrap();
            let (hot_db, hot_drained) = st
                .reconcile_bot_items_adena_to_life_atomic(hot_lid, now_ms)
                .unwrap()
                .unwrap();
            assert_eq!(hot_drained, 0);
            assert_eq!(hot_db, 30_000_000 - 50_000);
            assert_eq!(st.bot_items_adena_total(hot_lid), 50_000);
            // Non-bot / missing character returns Ok(None).
            assert!(
                st.transfer_bot_adena_to_items_atomic(999_999_999, 100, None, now_ms)
                    .unwrap()
                    .is_none()
            );
            assert!(
                st.reconcile_bot_items_adena_to_life_atomic(999_999_999, now_ms)
                    .unwrap()
                    .is_none()
            );
            // Rollback check: transferring to items and reconciling restores 100% with 0 stranded.
            let _ = st
                .transfer_bot_adena_to_items_atomic(lid, 123_456, None, now_ms)
                .unwrap();
            assert_eq!(st.bot_items_adena_total(lid), 123_456);
            let (reconciled, drained) = st
                .reconcile_bot_items_adena_to_life_atomic(lid, now_ms)
                .unwrap()
                .unwrap();
            assert_eq!(drained, 123_456);
            assert_eq!(reconciled, start_adena);
            assert_eq!(st.bot_items_adena_total(lid), 0);
        }

        // Run TWO CWH reviews to verify stack merging (1 row, 0 duplicates) and exact fee accounting.
        let mut cfg = profession_config();
        cfg.clan_simulation.enabled = true;
        living.review_clan_warehouses(&world, &cfg, &store, now_ms);
        living.review_clan_warehouses(&world, &cfg, &store, now_ms + 120_000);

        let db_life = bot_life_adena_in_db(&store, lid);
        let items_rem = store.lock().unwrap().bot_items_adena_total(lid);
        let (cwh_rows, cwh_sum) = count_cwh_adena_rows_in_db(&db_path, clan_id);
        assert_eq!(cwh_rows, 1, "repeated CWH deposits must merge into 1 adena stack");
        assert!(cwh_sum > 0);
        assert_eq!(items_rem, 0, "no adena may remain stranded in items(57)");
        assert_eq!(
            db_life + items_rem + cwh_sum + 2 * WAREHOUSE_DEPOSIT_FEE_PER_SLOT,
            start_adena,
            "exact adena conservation across bot_life_state + items(57) + CWH + C4 slot fee"
        );
        assert_eq!(living.bots[living.by_id[&lid]].adena, db_life);

        // Level 1 clan and hot bot leader must NOT deposit.
        let (lv1_rows, _) = count_cwh_adena_rows_in_db(&db_path, lv1_clan_id);
        assert_eq!(lv1_rows, 0, "level 1 clan must not deposit to CWH");
        assert_eq!(bot_life_adena_in_db(&store, lv1_lid), 30_000_000);
        let (hot_rows, hot_cwh_sum) = count_cwh_adena_rows_in_db(&db_path, _hot_clan_id);
        assert_eq!((hot_rows, hot_cwh_sum), (0, 0), "hot bot clan must not deposit to CWH");

        // Player -> bot-leader Adena gift trade routes cleanly into bot_life_state.adena
        // (zero duplicate balance left in items(57), zero 2x mint on on_clan_hall_tick/CWH review).
        {
            let mut st = store.lock().unwrap();
            st.ensure_account("headless_gift_1", "test_pw")
                .expect("create player account");
            let player_id = st
                .create_character(crate::persistence::NewCharacterSpec {
                    username: "headless_gift_1".to_string(),
                    name: "GiftPlayer1".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 1,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 50.0,
                    max_mp: 50.0,
                    cp: 0.0,
                    max_cp: 0.0,
                    loc_x: 0,
                    loc_y: 0,
                    loc_z: 0,
                    starter_items: Vec::new(),
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .expect("create player")
                .id;
            let gift_amount = 500_000_i64;
            st.insert_adena_stack_for_test(player_id, gift_amount);
            let (player_adena_id, _) = st
                .bot_items_adena_row_for_deposit(player_id, gift_amount)
                .expect("player adena row");
            let bot_before = bot_life_adena_in_db_conn(&st, lid);
            let credited = st
                .settle_player_to_bot_trade(
                    player_id,
                    lid,
                    &[crate::persistence::PlayerTradeLineSpec {
                        object_id: player_adena_id,
                        self_id: 57,
                        amount: gift_amount,
                        expected_enchant: 0,
                        stackable: true,
                    }],
                    100_000.0,
                    now_ms + 130_000,
                )
                .expect("player->bot adena trade");
            assert_eq!(credited, Some((bot_before + gift_amount, gift_amount)));
            living.bots[living.by_id[&lid]].adena = living.bots[living.by_id[&lid]]
                .adena
                .saturating_add(gift_amount);
            assert_eq!(st.bot_items_adena_total(player_id), 0);
            assert_eq!(st.bot_items_adena_total(lid), 0, "gift adena must not remain duplicated in items(57)");
            drop(st);
            living.on_clan_hall_tick(&world, &store, now_ms + 131_000);
            assert_eq!(
                bot_life_adena_in_db(&store, lid) + cwh_sum + 2 * WAREHOUSE_DEPOSIT_FEE_PER_SLOT,
                start_adena + gift_amount,
                "player->bot adena trade + on_clan_hall_tick must never duplicate adena"
            );
            assert_eq!(
                living.bots[living.by_id[&lid]].adena,
                bot_life_adena_in_db(&store, lid)
            );
        }

        // Failed deposit rollback test: temporarily drop clan level in SQLite to 0 -> CWH
        // rejects with OwnerChanged and rollback restores leader's adena with zero stranded.
        let before_fail_mem = living.bots[living.by_id[&lid]].adena;
        let before_fail_db = bot_life_adena_in_db(&store, lid);
        store
            .lock()
            .unwrap()
            .level_up_bot_clan_atomic(clan_id, 2, 0, lid, living.bots[living.by_id[&lid]].sp, before_fail_db)
            .unwrap();
        living.review_clan_warehouses(&world, &cfg, &store, now_ms + 240_000);
        assert_eq!(bot_life_adena_in_db(&store, lid), before_fail_db);
        assert_eq!(living.bots[living.by_id[&lid]].adena, before_fail_mem);
        assert_eq!(store.lock().unwrap().bot_items_adena_total(lid), 0);
        assert_eq!(count_cwh_adena_rows_in_db(&db_path, clan_id).1, cwh_sum);

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn bot_life_adena_in_db_conn(st: &WorldStore, char_id: i64) -> i64 {
        st.load_bot_life_states()
            .into_iter()
            .find(|r| r.character_id == char_id)
            .expect("bot_life_state row")
            .adena
    }

    #[test]
    fn l2_2_bot_ch_bidding_guards_settle_refund_and_rent_prefund() {
        let (dir, store, _world) = temp_dir("l2_2_ch_settle");
        let db_path = dir.join("world.sqlite");
        let hall_id = 31_i64;
        let min_bid = 8_000_000_i64;
        let weekly_rent = 200_000_i64;
        let mut world_val = LoadedWorldData::minimal_builtin();
        world_val.clan_halls = vec![make_test_clan_hall_def(
            hall_id,
            "The Atramental Barracks",
            min_bid,
            weekly_rent,
        )];
        let world = Arc::new(world_val);
        store.lock().unwrap().set_world_data(Arc::clone(&world));
        let now_ms = 1_700_000_000_000_i64;
        let now_sec = now_ms / 1000;
        let end_sec = now_sec + 7 * 86_400;
        store
            .lock()
            .unwrap()
            .upsert_clan_hall(&open_test_hall_row(hall_id, min_bid, end_sec))
            .unwrap();

        let mut living = LivingWorld::default();
        living.initialized = true;
        let start_a = 40_000_000_i64;
        let start_b = 40_000_000_i64;
        let start_poor = 17_000_000_i64; // 50% -> ~8M (< 8.4M reserve threshold)
        let (clan_a, lid_a) = make_test_bot_clan_in_db(
            &world, &store, &mut living, 1, "BidClanA", 2, start_a, "cold", now_ms,
        );
        let (clan_b, lid_b) = make_test_bot_clan_in_db(
            &world, &store, &mut living, 2, "BidClanB", 2, start_b, "cold", now_ms,
        );
        let (clan_poor, lid_poor) = make_test_bot_clan_in_db(
            &world, &store, &mut living, 3, "BidPoor", 2, start_poor, "cold", now_ms,
        );
        let (clan_lv1, _lid_lv1) = make_test_bot_clan_in_db(
            &world, &store, &mut living, 4, "BidLvOne", 1, 40_000_000, "cold", now_ms,
        );
        let (clan_dissolving, _lid_dissolving) = make_test_bot_clan_in_db(
            &world, &store, &mut living, 5, "BidDissolve", 2, 40_000_000, "cold", now_ms,
        );
        // Fund clans via real CWH deposits.
        let mut cfg = profession_config();
        cfg.clan_simulation.enabled = true;
        living.review_clan_warehouses(&world, &cfg, &store, now_ms);
        // Mark clan_dissolving as dissolving AFTER deposit so it must be rejected from bidding.
        store
            .lock()
            .unwrap()
            .schedule_clan_dissolve(
                clan_dissolving,
                _lid_dissolving,
                now_ms,
                now_sec + 7 * 86_400,
                now_sec + 86_400,
            )
            .unwrap()
            .unwrap();

        // Verify clan_poor's CWH balance is below min_bid + 2*weekly_rent (8_400_000).
        let poor_life_before = bot_life_adena_in_db(&store, lid_poor);
        let poor_cwh_before = count_cwh_adena_rows_in_db(&db_path, clan_poor).1;
        assert!(poor_cwh_before < min_bid + 2 * weekly_rent);

        // Trigger CH review: clan_a bids 8M, clan_b outbids to 8.5M; clan_poor, clan_lv1, and dissolving clan do not bid.
        living.review_clan_halls(&world, &cfg, &store, now_ms + 1_000);
        let bids = store.lock().unwrap().clan_hall_bids(hall_id);
        assert_eq!(bids.len(), 2, "both eligible wealthy clans should compete on hall 31");
        assert_eq!(bids[0].clan_id, clan_b);
        assert_eq!(bids[0].amount, 8_500_000);
        assert_eq!(bids[1].clan_id, clan_a);
        assert_eq!(bids[1].amount, 8_000_000);
        assert!(!store.lock().unwrap().clan_hall_has_bid_for_clan(clan_poor));
        assert!(!store.lock().unwrap().clan_hall_has_bid_for_clan(clan_lv1));
        assert!(!store.lock().unwrap().clan_hall_has_bid_for_clan(clan_dissolving));
        assert_eq!(bot_life_adena_in_db(&store, lid_poor), poor_life_before);
        assert_eq!(count_cwh_adena_rows_in_db(&db_path, clan_poor).1, poor_cwh_before);

        // Failed atomic CH bid custody check: attempting an invalid low/over-reserve bid
        // via place_clan_hall_bid_from_cwh_atomic must leave CWH intact and items(57) at 0.
        {
            let mut st = store.lock().unwrap();
            let (poor_wh_id, _, _) = st.bot_cwh_adena_row(clan_poor).unwrap();
            assert!(
                st.place_clan_hall_bid_from_cwh_atomic(
                    hall_id, min_bid, weekly_rent, clan_poor, lid_poor, poor_wh_id, min_bid, now_sec, now_ms
                )
                .is_err()
            );
            assert_eq!(st.bot_items_adena_total(lid_poor), 0, "failed bid must never leak CWH funds into leader items(57)");
            assert_eq!(bot_life_adena_in_db_conn(&st, lid_poor), poor_life_before);
        }
        assert_eq!(count_cwh_adena_rows_in_db(&db_path, clan_poor).1, poor_cwh_before);

        // Second review must NOT place a duplicate/multi bid for clan_a or clan_b even with a second open hall.
        let hall2_id = 32_i64;
        let mut world2_val = LoadedWorldData::minimal_builtin();
        world2_val.clan_halls = vec![
            make_test_clan_hall_def(hall_id, "The Atramental Barracks", min_bid, weekly_rent),
            make_test_clan_hall_def(hall2_id, "The Scarlet Barracks", min_bid, weekly_rent),
        ];
        let world = Arc::new(world2_val);
        store.lock().unwrap().set_world_data(Arc::clone(&world));
        store
            .lock()
            .unwrap()
            .upsert_clan_hall(&open_test_hall_row(hall2_id, min_bid, end_sec))
            .unwrap();
        living.review_clan_halls(&world, &cfg, &store, now_ms + 2_000);
        assert!(
            store.lock().unwrap().clan_hall_bids(hall2_id).is_empty(),
            "clan_hall_multi_bid_blocked must stop clans holding an active bid from bidding elsewhere"
        );

        // Pre-settlement conservation check for both clans.
        let cwh_a_pre = count_cwh_adena_rows_in_db(&db_path, clan_a).1;
        let cwh_b_pre = count_cwh_adena_rows_in_db(&db_path, clan_b).1;
        assert_eq!(
            bot_life_adena_in_db(&store, lid_a)
                + cwh_a_pre
                + 8_000_000
                + WAREHOUSE_DEPOSIT_FEE_PER_SLOT,
            start_a
        );
        assert_eq!(
            bot_life_adena_in_db(&store, lid_b)
                + cwh_b_pre
                + 8_500_000
                + WAREHOUSE_DEPOSIT_FEE_PER_SLOT,
            start_b
        );

        // Mixed player + bot auction check: a player's outbid refund in items(57) must NOT be touched by on_clan_hall_tick.
        let (player_clan_id, player_leader_id) = {
            let mut st = store.lock().unwrap();
            st.ensure_account("headless_ch_p1", "test_pw")
                .expect("create player leader account");
            let pl = st
                .create_character(crate::persistence::NewCharacterSpec {
                    username: "headless_ch_p1".to_string(),
                    name: "PlayerChLead".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 1,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 50.0,
                    max_mp: 50.0,
                    cp: 0.0,
                    max_cp: 0.0,
                    loc_x: 0,
                    loc_y: 0,
                    loc_z: 0,
                    starter_items: Vec::new(),
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .expect("create player leader")
                .id;
            let pc = st.create_clan("PlayerChClan", pl).expect("create player clan").id;
            st.set_clan_level(pc, 2).unwrap();
            st.insert_adena_stack_for_test(pl, 8_100_000);
            let hrow = st.clan_hall_by_id(hall_id).unwrap();
            st.place_clan_hall_bid_atomic(&hrow, pc, pl, 8_100_000, 0, now_sec + 10)
                .expect("player competing bid");
            (pc, pl)
        };
        let _ = player_clan_id;

        // Settle through the REAL `clan_hall::tick_clan_halls` at (auctionEndAt + 60) * 1000.
        let settle_ms = (end_sec + 60) * 1000;
        let (_ws_tmp, ws_rt) = crate::game_server::clan::tests::setup_clan_runtime("l2_2_ch_ws");
        let mut ws = ws_rt.state.lock().unwrap();
        ws.sim.next_clan_hall_tick_ms = 0;
        assert!(crate::game_server::clan_hall::tick_clan_halls(
            &world, &store, &mut ws, settle_ms
        ));

        let hall_after = store.lock().unwrap().clan_hall_by_id(hall_id).unwrap();
        assert_eq!(hall_after.owner_clan_id, clan_b);
        assert_eq!(hall_after.state, 0);
        assert_eq!(hall_after.auction_end_at, 0);
        assert!(store.lock().unwrap().clan_hall_bids(hall_id).is_empty());
        // Outbid losers clan_a (bot) and player_clan (human) received refunds in items(57).
        assert_eq!(store.lock().unwrap().bot_items_adena_total(lid_a), 8_000_000);
        assert_eq!(store.lock().unwrap().bot_items_adena_total(player_leader_id), 8_100_000);

        // on_clan_hall_tick reconciles loser clan_a's 8M refund back to bot_life_state.adena + bot.adena,
        // while leaving the human player's 8.1M items(57) refund completely untouched.
        living.on_clan_hall_tick(&world, &store, settle_ms);
        assert_eq!(store.lock().unwrap().bot_items_adena_total(lid_a), 0);
        assert_eq!(
            store.lock().unwrap().bot_items_adena_total(player_leader_id),
            8_100_000,
            "on_clan_hall_tick must never touch a human player's items(57) refund"
        );
        assert_eq!(
            bot_life_adena_in_db(&store, lid_a) + cwh_a_pre + WAREHOUSE_DEPOSIT_FEE_PER_SLOT,
            start_a,
            "losing bidder must recover full bid with exact conservation"
        );
        assert_eq!(living.bots[living.by_id[&lid_a]].adena, bot_life_adena_in_db(&store, lid_a));

        // Winner clan_b owns hall_id and must NOT place a second bid on hall2_id,
        // while outbid loser clan_a (owning nothing, with >= 8.4M left in CWH) bids on rolled-over hall2_id.
        living.review_clan_halls(&world, &cfg, &store, settle_ms + 1_000);
        let h2_bids = store.lock().unwrap().clan_hall_bids(hall2_id);
        assert!(
            h2_bids.iter().all(|b| b.clan_id != clan_b),
            "already-owning clan_b must not bid on another hall: {h2_bids:?}"
        );
        assert!(
            h2_bids.iter().any(|b| b.clan_id == clan_a && b.amount == min_bid),
            "outbid loser clan_a should be eligible to bid on rolled-over hall2_id: {h2_bids:?}"
        );

        // Imminent weekly rent prefund stays in items(57) across on_clan_hall_tick and pays rent cleanly.
        let rent_prefund_ms = (hall_after.rent_due_at - 3_600) * 1000;
        living.review_clan_halls(&world, &cfg, &store, rent_prefund_ms);
        assert_eq!(store.lock().unwrap().bot_items_adena_total(lid_b), weekly_rent);
        living.on_clan_hall_tick(&world, &store, rent_prefund_ms);
        assert_eq!(
            store.lock().unwrap().bot_items_adena_total(lid_b),
            weekly_rent,
            "on_clan_hall_tick must preserve imminent weekly-rent prefund"
        );
        ws.sim.next_clan_hall_tick_ms = 0;
        let rent_due_ms = (hall_after.rent_due_at + 10) * 1000;
        assert!(crate::game_server::clan_hall::tick_clan_halls(
            &world, &store, &mut ws, rent_due_ms
        ));
        let hall_after_rent = store.lock().unwrap().clan_hall_by_id(hall_id).unwrap();
        assert_eq!(hall_after_rent.owner_clan_id, clan_b);
        assert_eq!(hall_after_rent.rent_due_at, hall_after.rent_due_at + 7 * 86_400);
        assert_eq!(store.lock().unwrap().bot_items_adena_total(lid_b), 0);
        let cwh_b_post = count_cwh_adena_rows_in_db(&db_path, clan_b).1;
        assert_eq!(
            bot_life_adena_in_db(&store, lid_b)
                + cwh_b_post
                + 8_500_000
                + weekly_rent
                + WAREHOUSE_DEPOSIT_FEE_PER_SLOT,
            start_b,
            "exact conservation across CWH deposit, winning bid, settlement, and weekly rent"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bot_enchant_rules_atomic_break_guards_and_reload_persistence() {
        let dir = std::env::temp_dir().join(format!(
            "l2_bot_enchant_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let db_path = dir.join("bot_enchant.sqlite");
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = Arc::new(
            LoadedWorldData::load_from_dir(&data_dir)
                .expect("load real C4 world data for enchant test"),
        );
        let (mut raw_store, _) = WorldStore::open(&db_path).expect("open store");
        raw_store.set_world_data(Arc::clone(&world));
        let store = Arc::new(Mutex::new(raw_store));
        let mut living = LivingWorld::default();
        living.initialized = true;
        let now_ms = 1_750_000_000_000i64;
        let mut cfg = profession_config();
        cfg.bot_population.enabled = true;

        // Resolve real D/C weapons & full-body armor dynamically from loaded C4 world data.
        let pick_item = |grade: &str, kind_prefix: &str, full_body: bool| -> (u32, String, i64, u32) {
            let mut found: Vec<(u32, String, i64, u32)> = world
                .item_wire
                .iter()
                .filter_map(|(&id, wire)| {
                    if id == 0 || wire.stackable {
                        return None;
                    }
                    if crate::game_server::olympiad::is_hero_weapon_unenchantable(id)
                        || crate::game_server::olympiad::is_hero_circlet(id)
                        || crate::game_server::olympiad::is_noblesse_tiara(id)
                        || l2_bot_economy_core::craft_shop_enchant::is_enchant_immune_item(id as i32)
                    {
                        return None;
                    }
                    let meta = world.static_world.get_item_meta(id)?;
                    if !meta.rank.eq_ignore_ascii_case(grade) || !meta.kind.starts_with(kind_prefix) {
                        return None;
                    }
                    if full_body && wire.slot != 15 {
                        return None;
                    }
                    if !full_body && kind_prefix.starts_with("Armor.") && wire.slot != 10 {
                        return None;
                    }
                    let tmpl = world.static_world.get_item(id)?;
                    if !(tmpl.price.is_finite() && tmpl.price >= 1.0) || tmpl.cristals == 0 {
                        return None;
                    }
                    Some((id, wire.name.clone(), tmpl.price.round() as i64, tmpl.cristals))
                })
                .collect();
            found.sort_by_key(|row| row.0);
            found.into_iter().next().expect("find matching C4 item")
        };

        let (d_wpn_id, d_wpn_name, d_wpn_price, d_wpn_crystals) = pick_item("D", "Weapon.", false);
        let (d_full_id, d_full_name, _d_full_price, _d_full_crystals) = pick_item("D", "Armor.", true);
        let (c_mage_id, c_mage_name, _c_mage_price, _c_mage_crystals) = world
            .item_wire
            .iter()
            .filter_map(|(&id, wire)| {
                let meta = world.static_world.get_item_meta(id)?;
                let tmpl = world.static_world.get_item(id)?;
                if !meta.rank.eq_ignore_ascii_case("C") || !meta.kind.starts_with("Weapon.") {
                    return None;
                }
                if !is_magic_weapon(
                    id,
                    crate::game_server::packets::rules_weapon_kind_id(&meta.kind),
                    tmpl.p_atk,
                    tmpl.m_atk,
                ) {
                    return None;
                }
                Some((id, wire.name.clone(), tmpl.price.round() as i64, tmpl.cristals))
            })
            .min_by_key(|row| row.0)
            .expect("find C-grade magic weapon");
        let (ng_wpn_id, ng_wpn_name) = (10u32, "Dagger".to_string());

        // 1. Validate scroll matching rejects NG items, mismatched grades, and mismatched categories.
        let d_wpn_scroll = resolve_scroll(955).expect("D weapon scroll");
        let d_arm_scroll = resolve_scroll(956).expect("D armor scroll");
        assert!(!valid_enchant_target(
            Some(ItemCategory::Weapon),
            EnchantGrade::None,
            ng_wpn_id as i32,
            1.0,
            d_wpn_scroll
        ));
        assert!(!valid_enchant_target(
            Some(ItemCategory::Weapon),
            EnchantGrade::C,
            c_mage_id as i32,
            1.0,
            d_wpn_scroll
        ));
        assert!(!valid_enchant_target(
            Some(ItemCategory::Armor),
            EnchantGrade::D,
            d_full_id as i32,
            1.0,
            d_wpn_scroll
        ));
        assert!(valid_enchant_target(
            Some(ItemCategory::Weapon),
            EnchantGrade::D,
            d_wpn_id as i32,
            1.0,
            d_wpn_scroll
        ));
        assert!(valid_enchant_target(
            Some(ItemCategory::Armor),
            EnchantGrade::D,
            d_full_id as i32,
            1.0,
            d_arm_scroll
        ));

        // Real scroll prices come directly from data/Items/Others/others.json.
        assert_eq!(bot_enchant_scroll_price(&world, 955), 50_000);
        assert_eq!(bot_enchant_scroll_price(&world, 956), 6_000);
        assert_eq!(bot_enchant_scroll_price(&world, 951), 110_000);
        assert_eq!(bot_enchant_scroll_price(&world, 952), 15_000);

        // Create test bots (cold, hot, seated shop, low-adena, C-grade mage).
        let spawn_bot = |living: &mut LivingWorld, seq: u64, level: i32, phase: &str, adena: i64| -> i64 {
            let mut b = make_bot(&world, &[], &store, seq, "human", seq, Some(level), now_ms, 78)
                .expect("create bot");
            b.phase = phase.to_string();
            b.adena = adena;
            b.activity = "hunting".to_string();
            let id = b.id;
            {
                let mut st = store.lock().unwrap();
                st.upsert_bot_life_states(&[bot_life_row(&b, now_ms)]).unwrap();
            }
            // Remove provisioned items so each test bot's inventory is explicit and exact.
            rusqlite::Connection::open(&db_path)
                .unwrap()
                .execute("DELETE FROM items WHERE characterId = ?1", rusqlite::params![id])
                .unwrap();
            living.add_bot(b);
            id
        };
        let cold_id = spawn_bot(&mut living, 10, 35, "cold", 5_000_000);
        let hot_id = spawn_bot(&mut living, 11, 35, "hot", 5_000_000);
        let shop_id = spawn_bot(&mut living, 12, 35, "cold", 5_000_000);
        let poor_id = spawn_bot(&mut living, 13, 35, "cold", 1_000);
        let c_mage_bot_id = spawn_bot(&mut living, 14, 45, "cold", 5_000_000);

        // Create an active AFK shop row for shop_id.
        {
            let mut st = store.lock().unwrap();
            let _ = st
                .open_bot_afk_trade_shop(
                    &NewAfkTradeShopSpec {
                        owner_id: shop_id,
                        store_type: 1,
                        title: "WTS Test".to_string(),
                        town: "Giran".to_string(),
                        loc_x: 82_000,
                        loc_y: 148_000,
                        loc_z: -3466,
                        head: 0,
                        package_sale: false,
                        escrow_adena: 0,
                        owner_adena_snapshot: Some(5_000_000),
                        lines: vec![NewAfkTradeLineSpec {
                            self_id: 1463,
                            name: "Soulshot: D-Grade".to_string(),
                            count: 10,
                            price: 15,
                            enchant: 0,
                            slot: 0,
                            stackable: true,
                        }],
                    },
                    now_ms,
                )
                .expect("create active shop");
        }

        let equip_one = |cid: i64, self_id: u32, name: &str, slot: i32| -> i64 {
            let mut st = store.lock().unwrap();
            let item = st
                .add_item(
                    cid,
                    AddItemSpec {
                        self_id,
                        name: name.to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap()
                .into_iter()
                .next()
                .unwrap();
            st.apply_equip_changes(
                cid,
                &[EquipStateChange {
                    item_id: item.id,
                    equipped: true,
                    slot,
                }],
            )
            .unwrap();
            item.id
        };

        let d_wpn_slot = world.item_wire[&d_wpn_id].slot as i32;
        let cold_wpn_item = equip_one(cold_id, d_wpn_id, &d_wpn_name, d_wpn_slot);
        let cold_full_item = equip_one(cold_id, d_full_id, &d_full_name, 15);
        let cold_ng_item = equip_one(cold_id, ng_wpn_id, &ng_wpn_name, 7);
        let hot_wpn_item = equip_one(hot_id, d_wpn_id, &d_wpn_name, d_wpn_slot);
        let shop_wpn_item = equip_one(shop_id, d_wpn_id, &d_wpn_name, d_wpn_slot);
        let poor_wpn_item = equip_one(poor_id, d_wpn_id, &d_wpn_name, d_wpn_slot);
        let mage_slot = world.item_wire[&c_mage_id].slot as i32;
        let mage_wpn_item = equip_one(c_mage_bot_id, c_mage_id, &c_mage_name, mage_slot);

        // 2. Safe enchant 0 -> +3 on D weapon and 0 -> +4 on D full-body armor (100% success, exact scroll debit).
        let mut expected_cold_adena = 5_000_000i64;
        for lv in 0..3i16 {
            let outcome = store
                .lock()
                .unwrap()
                .bot_enchant_equipped_item_atomic(&BotEnchantRequest {
                    character_id: cold_id,
                    target_item_id: cold_wpn_item,
                    target_self_id: d_wpn_id,
                    expected_enchant: lv,
                    scroll_cost: 50_000,
                    replacement_cost: d_wpn_price,
                    is_safe: true,
                    roll_pct: 99.9,
                    chance_pct: 100.0,
                    max_enchant: 6,
                    crystal_self_id: 1458,
                    crystal_name: "Crystal: D-Grade".to_string(),
                    crystal_amount: 0,
                    live_adena_snapshot: Some(expected_cold_adena),
                    now_ms,
                })
                .unwrap()
                .expect("safe weapon enchant committed");
            expected_cold_adena -= 50_000;
            assert_eq!(
                outcome,
                BotEnchantOutcome::Success {
                    item_id: cold_wpn_item,
                    self_id: d_wpn_id,
                    old_enchant: lv,
                    new_enchant: lv + 1,
                    adena_spent: 50_000,
                    post_db_adena: expected_cold_adena,
                }
            );
        }
        for lv in 0..4i16 {
            let outcome = store
                .lock()
                .unwrap()
                .bot_enchant_equipped_item_atomic(&BotEnchantRequest {
                    character_id: cold_id,
                    target_item_id: cold_full_item,
                    target_self_id: d_full_id,
                    expected_enchant: lv,
                    scroll_cost: 6_000,
                    replacement_cost: 50_000,
                    is_safe: true,
                    roll_pct: 99.9,
                    chance_pct: 100.0,
                    max_enchant: 7,
                    crystal_self_id: 1458,
                    crystal_name: "Crystal: D-Grade".to_string(),
                    crystal_amount: 0,
                    live_adena_snapshot: Some(expected_cold_adena),
                    now_ms,
                })
                .unwrap()
                .expect("safe full-body armor enchant committed");
            expected_cold_adena -= 6_000;
            assert_eq!(
                outcome,
                BotEnchantOutcome::Success {
                    item_id: cold_full_item,
                    self_id: d_full_id,
                    old_enchant: lv,
                    new_enchant: lv + 1,
                    adena_spent: 6_000,
                    post_db_adena: expected_cold_adena,
                }
            );
        }
        assert_eq!(bot_life_adena_in_db(&store, cold_id), expected_cold_adena);

        // 3. Over-enchant +3 -> +4 uses exact C4 curve: fighter 70% succeeds below 70.0, breaks at >= 70.0.
        let ecfg = &cfg.enchant;
        let fighter_chance = enchant_chance(
            l2_items_core::enchant_rules::EnchantCategory::Weapon,
            EnchantScrollType::Normal,
            false,
            1,
            false,
            3,
            ecfg,
        );
        assert_eq!(fighter_chance, 70.0);
        let mage_chance = enchant_chance(
            l2_items_core::enchant_rules::EnchantCategory::Weapon,
            EnchantScrollType::Normal,
            true,
            2,
            false,
            3,
            ecfg,
        );
        assert_eq!(mage_chance, 40.0);
        assert_eq!(mage_wpn_item > 0, true);

        let outcome_over_ok = store
            .lock()
            .unwrap()
            .bot_enchant_equipped_item_atomic(&BotEnchantRequest {
                character_id: cold_id,
                target_item_id: cold_wpn_item,
                target_self_id: d_wpn_id,
                expected_enchant: 3,
                scroll_cost: 50_000,
                replacement_cost: d_wpn_price,
                is_safe: false,
                roll_pct: 69.99,
                chance_pct: fighter_chance,
                max_enchant: 6,
                crystal_self_id: 1458,
                crystal_name: "Crystal: D-Grade".to_string(),
                crystal_amount: 0,
                live_adena_snapshot: Some(expected_cold_adena),
                now_ms,
            })
            .unwrap()
            .expect("over-enchant success committed");
        expected_cold_adena -= 50_000;
        assert_eq!(
            outcome_over_ok,
            BotEnchantOutcome::Success {
                item_id: cold_wpn_item,
                self_id: d_wpn_id,
                old_enchant: 3,
                new_enchant: 4,
                adena_spent: 50_000,
                post_db_adena: expected_cold_adena,
            }
        );

        // Over-enchant +4 -> +5 break (roll_pct == 70.0): deletes broken item, credits exact break_crystal_yield,
        // debits scroll_cost + replacement_cost, and equips fresh +0 replacement in same slot atomically.
        let expected_crystals = break_crystal_yield(d_wpn_crystals, "D", true, false, 4) as i64;
        assert!(expected_crystals > 0);
        let outcome_break = store
            .lock()
            .unwrap()
            .bot_enchant_equipped_item_atomic(&BotEnchantRequest {
                character_id: cold_id,
                target_item_id: cold_wpn_item,
                target_self_id: d_wpn_id,
                expected_enchant: 4,
                scroll_cost: 50_000,
                replacement_cost: d_wpn_price,
                is_safe: false,
                roll_pct: 70.0,
                chance_pct: fighter_chance,
                max_enchant: 6,
                crystal_self_id: 1458,
                crystal_name: "Crystal: D-Grade".to_string(),
                crystal_amount: expected_crystals,
                live_adena_snapshot: Some(expected_cold_adena),
                now_ms,
            })
            .unwrap()
            .expect("over-enchant break committed");
        expected_cold_adena -= 50_000 + d_wpn_price;
        match outcome_break {
            BotEnchantOutcome::BrokenReplaced {
                broken_item_id,
                replacement_item_id,
                self_id,
                old_enchant,
                crystal_self_id,
                crystal_amount,
                adena_spent,
                post_db_adena,
            } => {
                assert_eq!(broken_item_id, cold_wpn_item);
                assert_ne!(replacement_item_id, cold_wpn_item);
                assert_eq!(self_id, d_wpn_id);
                assert_eq!(old_enchant, 4);
                assert_eq!(crystal_self_id, 1458);
                assert_eq!(crystal_amount, expected_crystals);
                assert_eq!(adena_spent, 50_000 + d_wpn_price);
                assert_eq!(post_db_adena, expected_cold_adena);
                let conn = rusqlite::Connection::open(&db_path).unwrap();
                let broken_exists: i64 = conn
                    .query_row(
                        "SELECT COUNT(*) FROM items WHERE id = ?1",
                        rusqlite::params![broken_item_id],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert_eq!(broken_exists, 0);
                let (rep_enc, rep_eq, rep_slot): (i64, i64, i64) = conn
                    .query_row(
                        "SELECT enchant, equipped, slot FROM items WHERE id = ?1 AND characterId = ?2",
                        rusqlite::params![replacement_item_id, cold_id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .unwrap();
                assert_eq!((rep_enc, rep_eq, rep_slot), (0, 1, i64::from(d_wpn_slot)));
                let crys_total: i64 = conn
                    .query_row(
                        "SELECT COALESCE(SUM(amount), 0) FROM items WHERE characterId = ?1 AND selfId = 1458",
                        rusqlite::params![cold_id],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert_eq!(crys_total, expected_crystals);
            }
            other => panic!("expected BrokenReplaced, got {other:?}"),
        }

        // 4. Hot DB phase and active AFK shop defer cleanly (Ok(None)) for both higher and lower snapshots.
        for (blocked_id, item_id) in [(hot_id, hot_wpn_item), (shop_id, shop_wpn_item)] {
            let db_before = bot_life_adena_in_db(&store, blocked_id);
            for snap in [db_before + 500_000, db_before.saturating_sub(500_000)] {
                assert_eq!(
                    store
                        .lock()
                        .unwrap()
                        .bot_enchant_equipped_item_atomic(&BotEnchantRequest {
                            character_id: blocked_id,
                            target_item_id: item_id,
                            target_self_id: d_wpn_id,
                            expected_enchant: 0,
                            scroll_cost: 50_000,
                            replacement_cost: d_wpn_price,
                            is_safe: true,
                            roll_pct: 0.0,
                            chance_pct: 100.0,
                            max_enchant: 6,
                            crystal_self_id: 1458,
                            crystal_name: "Crystal: D-Grade".to_string(),
                            crystal_amount: 0,
                            live_adena_snapshot: Some(snap),
                            now_ms,
                        })
                        .unwrap(),
                    None
                );
                assert_eq!(bot_life_adena_in_db(&store, blocked_id), db_before);
                let enc: i64 = rusqlite::Connection::open(&db_path)
                    .unwrap()
                    .query_row(
                        "SELECT enchant FROM items WHERE id = ?1",
                        rusqlite::params![item_id],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert_eq!(enc, 0);
            }
        }

        // 5. Insufficient adena rejects cleanly without mutating DB (safe scroll & over-enchant replacement).
        assert!(store
            .lock()
            .unwrap()
            .bot_enchant_equipped_item_atomic(&BotEnchantRequest {
                character_id: poor_id,
                target_item_id: poor_wpn_item,
                target_self_id: d_wpn_id,
                expected_enchant: 0,
                scroll_cost: 50_000,
                replacement_cost: d_wpn_price,
                is_safe: true,
                roll_pct: 0.0,
                chance_pct: 100.0,
                max_enchant: 6,
                crystal_self_id: 1458,
                crystal_name: "Crystal: D-Grade".to_string(),
                crystal_amount: 0,
                live_adena_snapshot: Some(1_000),
                now_ms,
            })
            .is_err());
        assert_eq!(bot_life_adena_in_db(&store, poor_id), 1_000);
        let poor_enc: i64 = rusqlite::Connection::open(&db_path)
            .unwrap()
            .query_row(
                "SELECT enchant FROM items WHERE id = ?1",
                rusqlite::params![poor_wpn_item],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(poor_enc, 0);

        // Over-enchant without replacement cost coverage rejects cleanly.
        assert!(store
            .lock()
            .unwrap()
            .bot_enchant_equipped_item_atomic(&BotEnchantRequest {
                character_id: cold_id,
                target_item_id: cold_full_item,
                target_self_id: d_full_id,
                expected_enchant: 4,
                scroll_cost: 6_000,
                replacement_cost: 500_000,
                is_safe: false,
                roll_pct: 1.0,
                chance_pct: 50.0,
                max_enchant: 7,
                crystal_self_id: 1458,
                crystal_name: "Crystal: D-Grade".to_string(),
                crystal_amount: 0,
                live_adena_snapshot: Some(100_000),
                now_ms,
            })
            .is_err());

        // 6. Reloading WorldStore + LivingWorld::initialize never downgrades +4 full-body armor back to +0.
        drop(living);
        drop(store);
        let (mut reopened_raw, _) = WorldStore::open(&db_path).expect("reopen store");
        reopened_raw.set_world_data(Arc::clone(&world));
        let reopened = Arc::new(Mutex::new(reopened_raw));
        let mut reloaded = LivingWorld::default();
        reloaded.initialize(&world, &cfg, &reopened, now_ms + 1_000);
        let full_enc_after_reload: i64 = rusqlite::Connection::open(&db_path)
            .unwrap()
            .query_row(
                "SELECT enchant FROM items WHERE id = ?1",
                rusqlite::params![cold_full_item],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(full_enc_after_reload, 4);

        // Running LivingWorld::review_bot_enchanting enchants eligible cold bots (never hot/shop/poor/NG).
        reloaded.review_bot_enchanting(&world, &cfg, &reopened, now_ms + 200_000);
        let mage_enc: i64 = rusqlite::Connection::open(&db_path)
            .unwrap()
            .query_row(
                "SELECT enchant FROM items WHERE id = ?1",
                rusqlite::params![mage_wpn_item],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(mage_enc, 1, "eligible C-grade mage bot should safe-enchant weapon to +1");
        let hot_enc: i64 = rusqlite::Connection::open(&db_path)
            .unwrap()
            .query_row(
                "SELECT enchant FROM items WHERE id = ?1",
                rusqlite::params![hot_wpn_item],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(hot_enc, 0);
        let shop_enc: i64 = rusqlite::Connection::open(&db_path)
            .unwrap()
            .query_row(
                "SELECT enchant FROM items WHERE id = ?1",
                rusqlite::params![shop_wpn_item],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(shop_enc, 0);
        let full_enc_post_review: i64 = rusqlite::Connection::open(&db_path)
            .unwrap()
            .query_row(
                "SELECT enchant FROM items WHERE id = ?1",
                rusqlite::params![cold_full_item],
                |r| r.get(0),
            )
            .unwrap();
        assert!(full_enc_post_review >= 4, "reload/review must never downgrade +4 item");

        // In-memory bot.adena matches persisted bot_life_state.adena after review, and NG stays +0.
        let mage_idx = reloaded.by_id[&c_mage_bot_id];
        assert_eq!(
            reloaded.bots[mage_idx].adena,
            bot_life_adena_in_db(&reopened, c_mage_bot_id)
        );
        let ng_enc_post_review: i64 = rusqlite::Connection::open(&db_path)
            .unwrap()
            .query_row(
                "SELECT enchant FROM items WHERE id = ?1",
                rusqlite::params![cold_ng_item],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(ng_enc_post_review, 0, "NG item must remain unenchanted");

        // 7. safe_max == 0 and safe_max_full == 0 must NOT silently fall back to 3 / 4.
        let mut rng_seq = 0u64;
        let zero_safe_cfg = l2_items_core::enchant_rules::EnchantConfig {
            safe_max: 0,
            safe_max_full: 0,
            ..cfg.enchant
        };
        let d_wpn_rec = ItemRecord {
            id: 9001,
            self_id: d_wpn_id,
            name: d_wpn_name.clone(),
            amount: 1,
            enchant: 0,
            equipped: true,
            slot: d_wpn_slot,
            class1: 0,
            class2: 0,
        };
        let mut test_bot = reloaded.bots[mage_idx].clone();
        test_bot.adena = 10_000_000;
        let req_zero_wpn = plan_bot_enchant_request(
            &world,
            &zero_safe_cfg,
            &test_bot,
            &[d_wpn_rec.clone()],
            0,
            now_ms,
            &mut rng_seq,
        )
        .expect("plan with safe_max=0");
        assert!(!req_zero_wpn.is_safe);
        assert_eq!(req_zero_wpn.max_enchant, 3, "safe_max=0 caps over-enchant at 3, not 6");
        let d_full_rec = ItemRecord {
            id: 9002,
            self_id: d_full_id,
            name: d_full_name,
            amount: 1,
            enchant: 0,
            equipped: true,
            slot: 15,
            class1: 0,
            class2: 0,
        };
        let req_zero_full = plan_bot_enchant_request(
            &world,
            &zero_safe_cfg,
            &test_bot,
            &[d_full_rec],
            0,
            now_ms,
            &mut rng_seq,
        )
        .expect("plan with safe_max_full=0");
        assert!(!req_zero_full.is_safe);
        assert_eq!(
            req_zero_full.max_enchant, 3,
            "safe_max_full=0 caps over-enchant at 3, not 7"
        );

        // 8. C+ magic weapon at +3 uses 40% chance; D-grade magic weapon at +3 uses 70% chance.
        let c_mage_rec = ItemRecord {
            id: 9003,
            self_id: c_mage_id,
            name: c_mage_name,
            amount: 1,
            enchant: 3,
            equipped: true,
            slot: mage_slot,
            class1: 0,
            class2: 0,
        };
        let req_c_mage = plan_bot_enchant_request(
            &world,
            &cfg.enchant,
            &test_bot,
            &[c_mage_rec],
            0,
            now_ms,
            &mut rng_seq,
        )
        .expect("plan C+ magic weapon at +3");
        assert!(!req_c_mage.is_safe);
        assert_eq!(req_c_mage.chance_pct, 40.0);

        if let Some((d_mage_id, d_mage_name, d_mage_slot)) = world
            .item_wire
            .iter()
            .filter_map(|(&id, wire)| {
                let meta = world.static_world.get_item_meta(id)?;
                let tmpl = world.static_world.get_item(id)?;
                if !meta.rank.eq_ignore_ascii_case("D") || !meta.kind.starts_with("Weapon.") {
                    return None;
                }
                if !is_magic_weapon(
                    id,
                    crate::game_server::packets::rules_weapon_kind_id(&meta.kind),
                    tmpl.p_atk,
                    tmpl.m_atk,
                ) {
                    return None;
                }
                Some((id, wire.name.clone(), wire.slot as i32))
            })
            .min_by_key(|row| row.0)
        {
            let d_mage_rec = ItemRecord {
                id: 9004,
                self_id: d_mage_id,
                name: d_mage_name,
                amount: 1,
                enchant: 3,
                equipped: true,
                slot: d_mage_slot,
                class1: 0,
                class2: 0,
            };
            let req_d_mage = plan_bot_enchant_request(
                &world,
                &cfg.enchant,
                &test_bot,
                &[d_mage_rec],
                0,
                now_ms,
                &mut rng_seq,
            )
            .expect("plan D-grade magic weapon at +3");
            assert!(!req_d_mage.is_safe);
            assert_eq!(req_d_mage.chance_pct, 70.0);
        }

        // 9. Clan leader reserve refuses spending below BOT_LEADER_PERSONAL_RESERVE (1,000,000).
        let mut leader_bot = test_bot.clone();
        leader_bot.adena = 1_200_000;
        let d_wpn_plus3 = ItemRecord {
            enchant: 3,
            ..d_wpn_rec.clone()
        };
        let leader_over_cost = 50_000 + d_wpn_price;
        if leader_bot.adena < BOT_LEADER_PERSONAL_RESERVE + leader_over_cost {
            assert!(
                plan_bot_enchant_request(
                    &world,
                    &cfg.enchant,
                    &leader_bot,
                    &[d_wpn_plus3],
                    BOT_LEADER_PERSONAL_RESERVE,
                    now_ms,
                    &mut rng_seq,
                )
                .is_none(),
                "clan leader with 1.2M must refuse over-enchant that dips under 1M reserve"
            );
        }
        let mut tight_leader = test_bot.clone();
        tight_leader.adena = 1_040_000;
        assert!(
            plan_bot_enchant_request(
                &world,
                &cfg.enchant,
                &tight_leader,
                &[d_wpn_rec],
                BOT_LEADER_PERSONAL_RESERVE,
                now_ms,
                &mut rng_seq,
            )
            .is_none(),
            "clan leader with 1.04M must refuse 50k safe scroll that dips under 1M reserve"
        );
        // Verify review_bot_enchanting enforces leader reserve via self.clans too.
        let leader_id = {
            let mut b = make_bot(&world, &[], &reopened, 15, "human", 15, Some(35), now_ms, 78)
                .expect("create leader bot");
            b.phase = "cold".to_string();
            b.adena = 1_040_000;
            b.activity = "hunting".to_string();
            let id = b.id;
            {
                let mut st = reopened.lock().unwrap();
                st.upsert_bot_life_states(&[bot_life_row(&b, now_ms)]).unwrap();
            }
            rusqlite::Connection::open(&db_path)
                .unwrap()
                .execute("DELETE FROM items WHERE characterId = ?1", rusqlite::params![id])
                .unwrap();
            reloaded.add_bot(b);
            id
        };
        let leader_wpn = {
            let mut st = reopened.lock().unwrap();
            let item = st
                .add_item(
                    leader_id,
                    AddItemSpec {
                        self_id: d_wpn_id,
                        name: d_wpn_name.clone(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap()
                .into_iter()
                .next()
                .unwrap();
            st.apply_equip_changes(
                leader_id,
                &[EquipStateChange {
                    item_id: item.id,
                    equipped: true,
                    slot: d_wpn_slot,
                }],
            )
            .unwrap();
            item.id
        };
        reloaded.clans.push(SimClan {
            id: 99_999,
            name: "ReserveGuard".to_string(),
            level: 2,
            leader_id,
            members: vec![leader_id],
            founded_at: now_ms,
            at_war_with: Vec::new(),
        });
        reloaded.review_bot_enchanting(&world, &cfg, &reopened, now_ms + 300_000);
        let leader_enc: i64 = rusqlite::Connection::open(&db_path)
            .unwrap()
            .query_row(
                "SELECT enchant FROM items WHERE id = ?1",
                rusqlite::params![leader_wpn],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(leader_enc, 0, "review_bot_enchanting must honor clan leader 1M reserve");
        assert_eq!(bot_life_adena_in_db(&reopened, leader_id), 1_040_000);

        // 10. Immune items (hero weapon 6611 / hero circlet 6842) are rejected.
        for immune_id in [6611u32, 6842u32] {
            let immune_rec = ItemRecord {
                id: 9010,
                self_id: immune_id,
                name: "Immune".to_string(),
                amount: 1,
                enchant: 0,
                equipped: true,
                slot: 7,
                class1: 0,
                class2: 0,
            };
            assert!(
                plan_bot_enchant_request(
                    &world,
                    &cfg.enchant,
                    &test_bot,
                    &[immune_rec],
                    0,
                    now_ms,
                    &mut rng_seq,
                )
                .is_none(),
                "immune item {immune_id} must never be selected for bot enchanting"
            );
        }

        // 11. Unequipped item and expected_enchant mismatch reject cleanly in atomic helper.
        {
            let mut st = reopened.lock().unwrap();
            let unequipped_item = st
                .add_item(
                    cold_id,
                    AddItemSpec {
                        self_id: d_wpn_id,
                        name: d_wpn_name,
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap()
                .into_iter()
                .next()
                .unwrap();
            let cold_before = bot_life_adena_in_db_conn(&st, cold_id);
            assert!(st
                .bot_enchant_equipped_item_atomic(&BotEnchantRequest {
                    character_id: cold_id,
                    target_item_id: unequipped_item.id,
                    target_self_id: d_wpn_id,
                    expected_enchant: 0,
                    scroll_cost: 50_000,
                    replacement_cost: d_wpn_price,
                    is_safe: true,
                    roll_pct: 0.0,
                    chance_pct: 100.0,
                    max_enchant: 6,
                    crystal_self_id: 1458,
                    crystal_name: "Crystal: D-Grade".to_string(),
                    crystal_amount: 0,
                    live_adena_snapshot: Some(cold_before),
                    now_ms,
                })
                .is_err());
            assert!(st
                .bot_enchant_equipped_item_atomic(&BotEnchantRequest {
                    character_id: cold_id,
                    target_item_id: cold_full_item,
                    target_self_id: d_full_id,
                    expected_enchant: 0, // stale vs actual >= 4
                    scroll_cost: 6_000,
                    replacement_cost: 50_000,
                    is_safe: true,
                    roll_pct: 0.0,
                    chance_pct: 100.0,
                    max_enchant: 7,
                    crystal_self_id: 1458,
                    crystal_name: "Crystal: D-Grade".to_string(),
                    crystal_amount: 0,
                    live_adena_snapshot: Some(cold_before),
                    now_ms,
                })
                .is_err());
            assert_eq!(bot_life_adena_in_db_conn(&st, cold_id), cold_before);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn l2_4_cold_clan_war_pvp_skirmish_updates_state_persists_and_hydrates() {
        let (dir, store, world) = temp_dir("l2_4_cold_pvp");
        let now_ms = 1_700_000_000_000i64;
        let create_persisted_bot = |account: &str, name: &str, level: i32, class_id: u32, loc_x: i32| -> i64 {
            store
                .lock()
                .unwrap()
                .create_bot_character(
                    account,
                    name,
                    0,
                    0,
                    class_id as i32,
                    level,
                    (loc_x, 148_000, -3_466),
                    500.0,
                    500.0,
                    200.0,
                    200.0,
                )
                .unwrap()
        };
        let id_a = create_persisted_bot("bot_pvp_a", "WarBotA", 40, 2, 82_000);
        let id_b = create_persisted_bot("bot_pvp_b", "WarBotB", 42, 2, 82_050);
        let id_hot = create_persisted_bot("bot_pvp_hot", "HotBot", 41, 2, 82_100);
        let id_shop = create_persisted_bot("bot_pvp_shop", "ShopBot", 41, 56, 82_150);
        let id_dead = create_persisted_bot("bot_pvp_dead", "DeadBot", 41, 2, 82_200);
        let id_siege = create_persisted_bot("bot_pvp_siege", "SiegeBot", 41, 2, 82_210);
        let id_raid = create_persisted_bot("bot_pvp_raid", "RaidBot", 41, 2, 82_220);
        let id_obs_raid = create_persisted_bot("bot_pvp_obs", "ObsRaidBot", 41, 2, 82_230);
        let id_far = create_persisted_bot("bot_pvp_far", "FarLvlBot", 65, 2, 82_250);
        let id_oneway = create_persisted_bot("bot_pvp_one", "OneWayBot", 41, 2, 82_300);
        let id_bad_stats = create_persisted_bot("bot_pvp_bad", "BadStatsBot", 41, 2, 82_350);

        let mut living = LivingWorld::default();
        living.initialized = true;
        living.last_tick_ms = now_ms;
        living.next_pvp_review_ms = now_ms + PVP_REVIEW_INTERVAL_MS;
        let mk = |id: i64, acc: &str, name: &str, level: i32, clan_id: i64, phase: &str, activity: &str, dead: bool| {
            let mut b = cold_progress_bot(level, 40.0, 100.0, 10.0);
            b.id = id;
            b.account = acc.to_string();
            b.name = name.to_string();
            b.clan_id = clan_id;
            b.phase = phase.to_string();
            b.activity = activity.to_string();
            b.dead = dead;
            b.hp = if dead { 0.0 } else { 500.0 };
            b.max_hp = 500.0;
            b.current_region = "Giran".to_string();
            b.town = "Giran".to_string();
            b.next_resolve_ms = now_ms + 5_000;
            b.last_resolved_ms = now_ms;
            b
        };
        let mut bot_a = mk(id_a, "bot_pvp_a", "WarBotA", 40, 101, "cold", "hunting", false);
        bot_a.kills = 42;
        let mut bot_b = mk(id_b, "bot_pvp_b", "WarBotB", 42, 102, "cold", "hunting", false);
        bot_b.kills = 42;
        let mut obs_raid_bot = mk(id_obs_raid, "bot_pvp_obs", "ObsRaidBot", 41, 102, "cold", "hunting", false);
        obs_raid_bot.observing_raid = Some(25_001);
        living.add_bot(bot_a);
        living.add_bot(bot_b);
        living.add_bot(mk(id_hot, "bot_pvp_hot", "HotBot", 41, 102, "hot", "hunting", false));
        living.add_bot(mk(id_shop, "bot_pvp_shop", "ShopBot", 41, 102, "cold", "merchant", false));
        living.add_bot(mk(id_dead, "bot_pvp_dead", "DeadBot", 41, 102, "cold", "hunting", true));
        living.add_bot(mk(id_siege, "bot_pvp_siege", "SiegeBot", 41, 102, "cold", "siege", false));
        living.add_bot(mk(id_raid, "bot_pvp_raid", "RaidBot", 41, 102, "cold", "raid", false));
        living.add_bot(obs_raid_bot);
        living.add_bot(mk(id_far, "bot_pvp_far", "FarLvlBot", 65, 102, "cold", "hunting", false));
        living.add_bot(mk(id_oneway, "bot_pvp_one", "OneWayBot", 41, 103, "cold", "hunting", false));

        living.clans = vec![
            SimClan {
                id: 101,
                name: "AlphaWar".to_string(),
                level: 2,
                leader_id: id_a,
                members: vec![id_a],
                founded_at: now_ms,
                at_war_with: vec![102, 103], // mutual with 102, one-way with 103
            },
            SimClan {
                id: 102,
                name: "BetaWar".to_string(),
                level: 2,
                leader_id: id_b,
                members: vec![id_b, id_hot, id_shop, id_dead, id_siege, id_raid, id_obs_raid, id_far],
                founded_at: now_ms,
                at_war_with: vec![101],
            },
            SimClan {
                id: 103,
                name: "OneWayClan".to_string(),
                level: 2,
                leader_id: id_oneway,
                members: vec![id_oneway],
                founded_at: now_ms,
                at_war_with: Vec::new(),
            },
        ];

        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = true;
        cfg.bot_population.starter_bots_per_race = 0;
        cfg.clan_simulation.enabled = false;
        cfg.clan_wars.enabled = true;
        cfg.sieges.enabled = false;

        living.review_clan_war_pvp(&cfg, now_ms);

        let a = &living.bots[living.by_id[&id_a]];
        let b = &living.bots[living.by_id[&id_b]];
        assert_eq!(a.pvp + b.pvp, 1, "exactly one eligible winner gains +1 pvp");
        assert_eq!(a.kills, 42, "PvE kills must not change on clan-war PvP");
        assert_eq!(b.kills, 42, "PvE kills must not change on clan-war PvP");
        assert_eq!(a.karma, 0, "mutual clan war grants zero karma");
        assert_eq!(b.karma, 0, "mutual clan war grants zero karma");
        let (winner_id, loser_id) = if a.pvp == 1 { (id_a, id_b) } else { (id_b, id_a) };
        let loser = &living.bots[living.by_id[&loser_id]];
        assert!(loser.dead);
        assert_eq!(loser.hp, 0.0);
        assert_eq!(loser.deaths, 1);
        assert_eq!(loser.respawn_at_ms, now_ms + i64::try_from(BOT_REVIVE_MS).unwrap_or(8_000));
        assert_eq!(loser.last_resolved_ms, now_ms);
        assert!(
            living
                .events
                .iter()
                .any(|e| e.get("type").and_then(Value::as_str) == Some("pvp")),
            "expected pvp observer event"
        );
        // Negative controls: hot, merchant, dead, siege, raid, observing_raid, level-gap, and one-way war bots untouched.
        for skipped_id in [id_hot, id_shop, id_dead, id_siege, id_raid, id_obs_raid, id_far, id_oneway] {
            let skipped = &living.bots[living.by_id[&skipped_id]];
            assert_eq!(skipped.pvp, 0, "ineligible bot {skipped_id} must not gain pvp");
            assert_eq!(skipped.deaths, 0, "ineligible bot {skipped_id} must not die");
        }

        // Shutdown flush persists characters.pvp + statsJson kills/deaths once (idempotent).
        living.flush_on_shutdown(&store);
        let rev_after_first: i64 = {
            let st = store.lock().unwrap();
            let win_ch = st.character_by_id(winner_id).unwrap();
            let lose_ch = st.character_by_id(loser_id).unwrap();
            assert_eq!((win_ch.pvp, win_ch.pk, win_ch.karma), (1, 0, 0));
            assert_eq!((lose_ch.pvp, lose_ch.pk, lose_ch.karma), (0, 0, 0));
            let conn = rusqlite::Connection::open(dir.join("world.sqlite")).unwrap();
            conn.query_row(
                "SELECT simulationRevision FROM bot_life_state WHERE characterId = ?1",
                [winner_id],
                |r| r.get(0),
            )
            .unwrap()
        };
        living.flush_on_shutdown(&store);
        let rev_after_second: i64 = {
            let conn = rusqlite::Connection::open(dir.join("world.sqlite")).unwrap();
            conn.query_row(
                "SELECT simulationRevision FROM bot_life_state WHERE characterId = ?1",
                [winner_id],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(
            rev_after_second, rev_after_first,
            "duplicate flush_on_shutdown must not re-upsert bot_life_state"
        );

        // Seed malformed/negative statsJson kills/deaths row to ensure hydration coerces to 0.
        {
            let mut bad_row = bot_life_row(&mk(id_bad_stats, "bot_pvp_bad", "BadStatsBot", 41, 0, "cold", "hunting", false), now_ms);
            bad_row.stats_json = r#"{"kills":-5,"deaths":"bad"}"#.to_string();
            store.lock().unwrap().upsert_bot_life_states(&[bad_row]).unwrap();
        }

        // Reboot hydration restores pvp, kills, and deaths (coercing malformed kills/deaths to 0).
        let mut reboot = LivingWorld::default();
        reboot.initialize(&world, &cfg, &store, now_ms + 10_000);
        let win_re = &reboot.bots[reboot.by_id[&winner_id]];
        let lose_re = &reboot.bots[reboot.by_id[&loser_id]];
        let bad_re = &reboot.bots[reboot.by_id[&id_bad_stats]];
        assert_eq!(win_re.pvp, 1);
        assert_eq!(win_re.kills, 42);
        assert_eq!(lose_re.kills, 42);
        assert_eq!(lose_re.deaths, 1);
        assert_eq!((bad_re.kills, bad_re.deaths), (0, 0));

        // Revive loop clears death once BOT_REVIVE_MS elapses.
        living.tick(&world, &cfg, &store, now_ms + i64::try_from(BOT_REVIVE_MS).unwrap_or(8_000), &[]);
        let revived = &living.bots[living.by_id[&loser_id]];
        assert!(!revived.dead);
        assert_eq!(revived.hp, revived.max_hp);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn all_bot_shop_and_craft_title_templates_fit_29_ascii_chars() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&data_dir).expect("load world data");

        for &(_, title) in &MARKET_ITEMS {
            assert!(!title.is_empty());
            assert!(title.is_ascii(), "non-ASCII market title: {title:?}");
            assert!(
                title.len() <= 29,
                "market title {title:?} exceeds 29 chars ({})",
                title.len()
            );
            assert_eq!(title, title.trim());
        }

        for level in [10, 25, 50] {
            for store_type in [1u8, 3u8] {
                let (title, _, _) =
                    build_bot_afk_shop_lines(&world, level, store_type, 7, 500_000);
                assert!(!title.is_empty());
                assert!(title.is_ascii(), "non-ASCII AFK shop title: {title:?}");
                assert!(
                    title.len() <= 29,
                    "AFK shop title {title:?} exceeds 29 chars ({})",
                    title.len()
                );
                assert_eq!(title, title.trim());
            }
        }

        for idx in 0..CRAFT_STATION_COUNT {
            let station = craft_station_at(idx);
            assert!(!station.title.is_empty());
            assert!(
                station.title.is_ascii(),
                "non-ASCII craft station title: {:?}",
                station.title
            );
            assert!(
                station.title.len() <= 29,
                "craft station {} title {:?} exceeds 29 chars ({})",
                station.id,
                station.title,
                station.title.len()
            );
            assert_eq!(station.title, station.title.trim());
        }

        for bot_id in 0..CRAFT_STATION_COUNT as i64 {
            if let Some((title, _)) = build_craft_shop_entries(&world, bot_id, 50) {
                assert!(!title.is_empty() && title.is_ascii() && title.len() <= 29);
            }
        }
    }

    #[test]
    fn cold_siege_capture_requires_living_attacker_dominance() {
        let mut cfg = SimulationConfig::default();
        cfg.sieges.enabled = true;
        cfg.sieges.bot_sieges = false;

        let make_castle = |owner_clan_id: Option<i64>, regs: Vec<(i64, String)>| CastleState {
            id: 1,
            name: "Gludio".to_string(),
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            starts_at: 0,
            ends_at: 10_000,
            interval_ms: 100_000,
            lead_ms: 0,
            duration_ms: 10_000,
            active: true,
            score: 0.0,
            owner_clan_id,
            attacker_clan_id: Some(10),
            registrations: regs,
            route: None,
            route_requested: false,
            tax_percent: 0,
            treasury: 0,
        };
        let make_fighter = |id: i64, clan_id: i64, level: i32, activity: &str, dead: bool| {
            let mut b = cold_progress_bot(level, 40.0, 100.0, 10.0);
            b.id = id;
            b.clan_id = clan_id;
            b.activity = activity.to_string();
            b.dead = dead;
            b
        };

        // 1. Negative control: uncontested timeout with 0 living attackers (all dead) does NOT flip.
        let mut uncontested = LivingWorld::default();
        uncontested.clans.push(SimClan {
            id: 10,
            name: "GhostAttackers".to_string(),
            level: 4,
            leader_id: 1,
            members: vec![1],
            founded_at: 0,
            at_war_with: Vec::new(),
        });
        uncontested.add_bot(make_fighter(1, 10, 50, "siege", true));
        uncontested.sieges = vec![make_castle(None, Vec::new())];
        uncontested.tick_sieges(&cfg, 1_000);
        uncontested.tick_sieges(&cfg, 5_000);
        assert_eq!(uncontested.sieges[0].score, 0.0);
        uncontested.tick_sieges(&cfg, 10_000);
        assert_eq!(uncontested.sieges[0].owner_clan_id, None);
        assert_eq!(uncontested.bots[0].activity, "hunting");

        // 2. Negative control: stronger defending clan holds castle and prevents flip.
        let mut defender_hold = LivingWorld::default();
        defender_hold.clans.push(SimClan {
            id: 10,
            name: "WeakAttackers".to_string(),
            level: 4,
            leader_id: 1,
            members: vec![1, 2],
            founded_at: 0,
            at_war_with: Vec::new(),
        });
        defender_hold.clans.push(SimClan {
            id: 20,
            name: "StrongDefenders".to_string(),
            level: 5,
            leader_id: 3,
            members: vec![3, 4, 5],
            founded_at: 0,
            at_war_with: Vec::new(),
        });
        defender_hold.add_bot(make_fighter(1, 10, 40, "siege", false));
        defender_hold.add_bot(make_fighter(2, 10, 40, "siege", false));
        defender_hold.add_bot(make_fighter(3, 20, 50, "hunting", false));
        defender_hold.add_bot(make_fighter(4, 20, 50, "hunting", false));
        defender_hold.add_bot(make_fighter(5, 20, 50, "hunting", false));
        defender_hold.sieges = vec![make_castle(
            Some(20),
            vec![(20, "defender".to_string()), (10, "attacker".to_string())],
        )];
        defender_hold.tick_sieges(&cfg, 1_000);
        assert!(defender_hold.sieges[0].score < 0.0);
        defender_hold.tick_sieges(&cfg, 10_000);
        assert_eq!(defender_hold.sieges[0].owner_clan_id, Some(20));
        assert!(
            defender_hold
                .events
                .iter()
                .any(|e| e["summary"].as_str().is_some_and(|s| s.contains("defended castle"))),
            "expected defender-hold event"
        );

        // 3. Negative control: owned castle base garrison holds against a lone weak attacker.
        let mut garrison_hold = LivingWorld::default();
        garrison_hold.add_bot(make_fighter(1, 10, 40, "siege", false));
        garrison_hold.sieges = vec![make_castle(Some(99), Vec::new())];
        garrison_hold.tick_sieges(&cfg, 1_000);
        assert!(garrison_hold.sieges[0].score < 0.0);
        garrison_hold.tick_sieges(&cfg, 10_000);
        assert_eq!(garrison_hold.sieges[0].owner_clan_id, Some(99));

        // 4. Positive control: stronger attackers overcome defenders and capture castle.
        let mut attacker_win = LivingWorld::default();
        attacker_win.clans.push(SimClan {
            id: 10,
            name: "StrongAttackers".to_string(),
            level: 5,
            leader_id: 1,
            members: vec![1, 2, 3, 4],
            founded_at: 0,
            at_war_with: Vec::new(),
        });
        attacker_win.clans.push(SimClan {
            id: 20,
            name: "WeakDefenders".to_string(),
            level: 4,
            leader_id: 5,
            members: vec![5],
            founded_at: 0,
            at_war_with: Vec::new(),
        });
        for id in 1..=4 {
            attacker_win.add_bot(make_fighter(id, 10, 55, "siege", false));
        }
        attacker_win.add_bot(make_fighter(5, 20, 40, "hunting", false));
        attacker_win.sieges = vec![make_castle(Some(20), Vec::new())];
        attacker_win.tick_sieges(&cfg, 1_000);
        assert!(attacker_win.sieges[0].score > 0.0);
        attacker_win.tick_sieges(&cfg, 10_000);
        assert_eq!(attacker_win.sieges[0].owner_clan_id, Some(10));

        // 5. Abandoned-siege decay: stale positive score decays to 0 when attackers die.
        let mut abandoned = LivingWorld::default();
        abandoned.add_bot(make_fighter(1, 10, 50, "siege", true));
        let mut c = make_castle(None, Vec::new());
        c.score = 1.0;
        abandoned.sieges = vec![c];
        abandoned.tick_sieges(&cfg, 1_000);
        assert_eq!(abandoned.sieges[0].score, 0.0);
        abandoned.tick_sieges(&cfg, 10_000);
        assert_eq!(abandoned.sieges[0].owner_clan_id, None);

        // 6. Negative control (monotonicity): adding a weak Lv40 owner bot (0 < power < 60)
        // must NOT weaken an owned castle below BASE_OWNED_CASTLE_GARRISON_POWER (60.0).
        let mut garrison_floor = LivingWorld::default();
        garrison_floor.add_bot(make_fighter(1, 10, 50, "siege", false));
        garrison_floor.add_bot(make_fighter(2, 99, 40, "hunting", false));
        garrison_floor.sieges = vec![make_castle(Some(99), Vec::new())];
        garrison_floor.tick_sieges(&cfg, 1_000);
        assert!(
            garrison_floor.sieges[0].score < 0.0,
            "owned castle with one Lv40 bot must still hold against a lone Lv50 attacker"
        );
        garrison_floor.tick_sieges(&cfg, 10_000);
        assert_eq!(garrison_floor.sieges[0].owner_clan_id, Some(99));

        // 7. Negative control: unapproved `defender_pending` clan and defender bots busy
        // `siege`-ing another castle do NOT add defender power.
        let mut pending_def = LivingWorld::default();
        pending_def.add_bot(make_fighter(1, 10, 40, "siege", false));
        pending_def.add_bot(make_fighter(2, 50, 70, "hunting", false));
        pending_def.add_bot(make_fighter(3, 60, 70, "siege", false));
        pending_def.sieges = vec![make_castle(
            None,
            vec![
                (50, "defender_pending".to_string()),
                (60, "defender".to_string()),
            ],
        )];
        pending_def.tick_sieges(&cfg, 1_000);
        assert_eq!(
            pending_def.sieges[0].score, 1.0,
            "defender_pending and bots sieging elsewhere must not reduce attacker pressure"
        );

        // 8. Negative control: owned castle with 0 living attackers floors score at >= 0.0
        // instead of accumulating negative debt before attackers arrive.
        let mut owned_idle = LivingWorld::default();
        owned_idle.add_bot(make_fighter(1, 10, 50, "siege", true));
        let mut owned_castle = make_castle(Some(99), Vec::new());
        owned_castle.score = 0.0;
        owned_idle.sieges = vec![owned_castle];
        owned_idle.tick_sieges(&cfg, 1_000);
        assert_eq!(owned_idle.sieges[0].score, 0.0);
        owned_idle.sieges[0].score = 0.5;
        owned_idle.tick_sieges(&cfg, 2_000);
        assert_eq!(owned_idle.sieges[0].score, 0.0);
        owned_idle.sieges[0].score = -5.0;
        owned_idle.tick_sieges(&cfg, 3_000);
        assert_eq!(
            owned_idle.sieges[0].score, -5.0,
            "already-negative score must stay -5.0 when attackers wipe out"
        );
    }

    #[test]
    fn cold_siege_defender_rally_and_release_controls() {
        let mut cfg = SimulationConfig::default();
        cfg.sieges.enabled = true;
        cfg.sieges.bot_sieges = false;

        let make_castle = |id: u32,
                           name: &str,
                           owner_clan_id: Option<i64>,
                           attacker_clan_id: Option<i64>,
                           regs: Vec<(i64, String)>| CastleState {
            id,
            name: name.to_string(),
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            starts_at: 0,
            ends_at: 10_000,
            interval_ms: 100_000,
            lead_ms: 0,
            duration_ms: 10_000,
            active: true,
            score: 0.0,
            owner_clan_id,
            attacker_clan_id,
            registrations: regs,
            route: None,
            route_requested: false,
            tax_percent: 0,
            treasury: 0,
        };
        let make_bot = |id: i64, clan_id: i64, level: i32, activity: &str, dead: bool| {
            let mut b = cold_progress_bot(level, 40.0, 100.0, 10.0);
            b.id = id;
            b.clan_id = clan_id;
            b.activity = activity.to_string();
            b.dead = dead;
            b
        };
        let add_clan = |lw: &mut LivingWorld, id: i64, name: &str, members: Vec<i64>| {
            lw.clans.push(SimClan {
                id,
                name: name.to_string(),
                level: 5,
                leader_id: members[0],
                members,
                founded_at: 0,
                at_war_with: Vec::new(),
            });
        };

        // 1. Positive + negative controls on single active siege:
        //    Owner (clan 20) + approved defender ally (clan 30) rally to `siege_defend`
        //    and push score strictly harder than the 60.0 base garrison floor.
        //    Excluded: dead, seated merchant, party_companion, attacker clan 10 (even with
        //    a stale defender registration), `defender_pending` (clan 40), and a clan 30 bot
        //    already attacking (`siege`).
        let mut lw = LivingWorld::default();
        add_clan(&mut lw, 10, "Attackers", vec![1]);
        add_clan(&mut lw, 20, "Owners", vec![2, 3, 4, 5]);
        add_clan(&mut lw, 30, "Allies", vec![6, 7]);
        add_clan(&mut lw, 40, "Pending", vec![8]);
        lw.add_bot(make_bot(1, 10, 100, "siege", false));
        lw.add_bot(make_bot(2, 20, 50, "hunting", false));
        lw.add_bot(make_bot(3, 20, 50, "hunting", true));
        lw.add_bot(make_bot(4, 20, 50, "merchant", false));
        lw.add_bot(make_bot(5, 20, 50, "party_companion", false));
        lw.add_bot(make_bot(6, 30, 50, "hunting", false));
        lw.add_bot(make_bot(7, 30, 50, "siege", false));
        lw.add_bot(make_bot(8, 40, 80, "hunting", false));
        lw.sieges = vec![make_castle(
            1,
            "Gludio",
            Some(20),
            Some(10),
            vec![
                (10, "defender".to_string()),
                (30, "defender".to_string()),
                (40, "defender_pending".to_string()),
            ],
        )];
        lw.tick_sieges(&cfg, 1_000);
        // Expected living defender power = bot 2 (50) + bot 6 (50) = 100.0 (vs attacker 100.0 -> delta 0.0).
        // Without rally (or if only 60.0 floor applied), delta would be (100 - 60) / 100 = +0.4.
        assert_eq!(lw.sieges[0].score, 0.0, "owner + approved ally rally must counter equal attacker");
        assert_eq!(lw.bots[0].activity, "siege");
        assert_eq!(lw.bots[1].activity, "siege_defend");
        assert_eq!(lw.siege_defenders.get(&2), Some(&1));
        assert_eq!(lw.bots[2].activity, "hunting", "dead bot must not rally");
        assert_eq!(lw.bots[3].activity, "merchant", "seated merchant must not rally");
        assert_eq!(lw.bots[4].activity, "party_companion", "party companion must not rally");
        assert_eq!(lw.bots[5].activity, "siege_defend");
        assert_eq!(lw.siege_defenders.get(&6), Some(&1));
        assert_eq!(lw.bots[6].activity, "siege", "active attacker must not rally as defender");
        assert_eq!(lw.bots[7].activity, "hunting", "defender_pending must not rally");
        assert!(
            lw.events
                .iter()
                .any(|e| e["summary"].as_str().is_some_and(|s| s.contains("rallied") && s.contains("Gludio"))),
            "expected defender rally event"
        );

        // Mid-siege state change: bot 2 becomes seated merchant -> pruned without overwriting activity,
        // dropping living defender power from 100 to 50 (floored to 60.0 -> delta = +0.4).
        lw.bots[1].activity = "merchant".to_string();
        lw.tick_sieges(&cfg, 2_000);
        assert_eq!(lw.bots[1].activity, "merchant");
        assert!(!lw.siege_defenders.contains_key(&2));
        assert!((lw.sieges[0].score - 0.4).abs() < 1e-9);

        // Siege end releases remaining defenders and attackers back to hunting.
        lw.tick_sieges(&cfg, 10_000);
        assert_eq!(lw.bots[0].activity, "hunting");
        assert_eq!(lw.bots[5].activity, "hunting");
        assert!(lw.siege_defenders.is_empty());

        // 2. Multi-castle positive control: a clan defending castle 1 and castle 2 must NOT
        //    double-count its bots across both castles; ending castle 1 releases only castle 1's bots.
        let mut multi = LivingWorld::default();
        add_clan(&mut multi, 10, "AttA", vec![1]);
        add_clan(&mut multi, 11, "AttB", vec![2]);
        add_clan(&mut multi, 20, "SharedDef", vec![3]);
        multi.add_bot(make_bot(1, 10, 100, "siege", false));
        multi.add_bot(make_bot(2, 11, 100, "siege", false));
        multi.add_bot(make_bot(3, 20, 80, "hunting", false));
        let mut castle_b = make_castle(2, "Dion", Some(20), Some(11), vec![]);
        castle_b.ends_at = 20_000;
        multi.sieges = vec![
            make_castle(1, "Gludio", Some(20), Some(10), vec![]),
            castle_b,
        ];
        multi.tick_sieges(&cfg, 1_000);
        assert_eq!(multi.siege_defenders.get(&3), Some(&1), "bot 3 binds to castle 1 only");
        // Castle 1: attacker 100 vs defender 80 -> +0.2; Castle 2: attacker 100 vs floor 60 -> +0.4.
        assert!((multi.sieges[0].score - 0.2).abs() < 1e-9);
        assert!((multi.sieges[1].score - 0.4).abs() < 1e-9);
        // When castle 1 ends at 10_000, bot 3 is released from castle 1 and immediately
        // re-rallies to still-active castle 2 (delta +0.2 instead of +0.4 -> 0.6 total).
        multi.tick_sieges(&cfg, 10_000);
        assert_eq!(multi.siege_defenders.get(&3), Some(&2));
        assert_eq!(multi.bots[2].activity, "siege_defend");
        assert!((multi.sieges[1].score - 0.6).abs() < 1e-9);
        // When castle 2 ends at 20_000, bot 3 returns cleanly to hunting.
        multi.tick_sieges(&cfg, 20_000);
        assert_eq!(multi.bots[2].activity, "hunting");
        assert!(multi.siege_defenders.is_empty());

        // 3. Ending a siege with attacker_clan_id = None still releases defenders cleanly.
        let mut no_att = LivingWorld::default();
        add_clan(&mut no_att, 20, "Owners", vec![1]);
        no_att.add_bot(make_bot(1, 20, 50, "hunting", false));
        no_att.sieges = vec![make_castle(1, "Gludio", Some(20), None, vec![])];
        no_att.tick_sieges(&cfg, 1_000);
        assert_eq!(no_att.bots[0].activity, "siege_defend");
        assert_eq!(no_att.siege_defenders.get(&1), Some(&1));
        no_att.tick_sieges(&cfg, 10_000);
        assert_eq!(no_att.bots[0].activity, "hunting");
        assert!(no_att.siege_defenders.is_empty());
    }

    #[test]
    fn market_listing_for_bot_propagates_nonzero_enchant_and_clamps_negative() {
        let world = LoadedWorldData::minimal_builtin();
        let make_shop_bot = |enchant: i32| {
            let mut b = cold_progress_bot(40, 40.0, 100.0, 10.0);
            b.id = 777;
            b.activity = "merchant".to_string();
            b.town = "Giran".to_string();
            b.merchant_title = Some("Enchanted".to_string());
            b.afk_shop = Some(AfkBotShop {
                shop_id: 1,
                store_type: 1,
                title: "Enchanted".to_string(),
                package_sale: false,
                escrow_adena: 0,
                revision: 1,
                lines: vec![AfkTradeLineRow {
                    id: 11,
                    shop_id: 1,
                    source_object_id: None,
                    self_id: 75,
                    name: "Caliburs".to_string(),
                    count: 1,
                    initial_count: 1,
                    price: 1_000_000,
                    enchant,
                    slot: 0,
                    stackable: false,
                }],
            });
            b
        };
        let pos = market_listing_for_bot(&world, &make_shop_bot(7)).expect("afk listing");
        assert_eq!(pos.enchant, 7);
        assert_eq!(pos.source, MARKET_SOURCE_AFK_TRADE);
        let clamped = market_listing_for_bot(&world, &make_shop_bot(-3)).expect("afk listing");
        assert_eq!(clamped.enchant, 0);
        assert_eq!(clamped.source, MARKET_SOURCE_AFK_TRADE);
        let mut synthetic = cold_progress_bot(40, 40.0, 100.0, 10.0);
        synthetic.id = 778;
        synthetic.town = "Giran".to_string();
        synthetic.merchant_title = Some("Fallback".to_string());
        let syn = market_listing_for_bot(&world, &synthetic).expect("synthetic listing");
        assert_eq!(syn.enchant, 0);
        assert_eq!(syn.source, MARKET_SOURCE_BOT_MERCHANT_FALLBACK);
    }

    #[test]
    fn bot_only_party_keeps_slot_during_errand_and_clamps_population_cap() {
        let mut living = LivingWorld::default();
        let mut a = cold_progress_bot(30, 30.0, 100.0, 10.0);
        a.id = 1;
        a.activity = "hunting".to_string();
        a.party_id = Some("native_party_1".to_string());
        let mut b = a.clone();
        b.id = 2;
        b.activity = "shopping".to_string();
        b.town = "Giran".to_string();
        living.add_bot(a);
        living.add_bot(b);
        living.parties.push(SimParty {
            id: "native_party_1".to_string(),
            members: vec![1, 2],
        });
        living.form_parties();
        assert_eq!(living.parties.len(), 1, "shopping errand must preserve bot-only party");
        assert_eq!(living.bots[0].party_id.as_deref(), Some("native_party_1"));
        assert_eq!(living.bots[1].party_id.as_deref(), Some("native_party_1"));

        // Permanent merchant departure still dissolves a 2-bot party.
        living.bots[1].activity = "merchant".to_string();
        living.form_parties();
        assert!(living.parties.is_empty());
        assert_eq!(living.bots[0].party_id, None);

        // Hard bot cap clamps even when config struct fields are manually raised.
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.max_bots = 5_000;
        cfg.bot_population.max_playing_population = 5_000;
        cfg.bot_population.generated_cold_batch_size = 50;
        living.bots.clear();
        living.by_id.clear();
        living.pending_spawns.clear();
        for _ in 0..50 {
            living.schedule_wave(&cfg, 1_000);
        }
        assert_eq!(
            living.pending_spawns.len(),
            crate::config::HARD_MAX_BOT_POPULATION as usize
        );
    }

    #[test]
    fn form_parties_skips_already_grouped_bot_without_breaking_same_spot_clan() {
        let mut living = LivingWorld::default();
        let make_bot = |id: i64, clan_id: i64| {
            let mut b = cold_progress_bot(40, 40.0, 100.0, 10.0);
            b.id = id;
            b.activity = "hunting".to_string();
            b.spot_id = "shared_spot".to_string();
            b.clan_id = clan_id;
            b.party_id = None;
            b
        };
        // Interleaved clans at the same spot: clan 10 takes indices 0 & 2; clan 20 at
        // index 1 must skip already-used index 2 and still pair with index 3.
        living.add_bot(make_bot(1, 10));
        living.add_bot(make_bot(2, 20));
        living.add_bot(make_bot(3, 10));
        living.add_bot(make_bot(4, 20));
        living.form_parties();
        assert_eq!(living.parties.len(), 2);
        let mut groups: Vec<Vec<i64>> = living
            .parties
            .iter()
            .map(|p| {
                let mut m = p.members.clone();
                m.sort_unstable();
                m
            })
            .collect();
        groups.sort();
        assert_eq!(groups, vec![vec![1, 3], vec![2, 4]]);
    }

    #[test]
    fn form_parties_tops_up_and_merges_compatible_same_spot_parties() {
        let mut living = LivingWorld::default();
        let make_bot = |id: i64, clan_id: i64, spot: &str| {
            let mut b = cold_progress_bot(40, 40.0, 100.0, 10.0);
            b.id = id;
            b.activity = "hunting".to_string();
            b.spot_id = spot.to_string();
            b.clan_id = clan_id;
            b.party_id = None;
            b
        };
        // Two existing 2-member parties at the same spot & clan merge into 4;
        // a free compatible bot tops it up to 5; a different-clan party and a
        // raiding party stay separate.
        for id in [1, 2, 3, 4, 5] {
            living.add_bot(make_bot(id, 10, "s1"));
        }
        for id in [6, 7] {
            living.add_bot(make_bot(id, 20, "s1"));
        }
        for id in [8, 9] {
            let mut b = make_bot(id, 10, "s1");
            b.observing_raid = Some(1_000_001);
            living.add_bot(b);
        }
        living.bots[0].party_id = Some("p1".to_string());
        living.bots[1].party_id = Some("p1".to_string());
        living.bots[2].party_id = Some("p2".to_string());
        living.bots[3].party_id = Some("p2".to_string());
        living.bots[5].party_id = Some("p_other_clan".to_string());
        living.bots[6].party_id = Some("p_other_clan".to_string());
        living.bots[7].party_id = Some("p_raid".to_string());
        living.bots[8].party_id = Some("p_raid".to_string());
        living.parties = vec![
            SimParty { id: "p1".to_string(), members: vec![1, 2] },
            SimParty { id: "p2".to_string(), members: vec![3, 4] },
            SimParty { id: "p_other_clan".to_string(), members: vec![6, 7] },
            SimParty { id: "p_raid".to_string(), members: vec![8, 9] },
        ];
        living.form_parties();
        assert_eq!(living.parties.len(), 3);
        let p1 = living.parties.iter().find(|p| p.id == "p1").expect("p1");
        let mut p1m = p1.members.clone();
        p1m.sort_unstable();
        assert_eq!(p1m, vec![1, 2, 3, 4, 5]);
        for id in [1, 2, 3, 4, 5] {
            let idx = living.by_id[&id];
            assert_eq!(living.bots[idx].party_id.as_deref(), Some("p1"));
        }
        assert!(living.parties.iter().any(|p| p.id == "p_other_clan" && p.members == vec![6, 7]));
        assert!(living.parties.iter().any(|p| p.id == "p_raid" && p.members == vec![8, 9]));
    }

    #[test]
    fn fresh_db_bootstrap_places_bots_in_canonical_race_starting_villages() {
        use l2_bot_ops_core::leveling_routes::derive_starter_regions;
        use std::collections::BTreeMap;

        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real C4 data"));

        let race_name = |race: i32| match race {
            0 => "Human",
            1 => "Elf",
            2 => "Dark Elf",
            3 => "Orc",
            4 => "Dwarf",
            _ => "Unknown",
        };
        let race_classes: &[(i32, &str, u32)] = &[
            (0, "Human Fighter", 0),
            (0, "Human Mystic", 10),
            (1, "Elf", 18),
            (2, "Dark Elf", 31),
            (3, "Orc", 44),
            (4, "Dwarf", 53),
        ];

        // Report spots loaded from real C4 data per starter region.
        let mut spots_1_8: BTreeMap<String, usize> = BTreeMap::new();
        let mut spots_1_19: BTreeMap<String, usize> = BTreeMap::new();
        let built_spots = build_spots(&world);
        for s in &built_spots {
            let reg = derive_starter_regions(f64::from(s.x), f64::from(s.y))
                .first()
                .copied()
                .unwrap_or("mainland");
            if s.npc_level <= 8.0 {
                *spots_1_8.entry(reg.to_string()).or_default() += 1;
            }
            if s.npc_level <= 19.0 {
                *spots_1_19.entry(reg.to_string()).or_default() += 1;
            }
        }
        eprintln!(
            "=== Built spots ({} total) === lv1-8={:?} lv1-19={:?}",
            built_spots.len(),
            spots_1_8,
            spots_1_19
        );

        let print_snapshot = |label: &str, max_bots: u32, living: &LivingWorld| {
            let mut by_race: BTreeMap<&str, usize> = BTreeMap::new();
            let mut hunters_ok: BTreeMap<&str, usize> = BTreeMap::new();
            let mut hunters_total: BTreeMap<&str, usize> = BTreeMap::new();
            let mut by_race_town: BTreeMap<(&str, String), usize> = BTreeMap::new();
            let mut merchants_by_race_town: BTreeMap<(&str, String), usize> = BTreeMap::new();
            let mut lv1_total = 0usize;
            let mut lv1_home_ok = 0usize;
            for b in &living.bots {
                let rn = race_name(b.race);
                *by_race.entry(rn).or_default() += 1;
                let actual_town = regional_town(
                    f64::from(b.loc_x),
                    f64::from(b.loc_y),
                    f64::from(b.loc_z),
                )
                .town
                .name
                .to_string();
                let expected_town = region_town_for_race(b.race);
                if b.level < 20 {
                    if b.activity == "merchant" {
                        *merchants_by_race_town
                            .entry((rn, actual_town.clone()))
                            .or_default() += 1;
                    } else {
                        *hunters_total.entry(rn).or_default() += 1;
                        if actual_town == expected_town {
                            *hunters_ok.entry(rn).or_default() += 1;
                        }
                        *by_race_town.entry((rn, actual_town.clone())).or_default() += 1;
                    }
                    if b.level == 1 && b.activity != "merchant" {
                        lv1_total += 1;
                        if actual_town == expected_town {
                            lv1_home_ok += 1;
                        }
                    }
                }
            }
            eprintln!(
                "--- [{label}] maxBots={max_bots} live={} pending={} lv1_home={lv1_home_ok}/{lv1_total} ---",
                living.bots.len(),
                living.pending_spawns.len(),
            );
            eprintln!("  by_race={:?}", by_race);
            for rn in ["Human", "Elf", "Dark Elf", "Orc", "Dwarf"] {
                let ok = hunters_ok.get(rn).copied().unwrap_or(0);
                let tot = hunters_total.get(rn).copied().unwrap_or(0);
                let towns: BTreeMap<String, usize> = by_race_town
                    .iter()
                    .filter(|((r, _), _)| *r == rn)
                    .map(|((_, t), &c)| (t.clone(), c))
                    .collect();
                let mtowns: BTreeMap<String, usize> = merchants_by_race_town
                    .iter()
                    .filter(|((r, _), _)| *r == rn)
                    .map(|((_, t), &c)| (t.clone(), c))
                    .collect();
                eprintln!(
                    "  {rn:8}: lv<20 hunters_in_home={ok:3}/{tot:3} hunter_towns={towns:?} merchant_towns={mtowns:?}"
                );
            }
        };

        struct RemoveDirOnDrop(std::path::PathBuf);

        impl Drop for RemoveDirOnDrop {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        let mut check_100_ok = true;
        let mut check_200_ok = true;
        let mut check_cap_ok = true;
        let mut check_aoi_ok = true;
        let mut check_de_merchants_ok = true;

        for &max_bots in &[20u32, 50, 100, 200, 500, 750] {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "l2-living-starts-{max_bots}-{}-{nanos}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            let _dir_guard = RemoveDirOnDrop(dir.clone());
            let (mut st, _) = WorldStore::open(&dir.join("world.sqlite")).unwrap();
            st.set_world_data(Arc::clone(&world));
            let store = Arc::new(Mutex::new(st));

            let mut config = SimulationConfig::default();
            config.general = GeneralConfig::default();
            config.bot_population = BotPopulationConfig::default();
            config.bot_population.enabled = true;
            config.bot_population.max_bots = max_bots;
            config.seven_signs.enabled = false;
            config.sieges.enabled = false;
            config.clan_simulation.enabled = false;

            let base_now = 1_700_000_000_000i64;
            let mut living = LivingWorld::default();
            living.initialize(&world, &config, &store, base_now);

            // Drain initial starter wave (8 bots/tick) with no players online.
            let mut now = base_now;
            living.tick(&world, &config, &store, now, &[]);
            if max_bots == 100 || max_bots == 200 {
                print_snapshot("after_tick1", max_bots, &living);
            }
            for _ in 0..25 {
                now += 100;
                if living.pending_spawns.is_empty() {
                    break;
                }
                living.tick(&world, &config, &store, now, &[]);
            }
            print_snapshot("after_starters", max_bots, &living);

            if living.bots.len() > max_bots as usize {
                check_cap_ok = false;
            }

            if max_bots == 100 || max_bots == 200 {
                for race in 0..=4 {
                    let rn = race_name(race);
                    let tot = living
                        .bots
                        .iter()
                        .filter(|b| b.race == race && b.level < 20 && b.activity != "merchant")
                        .count();
                    assert!(
                        tot > 0,
                        "maxBots={max_bots} (after_starters): expected >0 Lv<20 hunters for {rn}"
                    );
                }
                let mut hunters_mismatch = 0usize;
                for b in &living.bots {
                    if b.level < 20 && b.activity != "merchant" {
                        let actual_town = regional_town(
                            f64::from(b.loc_x),
                            f64::from(b.loc_y),
                            f64::from(b.loc_z),
                        )
                        .town
                        .name;
                        if actual_town != region_town_for_race(b.race) {
                            hunters_mismatch += 1;
                        }
                    }
                }
                if max_bots == 100 && hunters_mismatch > 0 {
                    check_100_ok = false;
                }
                if max_bots == 200 && hunters_mismatch > 0 {
                    check_200_ok = false;
                }

                // AoI visibility around fresh Lv1 players at every race's C4 spawn and village plaza.
                eprintln!("  AoI visibility around fresh Lv1 spawns (maxBots={max_bots}):");
                for &(race, label, class_id) in race_classes {
                    let sp = world.default_spawn_for_class(class_id);
                    let c2000 = living
                        .bots
                        .iter()
                        .filter(|b| {
                            flat_dist(
                                f64::from(b.loc_x),
                                f64::from(b.loc_y),
                                f64::from(sp.loc_x),
                                f64::from(sp.loc_y),
                            ) <= 2000.0
                        })
                        .count();
                    let c3200 = living
                        .bots
                        .iter()
                        .filter(|b| {
                            flat_dist(
                                f64::from(b.loc_x),
                                f64::from(b.loc_y),
                                f64::from(sp.loc_x),
                                f64::from(sp.loc_y),
                            ) <= 3200.0
                        })
                        .count();
                    let c7600 = living
                        .bots
                        .iter()
                        .filter(|b| {
                            flat_dist(
                                f64::from(b.loc_x),
                                f64::from(b.loc_y),
                                f64::from(sp.loc_x),
                                f64::from(sp.loc_y),
                            ) <= 7600.0
                        })
                        .count();
                    let town_name = region_town_for_race(race);
                    let plaza = find_plaza(town_name).unwrap();
                    let pc = plaza.travel_center.unwrap();
                    let plaza_c3200 = living
                        .bots
                        .iter()
                        .filter(|b| {
                            flat_dist(
                                f64::from(b.loc_x),
                                f64::from(b.loc_y),
                                f64::from(pc.loc_x),
                                f64::from(pc.loc_y),
                            ) <= 3200.0
                        })
                        .count();
                    eprintln!(
                        "    {label:14} spawn=({:7},{:7},{:5}): <=2000:{c2000:2} <=3200:{c3200:2} <=7600:{c7600:2} | {town_name} plaza<=3200:{plaza_c3200:2}",
                        sp.loc_x, sp.loc_y, sp.loc_z
                    );
                    if max_bots == 200 && (c2000 == 0 || c3200 == 0) {
                        check_aoi_ok = false;
                    }
                }

                // Advance past cold resolve intervals + first generated wave.
                let wave_target = base_now + config.bot_population.generated_cold_seed_delay_ms as i64 + 1_000;
                now = wave_target;
                for _ in 0..10 {
                    living.tick(&world, &config, &store, now, &[]);
                    now += 6_000;
                }
                print_snapshot("after_wave1_and_resolves", max_bots, &living);
                for race in 0..=4 {
                    let rn = race_name(race);
                    let tot = living
                        .bots
                        .iter()
                        .filter(|b| b.race == race && b.level < 20 && b.activity != "merchant")
                        .count();
                    assert!(
                        tot > 0,
                        "maxBots={max_bots} (after_wave1): expected >0 Lv<20 hunters for {rn}"
                    );
                }
                let wave_hunters_mismatch = living
                    .bots
                    .iter()
                    .filter(|b| {
                        b.level < 20
                            && b.activity != "merchant"
                            && regional_town(
                                f64::from(b.loc_x),
                                f64::from(b.loc_y),
                                f64::from(b.loc_z),
                            )
                            .town
                            .name
                                != region_town_for_race(b.race)
                    })
                    .count();
                if max_bots == 100 && wave_hunters_mismatch > 0 {
                    check_100_ok = false;
                }
                if max_bots == 200 && wave_hunters_mismatch > 0 {
                    check_200_ok = false;
                }
                // Confirm a fresh Lv1 Dark Elf player at Shilen Temple promotes real
                // Dark Elf bots to phase == "hot" within server.rs DEFAULT_AOI_RADIUS (2000u).
                if max_bots == 200 {
                    let de_spawn = world.default_spawn_for_class(31);
                    living.tick(
                        &world,
                        &config,
                        &store,
                        now + 100,
                        &[(9_999_001, f64::from(de_spawn.loc_x), f64::from(de_spawn.loc_y))],
                    );
                    let hot_de_in_2000 = living
                        .bots
                        .iter()
                        .filter(|b| {
                            b.race == 2
                                && b.phase == "hot"
                                && flat_dist(
                                    f64::from(b.loc_x),
                                    f64::from(b.loc_y),
                                    f64::from(de_spawn.loc_x),
                                    f64::from(de_spawn.loc_y),
                                ) <= 2000.0
                        })
                        .count();
                    let hot_de_in_3200 = living
                        .bots
                        .iter()
                        .filter(|b| {
                            b.race == 2
                                && b.phase == "hot"
                                && flat_dist(
                                    f64::from(b.loc_x),
                                    f64::from(b.loc_y),
                                    f64::from(de_spawn.loc_x),
                                    f64::from(de_spawn.loc_y),
                                ) <= 3200.0
                        })
                        .count();
                    eprintln!(
                        "  Dark Elf hot promotion check (after_wave1): <=2000:{hot_de_in_2000} <=3200:{hot_de_in_3200}"
                    );
                    assert!(
                        hot_de_in_2000 >= 1,
                        "fresh Lv1 Dark Elf player must promote >=1 Dark Elf bot to hot within 2000u (DEFAULT_AOI_RADIUS)"
                    );
                    assert!(
                        hot_de_in_3200 >= 1,
                        "fresh Lv1 Dark Elf player must promote >=1 Dark Elf bot to hot within 3200u"
                    );
                }
                let any_starter_non_dwarf_merch = living.bots.iter().any(|b| {
                    b.race == 2
                        && b.level < 20
                        && b.activity == "merchant"
                        && b.town == "Dark Elven Village"
                });
                if !any_starter_non_dwarf_merch {
                    check_de_merchants_ok = false;
                }
            }
        }

        // Deterministic parity check: non-dwarf <Lv20 merchants (seq % 12 == 0)
        // must split between Giran and their home starter village instead of 100% Giran.
        let mut giran_m = 0usize;
        let mut home_m = 0usize;
        for k in 0..120u64 {
            let seq = k * 12;
            let (town, _) = select_merchant_market_town(seq, 10, 0, (26_716.0, 11_680.0));
            if town == "Giran" {
                giran_m += 1;
            } else if town == "Dark Elven Village" {
                home_m += 1;
            } else {
                panic!("unexpected starter merchant town {town} for Dark Elf origin");
            }
        }
        assert!(giran_m > 30 && home_m > 30, "expected ~50/50 split: giran={giran_m} home={home_m}");

        assert!(check_cap_ok, "initialize() exceeded max_bots cap");
        assert!(check_100_ok, "maxBots=100 has Lv<20 hunters outside their race starting village");
        assert!(check_200_ok, "maxBots=200 has Lv<20 hunters outside their race starting village");
        assert!(check_aoi_ok, "maxBots=200 fresh Lv1 player spawn has 0 bots within 2000u/3200u AoI");
        assert!(check_de_merchants_ok, "no Dark Elf Lv<20 merchant stayed in Dark Elven Village");
    }

    fn assert_party_indexes_consistent(living: &LivingWorld) {
        assert_eq!(living.party_by_id.len(), living.parties.len(), "party_by_id len mismatch");
        assert_eq!(living.party_meta.len(), living.parties.len(), "party_meta len mismatch");
        let mut expected_bot_links = 0usize;
        for (idx, party) in living.parties.iter().enumerate() {
            assert_eq!(living.party_by_id.get(&party.id).copied(), Some(idx));
            let meta = living
                .party_meta(&party.id)
                .expect("party_meta entry must exist");
            assert!(
                party.members.contains(&meta.leader_id),
                "leader {} must belong to party {}",
                meta.leader_id,
                party.id
            );
            assert_eq!(living.party_leader(&party.id), Some(meta.leader_id));
            assert_eq!(living.party_by_id(&party.id).map(|p| p.id.as_str()), Some(party.id.as_str()));
            for &mid in &party.members {
                expected_bot_links += 1;
                assert_eq!(
                    living.party_id_for_bot(mid),
                    Some(party.id.as_str()),
                    "bot_to_party mismatch for bot {mid}"
                );
                assert_eq!(
                    living.party_for_bot(mid).map(|p| p.id.as_str()),
                    Some(party.id.as_str())
                );
                assert_eq!(
                    living.party_members_of_bot(mid),
                    Some(party.members.as_slice())
                );
                if let Some(&bidx) = living.by_id.get(&mid) {
                    assert_eq!(
                        living.bots[bidx].party_id.as_deref(),
                        Some(party.id.as_str()),
                        "bot.party_id mismatch for bot {mid}"
                    );
                }
            }
        }
        assert_eq!(living.bot_to_party.len(), expected_bot_links, "stale bot_to_party entries");
    }

    #[test]
    fn hydrate_parties_from_bots_rebuilds_advances_seq_and_clears_zombies() {
        let mut living = LivingWorld::default();
        let make_member = |id: i64, role: &str, level: i32, activity: &str, pid: Option<&str>| {
            let mut b = cold_progress_bot(level, f64::from(level), 100.0, 10.0);
            b.id = id;
            b.role = role.to_string();
            b.activity = activity.to_string();
            b.spot_id = format!("spot_{id}");
            b.party_id = pid.map(str::to_string);
            b
        };

        let mut dps = make_member(10, "dd", 40, "hunting", Some("native_party_42"));
        dps.spot_id = "old_spot".to_string();
        dps.loc_x = 12_000;
        dps.loc_y = 22_000;
        dps.loc_z = -3_000;

        let mut tank = make_member(20, "tank", 38, "hunting", Some("native_party_42"));
        tank.spot_id = "party_spot".to_string();
        tank.mob_id = 20_555;
        tank.mob_name = "PartyMob".to_string();
        tank.loc_x = 45_000;
        tank.loc_y = 55_000;
        tank.loc_z = -3_100;
        tank.spot_x = 45_000;
        tank.spot_y = 55_000;
        tank.spot_z = -3_100;

        let mut shopper = make_member(30, "healer", 39, "shopping", Some("native_party_42"));
        shopper.town = "Giran".to_string();
        shopper.loc_x = 81_920;
        shopper.loc_y = 148_000;
        shopper.loc_z = -3_464;

        let singleton = make_member(40, "dd", 35, "hunting", Some("native_party_99"));
        let blank_pid = make_member(41, "dd", 35, "hunting", Some("   "));
        let merch_pair_a = make_member(50, "dd", 35, "hunting", Some("native_party_7"));
        let merch_pair_b = make_member(51, "dd", 35, "merchant", Some("native_party_7"));
        let grouped_pair_a = make_member(60, "dd", 35, "hunting", Some("native_party_8"));
        let grouped_pair_b = make_member(61, "dd", 35, "grouped", Some("native_party_8"));
        let free_a = make_member(70, "dd", 35, "hunting", None);
        let free_b = make_member(71, "dd", 35, "hunting", None);
        let mut free_a = free_a;
        let mut free_b = free_b;
        free_a.spot_id = "fresh_spot".to_string();
        free_b.spot_id = "fresh_spot".to_string();

        for b in [
            dps,
            tank,
            shopper,
            singleton,
            blank_pid,
            merch_pair_a,
            merch_pair_b,
            grouped_pair_a,
            grouped_pair_b,
            free_a,
            free_b,
        ] {
            living.add_bot(b);
        }

        living.hydrate_parties_from_bots();
        assert_party_indexes_consistent(&living);
        assert_eq!(living.parties.len(), 1);
        assert_eq!(living.party_seq, 99, "party_seq must advance past max native_party_<N> seen");
        assert_eq!(living.party_leader("native_party_42"), Some(20), "tank must be elected leader");
        assert_eq!(living.parties[0].members[0], 20);
        assert_eq!(living.party_spot_id("native_party_42"), Some("party_spot"));
        assert_eq!(living.party_anchor("native_party_42"), Some((45_000, 55_000, -3_100)));

        // Hunting dps aligns to tank's shared spot/target without teleporting persisted loc.
        let dps_after = &living.bots[living.by_id[&10]];
        assert_eq!(dps_after.spot_id, "party_spot");
        assert_eq!(dps_after.mob_id, 20_555);
        assert_eq!((dps_after.target_x, dps_after.target_y, dps_after.target_z), (45_000, 55_000, -3_100));
        assert_eq!((dps_after.loc_x, dps_after.loc_y, dps_after.loc_z), (12_000, 22_000, -3_000));
        assert_eq!(dps_after.activity, "hunting");

        // Town-errand shopper retains its party slot and stays in Giran.
        let shopper_after = &living.bots[living.by_id[&30]];
        assert_eq!(shopper_after.party_id.as_deref(), Some("native_party_42"));
        assert_eq!((shopper_after.loc_x, shopper_after.loc_y, shopper_after.loc_z), (81_920, 148_000, -3_464));
        assert_eq!(shopper_after.town, "Giran");

        // Zombie, singleton, blank, merchant-broken, and grouped-broken party_ids are cleared.
        for cleared_id in [40, 41, 50, 51, 60, 61] {
            assert_eq!(
                living.bots[living.by_id[&cleared_id]].party_id,
                None,
                "bot {cleared_id} must have cleared party_id"
            );
            assert_eq!(living.party_id_for_bot(cleared_id), None);
        }

        // Next formed party uses native_party_100 (zero party_seq collision).
        living.form_parties();
        assert_party_indexes_consistent(&living);
        assert_eq!(living.party_id_for_bot(70), Some("native_party_100"));
        assert_eq!(living.party_id_for_bot(71), Some("native_party_100"));
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn initialize_hydrates_persisted_parties_and_clears_singleton_and_merchant() {
        let (dir, store, world) = temp_dir("hydrate_parties");
        let now = 50_000i64;
        let spots = vec![BotSpot {
            key: "dion:20040".to_string(),
            x: 15_631,
            y: 142_885,
            z: -2_680,
            npc_id: 20_040,
            npc_name: "DionTestMob".to_string(),
            npc_level: 25.0,
            npc_exp: 100.0,
            npc_sp: 10.0,
            npc_max_hp: 100.0,
        }];
        let mut seed_reg = ShopPlacesRegistry::new();
        let mut a = make_bot_with_class(
            &world, &spots, &store, 1, "human", 1, Some(25), now, 78, Some(4), Some(&mut seed_reg), None,
        )
        .expect("bot a");
        let mut b = make_bot_with_class(
            &world, &spots, &store, 2, "human", 2, Some(26), now, 78, Some(4), Some(&mut seed_reg), None,
        )
        .expect("bot b");
        let mut c = make_bot_with_class(
            &world, &spots, &store, 3, "human", 3, Some(25), now, 78, Some(4), Some(&mut seed_reg), None,
        )
        .expect("bot c");
        let mut d = make_bot_with_class(
            &world, &spots, &store, 4, "human", 4, Some(25), now, 78, Some(4), Some(&mut seed_reg), None,
        )
        .expect("bot d");
        let mut e = make_bot_with_class(
            &world, &spots, &store, 5, "human", 5, Some(25), now, 78, Some(4), Some(&mut seed_reg), None,
        )
        .expect("bot e");
        a.activity = "hunting".to_string();
        a.party_id = Some("native_party_15".to_string());
        a.spot_id = "dion:20040".to_string();
        a.loc_x = 15_700;
        a.loc_y = 142_900;
        a.loc_z = -2_680;
        b.activity = "hunting".to_string();
        b.party_id = Some("native_party_15".to_string());
        b.spot_id = "dion:20040".to_string();
        b.loc_x = 15_800;
        b.loc_y = 143_000;
        b.loc_z = -2_680;
        c.activity = "hunting".to_string();
        c.party_id = Some("native_party_21".to_string());
        d.activity = "hunting".to_string();
        d.party_id = Some("native_party_5".to_string());
        e.activity = "merchant".to_string();
        e.party_id = Some("native_party_5".to_string());
        store
            .lock()
            .unwrap()
            .upsert_bot_life_states(&[
                bot_life_row(&a, now),
                bot_life_row(&b, now),
                bot_life_row(&c, now),
                bot_life_row(&d, now),
                bot_life_row(&e, now),
            ])
            .unwrap();

        let mut living = LivingWorld::default();
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = true;
        cfg.bot_population.starter_bots_per_race = 0;
        cfg.clan_simulation.enabled = false;
        cfg.sieges.enabled = false;
        living.initialize(&world, &cfg, &store, now);
        assert_party_indexes_consistent(&living);
        assert_eq!(living.party_seq, 21);
        assert_eq!(living.parties.len(), 1);
        assert_eq!(living.party_id_for_bot(a.id), Some("native_party_15"));
        assert_eq!(living.party_id_for_bot(b.id), Some("native_party_15"));
        for cleared in [c.id, d.id, e.id] {
            assert_eq!(living.party_id_for_bot(cleared), None);
            assert_eq!(living.bots[living.by_id[&cleared]].party_id, None);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn form_parties_rehunt_and_respawn_align_to_shared_party_anchor() {
        let (dir, store, world) = temp_dir("rehunt_respawn");
        let now = 100_000i64;
        let mut living = LivingWorld::default();
        living.initialized = true;
        living.last_tick_ms = now;
        living.next_clan_review_ms = now + 999_999;
        living.next_pvp_review_ms = now + 999_999;
        living.next_cwh_review_ms = now + 999_999;
        living.next_ch_review_ms = now + 999_999;
        living.next_enchant_review_ms = now + 999_999;
        living.next_cold_economy_review_ms = now + 999_999;
        living.next_cold_manor_review_ms = now + 999_999;
        living.next_cold_seven_signs_review_ms = now + 999_999;
        living.cold_epics.next_review_ms = now + 999_999;
        living.cold_olympiad.next_review_ms = now + 999_999;
        living.next_party_ms = now + 999_999;
        living.next_siege_tick_ms = now + 999_999;
        living.next_raid_review_ms = now + 999_999;
        living.next_market_ms = now + 999_999;
        living.next_persist_ms = now + 999_999;
        living.spots = vec![
            BotSpot {
                key: "low_spot".to_string(),
                x: 10_000,
                y: 20_000,
                z: -3_000,
                npc_id: 20_001,
                npc_name: "LowMob".to_string(),
                npc_level: 10.0,
                npc_exp: 10_000.0,
                npc_sp: 50.0,
                npc_max_hp: 10.0,
            },
            BotSpot {
                key: "high_spot".to_string(),
                x: 50_000,
                y: 60_000,
                z: -3_200,
                npc_id: 20_002,
                npc_name: "HighMob".to_string(),
                npc_level: 20.0,
                npc_exp: 500.0,
                npc_sp: 50.0,
                npc_max_hp: 500.0,
            },
        ];

        let mut leader = cold_progress_bot(10, 10.0, 500_000.0, 10.0);
        leader.id = 1;
        leader.role = "tank".to_string();
        leader.home_region = "human".to_string();
        leader.spot_id = "low_spot".to_string();
        leader.loc_x = 10_500;
        leader.loc_y = 20_500;
        leader.loc_z = -3_000;
        leader.last_resolved_ms = now - 5_000;
        leader.next_resolve_ms = now;

        let mut follower = leader.clone();
        follower.id = 2;
        follower.role = "dd".to_string();
        follower.loc_x = 12_000;
        follower.loc_y = 22_000;
        follower.loc_z = -3_000;
        follower.mob_exp = 0.0;
        follower.next_resolve_ms = now + 999_999;

        living.add_bot(leader);
        living.add_bot(follower);
        living.form_parties();
        assert_party_indexes_consistent(&living);
        let pid = living.party_id_for_bot(1).expect("party formed").to_string();
        assert_eq!(living.party_leader(&pid), Some(1));
        assert_eq!(living.party_anchor(&pid), Some((10_500, 20_500, -3_000)));
        assert_eq!(living.bots[living.by_id[&1]].activity, "hunting");
        assert_eq!(living.bots[living.by_id[&2]].activity, "hunting");
        assert_eq!(
            (living.bots[living.by_id[&2]].loc_x, living.bots[living.by_id[&2]].loc_y),
            (10_500, 20_500),
            "follower must align to tank leader anchor on form"
        );

        // Cold leader levels up -> party meta and cold follower move together to high_spot.
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = true;
        cfg.clan_simulation.enabled = false;
        cfg.sieges.enabled = false;
        let mut cleared = Vec::new();
        let mut wars = HashSet::new();
        living.tick_with_sieges(&world, &cfg, &store, now, &[], &mut [], &mut cleared, &[], &mut wars);
        assert_party_indexes_consistent(&living);
        assert!(living.bots[living.by_id[&1]].level >= 20, "leader must level past 20 to trigger rehunt");
        assert_eq!(living.party_spot_id(&pid), Some("high_spot"));
        assert_eq!(living.party_anchor(&pid), Some((50_000, 60_000, -3_200)));
        let f_after = &living.bots[living.by_id[&2]];
        assert_eq!(f_after.spot_id, "high_spot");
        assert_eq!((f_after.loc_x, f_after.loc_y, f_after.loc_z), (50_000, 60_000, -3_200));

        // Cold follower levels up -> stays on party shared spot/anchor instead of scattering.
        living.bots[living.by_id[&1]].next_resolve_ms = now + 999_999;
        let f_lvl = &mut living.bots[living.by_id[&2]];
        f_lvl.level = 10;
        f_lvl.exp = 0;
        f_lvl.mob_level = 10.0;
        f_lvl.mob_exp = 500_000.0;
        f_lvl.mob_max_hp = 10.0;
        f_lvl.last_resolved_ms = now - 5_000;
        f_lvl.next_resolve_ms = now + 5;
        living.tick_with_sieges(&world, &cfg, &store, now + 6, &[], &mut [], &mut cleared, &[], &mut wars);
        assert_eq!(living.party_spot_id(&pid), Some("high_spot"));
        assert_eq!(living.bots[living.by_id[&2]].spot_id, "high_spot");
        assert_eq!(
            (living.bots[living.by_id[&2]].loc_x, living.bots[living.by_id[&2]].loc_y),
            (50_000, 60_000),
            "follower level-up must keep it at the shared party anchor"
        );

        // Cold follower dies away from anchor -> respawn returns it to party anchor.
        let f_mut = &mut living.bots[living.by_id[&2]];
        f_mut.dead = true;
        f_mut.respawn_at_ms = now + 10;
        f_mut.loc_x = 1_000;
        f_mut.loc_y = 2_000;
        f_mut.loc_z = -3_000;
        f_mut.next_resolve_ms = now + 999_999;
        living.bots[living.by_id[&1]].next_resolve_ms = now + 999_999;
        living.tick_with_sieges(&world, &cfg, &store, now + 20, &[], &mut [], &mut cleared, &[], &mut wars);
        let f_rev = &living.bots[living.by_id[&2]];
        assert!(!f_rev.dead);
        assert_eq!((f_rev.loc_x, f_rev.loc_y, f_rev.loc_z), (50_000, 60_000, -3_200));

        // Hot follower dies away from anchor -> revives in place with stale target redirected to anchor.
        let f_hot = &mut living.bots[living.by_id[&2]];
        f_hot.phase = "hot".to_string();
        f_hot.dead = true;
        f_hot.respawn_at_ms = now + 30;
        f_hot.loc_x = 50_200;
        f_hot.loc_y = 60_100;
        f_hot.loc_z = -3_200;
        f_hot.target_x = 99_999;
        f_hot.target_y = 99_999;
        f_hot.target_z = -3_200;
        let players = [(999_999i64, 50_200.0, 60_100.0)];
        living.tick_with_sieges(&world, &cfg, &store, now + 40, &players, &mut [], &mut cleared, &[], &mut wars);
        let f_hot_after = &living.bots[living.by_id[&2]];
        assert!(!f_hot_after.dead);
        assert_eq!((f_hot_after.loc_x, f_hot_after.loc_y), (50_200, 60_100));
        assert_eq!((f_hot_after.target_x, f_hot_after.target_y), (50_000, 60_000));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn tick_copromotes_eligible_hunting_party_mates_and_demotes_cleanly() {
        let (dir, store, world) = temp_dir("copromote_phase");
        let now = 300_000i64;
        let mut living = LivingWorld::default();
        living.initialized = true;
        living.next_clan_review_ms = now + 999_999;
        living.next_pvp_review_ms = now + 999_999;
        living.next_cwh_review_ms = now + 999_999;
        living.next_ch_review_ms = now + 999_999;
        living.next_enchant_review_ms = now + 999_999;
        living.next_cold_economy_review_ms = now + 999_999;
        living.next_cold_manor_review_ms = now + 999_999;
        living.next_cold_seven_signs_review_ms = now + 999_999;
        living.cold_epics.next_review_ms = now + 999_999;
        living.cold_olympiad.next_review_ms = now + 999_999;
        living.next_party_ms = now + 999_999;
        living.next_siege_tick_ms = now + 999_999;
        living.next_raid_review_ms = now + 999_999;
        living.next_market_ms = now + 999_999;
        living.next_persist_ms = now + 999_999;

        let make = |id: i64, activity: &str, x: i32, dead: bool| {
            let mut b = cold_progress_bot(30, 30.0, 0.0, 0.0);
            b.id = id;
            b.activity = activity.to_string();
            b.party_id = Some("p_co".to_string());
            b.spot_id = "spot_co".to_string();
            b.loc_x = x;
            b.loc_y = 10_000;
            b.loc_z = -3_000;
            b.dead = dead;
            b.respawn_at_ms = now + 999_999;
            b.next_resolve_ms = now + 999_999;
            b
        };
        living.add_bot(make(1, "hunting", 10_000, false));
        living.add_bot(make(2, "hunting", 11_200, false)); // 1200u from leader, 3000u from player
        living.add_bot(make(3, "hunting", 11_600, false)); // 1600u from leader -> excluded
        living.add_bot(make(4, "shopping", 10_200, false)); // town errand -> excluded
        living.add_bot(make(5, "hunting", 10_100, true)); // dead -> excluded
        living.parties.push(SimParty {
            id: "p_co".to_string(),
            members: vec![1, 2, 3, 4, 5],
        });
        living.rebuild_party_indexes();

        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = true;
        cfg.bot_population.activation_radius = 2_000.0;
        cfg.clan_simulation.enabled = false;
        cfg.sieges.enabled = false;
        let players = [(999_999i64, 8_050.0, 10_000.0)];
        let mut cleared = Vec::new();
        let mut wars = HashSet::new();
        living.tick_with_sieges(&world, &cfg, &store, now, &players, &mut [], &mut cleared, &[], &mut wars);

        assert_eq!(living.bots[living.by_id[&1]].phase, "hot");
        assert_eq!(living.bots[living.by_id[&2]].phase, "hot", "eligible hunting mate within 1500u must co-promote");
        assert_eq!(living.bots[living.by_id[&3]].phase, "cold", "mate >= 1500u must stay cold");
        assert_eq!(living.bots[living.by_id[&4]].phase, "cold", "town-errand mate must stay cold");
        assert_eq!(living.bots[living.by_id[&5]].phase, "cold", "dead mate must stay cold");

        // Spectator moves away -> leader and co-promoted mate demote together.
        let far_players = [(999_999i64, 90_000.0, 90_000.0)];
        living.tick_with_sieges(&world, &cfg, &store, now + 100, &far_players, &mut [], &mut cleared, &[], &mut wars);
        assert_eq!(living.bots[living.by_id[&1]].phase, "cold");
        assert_eq!(living.bots[living.by_id[&2]].phase, "cold");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn town_errand_retains_party_slot_and_returns_to_party_anchor() {
        let mut living = LivingWorld::default();
        let now = 500_000i64;
        living.last_tick_ms = now;
        living.spots = vec![BotSpot {
            key: "random_other_spot".to_string(),
            x: 1_111,
            y: 2_222,
            z: -3_000,
            npc_id: 20_099,
            npc_name: "OtherMob".to_string(),
            npc_level: 30.0,
            npc_exp: 100.0,
            npc_sp: 10.0,
            npc_max_hp: 100.0,
        }];
        let mut leader = cold_progress_bot(30, 30.0, 100.0, 10.0);
        leader.id = 1;
        leader.role = "tank".to_string();
        leader.activity = "hunting".to_string();
        leader.spot_id = "party_shared_spot".to_string();
        leader.loc_x = 50_000;
        leader.loc_y = 60_000;
        leader.loc_z = -3_200;
        leader.spot_x = 50_000;
        leader.spot_y = 60_000;
        leader.spot_z = -3_200;
        leader.party_id = Some("native_party_1".to_string());

        let mut shopper = leader.clone();
        shopper.id = 2;
        shopper.role = "dd".to_string();
        shopper.activity = "shopping".to_string();
        shopper.town = "Giran".to_string();
        shopper.current_region = "Giran".to_string();
        shopper.loc_x = 81_920;
        shopper.loc_y = 148_000;
        shopper.loc_z = -3_464;
        shopper.activity_started_ms = now - 200_000;

        living.add_bot(leader);
        living.add_bot(shopper);
        for extra in 3..=16i64 {
            let mut b = cold_progress_bot(30, 30.0, 100.0, 10.0);
            b.id = extra;
            b.activity = "shopping".to_string();
            b.town = "Giran".to_string();
            b.activity_started_ms = now;
            living.add_bot(b);
        }
        living.parties.push(SimParty {
            id: "native_party_1".to_string(),
            members: vec![1, 2],
        });
        living.rebuild_party_indexes();
        assert_party_indexes_consistent(&living);

        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = true;
        living.ensure_plaza_visitors(&cfg, now);

        let returned = &living.bots[living.by_id[&2]];
        assert_eq!(returned.activity, "hunting");
        assert_eq!(returned.party_id.as_deref(), Some("native_party_1"));
        assert_eq!(returned.spot_id, "party_shared_spot");
        assert_eq!(
            (returned.loc_x, returned.loc_y, returned.loc_z),
            (50_000, 60_000, -3_200),
            "returning errand bot must rejoin party anchor instead of random apply_spot"
        );
        assert_party_indexes_consistent(&living);
    }

    #[test]
    fn detach_bot_from_party_reelects_leader_and_dissolves_on_lt_2() {
        let mut living = LivingWorld::default();
        let make = |id: i64, role: &str, level: i32| {
            let mut b = cold_progress_bot(level, f64::from(level), 100.0, 10.0);
            b.id = id;
            b.role = role.to_string();
            b.activity = "hunting".to_string();
            b.spot_id = "shared_spot".to_string();
            b.loc_x = 30_000;
            b.loc_y = 40_000;
            b.loc_z = -3_100;
            b.spot_x = 30_000;
            b.spot_y = 40_000;
            b.spot_z = -3_100;
            b.party_id = Some("p_detach".to_string());
            b
        };
        living.add_bot(make(1, "tank", 40));
        living.add_bot(make(2, "dd", 45));
        living.add_bot(make(3, "dd", 30));
        living.parties.push(SimParty {
            id: "p_detach".to_string(),
            members: vec![1, 2, 3],
        });
        living.rebuild_party_indexes();
        assert_party_indexes_consistent(&living);
        assert_eq!(living.party_leader("p_detach"), Some(1));
        assert!(living.set_party_anchor("p_detach", (31_000, 41_000, -3_100)));
        assert!(living.set_party_loot_cursor("p_detach", 2));
        assert_eq!(living.party_loot_cursor("p_detach"), 2);

        // Detaching leader re-elects highest-level remaining bot (id=2) and preserves anchor/spot.
        let idx1 = living.by_id[&1];
        living.detach_bot_from_party(idx1);
        assert_party_indexes_consistent(&living);
        assert_eq!(living.bots[idx1].party_id, None);
        assert_eq!(living.party_id_for_bot(1), None);
        assert_eq!(living.party_leader("p_detach"), Some(2));
        assert_eq!(living.party_spot_id("p_detach"), Some("shared_spot"));
        assert_eq!(living.party_anchor("p_detach"), Some((31_000, 41_000, -3_100)));
        assert_eq!(living.party_loot_cursor("p_detach"), 2);

        // Detaching down to 1 dissolves party and clears remaining member + all O(1) maps.
        let idx2 = living.by_id[&2];
        living.detach_bot_from_party(idx2);
        assert!(living.parties.is_empty());
        assert!(living.party_by_id.is_empty());
        assert!(living.bot_to_party.is_empty());
        assert!(living.party_meta.is_empty());
        assert_eq!(living.bots[living.by_id[&3]].party_id, None);
        assert!(living.party_for_bot(3).is_none());
        assert_eq!(living.party_loot_cursor("p_detach"), 0);
    }

    #[test]
    fn detach_bot_from_party_clears_bot_to_party_after_stale_index_rebuild() {
        let mut living = LivingWorld::default();
        let make = |id: i64, role: &str, level: i32| {
            let mut b = cold_progress_bot(level, f64::from(level), 100.0, 10.0);
            b.id = id;
            b.role = role.to_string();
            b.activity = "hunting".to_string();
            b.spot_id = "shared_spot".to_string();
            b.party_id = Some("p_stale".to_string());
            b
        };
        living.add_bot(make(1, "tank", 40));
        living.add_bot(make(2, "dd", 45));
        living.add_bot(make(3, "dd", 30));
        living.parties.push(SimParty {
            id: "p_stale".to_string(),
            members: vec![1, 2, 3],
        });
        living.rebuild_party_indexes();
        assert_party_indexes_consistent(&living);

        // Simulate a stale/missing party_by_id entry on a 3-member party before detaching leader.
        living.party_by_id.clear();
        let idx1 = living.by_id[&1];
        living.detach_bot_from_party(idx1);

        assert_party_indexes_consistent(&living);
        assert_eq!(living.bots[idx1].party_id, None);
        assert_eq!(living.bot_to_party.get(&1), None);
        assert_eq!(living.party_id_for_bot(1), None);
        assert!(living.party_for_bot(1).is_none());
        assert_eq!(living.parties[0].members, vec![2, 3]);
        assert_eq!(living.party_leader("p_stale"), Some(2));
        assert_eq!(living.bot_to_party.get(&2).map(String::as_str), Some("p_stale"));
        assert_eq!(living.bot_to_party.get(&3).map(String::as_str), Some("p_stale"));
    }

    #[test]
    fn refresh_party_leader_preserves_loot_cursor_when_spot_id_empty() {
        let mut living = LivingWorld::default();
        let make = |id: i64, role: &str, level: i32| {
            let mut b = cold_progress_bot(level, f64::from(level), 100.0, 10.0);
            b.id = id;
            b.role = role.to_string();
            b.activity = "hunting".to_string();
            b.spot_id.clear();
            b.party_id = Some("p_empty_spot".to_string());
            b
        };
        living.add_bot(make(1, "dd", 20));
        living.add_bot(make(2, "tank", 40));
        living.parties.push(SimParty {
            id: "p_empty_spot".to_string(),
            members: vec![1, 2],
        });
        living.rebuild_party_indexes();
        assert_eq!(living.party_spot_id("p_empty_spot"), Some(""));
        assert!(living.set_party_loot_cursor("p_empty_spot", 5));

        assert_eq!(living.refresh_party_leader("p_empty_spot"), Some(2));
        assert_eq!(living.party_leader("p_empty_spot"), Some(2));
        assert_eq!(living.party_loot_cursor("p_empty_spot"), 5);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn tick_skips_movement_override_while_party_follow_leg_owned() {
        let (dir, store, world) = temp_dir("party_follow_guard");
        let now = 200_000i64;
        let mut living = LivingWorld::default();
        living.initialized = true;
        living.next_clan_review_ms = now + 999_999;
        living.next_pvp_review_ms = now + 999_999;
        living.next_cwh_review_ms = now + 999_999;
        living.next_ch_review_ms = now + 999_999;
        living.next_enchant_review_ms = now + 999_999;
        living.next_cold_economy_review_ms = now + 999_999;
        living.next_cold_manor_review_ms = now + 999_999;
        living.next_cold_seven_signs_review_ms = now + 999_999;
        living.cold_epics.next_review_ms = now + 999_999;
        living.cold_olympiad.next_review_ms = now + 999_999;
        living.next_party_ms = now + 999_999;
        living.next_siege_tick_ms = now + 999_999;
        living.next_raid_review_ms = now + 999_999;
        living.next_market_ms = now + 999_999;
        living.next_persist_ms = now + 999_999;

        let mut bot = cold_progress_bot(30, 30.0, 100.0, 10.0);
        bot.id = 77;
        bot.activity = "hunting".to_string();
        bot.phase = "hot".to_string();
        bot.loc_x = 10_000;
        bot.loc_y = 10_000;
        bot.loc_z = -3_000;
        bot.target_x = 11_000;
        bot.target_y = 10_000;
        bot.target_z = -3_000;
        bot.move_from = (10_000, 10_000, -3_000);
        bot.move_started_ms = now - 1_000;
        bot.move_ends_ms = now + 5_000;
        living.add_bot(bot);
        living.bot_visibility.set_party_follow_active(77, true);

        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = true;
        cfg.clan_simulation.enabled = false;
        cfg.sieges.enabled = false;
        let players = [(999_999i64, 10_000.0, 10_000.0)];
        let mut cleared = Vec::new();
        let mut wars = HashSet::new();
        living.tick_with_sieges(&world, &cfg, &store, now, &players, &mut [], &mut cleared, &[], &mut wars);
        let after = &living.bots[living.by_id[&77]];
        assert_eq!((after.loc_x, after.loc_y), (10_000, 10_000), "LivingWorld must not override active party-follow leg");
        assert_eq!(after.move_started_ms, now - 1_000);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn olympiad_bot_excluded_from_town_floran_cold_sim_hot_move_and_craft() {
        assert!(is_non_hunting_town_activity("olympiad"));
        assert!(!is_non_hunting_town_activity("hunting"));

        let floran = l2_world_data::restart::town("floran_village").expect("Floran Village town");
        let (dir, store, world) = temp_dir("olympiad_exclusions");
        let now = 200_000i64;
        let mut living = LivingWorld::default();
        living.initialized = true;
        living.spots = build_spots(&world);
        living.next_wave_ms = now + 999_999;
        living.next_clan_review_ms = now + 999_999;
        living.next_pvp_review_ms = now + 999_999;
        living.next_cwh_review_ms = now + 999_999;
        living.next_ch_review_ms = now + 999_999;
        living.next_enchant_review_ms = now + 999_999;
        living.next_cold_economy_review_ms = now + 999_999;
        living.next_cold_manor_review_ms = now + 999_999;
        living.next_cold_seven_signs_review_ms = now + 999_999;
        living.cold_epics.next_review_ms = now + 999_999;
        living.cold_olympiad.next_review_ms = now + 999_999;
        living.next_party_ms = now + 999_999;
        living.next_siege_tick_ms = now + 999_999;
        living.next_raid_review_ms = now + 999_999;
        living.next_market_ms = now + 999_999;
        living.next_persist_ms = now + 999_999;

        // 1. Cold karma-carrying Olympiad bot vs hunting control:
        //    Olympiad bot must NOT be cold-simulated or redirected to Floran.
        let mut oly_cold = cold_progress_bot(40, 40.0, 100.0, 10.0);
        oly_cold.id = 101;
        oly_cold.activity = "olympiad".to_string();
        oly_cold.phase = "cold".to_string();
        oly_cold.town = "Giran".to_string();
        oly_cold.current_region = "giran_town".to_string();
        oly_cold.karma = 500;
        oly_cold.last_resolved_ms = 1_000;
        oly_cold.next_resolve_ms = 0;
        oly_cold.exp = 123;
        oly_cold.kills = 7;
        oly_cold.target_x = 999;
        oly_cold.target_y = 999;
        oly_cold.route = vec![(999, 999, 0)];
        oly_cold.move_started_ms = now - 1_000;
        oly_cold.move_ends_ms = now + 5_000;

        let mut hunt_cold = oly_cold.clone();
        hunt_cold.id = 102;
        hunt_cold.activity = "hunting".to_string();

        // 2. Hot Olympiad bot with needs_geo_snap + active leg vs hot hunting control.
        let mut oly_hot = cold_progress_bot(40, 40.0, 100.0, 10.0);
        oly_hot.id = 103;
        oly_hot.activity = "olympiad".to_string();
        oly_hot.phase = "hot".to_string();
        oly_hot.loc_x = 10_000;
        oly_hot.loc_y = 10_000;
        oly_hot.loc_z = -3_000;
        oly_hot.target_x = 11_000;
        oly_hot.target_y = 10_000;
        oly_hot.target_z = -3_000;
        oly_hot.move_from = (10_000, 10_000, -3_000);
        oly_hot.move_started_ms = now - 1_000;
        oly_hot.move_ends_ms = now + 5_000;
        oly_hot.needs_geo_snap = true;

        let mut hunt_hot = oly_hot.clone();
        hunt_hot.id = 104;
        hunt_hot.activity = "hunting".to_string();
        hunt_hot.needs_geo_snap = false;

        living.add_bot(oly_cold);
        living.add_bot(hunt_cold);
        living.add_bot(oly_hot);
        living.add_bot(hunt_hot);

        let mut cfg = profession_config();
        cfg.sieges.enabled = false;
        let players = [(999_999i64, 10_000.0, 10_000.0)];
        living.tick(&world, &cfg, &store, now, &players);

        let oly_cold_after = &living.bots[living.by_id[&101]];
        assert_eq!(oly_cold_after.town, "Giran");
        assert_eq!((oly_cold_after.target_x, oly_cold_after.target_y), (999, 999));
        assert_eq!(oly_cold_after.route, vec![(999, 999, 0)]);
        assert_eq!(oly_cold_after.last_resolved_ms, 1_000);
        assert_eq!(oly_cold_after.exp, 123);
        assert_eq!(oly_cold_after.kills, 7);

        let hunt_cold_after = &living.bots[living.by_id[&102]];
        assert_eq!(
            (hunt_cold_after.target_x, hunt_cold_after.target_y),
            (floran.loc_x, floran.loc_y),
            "positive control: hunting karma bot must redirect to Floran"
        );
        assert!(
            hunt_cold_after.last_resolved_ms > 1_000,
            "positive control: hunting cold bot must resolve progression"
        );

        let oly_hot_after = &living.bots[living.by_id[&103]];
        assert_eq!((oly_hot_after.loc_x, oly_hot_after.loc_y), (10_000, 10_000));
        assert_eq!(oly_hot_after.move_started_ms, now - 1_000);

        let hunt_hot_after = &living.bots[living.by_id[&104]];
        assert!(
            hunt_hot_after.loc_x > 10_000,
            "positive control: hot hunting bot leg must advance"
        );

        // 3. Staged cold Dwarf Olympiad bot must not be opened as a crafting workshop
        //    while an eligible sibling Warsmith IS opened in Giran.
        let mut craft_lw = LivingWorld::default();
        craft_lw.initialized = true;
        let mut oly_dwarf = cold_progress_bot(40, 40.0, 100.0, 10.0);
        oly_dwarf.id = 201;
        oly_dwarf.race = 4;
        oly_dwarf.class_id = 57;
        oly_dwarf.level = 40;
        oly_dwarf.phase = "cold".to_string();
        oly_dwarf.activity = "olympiad".to_string();
        oly_dwarf.town = "Dion".to_string();
        let mut hunt_dwarf = oly_dwarf.clone();
        hunt_dwarf.id = 202;
        hunt_dwarf.activity = "hunting".to_string();
        craft_lw.add_bot(oly_dwarf);
        craft_lw.add_bot(hunt_dwarf);
        // Add 14 extra hunters so `bots.len() >= 16` and `hunting_count > 4` allow workshop opening.
        for extra_id in 210..224 {
            let mut h = cold_progress_bot(40, 40.0, 100.0, 10.0);
            h.id = extra_id;
            h.activity = "hunting".to_string();
            h.phase = "cold".to_string();
            craft_lw.add_bot(h);
        }
        let mut craft_world = LoadedWorldData::minimal_builtin();
        craft_world.recipes_by_id.insert(
            79,
            l2_items_core::recipe_items::RecipeEntry {
                recipe_type: "dwarven",
                recipe_id: 79,
                recipe_item_id: 2175,
                level: 2,
                materials: Vec::new(),
                product_id: 352,
                product_count: 1,
                npc_fee: Vec::new(),
                mp_cost: 60,
                success_rate: 100,
            },
        );
        craft_lw.ensure_bot_craft_shops(&craft_world, &cfg, now);
        assert_eq!(craft_lw.bots[craft_lw.by_id[&201]].activity, "olympiad");
        assert_eq!(craft_lw.bots[craft_lw.by_id[&201]].town, "Dion");
        assert_eq!(
            craft_lw.bots[craft_lw.by_id[&202]].activity, "crafting",
            "positive control: eligible cold Warsmith must open a Giran workshop"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn olympiad_bot_excluded_from_siege_attacker_and_defender_rally_and_resets_on_hydrate() {
        let mut cfg = SimulationConfig::default();
        cfg.sieges.enabled = true;
        cfg.sieges.bot_sieges = true;

        let mut lw = LivingWorld::default();
        lw.clans.push(SimClan {
            id: 10,
            name: "Attackers".to_string(),
            level: 4,
            leader_id: 2,
            members: vec![1, 2],
            founded_at: 0,
            at_war_with: Vec::new(),
        });
        lw.clans.push(SimClan {
            id: 20,
            name: "Defenders".to_string(),
            level: 4,
            leader_id: 4,
            members: vec![3, 4],
            founded_at: 0,
            at_war_with: Vec::new(),
        });
        let make_member = |id: i64, clan_id: i64, activity: &str, tx: i32, ty: i32| {
            let mut b = cold_progress_bot(50, 50.0, 100.0, 10.0);
            b.id = id;
            b.clan_id = clan_id;
            b.activity = activity.to_string();
            b.loc_x = tx;
            b.loc_y = ty;
            b.target_x = tx;
            b.target_y = ty;
            b.route = vec![(tx, ty, 0)];
            b
        };
        lw.add_bot(make_member(1, 10, "olympiad", 12_345, 67_890));
        lw.add_bot(make_member(2, 10, "hunting", 11_111, 22_222));
        lw.add_bot(make_member(3, 20, "olympiad", 33_333, 44_444));
        lw.add_bot(make_member(4, 20, "hunting", 55_555, 66_666));
        lw.sieges = vec![CastleState {
            id: 1,
            name: "Gludio".to_string(),
            herald_x: 50_000,
            herald_y: 60_000,
            herald_z: -3_000,
            starts_at: 1_000,
            ends_at: 20_000,
            interval_ms: 100_000,
            lead_ms: 0,
            duration_ms: 19_000,
            active: false,
            score: 0.0,
            owner_clan_id: Some(20),
            attacker_clan_id: None,
            registrations: Vec::new(),
            route: None,
            route_requested: false,
            tax_percent: 0,
            treasury: 0,
        }];
        lw.tick_sieges(&cfg, 2_000);

        let atk_oly = &lw.bots[lw.by_id[&1]];
        assert_eq!(atk_oly.activity, "olympiad");
        assert_eq!((atk_oly.target_x, atk_oly.target_y), (12_345, 67_890));
        assert_eq!(atk_oly.route, vec![(12_345, 67_890, 0)]);

        let atk_hunt = &lw.bots[lw.by_id[&2]];
        assert_eq!(atk_hunt.activity, "siege", "positive control: attacker clanmate must rally");
        assert_eq!((atk_hunt.target_x, atk_hunt.target_y), (50_000, 60_000));

        let def_oly = &lw.bots[lw.by_id[&3]];
        assert_eq!(def_oly.activity, "olympiad");
        assert!(!lw.siege_defenders.contains_key(&3));

        let def_hunt = &lw.bots[lw.by_id[&4]];
        assert_eq!(def_hunt.activity, "siege_defend", "positive control: defender clanmate must rally");
        assert_eq!(lw.siege_defenders.get(&4), Some(&1));

        // Hydration resets persisted transient "olympiad" back to "hunting" while
        // preserving persistent town activity ("merchant") as positive control.
        let (dir, store, world) = temp_dir("olympiad_hydrate");
        let now = 300_000i64;
        let mut oly_bot = make_bot(&world, &[], &store, 0, "giran_town", 0, Some(40), now, 88)
            .expect("create olympiad bot");
        oly_bot.activity = "olympiad".to_string();
        let mut merch_bot = make_bot(&world, &[], &store, 1, "giran_town", 0, Some(40), now, 88)
            .expect("create merchant bot");
        merch_bot.activity = "merchant".to_string();
        merch_bot.merchant_title = Some("WTS".to_string());
        store
            .lock()
            .unwrap()
            .upsert_bot_life_states(&[
                bot_life_row(&oly_bot, now),
                bot_life_row(&merch_bot, now),
            ])
            .expect("persist bot life rows");

        let mut hyd_cfg = profession_config();
        hyd_cfg.bot_population.max_bots = 0;
        let mut hydrated = LivingWorld::default();
        hydrated.initialize(&world, &hyd_cfg, &store, now + 5_000);
        assert_eq!(hydrated.bots[hydrated.by_id[&oly_bot.id]].activity, "hunting");
        assert_eq!(hydrated.bots[hydrated.by_id[&merch_bot.id]].activity, "merchant");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn review_clans_excludes_olympiad_bots_from_founding_and_growth() {
        let (dir, store, world) = temp_dir("review_clans_oly");
        let now = 400_000i64;
        let mut cfg = profession_config();
        cfg.clan_simulation.enabled = true;
        cfg.clan_simulation.founder_quorum = 2;
        cfg.clan_simulation.founder_min_level = 20;
        cfg.clan_simulation.max_bot_clans = 1;
        cfg.clan_simulation.max_bot_member_share = 1.0;

        let mut living = LivingWorld::default();
        living.initialized = true;
        let mut oly_bot = make_bot(&world, &[], &store, 0, "giran_town", 0, Some(40), now, 88)
            .expect("oly bot");
        oly_bot.activity = "olympiad".to_string();
        let hunt_a = make_bot(&world, &[], &store, 1, "giran_town", 0, Some(40), now, 88)
            .expect("hunt_a");
        let hunt_b = make_bot(&world, &[], &store, 2, "giran_town", 0, Some(40), now, 88)
            .expect("hunt_b");
        let oly_id = oly_bot.id;
        let hunt_a_id = hunt_a.id;
        let hunt_b_id = hunt_b.id;
        living.add_bot(oly_bot);
        living.add_bot(hunt_a);
        living.add_bot(hunt_b);

        let mut wars = HashSet::new();
        living.review_clans(&world, &cfg, &store, &mut wars, now);
        assert_eq!(living.clans.len(), 1, "positive control: eligible hunters must found a clan");
        assert_eq!(living.bots[living.by_id[&oly_id]].clan_id, 0, "olympiad bot must not found or join a clan");
        assert_ne!(living.bots[living.by_id[&hunt_a_id]].clan_id, 0);
        assert_ne!(living.bots[living.by_id[&hunt_b_id]].clan_id, 0);

        // Second review tests clan growth directly with an unclanned olympiad bot + hunter.
        let hunt_c = make_bot(&world, &[], &store, 3, "giran_town", 0, Some(40), now, 88)
            .expect("hunt_c");
        let hunt_c_id = hunt_c.id;
        living.add_bot(hunt_c);
        living.review_clans(&world, &cfg, &store, &mut wars, now + 60_000);
        assert_eq!(living.bots[living.by_id[&oly_id]].clan_id, 0, "olympiad bot must be skipped by clan growth");
        assert_eq!(
            living.bots[living.by_id[&hunt_c_id]].clan_id,
            living.clans[0].id,
            "positive control: eligible hunter must join existing clan during growth"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
