//! Layer 2 autonomous Manor economy:
//! - Castle-owning bot clan leaders configure next-period (`period = 1`) seed
//!   production and crop procurement within C4 price bounds (`0.6x..=10x`) and
//!   treasury limits during the open UTC config window (excluding lockout windows),
//!   then approve the next period via `WorldStore::manor_approve_next_period`.
//! - Healthy cold hunting bots buy seeds from active (`period = 0`) production,
//!   consume 1 seed before rolling sow/harvest chances from `l2_siege_core::manor`,
//!   award harvested crops atomically, and sell crops back to active procurement
//!   while conserving both `bot.adena` / `bot_life_state.adena` and
//!   `CastleState.treasury` / `castle_sieges.treasury` strictly from SQLite outcomes.

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::{Arc, Mutex};

use l2_siege_core::manor::{
    harvest_items, harvest_success_chance, is_manor_config_window_open, is_manor_lockout_window,
    manor_price_bounds, manor_price_within_bounds, seed_by_id, sow_success_chance,
    MANOR_CROSS_TERRITORY_FEE_PCT, MANOR_MAX_AMOUNT,
};
use l2_world_data::ADENA_ITEM_ID;

use crate::game_server::SimulationConfig;
use crate::data_loader::{LoadedWorldData, ManorCastleDef, ManorSeedDef};
use crate::game_server::manor::item_price_for;
use crate::game_server::siege::CastleState;
use crate::persistence::{ItemRecord, ManorProcureRow, ManorProductionRow, WorldStore};

use super::living_world::{is_non_hunting_town_activity, is_seated_bot, BotState, SimClan};

/// Default cadence between autonomous cold-manor review passes (ms).
pub(super) const COLD_MANOR_REVIEW_INTERVAL_MS: i64 = 180_000;
/// Default bounded number of cold hunting bots processed per review pass.
pub(super) const COLD_MANOR_MAX_BOTS_PER_REVIEW: usize = 16;

/// Policy parameters governing autonomous Manor configuration and hunter activity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ColdManorPolicy {
    pub max_bots_per_review: usize,
    pub max_orders_per_castle: usize,
    pub seed_limit_pct: i64,
    pub crop_limit_pct: i64,
    pub treasury_budget_pct: i64,
    pub min_bot_adena_reserve: i64,
    pub max_seeds_per_buy: i64,
    pub max_seed_level_gap: i32,
    pub sell_immediately_after_harvest: bool,
    pub allow_cross_territory_sales: bool,
    pub reconfigure_approved_castles: bool,
}

impl Default for ColdManorPolicy {
    fn default() -> Self {
        Self {
            max_bots_per_review: COLD_MANOR_MAX_BOTS_PER_REVIEW,
            max_orders_per_castle: 8,
            seed_limit_pct: 25,
            crop_limit_pct: 25,
            treasury_budget_pct: 50,
            min_bot_adena_reserve: 1_000,
            max_seeds_per_buy: 1,
            max_seed_level_gap: 10,
            sell_immediately_after_harvest: true,
            allow_cross_territory_sales: true,
            reconfigure_approved_castles: false,
        }
    }
}

/// Record of one castle manor next-period configuration performed by a bot lord.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ColdManorCastleConfigEvent {
    pub castle_id: u32,
    pub clan_id: i64,
    pub leader_bot_id: i64,
    pub seeds_configured: usize,
    pub crops_configured: usize,
    pub approved: bool,
}

/// Record of one atomic seed purchase executed by a cold hunting bot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ColdManorSeedBuyEvent {
    pub bot_id: i64,
    pub bot_name: String,
    pub castle_id: u32,
    pub seed_id: i32,
    pub amount: i64,
    pub cost: i64,
    pub bot_adena_after: i64,
    pub treasury_after: i64,
}

/// Record of one sow+harvest success that consumed a seed and credited a crop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ColdManorHarvestEvent {
    pub bot_id: i64,
    pub bot_name: String,
    pub castle_id: Option<u32>,
    pub seed_id: i32,
    pub crop_id: i32,
    pub amount: i64,
    pub target_level: i32,
}

/// Record of one atomic crop sale executed by a cold hunting bot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ColdManorCropSaleEvent {
    pub bot_id: i64,
    pub bot_name: String,
    pub castle_id: u32,
    pub crop_id: i32,
    pub amount: i64,
    pub cost: i64,
    pub commission: i64,
    pub reward_item_id: u32,
    pub reward_amount: i64,
    pub cross_territory: bool,
    pub bot_adena_after: i64,
    pub treasury_after: i64,
}

/// Summary returned by [`tick_cold_manor`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ColdManorSummary {
    pub castles_configured: Vec<ColdManorCastleConfigEvent>,
    pub castles_skipped_window: usize,
    pub castles_skipped_owner: usize,
    pub castles_skipped_approved: usize,
    pub castles_skipped_leader: usize,
    pub seed_buys: Vec<ColdManorSeedBuyEvent>,
    pub harvests: Vec<ColdManorHarvestEvent>,
    pub crop_sales: Vec<ColdManorCropSaleEvent>,
    pub sow_failures: usize,
    pub harvest_failures: usize,
    pub rejected_buys: usize,
    pub rejected_sales: usize,
    pub scanned_bots: usize,
    pub eligible_bots: usize,
    pub skipped_lockout: bool,
    pub next_cursor: usize,
}

/// Returns whether a bot is eligible to act as a cold hunting Manor participant.
/// Excludes dead, unhealthy, hot, merchant, seated, crafting/town, siege,
/// `party_companion`, and raid-observing bots.
#[inline]
pub(super) fn is_bot_cold_manor_hunter_eligible(bot: &BotState) -> bool {
    !bot.dead
        && bot.activity != "dead"
        && bot.phase != "hot"
        && bot.hp > 0.0
        && !is_seated_bot(bot)
        && !is_non_hunting_town_activity(&bot.activity)
        && !matches!(
            bot.activity.as_str(),
            "siege" | "siege_defend" | "party_companion" | "olympiad"
        )
        && bot.observing_raid.is_none()
}

/// Returns whether a bot may act as a castle-owning clan leader configuring Manor orders.
#[inline]
pub(super) fn is_bot_cold_manor_leader_eligible(bot: &BotState, clan_id: i64) -> bool {
    !bot.dead
        && bot.activity != "dead"
        && bot.phase != "hot"
        && bot.hp > 0.0
        && bot.clan_id == clan_id
        && clan_id > 0
        && !is_seated_bot(bot)
        && !matches!(
            bot.activity.as_str(),
            "siege" | "siege_defend" | "party_companion" | "olympiad"
        )
        && bot.observing_raid.is_none()
}

/// Runs one bounded autonomous Manor economy review pass:
/// 1. Castle-owning bot clan leaders configure and approve next-period (`period = 1`)
///    orders when the UTC config window is open and not locked out.
/// 2. Healthy cold hunting bots sell held crops, buy level-appropriate seeds from
///    active (`period = 0`) production, consume 1 seed to roll sow/harvest, and
///    sell harvested crops when outside the UTC lockout windows.
///
/// Callers should flush any pending `LivingWorld` persist queue before calling
/// this function so SQLite `bot_life_state` and `items` reflect committed state.
#[allow(clippy::too_many_arguments)]
pub(super) fn tick_cold_manor(
    world: &LoadedWorldData,
    config: &SimulationConfig,
    store: &Arc<Mutex<WorldStore>>,
    bots: &mut [BotState],
    clans: &[SimClan],
    sieges: &mut [CastleState],
    cursor: usize,
    now_ms: i64,
    rng_seed: u64,
    policy: ColdManorPolicy,
) -> ColdManorSummary {
    let mut summary = ColdManorSummary {
        next_cursor: if bots.is_empty() {
            0
        } else {
            cursor % bots.len()
        },
        ..ColdManorSummary::default()
    };
    if !config.bot_population.enabled || !config.sieges.enabled || world.manor_castles.is_empty() {
        return summary;
    }

    let lockout_open = !is_manor_lockout_window(now_ms);
    let config_open = is_manor_config_window_open(now_ms) && lockout_open;

    let Ok(mut st) = store.lock() else {
        eprintln!("[cold-manor] store lock poisoned");
        return summary;
    };

    if config_open {
        configure_owned_castles(
            world,
            &mut st,
            bots,
            clans,
            sieges,
            now_ms,
            policy,
            &mut summary,
        );
    } else {
        summary.castles_skipped_window = sieges
            .iter()
            .filter(|c| world.manor_castle_by_id(c.id).is_some())
            .count();
    }

    if !lockout_open {
        summary.skipped_lockout = true;
        return summary;
    }
    if bots.is_empty() || policy.max_bots_per_review == 0 {
        return summary;
    }

    let active_castles = load_active_manor_snapshots(world, &st, sieges);
    let n = bots.len();
    let start = cursor % n;
    let mut scanned = 0usize;
    let mut candidates = Vec::new();
    while scanned < n && candidates.len() < policy.max_bots_per_review {
        let idx = (start + scanned) % n;
        scanned += 1;
        if is_bot_cold_manor_hunter_eligible(&bots[idx]) {
            candidates.push(idx);
        }
    }
    summary.scanned_bots = scanned;
    summary.eligible_bots = candidates.len();
    summary.next_cursor = (start + scanned) % n;

    let mut active_castles = active_castles;
    for idx in candidates {
        run_cold_hunter_cycle(
            world,
            &mut st,
            &mut bots[idx],
            sieges,
            &mut active_castles,
            now_ms,
            rng_seed,
            policy,
            &mut summary,
        );
    }

    summary
}

