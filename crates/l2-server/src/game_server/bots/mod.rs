//! Layer 2 autonomous living-world bot module facade.
//!
//! When compiled with `--features bots` (the default), delegates to
//! `living_world`, `bot_visibility`, and `observer`. When compiled with
//! `--no-default-features`, provides a zero-sized `BotsRuntime` and zero-cost
//! inline stubs so Layer 1 (base C4 game) builds and runs with zero bot crates.

#[cfg(feature = "bots")]
pub mod bot_visibility;
#[cfg(feature = "bots")]
pub mod bot_visuals;
#[cfg(feature = "bots")]
mod cold_economy;
#[cfg(feature = "bots")]
pub(super) mod cold_epics;
#[cfg(feature = "bots")]
pub(super) mod cold_manor;
#[cfg(feature = "bots")]
pub(super) mod cold_olympiad;
#[cfg(feature = "bots")]
pub(super) mod cold_seven_signs;
#[cfg(feature = "bots")]
mod hot_bot_combat;
#[cfg(feature = "bots")]
pub mod living_world;
#[cfg(feature = "bots")]
mod observer;
#[cfg(all(test, feature = "bots"))]
mod bot_parity_oracle_tests;

use std::collections::{HashSet};
use std::sync::{Arc, Mutex};

use crate::data_loader::LoadedWorldData;
use crate::persistence::WorldStore;

use super::geodata::SharedRegionCache;
use super::private_store::ActiveMerchantTrade;
use super::simulation::WorldSim;
use super::{ConnSession, OutboundCmd, WorldState};

#[cfg(feature = "bots")]
pub(in crate::game_server) use bot_visibility::{BotClick, BotMeleeTarget};
#[cfg(feature = "bots")]
pub(in crate::game_server) use observer::BotObserverOverlay;

#[cfg(not(feature = "bots"))]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BotClick {
    #[allow(dead_code)]
    Attack,
    Ignored,
}

#[cfg(not(feature = "bots"))]
#[derive(Clone, Copy)]
pub(super) struct BotMeleeTarget {
    pub dead: bool,
    pub p_def: f64,
    pub evasion: f64,
    pub shield_p_def: f64,
    pub shield_rate: f64,
    pub dex: i32,
    pub head: i32,
}

#[cfg(not(feature = "bots"))]
pub(super) struct BotObserverOverlay {
    pub epoch: String,
    pub revision: u64,
    pub bots: Vec<serde_json::Value>,
    pub hot_bots: usize,
    pub merchants: usize,
    pub parties: usize,
    pub active_raids: usize,
    pub raid_bosses: serde_json::Value,
    pub bot_clans: Vec<serde_json::Value>,
    pub bot_clan_ids: HashSet<i64>,
    pub bot_members: usize,
    pub bot_level_counts: Vec<i32>,
    pub bot_war_pairs: std::collections::BTreeSet<(i64, i64)>,
    pub war_events: Vec<serde_json::Value>,
    pub market_stores: Vec<serde_json::Value>,
    pub market_transactions_recent: Vec<serde_json::Value>,
    pub market_transactions_by_item: Vec<serde_json::Value>,
    pub market_trades: u64,
    pub market_volume: u64,
    pub market_adena: i64,
    pub total_bot_adena: i64,
    pub events: Vec<serde_json::Value>,
    pub events_recorded: usize,
    pub bots_enabled: bool,
}

/// Runtime state for Layer 2 autonomous bots. Zero-sized when `feature = "bots"` is disabled.
#[cfg(feature = "bots")]
pub(super) type BotsRuntime = living_world::LivingWorld;

#[cfg(not(feature = "bots"))]
#[derive(Default)]
pub(super) struct BotsRuntime;

#[derive(Clone)]
pub(super) struct BotPartyMemberInfo {
    pub name: String,
    pub level: i32,
    pub class_id: i32,
    pub is_party_companion: bool,
}

#[derive(Clone, Copy)]
pub(super) struct BotArenaTemplate {
    pub level: i32,
    pub class_id: u32,
    pub race: i32,
    pub sex: i32,
    pub max_hp: f64,
    pub max_mp: f64,
}

pub(super) struct BotArenaInfo {
    pub name: String,
    pub tmpl: BotArenaTemplate,
}

#[cfg_attr(not(feature = "bots"), allow(dead_code))]
pub(super) enum CompanionMoveEvent {
    None,
    Move {
        from: (i32, i32, i32),
        target: (i32, i32, i32),
        pos: (i32, i32, i32),
        head: i32,
    },
    Stop {
        pos: (i32, i32, i32),
        head: i32,
    },
}

pub(super) struct PartyFollowOutcome {
    pub bot_name: String,
    pub prompt_errand: bool,
    pub moved_to: Option<(i32, i32, f32)>,
    pub move_event: CompanionMoveEvent,
}

#[cfg(feature = "bots")]
mod imp {
    use super::*;
    use crate::game_server::compute_l2_heading;

    #[inline]
    pub(in crate::game_server) fn set_geodata_shared(
        living: &mut BotsRuntime,
        cache: SharedRegionCache,
        barriers: crate::game_server::geodata::SharedDynamicBarriersHandle,
    ) {
        living.geodata_cache = Some(cache);
        living.geodata_barriers = Some(barriers);
    }

    #[inline]
    pub(in crate::game_server) fn clear_visibility(living: &mut BotsRuntime) {
        living.bot_visibility.clear();
    }

    #[inline]
    pub(in crate::game_server) fn bot_count(living: &BotsRuntime) -> usize {
        living.bots.len()
    }

    #[inline]
    pub(in crate::game_server) fn bench_counts(living: &BotsRuntime) -> (usize, usize, usize, usize) {
        living.bench_counts()
    }

    #[inline]
    pub(in crate::game_server) fn contains_bot_id(living: &BotsRuntime, char_id: i64) -> bool {
        living.by_id.contains_key(&char_id)
    }

    #[inline]
    pub(in crate::game_server) fn is_bot_id(state: &WorldState, entity_id: u32) -> bool {
        bot_visibility::is_bot_id(state, entity_id)
    }

    #[inline]
    pub(in crate::game_server) fn is_tracked(living: &BotsRuntime, bot_id: i64) -> bool {
        living.bot_visibility.is_tracked(bot_id)
    }


    #[inline]
    pub(in crate::game_server) fn clear_desired_bots(living: &mut BotsRuntime) {
        living.bot_visibility.scratch_desired_bots.clear();
    }

    #[inline]
    pub(in crate::game_server) fn insert_desired_bot(living: &mut BotsRuntime, bot_id: i64) {
        living.bot_visibility.scratch_desired_bots.insert(bot_id);
    }

    #[inline]
    pub(in crate::game_server) fn compute_aoi_bot_diff(living: &mut BotsRuntime, known: &HashSet<i64>) {
        let bv = &mut living.bot_visibility;
        bv.scratch_arrived_bots.clear();
        bv.scratch_departed_bots.clear();
        for &id in &bv.scratch_desired_bots {
            if !known.contains(&id) {
                bv.scratch_arrived_bots.push(id);
            }
        }
        for &id in known {
            if !bv.scratch_desired_bots.contains(&id) {
                bv.scratch_departed_bots.push(id);
            }
        }
    }

    #[inline]
    pub(in crate::game_server) fn arrived_bots_len(living: &BotsRuntime) -> usize {
        living.bot_visibility.scratch_arrived_bots.len()
    }

    #[inline]
    pub(in crate::game_server) fn arrived_bot_at(living: &BotsRuntime, idx: usize) -> i64 {
        living.bot_visibility.scratch_arrived_bots[idx]
    }

    #[inline]
    pub(in crate::game_server) fn departed_bots_len(living: &BotsRuntime) -> usize {
        living.bot_visibility.scratch_departed_bots.len()
    }

    #[inline]
    pub(in crate::game_server) fn departed_bot_at(living: &BotsRuntime, idx: usize) -> i64 {
        living.bot_visibility.scratch_departed_bots[idx]
    }

