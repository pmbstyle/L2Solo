//! Layer 2 autonomous Grand Boss raids:
//! - Open-world Grand Bosses: Queen Ant `12001`, Core `12052`, Orfen `12169`.
//! - Key-gated Grand Bosses: Baium `12372` (`Blooded Fabric 4295` per member)
//!   and Zaken `12374` (`Devil_006 21240006` midnight door + daytime `1x` regen
//!   window, honoring `20x` night HP regen).
//! - Alliance-scale Grand Bosses Antharas `12211` (13.09M HP, 793 HP/s regen)
//!   and Valakas `12899` (16.66M HP, 952 HP/s regen) stay explicitly gated and
//!   skipped until multi-party alliance command-channel raids are modeled.
//!
//! Tracked in TON14/L2Solo#289.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use l2_bot_ops_core::bot_roles::{ActorRoleInput, infer_role};
use l2_cold_world_core::rates::{
    RateProfile, deep_blue_highest_level, reward_group_roll, roll_drop_amount, select_drop_item,
};
use l2_cold_world_core::rewards::{
    c4_scale_kill_reward_trunc, calc_strong_type_kill_rewards, mob_experience_rewards,
};
use l2_cold_world_core::rng::{ColdRng, FastRng};
use l2_world_data::ADENA_ITEM_ID;

use crate::data_loader::LoadedWorldData;
use crate::game_server::SimulationConfig;
use crate::game_server::kill_rewards::{dropped_item_meta, reward_rate_profile};
use crate::game_server::npc_world::{
    KeyGatedGrandBossSnapshot, OpenWorldGrandBossKill, OpenWorldGrandBossSnapshot,
    is_open_world_grand_boss, is_raidable_key_gated_grand_boss,
};
use l2_world_data::spawn::{BAIUM_SELF_ID, ZAKEN_SELF_ID};
use crate::persistence::{AddItemSpec, ItemOwnershipSnapshot, WorldStore};
use crate::warehouse_limits::inventory_capacity;

use super::living_world::{
    BotState, SimParty, is_non_hunting_town_activity, is_seated_bot, resolve_bot_exp_award,
    resolve_profession_class,
};

/// Default interval between autonomous open-world Grand Boss reviews (ms).
pub(super) const COLD_EPIC_REVIEW_INTERVAL_MS: i64 = 30_000;
/// Maximum level above the Grand Boss eligible for raids and C4 drops.
pub(super) const C4_MAX_LEVEL_OVER_BOSS: i32 = 8;
/// Default minimum party size required to attempt an open-world Grand Boss.
pub(super) const DEFAULT_MIN_PARTY_SIZE: usize = 4;
/// Default maximum levels below the Grand Boss permitted in a raid party.
pub(super) const DEFAULT_MAX_LEVEL_UNDER_BOSS: i32 = 10;
/// Default minimum HP ratio required to start a raid.
pub(super) const DEFAULT_MIN_HP_RATIO: f64 = 0.70;
/// Default minimum MP ratio required to start a raid.
pub(super) const DEFAULT_MIN_MP_RATIO: f64 = 0.40;
/// Default minimum aggregate DPS ratio against `max_hp / POWER_HORIZON_SEC`.
pub(super) const DEFAULT_MIN_POWER_RATIO: f64 = 1.0;
/// Reference fight horizon (seconds) used for aggregate party power gating.
/// Calibrated so 4-6 member on-level parties can attempt all three real-HP
/// open-world Grand Bosses (Queen Ant 229,898 HP, Core 162,561 HP, Orfen 325,124 HP)
/// within the 10-minute `DEFAULT_MAX_FIGHT_MS` ceiling.
const POWER_HORIZON_SEC: f64 = 600.0;
/// Default minimum fight duration (ms); fights never instant-kill on tick 0.
pub(super) const DEFAULT_MIN_FIGHT_MS: i64 = 15_000;
/// Default maximum fight duration (ms).
pub(super) const DEFAULT_MAX_FIGHT_MS: i64 = 600_000;
/// Default cap on concurrent open-world Grand Boss fights (one per boss).
pub(super) const DEFAULT_MAX_CONCURRENT_FIGHTS: usize = 3;
/// Expand Inventory passive skill id (`persistence::tx_inventory_slot_limit`).
const SKILL_EXPAND_INVENTORY: u32 = 1372;
/// Canonical C4 Baium lair entry key consumed per participant at Angelic Vortex (`12571`).
/// Public ref: https://l2hub.info/c4/items/4295
pub(super) const BLOODED_FABRIC_ITEM_ID: u32 = 4_295;
/// Minimum raid-group size required to attempt Baium (`12372`) or Zaken (`12374`).
pub(super) const KEY_GATED_MIN_PARTY_SIZE: usize = 7;
/// Maximum C4 party / raid-squad size assembled for key-gated Grand Bosses.
pub(super) const KEY_GATED_MAX_PARTY_SIZE: usize = 9;
/// Minimum character level required for Q348 (`An Arrogant Search`, Blooded Fabric `4295`).
/// Public ref: https://l2hub.info/c4/quests/348
pub(super) const Q348_MIN_LEVEL: i32 = 60;
/// Cooldown (ms) before a bot that earned `Blooded Fabric (4295)` via autonomous
/// cold Q348 may repeat the quest (6 real hours).
pub(super) const Q348_COOLDOWN_MS: i64 = 6 * 3_600_000;
/// Maximum autonomous cold Q348 completions executed per review tick.
pub(super) const Q348_MAX_PER_REVIEW: usize = 2;
/// Reference fight horizon (seconds) used for key-gated regen-aware DPS gating.
/// - Baium (`790,857` HP, `222.9 HP/s` regen): requires `1,101.7` DPS (7+ Lv75
///   fighters clear in ~`562s`, 9 in ~`422s`; 4-6 member squads rejected).
/// - Zaken day (`858,518` HP, `266.6 HP/s` regen): requires `1,220.5` DPS (7+ Lv60
///   fighters clear in ~`818s`, 9 in ~`602s`; 4-6 member squads rejected).
/// - Zaken night (`858,518` HP, `5,331.2 HP/s` regen): requires `6,285.1` DPS;
///   a single 9-man party waits inside the ship until `05:00` daybreak.
/// - Antharas (`13,090,000` HP, `793.3 HP/s` regen): requires `15,337.8` DPS over
///   `900s` (`4,429.4` DPS over `3600s`), skipped until alliance raids exist.
/// - Valakas (`16,660,000` HP, `952.0 HP/s` regen): requires `19,463.1` DPS over
///   `900s` (`5,579.8` DPS over `3600s`), skipped until alliance raids exist.
pub(super) const KEY_GATED_POWER_HORIZON_SEC: f64 = 900.0;
/// Maximum active combat duration (ms) for key-gated Baium/Zaken fights (15 min).
pub(super) const KEY_GATED_MAX_FIGHT_MS: i64 = 900_000;
/// Maximum time (ms) a Zaken raid party may wait inside the ship after midnight
/// entry for daytime `1x` HP regen (`00:00..05:00` game time = 50 real min + margin).
pub(super) const KEY_GATED_MAX_NIGHT_WAIT_MS: i64 = 3_600_000;
/// Cap on concurrent autonomous key-gated Grand Boss fights (Baium + Zaken).
pub(super) const KEY_GATED_MAX_CONCURRENT_FIGHTS: usize = 2;

/// Tuning policy for autonomous open-world Grand Boss raids.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ColdEpicPolicy {
    pub min_party_size: usize,
    pub max_level_over_boss: i32,
    pub max_level_under_boss: i32,
    pub min_hp_ratio: f64,
    pub min_mp_ratio: f64,
    pub min_power_ratio: f64,
    pub min_fight_ms: i64,
    pub max_fight_ms: i64,
    pub max_concurrent_fights: usize,
}

impl Default for ColdEpicPolicy {
    fn default() -> Self {
        Self {
            min_party_size: DEFAULT_MIN_PARTY_SIZE,
            max_level_over_boss: C4_MAX_LEVEL_OVER_BOSS,
            max_level_under_boss: DEFAULT_MAX_LEVEL_UNDER_BOSS,
            min_hp_ratio: DEFAULT_MIN_HP_RATIO,
            min_mp_ratio: DEFAULT_MIN_MP_RATIO,
            min_power_ratio: DEFAULT_MIN_POWER_RATIO,
            min_fight_ms: DEFAULT_MIN_FIGHT_MS,
            max_fight_ms: DEFAULT_MAX_FIGHT_MS,
            max_concurrent_fights: DEFAULT_MAX_CONCURRENT_FIGHTS,
        }
    }
}

/// Active autonomous raid against one live open-world Grand Boss instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ColdEpicFight {
    pub boss_npc_id: u32,
    pub boss_self_id: u32,
    pub boss_level: i32,
    pub party_id: String,
    pub members: Vec<i64>,
    pub started_at_ms: i64,
    pub finish_at_ms: i64,
}

/// Active autonomous raid against one live key-gated Grand Boss (`Baium 12372`
/// or `Zaken 12374`). For Zaken entered during the `00:00..00:12` midnight door
/// window, `finish_at_ms` stays `None` while night `20x` HP regen exceeds party
/// DPS, then arms once daytime `1x` regen begins (or if alliance DPS overpowers
/// night regen directly).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct KeyGatedEpicFight {
    pub boss_npc_id: u32,
    pub boss_self_id: u32,
    pub boss_level: i32,
    pub party_id: String,
    pub source_party_ids: Vec<String>,
    pub members: Vec<i64>,
    pub entered_lair: bool,
    pub started_at_ms: i64,
    pub finish_at_ms: Option<i64>,
}

/// Persistent in-memory state owned by the living-world runtime for cold epics.
#[derive(Clone, Debug, Default)]
pub(super) struct ColdEpicState {
    pub policy: ColdEpicPolicy,
    pub active_fights: Vec<ColdEpicFight>,
    pub active_key_gated_fights: Vec<KeyGatedEpicFight>,
    /// Failed `raid_boss_state` upserts awaiting retry: `self_id -> (respawn_at_ms, updated_at_ms)`.
    pub pending_rb_saves: HashMap<u32, (i64, i64)>,
    /// Per-bot cooldown deadlines (epoch ms) for autonomous cold Q348 (`Blooded Fabric 4295`).
    pub q348_cooldown_until_ms: HashMap<i64, i64>,
    pub q348_cursor: usize,
    pub next_review_ms: i64,
    pub rng_seq: u64,
}

/// Per-tick telemetry returned by [`tick_key_gated_epics`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct KeyGatedEpicSummary {
    pub fights_started: usize,
    pub fights_aborted: usize,
    pub fights_waiting_day: usize,
    pub kills_completed: usize,
    pub race_aborts: usize,
    pub fabrics_consumed: usize,
    pub skipped_alliance_epics: usize,
    pub items_awarded: usize,
    pub adena_awarded: i64,
    pub pending_rb_saves_remaining: usize,
    /// `(bot_id, item_id, amount)` entries committed this tick (includes Adena `57` reconciled to wallet).
    pub awarded_drops: Vec<(i64, u32, i64)>,
}