#[derive(Clone, Debug)]
struct ActiveCastleManor {
    castle_id: u32,
    castle_name: String,
    def: ManorCastleDef,
    production: Vec<ManorProductionRow>,
    procure: Vec<ManorProcureRow>,
    treasury: i64,
    avail_reserve: i64,
}

impl ActiveCastleManor {
    fn available_crop_funds(&self) -> i64 {
        self.treasury.saturating_add(self.avail_reserve)
    }
}

fn load_castle_finance_map(st: &WorldStore) -> Option<HashMap<i64, i64>> {
    match st.load_castle_finance() {
        Ok(rows) => Some(
            rows.into_iter()
                .map(|row| (row.castle_id, row.treasury))
                .collect(),
        ),
        Err(err) => {
            eprintln!("[cold-manor] failed to load castle finance: {err}");
            None
        }
    }
}

fn load_active_manor_snapshots(
    world: &LoadedWorldData,
    st: &WorldStore,
    sieges: &[CastleState],
) -> Vec<ActiveCastleManor> {
    let Some(finance) = load_castle_finance_map(st) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for siege in sieges {
        let Some(def) = world.manor_castle_by_id(siege.id) else {
            continue;
        };
        let cid = i64::from(siege.id);
        let production = match st.load_manor_production(cid, 0) {
            Ok(rows) => rows,
            Err(err) => {
                eprintln!("[cold-manor] failed to load period-0 production for castle {cid}: {err}");
                continue;
            }
        };
        let procure = match st.load_manor_procure(cid, 0) {
            Ok(rows) => rows,
            Err(err) => {
                eprintln!("[cold-manor] failed to load period-0 procure for castle {cid}: {err}");
                continue;
            }
        };
        let treasury = finance.get(&cid).copied().unwrap_or(0).max(0);
        let avail_reserve = match st.load_manor_state(cid) {
            Ok(row) => row
                .map(|r| r.reserved_budget.saturating_sub(r.spent_budget).max(0))
                .unwrap_or(0),
            Err(err) => {
                eprintln!("[cold-manor] failed to load manor state for castle {cid}: {err}");
                continue;
            }
        };
        out.push(ActiveCastleManor {
            castle_id: siege.id,
            castle_name: siege.name.clone(),
            def: def.clone(),
            production,
            procure,
            treasury,
            avail_reserve,
        });
    }
    out
}

fn bounded_manor_price(world: &LoadedWorldData, item_id: i32) -> Option<i64> {
    if item_id <= 0 || !world.item_wire.contains_key(&(item_id as u32)) {
        return None;
    }
    let base_price = item_price_for(world, item_id);
    let (min_p, max_p) = manor_price_bounds(base_price);
    if min_p <= 0 || max_p < min_p {
        return None;
    }
    let candidate = base_price.clamp(min_p, max_p);
    manor_price_within_bounds(candidate, base_price).then_some(candidate)
}

fn resolve_reward_spec(
    world: &LoadedWorldData,
    def: &ManorSeedDef,
    reward_type: i64,
) -> Option<(u32, i64)> {
    let reward_id = match reward_type {
        1 => def.reward1_id,
        2 => def.reward2_id,
        _ => return None,
    };
    if reward_id <= 0 || !world.item_wire.contains_key(&(reward_id as u32)) {
        return None;
    }
    let price = item_price_for(world, reward_id);
    (price > 0).then_some((reward_id as u32, price))
}

fn pick_leader_reward_type(world: &LoadedWorldData, def: &ManorSeedDef) -> Option<(i64, i64)> {
    if let Some((_, price)) = resolve_reward_spec(world, def, 1) {
        return Some((1, price));
    }
    resolve_reward_spec(world, def, 2).map(|(_, price)| (2, price))
}

fn select_castle_seed_defs<'a>(
    world: &LoadedWorldData,
    castle: &'a ManorCastleDef,
    max_orders: usize,
) -> Vec<&'a ManorSeedDef> {
    if max_orders == 0 {
        return Vec::new();
    }
    let mut eligible: Vec<(i32, i32, &'a ManorSeedDef)> = castle
        .seeds
        .iter()
        .filter(|def| {
            let Some(seed) = seed_by_id(def.seed_id) else {
                return false;
            };
            def.seed_limit > 0
                && bounded_manor_price(world, def.seed_id).is_some()
                && !seed.alternative
        })
        .map(|def| {
            let level = seed_by_id(def.seed_id).map_or(1, |s| s.level);
            (level, def.seed_id, def)
        })
        .collect();
    if eligible.is_empty() {
        eligible = castle
            .seeds
            .iter()
            .filter(|def| {
                seed_by_id(def.seed_id).is_some()
                    && def.seed_limit > 0
                    && bounded_manor_price(world, def.seed_id).is_some()
            })
            .map(|def| {
                let level = seed_by_id(def.seed_id).map_or(1, |s| s.level);
                (level, def.seed_id, def)
            })
            .collect();
    }
    eligible.sort_by_key(|&(lvl, sid, _)| (lvl, sid));
    if eligible.len() <= max_orders {
        return eligible.into_iter().map(|(_, _, d)| d).collect();
    }
    let mut picked = Vec::with_capacity(max_orders);
    let max_idx = eligible.len() - 1;
    let denom = (max_orders - 1).max(1);
    for i in 0..max_orders {
        let idx = if max_orders == 1 {
            0
        } else {
            (i * max_idx) / denom
        };
        picked.push(eligible[idx].2);
    }
    picked.dedup_by_key(|d| d.seed_id);
    picked
}

#[allow(clippy::too_many_arguments)]
fn configure_owned_castles(
    world: &LoadedWorldData,
    st: &mut WorldStore,
    bots: &[BotState],
    clans: &[SimClan],
    sieges: &[CastleState],
    now_ms: i64,
    policy: ColdManorPolicy,
    summary: &mut ColdManorSummary,
) {
    let Some(finance) = load_castle_finance_map(st) else {
        return;
    };
    let bot_by_id: HashMap<i64, &BotState> = bots.iter().map(|b| (b.id, b)).collect();
    let clan_by_id: HashMap<i64, &SimClan> = clans.iter().map(|c| (c.id, c)).collect();
    let seed_pct = policy.seed_limit_pct.clamp(1, 100);
    let crop_pct = policy.crop_limit_pct.clamp(1, 100);
    let budget_pct = policy.treasury_budget_pct.clamp(0, 100);

    for siege in sieges {
        let Some(castle_def) = world.manor_castle_by_id(siege.id) else {
            continue;
        };
        if siege.active {
            summary.castles_skipped_window += 1;
            continue;
        }
        let Some(clan_id) = siege.owner_clan_id.filter(|&id| id > 0) else {
            summary.castles_skipped_owner += 1;
            continue;
        };
        let Some(sim_clan) = clan_by_id.get(&clan_id) else {
            summary.castles_skipped_leader += 1;
            continue;
        };
        let Some(leader_bot) = bot_by_id.get(&sim_clan.leader_id) else {
            summary.castles_skipped_leader += 1;
            continue;
        };
        if !is_bot_cold_manor_leader_eligible(leader_bot, clan_id) {
            summary.castles_skipped_leader += 1;
            continue;
        }
        // Verify authoritative SQLite clan leadership so stale snapshots never grant access.
        let leader_verified = st
            .clan_by_id(clan_id)
            .is_some_and(|c| c.leader_id == leader_bot.id)
            && st
                .character_by_id(leader_bot.id)
                .is_some_and(|ch| ch.clan_id == clan_id);
        if !leader_verified {
            summary.castles_skipped_leader += 1;
            continue;
        }

        let castle_id = i64::from(siege.id);
        let manor_state = match st.load_manor_state(castle_id) {
            Ok(row) => row,
            Err(err) => {
                eprintln!("[cold-manor] failed to load manor state for castle {castle_id}: {err}");
                continue;
            }
        };
        if manor_state.is_some_and(|s| s.approved) && !policy.reconfigure_approved_castles {
            summary.castles_skipped_approved += 1;
            continue;
        }

        let existing_prod = match st.load_manor_production(castle_id, 1) {
            Ok(rows) => rows,
            Err(err) => {
                eprintln!(
                    "[cold-manor] failed to load period-1 production for castle {castle_id}: {err}"
                );
                continue;
            }
        };
        let existing_prod_ids: HashSet<i32> = existing_prod
            .into_iter()
            .filter(|r| r.start_produce > 0)
            .map(|r| r.seed_id)
            .collect();
        let existing_proc = match st.load_manor_procure(castle_id, 1) {
            Ok(rows) => rows,
            Err(err) => {
                eprintln!(
                    "[cold-manor] failed to load period-1 procure for castle {castle_id}: {err}"
                );
                continue;
            }
        };
        let existing_proc_ids: HashSet<i32> = existing_proc
            .iter()
            .filter(|r| r.start_buy > 0)
            .map(|r| r.crop_id)
            .collect();
        let existing_crop_cost: i64 = if policy.reconfigure_approved_castles {
            0
        } else {
            existing_proc.iter().fold(0i64, |acc, r| {
                acc.saturating_add(r.start_buy.saturating_mul(r.price))
            })
        };

        let treasury = finance.get(&castle_id).copied().unwrap_or(0).max(0);
        let budget_cap = ((i128::from(treasury) * i128::from(budget_pct)) / 100) as i64;
        let mut remaining_budget = budget_cap.saturating_sub(existing_crop_cost).max(0);

        let selected_defs =
            select_castle_seed_defs(world, castle_def, policy.max_orders_per_castle);
        let mut seeds_configured = 0usize;
        let mut crops_configured = 0usize;

        for def in &selected_defs {
            if !existing_prod_ids.contains(&def.seed_id) || policy.reconfigure_approved_castles {
                if let Some(seed_price) = bounded_manor_price(world, def.seed_id) {
                    let seed_limit = def.seed_limit.min(MANOR_MAX_AMOUNT);
                    let target_qty = ((i128::from(seed_limit) * i128::from(seed_pct)) / 100) as i64;
                    let seed_qty = target_qty.clamp(1, seed_limit);
                    match st.manor_configure_seed(
                        castle_id,
                        def.seed_id,
                        seed_qty,
                        seed_price,
                        def.seed_limit,
                        now_ms,
                    ) {
                        Ok(()) => {
                            seeds_configured += 1;
                        }
                        Err(err) => {
                            eprintln!(
                                "[cold-manor] configure seed {} for castle {castle_id} failed: {err}",
                                def.seed_id
                            );
                        }
                    }
                }
            }

            if def.crop_limit <= 0 || remaining_budget <= 0 {
                continue;
            }
            if existing_proc_ids.contains(&def.crop_id) && !policy.reconfigure_approved_castles {
                continue;
            }
            let Some(crop_price) = bounded_manor_price(world, def.crop_id) else {
                continue;
            };
            let Some((reward_type, reward_price)) = pick_leader_reward_type(world, def) else {
                continue;
            };
            let crop_limit = def.crop_limit.min(MANOR_MAX_AMOUNT);
            let target_qty = ((i128::from(crop_limit) * i128::from(crop_pct)) / 100) as i64;
            let target_qty = target_qty.clamp(1, crop_limit);
            let max_by_budget = remaining_budget / crop_price;
            let crop_qty = target_qty.min(max_by_budget);
            if crop_qty <= 0 {
                continue;
            }
            let order_cost = match crop_qty.checked_mul(crop_price) {
                Some(cost) if cost >= reward_price => cost,
                _ => continue,
            };
            match st.manor_configure_crop(
                castle_id,
                def.crop_id,
                crop_qty,
                crop_price,
                reward_type,
                def.crop_limit,
                now_ms,
            ) {
                Ok(()) => {
                    crops_configured += 1;
                    remaining_budget = remaining_budget.saturating_sub(order_cost);
                }
                Err(err) => {
                    eprintln!(
                        "[cold-manor] configure crop {} for castle {castle_id} failed: {err}",
                        def.crop_id
                    );
                }
            }
        }

        let has_any_order = seeds_configured > 0
            || crops_configured > 0
            || !existing_prod_ids.is_empty()
            || !existing_proc_ids.is_empty();
        if !has_any_order {
            continue;
        }
        match st.manor_approve_next_period(castle_id, now_ms) {
            Ok(()) => {
                summary.castles_configured.push(ColdManorCastleConfigEvent {
                    castle_id: siege.id,
                    clan_id,
                    leader_bot_id: leader_bot.id,
                    seeds_configured,
                    crops_configured,
                    approved: true,
                });
            }
            Err(err) => {
                eprintln!(
                    "[cold-manor] approve failed for castle {} (clan {}): {err}",
                    siege.id, clan_id
                );
            }
        }
    }
}