    #[inline]
    pub(in crate::game_server) fn queue_bot_arrival(
        state: &mut WorldState,
        conn_id: u64,
        bot_id: i64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        bot_visibility::queue_bot_arrival(state, conn_id, bot_id, outbound);
    }

    #[inline]
    pub(in crate::game_server) fn clear_bot_target_refs(session: &mut ConnSession, bot_id: i64) {
        bot_visibility::clear_bot_target_refs(session, bot_id);
    }

    #[inline]
    pub(in crate::game_server) fn tick_bot_combat_with_stats(
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        bot_visibility::tick_bot_combat_with_stats(world_data, store, state, outbound);
    }

    #[inline]
    pub(in crate::game_server) fn tick_bot_trades(state: &mut WorldState) {
        bot_visibility::tick_bot_trades(state);
    }

    #[inline]
    pub(in crate::game_server) fn tick_living_world(
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        sim: &mut WorldSim,
        now_ms: i64,
        players: &[(i64, f64, f64)],
        newly_activated_sieges: &[u32],
    ) {
        let WorldSim {
            config,
            living,
            sieges,
            seven_signs,
            cleared_siege_registrations,
            player_clan_wars,
            ..
        } = sim;
        living.tick_with_sieges(
            world_data,
            config,
            store,
            now_ms,
            players,
            sieges,
            cleared_siege_registrations,
            newly_activated_sieges,
            player_clan_wars,
        );
        if now_ms >= living.next_cold_seven_signs_review_ms {
            living.next_cold_seven_signs_review_ms =
                now_ms.saturating_add(cold_seven_signs::COLD_SEVEN_SIGNS_REVIEW_INTERVAL_MS);
            if config.bot_population.enabled
                && config.seven_signs.enabled
                && config.seven_signs.bot_participation
            {
                living.flush_persist_barrier();
                let summary = cold_seven_signs::tick_cold_seven_signs(
                    world_data,
                    config,
                    store,
                    &mut living.bots,
                    sieges,
                    seven_signs,
                    living.cold_seven_signs_cursor,
                    cold_seven_signs::COLD_SEVEN_SIGNS_MAX_PER_REVIEW,
                    now_ms,
                );
                living.cold_seven_signs_cursor = summary.next_cursor;
                for ev in summary.events {
                    let msg = match ev.kind {
                        cold_seven_signs::ColdSevenSignsEventKind::Registered {
                            side,
                            seal,
                            fee_adena,
                            used_certificate,
                        } => format!(
                            "{} registered for side {side} seal {seal} (fee={fee_adena}, cert={used_certificate})",
                            ev.bot_name
                        ),
                        cold_seven_signs::ColdSevenSignsEventKind::Contributed {
                            side,
                            stone_id,
                            count,
                            points_added,
                            contribution_after,
                        } => format!(
                            "{} contributed {count}x stone {stone_id} to side {side} (+{points_added} pts, total={contribution_after})",
                            ev.bot_name
                        ),
                    };
                    living.push_event("seven_signs", msg, now_ms, 1);
                }
            }
        }
    }

    #[inline]
    pub(in crate::game_server) fn tick_cold_epics(
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        epoch_now_ms: i64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if epoch_now_ms < state.sim.living.cold_epics.next_review_ms {
            return;
        }
        state.sim.living.cold_epics.next_review_ms =
            epoch_now_ms.saturating_add(cold_epics::COLD_EPIC_REVIEW_INTERVAL_MS);
        if !state.sim.config.bot_population.enabled
            || !state.sim.config.bot_population.opportunistic_raids_enabled
        {
            if !state.sim.living.cold_epics.active_fights.is_empty()
                || !state.sim.living.cold_epics.active_key_gated_fights.is_empty()
            {
                state.sim.living.flush_persist_barrier();
            } else {
                return;
            }
        } else {
            state.sim.living.flush_persist_barrier();
        }
        let mono_now_ms = state.now_ms();
        let WorldState {
            sim,
            npc_world,
            hot_world,
            aoi_grid,
            sessions,
            char_to_conn,
            ..
        } = state;
        let snapshots = npc_world.open_world_grand_boss_snapshots(hot_world);
        let living = &mut sim.living;
        let mut unavailable_ids =
            cold_olympiad::active_match_participants(&living.cold_olympiad.active_matches);
        unavailable_ids.extend(char_to_conn.keys().copied());
        let summary = cold_epics::tick_cold_epics(
            world_data,
            &sim.config,
            store,
            &mut living.cold_epics,
            &mut living.bots,
            &living.by_id,
            &living.parties,
            &unavailable_ids,
            &snapshots,
            epoch_now_ms,
            |npc_id| {
                crate::game_server::npc_world::kill_open_world_grand_boss_with_sessions(
                    npc_world,
                    hot_world,
                    aoi_grid,
                    sessions,
                    npc_id,
                    mono_now_ms,
                    epoch_now_ms,
                    outbound,
                )
            },
        );
        if summary.kills_completed > 0 || summary.fights_started > 0 {
            living.push_event(
                "epic",
                format!(
                    "Open-world Grand Bosses: started={}, killed={}, items={}, adena={}, race_aborts={}",
                    summary.fights_started,
                    summary.kills_completed,
                    summary.items_awarded,
                    summary.adena_awarded,
                    summary.race_aborts
                ),
                epoch_now_ms,
                4,
            );
        }
        let (q348_awarded, fabric_ownership) = cold_epics::tick_cold_q348_fabrics_with_snapshot(
            world_data,
            &sim.config,
            store,
            &mut living.cold_epics,
            &living.bots,
            &unavailable_ids,
            epoch_now_ms,
        );
        if q348_awarded > 0 {
            living.push_event(
                "epic",
                format!("Q348 An Arrogant Search: {q348_awarded} bot(s) obtained Blooded Fabric (4295)"),
                epoch_now_ms,
                3,
            );
        }
        let key_snapshots = npc_world.key_gated_grand_boss_snapshots(hot_world, epoch_now_ms);
        let key_summary = cold_epics::tick_key_gated_epics_with_fabric_snapshot(
            world_data,
            &sim.config,
            store,
            &mut living.cold_epics,
            &mut living.bots,
            &living.by_id,
            &living.parties,
            &unavailable_ids,
            &key_snapshots,
            fabric_ownership,
            epoch_now_ms,
            |npc_id| {
                crate::game_server::npc_world::kill_key_gated_grand_boss_with_sessions(
                    npc_world,
                    hot_world,
                    aoi_grid,
                    sessions,
                    npc_id,
                    mono_now_ms,
                    epoch_now_ms,
                    outbound,
                )
            },
        );
        if key_summary.kills_completed > 0 || key_summary.fights_started > 0 {
            living.push_event(
                "epic",
                format!(
                    "Key-gated Grand Bosses: started={}, waiting_day={}, killed={}, fabrics={}, items={}, adena={}, race_aborts={}, skipped_alliance={}",
                    key_summary.fights_started,
                    key_summary.fights_waiting_day,
                    key_summary.kills_completed,
                    key_summary.fabrics_consumed,
                    key_summary.items_awarded,
                    key_summary.adena_awarded,
                    key_summary.race_aborts,
                    key_summary.skipped_alliance_epics
                ),
                epoch_now_ms,
                4,
            );
        }
        let alliance_summary = cold_epics::tick_alliance_epics(
            world_data,
            &sim.config,
            store,
            &mut living.cold_epics,
            &mut living.bots,
            &living.by_id,
            &living.parties,
            &unavailable_ids,
            &key_snapshots,
            epoch_now_ms,
            |npc_id| {
                crate::game_server::npc_world::kill_alliance_grand_boss_with_sessions(
                    npc_world,
                    hot_world,
                    aoi_grid,
                    sessions,
                    npc_id,
                    mono_now_ms,
                    epoch_now_ms,
                    outbound,
                )
            },
        );
        if alliance_summary.kills_completed > 0 || alliance_summary.fights_started > 0 {
            living.push_event(
                "epic",
                format!(
                    "Alliance Grand Bosses: started={}, killed={}, stones={}, items={}, adena={}, race_aborts={}",
                    alliance_summary.fights_started,
                    alliance_summary.kills_completed,
                    alliance_summary.stones_consumed,
                    alliance_summary.items_awarded,
                    alliance_summary.adena_awarded,
                    alliance_summary.race_aborts
                ),
                epoch_now_ms,
                5,
            );
        }
    }