/// Per-tick telemetry returned by [`tick_cold_epics`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ColdEpicSummary {
    pub fights_started: usize,
    pub fights_aborted: usize,
    pub kills_completed: usize,
    pub race_aborts: usize,
    pub items_awarded: usize,
    pub adena_awarded: i64,
    pub pending_rb_saves_remaining: usize,
    /// `(bot_id, item_id, amount)` entries committed this tick (includes Adena `57` reconciled to wallet).
    pub awarded_drops: Vec<(i64, u32, i64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RolledEpicDrop {
    item_id: u32,
    amount: i64,
}

struct RecipientInventorySlotState {
    bot_id: i64,
    capacity: usize,
    used_slots: usize,
    stackable_amounts: HashMap<u32, i64>,
}

impl RecipientInventorySlotState {
    fn can_fit(&self, item_id: u32, amount: i64, stackable: bool) -> bool {
        if amount <= 0 || amount > i64::from(i32::MAX) {
            return false;
        }
        if stackable {
            if let Some(&existing) = self.stackable_amounts.get(&item_id) {
                return existing
                    .checked_add(amount)
                    .is_some_and(|sum| sum <= i64::from(i32::MAX));
            }
            self.used_slots < self.capacity
        } else {
            let add_slots = usize::try_from(amount).unwrap_or(usize::MAX);
            add_slots <= 148 && self.used_slots.saturating_add(add_slots) <= self.capacity
        }
    }

    fn record_award(&mut self, item_id: u32, amount: i64, stackable: bool) {
        if stackable {
            if let Some(existing) = self.stackable_amounts.get_mut(&item_id) {
                *existing = existing.saturating_add(amount);
            } else {
                self.used_slots = self.used_slots.saturating_add(1);
                self.stackable_amounts.insert(item_id, amount);
            }
        } else {
            let add_slots = usize::try_from(amount).unwrap_or(0);
            self.used_slots = self.used_slots.saturating_add(add_slots);
        }
    }
}

#[inline]
fn is_siege_activity(activity: &str) -> bool {
    matches!(activity, "siege" | "siege_defend")
}

#[inline]
fn estimated_bot_dps(level: i32, role: &str) -> f64 {
    let lv = f64::from(level.max(1));
    let mult = match role {
        "mage" | "buffer" | "healer" => 0.85,
        "dagger" | "archer" => 1.15,
        _ => 1.0,
    };
    (8.0 + lv * 3.0) * mult
}

#[inline]
fn is_boss_snapshot_engaged(snap: &OpenWorldGrandBossSnapshot) -> bool {
    snap.engaged
        || !snap.hp.is_finite()
        || !snap.max_hp.is_finite()
        || (snap.max_hp > 0.0 && snap.hp + 1.0 < snap.max_hp)
}

#[inline]
fn required_party_dps(boss_max_hp: f64, policy: &ColdEpicPolicy) -> f64 {
    let ratio = if policy.min_power_ratio.is_finite() && policy.min_power_ratio > 0.0 {
        policy.min_power_ratio
    } else {
        DEFAULT_MIN_POWER_RATIO
    };
    (boss_max_hp.max(1.0) / POWER_HORIZON_SEC) * ratio
}

#[inline]
fn fight_duration_ms(max_hp: f64, aggregate_dps: f64, policy: &ColdEpicPolicy) -> i64 {
    let min_ms = policy.min_fight_ms.max(1);
    let max_ms = policy.max_fight_ms.max(min_ms);
    let raw_ms = (max_hp.max(1.0) / aggregate_dps.max(1.0)) * 1_000.0;
    raw_ms.clamp(min_ms as f64, max_ms as f64).round() as i64
}

/// Minimum aggregate DPS required to burn down `max_hp` against continuous
/// `hp_regen_per_sec` within `horizon_sec`.
#[inline]
pub(super) fn required_key_gated_dps(
    max_hp: f64,
    hp_regen_per_sec: f64,
    horizon_sec: f64,
) -> f64 {
    let regen = if hp_regen_per_sec.is_finite() {
        hp_regen_per_sec.max(0.0)
    } else {
        f64::INFINITY
    };
    let hp = if max_hp.is_finite() {
        max_hp.max(1.0)
    } else {
        f64::INFINITY
    };
    (hp / horizon_sec.max(1.0)) + regen
}

/// Computes net-DPS kill duration (ms) for a key-gated boss after subtracting
/// real HP regen. Returns `None` when party DPS cannot beat regen or exceeds
/// `max_ms` (no HP nerfing or instant-kill clamping).
#[inline]
fn key_gated_fight_duration_ms(
    max_hp: f64,
    hp_regen_per_sec: f64,
    aggregate_dps: f64,
    min_ms: i64,
    max_ms: i64,
) -> Option<i64> {
    if !max_hp.is_finite()
        || !hp_regen_per_sec.is_finite()
        || !aggregate_dps.is_finite()
        || max_hp <= 0.0
    {
        return None;
    }
    let net_dps = aggregate_dps - hp_regen_per_sec.max(0.0);
    if net_dps <= 0.0 {
        return None;
    }
    let min_ms = min_ms.max(1);
    let max_ms = max_ms.max(min_ms);
    let raw_ms = (max_hp / net_dps) * 1_000.0;
    if !raw_ms.is_finite() || raw_ms > max_ms as f64 {
        return None;
    }
    Some(raw_ms.max(min_ms as f64).round() as i64)
}

#[inline]
fn is_key_gated_snapshot_engaged(snap: &KeyGatedGrandBossSnapshot) -> bool {
    snap.engaged
        || !snap.hp.is_finite()
        || !snap.max_hp.is_finite()
        || (snap.max_hp > 0.0 && snap.hp + 1.0 < snap.max_hp)
}

#[inline]
fn is_key_gated_snapshot_available(snap: &KeyGatedGrandBossSnapshot) -> bool {
    is_raidable_key_gated_grand_boss(snap.self_id)
        && snap.alive
        && !snap.suppressed
        && !snap.pending_respawn
        && !is_key_gated_snapshot_engaged(snap)
}

/// Autonomous cold `Q348` (`An Arrogant Search`) completion step for eligible
/// Lv60+ hunting bots that hold zero `Blooded Fabric (4295)`.
///
/// Enforces:
/// - level `>= Q348_MIN_LEVEL` (60; Lv59 and below refused),
/// - eligible cold hunting activity, not seated, not in a raid, Olympiad match,
///   or live session (`excluded_ids`),
/// - healthy HP/MP ratios matching `cold_state.policy`,
/// - per-bot cooldown `Q348_COOLDOWN_MS` (6 real hours),
/// - hard cap of `1` fabric held per bot (bulk-prefetched in one SQLite query,
///   then double-checked on the single `character_by_id` load for award candidates),
/// - available inventory slot before persisting atomically via `add_items_atomic`,
/// - bounded batch `Q348_MAX_PER_REVIEW` per tick with rotating cursor.
pub(super) fn tick_cold_q348_fabrics(
    _world: &LoadedWorldData,
    config: &SimulationConfig,
    store: &Arc<Mutex<WorldStore>>,
    cold_state: &mut ColdEpicState,
    bots: &[BotState],
    excluded_ids: &HashSet<i64>,
    epoch_now_ms: i64,
) -> usize {
    if !(config.bot_population.enabled && config.bot_population.opportunistic_raids_enabled) {
        return 0;
    }
    let bot_count = bots.len();
    if bot_count == 0 {
        return 0;
    }
    let policy = cold_state.policy;
    let start = cold_state.q348_cursor % bot_count;
    let mut scanned = 0usize;
    let mut awarded = 0usize;
    let mut store_guard = None;
    let mut ownership: Option<HashMap<i64, ItemOwnershipSnapshot>> = None;

    while scanned < bot_count && awarded < Q348_MAX_PER_REVIEW {
        let idx = (start + scanned) % bot_count;
        scanned += 1;
        let bot = &bots[idx];
        if bot.level < Q348_MIN_LEVEL
            || bot.activity != "hunting"
            || !is_bot_raid_activity_eligible(bot)
            || bot.observing_raid.is_some()
            || excluded_ids.contains(&bot.id)
        {
            continue;
        }
        let hp_ok = bot.max_hp.is_finite()
            && bot.max_hp > 0.0
            && bot.hp.is_finite()
            && bot.hp / bot.max_hp >= policy.min_hp_ratio;
        let mp_ok = bot.max_mp.is_finite()
            && bot.max_mp > 0.0
            && bot.mp.is_finite()
            && bot.mp / bot.max_mp >= policy.min_mp_ratio;
        if !hp_ok || !mp_ok {
            continue;
        }
        if epoch_now_ms
            < cold_state
                .q348_cooldown_until_ms
                .get(&bot.id)
                .copied()
                .unwrap_or(0)
        {
            continue;
        }
        let st = match &mut store_guard {
            Some(guard) => guard,
            None => {
                let Ok(guard) = store.lock() else {
                    eprintln!("[cold-epics] store lock poisoned during cold Q348 fabric tick");
                    return 0;
                };
                store_guard.insert(guard)
            }
        };
        let map = match &mut ownership {
            Some(map) => map,
            None => match st.item_ownership_by_self_id(BLOODED_FABRIC_ITEM_ID) {
                Ok(map) => ownership.insert(map),
                Err(err) => {
                    eprintln!(
                        "[cold-epics] bulk Blooded Fabric (4295) ownership query failed during cold Q348 tick: {err}"
                    );
                    return 0;
                }
            },
        };
        if map.get(&bot.id).is_some_and(|s| s.has_any) {
            continue;
        }
        let Some(ch) = st.character_by_id(bot.id) else {
            continue;
        };
        if ch
            .items
            .iter()
            .any(|it| it.self_id == BLOODED_FABRIC_ITEM_ID && it.amount > 0)
        {
            map.entry(bot.id).or_default().has_any = true;
            continue;
        }
        let expand_level = ch
            .passive_skills
            .iter()
            .find(|&&(sid, _)| sid == SKILL_EXPAND_INVENTORY)
            .map_or(0, |&(_, lv)| lv);
        let capacity = inventory_capacity(ch.race, expand_level);
        let used_slots = ch.items.iter().filter(|it| it.amount > 0).count();
        if used_slots >= capacity {
            continue;
        }
        let spec = [(
            bot.id,
            AddItemSpec {
                self_id: BLOODED_FABRIC_ITEM_ID,
                name: "Blooded Fabric".to_string(),
                amount: 1,
                enchant: 0,
                slot: 0,
                stackable: true,
            },
        )];
        match st.add_items_atomic(&spec) {
            Ok(()) => {
                let entry = map.entry(bot.id).or_default();
                entry.has_any = true;
                entry.unequipped_amount = entry.unequipped_amount.saturating_add(1);
                cold_state
                    .q348_cooldown_until_ms
                    .insert(bot.id, epoch_now_ms.saturating_add(Q348_COOLDOWN_MS));
                awarded += 1;
            }
            Err(err) => {
                eprintln!(
                    "[cold-epics] cold Q348 add_items_atomic failed for bot {}: {err}",
                    bot.id
                );
            }
        }
    }

    cold_state.q348_cursor = (start + scanned) % bot_count;
    awarded
}

/// Atomically verifies and consumes `1x Blooded Fabric (4295)` from every bot
/// in `members` while holding the store lock continuously; refunds all prior
/// debits if any member fails to consume.
fn consume_blooded_fabric_for_party(store: &Arc<Mutex<WorldStore>>, members: &[i64]) -> bool {
    if members.is_empty() {
        return false;
    }
    let Ok(mut st) = store.lock() else {
        eprintln!("[cold-epics] store lock poisoned while consuming Blooded Fabric (4295)");
        return false;
    };
    if !members.iter().all(|&id| {
        match st.character_level_and_unequipped_item_sum(id, BLOODED_FABRIC_ITEM_ID) {
            Ok(Some((_, sum))) => sum >= 1,
            Ok(None) => false,
            Err(err) => {
                eprintln!(
                    "[cold-epics] failed to verify Blooded Fabric (4295) for bot {id}: {err}"
                );
                false
            }
        }
    }) {
        return false;
    }
    let mut consumed = Vec::with_capacity(members.len());
    for &bot_id in members {
        match st.consume_item_atomic(bot_id, BLOODED_FABRIC_ITEM_ID, 1) {
            Ok(_) => consumed.push(bot_id),
            Err(err) => {
                eprintln!(
                    "[cold-epics] failed to consume Blooded Fabric (4295) for bot {bot_id}: {err}"
                );
                if !consumed.is_empty() {
                    let refunds: Vec<(i64, AddItemSpec)> = consumed
                        .into_iter()
                        .map(|id| {
                            (
                                id,
                                AddItemSpec {
                                    self_id: BLOODED_FABRIC_ITEM_ID,
                                    name: "Blooded Fabric".to_string(),
                                    amount: 1,
                                    enchant: 0,
                                    slot: 0,
                                    stackable: true,
                                },
                            )
                        })
                        .collect();
                    if let Err(refund_err) = st.add_items_atomic(&refunds) {
                        eprintln!(
                            "[cold-epics] failed to refund Blooded Fabric (4295): {refund_err}"
                        );
                    }
                }
                return false;
            }
        }
    }
    true
}

fn is_bot_raid_activity_eligible(bot: &BotState) -> bool {
    bot.phase == "cold"
        && !bot.dead
        && bot.activity != "dead"
        && bot.activity != "party_companion"
        && !is_siege_activity(&bot.activity)
        && !is_non_hunting_town_activity(&bot.activity)
        && !is_seated_bot(bot)
}

fn is_bot_level_eligible(bot_level: i32, boss_level: i32, policy: &ColdEpicPolicy) -> bool {
    let max_over = policy.max_level_over_boss.clamp(0, C4_MAX_LEVEL_OVER_BOSS);
    let min_level = boss_level
        .saturating_sub(policy.max_level_under_boss.max(0))
        .max(1);
    let max_level = boss_level.saturating_add(max_over);
    bot_level >= min_level && bot_level <= max_level
}

fn is_bot_eligible_to_join(
    bot: &BotState,
    boss_level: i32,
    policy: &ColdEpicPolicy,
    excluded_ids: &HashSet<i64>,
) -> bool {
    if !is_bot_raid_activity_eligible(bot)
        || bot.observing_raid.is_some()
        || excluded_ids.contains(&bot.id)
    {
        return false;
    }
    if !is_bot_level_eligible(bot.level, boss_level, policy) {
        return false;
    }
    let hp_ok = bot.max_hp.is_finite()
        && bot.max_hp > 0.0
        && bot.hp.is_finite()
        && bot.hp / bot.max_hp >= policy.min_hp_ratio;
    let mp_ok = bot.max_mp.is_finite()
        && bot.max_mp > 0.0
        && bot.mp.is_finite()
        && bot.mp / bot.max_mp >= policy.min_mp_ratio;
    hp_ok && mp_ok
}

fn is_bot_eligible_in_fight(
    bot: &BotState,
    boss_npc_id: u32,
    boss_level: i32,
    policy: &ColdEpicPolicy,
    excluded_ids: &HashSet<i64>,
) -> bool {
    is_bot_raid_activity_eligible(bot)
        && bot.observing_raid == Some(boss_npc_id)
        && !excluded_ids.contains(&bot.id)
        && is_bot_level_eligible(bot.level, boss_level, policy)
        && bot.hp.is_finite()
        && bot.hp > 0.0
}

fn clear_observing_if_matches(
    bots: &mut [BotState],
    by_id: &HashMap<i64, usize>,
    member_ids: &[i64],
    boss_npc_id: u32,
) {
    for id in member_ids {
        if let Some(&idx) = by_id.get(id) {
            if let Some(bot) = bots.get_mut(idx) {
                if bot.observing_raid == Some(boss_npc_id) {
                    bot.observing_raid = None;
                }
            }
        }
    }
}

fn flush_pending_rb_saves(
    store: &Arc<Mutex<WorldStore>>,
    pending_rb_saves: &mut HashMap<u32, (i64, i64)>,
) {
    if pending_rb_saves.is_empty() {
        return;
    }
    let mut saves: Vec<(u32, (i64, i64))> =
        pending_rb_saves.iter().map(|(&k, &v)| (k, v)).collect();
    saves.sort_unstable_by_key(|&(id, _)| id);
    match store.lock() {
        Ok(st) => {
            for (boss_id, (respawn_at_ms, updated_at_ms)) in saves {
                match st.save_raid_boss_respawn(boss_id, respawn_at_ms, updated_at_ms) {
                    Ok(()) => {
                        pending_rb_saves.remove(&boss_id);
                    }
                    Err(err) => {
                        eprintln!(
                            "[cold-epics] failed to persist raid_boss_state for {boss_id}: {err}"
                        );
                    }
                }
            }
        }
        Err(_) => {
            eprintln!("[cold-epics] store lock poisoned while persisting raid_boss_state");
        }
    }
}

fn roll_open_world_epic_drops(
    world: &LoadedWorldData,
    boss_self_id: u32,
    boss_level: i32,
    participant_contrib: &[(i64, f64, i32)],
    rates: &RateProfile,
    rng: &mut impl ColdRng,
) -> Vec<RolledEpicDrop> {
    if !is_open_world_grand_boss(boss_self_id) {
        return Vec::new();
    }
    roll_grand_boss_drops(world, boss_self_id, boss_level, participant_contrib, rates, rng)
}

fn roll_key_gated_epic_drops(
    world: &LoadedWorldData,
    boss_self_id: u32,
    boss_level: i32,
    participant_contrib: &[(i64, f64, i32)],
    rates: &RateProfile,
    rng: &mut impl ColdRng,
) -> Vec<RolledEpicDrop> {
    if !is_raidable_key_gated_grand_boss(boss_self_id) {
        return Vec::new();
    }
    roll_grand_boss_drops(world, boss_self_id, boss_level, participant_contrib, rates, rng)
}

fn roll_grand_boss_drops(
    world: &LoadedWorldData,
    boss_self_id: u32,
    boss_level: i32,
    participant_contrib: &[(i64, f64, i32)],
    rates: &RateProfile,
    rng: &mut impl ColdRng,
) -> Vec<RolledEpicDrop> {
    let Some(record) = world.static_world.get_reward(boss_self_id) else {
        return Vec::new();
    };
    if participant_contrib.is_empty() {
        return Vec::new();
    }
    let cap = f64::from(boss_level) + f64::from(C4_MAX_LEVEL_OVER_BOSS);
    let main_level = participant_contrib
        .iter()
        .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
        .map(|&(_, _, lvl)| f64::from(lvl.max(1)))
        .unwrap_or(f64::from(boss_level.max(1)));
    let filtered_levels: Vec<f64> = participant_contrib
        .iter()
        .map(|&(_, _, lvl)| f64::from(lvl.max(1)))
        .filter(|&lvl| lvl.is_finite() && lvl > 0.0 && lvl <= cap)
        .collect();
    let deep_blue_level = deep_blue_highest_level(main_level, &filtered_levels);

    let mut out = Vec::new();
    for group in &record.rewards {
        let roll = reward_group_roll(
            group,
            false,
            f64::from(boss_level),
            deep_blue_level,
            rates,
            rng,
        );
        if !roll.hit {
            continue;
        }
        let Some(index) = select_drop_item(group, roll.item_rate, rng) else {
            continue;
        };
        let Some(item) = group.items.get(index) else {
            continue;
        };
        let amount = roll_drop_amount(group, item, roll.item_rate, rng);
        if amount == 0 {
            continue;
        }
        let clamped = amount.min(i64::from(i32::MAX) as u64) as i64;
        if clamped > 0 {
            out.push(RolledEpicDrop {
                item_id: item.item_id,
                amount: clamped,
            });
        }
    }
    out
}

fn award_rolled_drops_atomic(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    bots: &mut [BotState],
    by_id: &HashMap<i64, usize>,
    members: &[i64],
    rolled: &[RolledEpicDrop],
    start_cursor: usize,
    now_ms: i64,
    summary: &mut ColdEpicSummary,
) {
    if rolled.is_empty() || members.is_empty() {
        return;
    }
    let mut awards: Vec<(i64, AddItemSpec)> = Vec::new();
    let mut adena_recipients: HashSet<i64> = HashSet::new();
    let mut planned_records: Vec<(i64, u32, i64)> = Vec::new();

    let commit_ok = match store.lock() {
        Ok(mut st) => {
            let mut slot_states: Vec<RecipientInventorySlotState> = Vec::new();
            for &bot_id in members {
                let Some(ch) = st.character_by_id(bot_id) else {
                    continue;
                };
                let expand_level = ch
                    .passive_skills
                    .iter()
                    .find(|&&(sid, _)| sid == SKILL_EXPAND_INVENTORY)
                    .map_or(0, |&(_, lv)| lv);
                let capacity = inventory_capacity(ch.race, expand_level);
                let mut used_slots = 0usize;
                let mut stackable_amounts: HashMap<u32, i64> = HashMap::new();
                for item in &ch.items {
                    if item.amount <= 0 {
                        continue;
                    }
                    used_slots = used_slots.saturating_add(1);
                    if item.enchant == 0 {
                        let (_, stackable, _) = dropped_item_meta(world, item.self_id);
                        if stackable {
                            let entry = stackable_amounts.entry(item.self_id).or_insert(0);
                            *entry = entry.saturating_add(item.amount);
                        }
                    }
                }
                slot_states.push(RecipientInventorySlotState {
                    bot_id,
                    capacity,
                    used_slots,
                    stackable_amounts,
                });
            }
            let mut pre_reconciled_ok = true;
            // Drain any pre-existing stray items(57) into wallets first so post-award
            // reconciliation attributes strictly the newly dropped Adena to this kill.
            for slot in &mut slot_states {
                let bot_id = slot.bot_id;
                match st.reconcile_bot_items_adena_to_life_atomic(bot_id, now_ms) {
                    Ok(Some((_, drained))) if drained > 0 => {
                        if let Some(&idx) = by_id.get(&bot_id) {
                            if let Some(bot) = bots.get_mut(idx) {
                                bot.adena = bot.adena.saturating_add(drained);
                            }
                        }
                        if slot.stackable_amounts.remove(&ADENA_ITEM_ID).is_some() {
                            slot.used_slots = slot.used_slots.saturating_sub(1);
                        }
                    }
                    Ok(_) => {}
                    Err(err) => {
                        eprintln!(
                            "[cold-epics] failed to pre-reconcile stray Adena for bot {bot_id}: {err}"
                        );
                        pre_reconciled_ok = false;
                    }
                }
            }
            if slot_states.is_empty() || !pre_reconciled_ok {
                false
            } else {
                let n = slot_states.len();
                for (drop_idx, drop) in rolled.iter().enumerate() {
                    let (name, stackable, _) = dropped_item_meta(world, drop.item_id);
                    let mut chosen: Option<usize> = None;
                    for offset in 0..n {
                        let cand = (start_cursor.wrapping_add(drop_idx).wrapping_add(offset)) % n;
                        if slot_states[cand].can_fit(drop.item_id, drop.amount, stackable) {
                            chosen = Some(cand);
                            break;
                        }
                    }
                    let Some(slot_idx) = chosen else {
                        continue;
                    };
                    let bot_id = slot_states[slot_idx].bot_id;
                    slot_states[slot_idx].record_award(drop.item_id, drop.amount, stackable);
                    if drop.item_id == ADENA_ITEM_ID {
                        adena_recipients.insert(bot_id);
                    }
                    awards.push((
                        bot_id,
                        AddItemSpec {
                            self_id: drop.item_id,
                            name,
                            amount: drop.amount,
                            enchant: 0,
                            slot: 0,
                            stackable,
                        },
                    ));
                    planned_records.push((bot_id, drop.item_id, drop.amount));
                }
                if awards.is_empty() {
                    false
                } else {
                    match st.add_items_atomic(&awards) {
                        Ok(()) => {
                            // Reconcile Adena (57) from items into bot_life_state.adena so
                            // future reconcile passes never double-credit the bot wallet.
                            let mut adena_ids: Vec<i64> = adena_recipients.into_iter().collect();
                            adena_ids.sort_unstable();
                            let mut unreconciled_adena_ids: HashSet<i64> = HashSet::new();
                            for bot_id in adena_ids {
                                match st.reconcile_bot_items_adena_to_life_atomic(bot_id, now_ms) {
                                    Ok(Some((_, drained))) if drained > 0 => {
                                        if let Some(&idx) = by_id.get(&bot_id) {
                                            if let Some(bot) = bots.get_mut(idx) {
                                                bot.adena = bot.adena.saturating_add(drained);
                                            }
                                        }
                                        summary.adena_awarded =
                                            summary.adena_awarded.saturating_add(drained);
                                    }
                                    Ok(other) => {
                                        eprintln!(
                                            "[cold-epics] expected dropped Adena reconcile for bot {bot_id}, got {other:?}"
                                        );
                                        unreconciled_adena_ids.insert(bot_id);
                                    }
                                    Err(err) => {
                                        eprintln!(
                                            "[cold-epics] failed to reconcile Adena for bot {bot_id}: {err}"
                                        );
                                        unreconciled_adena_ids.insert(bot_id);
                                    }
                                }
                            }
                            if !unreconciled_adena_ids.is_empty() {
                                planned_records.retain(|&(bot_id, item_id, _)| {
                                    item_id != ADENA_ITEM_ID
                                        || !unreconciled_adena_ids.contains(&bot_id)
                                });
                            }
                            true
                        }
                        Err(err) => {
                            eprintln!("[cold-epics] atomic drop award failed: {err}");
                            false
                        }
                    }
                }
            }
        }
        Err(_) => {
            eprintln!("[cold-epics] store lock poisoned while awarding drops");
            false
        }
    };

    if commit_ok {
        summary.items_awarded = summary.items_awarded.saturating_add(planned_records.len());
        summary.awarded_drops.extend(planned_records);
    }
}

fn award_open_world_epic_exp_sp(
    world: &LoadedWorldData,
    config: &SimulationConfig,
    bots: &mut [BotState],
    by_id: &HashMap<i64, usize>,
    members: &[i64],
    boss_self_id: u32,
    boss_level: i32,
    rates: &RateProfile,
) {
    if members.is_empty() {
        return;
    }
    let Some(tmpl) = world.npc_templates.get(&boss_self_id) else {
        return;
    };
    let (base_exp, base_sp) =
        calc_strong_type_kill_rewards(boss_level, tmpl.exp, tmpl.sp, tmpl.strong_type_max_hp_mul);
    let share_count = members.len() as f64;
    let share_exp = (base_exp / share_count).max(0.0);
    let share_sp = (base_sp / share_count).max(0.0);
    let max_level = config.effective_max_level().max(1);

    for id in members {
        let Some(&idx) = by_id.get(id) else {
            continue;
        };
        let Some(bot) = bots.get_mut(idx) else {
            continue;
        };
        let (gap_exp, gap_sp) = mob_experience_rewards(
            share_exp,
            share_sp,
            f64::from(bot.level.max(1)),
            f64::from(boss_level),
        );
        let (granted_exp, granted_sp) = c4_scale_kill_reward_trunc(
            gap_exp.trunc().max(0.0),
            gap_sp.trunc().max(0.0),
            rates.exp,
            rates.sp,
            1.0,
        );
        if granted_exp > 0 {
            let (new_level, new_exp) =
                resolve_bot_exp_award(world, bot.level, bot.exp, granted_exp as u64, max_level);
            bot.exp = new_exp;
            if new_level != bot.level {
                bot.level = new_level;
                let new_class = resolve_profession_class(bot.class_id, bot.level, bot.id);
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
        }
        if granted_sp > 0 {
            bot.sp = bot.sp.saturating_add(granted_sp);
        }
    }
}

/// Advances autonomous open-world Grand Boss raids (Queen Ant `12001`, Core
/// `12052`, Orfen `12169`).
///
/// The caller passes read-only `snapshots` from
/// `NpcWorld::open_world_grand_boss_snapshots` and a single-owner `try_kill`
/// closure (wired to `npc_world::kill_open_world_grand_boss_with_sessions` in
/// production) so player-vs-bot races resolve atomically with zero double-kills,
/// zero synthetic drops, and zero respawn overwrites.
#[allow(clippy::too_many_arguments)]
pub(super) fn tick_cold_epics<F>(
    world: &LoadedWorldData,
    config: &SimulationConfig,
    store: &Arc<Mutex<WorldStore>>,
    cold_state: &mut ColdEpicState,
    bots: &mut [BotState],
    by_id: &HashMap<i64, usize>,
    parties: &[SimParty],
    excluded_ids: &HashSet<i64>,
    snapshots: &[OpenWorldGrandBossSnapshot],
    epoch_now_ms: i64,
    mut try_kill: F,
) -> ColdEpicSummary
where
    F: FnMut(u32) -> Option<OpenWorldGrandBossKill>,
{
    let mut summary = ColdEpicSummary::default();
    flush_pending_rb_saves(store, &mut cold_state.pending_rb_saves);

    let policy = cold_state.policy;
    if !(config.bot_population.enabled && config.bot_population.opportunistic_raids_enabled) {
        let aborted: Vec<ColdEpicFight> = cold_state.active_fights.drain(..).collect();
        summary.fights_aborted = aborted.len();
        for fight in aborted {
            clear_observing_if_matches(bots, by_id, &fight.members, fight.boss_npc_id);
        }
        summary.pending_rb_saves_remaining = cold_state.pending_rb_saves.len();
        return summary;
    }

    let snap_by_npc: HashMap<u32, &OpenWorldGrandBossSnapshot> = snapshots
        .iter()
        .filter(|s| is_open_world_grand_boss(s.self_id))
        .map(|s| (s.npc_id, s))
        .collect();
    let rates = reward_rate_profile(&config.general);
    let min_party_size = policy.min_party_size.max(1);

    // Step 1: validate active fights, abort stale/engaged/under-strength raids,
    // and collect fights whose timer has elapsed.
    let mut remaining = Vec::with_capacity(cold_state.active_fights.len());
    let mut finished = Vec::new();
    for mut fight in cold_state.active_fights.drain(..) {
        if !is_open_world_grand_boss(fight.boss_self_id) {
            clear_observing_if_matches(bots, by_id, &fight.members, fight.boss_npc_id);
            summary.fights_aborted += 1;
            continue;
        }
        let Some(snap) = snap_by_npc.get(&fight.boss_npc_id).copied() else {
            clear_observing_if_matches(bots, by_id, &fight.members, fight.boss_npc_id);
            summary.fights_aborted += 1;
            summary.race_aborts += 1;
            continue;
        };
        if !snap.alive || is_boss_snapshot_engaged(snap) || snap.self_id != fight.boss_self_id {
            clear_observing_if_matches(bots, by_id, &fight.members, fight.boss_npc_id);
            summary.fights_aborted += 1;
            summary.race_aborts += 1;
            continue;
        }

        let mut kept_members = Vec::with_capacity(fight.members.len());
        let mut dropped_members = Vec::new();
        let mut total_dps = 0.0;
        for member_id in fight.members.drain(..) {
            let valid = by_id
                .get(&member_id)
                .and_then(|&idx| bots.get(idx))
                .filter(|b| {
                    is_bot_eligible_in_fight(b, fight.boss_npc_id, snap.level, &policy, excluded_ids)
                });
            if let Some(bot) = valid {
                total_dps += estimated_bot_dps(bot.level, &bot.role);
                kept_members.push(member_id);
            } else {
                dropped_members.push(member_id);
            }
        }
        if !dropped_members.is_empty() {
            clear_observing_if_matches(bots, by_id, &dropped_members, fight.boss_npc_id);
        }
        let min_dps = required_party_dps(snap.max_hp, &policy);
        if kept_members.len() < min_party_size || total_dps < min_dps {
            clear_observing_if_matches(bots, by_id, &kept_members, fight.boss_npc_id);
            summary.fights_aborted += 1;
            continue;
        }
        fight.members = kept_members;
        fight.boss_level = snap.level;

        if epoch_now_ms >= fight.finish_at_ms {
            finished.push(fight);
        } else {
            remaining.push(fight);
        }
    }
    cold_state.active_fights = remaining;

    // Step 2: resolve elapsed fights through the single-owner kill bridge.
    for fight in finished {
        let Some(kill) = try_kill(fight.boss_npc_id) else {
            clear_observing_if_matches(bots, by_id, &fight.members, fight.boss_npc_id);
            summary.fights_aborted += 1;
            summary.race_aborts += 1;
            continue;
        };
        if !is_open_world_grand_boss(kill.self_id) {
            clear_observing_if_matches(bots, by_id, &fight.members, fight.boss_npc_id);
            summary.fights_aborted += 1;
            summary.race_aborts += 1;
            continue;
        }

        // Persist exact integer-hour respawn deadline immediately with retry fallback.
        cold_state
            .pending_rb_saves
            .insert(kill.self_id, (kill.respawn_at_ms, epoch_now_ms));
        flush_pending_rb_saves(store, &mut cold_state.pending_rb_saves);

        let participant_contrib: Vec<(i64, f64, i32)> = fight
            .members
            .iter()
            .filter_map(|&id| {
                let &idx = by_id.get(&id)?;
                let b = bots.get(idx)?;
                Some((id, estimated_bot_dps(b.level, &b.role), b.level))
            })
            .collect();
        let seq = cold_state.rng_seq;
        cold_state.rng_seq = cold_state.rng_seq.wrapping_add(1);
        let seed = (u64::from(kill.self_id)).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (u64::from(kill.npc_id)).rotate_left(17)
            ^ (epoch_now_ms as u64).rotate_left(31)
            ^ seq;
        let mut rng = FastRng::from_seed(seed);
        let rolled = roll_open_world_epic_drops(
            world,
            kill.self_id,
            kill.level,
            &participant_contrib,
            &rates,
            &mut rng,
        );
        let start_cursor = (rng.next_f64() * fight.members.len().max(1) as f64).floor() as usize;
        award_rolled_drops_atomic(
            world,
            store,
            bots,
            by_id,
            &fight.members,
            &rolled,
            start_cursor,
            epoch_now_ms,
            &mut summary,
        );
        award_open_world_epic_exp_sp(
            world,
            config,
            bots,
            by_id,
            &fight.members,
            kill.self_id,
            kill.level,
            &rates,
        );
        clear_observing_if_matches(bots, by_id, &fight.members, fight.boss_npc_id);
        summary.kills_completed += 1;
    }

    // Step 3: start new raids for live, unengaged open-world Grand Bosses.
    let max_concurrent = policy.max_concurrent_fights.max(1);
    if cold_state.active_fights.len() < max_concurrent {
        let mut busy_boss_ids: HashSet<u32> = cold_state
            .active_fights
            .iter()
            .map(|f| f.boss_npc_id)
            .collect();
        let mut busy_party_ids: HashSet<String> = cold_state
            .active_fights
            .iter()
            .map(|f| f.party_id.clone())
            .collect();
        for f in &cold_state.active_key_gated_fights {
            busy_party_ids.insert(f.party_id.clone());
            for pid in &f.source_party_ids {
                busy_party_ids.insert(pid.clone());
            }
        }
        let mut sorted_snaps: Vec<&OpenWorldGrandBossSnapshot> = snapshots
            .iter()
            .filter(|s| {
                is_open_world_grand_boss(s.self_id) && s.alive && !is_boss_snapshot_engaged(s)
            })
            .collect();
        sorted_snaps.sort_unstable_by_key(|s| (s.self_id, s.npc_id));

        let mut sorted_parties: Vec<&SimParty> = parties.iter().collect();
        sorted_parties.sort_unstable_by(|a, b| a.id.cmp(&b.id));

        for snap in sorted_snaps {
            if cold_state.active_fights.len() >= max_concurrent {
                break;
            }
            if busy_boss_ids.contains(&snap.npc_id) {
                continue;
            }
            let min_dps = required_party_dps(snap.max_hp, &policy);
            let chosen = sorted_parties.iter().find_map(|party| {
                if busy_party_ids.contains(&party.id) || party.members.len() < min_party_size {
                    return None;
                }
                let mut seen = HashSet::with_capacity(party.members.len());
                let mut members = Vec::with_capacity(party.members.len());
                let mut total_dps = 0.0;
                for &id in &party.members {
                    if !seen.insert(id) {
                        return None;
                    }
                    let Some(&idx) = by_id.get(&id) else {
                        continue;
                    };
                    let Some(bot) = bots.get(idx) else {
                        continue;
                    };
                    if !is_bot_eligible_to_join(bot, snap.level, &policy, excluded_ids) {
                        continue;
                    }
                    total_dps += estimated_bot_dps(bot.level, &bot.role);
                    members.push(id);
                }
                if members.len() < min_party_size || total_dps < min_dps {
                    return None;
                }
                Some((party.id.clone(), members, total_dps))
            });
            let Some((party_id, members, total_dps)) = chosen else {
                continue;
            };
            let duration_ms = fight_duration_ms(snap.max_hp, total_dps, &policy);
            for &id in &members {
                if let Some(&idx) = by_id.get(&id) {
                    if let Some(bot) = bots.get_mut(idx) {
                        bot.observing_raid = Some(snap.npc_id);
                    }
                }
            }
            busy_boss_ids.insert(snap.npc_id);
            busy_party_ids.insert(party_id.clone());
            cold_state.active_fights.push(ColdEpicFight {
                boss_npc_id: snap.npc_id,
                boss_self_id: snap.self_id,
                boss_level: snap.level,
                party_id,
                members,
                started_at_ms: epoch_now_ms,
                finish_at_ms: epoch_now_ms.saturating_add(duration_ms),
            });
            summary.fights_started += 1;
        }
    }

    summary.pending_rb_saves_remaining = cold_state.pending_rb_saves.len();
    summary
}

/// Advances autonomous key-gated Grand Boss raids for `Baium (12372)` and
/// `Zaken (12374)`.
///
/// Entry gates:
/// - `Baium (12372)`: live/unengaged/unsuppressed boss, `>= KEY_GATED_MIN_PARTY_SIZE`
///   eligible bots in `[boss_level - 10, boss_level + 8]` each holding an unequipped
///   `Blooded Fabric (4295)`, net DPS exceeding Baium's real HP regen within
///   `KEY_GATED_MAX_FIGHT_MS`; consumes `1x Blooded Fabric (4295)` per entrant only
///   once every gate passes.
/// - `Zaken (12374)`: live/unengaged/unsuppressed boss, `snap.zaken_door_open`
///   (`Devil_006 21240006` open during the canonical `00:00..00:12` midnight window),
///   `>= KEY_GATED_MIN_PARTY_SIZE` eligible bots in `[boss_level - 10, boss_level + 8]`,
///   and real daytime net DPS exceeding `266.6 HP/s` within `KEY_GATED_MAX_FIGHT_MS`.
///   While `snap.is_night_buffed` (`20x` regen = `5,331.2 HP/s`), the entered party
///   waits inside the ship up to `KEY_GATED_MAX_NIGHT_WAIT_MS` until daybreak unless
///   its aggregate DPS genuinely overcomes night regen.
/// - `Antharas (12211)` and `Valakas (12899)` are explicitly counted in
///   `skipped_alliance_epics` and never started or killed by a single party.
#[derive(Clone)]
struct KeyGatedPartyCandidate {
    id: String,
    clan_id: i64,
    eligible: Vec<i64>,
}

/// Selects a `min_party_size..=KEY_GATED_MAX_PARTY_SIZE` raid squad for a
/// key-gated Grand Boss. Prefers a single eligible party when one already meets
/// `min_party_size`; otherwise composes an ephemeral 7–9 member squad from
/// compatible non-busy living-world parties (which `LivingWorld::form_parties`
/// intentionally caps at 6), preferring same-clan partners first.
#[allow(clippy::too_many_arguments)]
fn select_key_gated_raid_squad(
    sorted_parties: &[&SimParty],
    busy_party_ids: &HashSet<String>,
    bots: &[BotState],
    by_id: &HashMap<i64, usize>,
    excluded_ids: &HashSet<i64>,
    store: &Arc<Mutex<WorldStore>>,
    snap: &KeyGatedGrandBossSnapshot,
    policy: &ColdEpicPolicy,
    needs_fabric: bool,
    min_party_size: usize,
    min_day_dps: f64,
    day_regen: f64,
    min_fight_ms: i64,
    max_fight_ms: i64,
    epoch_now_ms: i64,
) -> Option<(String, Vec<String>, Vec<i64>, Option<i64>)> {
    let max_party_size = KEY_GATED_MAX_PARTY_SIZE.max(min_party_size);
    let mut party_cands: Vec<KeyGatedPartyCandidate> = Vec::new();
    let mut fabric_ownership: Option<HashMap<i64, ItemOwnershipSnapshot>> = None;

    for party in sorted_parties {
        if busy_party_ids.contains(&party.id) {
            continue;
        }
        let mut seen = HashSet::with_capacity(party.members.len());
        let mut eligible = Vec::with_capacity(party.members.len());
        let mut malformed = false;
        let mut clan_id = 0i64;
        for &id in &party.members {
            if !seen.insert(id) {
                malformed = true;
                break;
            }
            let Some(&idx) = by_id.get(&id) else {
                continue;
            };
            let Some(bot) = bots.get(idx) else {
                continue;
            };
            if !is_bot_eligible_to_join(bot, snap.level, policy, excluded_ids) {
                continue;
            }
            if needs_fabric {
                let ownership = match &fabric_ownership {
                    Some(map) => map,
                    None => {
                        let Ok(st) = store.lock() else {
                            eprintln!(
                                "[cold-epics] store lock poisoned while checking Blooded Fabric (4295) eligibility"
                            );
                            return None;
                        };
                        let map = match st.item_ownership_by_self_id(BLOODED_FABRIC_ITEM_ID) {
                            Ok(map) => map,
                            Err(err) => {
                                eprintln!(
                                    "[cold-epics] bulk Blooded Fabric (4295) ownership query failed: {err}"
                                );
                                return None;
                            }
                        };
                        drop(st);
                        fabric_ownership.insert(map)
                    }
                };
                if ownership.get(&id).is_none_or(|s| s.unequipped_amount < 1) {
                    continue;
                }
            }
            if clan_id == 0 && bot.clan_id != 0 {
                clan_id = bot.clan_id;
            }
            eligible.push(id);
        }
        if malformed || eligible.is_empty() {
            continue;
        }
        party_cands.push(KeyGatedPartyCandidate {
            id: party.id.clone(),
            clan_id,
            eligible,
        });
    }

    let finish_for = |members: &[i64]| -> Option<Option<i64>> {
        if members.len() < min_party_size {
            return None;
        }
        let total_dps: f64 = members
            .iter()
            .filter_map(|id| by_id.get(id).and_then(|&idx| bots.get(idx)))
            .map(|b| estimated_bot_dps(b.level, &b.role))
            .sum();
        if total_dps < min_day_dps {
            return None;
        }
        let day_dur = key_gated_fight_duration_ms(
            snap.max_hp,
            day_regen,
            total_dps,
            min_fight_ms,
            max_fight_ms,
        )?;
        let finish_at_ms = if snap.is_night_buffed && snap.self_id == ZAKEN_SELF_ID {
            key_gated_fight_duration_ms(
                snap.max_hp,
                snap.hp_regen_per_sec,
                total_dps,
                min_fight_ms,
                max_fight_ms,
            )
            .map(|dur| epoch_now_ms.saturating_add(dur))
        } else {
            Some(epoch_now_ms.saturating_add(day_dur))
        };
        Some(finish_at_ms)
    };

    // Pass 1: single party already holding >= min_party_size eligible members.
    for cand in &party_cands {
        if cand.eligible.len() < min_party_size {
            continue;
        }
        let members: Vec<i64> = cand.eligible.iter().copied().take(max_party_size).collect();
        if let Some(finish_at_ms) = finish_for(&members) {
            return Some((cand.id.clone(), vec![cand.id.clone()], members, finish_at_ms));
        }
    }

    // Pass 2: assemble an ephemeral 7–9 member raid squad across compatible parties.
    for (anchor_idx, anchor) in party_cands.iter().enumerate() {
        let mut seen: HashSet<i64> = HashSet::with_capacity(max_party_size);
        let mut members: Vec<i64> = Vec::with_capacity(max_party_size);
        let mut source_party_ids: Vec<String> = vec![anchor.id.clone()];
        for &id in anchor.eligible.iter().take(max_party_size) {
            if seen.insert(id) {
                members.push(id);
            }
        }
        let mut partner_order: Vec<usize> = (0..party_cands.len())
            .filter(|&j| j != anchor_idx)
            .collect();
        partner_order.sort_by_key(|&j| {
            let p = &party_cands[j];
            let clan_rank = if anchor.clan_id != 0 && p.clan_id == anchor.clan_id {
                0u8
            } else {
                1u8
            };
            (clan_rank, p.id.as_str())
        });
        for j in partner_order {
            if members.len() >= max_party_size {
                break;
            }
            let partner = &party_cands[j];
            let mut added = 0usize;
            for &id in &partner.eligible {
                if members.len() >= max_party_size {
                    break;
                }
                if seen.insert(id) {
                    members.push(id);
                    added += 1;
                }
            }
            if added > 0 {
                source_party_ids.push(partner.id.clone());
            }
        }
        if let Some(finish_at_ms) = finish_for(&members) {
            let squad_id = source_party_ids.join("+");
            return Some((squad_id, source_party_ids, members, finish_at_ms));
        }
    }

    None
}

#[allow(clippy::too_many_arguments)]
pub(super) fn tick_key_gated_epics<F>(
    world: &LoadedWorldData,
    config: &SimulationConfig,
    store: &Arc<Mutex<WorldStore>>,
    cold_state: &mut ColdEpicState,
    bots: &mut [BotState],
    by_id: &HashMap<i64, usize>,
    parties: &[SimParty],
    excluded_ids: &HashSet<i64>,
    snapshots: &[KeyGatedGrandBossSnapshot],
    epoch_now_ms: i64,
    mut try_kill: F,
) -> KeyGatedEpicSummary
where
    F: FnMut(u32) -> Option<OpenWorldGrandBossKill>,
{
    let mut summary = KeyGatedEpicSummary::default();
    flush_pending_rb_saves(store, &mut cold_state.pending_rb_saves);

    let policy = cold_state.policy;
    if !(config.bot_population.enabled && config.bot_population.opportunistic_raids_enabled) {
        let aborted: Vec<KeyGatedEpicFight> = cold_state.active_key_gated_fights.drain(..).collect();
        summary.fights_aborted = aborted.len();
        for fight in aborted {
            clear_observing_if_matches(bots, by_id, &fight.members, fight.boss_npc_id);
        }
        summary.pending_rb_saves_remaining = cold_state.pending_rb_saves.len();
        return summary;
    }

    for snap in snapshots {
        if !is_raidable_key_gated_grand_boss(snap.self_id) && snap.alive && !snap.suppressed {
            summary.skipped_alliance_epics += 1;
        }
    }

    let snap_by_npc: HashMap<u32, &KeyGatedGrandBossSnapshot> = snapshots
        .iter()
        .filter(|s| is_raidable_key_gated_grand_boss(s.self_id))
        .map(|s| (s.npc_id, s))
        .collect();
    let rates = reward_rate_profile(&config.general);
    let min_party_size = policy.min_party_size.max(KEY_GATED_MIN_PARTY_SIZE);
    let min_fight_ms = policy.min_fight_ms.max(1);
    let max_fight_ms = policy.max_fight_ms.max(KEY_GATED_MAX_FIGHT_MS);

    // Step 1: validate active key-gated fights, handle Zaken night->day transitions,
    // abort stale/engaged/timed-out/under-strength raids, and collect elapsed kills.
    let mut remaining = Vec::with_capacity(cold_state.active_key_gated_fights.len());
    let mut finished = Vec::new();
    for mut fight in cold_state.active_key_gated_fights.drain(..) {
        if !is_raidable_key_gated_grand_boss(fight.boss_self_id) || !fight.entered_lair {
            clear_observing_if_matches(bots, by_id, &fight.members, fight.boss_npc_id);
            summary.fights_aborted += 1;
            continue;
        }
        let Some(snap) = snap_by_npc.get(&fight.boss_npc_id).copied() else {
            clear_observing_if_matches(bots, by_id, &fight.members, fight.boss_npc_id);
            summary.fights_aborted += 1;
            summary.race_aborts += 1;
            continue;
        };
        if !is_key_gated_snapshot_available(snap) || snap.self_id != fight.boss_self_id {
            clear_observing_if_matches(bots, by_id, &fight.members, fight.boss_npc_id);
            summary.fights_aborted += 1;
            summary.race_aborts += 1;
            continue;
        }

        let mut kept_members = Vec::with_capacity(fight.members.len());
        let mut dropped_members = Vec::new();
        let mut total_dps = 0.0;
        for member_id in fight.members.drain(..) {
            let valid = by_id
                .get(&member_id)
                .and_then(|&idx| bots.get(idx))
                .filter(|b| {
                    is_bot_eligible_in_fight(b, fight.boss_npc_id, snap.level, &policy, excluded_ids)
                });
            if let Some(bot) = valid {
                total_dps += estimated_bot_dps(bot.level, &bot.role);
                kept_members.push(member_id);
            } else {
                dropped_members.push(member_id);
            }
        }
        if !dropped_members.is_empty() {
            clear_observing_if_matches(bots, by_id, &dropped_members, fight.boss_npc_id);
        }
        let day_regen = if snap.is_night_buffed && snap.self_id == ZAKEN_SELF_ID {
            snap.hp_regen_per_sec / crate::game_server::npc_world::ZAKEN_NIGHT_HP_REGEN_MUL
        } else {
            snap.hp_regen_per_sec
        };
        let min_day_dps = required_key_gated_dps(snap.max_hp, day_regen, KEY_GATED_POWER_HORIZON_SEC);
        if kept_members.len() < min_party_size || total_dps < min_day_dps {
            clear_observing_if_matches(bots, by_id, &kept_members, fight.boss_npc_id);
            summary.fights_aborted += 1;
            continue;
        }
        fight.members = kept_members;
        fight.boss_level = snap.level;

        if snap.is_night_buffed && snap.self_id == ZAKEN_SELF_ID {
            if let Some(dur) = key_gated_fight_duration_ms(
                snap.max_hp,
                snap.hp_regen_per_sec,
                total_dps,
                min_fight_ms,
                max_fight_ms,
            ) {
                let target = fight
                    .finish_at_ms
                    .unwrap_or_else(|| epoch_now_ms.saturating_add(dur));
                fight.finish_at_ms = Some(target);
                if epoch_now_ms >= target {
                    finished.push(fight);
                } else {
                    remaining.push(fight);
                }
            } else {
                // Party cannot beat Zaken's 20x night HP regen: stay inside waiting for daybreak.
                fight.finish_at_ms = None;
                if epoch_now_ms.saturating_sub(fight.started_at_ms) > KEY_GATED_MAX_NIGHT_WAIT_MS {
                    clear_observing_if_matches(bots, by_id, &fight.members, fight.boss_npc_id);
                    summary.fights_aborted += 1;
                } else {
                    summary.fights_waiting_day += 1;
                    remaining.push(fight);
                }
            }
            continue;
        }

        let Some(dur) = key_gated_fight_duration_ms(
            snap.max_hp,
            snap.hp_regen_per_sec,
            total_dps,
            min_fight_ms,
            max_fight_ms,
        ) else {
            clear_observing_if_matches(bots, by_id, &fight.members, fight.boss_npc_id);
            summary.fights_aborted += 1;
            continue;
        };
        let finish_at = fight
            .finish_at_ms
            .unwrap_or_else(|| epoch_now_ms.saturating_add(dur));
        fight.finish_at_ms = Some(finish_at);
        if epoch_now_ms >= finish_at {
            finished.push(fight);
        } else {
            remaining.push(fight);
        }
    }
    cold_state.active_key_gated_fights = remaining;

    // Step 2: resolve elapsed fights through the single-owner kill bridge.
    let mut temp_drop_summary = ColdEpicSummary::default();
    for fight in finished {
        let Some(kill) = try_kill(fight.boss_npc_id) else {
            clear_observing_if_matches(bots, by_id, &fight.members, fight.boss_npc_id);
            summary.fights_aborted += 1;
            summary.race_aborts += 1;
            continue;
        };
        if !is_raidable_key_gated_grand_boss(kill.self_id) {
            clear_observing_if_matches(bots, by_id, &fight.members, fight.boss_npc_id);
            summary.fights_aborted += 1;
            summary.race_aborts += 1;
            continue;
        }

        cold_state
            .pending_rb_saves
            .insert(kill.self_id, (kill.respawn_at_ms, epoch_now_ms));
        flush_pending_rb_saves(store, &mut cold_state.pending_rb_saves);

        let participant_contrib: Vec<(i64, f64, i32)> = fight
            .members
            .iter()
            .filter_map(|&id| {
                let &idx = by_id.get(&id)?;
                let b = bots.get(idx)?;
                Some((id, estimated_bot_dps(b.level, &b.role), b.level))
            })
            .collect();
        let seq = cold_state.rng_seq;
        cold_state.rng_seq = cold_state.rng_seq.wrapping_add(1);
        let seed = (u64::from(kill.self_id)).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (u64::from(kill.npc_id)).rotate_left(17)
            ^ (epoch_now_ms as u64).rotate_left(31)
            ^ seq;
        let mut rng = FastRng::from_seed(seed);
        let rolled = roll_key_gated_epic_drops(
            world,
            kill.self_id,
            kill.level,
            &participant_contrib,
            &rates,
            &mut rng,
        );
        let start_cursor = (rng.next_f64() * fight.members.len().max(1) as f64).floor() as usize;
        award_rolled_drops_atomic(
            world,
            store,
            bots,
            by_id,
            &fight.members,
            &rolled,
            start_cursor,
            epoch_now_ms,
            &mut temp_drop_summary,
        );
        award_open_world_epic_exp_sp(
            world,
            config,
            bots,
            by_id,
            &fight.members,
            kill.self_id,
            kill.level,
            &rates,
        );
        clear_observing_if_matches(bots, by_id, &fight.members, fight.boss_npc_id);
        summary.kills_completed += 1;
    }
    summary.items_awarded = temp_drop_summary.items_awarded;
    summary.adena_awarded = temp_drop_summary.adena_awarded;
    summary.awarded_drops = temp_drop_summary.awarded_drops;

    // Step 3: start new raids for live, unengaged, unsuppressed Baium / Zaken instances
    // whose real entry gate passes.
    if cold_state.active_key_gated_fights.len() < KEY_GATED_MAX_CONCURRENT_FIGHTS {
        let mut busy_boss_ids: HashSet<u32> = cold_state
            .active_key_gated_fights
            .iter()
            .map(|f| f.boss_npc_id)
            .collect();
        let mut busy_party_ids: HashSet<String> = HashSet::new();
        for f in &cold_state.active_key_gated_fights {
            busy_party_ids.insert(f.party_id.clone());
            for pid in &f.source_party_ids {
                busy_party_ids.insert(pid.clone());
            }
        }
        for f in &cold_state.active_fights {
            busy_party_ids.insert(f.party_id.clone());
        }
        let mut sorted_snaps: Vec<&KeyGatedGrandBossSnapshot> = snapshots
            .iter()
            .filter(|s| is_key_gated_snapshot_available(s))
            .collect();
        sorted_snaps.sort_unstable_by_key(|s| (s.self_id, s.npc_id));

        let mut sorted_parties: Vec<&SimParty> = parties.iter().collect();
        sorted_parties.sort_unstable_by(|a, b| a.id.cmp(&b.id));

        for snap in sorted_snaps {
            if cold_state.active_key_gated_fights.len() >= KEY_GATED_MAX_CONCURRENT_FIGHTS {
                break;
            }
            if busy_boss_ids.contains(&snap.npc_id) {
                continue;
            }
            // Zaken requires Devil_006 (21240006) open during the midnight window to enter.
            if snap.self_id == ZAKEN_SELF_ID && !snap.zaken_door_open {
                continue;
            }
            let day_regen = if snap.is_night_buffed && snap.self_id == ZAKEN_SELF_ID {
                snap.hp_regen_per_sec / crate::game_server::npc_world::ZAKEN_NIGHT_HP_REGEN_MUL
            } else {
                snap.hp_regen_per_sec
            };
            let min_day_dps =
                required_key_gated_dps(snap.max_hp, day_regen, KEY_GATED_POWER_HORIZON_SEC);
            let needs_fabric = snap.self_id == BAIUM_SELF_ID;

            let chosen = select_key_gated_raid_squad(
                &sorted_parties,
                &busy_party_ids,
                bots,
                by_id,
                excluded_ids,
                store,
                snap,
                &policy,
                needs_fabric,
                min_party_size,
                min_day_dps,
                day_regen,
                min_fight_ms,
                max_fight_ms,
                epoch_now_ms,
            );
            let Some((party_id, source_party_ids, members, finish_at_ms)) = chosen else {
                continue;
            };
            if needs_fabric {
                if !consume_blooded_fabric_for_party(store, &members) {
                    continue;
                }
                summary.fabrics_consumed = summary.fabrics_consumed.saturating_add(members.len());
            }
            for &id in &members {
                if let Some(&idx) = by_id.get(&id) {
                    if let Some(bot) = bots.get_mut(idx) {
                        bot.observing_raid = Some(snap.npc_id);
                    }
                }
            }
            if finish_at_ms.is_none() {
                summary.fights_waiting_day += 1;
            }
            busy_boss_ids.insert(snap.npc_id);
            busy_party_ids.insert(party_id.clone());
            for pid in &source_party_ids {
                busy_party_ids.insert(pid.clone());
            }
            cold_state.active_key_gated_fights.push(KeyGatedEpicFight {
                boss_npc_id: snap.npc_id,
                boss_self_id: snap.self_id,
                boss_level: snap.level,
                party_id,
                source_party_ids,
                members,
                entered_lair: true,
                started_at_ms: epoch_now_ms,
                finish_at_ms,
            });
            summary.fights_started += 1;
        }
    }

    summary.pending_rb_saves_remaining = cold_state.pending_rb_saves.len();
    summary
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::BotLifeRow;
    use l2_world_data::spawn::{
        ANTHARAS_SELF_ID, BAIUM_SELF_ID, CORE_SELF_ID, ORFEN_SELF_ID, QUEEN_ANT_SELF_ID,
        VALAKAS_SELF_ID, ZAKEN_SELF_ID, compute_grand_boss_respawn_delay_ms,
    };
    use std::path::PathBuf;
    use std::sync::OnceLock;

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
            "l2_cold_epics_{label}_{}_{}",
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
        let store = Arc::new(Mutex::new(raw_store));
        TestEnv { dir, world, store }
    }

    fn spawn_bot(
        env: &TestEnv,
        name: &str,
        level: i32,
        phase: &str,
        activity: &str,
        now_ms: i64,
    ) -> BotState {
        let mut st = env.store.lock().expect("lock store");
        let id = st
            .create_bot_character(
                &format!("epic_{name}"),
                name,
                0,
                0,
                0,
                level,
                (0, 0, 0),
                1000.0,
                1000.0,
                500.0,
                500.0,
            )
            .expect("create bot");
        st.upsert_bot_life_states(&[BotLifeRow {
            character_id: id,
            account_name: format!("epic_{name}"),
            character_name: name.to_string(),
            level,
            class_id: 0,
            pvp: 0,
            exp: 0,
            sp: 0,
            adena: 0,
            home_region: Some("human".to_string()),
            current_region: Some("human".to_string()),
            spot_id: Some("test".to_string()),
            activity: activity.to_string(),
            phase: phase.to_string(),
            loc_x: 0,
            loc_y: 0,
            loc_z: 0,
            hp: 1000.0,
            max_hp: 1000.0,
            mp: 500.0,
            max_mp: 500.0,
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
            account: format!("epic_{name}"),
            name: name.to_string(),
            class_id: 0,
            race: 0,
            sex: 0,
            level,
            exp: 0,
            sp: 0,
            adena: 0,
            hp: 1000.0,
            max_hp: 1000.0,
            mp: 500.0,
            max_mp: 500.0,
            home_region: "human".to_string(),
            current_region: "human".to_string(),
            spot_id: "test".to_string(),
            spot_x: 0,
            spot_y: 0,
            spot_z: 0,
            mob_id: 0,
            mob_name: String::new(),
            mob_level: 1.0,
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
            pvp: 0,
            party_id: None,
            dead: false,
            respawn_at_ms: 0,
            kills: 0,
            deaths: 0,
            town: "Giran".to_string(),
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
        }
    }

    fn make_index(bots: &[BotState]) -> HashMap<i64, usize> {
        bots.iter().enumerate().map(|(i, b)| (b.id, i)).collect()
    }

    fn make_snap(
        npc_id: u32,
        self_id: u32,
        level: i32,
        max_hp: f64,
        alive: bool,
        engaged: bool,
    ) -> OpenWorldGrandBossSnapshot {
        OpenWorldGrandBossSnapshot {
            npc_id,
            self_id,
            name: format!("Boss {self_id}"),
            level,
            x: 100,
            y: 200,
            z: -300,
            alive,
            hp: if alive { max_hp } else { 0.0 },
            max_hp,
            engaged,
        }
    }

    fn enabled_cfg() -> SimulationConfig {
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = true;
        cfg.bot_population.opportunistic_raids_enabled = true;
        cfg
    }

    #[test]
    fn excludes_key_gated_epics_and_enforces_gates() {
        let env = test_env("gates");
        let now = 1_700_000_000_000i64;
        let cfg = enabled_cfg();
        let mut state = ColdEpicState::default();

        // Valid party for Queen Ant (Lv40, 60k HP).
        let mut bots = vec![
            spawn_bot(&env, "ok1", 40, "cold", "hunting", now),
            spawn_bot(&env, "ok2", 41, "cold", "hunting", now),
            spawn_bot(&env, "ok3", 42, "cold", "hunting", now),
            spawn_bot(&env, "ok4", 48, "cold", "hunting", now), // boundary: boss + 8 allowed
            // Over-leveled bot (boss + 9 = 49 rejected).
            spawn_bot(&env, "hi1", 49, "cold", "hunting", now),
            // Under-leveled lowbies (Lv20 rejected).
            spawn_bot(&env, "lo1", 20, "cold", "hunting", now),
            spawn_bot(&env, "lo2", 20, "cold", "hunting", now),
            spawn_bot(&env, "lo3", 20, "cold", "hunting", now),
            spawn_bot(&env, "lo4", 20, "cold", "hunting", now),
            // Disqualified activity / phase / dead bots.
            spawn_bot(&env, "hot1", 40, "hot", "hunting", now),
            spawn_bot(&env, "siege1", 40, "cold", "siege", now),
            spawn_bot(&env, "comp1", 40, "cold", "party_companion", now),
            spawn_bot(&env, "merch1", 40, "cold", "merchant", now),
            spawn_bot(&env, "craft1", 40, "cold", "crafting", now),
        ];
        let mut dead_bot = spawn_bot(&env, "dead1", 40, "cold", "hunting", now);
        dead_bot.dead = true;
        bots.push(dead_bot);
        let by_id = make_index(&bots);

        let key_gated = [
            make_snap(1_000_010, BAIUM_SELF_ID, 75, 100_000.0, true, false),
            make_snap(1_000_011, ZAKEN_SELF_ID, 60, 100_000.0, true, false),
            make_snap(1_000_012, ANTHARAS_SELF_ID, 79, 100_000.0, true, false),
            make_snap(1_000_013, VALAKAS_SELF_ID, 85, 100_000.0, true, false),
            make_snap(1_000_014, 12002, 29, 591.0, true, false),
        ];
        let qa_engaged = [make_snap(
            1_000_001,
            QUEEN_ANT_SELF_ID,
            40,
            60_000.0,
            true,
            true,
        )];
        let party_ok = SimParty {
            id: "p_ok".to_string(),
            members: vec![bots[0].id, bots[1].id, bots[2].id, bots[3].id],
        };
        let party_small = SimParty {
            id: "p_small".to_string(),
            members: vec![bots[0].id, bots[1].id, bots[2].id],
        };
        let party_over = SimParty {
            id: "p_over".to_string(),
            members: vec![bots[0].id, bots[1].id, bots[2].id, bots[4].id],
        };
        let party_low = SimParty {
            id: "p_low".to_string(),
            members: vec![bots[5].id, bots[6].id, bots[7].id, bots[8].id],
        };
        let bad_parties: Vec<SimParty> = [9usize, 10, 11, 12, 13, 14]
            .into_iter()
            .map(|bad_idx| SimParty {
                id: format!("p_bad_{bad_idx}"),
                members: vec![bots[0].id, bots[1].id, bots[2].id, bots[bad_idx].id],
            })
            .collect();

        // Key-gated bosses and engaged Queen Ant must never start a fight.
        let s1 = tick_cold_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[party_ok.clone()],
            &HashSet::new(),
            &key_gated,
            now,
            |_| panic!("must not kill key-gated boss"),
        );
        assert_eq!(s1.fights_started, 0);
        let s2 = tick_cold_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[party_ok.clone()],
            &HashSet::new(),
            &qa_engaged,
            now,
            |_| panic!("must not kill engaged boss"),
        );
        assert_eq!(s2.fights_started, 0);

        // Under-sized, over-leveled (> +8), under-leveled, hot, siege, companion, merchant, crafting, dead parties rejected.
        let qa_open = [make_snap(
            1_000_001,
            QUEEN_ANT_SELF_ID,
            40,
            60_000.0,
            true,
            false,
        )];
        let mut rejected_parties = vec![party_small, party_over, party_low];
        rejected_parties.extend(bad_parties);
        let s3 = tick_cold_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &rejected_parties,
            &HashSet::new(),
            &qa_open,
            now,
            |_| panic!("must not kill with ineligible party"),
        );
        assert_eq!(s3.fights_started, 0);

        // Disabled config flag blocks raid starts cleanly.
        let mut disabled_cfg = cfg.clone();
        disabled_cfg.bot_population.opportunistic_raids_enabled = false;
        let s4 = tick_cold_epics(
            &env.world,
            &disabled_cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[party_ok.clone()],
            &HashSet::new(),
            &qa_open,
            now,
            |_| panic!("must not kill when disabled"),
        );
        assert_eq!(s4.fights_started, 0);

        // Valid party starts Queen Ant raid cleanly and does NOT instant-kill on tick 0.
        let s5 = tick_cold_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[party_ok],
            &HashSet::new(),
            &qa_open,
            now,
            |_| panic!("must not instant-kill on tick 0"),
        );
        assert_eq!(s5.fights_started, 1);
        assert_eq!(s5.kills_completed, 0);
        for b in &bots[..4] {
            assert_eq!(b.observing_raid, Some(1_000_001));
        }

        // Turning off config mid-fight aborts and clears observing_raid.
        let s6 = tick_cold_epics(
            &env.world,
            &disabled_cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[],
            &HashSet::new(),
            &qa_open,
            now + 1_000,
            |_| panic!("must abort when disabled"),
        );
        assert_eq!(s6.fights_aborted, 1);
        for b in &bots[..4] {
            assert_eq!(b.observing_raid, None);
        }
    }

    #[test]
    fn race_abort_grants_zero_drops_and_zero_respawn_overwrite() {
        let env = test_env("race_abort");
        let now = 1_700_000_000_000i64;
        let cfg = enabled_cfg();
        let mut state = ColdEpicState::default();
        let mut bots = vec![
            spawn_bot(&env, "r1", 40, "cold", "hunting", now),
            spawn_bot(&env, "r2", 40, "cold", "hunting", now),
            spawn_bot(&env, "r3", 40, "cold", "hunting", now),
            spawn_bot(&env, "r4", 40, "cold", "hunting", now),
        ];
        let by_id = make_index(&bots);
        let party = SimParty {
            id: "p_race".to_string(),
            members: bots.iter().map(|b| b.id).collect(),
        };
        let qa_open = [make_snap(
            1_000_001,
            QUEEN_ANT_SELF_ID,
            40,
            60_000.0,
            true,
            false,
        )];
        let started = tick_cold_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[party],
            &HashSet::new(),
            &qa_open,
            now,
            |_| panic!("must not kill on start tick"),
        );
        assert_eq!(started.fights_started, 1);
        let finish_at = state.active_fights[0].finish_at_ms;

        // Player already killed the boss before finish_at -> kill bridge returns None.
        let aborted = tick_cold_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[],
            &HashSet::new(),
            &qa_open,
            finish_at,
            |_| None,
        );
        assert_eq!(aborted.kills_completed, 0);
        assert_eq!(aborted.race_aborts, 1);
        assert_eq!(aborted.items_awarded, 0);
        assert_eq!(aborted.adena_awarded, 0);
        assert!(aborted.awarded_drops.is_empty());
        assert!(state.active_fights.is_empty());
        for b in &bots {
            assert_eq!(b.observing_raid, None);
            assert_eq!(b.exp, 0);
            assert_eq!(b.sp, 0);
            assert_eq!(b.adena, 0);
        }
        assert!(
            env.store
                .lock()
                .unwrap()
                .load_raid_boss_respawns()
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn real_reward_drop_conservation_and_respawn_round_trip() {
        let env = test_env("drops_respawn");
        let now = 1_700_000_000_000i64;
        let cfg = enabled_cfg();

        let mut total_awarded_across_bosses = 0usize;
        for (npc_id, self_id, boss_level, party_level, min_h, max_h) in [
            (1_000_001u32, QUEEN_ANT_SELF_ID, 40, 40, 19i64, 53i64),
            (1_000_002u32, CORE_SELF_ID, 50, 50, 37i64, 83i64),
            (1_000_003u32, ORFEN_SELF_ID, 50, 50, 28i64, 68i64),
        ] {
            let boss_max_hp = env
                .world
                .npc_templates
                .get(&self_id)
                .expect("real grand boss template")
                .effective_max_hp();
            let reward_table = env
                .world
                .static_world
                .get_reward(self_id)
                .expect("real reward table for open-world grand boss");
            let allowed_item_ids: HashSet<u32> = reward_table
                .rewards
                .iter()
                .flat_map(|g| g.items.iter().map(|it| it.item_id))
                .collect();
            assert!(!allowed_item_ids.is_empty());

            let mut state = ColdEpicState::default();
            let mut bots = (0..4)
                .map(|i| {
                    spawn_bot(
                        &env,
                        &format!("b_{self_id}_{i}"),
                        party_level,
                        "cold",
                        "hunting",
                        now,
                    )
                })
                .collect::<Vec<_>>();
            let by_id = make_index(&bots);
            let party = SimParty {
                id: format!("p_{self_id}"),
                members: bots.iter().map(|b| b.id).collect(),
            };
            let snap = [make_snap(
                npc_id,
                self_id,
                boss_level,
                boss_max_hp,
                true,
                false,
            )];
            let start = tick_cold_epics(
                &env.world,
                &cfg,
                &env.store,
                &mut state,
                &mut bots,
                &by_id,
                &[party],
                &HashSet::new(),
                &snap,
                now,
                |_| panic!("must not kill on start tick"),
            );
            assert_eq!(start.fights_started, 1);
            let finish_at = state.active_fights[0].finish_at_ms;
            let expected_delay = compute_grand_boss_respawn_delay_ms(self_id, 0.5).unwrap() as i64;
            let expected_respawn_at = finish_at + expected_delay;

            let done = tick_cold_epics(
                &env.world,
                &cfg,
                &env.store,
                &mut state,
                &mut bots,
                &by_id,
                &[],
                &HashSet::new(),
                &snap,
                finish_at,
                |id| {
                    assert_eq!(id, npc_id);
                    Some(OpenWorldGrandBossKill {
                        npc_id,
                        self_id,
                        level: boss_level,
                        name: format!("Boss {self_id}"),
                        x: 100,
                        y: 200,
                        z: -300,
                        respawn_at_ms: expected_respawn_at,
                    })
                },
            );
            assert_eq!(done.kills_completed, 1);
            assert_eq!(done.pending_rb_saves_remaining, 0);
            for b in &bots {
                assert_eq!(b.observing_raid, None);
            }

            // Respawn round-trip matches exact integer-hour bounds.
            let loaded: HashMap<u32, i64> = env
                .store
                .lock()
                .unwrap()
                .load_raid_boss_respawns()
                .unwrap()
                .into_iter()
                .collect();
            let persisted = *loaded.get(&self_id).expect("persisted respawn row");
            assert_eq!(persisted, expected_respawn_at);
            let delta = persisted - finish_at;
            assert_eq!(delta % 3_600_000, 0);
            assert!((min_h * 3_600_000..=max_h * 3_600_000).contains(&delta));

            // Conservation: every awarded item must originate from the boss's real reward table,
            // non-Adena items in SQLite must match awarded counts exactly, and Adena (57) must be
            // drained out of items into bot wallets with zero double-count.
            let mut expected_non_adena: HashMap<u32, i64> = HashMap::new();
            let mut expected_adena = 0i64;
            for &(_, item_id, amount) in &done.awarded_drops {
                assert!(
                    allowed_item_ids.contains(&item_id),
                    "awarded item {item_id} is not in real get_reward({self_id}) table"
                );
                assert!(amount > 0);
                if item_id == ADENA_ITEM_ID {
                    expected_adena += amount;
                } else {
                    *expected_non_adena.entry(item_id).or_insert(0) += amount;
                }
            }
            assert_eq!(done.adena_awarded, expected_adena);
            assert_eq!(bots.iter().map(|b| b.adena).sum::<i64>(), expected_adena);
            assert!(
                bots.iter().all(|b| b.sp > 0),
                "open-world grand boss kill must award real C4 SP for {self_id}"
            );

            let mut actual_non_adena: HashMap<u32, i64> = HashMap::new();
            let st = env.store.lock().unwrap();
            let bot_ids: HashSet<i64> = bots.iter().map(|b| b.id).collect();
            let persisted_adena: i64 = st
                .load_bot_life_states()
                .into_iter()
                .filter(|r| bot_ids.contains(&r.character_id))
                .map(|r| r.adena)
                .sum();
            assert_eq!(persisted_adena, expected_adena);
            for b in &bots {
                let ch = st.character_by_id(b.id).expect("bot row");
                for it in &ch.items {
                    assert_ne!(
                        it.self_id, ADENA_ITEM_ID,
                        "Adena (57) must be reconciled into wallet, not left in items"
                    );
                    *actual_non_adena.entry(it.self_id).or_insert(0) += it.amount;
                }
            }
            assert_eq!(actual_non_adena, expected_non_adena);
            total_awarded_across_bosses += done.awarded_drops.len();
        }
        assert!(
            total_awarded_across_bosses > 0,
            "expected at least one real drop across Queen Ant, Core, and Orfen"
        );
    }

    #[test]
    fn stray_adena_pre_reconciles_before_epic_drop_award() {
        let env = test_env("stray_adena_pre_reconcile");
        let now = 1_700_000_000_000i64;
        let mut bot = spawn_bot(&env, "stray_bot", 40, "cold", "hunting", now);
        let mut slot_bot = spawn_bot(&env, "slot_freed_bot", 40, "cold", "hunting", now);
        let cap = inventory_capacity(bot.race, 0);
        assert!(cap >= 3);
        let seed_bot = |st: &mut WorldStore, b: &mut BotState, dummy_count: usize| {
            st.upsert_bot_life_states(&[BotLifeRow {
                character_id: b.id,
                account_name: b.account.clone(),
                character_name: b.name.clone(),
                level: b.level,
                class_id: b.class_id as i32,
                pvp: 0,
                exp: 0,
                sp: 0,
                adena: 10_000,
                home_region: Some("human".to_string()),
                current_region: Some("human".to_string()),
                spot_id: Some("test".to_string()),
                activity: b.activity.clone(),
                phase: b.phase.clone(),
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                hp: 1000.0,
                max_hp: 1000.0,
                mp: 500.0,
                max_mp: 500.0,
                party_id: None,
                stats_json: "{}".to_string(),
                activity_started_at: Some(now),
                next_resolve_at: Some(now),
                last_resolved_at: Some(now),
                updated_at: now,
            }])
            .expect("set initial wallet");
            let mut seed_items = Vec::with_capacity(dummy_count + 1);
            for _ in 0..dummy_count {
                seed_items.push((
                    b.id,
                    AddItemSpec {
                        self_id: 2,
                        name: "Long Sword".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                ));
            }
            seed_items.push((
                b.id,
                AddItemSpec {
                    self_id: ADENA_ITEM_ID,
                    name: "Adena".to_string(),
                    amount: 2_500,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            ));
            st.add_items_atomic(&seed_items)
                .expect("fill inventory with dummy items and stray adena");
            b.adena = 10_000;
        };
        {
            let mut st = env.store.lock().expect("lock store");
            // `bot` has 2 free slots after pre-reconcile (for dropped Adena + Stem).
            seed_bot(&mut st, &mut bot, cap - 2);
            // `slot_bot` is at exact capacity; draining stray Adena must free 1 slot for Stem.
            seed_bot(&mut st, &mut slot_bot, cap - 1);
        }

        // Case 1: stray Adena (2,500) + dropped Adena (7,000) + non-Adena item (Stem 1864 x3).
        let mut bots = vec![bot];
        let by_id = make_index(&bots);
        let members = vec![bots[0].id];
        let rolled = vec![
            RolledEpicDrop {
                item_id: ADENA_ITEM_ID,
                amount: 7_000,
            },
            RolledEpicDrop {
                item_id: 1864,
                amount: 3,
            },
        ];
        let mut summary = ColdEpicSummary::default();
        award_rolled_drops_atomic(
            &env.world,
            &env.store,
            &mut bots,
            &by_id,
            &members,
            &rolled,
            0,
            now,
            &mut summary,
        );
        // Wallet receives stray 2,500 + dropped 7,000, while summary attributes only dropped 7,000.
        assert_eq!(summary.adena_awarded, 7_000);
        assert_eq!(bots[0].adena, 19_500);
        assert_eq!(
            summary.awarded_drops,
            vec![(bots[0].id, ADENA_ITEM_ID, 7_000), (bots[0].id, 1864, 3)]
        );

        // Case 2: full inventory where draining stray Adena frees the single slot for Stem 1864 x3.
        let mut slot_bots = vec![slot_bot];
        let slot_by_id = make_index(&slot_bots);
        let slot_members = vec![slot_bots[0].id];
        let slot_rolled = vec![RolledEpicDrop {
            item_id: 1864,
            amount: 3,
        }];
        let mut slot_summary = ColdEpicSummary::default();
        award_rolled_drops_atomic(
            &env.world,
            &env.store,
            &mut slot_bots,
            &slot_by_id,
            &slot_members,
            &slot_rolled,
            0,
            now,
            &mut slot_summary,
        );
        assert_eq!(slot_summary.adena_awarded, 0);
        assert_eq!(slot_bots[0].adena, 12_500);
        assert_eq!(slot_summary.awarded_drops, vec![(slot_bots[0].id, 1864, 3)]);

        let st = env.store.lock().expect("lock store");
        let life_adena = |id: i64| {
            st.load_bot_life_states()
                .into_iter()
                .find(|r| r.character_id == id)
                .map_or(0, |r| r.adena)
        };
        assert_eq!(life_adena(bots[0].id), 19_500);
        assert_eq!(life_adena(slot_bots[0].id), 12_500);
        for id in [bots[0].id, slot_bots[0].id] {
            let ch = st.character_by_id(id).expect("bot row");
            assert!(
                ch.items.iter().all(|it| it.self_id != ADENA_ITEM_ID),
                "no stray or dropped Adena may remain in items"
            );
            let stem_total: i64 = ch
                .items
                .iter()
                .filter(|it| it.self_id == 1864)
                .map(|it| it.amount)
                .sum();
            assert_eq!(stem_total, 3);
        }
    }

    #[test]
    fn wounded_boss_with_empty_hate_is_rejected_and_aborts_active_fight() {
        let env = test_env("wounded_boss_reject");
        let now = 1_700_000_000_000i64;
        let cfg = enabled_cfg();
        let mut state = ColdEpicState::default();
        let mut bots = (0..4)
            .map(|i| spawn_bot(&env, &format!("w{i}"), 40, "cold", "hunting", now))
            .collect::<Vec<_>>();
        let by_id = make_index(&bots);
        let party = SimParty {
            id: "p_wounded".to_string(),
            members: bots.iter().map(|b| b.id).collect(),
        };

        let mut qa_wounded = make_snap(1_000_001, QUEEN_ANT_SELF_ID, 40, 60_000.0, true, false);
        qa_wounded.hp = 59_990.0;
        let mut qa_nan = make_snap(1_000_001, QUEEN_ANT_SELF_ID, 40, 60_000.0, true, false);
        qa_nan.max_hp = f64::NAN;
        let qa_zero_max = make_snap(1_000_001, QUEEN_ANT_SELF_ID, 40, 0.0, true, false);
        assert!(is_boss_snapshot_engaged(&qa_wounded));
        assert!(is_boss_snapshot_engaged(&qa_nan));
        assert!(!is_boss_snapshot_engaged(&qa_zero_max));

        let s_wounded = tick_cold_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[party.clone()],
            &HashSet::new(),
            &[qa_wounded.clone()],
            now,
            |_| panic!("must not kill wounded boss"),
        );
        assert_eq!(s_wounded.fights_started, 0);
        let s_nan = tick_cold_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[party.clone()],
            &HashSet::new(),
            &[qa_nan],
            now,
            |_| panic!("must not kill non-finite-HP boss"),
        );
        assert_eq!(s_nan.fights_started, 0);

        let qa_full = make_snap(1_000_001, QUEEN_ANT_SELF_ID, 40, 60_000.0, true, false);
        let s_start = tick_cold_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[party],
            &HashSet::new(),
            &[qa_full],
            now,
            |_| panic!("must not instant-kill on start tick"),
        );
        assert_eq!(s_start.fights_started, 1);

        let s_abort = tick_cold_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[],
            &HashSet::new(),
            &[qa_wounded],
            now + 1_000,
            |_| panic!("must abort active fight when boss becomes wounded"),
        );
        assert_eq!(s_abort.fights_aborted, 1);
        assert_eq!(s_abort.race_aborts, 1);
        assert_eq!(s_abort.kills_completed, 0);
        assert!(state.active_fights.is_empty());
        assert!(bots.iter().all(|b| b.observing_raid.is_none()));
    }

    #[test]
    fn party_starts_with_eligible_subset_and_rejects_under_strength() {
        let env = test_env("eligible_subset");
        let now = 1_700_000_000_000i64;
        let cfg = enabled_cfg();
        let mut state = ColdEpicState::default();
        let mut bots = (0..4)
            .map(|i| spawn_bot(&env, &format!("sub{i}"), 40, "cold", "hunting", now))
            .collect::<Vec<_>>();
        bots.push(spawn_bot(&env, "sub_shop", 40, "cold", "shopping", now));
        let by_id = make_index(&bots);
        let qa_open = [make_snap(
            1_000_001,
            QUEEN_ANT_SELF_ID,
            40,
            60_000.0,
            true,
            false,
        )];

        // Negative control: 4-member party with only 3 eligible members must be rejected.
        let p_under = SimParty {
            id: "p_under".to_string(),
            members: vec![bots[0].id, bots[1].id, bots[2].id, bots[4].id],
        };
        let s_under = tick_cold_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[p_under],
            &HashSet::new(),
            &qa_open,
            now,
            |_| panic!("under-strength eligible subset must not start"),
        );
        assert_eq!(s_under.fights_started, 0);
        assert!(bots.iter().all(|b| b.observing_raid.is_none()));

        // Positive control: 5-member party with 4 eligible + 1 shopping bot starts with only the 4.
        let p_five = SimParty {
            id: "p_five".to_string(),
            members: bots.iter().map(|b| b.id).collect(),
        };
        let s_ok = tick_cold_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[p_five],
            &HashSet::new(),
            &qa_open,
            now + 1_000,
            |_| panic!("must not instant-kill on start tick"),
        );
        assert_eq!(s_ok.fights_started, 1);
        assert_eq!(state.active_fights[0].members.len(), 4);
        assert!(!state.active_fights[0].members.contains(&bots[4].id));
        for b in &bots[..4] {
            assert_eq!(b.observing_raid, Some(1_000_001));
        }
        assert_eq!(bots[4].observing_raid, None);
    }

    fn grant_blooded_fabric(env: &TestEnv, bot_id: i64, amount: i64) {
        let mut st = env.store.lock().expect("lock store");
        st.add_item(
            bot_id,
            AddItemSpec {
                self_id: BLOODED_FABRIC_ITEM_ID,
                name: "Blooded Fabric".to_string(),
                amount,
                enchant: 0,
                slot: 0,
                stackable: true,
            },
        )
        .expect("grant Blooded Fabric (4295)");
    }

    fn fabric_count(store: &WorldStore, bot_id: i64) -> i64 {
        store
            .character_by_id(bot_id)
            .map(|ch| {
                ch.items
                    .iter()
                    .filter(|it| it.self_id == BLOODED_FABRIC_ITEM_ID)
                    .map(|it| it.amount)
                    .sum()
            })
            .unwrap_or(0)
    }

    fn make_key_snap(
        world: &LoadedWorldData,
        npc_id: u32,
        self_id: u32,
        hp_regen_per_sec: f64,
        is_night_buffed: bool,
        zaken_door_open: bool,
        live_minion_count: usize,
        engaged: bool,
    ) -> KeyGatedGrandBossSnapshot {
        let tmpl = world.npc_templates.get(&self_id).expect("real epic template");
        let max_hp = tmpl.effective_max_hp();
        KeyGatedGrandBossSnapshot {
            npc_id,
            self_id,
            name: tmpl.name.clone(),
            level: tmpl.level,
            x: 100,
            y: 200,
            z: -300,
            alive: true,
            suppressed: false,
            hp: max_hp,
            max_hp,
            hp_regen_per_sec,
            is_night_buffed,
            zaken_door_open,
            live_minion_count,
            engaged,
            pending_respawn: false,
        }
    }

    #[test]
    fn baium_key_gate_consumes_blooded_fabric_drops_ring_and_persists_respawn() {
        let env = test_env("baium_key_gate");
        let now = 1_700_000_000_000i64;
        let cfg = enabled_cfg();
        let mut state = ColdEpicState::default();
        let baium_tmpl = env.world.npc_templates.get(&BAIUM_SELF_ID).expect("Baium template");
        assert_eq!(baium_tmpl.level, 75);
        let baium_regen = (baium_tmpl.rev_hp / 3.0).max(0.0);
        let baium_snap = make_key_snap(
            &env.world,
            1_000_100,
            BAIUM_SELF_ID,
            baium_regen,
            false,
            false,
            5,
            false,
        );
        let allowed_ids: HashSet<u32> = env
            .world
            .static_world
            .get_reward(BAIUM_SELF_ID)
            .expect("Baium real reward table")
            .rewards
            .iter()
            .flat_map(|g| g.items.iter().map(|it| it.item_id))
            .collect();
        assert!(allowed_ids.contains(&6658), "Baium reward table must include Ring of Baium (6658)");

        let mut bots: Vec<BotState> = (0..8)
            .map(|i| spawn_bot(&env, &format!("baium_{i}"), 75, "cold", "hunting", now))
            .collect();
        let mut low_bots: Vec<BotState> = (0..7)
            .map(|i| spawn_bot(&env, &format!("baium_lo_{i}"), 60, "cold", "hunting", now))
            .collect();
        bots.append(&mut low_bots);
        let by_id = make_index(&bots);

        let p_small = SimParty {
            id: "p_small".to_string(),
            members: bots[0..4].iter().map(|b| b.id).collect(),
        };
        let p_low = SimParty {
            id: "p_low".to_string(),
            members: bots[8..15].iter().map(|b| b.id).collect(),
        };
        let p_seven = SimParty {
            id: "p_seven".to_string(),
            members: bots[0..7].iter().map(|b| b.id).collect(),
        };
        let p_eight = SimParty {
            id: "p_eight".to_string(),
            members: bots[0..8].iter().map(|b| b.id).collect(),
        };

        // 1. Negative: 0 fabrics on Lv75 raid group -> blocked.
        let s0 = tick_key_gated_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[p_seven.clone()],
            &HashSet::new(),
            &[baium_snap.clone()],
            now,
            |_| panic!("Baium must not be killed without Blooded Fabric"),
        );
        assert_eq!(s0.fights_started, 0);
        assert_eq!(s0.fabrics_consumed, 0);

        // Grant fabrics to 6/8 Lv75 bots (bot 0 gets 2 stacked) and all 7 under-leveled bots.
        grant_blooded_fabric(&env, bots[0].id, 2);
        for b in &bots[1..6] {
            grant_blooded_fabric(&env, b.id, 1);
        }
        for b in &bots[8..15] {
            grant_blooded_fabric(&env, b.id, 1);
        }

        // 2. Negative: under-sized (4-man), under-leveled (Lv60), and 6/7 keyed parties -> blocked, 0 consumed.
        let s1 = tick_key_gated_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[p_small, p_low, p_seven],
            &HashSet::new(),
            &[baium_snap.clone()],
            now,
            |_| panic!("ineligible party must not start or consume fabric"),
        );
        assert_eq!(s1.fights_started, 0);
        assert_eq!(s1.fabrics_consumed, 0);
        {
            let st = env.store.lock().unwrap();
            assert_eq!(fabric_count(&st, bots[0].id), 2);
            for b in &bots[1..6] {
                assert_eq!(fabric_count(&st, b.id), 1);
            }
            for b in &bots[8..15] {
                assert_eq!(fabric_count(&st, b.id), 1);
            }
        }

        // 3. Positive control with unkeyed 8th member: grant 7th fabric to bot 6 -> only bots 0..7 enter and consume 1 each.
        grant_blooded_fabric(&env, bots[6].id, 1);
        let s_start = tick_key_gated_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[p_eight],
            &HashSet::new(),
            &[baium_snap.clone()],
            now,
            |_| panic!("must not instant-kill Baium on tick 0"),
        );
        assert_eq!(s_start.fights_started, 1);
        assert_eq!(s_start.kills_completed, 0);
        assert_eq!(s_start.fabrics_consumed, 7);
        assert_eq!(state.active_key_gated_fights[0].members.len(), 7);
        assert!(!state.active_key_gated_fights[0].members.contains(&bots[7].id));
        for b in &bots[0..7] {
            assert_eq!(b.observing_raid, Some(1_000_100));
        }
        assert_eq!(bots[7].observing_raid, None);
        {
            let st = env.store.lock().unwrap();
            assert_eq!(fabric_count(&st, bots[0].id), 1, "stacked 2 fabrics must decrement to 1");
            for b in &bots[1..7] {
                assert_eq!(fabric_count(&st, b.id), 0, "consumed fabric must be gone in SQLite");
            }
            assert_eq!(fabric_count(&st, bots[7].id), 0);
        }

        // 4. Kill completion at finish_at_ms -> real reward table drops Ring of Baium (6658),
        //    persists exact integer-hour respawn in [120h, 216h], awards SP, clears observing_raid.
        let finish_at = state.active_key_gated_fights[0].finish_at_ms.expect("Baium finish timer");
        assert!(finish_at - now >= DEFAULT_MIN_FIGHT_MS && finish_at - now <= KEY_GATED_MAX_FIGHT_MS);
        let expected_delay = compute_grand_boss_respawn_delay_ms(BAIUM_SELF_ID, 0.5).unwrap() as i64;
        let expected_respawn_at = finish_at + expected_delay;

        let s_done = tick_key_gated_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[],
            &HashSet::new(),
            &[baium_snap],
            finish_at,
            |id| {
                assert_eq!(id, 1_000_100);
                Some(OpenWorldGrandBossKill {
                    npc_id: 1_000_100,
                    self_id: BAIUM_SELF_ID,
                    level: 75,
                    name: "Baium".to_string(),
                    x: 115_213,
                    y: 16_623,
                    z: 10_080,
                    respawn_at_ms: expected_respawn_at,
                })
            },
        );
        assert_eq!(s_done.kills_completed, 1);
        assert_eq!(s_done.pending_rb_saves_remaining, 0);
        assert!(bots[0..7].iter().all(|b| b.observing_raid.is_none() && b.sp > 0));
        assert!(
            s_done.awarded_drops.iter().any(|&(_, item_id, amt)| item_id == 6658 && amt == 1),
            "expected real Ring of Baium (6658) drop, got {:?}",
            s_done.awarded_drops
        );
        for &(_, item_id, amt) in &s_done.awarded_drops {
            assert!(allowed_ids.contains(&item_id), "unexpected item {item_id}");
            assert!(amt > 0);
        }

        // Verify persisted Ring of Baium + respawn survives fresh reopen of SQLite DB.
        let db_path = env.dir.join("world.sqlite");
        let (reopened, _) = WorldStore::open(&db_path).expect("reopen SQLite store");
        let loaded: HashMap<u32, i64> = reopened
            .load_raid_boss_respawns()
            .unwrap()
            .into_iter()
            .collect();
        let persisted_ts = *loaded.get(&BAIUM_SELF_ID).expect("Baium raid_boss_state persisted");
        assert_eq!(persisted_ts, expected_respawn_at);
        let delta = persisted_ts - finish_at;
        assert_eq!(delta % 3_600_000, 0);
        assert!((120 * 3_600_000..=216 * 3_600_000).contains(&delta));
        let ring_count: i64 = bots[0..7]
            .iter()
            .map(|b| {
                reopened
                    .character_by_id(b.id)
                    .expect("bot row")
                    .items
                    .iter()
                    .filter(|it| it.self_id == 6658)
                    .map(|it| it.amount)
                    .sum::<i64>()
            })
            .sum();
        assert_eq!(ring_count, 1, "exactly one Ring of Baium (6658) must persist in SQLite");

        // Re-raid attempt on suppressed / pending-respawn Baium must NOT start or consume fabric.
        grant_blooded_fabric(&env, bots[0].id, 1);
        for b in &bots[1..7] {
            grant_blooded_fabric(&env, b.id, 1);
        }
        let mut suppressed_snap = make_key_snap(
            &env.world,
            1_000_100,
            BAIUM_SELF_ID,
            baium_regen,
            false,
            false,
            0,
            false,
        );
        suppressed_snap.suppressed = true;
        suppressed_snap.alive = false;
        suppressed_snap.pending_respawn = true;
        let p_retry = SimParty {
            id: "p_retry".to_string(),
            members: bots[0..7].iter().map(|b| b.id).collect(),
        };
        let s_retry = tick_key_gated_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[p_retry],
            &HashSet::new(),
            &[suppressed_snap],
            finish_at + 60_000,
            |_| panic!("already-killed Baium must never be double-killed"),
        );
        assert_eq!(s_retry.fights_started, 0);
        assert_eq!(s_retry.fabrics_consumed, 0);
        assert_eq!(fabric_count(&env.store.lock().unwrap(), bots[0].id), 2);
    }

    #[test]
    fn zaken_door_and_night_regen_gate_drops_earring_and_persists_respawn() {
        let env = test_env("zaken_gate");
        let now = 1_700_000_000_000i64;
        let cfg = enabled_cfg();
        let mut state = ColdEpicState::default();
        let zaken_tmpl = env.world.npc_templates.get(&ZAKEN_SELF_ID).expect("Zaken template");
        assert_eq!(zaken_tmpl.level, 60);
        let day_regen = (zaken_tmpl.rev_hp / 3.0).max(0.0);
        let night_regen = day_regen * crate::game_server::npc_world::ZAKEN_NIGHT_HP_REGEN_MUL;

        let allowed_ids: HashSet<u32> = env
            .world
            .static_world
            .get_reward(ZAKEN_SELF_ID)
            .expect("Zaken real reward table")
            .rewards
            .iter()
            .flat_map(|g| g.items.iter().map(|it| it.item_id))
            .collect();
        assert!(
            allowed_ids.contains(&6659),
            "Zaken reward table must include Zaken's Earring (6659)"
        );

        let mut bots: Vec<BotState> = (0..9)
            .map(|i| spawn_bot(&env, &format!("zak_{i}"), 60, "cold", "hunting", now))
            .collect();
        let mut over_bots: Vec<BotState> = (0..7)
            .map(|i| spawn_bot(&env, &format!("zak_hi_{i}"), 69, "cold", "hunting", now))
            .collect();
        bots.append(&mut over_bots);
        let by_id = make_index(&bots);
        let p_nine = SimParty {
            id: "p_nine".to_string(),
            members: bots[0..9].iter().map(|b| b.id).collect(),
        };
        let p_six = SimParty {
            id: "p_six".to_string(),
            members: bots[0..6].iter().map(|b| b.id).collect(),
        };
        let p_over = SimParty {
            id: "p_over".to_string(),
            members: bots[9..16].iter().map(|b| b.id).collect(),
        };

        // 1. Closed Devil_006 door blocks entry even for a full 9-man Lv60 party.
        let closed_snap = make_key_snap(&env.world, 1_000_200, ZAKEN_SELF_ID, night_regen, true, false, 0, false);
        let s_closed = tick_key_gated_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[p_nine.clone()],
            &HashSet::new(),
            &[closed_snap],
            now,
            |_| panic!("Zaken must be blocked when Devil_006 (21240006) is closed"),
        );
        assert_eq!(s_closed.fights_started, 0);

        // 2. Open door still rejects under-sized (6-man) and over-leveled (Lv69 > 60+8) parties.
        let open_night_snap = make_key_snap(&env.world, 1_000_200, ZAKEN_SELF_ID, night_regen, true, true, 0, false);
        let s_bad = tick_key_gated_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[p_six, p_over],
            &HashSet::new(),
            &[open_night_snap.clone()],
            now,
            |_| panic!("ineligible party must not enter Zaken"),
        );
        assert_eq!(s_bad.fights_started, 0);

        // 3. Midnight entry (door open + night 20x regen = 5,331.2 HP/s): party enters and WAITS for daybreak.
        let s_enter = tick_key_gated_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[p_nine],
            &HashSet::new(),
            &[open_night_snap],
            now,
            |_| panic!("9-man Lv60 party cannot out-DPS Zaken 20x night regen"),
        );
        assert_eq!(s_enter.fights_started, 1);
        assert_eq!(s_enter.fights_waiting_day, 1);
        assert_eq!(state.active_key_gated_fights[0].finish_at_ms, None);

        // Door closes at 00:12 while still night -> party stays inside waiting for daybreak, never kills at night.
        let closed_night_snap = make_key_snap(&env.world, 1_000_200, ZAKEN_SELF_ID, night_regen, true, false, 0, false);
        let s_wait = tick_key_gated_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[],
            &HashSet::new(),
            &[closed_night_snap.clone()],
            now + 600_000,
            |_| panic!("Zaken must not be killed while 20x night regen exceeds party DPS"),
        );
        assert_eq!(s_wait.kills_completed, 0);
        assert_eq!(s_wait.fights_waiting_day, 1);
        assert_eq!(state.active_key_gated_fights[0].finish_at_ms, None);

        // 4. Daybreak (05:00 -> 1x regen = 266.6 HP/s, door closed): net DPS timer arms using real regen.
        let day_time = now + 3_000_000;
        let closed_day_snap = make_key_snap(&env.world, 1_000_200, ZAKEN_SELF_ID, day_regen, false, false, 0, false);
        let s_day = tick_key_gated_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[],
            &HashSet::new(),
            &[closed_day_snap.clone()],
            day_time,
            |_| panic!("must not instant-kill Zaken on first daytime tick"),
        );
        assert_eq!(s_day.kills_completed, 0);
        let finish_at = state.active_key_gated_fights[0].finish_at_ms.expect("daytime finish timer armed");
        let dur = finish_at - day_time;
        assert!(dur > 550_000 && dur < 650_000, "expected ~602s fight for 9x Lv60 vs Zaken day regen, got {dur}ms");

        let expected_delay = compute_grand_boss_respawn_delay_ms(ZAKEN_SELF_ID, 0.5).unwrap() as i64;
        let expected_respawn_at = finish_at + expected_delay;
        let s_done = tick_key_gated_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[],
            &HashSet::new(),
            &[closed_day_snap],
            finish_at,
            |id| {
                assert_eq!(id, 1_000_200);
                Some(OpenWorldGrandBossKill {
                    npc_id: 1_000_200,
                    self_id: ZAKEN_SELF_ID,
                    level: 60,
                    name: "Zaken".to_string(),
                    x: 55_275,
                    y: 218_880,
                    z: -3_217,
                    respawn_at_ms: expected_respawn_at,
                })
            },
        );
        assert_eq!(s_done.kills_completed, 1);
        assert_eq!(s_done.pending_rb_saves_remaining, 0);
        assert!(bots[0..9].iter().all(|b| b.observing_raid.is_none() && b.sp > 0));
        assert!(
            s_done.awarded_drops.iter().any(|&(_, item_id, amt)| item_id == 6659 && amt == 1),
            "expected real Zaken's Earring (6659) drop, got {:?}",
            s_done.awarded_drops
        );

        let mut expected_adena = 0i64;
        let mut expected_non_adena: HashMap<u32, i64> = HashMap::new();
        for &(_, item_id, amt) in &s_done.awarded_drops {
            assert!(allowed_ids.contains(&item_id), "unexpected item {item_id}");
            if item_id == ADENA_ITEM_ID {
                expected_adena += amt;
            } else {
                *expected_non_adena.entry(item_id).or_insert(0) += amt;
            }
        }
        assert!(expected_adena > 0, "Zaken drops 7x 100% Adena groups");
        assert_eq!(s_done.adena_awarded, expected_adena);
        assert_eq!(bots[0..9].iter().map(|b| b.adena).sum::<i64>(), expected_adena);

        let st = env.store.lock().unwrap();
        let mut actual_non_adena: HashMap<u32, i64> = HashMap::new();
        for b in &bots[0..9] {
            let ch = st.character_by_id(b.id).expect("bot row");
            for it in &ch.items {
                assert_ne!(it.self_id, ADENA_ITEM_ID, "Adena (57) must reconcile into wallet");
                *actual_non_adena.entry(it.self_id).or_insert(0) += it.amount;
            }
        }
        assert_eq!(actual_non_adena, expected_non_adena);
        let loaded: HashMap<u32, i64> = st.load_raid_boss_respawns().unwrap().into_iter().collect();
        let persisted = *loaded.get(&ZAKEN_SELF_ID).expect("Zaken respawn persisted");
        assert_eq!(persisted, expected_respawn_at);
        let delta = persisted - finish_at;
        assert_eq!(delta % 3_600_000, 0);
        assert!((40 * 3_600_000..=80 * 3_600_000).contains(&delta));
        drop(st);

        // Night-wait timeout negative control: a party stuck past KEY_GATED_MAX_NIGHT_WAIT_MS aborts cleanly.
        let mut timeout_state = ColdEpicState::default();
        let p_timeout = SimParty {
            id: "p_timeout".to_string(),
            members: bots[0..9].iter().map(|b| b.id).collect(),
        };
        let open_night_2 = make_key_snap(&env.world, 1_000_201, ZAKEN_SELF_ID, night_regen, true, true, 0, false);
        assert_eq!(
            tick_key_gated_epics(
                &env.world,
                &cfg,
                &env.store,
                &mut timeout_state,
                &mut bots,
                &by_id,
                &[p_timeout],
                &HashSet::new(),
                &[open_night_2],
                now,
                |_| panic!("must wait during night"),
            )
            .fights_started,
            1
        );
        let s_timeout = tick_key_gated_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut timeout_state,
            &mut bots,
            &by_id,
            &[],
            &HashSet::new(),
            &[closed_night_snap],
            now + KEY_GATED_MAX_NIGHT_WAIT_MS + 1,
            |_| panic!("must abort instead of killing on night-wait timeout"),
        );
        assert_eq!(s_timeout.fights_aborted, 1);
        assert_eq!(s_timeout.kills_completed, 0);
        assert!(bots[0..9].iter().all(|b| b.observing_raid.is_none()));
    }

    #[test]
    fn antharas_and_valakas_stay_honestly_gated_and_never_killed() {
        let env = test_env("alliance_epics");
        let now = 1_700_000_000_000i64;
        let cfg = enabled_cfg();
        let mut state = ColdEpicState::default();

        let antharas = env.world.npc_templates.get(&ANTHARAS_SELF_ID).expect("Antharas template");
        let valakas = env.world.npc_templates.get(&VALAKAS_SELF_ID).expect("Valakas template");
        let antharas_hp = antharas.effective_max_hp();
        let valakas_hp = valakas.effective_max_hp();
        let antharas_regen = antharas.rev_hp / 3.0;
        let valakas_regen = valakas.rev_hp / 3.0;
        assert!((antharas_hp - 13_090_000.0).abs() < 1.0, "must keep real Antharas HP");
        assert!((valakas_hp - 16_660_000.0).abs() < 1.0, "must keep real Valakas HP");
        assert!(required_key_gated_dps(antharas_hp, antharas_regen, 900.0) > 15_000.0);
        assert!(required_key_gated_dps(antharas_hp, antharas_regen, 3_600.0) > 4_400.0);
        assert!(required_key_gated_dps(valakas_hp, valakas_regen, 900.0) > 19_000.0);
        assert!(required_key_gated_dps(valakas_hp, valakas_regen, 3_600.0) > 5_500.0);
        assert!(!is_raidable_key_gated_grand_boss(ANTHARAS_SELF_ID));
        assert!(!is_raidable_key_gated_grand_boss(VALAKAS_SELF_ID));

        let mut bots: Vec<BotState> = (0..9)
            .map(|i| spawn_bot(&env, &format!("ally_{i}"), 79, "cold", "hunting", now))
            .collect();
        for b in &bots {
            grant_blooded_fabric(&env, b.id, 1);
        }
        let by_id = make_index(&bots);
        let p_nine = SimParty {
            id: "p_ally".to_string(),
            members: bots.iter().map(|b| b.id).collect(),
        };
        let snaps = [
            make_key_snap(&env.world, 1_000_300, ANTHARAS_SELF_ID, antharas_regen, false, false, 0, false),
            make_key_snap(&env.world, 1_000_301, VALAKAS_SELF_ID, valakas_regen, false, false, 0, false),
        ];
        let s = tick_key_gated_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[p_nine],
            &HashSet::new(),
            &snaps,
            now,
            |_| panic!("Antharas and Valakas must never be downed by a single party"),
        );
        assert_eq!(s.fights_started, 0);
        assert_eq!(s.kills_completed, 0);
        assert_eq!(s.fabrics_consumed, 0);
        assert_eq!(s.skipped_alliance_epics, 2);
        assert!(env.store.lock().unwrap().load_raid_boss_respawns().unwrap().is_empty());
    }

    #[test]
    fn key_gated_race_abort_grants_zero_drops_and_zero_respawn_overwrite() {
        let env = test_env("key_race_abort");
        let now = 1_700_000_000_000i64;
        let cfg = enabled_cfg();
        let mut state = ColdEpicState::default();
        let baium_regen = env.world.npc_templates.get(&BAIUM_SELF_ID).unwrap().rev_hp / 3.0;
        let baium_snap = make_key_snap(&env.world, 1_000_400, BAIUM_SELF_ID, baium_regen, false, false, 5, false);
        let mut bots: Vec<BotState> = (0..7)
            .map(|i| spawn_bot(&env, &format!("kr_{i}"), 75, "cold", "hunting", now))
            .collect();
        for b in &bots {
            grant_blooded_fabric(&env, b.id, 1);
        }
        let by_id = make_index(&bots);
        let p_seven = SimParty {
            id: "p_kr".to_string(),
            members: bots.iter().map(|b| b.id).collect(),
        };
        let started = tick_key_gated_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[p_seven],
            &HashSet::new(),
            &[baium_snap.clone()],
            now,
            |_| panic!("must not kill on start tick"),
        );
        assert_eq!(started.fights_started, 1);
        let finish_at = state.active_key_gated_fights[0].finish_at_ms.expect("finish_at");

        let aborted = tick_key_gated_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &mut bots,
            &by_id,
            &[],
            &HashSet::new(),
            &[baium_snap],
            finish_at,
            |_| None,
        );
        assert_eq!(aborted.kills_completed, 0);
        assert_eq!(aborted.race_aborts, 1);
        assert_eq!(aborted.items_awarded, 0);
        assert!(aborted.awarded_drops.is_empty());
        assert!(state.active_key_gated_fights.is_empty());
        assert!(bots.iter().all(|b| b.observing_raid.is_none() && b.exp == 0 && b.sp == 0));
        assert!(env.store.lock().unwrap().load_raid_boss_respawns().unwrap().is_empty());
    }

    #[test]
    fn autonomous_cold_q348_acquires_max_one_fabric_enforces_level_cooldown_and_olympiad() {
        let env = test_env("cold_q348");
        let now = 1_700_000_000_000i64;
        let cfg = enabled_cfg();
        let mut state = ColdEpicState::default();

        let lv59 = spawn_bot(&env, "q348_lo59", 59, "cold", "hunting", now);
        let olymp = spawn_bot(&env, "q348_olymp", 75, "cold", "hunting", now);
        let town = spawn_bot(&env, "q348_town", 75, "cold", "shopping", now);
        let has_one = spawn_bot(&env, "q348_has1", 75, "cold", "hunting", now);
        let equipped_one = spawn_bot(&env, "q348_equip1", 75, "cold", "hunting", now);
        let mut low_hp = spawn_bot(&env, "q348_lowhp", 75, "cold", "hunting", now);
        low_hp.hp = low_hp.max_hp * 0.50;
        let mut low_mp = spawn_bot(&env, "q348_lowmp", 75, "cold", "hunting", now);
        low_mp.mp = low_mp.max_mp * 0.20;
        let full_inv = spawn_bot(&env, "q348_full", 75, "cold", "hunting", now);
        let ok1 = spawn_bot(&env, "q348_ok1", 60, "cold", "hunting", now); // exact min level 60
        let ok2 = spawn_bot(&env, "q348_ok2", 75, "cold", "hunting", now);
        let ok3 = spawn_bot(&env, "q348_ok3", 75, "cold", "hunting", now);

        grant_blooded_fabric(&env, has_one.id, 1);
        grant_blooded_fabric(&env, equipped_one.id, 1);
        {
            let mut st = env.store.lock().unwrap();
            let eq_row = st
                .character_by_id(equipped_one.id)
                .expect("equipped_one char")
                .items
                .into_iter()
                .find(|it| it.self_id == BLOODED_FABRIC_ITEM_ID)
                .expect("equipped_one fabric")
                .id;
            st.set_item_equip_state(equipped_one.id, eq_row, true, 0)
                .expect("equip fabric");
            let ch = st.character_by_id(full_inv.id).expect("full_inv char");
            let cap = inventory_capacity(ch.race, 0);
            for slot_i in 0..cap {
                st.add_item(
                    full_inv.id,
                    AddItemSpec {
                        self_id: 20_000 + slot_i as u32,
                        name: format!("Filler {slot_i}"),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .expect("fill inventory slot");
            }
        }

        let bots = vec![
            lv59,
            olymp,
            town,
            has_one,
            equipped_one,
            low_hp,
            low_mp,
            full_inv,
            ok1,
            ok2,
            ok3,
        ];
        let mut olympiad_busy = HashSet::new();
        olympiad_busy.insert(bots[1].id);

        // Disabled config must grant zero fabrics.
        let mut disabled = cfg.clone();
        disabled.bot_population.opportunistic_raids_enabled = false;
        assert_eq!(
            tick_cold_q348_fabrics(&env.world, &disabled, &env.store, &mut state, &bots, &olympiad_busy, now),
            0
        );

        // Tick 1: bounded batch Q348_MAX_PER_REVIEW = 2 -> ok1 (Lv60) & ok2 (Lv75) only.
        assert_eq!(
            tick_cold_q348_fabrics(&env.world, &cfg, &env.store, &mut state, &bots, &olympiad_busy, now),
            Q348_MAX_PER_REVIEW
        );
        // Tick 2: ok3 acquires 1 fabric; ok1/ok2/has_one/equipped_one stay capped at 1; ineligible bots stay at 0.
        assert_eq!(
            tick_cold_q348_fabrics(&env.world, &cfg, &env.store, &mut state, &bots, &olympiad_busy, now + 30_000),
            1
        );
        // Tick 3: nothing left to award.
        assert_eq!(
            tick_cold_q348_fabrics(&env.world, &cfg, &env.store, &mut state, &bots, &olympiad_busy, now + 60_000),
            0
        );
        {
            let st = env.store.lock().unwrap();
            assert_eq!(fabric_count(&st, bots[0].id), 0, "Lv59 must be refused");
            assert_eq!(fabric_count(&st, bots[1].id), 0, "Olympiad/session bot must be refused");
            assert_eq!(fabric_count(&st, bots[2].id), 0, "non-hunting bot must be refused");
            assert_eq!(fabric_count(&st, bots[3].id), 1, "bot already holding 4295 must stay capped at 1");
            assert_eq!(fabric_count(&st, bots[4].id), 1, "bot with equipped 4295 must stay capped at 1");
            assert_eq!(fabric_count(&st, bots[5].id), 0, "low-HP bot must be refused");
            assert_eq!(fabric_count(&st, bots[6].id), 0, "low-MP bot must be refused");
            assert_eq!(fabric_count(&st, bots[7].id), 0, "full-inventory bot must be skipped");
            assert_eq!(fabric_count(&st, bots[8].id), 1, "Lv60 bot must earn 1 fabric");
            assert_eq!(fabric_count(&st, bots[9].id), 1, "Lv75 bot must earn 1 fabric");
            assert_eq!(fabric_count(&st, bots[10].id), 1, "third eligible bot earns 1 on next tick");
        }

        // Equipped fabric must count as has_any=true for Q348 cap, yet unequipped_amount=0
        // so it must NOT satisfy Baium's consumable entry key gate.
        {
            let mut bm_bots: Vec<BotState> = (0..6)
                .map(|i| spawn_bot(&env, &format!("bm_eq_{i}"), 75, "cold", "hunting", now))
                .collect();
            for b in &bm_bots {
                grant_blooded_fabric(&env, b.id, 1);
            }
            bm_bots.push(bots[4].clone());
            let bm_by_id = make_index(&bm_bots);
            let bm_party = SimParty {
                id: "bm_equipped_gate".to_string(),
                members: bm_bots.iter().map(|b| b.id).collect(),
            };
            let bm_regen = (env.world.npc_templates.get(&BAIUM_SELF_ID).unwrap().rev_hp / 3.0).max(0.0);
            let bm_snap = [make_key_snap(&env.world, 1_000_503, BAIUM_SELF_ID, bm_regen, false, false, 5, false)];
            let mut bm_state = ColdEpicState::default();
            let empty_busy = HashSet::new();
            assert_eq!(
                tick_key_gated_epics(
                    &env.world,
                    &cfg,
                    &env.store,
                    &mut bm_state,
                    &mut bm_bots,
                    &bm_by_id,
                    &[bm_party],
                    &empty_busy,
                    &bm_snap,
                    now,
                    |_| panic!("equipped 4295 must not satisfy Baium entry gate"),
                )
                .fights_started,
                0
            );
            let st = env.store.lock().unwrap();
            assert_eq!(fabric_count(&st, bots[4].id), 1);
            for b in &bm_bots[..6] {
                assert_eq!(fabric_count(&st, b.id), 1);
            }
        }

        // Consume ok1's fabric and verify cooldown strictly blocks re-earning until +Q348_COOLDOWN_MS.
        env.store
            .lock()
            .unwrap()
            .consume_item_atomic(bots[8].id, BLOODED_FABRIC_ITEM_ID, 1)
            .expect("consume ok1 fabric");
        assert_eq!(
            tick_cold_q348_fabrics(
                &env.world,
                &cfg,
                &env.store,
                &mut state,
                &bots,
                &olympiad_busy,
                now + Q348_COOLDOWN_MS - 1
            ),
            0,
            "Q348 cooldown must block re-earning before expiry"
        );
        assert_eq!(
            tick_cold_q348_fabrics(
                &env.world,
                &cfg,
                &env.store,
                &mut state,
                &bots,
                &olympiad_busy,
                now + Q348_COOLDOWN_MS
            ),
            1,
            "eligible bot may re-earn 1 fabric once Q348 cooldown expires"
        );
        assert_eq!(fabric_count(&env.store.lock().unwrap(), bots[8].id), 1);

        // Verify Olympiad-busy exclusion also blocks open-world and key-gated raid joins.
        let mut qa_bots: Vec<BotState> = (0..4)
            .map(|i| spawn_bot(&env, &format!("ol_qa_{i}"), 40, "cold", "hunting", now))
            .collect();
        let qa_by_id = make_index(&qa_bots);
        let qa_party = SimParty {
            id: "qa_ol".to_string(),
            members: qa_bots.iter().map(|b| b.id).collect(),
        };
        let mut qa_busy = HashSet::new();
        qa_busy.insert(qa_bots[0].id);
        let qa_snap = [make_snap(1_000_501, QUEEN_ANT_SELF_ID, 40, 60_000.0, true, false)];
        let mut qa_state = ColdEpicState::default();
        assert_eq!(
            tick_cold_epics(
                &env.world,
                &cfg,
                &env.store,
                &mut qa_state,
                &mut qa_bots,
                &qa_by_id,
                &[qa_party],
                &qa_busy,
                &qa_snap,
                now,
                |_| panic!("must not start raid with Olympiad participant"),
            )
            .fights_started,
            0
        );

        let mut zk_bots: Vec<BotState> = (0..7)
            .map(|i| spawn_bot(&env, &format!("ol_zk_{i}"), 60, "cold", "hunting", now))
            .collect();
        let zk_by_id = make_index(&zk_bots);
        let zk_party = SimParty {
            id: "zk_ol".to_string(),
            members: zk_bots.iter().map(|b| b.id).collect(),
        };
        let mut zk_busy = HashSet::new();
        zk_busy.insert(zk_bots[0].id);
        let zk_day_regen = (env.world.npc_templates.get(&ZAKEN_SELF_ID).unwrap().rev_hp / 3.0).max(0.0);
        let zk_snap = [make_key_snap(&env.world, 1_000_502, ZAKEN_SELF_ID, zk_day_regen, false, true, 0, false)];
        let mut zk_state = ColdEpicState::default();
        assert_eq!(
            tick_key_gated_epics(
                &env.world,
                &cfg,
                &env.store,
                &mut zk_state,
                &mut zk_bots,
                &zk_by_id,
                &[zk_party],
                &zk_busy,
                &zk_snap,
                now,
                |_| panic!("must not start Zaken raid with Olympiad participant"),
            )
            .fights_started,
            0
        );
    }

    #[test]
    fn living_world_form_parties_feeds_zaken_and_baium_key_gated_raids() {
        use super::super::living_world::LivingWorld;

        let env = test_env("lw_form_parties_epics");
        let now = 1_700_000_000_000i64;
        let cfg = enabled_cfg();

        // 1. Zaken (12374): real LivingWorld::form_parties() yields two 4-member parties
        //    (<= 6 cap each); tick_key_gated_epics composes an 8-man raid squad automatically.
        let mut z_living = LivingWorld::default();
        for i in 0..8 {
            let mut b = spawn_bot(&env, &format!("lw_z_{i}"), 60, "cold", "hunting", now);
            b.spot_id = "zaken_spot".to_string();
            b.clan_id = if i < 4 { 10 } else { 20 };
            z_living.add_bot(b);
        }
        z_living.form_parties();
        assert_eq!(z_living.parties.len(), 2);
        assert!(
            z_living.parties.iter().all(|p| p.members.len() <= 6 && p.members.len() == 4),
            "LivingWorld::form_parties must keep 6-member hunting cap, got {:?}",
            z_living.parties
        );

        let zaken_tmpl = env.world.npc_templates.get(&ZAKEN_SELF_ID).expect("Zaken template");
        let day_regen = (zaken_tmpl.rev_hp / 3.0).max(0.0);
        let night_regen = day_regen * crate::game_server::npc_world::ZAKEN_NIGHT_HP_REGEN_MUL;
        let open_night = make_key_snap(&env.world, 1_000_600, ZAKEN_SELF_ID, night_regen, true, true, 0, false);
        let open_day = make_key_snap(&env.world, 1_000_600, ZAKEN_SELF_ID, day_regen, false, true, 0, false);
        let second_zaken = make_key_snap(&env.world, 1_000_601, ZAKEN_SELF_ID, day_regen, false, true, 0, false);
        let mut z_state = ColdEpicState::default();
        let empty_busy = HashSet::new();

        let z_start = tick_key_gated_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut z_state,
            &mut z_living.bots,
            &z_living.by_id,
            &z_living.parties,
            &empty_busy,
            &[open_night],
            now,
            |_| panic!("8-man Lv60 squad must wait during Zaken night regen"),
        );
        assert_eq!(z_start.fights_started, 1);
        assert_eq!(z_start.fights_waiting_day, 1);
        assert_eq!(z_state.active_key_gated_fights[0].members.len(), 8);
        assert_eq!(z_state.active_key_gated_fights[0].source_party_ids.len(), 2);

        // Neither source party may be double-booked into a second raid while active.
        let z_dup = tick_key_gated_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut z_state,
            &mut z_living.bots,
            &z_living.by_id,
            &z_living.parties,
            &empty_busy,
            &[make_key_snap(&env.world, 1_000_600, ZAKEN_SELF_ID, night_regen, true, false, 0, false), second_zaken],
            now + 60_000,
            |_| panic!("source parties must stay busy until Zaken raid ends"),
        );
        assert_eq!(z_dup.fights_started, 0);

        // Daybreak arms timer and completes Zaken kill cleanly.
        let day_ms = now + 3_000_000;
        let z_day = tick_key_gated_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut z_state,
            &mut z_living.bots,
            &z_living.by_id,
            &[],
            &empty_busy,
            &[open_day.clone()],
            day_ms,
            |_| panic!("must not instant-kill Zaken on daybreak tick"),
        );
        assert_eq!(z_day.kills_completed, 0);
        let z_finish = z_state.active_key_gated_fights[0].finish_at_ms.expect("Zaken finish timer");
        let z_respawn = z_finish + compute_grand_boss_respawn_delay_ms(ZAKEN_SELF_ID, 0.5).unwrap() as i64;
        let z_done = tick_key_gated_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut z_state,
            &mut z_living.bots,
            &z_living.by_id,
            &[],
            &empty_busy,
            &[open_day],
            z_finish,
            |id| {
                assert_eq!(id, 1_000_600);
                Some(OpenWorldGrandBossKill {
                    npc_id: 1_000_600,
                    self_id: ZAKEN_SELF_ID,
                    level: 60,
                    name: "Zaken".to_string(),
                    x: 55_275,
                    y: 218_880,
                    z: -3_217,
                    respawn_at_ms: z_respawn,
                })
            },
        );
        assert_eq!(z_done.kills_completed, 1);
        assert!(z_living.bots.iter().all(|b| b.observing_raid.is_none()));

        // 2. Baium (12372): real LivingWorld::form_parties() yields two 5-member parties;
        //    autonomous cold Q348 earns Blooded Fabric (4295) with ZERO manual grants;
        //    tick_key_gated_epics composes a 9-man squad (C4 cap!), consumes 9 fabrics, and kills Baium.
        let mut b_living = LivingWorld::default();
        for i in 0..10 {
            let mut b = spawn_bot(&env, &format!("lw_b_{i}"), 75, "cold", "hunting", now);
            b.spot_id = "baium_spot".to_string();
            b.clan_id = if i < 5 { 30 } else { 40 };
            b_living.add_bot(b);
        }
        b_living.form_parties();
        assert_eq!(b_living.parties.len(), 2);
        assert!(
            b_living.parties.iter().all(|p| p.members.len() == 5),
            "expected two 5-bot parties from form_parties, got {:?}",
            b_living.parties
        );

        let mut b_state = ColdEpicState::default();
        let mut total_q348 = 0usize;
        for step in 0..5 {
            total_q348 += tick_cold_q348_fabrics(
                &env.world,
                &cfg,
                &env.store,
                &mut b_state,
                &b_living.bots,
                &empty_busy,
                now + step * 30_000,
            );
        }
        assert_eq!(total_q348, 10, "each eligible Lv75 hunting bot earns exactly 1 fabric");

        let baium_regen = (env.world.npc_templates.get(&BAIUM_SELF_ID).unwrap().rev_hp / 3.0).max(0.0);
        let baium_snap = make_key_snap(&env.world, 1_000_700, BAIUM_SELF_ID, baium_regen, false, false, 5, false);
        let b_start = tick_key_gated_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut b_state,
            &mut b_living.bots,
            &b_living.by_id,
            &b_living.parties,
            &empty_busy,
            &[baium_snap.clone()],
            now + 180_000,
            |_| panic!("must not instant-kill Baium on start tick"),
        );
        assert_eq!(b_start.fights_started, 1);
        assert_eq!(b_start.fabrics_consumed, KEY_GATED_MAX_PARTY_SIZE);
        assert_eq!(b_state.active_key_gated_fights[0].members.len(), KEY_GATED_MAX_PARTY_SIZE);
        assert_eq!(b_state.active_key_gated_fights[0].source_party_ids.len(), 2);

        let participants: HashSet<i64> =
            b_state.active_key_gated_fights[0].members.iter().copied().collect();
        {
            let st = env.store.lock().unwrap();
            let mut spare_kept = 0usize;
            for b in &b_living.bots {
                if participants.contains(&b.id) {
                    assert_eq!(fabric_count(&st, b.id), 0, "participant must consume 1 fabric");
                } else {
                    assert_eq!(fabric_count(&st, b.id), 1, "10th bench bot must keep its 1 fabric");
                    assert_eq!(b.observing_raid, None);
                    spare_kept += 1;
                }
            }
            assert_eq!(spare_kept, 1);
        }

        let b_finish = b_state.active_key_gated_fights[0].finish_at_ms.expect("Baium finish timer");
        let b_respawn = b_finish + compute_grand_boss_respawn_delay_ms(BAIUM_SELF_ID, 0.5).unwrap() as i64;
        let b_done = tick_key_gated_epics(
            &env.world,
            &cfg,
            &env.store,
            &mut b_state,
            &mut b_living.bots,
            &b_living.by_id,
            &[],
            &empty_busy,
            &[baium_snap],
            b_finish,
            |id| {
                assert_eq!(id, 1_000_700);
                Some(OpenWorldGrandBossKill {
                    npc_id: 1_000_700,
                    self_id: BAIUM_SELF_ID,
                    level: 75,
                    name: "Baium".to_string(),
                    x: 115_213,
                    y: 16_623,
                    z: 10_080,
                    respawn_at_ms: b_respawn,
                })
            },
        );
        assert_eq!(b_done.kills_completed, 1);
        assert!(b_done.awarded_drops.iter().any(|&(_, item_id, amt)| item_id == 6658 && amt == 1));
        assert!(b_living.bots.iter().all(|b| b.observing_raid.is_none()));
        let loaded: HashMap<u32, i64> = env
            .store
            .lock()
            .unwrap()
            .load_raid_boss_respawns()
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(loaded.get(&BAIUM_SELF_ID).copied(), Some(b_respawn));
        assert_eq!(loaded.get(&ZAKEN_SELF_ID).copied(), Some(z_respawn));
    }
}