fn deterministic_roll_1_to_100(rng_seed: u64, bot_id: i64, seed_id: i32, salt: u64) -> i32 {
    let mut x = rng_seed
        ^ (bot_id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (seed_id as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)
        ^ salt.wrapping_mul(0x94D0_49BB_1331_11EB);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    ((x % 100) as i32) + 1
}

fn resolve_target_level(bot: &BotState, seed_level: i32) -> i32 {
    if bot.mob_level.is_finite() && bot.mob_level >= 1.0 {
        bot.mob_level.round().clamp(1.0, 99.0) as i32
    } else if bot.level >= 1 {
        bot.level
    } else {
        seed_level.max(1)
    }
}

fn bot_prefers_castle(bot: &BotState, castle_name: &str) -> bool {
    let name = castle_name.to_ascii_lowercase();
    let town = bot.town.to_ascii_lowercase();
    let region = bot.current_region.to_ascii_lowercase();
    (!town.is_empty() && (town == name || town.contains(&name)))
        || (!region.is_empty() && (region == name || region.contains(&name)))
}

fn unequipped_totals(items: &[ItemRecord]) -> HashMap<u32, i64> {
    let mut totals = HashMap::new();
    for it in items {
        if it.equipped || it.amount <= 0 {
            continue;
        }
        let slot = totals.entry(it.self_id).or_insert(0i64);
        *slot = slot.saturating_add(it.amount);
    }
    totals
}

fn sync_castle_treasury_in_memory(
    sieges: &mut [CastleState],
    active_castles: &mut [ActiveCastleManor],
    castle_id: u32,
    treasury_after: i64,
) {
    if let Some(s) = sieges.iter_mut().find(|c| c.id == castle_id) {
        s.treasury = treasury_after;
    }
    if let Some(a) = active_castles.iter_mut().find(|c| c.castle_id == castle_id) {
        a.treasury = treasury_after;
    }
}

fn reconcile_stray_items_adena(
    st: &mut WorldStore,
    bot: &mut BotState,
    now_ms: i64,
) -> io::Result<()> {
    if let Some((_db_adena, drained)) =
        st.reconcile_bot_items_adena_to_life_atomic(bot.id, now_ms)?
    {
        if drained > 0 {
            bot.adena = bot.adena.checked_add(drained).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "bot adena overflow on reconcile",
                )
            })?;
        }
    }
    Ok(())
}