    #[inline]
    pub(in crate::game_server) fn tick_cold_olympiad(
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        epoch_now_ms: i64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if epoch_now_ms < state.sim.living.cold_olympiad.next_review_ms {
            return;
        }
        state.sim.living.cold_olympiad.next_review_ms =
            epoch_now_ms.saturating_add(cold_olympiad::COLD_OLYMPIAD_REVIEW_INTERVAL_MS);
        if !state.sim.config.bot_population.enabled {
            if !state.sim.living.cold_olympiad.active_matches.is_empty() {
                state.sim.living.flush_persist_barrier();
            } else {
                return;
            }
        } else {
            state.sim.living.flush_persist_barrier();
        }
        let summary = cold_olympiad::tick_cold_olympiad(
            world_data,
            store,
            state,
            epoch_now_ms,
            outbound,
        );
        if summary.noblesse_granted > 0
            || summary.heroes_activated > 0
            || summary.matches_started > 0
            || summary.matches_settled > 0
        {
            state.sim.living.push_event(
                "olympiad",
                format!(
                    "Cold Olympiad: noblesse={}, heroes_activated={}, started={}, settled={}, aborted={}, passes={}",
                    summary.noblesse_granted,
                    summary.heroes_activated,
                    summary.matches_started,
                    summary.matches_settled,
                    summary.matches_aborted,
                    summary.gate_passes_awarded,
                ),
                epoch_now_ms,
                2,
            );
        }
    }

    #[inline]
    pub(in crate::game_server) fn drain_cold_olympiad_before_cycle_settlement(
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        epoch_now_ms: i64,
    ) {
        if state.sim.living.initialized {
            state.sim.living.flush_persist_barrier();
        }
        // Flush dirty in-memory level/class updates for offline Lv75+ or Noblesse
        // bots synchronously so `settle_olympiad_cycle_atomic` never disqualifies a
        // bot that leveled 75 -> 76 between 15s async persist ticks.
        let sync_rows: Vec<crate::persistence::BotLifeRow> = state
            .sim
            .living
            .bots
            .iter()
            .filter(|b| {
                !state.char_to_conn.contains_key(&b.id)
                    && (state.sim.olympiad.noblesse_chars.contains(&b.id) || b.level >= 75)
            })
            .map(|b| living_world::bot_life_row(b, epoch_now_ms))
            .collect();
        if !sync_rows.is_empty() {
            match store.lock() {
                Ok(mut st) => {
                    if let Err(err) = st.upsert_bot_life_states(&sync_rows) {
                        eprintln!(
                            "[cold-olympiad] failed to sync {} bot row(s) before cycle settlement: {err}",
                            sync_rows.len()
                        );
                    }
                }
                Err(_) => {
                    eprintln!("[cold-olympiad] store lock poisoned while syncing bots before cycle settlement");
                }
            }
        }
        let drained =
            cold_olympiad::drain_cold_matches_for_cycle_rollover(store, state, epoch_now_ms);
        if drained > 0 {
            state.sim.living.push_event(
                "olympiad",
                format!("Cold Olympiad cycle drain settled {drained} in-flight match(es) as draws"),
                epoch_now_ms,
                2,
            );
        }
    }

    #[inline]
    pub(in crate::game_server) fn on_sieges_cleared(living: &mut BotsRuntime, cleared_ids: &[u32]) {
        living.clear_castle_route_state(cleared_ids);
    }

    #[inline]
    pub(in crate::game_server) fn on_clan_hall_tick(
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        now_ms: i64,
    ) {
        state.sim.living.on_clan_hall_tick(world_data, store, now_ms);
    }

    #[inline]
    pub(in crate::game_server) fn remove_clan_war_edge(
        living: &mut BotsRuntime,
        attacker_id: i64,
        defender_id: i64,
    ) {
        living.remove_clan_war_edge(attacker_id, defender_id);
    }

    #[inline]
    pub(in crate::game_server) fn remove_clan_wars_for_clan(
        living: &mut BotsRuntime,
        clan_id: i64,
    ) {
        living.remove_clan_wars_for_clan(clan_id);
    }

    #[inline]
    pub(in crate::game_server) fn sync_companion_move_event(
        state: &mut WorldState,
        bot_id: i64,
        event: CompanionMoveEvent,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        bot_visibility::sync_companion_move_event(state, bot_id, event, outbound);
    }

    #[inline]
    pub(in crate::game_server) fn sync_visible_bots(
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        now_epoch_ms: u64,
        aoi_radius: f64,
        outbound: &mut Vec<OutboundCmd>,
    ) -> bool {
        bot_visibility::sync_visible_bots(
            world_data,
            store,
            state,
            now_epoch_ms,
            aoi_radius,
            outbound,
        )
    }

    #[inline]
    pub(in crate::game_server) fn collect_observer_overlay(
        state: &WorldState,
        world: &LoadedWorldData,
        now_ms: u64,
    ) -> BotObserverOverlay {
        observer::collect_observer_overlay(state, world, now_ms)
    }

    #[inline]
    pub(in crate::game_server) fn clan_name(living: &BotsRuntime, clan_id: i64) -> Option<String> {
        living
            .clans
            .iter()
            .find(|c| c.id == clan_id)
            .map(|c| c.name.clone())
    }

    #[inline]
    pub(in crate::game_server) fn clan_leader_and_level(
        living: &BotsRuntime,
        clan_id: i64,
        char_id: i64,
    ) -> Option<(bool, i32)> {
        living
            .clans
            .iter()
            .find(|c| c.id == clan_id)
            .map(|c| (c.leader_id == char_id, c.level))
    }

    #[inline]
    pub(in crate::game_server) fn bot_clan_id(living: &BotsRuntime, char_id: i64) -> Option<i64> {
        living
            .by_id
            .get(&char_id)
            .and_then(|&idx| living.bots.get(idx))
            .map(|b| b.clan_id)
    }

    #[inline]
    pub(in crate::game_server) fn bot_level_and_clan(living: &BotsRuntime, bot_id: i64) -> Option<(i32, i64)> {
        living
            .by_id
            .get(&bot_id)
            .and_then(|&idx| living.bots.get(idx))
            .map(|b| (b.level, b.clan_id))
    }

    #[inline]
    pub(in crate::game_server) fn bot_clan_war_directions(
        state: &WorldState,
        viewer_clan_id: i64,
        bot_clan_id: i64,
    ) -> (bool, bool) {
        bot_visibility::bot_clan_war_directions(
            &state.sim.living.clans,
            &state.sim.player_clan_wars,
            viewer_clan_id,
            bot_clan_id,
        )
    }

    #[inline]
    pub(in crate::game_server) fn bot_view_karma(state: &WorldState, bot_id: i64) -> i32 {
        bot_visibility::bot_view_karma(state, bot_id)
    }

    #[inline]
    pub(in crate::game_server) fn refresh_bot_clan_view(
        state: &mut WorldState,
        bot_id: i64,
        clan_id: i64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        bot_visibility::refresh_bot_clan_view(state, bot_id, clan_id, outbound);
    }

    #[inline]
    pub(in crate::game_server) fn bot_arena_info(living: &BotsRuntime, bot_id: i64) -> Option<BotArenaInfo> {
        let &idx = living.by_id.get(&bot_id)?;
        let bot = living.bots.get(idx)?;
        Some(BotArenaInfo {
            name: bot.name.clone(),
            tmpl: BotArenaTemplate {
                level: bot.level.max(1),
                class_id: bot.class_id,
                race: bot.race,
                sex: bot.sex,
                max_hp: bot.max_hp.max(1.0),
                max_mp: bot.max_mp.max(1.0),
            },
        })
    }

