//! Native living-world simulation for `l2-server`.
//!
//! A compact, single-process replacement for the JS cold-simulation workers:
//! bots seed from `l2-cold-resolver-core` starter pools, resolve kills on a
//! `rayon` pool using `l2-cold-world-core` reward math, form clans/parties,
//! run raids and castle sieges (`l2-siege-core`), keep an AFK market
//! (`l2-bot-economy-core` + `l2-trade-core`), and persist life state into the
//! shared SQLite WAL (`bot_life_state`).

pub(super) mod hunt;
mod learning;
mod situations;
pub(super) use situations::Rebuff;
mod risk;
mod checkpoint;
mod clans;
pub(in crate::game_server) mod couriers;
pub(in crate::game_server) use clans::{ambition, strategy, titles, warehouse::deposits};
pub(super) use parties::Requests as ClanHelp;
pub(in crate::game_server) use clans::campaign::observe_players;
use crate::persistence::bot_clans::social::Report as ClanReport;

mod parties;
pub(in crate::game_server) mod const_party;
mod activation;
mod pacing;
mod population;
mod frame;
pub(super) mod raids;
pub(in crate::game_server) use raids::RaidFight;
mod grounds;
pub(super) use grounds::orders::Offer as FieldOffer;
mod conflicts;
mod karma;
mod relations;
mod people;
pub(in crate::game_server) use relations::Interaction;
mod advancement;
mod startup;
pub(super) mod economy;
pub(in crate::game_server) use economy::{delivery, town_visits};
pub(in crate::game_server) use economy::finish_abilities;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use l2_cold_world_core::rates::RateProfile;
use l2_cold_world_core::rewards::RolledItemSnapshot;
use crate::game_server::kill_rewards::reward_rate_profile;
use l2_bot_economy_core::craft_shop_enchant::{
    craft_station_at, CRAFT_STATION_COUNT, MAX_PUBLIC_RECIPES,
};
use l2_bot_economy_core::market_counters::{MarketCountersEngine, is_valid_town};
use l2_bot_economy_core::market_town_policy::{
    is_starter_village, target_town_for_bot, town_matches_grade_tier,
};
use l2_bot_economy_core::merchant_stock::SEATS as STATION_TRADER_SEATS;
use l2_bot_economy_core::price_anchor::npc_buy_price;
use l2_bot_ops_core::bot_roles::{infer_role, ActorRoleInput};
use l2_bot_ops_core::leveling_routes::regional_town;
use l2_bot_ops_core::shop_places::{
    candidates_for_town, find_plaza, is_on_square, is_stall_area, ShopPlacesRegistry,
};
use l2_bot_policy_core::name_gen::{name_for, BotNameBase};
use l2_bot_travel_core::cold_trip_safety::{
    trip_position_at, trip_run_ms, trip_town_plan, TownPlanOut,
};
use l2_bot_population_core::clan_party_rules::intake_parse_mix;
use l2_clan_core::lifecycle::clan_level_requirement;
#[cfg(test)]
use l2_clan_core::lifecycle::CLAN_MAX_LEVEL;
use l2_cold_resolver_core::cold_seeder_gov::base_for_index;
use l2_spot_eval_core::town_ways::flat_dist;
use super::hunting_spots::{build_spots, Habitat, HuntingSpots};
#[cfg(test)]
use l2_cold_world_core::rewards::calc_acquired_exp;
use l2_cold_world_core::rewards::mob_experience_rewards;
use l2_cold_world_core::rng::FastRng;
use l2_progression_verified::resolve_exp_progression;
use rayon::prelude::*;
use serde_json::{json, Value};

use super::profile::{self, Kit};
use crate::data_loader::LoadedWorldData;
use crate::persistence::{
    AfkShopPlacement, AfkTradeLineRow, BotLifeRow, ColdAfkSellSettlement,
    NewAfkTradeLineSpec, NewAfkTradeShopSpec, WorldStore,
};

use super::bot_visibility::BotVisibility;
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
// Spread a full population pass over 15 living-world updates. At high
// simulation scales keep at least 100 real ms between batches. This only
// paces periodic snapshots, never economic transactions or level grants.
const PERSIST_SLICES: usize = 15;

fn persist_step_ms(scale: f64) -> i64 {
    (scale * 100.0).round().max(1_000.0) as i64
}

fn persist_slice(len: usize, cursor: &mut usize) -> std::ops::Range<usize> {
    let start = if *cursor < len { *cursor } else { 0 };
    let end = (start + len.div_ceil(PERSIST_SLICES)).min(len);
    *cursor = if end == len { 0 } else { end };
    start..end
}
const MAX_DT_MS: i64 = 300_000;
const MARKET_ITEMS: [(u32, &str); 4] = [
    (1835, "Soulshot: No Grade"),
    (2509, "Spiritshot: No Grade"),
    (1060, "Lesser Healing Potion"),
    (1463, "Soulshot: D-Grade"),
];

#[derive(Clone, Debug)]
pub(in crate::game_server) struct BotSpot {
    pub(super) habitat: Habitat,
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
    pub spacing: f64,
}

/// Player-facing merchant window. City quotas live in bot stats, private offers in AFK escrow.
#[derive(Clone, Debug)]
pub(in crate::game_server) struct AfkBotShop {
    pub city: Option<&'static str>,
    pub shop_id: i64,
    pub store_type: u8,
    pub title: String,
    pub package_sale: bool,
    pub escrow_adena: i64,
    pub revision: u64,
    pub lines: Vec<AfkTradeLineRow>,
}

/// A pending admission belongs to the hunter, not to a particular tick.
/// Neither a free counter nor a hunt result can cancel a cast in flight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RecruitCheck {
    Queued,
    AfterPull,
    Counter,
}