fn rollback_staged_adena(st: &mut WorldStore, bot: &mut BotState, now_ms: i64) {
    match st.reconcile_bot_items_adena_to_life_atomic(bot.id, now_ms) {
        Ok(Some((restored_adena, _))) => {
            bot.adena = restored_adena;
        }
        Ok(None) => {}
        Err(err) => {
            eprintln!(
                "[cold-manor] rollback reconcile failed for bot {}: {err}",
                bot.id
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_cold_hunter_cycle(
    world: &LoadedWorldData,
    st: &mut WorldStore,
    bot: &mut BotState,
    sieges: &mut [CastleState],
    active_castles: &mut [ActiveCastleManor],
    now_ms: i64,
    rng_seed: u64,
    policy: ColdManorPolicy,
    summary: &mut ColdManorSummary,
) {
    let Some(ch) = st.character_by_id(bot.id) else {
        return;
    };
    let held = unequipped_totals(&ch.items);

    // Step 1: sell any already-held manor crops to clear inventory first.
    let mut held_crops: Vec<(i32, i64)> = held
        .iter()
        .filter_map(|(&self_id, &amt)| {
            let cid = i32::try_from(self_id).ok()?;
            if amt <= 0 {
                return None;
            }
            active_castles
                .iter()
                .any(|c| c.def.crop_by_id(cid).is_some())
                .then_some((cid, amt))
        })
        .collect();
    held_crops.sort_by_key(|&(cid, _)| cid);
    for (crop_id, held_amt) in held_crops {
        let preferred_home = active_castles
            .iter()
            .find(|c| {
                bot_prefers_castle(bot, &c.castle_name) && c.def.crop_by_id(crop_id).is_some()
            })
            .map(|c| c.castle_id);
        let _ = sell_crop_for_bot(
            world,
            st,
            bot,
            sieges,
            active_castles,
            crop_id,
            held_amt,
            preferred_home,
            now_ms,
            policy,
            summary,
        );
    }

    // Refresh held inventory after any sales.
    let Some(ch_after_sell) = st.character_by_id(bot.id) else {
        return;
    };
    let held_after_sell = unequipped_totals(&ch_after_sell.items);
    let mut held_seed: Option<(i32, Option<u32>)> = held_after_sell
        .iter()
        .filter_map(|(&self_id, &amt)| {
            if amt <= 0 {
                return None;
            }
            let sid = i32::try_from(self_id).ok()?;
            seed_by_id(sid)?;
            let home_castle = active_castles
                .iter()
                .find(|c| {
                    bot_prefers_castle(bot, &c.castle_name) && c.def.seed_by_id(sid).is_some()
                })
                .or_else(|| {
                    active_castles
                        .iter()
                        .find(|c| c.def.seed_by_id(sid).is_some())
                })
                .map(|c| c.castle_id);
            Some((sid, home_castle))
        })
        .min_by_key(|&(sid, _)| sid);

    // Step 2: if no seed is currently held, try buying from active period-0 production.
    if held_seed.is_none() {
        if let Some((castle_id, seed_id)) = buy_seed_for_bot(
            world,
            st,
            bot,
            sieges,
            active_castles,
            now_ms,
            policy,
            summary,
        ) {
            held_seed = Some((seed_id, Some(castle_id)));
        }
    }

    // Step 3: consume 1 seed atomically, roll sow/harvest, and award crop if both pass.
    let Some((seed_id, source_castle_id)) = held_seed else {
        return;
    };
    let Some(seed) = seed_by_id(seed_id) else {
        return;
    };
    if let Err(err) = st.exchange_items(bot.id, &[(seed_id as u32, 1)], &[]) {
        eprintln!(
            "[cold-manor] failed to consume seed {seed_id} for bot {}: {err}",
            bot.id
        );
        return;
    }

    let target_level = resolve_target_level(bot, seed.level);
    let sow_chance = sow_success_chance(seed_id, bot.level, target_level);
    let sow_roll = deterministic_roll_1_to_100(rng_seed, bot.id, seed_id, 1);
    if sow_roll > sow_chance {
        summary.sow_failures += 1;
        return;
    }

    let harvest_chance = harvest_success_chance(bot.level, target_level);
    let harvest_roll = deterministic_roll_1_to_100(rng_seed, bot.id, seed_id, 2);
    if harvest_roll > harvest_chance {
        summary.harvest_failures += 1;
        return;
    }

    let Some(crop) = harvest_items(seed_id, target_level, &[]) else {
        summary.harvest_failures += 1;
        return;
    };
    let max_load = world.max_load_for(bot.class_id);
    if let Err(err) = st.manor_award_crop(
        bot.id,
        crop.self_id as u32,
        i64::from(crop.amount),
        0,
        max_load,
    ) {
        eprintln!(
            "[cold-manor] award crop {} for bot {} failed: {err}",
            crop.self_id, bot.id
        );
        summary.harvest_failures += 1;
        return;
    }

    summary.harvests.push(ColdManorHarvestEvent {
        bot_id: bot.id,
        bot_name: bot.name.clone(),
        castle_id: source_castle_id,
        seed_id,
        crop_id: crop.self_id,
        amount: i64::from(crop.amount),
        target_level,
    });

    // Step 4: sell freshly harvested crop if configured.
    if policy.sell_immediately_after_harvest {
        let _ = sell_crop_for_bot(
            world,
            st,
            bot,
            sieges,
            active_castles,
            crop.self_id,
            i64::from(crop.amount),
            source_castle_id,
            now_ms,
            policy,
            summary,
        );
    }
}

struct SeedOffer {
    not_preferred: bool,
    level_gap: i32,
    unit_price: i64,
    castle_id: u32,
    seed_id: i32,
    max_qty: i64,
}

#[allow(clippy::too_many_arguments)]
fn buy_seed_for_bot(
    world: &LoadedWorldData,
    st: &mut WorldStore,
    bot: &mut BotState,
    sieges: &mut [CastleState],
    active_castles: &mut [ActiveCastleManor],
    now_ms: i64,
    policy: ColdManorPolicy,
    summary: &mut ColdManorSummary,
) -> Option<(u32, i32)> {
    let target_hint = resolve_target_level(bot, bot.level.max(1));
    let mut offers: Vec<SeedOffer> = Vec::new();
    for castle in active_castles.iter() {
        let prefers = bot_prefers_castle(bot, &castle.castle_name);
        for row in &castle.production {
            if row.can_produce <= 0 || row.seed_price <= 0 || row.seed_price > i64::from(i32::MAX) {
                continue;
            }
            if castle.def.seed_by_id(row.seed_id).is_none() {
                continue;
            }
            let Some(seed) = seed_by_id(row.seed_id) else {
                continue;
            };
            let level_gap = (seed.level - target_hint).abs();
            if level_gap > policy.max_seed_level_gap {
                continue;
            }
            let max_qty = policy
                .max_seeds_per_buy
                .max(1)
                .min(row.can_produce)
                .min(MANOR_MAX_AMOUNT);
            offers.push(SeedOffer {
                not_preferred: !prefers,
                level_gap,
                unit_price: row.seed_price,
                castle_id: castle.castle_id,
                seed_id: row.seed_id,
                max_qty,
            });
        }
    }
    if offers.is_empty() {
        return None;
    }
    offers.sort_by_key(|o| {
        (
            o.not_preferred,
            o.level_gap,
            o.unit_price,
            o.castle_id,
            o.seed_id,
        )
    });

    if reconcile_stray_items_adena(st, bot, now_ms).is_err() {
        summary.rejected_buys += 1;
        return None;
    }
    let reserve = policy.min_bot_adena_reserve.max(0);
    let spendable = bot.adena.saturating_sub(reserve);

    let mut chosen: Option<(u32, i32, i64, i64)> = None;
    for offer in &offers {
        let affordable_qty = spendable / offer.unit_price;
        let qty = offer.max_qty.min(affordable_qty);
        if qty <= 0 {
            continue;
        }
        let Some(cost) = qty.checked_mul(offer.unit_price) else {
            continue;
        };
        if cost > 0 && cost <= i64::from(i32::MAX) && cost <= spendable {
            chosen = Some((offer.castle_id, offer.seed_id, qty, cost));
            break;
        }
    }
    let Some((castle_id, seed_id, buy_qty, expected_cost)) = chosen else {
        summary.rejected_buys += 1;
        return None;
    };

    let staged =
        match st.transfer_bot_adena_to_items_atomic(bot.id, expected_cost, Some(bot.adena), now_ms)
        {
            Ok(Some(post_adena)) => post_adena,
            Ok(None) => {
                summary.rejected_buys += 1;
                return None;
            }
            Err(_) => {
                summary.rejected_buys += 1;
                return None;
            }
        };
    bot.adena = staged;

    let max_load = world.max_load_for(bot.class_id);
    match st.manor_buy_seed(bot.id, i64::from(castle_id), seed_id, buy_qty, 0, max_load) {
        Ok(outcome) => {
            sync_castle_treasury_in_memory(
                sieges,
                active_castles,
                castle_id,
                outcome.treasury_after,
            );
            if let Some(castle) = active_castles.iter_mut().find(|c| c.castle_id == castle_id) {
                if let Some(prod) = castle.production.iter_mut().find(|r| r.seed_id == seed_id) {
                    prod.can_produce = outcome.remaining_qty;
                }
            }
            summary.seed_buys.push(ColdManorSeedBuyEvent {
                bot_id: bot.id,
                bot_name: bot.name.clone(),
                castle_id,
                seed_id,
                amount: buy_qty,
                cost: outcome.cost,
                bot_adena_after: bot.adena,
                treasury_after: outcome.treasury_after,
            });
            Some((castle_id, seed_id))
        }
        Err(err) => {
            eprintln!(
                "[cold-manor] manor_buy_seed failed for bot {} (castle {castle_id}, seed {seed_id}, qty {buy_qty}): {err}",
                bot.id
            );
            rollback_staged_adena(st, bot, now_ms);
            summary.rejected_buys += 1;
            None
        }
    }
}

struct CropBuyerCandidate {
    castle_id: u32,
    cross_territory: bool,
    price: i64,
    sell_qty: i64,
    expected_cost: i64,
    r1_id: u32,
    r1_price: i64,
    r2_id: u32,
    r2_price: i64,
}

#[allow(clippy::too_many_arguments)]
fn sell_crop_for_bot(
    world: &LoadedWorldData,
    st: &mut WorldStore,
    bot: &mut BotState,
    sieges: &mut [CastleState],
    active_castles: &mut [ActiveCastleManor],
    crop_id: i32,
    held_amount: i64,
    source_castle_id: Option<u32>,
    now_ms: i64,
    policy: ColdManorPolicy,
    summary: &mut ColdManorSummary,
) -> bool {
    if held_amount <= 0 {
        return false;
    }
    let mut buyers: Vec<CropBuyerCandidate> = Vec::new();
    for castle in active_castles.iter() {
        let Some(def) = castle.def.crop_by_id(crop_id) else {
            continue;
        };
        let cross_territory = source_castle_id.is_some_and(|src| src != castle.castle_id);
        if cross_territory && !policy.allow_cross_territory_sales {
            continue;
        }
        let Some(proc_row) = castle.procure.iter().find(|r| r.crop_id == crop_id) else {
            continue;
        };
        if proc_row.can_buy <= 0 || proc_row.price <= 0 {
            continue;
        }
        let Some((_, reward_price)) = resolve_reward_spec(world, def, proc_row.reward_type) else {
            continue;
        };
        let avail_funds = castle.available_crop_funds();
        let max_by_funds = avail_funds / proc_row.price;
        let max_by_i32 = i64::from(i32::MAX) / proc_row.price;
        let sell_qty = held_amount
            .min(proc_row.can_buy)
            .min(max_by_funds)
            .min(max_by_i32);
        if sell_qty <= 0 {
            continue;
        }
        let Some(expected_cost) = sell_qty.checked_mul(proc_row.price) else {
            continue;
        };
        if expected_cost < reward_price {
            continue;
        }
        let (r1_id, r1_price) = resolve_reward_spec(world, def, 1).unwrap_or((0, 0));
        let (r2_id, r2_price) = resolve_reward_spec(world, def, 2).unwrap_or((0, 0));
        buyers.push(CropBuyerCandidate {
            castle_id: castle.castle_id,
            cross_territory,
            price: proc_row.price,
            sell_qty,
            expected_cost,
            r1_id,
            r1_price,
            r2_id,
            r2_price,
        });
    }
    if buyers.is_empty() {
        summary.rejected_sales += 1;
        return false;
    }
    buyers.sort_by_key(|b| (b.cross_territory, std::cmp::Reverse(b.price), b.castle_id));

    if reconcile_stray_items_adena(st, bot, now_ms).is_err() {
        summary.rejected_sales += 1;
        return false;
    }
    let reserve = policy.min_bot_adena_reserve.max(0);
    let max_load = world.max_load_for(bot.class_id);

    for buyer in &buyers {
        let commission = if buyer.cross_territory && buyer.expected_cost > 0 {
            ((i128::from(buyer.expected_cost) * i128::from(MANOR_CROSS_TERRITORY_FEE_PCT)) / 100)
                as i64
        } else {
            0
        };
        if commission > 0 {
            if bot.adena.saturating_sub(reserve) < commission {
                continue;
            }
            match st.transfer_bot_adena_to_items_atomic(bot.id, commission, Some(bot.adena), now_ms)
            {
                Ok(Some(post_adena)) => {
                    bot.adena = post_adena;
                }
                Ok(None) | Err(_) => {
                    continue;
                }
            }
        }

        match st.manor_sell_crop(
            bot.id,
            i64::from(buyer.castle_id),
            crop_id,
            buyer.sell_qty,
            buyer.r1_id,
            buyer.r1_price,
            buyer.r2_id,
            buyer.r2_price,
            buyer.cross_territory,
            0,
            max_load,
            now_ms,
        ) {
            Ok(outcome) => {
                sync_castle_treasury_in_memory(
                    sieges,
                    active_castles,
                    buyer.castle_id,
                    outcome.treasury_after,
                );
                if let Some(castle) = active_castles
                    .iter_mut()
                    .find(|c| c.castle_id == buyer.castle_id)
                {
                    if let Some(proc_row) = castle.procure.iter_mut().find(|r| r.crop_id == crop_id)
                    {
                        proc_row.can_buy = outcome.remaining_qty;
                    }
                    let used_reserve = outcome.cost.min(castle.avail_reserve);
                    castle.avail_reserve = castle.avail_reserve.saturating_sub(used_reserve);
                }
                if outcome.reward_item_id == ADENA_ITEM_ID {
                    if let Err(err) = reconcile_stray_items_adena(st, bot, now_ms) {
                        eprintln!(
                            "[cold-manor] post-sale Adena reconcile failed for bot {}: {err}",
                            bot.id
                        );
                    }
                }
                summary.crop_sales.push(ColdManorCropSaleEvent {
                    bot_id: bot.id,
                    bot_name: bot.name.clone(),
                    castle_id: buyer.castle_id,
                    crop_id,
                    amount: buyer.sell_qty,
                    cost: outcome.cost,
                    commission: outcome.commission,
                    reward_item_id: outcome.reward_item_id,
                    reward_amount: outcome.reward_amount,
                    cross_territory: buyer.cross_territory,
                    bot_adena_after: bot.adena,
                    treasury_after: outcome.treasury_after,
                });
                return true;
            }
            Err(err) => {
                eprintln!(
                    "[cold-manor] manor_sell_crop failed for bot {} (castle {}, crop {crop_id}, qty {}): {err}",
                    bot.id, buyer.castle_id, buyer.sell_qty
                );
                if commission > 0 {
                    rollback_staged_adena(st, bot, now_ms);
                }
            }
        }
    }

    summary.rejected_sales += 1;
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_server::bots::living_world::AfkBotShop;
    use crate::persistence::{AddItemSpec, BotLifeRow, CastleFinanceUpdate, ManorStateRow};
    use std::path::PathBuf;
    use std::sync::OnceLock;

    const OPEN_CONFIG_MS: i64 = 72_600_000; // 20:10 UTC (config open, not in lockout)
    const CLOSED_CONFIG_MS: i64 = 43_200_000; // 12:00 UTC (config closed, not in lockout)
    const LOCKOUT_EVENING_MS: i64 = 71_760_000; // 19:56 UTC
    const LOCKOUT_MORNING_MS: i64 = 21_360_000; // 05:56 UTC
    const TURNOVER_DAY2_MS: i64 = 72_300_000 + 86_400_000; // 20:05 UTC next day

    struct TestEnv {
        dir: PathBuf,
        world: Arc<LoadedWorldData>,
        store: Arc<Mutex<WorldStore>>,
    }

    impl Drop for TestEnv {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn shared_world() -> Arc<LoadedWorldData> {
        static CACHE: OnceLock<Arc<LoadedWorldData>> = OnceLock::new();
        Arc::clone(CACHE.get_or_init(|| {
            let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
            Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real C4 world data"))
        }))
    }

    fn test_env(label: &str) -> TestEnv {
        let dir = std::env::temp_dir().join(format!(
            "l2_cold_manor_{label}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let world = shared_world();
        let db_path = dir.join("world.sqlite");
        let (mut raw_store, _) = WorldStore::open(&db_path).expect("open store");
        raw_store.set_world_data(Arc::clone(&world));
        TestEnv {
            dir,
            world,
            store: Arc::new(Mutex::new(raw_store)),
        }
    }

    fn spawn_bot(
        env: &TestEnv,
        name: &str,
        level: i32,
        adena: i64,
        phase: &str,
        activity: &str,
        town: &str,
        now_ms: i64,
    ) -> BotState {
        let mut st = env.store.lock().expect("lock store");
        let id = st
            .create_bot_character(
                &format!("bot_{name}"),
                name,
                0,
                0,
                0,
                level,
                (0, 0, 0),
                500.0,
                500.0,
                200.0,
                200.0,
            )
            .expect("create bot char");
        st.upsert_bot_life_states(&[BotLifeRow {
            character_id: id,
            account_name: format!("bot_{name}"),
            character_name: name.to_string(),
            level,
            class_id: 0,
            pvp: 0,
            exp: 0,
            sp: 0,
            adena,
            home_region: Some("human".to_string()),
            current_region: Some(town.to_ascii_lowercase()),
            spot_id: Some("test".to_string()),
            activity: activity.to_string(),
            phase: phase.to_string(),
            loc_x: 0,
            loc_y: 0,
            loc_z: 0,
            hp: 500.0,
            max_hp: 500.0,
            mp: 200.0,
            max_mp: 200.0,
            party_id: None,
            stats_json: "{}".to_string(),
            activity_started_at: Some(now_ms),
            next_resolve_at: Some(now_ms),
            last_resolved_at: Some(now_ms),
            updated_at: now_ms,
        }])
        .expect("upsert bot life state");
        BotState {
            id,
            account: format!("bot_{name}"),
            name: name.to_string(),
            class_id: 0,
            race: 0,
            sex: 0,
            level,
            exp: 0,
            sp: 0,
            adena,
            hp: 500.0,
            max_hp: 500.0,
            mp: 200.0,
            max_mp: 200.0,
            home_region: "human".to_string(),
            current_region: town.to_ascii_lowercase(),
            spot_id: "test".to_string(),
            spot_x: 0,
            spot_y: 0,
            spot_z: 0,
            mob_id: 0,
            mob_name: String::new(),
            mob_level: f64::from(level),
            mob_exp: 0.0,
            mob_sp: 0.0,
            mob_max_hp: 1.0,
            activity: activity.to_string(),
            phase: phase.to_string(),
            role: "fighter".to_string(),
            loc_x: 0,
            loc_y: 0,
            loc_z: 0,
            target_x: 0,
            target_y: 0,
            target_z: 0,
            kill_progress: 0.0,
            next_resolve_ms: now_ms,
            last_resolved_ms: now_ms,
            activity_started_ms: now_ms,
            clan_id: 0,
            karma: 0,
            party_id: None,
            dead: false,
            respawn_at_ms: 0,
            kills: 0,
            deaths: 0,
            town: town.to_string(),
            merchant_title: None,
            market_stock: None,
            market_revision: 0,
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
            ..super::super::living_world::tests::cold_progress_bot(1, 1., 1., 1.)
        }
    }

    fn make_castle(id: u32, name: &str, owner_clan_id: Option<i64>, treasury: i64) -> CastleState {
        CastleState {
            id,
            name: name.to_string(),
            starts_at: 0,
            ends_at: 0,
            active: false,
            owner_clan_id,
            attacker_clan_id: None,
            tax_percent: 5,
            treasury,
            registrations: Vec::new(),
            score: 0.0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            interval_ms: 0,
            lead_ms: 0,
            duration_ms: 0,
            route: None,
            route_requested: false,
        }
    }

    fn set_castle_finance(env: &TestEnv, castle_id: i64, treasury: i64) {
        let mut st = env.store.lock().expect("lock store");
        st.save_castle_finance(&[CastleFinanceUpdate {
            castle_id,
            tax_percent: 5,
            treasury,
        }])
        .expect("save castle finance");
    }

    fn give_item(env: &TestEnv, char_id: i64, self_id: u32, amount: i64) {
        let name = env
            .world
            .item_wire
            .get(&self_id)
            .map(|w| w.name.clone())
            .unwrap_or_else(|| format!("Item #{self_id}"));
        let mut st = env.store.lock().expect("lock store");
        st.add_item(
            char_id,
            AddItemSpec {
                self_id,
                name,
                amount,
                enchant: 0,
                slot: 0,
                stackable: true,
            },
        )
        .expect("add item");
    }

    fn item_total(env: &TestEnv, char_id: i64, self_id: u32) -> i64 {
        let st = env.store.lock().expect("lock store");
        st.character_by_id(char_id)
            .expect("char exists")
            .items
            .iter()
            .filter(|i| i.self_id == self_id)
            .map(|i| i.amount)
            .sum()
    }

    fn db_treasury(env: &TestEnv, castle_id: i64) -> i64 {
        let st = env.store.lock().expect("lock store");
        st.load_castle_finance()
            .expect("load finance")
            .into_iter()
            .find(|r| r.castle_id == castle_id)
            .map_or(0, |r| r.treasury)
    }

    fn find_rng_seed(
        bot_id: i64,
        seed_id: i32,
        want_sow_ok: bool,
        sow_chance: i32,
        want_harvest_ok: bool,
        harvest_chance: i32,
    ) -> u64 {
        for seed in 1u64..100_000 {
            let sow_ok = deterministic_roll_1_to_100(seed, bot_id, seed_id, 1) <= sow_chance;
            let harv_ok = deterministic_roll_1_to_100(seed, bot_id, seed_id, 2) <= harvest_chance;
            if sow_ok == want_sow_ok && harv_ok == want_harvest_ok {
                return seed;
            }
        }
        panic!("could not find deterministic rng seed for sow={want_sow_ok}/{sow_chance} harvest={want_harvest_ok}/{harvest_chance}");
    }

    fn create_clan_for(env: &TestEnv, name: &str, leader: &mut BotState) -> SimClan {
        let mut st = env.store.lock().expect("lock store");
        let rec = st.create_clan(name, leader.id).expect("create clan");
        leader.clan_id = rec.id;
        SimClan {
            id: rec.id,
            name: rec.name,
            level: 3,
            leader_id: leader.id,
            members: vec![leader.id],
            founded_at: 0,
            at_war_with: Vec::new(),
        }
    }

    fn enabled_cfg() -> SimulationConfig {
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = true;
        cfg.sieges.enabled = true;
        cfg
    }

    #[test]
    fn positive_leader_config_and_full_cold_hunter_cycle_conserves_adena_and_treasury() {
        let env = test_env("positive_cycle");
        let cfg = enabled_cfg();
        let initial_treasury = 500_000i64;
        set_castle_finance(&env, 1, initial_treasury);

        let mut leader = spawn_bot(
            &env,
            "LordGludio",
            40,
            100_000,
            "cold",
            "resting",
            "Gludio",
            OPEN_CONFIG_MS,
        );
        let clan = create_clan_for(&env, "GludioLords", &mut leader);
        let initial_hunter_adena = 50_000i64;
        let hunter = spawn_bot(
            &env,
            "HunterOne",
            10,
            initial_hunter_adena,
            "cold",
            "hunting",
            "Gludio",
            OPEN_CONFIG_MS,
        );
        let mut bots = vec![leader, hunter];
        let mut sieges = vec![make_castle(1, "Gludio", Some(clan.id), initial_treasury)];

        // Phase 1: owner leader configures and approves next period (period 1) during open window.
        let cfg_summary = tick_cold_manor(
            &env.world,
            &cfg,
            &env.store,
            &mut bots,
            &[clan.clone()],
            &mut sieges,
            0,
            OPEN_CONFIG_MS,
            42,
            ColdManorPolicy::default(),
        );
        assert_eq!(cfg_summary.castles_configured.len(), 1);
        let ev = &cfg_summary.castles_configured[0];
        assert!(ev.approved);
        assert!(ev.seeds_configured > 0);
        assert!(ev.crops_configured > 0);
        assert_eq!(sieges[0].treasury, initial_treasury);

        let (p1_prod, p1_proc, state_after_cfg) = {
            let st = env.store.lock().expect("lock store");
            (
                st.load_manor_production(1, 1).expect("load p1 prod"),
                st.load_manor_procure(1, 1).expect("load p1 proc"),
                st.load_manor_state(1)
                    .expect("load state")
                    .expect("state row"),
            )
        };
        assert!(state_after_cfg.approved);
        for row in &p1_prod {
            let base = item_price_for(&env.world, row.seed_id);
            assert!(
                manor_price_within_bounds(row.seed_price, base),
                "seed {} price {} out of bounds for base {}",
                row.seed_id,
                row.seed_price,
                base
            );
        }
        let mut total_crop_reserve = 0i64;
        for row in &p1_proc {
            let base = item_price_for(&env.world, row.crop_id);
            assert!(
                manor_price_within_bounds(row.price, base),
                "crop {} price {} out of bounds for base {}",
                row.crop_id,
                row.price,
                base
            );
            total_crop_reserve += row.start_buy * row.price;
        }
        assert!(total_crop_reserve <= initial_treasury);

        // Pick a configured seed that is both procured in p1_proc with enough payout for a
        // base single-seed harvest AND is the cheapest configured seed at its level
        // (matching buy_seed_for_bot's deterministic tie-break).
        let gludio_def = env.world.manor_castle_by_id(1).expect("gludio manor");
        let target_seed = p1_prod
            .iter()
            .filter_map(|r| {
                let s = seed_by_id(r.seed_id)?;
                let def = gludio_def.seed_by_id(s.seed_id)?;
                let proc_row = p1_proc.iter().find(|c| c.crop_id == s.crop_id)?;
                let (_, reward_price) = resolve_reward_spec(&env.world, def, proc_row.reward_type)?;
                let base_yield = harvest_items(s.seed_id, s.level, &[])?.amount;
                let sellable = i64::from(base_yield).min(proc_row.start_buy);
                if sellable.saturating_mul(proc_row.price) < reward_price {
                    return None;
                }
                let cheapest_at_level = p1_prod
                    .iter()
                    .filter(|other| seed_by_id(other.seed_id).is_some_and(|os| os.level == s.level))
                    .min_by_key(|other| (other.seed_price, other.seed_id))?;
                (cheapest_at_level.seed_id == r.seed_id).then_some(s)
            })
            .next()
            .expect("configured procured seed that is cheapest at its level");
        {
            let mut st = env.store.lock().expect("lock store");
            st.save_manor_state(&ManorStateRow {
                castle_id: 1,
                next_turnover_ms: TURNOVER_DAY2_MS,
                last_turnover_ms: 0,
                approved: true,
                reserved_budget: 0,
                spent_budget: 0,
            })
            .expect("set turnover due");
            let turned = st
                .manor_run_turnover(
                    1,
                    Some(clan.id),
                    TURNOVER_DAY2_MS,
                    TURNOVER_DAY2_MS + 86_400_000,
                    &HashMap::new(),
                )
                .expect("run turnover");
            assert!(turned.ran);
        }

        // Match hunter level to the rolled seed so sow & harvest both pass deterministically.
        bots[1].level = target_seed.level;
        bots[1].mob_level = f64::from(target_seed.level);
        let hunter_id = bots[1].id;
        let rng_seed = find_rng_seed(
            hunter_id,
            target_seed.seed_id,
            true,
            sow_success_chance(target_seed.seed_id, target_seed.level, target_seed.level),
            true,
            harvest_success_chance(target_seed.level, target_seed.level),
        );

        let hunt_summary = tick_cold_manor(
            &env.world,
            &cfg,
            &env.store,
            &mut bots,
            &[clan],
            &mut sieges,
            1,
            CLOSED_CONFIG_MS,
            rng_seed,
            ColdManorPolicy {
                max_seed_level_gap: 0,
                ..ColdManorPolicy::default()
            },
        );
        assert_eq!(hunt_summary.seed_buys.len(), 1);
        assert_eq!(hunt_summary.harvests.len(), 1);
        assert_eq!(hunt_summary.crop_sales.len(), 1);
        let buy = &hunt_summary.seed_buys[0];
        let harvest = &hunt_summary.harvests[0];
        let sell = &hunt_summary.crop_sales[0];

        assert!(!sell.cross_territory);
        assert_eq!(sell.commission, 0);
        assert_eq!(
            bots[1].adena,
            initial_hunter_adena - buy.cost - sell.commission
        );
        assert_eq!(sieges[0].treasury, initial_treasury + buy.cost - sell.cost);
        assert_eq!(db_treasury(&env, 1), sieges[0].treasury);
        assert!(sell.cost > 0 && sell.reward_amount > 0);
        assert_eq!(
            bots[1].adena + sieges[0].treasury + sell.commission,
            initial_hunter_adena + initial_treasury - sell.cost
        );
        assert_eq!(item_total(&env, hunter_id, ADENA_ITEM_ID), 0);
        assert_eq!(item_total(&env, hunter_id, buy.seed_id as u32), 0);
        assert_eq!(
            item_total(&env, hunter_id, harvest.crop_id as u32),
            harvest.amount - sell.amount
        );
        assert_eq!(
            item_total(&env, hunter_id, sell.reward_item_id),
            sell.reward_amount
        );

        let st = env.store.lock().expect("lock store");
        let p0_prod = st.load_manor_production(1, 0).expect("load p0 prod");
        let prod_after = p0_prod.iter().find(|r| r.seed_id == buy.seed_id).unwrap();
        assert_eq!(
            prod_after.can_produce,
            prod_after.start_produce - buy.amount
        );
        let p0_proc = st.load_manor_procure(1, 0).expect("load p0 proc");
        let proc_after = p0_proc.iter().find(|r| r.crop_id == sell.crop_id).unwrap();
        assert_eq!(proc_after.can_buy, proc_after.start_buy - sell.amount);
    }

    #[test]
    fn cross_territory_sale_debits_exact_commission_and_conserves_treasury() {
        let env = test_env("cross_territory");
        let cfg = enabled_cfg();
        let initial_treasury = 100_000i64;
        set_castle_finance(&env, 1, initial_treasury);
        set_castle_finance(&env, 2, 0);

        let gludio_def = env.world.manor_castle_by_id(1).expect("gludio manor");
        let dion_def = env.world.manor_castle_by_id(2).expect("dion manor");
        let shared = gludio_def
            .seeds
            .iter()
            .find(|s| {
                seed_by_id(s.seed_id).is_some_and(|m| !m.alternative)
                    && dion_def.crop_by_id(s.crop_id).is_some()
                    && resolve_reward_spec(&env.world, s, 1).is_some_and(|(_, p)| p <= 1_000)
            })
            .expect("shared crop between gludio and dion");

        let seed_meta = seed_by_id(shared.seed_id).unwrap();
        let crop_price = 100i64;
        {
            let mut st = env.store.lock().expect("lock store");
            st.upsert_manor_procure(&ManorProcureRow {
                castle_id: 1,
                crop_id: shared.crop_id,
                can_buy: 20,
                start_buy: 20,
                price: crop_price,
                reward_type: 1,
                period: 0,
            })
            .expect("seed gludio procure");
        }

        let initial_adena = 20_000i64;
        let mut hunter = spawn_bot(
            &env,
            "DionFarmer",
            seed_meta.level,
            initial_adena,
            "cold",
            "hunting",
            "Dion",
            CLOSED_CONFIG_MS,
        );
        give_item(&env, hunter.id, shared.crop_id as u32, 10);

        let mut bots = vec![hunter.clone()];
        let mut sieges = vec![
            make_castle(1, "Gludio", None, initial_treasury),
            make_castle(2, "Dion", None, 0),
        ];
        let summary = tick_cold_manor(
            &env.world,
            &cfg,
            &env.store,
            &mut bots,
            &[],
            &mut sieges,
            0,
            CLOSED_CONFIG_MS,
            7,
            ColdManorPolicy::default(),
        );
        hunter = bots.remove(0);
        assert_eq!(summary.crop_sales.len(), 1);
        let sell = &summary.crop_sales[0];
        assert!(sell.cross_territory);
        assert_eq!(sell.castle_id, 1);
        assert_eq!(sell.cost, 10 * crop_price);
        assert_eq!(
            sell.commission,
            (sell.cost * MANOR_CROSS_TERRITORY_FEE_PCT) / 100
        );
        assert_eq!(hunter.adena, initial_adena - sell.commission);
        assert_eq!(sieges[0].treasury, initial_treasury - sell.cost);
        assert_eq!(db_treasury(&env, 1), initial_treasury - sell.cost);
        assert_eq!(item_total(&env, hunter.id, ADENA_ITEM_ID), 0);
        assert_eq!(item_total(&env, hunter.id, shared.crop_id as u32), 0);
    }

    #[test]
    fn closed_config_window_and_lockout_windows_block_actions() {
        let env = test_env("windows");
        let cfg = enabled_cfg();
        set_castle_finance(&env, 1, 200_000);

        let mut leader = spawn_bot(
            &env,
            "LordWindow",
            40,
            50_000,
            "cold",
            "resting",
            "Gludio",
            CLOSED_CONFIG_MS,
        );
        let clan = create_clan_for(&env, "WindowClan", &mut leader);
        let hunter = spawn_bot(
            &env,
            "HunterWindow",
            10,
            50_000,
            "cold",
            "hunting",
            "Gludio",
            CLOSED_CONFIG_MS,
        );
        {
            let mut st = env.store.lock().expect("lock store");
            st.upsert_manor_production(&ManorProductionRow {
                castle_id: 1,
                seed_id: 5016,
                can_produce: 10,
                start_produce: 10,
                seed_price: 50,
                period: 0,
            })
            .expect("seed production");
        }
        let mut bots = vec![leader, hunter];
        let mut sieges = vec![make_castle(1, "Gludio", Some(clan.id), 200_000)];

        let closed = tick_cold_manor(
            &env.world,
            &cfg,
            &env.store,
            &mut bots,
            &[clan.clone()],
            &mut sieges,
            0,
            CLOSED_CONFIG_MS,
            1,
            ColdManorPolicy {
                max_bots_per_review: 0,
                ..ColdManorPolicy::default()
            },
        );
        assert!(closed.castles_configured.is_empty());
        assert_eq!(closed.castles_skipped_window, 1);

        for lockout_ms in [LOCKOUT_EVENING_MS, LOCKOUT_MORNING_MS] {
            let locked = tick_cold_manor(
                &env.world,
                &cfg,
                &env.store,
                &mut bots,
                &[clan.clone()],
                &mut sieges,
                0,
                lockout_ms,
                1,
                ColdManorPolicy::default(),
            );
            assert!(locked.skipped_lockout);
            assert!(locked.castles_configured.is_empty());
            assert!(locked.seed_buys.is_empty());
            assert!(locked.harvests.is_empty());
            assert!(locked.crop_sales.is_empty());
        }
    }

    #[test]
    fn skips_unowned_castles_non_leaders_and_ineligible_bots() {
        let env = test_env("eligibility");
        let cfg = enabled_cfg();
        set_castle_finance(&env, 1, 200_000);
        set_castle_finance(&env, 2, 200_000);
        {
            let mut st = env.store.lock().expect("lock store");
            st.upsert_manor_production(&ManorProductionRow {
                castle_id: 1,
                seed_id: 5016,
                can_produce: 20,
                start_produce: 20,
                seed_price: 50,
                period: 0,
            })
            .expect("seed production");
        }

        let mut real_leader = spawn_bot(
            &env,
            "RealLord",
            40,
            50_000,
            "hot",
            "resting",
            "Gludio",
            OPEN_CONFIG_MS,
        );
        let clan = create_clan_for(&env, "OwnedClan", &mut real_leader);
        let mut member = spawn_bot(
            &env,
            "MemberBot",
            40,
            50_000,
            "cold",
            "hunting",
            "Gludio",
            OPEN_CONFIG_MS,
        );
        member.clan_id = clan.id;

        let mut dead = spawn_bot(
            &env,
            "DeadBot",
            10,
            50_000,
            "cold",
            "hunting",
            "Gludio",
            OPEN_CONFIG_MS,
        );
        dead.dead = true;
        let hot = spawn_bot(
            &env,
            "HotBot",
            10,
            50_000,
            "hot",
            "hunting",
            "Gludio",
            OPEN_CONFIG_MS,
        );
        let merchant = spawn_bot(
            &env,
            "MerchBot",
            10,
            50_000,
            "cold",
            "merchant",
            "Gludio",
            OPEN_CONFIG_MS,
        );
        let siege = spawn_bot(
            &env,
            "SiegeBot",
            10,
            50_000,
            "cold",
            "siege",
            "Gludio",
            OPEN_CONFIG_MS,
        );
        let siege_def = spawn_bot(
            &env,
            "DefBot",
            10,
            50_000,
            "cold",
            "siege_defend",
            "Gludio",
            OPEN_CONFIG_MS,
        );
        let companion = spawn_bot(
            &env,
            "CompBot",
            10,
            50_000,
            "cold",
            "party_companion",
            "Gludio",
            OPEN_CONFIG_MS,
        );
        let crafting = spawn_bot(
            &env,
            "CraftBot",
            10,
            50_000,
            "cold",
            "crafting",
            "Gludio",
            OPEN_CONFIG_MS,
        );
        let mut raid_obs = spawn_bot(
            &env,
            "RaidBot",
            10,
            50_000,
            "cold",
            "hunting",
            "Gludio",
            OPEN_CONFIG_MS,
        );
        raid_obs.observing_raid = Some(12001);
        let mut seated = spawn_bot(
            &env,
            "SeatedBot",
            10,
            50_000,
            "cold",
            "hunting",
            "Gludio",
            OPEN_CONFIG_MS,
        );
        seated.afk_shop = Some(AfkBotShop {
            city: None,
            shop_id: 1,
            store_type: 1,
            title: "Shop".to_string(),
            package_sale: false,
            escrow_adena: 0,
            revision: 1,
            lines: Vec::new(),
        });
        let mut zero_hp = spawn_bot(
            &env,
            "ZeroHpBot",
            10,
            50_000,
            "cold",
            "hunting",
            "Gludio",
            OPEN_CONFIG_MS,
        );
        zero_hp.hp = 0.0;

        let mut bots = vec![
            real_leader,
            dead,
            hot,
            merchant,
            siege,
            siege_def,
            companion,
            crafting,
            raid_obs,
            seated,
            zero_hp,
        ];
        // Test non-leader clan snapshot pointing at member while DB leader is real_leader.
        let mut forged_clan = clan;
        forged_clan.leader_id = member.id;
        bots.push(member);
        // Make member ineligible as hunter for this assertion so we isolate leader rejection.
        bots.last_mut().unwrap().activity = "resting".to_string();

        let mut sieges = vec![
            make_castle(1, "Gludio", Some(forged_clan.id), 200_000),
            make_castle(2, "Dion", None, 200_000),
        ];
        let summary = tick_cold_manor(
            &env.world,
            &cfg,
            &env.store,
            &mut bots,
            &[forged_clan],
            &mut sieges,
            0,
            OPEN_CONFIG_MS,
            1,
            ColdManorPolicy::default(),
        );
        assert!(summary.castles_configured.is_empty());
        assert_eq!(summary.castles_skipped_owner, 1);
        assert_eq!(summary.castles_skipped_leader, 1);
        assert_eq!(summary.eligible_bots, 0);
        assert!(summary.seed_buys.is_empty());
        assert!(summary.harvests.is_empty());
        assert!(summary.crop_sales.is_empty());
    }

    #[test]
    fn insufficient_adena_depleted_limits_and_price_bounds_never_mint_or_drift() {
        let env = test_env("bounds_and_limits");
        let cfg = enabled_cfg();
        set_castle_finance(&env, 1, 50);

        let base_seed_price = item_price_for(&env.world, 5016);
        assert!(manor_price_within_bounds(base_seed_price, base_seed_price));
        assert!(!manor_price_within_bounds(0, base_seed_price));
        assert!(!manor_price_within_bounds(
            base_seed_price * 11,
            base_seed_price
        ));
        assert_eq!(bounded_manor_price(&env.world, 999_999_999), None);

        {
            let mut st = env.store.lock().expect("lock store");
            st.upsert_manor_production(&ManorProductionRow {
                castle_id: 1,
                seed_id: 5016,
                can_produce: 5,
                start_produce: 5,
                seed_price: 500,
                period: 0,
            })
            .expect("seed production");
            st.upsert_manor_procure(&ManorProcureRow {
                castle_id: 1,
                crop_id: 5073,
                can_buy: 0,
                start_buy: 5,
                price: 100,
                reward_type: 1,
                period: 0,
            })
            .expect("seed depleted procure");
        }

        let poor = spawn_bot(
            &env,
            "PoorBot",
            10,
            1_200,
            "cold",
            "hunting",
            "Gludio",
            CLOSED_CONFIG_MS,
        );
        give_item(&env, poor.id, 5073, 4);
        let mut bots = vec![poor];
        let mut sieges = vec![make_castle(1, "Gludio", None, 50)];

        let summary = tick_cold_manor(
            &env.world,
            &cfg,
            &env.store,
            &mut bots,
            &[],
            &mut sieges,
            0,
            CLOSED_CONFIG_MS,
            5,
            ColdManorPolicy::default(),
        );
        assert_eq!(summary.rejected_buys, 1);
        assert_eq!(summary.rejected_sales, 1);
        assert!(summary.seed_buys.is_empty());
        assert!(summary.crop_sales.is_empty());
        assert_eq!(bots[0].adena, 1_200);
        assert_eq!(sieges[0].treasury, 50);
        assert_eq!(db_treasury(&env, 1), 50);
        assert_eq!(item_total(&env, bots[0].id, 5073), 4);
        assert_eq!(item_total(&env, bots[0].id, ADENA_ITEM_ID), 0);

        // Now deplete seed production and raise procure limit, but keep treasury < crop price.
        {
            let mut st = env.store.lock().expect("lock store");
            st.upsert_manor_production(&ManorProductionRow {
                castle_id: 1,
                seed_id: 5016,
                can_produce: 0,
                start_produce: 5,
                seed_price: 500,
                period: 0,
            })
            .expect("deplete production");
            st.upsert_manor_procure(&ManorProcureRow {
                castle_id: 1,
                crop_id: 5073,
                can_buy: 10,
                start_buy: 10,
                price: 100,
                reward_type: 1,
                period: 0,
            })
            .expect("restock procure");
        }
        bots[0].adena = 50_000;
        let summary2 = tick_cold_manor(
            &env.world,
            &cfg,
            &env.store,
            &mut bots,
            &[],
            &mut sieges,
            0,
            CLOSED_CONFIG_MS,
            5,
            ColdManorPolicy::default(),
        );
        assert!(summary2.seed_buys.is_empty());
        assert!(summary2.crop_sales.is_empty());
        assert_eq!(summary2.rejected_sales, 1);
        assert_eq!(bots[0].adena, 50_000);
        assert_eq!(sieges[0].treasury, 50);
        assert_eq!(db_treasury(&env, 1), 50);
        assert_eq!(item_total(&env, bots[0].id, 5073), 4);
    }

    #[test]
    fn failed_sow_and_failed_harvest_still_consume_seed_without_awarding_crop() {
        let env = test_env("sow_harvest_fail");
        let cfg = enabled_cfg();
        let seed_meta = seed_by_id(5016).expect("seed 5016");

        // Sub-case 1: sow fails (roll > sow_chance).
        let bot1 = spawn_bot(
            &env,
            "SowFail",
            seed_meta.level,
            5_000,
            "cold",
            "hunting",
            "Gludio",
            CLOSED_CONFIG_MS,
        );
        give_item(&env, bot1.id, seed_meta.seed_id as u32, 1);
        let sow_fail_seed = find_rng_seed(
            bot1.id,
            seed_meta.seed_id,
            false,
            sow_success_chance(seed_meta.seed_id, seed_meta.level, seed_meta.level),
            true,
            100,
        );
        let mut bots = vec![bot1];
        let mut sieges = vec![make_castle(1, "Gludio", None, 0)];
        let s1 = tick_cold_manor(
            &env.world,
            &cfg,
            &env.store,
            &mut bots,
            &[],
            &mut sieges,
            0,
            CLOSED_CONFIG_MS,
            sow_fail_seed,
            ColdManorPolicy::default(),
        );
        assert_eq!(s1.sow_failures, 1);
        assert!(s1.harvests.is_empty());
        assert_eq!(item_total(&env, bots[0].id, seed_meta.seed_id as u32), 0);
        assert_eq!(item_total(&env, bots[0].id, seed_meta.crop_id as u32), 0);

        // Sub-case 2: sow succeeds, harvest fails (mob level 6 above bot gives 95% harvest chance).
        let mut bot2 = spawn_bot(
            &env,
            "HarvFail",
            seed_meta.level,
            5_000,
            "cold",
            "hunting",
            "Gludio",
            CLOSED_CONFIG_MS,
        );
        let target_lvl = seed_meta.level + 6;
        bot2.mob_level = f64::from(target_lvl);
        give_item(&env, bot2.id, seed_meta.seed_id as u32, 1);
        let harv_fail_seed = find_rng_seed(
            bot2.id,
            seed_meta.seed_id,
            true,
            sow_success_chance(seed_meta.seed_id, seed_meta.level, target_lvl),
            false,
            harvest_success_chance(seed_meta.level, target_lvl),
        );
        let mut bots2 = vec![bot2];
        let s2 = tick_cold_manor(
            &env.world,
            &cfg,
            &env.store,
            &mut bots2,
            &[],
            &mut sieges,
            0,
            CLOSED_CONFIG_MS,
            harv_fail_seed,
            ColdManorPolicy::default(),
        );
        assert_eq!(s2.harvest_failures, 1);
        assert!(s2.harvests.is_empty());
        assert_eq!(item_total(&env, bots2[0].id, seed_meta.seed_id as u32), 0);
        assert_eq!(item_total(&env, bots2[0].id, seed_meta.crop_id as u32), 0);
    }

    #[test]
    fn cursor_bounds_work_and_disabled_flags_skip_entirely() {
        let env = test_env("cursor_and_flags");
        let mut bots: Vec<BotState> = (0..5)
            .map(|i| {
                spawn_bot(
                    &env,
                    &format!("CurBot{i}"),
                    10,
                    10_000,
                    "cold",
                    "hunting",
                    "Gludio",
                    CLOSED_CONFIG_MS,
                )
            })
            .collect();
        let mut sieges = vec![make_castle(1, "Gludio", None, 0)];

        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = false;
        let off_pop = tick_cold_manor(
            &env.world,
            &cfg,
            &env.store,
            &mut bots,
            &[],
            &mut sieges,
            0,
            CLOSED_CONFIG_MS,
            1,
            ColdManorPolicy::default(),
        );
        assert_eq!(off_pop.scanned_bots, 0);

        cfg.bot_population.enabled = true;
        cfg.sieges.enabled = false;
        let off_siege = tick_cold_manor(
            &env.world,
            &cfg,
            &env.store,
            &mut bots,
            &[],
            &mut sieges,
            0,
            CLOSED_CONFIG_MS,
            1,
            ColdManorPolicy::default(),
        );
        assert_eq!(off_siege.scanned_bots, 0);

        cfg.sieges.enabled = true;
        let policy = ColdManorPolicy {
            max_bots_per_review: 2,
            ..ColdManorPolicy::default()
        };
        let p1 = tick_cold_manor(
            &env.world,
            &cfg,
            &env.store,
            &mut bots,
            &[],
            &mut sieges,
            0,
            CLOSED_CONFIG_MS,
            1,
            policy,
        );
        assert_eq!((p1.scanned_bots, p1.next_cursor), (2, 2));
        let p2 = tick_cold_manor(
            &env.world,
            &cfg,
            &env.store,
            &mut bots,
            &[],
            &mut sieges,
            p1.next_cursor,
            CLOSED_CONFIG_MS,
            1,
            policy,
        );
        assert_eq!((p2.scanned_bots, p2.next_cursor), (2, 4));
        let p3 = tick_cold_manor(
            &env.world,
            &cfg,
            &env.store,
            &mut bots,
            &[],
            &mut sieges,
            p2.next_cursor,
            CLOSED_CONFIG_MS,
            1,
            policy,
        );
        assert_eq!((p3.scanned_bots, p3.next_cursor), (2, 1));
    }

    #[test]
    fn cold_manor_leader_and_hunter_exclude_olympiad_activity() {
        let env = test_env("olympiad_excl");
        let mut bot = spawn_bot(&env, "OlyManor", 40, 100_000, "cold", "hunting", "Giran", CLOSED_CONFIG_MS);
        bot.clan_id = 7;
        assert!(is_bot_cold_manor_hunter_eligible(&bot));
        assert!(is_bot_cold_manor_leader_eligible(&bot, 7));
        bot.activity = "olympiad".to_string();
        assert!(!is_bot_cold_manor_hunter_eligible(&bot));
        assert!(!is_bot_cold_manor_leader_eligible(&bot, 7));
    }
}