    #[inline]
    pub(in crate::game_server) fn bot_party_member_info(
        living: &BotsRuntime,
        char_id: i64,
    ) -> Option<BotPartyMemberInfo> {
        let &idx = living.by_id.get(&char_id)?;
        let bot = living.bots.get(idx)?;
        Some(BotPartyMemberInfo {
            name: bot.name.clone(),
            level: bot.level.max(1),
            class_id: i32::try_from(bot.class_id).unwrap_or(0),
            is_party_companion: bot.activity == "party_companion",
        })
    }

    #[inline]
    pub(in crate::game_server) fn party_companion_reward_level(
        state: &WorldState,
        char_id: i64,
    ) -> Option<i32> {
        let &idx = state.sim.living.by_id.get(&char_id)?;
        let bot = state.sim.living.bots.get(idx)?;
        (bot.activity == "party_companion").then_some(bot.level.max(1))
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(in crate::game_server) fn award_party_companion_share(
        world_data: &LoadedWorldData,
        state: &mut WorldState,
        bot_id: i64,
        gained_exp: i64,
        gained_sp: i64,
    ) {
        hot_bot_combat::award_bot_party_exp_share(world_data, state, bot_id, gained_exp, gained_sp);
    }

    #[inline]
    pub(in crate::game_server) fn release_party_companion(living: &mut BotsRuntime, char_id: i64, now_ms: i64) {
        living.bot_visibility.companion_next_path_ms.remove(&char_id);
        living.bot_visibility.companion_pending_errand.remove(&char_id);
        living.bot_visibility.companion_buffs.remove(&char_id);
        if let Some(pve) = living.bot_visibility.pve.get_mut(&char_id) {
            pve.clear_pending_support();
        }
        if let Some(&idx) = living.by_id.get(&char_id) {
            let bot = &mut living.bots[idx];
            if bot.activity == "party_companion" {
                bot.activity = "hunting".to_string();
                bot.activity_started_ms = now_ms;
                bot.target_x = bot.loc_x;
                bot.target_y = bot.loc_y;
                bot.target_z = bot.loc_z;
                bot.move_from = (bot.loc_x, bot.loc_y, bot.loc_z);
                bot.move_started_ms = now_ms;
                bot.move_ends_ms = now_ms;
                bot.route.clear();
                living_world::reset_bot_resolve_window(bot, now_ms);
            }
        }
    }

    #[inline]
    pub(in crate::game_server) fn activate_party_companion(living: &mut BotsRuntime, bot_id: i64, epoch_now: i64) {
        let (bot_idx, was_errand) = if let Some(&idx) = living.by_id.get(&bot_id) {
            let bot = &mut living.bots[idx];
            let errand = matches!(
                l2_bot_party_core::hot_party_decision::hot_party_errand_action(true, &bot.activity),
                l2_bot_party_core::hot_party_decision::HotPartyErrandAction::PromptPlayerAndHold
            );
            bot.phase = "hot".to_string();
            bot.activity = "party_companion".to_string();
            bot.activity_started_ms = epoch_now;
            bot.merchant_title = None;
            bot.move_from = (bot.loc_x, bot.loc_y, bot.loc_z);
            bot.move_started_ms = 0;
            bot.move_ends_ms = 0;
            bot.target_x = bot.loc_x;
            bot.target_y = bot.loc_y;
            bot.target_z = bot.loc_z;
            bot.route.clear();
            (Some(idx), errand)
        } else {
            (None, false)
        };
        if let Some(idx) = bot_idx {
            living.detach_bot_from_party(idx);
        }
        living.bot_visibility.clear_party_follow_active(bot_id);
        if was_errand {
            living.bot_visibility.companion_pending_errand.insert(bot_id);
        }
    }

    fn stop_companion_here(bot: &mut living_world::BotState, epoch_now: i64, clear_route: bool) {
        bot.target_x = bot.loc_x;
        bot.target_y = bot.loc_y;
        bot.target_z = bot.loc_z;
        bot.move_from = (bot.loc_x, bot.loc_y, bot.loc_z);
        bot.move_started_ms = epoch_now;
        bot.move_ends_ms = epoch_now;
        if clear_route {
            bot.route.clear();
        }
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(in crate::game_server) fn tick_party_companion_follow(
        living: &mut BotsRuntime,
        geodata: &mut crate::game_server::geodata::NativeGeodata,
        char_id: i64,
        epoch_now: i64,
        dt_ms: u64,
        lx: f32,
        ly: f32,
        lz: f32,
        max_step: f64,
    ) -> Option<PartyFollowOutcome> {
        const COMPANION_PATH_THROTTLE_MS: i64 = 600;
        const COMPANION_PATH_MAX_NODES: u32 = 1_500;
        let in_combat = living.bot_visibility.is_pve_active(char_id)
            || living.bot_visibility.is_retaliating(char_id);
        let resting = living
            .bot_visibility
            .pve
            .get(&char_id)
            .is_some_and(|p| p.resting);
        let cached_run_speed = living
            .bot_visibility
            .view_pve_snapshot(char_id)
            .map(|v| f64::from(v.run_speed))
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| v.clamp(80.0, 260.0));
        let next_path_ms = living
            .bot_visibility
            .companion_next_path_ms
            .get(&char_id)
            .copied()
            .unwrap_or(0);
        let pending_errand = living.bot_visibility.companion_pending_errand.remove(&char_id);
        let &idx = living.by_id.get(&char_id)?;
        let bot = &mut living.bots[idx];
        if bot.phase != "hot" {
            bot.phase = "hot".to_string();
        }
        let was_errand = pending_errand
            || matches!(
                l2_bot_party_core::hot_party_decision::hot_party_errand_action(true, &bot.activity),
                l2_bot_party_core::hot_party_decision::HotPartyErrandAction::PromptPlayerAndHold
            );
        if was_errand {
            bot.activity = "party_companion".to_string();
            bot.activity_started_ms = epoch_now;
            bot.merchant_title = None;
            stop_companion_here(bot, epoch_now, true);
        }
        let dx = f64::from(lx) - f64::from(bot.loc_x);
        let dy = f64::from(ly) - f64::from(bot.loc_y);
        let dist = (dx * dx + dy * dy).sqrt();
        let follow_decision = l2_bot_party_core::hot_party_decision::hot_party_follow_decision(
            bot.dead,
            dist,
            in_combat,
            resting,
            l2_bot_party_core::hot_party_decision::HOT_PARTY_FOLLOW_STOP_RADIUS,
            l2_bot_party_core::hot_party_decision::HOT_PARTY_TETHER_RADIUS,
        );
        let mut moved_to = None;
        let mut move_event = CompanionMoveEvent::None;
        match follow_decision {
            l2_bot_party_core::hot_party_decision::HotPartyFollowDecision::HoldDead => {
                stop_companion_here(bot, epoch_now, true);
                living.bot_visibility.companion_next_path_ms.remove(&char_id);
                living.bot_visibility.take_tracked_target(char_id);
                return Some(PartyFollowOutcome {
                    bot_name: bot.name.clone(),
                    prompt_errand: was_errand,
                    moved_to: None,
                    move_event: CompanionMoveEvent::None,
                });
            }
            l2_bot_party_core::hot_party_decision::HotPartyFollowDecision::HoldWithinStopRadius => {
                stop_companion_here(bot, epoch_now, true);
                living.bot_visibility.companion_next_path_ms.remove(&char_id);
                return Some(PartyFollowOutcome {
                    bot_name: bot.name.clone(),
                    prompt_errand: was_errand,
                    moved_to: None,
                    move_event: CompanionMoveEvent::Stop {
                        pos: (bot.loc_x, bot.loc_y, bot.loc_z),
                        head: compute_l2_heading(dx, dy, 0),
                    },
                });
            }
            l2_bot_party_core::hot_party_decision::HotPartyFollowDecision::HoldForCombat => {
                return Some(PartyFollowOutcome {
                    bot_name: bot.name.clone(),
                    prompt_errand: was_errand,
                    moved_to: None,
                    move_event: CompanionMoveEvent::None,
                });
            }
            l2_bot_party_core::hot_party_decision::HotPartyFollowDecision::FollowLeader {
                break_rest,
            } => {
                if break_rest {
                    if let Some(pve) = living.bot_visibility.pve.get_mut(&char_id) {
                        pve.clear_target_and_rest();
                    }
                }
            }
        }
        let eff_speed = cached_run_speed.unwrap_or(160.0);
        let eff_max_step = if let Some(run_speed) = cached_run_speed {
            run_speed * (dt_ms as f64 / 1_000.0)
        } else {
            max_step
        };
        if eff_max_step <= 0.0 {
            stop_companion_here(bot, epoch_now, true);
            living.bot_visibility.companion_next_path_ms.remove(&char_id);
            return Some(PartyFollowOutcome {
                bot_name: bot.name.clone(),
                prompt_errand: was_errand,
                moved_to: None,
                move_event: CompanionMoveEvent::Stop {
                    pos: (bot.loc_x, bot.loc_y, bot.loc_z),
                    head: compute_l2_heading(dx, dy, 0),
                },
            });
        }
        let leader_i32 = (lx.round() as i32, ly.round() as i32, lz.round() as i32);
        let cur = (bot.loc_x, bot.loc_y, bot.loc_z);
        let step = eff_max_step.min(dist - 100.0);
        if step > 0.0 && dist > 0.0 {
            let stop_dist = (dist - 100.0).max(0.0);
            let stop_x = cur.0.saturating_add((dx / dist * stop_dist).round() as i32);
            let stop_y = cur.1.saturating_add((dy / dist * stop_dist).round() as i32);
            let stop_z = geodata
                .floor_z(stop_x, stop_y, bot.loc_z)
                .unwrap_or(leader_i32.2);
            let nx = bot.loc_x.saturating_add((dx / dist * step).round() as i32);
            let ny = bot.loc_y.saturating_add((dy / dist * step).round() as i32);
            let nz = geodata
                .floor_z(nx, ny, bot.loc_z)
                .unwrap_or(leader_i32.2);
            if geodata.can_walk_straight(cur, (nx, ny, nz)) {
                bot.route.clear();
                living.bot_visibility.companion_next_path_ms.remove(&char_id);
                let rem_dist = ((stop_x - nx) as f64).hypot((stop_y - ny) as f64);
                let run_ms = (rem_dist / eff_speed.max(1.0) * 1_000.0)
                    .ceil()
                    .clamp(1.0, i64::MAX as f64) as i64;
                let head = compute_l2_heading(f64::from(stop_x - cur.0), f64::from(stop_y - cur.1), 0);
                bot.move_from = cur;
                bot.loc_x = nx;
                bot.loc_y = ny;
                bot.loc_z = nz;
                bot.target_x = stop_x;
                bot.target_y = stop_y;
                bot.target_z = stop_z;
                bot.move_started_ms = epoch_now;
                bot.move_ends_ms = epoch_now.saturating_add(run_ms);
                moved_to = Some((bot.loc_x, bot.loc_y, bot.loc_z as f32));
                move_event = CompanionMoveEvent::Move {
                    from: cur,
                    target: (stop_x, stop_y, stop_z),
                    pos: (nx, ny, nz),
                    head,
                };
            } else {
                // Direct line blocked: fall back to throttled, node-capped geodata A* waypoints,
                // clearing target to cur whenever no walkable step is available so
                // clients emit StopMove instead of visually clipping through walls.
                while let Some(wp) = bot.route.first().copied() {
                    let wdx = f64::from(wp.0 - bot.loc_x);
                    let wdy = f64::from(wp.1 - bot.loc_y);
                    if (wdx * wdx + wdy * wdy).sqrt() <= 24.0 {
                        bot.route.remove(0);
                    } else {
                        break;
                    }
                }
                if bot.route.is_empty() && epoch_now >= next_path_ms {
                    living
                        .bot_visibility
                        .companion_next_path_ms
                        .insert(char_id, epoch_now.saturating_add(COMPANION_PATH_THROTTLE_MS));
                    if let Some(pts) = geodata.find_path_with_options(
                        cur,
                        leader_i32,
                        COMPANION_PATH_MAX_NODES,
                        48.0,
                        128.0,
                    ) {
                        bot.route = pts;
                    }
                }
                let mut stepped = false;
                if let Some(wp) = bot.route.first().copied() {
                    let wdx = f64::from(wp.0 - bot.loc_x);
                    let wdy = f64::from(wp.1 - bot.loc_y);
                    let wdist = (wdx * wdx + wdy * wdy).sqrt();
                    let wstep = eff_max_step.min(wdist);
                    if wstep > 0.0 && wdist > 0.0 {
                        let wx = bot.loc_x.saturating_add((wdx / wdist * wstep).round() as i32);
                        let wy = bot.loc_y.saturating_add((wdy / wdist * wstep).round() as i32);
                        let wz = geodata.floor_z(wx, wy, bot.loc_z).unwrap_or(wp.2);
                        if geodata.can_walk_straight(cur, (wx, wy, wz)) {
                            let rem_dist = ((wp.0 - wx) as f64).hypot((wp.1 - wy) as f64);
                            let run_ms = (rem_dist / eff_speed.max(1.0) * 1_000.0)
                                .ceil()
                                .clamp(1.0, i64::MAX as f64) as i64;
                            let head = compute_l2_heading(wdx, wdy, 0);
                            bot.move_from = cur;
                            bot.loc_x = wx;
                            bot.loc_y = wy;
                            bot.loc_z = wz;
                            bot.target_x = wp.0;
                            bot.target_y = wp.1;
                            bot.target_z = wp.2;
                            bot.move_started_ms = epoch_now;
                            bot.move_ends_ms = epoch_now.saturating_add(run_ms);
                            moved_to = Some((bot.loc_x, bot.loc_y, bot.loc_z as f32));
                            move_event = CompanionMoveEvent::Move {
                                from: cur,
                                target: wp,
                                pos: (wx, wy, wz),
                                head,
                            };
                            stepped = true;
                        } else {
                            stop_companion_here(bot, epoch_now, true);
                        }
                    } else {
                        stop_companion_here(bot, epoch_now, true);
                    }
                } else {
                    stop_companion_here(bot, epoch_now, false);
                }
                if !stepped {
                    bot.target_x = bot.loc_x;
                    bot.target_y = bot.loc_y;
                    bot.target_z = bot.loc_z;
                    bot.move_from = (bot.loc_x, bot.loc_y, bot.loc_z);
                    bot.move_started_ms = epoch_now;
                    bot.move_ends_ms = epoch_now;
                    move_event = CompanionMoveEvent::Stop {
                        pos: (bot.loc_x, bot.loc_y, bot.loc_z),
                        head: compute_l2_heading(dx, dy, 0),
                    };
                }
            }
        } else {
            stop_companion_here(bot, epoch_now, true);
            move_event = CompanionMoveEvent::Stop {
                pos: (bot.loc_x, bot.loc_y, bot.loc_z),
                head: compute_l2_heading(dx, dy, 0),
            };
        }
        Some(PartyFollowOutcome {
            bot_name: bot.name.clone(),
            prompt_errand: was_errand,
            moved_to,
            move_event,
        })
    }

    #[inline]
    pub(in crate::game_server) fn bot_display_name(
        state: &WorldState,
        target_id: u32,
    ) -> Option<String> {
        let idx = *state.sim.living.by_id.get(&i64::from(target_id))?;
        state.sim.living.bots.get(idx).map(|b| b.name.clone())
    }

    #[inline]
    pub(in crate::game_server) fn find_known_bot_by_name(
        state: &WorldState,
        conn_id: u64,
        name: &str,
    ) -> Option<i64> {
        bot_visibility::find_known_bot_by_name(state, conn_id, name)
    }

    #[inline]
    pub(in crate::game_server) fn check_bot_party_eligible(
        state: &WorldState,
        conn_id: u64,
        bot_id: i64,
    ) -> Result<(String, i32, i32), &'static str> {
        bot_visibility::check_bot_party_eligible(state, conn_id, bot_id)
    }