#[derive(Clone, Debug)]
pub(in crate::game_server) struct BotState {
    pub(super) profile: Option<Box<profile::Profile>>,
    pub(super) flag_until_ms: i64,
    pub(super) relations: Option<Box<relations::Journal>>,
    pub(super) persona: Option<crate::persistence::bot_personas::Persona>,
    pub(super) history: parties::History,
    pub(super) agreement: Option<Box<parties::Agreement>>,
    pub(super) risk: risk::Tracker,
    pub(super) ground: super::hunting_spots::Ground,
    pub(super) bag: super::loot::Bag,
    /// Observer only, scoped to this process like the order counters.
    /// The receipt binds the product to the newly issued SQLite object.
    pub(super) commissions: Vec<(u32, Option<i64>)>,
    pub(super) ambition: Option<Box<ambition::Journal>>,
    pub(super) courier: Option<Box<couriers::Mission>>,
    pub(super) project_stock: Option<Box<economy::Bill>>,
    pub(super) warehouse: Option<Box<crate::persistence::bot_storage::Personal>>,
    pub(super) buffs: super::buffs::Book,
    pub(super) errand: Option<Box<economy::Errand>>,
    pub(super) next_review_ms: i64,
    pub(super) decisions: situations::Decisions,
    pub(super) recruit_review: Option<RecruitCheck>,
    pub(super) shot_budget: economy::ShotBudget,
    pub(super) provisions: Option<Box<economy::KitPlan>>,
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
    pub(super) pulls: Option<Arc<super::hunting_spots::Pulls>>,
    pub spacing: f64,
    pub(super) servitor: Option<Box<super::servitors::Life>>,
    pub(super) hunt: Option<Box<hunt::Memory>>,
    pub(super) learning: Option<Box<learning::Journal>>,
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
    /// A pending assignment stops the *next* pull after a paid fight.
    /// Rebuilt from the order on restart, expires if planning stops.
    pub order_wait_until_ms: i64,
    pub next_resolve_ms: i64,
    pub last_resolved_ms: i64,
    pub activity_started_ms: i64,
    pub clan_id: i64,
    pub karma: i32,
    pub party_id: Option<String>,
    /// Slain by a player; stays visible as a corpse until `respawn_at_ms`.
    pub dead: bool,
    /// Epoch-ms timestamp when a dead bot revives in place.
    pub respawn_at_ms: i64,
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

#[derive(Clone, Debug)]
pub(in crate::game_server) struct MarketListing {
    pub id: i64,
    pub enchant: i32,
    pub afk_line_id: Option<i64>,
    pub owner_id: i64,
    pub owner_name: String,
    pub self_id: u32,
    pub name: String,
    pub count: i64,
    pub price: i64,
    pub town: String,
    pub store_type: i32,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
}

#[derive(Clone, Debug)]
pub(in crate::game_server) struct RaidBossSim {
    pub object_id: Option<u32>,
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
struct BotDelta {
    fight: hunt::ResultState,
    drops: Vec<RolledItemSnapshot>,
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
    Pursuit { bot: i64, bout: u64, from: (i32, i32, i32) },
    Castle(u32),
    Siege { bot_id: i64, goal: (i32, i32, i32) },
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

pub(super) fn stop_bot_movement(bot: &mut BotState, now_ms: i64) {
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

fn start_bot_leg(bot: &mut BotState, now_ms: i64) {
    let run_ms = trip_run_ms(
        f64::from(bot.loc_x),
        f64::from(bot.loc_y),
        f64::from(bot.target_x),
        f64::from(bot.target_y),
    )
    .max(1_000.0);
    bot.move_from = (bot.loc_x, bot.loc_y, bot.loc_z);
    bot.move_started_ms = now_ms;
    bot.move_ends_ms = now_ms + run_ms as i64;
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
                start_bot_leg(bot, now_ms);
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

// An interpolated waypoint can land in the river or on a narrow bank
// below a bridge. Look past that point before committing to a descent.
// The worker still runs A* from the original position to the dry goal.
fn field_waypoint(
    geo: &mut NativeGeodata,
    from: (i32, i32, i32),
    to: (i32, i32, i32),
    goal: (i32, i32, i32),
) -> Option<(i32, i32, i32)> {
    use l2_bot_ops_core::town_nav::{Loc, progressive_waypoint};
    let loc = |p: (i32, i32, i32)| Loc::new(p.0.into(), p.1.into(), p.2.into());
    let step = progressive_waypoint(loc(from), loc(goal));
    let first = geo.nearest_walkable_point(to.0, to.1, to.2);
    // Gate and street waypoints are mandatory, even at a change of level.
    if (step.loc_x as i32, step.loc_y as i32) != (to.0, to.1) {
        return first;
    }
    if first.is_some_and(|p| i64::from(to.2) - i64::from(p.2) <= l2_geodata_core::MAX_LAYER_STEP) {
        return first;
    }
    let mut probe = to;
    for _ in 0..2 {
        probe = next_geodata_segment_target(probe, goal);
        if let Some(ahead) = geo.nearest_walkable_point(probe.0, probe.1, probe.2) {
            if first.is_some_and(|p| geo.can_walk_straight(p, ahead)) {
                return first;
            }
            return Some(ahead);
        }
        if probe == goal {
            break;
        }
    }
    first
}

// Players can jump from a ledge. Autonomous walkers need a return path.
// Index water volumes by region once, sharing the same predicate between
// the path worker, visibility tick and combat. A bridge above water is dry.
fn land_step_filter(zones: &[l2_world_data::zones::WaterZone]) -> l2_geodata_core::GroundStepFilter {
    use l2_world_data::zones::{WaterZone, point_in_water_zones};
    let mut regions = HashMap::<_, Vec<WaterZone>>::new();
    let mut large = Vec::new();
    for &z in zones {
        let (x0, x1) = (z.min_x >> 15, z.max_x >> 15);
        let (y0, y1) = (z.min_y >> 15, z.max_y >> 15);
        if x1 - x0 > 16 || y1 - y0 > 16 {
            large.push(z);
            continue;
        }
        for x in x0..=x1 {
            for y in y0..=y1 {
                regions.entry((x, y)).or_default().push(z);
            }
        }
    }
    Arc::new(move |x, y, from_z, to_z| {
        from_z - to_z <= l2_geodata_core::MAX_LAYER_STEP as f64
            && !point_in_water_zones(&large, x, y, to_z as i32)
            && regions.get(&(x >> 15, y >> 15))
                .is_none_or(|zones| !point_in_water_zones(zones, x, y, to_z as i32))
    })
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
    #[cfg(test)]
    Upsert(Vec<BotLifeRow>),
    Save(checkpoint::Batch),
    Dialogue(Box<crate::persistence::bot_chat::Exchange>, Arc<()>),
    Audit(Box<crate::persistence::bot_chat::inference::Audit>, Arc<()>),
    Barrier(std::sync::mpsc::SyncSender<()>),
}

/// Longest single update by phase. Kept separately from cumulative times
/// so a single long pause survives the Observer sampling interval.
#[derive(Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct BotPeaks {
    activation: u64,
    feud: u64,
    commerce: u64,
    supplier_visits: u64,
    supply_holds: u64,
    supply_routes: u64,
    supply_longest_leg: u64,
    supply_route_field: u64,
    supply_route_npc: u64,
    supply_route_counter: u64,
    supply_route_delivery: u64,
    supply_route_commission: u64,
    #[serde(rename = "supplyRouteVault")]
    supply_route_warehouse: u64,
    supply_route_meeting: u64,
    supply_route_hall: u64,
    supply_route_siege: u64,
    supply_route_special: u64,
    supply_scan: u64,
    supply_reviews: u64,
    supply_valuation: u64,
    field_buffs: u64,
    cold: u64,
    cold_plan: u64,
    buff_plan: u64,
    buff_profiles: u64,
    cold_fights: u64,
    cold_apply: u64,
    movement: u64,
    social: u64,
    training: u64,
    market: u64,
    snapshot: u64,
    snapshot_encode: u64,
    snapshot_related: u64,
    rosters: u64,
    roster_cleanup: u64,
    clan_hunt_review: u64,
    party_forecast_review: u64,
    admission: u64,
    material_assembly: u64,
    composition: u64,
    fields: u64,
    clans: u64,
    dues: u64,
    dues_write: u64,
    promotion: u64,
    promotion_worker_write: u64,
    recruit_search: u64,
    enrollment: u64,
    enrollment_write: u64,
    gear: u64,
    receipts: u64,
    upgrades: u64,
    stock_dyes: u64,
    clan_deposits: u64,
    shop_supply: u64,
    shop_index: u64,
    shop_reviews: u64,
    shop_bids: u64,
    kit_plan: u64,
    clan_gear: u64,
    clan_gear_worker_write: u64,
    clan_stock_read: u64,
    clan_stock_match: u64,
    clan_spare_match: u64,
    clan_gear_submit: u64,
    clan_ammunition: u64,
    clan_orders: u64,
    kit_write: u64,
    kit_worker_write: u64,
    kit_prefetch_worker: u64,
    kit_read: u64,
    kit_rebuild: u64,
    kits: u64,
    interest: u64,
    import: u64,
    seed: u64,
    geo_sync: u64,
}

/// Cumulative counters sampled by Observer. Only time phases, never individual actors.
#[derive(Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::game_server) struct BotWork {
    peak_us: BotPeaks,
    supply_visits: u64,
    supply_frames: u64,
    supply_fallbacks: u64,
    supply_decisions: u64,
    supply_valuations: u64,
    supply_hold_us: u64,
    supply_route_us: u64,
    supply_review_us: u64,
    supply_valuation_us: u64,
    supply_scan_us: u64,
    peak_frame: frame::Frame,
    boot_us: startup::Timings,
    rate_wakeups: u64,
    rate_wake_errors: u64,
    updates: u64,
    dialogue_turns: u64,
    dialogue_confirmations: u64,
    dialogue_skipped: u64,
    pub(super) global_lines: u64,
    pub(super) local_lines: u64,
    pub(super) clan_lines: u64,
    pub(super) trade_lines: u64,
    pub(super) ad_scans: u64,
    pub(super) ad_candidates: u64,
    seed_deferred: u64,
    seed_slices: u64,
    cold_resolves: u64,
    cold_slices: u64,
    peak_cold_batch: u64,
    cold_deferred: u64,
    peak_cold_queue: u64,
    pub(super) loot_stacks: u64,
    group_resolves: u64,
    raid_searches: u64,
    raid_preparations: u64,
    raid_assessments: u64,
    raid_projections: u64,
    raid_projected_starts: u64,
    raid_composition_refusals: u64,
    raid_supply_refusals: u64,
    raid_stock_shortages: u64,
    raid_funds_shortages: u64,
    raid_capacity_shortages: u64,
    raid_travel_shortages: u64,
    raid_time_refusals: u64,
    raid_survival_refusals: u64,
    raid_healing_refusals:u64,
    raid_candidates: u64,
    raid_tanks: u64,
    raid_healers: u64,
    raid_assemblies: u64,
    raid_terrain_refusals: u64,
    raid_rallies: u64,
    raid_pulls: u64,
    raid_kills: u64,
    raid_retreats: u64,
    raid_exit_reasons: std::collections::BTreeMap<String, u64>,
    field_moves: u64,
    crowded_fields: u64,
    room_deferrals: u64,
    npc_kills: u64,
    attacks: u64,
    skill_uses: u64,
    heals: u64,
    pub(super) hot_swings: u64,
    pub(super) target_scans: u64,
    pub(super) scan_candidates: u64,
    pub(super) scan_rays: u64,
    pub(super) regroups: u64,
    pub(super) party_assists: u64,
    party_stay_reviews: u64,
    party_forecast_reviews: u64,
    party_forecast_released: u64,
    party_forecast_redirects: u64,
    party_forecast_declined: u64,
    party_recruit_checks: u64,
    party_recruit_slices: u64,
    party_recruit_changed: u64,
    party_recruit_deferred: u64,
    party_recruit_cleanup: u64,
    party_recruit_floor: u64,
    party_recruit_gear: u64,
    party_recruit_waiting: u64,
    party_recruit_service: u64,
    party_recruit_busy: u64,
    party_recruit_fighting: u64,
    party_bag_trips: u64,
    party_gear_exits: u64,
    party_objective_exits: u64,
    party_xp_exits: u64,
    party_solo_exits: u64,
    pub(super) aid_memories: u64,
    pub(super) shared_hunts: u64,
    pub(super) hunt_memories: u64,
    pub(super) combat_saves: u64,
    pub(super) opponent_aid: u64,
    pub(super) field_searches: u64,
    pub(super) wide_scans: u64,
    pub(in crate::game_server) observer_deferrals: u64,
    pub(super) view_deferrals: u64,
    pub(super) field_destinations: u64,
    pub(super) field_surfaces: u64,
    pub(super) refused_pulls: u64,
    pub(super) hunt_route_failures: u64,
    pub(super) empty_scans: u64,
    pub(super) hot_spells: u64,
    pub(super) bot_attack_packets: u64,
    pub(super) bot_skill_packets: u64,
    pub(super) bot_unseen_attacks: u64,
    pub(super) bot_unseen_skills: u64,
    pub(in crate::game_server) hot_npc_spells: u64,
    pub(super) hot_npc_debuffs: u64,
    pub(super) hot_player_debuffs: u64,
    pub(super) hot_cast_interrupts: u64,
    pub(super) hot_taunts: u64,
    pub(super) focus_casts: u64,
    pub(super) charge_spenders: u64,
    pub(super) blow_attacks: u64,
    pub(super) blows_landed: u64,
    pub(super) lethal_strikes: u64,
    pub(super) hot_debuff_rolls: u64,
    pub(super) hot_debuffs: u64,
    pub(super) cold_debuff_rolls: u64,
    pub(super) cold_debuffs: u64,
    pub(super) cold_holds: u64,
    pub(super) cold_periodic: u64,
    pub(super) mob_debuffs: u64,
    pub(super) area_casts: u64,
    pub(super) area_targets: u64,
    pub(super) group_pulls: u64,
    pub(super) group_members: u64,
    pub(super) declined_groups: u64,
    local_prey_changes: u64,
    safer_prey_trips: u64,
    prey_waits: u64,
    pub(super) hot_periodic_heals: u64,
    pub(super) hot_buffs: u64,
    pub(super) cold_buffs: u64,
    pub(super) buff_expiries: u64,
    pub(super) buff_us: u64,
    pub(super) hot_npc_hits: u64,
    pub(super) hot_npc_kills: u64,
    pub(super) ground_drops: u64,
    pub(super) ground_pickups: u64,
    pub(super) ground_missing: u64,
    pub(super) ground_adena: u64,
    pub(super) ground_timeouts: u64,
    pub(super) ground_declines: u64,
    pub(super) ground_blocked: u64,
    pub(super) ground_reassignments: u64,

    pub(super) hot_pve_deaths: u64,
    pub(super) hot_heals:u64,
    pub(super) hot_recharges:u64,
    pub(super) resurrections: u64,
    pub(super) resurrection_offers: u64,
    pub(super) servitor_casts:u64,
    pub(super) servitor_hits:u64,
    pub(super) servitor_tanked:u64,
    pub(super) servitor_heals:u64,
    pub(super) servitor_deaths:u64,
    pub(super) servitor_handoffs:u64,
    pub(super) servitor_buffs:u64,
    pub(super) guide_visits:u64,
    pub(super) guide_blessings:u64,
    pub(super) guide_misses:u64,
    pub(super) clan_shot_refills: u64,
    pub(super) clan_shots: u64,
    pub(super) clan_order_commands: u64,
    pub(super) clan_order_reviews: u64,
    pub(super) clan_order_expeditions: u64,
    pub(super) clan_order_gathered: u64,
    pub(super) clan_order_trips: u64,
    pub(super) clan_order_misses: u64,
    pub(super) clan_order_purchases: u64,
    pub(super) clan_order_spent: u64,
    pub(super) clan_order_deliveries: u64,
    pub(super) clan_order_crafts: u64,
    pub(super) clan_order_produced: u64,
    pub(super) clan_order_failures: u64,
    pub(super) clan_gear_reviews: u64,
    clan_stock_pages: u64,
    pub(super) clan_gear_exchanges: u64,
    pub(super) clan_gear_returns: u64,
    pub(super) clan_gear_offered: u64,
    pub(super) clan_gear_paid: u64,
    pub(super) clan_payments: u64,
    pub(super) clan_dues: u64,
    pub(super) clan_investments: u64,
    pub(super) clan_promotions: u64,
    pub(super) clan_candidates: u64,
    pub(super) clan_foundings: u64,
    pub(super) clan_recruits: u64,
    pub(super) clan_proofs: u64,
    pub(super) alliance_trials: u64,
    pub(super) clan_help_parties: u64,
    pub(super) ambition_quests: u64,
    pub(super) ambition_supply_trips: u64,
    pub(super) ambition_steps: u64,
    pub(super) ambition_kills: u64,
    pub(super) ambition_drops: u64,
    pub(super) ambition_encounters: u64,
    pub(super) ambition_deaths: u64,
    pub(super) ambition_seals: u64,
    pub(super) ambition_waits: u64,
    pub(super) clan_marks_deposited: u64,
    pub(super) war_reviews: u64,
    pub(super) war_sightings: u64,
    pub(super) war_expeditions: u64,
    pub(super) war_engagements: u64,
    pub(super) mark_expeditions: u64,
    pub(super) clan_returns: u64,
    pub(super) clan_supply_trips: u64,
    pub(super) war_declarations: u64,
    pub(super) war_withdrawals: u64,
    pub(super) hall_bids: u64,
    pub(super) hall_upgrades: u64,
    pub(super) clan_deferrals: u64,
    pub(super) clan_refusals: u64,
    pub(super) clan_write_failures: u64,
    pub(super) hall_visits: u64,
    pub(super) hall_blessings: u64,
    pub(super) hall_restarts: u64,
    pub(super) hall_recoveries: u64,
    pub(super) hall_cancellations: u64,
    pub(super) buffer_misses:u64,
    pub(super) cold_buff_sales:u64,
    pub(super) hot_buff_sales:u64,
    pub(super) buff_customers:u64,
    pub(super) buff_revenue:u64,
    pub(super) buff_service_casts:u64,
    pub(super) buff_service_interruptions:u64,
    npc_attacks: u64,
    pve_deaths: u64,
    cold_party_deaths: u64,
    cold_separated_deaths: u64,
    cold_group_deaths: u64,
    cold_separated_pulls: u64,
    cold_assembly_waits: u64,
    cold_assembly_trips: u64,
    solo_heals_in_fight: u64,
    solo_heals_between: u64,
    pub(super) hot_self_heals_in_fight: u64,
    pub(super) hot_self_heals_between: u64,
    pub(super) risk_solo_blocks: u64,
    pub(super) risk_party_blocks: u64,
    pub(super) risk_hot_blocks: u64,
    pub(super) risk_redirects: u64,
    rest_ms: u64,
    retreats: u64,
    pub(super) supplies_used: u64,
    pub(super) visible_rest_drinks: u64,
    cold_rest_drinks: u64,
    checkpoint_batches: u64,
    checkpoint_slices: u64,
    snapshot_rows: u64,
    snapshot_extra_rows: u64,
    checkpoint_fallbacks: u64,
    checkpoint_failures: u64,
    checkpoint_deferrals: u64,
    checkpoint_writer_busy: u64,
    checkpoint_training_wait: u64,
    checkpoint_roster_training: u64,
    checkpoint_missing_member: u64,
    activation_us: u64,
    cold_us: u64,
    movement_us: u64,
    social_us: u64,
    training_us: u64,
    market_us: u64,
    commerce_us: u64,
    starter_shot_grants: u64,
    shopping_trips: u64,
    luxury_trips: u64,
    luxury_purchases: u64,
    luxury_spent: u64,
    luxury_crystals: u64,
    luxury_fees: u64,
    luxury_exchanges: u64,
    luxury_paid: u64,
    luxury_misses: u64,
    dual_trips: u64,
    dual_blades: u64,
    dual_spent: u64,
    dual_combinations: u64,
    dual_misses: u64,
    vault_trips: u64,
    vault_visits: u64,
    vault_misses: u64,
    stored_stacks: u64,
    stored_materials: u64,
    retrieved_materials: u64,
    material_trades: u64,
    material_spent: u64,
    craft_projects: u64,
    material_reviews: u64,
    material_requests: u64,
    material_solo: u64,
    material_parties: u64,
    material_units: u64,
    party_gear_transfers: u64,
    party_loot_checks: u64,
    party_loot_redirects: u64,
    party_loot_refusals: u64,
    gear_hunt_reviews: u64,
    gear_hunt_requests: u64,
    gear_hunt_solo: u64,
    gear_hunt_received: u64,
    gear_hunt_failures: u64,
    gear_hunt_teams: u64,
    party_wait_reviews: u64,
    party_wait_holds: u64,
    party_wait_moves: u64,
    party_wait_source_moves: u64,
    clan_hunt_reviews: u64,
    clan_hunt_teams: u64,
    clan_hunt_completed: u64,
    clan_hunt_released: u64,
    clan_hunt_restored: u64,
    clan_hunt_roster_lost: u64,
    clan_hunt_membership_lost: u64,
    clan_hunt_superseded: u64,
    clan_hunt_plan_changed: u64,
    clan_hunt_moved: u64,
    gear_hunt_no_roster: u64,
    gear_hunt_unsafe: u64,
    gear_hunt_busy: u64,
    gear_hunt_terms_refused: u64,
    gear_hunt_funded: u64,
    gear_hunt_paid: u64,
    gear_hunt_refunds: u64,
    material_misses: u64,
    material_roster_misses: u64,
    material_pull_refusals: u64,
    material_location_refusals: u64,
    material_stale_requests: u64,
    material_completed: u64,
    material_retargets: u64,
    material_evacuations: u64,
    material_releases: u64,
    material_rotations: u64,
    workshop_decisions: u64,
    workshop_unavailable: u64,
    workshop_changes: u64,
    craft_reviews: u64,
    craft_deferred: u64,
    #[serde(skip)]
    craft_review_window: (i64,u8),
    craft_trips: u64,
    craft_misses: u64,
    craft_exit_reasons: std::collections::BTreeMap<String, u64>,
    craft_interruptions: u64,
    craft_purchases: u64,
    craft_jobs: u64,
    crystal_sales: u64,
    crystal_units: u64,
    crystal_revenue: u64,
    craft_batches: u64,
    craft_products: u64,
    craft_fees: u64,
    craft_failures: u64,
    craft_upgrades: u64,
    craft_equipped: u64,
    soul_routes: u64,
    soul_visits: u64,
    soul_misses: u64,
    soul_quests: u64,
    soul_replacements: u64,
    soul_gems: u64,
    pub(super) soul_casts: u64,
    pub(super) soul_rolls: u64,
    pub(super) soul_growth: u64,
    pub(super) soul_breaks: u64,
    soul_installs: u64,
    soul_tax: u64,
    paid_town_trips: u64,
    gatekeeper_fares: u64,
    travel_scrolls: u64,
    field_transfers: u64,
    consigned_units: u64,
    consignment_paid: u64,
    workshop_trades: u64,
    workshop_gear_trades: u64,
    consigned_gear: u64,
    stored_shots: u64,
    retrieved_shots: u64,
    storage_fees: u64,
    workshop_units: u64,
    workshop_misses: u64,
    counter_misses: u64,
    counter_trades: u64,
    offer_wakes: u64,
    line_undercuts: u64,
    line_reviews: u64,
    line_reprices: u64,
    line_withdrawals: u64,
    line_deferred: u64,
    line_rejected: u64,
    pub(super) player_craft_orders: u64,
    pub(super) player_craft_successes: u64,
    pub(super) player_craft_fees: u64,
    npc_purchases: u64,
    npc_spent: u64,
    npc_sales: u64,
    bid_trips: u64,
    bid_trades: u64,
    bid_units: u64,
    bid_paid: u64,
    bid_misses: u64,
    bid_exit_reasons: std::collections::BTreeMap<String, u64>,
    bid_escrow_trades: u64,
    recipe_purchases: u64,
    recycled_pieces: u64,
    crystals_made: u64,
    ore_deliveries: u64,
    ore_pickups: u64,
    production_batches: u64,
    shots_made: u64,
    production_mp: u64,
    objects_sold: u64,
    book_sales: u64,
    npc_visits: u64,
    empty_npc_visits: u64,
    cleanup_trips:u64,
    kit_reviews: u64,
    kit_write_batches: u64,
    kit_reloads: u64,
    kit_prefetched: u64,
    kit_reload_errors: u64,
    gear_upgrades: u64,
    wish_reviews: u64,
    wish_held: u64,
    wish_agendas: u64,
    wish_agenda_moves: u64,
    wish_agenda_dropped: u64,
    wish_choices: u64,
    wish_gaps: u64,
    wish_spent: u64,
    wish_errors: u64,
    wish_deferred: u64,
    earning_reviews: u64,
    earning_candidates: u64,
    earning_moves: u64,
    earning_disappointed: u64,
    earning_unavailable: u64,
    earning_us: u64,
    kit_forecasts: u64,
    kit_reused: u64,
    kit_restock: u64,
    kit_owned: u64,
    kit_rest: u64,
    kit_us: u64,
    wish_stock: u64,
    wish_stock_parked: u64,
    wish_stock_picked: u64,
    wish_stock_paid: u64,
    wish_busy: u64,
    #[serde(rename = "wishVault")]
    wish_warehouse: u64,
    wish_other_route: u64,
    wish_extra_fares: u64,
    wish_unfunded_trips: u64,
    wish_npc_trips: u64,
    wish_store_trips: u64,
    wish_npc_sales: u64,
    wish_store_sales: u64,
    safe_enchants: u64,
    over_enchants: u64,
    enchant_resets: u64,
    enchant_breaks: u64,
    enchant_replacements: u64,
    scroll_reserve_visits: u64,
    scroll_restocked: u64,
    scroll_paid: u64,
    market_browsers: u64,
    scroll_buyers: u64,
    scroll_matches: u64,
    scroll_meetings: u64,
    scroll_canceled: u64,
    scroll_trades: u64,
    scroll_units: u64,
    scroll_volume: u64,
    henna_reviews: u64,
    henna_trips: u64,
    henna_misses: u64,
    dye_purchases: u64,
    henna_draws: u64,
    henna_fees: u64,
    clan_dyes: u64,
    improvement_failures: u64,
    npc_income: u64,
    pub(super) arrows_used: u64,
    pub(super) pvp_spells: u64,
    pub(super) pvp_swings: u64,
    pub(super) pvp_shots: u64,
    pub(super) pvp_decisions: u64,
    pub(super) pvp_critical_flights: u64,
    pub(super) pvp_retreats: u64,
    pub(super) pvp_kites: u64,
    pub(super) hot_claims: u64,
    pub(super) hot_disputes: u64,
    pub(super) hot_contests: u64,
    pub(super) hot_coexist: u64,
    pub(super) hot_yields: u64,
    pub(super) hot_avoids: u64,
    pub(super) hot_party_offers: u64,
    pub(super) hot_party_created: u64,
    pub(super) hot_party_recruited: u64,
    pub(super) hot_party_rejected: u64,
    pub(super) hot_complaints: u64,
    pub(super) rival_warnings: u64,
    pub(super) rival_fights: u64,
    pub(super) rival_sightings: u64,
    pub(super) pvp_notices: u64,
    pub(super) pvp_warnings: u64,
    pub(super) pvp_challenges: u64,
    pub(super) pvp_assists: u64,
    pub(super) pvp_controls: u64,
    pub(super) pvp_dispels: u64,
    pub(super) pvp_out_of_arrows: u64,
    pub(super) pvp_failed_casts: u64,
    spot_arrivals: u64,
    spot_contests: u64,
    spot_held: u64,
    spot_noted: u64,
    spot_heard: u64,
    spot_cleared: u64,
    spot_repelled: u64,
    ground_evacuations: u64,
    ground_waits: u64,
    ground_unreachable: u64,
    ground_upgrades: u64,
    ground_unknown: u64,
    spot_displacements: u64,
    spot_exits: u64,
    spot_exit_waits: u64,
    spot_exit_stale: u64,
    spot_objectives: u64,
    spot_command_lost: u64,
    spot_orders: u64,
    spot_command_told: u64,
    spot_avoidances: u64,
    spot_shared: u64,
    spot_busy: u64,
    spot_disputes: u64,
    spot_refusals: std::collections::BTreeMap<String,u64>,
    feud_starts: u64,
    feud_actions: u64,
    feud_heals: u64,
    feud_spells: u64,
    feud_swings: u64,
    feud_deaths: u64,
    feud_pk: u64,
    pub(super) karma_washed_hot: u64,
    karma_washed_cold: u64,
    karma_walks: u64,
    capacity_warnings: u64,
    companion_visits: u64,
    unseal_trips: u64,
    unsealed_items: u64,
    karma_rests: u64,
    feud_retreats: u64,
    feud_hot_actions: u64,
    feud_extensions: u64,
    feud_restores: u64,
    feud_end_reasons: std::collections::BTreeMap<String,u64>,
    feud_us: u64,
    feud_moves: u64,
    feud_obstacles: u64,
    feud_paths: u64,
    feud_routes: u64,
    feud_unreachable: u64,
    snapshot_us: u64,
}

#[derive(Default)]
pub(in crate::game_server) struct LivingWorld {
    pub next_cold_manor_review_ms: i64,
    cold_manor_cursor: usize,
    cold_manor_rng_seq: u64,
    pub next_cold_seven_signs_review_ms: i64,
    pub(super) cold_seven_signs_cursor: usize,
    pub(super) cold_q348: super::cold_q348::Preparation,
    pub(super) cold_olympiad: super::cold_olympiad::ColdOlympiadState,
    pub(super) crest_pack: super::bot_visuals::BotCrestPack,
    pub(super) clan_crest_cache: HashMap<i64, (i32, i64, i32)>,
    pub work: BotWork,
    pub(super) trace: super::trace::Trace,
    pub(super) chatter: super::chatter::Chatter,
    pub initialized: bool,
    pub started_ms: i64,
    knowledge_disabled: bool,
    pub bots: Vec<BotState>,
    personas: crate::persistence::bot_personas::Population,
    /// Bot actor visibility/AoI state (hot bots, cached views, retaliation).
    pub bot_visibility: BotVisibility,
    pub by_id: HashMap<i64, usize>,
    // C4 names compare ASCII case-insensitively, including in SQLite.
    by_name: HashMap<String, i64>,
    pub(super) teleports: crate::data_loader::TeleportCatalog,
    pub spots: Vec<BotSpot>,
    pub(super) hunt_index: HuntingSpots,
    pub clans: Vec<SimClan>,
    pub parties: Vec<SimParty>,
    party_slots: HashMap<i64,usize>,
    pub(super) interest: activation::Interest,
    buff_cursor: usize,
    pacing: pacing::Pacing,
    admission: parties::Admission,
    pub(in crate::game_server) services: super::buff_service::Service,
    suppliers: economy::Suppliers,
    pub(in crate::game_server::bots) deliveries: delivery::Queue,
    pub(in crate::game_server::bots) town_visits: town_visits::Agenda,
    contests: conflicts::Index,
    pub market: Vec<MarketListing>,
    pub market_trades: u64,
    pub market_adena: i64,
    pub market_volume: u64,
    // Observer's 60 global transactions rotate independently of the
    // 21 prices for each item used by FixedShotOffers.
    market_counters: Box<MarketCountersEngine>,
    board: Box<economy::Economy>,
    hunt_prices: learning::Prices,
    earning_index: grounds::earning::Index,
    sources: grounds::sources::Sites,
    material_index: parties::materials::Register,
    pub market_recent: Vec<Value>,
    pub market_by_item: HashMap<u32, (u64, u64, u64, String)>,
    #[cfg(test)]
    pub sieges: Vec<CastleState>,
    pub raid_bosses: Vec<RaidBossSim>,
    pub raid_fights: Vec<RaidFight>,
    raid_catalog_ready: bool,
    raid_unreachable_until: HashMap<u32,i64>,
    pub events: Vec<Value>,
    pub(in crate::game_server::bots) wave: Option<population::Wave>,
    pub next_persist_ms: i64,
    persist_cursor: usize,
    pub next_clan_review_ms: i64,
    finance: clans::Economy,
    strategies: strategy::Board,
    titles: titles::Board,
    diplomacy: clans::Diplomacy,
    campaign: clans::campaign::Board,
    pub(super) ambition: ambition::Board,
    pub(super) siege: super::siege::Director,
    pub next_siege_tick_ms: i64,
    #[cfg(test)]
    pub cleared_siege_registrations: Vec<u32>,
    pub next_raid_review_ms: i64,
    next_raid_start_ms: i64,
    pub next_market_ms: i64,
    pub next_party_ms: i64,
    pub bot_seq: u64,
    pub party_seq: u32,
    pub revision: u64,
    pub last_tick_ms: i64,
    pending_spawns: VecDeque<PendingSpawn>,
    geodata_tx: Option<std::sync::mpsc::SyncSender<GeodataRequest>>,
    geodata_rx: Option<std::sync::mpsc::Receiver<GeodataResult>>,
    available_geo_regions: HashSet<(i32, i32)>,
    pending_geo_bots: HashSet<i64>,
    geo_failed_until: HashMap<i64, ((i32, i32, i32), i64)>,
    castle_route_retry_after: HashMap<u32, i64>,
    castle_route_attempts: HashMap<u32, usize>,
    pub(super) land_steps: Option<l2_geodata_core::GroundStepFilter>,
    tick_geo_world: Option<l2_geodata_core::GeodataWorld>,
    tick_geo_loaded: HashSet<(i32, i32)>,
    tick_geo_failed: HashSet<(i32, i32)>,
    tick_geo_ch_barriers_synced: bool,
    tick_geo_goe_barriers_synced: bool,
    persist_tx: Option<std::sync::mpsc::Sender<PersistCmd>>,
    dialogue_backlog: Arc<()>,
    receipt: Option<checkpoint::Pending>,
    // A store write finishes before the tick can publish its fresh kit.
    // Keep these owners off the counters across both sides of that gap.
    kit_reload: Vec<i64>,
    pub(super) pending_training: HashSet<i64>,
    dirty_training: HashMap<i64,Arc<[crate::persistence::NewSkillSpec]>>,
    atomic_rows: HashMap<i64,u64>,
    gear_sponsors: HashSet<i64>,
    clan_hunts: Vec<parties::agreement::Mission>,
    clan_reports: Vec<ClanReport>,
    retry_training: bool,
    skill_plans: HashMap<(u32, i32), Arc<[crate::persistence::NewSkillSpec]>>,
    pub(super) geodata_cache: Option<crate::game_server::geodata::SharedRegionCache>,
    pub(super) geodata_barriers: Option<crate::game_server::geodata::SharedDynamicBarriersHandle>,
    pub(super) shop_places: ShopPlacesRegistry,
}

pub(super) fn hash64(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

pub(super) fn spot_town(spot: &BotSpot) -> &'static str {
    regional_town(spot.x.into(), spot.y.into(), spot.z.into()).town.name
}

pub(super) fn is_mainland_spot(spot: &BotSpot) -> bool {
    !is_starter_village(spot_town(spot))
}

#[cfg(test)]
fn pick_spot(spots: &[BotSpot], level: i32, salt: u64) -> Option<&BotSpot> {
    if spots.is_empty() {
        return None;
    }
    let level_f = level as f64;
    let band = if level < 10 { 3.0 } else { 4.0 };
    let candidates: Vec<&BotSpot> = spots
        .iter()
        .filter(|s| (s.npc_level - level_f).abs() <= band)
        .collect();
    if !candidates.is_empty() {
        if level >= 20 {
            let mainland: Vec<&BotSpot> = candidates
                .iter()
                .copied()
                .filter(|s| is_mainland_spot(s))
                .collect();
            if !mainland.is_empty() {
                let idx = usize::try_from(hash64(salt) % (mainland.len() as u64)).unwrap_or(0);
                return Some(mainland[idx]);
            }
        }
        return Some(candidates[(hash64(salt) % candidates.len() as u64) as usize]);
    }
    let near: Vec<&BotSpot> = spots
        .iter()
        .filter(|s| s.npc_level <= level_f + 8.0 && s.npc_level >= (level_f - 8.0).max(1.0))
        .collect();
    if !near.is_empty() {
        if level >= 20 {
            let mainland: Vec<&BotSpot> = near
                .iter()
                .copied()
                .filter(|s| is_mainland_spot(s))
                .collect();
            if !mainland.is_empty() {
                let idx = usize::try_from(hash64(salt) % (mainland.len() as u64)).unwrap_or(0);
                return Some(mainland[idx]);
            }
        }
        return Some(near[(hash64(salt) % near.len() as u64) as usize]);
    }
    Some(&spots[(hash64(salt) % spots.len() as u64) as usize])
}

fn target_dps(bot: &BotState, world: &LoadedWorldData, npc_id: u32) -> f64 {
    if let (Some(profile), Some(npc)) = (&bot.profile, world.npc_templates.get(&npc_id)) {
        return profile.dps(npc);
    }
    // Synthetic test spots and legacy placeholders may have no NPC template.
    let level = bot.level;
    let role = bot.role.as_str();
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

pub(super) use crate::data_loader::FIRST_PROFESSION_OPTIONS;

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

impl BotState {
    // Only for paths that already admitted the bot to combat or an inventory operation.
    fn loaded_profile(&self) -> &profile::Profile {
        self.profile.as_deref().expect("bot profile was loaded")
    }

    pub(super) fn available_for_endgame(&self) -> bool {
        self.errand.is_none() && self.kill_progress == 0.
            && !self.hunt.as_ref().is_some_and(|m| m.engaged())
            && !self.clan_duty() && !self.war_patrol()
    }
}

fn spawn_point_for(world: &LoadedWorldData, class_id: u32, race: i32, salt: u64) -> (i32, i32, i32) {
    if let Some(points) = world.class_spawns.get(&class_id) {
        if !points.is_empty() {
            let p = &points[(hash64(salt) % points.len() as u64) as usize];
            return (p.loc_x, p.loc_y, p.loc_z);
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
    // so fresh worlds immediately populate all four Giran plaza quadrants.
    if level < 20 && seed.is_multiple_of(2) && find_plaza("Giran").is_some() {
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
    if bot.spot_id != spot.key {
        bot.risk.evacuating = false;
        if let Some(previous) = bot.hunt.take() { previous.release(bot); }
        bot.kill_progress = 0.;
    }
    bot.ground = spot.habitat.ground;
    bot.spacing = spot.spacing;
    bot.pulls = spot.habitat.pulls.clone();
    bot.spot_id = spot.key.clone();
    economy::ShotBudget::sync_field(bot);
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
        && bot.activity != "siege"
        && bot.activity != "party_companion"
        && bot.observing_raid.is_none()
        && !l2_world_data::restart::closes_towns(bot.karma);
    if should_relocate {
        let spot_region = spot_town(spot).to_string();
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

fn apply_spot(bot: &mut BotState, spots: &[BotSpot], index: &HuntingSpots, salt: u64, relocate_cold: bool) {
    if let Some(spot) = index.pick_available(spots, bot.level, salt, |s|s.habitat.ground.allows(bot)) {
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
pub(in crate::game_server) fn make_bot(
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

// The case-insensitive JS name pool saturates in large worlds. Bound the
// natural-name probes, then use a deterministic ASCII suffix within C4's limit.
// Every candidate is checked against both player and bot names.
fn available_bot_name(
    seq: u64,
    base: &BotNameBase<'_>,
    mut taken: impl FnMut(&str) -> bool,
) -> Option<String> {
    for attempt in 0..64u64 {
        let seed = seq as f64 + (attempt as f64) * 7919.0 + 1.0;
        let mut candidate = name_for(seed, Some(base));
        if attempt >= 8 {
            let suffix = format!("{:X}", seq.wrapping_add(attempt - 8) & 0xffff_ffff);
            candidate.truncate(16 - suffix.len());
            candidate.push_str(&suffix);
        }
        if !taken(&candidate) {
            return Some(candidate);
        }
    }
    None
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn make_bot_with_class(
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
    let mut writer = store.lock().ok()?;
    create_bot(world, spots, &HuntingSpots::default(), &mut writer, seq, region, local_index,
        level_hint, now_ms, max_level, class_id_override, shop_places, geodata_cache, None, None, &mut Default::default())
}

#[allow(clippy::too_many_arguments)]
fn create_bot(
    world: &LoadedWorldData,
    spots: &[BotSpot],
    index: &HuntingSpots,
    store: &mut WorldStore,
    seq: u64,
    region: &str,
    local_index: u64,
    level_hint: Option<i32>,
    now_ms: i64,
    max_level: u32,
    class_id_override: Option<u32>,
    shop_places: Option<&mut ShopPlacesRegistry>,
    geodata_cache: Option<&crate::game_server::geodata::SharedRegionCache>,
    suppliers: Option<&economy::Suppliers>,
    wave: Option<&population::Wave>,
    personas: &mut crate::persistence::bot_personas::Population,
) -> Option<BotState> {
    let city = suppliers.and_then(|s| s.city_seat(seq));
    let service = suppliers.and_then(|s| s.service(seq, max_level));
    let (class_id_override, level_hint) = service.map_or((class_id_override, level_hint), |job| {
        let (class, level) = job.seed();
        (Some(class), Some(level))
    });
    let base = base_for_index(local_index as f64, &format!("bot_{seq}"), Some(region))?;
    let base_class_id = class_id_override.unwrap_or(base.class_id.max(0) as u32);
    let race = if class_id_override.is_some() {
        // Explicit professions (for example station Warsmith 57) still
        // inherit the race and inventory rules of their starter class.
        let root = match base_class_id {
            0 | 10 | 18 | 25 | 31 | 38 | 44 | 49 | 53 => base_class_id,
            id => class_lineage(id)[0],
        };
        region_and_race_for_base_class(root).1
    } else {
        base.race
    };
    let is_dwarf = race == 4;
    // Ordinary characters earn their levels, including late arrivals. Only
    // fixed service jobs and explicit test fixtures supply a higher level.
    let level = level_hint.unwrap_or(1).clamp(1, max_level.max(1) as i32);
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
    let name = {
        city.map(|shop| shop.spec.name).filter(|n| !store.character_name_taken(n))
            .map(str::to_owned)
            .or_else(|| available_bot_name(seq, &name_base, |candidate| store.character_name_taken(candidate)))?
    };
    let mut bot = BotState {
        profile: None,
        flag_until_ms: 0,
        relations: None,
        persona: None,
        history: Default::default(),
        ground: Default::default(),
        risk: Default::default(),
        buffs: Default::default(),
        bag: Default::default(),
        commissions: Vec::new(),
        warehouse: None,
        project_stock: None,
        errand: None,
        next_review_ms: 0,
        decisions: Default::default(),
        recruit_review: None,
        agreement: None,
        shot_budget: Default::default(),
        provisions: None,
        servitor: None,
        hunt: None,
        learning: None,
        spacing: 0.,
        id: 0,
        account: account.clone(),
        name: name.clone(),
        class_id,
        race,
        sex: base.sex as i32,
        level,
        exp: baseline_exp,
        // GeneratedColdSeeder only funds a new character. Never top up on login.
        sp: i64::from(level).pow(2) * 3,
        adena: i64::from(level) * 85,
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
        pulls: None,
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
        order_wait_until_ms: 0,
        next_resolve_ms: now_ms + (hash64(seq) % 5_000) as i64,
        last_resolved_ms: now_ms,
        activity_started_ms: now_ms,
        clan_id: 0,
        karma: 0,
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
        ambition: None,
        courier: None,
        extra_stats: serde_json::Map::new(),
        afk_shop: None,
        afk_shop_backoff_until_ms: 0,
    };
    if level > 1 {
        apply_spot(&mut bot, spots, index, seq ^ 0x9e37, true);
    }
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
    let loadout = super::loadout::for_seed(world, base_class_id, bot.class_id, bot.level, &bot.role);
    if let (Some(shops), Some(job)) = (suppliers, service) {
        let (name, preferred) = job.place();
        let loc = shop_places.as_deref_mut().and_then(|reg| {
            ensure_town_shop_places(reg, name, geodata_cache);
            let key = format!("spawn:{seq}");
            let loc = reg.take_nearest(name, &key, preferred.0, preferred.1)?;
            temp_shop_key = Some(key);
            Some((loc.loc_x, loc.loc_y, loc.loc_z))
        }).unwrap_or(preferred);
        let rank = loadout.skills.iter().find(|s| s.self_id == 172).map_or(0, |s| s.level);
        shops.seat_service(job, &mut bot, loc, rank, now_ms);
        seated_town = name.into();
    } else if let Some(shop) = city {
        let spec = shop.spec;
        let loc = shop_places.as_deref_mut().and_then(|reg| {
            ensure_town_shop_places(reg, spec.town, geodata_cache);
            let key = format!("spawn:{seq}");
            let loc = reg.take_nearest(spec.town, &key, spec.loc_x, spec.loc_y)?;
            temp_shop_key = Some(key);
            Some((loc.loc_x, loc.loc_y, loc.loc_z))
        });
        shop.seat(&mut bot, loc);
    } else if merchant {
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
    // New merchants have no unbacked stock while waiting for a funded window.
    // Legacy one-line rows are still readable in existing worlds.
    if suppliers.is_some() && bot.activity == "merchant" {
        bot.market_stock = Some(0);
    }
    profile::refresh(&mut bot, world, Kit::seed(&loadout.gear), &loadout.skills, true);
    // Persist the class spawn as the origin, not the first kill location.
    // Shops already have their own seats. Use the equipped running speed.
    if level == 1
        && bot.activity == "hunting"
        && let Some(field) = index.starter_field(spots, &bot, seq)
    {
        bot.walk_to_first_field(field, now_ms);
    }
    if let Some(wave) = wave {
        wave.stamp(&mut bot);
    }
    let life = bot_life_row(&bot, now_ms);
    let created = store.seed_bot(life, bot.race, bot.sex, &loadout.gear, &loadout.skills, personas, seq)
        .map_err(|err| eprintln!("[living-world] failed to seed {account}: {err}"))
        .ok();
    let Some((id, items, persona)) = created else {
        if let (Some(reg), Some(key)) = (shop_places.as_deref_mut(), temp_shop_key.as_deref()) {
            reg.release(key);
        }
        return None;
    };
    if let (Some(reg), Some(key)) = (shop_places.as_deref_mut(), temp_shop_key.as_deref()) {
        reg.release(key);
        if city.is_none() {
            let key = if bot.activity == "crafting" { format!("state:{id}") } else { format!("bot:{id}") };
            reg.occupy(&key, &seated_town, bot.loc_x.into(), bot.loc_y.into());
        }
    }
    bot.id = id;
    bot.persona = Some(persona);
    if let Some(profile) = bot.profile.as_mut() {
        profile.kit.items = items;
    }
    if city.is_some() {
        if let Some(reg) = shop_places {
            reg.occupy(&format!("afk:{id}"), &bot.town, bot.loc_x.into(), bot.loc_y.into());
        }
    } else if bot.activity == "merchant" && service.is_none() {
        bot.merchant_title = Some(market_item_for_bot(id).1.to_string());
    }
    Some(bot)
}

/// Remaining AFK store stock for a merchant bot: the mutable remaining count
/// once a sale happened, otherwise the deterministic per-bot opening stock.
pub(super) fn market_stock_for_bot(bot: &BotState) -> i64 {
    bot.market_stock
        .unwrap_or_else(|| 20 + (hash64(bot.id as u64 ^ 0x1234) % 80) as i64)
        .max(0)
}

/// C4 bot signs have room for 29 ASCII characters. Preserve the full
/// item name on the trade line, even when the sign needs a shorter label.
fn bot_sale_title(name: &str) -> String {
    const LIMIT: usize = 29;
    let name = name.trim();
    if name.is_ascii() && !name.is_empty() && !name.ends_with("...") {
        if name.len() <= LIMIT {
            return name.to_owned();
        }
        if let Some(item) = name.strip_prefix("Recipe: ") {
            if "Rec: ".len() + item.len() <= LIMIT {
                return format!("Rec: {item}");
            }
            return "WTS Recipes".into();
        }
    }
    "WTS Hunting Drops".into()
}

/// Deterministic market item for a bot merchant, derived from its character id
/// so the advertised store title and the listing always describe the same item.
fn market_item_for_bot(bot_id: i64) -> (u32, &'static str) {
    MARKET_ITEMS[(hash64(bot_id as u64) % MARKET_ITEMS.len() as u64) as usize]
}

/// Resets a bot's cold-resolution window so dead time never catches up in one
/// burst after a death/revive transition.
pub(super) fn reset_bot_resolve_window(bot: &mut BotState, now_ms: i64) {
    bot.kill_progress = 0.0;
    if let Some(previous) = bot.hunt.take() { previous.release(bot); }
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
            enchant: line.enchant.max(0),
            owner_id: bot.id,
            owner_name: bot.name.clone(),
            self_id: line.self_id,
            name: line.name.clone(),
            count: line.count,
            price: line.price,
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
        enchant: 0,
        owner_id: bot.id,
        owner_name: bot.name.clone(),
        self_id,
        name: name.to_string(),
        count: stock,
        price,
        town,
        store_type: 1,
        loc_x: bot.loc_x,
        loc_y: bot.loc_y,
        loc_z: bot.loc_z,
    })
}

fn build_raid_bosses(world: &LoadedWorldData) -> Vec<RaidBossSim> {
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
        let tmpl = &world.npc_templates[id];
        if !tmpl.raid_boss {
            continue;
        }
        let Some(&(x, y, z)) = spawn_locs.get(id) else {
            continue;
        };
        let max_hp = tmpl.max_hp.max(1.0);
        out.push(RaidBossSim {
            object_id: None,
            npc_id: *id,
            name: tmpl.name.clone(),
            level: tmpl.level,
            max_hp,
            hp: 0.,
            x,
            y,
            z,
            alive: false,
            respawn_at_ms: 0,
            respawn_ms: 0,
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
    "nativeRespawnAt",
    "nativeKillProgress",
    "nativeHunt",
    "nativeServitor",
    "nativeBuffs",
    "nativeRebuffDone",
    "nativePotion",
    "nativeCharges",
    "nativeMarketStock",
    "nativeErrand",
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
        "merchant" | "crafting" | "shopping" | "resting" | "traveling" | "grouped" | delivery::AWAY | "olympiad"
    )
}

pub(super) fn bot_life_row(bot: &BotState, now_ms: i64) -> BotLifeRow {
    BotLifeRow {
        pvp: bot.extra_stats.get("nativeTally").and_then(|t| t.get(0))
            .and_then(Value::as_i64).unwrap_or(0).clamp(0, i32::MAX as i64) as i32,
        character_id: bot.id,
        account_name: bot.account.clone(),
        character_name: bot.name.clone(),
        level: bot.level,
        class_id: bot.class_id as i32,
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
        hp: bot.hp.clamp(0.0, bot.max_hp),
        max_hp: bot.max_hp,
        mp: bot.mp.clamp(0.0, bot.max_mp),
        max_mp: bot.max_mp,
        party_id: bot.party_id.clone(),
        stats_json: checkpoint::stats::encode(bot,now_ms),
        activity_started_at: Some(bot.activity_started_ms),
        next_resolve_at: Some(bot.next_resolve_ms),
        last_resolved_at: Some(bot.last_resolved_ms),
        updated_at: now_ms,
    }
}

impl LivingWorld {
    fn reload_committed_kits(&mut self, world: &LoadedWorldData, st: &mut WorldStore) {
        for id in self.kit_reload.drain(..) {
            st.invalidate_combat_kit(id);
        }
        let changed = st.take_changed_combat_kits();
        if changed.is_empty() { return; }
        use crate::game_server::perf::elapsed_us;
        use std::time::Instant;
        let start = Instant::now();
        let mut prepared = st.take_prefetched_kits();
        let mut rebuild = 0;
        for id in changed {
            let Some(&slot) = self.by_id.get(&id) else { continue };
            let rows = if let Some(rows) = prepared.remove(&id) {
                self.work.kit_prefetched += 1;
                rows
            } else if let Ok(rows) = st.load_bot_kit(id) {
                rows
            } else {
                self.work.kit_reload_errors += 1;
                self.kit_reload.push(id);
                continue;
            };
            let timer = Instant::now();
            let kit = Kit { items: rows.items, skills: rows.skills };
            let grants = self.dirty_training.get(&id).map_or(&[][..], |plan| plan.as_ref());
            profile::refresh(&mut self.bots[slot], world, kit, grants, false);
            self.bot_visibility.invalidate_stats(id);
            self.work.kit_reloads += 1;
            rebuild += elapsed_us(timer);
        }
        let peak = &mut self.work.peak_us;
        peak.kit_read = peak.kit_read.max(elapsed_us(start).saturating_sub(rebuild));
        peak.kit_rebuild = peak.kit_rebuild.max(rebuild);
    }

    pub(super) fn bench_counts(&self) -> (usize, usize, usize, usize) {
        let hot = self.bots.iter().filter(|b| b.phase == "hot").count();
        (
            self.bots.len(),
            hot,
            self.bot_visibility.tracked_len(),
            self.tick_geo_loaded.len(),
        )
    }

    pub(in crate::game_server) fn add_bot(&mut self, mut bot: BotState) {
        self.suppliers.restore_offers(&mut bot);
        self.chatter.membership(bot.id, 0, bot.clan_id);
        self.by_name.insert(bot.name.to_ascii_lowercase(), bot.id);
        self.by_id.insert(bot.id, self.bots.len());
        self.bots.push(bot);
    }

    pub(in crate::game_server) fn named(&self, name: &str) -> Option<i64> {
        let id = *self.by_name.get(&name.to_ascii_lowercase())?;
        let bot = self.bots.get(*self.by_id.get(&id)?)?;
        bot.name.eq_ignore_ascii_case(name).then_some(id)
    }

    pub(in crate::game_server) fn decision_trace_stats(&self) -> Value {
        self.trace.stats()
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

    pub(in crate::game_server) fn initialize(
        &mut self,
        world: &LoadedWorldData,
        config: &SimulationConfig,
        store: &Arc<Mutex<WorldStore>>,
        now_ms: i64,
    ) {
        if self.initialized {
            return;
        }
        let mut boot = startup::Load::begin(config.bot_population.enabled, store);
        self.started_ms = now_ms;
        self.knowledge_disabled = !config.bot_population.knowledge_errors_enabled;
        self.initialized = true;
        self.next_cold_manor_review_ms =
            now_ms + super::cold_manor::COLD_MANOR_REVIEW_INTERVAL_MS;
        self.next_cold_seven_signs_review_ms =
            now_ms + super::cold_seven_signs::COLD_SEVEN_SIGNS_REVIEW_INTERVAL_MS;
        self.cold_q348.next_review_ms =
            now_ms + super::cold_q348::REVIEW_MS;
        self.cold_olympiad.next_review_ms =
            now_ms + super::cold_olympiad::COLD_OLYMPIAD_REVIEW_INTERVAL_MS;
        self.land_steps = Some(land_step_filter(&world.water_zones));
        self.spots = build_spots(world);
        self.teleports = world.teleports.clone();
        self.hunt_index = HuntingSpots::build(&self.spots, config.effective_max_level());
        self.raid_bosses = build_raid_bosses(world);
        self.next_clan_review_ms = now_ms + config.clan_simulation.resolve_interval_ms.max(1_000) as i64;
        self.next_party_ms = now_ms + 10_000;
        self.next_siege_tick_ms = now_ms + 1_000;
        self.next_raid_review_ms = now_ms + 30_000;
        // Populate AFK merchant listings on the first living tick so players
        // logging in immediately see store titles and open-store windows.
        self.next_market_ms = now_ms;
        self.next_persist_ms = now_ms + persist_step_ms(config.world_time_scale);

        if !config.bot_population.enabled {
            return;
        }
        self.crest_pack = super::bot_visuals::BotCrestPack::from_data_dir(&config.data_dir);
        if let Ok(mut st) = store.lock() {
            if let Err(err) = st.backfill_legacy_bot_appearances(
                super::bot_visuals::deterministic_bot_appearance,
            ) {
                eprintln!("l2-server: failed to backfill legacy bot appearances: {err}");
            }
        }
        if config.bot_population.decision_trace && let Ok(db) = store.lock() {
            self.trace = super::trace::Trace::start(db.db_path());
        }
        let rates=reward_rate_profile(&config.general);
        self.hunt_index.index_souls(world, &self.spots);
        self.index_order_sources(world,rates);
        self.earning_index = grounds::earning::Index::build(world, &self.spots, rates);
        self.suppliers = economy::Suppliers::for_rates(world, &rates);
        self.prepare_price_data(world, rates, now_ms);
        self.suppliers.progression_cap = config.effective_max_level().max(1);
        self.suppliers.configure_enchant(config.enchant);
        self.hunt_prices.refresh(&self.suppliers, &self.market_counters);
        self.services.set_rates(&rates);
        self.suppliers.buyers_disabled = config.bot_population.static_buyers_disabled;
        self.suppliers.shots_disabled = config.bot_population.static_shots_disabled;

        self.work.boot_us.catalog = boot.lap();
        if let Ok(mut st) = store.lock() {
            match startup::rates::wake_on_change(&mut st,&config.general,rates) {
                Ok(n) => self.work.rate_wakeups = n as u64,
                Err(err) => {
                    self.work.rate_wake_errors += 1;
                    eprintln!("[living-world] progression rate refresh failed: {err}");
                }
            }
        }
        self.work.boot_us.rates = boot.lap();
        // Restore persisted bots first; seed a starter wave only on an empty population.
        let rows = store
            .lock()
            .map(|st| st.load_bot_life_states())
            .unwrap_or_default();
        let soul_quests = store.lock().ok().and_then(|st| {
            st.bot_soul_quests().map_err(|err| {
                eprintln!("[living-world] soul quest restore failed: {err}");
            }).ok()
        }).unwrap_or_default();
        let mut symbols = store
            .lock()
            .ok()
            .and_then(|st| {
                self.suppliers.refresh_dyes(&st, now_ms);
                st.bot_symbols()
                    .map_err(|e| eprintln!("[living-world] symbol restore: {e}"))
                    .ok()
            })
            .unwrap_or_default();
        let mut warehouses = store.lock().ok().and_then(|st| {
            self.suppliers.restore_recipes(&st);
            st.bot_storage().map_err(|err| {
                eprintln!("[living-world] warehouse restore failed: {err}");
            }).ok()
        }).unwrap_or_default();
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
        let cap_level = config.effective_max_level().max(1);
        let bot_thresholds = &world.static_world.experience().levels;
        let max_allowed_bot_exp = bot_thresholds
            .get(cap_level as usize)
            .map(|upper| upper.saturating_sub(1))
            .unwrap_or(0);
        let population = config.bot_population.max_playing_population as usize;
        let mut personas = store.lock().ok().and_then(|mut db| {
            db.bot_personas(rows.iter().filter(|row|basics.contains_key(&row.character_id)), population, now_ms)
                .map_err(|err| eprintln!("[living-world] persona restore failed: {err}")).ok()
        }).map(|(pool,profiles)| {
            self.personas = pool;
            profiles
        }).unwrap_or_default();
        self.personas.configured = population;
        self.work.boot_us.read = boot.lap();
        self.bots.reserve(rows.len());
        self.by_id.reserve(rows.len());
        self.by_name.reserve(rows.len());
        self.pending_training.reserve(rows.len());
        let mut reconciled_ids: HashSet<i64> = HashSet::new();
        let mut loans = const_party::Recovery::default();
        let mut fields = super::hunting_spots::Upgrade::for_world(world);
        for mut row in rows {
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
            let raid_interrupted = row.party_id.as_deref().is_some_and(|p|p.starts_with("native_raid_"));
            let converted_from_transient = raid_interrupted || matches!(
                row.activity.as_str(),
                "siege" | "raid" | "party_companion" | "alliance" | delivery::AWAY | "olympiad"
            );
            let restored_activity = if converted_from_transient {
                "hunting".to_string()
            } else {
                row.activity.clone()
            };
            // Accelerated runs can save dates later than the next server's epoch.
            // Preserve elapsed time on this bot's timers without changing the player
            // clock or the relative timers in nativeHunt. Real downtime still counts.
            let rewind = row.updated_at.saturating_sub(now_ms).max(0);
            let rebase = |t: i64| t.saturating_sub(rewind);
            let restored_activity_started_ms = if converted_from_transient {
                now_ms
            } else {
                row.activity_started_at.map(rebase).unwrap_or(now_ms)
            };
            let mut restored_extra_stats = match serde_json::from_str::<serde_json::Value>(&row.stats_json) {
                Ok(Value::Object(map)) => map,
                _ => serde_json::Map::new(),
            };
            let (changed,unknown) = fields.apply(&self.hunt_index,&self.spots,&mut row.spot_id,
                (row.loc_x,row.loc_y,row.loc_z),&mut restored_extra_stats);
            self.work.ground_upgrades += changed;
            self.work.ground_unknown += unknown;
            if rewind > 0 {
                if let Some(pools) = restored_extra_stats.get_mut("gnomeAllowance").and_then(Value::as_object_mut) {
                    for rate in pools.values_mut() {
                        if let Some(at) = rate.get_mut("at")
                            && let Some(saved) = at.as_i64()
                        {
                            *at = json!(rebase(saved));
                        }
                    }
                }
                for key in ["nativeRaidPacingAt", "nativeRaidCooldownUntil", "nativeFlagUntil", "nativeConflictUntil", "nativeCpAt"] {
                    if let Some(t) = restored_extra_stats.get_mut(key)
                        && let Some(saved) = t.as_i64()
                    {
                        *t = json!(rebase(saved));
                    }
                }
            }
            // As in BotLifeState the SQL slots determine the passive and
            // supersede a stale or incomplete JS statsJson mirror.
            let tattoos = symbols.remove(&row.character_id);
            if let Some(slots) = tattoos {
                restored_extra_stats.insert("hennas".into(), json!(slots));
            } else {
                restored_extra_stats.remove("hennas");
            }
            economy::restore_choice(&mut restored_extra_stats);
            let stat = |key: &str| restored_extra_stats.get(key);
            let kills = stat("kills").and_then(Value::as_u64).unwrap_or_default();
            let deaths = stat("deaths").and_then(Value::as_u64).unwrap_or_default();
            let market_stock = stat("nativeMarketStock").and_then(Value::as_i64).map(|n| n.max(0));
            let respawn_at_ms = stat("nativeRespawnAt").and_then(Value::as_i64).map(rebase)
                .or_else(|| (restored_activity == "dead").then_some(row.next_resolve_at.map(rebase).unwrap_or(now_ms)));
            let restored_dead = respawn_at_ms.is_some();
            let errand = stat("nativeErrand").and_then(|s| serde_json::from_value(s.clone()).ok());
            let mut buffs = super::buffs::Book::restore(world, stat("nativeBuffs"), now_ms.max(0) as u64, rewind as u64);
            if let Some(slots) = tattoos {
                crate::game_server::henna::sync_henna_passive_effect(
                    world,
                    &mut buffs.active,
                    &slots.map(|v| v.unwrap_or(0)),
                );
            }
            if !restored_dead {
                buffs.declined=stat("nativeRebuffDone").and_then(Value::as_bool)==Some(true);
                buffs.potion = super::recovery::Periodic::from_snapshot(stat("nativePotion"), now_ms, rewind);
                if stat("nativeHunt").is_none() {
                    buffs.charges = super::tactics::charges::Stack::restore(
                        stat("nativeCharges"), now_ms.max(0) as u64, rewind as u64);
                }
            }
            let servitor = super::servitors::Life::restore(stat("nativeServitor").cloned(),world,rewind,restored_dead);
            let encounter = stat("nativeHunt").and_then(|s| serde_json::from_value(s.clone()).ok());
            let progress = stat("nativeKillProgress").and_then(Value::as_f64)
                .filter(|n| (0.0..1.0).contains(n)).unwrap_or_default();
            let restored_karma = restored_extra_stats
                .get("karma")
                .and_then(|k| k.as_i64())
                .map(|k| k.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
                .unwrap_or(0);
            for key in MANAGED_STATS_KEYS {
                restored_extra_stats.remove(*key);
            }
            if soul_quests.contains(&row.character_id) {
                restored_extra_stats.insert(economy::soul::QUEST.into(), json!(true));
            } else {
                restored_extra_stats.remove(economy::soul::QUEST);
            }
            let mut bot = BotState {
                profile: None,
                persona: personas.remove(&row.character_id),
                ground: Default::default(),
                risk: risk::Tracker::restore(&mut restored_extra_stats,kills,deaths,now_ms),
                history: parties::History::restore(restored_extra_stats.remove("partyHistory"),rewind),
                relations: relations::Journal::restore(restored_extra_stats.remove("nativeRelations"),rewind),
                flag_until_ms: restored_extra_stats.remove("nativeFlagUntil").and_then(|v|v.as_i64()).unwrap_or(0),
                buffs,
                bag: Default::default(),
                commissions: Vec::new(),
                warehouse: warehouses.remove(&row.character_id),
                project_stock: None,
                errand,
                next_review_ms: 0,
                decisions: situations::Decisions::restore_life(&mut restored_extra_stats, kills),
                recruit_review: None,
                agreement: restored_extra_stats.remove("nativePartyAgreement").and_then(|v|serde_json::from_value(v).ok()),
                shot_budget: Default::default(),
                provisions: economy::KitPlan::restore(&mut restored_extra_stats),
                servitor,
                hunt: None,
                learning: learning::Journal::restore(&mut restored_extra_stats, now_ms, rewind),
                spacing: 0.,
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
                    row.hp
                } else if row.hp <= 0.0 || row.max_hp <= 0.0 {
                    max_hp
                } else {
                    row.hp
                },
                max_hp,
                mp: if (promoted && !restored_dead) || row.max_mp <= 0.0 {
                    max_mp
                } else {
                    row.mp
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
                pulls: None,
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
                order_wait_until_ms: 0,
                next_resolve_ms: now_ms + (hash64(row.character_id as u64) % 5_000) as i64,
                last_resolved_ms: now_ms,
                activity_started_ms: restored_activity_started_ms,
                clan_id: bot_clan_ids.get(&row.character_id).copied().unwrap_or(0),
                karma: restored_karma,
                party_id: if raid_interrupted { None } else { row.party_id },
                dead: restored_dead,
                respawn_at_ms: respawn_at_ms.unwrap_or_default(),
                kills,
                deaths,
                town: restored_town,
                merchant_title: if restored_merchant {
                    Some(market_item_for_bot(row.character_id).1.to_string())
                } else {
                    None
                },
                market_stock,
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
                ambition: ambition::Journal::restore(restored_extra_stats.remove("nativeAmbition"),now_ms,rewind),
                courier: None,
                extra_stats: restored_extra_stats,
                afk_shop: None,
                afk_shop_backoff_until_ms: 0,
            };
            let recovered = loans.recover(&mut bot, now_ms);
            if recovered {
                self.link_snapshot(bot.id);
            }
            if restored_merchant {
                if bot.extra_stats.contains_key("stationTrader") {
                    bot.merchant_title = None;
                }
                self.suppliers.restore_city(&mut bot);
            }
            if bot.errand.is_some() || !is_non_hunting_town_activity(&bot.activity) {
                let spots = &self.spots;
                if let Some(spot) = self.hunt_index.restored(spots, &bot.spot_id, bot.loc_x, bot.loc_y, bot.loc_z) {
                    sync_bot_spot_location(&mut bot, spot, false);
                    if !bot.dead && bot.phase == "cold" && !converted_from_transient && !recovered {
                        bot.kill_progress = progress;
                        bot.hunt = encounter;
                    }
                } else if let Some(spot) = self.hunt_index.starter_field(spots, &bot, row.character_id.unsigned_abs()) {
                    // A missing starter spot must not send a returning hunter
                    // to a random race's hunting grounds across the map.
                    sync_bot_spot_location(&mut bot, spot, false);
                } else {
                    apply_spot(&mut bot, spots, &self.hunt_index, row.character_id.unsigned_abs(), false);
                }
            }
            if let Some(next) = bot.extra_stats.get("nativeRaidPacingAt").and_then(Value::as_i64) {
                self.next_raid_start_ms = self.next_raid_start_ms.max(next);
            }
            // A remote chat belongs to a connection and expires on restart.
            if !bot.finish_visit(now_ms) {
                if raid_interrupted && !bot.dead {
                    let home = (bot.spot_x, bot.spot_y, bot.spot_z);
                    economy::march(&mut bot, home, now_ms);
                } else {
                    economy::resume(&mut bot, now_ms, if recovered { 0 } else { rewind });
                }
            }
            let id = bot.id;
            if promoted {
                reconciled_ids.insert(id);
            }
            self.pending_training.insert(id);
            self.add_bot(bot);
        }
        loans.finish(self);
        // Recovery credits the private category experience of both parties.
        // Their IDs and remembered counters must already be visible.
        if let Ok(st) = store.lock() {
            self.load_market_history(&st);
        }
        self.restore_ambition(now_ms);
        self.restore_campaigns(now_ms);
        self.restore_hunting_parties();
        for idx in 0..self.bots.len() {
            self.recover_field_walk(idx, now_ms, true);
        }
        self.work.boot_us.actors = boot.lap();
        let kits = boot.join(&mut self.work.boot_us);
        self.reconcile_training(world, store, now_ms, Some(advancement::Restore {
            promoted: &reconciled_ids,
            kits,
        }));
        // A restored delivery must see the real persisted paperdoll and bag.
        self.settle_help();
        self.work.boot_us.profiles = boot.lap();
        for bot in &mut self.bots {
            bot.resume_learning(&rates);
            self.suppliers.restore_station(bot);
        }
        if !reconciled_ids.is_empty() {
            let promoted_count = reconciled_ids.len();
            self.push_event(
                "profession",
                format!("Promoted {promoted_count} restored bot(s)"),
                now_ms,
                2,
            );
        }

        self.shop_places.reset();
        for b in self.bots.iter().filter(|b| b.afk_shop.as_ref().is_some_and(|s| s.city.is_some())) {
            self.shop_places.occupy(&format!("afk:{}", b.id), &b.town, b.loc_x.into(), b.loc_y.into());
        }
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
                    // Existing saves may contain a full item name as the sign.
                    let title = if shop.store_type == 1 {
                        bot_sale_title(&shop.title)
                    } else {
                        shop.title
                    };
                    bot.merchant_title = Some(title.clone());
                    bot.afk_shop = Some(AfkBotShop {
                        city: None,
                        shop_id: shop.id,
                        store_type: shop.store_type,
                        title,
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
                || (bot.activity == "merchant" && bot.merchant_title.is_none()
                    && !bot.extra_stats.contains_key("stationTrader"))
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

        // Older saves can have holes from failed name reservations.
        self.bot_seq = self.bots.iter()
            .filter_map(|bot| bot.account.strip_prefix("bot_pop_")?.parse::<u64>().ok())
            .filter_map(|seq| seq.checked_add(1))
            .max().unwrap_or(0).max(self.bots.len() as u64);
        self.wave = population::Wave::restore(&self.bots, config);
        if self.bots.is_empty() {
            self.schedule_wave(config, now_ms);
        }
        // Delay the first market tick to match the normal 5s cadence so freshly
        // restored cold bots near towns are not hijacked before players connect.
        self.next_market_ms = now_ms.saturating_add(5_000);
        // A legacy world may have sent every mid-level hunter to the same
        // handful of explicit spawns. Reconcile before admitting observers.
        if let Ok(db)=store.lock() && let Ok(tallies)=db.bot_tallies() {
            for (id,pvp,pk,karma) in tallies {
                if let Some(&i)=self.by_id.get(&id) {
                    let b=&mut self.bots[i];
                    b.karma=karma;
                    b.extra_stats.insert("nativeTally".into(),json!([pvp, pk]));
                }
            }
        }
        self.work.boot_us.shops = boot.lap();
        self.restore_contests(now_ms);
        self.balance_fields(now_ms, true);
        self.start_worker_threads(config, store);
        // Rebuild clan membership from persisted clan rows; player clans stay
        // outside the autonomous bot simulation.
        let clans = store.lock().map(|st| st.fetch_clans()).unwrap_or_default();
        for clan in clans {
            // Player-led clans may also have generated members. Restore their
            // identity without giving the simulation the player's authority.
            let roster = store.lock().map(|st| st.fetch_clan_members(clan.id)).unwrap_or_default();
            let mut members = Vec::with_capacity(roster.len());
            for m in roster {
                members.push(m.id);
                if let Some(&idx) = self.by_id.get(&m.id) {
                    self.set_membership(idx, clan.id);
                    self.bot_visibility.remember_title(m.id, clan.id, &m.title);
                }
            }
            if !self.by_id.contains_key(&clan.leader_id)
                || !store.lock().is_ok_and(|st| st.clan_allows_simulation(clan.id)) {
                continue;
            }
            self.clan_crest_cache.insert(clan.id, (clan.crest_id, clan.ally_id, clan.ally_crest_id));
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
            &self.clans, &mut self.clan_crest_cache, store, now_ms, true,
        );
        if config.clan_simulation.enabled && config.clan_simulation.management.enabled
            && let Ok(st) = store.lock() {
            self.strategies.restore(&st);
        }
        if let Ok(st) = store.lock()
            && let Ok(wars) = st.fetch_all_clan_wars() {
            self.project_wars(&wars.into_iter().collect());
        }
        boot.finish(&mut self.work.boot_us, self.bots.len());
    }

    pub(super) fn start_worker_threads(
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
                            PersistCmd::Save(work) => work.execute(&store_bg),
                            PersistCmd::Audit(turn, _pending) => {
                                if let Ok(mut db) = store_bg.lock()
                                    && let Err(err) = turn.save(&mut db)
                                {
                                    eprintln!("[living-world] bot usage write failed: {err}");
                                }
                            }
                            PersistCmd::Dialogue(turn, _pending) => {
                                if let Ok(mut db) = store_bg.lock()
                                    && let Err(err) = turn.save(&mut db)
                                {
                                    eprintln!("[living-world] bot dialogue write failed: {err}");
                                }
                            }
                            #[cfg(test)]
                            PersistCmd::Upsert(batch) => {
                                if let Ok(mut st) = store_bg.lock() {
                                    if let Err(err) = st.upsert_bot_life_states(&batch) {
                                        eprintln!("[living-world] failed to save bots: {err}");
                                    }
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
                let land_steps = self.land_steps.clone();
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
                        geo.replace_ground_step_filter(land_steps);
                        let mut reported_missing = HashSet::new();
                        let mut siege_routes = super::siege::navigation::SiegeRoutes::default();
                        while let Ok(request) = req_rx.recv() {
                            let (route, segment_to) = if matches!(request.target,GeodataTarget::Pursuit{..}) {
                                (geo.find_path_with_options(request.from,request.to,1600,32.,96.),None)
                            } else if request.segmented {
                                let landing = match request.target {
                                    GeodataTarget::Bot { goal, .. } => {
                                        field_waypoint(&mut geo, request.from, request.to, goal)
                                    }
                                    _ => geo.nearest_walkable_point(request.to.0, request.to.1, request.to.2),
                                };
                                match landing {
                                    Some(snapped) => (
                                        geo.find_path(request.from, snapped),
                                        Some(snapped),
                                    ),
                                    // Fast-reject unwalkable segmented waypoints instead of
                                    // exhausting 24k A* nodes into a solid obstacle interior.
                                    None => (None, Some(request.to)),
                                }
                            } else if matches!(request.target, GeodataTarget::Siege { .. }) {
                                (siege_routes.path(&mut geo, request.from, request.to), None)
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

    fn sync_tick_geo_world(&mut self) {
        let world = self.tick_geo_world.get_or_insert_with(|| {
            let mut w = l2_geodata_core::GeodataWorld::new();
            w.replace_ground_step_filter(self.land_steps.clone());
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

    /// Only the world thread produces turns. Each queued item holds a
    /// reference until its transaction finishes. Bound the backlog even
    /// when the database stalls, without stalling the game or the reply.
    pub(in crate::game_server::bots) fn record_dialogue(
        &mut self,
        player: i64,
        bot: i64,
        channel: &str,
        question: &str,
        reply: Option<&str>,
        now: i64,
    ) {
        let Some(exchange) = crate::persistence::bot_chat::Exchange::new(
            player, bot, channel, question, reply, now,
        ) else { return };
        self.enqueue_dialogue(exchange, false);
    }

    pub(super) fn record_model_turn(&mut self, audit: crate::persistence::bot_chat::inference::Audit) {
        if Arc::strong_count(&self.dialogue_backlog) <= 192
            && let Some(tx) = &self.persist_tx
        {
            let _ = tx.send(PersistCmd::Audit(Box::new(audit), Arc::clone(&self.dialogue_backlog)));
        }
    }

    pub(in crate::game_server::bots) fn enqueue_dialogue(
        &mut self, exchange: crate::persistence::bot_chat::Exchange, confirmation: bool,
    ) {
        if Arc::strong_count(&self.dialogue_backlog) <= 256
            && let Some(tx) = &self.persist_tx
            && tx.send(PersistCmd::Dialogue(Box::new(exchange), Arc::clone(&self.dialogue_backlog))).is_ok()
        {
            if confirmation {
                self.work.dialogue_confirmations += 1;
            } else {
                self.work.dialogue_turns += 1;
            }
        } else {
            self.work.dialogue_skipped += 1;
        }
    }

    /// Fences queued async bot-life persistence batches so a synchronous
    /// SQLite transaction cannot be overwritten by a stale in-flight snapshot.
    pub(in crate::game_server) fn flush_persist_barrier(&self) {
        if let Some(tx) = &self.persist_tx {
            let (ack_tx, ack_rx) = std::sync::mpsc::sync_channel(1);
            if tx.send(PersistCmd::Barrier(ack_tx)).is_ok() {
                let _ = ack_rx.recv();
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
        self.seed_slice(world, store, now_ms, max_level, 8, 5);
    }

    fn seed_slice(
        &mut self,
        world: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        now_ms: i64,
        max_level: u32,
        limit: usize,
        budget_ms: u64,
    ) {
        let take = self.pending_spawns.len().min(limit);
        let mut spawned = 0;
        let start = std::time::Instant::now();
        for n in 0..take {
            // Each starter is a single transaction. Leave time for live
            // players even during a cold start on a slower disk.
            if n > 0 && start.elapsed() >= std::time::Duration::from_millis(budget_ms) {
                self.work.seed_slices += 1;
                break;
            }
            // Contention is not a failed spawn. Reserve the name and commit
            // the character under the same lock, releasing it between bots.
            let mut writer = match store.try_lock() {
                Ok(db) => db,
                Err(std::sync::TryLockError::WouldBlock) => {
                    self.work.seed_deferred += 1;
                    break;
                }
                Err(std::sync::TryLockError::Poisoned(_)) => {
                    eprintln!("[living-world] cannot create bots with a poisoned store");
                    break;
                }
            };
            let Some(pending) = self.pending_spawns.pop_front() else { break };
            let created = create_bot(
                world,
                &self.spots,
                &self.hunt_index,
                &mut writer,
                pending.seq,
                pending.region,
                pending.local_index,
                pending.level_hint,
                now_ms,
                max_level,
                pending.class_id_override,
                Some(&mut self.shop_places),
                self.geodata_cache.as_ref(),
                Some(&self.suppliers),
                self.wave.as_ref(),
                &mut self.personas,
            );
            drop(writer);
            if let Some(bot) = created {
                // seed_bot already committed character, inventory, skills and life atomically.
                // Count verified SQLite receipts before the first swing.
                // In accelerated worlds early waves can expend all their
                // tutorial shots before the last wave has even spawned.
                if bot.profile.as_ref().is_some_and(|p| {
                    let mut rows=p.kit.items.iter().filter(|i|matches!(i.self_id,5789|5790));
                    rows.next().is_some_and(|item| item.id>0 && matches!((item.self_id,item.amount),(5789,600)|(5790,300)))
                        && rows.next().is_none()
                }) {
                    self.work.starter_shot_grants+=1;
                }
                if let Some(wave) = &mut self.wave {
                    wave.members.push(self.bots.len());
                }
                self.add_bot(bot);
                spawned += 1;
            }
        }
        if spawned > 0 {
            self.push_event(
                "population",
                format!("Spawned {spawned} bots ({} live)", self.bots.len()),
                now_ms,
                1,
            );
        }
    }

    fn schedule_wave(&mut self, config: &SimulationConfig, now_ms: i64) {
        if !self.pending_spawns.is_empty() {
            return;
        }
        let Some(wave) = &mut self.wave else { return };
        let pop = &config.bot_population;
        let queued = wave.next_batch(&self.bots, pop);
        let class_mix = &pop.class_mix;
        for _ in 0..queued {
            let seq = self.bot_seq;
            let (region, class_id) = pick_weighted_class_and_region(class_mix, seq);
            let local_index = seq;
            self.bot_seq += 1;
            self.pending_spawns.push_back(PendingSpawn {
                seq,
                region,
                local_index,
                level_hint: None,
                class_id_override: Some(class_id),
            });
        }
        let number = wave.number;
        if queued > 0 {
            self.push_event(
                "population",
                format!("Wave {number} queued {queued} bots"),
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
        self.tick_with_sieges(
            world,
            config,
            store,
            now_ms,
            players,
            &mut sieges,
            &mut cleared,
            &newly_activated,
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
    ) {
        if !self.initialized {
            self.initialize(world, config, store, now_ms);
        }
        use crate::game_server::perf::elapsed_us;
        use std::time::Instant;
        self.work.updates += 1;
        let mut timer = Instant::now();
        // Shops do not enter either hunting loop. Use elapsed simulation
        // time once for both visible and cold crafters. Reopening a window
        // must never refill the crafter or replay time spent offline.
        let seated_seconds = if self.last_tick_ms > 0 {
            now_ms.saturating_sub(self.last_tick_ms).max(0) as f64 / 1000.
                * l2_stat_core::regen_state_multiplier(true, false)
        } else { 0. };
        self.last_tick_ms = now_ms;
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
        if config.bot_population.enabled {
            self.schedule_wave(config, now_ms);
        }
        if !self.pending_spawns.is_empty() {
            self.drain_pending_spawns(world, store, now_ms, config.effective_max_level());
            self.work.peak_us.seed = self.work.peak_us.seed.max(elapsed_us(timer));
        }

        let geo_start = Instant::now();
        // Refresh cached geodata view once per tick before cold->hot activation
        // and hot-bot movement so both share the same loaded region snapshot.
        self.sync_tick_geo_world();

        self.work.peak_us.geo_sync = self.work.peak_us.geo_sync.max(elapsed_us(geo_start));
        self.work.peak_us.import = self.work.peak_us.import.max(elapsed_us(timer));
        let interest_timer = Instant::now();
        self.refresh_interest(&config.bot_population, now_ms, players);
        let mut cooled = Vec::new();
        let mut washing = Vec::new();
        let mut ended_visits = Vec::new();
        let mut submerged = Vec::new();
        let competing = super::cold_olympiad::active_and_hvb_match_participants(&self.cold_olympiad);
        let act_geo_world = self.tick_geo_world.as_ref();
        let act_loaded = &self.tick_geo_loaded;
        for (slot,bot) in self.bots.iter_mut().enumerate() {
            if bot.activity == "olympiad" { continue; }
            if !bot.dead && bot.mp < bot.max_mp && has_open_craft_shop(bot)
                && let Some(profile) = &bot.profile
            {
                bot.mp = (bot.mp + profile.mp_regen * seated_seconds).min(bot.max_mp);
            }
            pacing::effects(bot, world, now_ms, &self.by_id, &mut self.bot_visibility, &mut self.work);
            if bot.activity == const_party::WAITING || bot.fetching() { continue; }
            let near = self.interest.live(slot);
            bot.flag_expired(now_ms);
            // The character and population tallies were reconciled on
            // load. A viewer cache cannot overwrite a newer kill or wash.
            if bot.karma > 0 { washing.push(slot); }
            self.contests.track(slot, bot, &self.hunt_index, &self.spots, now_ms);
            if config.clan_simulation.enabled && config.clan_wars.enabled {
                self.campaign.track(slot,bot);
            }
            let was_hot = bot.phase == "hot";
            let now_hot = near || matches!(bot.activity.as_str(), "party_companion" | "raid" | "ambition" | "alliance" | "siege");
            // An interrupted chat can outlive its movement state. Walk home
            // as soon as combat and trades have relinquished the actor.
            if was_hot && now_hot && bot.extra_stats.contains_key("nativeChatVisit")
                && !self.bot_visibility.pve.get(&bot.id).is_some_and(|p| p.waiting_for_speaker())
                && !self.bot_visibility.is_retaliating(bot.id)
                && !self.bot_visibility.collections.contains_key(&bot.id)
            {
                ended_visits.push(slot);
            }
            if now_hot && !was_hot {
                bot.activate_actor(now_ms);
            } else if !now_hot && bot.phase != "cold" {
                if was_hot {
                    self.bot_visibility.orders.clear_policy(bot.id);
                    if bot.finish_visit(now_ms) {
                        self.bot_visibility.pve.remove(&bot.id);
                    }
                }
                if was_hot && bot.party_id.is_some() && self.bot_visibility.is_tracked(bot.id) {
                    cooled.push(bot.id);
                }
                if was_hot && let Some(pve) = self.bot_visibility.pve.get(&bot.id) {
                    let now = now_ms.max(0) as u64;
                    if pve.next_action_ms > now {
                        bot.buffs.reserve(super::recovery::ACTION_LOCK, now, pve.next_action_ms-now);
                    }
                }
                "cold".clone_into(&mut bot.phase);
                // ColdClock.handedAt: time already spent as a visible actor
                // cannot buy another fight when the player leaves.
                reset_bot_resolve_window(bot, now_ms);
            }
            // Let a reserved hunter finish a paid cast or the mob already
            // engaged. hunt::plan keeps that last fight solo and opens no new one.
            // A trip has its own moving recovery and resets the window
            // on departure, arrival and every hot/cold transition.
            if !now_hot && bot.errand.is_none() && (bot.activity != "hunting"
                || competing.contains(&bot.id) || bot.observing_raid.is_some()
                || !config.bot_population.background_resolver_enabled
                || self.bot_visibility.is_tracked(bot.id))
            {
                reset_bot_resolve_window(bot, now_ms);
            }
            if !now_hot {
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
                            if (bot.target_x, bot.target_y) == old_loc {
                                bot.target_x = bot.loc_x;
                                bot.target_y = bot.loc_y;
                                bot.target_z = bot.loc_z;
                            }
                            bot.move_from = (bot.loc_x, bot.loc_y, bot.loc_z);
                            bot.move_started_ms = now_ms;
                            bot.move_ends_ms = now_ms;
                            reset_move_progress(bot, now_ms);
                        }
                        // A cold trip interpolates between towns. If a viewer
                        // arrives mid-crossing there may be no dry stand point.
                        if let Some(z) = gw.floor_z(bot.loc_x, bot.loc_y, bot.loc_z)
                            && self.land_steps.as_ref().is_some_and(|f| {
                                !f(bot.loc_x, bot.loc_y, z.into(), z.into())
                            })
                        {
                            submerged.push(slot);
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

        for slot in submerged {
            self.recover_field_walk(slot, now_ms, true);
        }
        // A rolling checkpoint may cut through a roster. Include its last
        // active state together, even across persistence slice boundaries.
        for i in ended_visits {
            let id = self.bots[i].id;
            if !self.is_trading(id) && !self.changing_kit(id) && self.bots[i].finish_visit(now_ms) {
                self.link_snapshot(id);
            }
        }
        for id in cooled { self.link_snapshot(id); }
        self.work.peak_us.interest = self.work.peak_us.interest.max(elapsed_us(interest_timer));
        let gear_timer = Instant::now();

        // Inventory commits invalidate only affected bots, including their hot views.
        // Avoid waiting behind background SQLite writes on ordinary ticks.
        self.finish_checkpoint(false);
        if let Ok(mut st) = store.try_lock() {
            // The worker sends its receipt before releasing this same mutex.
            self.finish_checkpoint(false);
            self.work.peak_us.receipts = self.work.peak_us.receipts.max(elapsed_us(gear_timer));
            // Settle worker results before another customer, warehouse or
            // clan can request an item from the old paperdoll.
            let committed = Instant::now();
            self.reload_committed_kits(world, &mut st);
            let committed_us = elapsed_us(committed);
            let planning = Instant::now();
            self.suppliers.refresh_dyes(&st, now_ms);
            self.work.peak_us.stock_dyes = self.work.peak_us.stock_dyes.max(elapsed_us(planning));
            let orders = Instant::now();
            self.process_orders(world, &mut st, config, now_ms);
            self.work.peak_us.clan_orders = self.work.peak_us.clan_orders.max(elapsed_us(orders));
            let deposits = Instant::now();
            if self.pending_deposit_due(now_ms) {
                if let Err(err) = self.deposit_step(world, &mut st, None, now_ms) {
                    self.record_deposit_error(&err, now_ms);
                }
            }
            self.work.peak_us.clan_deposits = self.work.peak_us.clan_deposits.max(elapsed_us(deposits));
            if config.clan_simulation.enabled {
                self.exchange_clan_gear(world, &mut st, now_ms);
            }
            self.work.peak_us.upgrades = self.work.peak_us.upgrades.max(elapsed_us(planning));
            let reload = Instant::now();
            self.reload_committed_kits(world, &mut st);
            self.refill_from_clan(world, &mut st, now_ms);
            self.work.peak_us.kits = self.work.peak_us.kits.max(committed_us + elapsed_us(reload));
            self.improve_kits(world, &mut st, &config.enchant, now_ms);
            if self.persist_tx.is_none() {
                self.reload_committed_kits(world, &mut st);
            }
        }

        let micros = elapsed_us(timer);
        self.work.activation_us += micros;
        self.work.peak_us.gear = self.work.peak_us.gear.max(elapsed_us(gear_timer));
        self.work.peak_us.activation = self.work.peak_us.activation.max(micros);
        timer = Instant::now();
        self.tick_contests(world, config, now_ms);
        self.advance_campaigns(world,config,store,now_ms);
        let micros = elapsed_us(timer);
        self.work.feud_us += micros;
        self.work.peak_us.feud = self.work.peak_us.feud.max(micros);
        timer = Instant::now();
        for slot in washing { self.route_karma(world, slot, now_ms); }
        self.review_suppliers(world, config, store, now_ms, false);
        let assembly = elapsed_us(timer);
        self.trade_field_buffs(world,now_ms);
        let micros = elapsed_us(timer);
        self.work.peak_us.field_buffs = self.work.peak_us.field_buffs.max(micros - assembly);
        self.work.commerce_us += micros;
        self.work.peak_us.commerce = self.work.peak_us.commerce.max(micros);
        self.resolve_hunts(world,config,now_ms,false);
        timer = Instant::now();
        // Migrate cold merchants whose level crossed into D-grade (Lv 20+) or
        // C-grade+ (Lv 40+) out of starter villages onto mainland markets.
        self.migrate_cold_merchants_to_market_towns(now_ms);

        // Drain completed async routes and dispatch due shared castle route requests
        // BEFORE the per-bot hot loop so siege routing is never starved by 256+ blocked hot bots.
        self.drain_geodata_results_with_sieges(sieges);
        let siege_due = now_ms >= self.next_siege_tick_ms
            || !newly_activated_sieges.is_empty()
            || sieges.iter().any(|c| c.active && now_ms >= c.ends_at);
        if siege_due {
            self.tick_sieges_with_castles(config, now_ms, sieges, cleared_siege_registrations, newly_activated_sieges);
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
            if !bot.buffs.can_move(now_ms.max(0) as u64) {
                if bot.move_ends_ms > bot.move_started_ms {
                    stop_bot_movement(bot, now_ms);
                }
                continue;
            }
            if bot.dead
                || is_seated_bot(bot)
                || matches!(bot.activity.as_str(), "party_companion" | delivery::AWAY | "olympiad" | "raid" | "pvp" | "ambition" | "alliance")
                || pve_active_ref.is_pve_active(bot.id)
                || self.services.booked(bot.id)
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
                    .and_then(|gw| gw.floor_z(bot.loc_x, bot.loc_y, bot.loc_z))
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
                        start_bot_leg(bot, now_ms);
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
                        start_bot_leg(bot, now_ms);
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
                                target: if bot.activity == "siege" {
                                    GeodataTarget::Siege { bot_id: bot.id, goal }
                                } else {
                                    GeodataTarget::Bot { bot_id: bot.id, goal }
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

        // The residence and experience restoration are resolved only after
        // the resurrection window closes, against the current owner.
        self.restart_due(world, now_ms, config.effective_max_level().max(1));

        let micros = elapsed_us(timer);
        self.work.movement_us += micros;
        self.work.peak_us.movement = self.work.peak_us.movement.max(micros);
        timer = Instant::now();
        self.review_parties(world, config, now_ms, false);
        if now_ms >= self.next_clan_review_ms {
            let clan_timer = Instant::now();
            self.review_clans(world, config, store, now_ms);
            self.crest_pack.ensure_bot_clan_crests(
                &self.clans, &mut self.clan_crest_cache, store, now_ms, false,
            );
            self.work.peak_us.clans = self.work.peak_us.clans.max(elapsed_us(clan_timer));
            self.next_clan_review_ms =
                now_ms + config.clan_simulation.resolve_interval_ms.max(1_000) as i64;
        } else if config.clan_simulation.enabled {
            let clan_timer = Instant::now();
            if self.finance.retry_intake && self.receipt.is_none() {
                self.recruit(&config.clan_simulation, store, now_ms);
            }
            self.run_finance_step(world, store, now_ms);
            self.work.peak_us.clans = self.work.peak_us.clans.max(elapsed_us(clan_timer));
        }
        let micros = elapsed_us(timer);
        self.work.social_us += micros;
        self.work.peak_us.social = self.work.peak_us.social.max(micros);
        timer = Instant::now();
        self.reconcile_training(world, store, now_ms, None);
        let micros = elapsed_us(timer);
        self.work.training_us += micros;
        self.work.peak_us.training = self.work.peak_us.training.max(micros);
        self.review_market(world,config,store,now_ms);
        self.review_checkpoint(world, store, now_ms, config.world_time_scale);
        self.revision = self.revision.wrapping_add(1);
    }

    // The simulation owns bag deltas until the transaction succeeds. A retry
    // uses the same coalesced balances even after a failed promotion.
    fn commit_snapshot(
        &mut self, store: &mut WorldStore, rows: &[BotLifeRow],
        grants: &[(i64, Arc<[crate::persistence::NewSkillSpec]>)],
    ) -> std::io::Result<()> {
        let bags: Vec<_> = rows.iter().filter_map(|row| {
            let bot = &self.bots[*self.by_id.get(&row.character_id)?];
            (!bot.bag.is_empty()).then(||bot.bag.changes(bot.id))
        }).collect();
        // Individual snapshots for trades or promotions must not consume
        // another action's evidence or an outstanding receipt's prefix.
        let full = self.receipt.is_none()
            && (self.atomic_rows.is_empty() || rows.len() == self.bots.len()
                || (rows.len() >= self.atomic_rows.len() && {
                    let ids: HashSet<_> = rows.iter().map(|r| r.character_id).collect();
                    self.atomic_rows.keys().all(|id| ids.contains(id))
                }));
        let reports = if full { self.clan_reports.as_slice() } else { &[] };
        let market = if full { self.market_changes() } else { Default::default() };
        let received = store.commit_bot_reports(rows, grants, &bags, reports, &market)?;
        let inventory_changed = !bags.is_empty();
        self.accept_market_save(market.revision);
        if full { self.clan_reports.clear(); }
        if !inventory_changed { return Ok(()); }
        for (id, item) in received {
            self.town_visits.received(id, &item);
            self.bots[self.by_id[&id]].apply_receipt(item);
        }
        for row in rows {
            let bot = &mut self.bots[self.by_id[&row.character_id]];
            if !bot.bag.is_empty() { bot.finish_bag(); }
        }
        Ok(())
    }

    // Select slots before encoding. Periodic rows and linked characters
    // share the same immutable Rayon batch, in the order selected.
    fn snapshot_slots(&self, bots: &[BotState], range: std::ops::Range<usize>) -> Vec<usize> {
        if self.pending_training.is_empty() {
            return range.collect();
        }
        range.filter(|&i| !self.pending_training.contains(&bots[i].id)).collect()
    }

    fn snapshot_rows(&self, bots: &[BotState], now_ms: i64) -> Vec<BotLifeRow> {
        let slots = self.snapshot_slots(bots, 0..bots.len());
        Self::encode_rows(bots, &slots, now_ms)
    }

    fn encode_rows(bots: &[BotState], slots: &[usize], now_ms: i64) -> Vec<BotLifeRow> {
        let capture = |&i: &usize| bot_life_row(&bots[i], now_ms);
        if slots.len() >= checkpoint::PARALLEL_ROWS {
            return slots.par_iter().with_min_len(checkpoint::ROW_GRAIN).map(capture).collect();
        }
        slots.iter().map(capture).collect()
    }

    pub(in crate::game_server) fn save_on_close(
        &mut self,
        world: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        now_ms: i64,
    ) {
        if !self.initialized { return; }
        self.reconcile_training(world, store, now_ms, None);
        self.flush_persist_barrier();
        self.finish_checkpoint(true);
        self.settle_help();
        let rows = self.snapshot_rows(&self.bots, now_ms);
        let grants:Vec<_>=self.dirty_training.iter().map(|(&id,plan)|(id,Arc::clone(plan))).collect();
        if let Ok(mut st) = store.lock() {
            if let Err(err) = self.commit_snapshot(&mut st, &rows, &grants) {
                self.trace.record(0, "failure", || json!({"site":"shutdown.snapshot"}));
                eprintln!("[living-world] failed to save bots on shutdown: {err}");
            } else {
                self.dirty_training.clear();
                self.atomic_rows.clear();
            }
        }
        self.trace.finish();
    }

    fn review_clans(
        &mut self,
        world: &LoadedWorldData,
        config: &SimulationConfig,
        store: &Arc<Mutex<WorldStore>>,
        now_ms: i64,
    ) {
        let clan_cfg = &config.clan_simulation;
        if !clan_cfg.enabled {
            return;
        }
        self.recruit(clan_cfg, store, now_ms);
        self.review_finances(world, store, now_ms);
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
            let no_missing_regions = result.missing_regions.is_empty();
            for missing_key in result.missing_regions {
                self.available_geo_regions.remove(&missing_key);
                self.tick_geo_failed.insert(missing_key);
            }
            match result.target {
                GeodataTarget::Pursuit{bot,bout,from} => {
                    self.accept_pursuit(bot,bout,from,result.snap_epoch,result.route);
                }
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
                            if bot.clan_id != clan_id || bot.activity != "siege" || bot.dead || is_seated_bot(bot)
                                || (bot.target_x, bot.target_y) != (hx, hy) {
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
                            || (bot.target_x, bot.target_y) != (hx, hy)
                            || bot.dead
                            || is_seated_bot(bot)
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
                            start_bot_leg(bot, now_ms);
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
                GeodataTarget::Siege { bot_id, goal } | GeodataTarget::Bot { bot_id, goal } => {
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
                || bot.fetching()
                || bot.activity == "olympiad"
                        || (bot.phase != "hot" && bot.activity != "siege")
                    {
                        continue;
                    }
                    if bot_final_goal(bot) != goal || result.snap_epoch != bot.geo_snap_epoch {
                        continue;
                    }
                    let Some(mut pts) = result.route else {
                        // A failed gate, partial segment or unavailable region
                        // is not evidence that a hunting room cannot be reached.
                        let loaded = |x, y| self.tick_geo_loaded.contains(&(
                            l2_geodata_core::region_x_of(x), l2_geodata_core::region_y_of(y)));
                        if no_missing_regions && result.segment_to.is_none()
                            && loaded(bot.loc_x,bot.loc_y) && loaded(goal.0,goal.1)
                            && bot.unreachable_field(goal, now_ms) {
                            bot.signal(&mut self.trace, situations::Event::Unreachable, now_ms);
                            self.work.ground_unreachable += 1;
                            self.geo_failed_until.remove(&bot_id);
                            self.bot_visibility.invalidate_view(bot_id);
                            self.link_snapshot(bot_id);
                            continue;
                        }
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
                            handle_non_progressing_segmented_bot(
                                bot,
                                bot_id,
                                cur,
                                goal,
                                now_ms,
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
                                start_bot_leg(bot, now_ms);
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
                            handle_non_progressing_segmented_bot(
                                bot,
                                bot_id,
                                cur,
                                goal,
                                now_ms,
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
                                start_bot_leg(bot, now_ms);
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
                        start_bot_leg(bot, now_ms);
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
                    && b.activity == "siege"
                    && (b.target_x, b.target_y) == (hx, hy)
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
        self.tick_sieges_with_castles(config, now_ms, &mut sieges, &mut cleared, &newly_activated);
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

    fn tick_sieges_with_castles(
        &mut self,
        config: &SimulationConfig,
        now_ms: i64,
        sieges: &mut [CastleState],
        _cleared_siege_registrations: &mut Vec<u32>,
        _newly_activated_sieges: &[u32],
    ) {
        if !config.sieges.enabled {
            return;
        }
        // Castles advance in game_server::siege. A march never awards
        // ownership: both human and bot leaders must engrave the artifact.
        for index in 0..sieges.len() {
            let c = &sieges[index];
            if !c.active || now_ms >= c.ends_at || !config.sieges.bot_sieges {
                continue;
            }
            let id = c.id;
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
        }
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
        let mut hunting_count = 0usize;
        let mut legacy_merchants: Vec<usize> = Vec::new();
        let mut eligible_c_plus: Vec<usize> = Vec::new();
        let mut eligible_d: Vec<usize> = Vec::new();
        for (idx, bot) in self.bots.iter().enumerate() {
            if bot.activity == "merchant" && (bot.extra_stats.contains_key("nativeCityStore")
                || bot.extra_stats.contains_key("stationTrader")) {
                continue;
            }
            hunting_count += usize::from(!bot.dead && bot.activity == "hunting");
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
                || !bot.bag.is_empty()
                || has_open_craft_shop(bot)
                || bot.activity == "crafting"
                || bot.activity == "siege"
                || bot.activity == "party_companion"
                || bot.fetching()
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
        // The opening loop would stop at its first hunter. Keep the special
        // cases for legacy merchants and a missing funded Giran buy shop.
        if legacy_merchants.is_empty()
            && (self.bots.len() < 16 || hunting_count <= 4
                || (giran_buy > 0 && active_total >= target_shops
                    && active_giran >= 2 && active_dion_gludio >= 2))
        {
            return;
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
            // Preserve the priority order and admit each slot once. Scanning
            // the growing output vector here used to be quadratic in hunters.
            let mut selected = vec![false; self.bots.len()];
            for &(idx, _, _) in &candidates {
                selected[idx] = true;
            }
            let mut enqueue = |idx: usize| {
                if !std::mem::replace(&mut selected[idx], true) {
                    candidates.push((idx, false, false));
                }
            };
            if active_giran < giran_target {
                c_plus_allowed.iter().copied().for_each(&mut enqueue);
            }
            if active_dion_gludio < 2 {
                eligible_d.iter().copied().take(2).for_each(&mut enqueue);
            }
            c_plus_allowed.into_iter().chain(eligible_d).for_each(enqueue);
        }

        let mut opened = 0usize;
        let mut attempts = 0usize;
        self.finish_checkpoint(false);
        if self.receipt.is_some() { return; }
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
            let candidate = &self.bots[idx];
            if self.atomic_rows.contains_key(&candidate.id) || candidate.hunt.is_some() || candidate.errand.is_some() {
                continue;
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

            let bot_adena = self.bots[idx].adena.max(0);
            let salt = hash64(bot_id.unsigned_abs() ^ now_ms.unsigned_abs() ^ 0xA4F1_5409);
            let plan = if force_giran_buy {
                // Only a funded buy order may exceed the regular shop budget.
                // A fallback sale would leave the same vacancy on every review.
                self.suppliers.giran_bid(world, &self.bots[idx], salt)
            } else {
                let want_buy = active_sell > 0
                    && ((active_buy < 2 && active_total >= 2)
                        || active_buy.saturating_mul(10)
                            < active_total.saturating_add(1).saturating_mul(3));
                self.suppliers.stall_plan(world, &self.bots[idx], &target_town, want_buy, salt)
            };
            let Some(plan) = plan else {
                if !is_valid_existing_stall {
                    self.shop_places.release(&afk_key);
                }
                self.bots[idx].afk_shop_backoff_until_ms = now_ms.saturating_add(60_000);
                continue;
            };
            let store_type = plan.kind();
            attempts += 1;
            let spec = NewAfkTradeShopSpec {
                owner_id: bot_id,
                store_type,
                title: plan.title,
                town: target_town.clone(),
                loc_x: loc.loc_x,
                loc_y: loc.loc_y,
                loc_z: loc.loc_z,
                head: 0,
                package_sale: false,
                escrow_adena: plan.escrow,
                owner_adena_snapshot: Some(bot_adena),
                lines: plan.lines,
            };
            let sources = (store_type == 1).then_some(plan.sources.as_slice());
            let opened_res = match store.try_lock() {
                Ok(mut st) => match st.open_bot_store_with_stock(&spec, sources, now_ms) {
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
                Err(std::sync::TryLockError::WouldBlock) => {
                    if !is_valid_existing_stall { self.shop_places.release(&afk_key); }
                    break;
                }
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
            economy::reserved(&mut self.bots[idx], &row.lines);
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
                city: None,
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
        // Existing worlds with only independent workshops still use their
        // original crafters. A seeded service wave already owns these jobs.
        if self.bots.iter().any(|b| b.extra_stats.contains_key("craftStationId"))
            || self.pending_spawns.iter().any(|sp| self.suppliers.service(sp.seq, config.effective_max_level()).is_some()) {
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
                || bot.activity == "siege"
                || bot.activity == "party_companion"
                || bot.fetching()
                || bot.activity == "olympiad"
                || bot.observing_raid.is_some()
                || l2_world_data::restart::closes_towns(bot.karma)
                || bot.errand.is_some()
                || bot.hunt.as_ref().is_some_and(|m| m.engaged())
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
            if bot.errand.as_ref().is_some_and(|e|e.plaza()) {
                giran_visitors+=1;
            } else if bot.activity == "shopping" && bot.town == "Giran" {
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
            let bot = &mut self.bots[idx];
            // Restore the field only on the return trip. A saved town
            // visitor may have a non-hunting anchor that must stay intact.
            if let Some(spot) = self.hunt_index.saved(&self.spots, &bot.spot_id) {
                sync_bot_spot_location(bot, spot, false);
            } else {
                let salt = bot.id.unsigned_abs() ^ now_ms.unsigned_abs();
                apply_spot(bot, &self.spots, &self.hunt_index, salt, false);
            }
            economy::march(bot, (bot.spot_x, bot.spot_y, bot.spot_z), now_ms);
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
                    && !b.dead && b.party_id.is_none() && b.errand.is_none()
                    && !b.hunt.as_ref().is_some_and(|h|h.engaged())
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
            let bot = &mut self.bots[idx];
            if economy::visit_plaza(bot,(x,y,z),now_ms) {self.work.shopping_trips+=1;}
        }
    }

    /// A supplier has a permanent job. Closing its last sell line returns
    /// the plaza slot to the same owner until stock is ready again.
    pub(super) fn return_dealer_to_seat(&mut self, idx: usize, now_ms: i64) -> bool {
        let b = &mut self.bots[idx];
        if !b.extra_stats.get("stationTrader").is_some_and(Value::is_object) {
            return false;
        }
        b.activity = "merchant".into();
        b.activity_started_ms = now_ms;
        b.merchant_title = None;
        b.afk_shop = None;
        b.market_stock = Some(0);
        self.shop_places.release(&format!("afk:{}", b.id));
        self.shop_places.occupy(&format!("bot:{}", b.id), &b.town, b.loc_x.into(), b.loc_y.into());
        self.market.retain(|l| l.owner_id != b.id);
        true
    }

    fn tick_market(
        &mut self,
        world: &LoadedWorldData,
        config: &SimulationConfig,
        store: &Arc<Mutex<WorldStore>>,
        now_ms: i64,
    ) {
        use crate::game_server::perf::elapsed_us;
        use std::time::Instant;
        let supply = Instant::now();
        self.ensure_bot_afk_trade_shops(world, config, store, now_ms);
        self.ensure_bot_craft_shops(world, config, now_ms);
        if config.bot_population.enabled && !config.bot_population.static_shots_disabled {
            self.publish_dealers(world, store, now_ms);
        }
        let review = Instant::now();
        self.review_lines(world, store, now_ms);
        self.work.peak_us.shop_reviews = self.work.peak_us.shop_reviews.max(elapsed_us(review));
        self.refresh_workshops(world, config, now_ms);
        self.ensure_plaza_visitors(config, now_ms);

        self.work.peak_us.shop_supply = self.work.peak_us.shop_supply.max(elapsed_us(supply));
        let index = Instant::now();
        // Rebuild AFK listings from merchant bots deterministically.
        self.market.clear();
        self.chatter.market_owners.clear();
        for bot in &self.bots {
            // Buyers and additional lines are not in the observer sales list.
            if bot.afk_shop.is_some(){self.chatter.market_owners.push(bot.id);}
            if let Some(listing) = market_listing_for_bot(world, bot) {
                self.market.push(listing);
            }
        }
        self.market.sort_unstable_by_key(|l| (l.store_type, l.self_id, l.price, l.id));
        self.rebuild_counters(world,store,now_ms);
        self.hunt_prices.refresh(&self.suppliers, &self.market_counters);
        self.work.peak_us.shop_index = self.work.peak_us.shop_index.max(elapsed_us(index));
        let bids = Instant::now();
        self.rebuild_bids(world, config);
        self.work.peak_us.shop_bids = self.work.peak_us.shop_bids.max(elapsed_us(bids));
    }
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

#[cfg(test)]
fn simulate_cold_bot(
    bot: &BotState,
    world: &LoadedWorldData,
    now_ms: i64,
    exp_mult: f64,
    sp_mult: f64,
    adena_mult: f64,
    max_level: u32,
) -> BotDelta {
    simulate_hunt(bot, world, now_ms, &RateProfile {
        exp: exp_mult, sp: sp_mult, adena: adena_mult, ..Default::default()
    }, max_level)
}

fn simulate_hunt(
    bot: &BotState, world: &LoadedWorldData, now_ms: i64, rates: &RateProfile, max_level: u32,
) -> BotDelta {
    let mut drops = Vec::new();
    let dt = now_ms.saturating_sub(bot.last_resolved_ms).clamp(0, MAX_DT_MS);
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
        let dps = target_dps(bot, world, bot.mob_id);
        let kill_ms = (bot.mob_max_hp / dps * 1000.0).max(1_200.0);
        let total = progress + dt as f64 / kill_ms;
        let whole = total.floor().clamp(0.0, 100_000.0) as u64;
        progress = total - whole as f64;
        let spoiler = bot.spoiler(world);
        for _ in 0..whole {
            // MobExperience.rewards already applies the C4 level-gap factor
            // once; Deep Blue scales drop/spoil chance, not EXP.
            let (gain_exp, gain_sp) = mob_experience_rewards(
                bot.mob_exp,
                bot.mob_sp,
                f64::from(level),
                bot.mob_level,
            );
            let gain_exp = gain_exp * rates.exp.max(0.0);
            let gain_sp = gain_sp * rates.sp.max(0.0);
            let requested_exp = gain_exp.max(0.0).round() as u64;
            let (resolved_level, resolved_exp) =
                resolve_bot_exp_award(world, level, exp, requested_exp, max_level);
            if bot.mob_exp > 0.0 {
                let loot = super::loot::roll(world, bot.mob_id, bot.mob_level, level, rates, spoiler, 0, &mut rng);
                adena = adena.saturating_add(loot.adena);
                drops.extend(loot.items);
                drops.extend(loot.spoil);
            }
            level = resolved_level;
            exp = resolved_exp;
            sp = sp.saturating_add(gain_sp.round() as i64);
            kills += 1;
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
    let (hp_regen, mp_regen) = bot.profile.as_ref()
        .map_or((2.0, 1.0), |p| (p.hp_regen, p.mp_regen));
    let hp = if level != bot.level || class_changed {
        max_hp
    } else {
        (bot.hp + (dt as f64 / 1000.0) * hp_regen).min(max_hp)
    };
    let mp = if level != bot.level || class_changed {
        max_mp
    } else {
        (bot.mp + (dt as f64 / 1000.0) * mp_regen).min(max_mp)
    };
    let next_resolve_ms = now_ms + RESOLVE_MS;
    BotDelta {
        fight: hunt::ResultState { kills, ..Default::default() },
        drops,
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
pub(super) mod tests {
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
    fn crowded_name_pool_keeps_twenty_thousand_distinct_c4_names() {
        let base = BotNameBase {
            class_id: 0.0,
            race_is_dwarf: false,
            role_lower: "dps",
            service_crafter: false,
        };
        let player = name_for(1.0, Some(&base)).to_ascii_lowercase();
        let mut names = HashSet::from([player]);
        let mut probes = 0;
        for seq in 0..20_000 {
            let name = available_bot_name(seq, &base, |candidate| {
                probes += 1;
                names.contains(&candidate.to_ascii_lowercase())
            }).expect("large mono-class population");
            assert!(name.is_ascii() && (4..=16).contains(&name.len()));
            assert!(names.insert(name.to_ascii_lowercase()));
        }
        assert!(probes < 200_000, "excessive name probes: {probes}");
        assert!(available_bot_name(0, &base, |_| true).is_none());
    }

    #[test]
    fn field_walk_looks_beyond_the_talking_island_bridge_bank() {
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut geo = NativeGeodata::new(data.join("Geodata"));
        if !geo.has_region_for(-79020, 249560) {
            return;
        }
        let world = LoadedWorldData::load_from_dir(&data).unwrap();
        geo.replace_ground_step_filter(Some(land_step_filter(&world.water_zones)));
        for (from, goal) in [
            ((-79020, 249560, -3568), (-74250, 256558, -3120)),
            ((-79034, 249586, -3568), (-74019, 256725, -3120)),
        ] {
            let candidate = next_geodata_segment_target(from, goal);
            let dry = field_waypoint(&mut geo, from, candidate, goal).unwrap();
            assert!(dry.1 > 251000, "must aim past the bank: {candidate:?} -> {dry:?}");
            let path = geo.find_path(from, dry).expect("bridge crossing");
            assert!(path.iter().all(|&(_, _, z)| z >= -3568), "{path:?}");
        }
    }

    #[test]
    fn land_steps_keep_the_bridge_floor_and_reject_deep_drops_and_water() {
        use l2_world_data::zones::{WaterZone, WaterZoneShape};
        let pass = land_step_filter(&[WaterZone {
            id: 1, shape: WaterZoneShape::NPoly,
            min_x: -100, max_x: 100, min_y: 0, max_y: 200,
            min_z: -500, max_z: -250,
        }]);
        assert!(pass(-8, 8, -200., -200.), "dry deck over water");
        assert!(!pass(8, 8, -240., -256.), "gentle slope into water");
        assert!(!pass(200, 8, -200., -440.), "one-way fall onto land");
        assert!(pass(100, 8, -240., -256.), "outside the NPoly edge");
    }

    #[test]
    fn starter_classes_walk_from_their_own_spawn_and_resume_after_restart() {
        let dir = crate::game_server::tests::TempDirGuard::new("starter-walk");
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = Arc::new(LoadedWorldData::load_from_dir(&data).unwrap());
        let mut db = WorldStore::open(&dir.path.join("world.sqlite")).unwrap().0;
        db.set_world_data(std::sync::Arc::clone(&world));
        let store = Arc::new(Mutex::new(db));
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = true;
        cfg.bot_population.starter_bots_per_race = 0; // Queue one of each class below.
        let mut living = LivingWorld::default();
        let now = 100_000;
        living.initialize(&world, &cfg, &store, now);
        let classes = [0, 10, 18, 25, 31, 38, 44, 49, 53];
        // Avoid reserved trader seats and exercise every class in one wave.
        for (i, class) in classes.into_iter().enumerate() {
            let seq = i as u64 * 3 + 1;
            living.pending_spawns.push_back(PendingSpawn {
                seq,
                region: region_and_race_for_base_class(class).0,
                local_index: seq,
                level_hint: None,
                class_id_override: Some(class),
            });
        }
        living.seed_slice(&world, &store, now, 78, classes.len(), 10_000);
        assert_eq!(living.bots.len(), classes.len());
        let mut routes = std::collections::HashMap::new();
        for (bot, class) in living.bots.iter().zip(classes) {
            let start = (bot.loc_x, bot.loc_y, bot.loc_z);
            let goal = (bot.spot_x, bot.spot_y, bot.spot_z);
            assert_eq!((bot.class_id, bot.level, bot.exp), (class, 1, 0));
            assert!(world.class_spawns[&class].iter().any(|p| (p.loc_x, p.loc_y, p.loc_z) == start));
            let town = region_town_for_race(bot.race);
            assert_eq!(bot.current_region, town);
            assert_eq!(regional_town(goal.0.into(), goal.1.into(), goal.2.into()).town.name, town);
            assert_ne!(start, goal);
            assert_eq!(bot.activity, "traveling");
            assert!(bot.errand.as_ref().unwrap().final_field_walk(goal));
            routes.insert(bot.id, (start, goal));
        }
        drop(living);
        let mut restored = LivingWorld::default();
        restored.initialize(&world, &cfg, &store, now);
        assert_eq!(restored.bots.len(), classes.len());
        let mut last = now;
        for b in &restored.bots {
            let (start, goal) = routes[&b.id];
            assert_eq!((b.loc_x, b.loc_y, b.loc_z), start);
            let trip = b.errand.as_ref().unwrap();
            assert!(trip.final_field_walk(goal));
            last = last.max(trip.due);
        }
        restored.service_hunters(&world, last);
        for b in &mut restored.bots {
            assert_eq!((b.loc_x, b.loc_y, b.loc_z), routes[&b.id].1);
            assert_eq!(b.activity, "hunting");
            assert!(b.errand.is_none());
            b.level = 2;
        }
        let leveled: Vec<_> = (0..classes.len()).map(|i| (i, false)).collect();
        restored.relocate_hunters(&leveled, last + 1);
        for b in &restored.bots {
            assert_eq!((b.loc_x, b.loc_y, b.loc_z), routes[&b.id].1);
            assert!(b.errand.is_none());
        }
        {
            let mut wave = LivingWorld::default();
            wave.initialize(&world, &cfg, &store, now);
            wave.service_hunters(&world, last);
            // Reproduce two level-one hunters losing their first room to a
            // competitor. A new field must still satisfy the risk exclusions.
            let mut evicted = Vec::new();
            for (i, b) in wave.bots.iter().enumerate() {
                if matches!(b.class_id, 18 | 38) {
                    evicted.push((i, b.spot_id.clone()));
                }
            }
            assert_eq!(evicted.len(), 2);
            for (i, old) in evicted {
                wave.bots[i].level = 1;
                wave.contest_lost(i);
                wave.relocate_hunters(&[(i, true)], last + 2);
                let b = &wave.bots[i];
                assert_ne!(b.spot_id, old);
                let dest = wave.hunt_index.saved(&wave.spots, &b.spot_id).unwrap();
                assert_eq!(spot_town(dest), region_town_for_race(b.race));
                assert!(b.risk.permits(&wave.hunt_index, &wave.spots, b.level, dest));

                // Old worlds can contain a timed-out walk at the foot of
                // the Talking Island bridge. Recover without an instant warp.
                let at = (-78344, 250568, -3600);
                let field = wave.hunt_index.saved(&wave.spots, "native_spot_545_953").unwrap();
                let b = &mut wave.bots[i];
                b.phase = "hot".into();
                b.activity = "hunting".into();
                b.errand = None;
                (b.loc_x, b.loc_y, b.loc_z) = at;
                sync_bot_spot_location(b, field, false);
                let t = last + 10;
                if b.class_id == 18 {
                    // A live failure must also recover after path backoff.
                    economy::travel_to_field(b, field, t);
                    let goal = (field.x, field.y, field.z);
                    wave.geo_failed_until.insert(b.id, (goal, t + 15_000));
                    assert!(!wave.recover_field_walk(i, t + 100, false));
                    assert!(wave.recover_field_walk(i, t + 15_000, false));
                } else {
                    assert!(wave.recover_field_walk(i, t, true));
                }
                let b = &wave.bots[i];
                assert_eq!(b.activity, "traveling");
                assert_eq!((b.loc_x, b.loc_y, b.loc_z), at);
                assert_ne!(b.spot_id, "native_spot_545_953");
                assert!(!wave.recover_field_walk(i, t + 16_000, true));
            }
        }
        // The first field is now out of range. Prefer another local field
        // rather than sending e.g. an orc to Talking Island on level-up.
        for b in &mut restored.bots {
            b.level = 7;
        }
        restored.relocate_hunters(&leveled, last + 2);
        for b in &restored.bots {
            assert_ne!((b.spot_x, b.spot_y, b.spot_z), routes[&b.id].1);
            assert_eq!(b.current_region, region_town_for_race(b.race));
            assert!((b.mob_level - 7.).abs() <= l2_bot_party_core::party_rules::DEFAULT_LEVEL_RANGE);
        }
    }

    #[test]
    fn population_waves_start_at_one_and_honor_the_launcher_target() {
        let (dir, store, world) = temp_dir("population-level-one");
        let mut config = SimulationConfig::default();
        config.bot_population.enabled = true;
        config.bot_population.starter_bots_per_race = 1;
        config.bot_population.max_playing_population = 3000;
        config.bot_population.generated_cold_batch_size = 100;
        let mut living = LivingWorld::default();
        living.initialize(&world, &config, &store, 1000);
        assert_eq!(living.pending_spawns.len(), 5);
        assert_eq!(config.bot_population.seed_limit(), 3000);
        living.schedule_wave(&config, 2000);
        living.seed_slice(&world, &store, 2000, 78, 10, 10_000);
        assert_eq!(living.bots.len(), 5);
        assert!(living.bots.iter().all(|b| b.level == 1 && b.exp == 0));
        for bot in &mut living.bots {
            bot.activity = "hunting".into();
            bot.level = 4;
        }
        living.bots[0].activity = "merchant".into();
        living.bots[0].level = 70;
        living.bots[1].activity = "crafting".into();
        living.bots[1].level = 70;
        living.bots[2].level = 6; // 14 / 3 is below five.
        living.schedule_wave(&config, 86_400_000);
        assert!(living.pending_spawns.is_empty());
        living.bots[2].level = 7;
        living.schedule_wave(&config, 86_400_000);
        assert_eq!(living.pending_spawns.len(), 5);
        living.seed_slice(&world, &store, 86_400_000, 78, 10, 10_000);
        assert_eq!(living.bots.len(), 10);
        assert!(living.bots[5..].iter().all(|b| b.level == 1 && b.exp == 0));
        living.schedule_wave(&config, 172_800_000);
        assert!(living.pending_spawns.is_empty());
        drop(living);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn population_resumes_partial_wave_then_gates_on_preset_and_clips_last_wave() {
        let (dir, store, world) = temp_dir("population-resume");
        let mut config = profession_config();
        config.general.progression_preset = "x50".into();
        config.general.exp_rate = 0.7;
        config.bot_population.max_playing_population = 8;
        let mut living = LivingWorld::default();
        living.initialize(&world, &config, &store, 1000);
        assert_eq!(living.pending_spawns.len(), 2);
        living.seed_slice(&world, &store, 1000, 78, 10, 10_000);
        assert_eq!(living.bots.len(), 2);
        drop(living);

        let mut living = LivingWorld::default();
        living.initialize(&world, &config, &store, 2000);
        for expected in [2, 1] {
            living.schedule_wave(&config, 2000);
            assert_eq!(living.pending_spawns.len(), expected);
            living.seed_slice(&world, &store, 2000, 78, 10, 10_000);
        }
        assert_eq!(living.bots.len(), 5);
        assert!(living.bots.iter().all(|b| b.extra_stats["populationWave"] == 1));
        for bot in &mut living.bots {
            bot.level = 9;
        }
        living.schedule_wave(&config, 100_000_000);
        assert!(living.pending_spawns.is_empty());
        for bot in &mut living.bots {
            bot.level = 10;
        }
        for expected in [2, 1, 0] {
            living.schedule_wave(&config, 100_000_000);
            assert_eq!(living.pending_spawns.len(), expected);
            living.seed_slice(&world, &store, 100_000_000, 78, 10, 10_000);
        }
        assert_eq!(living.bots.len(), 8);
        drop(living);
        let mut living = LivingWorld::default();
        living.initialize(&world, &config, &store, 100_000_001);
        assert_eq!(living.bots.iter().filter(|b| b.extra_stats["populationWave"] == 2).count(), 3);
        living.schedule_wave(&config, 200_000_000);
        assert!(living.pending_spawns.is_empty());
        drop(living);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn explicit_population_limits_also_apply_to_starters() {
        for (target, limit, expected) in [(0, 10, 0), (10, 0, 0), (3, 10, 3), (10, 2, 2)] {
            let (dir, store, world) = temp_dir("population-small-limit");
            let mut config = SimulationConfig::default();
            config.bot_population.enabled = true;
            config.bot_population.max_playing_population = target;
            config.bot_population.max_bots = limit;
            let mut living = LivingWorld::default();
            living.initialize(&world, &config, &store, 1000);
            assert_eq!(living.pending_spawns.len(), expected);
            living.schedule_wave(&config, 2000);
            assert_eq!(living.pending_spawns.len(), expected);
            drop(living);
            drop(store);
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn population_legacy_gate_uses_newest_accounts_even_when_loaded_out_of_order() {
        let (dir, store, world) = temp_dir("legacy_population");
        for seq in [101, 100, 99, 98, 97] {
            seed_bot_life(&store, seq, 0, 1, 0, -80_000);
        }
        seed_bot_life(&store, 9, 0, 70, 0, -80_010);
        let config = profession_config();
        let mut living = LivingWorld::default();
        living.initialize(&world, &config, &store, 1000);
        living.schedule_wave(&config, 100_000_000);
        assert!(living.pending_spawns.is_empty());
        for bot in &mut living.bots {
            if bot.account != "bot_pop_9" {
                bot.level = 5;
            }
        }
        living.schedule_wave(&config, 100_000_000);
        assert_eq!(living.pending_spawns.front().unwrap().seq, 102);
        drop(living);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn population_restore_skips_holes_in_account_numbers() {
        let (dir, store, world) = temp_dir("sparse_accounts");
        seed_bot_life(&store, 0, 0, 10, 0, -80_000);
        seed_bot_life(&store, 92, 0, 10, 0, -80_010);
        let mut living = LivingWorld::default();
        let config = profession_config();
        living.initialize(&world, &config, &store, 1_000);
        assert_eq!(living.bot_seq, 93);
        living.schedule_wave(&config, 2_000);
        assert_eq!(living.pending_spawns.front().unwrap().seq, 93);
        drop(living);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn seeded_loadouts_match_starter_and_profession_grades() {
        use crate::game_server::tests::TempDirGuard;
        let dir = TempDirGuard::new("seeded_loadouts");
        let path = dir.path.join("world.sqlite");
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = Arc::new(LoadedWorldData::load_from_dir(&data).unwrap());
        let spots = build_spots(&world);
        let (mut db, _) = WorldStore::open(&path).unwrap();
        db.set_world_data(Arc::clone(&world));
        let store = Arc::new(Mutex::new(db));
        // Fail the last insert and verify that no partial character survives.
        let audit = rusqlite::Connection::open(&path).unwrap();
        audit
            .execute_batch(
                "CREATE TRIGGER reject_life BEFORE INSERT ON bot_life_state
             BEGIN SELECT RAISE(ABORT, 'reject life row'); END;",
            )
            .unwrap();
        assert!(make_bot(&world, &spots, &store, 0, "human", 0, Some(40), 1000, 78).is_none());
        for table in ["accounts", "characters", "items", "skills", "bot_life_state"] {
            let count: i64 = audit
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(count, 0, "{table}");
        }
        audit.execute_batch("DROP TRIGGER reject_life").unwrap();
        drop(audit);
        let mut cases = Vec::new();
        for &(base, _) in FIRST_PROFESSION_OPTIONS {
            let region = region_and_race_for_base_class(base).0;
            for level in [1, 20, 40, 76] {
                let seq = cases.len() as u64;
                let bot = make_bot_with_class(
                    &world,
                    &spots,
                    &store,
                    seq,
                    region,
                    seq,
                    Some(level),
                    1000,
                    78,
                    Some(base),
                    None,
                    None,
                )
                .unwrap();
                assert_eq!(bot.class_id == base, level == 1);
                cases.push((base, bot));
            }
        }
        drop(store);
        let (mut db, _) = WorldStore::open(&path).unwrap();
        db.set_world_data(Arc::clone(&world));
        assert_eq!(db.load_bot_life_states().len(), cases.len());
        for (base, bot) in cases {
            let ch = db.character_by_id(bot.id).unwrap();
            assert_eq!(ch.class_id, bot.class_id as i32);
            let expected = if bot.level < 20 {
                crate::game_server::starter::gear(&world, base)
            } else {
                let specs = super::super::bot_visibility::bot_grade_gear_specs(&world, bot.class_id, bot.level);
                crate::game_server::starter::gear_from_specs(&world, &specs)
            };
            assert_eq!(ch.items.len(), expected.len() + 1);
            for spec in expected {
                let item = ch.items.iter().find(|it| it.self_id == spec.self_id).unwrap();
                assert_eq!(item.amount, spec.amount);
                assert_eq!(item.equipped, spec.equipped);
            }
            let charges = ch
                .items
                .iter()
                .find(|it| matches!(it.self_id, 5789 | 5790))
                .unwrap();
            assert!(!charges.equipped);
            assert_eq!(charges.amount, if charges.self_id == 5789 { 600 } else { 300 });
            if base == 10 && bot.level == 1 {
                assert_eq!(charges.self_id, 5790);
            }
            if base == 0 {
                assert_eq!(charges.self_id, 5789);
            }
            let learned = db.skills_for_character(bot.id);
            let skills = world.base_skills_for_class(base);
            assert!(!skills.is_empty());
            if bot.level == 1 {
                assert_eq!(learned.len(), skills.len());
            } else {
                assert!(learned.len() > skills.len());
                // Shared craft ranks from successive profession trees.
                let craft = match bot.level {
                    20 => 2,
                    40 => 4,
                    76 => 9,
                    _ => unreachable!(),
                };
                assert!(learned.iter().any(|&(id, rank, _)| id == 1320 && rank == craft));
            }
            for skill in skills {
                assert!(learned.iter().any(|&(id, rank, passive)|
                    id == skill.self_id as i32 && rank >= skill.level && passive == skill.passive));
            }
        }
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
            ..BotPopulationConfig::default()
        };
        config.clan_simulation = ClanSimulationConfig {
            enabled: true,
            founder_min_level: 20,
            founder_quorum: 2,
            max_bot_clans: 3,
            resolve_interval_ms: 1_000,
            ..ClanSimulationConfig::default()
        };
        config.sieges = SiegesConfig {
            enabled: true,
            ..SiegesConfig::default()
        };
        config.clan_wars = ClanWarsConfig::default();

        let mut living = LivingWorld::default();
        let now = 1_000_000i64;
        living.initialize(&world, &config, &store, now);
        assert!(living.initialized);
        // Starter creation is sliced after 5 ms, even between two races.
        // On a slow host allow one successful birth per tick.
        assert_eq!(living.pending_spawns.len(), 2);
        for frame in 1..=5 {
            living.tick(&world, &config, &store, now + frame * 100, &[]);
            if living.bots.len() == 5 { break; }
        }
        assert!(living.pending_spawns.is_empty());
        assert_eq!(living.bots.len(), 5, "entire starter wave");

        // A player beside the first bot promotes it to a hot actor.
        let (px, py) = {
            let bot = &living.bots[0];
            (f64::from(bot.loc_x), f64::from(bot.loc_y))
        };
        living.tick(&world, &config, &store, now + 7_000, &[(1, px, py)]);
        assert!(living.bots.iter().any(|b| b.phase == "hot"));

        assert!(living.clans.is_empty(), "no first profession or shared hunts yet");
        living.finish_checkpoint(true);
        // Two experienced hunters meet the same founder requirements as
        // production. The ordinary starter wave still has neither credential.
        let start = living.bots.len();
        for n in 100..102 {
            let mut b = make_bot_with_class(&world, &living.spots, &store, n,
                "human", n, Some(25), now + 8_000, 78, Some(1), None, None).unwrap();
            b.activity = "hunting".into();
            b.persona.as_mut().unwrap().traits.sociability = 1.;
            b.persona.as_mut().unwrap().traits.assertiveness = 1.;
            living.add_bot(b);
        }
        living.note_party_run(&[start, start + 1], now + 9_000);
        // Waves add bots and the periodic flush writes bot_life_state rows in
        // the background worker.
        living.tick(&world, &config, &store, now + 30_000, &[]);
        assert!(living.bots.len() >= 5, "generated wave spawned bots");
        // The world's clan roster advances only on a committed receipt.
        living.finish_checkpoint(true);
        assert!(!living.clans.is_empty(), "clan review founded a bot clan");
        let rows = store.lock().unwrap().load_bot_life_states();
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
    fn field_interest_reaches_the_last_seat_waits_for_combat_and_never_mirrors_a_player() {
        let mut l = LivingWorld::default();
        let mut cfg = crate::config::BotPopulationConfig::default();
        cfg.activation_radius = 2_000.;
        cfg.cooldown_radius = 2_001.; // Minimum 1400-unit hysteresis still applies.
        cfg.cooldown_grace_ms = 1_200;
        for id in 1..=9 {
            let mut b = cold_progress_bot(30, 30., 10., 1.);
            b.id = id;
            b.loc_x = if id == 9 { 0 } else { 12000 };
            b.loc_y = 0;
            l.add_bot(b);
        }
        l.form_parties(9);
        let actors = l.actor_interest(|b| b.id == 9, |id| id == 4);
        for (i,a) in actors.iter().enumerate() {
            assert_eq!(a.live(), i != 3);
        }
        l.refresh_interest(&cfg, 100_000, &[(27, -2_001., 0.)]);
        assert!(!l.interest.running);
        l.refresh_interest(&cfg, 101_000, &[(27, -2_000., 0.)]);
        for i in 0..9 {
            assert!(l.interest.live(i));
            l.bots[i].phase = "hot".into();
        }
        l.refresh_interest(&cfg, 105_000, &[(27, -3_400., 0.)]);
        l.refresh_interest(&cfg, 106_199, &[]);
        assert!((0..9).all(|i| l.interest.live(i)));
        // Outstanding work belongs to a follower outside both player rings.
        l.bot_visibility.pve.entry(2).or_default().target_npc_id = Some(42);
        l.refresh_interest(&cfg, 106_200, &[]);
        assert!((0..9).all(|i| l.interest.finishing(i)));
        l.refresh_interest(&cfg, 107_000, &[(27,0.,0.)]);
        assert!((0..9).all(|i| l.interest.live(i) && !l.interest.finishing(i)));
        l.bots[2].activity = "party_companion".into();
        l.refresh_interest(&cfg, 108_200, &[]);
        assert!(!l.interest.live(2));
        assert!(l.interest.finishing(8));
        l.bot_visibility.pve.clear();
        l.refresh_interest(&cfg, 108_300, &[]);
        assert!(!l.interest.running);
        assert!(!l.interest.live(1));
        assert!(l.actor_interest(|_| false, |_| false).iter().all(|a| !a.live()));
    }

    #[test]
    fn hot_time_and_absences_never_become_cold_rewards() {
        let (dir, store, world) = temp_dir("handoff");
        let mut config = profession_config();
        config.bot_population.cooldown_grace_ms = 0;
        let mut living = LivingWorld {
            initialized: true, next_market_ms: i64::MAX,
            next_persist_ms: i64::MAX, next_party_ms: i64::MAX,
            ..LivingWorld::default()
        };
        let mut bot = cold_progress_bot(30, 30.0, 10.0, 1.0);
        bot.kill_progress = 0.99;
        living.add_bot(bot);
        living.tick(&world, &config, &store, 1_000, &[(9, 0.0, 0.0)]);
        living.tick(&world, &config, &store, 90_000, &[]);
        assert_eq!(living.bots[0].kills, 0);
        assert_eq!(living.bots[0].kill_progress, 0.0);
        assert_eq!(living.bots[0].last_resolved_ms, 90_000);
        config.bot_population.background_resolver_enabled = false;
        living.tick(&world, &config, &store, 150_000, &[]);
        assert_eq!(living.work.cold_resolves, 0);
        config.bot_population.background_resolver_enabled = true;
        for activity in ["siege", "traveling", "resting", "raid", "grouped", "unknown"] {
            living.bots[0].activity = activity.into();
            living.tick(&world, &config, &store, living.last_tick_ms + 60_000, &[]);
        }
        assert_eq!(living.work.cold_resolves, 0);
        living.bots[0].activity = "hunting".into();
        living.tick(&world, &config, &store, living.last_tick_ms + RESOLVE_MS, &[]);
        assert_eq!(living.work.cold_resolves, 1);
        assert_eq!(living.bots[0].kills, 4);
        drop(living);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn restart_returns_a_friends_party_in_order_without_replaying_the_wait() {
        let (dir, store, _) = temp_dir("restore_friends");
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = Arc::new(LoadedWorldData::load_from_dir(&data).unwrap());
        store.lock().unwrap().set_world_data(Arc::clone(&world));
        let config = profession_config();
        let mut l = LivingWorld::default();
        let ids = [0, 1, 2].map(|i| seed_bot_life(&store, i, 0, 5, 0, -80_000));
        let order = [ids[2], ids[0], ids[1]];
        l.initialize(&world, &config, &store, 10_000);
        let lead = &l.bots[l.by_id[&order[0]]];
        let spot = l.hunt_index.saved(&l.spots, &lead.spot_id).unwrap();
        let group = "native_party_500".to_owned();
        l.parties.clear();
        for &id in &order {
            let b = &mut l.bots[l.by_id[&id]];
            b.activity = "hunting".into();
            b.party_id = Some(group.clone());
            b.next_resolve_ms = 14_100;
            b.activity_started_ms = 6_000;
            sync_bot_spot_location(b, spot, true);
        }
        l.parties.push(SimParty { id: group, members: order.to_vec() });
        l.index_parties();
        const_party::reserve(&mut l, 123, ids[1], &order, 11_000);
        assert!(l.parties.is_empty());
        let b = &mut l.bots[l.by_id[&ids[1]]];
        b.phase = "hot".into();
        b.activity = "party_companion".into();
        b.adena = 72_345;
        b.kills = 9;
        l.save_on_close(&world, &store, 45_000);
        drop(l);
        let mut back = LivingWorld::default();
        back.initialize(&world, &config, &store, 95_000);
        for id in ids {
            assert_eq!(back.hunting_party(id).unwrap(), order);
            let b = &back.bots[back.by_id[&id]];
            assert_eq!((b.activity.as_str(), b.phase.as_str()), ("hunting", "cold"));
            assert!(!b.extra_stats.contains_key("nativeConstParty"));
            assert_eq!((b.last_resolved_ms, b.next_resolve_ms), (95_000, 98_100));
            assert_eq!(b.activity_started_ms, 90_000);
        }
        let b = &back.bots[back.by_id[&ids[1]]];
        assert_eq!((b.kills, b.adena), (9, 72_345));
        assert!(back.party_seq >= 500);
        drop(back);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn restart_releases_a_partial_friend_roster_and_reserves_its_id() {
        let mut l = LivingWorld::default();
        for id in 1..=3 {
            let mut b = cold_progress_bot(30, 30., 1., 1.);
            b.id = id;
            b.party_id = Some("native_party_21".into());
            l.add_bot(b);
        }
        l.restore_hunting_parties();
        const_party::reserve(&mut l, 123, 1, &[1, 2, 3], 10_000);
        l.bots[2].extra_stats.remove("nativeConstParty");
        let mut loans = const_party::Recovery::default();
        for b in &mut l.bots {
            loans.recover(b, 11_000);
        }
        loans.finish(&mut l);
        l.restore_hunting_parties();
        assert!(l.parties.is_empty());
        assert_eq!(l.party_seq, 21);
        assert!(l.bots.iter().all(|b| b.party_id.is_none() && b.activity == "hunting"));
    }

    #[test]
    fn restore_preserves_hunt_totals_spot_and_death_without_catchup() {
        let (dir, store, _) = temp_dir("restore_clock");
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = Arc::new(LoadedWorldData::load_from_dir(&data).unwrap());
        store.lock().unwrap().set_world_data(Arc::clone(&world));
        let config = profession_config();
        let mut living = LivingWorld::default();
        let id = seed_bot_life(&store, 0, 0, 5, 0, -80_000);
        let dead = seed_bot_life(&store, 1, 0, 5, 0, -80_000);
        living.initialize(&world, &config, &store, 10_000);
        let bot = &mut living.bots[living.by_id[&id]];
        bot.kills = 23;
        bot.deaths = 2;
        bot.market_stock = Some(0);
        bot.kill_progress = 0.375;
        let spot = bot.spot_id.clone();
        assert!(!spot.is_empty());
        let field = living.hunt_index.saved(&living.spots, &spot).unwrap();
        assert_eq!(spot_town(field), "Talking Island");
        let other = &mut living.bots[living.by_id[&dead]];
        other.dead = true;
        other.hp = 0.0;
        other.respawn_at_ms = 25_000;
        living.save_on_close(&world, &store, 12_000);
        drop(living);
        let mut restored = LivingWorld::default();
        restored.initialize(&world, &config, &store, 20_000);
        let bot = &restored.bots[restored.by_id[&id]];
        assert_eq!((bot.kills, bot.deaths, bot.market_stock), (23, 2, Some(0)));
        assert_eq!(bot.spot_id, spot);
        assert_eq!(bot.kill_progress, 0.375);
        assert_eq!(bot.last_resolved_ms, 20_000);
        assert!(restored.bots[restored.by_id[&dead]].dead);
        restored.tick(&world, &config, &store, 25_000, &[]);
        let other = &restored.bots[restored.by_id[&dead]];
        assert!(!other.dead);
        assert_eq!(other.kills, 0);
        assert_eq!(other.last_resolved_ms, 25_000);
        drop(restored);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn indexed_spot_choices_preserve_order_and_require_matching_keys() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = LoadedWorldData::load_from_dir(&dir).unwrap();
        let spots = build_spots(&world);
        let index = HuntingSpots::build(&spots, 78);
        assert!(spots.len() > 100);
        for level in 1..=78 {
            for salt in [0, 57, 10_000, u64::MAX] {
                let picked = index.pick(&spots, level, salt).unwrap();
                assert_eq!(picked.key, pick_spot(&spots, level, salt).unwrap().key);
                assert_eq!(index.saved(&spots, &picked.key).unwrap().key, picked.key);
            }
        }
        assert!(index.saved(&spots, "native_spot_invalid_0").is_none());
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
        config.clan_wars = ClanWarsConfig { enabled: false, ..Default::default() };
        config
    }

    #[test]
    fn rolling_checkpoint_covers_each_bot_once_per_pass() {
        assert_eq!(persist_step_ms(1.0), 1_000);
        assert_eq!(persist_step_ms(100.0), 10_000);
        for len in [0, 1, 15, 17, 1_700, 5_000, 10_000] {
            let mut cursor = 0;
            let mut covered = Vec::new();
            for _ in 0..PERSIST_SLICES {
                let range = persist_slice(len, &mut cursor);
                assert!(range.len() <= len.div_ceil(PERSIST_SLICES));
                covered.extend(range);
                if cursor == 0 { break; }
            }
            assert_eq!(covered, (0..len).collect::<Vec<_>>());
            assert_eq!(cursor, 0);
        }
    }

    #[test]
    fn hunt_loot_and_progress_are_atomic_retryable_and_survive_restart() {
        let (dir, store, _) = temp_dir("loot");
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut world = LoadedWorldData::load_from_dir(&data).unwrap();
        let guaranteed = |id, n| l2_world_data::DropGroup {
            overall: 100., stream_overall: 100., epic: false, has_adena: id == 57,
            items: vec![l2_world_data::DropItemEntry { item_id: id, min: n, max: n, chance: 100. }],
        };
        // Adena, two batches of thread, one spare weapon. No cash fallback
        // when an explicit (even empty) reward table exists.
        world.add_test_reward(910001, vec![guaranteed(57, 37), guaranteed(1864, 3),
            guaranteed(1864, 2), guaranteed(1, 1)], vec![guaranteed(1865, 2)]);
        world.add_test_reward(910002, vec![], vec![]);
        let world = Arc::new(world);
        store.lock().unwrap().set_world_data(Arc::clone(&world));
        let config = profession_config();
        let id = seed_bot_life(&store, 0, 0, 5, 0, -80_000);
        let mut living = LivingWorld::default();
        living.initialize(&world, &config, &store, 1000);
        let bot = &mut living.bots[living.by_id[&id]];
        let mut rng = l2_cold_world_core::rng::SliceRng::new(&[], 0.8);
        let rates = RateProfile::default();
        let empty = super::super::loot::roll(&world, 910002, 5., 5, &rates, None, 0, &mut rng);
        assert_eq!(empty.adena, 0);
        let spoiler = l2_cold_world_core::rewards::ColdSpoilerInput {
            attacker_level: 5., magic_level: 5.,
        };
        let loot = super::super::loot::roll(&world, 910001, 5., 5, &rates, Some(spoiler), 0, &mut rng);
        assert_eq!(loot.adena, 37);
        assert_eq!(bot.collect(&world, loot.items), 3);
        assert_eq!(bot.collect(&world, loot.spoil), 1);
        assert_eq!((bot.spare(1864), bot.spare(1865), bot.spare(1)), (5, 2, 1));
        let before = bot.adena;
        bot.adena += loot.adena;
        bot.kills += 1;
        // Force an invalid debit after the inserts to check rollback.
        bot.bag.edits.push(crate::persistence::AddItemSpec {
            self_id: 999999, amount: -1, stackable: true, enchant: 0, slot: 0, name: String::new(),
        });
        let rows = [bot_life_row(bot, 2000)];
        {
            let mut st = store.lock().unwrap();
            assert!(living.commit_snapshot(&mut st, &rows, &[]).is_err());
            assert_eq!(st.load_bot_life_states()[0].adena, before);
            assert!(st.load_items(id).unwrap().is_empty());
        }
        let bot = &mut living.bots[living.by_id[&id]];
        bot.bag.edits.pop();
        let profile = bot.profile.as_mut().unwrap();
        profile.max_load = 1.;
        let again = super::super::loot::roll(&world, 910001, 5., 5, &rates, None, 0, &mut rng);
        assert_eq!(bot.collect(&world, again.items), 0);
        living.save_on_close(&world, &store, 3000);
        living.save_on_close(&world, &store, 4000);
        assert!(living.bots[0].bag.is_empty());
        assert!(living.bots[0].profile.as_ref().unwrap().kit.items.iter().all(|it| it.id > 0));
        drop(living);
        let mut restored = LivingWorld::default();
        restored.initialize(&world, &config, &store, 5000);
        let bot = &restored.bots[restored.by_id[&id]];
        assert_eq!((bot.adena, bot.kills), (before + 37, 1));
        assert_eq!((bot.spare(1864), bot.spare(1865), bot.spare(1)), (5, 2, 1));
        assert_eq!(store.lock().unwrap().load_items(id).unwrap().len(), 3);
        drop(restored);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn checkpoint_fences_kit_changes_and_keeps_new_expenses_during_a_write() {
        let (dir, store, _) = temp_dir("checkpoint-shot");
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = Arc::new(LoadedWorldData::load_from_dir(&data).unwrap());
        store.lock().unwrap().set_world_data(Arc::clone(&world));
        let config = profession_config();
        let created = make_bot_with_class(&world, &[], &store, 0, "human", 0, Some(5),
            1000, 78, Some(0), None, None).unwrap();
        let mut living = LivingWorld::default();
        living.initialize(&world, &config, &store, 1000);
        let slot = living.by_id[&created.id];
        let initial = living.bots[slot].spare(5789);
        let cost = living.bots[slot].profile.as_ref().unwrap().ammo.soul as i64;
        assert!(initial >= 3 * cost && cost > 0);
        assert!(living.bots[slot].charge_attack(false).soulshot);
        {
            // Hold SQLite until a later swing is already pending.
            let _guard = store.lock().unwrap();
            assert!(living.schedule_checkpoint(&store, 2000));
            assert!(!living.schedule_checkpoint(&store, 2500));
            assert_eq!(living.work.checkpoint_writer_busy, 1);
            assert_eq!(living.work.checkpoint_deferrals, 1);
            assert!(living.bots[slot].charge_attack(false).soulshot);
        }
        living.finish_checkpoint(true);
        let saved = || store.lock().unwrap().load_items(created.id).unwrap()
            .into_iter().find(|i| i.self_id == 5789).unwrap().amount;
        let used = || {
            let rows = store.lock().unwrap().load_bot_life_states();
            serde_json::from_str::<Value>(&rows[0].stats_json).unwrap()["nativeBeginnerSoulUsed"].as_i64().unwrap()
        };
        assert_eq!(saved(), initial-cost);
        assert_eq!(used(), cost);
        assert_eq!(living.bots[slot].spare(5789), initial-cost*2);
        assert!(living.schedule_checkpoint(&store, 3000));
        assert!(living.bots[slot].charge_attack(false).soulshot);
        living.pending_training.insert(created.id);
        living.save_on_close(&world, &store, 4000);
        assert_eq!(saved(), initial-cost*3);
        assert_eq!(used(), cost*3);
        assert_eq!(living.bots[slot].spare(5789), initial-cost*3);
        assert!(living.bots[slot].bag.is_empty());
        assert_eq!((living.work.checkpoint_batches, living.work.checkpoint_failures), (2,0));
        drop(living);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn newer_promotion_survives_receipt_and_a_busy_database() {
        let (dir,store,_) = temp_dir("training-in-flight");
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = Arc::new(LoadedWorldData::load_from_dir(&data).unwrap());
        store.lock().unwrap().set_world_data(Arc::clone(&world));
        let config=profession_config();
        let b=make_bot_with_class(&world,&[],&store,0,"human",0,Some(5),1000,78,Some(0),None,None).unwrap();
        let mut living=LivingWorld::default();
        living.initialize(&world,&config,&store,1000);
        let slot=living.by_id[&b.id];
        {
            let _held=store.lock().unwrap();
            for level in [10, 15] {
                living.bots[slot].level=level;
                living.pending_training.insert(b.id);
                living.reconcile_training(&world,&store,2000+level as i64,None);
                assert!(living.dirty_training.contains_key(&b.id));
                assert_eq!(living.schedule_checkpoint(&store,2000+level as i64),level==10);
            }
        }
        living.finish_checkpoint(true);
        assert!(living.dirty_training.contains_key(&b.id));
        assert_eq!(store.lock().unwrap().load_bot_life_states()[0].level,10);
        assert!(living.schedule_checkpoint(&store,3000));
        living.finish_checkpoint(true);
        assert!(living.dirty_training.is_empty());
        let db=store.lock().unwrap();
        assert_eq!(db.load_bot_life_states()[0].level,15);
        let learned=db.skills_for_character(b.id);
        for grant in super::super::training::eligible(&world,0,15) {
            assert!(learned.contains(&(grant.self_id as i32,grant.level,grant.passive)));
        }
        drop(db);
        drop(living);
        drop(store);
        let _=std::fs::remove_dir_all(dir);
    }

    #[test]
    fn final_snapshot_follows_in_flight_writes_and_covers_the_entire_world() {
        let (dir, store, _) = temp_dir("final-bot-save");
        let world = Arc::new(LoadedWorldData::minimal_builtin());
        store.lock().unwrap().set_world_data(Arc::clone(&world));
        let config = profession_config();
        let mut living = LivingWorld::default();
        for seq in 1..=3 {
            seed_bot_life(&store, seq, 0, 1, 0, -80_000);
        }
        living.initialize(&world, &config, &store, 1_000);
        let stale = living.snapshot_rows(&living.bots[..1], 2_000);
        living.persist_tx.as_ref().unwrap().send(PersistCmd::Upsert(stale)).unwrap();
        for bot in &mut living.bots { bot.adena = 1_234; }
        living.save_on_close(&world, &store, 3_000);
        let rows = store.lock().unwrap().load_bot_life_states();
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|r| r.updated_at == 3_000 && r.adena == 1_234));
        drop(living);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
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
            pvp: 0,
            character_id: id,
            account_name: account,
            character_name: name,
            level,
            class_id,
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
    fn restore_repairs_trained_rank_after_level_loss_and_requires_evidence() {
        let (dir, store, _) = temp_dir("delevel-training");
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = Arc::new(LoadedWorldData::load_from_dir(&data).unwrap());
        store.lock().unwrap().set_world_data(Arc::clone(&world));
        let first = seed_bot_life(&store, 0, 34, 42, 18_357_495, -80_000);
        let other = seed_bot_life(&store, 1, 34, 42, 18_357_495, -80_010);
        {
            let mut db = store.lock().unwrap();
            let mut rows = db.load_bot_life_states();
            for row in &mut rows {
                row.stats_json = json!({
                    "trainedThroughLevel": 43, "deaths": 9,
                    "deathExperience": { "expLost": if row.character_id==first { 92_928 } else { 0 } }
                }).to_string();
            }
            db.upsert_bot_life_states(&rows).unwrap();
        }
        for now in [5_000_000, 5_100_000] {
            let mut l = LivingWorld::default();
            l.tick(&world, &profession_config(), &store, now, &[]);
            let db = store.lock().unwrap();
            for (id, rank) in [(first, 4), (other, 3)] {
                let b = &l.bots[l.by_id[&id]];
                assert_eq!((b.level, b.class_id), (42, 34));
                assert!(b.profile.as_ref().unwrap().kit.skills.contains(&(115, rank, false)));
                assert!(db.skills_for_character(id).contains(&(115, rank, false)));
            }
        }
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn profession_promotion_reconciles_restores_and_persists_across_restart() {
        let (dir, store, _) = temp_dir("profession");
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = Arc::new(LoadedWorldData::load_from_dir(&data).unwrap());
        store.lock().unwrap().set_world_data(Arc::clone(&world));
        let db_path = dir.join("world.sqlite");
        let mut config = profession_config();
        // Keep this six-character roster fixed while testing class changes.
        config.bot_population.max_playing_population = 6;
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
        {
            let db = store.lock().unwrap();
            let mage = db.skills_for_character(id_76);
            assert!(mage.contains(&(1177, 5, false)), "base Wind Strike");
            assert!(mage.iter().any(|&(id, rank, _)| id == 328 && rank == 1));
            assert!(!mage.iter().any(|&(id, _, _)| id == 1339), "requires Lv77");
            assert_eq!(db.character_by_id(id_76).unwrap().sp, 0);
            assert!(db.skills_for_character(id_artisan).contains(&(34, 1, false)));
            let fighter = db.skills_for_character(id_tick);
            assert!(fighter.contains(&(3, 9, false)));
            assert!(!fighter.iter().any(|&(id, _, _)| id == 70));
        }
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
            assert_eq!(bot.level, level);
            let ch = store.lock().unwrap().character_by_id(id).unwrap();
            let (_, _, max_hp, max_mp, _) =
                crate::game_server::packets::build_user_info_and_view_with_effects(
                    &ch, &world, 0, true, 0, false, &Default::default(), 0, false,
                );
            if id == id_76 {
                let (_, base_mp, _) = world.vitals_for(expected_class, level as u32);
                assert!(max_mp > base_mp, "promoted mage should have passive bonus MP");
            }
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
            // This test starts the encounter after arrival at the assigned field.
            (bot.loc_x, bot.loc_y, bot.loc_z) = (bot.spot_x, bot.spot_y, bot.spot_z);
            bot.activity = "hunting".into();
            bot.errand = None;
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

        // Promotion must already be queued before the next periodic flush.
        living.finish_checkpoint(true);
        {
            let db = store.lock().unwrap();
            let skills = db.skills_for_character(id_tick);
            assert!(skills.iter().any(|&(id, rank, _)| id == 70 && rank >= 2));
            assert!(skills.contains(&(3, 9, false)));
            let ch = db.character_by_id(id_tick).unwrap();
            assert_eq!(ch.class_id, expected_tick_class as i32);
            assert_eq!(ch.sp, levelled.sp);
        }
        // A subsequent periodic flush must retain the promotion.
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
        // Simulate a legacy save with a missing skill and a custom higher rank.
        let audit = rusqlite::Connection::open(&db_path).unwrap();
        audit.execute("DELETE FROM skills WHERE characterId = ? AND selfId = 328", [id_76]).unwrap();
        audit.execute("UPDATE skills SET level = 99 WHERE characterId = ? AND selfId = 1177", [id_76]).unwrap();
        drop(audit);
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
        let repaired = store2.lock().unwrap().skills_for_character(id_76);
        assert!(repaired.iter().any(|&(id, rank, _)| id == 328 && rank == 1));
        assert!(repaired.contains(&(1177, 99, false)));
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

    #[test]
    fn restored_parties_reserve_ids_and_release_corrupted_groups() {
        let mut living = LivingWorld::default();
        for id in 1..=13 {
            let mut bot = cold_progress_bot(30, 30.0, 1.0, 1.0);
            bot.id = id;
            let seq = match id { 1 | 2 => 1, 3 => 42, _ => 7 };
            bot.party_id = Some(format!("native_party_{seq}"));
            living.add_bot(bot);
        }
        living.restore_hunting_parties();
        assert_eq!(living.parties.len(), 1);
        assert_eq!(living.parties[0].members, [1, 2]);
        assert!(living.bots[2..].iter().all(|b| b.party_id.is_none()));
        living.form_parties(6);
        assert_eq!(living.parties[1].id, "native_party_43");
        assert_eq!(living.parties[2].id, "native_party_44");
        for party in &living.parties {
            for id in &party.members {
                assert_eq!(living.bots[living.by_id[id]].party_id.as_ref(), Some(&party.id));
            }
        }
    }

    #[test]
    fn nine_hunters_keep_their_leader_and_loot_order_after_reloading_by_id() {
        let mut living = LivingWorld::default();
        for id in (1..=9).rev() {
            let mut bot = cold_progress_bot(30, 30., 1., 1.);
            bot.id = id;
            bot.role = match id { 6 => "tank", 5 => "healer", _ => "dps" }.into();
            living.add_bot(bot);
        }
        living.form_parties(9);
        let order = living.hunting_party(3).unwrap().to_vec();
        assert_eq!(order.len(), 9);
        assert_eq!(order[0], 9);
        let mut reopened = LivingWorld::default();
        for bot in living.bots.into_iter().rev() {
            reopened.add_bot(bot);
        }
        reopened.restore_hunting_parties();
        reopened.form_parties(5);
        assert_eq!(reopened.hunting_party(1).unwrap(), order.as_slice());
        assert_eq!(reopened.parties.len(), 1);
    }

    #[test]
    fn hunting_rosters_cover_support_and_respect_level_clan_and_spot() {
        let mut living = LivingWorld::default();
        for (i, role) in ["dps", "dps", "dps", "dps", "healer", "buffer", "tank",
                          "tank", "tank", "tank", "tank", "tank"].iter().enumerate() {
            let mut b = cold_progress_bot(30, 30.0, 1.0, 1.0);
            b.id = i as i64 + 1;
            b.role = role.to_string();
            b.clan_id = 8;
            match b.id {
                7 => b.level = 34,
                8 => b.level = 35,
                9 => b.clan_id = 9,
                10 => b.dead = true,
                11 => b.spot_id = "other".into(),
                12 => b.phase = "hot".into(),
                _ => {}
            }
            living.add_bot(b);
        }
        living.form_parties(6);
        assert_eq!(living.parties.len(), 1);
        assert_eq!(living.parties[0].members, [1, 7, 5, 6, 2, 3]);
        living.form_parties(6);
        assert_eq!(living.parties.len(), 1);
    }

    #[test]
    fn parties_move_together_and_keep_indexes_after_a_stall_opens() {
        let mut living = LivingWorld::default();
        for id in 1..=10 {
            let mut b = cold_progress_bot(30, 30., 100., 20.);
            b.current_region = "Giran".into();
            b.id = id;
            living.add_bot(b);
        }
        living.spots.push(BotSpot {
            habitat: Habitat::default(),
            key: "native_spot_0".into(), x: 120000, y: 120000, z: -3000, npc_id: 200,
            npc_name: "new".into(), npc_level: 35., npc_exp: 500., npc_sp: 50.,
            npc_max_hp: 500., spacing: 120.,
        });
        living.hunt_index = HuntingSpots::build(&living.spots, 78);
        living.form_parties(6);
        assert_eq!(living.hunting_party(1).unwrap(), [1,2,3,4,5,6]);
        living.bots[0].level += 1;
        living.relocate_hunters(&[(0,false)],5000);
        assert_eq!(living.bots[0].mob_id, 100);
        for b in &mut living.bots[..6] { b.level = 35; }
        living.bots[5].phase = "hot".into();
        living.relocate_hunters(&[(0,false)],6000);
        assert!(living.bots[..6].iter().all(|b| b.mob_id == 100));
        living.bots[5].phase = "cold".into();
        living.relocate_hunters(&[(0,false),(3,false)],7000);
        assert!(living.bots[..6].iter().all(|b| b.mob_id == 200 && b.loc_x == 120000));
        assert_eq!(living.bots[6].mob_id, 100);
        for slot in 0..5 {
            living.bots[slot].activity = "merchant".into();
            living.detach_bot_from_party(slot);
        }
        assert!(living.hunting_party(6).is_none());
        assert_eq!(living.hunting_party(8).unwrap(), [7,8,9,10]);
        living.bots[6].spot_id = "stray".into();
        living.bots[7].activity = "party_companion".into();
        living.form_parties(6);
        assert_eq!(living.hunting_party(10).unwrap(), [9,10]);
        assert!(living.bots[6].party_id.is_none() && living.bots[7].party_id.is_none());
    }

    #[test]
    fn rooms_are_shared_across_species_protecting_parties_and_active_fights() {
        for boot in [true, false] {
            let mut l = LivingWorld::default();
            // Two species on one floor. A neighbouring empty floor can hold a party.
            for (i, field) in [1, 1, 2].into_iter().enumerate() {
                l.spots.push(BotSpot {
                    key: format!("native_spot_{}_{i}", 100+i),
                    habitat: Habitat { pulls: None, field, band:Default::default(), ground:Default::default(), density: 12, species: 12, room: 9, production: 1200. },
                    x: 120000 + (i as i32 * 1200), y: 120000, z: -3000, npc_id: 100+i as u32,
                    npc_level: 30., npc_exp: 500., npc_max_hp: 500., npc_sp: 50.,
                    npc_name: "test".into(), spacing: 120.,
                });
            }
            l.hunt_index = HuntingSpots::build(&l.spots, 78);
            for i in 0..12 {
                let mut b = cold_progress_bot(30, 30., 500., 50.);
                b.id = i as i64 + 1;
                sync_bot_spot_location(&mut b, &l.spots[usize::from(i>=6)], true);
                if i >= 7 && i <= 9 { b.party_id = Some("native_party_1".into()); }
                if i == 10 { b.kill_progress = 0.125; }
                if i == 11 { b.phase = "hot".into(); }
                l.add_bot(b);
            }
            l.restore_hunting_parties();
            l.balance_fields(6000,boot);
            assert_eq!(l.work.field_moves, 3);
            assert_eq!(l.bots[10].kill_progress,0.125);
            assert_eq!(l.bots[11].loc_x,121200);
            assert!(l.bots[7..10].iter().all(|b|b.spot_id == l.spots[2].key
                && b.loc_x == if boot {122400} else {121200}
                && b.errand.is_none() == boot && b.last_resolved_ms == 6000));
            if boot {
                let deadline = l.bots[7].next_resolve_ms;
                assert!((7001..=6000 + RESOLVE_MS).contains(&deadline));
                assert!(l.bots[7..10].iter().all(|m| m.next_resolve_ms == deadline));
            }
            l.balance_fields(30000,false);
            assert_eq!(l.work.crowded_fields,0);
            assert_eq!(l.work.field_moves,3);
        }
    }

    #[test]
    fn open_party_claims_do_not_block_later_clan_matches() {
        let mut living = LivingWorld::default();
        for id in 1..=9 {
            let mut b = cold_progress_bot(30, 30.0, 1.0, 1.0);
            b.id = id;
            b.clan_id = if id == 1 { 0 } else { 7 };
            if id == 8 { b.role = "healer".into(); }
            living.add_bot(b);
        }
        living.form_parties(6);
        assert_eq!(living.parties[0].members, [1, 8, 2, 3, 4, 5]);
        assert_eq!(living.parties[1].members, [6, 7, 9]);
    }

    #[test]
    fn checkpoint_does_not_persist_f32_rounding_above_exact_caps() {
        let mut bot = cold_progress_bot(11, 11., 10., 10.);
        bot.max_hp = 333.123;
        bot.max_mp = 111.744;
        bot.hp = f64::from(bot.max_hp as f32);
        bot.mp = f64::from(bot.max_mp as f32);
        assert!(bot.mp > bot.max_mp);
        let row = bot_life_row(&bot, 100);
        assert!(row.hp <= row.max_hp);
        assert_eq!(row.mp, row.max_mp);
    }

    pub(in crate::game_server::bots) fn cold_progress_bot(level: i32, mob_level: f64, mob_exp: f64, mob_sp: f64) -> BotState {
        BotState {
            profile: None,
            flag_until_ms: 0,
            relations: None,
            persona: None,
            history: Default::default(),
            ground: Default::default(),
            risk: Default::default(),
            buffs: Default::default(),
            bag: Default::default(),
            commissions: Vec::new(),
            warehouse: None,
            project_stock: None,
            errand: None,
            next_review_ms: 0,
            decisions: Default::default(),
            recruit_review: None,
            agreement: None,
            shot_budget: Default::default(),
            provisions: None,
            servitor: None,
            hunt: None,
            learning: None,
            spacing: 0.,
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
            pulls: None,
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
            order_wait_until_ms: 0,
            next_resolve_ms: 1_200,
            last_resolved_ms: 0,
            activity_started_ms: 0,
            clan_id: 0,
            karma: 0,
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
            ambition: None,
            courier: None,
            extra_stats: serde_json::Map::new(),
            afk_shop: None,
            afk_shop_backoff_until_ms: 0,
        }
    }

    #[test]
    fn cold_profile_matches_player_and_refreshes_on_equipment_changes() {
        use crate::game_server::{packets, tests::TempDirGuard};
        use crate::persistence::{AddItemSpec, EquipStateChange};
        let dir = TempDirGuard::new("cold_kit");
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = Arc::new(LoadedWorldData::load_from_dir(&data).unwrap());
        let (mut db, _) = WorldStore::open(&dir.path.join("world.sqlite")).unwrap();
        db.set_world_data(Arc::clone(&world));
        let store = Arc::new(Mutex::new(db));
        let id = seed_bot_life(&store, 0, 4, 35, 0, -80_000);
        let mut config = profession_config();
        config.bot_population.max_bots = 1;
        let mut living = LivingWorld::default();
        living.initialize(&world, &config, &store, 1000);
        living.bots[0].next_resolve_ms = 100_000;
        let equip = |self_id, slot| {
            let mut db = store.lock().unwrap();
            let item = db.add_item(id, AddItemSpec {
                self_id, name: format!("item{self_id}"), amount: 1, enchant: 0,
                slot: 0, stackable: false,
            }).unwrap()[0].id;
            db.set_item_equip_state(id, item, true, slot).unwrap();
            item
        };
        let sword = equip(2499, 7); // D-grade Elven Long Sword earns enchant bonuses.
        equip(354, 10);
        equip(381, 11);
        let check = |living: &LivingWorld| {
            let bot = &living.bots[0];
            let p = bot.profile.as_ref().unwrap();
            let mut ch = store.lock().unwrap().character_by_id(id).unwrap();
            ch.hp = bot.hp;
            ch.max_hp = bot.max_hp;
            let (_, view, hp, mp, cp) = packets::build_user_info_and_view_with_effects(
                &ch, &world, 0, true, 0, false, &Default::default(), 0, false,
            );
            assert_eq!((bot.max_hp, bot.max_mp, p.max_cp), (hp, mp, cp));
            assert_eq!(p.stats.p_atk, view.combat.p_atk,
                "tick {}, pending {}, profile {:?}, store {:?}, gear job {}",
                living.last_tick_ms, living.receipt.is_some(),
                p.kit.items.iter().filter(|i| i.equipped).map(|i| (i.self_id,i.slot,i.enchant)).collect::<Vec<_>>(),
                ch.items.iter().filter(|i| i.equipped).map(|i| (i.self_id,i.slot,i.enchant)).collect::<Vec<_>>(),
                living.changing_kit(id));
            assert_eq!(p.stats.p_def, view.combat.p_def);
            assert_eq!(p.stats.m_atk, view.combat.m_atk);
            assert_eq!(p.stats.m_def, view.combat.m_def);
            assert_eq!(p.accuracy, view.combat.accur);
            assert_eq!(p.evasion, view.combat.evasion);
            assert_eq!(p.hp_regen, view.hp_regen_per_s);
            assert_eq!(p.mp_regen, view.mp_regen_per_s);
            assert_eq!(p.atk_spd, view.combat.atk_spd);
            assert_eq!(p.cast_spd, view.combat.cast_spd);
            assert_eq!(p.stats.crit_rate, view.combat.crit_rate);
            let mut without = bot.clone();
            let mut kit = p.kit.clone();
            kit.skills.retain(|s| s.0 != 217);
            profile::refresh(&mut without, &world, kit, &[], false);
            let no_mastery = without.profile.unwrap().stats.p_atk;
            (p.stats.p_atk, no_mastery, p.stats.p_def, target_dps(bot, &world, bot.mob_id))
        };
        let unarmored = living.bots[0].profile.as_ref().unwrap().stats.p_def;
        living.tick(&world, &config, &store, 2000, &[]);
        let (atk, plain, def, dps) = check(&living);
        assert!(atk > plain, "sword mastery requires a qualifying weapon");
        assert!(def > unarmored);
        living.finish_checkpoint(true);
        store.lock().unwrap().set_item_enchant(id, sword, 8).unwrap();
        living.tick(&world, &config, &store, 3000, &[]);
        let (enchanted, _, _, enchanted_dps) = check(&living);
        assert!(enchanted > atk && enchanted_dps > dps);
        living.finish_checkpoint(true);
        let knife = equip(10, 7);
        store.lock().unwrap().apply_equip_changes(id, &[
            EquipStateChange { item_id: sword, equipped: false, slot: 0 },
            EquipStateChange { item_id: knife, equipped: true, slot: 7 },
        ]).unwrap();
        // Observe the manual equip at the same boundary used by the tick,
        // before the autonomous upgrade planner can restore the +8 sword.
        living.reload_committed_kits(&world, &mut store.lock().unwrap());
        let (atk, plain, _, _) = check(&living);
        assert_eq!(atk, plain, "sword mastery must not affect a knife");
        assert!(living.bots[0].profile.as_ref().unwrap().kit.items.iter()
            .any(|r| r.id == knife && r.equipped));

        // Hold the upgrade until the tick has finished. A fast worker can
        // otherwise commit AND refresh the profile in before_dispatch.
        let (tx, rx) = std::sync::mpsc::channel();
        let writer = living.persist_tx.replace(tx);
        living.tick(&world, &config, &store, 4000, &[]);
        living.persist_tx = writer;
        assert!(living.changing_kit(id));
        let PersistCmd::Save(batch) = rx.try_recv().expect("queued gear upgrade") else {
            panic!("expected a gear save");
        };
        batch.execute(&store);
        living.finish_checkpoint(true);
        // A committed upgrade stays fenced until the profile reload.
        assert!(living.changing_kit(id));
        living.tick(&world, &config, &store, 5000, &[]);
        assert!(!living.changing_kit(id));
        assert!(living.bots[0].profile.as_ref().unwrap().kit.items.iter()
            .any(|r| r.id == sword && r.equipped && r.enchant == 8));
        let (restored, plain, _, _) = check(&living);
        assert_eq!(restored, enchanted);
        assert!(restored > plain);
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

    #[test]
    fn bot_sale_titles_respect_the_ascii_limit() {
        let exact = "12345678901234567890123456789";
        assert_eq!(bot_sale_title(exact), exact);
        assert_eq!(bot_sale_title("Recipe: Long Sword of Delusion (100%)"), "WTS Recipes");
        for name in ["", "Old title...", "Elven \u{2014} Bow", "A very long item name for a single line"] {
            assert_eq!(bot_sale_title(name), "WTS Hunting Drops");
        }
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
        living.wave = None;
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
        living.wave = None;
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
        let mut below = bot;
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
        let mut legacy = bot;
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
    fn raid_promotion_retries_class_and_skills_together() {
        use crate::game_server::tests::TempDirGuard;
        let dir = TempDirGuard::new("raid_training");
        let path = dir.path.join("world.sqlite");
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world = Arc::new(LoadedWorldData::load_from_dir(&data).unwrap());
        let (mut db, _) = WorldStore::open(&path).unwrap();
        db.set_world_data(Arc::clone(&world));
        let store = Arc::new(Mutex::new(db));
        let config = profession_config();
        let exp = world.static_world.experience().exp_for_level(76).unwrap() as i64 - 1;
        let id = seed_bot_life(&store, 0, 6, 75, exp, -80_000);
        let mut living = LivingWorld::default();
        living.initialize(&world, &config, &store, 1000);
        assert_eq!(living.bots[0].class_id, 6);
        living.bots[0].next_resolve_ms = 100_000;
        living.next_party_ms = 100_000;
        raids::tests::final_hit(&mut living,&world,&store,&config,id);
        let audit = rusqlite::Connection::open(&path).unwrap();
        audit.execute_batch(
            "CREATE TRIGGER reject_rank BEFORE INSERT ON skills WHEN NEW.selfId = 329
             BEGIN SELECT RAISE(ABORT, 'reject third profession'); END;",
        ).unwrap();
        living.tick(&world, &config, &store, 2000, &[]);
        assert_eq!((living.bots[0].level, living.bots[0].class_id), (76, 91));
        living.finish_checkpoint(true);
        assert!(living.dirty_training.contains_key(&id));
        assert_eq!(living.work.checkpoint_failures, 1);
        {
            let db = store.lock().unwrap();
            assert_eq!(db.character_by_id(id).unwrap().class_id, 6);
            assert_eq!(db.load_bot_life_states()[0].level, 75);
            assert!(!db.skills_for_character(id).iter().any(|s| s.0 == 329));
        }
        audit.execute_batch("DROP TRIGGER reject_rank").unwrap();
        living.tick(&world, &config, &store, 3000, &[]);
        living.finish_checkpoint(true);
        assert!(living.pending_training.is_empty() && living.dirty_training.is_empty());
        let db = store.lock().unwrap();
        assert_eq!(db.character_by_id(id).unwrap().class_id, 91);
        assert_eq!(db.load_bot_life_states()[0].level, 76);
        let learned = db.skills_for_character(id);
        for (skill, rank) in [(3, 9), (70, 53), (18, 37), (329, 1)] {
            assert!(learned.iter().any(|s| s.0 == skill && s.1 == rank));
        }
        assert!(!learned.iter().any(|s| s.0 == 353));
    }

    #[test]
    fn raid_reward_at_cap_clamps_level_and_exp() {
        let (_dir, runtime) = crate::game_server::teleport::tests::setup_runtime();
        let (store, world) = (std::sync::Arc::clone(&runtime.store), runtime.world_data);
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
        raids::tests::final_hit(&mut living,&world,&store,&config,id);
        let after = &living.bots[0];
        assert_eq!(after.level, 40, "raid reward must not exceed contentCap");
        assert_eq!(
            after.exp as u64, max_allowed_40,
            "raid reward must clamp to maximumAllowedExperience(40)"
        );
        assert_eq!(living.work.hot_npc_kills, 1);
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
        config.clan_wars = ClanWarsConfig { enabled: false, ..Default::default() };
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
        // JS ShotStock chooses the family by class, independently of a
        // temporary hunting or party role. Seed the matching profession.
        let product = market_item_for_bot(seller.id).0;
        let class = if product == 2509 { 10 } else { 0 };
        let mut buyer = make_bot_with_class(
            &world, &[], &store, 1, "human", 1, Some(10), 1_000, 78, Some(class), None, None,
        ).expect("buyer");
        buyer.merchant_title = None;
        buyer.adena = 0;
        buyer.activity="shopping".into();
        (buyer.loc_x,buyer.loc_y,buyer.loc_z)=(seller.loc_x,seller.loc_y,seller.loc_z);
        let profile=buyer.profile.as_mut().unwrap();
        profile.ammo.rank=if product==1463 {"d"} else {"none"};
        profile.ammo.soul=1;
        profile.ammo.spirit=1;
        let seller_id = seller.id;
        let buyer_id = buyer.id;
        living.spots.push(BotSpot {
            habitat: Habitat::default(),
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
            spacing: 0.,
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
        // A large wallet makes the first voluntary share sufficient for
        // level one. Only the exact shortfall may be invested.
        leader.adena = 100_000_000;
        leader.phase = "cold".into();
        leader.party_id = None;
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
        assert_eq!(store.lock().unwrap().add_clan_members_batch(clan_id, &[low.id]).unwrap(), [true]);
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
        living.review_clans(&world, &cfg, &store, 2_000);
        assert_eq!(living.clans[0].level, 1, "clan levels 0->1 with sufficient SP+Adena");
        assert_eq!(living.bots[living.by_id[&lid]].sp, 20_000);
        assert_eq!(living.bots[living.by_id[&lid]].adena, 99_350_000);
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
            assert_eq!(bls.adena, 99_350_000);
            let mut previous = bls;
            previous.sp = 2_000_000;
            let stale = crate::persistence::bot_clans::Owner { clan: clan_id, leader: lid, level: 0 };
            let refused = st.promote_bot_clan(stale, &previous, &[], None, 2001);
            assert!(!matches!(refused, Ok(Some(_))), "stale level spent more resources");
            assert_eq!(st.clan_by_id(clan_id).unwrap().level, 1);
            assert_eq!(st.character_by_id(lid).unwrap().sp, 20_000);
        }
        // Must NEVER regress even with low-level member and 0 SP/Adena.
        living.bots[living.by_id[&lid]].sp = 0;
        living.bots[living.by_id[&lid]].adena = 0;
        living.review_clans(&world, &cfg, &store, 3_000);
        assert_eq!(living.clans[0].level, 1, "clan level must never decrease (TON14/L2Solo#309)");
        // Must NEVER exceed CLAN_MAX_LEVEL (5).
        living.clans[0].level = CLAN_MAX_LEVEL;
        living.bots[living.by_id[&lid]].sp = 10_000_000;
        living.bots[living.by_id[&lid]].adena = 100_000_000;
        living.review_clans(&world, &cfg, &store, 4_000);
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
        living.wave = None;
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
        stall_world.wave = None;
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
        let mut geo = NativeGeodata::new(geo_dir);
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
        living.wave = None;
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
    fn siege_and_bot_geodata_guards_cover_retry_without_capture_and_corner_skip() {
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

        // 1. No passive score + shared castle route retry after queue-full.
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

        // First tick_sieges sends a shared route without awarding a capture.
        living.tick_sieges(&cfg, 1_000);
        assert_eq!(living.sieges[0].score, 0.0, "movement alone cannot win a siege");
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
        living.wave = None;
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
        living.wave = None;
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
        living.wave = None;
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
                habitat: Habitat::default(),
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
                spacing: 0.,
            },
            BotSpot {
                habitat: Habitat::default(),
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
                spacing: 0.,
            },
            BotSpot {
                habitat: Habitat::default(),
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
                spacing: 0.,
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
            habitat: Habitat::default(),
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
            spacing: 0.,
        };
        let mainland = BotSpot {
            habitat: Habitat::default(),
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
            spacing: 0.,
        };
        let both = [starter.clone(), mainland.clone()];
        for salt in 0..32u64 {
            assert_eq!(pick_spot(&both, 25, salt).unwrap().key, "dion_25");
        }
        let starter_40 = BotSpot {
            habitat: Habitat::default(),
            key: "starter_40".to_string(),
            npc_level: 40.0,
            ..starter.clone()
        };
        let mainland_40 = BotSpot {
            habitat: Habitat::default(),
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
            habitat: Habitat::default(),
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
            spacing: 0.,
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
        let visiting=living.bots.iter().filter(|b|b.errand.as_ref().is_some_and(|e|e.plaza())).count();
        assert!((1..=5).contains(&visiting));
        living.ensure_plaza_visitors(&cfg, now + 1_100);
        assert!(living.bots.iter().filter(|b|b.errand.as_ref().is_some_and(|e|e.plaza())).count()<=5);
        living.service_hunters(&world,now+2_000_000);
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
        // Fresh creation now commits the life row. Inject a missing legacy row
        // explicitly so this still exercises backoff and recovery.
        store.lock().unwrap().conn_execute_for_test(&format!(
            "DELETE FROM bot_life_state WHERE characterId = {m1_id}"
        ));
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
            habitat: Habitat::default(),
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
            spacing: 0.,
        }];
        let now = 1_700_000_000_000i64;
        let mut living = LivingWorld::default();
        living.spots = spots;
        living.next_persist_ms = i64::MAX;

        // Queue freshly spawned merchants without running the periodic 15s persist flush.
        for &seq in &[120u64, 132u64] {
            living.pending_spawns.push_back(PendingSpawn {
                seq,
                region: "human",
                local_index: seq,
                level_hint: Some(45),
                class_id_override: Some(0),
            });
        }
        // A background snapshot owns the store. Neither starter may be
        // lost or exposed to a player before its inventory is committed.
        let writer = store.lock().unwrap();
        living.drain_pending_spawns(&world, &store, now, 78);
        assert_eq!(living.work.seed_deferred, 1);
        assert_eq!(living.pending_spawns.len(), 2);
        assert_eq!(living.pending_spawns[0].seq, 120);
        assert!(living.bots.is_empty());
        drop(writer);
        living.drain_pending_spawns(&world, &store, now, 78);
        living.drain_pending_spawns(&world, &store, now, 78);
        assert_eq!(living.bots.len(), 2);
        assert!(living.pending_spawns.is_empty());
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
        living.pending_spawns.push_back(PendingSpawn {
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
            habitat: Habitat::default(),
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
            spacing: 0.,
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
            city: None,
            shop_id: opened.shop.id,
            store_type: 1,
            title: opened.shop.title.clone(),
            package_sale: false,
            escrow_adena: 0,
            revision: opened.shop.revision,
            lines: opened.shop.lines,
        });
        (seller.loc_x,seller.loc_y,seller.loc_z)=(81_920,148_000,-3_466);
        buyer.activity="shopping".into();
        buyer.role="fighter".into();
        let p=buyer.profile.as_mut().unwrap();
        p.ammo.rank="d";
        p.ammo.soul=2;
        (buyer.loc_x,buyer.loc_y,buyer.loc_z)=(81_930,148_000,-3_466);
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

        let before = living.bots[1].spare(1463);
        living.bots[0].phase = "cold".to_string();
        living.bots[1].phase = "hot".to_string();
        living.tick_market(&world, &cfg, &store, now + 150);
        assert_eq!(living.market_trades, 0);
        living.bots[1].phase = "cold".to_string();
        // Matching a quote outside interaction range never debits either side.
        living.bots[1].loc_x+=5000;
        living.tick_market(&world,&cfg,&store,now+160);
        assert_eq!(living.market_trades,0);
        living.bots[1].loc_x-=5000;
        // The same level can still be holding a different weapon grade.
        living.bots[1].profile.as_mut().unwrap().ammo.rank="c";
        living.tick_market(&world,&cfg,&store,now+170);
        assert_eq!(living.market_trades,0);
        living.bots[1].profile.as_mut().unwrap().ammo.rank="d";
        // Positive control 1: partial cold trade (count 2 -> 1, capped to max(1, 2/4)).
        living.bots[0].phase = "cold".to_string();
        living.tick_market(&world, &cfg, &store, now + 200);
        assert_eq!(living.market_trades, 1);
        assert_eq!(living.bots[0].adena, 1_100);
        assert_eq!(living.bots[1].adena, 59_900);
        assert_eq!(living.bots[1].spare(1463), before + 1);
        assert_eq!(living.bots[0].afk_shop.as_ref().unwrap().lines[0].count, 1);
        let life_mid = store.lock().unwrap().load_bot_life_states();
        assert_eq!(life_mid.iter().find(|r| r.character_id == seller_id).unwrap().adena, 1_100);
        assert_eq!(life_mid.iter().find(|r| r.character_id == buyer_id).unwrap().adena, 59_900);

        // Positive control 2: final trade fills the shop and returns seller to hunting in both memory & SQLite.
        living.tick_market(&world, &cfg, &store, now + 300);
        assert_eq!(living.market_trades, 2);
        assert_eq!(living.bots[0].adena, 1_200);
        assert_eq!(living.bots[1].adena, 59_800);
        assert_eq!(living.bots[1].spare(1463), before + 2);
        assert_eq!(store.lock().unwrap().load_items(buyer_id).unwrap().iter()
            .filter(|i| i.self_id == 1463).map(|i| i.amount).sum::<i64>(), before + 2);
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
    fn boot_inside_siege_does_not_register_a_late_attacker_or_award_passive_capture() {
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
                pvp: 0,
                character_id: id,
                account_name: "bot_siege_lead".to_string(),
                character_name: "SiegeLead".to_string(),
                level: 50,
                class_id: 0,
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
        assert!(gludio.attacker_clan_id.is_none());
        assert!(!gludio.registrations.iter().any(|(id, _)| *id == clan_id));
        // Even a legacy score with a valid attacker does not replace Seal of Ruler.
        let end_ms = gludio.ends_at;
        sim.living.next_siege_tick_ms = end_ms + 60_000;
        {
            let gludio = sim.sieges.iter_mut().find(|c| c.id == 1).unwrap();
            gludio.score = 5.0;
            gludio.attacker_clan_id = Some(clan_id);
            gludio.registrations.push((clan_id, "attacker".into()));
        }
        crate::game_server::bots::tick_living_world(&world, &store, &mut sim, end_ms, &[], &[]);
        let cleared = crate::game_server::siege::finalize_ended_sieges(&mut sim, end_ms);
        assert!(cleared.contains(&1));
        let gludio = sim.sieges.iter().find(|c| c.id == 1).unwrap();
        assert!(gludio.owner_clan_id.is_none(), "a score cannot transfer ownership");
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
        living.next_clan_review_ms = now + 999_999;
        living.next_cold_manor_review_ms = now + 999_999;
        living.next_cold_seven_signs_review_ms = now + 999_999;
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
    fn olympiad_activity_resets_on_hydrate_without_displacing_merchants() {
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
}