    #[inline]
    pub(in crate::game_server) fn on_bot_ask_for_team_up(
        state: &mut WorldState,
        conn_id: u64,
        name: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) -> bool {
        bot_visibility::on_bot_ask_for_team_up(state, conn_id, name, outbound)
    }

    #[inline]
    pub(in crate::game_server) fn is_bot_trade_eligible(state: &WorldState, conn_id: u64, bot_id: i64) -> bool {
        bot_visibility::is_bot_trade_eligible(state, conn_id, bot_id)
    }

    #[inline]
    pub(in crate::game_server) fn flush_persist_barrier(living: &BotsRuntime) {
        living.flush_persist_barrier();
    }

    #[inline]
    pub(in crate::game_server) fn flush_on_shutdown(
        living: &mut BotsRuntime,
        store: &Arc<Mutex<WorldStore>>,
    ) {
        living.flush_on_shutdown(store);
    }

    #[inline]
    pub(in crate::game_server) fn bot_adena_add(living: &mut BotsRuntime, partner_char: i64, adena_delta: i64) {
        if let Some(&idx) = living.by_id.get(&partner_char) {
            living.bots[idx].adena = living.bots[idx]
                .adena
                .saturating_add(adena_delta);
        }
    }

    #[inline]
    pub(in crate::game_server) fn on_bot_private_store_buy(
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        buyer_id: i64,
        buyer_max_load: f64,
        seller_id: i64,
        trade: &ActiveMerchantTrade,
        rows_flat: &[i32],
        outbound: &mut Vec<OutboundCmd>,
    ) {
        bot_visibility::on_bot_private_store_buy(
            world_data,
            store,
            state,
            conn_id,
            buyer_id,
            buyer_max_load,
            seller_id,
            trade,
            rows_flat,
            outbound,
        );
    }

    #[inline]
    pub(in crate::game_server) fn on_bot_private_store_sell(
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        seller_id: i64,
        buyer_id: i64,
        trade: &ActiveMerchantTrade,
        rows_flat: &[i32],
        outbound: &mut Vec<OutboundCmd>,
    ) {
        bot_visibility::on_bot_private_store_sell(
            world_data,
            store,
            state,
            conn_id,
            seller_id,
            buyer_id,
            trade,
            rows_flat,
            outbound,
        );
    }

    #[inline]
    pub(in crate::game_server) fn handle_bot_click(
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        target_id: i32,
        prev_target: Option<i32>,
        outbound: &mut Vec<OutboundCmd>,
    ) -> BotClick {
        bot_visibility::handle_bot_click(
            world_data,
            store,
            state,
            conn_id,
            target_id,
            prev_target,
            outbound,
        )
    }

    #[inline]
    pub(in crate::game_server) fn whisper_to_visible_bot(
        state: &mut WorldState,
        conn_id: u64,
        speaker_id: i32,
        target_name: &str,
        text: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) -> bool {
        bot_visibility::whisper_to_visible_bot(
            state,
            conn_id,
            speaker_id,
            target_name,
            text,
            outbound,
        )
    }

    #[inline]
    pub(in crate::game_server) fn bot_reflect_dam(state: &WorldState, bot_id: u32) -> Option<f64> {
        bot_visibility::bot_reflect_dam(state, bot_id)
    }

    #[inline]
    pub(in crate::game_server) fn apply_damage_to_bot(
        state: &mut WorldState,
        attacker_id: u32,
        bot_id: u32,
        damage: i32,
        now_ms: u64,
        outbound: &mut Vec<OutboundCmd>,
        refresh: Option<(&LoadedWorldData, &Arc<Mutex<WorldStore>>)>,
        pre_attack: Option<(u32, u32, &[u8])>,
    ) -> i32 {
        bot_visibility::apply_damage_to_bot(
            state,
            attacker_id,
            bot_id,
            damage,
            now_ms,
            outbound,
            refresh,
            pre_attack,
        )
    }

    #[inline]
    pub(in crate::game_server) fn bot_relation_attackable(
        state: &WorldState,
        viewer_clan_id: i64,
        bot_id: i64,
    ) -> bool {
        bot_visibility::bot_relation_attackable(state, viewer_clan_id, bot_id)
    }

    #[inline]
    pub(in crate::game_server) fn bot_attack_target(
        state: &WorldState,
        bot_id: u32,
    ) -> Option<(bool, f64, f64, f64, f64)> {
        bot_visibility::bot_attack_target(state, bot_id)
    }

    #[inline]
    pub(in crate::game_server) fn approach_target_radius(state: &WorldState, target_id: u32) -> Option<f64> {
        bot_visibility::approach_target_radius(state, target_id)
    }

    #[inline]
    pub(in crate::game_server) fn approach_target_info(
        state: &WorldState,
        target_id: u32,
    ) -> Option<(l2_hot_world_core::EntitySnapshot, bool, f64)> {
        bot_visibility::approach_target_info(state, target_id)
    }

    #[inline]
    pub(in crate::game_server) fn bot_melee_target(state: &WorldState, bot_id: u32) -> Option<BotMeleeTarget> {
        bot_visibility::bot_melee_target(state, bot_id)
    }

    #[inline]
    pub(in crate::game_server) fn bot_skill_target(state: &WorldState, bot_id: u32) -> Option<(f64, f64, f64, f64)> {
        bot_visibility::bot_skill_target(state, bot_id)
    }

    #[inline]
    pub(in crate::game_server) fn bot_skill_defender(state: &WorldState, bot_id: u32) -> Option<(i32, f64, f64)> {
        bot_visibility::bot_skill_defender(state, bot_id)
    }

    #[inline]
    pub(in crate::game_server) fn bot_alive_for_combat(state: &WorldState, bot_id: u32) -> bool {
        bot_visibility::bot_alive_for_combat(state, bot_id)
    }

    #[inline]
    pub(in crate::game_server) fn notify_bot_attacked(
        state: &mut WorldState,
        bot_id: u32,
        attacker_player_id: u32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        bot_visibility::notify_bot_attacked(state, bot_id, attacker_player_id, outbound);
    }

    #[inline]
    pub(in crate::game_server) fn bot_damage_modifiers(
        state: &WorldState,
        bot_id: u32,
    ) -> Option<l2_hot_combat_core::DamageModifierStats> {
        bot_visibility::bot_damage_modifiers(state, bot_id)
    }

    #[inline]
    pub(in crate::game_server) fn bot_lethal_target(
        state: &WorldState,
        target_id: u32,
        fallback_cp: f64,
    ) -> Option<(usize, i64, f64, f64)> {
        let bot_i64 = i64::from(target_id);
        let &idx = state.sim.living.by_id.get(&bot_i64)?;
        let bot = &state.sim.living.bots[idx];
        if bot.dead {
            return None;
        }
        let cp = bot_visibility::bot_tracked_cp(state, bot_i64).unwrap_or(fallback_cp);
        Some((idx, bot_i64, f64::from(bot.level.max(1)), cp))
    }

    #[inline]
    pub(in crate::game_server) fn set_bot_vitals_and_broadcast(
        state: &mut WorldState,
        idx: usize,
        bot_id: i64,
        new_hp: f64,
        new_cp: f64,
        status_pkt: &[u8],
        outbound: &mut Vec<OutboundCmd>,
    ) {
        bot_visibility::set_bot_vitals_and_broadcast(
            state,
            idx,
            bot_id,
            new_hp,
            new_cp,
            status_pkt,
            outbound,
        );
    }
}

#[cfg(not(feature = "bots"))]
mod imp {
    use super::*;

    #[inline]
    pub(in crate::game_server) fn set_geodata_shared(
        _living: &mut BotsRuntime,
        _cache: SharedRegionCache,
        _barriers: crate::game_server::geodata::SharedDynamicBarriersHandle,
    ) {}

    #[inline]
    pub(in crate::game_server) fn clear_visibility(_living: &mut BotsRuntime) {}

    #[inline]
    pub(in crate::game_server) fn bot_count(_living: &BotsRuntime) -> usize {
        0
    }

    #[inline]
    pub(in crate::game_server) fn bench_counts(_living: &BotsRuntime) -> (usize, usize, usize, usize) {
        (0, 0, 0, 0)
    }

    #[inline]
    pub(in crate::game_server) fn contains_bot_id(_living: &BotsRuntime, _char_id: i64) -> bool {
        false
    }

    #[inline]
    pub(in crate::game_server) fn is_bot_id(_state: &WorldState, _entity_id: u32) -> bool {
        false
    }

    #[inline]
    pub(in crate::game_server) fn is_tracked(_living: &BotsRuntime, _bot_id: i64) -> bool {
        false
    }


    #[inline]
    pub(in crate::game_server) fn clear_desired_bots(_living: &mut BotsRuntime) {}

    #[inline]
    pub(in crate::game_server) fn insert_desired_bot(_living: &mut BotsRuntime, _bot_id: i64) {}

    #[inline]
    pub(in crate::game_server) fn compute_aoi_bot_diff(_living: &mut BotsRuntime, _known: &HashSet<i64>) {}

    #[inline]
    pub(in crate::game_server) fn arrived_bots_len(_living: &BotsRuntime) -> usize {
        0
    }

    #[inline]
    pub(in crate::game_server) fn arrived_bot_at(_living: &BotsRuntime, _idx: usize) -> i64 {
        0
    }

    #[inline]
    pub(in crate::game_server) fn departed_bots_len(_living: &BotsRuntime) -> usize {
        0
    }

    #[inline]
    pub(in crate::game_server) fn departed_bot_at(_living: &BotsRuntime, _idx: usize) -> i64 {
        0
    }

    #[inline]
    pub(in crate::game_server) fn queue_bot_arrival(
        _state: &mut WorldState,
        _conn_id: u64,
        _bot_id: i64,
        _outbound: &mut Vec<OutboundCmd>,
    ) {
    }

    #[inline]
    pub(in crate::game_server) fn clear_bot_target_refs(_session: &mut ConnSession, _bot_id: i64) {}

    #[inline]
    pub(in crate::game_server) fn tick_bot_combat_with_stats(
        _world_data: &LoadedWorldData,
        _store: &Arc<Mutex<WorldStore>>,
        _state: &mut WorldState,
        _outbound: &mut Vec<OutboundCmd>,
    ) {
    }

    #[inline]
    pub(in crate::game_server) fn tick_bot_trades(_state: &mut WorldState) {}

    #[inline]
    pub(in crate::game_server) fn tick_living_world(
        _world_data: &LoadedWorldData,
        _store: &Arc<Mutex<WorldStore>>,
        _sim: &mut WorldSim,
        _now_ms: i64,
        _players: &[(i64, f64, f64)],
        _newly_activated_sieges: &[u32],
    ) {
    }

    #[inline]
    pub(in crate::game_server) fn tick_cold_epics(
        _world_data: &LoadedWorldData,
        _store: &Arc<Mutex<WorldStore>>,
        _state: &mut WorldState,
        _epoch_now_ms: i64,
        _outbound: &mut Vec<OutboundCmd>,
    ) {
    }

    #[inline]
    pub(in crate::game_server) fn tick_cold_olympiad(
        _world_data: &LoadedWorldData,
        _store: &Arc<Mutex<WorldStore>>,
        _state: &mut WorldState,
        _epoch_now_ms: i64,
        _outbound: &mut Vec<OutboundCmd>,
    ) {
    }

    #[inline]
    pub(in crate::game_server) fn drain_cold_olympiad_before_cycle_settlement(
        _store: &Arc<Mutex<WorldStore>>,
        _state: &mut WorldState,
        _epoch_now_ms: i64,
    ) {
    }

    #[inline]
    pub(in crate::game_server) fn on_sieges_cleared(_living: &mut BotsRuntime, _cleared_ids: &[u32]) {}

    #[inline]
    pub(in crate::game_server) fn on_clan_hall_tick(
        _world_data: &LoadedWorldData,
        _store: &Arc<Mutex<WorldStore>>,
        _state: &mut WorldState,
        _now_ms: i64,
    ) {
    }

    #[inline]
    pub(in crate::game_server) fn sync_companion_move_event(
        _state: &mut WorldState,
        _bot_id: i64,
        _event: CompanionMoveEvent,
        _outbound: &mut Vec<OutboundCmd>,
    ) {
    }

    #[inline]
    pub(in crate::game_server) fn sync_visible_bots(
        _world_data: &LoadedWorldData,
        _store: &Arc<Mutex<WorldStore>>,
        _state: &mut WorldState,
        _now_epoch_ms: u64,
        _aoi_radius: f64,
        _outbound: &mut Vec<OutboundCmd>,
    ) -> bool {
        false
    }

    #[inline]
    pub(in crate::game_server) fn collect_observer_overlay(
        _state: &WorldState,
        _world: &LoadedWorldData,
        now_ms: u64,
    ) -> BotObserverOverlay {
        BotObserverOverlay {
            epoch: "native-base".to_string(),
            revision: 0,
            bots: Vec::new(),
            hot_bots: 0,
            merchants: 0,
            parties: 0,
            active_raids: 0,
            raid_bosses: serde_json::json!({
                "generatedAt": now_ms,
                "total": 0,
                "counts": {"alive": 0, "respawning": 0, "missing": 0},
                "bosses": []
            }),
            bot_clans: Vec::new(),
            bot_clan_ids: HashSet::new(),
            bot_members: 0,
            bot_level_counts: Vec::new(),
            bot_war_pairs: std::collections::BTreeSet::new(),
            war_events: Vec::new(),
            market_stores: Vec::new(),
            market_transactions_recent: Vec::new(),
            market_transactions_by_item: Vec::new(),
            market_trades: 0,
            market_volume: 0,
            market_adena: 0,
            total_bot_adena: 0,
            events: Vec::new(),
            events_recorded: 0,
            bots_enabled: false,
        }
    }

    #[inline]
    pub(in crate::game_server) fn clan_name(_living: &BotsRuntime, _clan_id: i64) -> Option<String> {
        None
    }

    #[inline]
    pub(in crate::game_server) fn clan_leader_and_level(
        _living: &BotsRuntime,
        _clan_id: i64,
        _char_id: i64,
    ) -> Option<(bool, i32)> {
        None
    }

    #[inline]
    pub(in crate::game_server) fn bot_clan_id(_living: &BotsRuntime, _char_id: i64) -> Option<i64> {
        None
    }

    #[inline]
    #[allow(dead_code)]
    pub(in crate::game_server) fn bot_level_and_clan(_living: &BotsRuntime, _bot_id: i64) -> Option<(i32, i64)> {
        None
    }

    #[inline]
    pub(in crate::game_server) fn bot_clan_war_directions(
        state: &WorldState,
        viewer_clan_id: i64,
        bot_clan_id: i64,
    ) -> (bool, bool) {
        if bot_clan_id == 0 || viewer_clan_id == 0 || viewer_clan_id == bot_clan_id {
            return (false, false);
        }
        (
            state
                .sim
                .player_clan_wars
                .contains(&(viewer_clan_id, bot_clan_id)),
            state
                .sim
                .player_clan_wars
                .contains(&(bot_clan_id, viewer_clan_id)),
        )
    }

    #[inline]
    pub(in crate::game_server) fn bot_view_karma(_state: &WorldState, _bot_id: i64) -> i32 {
        0
    }

    #[inline]
    pub(in crate::game_server) fn refresh_bot_clan_view(
        _state: &mut WorldState,
        _bot_id: i64,
        _clan_id: i64,
        _outbound: &mut Vec<OutboundCmd>,
    ) {
    }

    #[inline]
    pub(in crate::game_server) fn bot_arena_info(_living: &BotsRuntime, _bot_id: i64) -> Option<BotArenaInfo> {
        None
    }

    #[inline]
    pub(in crate::game_server) fn remove_clan_war_edge(
        _living: &mut BotsRuntime,
        _attacker_id: i64,
        _defender_id: i64,
    ) {
    }

    #[inline]
    pub(in crate::game_server) fn remove_clan_wars_for_clan(
        _living: &mut BotsRuntime,
        _clan_id: i64,
    ) {
    }

    #[inline]
    pub(in crate::game_server) fn bot_party_member_info(
        _living: &BotsRuntime,
        _char_id: i64,
    ) -> Option<BotPartyMemberInfo> {
        None
    }

    #[inline]
    pub(in crate::game_server) fn party_companion_reward_level(
        _state: &WorldState,
        _char_id: i64,
    ) -> Option<i32> {
        None
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(in crate::game_server) fn award_party_companion_share(
        _world_data: &LoadedWorldData,
        _state: &mut WorldState,
        _bot_id: i64,
        _gained_exp: i64,
        _gained_sp: i64,
    ) {
    }

    #[inline]
    pub(in crate::game_server) fn release_party_companion(_living: &mut BotsRuntime, _char_id: i64, _now_ms: i64) {}

    #[inline]
    pub(in crate::game_server) fn activate_party_companion(
        _living: &mut BotsRuntime,
        _bot_id: i64,
        _epoch_now: i64,
    ) {
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(in crate::game_server) fn tick_party_companion_follow(
        _living: &mut BotsRuntime,
        _geodata: &mut crate::game_server::geodata::NativeGeodata,
        _char_id: i64,
        _epoch_now: i64,
        _dt_ms: u64,
        _lx: f32,
        _ly: f32,
        _lz: f32,
        _max_step: f64,
    ) -> Option<PartyFollowOutcome> {
        None
    }

    #[inline]
    pub(in crate::game_server) fn bot_display_name(
        _state: &WorldState,
        _target_id: u32,
    ) -> Option<String> {
        None
    }

    #[inline]
    pub(in crate::game_server) fn find_known_bot_by_name(
        _state: &WorldState,
        _conn_id: u64,
        _name: &str,
    ) -> Option<i64> {
        None
    }

    #[inline]
    pub(in crate::game_server) fn check_bot_party_eligible(
        _state: &WorldState,
        _conn_id: u64,
        _bot_id: i64,
    ) -> Result<(String, i32, i32), &'static str> {
        Err("I can't join a party right now.")
    }

    #[inline]
    pub(in crate::game_server) fn on_bot_ask_for_team_up(
        _state: &mut WorldState,
        _conn_id: u64,
        _name: &str,
        _outbound: &mut Vec<OutboundCmd>,
    ) -> bool {
        false
    }

    #[inline]
    pub(in crate::game_server) fn is_bot_trade_eligible(_state: &WorldState, _conn_id: u64, _bot_id: i64) -> bool {
        false
    }

    #[inline]
    pub(in crate::game_server) fn flush_persist_barrier(_living: &BotsRuntime) {}

    #[inline]
    pub(in crate::game_server) fn flush_on_shutdown(
        _living: &mut BotsRuntime,
        _store: &Arc<Mutex<WorldStore>>,
    ) {}

    #[inline]
    pub(in crate::game_server) fn bot_adena_add(_living: &mut BotsRuntime, _partner_char: i64, _adena_delta: i64) {}

    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub(in crate::game_server) fn on_bot_private_store_buy(
        _world_data: &LoadedWorldData,
        _store: &Arc<Mutex<WorldStore>>,
        _state: &mut WorldState,
        _conn_id: u64,
        _buyer_id: i64,
        _buyer_max_load: f64,
        _seller_id: i64,
        _trade: &ActiveMerchantTrade,
        _rows_flat: &[i32],
        _outbound: &mut Vec<OutboundCmd>,
    ) {
    }

    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub(in crate::game_server) fn on_bot_private_store_sell(
        _world_data: &LoadedWorldData,
        _store: &Arc<Mutex<WorldStore>>,
        _state: &mut WorldState,
        _conn_id: u64,
        _seller_id: i64,
        _buyer_id: i64,
        _trade: &ActiveMerchantTrade,
        _rows_flat: &[i32],
        _outbound: &mut Vec<OutboundCmd>,
    ) {
    }

    #[inline]
    pub(in crate::game_server) fn handle_bot_click(
        _world_data: &LoadedWorldData,
        _store: &Arc<Mutex<WorldStore>>,
        _state: &mut WorldState,
        _conn_id: u64,
        _target_id: i32,
        _prev_target: Option<i32>,
        _outbound: &mut Vec<OutboundCmd>,
    ) -> BotClick {
        BotClick::Ignored
    }

    #[inline]
    pub(in crate::game_server) fn whisper_to_visible_bot(
        _state: &mut WorldState,
        _conn_id: u64,
        _speaker_id: i32,
        _target_name: &str,
        _text: &str,
        _outbound: &mut Vec<OutboundCmd>,
    ) -> bool {
        false
    }

    #[inline]
    pub(in crate::game_server) fn bot_reflect_dam(_state: &WorldState, _bot_id: u32) -> Option<f64> {
        None
    }

    #[inline]
    pub(in crate::game_server) fn apply_damage_to_bot(
        _state: &mut WorldState,
        _attacker_id: u32,
        _bot_id: u32,
        _damage: i32,
        _now_ms: u64,
        _outbound: &mut Vec<OutboundCmd>,
        _refresh: Option<(&LoadedWorldData, &Arc<Mutex<WorldStore>>)>,
        _pre_attack: Option<(u32, u32, &[u8])>,
    ) -> i32 {
        0
    }

    #[inline]
    pub(in crate::game_server) fn bot_relation_attackable(
        _state: &WorldState,
        _viewer_clan_id: i64,
        _bot_id: i64,
    ) -> bool {
        false
    }

    #[inline]
    pub(in crate::game_server) fn bot_attack_target(
        _state: &WorldState,
        _bot_id: u32,
    ) -> Option<(bool, f64, f64, f64, f64)> {
        None
    }

    #[inline]
    pub(in crate::game_server) fn approach_target_radius(
        state: &WorldState,
        target_id: u32,
    ) -> Option<f64> {
        if crate::game_server::arena::is_arena_opponent(state, target_id) {
            return Some(crate::game_server::arena::ARENA_OPPONENT_RADIUS);
        }
        state
            .npc_world
            .npcs
            .get(&target_id)
            .map(|n| n.template.radius)
    }

    #[inline]
    pub(in crate::game_server) fn approach_target_info(
        _state: &WorldState,
        _target_id: u32,
    ) -> Option<(l2_hot_world_core::EntitySnapshot, bool, f64)> {
        None
    }

    #[inline]
    pub(in crate::game_server) fn bot_melee_target(_state: &WorldState, _bot_id: u32) -> Option<BotMeleeTarget> {
        None
    }

    #[inline]
    pub(in crate::game_server) fn bot_skill_target(
        _state: &WorldState,
        _bot_id: u32,
    ) -> Option<(f64, f64, f64, f64)> {
        None
    }

    #[inline]
    pub(in crate::game_server) fn bot_skill_defender(_state: &WorldState, _bot_id: u32) -> Option<(i32, f64, f64)> {
        None
    }

    #[inline]
    pub(in crate::game_server) fn bot_alive_for_combat(_state: &WorldState, _bot_id: u32) -> bool {
        false
    }

    #[inline]
    pub(in crate::game_server) fn notify_bot_attacked(
        _state: &mut WorldState,
        _bot_id: u32,
        _attacker_player_id: u32,
        _outbound: &mut Vec<OutboundCmd>,
    ) {
    }

    #[inline]
    pub(in crate::game_server) fn bot_damage_modifiers(
        _state: &WorldState,
        _bot_id: u32,
    ) -> Option<l2_hot_combat_core::DamageModifierStats> {
        None
    }

    #[inline]
    pub(in crate::game_server) fn bot_lethal_target(
        _state: &WorldState,
        _target_id: u32,
        _fallback_cp: f64,
    ) -> Option<(usize, i64, f64, f64)> {
        None
    }

    #[inline]
    pub(in crate::game_server) fn set_bot_vitals_and_broadcast(
        _state: &mut WorldState,
        _idx: usize,
        _bot_id: i64,
        _new_hp: f64,
        _new_cp: f64,
        _status_pkt: &[u8],
        _outbound: &mut Vec<OutboundCmd>,
    ) {
    }
}

pub(super) use imp::*;
