//! Seven Signs (`Events/SevenSigns/*`): cycle state, SSQStatus packets, the
//! Priest of Dawn/Dusk dialog and the Record of Seven Signs item.

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_signs_sky, encode_ssq_status, SsqStatusParams,
};
use l2_c4_protocol::ssq_status::{
    encode_ssq_status_page2, encode_ssq_status_page3, encode_ssq_status_page4,
};

use l2_hot_combat_core::{is_effect_active, EffectKind};
use l2_hot_world_core::{
    EntitySpec, FLAG_ALIVE, FLAG_FESTIVAL_MEMBER, FLAG_FESTIVAL_MOB, FLAG_FESTIVAL_SWARM,
    FLAG_HOSTILE, FLAG_NPC,
};
use l2_siege_core::seven_signs::{
    self as ssq_core, compute_standings, strife_owner, FestivalRecord, SsqPlayerRecord,
    FESTIVAL_FEES, FESTIVAL_LEVELS, FESTIVAL_POINTS, GNOSIS_NPC_ORATOR, GNOSIS_NPC_PREACHER,
    MAMMON_NPC_BLACKSMITH, MAMMON_NPC_BLACK_MARKETEER, MAMMON_NPC_CATA_GK, MAMMON_NPC_MERCHANT,
    MAMMON_NPC_NECRO_GK, SIDE_DAWN, SIDE_DUSK,
};
pub(super) use l2_siege_core::seven_signs::{SSQ_COMPETE, SSQ_PREPARE, SSQ_RESULTS, SSQ_VALIDATE};

use crate::config::SevenSignsConfig;
use crate::data_loader::{FestivalSpawnPoint, LoadedWorldData};
use crate::persistence::{AddItemSpec, ItemRecord, SevenSignsPlayerRow, SevenSignsStateRow};

use super::items::refresh_actor_equipment_and_stats;
use super::*;

pub(super) const BLOOD_OFFERING: u32 = 5901;
const FESTIVAL_MOB_RESPAWN_DELAY_MS: i64 = 60_000;
const FESTIVAL_OFFERING_PER_MOB: i64 = 1;
const FESTIVAL_REGISTER_RANGE: f64 = 500.0;
const FESTIVAL_SCORE_RANGE: f64 = 1300.0;
const SSQ_BLESSING_EFFECT_KEY: &str = "seven_signs";
const SSQ_BLESSING_EFFECT_LEVEL: i32 = 2;

const PERIOD_MESSAGES: [i32; 4] = [1183, 1176, 1184, 1177];
const SEAL_NAMES: [&str; 4] = ["Closed", "Avarice", "Gnosis", "Strife"];
const SIDE_NAMES: [&str; 3] = ["None", "Dusk", "Dawn"];
const RECORD_OF_SEVEN_SIGNS_PRICE: i64 = 500;
const SEAL_STONES: [(u32, &str); 3] = [
    (ssq_core::SEAL_STONE_BLUE, "Blue Seal Stones"),
    (ssq_core::SEAL_STONE_GREEN, "Green Seal Stones"),
    (ssq_core::SEAL_STONE_RED, "Red Seal Stones"),
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct SsqPlayer {
    pub side: u8,
    pub seal: u8,
    pub contribution: i64,
    pub count: i32,
    pub credit: i32,
    pub bonus: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct FestivalScoreEntry {
    pub score: i64,
    pub members: Vec<i64>,
}

#[derive(Clone, Debug)]
pub(super) struct FestivalRespawnEntry {
    pub respawn_at_ms: i64,
    pub npc_template_id: u32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub head: i32,
}

#[derive(Clone, Debug)]
pub(super) struct ActiveFestivalRound {
    pub bracket: u8,
    pub side: u8,
    pub start_ms: i64,
    pub end_ms: i64,
    pub admitted: bool,
    pub members: Vec<i64>,
    pub offerings_earned: i64,
    pub score: i64,
    pub spawned_npcs: Vec<u32>,
    pub secondary_spawned: bool,
    pub chests_spawned: bool,
    pub respawn_queue: Vec<FestivalRespawnEntry>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct SevenSignsState {
    pub initialized: bool,
    pub db_hydrated: bool,
    pub state_dirty: bool,
    pub rollover_dirty: bool,
    pub cycle: i32,
    pub period: u8,
    pub start_ms: i64,
    pub next_ms: i64,
    pub winner: u8,
    pub owners: [u8; 4],
    pub previous_owners: Option<[u8; 4]>,
    pub players: HashMap<i64, SsqPlayer>,
    pub festival_scores: HashMap<(u8, u8), FestivalScoreEntry>,
    pub festival_pots: HashMap<u8, i64>,
    pub festival_rounds: HashMap<String, ActiveFestivalRound>,
    pub festival_mob_tags: HashMap<u32, ssq_core::FestivalTag>,
    pub pending_prize_batches: Vec<(i32, Vec<(u8, Vec<(i64, i64)>)>, Vec<(u8, i64)>)>,
    pub pending_cleanup_npcs: Vec<u32>,
    pub pending_cleanup_members: Vec<i64>,
    pub last_festival_tick_ms: i64,
    pub mammon_npcs: Vec<(u32, u32)>,
    /// Winning cabal side currently backing dynamic `preacher_of_doom_*` / `orator_of_revelations_*` spawns.
    pub mammon_gnosis_winner: u8,
}

/// `Rules.periods[period]`.
fn period_name(period: u8) -> &'static str {
    match period {
        0 => "Preparation",
        1 => "Competition",
        2 => "Results",
        _ => "Seal validation",
    }
}

impl SevenSignsState {
    /// `SevenSigns.strife()`: the winning cabal (1 = Dusk, 2 = Dawn) when it
    /// controls the Strife seal during seal validation, otherwise 0. The castle
    /// tax ceiling maps this to `[15, 5, 25][strife]`.
    pub(super) fn strife(&self) -> u8 {
        strife_owner(self.period, self.winner, self.owners)
    }

    pub(super) fn initialize_and_persist(
        &mut self,
        cfg: &SevenSignsConfig,
        now_ms: i64,
        store: &Arc<Mutex<WorldStore>>,
    ) {
        if !self.initialized {
            // Never fabricate Cycle 1 over potentially existing SQLite state
            // when the preceding `hydrate_from_store` failed transiently.
            if !self.db_hydrated {
                eprintln!(
                    "[seven-signs] skipping initialize_and_persist before successful hydration"
                );
                return;
            }
            let init = ssq_core::SevenSignsCycleState::initial(
                now_ms,
                cfg.phase_minutes,
                cfg.change_hour,
            );
            self.cycle = init.cycle;
            self.period = init.period;
            self.start_ms = init.start;
            self.next_ms = init.next;
            self.winner = init.winner;
            self.owners = init.owners;
            self.previous_owners = init.previous_owners;
            self.initialized = true;
            self.advance(cfg, now_ms);
            let cycle_changed = self.cycle != init.cycle;
            let persisted = if cycle_changed {
                self.persist_cycle_rollover(store, now_ms)
            } else {
                self.persist_state(store, now_ms)
            };
            self.state_dirty = !persisted;
            self.rollover_dirty = !persisted && cycle_changed;
            if persisted && cycle_changed {
                self.db_hydrated = true;
            }
            if !self.pending_prize_batches.is_empty() {
                self.flush_pending_prizes(store);
            }
            return;
        }
        let _ = self.advance_and_persist(cfg, now_ms, store);
    }

    pub(super) fn advance_and_persist(
        &mut self,
        cfg: &SevenSignsConfig,
        now_ms: i64,
        store: &Arc<Mutex<WorldStore>>,
    ) -> bool {
        let prev_cycle = self.cycle;
        let prev_period = self.period;
        let prev_start_ms = self.start_ms;
        let prev_next_ms = self.next_ms;
        let prev_winner = self.winner;
        let prev_owners = self.owners;
        let prev_previous_owners = self.previous_owners;
        self.advance(cfg, now_ms);
        let state_changed = self.cycle != prev_cycle
            || self.period != prev_period
            || self.start_ms != prev_start_ms
            || self.next_ms != prev_next_ms
            || self.winner != prev_winner
            || self.owners != prev_owners
            || self.previous_owners != prev_previous_owners;
        if !state_changed && !self.state_dirty && !self.rollover_dirty {
            return true;
        }
        let cycle_changed = self.cycle != prev_cycle || self.rollover_dirty;
        let persisted = if cycle_changed {
            self.persist_cycle_rollover(store, now_ms)
        } else {
            self.persist_state(store, now_ms)
        };
        self.state_dirty = !persisted;
        self.rollover_dirty = !persisted && cycle_changed;
        if persisted && cycle_changed {
            self.db_hydrated = true;
        }
        if !self.pending_prize_batches.is_empty() {
            self.flush_pending_prizes(store);
        }
        persisted
    }

    fn state_row(&self, updated_at: i64) -> SevenSignsStateRow {
        SevenSignsStateRow {
            cycle: self.cycle,
            period: self.period,
            start_ms: self.start_ms,
            next_ms: self.next_ms,
            winner: self.winner,
            owners: self.owners,
            previous_owners: self.previous_owners,
            updated_at,
        }
    }

    fn player_row(
        &self,
        character_id: i64,
        player: &SsqPlayer,
        updated_at: i64,
    ) -> SevenSignsPlayerRow {
        SevenSignsPlayerRow {
            cycle: self.cycle,
            character_id,
            side: player.side,
            seal: player.seal,
            contribution: player.contribution,
            count: player.count,
            credit: player.credit,
            bonus: player.bonus,
            updated_at,
        }
    }

    pub(super) fn persist_state(&self, store: &Arc<Mutex<WorldStore>>, now_ms: i64) -> bool {
        let row = self.state_row(now_ms);
        let Ok(mut st) = store.lock() else {
            eprintln!("[seven-signs] store lock poisoned; failed to persist state cycle={}", self.cycle);
            return false;
        };
        if let Err(err) = st.save_seven_signs_state(&row) {
            eprintln!("[seven-signs] failed to persist seven_signs_state cycle={}: {err}", self.cycle);
            return false;
        }
        true
    }

    #[cfg(any(feature = "bots", test))]
    pub(super) fn player_row_for(
        &self,
        actor_id: i64,
        now_ms: i64,
    ) -> Option<SevenSignsPlayerRow> {
        self.players
            .get(&actor_id)
            .map(|player| self.player_row(actor_id, player, now_ms))
    }

    #[cfg(any(feature = "bots", test))]
    pub(super) fn persist_player(
        &self,
        store: &Arc<Mutex<WorldStore>>,
        actor_id: i64,
        now_ms: i64,
    ) -> bool {
        let Some(player) = self.players.get(&actor_id) else {
            return false;
        };
        let row = self.player_row(actor_id, player, now_ms);
        let Ok(mut st) = store.lock() else {
            eprintln!("[seven-signs] store lock poisoned; failed to persist player char={actor_id}");
            return false;
        };
        if let Err(err) = st.upsert_seven_signs_player(&row) {
            eprintln!(
                "[seven-signs] failed to persist seven_signs_players cycle={} char={actor_id}: {err}",
                self.cycle
            );
            return false;
        }
        true
    }

    pub(super) fn persist_state_and_player(
        &self,
        store: &Arc<Mutex<WorldStore>>,
        actor_id: i64,
        now_ms: i64,
    ) -> bool {
        let Some(player) = self.players.get(&actor_id) else {
            return false;
        };
        let state_row = self.state_row(now_ms);
        let player_row = self.player_row(actor_id, player, now_ms);
        let Ok(mut st) = store.lock() else {
            eprintln!(
                "[seven-signs] store lock poisoned; failed to persist state+player char={actor_id}"
            );
            return false;
        };
        if let Err(err) = st.save_seven_signs_state_and_player_atomic(&state_row, &player_row) {
            eprintln!(
                "[seven-signs] failed to persist state+player cycle={} char={actor_id}: {err}",
                self.cycle
            );
            return false;
        }
        true
    }

    fn persist_cycle_rollover(&self, store: &Arc<Mutex<WorldStore>>, now_ms: i64) -> bool {
        let state_row = self.state_row(now_ms);
        let players: Vec<SevenSignsPlayerRow> = self
            .players
            .iter()
            .map(|(&char_id, player)| self.player_row(char_id, player, now_ms))
            .collect();
        let Ok(mut st) = store.lock() else {
            eprintln!(
                "[seven-signs] store lock poisoned; failed to persist cycle rollover cycle={}",
                self.cycle
            );
            return false;
        };
        if let Err(err) = st.replace_seven_signs_cycle_atomic(&state_row, &players) {
            eprintln!(
                "[seven-signs] failed to persist cycle rollover cycle={}: {err}",
                self.cycle
            );
            return false;
        }
        true
    }

    pub(super) fn advance(&mut self, cfg: &SevenSignsConfig, now_ms: i64) {
        let mut guard = 0;
        while now_ms >= self.next_ms && guard < 10_000 {
            guard += 1;
            let prev_period = self.period;
            let mut cycle_state = ssq_core::SevenSignsCycleState {
                cycle: self.cycle,
                period: self.period,
                start: self.start_ms,
                next: self.next_ms,
                winner: self.winner,
                owners: self.owners,
                previous_owners: self.previous_owners,
                players: if matches!(prev_period, SSQ_COMPETE | SSQ_VALIDATE) {
                    self.core_records()
                } else {
                    std::collections::BTreeMap::new()
                },
                records: if prev_period == SSQ_COMPETE {
                    self.core_festival_records()
                } else {
                    std::collections::BTreeMap::new()
                },
                // Leave pots empty so `SevenSignsCycleState::advance_step` never credits
                // winning festival pots into `SsqPlayer::bonus`; runtime prizes are
                // paid exclusively via `seven_signs_festival_prizes`.
                pots: std::collections::BTreeMap::new(),
                certificates: std::collections::BTreeMap::new(),
                runs: std::collections::BTreeMap::new(),
                best: None,
            };
            cycle_state.advance_step(cfg.phase_minutes, cfg.change_hour);
            self.cycle = cycle_state.cycle;
            self.period = cycle_state.period;
            self.start_ms = cycle_state.start;
            self.next_ms = cycle_state.next;
            self.winner = cycle_state.winner;
            self.owners = cycle_state.owners;
            self.previous_owners = cycle_state.previous_owners;
            if prev_period == SSQ_PREPARE || prev_period == SSQ_RESULTS {
                continue;
            }
            if prev_period == SSQ_COMPETE {
                self.enqueue_festival_cleanup();
                // Winning-side festival prize pots (including pooled losing/tied
                // bracket fees weighted by `FESTIVAL_POINTS`) are paid exclusively
                // through `seven_signs_festival_prizes` (claimed at the Festival Guide)
                // and must not also be credited into `SsqPlayer::bonus`.
                if self.winner != 0 {
                    let by_side = self.core_festival_records_by_side();
                    let pool_out = ssq_core::compute_festival_pool_payouts(
                        self.winner,
                        &self.festival_pots.iter().map(|(&k, &v)| (k, v)).collect(),
                        &by_side,
                    );
                    let mut payouts: Vec<(u8, Vec<(i64, i64)>)> = Vec::new();
                    for (bracket, (shares, _res)) in pool_out.winning_payouts {
                        payouts.push((bracket, shares));
                    }
                    let mut residuals: Vec<(u8, i64)> = Vec::new();
                    for (bracket, res) in pool_out.residual_pots {
                        self.festival_pots.insert(bracket, res);
                        residuals.push((bracket, res));
                    }
                    if !payouts.is_empty() || !residuals.is_empty() {
                        self.pending_prize_batches.push((self.cycle, payouts, residuals));
                    }
                }
            } else {
                self.enqueue_festival_cleanup();
                self.festival_scores.clear();
                self.festival_pots.clear();
                self.db_hydrated = false;
                // Carried players were computed by `SevenSignsCycleState::advance_step`
                // using `carry_over_unclaimed_players`.
                self.players = cycle_state
                    .players
                    .into_iter()
                    .map(|(id, p)| {
                        (
                            id,
                            SsqPlayer {
                                side: p.side,
                                seal: p.seal,
                                contribution: p.contribution,
                                count: p.count as i32,
                                credit: p.credit as i32,
                                bonus: p.bonus as i32,
                            },
                        )
                    })
                    .collect();
            }
        }
    }

    fn enqueue_festival_cleanup(&mut self) {
        let rounds = std::mem::take(&mut self.festival_rounds);
        for (_, round) in rounds {
            self.pending_cleanup_npcs.extend(round.spawned_npcs);
            self.pending_cleanup_members.extend(round.members);
        }
        for npc_id in self.festival_mob_tags.keys() {
            self.pending_cleanup_npcs.push(*npc_id);
        }
        self.festival_mob_tags.clear();
    }

    fn core_festival_records_by_side(&self) -> std::collections::BTreeMap<(u8, u8), FestivalRecord> {
        self.festival_scores
            .iter()
            .filter(|((_, side), entry)| entry.score > 0 && matches!(*side, SIDE_DUSK | SIDE_DAWN))
            .map(|(&(bracket, side), entry)| {
                (
                    (bracket, side),
                    FestivalRecord {
                        side,
                        members: entry.members.clone(),
                        score: entry.score,
                    },
                )
            })
            .collect()
    }

    fn core_festival_records(&self) -> std::collections::BTreeMap<u8, FestivalRecord> {
        let mut best: std::collections::BTreeMap<u8, FestivalRecord> =
            std::collections::BTreeMap::new();
        let by_side = self.core_festival_records_by_side();
        for idx in 0..FESTIVAL_POINTS.len() {
            let Ok(bracket) = u8::try_from(idx) else {
                break;
            };
            let dusk = by_side.get(&(bracket, SIDE_DUSK));
            let dawn = by_side.get(&(bracket, SIDE_DAWN));
            let ds = dusk.map_or(0, |r| r.score);
            let dw = dawn.map_or(0, |r| r.score);
            if ds > dw {
                if let Some(r) = dusk {
                    best.insert(bracket, r.clone());
                }
            } else if dw > ds {
                if let Some(r) = dawn {
                    best.insert(bracket, r.clone());
                }
            }
        }
        best
    }

    pub(super) fn hydrate_from_store(&mut self, store: &Arc<Mutex<WorldStore>>) {
        if self.db_hydrated {
            return;
        }
        let (saved_state, saved_players, scores, pots) = {
            let Ok(st) = store.lock() else {
                return;
            };
            let saved_state = match st.load_seven_signs_state() {
                Ok(s) => s,
                Err(err) => {
                    eprintln!("[seven-signs] failed to load seven_signs_state: {err}");
                    return;
                }
            };
            let target_cycle = saved_state.as_ref().map_or(self.cycle, |s| s.cycle);
            let saved_players = match st.load_seven_signs_players(target_cycle) {
                Ok(p) => p,
                Err(err) => {
                    eprintln!(
                        "[seven-signs] failed to load seven_signs_players cycle={target_cycle}: {err}"
                    );
                    return;
                }
            };
            let scores = match st.load_festival_scores(target_cycle) {
                Ok(s) => s,
                Err(err) => {
                    eprintln!(
                        "[seven-signs] failed to load festival scores cycle={target_cycle}: {err}"
                    );
                    return;
                }
            };
            let pots = match st.load_festival_pots(target_cycle) {
                Ok(p) => p,
                Err(err) => {
                    eprintln!(
                        "[seven-signs] failed to load festival pots cycle={target_cycle}: {err}"
                    );
                    return;
                }
            };
            (saved_state, saved_players, scores, pots)
        };
        if let Some(row) = saved_state {
            self.cycle = row.cycle;
            self.period = row.period;
            self.start_ms = row.start_ms;
            self.next_ms = row.next_ms;
            self.winner = row.winner;
            self.owners = row.owners;
            self.previous_owners = row.previous_owners;
            self.initialized = true;
            self.players.clear();
            for p in saved_players {
                self.players.insert(
                    p.character_id,
                    SsqPlayer {
                        side: p.side,
                        seal: p.seal,
                        contribution: p.contribution,
                        count: p.count,
                        credit: p.credit,
                        bonus: p.bonus,
                    },
                );
            }
        } else if !saved_players.is_empty() {
            self.players.clear();
            for p in saved_players {
                self.players.insert(
                    p.character_id,
                    SsqPlayer {
                        side: p.side,
                        seal: p.seal,
                        contribution: p.contribution,
                        count: p.count,
                        credit: p.credit,
                        bonus: p.bonus,
                    },
                );
            }
        }
        self.festival_scores.clear();
        for (bracket, side, score, members) in scores {
            self.festival_scores
                .insert((bracket, side), FestivalScoreEntry { score, members });
        }
        self.festival_pots.clear();
        for (bracket, pot) in pots {
            self.festival_pots.insert(bracket, pot);
        }
        self.db_hydrated = true;
    }

    pub(super) fn flush_pending_prizes(&mut self, store: &Arc<Mutex<WorldStore>>) {
        if self.pending_prize_batches.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.pending_prize_batches);
        let Ok(mut st) = store.lock() else {
            self.pending_prize_batches = pending;
            return;
        };
        for (cycle, payouts, residuals) in pending {
            if let Err(err) = st.upsert_festival_prizes_batch_atomic(cycle, &payouts, &residuals) {
                eprintln!("[seven-signs] failed to persist festival prize batch cycle={cycle}: {err}");
                self.pending_prize_batches
                    .push((cycle, payouts, residuals));
            }
        }
    }

    fn core_records(&self) -> std::collections::BTreeMap<i64, SsqPlayerRecord> {
        self.players
            .iter()
            .map(|(&id, p)| {
                (
                    id,
                    SsqPlayerRecord {
                        side: p.side,
                        seal: p.seal,
                        contribution: p.contribution,
                        credit: i64::from(p.credit),
                        bonus: i64::from(p.bonus),
                        count: i64::from(p.count),
                    },
                )
            })
            .collect()
    }

    fn team_standings(&self) -> (ssq_core::TeamStandings, ssq_core::TeamStandings) {
        let outcome = compute_standings(
            &self.core_records(),
            &self.core_festival_records(),
            self.owners,
        );
        (outcome.dusk, outcome.dawn)
    }

    fn status_page1(&self, actor_id: i64, now_ms: i64) -> Vec<u8> {
        let p = self.players.get(&actor_id).cloned().unwrap_or_default();
        let (dusk_team, dawn_team) = self.team_standings();
        let dusk_stones = i32::try_from(dusk_team.stones.clamp(0, i64::from(i32::MAX))).unwrap_or(i32::MAX);
        let dawn_stones = i32::try_from(dawn_team.stones.clamp(0, i64::from(i32::MAX))).unwrap_or(i32::MAX);
        let dusk_fest = dusk_team.festival.clamp(0, i64::from(i32::MAX)) as i32;
        let dawn_fest = dawn_team.festival.clamp(0, i64::from(i32::MAX)) as i32;
        let dusk_total = dusk_team.total.clamp(0, i64::from(i32::MAX)) as i32;
        let dawn_total = dawn_team.total.clamp(0, i64::from(i32::MAX)) as i32;
        let total = i64::from(dusk_total) + i64::from(dawn_total);
        let (dusk_percent, dawn_percent) = if total > 0 {
            (
                u8::try_from(((i64::from(dusk_total) * 100) / total).clamp(0, 100)).unwrap_or(0),
                u8::try_from(((i64::from(dawn_total) * 100) / total).clamp(0, 100)).unwrap_or(0),
            )
        } else {
            (0, 0)
        };
        let remaining = if timefmt::utc_day(self.next_ms) == timefmt::utc_day(now_ms) {
            1287
        } else {
            1286
        };
        let params = SsqStatusParams {
            period: self.period,
            cycle: self.cycle,
            period_message: PERIOD_MESSAGES[usize::from(self.period.min(3))],
            remaining_message: remaining,
            player_cabal: p.side,
            player_seal: p.seal,
            player_stone_contrib: p.contribution.clamp(0, i64::from(i32::MAX)) as i32,
            player_adena_collect: i64::from(p.credit)
                .saturating_add(i64::from(p.bonus))
                .clamp(0, i64::from(i32::MAX)) as i32,
            dusk_stone_score: dusk_stones,
            dusk_festival_score: dusk_fest,
            dusk_total_score: dusk_total,
            dusk_percent,
            dawn_stone_score: dawn_stones,
            dawn_festival_score: dawn_fest,
            dawn_total_score: dawn_total,
            dawn_percent,
        };
        encode_ssq_status(&params)
    }

    fn status_page2(&self) -> Vec<u8> {
        let mut scores = [0i32; 10];
        let counts = [0u8; 10];
        for bracket in 0..5usize {
            for (side_idx, side_id) in [SIDE_DUSK, SIDE_DAWN].into_iter().enumerate() {
                if let Some(entry) = self.festival_scores.get(&(bracket as u8, side_id)) {
                    scores[bracket * 2 + side_idx] =
                        entry.score.clamp(0, i64::from(i32::MAX)) as i32;
                }
            }
        }
        encode_ssq_status_page2(self.period, &FESTIVAL_POINTS, &scores, &counts, &[])
    }

    fn status_page3(&self) -> Vec<u8> {
        let (dusk_team, dawn_team) = self.team_standings();
        let owners = [self.owners[1], self.owners[2], self.owners[3]];
        let dusk_pct = [
            u8::try_from(dusk_team.percent[1].clamp(0, 100)).unwrap_or(0),
            u8::try_from(dusk_team.percent[2].clamp(0, 100)).unwrap_or(0),
            u8::try_from(dusk_team.percent[3].clamp(0, 100)).unwrap_or(0),
        ];
        let dawn_pct = [
            u8::try_from(dawn_team.percent[1].clamp(0, 100)).unwrap_or(0),
            u8::try_from(dawn_team.percent[2].clamp(0, 100)).unwrap_or(0),
            u8::try_from(dawn_team.percent[3].clamp(0, 100)).unwrap_or(0),
        ];
        encode_ssq_status_page3(self.period, owners, dusk_pct, dawn_pct)
    }

    fn status_page4(&self, page: u8) -> Vec<u8> {
        let (outcome_winner, outcome_owners, prior) = match self.period {
            SSQ_COMPETE => {
                let live = compute_standings(
                    &self.core_records(),
                    &self.core_festival_records(),
                    self.owners,
                );
                (live.winner, live.owners, self.owners)
            }
            p if p >= SSQ_RESULTS => (
                self.winner,
                self.owners,
                self.previous_owners.unwrap_or(self.owners),
            ),
            _ => (0, [0; 4], self.owners),
        };
        let mut seal_owners = [0u8; 3];
        let mut messages = [0u16; 3];
        for seal in 1..=3usize {
            let kept = prior[seal] == outcome_winner;
            let message = if outcome_winner == 0 {
                1294
            } else if outcome_owners[seal] == outcome_winner {
                if kept {
                    1289
                } else {
                    1290
                }
            } else if kept {
                1291
            } else {
                1292
            };
            seal_owners[seal - 1] = outcome_owners[seal];
            messages[seal - 1] = message;
        }
        encode_ssq_status_page4(page, self.period, outcome_winner, seal_owners, messages)
    }

    pub(super) fn status_packet(&self, actor_id: i64, page: u8, now_ms: i64) -> Vec<u8> {
        match page {
            1 => self.status_page1(actor_id, now_ms),
            2 => self.status_page2(),
            3 => self.status_page3(),
            other => self.status_page4(other),
        }
    }
}

fn priest_side(npc_self_id: u32) -> Option<u8> {
    if (8078..=8084).contains(&npc_self_id) || matches!(npc_self_id, 8168 | 8692 | 8694) {
        Some(SIDE_DAWN)
    } else if (8085..=8091).contains(&npc_self_id) || matches!(npc_self_id, 8169 | 8693 | 8695) {
        Some(SIDE_DUSK)
    } else {
        None
    }
}

pub(super) fn chamberlain_castle_id(npc_self_id: u32) -> Option<u32> {
    match npc_self_id {
        12252 => Some(1), // Gludio
        12121 => Some(2), // Dion
        12152 => Some(3), // Giran
        12240 => Some(4), // Oren
        12255 => Some(5), // Aden
        12600 => Some(6), // Innadril
        12791 => Some(7), // Goddard
        _ => None,
    }
}

pub(super) fn festival_guide_side_bracket(npc_self_id: u32) -> Option<(u8, u8)> {
    if (8127..=8131).contains(&npc_self_id) {
        Some((SIDE_DAWN, (npc_self_id - 8127) as u8))
    } else if (8137..=8141).contains(&npc_self_id) {
        Some((SIDE_DUSK, (npc_self_id - 8137) as u8))
    } else {
        None
    }
}

fn is_mammon_npc(npc_self_id: u32) -> bool {
    matches!(
        npc_self_id,
        MAMMON_NPC_BLACK_MARKETEER
            | MAMMON_NPC_NECRO_GK
            | MAMMON_NPC_CATA_GK
            | MAMMON_NPC_MERCHANT
            | MAMMON_NPC_BLACKSMITH
    )
}

fn is_preacher_npc(npc_self_id: u32) -> bool {
    npc_self_id == GNOSIS_NPC_PREACHER
        || ((8172..=8200).contains(&npc_self_id) && npc_self_id % 2 == 0)
        || (8231..=8246).contains(&npc_self_id)
        || (8713..=8720).contains(&npc_self_id)
}

fn is_orator_npc(npc_self_id: u32) -> bool {
    npc_self_id == GNOSIS_NPC_ORATOR
        || ((8173..=8201).contains(&npc_self_id) && npc_self_id % 2 == 1)
        || (8247..=8254).contains(&npc_self_id)
        || (8721..=8728).contains(&npc_self_id)
}

fn is_gnosis_priest_npc(npc_self_id: u32) -> bool {
    is_preacher_npc(npc_self_id) || is_orator_npc(npc_self_id)
}

fn controls_seal(state: &SevenSignsState, seal: u8) -> bool {
    state.winner != 0 && state.owners[usize::from(seal)] == state.winner
}

fn gnosis_priest_html(state: &SevenSignsState, npc_self_id: u32, npc_name: &str) -> String {
    let message = if is_orator_npc(npc_self_id) {
        "I bless nearby members of the winning faction."
    } else {
        "I curse nearby members of the defeated faction."
    };
    let seal_owners = (1..=3)
        .map(|seal| {
            format!(
                "{}: {}",
                SEAL_NAMES[seal],
                SIDE_NAMES[usize::from(state.owners[seal].min(2))]
            )
        })
        .collect::<Vec<_>>()
        .join(" / ");
    let winner = SIDE_NAMES[usize::from(state.winner.min(2))];
    let active_note = if state.period == SSQ_VALIDATE && controls_seal(state, ssq_core::SEAL_GNOSIS)
    {
        "The effect is automatic and lasts 20 minutes."
    } else {
        "My power awakens only during Seal Validation when the winning side controls the Seal of Gnosis."
    };
    format!(
        "<html><body><font color=\"LEVEL\">{}</font><br>{message}<br>{active_note}<br>Winner: {winner}<br>{seal_owners}<br>{}</body></html>",
        escape_html(npc_name),
        link("home", "Refresh"),
    )
}

fn escape_html(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

fn link(action: &str, label: &str) -> String {
    format!(
        "<a action=\"bypass -h seven-signs {action}\">{}</a><br>",
        escape_html(label)
    )
}

pub(super) fn dialog_html(
    state: &SevenSignsState,
    cfg: &SevenSignsConfig,
    npc_name: &str,
    side: u8,
    actor_id: i64,
) -> String {
    dialog_html_with_notice(state, cfg, npc_name, side, actor_id, "")
}

fn dialog_html_with_notice(
    state: &SevenSignsState,
    cfg: &SevenSignsConfig,
    npc_name: &str,
    side: u8,
    actor_id: i64,
    notice: &str,
) -> String {
    let p = state.players.get(&actor_id).cloned().unwrap_or_default();
    let dusk_total = state
        .players
        .values()
        .filter(|x| x.side == SIDE_DUSK)
        .count();
    let dawn_total = state
        .players
        .values()
        .filter(|x| x.side == SIDE_DAWN)
        .count();
    let seal_owners = (1..=3)
        .map(|seal| format!("{}: {}", SEAL_NAMES[seal], SIDE_NAMES[usize::from(state.owners[seal].min(2))]))
        .collect::<Vec<_>>()
        .join(" / ");
    let mut body = String::new();
    if !notice.is_empty() {
        body.push_str(&format!("{}<br><br>", escape_html(notice)));
    }
    body.push_str(&format!(
        "Cycle {} - {}<br>Until {}<br>",
        state.cycle,
        period_name(state.period),
        timefmt::format_local_datetime(state.next_ms)
    ));
    body.push_str(&format!("Dusk {dusk_total} / Dawn {dawn_total}<br>"));
    body.push_str(&format!("{seal_owners}<br>"));
    if p.side != 0 {
        body.push_str(&format!(
            "Your side: {} / {}<br>Points: {} / {} (stones: {})<br>Pending AA: {}<br>",
            SIDE_NAMES[usize::from(p.side.min(2))],
            SEAL_NAMES[usize::from(p.seal.min(3))],
            p.contribution,
            cfg.max_contribution,
            p.count,
            i64::from(p.credit).saturating_add(i64::from(p.bonus))
        ));
    }
    if state.period == SSQ_COMPETE && p.side == 0 {
        body.push_str("Choose one seal for this cycle. You cannot switch sides.<br>");
        if side == SIDE_DAWN && cfg.castle_rules && cfg.dawn_fee > 0 {
            body.push_str(&format!(
                "After the second transfer without a castle: one certificate or {} Adena.<br>",
                cfg.dawn_fee
            ));
        }
        let side_name = SIDE_NAMES[usize::from(side.min(2))];
        for (index, name) in [
            "Avarice - necropolises",
            "Gnosis - catacombs",
            "Strife - castle sieges",
        ]
        .iter()
        .enumerate()
        {
            body.push_str(&link(
                &format!("join {}", index + 1),
                &format!("Join {side_name} / {name}"),
            ));
        }
    }
    if state.period == SSQ_COMPETE && p.side == side {
        for &(stone_id, label) in &SEAL_STONES {
            body.push_str(&link(
                &format!("contribute {stone_id}"),
                &format!("Contribute {label}"),
            ));
        }
    }
    if state.period == SSQ_VALIDATE && state.winner == side && p.side == side {
        for &(stone_id, label) in &SEAL_STONES {
            body.push_str(&link(
                &format!("convert {stone_id}"),
                &format!("Exchange {label} for Ancient Adena"),
            ));
        }
        if i64::from(p.credit).saturating_add(i64::from(p.bonus)) > 0 {
            body.push_str(&link("claim", "Claim Ancient Adena reward"));
        }
        body.push_str(&link("travel", "Teleport to hunting grounds (Ancient Adena)"));
    }
    if matches!(state.period, SSQ_RESULTS | SSQ_VALIDATE) {
        body.push_str(&link("cash", "Exchange Ancient Adena for Adena (1:1)"));
    }
    body.push_str(&link(
        "record",
        &format!("Record of Seven Signs ({RECORD_OF_SEVEN_SIGNS_PRICE} Adena)"),
    ));
    body.push_str(&link("home", "Refresh"));
    format!(
        "<html><body><font color=\"LEVEL\">{}</font><br>{}</body></html>",
        escape_html(npc_name),
        body
    )
}

fn ssq_item_spec(world_data: &LoadedWorldData, self_id: u32, amount: i64) -> AddItemSpec {
    if let Some(w) = world_data.item_wire.get(&self_id) {
        return AddItemSpec {
            self_id,
            name: w.name.clone(),
            amount,
            enchant: 0,
            slot: 0,
            stackable: w.stackable,
        };
    }
    let (name, stackable) = match self_id {
        ssq_core::ADENA => ("Adena", true),
        ssq_core::ANCIENT_ADENA => ("Ancient Adena", true),
        ssq_core::DAWN_CERTIFICATE => ("Certificate of Dawn", true),
        ssq_core::RECORD_OF_SEVEN_SIGNS => ("Record of the Seven Signs", false),
        BLOOD_OFFERING => ("Blood Offering", true),
        ssq_core::SEAL_STONE_BLUE => ("Blue Seal Stone", true),
        ssq_core::SEAL_STONE_GREEN => ("Green Seal Stone", true),
        ssq_core::SEAL_STONE_RED => ("Red Seal Stone", true),
        _ => ("", false),
    };
    AddItemSpec {
        self_id,
        name: name.to_string(),
        amount,
        enchant: 0,
        slot: 0,
        stackable,
    }
}

pub(super) fn held_unequipped_amount(items: &[ItemRecord], self_id: u32) -> i64 {
    items
        .iter()
        .filter(|it| it.self_id == self_id && !it.equipped && it.amount > 0)
        .map(|it| it.amount)
        .fold(0i64, i64::saturating_add)
}

/// Outcome of [`register_actor_cabal`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CabalJoinOutcome {
    pub side: u8,
    pub seal: u8,
    pub take: Vec<(u32, i64)>,
}

/// Outcome of [`contribute_seal_stones`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ContributeOutcome {
    pub stone_id: u32,
    pub count: i64,
    pub points_added: i64,
    pub contribution_after: i64,
}

/// Error returned by [`contribute_seal_stones`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ContributeError {
    StoreUnavailable,
    InsufficientStones,
    Rule(&'static str),
    CommitFailed,
}

/// Maps a C4 class id to the transfer rank expected by `ssq_core::check_faction_join`
/// (`1` = base/1st transfer, `2` = 2nd transfer, `3` = 3rd transfer).
#[cfg_attr(not(feature = "bots"), allow(dead_code))]
pub(super) fn ssq_class_rank(class_id: u32) -> i32 {
    match crate::data_loader::class_lineage(class_id).len() {
        0..=2 => 1,
        3 => 2,
        _ => 3,
    }
}

/// Session-free Seven Signs cabal registration reusing `ssq_core::check_faction_join`.
///
/// Validates period, mid-cycle switch prevention, castle-owner Dawn-only rules,
/// and Dawn certificate/fee requirements before mutating `seven_signs.players`.
/// Callers with non-empty `outcome.take` must atomically debit those items via
/// `WorldStore::exchange_items` (and roll back `seven_signs.players` on failure),
/// then persist the registration via `seven_signs.persist_player` (or
/// `persist_state_and_player`).
#[allow(clippy::too_many_arguments)]
pub(super) fn register_actor_cabal(
    seven_signs: &mut SevenSignsState,
    cfg: &SevenSignsConfig,
    actor_id: i64,
    side: u8,
    seal: u8,
    rank: i32,
    is_castle_owner: bool,
    has_dawn_cert: bool,
    has_fee_adena: bool,
    dawn_fee: i64,
) -> Result<CabalJoinOutcome, &'static str> {
    let period = seven_signs.period;
    let existing_side = seven_signs.players.get(&actor_id).map_or(0, |p| p.side);
    let out = ssq_core::check_faction_join(
        period,
        side,
        seal,
        rank,
        is_castle_owner,
        has_dawn_cert,
        cfg.castle_rules,
        dawn_fee,
        existing_side,
    )?;
    let needs_adena_fee = out
        .take
        .iter()
        .any(|&(item_id, amount)| item_id == ssq_core::ADENA && amount > 0);
    if needs_adena_fee && !has_fee_adena {
        return Err("insufficient_adena");
    }
    let entry = seven_signs.players.entry(actor_id).or_default();
    entry.side = out.side;
    entry.seal = out.seal;
    Ok(CabalJoinOutcome {
        side: out.side,
        seal: out.seal,
        take: out.take,
    })
}

/// Session-free seal stone contribution reusing `ssq_core::seal_stone_value`,
/// `ssq_core::evaluate_stone_exchange`, and atomic `WorldStore::exchange_items`.
#[allow(clippy::too_many_arguments)]
pub(super) fn contribute_seal_stones(
    _world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    seven_signs: &mut SevenSignsState,
    cfg: &SevenSignsConfig,
    actor_id: i64,
    side: u8,
    stone_id: u32,
    requested_count: Option<i64>,
) -> Result<ContributeOutcome, ContributeError> {
    let period = seven_signs.period;
    let winner = seven_signs.winner;
    let cycle = seven_signs.cycle;
    let p = seven_signs.players.get(&actor_id).cloned().unwrap_or_default();

    let Ok(mut st) = store.lock() else {
        return Err(ContributeError::StoreUnavailable);
    };
    let Some(ch) = st.character_by_id(actor_id) else {
        return Err(ContributeError::StoreUnavailable);
    };
    let held = held_unequipped_amount(&ch.items, stone_id);
    let count = match requested_count {
        Some(c) => c,
        None => {
            if let Some(val) = ssq_core::seal_stone_value(stone_id) {
                let budget = cfg.max_contribution.saturating_sub(p.contribution).max(0) / val;
                if held <= 0 {
                    0
                } else if budget <= 0 {
                    1
                } else {
                    held.min(budget)
                }
            } else {
                held.max(1)
            }
        }
    };

    if held < count || (requested_count.is_none() && held <= 0) {
        return Err(ContributeError::InsufficientStones);
    }

    let outcome = ssq_core::evaluate_stone_exchange(
        period,
        winner,
        side,
        p.side,
        p.seal,
        i64::from(p.count),
        "contribute",
        stone_id,
        count,
        p.contribution,
        i64::from(p.credit),
        i64::from(p.bonus),
        cfg.max_contribution,
    )
    .map_err(ContributeError::Rule)?;

    let updated_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0);
    let next_player = SevenSignsPlayerRow {
        cycle,
        character_id: actor_id,
        side: outcome.player.side,
        seal: outcome.player.seal,
        contribution: outcome.player.contribution,
        count: outcome.player.count.clamp(0, i64::from(i32::MAX)) as i32,
        credit: outcome.player.credit.clamp(0, i64::from(i32::MAX)) as i32,
        bonus: outcome.player.bonus.clamp(0, i64::from(i32::MAX)) as i32,
        updated_at,
    };
    if st
        .exchange_items_and_upsert_seven_signs_player(actor_id, &outcome.take, &[], &next_player)
        .is_err()
    {
        return Err(ContributeError::CommitFailed);
    }
    drop(st);

    let entry = seven_signs.players.entry(actor_id).or_default();
    entry.side = next_player.side;
    entry.seal = next_player.seal;
    entry.contribution = next_player.contribution;
    entry.credit = next_player.credit;
    entry.bonus = next_player.bonus;
    entry.count = next_player.count;
    let points_added = entry.contribution.saturating_sub(p.contribution);
    Ok(ContributeOutcome {
        stone_id,
        count,
        points_added,
        contribution_after: entry.contribution,
    })
}

fn can_receive_item(
    world_data: &LoadedWorldData,
    items: &[ItemRecord],
    race: i32,
    expand_inv_level: i32,
    self_id: u32,
    amount: i64,
) -> (bool, bool) {
    let spec = ssq_item_spec(world_data, self_id, amount);
    let slot_limit = inventory_limit(race, expand_inv_level).max(0) as usize;
    let slot_rows: Vec<l2_items_core::shop_rules::InventorySlotItem> = items
        .iter()
        .filter(|it| it.amount > 0)
        .map(|it| {
            let stackable = world_data
                .item_wire
                .get(&it.self_id)
                .is_some_and(|w| w.stackable);
            l2_items_core::shop_rules::InventorySlotItem {
                self_id: it.self_id,
                stackable,
                amount: it.amount,
                equipped: it.equipped,
            }
        })
        .collect();
    let summary = l2_items_core::shop_rules::account_inventory_slots(&slot_rows);
    let used_slots = summary
        .stack_kinds
        .saturating_add(summary.non_stack_slots);
    let existing_stack = if spec.stackable {
        items
            .iter()
            .find(|it| it.self_id == self_id && it.enchant == 0 && it.amount > 0)
            .map(|it| it.amount)
    } else {
        None
    };
    let stack_ok = match existing_stack {
        Some(cur) => cur
            .checked_add(amount)
            .is_some_and(|total| total <= i64::from(i32::MAX)),
        None => amount > 0 && amount <= i64::from(i32::MAX),
    };
    let needed_slots = if spec.stackable {
        usize::from(existing_stack.is_none())
    } else {
        usize::try_from(amount.max(0)).unwrap_or(usize::MAX)
    };
    let free_slot = used_slots.saturating_add(needed_slots) <= slot_limit;
    (free_slot, stack_ok)
}

fn inventory_load(world_data: &LoadedWorldData, items: &[ItemRecord]) -> f64 {
    items
        .iter()
        .filter(|it| it.amount > 0)
        .map(|it| {
            world_data
                .item_wire
                .get(&it.self_id)
                .map_or(0.0, |w| w.mass.max(0.0))
                * (it.amount as f64)
        })
        .sum()
}

fn ssq_error_text(err: &str) -> &'static str {
    match err {
        "not_registered_side" => "You are not registered with this Priest's cabal.",
        "wrong_period" => "Seal stone contributions are only accepted during the Competition period.",
        "not_winner" => "Only the winning cabal may perform this action during Seal Validation.",
        "contribution_limit" => "That contribution would exceed the cycle contribution limit.",
        "unknown_stone" => "Unknown seal stone.",
        "invalid_amount" => "Invalid item quantity.",
        "credit_overflow" => "Amount exceeds the maximum stack limit.",
        "invalid_award" => "You have no pending Ancient Adena reward to claim.",
        "castle_must_join_dawn" => {
            "Members of a castle-owning clan or alliance must join the Lords of Dawn."
        }
        "rank_too_low" => "Your class transfer rank is too low to join Seven Signs.",
        "insufficient_adena" => "You do not have enough Adena to join the Lords of Dawn.",
        _ => "That request cannot be completed right now.",
    }
}

fn now_ms(state: &WorldState) -> i64 {
    state.epoch_now_ms()
}

fn festival_bracket_label(bracket: u8) -> &'static str {
    match bracket {
        0 => "Under 32",
        1 => "Under 43",
        2 => "Under 54",
        3 => "Under 65",
        _ => "No Limit",
    }
}

fn festival_key(side: u8, bracket: u8) -> String {
    format!("{side}-{bracket}")
}

fn festival_dialog_html(
    state: &SevenSignsState,
    cfg: &SevenSignsConfig,
    npc_name: &str,
    side: u8,
    bracket: u8,
    now_ms: i64,
    notice: &str,
) -> String {
    let win = ssq_core::festival_window(
        now_ms,
        cfg.phase_minutes,
        state.period,
        state.start_ms,
        state.next_ms,
    );
    let stone_counts = ssq_core::festival_stone_counts(usize::from(bracket)).unwrap_or((0, 0, 0));
    let fee = FESTIVAL_FEES.get(usize::from(bracket)).copied().unwrap_or(0);
    let pot = state.festival_pots.get(&bracket).copied().unwrap_or(0);
    let high = state
        .festival_scores
        .get(&(bracket, side))
        .map_or(0, |e| e.score);
    let key = festival_key(side, bracket);
    let active_text = if let Some(round) = state.festival_rounds.get(&key) {
        format!(
            "Active round score: {} (ends {})<br>",
            round.score,
            timefmt::format_local_datetime(round.end_ms)
        )
    } else {
        "No active round.<br>".to_string()
    };
    let mut body = String::new();
    if !notice.is_empty() {
        body.push_str(&format!("{}<br><br>", escape_html(notice)));
    }
    body.push_str(&format!(
        "Festival of Darkness - {} ({})<br>Level cap: {} / Min party: {}<br>",
        SIDE_NAMES[usize::from(side.min(2))],
        festival_bracket_label(bracket),
        FESTIVAL_LEVELS.get(usize::from(bracket)).copied().unwrap_or(99),
        cfg.festival_min_players
    ));
    body.push_str(&format!(
        "Window eligible: {}<br>Bracket high score: {} / Pot: {}<br>{}",
        if win.eligible { "Yes" } else { "No" },
        high,
        pot,
        active_text
    ));
    body.push_str(&format!(
        "Entry fee ({fee}): {} Blue / {} Green / {} Red<br>",
        stone_counts.0, stone_counts.1, stone_counts.2
    ));
    body.push_str(&link("festival status", "Refresh festival status"));
    body.push_str(&link("festival register 6360", "Register with Blue Seal Stones"));
    body.push_str(&link("festival register 6361", "Register with Green Seal Stones"));
    body.push_str(&link("festival register 6362", "Register with Red Seal Stones"));
    body.push_str(&link("festival submit-score", "Submit Blood Offerings"));
    body.push_str(&link("festival claim-prize", "Claim Festival prize"));
    body.push_str(&link("festival leave", "Leave Festival"));
    let html = format!(
        "<html><body><font color=\"LEVEL\">{}</font><br>{}</body></html>",
        escape_html(npc_name),
        body
    );
    let npc_self_id = match side {
        SIDE_DAWN if bracket < 5 => Some(8127 + u32::from(bracket)),
        SIDE_DUSK if bracket < 5 => Some(8137 + u32::from(bracket)),
        _ => None,
    };
    if let Some(id) = npc_self_id {
        super::npc_dialog::with_quest_link(&html, id)
    } else {
        html
    }
}

fn chamberlain_cert_html(
    npc_name: &str,
    castle_id: u32,
    issued: i64,
    notice: &str,
) -> String {
    let mut body = String::new();
    if !notice.is_empty() {
        body.push_str(&format!("{}<br><br>", escape_html(notice)));
    }
    body.push_str(&format!(
        "Castle #{castle_id} - Lords of Dawn Certificates<br>Issued this cycle: {issued} / {}<br>Batch: {} certificates for {} Adena.<br>",
        ssq_core::SSQ_CERTIFICATE_CAP,
        ssq_core::SSQ_CERTIFICATE_BATCH,
        ssq_core::SSQ_CERTIFICATE_BATCH * ssq_core::SSQ_CERTIFICATE_UNIT_COST
    ));
    body.push_str(&link("certificate", "Issue 10 Certificates of Dawn (10000 Adena)"));
    format!(
        "<html><body><font color=\"LEVEL\">{}</font><br>{}</body></html>",
        escape_html(npc_name),
        body
    )
}

const MAMMON_OFFERS_PER_PAGE: usize = 12;

fn mammon_dialog_html(
    world_data: &LoadedWorldData,
    state: &SevenSignsState,
    npc_self_id: u32,
    npc_name: &str,
    actor_side: u8,
    notice: &str,
    page: usize,
    items: &[ItemRecord],
) -> String {
    let usable = ssq_core::mammon_npc_usable(
        i64::from(npc_self_id),
        i64::from(state.winner),
        i64::from(actor_side),
        controls_seal(state, ssq_core::SEAL_AVARICE),
        controls_seal(state, ssq_core::SEAL_GNOSIS),
    )
    .unwrap_or(false)
        && (matches!(npc_self_id, MAMMON_NPC_BLACK_MARKETEER | MAMMON_NPC_CATA_GK)
            || state.period == SSQ_VALIDATE);
    let mut body = String::new();
    if !notice.is_empty() {
        body.push_str(&format!("{}<br><br>", escape_html(notice)));
    }
    if !usable {
        body.push_str("You are not authorized to use this Mammon service under the current Seal Validation results.<br>");
    } else if npc_self_id == MAMMON_NPC_MERCHANT {
        let offers = &world_data.seven_signs_catalog.merchant_offers;
        let total_pages = (offers.len() + MAMMON_OFFERS_PER_PAGE - 1) / MAMMON_OFFERS_PER_PAGE;
        let cur_page = if total_pages == 0 {
            0
        } else {
            page.min(total_pages - 1)
        };
        let start = cur_page * MAMMON_OFFERS_PER_PAGE;
        let end = (start + MAMMON_OFFERS_PER_PAGE).min(offers.len());
        body.push_str(&format!(
            "Merchant of Mammon - Page {} / {}<br>",
            cur_page + 1,
            total_pages.max(1)
        ));
        for (idx, offer) in offers[start..end].iter().enumerate() {
            let abs_idx = start + idx;
            let name = world_data
                .item_wire
                .get(&offer.item_id)
                .map(|w| w.name.as_str())
                .unwrap_or("Item");
            let costs = offer
                .costs
                .iter()
                .map(|(cid, camt)| format!("{camt}x#{cid}"))
                .collect::<Vec<_>>()
                .join(" + ");
            body.push_str(&link(
                &format!("mammon-buy {abs_idx} 1"),
                &format!("{name} ({costs})"),
            ));
        }
        if cur_page > 0 {
            body.push_str(&link(&format!("mammon-page {}", cur_page - 1), "Prev page"));
        }
        if cur_page + 1 < total_pages {
            body.push_str(&link(&format!("mammon-page {}", cur_page + 1), "Next page"));
        }
    } else if npc_self_id == MAMMON_NPC_BLACKSMITH {
        body.push_str("Blacksmith of Mammon - Unseal &amp; Weapon Exchange<br>");
        let mut shown = 0usize;
        for it in items.iter().filter(|it| !it.equipped && it.amount > 0) {
            if let Some((ridx, rec)) = world_data
                .seven_signs_catalog
                .unseal_recipes
                .iter()
                .enumerate()
                .find(|(_, r)| r.from_id == it.self_id)
            {
                body.push_str(&link(
                    &format!("mammon-forge unseal {ridx} {}", it.id),
                    &format!("Unseal #{} (+{}) -> #{}", rec.from_id, it.enchant, rec.to_id),
                ));
                shown += 1;
            }
            if it.enchant == 0 {
                if let Some((ridx, rec)) = world_data
                    .seven_signs_catalog
                    .upgrade_recipes
                    .iter()
                    .enumerate()
                    .find(|(_, r)| r.from_id == it.self_id)
                {
                    body.push_str(&link(
                        &format!("mammon-forge upgrade {ridx} {}", it.id),
                        &format!("Exchange/Upgrade #{} -> #{}", rec.from_id, rec.to_id),
                    ));
                    shown += 1;
                }
            }
            if shown >= 20 {
                break;
            }
        }
        if shown == 0 {
            body.push_str("No eligible unequipped items found in your inventory.<br>");
        }
    } else {
        body.push_str("Mammon service ready.<br>");
    }
    format!(
        "<html><body><font color=\"LEVEL\">{}</font><br>{}</body></html>",
        escape_html(npc_name),
        body
    )
}

fn spawn_festival_wave(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    round_key: &str,
    start_ms: i64,
    points: &[FestivalSpawnPoint],
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> Vec<u32> {
    let mut spawned = Vec::with_capacity(points.len());
    let now_u64 = state.wall_clock.now_ms();
    for pt in points {
        let Some(tmpl) = world_data.npc_templates.get(&pt.npc_id).cloned() else {
            continue;
        };
        let npc_id = state.npc_world.allocate_id();
        let max_hp = tmpl.effective_max_hp() as f32;
        let explicit_aggro = world_data.npc_aggro_ranges.get(&pt.npc_id).copied();
        let is_passive = explicit_aggro == Some(0.0);
        let (flags, aggro_radius) = if is_passive {
            (FLAG_ALIVE | FLAG_NPC | FLAG_HOSTILE | FLAG_FESTIVAL_MOB, 0.0)
        } else {
            (
                FLAG_ALIVE | FLAG_NPC | FLAG_HOSTILE | FLAG_FESTIVAL_MOB | FLAG_FESTIVAL_SWARM,
                l2_hot_world_core::FESTIVAL_SWARM_AGGRO_RANGE as f32,
            )
        };
        let blueprint = world_data.npc_clans.get(&pt.npc_id).map(|clan| {
            Arc::new(super::npc_world::SpawnBlueprint {
                template: Arc::clone(&tmpl),
                fixed_coord: Some(crate::data_loader::NpcSpawnCoord {
                    loc_x: pt.loc_x,
                    loc_y: pt.loc_y,
                    loc_z: pt.loc_z,
                    head: pt.head,
                }),
                bounds: Arc::from([]),
                respawn_sec: 0,
                bias_sec: 0,
                period: crate::data_loader::SpawnPeriod::Always,
                aggro_radius,
                clan_name: Arc::from(clan.clan_name.as_str()),
                help_radius: clan.help_radius,
                has_spoils: false,
            })
        });
        let spec = EntitySpec {
            entity_id: npc_id,
            flags,
            hp: max_hp,
            max_hp,
            mp: tmpl.max_mp as f32,
            max_mp: tmpl.max_mp as f32,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: (tmpl.rev_hp / 3.0) as f32,
            mp_regen: (tmpl.rev_mp / 3.0) as f32,
            cp_regen: 0.0,
            x: pt.loc_x as f32,
            y: pt.loc_y as f32,
            z: pt.loc_z as f32,
            move_speed: tmpl.run_spd as f32,
            aggro_radius,
            aggro_eligible_at_ms: now_u64,
            lod_tier: 0,
        };
        if state.hot_world.upsert_entity(spec).is_err() {
            continue;
        }
        state
            .aoi_grid
            .upsert(npc_id, f64::from(pt.loc_x), f64::from(pt.loc_y));
        state.npc_world.npcs.insert(
            npc_id,
            NpcInstance {
                id: npc_id,
                template: tmpl,
                blueprint,
                head: pt.head,
                dead: false,
                state_run: false,
                show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: pt.loc_x,
                home_y: pt.loc_y,
                home_z: pt.loc_z,
            },
        );
        state.sim.seven_signs.festival_mob_tags.insert(
            npc_id,
            ssq_core::FestivalTag {
                key: round_key.to_string(),
                start: start_ms,
                delay: FESTIVAL_MOB_RESPAWN_DELAY_MS,
                offerings: FESTIVAL_OFFERING_PER_MOB,
                counted: false,
                respawn: None,
            },
        );
        super::aoi::notify_npc_spawned_to_nearby(
            state,
            npc_id,
            f64::from(pt.loc_x),
            f64::from(pt.loc_y),
            aoi_radius,
            show_monster_level,
            outbound,
        );
        spawned.push(npc_id);
    }
    spawned
}

fn despawn_festival_npcs(
    state: &mut WorldState,
    npc_ids: &[u32],
    outbound: &mut Vec<OutboundCmd>,
) {
    for &npc_id in npc_ids {
        state.sim.seven_signs.festival_mob_tags.remove(&npc_id);
        state.npc_world.remove_npc_runtime_state(npc_id);
        state.hot_world.remove_entity(npc_id);
        state.aoi_grid.remove(npc_id);
        let del_pkt = l2_c4_protocol::game_responses::encode_delete_ob(npc_id as i32);
        let npc_i32 = npc_id as i32;
        for (&cid, session) in state.sessions.iter_mut() {
            if session.target_id == Some(npc_i32) {
                session.target_id = None;
            }
            if session.known_npcs.remove(&npc_id) {
                if let Some(framed) = session.frame_outbound(&del_pkt) {
                    outbound.push(OutboundCmd::Send(cid, framed));
                }
            }
        }
    }
}

fn set_festival_member_flag(state: &mut WorldState, char_id: i64, active: bool) {
    let entity_id = char_id as u32;
    if let Some(snap) = state.hot_world.get_entity(entity_id) {
        let next = if active {
            snap.flags | FLAG_FESTIVAL_MEMBER
        } else {
            snap.flags & !FLAG_FESTIVAL_MEMBER
        };
        if next != snap.flags {
            let _ = state.hot_world.set_flags(entity_id, next);
        }
    }
}

/// Removes `char_id` from any active festival round and clears `FLAG_FESTIVAL_MEMBER`.
/// Despawns the round's festival mobs if no members remain.
pub(super) fn on_festival_member_exit(
    state: &mut WorldState,
    char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    set_festival_member_flag(state, char_id, false);
    let mut empty_keys = Vec::new();
    for (key, round) in state.sim.seven_signs.festival_rounds.iter_mut() {
        round.members.retain(|&m| m != char_id);
        if round.members.is_empty() {
            empty_keys.push(key.clone());
        }
    }
    for key in empty_keys {
        if let Some(round) = state.sim.seven_signs.festival_rounds.remove(&key) {
            despawn_festival_npcs(state, &round.spawned_npcs, outbound);
        }
    }
}

/// Drains pending NPC despawns and `FLAG_FESTIVAL_MEMBER` clears queued by cycle transitions.
pub(super) fn drain_pending_festival_cleanup(
    state: &mut WorldState,
    outbound: &mut Vec<OutboundCmd>,
) {
    let members = std::mem::take(&mut state.sim.seven_signs.pending_cleanup_members);
    for char_id in members {
        set_festival_member_flag(state, char_id, false);
    }
    let npcs = std::mem::take(&mut state.sim.seven_signs.pending_cleanup_npcs);
    if !npcs.is_empty() {
        despawn_festival_npcs(state, &npcs, outbound);
    }
}

fn mammon_spawn_coords(world_data: &LoadedWorldData, self_id: u32) -> Option<(i32, i32, i32, i32)> {
    for area in &world_data.seven_signs_npcs {
        for def in &area.spawns {
            if def.self_id == self_id {
                if let Some(pt) = def.coords.first() {
                    return Some((pt.loc_x, pt.loc_y, pt.loc_z, pt.head));
                }
            }
        }
    }
    match self_id {
        MAMMON_NPC_MERCHANT => Some((-52_172, 78_884, -4_741, 0)),
        MAMMON_NPC_BLACKSMITH => Some((-19_360, 13_278, -4_901, 0)),
        _ => None,
    }
}

fn gnosis_spawn_coords(world_data: &LoadedWorldData, self_id: u32) -> Vec<(i32, i32, i32, i32)> {
    let mut coords = Vec::new();
    for area in &world_data.seven_signs_npcs {
        for def in &area.spawns {
            if def.self_id == self_id {
                for pt in &def.coords {
                    coords.push((pt.loc_x, pt.loc_y, pt.loc_z, pt.head));
                }
            }
        }
    }
    coords
}

#[allow(clippy::too_many_arguments)]
fn spawn_dynamic_ssq_npc(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    self_id: u32,
    fallback_name: &str,
    x: i32,
    y: i32,
    z: i32,
    head: i32,
    now_u64: u64,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<u32> {
    let tmpl = world_data
        .npc_templates
        .get(&self_id)
        .cloned()
        .unwrap_or_else(|| {
            std::sync::Arc::new(super::rift::synthetic_npc_template(
                self_id,
                fallback_name,
                "",
                "Npc",
            ))
        });
    let npc_id = state.npc_world.allocate_id();
    let max_hp = tmpl.effective_max_hp() as f32;
    let spec = EntitySpec {
        entity_id: npc_id,
        flags: FLAG_ALIVE | FLAG_NPC,
        hp: max_hp,
        max_hp,
        mp: tmpl.max_mp as f32,
        max_mp: tmpl.max_mp as f32,
        cp: 0.0,
        max_cp: 0.0,
        hp_regen: 0.0,
        mp_regen: 0.0,
        cp_regen: 0.0,
        x: x as f32,
        y: y as f32,
        z: z as f32,
        move_speed: tmpl.walk_spd as f32,
        aggro_radius: 0.0,
        aggro_eligible_at_ms: now_u64,
        lod_tier: 0,
    };
    if state.hot_world.upsert_entity(spec).is_err() {
        return None;
    }
    state.aoi_grid.upsert(npc_id, f64::from(x), f64::from(y));
    state.npc_world.npcs.insert(
        npc_id,
        NpcInstance {
            id: npc_id,
            template: tmpl,
            blueprint: None,
            head,
            dead: false,
            state_run: false,
            show_summon_animation: false,
            state_attack: false,
            combat: None,
            spoil: None,
            sown: None,
            home_x: x,
            home_y: y,
            home_z: z,
        },
    );
    super::aoi::notify_npc_spawned_to_nearby(
        state,
        npc_id,
        f64::from(x),
        f64::from(y),
        aoi_radius,
        show_monster_level,
        outbound,
    );
    Some(npc_id)
}

/// Spawns Merchant of Mammon (`8113`, Seal of Avarice), Blacksmith of Mammon
/// (`8126`, Seal of Gnosis), Preacher of Doom (`8093`, Seal of Gnosis), and
/// Orator of Revelations (`8094`, Seal of Gnosis) dynamically during Seal
/// Validation (`SSQ_VALIDATE`), and despawns them once Seal Validation ends or
/// seal control is lost.
fn sync_mammon_npcs(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let validating = state.sim.seven_signs.period == SSQ_VALIDATE && state.sim.seven_signs.winner != 0;
    let want_merchant = validating && controls_seal(&state.sim.seven_signs, ssq_core::SEAL_AVARICE);
    let want_gnosis = validating && controls_seal(&state.sim.seven_signs, ssq_core::SEAL_GNOSIS);
    let winner = state.sim.seven_signs.winner;
    let gnosis_winner_changed = state.sim.seven_signs.mammon_gnosis_winner != winner;

    let mut keep = Vec::new();
    let mut despawn = Vec::new();
    for (obj_id, self_id) in std::mem::take(&mut state.sim.seven_signs.mammon_npcs) {
        let still_wanted = (self_id == MAMMON_NPC_MERCHANT && want_merchant)
            || (self_id == MAMMON_NPC_BLACKSMITH && want_gnosis)
            || (is_gnosis_priest_npc(self_id) && want_gnosis && !gnosis_winner_changed);
        if still_wanted {
            keep.push((obj_id, self_id));
        } else {
            despawn.push(obj_id);
        }
    }
    if !despawn.is_empty() {
        despawn_festival_npcs(state, &despawn, outbound);
    }
    state.sim.seven_signs.mammon_gnosis_winner = if want_gnosis { winner } else { 0 };

    let now_u64 = state.wall_clock.now_ms();
    for (wanted, self_id, fallback_name) in [
        (want_merchant, MAMMON_NPC_MERCHANT, "Merchant of Mammon"),
        (want_gnosis, MAMMON_NPC_BLACKSMITH, "Blacksmith of Mammon"),
    ] {
        if !wanted || keep.iter().any(|&(_, sid)| sid == self_id) {
            continue;
        }
        let Some((x, y, z, head)) = mammon_spawn_coords(world_data, self_id) else {
            continue;
        };
        if let Some(npc_id) = spawn_dynamic_ssq_npc(
            world_data,
            state,
            self_id,
            fallback_name,
            x,
            y,
            z,
            head,
            now_u64,
            aoi_radius,
            show_monster_level,
            outbound,
        ) {
            keep.push((npc_id, self_id));
        }
    }
    if want_gnosis {
        for (self_id, fallback_name) in [
            (GNOSIS_NPC_PREACHER, "Preacher of Doom"),
            (GNOSIS_NPC_ORATOR, "Orator of Revelations"),
        ] {
            if keep.iter().any(|&(_, sid)| sid == self_id) {
                continue;
            }
            for (x, y, z, head) in gnosis_spawn_coords(world_data, self_id) {
                if let Some(npc_id) = spawn_dynamic_ssq_npc(
                    world_data,
                    state,
                    self_id,
                    fallback_name,
                    x,
                    y,
                    z,
                    head,
                    now_u64,
                    aoi_radius,
                    show_monster_level,
                    outbound,
                ) {
                    keep.push((npc_id, self_id));
                }
            }
        }
        // Spawn winning-cabal Preachers/Orators (2..40 / 2..32) from event-scoped catalog.
        let event_prefix = if winner == SIDE_DAWN {
            "ssq:ssq_seal2_dawn:"
        } else if winner == SIDE_DUSK {
            "ssq:ssq_seal2_twilight:"
        } else {
            ""
        };
        if !event_prefix.is_empty() {
            for area in &world_data.ssq_dynamic_spawns {
                if !area.self_id.starts_with(event_prefix) {
                    continue;
                }
                for def in &area.spawns {
                    if matches!(def.self_id, GNOSIS_NPC_PREACHER | GNOSIS_NPC_ORATOR)
                        || !is_gnosis_priest_npc(def.self_id)
                        || keep.iter().any(|&(_, sid)| sid == def.self_id)
                    {
                        continue;
                    }
                    let Some(pt) = def.coords.first() else {
                        continue;
                    };
                    let fallback = if is_orator_npc(def.self_id) {
                        "Orator of Revelations"
                    } else {
                        "Preacher of Doom"
                    };
                    if let Some(npc_id) = spawn_dynamic_ssq_npc(
                        world_data,
                        state,
                        def.self_id,
                        fallback,
                        pt.loc_x,
                        pt.loc_y,
                        pt.loc_z,
                        pt.head,
                        now_u64,
                        aoi_radius,
                        show_monster_level,
                        outbound,
                    ) {
                        keep.push((npc_id, def.self_id));
                    }
                }
            }
        }
    }
    state.sim.seven_signs.mammon_npcs = keep;
}

fn priest_blessing_spec(
    effect_id: i32,
) -> Option<(&'static str, EffectKind, &'static str, Vec<(String, f64)>)> {
    let spec = ssq_core::ssq_priest_blessing_spec(effect_id)?;
    let kind = if spec.is_debuff {
        EffectKind::Debuff
    } else {
        EffectKind::Buff
    };
    let stats = spec
        .stats
        .iter()
        .map(|&(k, v)| (k.to_string(), v))
        .collect();
    Some((spec.name, kind, spec.category, stats))
}

/// Applies Seven Signs Orator (`8094`, winner buff) / Preacher (`8093`, loser curse)
/// proximity effects (`seven_signs.priest_blessing`, skills `4361`/`4362`/`4364`/`4365`)
/// to in-world registered players during Seal Validation when the winner holds Gnosis.
fn tick_priest_blessings(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    outbound: &mut Vec<OutboundCmd>,
) {
    let period = state.sim.seven_signs.period;
    let winner = state.sim.seven_signs.winner;
    let controls_gnosis =
        period == SSQ_VALIDATE && controls_seal(&state.sim.seven_signs, ssq_core::SEAL_GNOSIS);
    if !controls_gnosis {
        return;
    }
    let mut preacher_pts: Vec<(i32, i32, i32)> = Vec::new();
    let mut orator_pts: Vec<(i32, i32, i32)> = Vec::new();
    for &(obj_id, self_id) in &state.sim.seven_signs.mammon_npcs {
        if !is_gnosis_priest_npc(self_id) {
            continue;
        }
        let Some(npc) = state.npc_world.npcs.get(&obj_id) else {
            continue;
        };
        if npc.dead {
            continue;
        }
        let pt = (npc.home_x, npc.home_y, npc.home_z);
        if is_preacher_npc(self_id) {
            preacher_pts.push(pt);
        } else {
            orator_pts.push(pt);
        }
    }
    if preacher_pts.is_empty() && orator_pts.is_empty() {
        return;
    }
    let now_u64 = state.wall_clock.now_ms();
    let conn_ids: Vec<u64> = state
        .sessions
        .iter()
        .filter(|(_, s)| s.phase == ConnPhase::InWorld && s.actor.is_some())
        .map(|(&cid, _)| cid)
        .collect();
    for conn_id in conn_ids {
        let Some((char_id, class_id, already_has)) = state.sessions.get(&conn_id).and_then(|s| {
            let a = s.actor.as_ref()?;
            let has = s.effects.iter().any(|e| {
                is_effect_active(e.expires_at_ms, now_u64)
                    && (e.key == SSQ_BLESSING_EFFECT_KEY
                        || matches!(
                            e.id as i32,
                            ssq_core::SSQ_BLESSING_LOSER_FIGHTER
                                | ssq_core::SSQ_BLESSING_LOSER_MAGE
                                | ssq_core::SSQ_BLESSING_WINNER_FIGHTER
                                | ssq_core::SSQ_BLESSING_WINNER_MAGE
                        ))
            });
            Some((a.char_id, a.class_id, has))
        }) else {
            continue;
        };
        let player_side = state
            .sim
            .seven_signs
            .players
            .get(&char_id)
            .map_or(0, |p| p.side);
        if !matches!(player_side, SIDE_DUSK | SIDE_DAWN) {
            continue;
        }
        let Some(snap) = state.hot_world.get_entity(char_id as u32) else {
            continue;
        };
        if (snap.flags & FLAG_ALIVE) == 0 || super::olympiad::is_olympiad_locked(state, char_id) {
            continue;
        }
        let target_pts = if player_side == winner {
            &orator_pts
        } else {
            &preacher_pts
        };
        let min_dist = target_pts
            .iter()
            .map(|&(nx, ny, nz)| {
                let dx = f64::from(snap.x) - f64::from(nx);
                let dy = f64::from(snap.y) - f64::from(ny);
                let dz = f64::from(snap.z) - f64::from(nz);
                (dx * dx + dy * dy + dz * dz).sqrt()
            })
            .fold(f64::INFINITY, f64::min);
        let mage = u32::try_from(class_id).ok().is_some_and(|cid| {
            matches!(crate::data_loader::class_lineage(cid).first(), Some(10 | 25 | 38 | 49))
        });
        let (applies, effect_id, duration_ms) = ssq_core::evaluate_ssq_priest_blessing(
            i64::from(period),
            controls_gnosis,
            i64::from(player_side),
            i64::from(winner),
            min_dist,
            already_has,
            mage,
        );
        if !applies {
            continue;
        }
        let Some(eff_id) = effect_id else {
            continue;
        };
        let Some((name, kind, category, stats)) = priest_blessing_spec(eff_id) else {
            continue;
        };
        let incoming = super::effects::ActiveEffect {
            key: SSQ_BLESSING_EFFECT_KEY.to_string(),
            id: eff_id as u32,
            level: SSQ_BLESSING_EFFECT_LEVEL,
            name: name.to_string(),
            kind,
            category: category.to_string(),
            stack_family: Some(SSQ_BLESSING_EFFECT_KEY.to_string()),
            stack_order: f64::from(SSQ_BLESSING_EFFECT_LEVEL),
            dispellable: false,
            toggle: false,
            stats,
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: 0,
            source_playable: false,
            expires_at_ms: Some(now_u64.saturating_add(duration_ms.max(0) as u64)),
            sequence: 0,
        };
        let mut next_seq = state.npc_world.next_effect_seq;
        let applied_json = state.sessions.get_mut(&conn_id).and_then(|s| {
            let removed = super::effects::apply_to_store(
                &mut s.effects,
                &mut next_seq,
                incoming,
                now_u64,
            )?;
            let _ = removed;
            s.next_effect_expiry_ms = super::effects::next_expiry_ms(&s.effects);
            Some(super::effects::serialize_effects_json(&s.effects, now_u64))
        });
        state.npc_world.next_effect_seq = next_seq;
        let Some(effects_json) = applied_json else {
            continue;
        };
        if let Ok(mut st) = store.lock() {
            let _ = st.save_character_effects(char_id, &effects_json);
        }
        super::effects::refresh_player_after_effect_change(
            world_data,
            store,
            state,
            conn_id,
            now_u64,
            true,
            outbound,
        );
    }
}

/// Handles a lethal hit on a festival mob via `ssq_core::evaluate_festival_kill`.
/// Awards Blood Offerings (`5901`) and increments `round.offerings_earned` without
/// double-counting `round.score` (score is credited strictly on `festival submit-score`).
/// Returns `true` when the mob was handled as a festival mob (suppressing normal drops).
#[allow(clippy::too_many_arguments)]
pub(super) fn handle_festival_mob_kill(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    killer_char_id: i64,
    npc_id: u32,
    npc_x: i32,
    npc_y: i32,
    npc_z: i32,
    killer_alive: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(tag_snapshot) = state.sim.seven_signs.festival_mob_tags.get(&npc_id).cloned() else {
        return false;
    };
    let now = now_ms(state);
    let (has_run, core_round, score_before) = match state
        .sim
        .seven_signs
        .festival_rounds
        .get(&tag_snapshot.key)
    {
        Some(r) => (
            true,
            Some(ssq_core::FestivalRound {
                admitted: r.admitted,
                start: r.start_ms,
                end: r.end_ms,
                members: r.members.clone(),
                score: r.score,
            }),
            Some(r.score),
        ),
        None => (false, None, None),
    };
    let distance = state
        .hot_world
        .get_entity(killer_char_id as u32)
        .map_or(f64::INFINITY, |snap| {
            let dx = f64::from(snap.x) - f64::from(npc_x);
            let dy = f64::from(snap.y) - f64::from(npc_y);
            let dz = f64::from(snap.z) - f64::from(npc_z);
            (dx * dx + dy * dy + dz * dz).sqrt()
        });
    let outcome = ssq_core::evaluate_festival_kill(
        Some(&tag_snapshot),
        has_run,
        core_round.as_ref(),
        killer_char_id,
        killer_alive,
        now,
        distance,
        score_before,
    );

    // Always schedule festival mob respawn during an active run, even if killer is dead.
    let respawn_at_ms = outcome
        .respawn_ms
        .or_else(|| (has_run && !tag_snapshot.counted).then(|| now.saturating_add(tag_snapshot.delay)));

    if outcome.offerings_added > 0 {
        let expand_inv_level = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref())
            .map_or(0, |a| a.expand_inventory_level);
        let max_load = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref())
            .map_or(f64::INFINITY, |a| a.max_load);
        let (race, items) = match store.lock().ok().and_then(|st| st.character_by_id(killer_char_id)) {
            Some(ch) => (ch.race, ch.items),
            None => {
                eprintln!(
                    "[seven-signs] festival kill could not load killer={killer_char_id} for offerings"
                );
                return outcome.handled_by_festival && !outcome.normal_rewards;
            }
        };
        let (free_slot, stack_ok) = can_receive_item(
            world_data,
            &items,
            race,
            expand_inv_level,
            BLOOD_OFFERING,
            outcome.offerings_added,
        );
        let cur_load = inventory_load(world_data, &items);
        let offering_mass = world_data
            .item_wire
            .get(&BLOOD_OFFERING)
            .map_or(0.0, |w| w.mass.max(0.0))
            * (outcome.offerings_added as f64);
        if !free_slot || !stack_ok || cur_load + offering_mass > max_load {
            // Do not mark tag counted when inventory cannot accept the Blood Offerings.
            let msg = l2_c4_protocol::game_responses::encode_speak(
                0,
                0,
                "Seven Signs",
                "Your inventory cannot hold more Blood Offerings.",
            );
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
            return outcome.handled_by_festival && !outcome.normal_rewards;
        }
        let offering_spec = ssq_item_spec(world_data, BLOOD_OFFERING, outcome.offerings_added);
        let commit_res = store
            .lock()
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::Other, "store lock poisoned"))
            .and_then(|mut st| st.exchange_items(killer_char_id, &[], &[offering_spec]));
        if let Err(err) = commit_res {
            eprintln!(
                "[seven-signs] failed to grant {} Blood Offerings to char={killer_char_id}: {err}",
                outcome.offerings_added
            );
            return outcome.handled_by_festival && !outcome.normal_rewards;
        }
        refresh_actor_equipment_and_stats(
            world_data,
            store,
            state,
            conn_id,
            false,
            false,
            true,
            outbound,
        );
    }

    if let Some(tag) = state.sim.seven_signs.festival_mob_tags.get_mut(&npc_id) {
        tag.counted = outcome.counted;
        tag.respawn = respawn_at_ms;
    }
    if let Some(round) = state
        .sim
        .seven_signs
        .festival_rounds
        .get_mut(&tag_snapshot.key)
    {
        if outcome.offerings_added > 0 {
            round.offerings_earned = round
                .offerings_earned
                .saturating_add(outcome.offerings_added);
        }
        if !tag_snapshot.counted {
            if let Some(at_ms) = respawn_at_ms {
                if let Some(npc) = state.npc_world.npcs.get(&npc_id) {
                    round.respawn_queue.push(FestivalRespawnEntry {
                        respawn_at_ms: at_ms,
                        npc_template_id: npc.template.self_id,
                        x: npc.home_x,
                        y: npc.home_y,
                        z: npc.home_z,
                        head: npc.head,
                    });
                }
            }
        }
    }
    outcome.handled_by_festival && !outcome.normal_rewards
}

/// Throttled 1 Hz festival round scheduler (secondary wave, chests, respawns, round end).
pub(super) fn tick_festival_rounds(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let cfg = state.sim.config.seven_signs.clone();
    if !cfg.enabled {
        return;
    }
    let now = now_ms(state);
    if state.sim.seven_signs.last_festival_tick_ms != 0
        && now.saturating_sub(state.sim.seven_signs.last_festival_tick_ms) < 1_000
    {
        return;
    }
    state.sim.seven_signs.last_festival_tick_ms = now;
    state.sim.seven_signs.hydrate_from_store(store);
    state.sim.seven_signs.initialize_and_persist(&cfg, now, store);
    state.sim.seven_signs.flush_pending_prizes(store);
    drain_pending_festival_cleanup(state, outbound);
    sync_mammon_npcs(world_data, state, aoi_radius, show_monster_level, outbound);
    tick_priest_blessings(world_data, store, state, outbound);

    let keys: Vec<String> = state
        .sim
        .seven_signs
        .festival_rounds
        .keys()
        .cloned()
        .collect();
    let mut expired_keys = Vec::new();
    for key in keys {
        let (bracket, side, start_ms, end_ms, spawn_sec, spawn_chests, due_respawns) = {
            let Some(round) = state.sim.seven_signs.festival_rounds.get_mut(&key) else {
                continue;
            };
            if now >= round.end_ms || state.sim.seven_signs.period != SSQ_COMPETE {
                expired_keys.push(key.clone());
                continue;
            }
            let duration = (round.end_ms - round.start_ms).max(1);
            let elapsed = (now - round.start_ms).max(0);
            let spawn_sec = !round.secondary_spawned && elapsed * 3 >= duration;
            if spawn_sec {
                round.secondary_spawned = true;
            }
            let spawn_chests = !round.chests_spawned && elapsed * 3 >= duration * 2;
            if spawn_chests {
                round.chests_spawned = true;
            }
            let mut due = Vec::new();
            let mut pending = Vec::new();
            for entry in round.respawn_queue.drain(..) {
                if now >= entry.respawn_at_ms {
                    due.push(entry);
                } else {
                    pending.push(entry);
                }
            }
            round.respawn_queue = pending;
            (
                round.bracket,
                round.side,
                round.start_ms,
                round.end_ms,
                spawn_sec,
                spawn_chests,
                due,
            )
        };
        let _ = end_ms;
        if spawn_sec {
            let pts = if side == SIDE_DAWN {
                world_data
                    .seven_signs_catalog
                    .dawn_secondary
                    .get(usize::from(bracket))
            } else {
                world_data
                    .seven_signs_catalog
                    .dusk_secondary
                    .get(usize::from(bracket))
            };
            if let Some(pts) = pts {
                let ids = spawn_festival_wave(
                    world_data,
                    state,
                    &key,
                    start_ms,
                    pts,
                    aoi_radius,
                    show_monster_level,
                    outbound,
                );
                if let Some(r) = state.sim.seven_signs.festival_rounds.get_mut(&key) {
                    r.spawned_npcs.extend(ids);
                }
            }
        }
        if spawn_chests {
            let pts = if side == SIDE_DAWN {
                world_data
                    .seven_signs_catalog
                    .dawn_chests
                    .get(usize::from(bracket))
            } else {
                world_data
                    .seven_signs_catalog
                    .dusk_chests
                    .get(usize::from(bracket))
            };
            if let Some(pts) = pts {
                let ids = spawn_festival_wave(
                    world_data,
                    state,
                    &key,
                    start_ms,
                    pts,
                    aoi_radius,
                    show_monster_level,
                    outbound,
                );
                if let Some(r) = state.sim.seven_signs.festival_rounds.get_mut(&key) {
                    r.spawned_npcs.extend(ids);
                }
            }
        }
        if !due_respawns.is_empty() {
            let pts: Vec<FestivalSpawnPoint> = due_respawns
                .iter()
                .map(|e| FestivalSpawnPoint {
                    loc_x: e.x,
                    loc_y: e.y,
                    loc_z: e.z,
                    head: e.head,
                    npc_id: e.npc_template_id,
                })
                .collect();
            let ids = spawn_festival_wave(
                world_data,
                state,
                &key,
                start_ms,
                &pts,
                aoi_radius,
                show_monster_level,
                outbound,
            );
            if let Some(r) = state.sim.seven_signs.festival_rounds.get_mut(&key) {
                r.spawned_npcs.extend(ids);
            }
        }
    }

    for key in expired_keys {
        if let Some(round) = state.sim.seven_signs.festival_rounds.remove(&key) {
            for &member_id in &round.members {
                set_festival_member_flag(state, member_id, false);
            }
            despawn_festival_npcs(state, &round.spawned_npcs, outbound);
            if round.score > 0 {
                let cycle = state.sim.seven_signs.cycle;
                let updated = store
                    .lock()
                    .ok()
                    .and_then(|mut st| {
                        st.record_festival_score(
                            cycle,
                            round.bracket,
                            round.side,
                            round.score,
                            &round.members,
                            now,
                        )
                        .ok()
                    })
                    .unwrap_or(false);
                if updated {
                    state.sim.seven_signs.festival_scores.insert(
                        (round.bracket, round.side),
                        FestivalScoreEntry {
                            score: round.score,
                            members: round.members,
                        },
                    );
                }
            }
        }
    }
}

pub(super) fn submit_festival_offerings_from_quest(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    actor_id: i64,
    npc_obj: u32,
    npc_self_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let cfg = state.sim.config.seven_signs.clone();
    if !cfg.enabled {
        return false;
    }
    let Some((fest_side, bracket)) = festival_guide_side_bracket(npc_self_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return false;
    };
    let now = now_ms(state);
    state.sim.seven_signs.hydrate_from_store(&runtime.store);
    state
        .sim
        .seven_signs
        .initialize_and_persist(&cfg, now, &runtime.store);
    state.sim.seven_signs.flush_pending_prizes(&runtime.store);
    drain_pending_festival_cleanup(state, outbound);
    let Some((busy, npc_name)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        let talk = s.active_npc_talk.as_ref()?;
        let busy = actor.private_store_type != 0
            || s.active_trade.is_some()
            || s.active_merchant_trade.is_some()
            || s.active_enchant_item.is_some();
        Some((busy, talk.name.clone()))
    }) else {
        return false;
    };
    let is_alive = state
        .hot_world
        .get_entity(actor_id as u32)
        .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
    if !is_alive || busy || super::teleport::has_nearby_talk_npc(state, conn_id).is_none() {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return false;
    }
    submit_festival_offerings_inner(
        runtime,
        state,
        conn_id,
        actor_id,
        npc_obj,
        fest_side,
        bracket,
        &npc_name,
        &cfg,
        now,
        outbound,
    )
}

#[allow(clippy::too_many_arguments)]
fn submit_festival_offerings_inner(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    actor_id: i64,
    npc_obj: u32,
    fest_side: u8,
    bracket: u8,
    npc_name: &str,
    cfg: &SevenSignsConfig,
    now: i64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let key = festival_key(fest_side, bracket);
    let offered = runtime
        .store
        .lock()
        .ok()
        .and_then(|st| st.character_by_id(actor_id))
        .map_or(0, |ch| held_unequipped_amount(&ch.items, BLOOD_OFFERING));
    let guide_pos = state
        .hot_world
        .get_entity(npc_obj)
        .map(|s| (f64::from(s.x), f64::from(s.y), f64::from(s.z)));
    let player_pos = state
        .hot_world
        .get_entity(actor_id as u32)
        .map(|s| (f64::from(s.x), f64::from(s.y), f64::from(s.z)));
    let within_1300 = match (guide_pos, player_pos) {
        (Some((gx, gy, gz)), Some((px, py, pz))) => {
            let dx = px - gx;
            let dy = py - gy;
            let dz = pz - gz;
            (dx * dx + dy * dy + dz * dz).sqrt() <= FESTIVAL_SCORE_RANGE
        }
        _ => false,
    };
    let (
        admitted,
        same_start,
        before_end,
        member_in_roster,
        round_members,
        next_score_base,
        remaining_earned,
    ) = match state.sim.seven_signs.festival_rounds.get(&key) {
        Some(r) => (
            r.admitted,
            true,
            now < r.end_ms,
            r.members.contains(&actor_id),
            r.members.clone(),
            r.score,
            r.offerings_earned.saturating_sub(r.score).max(0),
        ),
        None => (false, false, false, false, Vec::new(), 0, 0),
    };
    let accepted_offering = offered.min(remaining_earned);
    let (counted, delta) = ssq_core::check_festival_score(
        admitted,
        same_start,
        before_end,
        member_in_roster,
        within_1300,
        accepted_offering,
        false,
    );
    if !counted || delta <= 0 {
        let html = festival_dialog_html(
            &state.sim.seven_signs,
            cfg,
            npc_name,
            fest_side,
            bracket,
            now,
            "No valid Blood Offerings could be submitted for an active Festival round.",
        );
        send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
        return false;
    }
    let total_score = next_score_base.saturating_add(delta);
    let cycle = state.sim.seven_signs.cycle;
    let submit_res = runtime.store.lock().ok().and_then(|mut st| {
        st.submit_festival_offerings(
            actor_id,
            cycle,
            bracket,
            fest_side,
            BLOOD_OFFERING,
            delta,
            total_score,
            &round_members,
            now,
        )
        .ok()
    });
    let Some(high_updated) = submit_res else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return false;
    };
    if let Some(r) = state.sim.seven_signs.festival_rounds.get_mut(&key) {
        r.score = total_score;
    }
    if high_updated {
        state.sim.seven_signs.festival_scores.insert(
            (bracket, fest_side),
            FestivalScoreEntry {
                score: total_score,
                members: round_members,
            },
        );
    }
    refresh_actor_equipment_and_stats(
        &runtime.world_data,
        &runtime.store,
        state,
        conn_id,
        false,
        false,
        true,
        outbound,
    );
    let html = festival_dialog_html(
        &state.sim.seven_signs,
        cfg,
        npc_name,
        fest_side,
        bracket,
        now,
        &format!("Submitted {delta} Blood Offerings. Round score: {total_score}."),
    );
    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
    true
}

pub(super) fn seven_signs_npc_talk(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    npc_object_id: u32,
    npc_self_id: u32,
    npc_name: &str,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let cfg = state.sim.config.seven_signs.clone();
    if !cfg.enabled {
        return false;
    }
    let now = now_ms(state);
    state.sim.seven_signs.hydrate_from_store(store);
    state.sim.seven_signs.initialize_and_persist(&cfg, now, store);
    let actor_id = match state.sessions.get(&conn_id).and_then(|s| s.actor.as_ref()) {
        Some(a) => a.char_id,
        None => return false,
    };
    if let Some(side) = priest_side(npc_self_id) {
        let html = dialog_html(&state.sim.seven_signs, &cfg, npc_name, side, actor_id);
        send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
        return true;
    }
    if let Some((side, bracket)) = festival_guide_side_bracket(npc_self_id) {
        let html = festival_dialog_html(
            &state.sim.seven_signs,
            &cfg,
            npc_name,
            side,
            bracket,
            now,
            "",
        );
        send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
        return true;
    }
    if is_gnosis_priest_npc(npc_self_id) {
        let html = gnosis_priest_html(&state.sim.seven_signs, npc_self_id, npc_name);
        send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
        return true;
    }
    if is_mammon_npc(npc_self_id) {
        let actor_side = state
            .sim
            .seven_signs
            .players
            .get(&actor_id)
            .map_or(0, |p| p.side);
        let items = store
            .lock()
            .ok()
            .and_then(|st| st.character_by_id(actor_id))
            .map(|ch| ch.items)
            .unwrap_or_default();
        let html = mammon_dialog_html(
            world_data,
            &state.sim.seven_signs,
            npc_self_id,
            npc_name,
            actor_side,
            "",
            0,
            &items,
        );
        send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
        return true;
    }
    false
}

pub(super) fn seven_signs_bypass(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let cfg = state.sim.config.seven_signs.clone();
    if !cfg.enabled {
        return;
    }
    let Some(cmd) = parts.get(1).copied() else {
        return;
    };
    let now = now_ms(state);
    state.sim.seven_signs.hydrate_from_store(&runtime.store);
    state
        .sim
        .seven_signs
        .initialize_and_persist(&cfg, now, &runtime.store);
    state.sim.seven_signs.flush_pending_prizes(&runtime.store);
    drain_pending_festival_cleanup(state, outbound);
    let Some((actor_id, expand_inv_level, busy, npc_obj, npc_self, npc_name)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = s.actor.as_ref()?;
            let talk = s.active_npc_talk.as_ref()?;
            let busy = actor.private_store_type != 0
                || s.active_trade.is_some()
                || s.active_merchant_trade.is_some()
                || s.active_enchant_item.is_some();
            Some((
                actor.char_id,
                actor.expand_inventory_level,
                busy,
                talk.object_id,
                talk.self_id,
                talk.name.clone(),
            ))
        })
    else {
        return;
    };
    let is_alive = state
        .hot_world
        .get_entity(actor_id as u32)
        .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
    if !is_alive || super::teleport::has_nearby_talk_npc(state, conn_id).is_none() {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    if busy && !matches!(cmd, "home" | "page") {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let side = priest_side(npc_self);
    match cmd {
        "home" | "page" => {
            if let Some(side) = side {
                let html = dialog_html(&state.sim.seven_signs, &cfg, &npc_name, side, actor_id);
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
            } else if is_gnosis_priest_npc(npc_self) {
                let html = gnosis_priest_html(&state.sim.seven_signs, npc_self, &npc_name);
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
            }
        }
        "certificate_menu" => {
            let Some(castle_id) = chamberlain_castle_id(npc_self) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let issued = runtime
                .store
                .lock()
                .ok()
                .and_then(|st| st.ssq_certificates_issued(castle_id, state.sim.seven_signs.cycle).ok())
                .unwrap_or(0);
            let html = chamberlain_cert_html(&npc_name, castle_id, issued, "");
            send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
        }
        "certificate" => {
            let Some(castle_id) = chamberlain_castle_id(npc_self) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let actor_clan_id = state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.actor.as_ref())
                .map_or(0, |a| a.clan_id);
            let castle_opt = state
                .sim
                .sieges
                .iter()
                .find(|c| c.id == castle_id)
                .map(|c| (c.owner_clan_id.unwrap_or(0), c.active));
            let Some((owner_clan_id, siege_active)) = castle_opt else {
                let html = chamberlain_cert_html(
                    &npc_name,
                    castle_id,
                    0,
                    "Castle state is unavailable.",
                );
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                return;
            };
            let cycle = state.sim.seven_signs.cycle;
            let period = i64::from(state.sim.seven_signs.period);
            let (issued, adena_held, race, items) = {
                let Ok(st) = runtime.store.lock() else {
                    return;
                };
                let Some(ch) = st.character_by_id(actor_id) else {
                    return;
                };
                let issued = st.ssq_certificates_issued(castle_id, cycle).unwrap_or(0);
                (
                    issued,
                    held_unequipped_amount(&ch.items, ssq_core::ADENA),
                    ch.race,
                    ch.items,
                )
            };
            if owner_clan_id == 0 || actor_clan_id != owner_clan_id {
                let html = chamberlain_cert_html(
                    &npc_name,
                    castle_id,
                    issued,
                    "Only the castle-owning clan may issue Dawn certificates.",
                );
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                return;
            }
            let eval = ssq_core::evaluate_ssq_certificates(
                period,
                cfg.castle_rules,
                siege_active,
                issued,
                adena_held,
            );
            if !eval.allowed {
                let notice = if period != i64::from(SSQ_COMPETE) {
                    "Certificates may only be issued during the Competition period."
                } else if !cfg.castle_rules {
                    "Castle certificate rules are currently disabled."
                } else if siege_active {
                    "Certificates cannot be issued during an active siege."
                } else if issued.saturating_add(ssq_core::SSQ_CERTIFICATE_BATCH)
                    > ssq_core::SSQ_CERTIFICATE_CAP
                {
                    "The certificate issuance cap for this cycle has been reached."
                } else {
                    "You do not have enough Adena."
                };
                let html = chamberlain_cert_html(&npc_name, castle_id, issued, notice);
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                return;
            }
            let (free_slot, stack_ok) = can_receive_item(
                &runtime.world_data,
                &items,
                race,
                expand_inv_level,
                ssq_core::DAWN_CERTIFICATE,
                eval.count,
            );
            if !free_slot || !stack_ok {
                let notice = if !free_slot {
                    "Your inventory is full."
                } else {
                    "Amount exceeds the maximum stack limit."
                };
                let html = chamberlain_cert_html(&npc_name, castle_id, issued, notice);
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                return;
            }
            let cert_spec = ssq_item_spec(&runtime.world_data, ssq_core::DAWN_CERTIFICATE, eval.count);
            let res = runtime.store.lock().ok().and_then(|mut st| {
                st.issue_ssq_certificates(
                    actor_id,
                    castle_id,
                    cycle,
                    eval.adena_cost,
                    cert_spec,
                    ssq_core::SSQ_CERTIFICATE_CAP,
                )
                .ok()
            });
            let Some((issued_after, _)) = res else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                false,
                false,
                true,
                outbound,
            );
            let html = chamberlain_cert_html(
                &npc_name,
                castle_id,
                issued_after,
                &format!(
                    "Issued {} Certificates of Dawn ({} / {}).",
                    eval.count, issued_after, ssq_core::SSQ_CERTIFICATE_CAP
                ),
            );
            send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
        }
        "festival" => {
            let Some((fest_side, bracket)) = festival_guide_side_bracket(npc_self) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            state.sim.seven_signs.hydrate_from_store(&runtime.store);
            state.sim.seven_signs.flush_pending_prizes(&runtime.store);
            let sub = parts.get(2).copied().unwrap_or("status");
            match sub {
                "status" => {
                    let html = festival_dialog_html(
                        &state.sim.seven_signs,
                        &cfg,
                        &npc_name,
                        fest_side,
                        bracket,
                        now,
                        "",
                    );
                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                }
                "register" => {
                    let Some(stone_id) = parts.get(3).and_then(|v| v.parse::<u32>().ok()) else {
                        let fail = encode_action_failed();
                        queue_send(&mut state.sessions, conn_id, &fail, outbound);
                        return;
                    };
                    let Some(stone_value) = ssq_core::seal_stone_value(stone_id) else {
                        let html = festival_dialog_html(
                            &state.sim.seven_signs,
                            &cfg,
                            &npc_name,
                            fest_side,
                            bracket,
                            now,
                            "Select a valid seal stone (6360, 6361, or 6362).",
                        );
                        send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                        return;
                    };
                    let win = ssq_core::festival_window(
                        now,
                        cfg.phase_minutes,
                        state.sim.seven_signs.period,
                        state.sim.seven_signs.start_ms,
                        state.sim.seven_signs.next_ms,
                    );
                    if !win.eligible {
                        let html = festival_dialog_html(
                            &state.sim.seven_signs,
                            &cfg,
                            &npc_name,
                            fest_side,
                            bracket,
                            now,
                            "The Festival registration window is currently closed.",
                        );
                        send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                        return;
                    }
                    let Some((party_id, party_members, is_leader)) = state
                        .sim
                        .parties
                        .group_for_char(actor_id)
                        .map(|(pid, g)| (pid, g.roster.members().to_vec(), g.roster.leader() == actor_id))
                    else {
                        let html = festival_dialog_html(
                            &state.sim.seven_signs,
                            &cfg,
                            &npc_name,
                            fest_side,
                            bracket,
                            now,
                            "You must be the leader of a party to register for the Festival.",
                        );
                        send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                        return;
                    };
                    let _ = party_id;
                    let level_cap = FESTIVAL_LEVELS
                        .get(usize::from(bracket))
                        .copied()
                        .unwrap_or(99);
                    let leader_pos = state
                        .hot_world
                        .get_entity(actor_id as u32)
                        .map(|s| (f64::from(s.x), f64::from(s.y), f64::from(s.z)));
                    let all_online_alive = party_members.iter().all(|&mid| {
                        state.char_to_conn.contains_key(&mid)
                            && state
                                .hot_world
                                .get_entity(mid as u32)
                                .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0)
                    });
                    let all_same_side = party_members.iter().all(|&mid| {
                        state
                            .sim
                            .seven_signs
                            .players
                            .get(&mid)
                            .is_some_and(|p| p.side == fest_side)
                    });
                    let all_within_500 = leader_pos.is_some_and(|(lx, ly, lz)| {
                        party_members.iter().all(|&mid| {
                            state.hot_world.get_entity(mid as u32).is_some_and(|s| {
                                let dx = f64::from(s.x) - lx;
                                let dy = f64::from(s.y) - ly;
                                let dz = f64::from(s.z) - lz;
                                (dx * dx + dy * dy + dz * dz).sqrt() <= FESTIVAL_REGISTER_RANGE
                            })
                        })
                    });
                    let all_level_ok = party_members.iter().all(|&mid| {
                        state
                            .char_to_conn
                            .get(&mid)
                            .and_then(|cid| state.sessions.get(cid))
                            .and_then(|s| s.actor.as_ref())
                            .is_some_and(|a| a.level <= level_cap)
                    });
                    let key = festival_key(fest_side, bracket);
                    let no_existing_run = !state.sim.seven_signs.festival_rounds.contains_key(&key);
                    let stone_counts =
                        ssq_core::festival_stone_counts(usize::from(bracket)).unwrap_or((0, 0, 0));
                    let required_count = match stone_id {
                        ssq_core::SEAL_STONE_BLUE => stone_counts.0,
                        ssq_core::SEAL_STONE_GREEN => stone_counts.1,
                        ssq_core::SEAL_STONE_RED => stone_counts.2,
                        _ => 0,
                    };
                    let fee = FESTIVAL_FEES.get(usize::from(bracket)).copied().unwrap_or(0);
                    let held = runtime
                        .store
                        .lock()
                        .ok()
                        .and_then(|st| st.character_by_id(actor_id))
                        .map_or(0, |ch| held_unequipped_amount(&ch.items, stone_id));
                    let fee_paid = required_count > 0 && held >= required_count;
                    let outcome = ssq_core::check_festival_register(
                        state.sim.seven_signs.period,
                        is_leader,
                        party_members.len() as i64,
                        i64::from(cfg.festival_min_players),
                        all_online_alive,
                        all_same_side,
                        all_within_500,
                        all_level_ok,
                        no_existing_run,
                        fee_paid,
                        fee,
                        stone_value,
                        stone_id,
                    );
                    if !outcome.ok {
                        let html = festival_dialog_html(
                            &state.sim.seven_signs,
                            &cfg,
                            &npc_name,
                            fest_side,
                            bracket,
                            now,
                            "Festival registration denied: verify leader, party size, alive, same cabal, range (500), level cap, no active run, and required Seal Stones.",
                        );
                        send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                        return;
                    }
                    let cycle = state.sim.seven_signs.cycle;
                    let pot_res = runtime.store.lock().ok().and_then(|mut st| {
                        st.register_festival_fee_and_pot(
                            actor_id,
                            cycle,
                            bracket,
                            &outcome.stones_taken,
                            outcome.pot_delta,
                        )
                        .ok()
                    });
                    let Some(next_pot) = pot_res else {
                        let fail = encode_action_failed();
                        queue_send(&mut state.sessions, conn_id, &fail, outbound);
                        return;
                    };
                    state
                        .sim
                        .seven_signs
                        .festival_pots
                        .insert(bracket, next_pot);
                    for &mid in &party_members {
                        set_festival_member_flag(state, mid, true);
                    }
                    let wave_pts = if fest_side == SIDE_DAWN {
                        runtime
                            .world_data
                            .seven_signs_catalog
                            .dawn_primary
                            .get(usize::from(bracket))
                            .cloned()
                            .unwrap_or_default()
                    } else {
                        runtime
                            .world_data
                            .seven_signs_catalog
                            .dusk_primary
                            .get(usize::from(bracket))
                            .cloned()
                            .unwrap_or_default()
                    };
                    let spawned_npcs = spawn_festival_wave(
                        &runtime.world_data,
                        state,
                        &key,
                        win.start,
                        &wave_pts,
                        runtime.opts.aoi_radius,
                        runtime.opts.show_monster_level,
                        outbound,
                    );
                    state.sim.seven_signs.festival_rounds.insert(
                        key,
                        ActiveFestivalRound {
                            bracket,
                            side: fest_side,
                            start_ms: win.start,
                            end_ms: win.end,
                            admitted: true,
                            members: party_members,
                            offerings_earned: 0,
                            score: 0,
                            spawned_npcs,
                            secondary_spawned: false,
                            chests_spawned: false,
                            respawn_queue: Vec::new(),
                        },
                    );
                    refresh_actor_equipment_and_stats(
                        &runtime.world_data,
                        &runtime.store,
                        state,
                        conn_id,
                        false,
                        false,
                        true,
                        outbound,
                    );
                    let html = festival_dialog_html(
                        &state.sim.seven_signs,
                        &cfg,
                        &npc_name,
                        fest_side,
                        bracket,
                        now,
                        "Party registered! The Festival wave has spawned.",
                    );
                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                }
                "submit-score" => {
                    let submitted = submit_festival_offerings_inner(
                        runtime,
                        state,
                        conn_id,
                        actor_id,
                        npc_obj,
                        fest_side,
                        bracket,
                        &npc_name,
                        &cfg,
                        now,
                        outbound,
                    );
                    if !submitted {
                        return;
                    }
                    super::quests::complete_q505_if_started(
                        &runtime.world_data,
                        &runtime.store,
                        state,
                        conn_id,
                        actor_id,
                        outbound,
                    );
                }
                "claim-prize" => {
                    let pending = runtime
                        .store
                        .lock()
                        .ok()
                        .and_then(|st| st.pending_festival_prize_total(actor_id).ok())
                        .unwrap_or(0);
                    if pending <= 0 {
                        let html = festival_dialog_html(
                            &state.sim.seven_signs,
                            &cfg,
                            &npc_name,
                            fest_side,
                            bracket,
                            now,
                            "You have no unclaimed Festival prize.",
                        );
                        send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                        return;
                    }
                    let (race, items) = {
                        let Ok(st) = runtime.store.lock() else {
                            return;
                        };
                        let Some(ch) = st.character_by_id(actor_id) else {
                            return;
                        };
                        (ch.race, ch.items)
                    };
                    let max_stack = i64::from(i32::MAX);
                    let probe_amt = pending.min(max_stack);
                    let (free_slot, stack_ok) = can_receive_item(
                        &runtime.world_data,
                        &items,
                        race,
                        expand_inv_level,
                        ssq_core::ANCIENT_ADENA,
                        probe_amt,
                    );
                    if !free_slot || !stack_ok {
                        let html = festival_dialog_html(
                            &state.sim.seven_signs,
                            &cfg,
                            &npc_name,
                            fest_side,
                            bracket,
                            now,
                            "Your inventory cannot hold the Ancient Adena prize.",
                        );
                        send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                        return;
                    }
                    let aa_spec = ssq_item_spec(&runtime.world_data, ssq_core::ANCIENT_ADENA, probe_amt);
                    let claimed = runtime
                        .store
                        .lock()
                        .ok()
                        .and_then(|mut st| st.claim_festival_prizes(actor_id, aa_spec).ok());
                    let Some(paid) = claimed else {
                        let fail = encode_action_failed();
                        queue_send(&mut state.sessions, conn_id, &fail, outbound);
                        return;
                    };
                    refresh_actor_equipment_and_stats(
                        &runtime.world_data,
                        &runtime.store,
                        state,
                        conn_id,
                        false,
                        false,
                        true,
                        outbound,
                    );
                    let html = festival_dialog_html(
                        &state.sim.seven_signs,
                        &cfg,
                        &npc_name,
                        fest_side,
                        bracket,
                        now,
                        &format!("Claimed {paid} Ancient Adena Festival prize."),
                    );
                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                }
                "leave" => {
                    on_festival_member_exit(state, actor_id, outbound);
                    let html = festival_dialog_html(
                        &state.sim.seven_signs,
                        &cfg,
                        &npc_name,
                        fest_side,
                        bracket,
                        now,
                        "You have left the Festival.",
                    );
                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                }
                _ => {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                }
            }
        }
        "mammon-page" => {
            if !is_mammon_npc(npc_self) {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let page = parts
                .get(2)
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0);
            let actor_side = state
                .sim
                .seven_signs
                .players
                .get(&actor_id)
                .map_or(0, |p| p.side);
            let items = runtime
                .store
                .lock()
                .ok()
                .and_then(|st| st.character_by_id(actor_id))
                .map(|ch| ch.items)
                .unwrap_or_default();
            let html = mammon_dialog_html(
                &runtime.world_data,
                &state.sim.seven_signs,
                npc_self,
                &npc_name,
                actor_side,
                "",
                page,
                &items,
            );
            send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
        }
        "mammon-buy" => {
            if npc_self != MAMMON_NPC_MERCHANT {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let actor_side = state
                .sim
                .seven_signs
                .players
                .get(&actor_id)
                .map_or(0, |p| p.side);
            let usable = state.sim.seven_signs.period == SSQ_VALIDATE
                && ssq_core::mammon_npc_usable(
                    i64::from(npc_self),
                    i64::from(state.sim.seven_signs.winner),
                    i64::from(actor_side),
                    controls_seal(&state.sim.seven_signs, ssq_core::SEAL_AVARICE),
                    controls_seal(&state.sim.seven_signs, ssq_core::SEAL_GNOSIS),
                )
                .unwrap_or(false);
            if !usable {
                let html = mammon_dialog_html(
                    &runtime.world_data,
                    &state.sim.seven_signs,
                    npc_self,
                    &npc_name,
                    actor_side,
                    "Only the winning cabal holding the Seal of Avarice may trade with the Merchant of Mammon.",
                    0,
                    &[],
                );
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                return;
            }
            let (Some(offer_idx), Some(qty)) = (
                parts.get(2).and_then(|v| v.parse::<usize>().ok()),
                parts.get(3).and_then(|v| v.parse::<i64>().ok()),
            ) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            if !(1..=ssq_core::MAMMON_MAX_PER_PURCHASE).contains(&qty) {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let Some(offer) = runtime
                .world_data
                .seven_signs_catalog
                .merchant_offers
                .get(offer_idx)
            else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let offer_page = offer_idx / MAMMON_OFFERS_PER_PAGE;
            let mut take = Vec::with_capacity(offer.costs.len());
            for &(cid, unit_amt) in &offer.costs {
                let Some(total_amt) = unit_amt.checked_mul(qty) else {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                };
                take.push((cid, total_amt));
            }
            let max_load = state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.actor.as_ref())
                .map_or(f64::INFINITY, |a| a.max_load);
            let (race, items) = {
                let Ok(st) = runtime.store.lock() else {
                    return;
                };
                let Some(ch) = st.character_by_id(actor_id) else {
                    return;
                };
                (ch.race, ch.items)
            };
            for &(cid, req_amt) in &take {
                if held_unequipped_amount(&items, cid) < req_amt {
                    let html = mammon_dialog_html(
                        &runtime.world_data,
                        &state.sim.seven_signs,
                        npc_self,
                        &npc_name,
                        actor_side,
                        "You do not have enough Ancient Adena or required materials.",
                        offer_page,
                        &items,
                    );
                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                    return;
                }
            }
            let (free_slot, stack_ok) = can_receive_item(
                &runtime.world_data,
                &items,
                race,
                expand_inv_level,
                offer.item_id,
                qty,
            );
            let cur_load = inventory_load(&runtime.world_data, &items);
            let item_mass = runtime
                .world_data
                .item_wire
                .get(&offer.item_id)
                .map_or(0.0, |w| w.mass.max(0.0))
                * (qty as f64);
            let cost_mass: f64 = take
                .iter()
                .map(|&(cid, amt)| {
                    runtime
                        .world_data
                        .item_wire
                        .get(&cid)
                        .map_or(0.0, |w| w.mass.max(0.0))
                        * (amt as f64)
                })
                .sum();
            if !free_slot || !stack_ok || cur_load + item_mass - cost_mass > max_load {
                let notice = if !free_slot || !stack_ok {
                    "Your inventory is full."
                } else {
                    "Your inventory weight limit would be exceeded."
                };
                let html = mammon_dialog_html(
                    &runtime.world_data,
                    &state.sim.seven_signs,
                    npc_self,
                    &npc_name,
                    actor_side,
                    notice,
                    offer_page,
                    &items,
                );
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                return;
            }
            let give_spec = ssq_item_spec(&runtime.world_data, offer.item_id, qty);
            let committed = runtime
                .store
                .lock()
                .ok()
                .and_then(|mut st| st.exchange_items(actor_id, &take, &[give_spec]).ok())
                .is_some();
            if !committed {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                false,
                false,
                true,
                outbound,
            );
            let html = mammon_dialog_html(
                &runtime.world_data,
                &state.sim.seven_signs,
                npc_self,
                &npc_name,
                actor_side,
                &format!("Purchased {qty}x item #{}.", offer.item_id),
                offer_page,
                &items,
            );
            send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
        }
        "mammon-forge" => {
            if npc_self != MAMMON_NPC_BLACKSMITH {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let actor_side = state
                .sim
                .seven_signs
                .players
                .get(&actor_id)
                .map_or(0, |p| p.side);
            let usable = state.sim.seven_signs.period == SSQ_VALIDATE
                && ssq_core::mammon_npc_usable(
                    i64::from(npc_self),
                    i64::from(state.sim.seven_signs.winner),
                    i64::from(actor_side),
                    controls_seal(&state.sim.seven_signs, ssq_core::SEAL_AVARICE),
                    controls_seal(&state.sim.seven_signs, ssq_core::SEAL_GNOSIS),
                )
                .unwrap_or(false);
            if !usable {
                let html = mammon_dialog_html(
                    &runtime.world_data,
                    &state.sim.seven_signs,
                    npc_self,
                    &npc_name,
                    actor_side,
                    "Only the winning cabal holding the Seal of Gnosis may use the Blacksmith of Mammon.",
                    0,
                    &[],
                );
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                return;
            }
            let (Some(action), Some(recipe_idx), Some(src_db_id)) = (
                parts.get(2).copied(),
                parts.get(3).and_then(|v| v.parse::<usize>().ok()),
                parts.get(4).and_then(|v| v.parse::<i64>().ok()),
            ) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let recipe = match action {
                "unseal" => runtime
                    .world_data
                    .seven_signs_catalog
                    .unseal_recipes
                    .get(recipe_idx),
                "upgrade" => runtime
                    .world_data
                    .seven_signs_catalog
                    .upgrade_recipes
                    .get(recipe_idx),
                _ => None,
            };
            let Some(recipe) = recipe else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let max_load = state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.actor.as_ref())
                .map_or(f64::INFINITY, |a| a.max_load);
            let (race, items) = {
                let Ok(st) = runtime.store.lock() else {
                    return;
                };
                let Some(ch) = st.character_by_id(actor_id) else {
                    return;
                };
                (ch.race, ch.items)
            };
            let Some(src_item) = items
                .iter()
                .find(|it| it.id == src_db_id && it.self_id == recipe.from_id && !it.equipped && it.amount > 0)
            else {
                let html = mammon_dialog_html(
                    &runtime.world_data,
                    &state.sim.seven_signs,
                    npc_self,
                    &npc_name,
                    actor_side,
                    "Required unequipped source item not found.",
                    0,
                    &items,
                );
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                return;
            };
            for &(cid, camt) in &recipe.costs {
                if held_unequipped_amount(&items, cid) < camt {
                    let html = mammon_dialog_html(
                        &runtime.world_data,
                        &state.sim.seven_signs,
                        npc_self,
                        &npc_name,
                        actor_side,
                        "You do not have enough Ancient Adena.",
                        0,
                        &items,
                    );
                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                    return;
                }
            }
            let current_load = inventory_load(&runtime.world_data, &items);
            let from_mass = runtime
                .world_data
                .item_wire
                .get(&recipe.from_id)
                .map_or(0.0, |w| w.mass.max(0.0));
            let to_mass = runtime
                .world_data
                .item_wire
                .get(&recipe.to_id)
                .map_or(0.0, |w| w.mass.max(0.0))
                * (recipe.to_count as f64);
            let preserve_enchant = action == "unseal";
            let target_enchant = if preserve_enchant { src_item.enchant } else { 0 };
            let Some((ok, _enchant_preserved)) = ssq_core::evaluate_mammon_forge(
                action,
                i64::from(src_item.enchant),
                i64::from(target_enchant),
                current_load,
                from_mass,
                to_mass,
                max_load,
                false,
            ) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            if !ok {
                let html = mammon_dialog_html(
                    &runtime.world_data,
                    &state.sim.seven_signs,
                    npc_self,
                    &npc_name,
                    actor_side,
                    "Forge requirements not met (check enchant level and weight limit).",
                    0,
                    &items,
                );
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                return;
            }
            let (free_slot, stack_ok) = can_receive_item(
                &runtime.world_data,
                &items,
                race,
                expand_inv_level,
                recipe.to_id,
                recipe.to_count,
            );
            if !free_slot || !stack_ok {
                let html = mammon_dialog_html(
                    &runtime.world_data,
                    &state.sim.seven_signs,
                    npc_self,
                    &npc_name,
                    actor_side,
                    "Your inventory is full.",
                    0,
                    &items,
                );
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                return;
            }
            let result_spec = ssq_item_spec(&runtime.world_data, recipe.to_id, recipe.to_count);
            let forged = runtime.store.lock().ok().and_then(|mut st| {
                st.mammon_forge_item(
                    actor_id,
                    src_db_id,
                    recipe.from_id,
                    &recipe.costs,
                    result_spec,
                    preserve_enchant,
                )
                .ok()
            });
            let Some(forged) = forged else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                false,
                false,
                true,
                outbound,
            );
            let html = mammon_dialog_html(
                &runtime.world_data,
                &state.sim.seven_signs,
                npc_self,
                &npc_name,
                actor_side,
                &format!(
                    "Forged item #{} (enchant +{}).",
                    forged.self_id, forged.enchant
                ),
                0,
                &items,
            );
            send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
        }
        "join" => {
            if let Some(side) = side {
                let seal = parts
                    .get(2)
                    .and_then(|v| v.parse::<u8>().ok())
                    .filter(|v| (1..=3).contains(v));
                if let Some(seal) = seal {
                    let prev_entry = state.sim.seven_signs.players.get(&actor_id).cloned();
                    let existing_side = prev_entry.as_ref().map_or(0, |p| p.side);
                    match register_actor_cabal(
                        &mut state.sim.seven_signs,
                        &cfg,
                        actor_id,
                        side,
                        seal,
                        1,
                        false,
                        false,
                        true,
                        0,
                    ) {
                        Ok(out) => {
                            if !state.sim.seven_signs.persist_state_and_player(
                                &runtime.store,
                                actor_id,
                                now,
                            ) {
                                match prev_entry {
                                    Some(prev) => {
                                        state.sim.seven_signs.players.insert(actor_id, prev);
                                    }
                                    None => {
                                        state.sim.seven_signs.players.remove(&actor_id);
                                    }
                                }
                                let fail = encode_action_failed();
                                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                                return;
                            }
                            let html = dialog_html_with_notice(
                                &state.sim.seven_signs,
                                &cfg,
                                &npc_name,
                                side,
                                actor_id,
                                &format!(
                                    "Registered with {} for the Seal of {}.",
                                    SIDE_NAMES.get(usize::from(out.side)).copied().unwrap_or("None"),
                                    SEAL_NAMES.get(usize::from(out.seal)).copied().unwrap_or("Closed"),
                                ),
                            );
                            send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                            return;
                        }
                        Err(err) => {
                            let notice = if err == "invalid_join" && existing_side != 0 {
                                "You cannot switch cabals during the same cycle."
                            } else {
                                ssq_error_text(err)
                            };
                            let html = dialog_html_with_notice(
                                &state.sim.seven_signs,
                                &cfg,
                                &npc_name,
                                side,
                                actor_id,
                                notice,
                            );
                            send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                            return;
                        }
                    }
                }
                let html = dialog_html(&state.sim.seven_signs, &cfg, &npc_name, side, actor_id);
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
            }
        }
        "contribute" => {
            let Some(side) = side else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let Some(item_id) = parts.get(2).and_then(|v| v.parse::<u32>().ok()) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let explicit_count = match parts.get(3) {
                Some(raw) => match raw.parse::<i64>() {
                    Ok(v) => Some(v),
                    Err(_) => {
                        let fail = encode_action_failed();
                        queue_send(&mut state.sessions, conn_id, &fail, outbound);
                        return;
                    }
                },
                None => None,
            };
            match contribute_seal_stones(
                &runtime.world_data,
                &runtime.store,
                &mut state.sim.seven_signs,
                &cfg,
                actor_id,
                side,
                item_id,
                explicit_count,
            ) {
                Ok(res) => {
                    refresh_actor_equipment_and_stats(
                        &runtime.world_data,
                        &runtime.store,
                        state,
                        conn_id,
                        false,
                        false,
                        true,
                        outbound,
                    );
                    let notice = format!(
                        "Contributed {} Seal Stones. Points: {}.",
                        res.count, res.contribution_after
                    );
                    let html = dialog_html_with_notice(
                        &state.sim.seven_signs,
                        &cfg,
                        &npc_name,
                        side,
                        actor_id,
                        &notice,
                    );
                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                }
                Err(ContributeError::StoreUnavailable) => {}
                Err(ContributeError::InsufficientStones) => {
                    let html = dialog_html_with_notice(
                        &state.sim.seven_signs,
                        &cfg,
                        &npc_name,
                        side,
                        actor_id,
                        "You do not have enough Seal Stones.",
                    );
                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                }
                Err(ContributeError::Rule(err)) => {
                    let html = dialog_html_with_notice(
                        &state.sim.seven_signs,
                        &cfg,
                        &npc_name,
                        side,
                        actor_id,
                        ssq_error_text(err),
                    );
                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                }
                Err(ContributeError::CommitFailed) => {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                }
            }
        }
        "convert" => {
            let Some(side) = side else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let Some(item_id) = parts.get(2).and_then(|v| v.parse::<u32>().ok()) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let explicit_count = match parts.get(3) {
                Some(raw) => match raw.parse::<i64>() {
                    Ok(v) => Some(v),
                    Err(_) => {
                        let fail = encode_action_failed();
                        queue_send(&mut state.sessions, conn_id, &fail, outbound);
                        return;
                    }
                },
                None => None,
            };
            let period = state.sim.seven_signs.period;
            let winner = state.sim.seven_signs.winner;
            let p = state
                .sim
                .seven_signs
                .players
                .get(&actor_id)
                .cloned()
                .unwrap_or_default();

            let (held, race, items) = {
                let Ok(st) = runtime.store.lock() else {
                    return;
                };
                let Some(ch) = st.character_by_id(actor_id) else {
                    return;
                };
                (
                    held_unequipped_amount(&ch.items, item_id),
                    ch.race,
                    ch.items,
                )
            };

            let count = match explicit_count {
                Some(c) => c,
                None => {
                    if let Some(val) = ssq_core::seal_stone_value(item_id) {
                        let max_units = (i64::from(i32::MAX) / val).max(0);
                        held.min(max_units)
                    } else {
                        held
                    }
                }
            };

            if held < count || (explicit_count.is_none() && held <= 0) {
                let notice = "You do not have enough Seal Stones.";
                let html = dialog_html_with_notice(
                    &state.sim.seven_signs,
                    &cfg,
                    &npc_name,
                    side,
                    actor_id,
                    notice,
                );
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                return;
            }

            let outcome = match ssq_core::evaluate_stone_exchange(
                period,
                winner,
                side,
                p.side,
                p.seal,
                i64::from(p.count),
                "convert",
                item_id,
                count,
                p.contribution,
                i64::from(p.credit),
                i64::from(p.bonus),
                cfg.max_contribution,
            ) {
                Ok(out) => out,
                Err(err) => {
                    let html = dialog_html_with_notice(
                        &state.sim.seven_signs,
                        &cfg,
                        &npc_name,
                        side,
                        actor_id,
                        ssq_error_text(err),
                    );
                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                    return;
                }
            };

            let mut give_specs = Vec::with_capacity(outcome.give.len());
            for &(gid, gcount) in &outcome.give {
                let (free_slot, stack_ok) = can_receive_item(
                    &runtime.world_data,
                    &items,
                    race,
                    expand_inv_level,
                    gid,
                    gcount,
                );
                if !free_slot || !stack_ok {
                    let notice = if !free_slot {
                        "Your inventory is full."
                    } else {
                        "Amount exceeds the maximum stack limit."
                    };
                    let html = dialog_html_with_notice(
                        &state.sim.seven_signs,
                        &cfg,
                        &npc_name,
                        side,
                        actor_id,
                        notice,
                    );
                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                    return;
                }
                give_specs.push(ssq_item_spec(&runtime.world_data, gid, gcount));
            }

            let next_player = SevenSignsPlayerRow {
                cycle: state.sim.seven_signs.cycle,
                character_id: actor_id,
                side: outcome.player.side,
                seal: outcome.player.seal,
                contribution: outcome.player.contribution,
                count: outcome.player.count.clamp(0, i64::from(i32::MAX)) as i32,
                credit: outcome.player.credit.clamp(0, i64::from(i32::MAX)) as i32,
                bonus: outcome.player.bonus.clamp(0, i64::from(i32::MAX)) as i32,
                updated_at: now,
            };
            let committed = runtime
                .store
                .lock()
                .ok()
                .and_then(|mut st| {
                    st.exchange_items_and_upsert_seven_signs_player(
                        actor_id,
                        &outcome.take,
                        &give_specs,
                        &next_player,
                    )
                    .ok()
                })
                .is_some();
            if !committed {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }

            {
                let entry = state
                    .sim
                    .seven_signs
                    .players
                    .entry(actor_id)
                    .or_default();
                entry.side = next_player.side;
                entry.seal = next_player.seal;
                entry.contribution = next_player.contribution;
                entry.credit = next_player.credit;
                entry.bonus = next_player.bonus;
                entry.count = next_player.count;
            }

            refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                false,
                false,
                true,
                outbound,
            );
            let aa = outcome.give.first().map_or(0, |&(_, a)| a);
            let notice = format!("Exchanged {count} Seal Stones for {aa} Ancient Adena.");
            let html = dialog_html_with_notice(
                &state.sim.seven_signs,
                &cfg,
                &npc_name,
                side,
                actor_id,
                &notice,
            );
            send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
        }
        "claim" => {
            let Some(side) = side else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let period = state.sim.seven_signs.period;
            let winner = state.sim.seven_signs.winner;
            let p = state
                .sim
                .seven_signs
                .players
                .get(&actor_id)
                .cloned()
                .unwrap_or_default();

            let outcome = match ssq_core::evaluate_stone_exchange(
                period,
                winner,
                side,
                p.side,
                p.seal,
                i64::from(p.count),
                "claim",
                0,
                0,
                p.contribution,
                i64::from(p.credit),
                i64::from(p.bonus),
                cfg.max_contribution,
            ) {
                Ok(out) => out,
                Err(err) => {
                    let html = dialog_html_with_notice(
                        &state.sim.seven_signs,
                        &cfg,
                        &npc_name,
                        side,
                        actor_id,
                        ssq_error_text(err),
                    );
                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                    return;
                }
            };

            let (race, items) = {
                let Ok(st) = runtime.store.lock() else {
                    return;
                };
                let Some(ch) = st.character_by_id(actor_id) else {
                    return;
                };
                (ch.race, ch.items)
            };

            let mut give_specs = Vec::with_capacity(outcome.give.len());
            for &(gid, gcount) in &outcome.give {
                let (free_slot, stack_ok) = can_receive_item(
                    &runtime.world_data,
                    &items,
                    race,
                    expand_inv_level,
                    gid,
                    gcount,
                );
                if !free_slot || !stack_ok {
                    let notice = if !free_slot {
                        "Your inventory is full."
                    } else {
                        "Amount exceeds the maximum stack limit."
                    };
                    let html = dialog_html_with_notice(
                        &state.sim.seven_signs,
                        &cfg,
                        &npc_name,
                        side,
                        actor_id,
                        notice,
                    );
                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                    return;
                }
                give_specs.push(ssq_item_spec(&runtime.world_data, gid, gcount));
            }

            let next_player = SevenSignsPlayerRow {
                cycle: state.sim.seven_signs.cycle,
                character_id: actor_id,
                side: p.side,
                seal: p.seal,
                contribution: p.contribution,
                count: outcome.player.count.clamp(0, i64::from(i32::MAX)) as i32,
                credit: outcome.player.credit.clamp(0, i64::from(i32::MAX)) as i32,
                bonus: outcome.player.bonus.clamp(0, i64::from(i32::MAX)) as i32,
                updated_at: now,
            };
            let committed = runtime
                .store
                .lock()
                .ok()
                .and_then(|mut st| {
                    st.exchange_items_and_upsert_seven_signs_player(
                        actor_id,
                        &outcome.take,
                        &give_specs,
                        &next_player,
                    )
                    .ok()
                })
                .is_some();
            if !committed {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }

            let entry = state
                .sim
                .seven_signs
                .players
                .entry(actor_id)
                .or_default();
            entry.credit = next_player.credit;
            entry.bonus = next_player.bonus;
            entry.count = next_player.count;

            refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                false,
                false,
                true,
                outbound,
            );
            let aa = outcome.give.first().map_or(0, |&(_, a)| a);
            let html = dialog_html_with_notice(
                &state.sim.seven_signs,
                &cfg,
                &npc_name,
                side,
                actor_id,
                &format!("Claimed {aa} Ancient Adena."),
            );
            send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
        }
        "cash" => {
            let Some(side) = side else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let explicit_count = match parts.get(2) {
                Some(raw) => match raw.parse::<i64>() {
                    Ok(v) => Some(v),
                    Err(_) => {
                        let fail = encode_action_failed();
                        queue_send(&mut state.sessions, conn_id, &fail, outbound);
                        return;
                    }
                },
                None => None,
            };
            let (held_aa, race, items) = {
                let Ok(st) = runtime.store.lock() else {
                    return;
                };
                let Some(ch) = st.character_by_id(actor_id) else {
                    return;
                };
                (
                    held_unequipped_amount(&ch.items, ssq_core::ANCIENT_ADENA),
                    ch.race,
                    ch.items,
                )
            };
            let count = explicit_count.unwrap_or(held_aa);
            let check = ssq_core::check_ancient_adena_cash(state.sim.seven_signs.period, count);
            if !check.allowed || held_aa < check.take_count {
                let notice = if !check.open {
                    "Ancient Adena exchange is only open during Results and Seal Validation."
                } else if held_aa < check.take_count || count <= 0 {
                    "You do not have enough Ancient Adena."
                } else {
                    "Invalid Ancient Adena amount."
                };
                let html = dialog_html_with_notice(
                    &state.sim.seven_signs,
                    &cfg,
                    &npc_name,
                    side,
                    actor_id,
                    notice,
                );
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                return;
            }
            let (free_slot, stack_ok) = can_receive_item(
                &runtime.world_data,
                &items,
                race,
                expand_inv_level,
                check.give_item,
                check.give_count,
            );
            if !free_slot || !stack_ok {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let give_spec = ssq_item_spec(&runtime.world_data, check.give_item, check.give_count);
            let committed = runtime
                .store
                .lock()
                .ok()
                .and_then(|mut st| {
                    st.exchange_items(
                        actor_id,
                        &[(check.take_item, check.take_count)],
                        &[give_spec],
                    )
                    .ok()
                })
                .is_some();
            if !committed {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                false,
                false,
                true,
                outbound,
            );
            let html = dialog_html_with_notice(
                &state.sim.seven_signs,
                &cfg,
                &npc_name,
                side,
                actor_id,
                &format!(
                    "Exchanged {} Ancient Adena for {} Adena ({}).",
                    check.take_count, check.give_count, check.rate
                ),
            );
            send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
        }
        "record" => {
            let Some(side) = side else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let (adena_held, race, items) = {
                let Ok(st) = runtime.store.lock() else {
                    return;
                };
                let Some(ch) = st.character_by_id(actor_id) else {
                    return;
                };
                (
                    held_unequipped_amount(&ch.items, ssq_core::ADENA),
                    ch.race,
                    ch.items,
                )
            };
            let (inv_free, stack_ok) = can_receive_item(
                &runtime.world_data,
                &items,
                race,
                expand_inv_level,
                ssq_core::RECORD_OF_SEVEN_SIGNS,
                1,
            );
            let buy = ssq_core::check_record_buy(
                adena_held,
                RECORD_OF_SEVEN_SIGNS_PRICE,
                inv_free && stack_ok,
            );
            if !buy.ok {
                let notice = match buy.error {
                    Some("insufficient_adena") => "You do not have enough Adena.",
                    Some("no_inventory_slot") => "Your inventory is full.",
                    _ => "Cannot purchase the Record of Seven Signs.",
                };
                let html = dialog_html_with_notice(
                    &state.sim.seven_signs,
                    &cfg,
                    &npc_name,
                    side,
                    actor_id,
                    notice,
                );
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                return;
            }
            let Some(record_id) = buy.item_gained else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let give_spec = ssq_item_spec(&runtime.world_data, record_id, buy.item_count_delta);
            let committed = runtime
                .store
                .lock()
                .ok()
                .and_then(|mut st| {
                    st.exchange_items(
                        actor_id,
                        &[(ssq_core::ADENA, RECORD_OF_SEVEN_SIGNS_PRICE)],
                        &[give_spec],
                    )
                    .ok()
                })
                .is_some();
            if !committed {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                false,
                false,
                true,
                outbound,
            );
            let html = dialog_html_with_notice(
                &state.sim.seven_signs,
                &cfg,
                &npc_name,
                side,
                actor_id,
                "Purchased Record of the Seven Signs.",
            );
            send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
        }
        "travel" => {
            let Some(side) = side else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let p = state.sim.seven_signs.players.get(&actor_id).cloned().unwrap_or_default();
            if state.sim.seven_signs.period != SSQ_VALIDATE
                || state.sim.seven_signs.winner != side
                || p.side != side
            {
                let html = dialog_html_with_notice(
                    &state.sim.seven_signs,
                    &cfg,
                    &npc_name,
                    side,
                    actor_id,
                    "Hunting ground teleport is only available to the winning side during Seal Validation.",
                );
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                return;
            }
            let page = parts
                .get(2)
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0);
            const PAGE_SIZE: usize = 20;
            let dests = runtime
                .world_data
                .seven_signs_catalog
                .priest_travel_for(npc_self);
            let max_page = dests.len().saturating_sub(1) / PAGE_SIZE;
            let current = page.min(max_page);
            let start = current * PAGE_SIZE;
            let end = (start + PAGE_SIZE).min(dests.len());
            let mut body = format!(
                "Teleport Destinations (Ancient Adena, page {} / {}):<br>",
                current + 1,
                max_page + 1
            );
            for (idx, d) in dests[start..end].iter().enumerate() {
                body.push_str(&link(&format!("tp {}", start + idx), &d.name));
            }
            if current > 0 {
                body.push_str(&link(&format!("travel {}", current - 1), "Prev"));
            }
            if current < max_page {
                body.push_str(&link(&format!("travel {}", current + 1), "Next"));
            }
            body.push_str(&link("home", "Back"));
            let html = format!(
                "<html><body><font color=\"LEVEL\">{}</font><br>{}</body></html>",
                escape_html(&npc_name),
                body
            );
            send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
        }
        "tp" => {
            let (Some(side), Some(idx)) = (side, parts.get(2).and_then(|s| s.parse::<usize>().ok())) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let p = state.sim.seven_signs.players.get(&actor_id).cloned().unwrap_or_default();
            if state.sim.seven_signs.period != SSQ_VALIDATE
                || state.sim.seven_signs.winner != side
                || p.side != side
            {
                let html = dialog_html_with_notice(
                    &state.sim.seven_signs,
                    &cfg,
                    &npc_name,
                    side,
                    actor_id,
                    "Hunting ground teleport is only available to the winning side during Seal Validation.",
                );
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                return;
            }
            let Some(dest) = runtime
                .world_data
                .seven_signs_catalog
                .priest_travel_for(npc_self)
                .get(idx)
                .cloned()
            else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            if dest.price > 0 {
                let debited = runtime
                    .store
                    .lock()
                    .ok()
                    .is_some_and(|mut st| st.consume_item_atomic(actor_id, ssq_core::ANCIENT_ADENA, dest.price).is_ok());
                if !debited {
                    let html = dialog_html_with_notice(
                        &state.sim.seven_signs,
                        &cfg,
                        &npc_name,
                        side,
                        actor_id,
                        "Not enough Ancient Adena.",
                    );
                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                    return;
                }
            }
            let origin_coords = state
                .hot_world
                .get_entity(actor_id as u32)
                .map(|s| (s.x as i32, s.y as i32, s.z as i32));
            if !super::teleport::teleport_to(runtime, state, conn_id, dest.x, dest.y, dest.z, 0, false, outbound) {
                if dest.price > 0 {
                    let refund = ssq_item_spec(&runtime.world_data, ssq_core::ANCIENT_ADENA, dest.price);
                    match runtime.store.lock() {
                        Ok(mut st) => {
                            if let Err(err) = st.add_items_atomic(&[(actor_id, refund)]) {
                                eprintln!(
                                    "[seven-signs] failed to refund {} AA to char {actor_id} after teleport failure: {err}",
                                    dest.price
                                );
                            }
                        }
                        Err(_) => {
                            eprintln!(
                                "[seven-signs] store lock poisoned; could not refund {} AA to char {actor_id}",
                                dest.price
                            );
                        }
                    }
                }
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            if let Some((ox, oy, oz)) = origin_coords {
                if !super::quests::has_q507_oracle_return(state, conn_id) {
                    super::quests::record_q507_oracle_return(
                        &runtime.store,
                        state,
                        conn_id,
                        actor_id,
                        ox,
                        oy,
                        oz,
                        outbound,
                    );
                }
            }
            if dest.price > 0 {
                refresh_actor_equipment_and_stats(
                    &runtime.world_data,
                    &runtime.store,
                    state,
                    conn_id,
                    false,
                    false,
                    true,
                    outbound,
                );
            }
        }
        _ => {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        }
    }
}

pub(super) fn welcome_packet(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
) -> Option<Vec<u8>> {
    let cfg = state.sim.config.seven_signs.clone();
    if !cfg.enabled {
        return None;
    }
    let now = now_ms(state);
    state.sim.seven_signs.hydrate_from_store(store);
    state
        .sim
        .seven_signs
        .initialize_and_persist(&cfg, now, store);
    let winner = if state.sim.seven_signs.period == SSQ_VALIDATE {
        i32::from(state.sim.seven_signs.winner)
    } else {
        0
    };
    Some(encode_signs_sky(winner))
}

pub(super) fn send_record_status(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(actor_id) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
    else {
        return false;
    };
    let held_item_id = store
        .lock()
        .ok()
        .and_then(|st| st.character_by_id(actor_id))
        .map(|ch| {
            if held_unequipped_amount(&ch.items, ssq_core::RECORD_OF_SEVEN_SIGNS) > 0 {
                ssq_core::RECORD_OF_SEVEN_SIGNS
            } else {
                0
            }
        })
        .unwrap_or(0);
    let check = ssq_core::check_record_use(held_item_id, 1);
    if !check.ok {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return false;
    }
    let Ok(page) = u8::try_from(check.page) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return false;
    };
    let cfg = state.sim.config.seven_signs.clone();
    let now = now_ms(state);
    state.sim.seven_signs.hydrate_from_store(store);
    state.sim.seven_signs.initialize_and_persist(&cfg, now, store);
    state.sim.seven_signs.flush_pending_prizes(store);
    let pkt = state.sim.seven_signs.status_packet(actor_id, page, now);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    true
}

impl GameRuntime {
    pub(super) fn on_request_ssq_status(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        page: u8,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let cfg = state.sim.config.seven_signs.clone();
        if !cfg.enabled {
            return;
        }
        if !(1..=4).contains(&page) {
            return;
        }
        let Some(actor_id) = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
        else {
            return;
        };
        let now = now_ms(state);
        state.sim.seven_signs.hydrate_from_store(&self.store);
        state
            .sim
            .seven_signs
            .initialize_and_persist(&cfg, now, &self.store);
        state.sim.seven_signs.flush_pending_prizes(&self.store);
        let pkt = state.sim.seven_signs.status_packet(actor_id, page, now);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use l2_c4_protocol::unframe_body;
    use l2_c4_protocol::wire::PacketReader;
    use l2_hot_world_core::{EntitySpec, DEFAULT_SPATIAL_CELL_SIZE, FLAG_ALIVE, FLAG_REAL_PLAYER};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Condvar;

    static SSQ_TEST_SEQ: AtomicU64 = AtomicU64::new(1);

    struct LocalTempDir {
        path: PathBuf,
    }

    impl LocalTempDir {
        fn new(tag: &str) -> Self {
            let seq = SSQ_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "l2_ssq_test_{tag}_{}_{}",
                std::process::id(),
                seq
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }
    }

    impl Drop for LocalTempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn setup_ssq_runtime(tag: &str, npc_self_id: u32, npc_name: &str) -> (LocalTempDir, GameRuntime, u64, i64) {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let temp = LocalTempDir::new(tag);
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "test").unwrap();
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "SsqHero".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 21,
                hp: 200.0,
                max_hp: 200.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 50.0,
                max_cp: 50.0,
                loc_x: 83400,
                loc_y: 147943,
                loc_z: -3404,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let char_id = ch.id;
        let (_, view) = build_user_info_and_view(&ch, &world_data, 0);
        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: char_id as u32,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 200.0,
                max_hp: 200.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 50.0,
                max_cp: 50.0,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: 83400.0,
                y: 147943.0,
                z: -3404.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        let mut sim = WorldSim::default();
        sim.config.seven_signs.enabled = true;
        sim.config.seven_signs.max_contribution = 50;
        sim.seven_signs = SevenSignsState {
            initialized: true,
            db_hydrated: true,
            cycle: 1,
            period: SSQ_COMPETE,
            start_ms: (start_ms as i64) - 10_000,
            next_ms: (start_ms as i64) + 3_600_000,
            winner: 0,
            owners: [0; 4],
            previous_owners: None,
            players: HashMap::new(),
            ..SevenSignsState::default()
        };
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.username = Some("headless_1".to_string());
        session.selected_char_id = Some(char_id);
        session.actor = Some(view);
        session.active_npc_talk = Some(super::npc_dialog::ActiveNpcTalk {
            self_id: npc_self_id,
            object_id: 900_001,
            name: npc_name.to_string(),
            title: String::new(),
        });
        let mut sessions = HashMap::new();
        sessions.insert(1u64, session);
        let mut char_to_conn = HashMap::new();
        char_to_conn.insert(char_id, 1u64);
        let mut npc_world = NpcWorld::new(start_ms);
        let npc_obj_id = 900_001u32;
        let tmpl = world_data
            .npc_templates
            .get(&npc_self_id)
            .cloned()
            .unwrap_or_else(|| {
                let mut t = (**world_data.npc_templates.values().next().unwrap()).clone();
                t.self_id = npc_self_id;
                t.name = npc_name.to_string();
                Arc::new(t)
            });
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: npc_obj_id,
                flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
                hp: tmpl.max_hp as f32,
                max_hp: tmpl.max_hp as f32,
                mp: tmpl.max_mp as f32,
                max_mp: tmpl.max_mp as f32,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 0.0,
                x: 83410.0,
                y: 147943.0,
                z: -3404.0,
                move_speed: tmpl.run_spd as f32,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        npc_world.npcs.insert(
            npc_obj_id,
            NpcInstance {
                id: npc_obj_id,
                template: tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );
        let initial_world = WorldState {
            sim,
            sessions,
            char_to_conn,
            hot_world,
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world,
            geodata: super::geodata::NativeGeodata::new(std::path::PathBuf::new()),
            ground_items: GroundItemWorld::new(),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let runtime = GameRuntime {
            opts: GameServerOptions::default(),
            world_data,
            store,
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(initial_world),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        (temp, runtime, 1, char_id)
    }

    fn give_item(runtime: &GameRuntime, char_id: i64, self_id: u32, amount: i64) {
        let mut st = runtime.store.lock().unwrap();
        let spec = ssq_item_spec(&runtime.world_data, self_id, amount);
        st.add_item(char_id, spec).unwrap();
    }

    fn item_count(runtime: &GameRuntime, char_id: i64, self_id: u32) -> i64 {
        let st = runtime.store.lock().unwrap();
        let ch = st.character_by_id(char_id).unwrap();
        held_unequipped_amount(&ch.items, self_id)
    }

    fn html_of(outbound: &[OutboundCmd]) -> String {
        for cmd in outbound {
            if let OutboundCmd::Send(_, frame) = cmd {
                if let Ok(body) = unframe_body(frame) {
                    if body.first() == Some(&0x0f) {
                        let mut r = PacketReader::new(body);
                        let _ = r.read_d(); // npc_obj_id
                        if let Ok(s) = r.read_s() {
                            return s;
                        }
                    }
                }
            }
        }
        String::new()
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn from_hex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect()
    }

    fn competing_state() -> SevenSignsState {
        SevenSignsState {
            initialized: true,
            db_hydrated: true,
            cycle: 1,
            period: SSQ_COMPETE,
            start_ms: 0,
            next_ms: 0,
            winner: 0,
            owners: [0; 4],
            previous_owners: None,
            players: HashMap::new(),
            ..SevenSignsState::default()
        }
    }

    #[test]
    fn ssq_status_pages_match_js_golden_bytes() {
        let state = competing_state();
        let page2 = hex(&state.status_packet(0, 2, 0));
        assert_eq!(
            page2,
            "f50201010005013c0000000000000000000000000002460000000000000000000000000003640000000000000000000000000004780000000000000000000000000005960000000000000000000000000000000000000000"
        );
        let page3 = hex(&state.status_packet(0, 3, 0));
        assert_eq!(
            page3,
            "f503010a2303010000000200000003000000000000000000"
        );
        let page4 = hex(&state.status_packet(0, 4, 0));
        assert_eq!(
            page4,
            "f50401000301000e05000002000e05000003000e050000000000000000000000"
        );

        // Page 1: the remaining-days message id (bytes 11..15) depends on the
        // current UTC day, so compare it masked exactly like the wire suite.
        let mut actual = state.status_packet(0, 1, 0);
        for b in actual.iter_mut().take(15).skip(11) {
            *b = 0xee;
        }
        let mut expected = from_hex(
            "f501010100000098040000eeeeeeee0000000000000000000000000000000000000000000000000000000000000000000000000000000000",
        );
        for b in expected.iter_mut().take(15).skip(11) {
            *b = 0xee;
        }
        assert_eq!(actual, expected);
    }

    #[test]
    fn ssq_contribution_exchange_respects_period_side_cap_and_inventory() {
        let (_tmp, rt, conn_id, char_id) = setup_ssq_runtime("contrib", 8078, "Priest of Dawn");
        give_item(&rt, char_id, ssq_core::SEAL_STONE_BLUE, 10);
        give_item(&rt, char_id, ssq_core::SEAL_STONE_RED, 5);

        let mut state = rt.state.lock().unwrap();
        let mut out = Vec::new();
        // Join Dawn / Avarice first during Competition.
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "join", "1"], &mut out);
        assert_eq!(state.sim.seven_signs.players[&char_id].side, SIDE_DAWN);

        // Positive: contribute 5 Blue Seal Stones (5 * 3 = 15 points).
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "contribute", "6360", "5"],
            &mut out,
        );
        assert!(html_of(&out).contains("Contributed 5 Seal Stones"));
        assert_eq!(item_count(&rt, char_id, ssq_core::SEAL_STONE_BLUE), 5);
        let p = &state.sim.seven_signs.players[&char_id];
        assert_eq!(p.contribution, 15);
        assert_eq!(p.count, 5);
        assert_eq!(p.credit, 15);
        let page1 = state.sim.seven_signs.status_packet(char_id, 1, state.epoch_now_ms());
        let mut r = PacketReader::new(&page1);
        let _ = r.read_c(); // page
        let _ = r.read_c(); // period
        let _ = r.read_d(); // cycle
        let _ = r.read_d(); // period message
        let _ = r.read_d(); // remaining message
        let _ = r.read_c(); // cabal
        let _ = r.read_c(); // seal
        let contrib_wire = r.read_d().unwrap();
        assert_eq!(contrib_wire, 15);

        // Negative: 4 Red Seal Stones (4 * 10 = 40) -> 15 + 40 = 55 > cap 50.
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "contribute", "6362", "4"],
            &mut out,
        );
        assert!(html_of(&out).contains("exceed the cycle contribution limit"));
        assert_eq!(item_count(&rt, char_id, ssq_core::SEAL_STONE_RED), 5);
        assert_eq!(state.sim.seven_signs.players[&char_id].contribution, 15);

        // Positive: 3 Red Seal Stones (30) -> 15 + 30 = 45 <= 50.
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "contribute", "6362", "3"],
            &mut out,
        );
        assert!(html_of(&out).contains("Contributed 3 Seal Stones"));
        assert_eq!(item_count(&rt, char_id, ssq_core::SEAL_STONE_RED), 2);
        assert_eq!(state.sim.seven_signs.players[&char_id].contribution, 45);

        // Negative: insufficient stones (request 10 Blue when only 5 held).
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "contribute", "6360", "10"],
            &mut out,
        );
        assert!(html_of(&out).contains("do not have enough Seal Stones"));
        assert_eq!(item_count(&rt, char_id, ssq_core::SEAL_STONE_BLUE), 5);

        // Negative: wrong period (Seal Validation refuses contribution).
        state.sim.seven_signs.period = SSQ_VALIDATE;
        state.sim.seven_signs.winner = SIDE_DAWN;
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "contribute", "6360", "1"],
            &mut out,
        );
        assert!(html_of(&out).contains("only accepted during the Competition period"));
        assert_eq!(item_count(&rt, char_id, ssq_core::SEAL_STONE_BLUE), 5);

        // Positive: winning side converts Seal Stones directly to Ancient Adena in Validation.
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "convert", "6362", "2"],
            &mut out,
        );
        assert!(html_of(&out).contains("Exchanged 2 Seal Stones for 20 Ancient Adena"));
        assert_eq!(item_count(&rt, char_id, ssq_core::SEAL_STONE_RED), 0);
        assert_eq!(item_count(&rt, char_id, ssq_core::ANCIENT_ADENA), 20);
    }

    #[test]
    fn ssq_claim_cash_and_record_contract() {
        let (_tmp, rt, conn_id, char_id) = setup_ssq_runtime("claim-cash", 8078, "Priest of Dawn");
        give_item(&rt, char_id, ssq_core::ADENA, 600);

        let mut state = rt.state.lock().unwrap();
        let mut out = Vec::new();
        state.sim.seven_signs.players.insert(
            char_id,
            SsqPlayer {
                side: SIDE_DAWN,
                seal: 1,
                contribution: 100,
                count: 10,
                credit: 70,
                bonus: 30,
            },
        );

        // Negative: cash refused during Competition.
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "cash", "10"], &mut out);
        assert!(html_of(&out).contains("only open during Results and Seal Validation"));

        // Positive: claim during Seal Validation as winner pays 100 AA and zeroes pending.
        state.sim.seven_signs.period = SSQ_VALIDATE;
        state.sim.seven_signs.winner = SIDE_DAWN;
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "claim"], &mut out);
        assert!(html_of(&out).contains("Claimed 100 Ancient Adena"));
        assert_eq!(item_count(&rt, char_id, ssq_core::ANCIENT_ADENA), 100);
        let p = &state.sim.seven_signs.players[&char_id];
        assert_eq!((p.credit, p.bonus, p.count), (0, 0, 0));

        // Negative: second claim with 0 pending is rejected.
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "claim"], &mut out);
        assert!(html_of(&out).contains("no pending Ancient Adena reward"));
        assert_eq!(item_count(&rt, char_id, ssq_core::ANCIENT_ADENA), 100);

        // Negative: cash more AA than held is refused.
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "cash", "150"], &mut out);
        assert!(html_of(&out).contains("do not have enough Ancient Adena"));
        assert_eq!(item_count(&rt, char_id, ssq_core::ANCIENT_ADENA), 100);

        // Positive: cash 40 AA -> +40 Adena (600 -> 640, 100 -> 60 AA).
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "cash", "40"], &mut out);
        assert!(html_of(&out).contains("Exchanged 40 Ancient Adena for 40 Adena"));
        assert_eq!(item_count(&rt, char_id, ssq_core::ANCIENT_ADENA), 60);
        assert_eq!(item_count(&rt, char_id, ssq_core::ADENA), 640);

        // Negative: using Record of Seven Signs before owning item 5707 is refused.
        out.clear();
        assert!(!send_record_status(&rt.store, &mut state, conn_id, &mut out));
        assert!(out.iter().any(|cmd| match cmd {
            OutboundCmd::Send(_, frame) => unframe_body(frame).is_ok_and(|b| b.first() == Some(&0x25)),
            _ => false,
        }));
        assert!(!out.iter().any(|cmd| match cmd {
            OutboundCmd::Send(_, frame) => unframe_body(frame).is_ok_and(|b| b.first() == Some(&0xf5)),
            _ => false,
        }));

        // Positive: buy Record of Seven Signs (500 Adena -> item 5707).
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "record"], &mut out);
        assert!(html_of(&out).contains("Purchased Record of the Seven Signs"));
        assert_eq!(item_count(&rt, char_id, ssq_core::ADENA), 140);
        assert_eq!(item_count(&rt, char_id, ssq_core::RECORD_OF_SEVEN_SIGNS), 1);

        // Positive: using Record of Seven Signs while holding item 5707 emits SsqStatus (0xf5, page 1).
        out.clear();
        assert!(send_record_status(&rt.store, &mut state, conn_id, &mut out));
        assert!(out.iter().any(|cmd| match cmd {
            OutboundCmd::Send(_, frame) => {
                unframe_body(frame).is_ok_and(|b| b.first() == Some(&0xf5) && b.get(1) == Some(&1))
            }
            _ => false,
        }));
        assert!(!out.iter().any(|cmd| match cmd {
            OutboundCmd::Send(_, frame) => unframe_body(frame).is_ok_and(|b| b.first() == Some(&0x25)),
            _ => false,
        }));

        // Negative: buying another Record with only 140 Adena is refused.
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "record"], &mut out);
        assert!(html_of(&out).contains("do not have enough Adena"));
        assert_eq!(item_count(&rt, char_id, ssq_core::ADENA), 140);
        assert_eq!(item_count(&rt, char_id, ssq_core::RECORD_OF_SEVEN_SIGNS), 1);

        // Negative: far NPC, dead player, busy player, and non-Priest `record` are all refused.
        let has_action_failed = |cmds: &[OutboundCmd]| {
            cmds.iter().any(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => {
                    unframe_body(frame).is_ok_and(|b| b.first() == Some(&0x25))
                }
                _ => false,
            })
        };
        give_item(&rt, char_id, ssq_core::ADENA, 500);
        // Far NPC
        let _ = state.hot_world.set_position(char_id as u32, 90_000.0, 147_943.0, -3_404.0);
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "record"], &mut out);
        assert!(has_action_failed(&out) && html_of(&out).is_empty());
        assert_eq!(item_count(&rt, char_id, ssq_core::RECORD_OF_SEVEN_SIGNS), 1);
        let _ = state.hot_world.set_position(char_id as u32, 83_400.0, 147_943.0, -3_404.0);
        // Dead player
        let _ = state.hot_world.set_flags(char_id as u32, FLAG_REAL_PLAYER);
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "record"], &mut out);
        assert!(has_action_failed(&out) && html_of(&out).is_empty());
        assert_eq!(item_count(&rt, char_id, ssq_core::RECORD_OF_SEVEN_SIGNS), 1);
        let _ = state.hot_world.set_flags(char_id as u32, FLAG_ALIVE | FLAG_REAL_PLAYER);
        // Busy (active private store)
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().private_store_type = 1;
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "record"], &mut out);
        assert!(has_action_failed(&out) && html_of(&out).is_empty());
        assert_eq!(item_count(&rt, char_id, ssq_core::RECORD_OF_SEVEN_SIGNS), 1);
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().private_store_type = 0;
        // Non-Priest NPC cannot sell Record of Seven Signs
        if let Some(npc) = state.npc_world.npcs.get_mut(&900_001) {
            let mut t = (*npc.template).clone();
            t.self_id = 7001;
            npc.template = Arc::new(t);
        }
        state.sessions.get_mut(&conn_id).unwrap().active_npc_talk.as_mut().unwrap().self_id = 7001;
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "record"], &mut out);
        assert!(has_action_failed(&out) && html_of(&out).is_empty());
        assert_eq!(item_count(&rt, char_id, ssq_core::RECORD_OF_SEVEN_SIGNS), 1);
    }

    fn make_castle(id: u32, name: &str, owner_clan_id: Option<i64>, active: bool) -> super::siege::CastleState {
        super::siege::CastleState {
            id,
            name: name.to_string(),
            starts_at: 0,
            ends_at: 0,
            active,
            owner_clan_id,
            attacker_clan_id: None,
            tax_percent: 10,
            treasury: 0,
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

    #[test]
    fn ssq_certificates_handler_contract() {
        let (_tmp, rt, conn_id, char_id) = setup_ssq_runtime("certs", 12252, "Sayres");
        give_item(&rt, char_id, ssq_core::ADENA, 15_000);

        let mut state = rt.state.lock().unwrap();
        let mut out = Vec::new();
        state.sim.config.seven_signs.castle_rules = true;
        state.sim.sieges.push(make_castle(1, "Gludio", Some(42), false));

        // Negative: non-owner clan refused.
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().clan_id = 99;
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "certificate"], &mut out);
        assert!(html_of(&out).contains("Only the castle-owning clan"));
        assert_eq!(item_count(&rt, char_id, ssq_core::DAWN_CERTIFICATE), 0);
        assert_eq!(item_count(&rt, char_id, ssq_core::ADENA), 15_000);

        // Set actor to castle-owning clan.
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().clan_id = 42;

        // Negative: wrong period (Seal Validation).
        state.sim.seven_signs.period = SSQ_VALIDATE;
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "certificate"], &mut out);
        assert!(html_of(&out).contains("Competition period"));
        assert_eq!(item_count(&rt, char_id, ssq_core::DAWN_CERTIFICATE), 0);

        // Negative: active siege refused.
        state.sim.seven_signs.period = SSQ_COMPETE;
        state.sim.sieges[0].active = true;
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "certificate"], &mut out);
        assert!(html_of(&out).contains("active siege"));
        assert_eq!(item_count(&rt, char_id, ssq_core::DAWN_CERTIFICATE), 0);

        // Positive: castle owner during Competition with no siege issues 10 certs for 10,000 Adena.
        state.sim.sieges[0].active = false;
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "certificate"], &mut out);
        assert!(html_of(&out).contains("Issued 10 Certificates of Dawn (10 / 300)"));
        assert_eq!(item_count(&rt, char_id, ssq_core::DAWN_CERTIFICATE), 10);
        assert_eq!(item_count(&rt, char_id, ssq_core::ADENA), 5_000);
        assert_eq!(rt.store.lock().unwrap().ssq_certificates_issued(1, 1).unwrap(), 10);

        // Negative: insufficient Adena (< 10,000). Re-apply in-memory clan_id
        // after `refresh_actor_equipment_and_stats` reloaded the clan-less test row.
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().clan_id = 42;
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "certificate"], &mut out);
        assert!(html_of(&out).contains("do not have enough Adena"));
        assert_eq!(item_count(&rt, char_id, ssq_core::DAWN_CERTIFICATE), 10);

        // Negative: cycle cap reached (300).
        give_item(&rt, char_id, ssq_core::ADENA, 20_000);
        {
            let mut st = rt.store.lock().unwrap();
            let dummy = ssq_item_spec(&rt.world_data, ssq_core::DAWN_CERTIFICATE, 290);
            st.issue_ssq_certificates(char_id, 1, 1, 0, dummy, ssq_core::SSQ_CERTIFICATE_CAP)
                .unwrap();
        }
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "certificate"], &mut out);
        assert!(html_of(&out).contains("cap for this cycle"));
        assert_eq!(rt.store.lock().unwrap().ssq_certificates_issued(1, 1).unwrap(), 300);
    }

    #[test]
    fn ssq_festival_round_handler_contract() {
        let (_tmp, rt, conn_id, char_id) = setup_ssq_runtime("festival", 8127, "Festival Guide");
        let (blue_req, _, _) = ssq_core::festival_stone_counts(0).unwrap();
        give_item(&rt, char_id, ssq_core::SEAL_STONE_BLUE, blue_req);

        let mut state = rt.state.lock().unwrap();
        let mut out = Vec::new();
        state.sim.config.seven_signs.festival_min_players = 1;
        state.sim.config.seven_signs.phase_minutes = 0;
        let now = state.epoch_now_ms();
        // Set start_ms so `now` is inside the 18-minute active window (offset 20..38 units).
        state.sim.seven_signs.start_ms = now - 25 * ssq_core::MINUTE_MS;
        state.sim.seven_signs.next_ms = now + 100 * ssq_core::MINUTE_MS;
        state.sim.seven_signs.period = SSQ_COMPETE;
        state.sim.seven_signs.players.insert(
            char_id,
            SsqPlayer {
                side: SIDE_DAWN,
                seal: 1,
                ..SsqPlayer::default()
            },
        );
        // Set up a 1-member party led by char_id.
        state.sim.parties.insert_test_party(char_id, 0, &[(char_id, "SsqHero")]);

        // Negative: outside festival window refused.
        let saved_start = state.sim.seven_signs.start_ms;
        state.sim.seven_signs.start_ms = now - 5 * ssq_core::MINUTE_MS;
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "festival", "register", "6360"],
            &mut out,
        );
        assert!(html_of(&out).contains("window is currently closed"));
        assert_eq!(item_count(&rt, char_id, ssq_core::SEAL_STONE_BLUE), blue_req);
        state.sim.seven_signs.start_ms = saved_start;

        // Negative: party smaller than min_players refused.
        state.sim.config.seven_signs.festival_min_players = 5;
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "festival", "register", "6360"],
            &mut out,
        );
        assert!(html_of(&out).contains("registration denied"));
        assert_eq!(item_count(&rt, char_id, ssq_core::SEAL_STONE_BLUE), blue_req);
        state.sim.config.seven_signs.festival_min_players = 1;

        // Positive: register consumes Blue Seal Stones, tags member, spawns festival mobs!
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "festival", "register", "6360"],
            &mut out,
        );
        assert!(html_of(&out).contains("Party registered"));
        assert_eq!(item_count(&rt, char_id, ssq_core::SEAL_STONE_BLUE), 0);
        assert_eq!(state.sim.seven_signs.festival_pots[&0], FESTIVAL_FEES[0]);
        let member_flags = state.hot_world.get_entity(char_id as u32).unwrap().flags;
        assert_ne!(member_flags & FLAG_FESTIVAL_MEMBER, 0);
        let round = state.sim.seven_signs.festival_rounds.get("2-0").expect("round created");
        assert!(!round.spawned_npcs.is_empty(), "primary wave must spawn");
        let first_mob_id = round.spawned_npcs[0];
        let mob_flags = state.hot_world.get_entity(first_mob_id).unwrap().flags;
        assert_ne!(mob_flags & FLAG_FESTIVAL_MOB, 0);
        assert_ne!(mob_flags & FLAG_FESTIVAL_SWARM, 0);

        // Positive: submit-score consumes Blood Offerings and persists real non-zero high score.
        // Verify festival pot persisted across DB reload / re-hydration.
        assert_eq!(
            rt.store.lock().unwrap().load_festival_pots(1).unwrap(),
            vec![(0, FESTIVAL_FEES[0])]
        );
        state.sim.seven_signs.festival_pots.clear();
        state.sim.seven_signs.db_hydrated = false;
        state.sim.seven_signs.hydrate_from_store(&rt.store);
        assert_eq!(state.sim.seven_signs.festival_pots[&0], FESTIVAL_FEES[0]);

        // Positive: submit-score caps at offerings earned in this round (external
        // Blood Offerings beyond earned cannot inflate score) and records 1x score.
        if let Some(r) = state.sim.seven_signs.festival_rounds.get_mut("2-0") {
            r.offerings_earned = 17;
        }
        give_item(&rt, char_id, BLOOD_OFFERING, 22);
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "festival", "submit-score"],
            &mut out,
        );
        assert!(html_of(&out).contains("Submitted 17 Blood Offerings"));
        assert_eq!(item_count(&rt, char_id, BLOOD_OFFERING), 5);
        assert_eq!(
            rt.store.lock().unwrap().load_festival_scores(1).unwrap(),
            vec![(0, SIDE_DAWN, 17, vec![char_id])]
        );
        // Verify SSQStatus page 2 no longer hardcodes 0!
        let page2 = state.sim.seven_signs.status_packet(char_id, 2, now);
        let mut r = PacketReader::new(&page2);
        let _ = r.read_c(); // page
        let _ = r.read_c(); // period
        let _ = r.read_h(); // 1
        let _ = r.read_c(); // 5 brackets
        let _ = r.read_c(); // bracket 1
        let _ = r.read_d(); // points
        let dusk_score_wire = r.read_d().unwrap();
        let _ = r.read_c(); // dusk names count
        let dawn_score_wire = r.read_d().unwrap();
        assert_eq!(dusk_score_wire, 0);
        assert_eq!(dawn_score_wire, 17);

        // Positive: advance to Results splits pot strictly into seven_signs_festival_prizes
        // (NOT SsqPlayer::bonus), so claiming at Guide and Priest cannot double-pay!
        let next_ms = state.sim.seven_signs.next_ms;
        let cfg = state.sim.config.seven_signs.clone();
        state.sim.seven_signs.advance(&cfg, next_ms);
        assert_eq!(state.sim.seven_signs.period, SSQ_RESULTS);
        assert_eq!(state.sim.seven_signs.winner, SIDE_DAWN);
        assert_eq!(
            state
                .sim
                .seven_signs
                .players
                .get(&char_id)
                .map_or(0, |p| p.bonus),
            0,
            "festival pot must not also be credited into SsqPlayer::bonus"
        );
        state.sim.seven_signs.flush_pending_prizes(&rt.store);
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "festival", "claim-prize"],
            &mut out,
        );
        assert!(html_of(&out).contains(&format!("Claimed {} Ancient Adena", FESTIVAL_FEES[0])));
        assert_eq!(item_count(&rt, char_id, ssq_core::ANCIENT_ADENA), FESTIVAL_FEES[0]);
        // Negative: second claim at Festival Guide pays nothing.
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "festival", "claim-prize"],
            &mut out,
        );
        assert!(html_of(&out).contains("no unclaimed Festival prize"));
        assert_eq!(item_count(&rt, char_id, ssq_core::ANCIENT_ADENA), FESTIVAL_FEES[0]);
        // Negative: switching to Priest of Dawn during Validation and calling `claim` pays nothing!
        state.sim.seven_signs.period = SSQ_VALIDATE;
        if let Some(npc) = state.npc_world.npcs.get_mut(&900_001) {
            let mut t = (*npc.template).clone();
            t.self_id = 8078;
            npc.template = Arc::new(t);
        }
        state
            .sessions
            .get_mut(&conn_id)
            .unwrap()
            .active_npc_talk
            .as_mut()
            .unwrap()
            .self_id = 8078;
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "claim"], &mut out);
        assert!(html_of(&out).contains("no pending Ancient Adena reward"));
        assert_eq!(item_count(&rt, char_id, ssq_core::ANCIENT_ADENA), FESTIVAL_FEES[0]);

        // Phase transition queued cleanup and tick_festival_rounds drains mobs + member flag.
        state.sim.seven_signs.last_festival_tick_ms = 0;
        tick_festival_rounds(
            &rt.world_data,
            &rt.store,
            &mut state,
            rt.opts.aoi_radius,
            rt.opts.show_monster_level,
            &mut out,
        );
        assert!(state.sim.seven_signs.festival_rounds.is_empty());
        assert!(state.sim.seven_signs.pending_cleanup_npcs.is_empty());
        assert!(state.sim.seven_signs.pending_cleanup_members.is_empty());
        assert_eq!(
            state.hot_world.get_entity(char_id as u32).unwrap().flags & FLAG_FESTIVAL_MEMBER,
            0
        );
        assert!(state.hot_world.get_entity(first_mob_id).is_none());

        // Verify cross-cycle unclaimed festival prize remains claimable.
        {
            let mut st = rt.store.lock().unwrap();
            st.upsert_festival_prizes(99, 0, &[(char_id, 555)], None)
                .unwrap();
            assert_eq!(st.pending_festival_prize_total(char_id).unwrap(), 555);
            let aa_spec = ssq_item_spec(&rt.world_data, ssq_core::ANCIENT_ADENA, 555);
            assert_eq!(st.claim_festival_prizes(char_id, aa_spec).unwrap(), 555);
        }
        assert_eq!(
            item_count(&rt, char_id, ssq_core::ANCIENT_ADENA),
            FESTIVAL_FEES[0] + 555
        );
    }

    #[test]
    fn ssq_festival_kill_awards_blood_offerings_only_for_festival_mobs() {
        let (_tmp, rt, conn_id, char_id) = setup_ssq_runtime("fest-kill", 8127, "Festival Guide");
        let mut state = rt.state.lock().unwrap();
        let now = state.epoch_now_ms();
        let mut out = Vec::new();
        let fest_mob_id = 910_001u32;
        let normal_mob_id = 910_002u32;
        let tmpl = rt
            .world_data
            .npc_templates
            .get(&12622)
            .cloned()
            .expect("festival mob 12622 template loaded");
        for (id, x) in [(fest_mob_id, 83_450.0f32), (normal_mob_id, 83_460.0f32)] {
            state
                .hot_world
                .upsert_entity(EntitySpec {
                    entity_id: id,
                    flags: FLAG_ALIVE | FLAG_NPC | FLAG_HOSTILE,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 10.0,
                    max_mp: 10.0,
                    cp: 0.0,
                    max_cp: 0.0,
                    hp_regen: 1.0,
                    mp_regen: 1.0,
                    cp_regen: 0.0,
                    x,
                    y: 147_943.0,
                    z: -3_404.0,
                    move_speed: 50.0,
                    aggro_radius: 500.0,
                    aggro_eligible_at_ms: 0,
                    lod_tier: 0,
                })
                .unwrap();
            state.npc_world.npcs.insert(
                id,
                NpcInstance {
                    id,
                    template: Arc::clone(&tmpl),
                    blueprint: None,
                    head: 0,
                    dead: false,
                    state_run: false,
                    show_summon_animation: false,
                    state_attack: false,
                    combat: None,
                    spoil: None,
                    sown: None,
                    home_x: x as i32,
                    home_y: 147_943,
                    home_z: -3_404,
                },
            );
        }
        state.sim.seven_signs.festival_rounds.insert(
            "2-0".to_string(),
            ActiveFestivalRound {
                bracket: 0,
                side: SIDE_DAWN,
                start_ms: now - 10_000,
                end_ms: now + 60_000,
                admitted: true,
                members: vec![char_id],
                offerings_earned: 0,
                score: 0,
                spawned_npcs: vec![fest_mob_id],
                secondary_spawned: false,
                chests_spawned: false,
                respawn_queue: Vec::new(),
            },
        );
        state.sim.seven_signs.festival_mob_tags.insert(
            fest_mob_id,
            ssq_core::FestivalTag {
                key: "2-0".to_string(),
                start: now - 10_000,
                delay: FESTIVAL_MOB_RESPAWN_DELAY_MS,
                offerings: 3,
                counted: false,
                respawn: None,
            },
        );

        // Positive: killing tagged festival mob awards 3 Blood Offerings (5901)
        // and tracks offerings_earned=3 WITHOUT double-counting round.score!
        let kill_now = state.wall_clock.now_ms();
        super::kill_rewards::on_npc_killed(
            &rt.world_data,
            &rt.store,
            &mut state,
            char_id as u32,
            fest_mob_id,
            kill_now,
            &mut out,
        );
        assert_eq!(item_count(&rt, char_id, BLOOD_OFFERING), 3);
        assert_eq!(state.sim.seven_signs.festival_rounds["2-0"].offerings_earned, 3);
        assert_eq!(state.sim.seven_signs.festival_rounds["2-0"].score, 0);
        assert!(state.sim.seven_signs.festival_mob_tags[&fest_mob_id].counted);
        assert_eq!(state.sim.seven_signs.festival_rounds["2-0"].respawn_queue.len(), 1);

        // Submit offerings at Festival Guide: final score MUST be exactly 3 (1x, never 6!).
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "festival", "submit-score"],
            &mut out,
        );
        assert!(html_of(&out).contains("Submitted 3 Blood Offerings. Round score: 3."));
        assert_eq!(state.sim.seven_signs.festival_rounds["2-0"].score, 3);
        assert_eq!(
            rt.store.lock().unwrap().load_festival_scores(1).unwrap(),
            vec![(0, SIDE_DAWN, 3, vec![char_id])]
        );

        // Negative: already-counted tag awards 0 more offerings.
        super::kill_rewards::on_npc_killed(
            &rt.world_data,
            &rt.store,
            &mut state,
            char_id as u32,
            fest_mob_id,
            kill_now,
            &mut out,
        );
        assert_eq!(item_count(&rt, char_id, BLOOD_OFFERING), 0);

        // Negative: killing untagged non-festival mob awards 0 Blood Offerings.
        super::kill_rewards::on_npc_killed(
            &rt.world_data,
            &rt.store,
            &mut state,
            char_id as u32,
            normal_mob_id,
            kill_now,
            &mut out,
        );
        assert_eq!(item_count(&rt, char_id, BLOOD_OFFERING), 0);

        // Dead killer still schedules respawn on uncounted festival tag.
        let dead_kill_mob = 910_003u32;
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: dead_kill_mob,
                flags: FLAG_ALIVE | FLAG_NPC | FLAG_HOSTILE,
                hp: 100.0,
                max_hp: 100.0,
                mp: 10.0,
                max_mp: 10.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 0.0,
                x: 83_455.0,
                y: 147_943.0,
                z: -3_404.0,
                move_speed: 50.0,
                aggro_radius: 500.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.npc_world.npcs.insert(
            dead_kill_mob,
            NpcInstance {
                id: dead_kill_mob,
                template: Arc::clone(&tmpl),
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 83_455,
                home_y: 147_943,
                home_z: -3_404,
            },
        );
        state.sim.seven_signs.festival_mob_tags.insert(
            dead_kill_mob,
            ssq_core::FestivalTag {
                key: "2-0".to_string(),
                start: now - 10_000,
                delay: FESTIVAL_MOB_RESPAWN_DELAY_MS,
                offerings: 2,
                counted: false,
                respawn: None,
            },
        );
        assert!(handle_festival_mob_kill(
            &rt.world_data,
            &rt.store,
            &mut state,
            conn_id,
            char_id,
            dead_kill_mob,
            83_455,
            147_943,
            -3_404,
            false,
            &mut out,
        ));
        assert_eq!(state.sim.seven_signs.festival_rounds["2-0"].respawn_queue.len(), 2);

        // Full inventory (weight limit 0) must NOT mark tag counted or lose offerings.
        let full_inv_mob = 910_004u32;
        state.sim.seven_signs.festival_mob_tags.insert(
            full_inv_mob,
            ssq_core::FestivalTag {
                key: "2-0".to_string(),
                start: now - 10_000,
                delay: FESTIVAL_MOB_RESPAWN_DELAY_MS,
                offerings: 2,
                counted: false,
                respawn: None,
            },
        );
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().max_load = -1.0;
        assert!(handle_festival_mob_kill(
            &rt.world_data,
            &rt.store,
            &mut state,
            conn_id,
            char_id,
            full_inv_mob,
            83_455,
            147_943,
            -3_404,
            true,
            &mut out,
        ));
        assert!(!state.sim.seven_signs.festival_mob_tags[&full_inv_mob].counted);
        assert_eq!(item_count(&rt, char_id, BLOOD_OFFERING), 0);
    }

    #[test]
    fn ssq_festival_swarm_aggro_targets_only_festival_members() {
        let (_tmp, rt, _conn_id, char_id) = setup_ssq_runtime("fest-swarm", 8127, "Festival Guide");
        let mut state = rt.state.lock().unwrap();
        let mob_id = 920_001u32;
        let tmpl = rt
            .world_data
            .npc_templates
            .get(&12622)
            .cloned()
            .expect("festival mob 12622 template loaded");
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: mob_id,
                flags: FLAG_ALIVE
                    | FLAG_NPC
                    | FLAG_HOSTILE
                    | FLAG_FESTIVAL_MOB
                    | FLAG_FESTIVAL_SWARM,
                hp: 100.0,
                max_hp: 100.0,
                mp: 10.0,
                max_mp: 10.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 0.0,
                x: 84_500.0, // 1100 units from player (83400)
                y: 147_943.0,
                z: -3_404.0,
                move_speed: 120.0,
                aggro_radius: l2_hot_world_core::FESTIVAL_SWARM_AGGRO_RANGE as f32,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        state.aoi_grid.upsert(mob_id, 84_500.0, 147_943.0);
        state.npc_world.npcs.insert(
            mob_id,
            NpcInstance {
                id: mob_id,
                template: tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 84_500,
                home_y: 147_943,
                home_z: -3_404,
            },
        );
        let now_u64 = state.wall_clock.now_ms() + 20_000;
        let mut out = Vec::new();

        // Negative: non-member player is ignored even within 100 units!
        assert!(state.hot_world.set_position(mob_id, 83_500.0, 147_943.0, -3_404.0));
        state.aoi_grid.upsert(mob_id, 83_500.0, 147_943.0);
        state.npc_world.next_aggro_sweep_ms = 0;
        super::combat::tick_combat(&rt.world_data, &rt.store, &mut state, now_u64, &mut out);
        assert!(state.npc_world.npcs[&mob_id].combat.is_none());

        // Negative: festival member beyond 1200 units (1250u) is ignored!
        set_festival_member_flag(&mut state, char_id, true);
        assert!(state.hot_world.set_position(mob_id, 84_650.0, 147_943.0, -3_404.0));
        state.aoi_grid.upsert(mob_id, 84_650.0, 147_943.0);
        state.npc_world.next_aggro_sweep_ms = 0;
        super::combat::tick_combat(&rt.world_data, &rt.store, &mut state, now_u64 + 1_000, &mut out);
        assert!(state.npc_world.npcs[&mob_id].combat.is_none());

        // Positive: festival member at 1100 units IS aggroed by swarm mob!
        assert!(state.hot_world.set_position(mob_id, 84_500.0, 147_943.0, -3_404.0));
        state.aoi_grid.upsert(mob_id, 84_500.0, 147_943.0);
        state.npc_world.next_aggro_sweep_ms = 0;
        super::combat::tick_combat(&rt.world_data, &rt.store, &mut state, now_u64 + 2_000, &mut out);
        assert!(state.npc_world.npcs[&mob_id].combat.is_some());

        // Leaving festival clears FLAG_FESTIVAL_MEMBER and despawns empty round mobs.
        state.sim.seven_signs.festival_rounds.insert(
            "2-0".to_string(),
            ActiveFestivalRound {
                bracket: 0,
                side: SIDE_DAWN,
                start_ms: 0,
                end_ms: 60_000,
                admitted: true,
                members: vec![char_id],
                offerings_earned: 0,
                score: 0,
                spawned_npcs: vec![mob_id],
                secondary_spawned: false,
                chests_spawned: false,
                respawn_queue: Vec::new(),
            },
        );
        on_festival_member_exit(&mut state, char_id, &mut out);
        assert_eq!(
            state.hot_world.get_entity(char_id as u32).unwrap().flags & FLAG_FESTIVAL_MEMBER,
            0
        );
        assert!(state.sim.seven_signs.festival_rounds.is_empty());
        assert!(state.hot_world.get_entity(mob_id).is_none());
    }

    #[test]
    fn ssq_mammon_market_and_forge_contract() {
        let (_tmp, rt, conn_id, char_id) =
            setup_ssq_runtime("mammon", MAMMON_NPC_MERCHANT, "Merchant of Mammon");
        let offer0 = rt.world_data.seven_signs_catalog.merchant_offers[0].clone();
        let unseal0 = rt.world_data.seven_signs_catalog.unseal_recipes[0].clone();
        let upgrade0 = rt
            .world_data
            .seven_signs_catalog
            .upgrade_recipes
            .iter()
            .enumerate()
            .find(|(_, r)| !r.costs.is_empty())
            .map(|(i, r)| (i, r.clone()))
            .expect("upgrade recipe with cost");

        let mut state = rt.state.lock().unwrap();
        let mut out = Vec::new();
        state.sim.seven_signs.period = SSQ_VALIDATE;
        state.sim.seven_signs.winner = SIDE_DAWN;
        state.sim.seven_signs.owners = [0, SIDE_DUSK, SIDE_DAWN, 0]; // Gnosis=Dawn, Avarice=Dusk (NOT Dawn!)
        state.sim.seven_signs.players.insert(
            char_id,
            SsqPlayer {
                side: SIDE_DAWN,
                seal: ssq_core::SEAL_GNOSIS,
                ..SsqPlayer::default()
            },
        );

        // Negative: Merchant of Mammon refuses Dawn when Dawn does not hold Avarice.
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "mammon-buy", "0", "1"],
            &mut out,
        );
        assert!(html_of(&out).contains("Seal of Avarice"));

        // Positive: Merchant of Mammon sells offer 0 when Dawn holds Avarice.
        state.sim.seven_signs.owners = [0, SIDE_DAWN, SIDE_DAWN, 0];
        // Negative: missing/invalid/zero qty fails with ActionFailed (no default 1).
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "mammon-buy", "0"],
            &mut out,
        );
        assert!(html_of(&out).is_empty());
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "mammon-buy", "0", "0"],
            &mut out,
        );
        assert!(html_of(&out).is_empty());
        // Pagination reaches page 2 of Merchant offers.
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "mammon-page", "1"],
            &mut out,
        );
        assert!(html_of(&out).contains("Page 2 /"));
        // Non-stackable qty > slot limit check.
        assert!(
            !can_receive_item(
                &rt.world_data,
                &[],
                0,
                0,
                unseal0.to_id,
                inventory_limit(0, 0) as i64 + 1,
            )
            .0
        );
        for &(cid, camt) in &offer0.costs {
            give_item(&rt, char_id, cid, camt);
        }
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "mammon-buy", "0", "1"],
            &mut out,
        );
        assert!(html_of(&out).contains(&format!("Purchased 1x item #{}", offer0.item_id)));
        assert_eq!(item_count(&rt, char_id, offer0.item_id), 1);
        for &(cid, _) in &offer0.costs {
            assert_eq!(item_count(&rt, char_id, cid), 0);
        }

        // Switch NPC to Blacksmith of Mammon (8126).
        if let Some(npc) = state.npc_world.npcs.get_mut(&900_001) {
            let mut t = (*npc.template).clone();
            t.self_id = MAMMON_NPC_BLACKSMITH;
            npc.template = Arc::new(t);
        }
        state.sessions.get_mut(&conn_id).unwrap().active_npc_talk.as_mut().unwrap().self_id =
            MAMMON_NPC_BLACKSMITH;

        // Negative: Blacksmith refuses when Gnosis is not held.
        state.sim.seven_signs.owners = [0, SIDE_DAWN, SIDE_DUSK, 0];
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "mammon-forge", "unseal", "0", "99999"],
            &mut out,
        );
        assert!(html_of(&out).contains("Seal of Gnosis"));

        // Positive: unseal renders clickable link, consumes source + AA, preserves +7 enchant!
        state.sim.seven_signs.owners = [0, SIDE_DAWN, SIDE_DAWN, 0];
        let sealed_db_id = {
            let mut st = rt.store.lock().unwrap();
            let mut spec = ssq_item_spec(&rt.world_data, unseal0.from_id, 1);
            spec.stackable = false;
            spec.enchant = 7;
            st.add_item(char_id, spec).unwrap()[0].id
        };
        out.clear();
        seven_signs_npc_talk(
            &rt.world_data,
            &rt.store,
            &mut state,
            conn_id,
            900_001,
            MAMMON_NPC_BLACKSMITH,
            "Blacksmith of Mammon",
            &mut out,
        );
        assert!(html_of(&out).contains(&format!("mammon-forge unseal 0 {sealed_db_id}")));
        // Negative: insufficient AA refuses forge without consuming source.
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "mammon-forge", "unseal", "0", &sealed_db_id.to_string()],
            &mut out,
        );
        assert!(html_of(&out).contains("do not have enough Ancient Adena"));
        // Negative: equipped source item is refused.
        {
            let mut st = rt.store.lock().unwrap();
            st.set_item_equip_state(char_id, sealed_db_id, true, 1).unwrap();
        }
        for &(cid, camt) in &unseal0.costs {
            give_item(&rt, char_id, cid, camt);
        }
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "mammon-forge", "unseal", "0", &sealed_db_id.to_string()],
            &mut out,
        );
        assert!(html_of(&out).contains("unequipped source item not found"));
        {
            let mut st = rt.store.lock().unwrap();
            st.set_item_equip_state(char_id, sealed_db_id, false, 0).unwrap();
        }
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &[
                "seven-signs",
                "mammon-forge",
                "unseal",
                "0",
                &sealed_db_id.to_string(),
            ],
            &mut out,
        );
        assert!(html_of(&out).contains(&format!("Forged item #{} (enchant +7)", unseal0.to_id)));
        {
            let st = rt.store.lock().unwrap();
            let ch = st.character_by_id(char_id).unwrap();
            assert!(!ch.items.iter().any(|it| it.id == sealed_db_id));
            assert!(ch
                .items
                .iter()
                .any(|it| it.self_id == unseal0.to_id && it.enchant == 7));
            for &(cid, _) in &unseal0.costs {
                assert_eq!(held_unequipped_amount(&ch.items, cid), 0);
            }
        }

        // Negative: upgrade refuses enchanted (+3) weapon!
        let ench_wpn_id = {
            let mut st = rt.store.lock().unwrap();
            let mut spec = ssq_item_spec(&rt.world_data, upgrade0.1.from_id, 1);
            spec.stackable = false;
            spec.enchant = 3;
            st.add_item(char_id, spec).unwrap()[0].id
        };
        for &(cid, camt) in &upgrade0.1.costs {
            give_item(&rt, char_id, cid, camt);
        }
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &[
                "seven-signs",
                "mammon-forge",
                "upgrade",
                &upgrade0.0.to_string(),
                &ench_wpn_id.to_string(),
            ],
            &mut out,
        );
        assert!(html_of(&out).contains("Forge requirements not met"));

        // Positive: upgrade succeeds for unenchanted (+0) weapon!
        let clean_wpn_id = {
            let mut st = rt.store.lock().unwrap();
            let mut spec = ssq_item_spec(&rt.world_data, upgrade0.1.from_id, 1);
            spec.stackable = false;
            spec.enchant = 0;
            st.add_item(char_id, spec).unwrap()[0].id
        };
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &[
                "seven-signs",
                "mammon-forge",
                "upgrade",
                &upgrade0.0.to_string(),
                &clean_wpn_id.to_string(),
            ],
            &mut out,
        );
        assert!(html_of(&out).contains(&format!("Forged item #{} (enchant +0)", upgrade0.1.to_id)));
    }

    #[test]
    fn ssq_status_page1_handles_large_contributions_without_overflow() {
        let mut st = SevenSignsState::default();
        st.period = SSQ_COMPETE;
        st.cycle = 1;
        st.players.insert(
            1,
            SsqPlayer {
                side: SIDE_DUSK,
                seal: ssq_core::SEAL_AVARICE,
                contribution: 1_500_000_000,
                count: 1,
                credit: 0,
                bonus: 0,
            },
        );
        st.players.insert(
            2,
            SsqPlayer {
                side: SIDE_DUSK,
                seal: ssq_core::SEAL_AVARICE,
                contribution: 1_500_000_000,
                count: 1,
                credit: 0,
                bonus: 0,
            },
        );
        let pkt = st.status_page1(0, 0);
        let mut r = PacketReader::new(&pkt);
        assert_eq!(r.opcode(), Some(0xf5));
        assert_eq!(r.read_c().unwrap(), 1); // page
        assert_eq!(r.read_c().unwrap(), SSQ_COMPETE);
        let _cycle = r.read_d().unwrap();
        let _pm = r.read_d().unwrap();
        let _rm = r.read_d().unwrap();
        let _cabal = r.read_c().unwrap();
        let _seal = r.read_c().unwrap();
        let _contrib = r.read_d().unwrap();
        let _collect = r.read_d().unwrap();
        let dusk_stone_score = r.read_d().unwrap();
        let _dusk_fest = r.read_d().unwrap();
        let dusk_total = r.read_d().unwrap();
        let _dusk_pct = r.read_c().unwrap();
        let dawn_stone_score = r.read_d().unwrap();
        assert_eq!(dusk_stone_score, 500);
        assert_eq!(dusk_total, 500);
        assert_eq!(dawn_stone_score, 0);
    }

    #[test]
    fn gnosis_priests_spawn_gate_and_apply_blessing_or_curse_once() {
        let (_tmp, rt, conn_id, char_id) = setup_ssq_runtime("gnosis-bless", GNOSIS_NPC_ORATOR, "Orator of Revelations");
        let world_data = &rt.world_data;
        let preacher_pt = gnosis_spawn_coords(world_data, GNOSIS_NPC_PREACHER)[0];
        let orator_pt = gnosis_spawn_coords(world_data, GNOSIS_NPC_ORATOR)[0];
        assert!(gnosis_spawn_coords(world_data, GNOSIS_NPC_PREACHER).len() >= 40);
        assert!(gnosis_spawn_coords(world_data, GNOSIS_NPC_ORATOR).len() >= 30);
        let mut state = rt.state.lock().unwrap();
        let mut out = Vec::new();
        // Outside Seal Validation: neither 8093 nor 8094 spawns.
        state.sim.seven_signs.period = SSQ_COMPETE;
        state.sim.seven_signs.winner = 0;
        sync_mammon_npcs(world_data, &mut state, 1000.0, false, &mut out);
        assert!(state.sim.seven_signs.mammon_npcs.is_empty());

        // Validation without Gnosis control: still must not spawn.
        state.sim.seven_signs.period = SSQ_VALIDATE;
        state.sim.seven_signs.winner = SIDE_DAWN;
        state.sim.seven_signs.owners = [0, SIDE_DAWN, 0, 0];
        sync_mammon_npcs(world_data, &mut state, 1000.0, false, &mut out);
        assert!(!state.sim.seven_signs.mammon_npcs.iter().any(|&(_, sid)| is_gnosis_priest_npc(sid)));

        // Validation with Gnosis control: both 8093 and 8094 spawn.
        state.sim.seven_signs.owners = [0, 0, SIDE_DAWN, 0];
        sync_mammon_npcs(world_data, &mut state, 1000.0, false, &mut out);
        assert!(state.sim.seven_signs.mammon_npcs.iter().any(|&(_, sid)| sid == GNOSIS_NPC_PREACHER));
        assert!(state.sim.seven_signs.mammon_npcs.iter().any(|&(_, sid)| sid == GNOSIS_NPC_ORATOR));

        // Dialog HTML for Orator (8094) and home refresh.
        let orator_obj_id = state.sim.seven_signs.mammon_npcs.iter().find(|&&(_, sid)| sid == GNOSIS_NPC_ORATOR).unwrap().0;
        assert!(seven_signs_npc_talk(world_data, &rt.store, &mut state, conn_id, orator_obj_id, GNOSIS_NPC_ORATOR, "Orator of Revelations", &mut out));
        assert!(html_of(&out).contains("I bless nearby members of the winning faction."));
        out.clear();
        let _ = state.hot_world.set_position(char_id as u32, orator_pt.0 as f32, orator_pt.1 as f32, orator_pt.2 as f32);
        state.sessions.get_mut(&conn_id).unwrap().active_npc_talk = Some(super::npc_dialog::ActiveNpcTalk {
            self_id: GNOSIS_NPC_ORATOR,
            object_id: orator_obj_id,
            name: "Orator of Revelations".to_string(),
            title: String::new(),
        });
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "home"], &mut out);
        assert!(html_of(&out).contains("Orator of Revelations"));

        // Place winner fighter within 500 of Orator (8094) -> receives 4364 once.
        state.sim.seven_signs.players.insert(
            char_id,
            SsqPlayer { side: SIDE_DAWN, seal: ssq_core::SEAL_GNOSIS, ..SsqPlayer::default() },
        );
        let _ = state.hot_world.set_position(char_id as u32, (orator_pt.0 + 300) as f32, orator_pt.1 as f32, orator_pt.2 as f32);
        // Negative control: distance > 500 receives nothing.
        let _ = state.hot_world.set_position(char_id as u32, (orator_pt.0 + 10000) as f32, (orator_pt.1 + 10000) as f32, orator_pt.2 as f32);
        tick_priest_blessings(world_data, &rt.store, &mut state, &mut out);
        assert!(state.sessions.get(&conn_id).unwrap().effects.is_empty());

        // Move inside radius -> 4364 applied with 1,200,000 ms duration and maxLoadMul=1.25.
        let _ = state.hot_world.set_position(char_id as u32, (orator_pt.0 + 300) as f32, orator_pt.1 as f32, orator_pt.2 as f32);
        tick_priest_blessings(world_data, &rt.store, &mut state, &mut out);
        let effs = &state.sessions.get(&conn_id).unwrap().effects;
        assert_eq!(effs.len(), 1);
        assert_eq!(effs[0].id, ssq_core::SSQ_BLESSING_WINNER_FIGHTER as u32);
        assert!(effs[0].stats.iter().any(|(k, v)| k == "maxLoadMul" && (*v - 1.25).abs() < 1e-9));
        let first_exp = effs[0].expires_at_ms;
        let first_seq = effs[0].sequence;
        assert_eq!(state.sessions.get(&conn_id).unwrap().next_effect_expiry_ms, first_exp);

        // Re-ticking must NOT replace or reset expiry.
        tick_priest_blessings(world_data, &rt.store, &mut state, &mut out);
        let effs_after = &state.sessions.get(&conn_id).unwrap().effects;
        assert_eq!(effs_after.len(), 1);
        assert_eq!(effs_after[0].expires_at_ms, first_exp);
        assert_eq!(effs_after[0].sequence, first_seq);

        // Loser fighter near Preacher (8093) receives 4361; cross-faction near Orator receives nothing.
        state.sessions.get_mut(&conn_id).unwrap().effects.clear();
        state.sim.seven_signs.players.get_mut(&char_id).unwrap().side = SIDE_DUSK;
        tick_priest_blessings(world_data, &rt.store, &mut state, &mut out);
        assert!(state.sessions.get(&conn_id).unwrap().effects.is_empty(), "loser near Orator must not receive buff");
        let _ = state.hot_world.set_position(char_id as u32, (preacher_pt.0 + 100) as f32, preacher_pt.1 as f32, preacher_pt.2 as f32);
        tick_priest_blessings(world_data, &rt.store, &mut state, &mut out);
        assert_eq!(state.sessions.get(&conn_id).unwrap().effects[0].id, ssq_core::SSQ_BLESSING_LOSER_FIGHTER as u32);

        // Loser mage near Preacher (8093) receives 4362; winner mage near Orator (8094) receives 4365.
        state.sessions.get_mut(&conn_id).unwrap().effects.clear();
        {
            let conn = rusqlite::Connection::open(_tmp.path.join("world.sqlite")).unwrap();
            conn.execute("UPDATE characters SET classId = 10 WHERE id = ?1", rusqlite::params![char_id]).unwrap();
        }
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().class_id = 10;
        tick_priest_blessings(world_data, &rt.store, &mut state, &mut out);
        assert_eq!(state.sessions.get(&conn_id).unwrap().effects[0].id, ssq_core::SSQ_BLESSING_LOSER_MAGE as u32);

        state.sessions.get_mut(&conn_id).unwrap().effects.clear();
        state.sim.seven_signs.players.get_mut(&char_id).unwrap().side = SIDE_DAWN;
        let _ = state.hot_world.set_position(char_id as u32, (orator_pt.0 + 200) as f32, orator_pt.1 as f32, orator_pt.2 as f32);
        tick_priest_blessings(world_data, &rt.store, &mut state, &mut out);
        assert_eq!(state.sessions.get(&conn_id).unwrap().effects[0].id, ssq_core::SSQ_BLESSING_WINNER_MAGE as u32);

        // Unregistered player (side=0) receives nothing even beside Orator.
        state.sessions.get_mut(&conn_id).unwrap().effects.clear();
        state.sim.seven_signs.players.remove(&char_id);
        tick_priest_blessings(world_data, &rt.store, &mut state, &mut out);
        assert!(state.sessions.get(&conn_id).unwrap().effects.is_empty());

        // C4 3rd-profession mages (e.g. Archmage 94, Dominator 115) must classify via starter lineage.
        state.sim.seven_signs.players.insert(
            char_id,
            SsqPlayer { side: SIDE_DAWN, seal: ssq_core::SEAL_GNOSIS, ..SsqPlayer::default() },
        );
        for cid_3rd in [94_i32, 95, 96, 97, 98, 103, 104, 105, 110, 111, 112, 116, 115] {
            state.sessions.get_mut(&conn_id).unwrap().effects.clear();
            state.sessions.get_mut(&conn_id).unwrap().next_effect_expiry_ms = None;
            {
                let conn = rusqlite::Connection::open(_tmp.path.join("world.sqlite")).unwrap();
                conn.execute("UPDATE characters SET classId = ?1 WHERE id = ?2", rusqlite::params![cid_3rd, char_id]).unwrap();
            }
            state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().class_id = cid_3rd;
            state.sim.seven_signs.players.get_mut(&char_id).unwrap().side = SIDE_DAWN;
            let _ = state.hot_world.set_position(char_id as u32, (orator_pt.0 + 200) as f32, orator_pt.1 as f32, orator_pt.2 as f32);
            tick_priest_blessings(world_data, &rt.store, &mut state, &mut out);
            assert_eq!(
                state.sessions.get(&conn_id).unwrap().effects[0].id,
                ssq_core::SSQ_BLESSING_WINNER_MAGE as u32,
                "3rd-prof mage class {cid_3rd} must receive winner mage blessing 4365"
            );
            assert!(state.sessions.get(&conn_id).unwrap().next_effect_expiry_ms.is_some());
        }
        // Dominator (115) as loser near Preacher (8093) receives 4362.
        state.sessions.get_mut(&conn_id).unwrap().effects.clear();
        state.sessions.get_mut(&conn_id).unwrap().next_effect_expiry_ms = None;
        state.sim.seven_signs.players.get_mut(&char_id).unwrap().side = SIDE_DUSK;
        let _ = state.hot_world.set_position(char_id as u32, (preacher_pt.0 + 100) as f32, preacher_pt.1 as f32, preacher_pt.2 as f32);
        tick_priest_blessings(world_data, &rt.store, &mut state, &mut out);
        assert_eq!(state.sessions.get(&conn_id).unwrap().effects[0].id, ssq_core::SSQ_BLESSING_LOSER_MAGE as u32);

        // Losing Gnosis control despawns both 8093 and 8094.
        state.sim.seven_signs.owners = [0; 4];
        sync_mammon_npcs(world_data, &mut state, 1000.0, false, &mut out);
        assert!(!state.sim.seven_signs.mammon_npcs.iter().any(|&(_, sid)| is_gnosis_priest_npc(sid)));
    }

    #[test]
    fn ssq_dynamic_preachers_and_orators_spawn_per_winning_cabal_only() {
        let (_tmp, rt, _conn_id, _char_id) =
            setup_ssq_runtime("ssq-dyn-gnosis", GNOSIS_NPC_ORATOR, "Orator of Revelations");
        let wd = &rt.world_data;
        assert_eq!(wd.ssq_dynamic_spawns.len(), 136);
        let total_entries: u64 = wd
            .ssq_dynamic_spawns
            .iter()
            .flat_map(|a| a.spawns.iter().map(|s| u64::from(s.total)))
            .sum();
        assert_eq!(total_entries, 152);
        let mut per_id: HashMap<u32, u32> = HashMap::new();
        for a in &wd.ssq_dynamic_spawns {
            for s in &a.spawns {
                *per_id.entry(s.self_id).or_default() += s.total;
            }
        }
        assert_eq!(per_id.len(), 74);
        assert_eq!(per_id.get(&8093).copied(), Some(2));
        assert_eq!(per_id.get(&8094).copied(), Some(2));
        assert_eq!(per_id.get(&8113).copied(), Some(4));
        assert_eq!(per_id.get(&8126).copied(), Some(4));

        // Dawn controls Gnosis -> 70 dynamic Preacher/Orator 2..40/2..32 spawn once each (no duplicates).
        let mut state = rt.state.lock().unwrap();
        let mut out = Vec::new();
        state.sim.seven_signs.period = SSQ_VALIDATE;
        state.sim.seven_signs.winner = SIDE_DAWN;
        state.sim.seven_signs.owners = [0, 0, SIDE_DAWN, 0];
        sync_mammon_npcs(wd, &mut state, 1000.0, false, &mut out);
        let dawn_dyn: Vec<(u32, u32)> = state
            .sim
            .seven_signs
            .mammon_npcs
            .iter()
            .copied()
            .filter(|&(_, sid)| {
                is_gnosis_priest_npc(sid)
                    && !matches!(sid, GNOSIS_NPC_PREACHER | GNOSIS_NPC_ORATOR)
            })
            .collect();
        let dawn_obj_ids: HashSet<u32> = dawn_dyn.iter().map(|&(oid, _)| oid).collect();
        let mut dyn_ids: Vec<u32> = dawn_dyn.iter().map(|&(_, sid)| sid).collect();
        dyn_ids.sort_unstable();
        let unique_len = {
            let mut u = dyn_ids.clone();
            u.dedup();
            u.len()
        };
        assert_eq!(dawn_dyn.len(), 70);
        assert_eq!(unique_len, 70, "opposite-cabal NPCs must not double-spawn");

        // Switching winner to Dusk despawns all 70 previous Dawn object IDs and spawns 70 new Dusk ones.
        state.sim.seven_signs.winner = SIDE_DUSK;
        state.sim.seven_signs.owners = [0, 0, SIDE_DUSK, 0];
        sync_mammon_npcs(wd, &mut state, 1000.0, false, &mut out);
        let dusk_dyn: Vec<(u32, u32)> = state
            .sim
            .seven_signs
            .mammon_npcs
            .iter()
            .copied()
            .filter(|&(_, sid)| {
                is_gnosis_priest_npc(sid)
                    && !matches!(sid, GNOSIS_NPC_PREACHER | GNOSIS_NPC_ORATOR)
            })
            .collect();
        assert_eq!(dusk_dyn.len(), 70);
        for dawn_oid in &dawn_obj_ids {
            assert!(
                !state.npc_world.npcs.contains_key(dawn_oid),
                "stale Dawn NPC obj_id {dawn_oid} was not despawned on winner flip"
            );
            assert!(
                !dusk_dyn.iter().any(|&(oid, _)| oid == *dawn_oid),
                "Dawn NPC obj_id {dawn_oid} remained in mammon_npcs after winner flip"
            );
        }

        // Verify tick_priest_blessings applies winner buff (4364) from a dynamic Orator (!= 8094)
        // and loser curse (4361) from a dynamic Preacher (!= 8093).
        let dyn_orator_oid = dusk_dyn
            .iter()
            .find(|&&(_, sid)| is_orator_npc(sid))
            .expect("dynamic orator present")
            .0;
        let dyn_preacher_oid = dusk_dyn
            .iter()
            .find(|&&(_, sid)| is_preacher_npc(sid))
            .expect("dynamic preacher present")
            .0;
        let (ox, oy, oz) = {
            let n = state.npc_world.npcs.get(&dyn_orator_oid).unwrap();
            (n.home_x, n.home_y, n.home_z)
        };
        let (px, py, pz) = {
            let n = state.npc_world.npcs.get(&dyn_preacher_oid).unwrap();
            (n.home_x, n.home_y, n.home_z)
        };
        state.sim.seven_signs.players.insert(
            _char_id,
            SsqPlayer {
                side: SIDE_DUSK,
                seal: ssq_core::SEAL_GNOSIS,
                ..SsqPlayer::default()
            },
        );
        state.sessions.get_mut(&_conn_id).unwrap().effects.clear();
        state.sessions.get_mut(&_conn_id).unwrap().next_effect_expiry_ms = None;
        state.hot_world.set_position(_char_id as u32, (ox + 100) as f32, oy as f32, oz as f32);
        tick_priest_blessings(wd, &rt.store, &mut state, &mut out);
        assert_eq!(
            state.sessions.get(&_conn_id).unwrap().effects[0].id,
            ssq_core::SSQ_BLESSING_WINNER_FIGHTER as u32,
            "dynamic Orator (!= 8094) must grant winner fighter buff 4364"
        );
        state.sessions.get_mut(&_conn_id).unwrap().effects.clear();
        state.sessions.get_mut(&_conn_id).unwrap().next_effect_expiry_ms = None;
        state.sim.seven_signs.players.get_mut(&_char_id).unwrap().side = SIDE_DAWN;
        state.hot_world.set_position(_char_id as u32, (px + 100) as f32, py as f32, pz as f32);
        tick_priest_blessings(wd, &rt.store, &mut state, &mut out);
        assert_eq!(
            state.sessions.get(&_conn_id).unwrap().effects[0].id,
            ssq_core::SSQ_BLESSING_LOSER_FIGHTER as u32,
            "dynamic Preacher (!= 8093) must apply loser fighter curse 4361"
        );

        // Losing Gnosis despawns every dynamic Preacher/Orator.
        state.sim.seven_signs.owners = [0; 4];
        sync_mammon_npcs(wd, &mut state, 1000.0, false, &mut out);
        assert!(!state
            .sim
            .seven_signs
            .mammon_npcs
            .iter()
            .any(|&(_, sid)| is_gnosis_priest_npc(sid)));
    }

    #[test]
    fn ssq_priest_travel_gates_and_ancient_adena_debit() {
        let (_tmp, rt, conn_id, char_id) = setup_ssq_runtime("travel", 8078, "Priest of Dawn");
        assert_eq!(rt.world_data.seven_signs_catalog.travel_destinations.len(), 71);
        let dests = rt
            .world_data
            .seven_signs_catalog
            .priest_travel_for(8078)
            .to_vec();
        assert_eq!(dests.len(), 17);
        let dest0 = dests[0].clone();
        let mut state = rt.state.lock().unwrap();
        let mut out = Vec::new();
        let has_tp = |cmds: &[OutboundCmd]| -> bool {
            cmds.iter().any(|c| matches!(c, OutboundCmd::Send(_, payload) if payload.get(2) == Some(&0x28)))
        };
        let html_has = |cmds: &[OutboundCmd], needle: &str| -> bool {
            cmds.iter().any(|c| match c {
                OutboundCmd::Send(_, payload)
                    if payload.get(2) == Some(&0x0f) && payload.len() >= 7 =>
                {
                    let s = String::from_utf16_lossy(
                        &payload[7..]
                            .chunks_exact(2)
                            .map(|b| u16::from_le_bytes([b[0], b[1]]))
                            .collect::<Vec<_>>(),
                    );
                    s.contains(needle)
                }
                _ => false,
            })
        };

        // Negative control 1: competition period blocks travel.
        state.sim.seven_signs.period = SSQ_COMPETE;
        state.sim.seven_signs.winner = SIDE_DAWN;
        state.sim.seven_signs.players.insert(
            char_id,
            SsqPlayer { side: SIDE_DAWN, seal: ssq_core::SEAL_AVARICE, ..SsqPlayer::default() },
        );
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "tp", "0"], &mut out);
        assert!(!has_tp(&out));
        assert!(html_has(&out, "winning side during Seal Validation"));

        // Negative control 2: losing side during Seal Validation blocked.
        out.clear();
        state.sim.seven_signs.period = SSQ_VALIDATE;
        state.sim.seven_signs.players.get_mut(&char_id).unwrap().side = SIDE_DUSK;
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "tp", "0"], &mut out);
        assert!(!has_tp(&out));
        assert!(html_has(&out, "winning side during Seal Validation"));

        // Winning side menu renders destinations; insufficient AA rejects without teleporting.
        out.clear();
        state.sim.seven_signs.players.get_mut(&char_id).unwrap().side = SIDE_DAWN;
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "travel"], &mut out);
        assert!(html_has(&out, &dest0.name));
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "tp", "0"], &mut out);
        assert!(!has_tp(&out));
        assert!(html_has(&out, "Not enough Ancient Adena"));

        // Positive control: exact AA debited and teleport packet emitted.
        let aa_spec = ssq_item_spec(&rt.world_data, ssq_core::ANCIENT_ADENA, dest0.price);
        rt.store.lock().unwrap().add_items_atomic(&[(char_id, aa_spec)]).unwrap();
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "tp", "0"], &mut out);
        assert!(has_tp(&out), "expected 0x28 teleport packet for SSQ priest travel");
        assert_eq!(item_count(&rt, char_id, ssq_core::ANCIENT_ADENA), 0);
    }

    #[test]
    fn spawn_festival_wave_respects_passive_aggro_and_clan_blueprint() {
        let (_tmp, rt, _conn_id, _char_id) = setup_ssq_runtime("fest-wave", 8127, "Festival Guide");
        let mut state = rt.state.lock().unwrap();
        let mut out = Vec::new();
        let pts = vec![
            FestivalSpawnPoint {
                npc_id: 12764,
                loc_x: 83_400,
                loc_y: 147_943,
                loc_z: -3_404,
                head: 0,
            },
            FestivalSpawnPoint {
                npc_id: 12622,
                loc_x: 83_500,
                loc_y: 147_943,
                loc_z: -3_404,
                head: 0,
            },
            FestivalSpawnPoint {
                npc_id: 12625,
                loc_x: 83_600,
                loc_y: 147_943,
                loc_z: -3_404,
                head: 0,
            },
        ];
        let ids = spawn_festival_wave(
            &rt.world_data,
            &mut state,
            "test-wave",
            0,
            &pts,
            2_000.0,
            false,
            &mut out,
        );
        assert_eq!(ids.len(), 3);

        // Passive chest (12764): explicit 0 aggro range suppresses FLAG_FESTIVAL_SWARM.
        let chest_snap = state.hot_world.get_entity(ids[0]).expect("chest entity");
        assert_eq!(chest_snap.aggro_radius, 0.0);
        assert_eq!(chest_snap.flags & FLAG_FESTIVAL_SWARM, 0);
        assert_ne!(chest_snap.flags & FLAG_FESTIVAL_MOB, 0);

        // Leader (12622): carries social clan blueprint for notify_social_aggro and stays swarm.
        let leader_snap = state.hot_world.get_entity(ids[1]).expect("leader entity");
        assert_eq!(
            leader_snap.aggro_radius,
            l2_hot_world_core::FESTIVAL_SWARM_AGGRO_RANGE as f32
        );
        assert_ne!(leader_snap.flags & FLAG_FESTIVAL_SWARM, 0);
        let leader_bp = state.npc_world.npcs[&ids[1]]
            .blueprint
            .as_ref()
            .expect("12622 blueprint must be attached");
        assert_eq!(leader_bp.clan_name.as_ref(), "door_clan, mercenary_siege_clan");
        assert_eq!(leader_bp.help_radius, 500.0);

        // Positive control (12625): normal aggressive festival mob keeps swarm flag and 1200 radius.
        let mob_snap = state.hot_world.get_entity(ids[2]).expect("mob entity");
        assert_eq!(
            mob_snap.aggro_radius,
            l2_hot_world_core::FESTIVAL_SWARM_AGGRO_RANGE as f32
        );
        assert_ne!(mob_snap.flags & FLAG_FESTIVAL_SWARM, 0);
    }

    #[test]
    fn ssq_festival_acolyte_exposes_quest_link_for_q635() {
        let (_tmp, rt, conn_id, char_id) = setup_ssq_runtime("q635_acolyte", 8127, "Festival Guide");
        let mut state = rt.state.lock().unwrap();
        let mut out = Vec::new();
        assert!(seven_signs_npc_talk(
            &rt.world_data,
            &rt.store,
            &mut state,
            conn_id,
            100,
            8127,
            "Festival Guide",
            &mut out,
        ));
        let talk_html = html_of(&out);
        assert!(
            talk_html.contains(r#"<a action="bypass -h html 8127-quest">Quest</a>"#),
            "festival acolyte dialog must expose Quest link for Q635: {talk_html}"
        );

        // Negative control: without a Fragment of Dimension (7079), Q635 refuses passage.
        out.clear();
        rt.on_html_link(&mut state, conn_id, "html 8127-quest", &mut out);
        let q_no_frag = html_of(&out);
        assert!(
            q_no_frag.contains("Fragment of Dimension"),
            "Quest bypass should route into Q635 even without fragment: {q_no_frag}"
        );
        assert!(!q_no_frag.contains("bypass -h quest 635 passage"));

        // Positive control: with Fragment of Dimension (7079), Quest bypass offers Q635 passage.
        give_item(&rt, char_id, 7079, 1);
        out.clear();
        rt.on_html_link(&mut state, conn_id, "html 8127-quest", &mut out);
        let q_ok = html_of(&out);
        assert!(
            q_ok.contains("bypass -h quest 635 passage"),
            "Quest bypass should offer Q635 passage link with fragment held: {q_ok}"
        );
    }

    #[test]
    fn ssq_status_page4_and_default_max_contribution_controls() {
        // Default cap check: 1,000,000 points per cycle; enforce positive & negative controls.
        let cfg = SevenSignsConfig::default();
        assert_eq!(cfg.max_contribution, 1_000_000);
        let ok = ssq_core::evaluate_stone_exchange(
            SSQ_COMPETE,
            0,
            SIDE_DAWN,
            SIDE_DAWN,
            ssq_core::SEAL_AVARICE,
            0,
            "contribute",
            ssq_core::SEAL_STONE_RED,
            100_000,
            0,
            0,
            0,
            cfg.max_contribution,
        );
        assert!(ok.is_ok(), "100,000 red stones = 1,000,000 pts must be accepted");
        let over = ssq_core::evaluate_stone_exchange(
            SSQ_COMPETE,
            0,
            SIDE_DAWN,
            SIDE_DAWN,
            ssq_core::SEAL_AVARICE,
            0,
            "contribute",
            ssq_core::SEAL_STONE_RED,
            1,
            cfg.max_contribution,
            cfg.max_contribution,
            0,
            cfg.max_contribution,
        );
        assert_eq!(over.unwrap_err(), "contribution_limit");

        let parse_page4 = |pkt: &[u8]| -> (u8, u8, u8, [(u8, u8, u16); 3]) {
            let mut r = PacketReader::new(pkt);
            assert_eq!(r.opcode(), Some(0xf5));
            let page = r.read_c().unwrap();
            let period = r.read_c().unwrap();
            let winner = r.read_c().unwrap();
            let count = r.read_c().unwrap();
            assert_eq!(count, 3);
            let mut seals = [(0u8, 0u8, 0u16); 3];
            for entry in &mut seals {
                let sid = r.read_c().unwrap();
                let owner = r.read_c().unwrap();
                let msg = r.read_h().unwrap() as u16;
                assert_eq!(r.read_h().unwrap(), 0);
                *entry = (sid, owner, msg);
            }
            (page, period, winner, seals)
        };

        // Positive control during SSQ_COMPETE: live standings project winner & seal messages.
        let mut st = competing_state();
        st.owners = [0, SIDE_DUSK, 0, SIDE_DUSK];
        // Dusk voters: seal 1 -> 1/10 (10%, retain -> 1289), seal 2 -> 4/10 (40%, claim -> 1290),
        // seal 3 -> 0/10 (0%, lost -> 1291); Dawn voter gives fewer points so Dusk leads.
        for id in 1..=10 {
            let seal = match id {
                1 => ssq_core::SEAL_AVARICE,
                2..=5 => ssq_core::SEAL_GNOSIS,
                _ => 0,
            };
            st.players.insert(
                id,
                SsqPlayer {
                    side: SIDE_DUSK,
                    seal,
                    contribution: 100,
                    ..SsqPlayer::default()
                },
            );
        }
        st.players.insert(
            99,
            SsqPlayer {
                side: SIDE_DAWN,
                seal: ssq_core::SEAL_STRIFE,
                contribution: 50,
                ..SsqPlayer::default()
            },
        );
        let (page, period, winner, seals) = parse_page4(&st.status_packet(0, 4, 0));
        assert_eq!((page, period, winner), (4, SSQ_COMPETE, SIDE_DUSK));
        assert_eq!(seals[0], (1, SIDE_DUSK, 1289)); // retained (>= 10%)
        assert_eq!(seals[1], (2, SIDE_DUSK, 1290)); // claimed (>= 35%)
        assert_eq!(seals[2], (3, 0, 1291)); // lost (< 10%)

        // Negative control during SSQ_COMPETE: claim under 35% returns 1292 with owner 0.
        st.owners = [0, 0, 0, 0];
        st.players.get_mut(&2).unwrap().seal = 0; // seal 2 drops to 3/10 (30% < 35%)
        let (_, _, winner2, seals2) = parse_page4(&st.status_packet(0, 4, 0));
        assert_eq!(winner2, SIDE_DUSK);
        assert_eq!(seals2[1], (2, 0, 1292));

        // Negative control during SSQ_PREPARE: winner and outcome owners are gated to 0
        // (even when prior-cycle owners are non-zero) and all messages are 1294.
        st.owners = [0, SIDE_DUSK, SIDE_DAWN, SIDE_DUSK];
        st.period = SSQ_PREPARE;
        let (_, p_prep, w_prep, s_prep) = parse_page4(&st.status_packet(0, 4, 0));
        assert_eq!((p_prep, w_prep), (SSQ_PREPARE, 0));
        assert_eq!(s_prep, [(1, 0, 1294), (2, 0, 1294), (3, 0, 1294)]);

        // Decided periods (SSQ_RESULTS / SSQ_VALIDATE) report stored winner/owners vs previous_owners.
        st.period = SSQ_VALIDATE;
        st.winner = SIDE_DAWN;
        st.previous_owners = Some([0, SIDE_DAWN, 0, SIDE_DAWN]);
        st.owners = [0, SIDE_DAWN, SIDE_DAWN, 0];
        let (_, p_val, w_val, s_val) = parse_page4(&st.status_packet(0, 4, 0));
        assert_eq!((p_val, w_val), (SSQ_VALIDATE, SIDE_DAWN));
        assert_eq!(s_val, [(1, SIDE_DAWN, 1289), (2, SIDE_DAWN, 1290), (3, 0, 1291)]);
    }

    #[test]
    fn advance_lowered_phase_minutes_preserves_festival_prizes_and_cycle_side_effects() {
        let mut cfg = SevenSignsConfig::default();
        cfg.phase_minutes = 5;
        cfg.change_hour = 18;

        for prev_next in [120 * 60_000_i64, 7 * 86_400_000_i64] {
            // SSQ_PREPARE with skewed/lowered next_ms must still run the SSQ_COMPETE
            // payout + cleanup hook instead of collapsing PREPARE -> RESULTS in one step.
            let mut st = SevenSignsState {
                initialized: true,
                cycle: 1,
                period: SSQ_PREPARE,
                start_ms: 0,
                next_ms: prev_next,
                ..SevenSignsState::default()
            };
            st.players.insert(
                42,
                SsqPlayer {
                    side: SIDE_DAWN,
                    seal: 1,
                    contribution: 100,
                    ..SsqPlayer::default()
                },
            );
            st.festival_scores.insert(
                (0, SIDE_DAWN),
                FestivalScoreEntry {
                    score: 10,
                    members: vec![42],
                },
            );
            st.festival_pots.insert(0, 60_000);
            st.festival_mob_tags.insert(
                999,
                ssq_core::FestivalTag {
                    key: "2-0".to_string(),
                    start: 0,
                    delay: 0,
                    offerings: 1,
                    counted: false,
                    respawn: None,
                },
            );
            st.advance(&cfg, prev_next);
            // Because `prev_next` (120m / 7d) exceeds multiple 5m phases, `advance`
            // runs multiple single-step transitions until `next_ms > prev_next`;
            // the critical invariant is that Cycle 1's SSQ_COMPETE -> SSQ_RESULTS
            // hook ran (recording the prize batch, clearing mob tags, and leaving
            // `bonus == 0` so player 42 is not carried over).
            assert!(st.cycle >= 2);
            assert!(st.festival_mob_tags.is_empty());
            assert_eq!(st.pending_prize_batches.len(), 1);
            assert_eq!(st.pending_prize_batches[0].0, 1);
            assert_eq!(st.pending_prize_batches[0].1, vec![(0, vec![(42, 60_000)])]);
            assert!(!st.players.contains_key(&42));

            // SSQ_RESULTS with skewed/lowered next_ms must still run the SSQ_VALIDATE
            // cycle-reset hook (cycle bump, score/pot clear, carry_over_unclaimed_players).
            let mut st_res = SevenSignsState {
                initialized: true,
                cycle: 1,
                period: SSQ_RESULTS,
                start_ms: 0,
                next_ms: prev_next,
                winner: SIDE_DAWN,
                owners: [0, SIDE_DAWN, 0, 0],
                previous_owners: Some([0; 4]),
                db_hydrated: true,
                ..SevenSignsState::default()
            };
            st_res.players.insert(
                7,
                SsqPlayer {
                    side: SIDE_DAWN,
                    seal: 1,
                    credit: 500,
                    ..SsqPlayer::default()
                },
            );
            st_res.players.insert(
                8,
                SsqPlayer {
                    side: SIDE_DUSK,
                    seal: 2,
                    ..SsqPlayer::default()
                },
            );
            st_res.festival_scores.insert(
                (0, SIDE_DAWN),
                FestivalScoreEntry {
                    score: 10,
                    members: vec![7],
                },
            );
            st_res.festival_pots.insert(0, 60_000);
            st_res.advance(&cfg, prev_next);
            assert!(st_res.cycle >= 2);
            assert!(st_res.festival_scores.is_empty());
            assert!(st_res.festival_pots.is_empty());
            assert!(!st_res.db_hydrated);
            assert!(st_res.players.contains_key(&7));
            assert!(!st_res.players.contains_key(&8));
        }
    }

    #[test]
    fn ssq_full_reboot_persistence_restores_state_players_and_cycle_rollover() {
        // Fresh DB negative control: hydrate leaves initialized=false and empty state.
        let fresh_tmp = LocalTempDir::new("reboot-fresh");
        let fresh_db = fresh_tmp.path.join("world.sqlite");
        let (fresh_store, _) = WorldStore::open(&fresh_db).unwrap();
        let fresh_store = Arc::new(Mutex::new(fresh_store));
        let mut fresh_ssq = SevenSignsState::default();
        fresh_ssq.hydrate_from_store(&fresh_store);
        assert!(!fresh_ssq.initialized);
        assert!(fresh_ssq.db_hydrated);
        assert_eq!(fresh_ssq.cycle, 0);
        assert!(fresh_ssq.players.is_empty());
        let mut cfg = SevenSignsConfig::default();
        cfg.enabled = true;
        cfg.phase_minutes = 60;
        cfg.change_hour = 18;
        fresh_ssq.initialize_and_persist(&cfg, 1_700_000_000_000, &fresh_store);
        assert!(fresh_ssq.initialized);
        assert_eq!(fresh_ssq.cycle, 1);
        assert_eq!(fresh_ssq.period, SSQ_PREPARE);
        let saved_fresh = fresh_store
            .lock()
            .unwrap()
            .load_seven_signs_state()
            .unwrap()
            .expect("initial state persisted");
        assert_eq!(saved_fresh.cycle, 1);
        assert_eq!(saved_fresh.period, SSQ_PREPARE);
        assert_eq!(saved_fresh.start_ms, 1_700_000_000_000);

        // Full reboot scenario: join, contribute, advance across Results/Validate/next cycle.
        let (tmp, rt, conn_id, char_a) = setup_ssq_runtime("reboot", 8078, "Priest of Dawn");
        let db_path = tmp.path.join("world.sqlite");
        let char_b = rt
            .store
            .lock()
            .unwrap()
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "SsqHeroB".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 21,
                hp: 200.0,
                max_hp: 200.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 50.0,
                max_cp: 50.0,
                loc_x: 83400,
                loc_y: 147943,
                loc_z: -3404,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap()
            .id;
        give_item(&rt, char_a, ssq_core::SEAL_STONE_BLUE, 5);
        let (expected_cycle, expected_period, expected_start, expected_next) = {
            let mut state = rt.state.lock().unwrap();
            state.sim.config.seven_signs.phase_minutes = 60;
            state.sim.config.seven_signs.change_hour = 18;
            let mut out = Vec::new();
            seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "join", "1"], &mut out);
            assert_eq!(state.sim.seven_signs.players[&char_a].side, SIDE_DAWN);
            out.clear();
            seven_signs_bypass(
                &rt,
                &mut state,
                conn_id,
                &["seven-signs", "contribute", "6360", "5"],
                &mut out,
            );
            assert_eq!(state.sim.seven_signs.players[&char_a].contribution, 15);
            register_actor_cabal(
                &mut state.sim.seven_signs,
                &cfg,
                char_b,
                SIDE_DUSK,
                ssq_core::SEAL_GNOSIS,
                1,
                false,
                false,
                true,
                0,
            )
            .unwrap();
            assert!(state
                .sim
                .seven_signs
                .persist_player(&rt.store, char_b, state.epoch_now_ms()));
            (
                state.sim.seven_signs.cycle,
                state.sim.seven_signs.period,
                state.sim.seven_signs.start_ms,
                state.sim.seven_signs.next_ms,
            )
        };
        drop(rt);

        // Reboot #1: reopen SQLite and hydrate into a brand-new SevenSignsState.
        let (store1, _) = WorldStore::open(&db_path).unwrap();
        let store1 = Arc::new(Mutex::new(store1));
        let mut ssq1 = SevenSignsState::default();
        ssq1.hydrate_from_store(&store1);
        assert!(ssq1.initialized);
        assert!(ssq1.db_hydrated);
        assert_eq!(ssq1.cycle, expected_cycle);
        assert_eq!(ssq1.period, expected_period);
        assert_eq!(ssq1.start_ms, expected_start);
        assert_eq!(ssq1.next_ms, expected_next);
        assert_eq!(
            ssq1.players.get(&char_a),
            Some(&SsqPlayer {
                side: SIDE_DAWN,
                seal: ssq_core::SEAL_AVARICE,
                contribution: 15,
                count: 5,
                credit: 15,
                bonus: 0,
            })
        );
        assert_eq!(
            ssq1.players.get(&char_b),
            Some(&SsqPlayer {
                side: SIDE_DUSK,
                seal: ssq_core::SEAL_GNOSIS,
                contribution: 0,
                count: 0,
                credit: 0,
                bonus: 0,
            })
        );

        // Advance Competition -> Results -> Seal Validation and persist each transition.
        let results_at = ssq1.next_ms;
        assert!(ssq1.advance_and_persist(&cfg, results_at, &store1));
        assert_eq!(ssq1.period, SSQ_RESULTS);
        assert_eq!(ssq1.winner, SIDE_DAWN);
        assert_eq!(ssq1.owners, [0, SIDE_DAWN, 0, 0]);
        assert_eq!(ssq1.previous_owners, Some([0, 0, 0, 0]));
        let results_next = ssq1.next_ms;
        assert!(ssq1.advance_and_persist(&cfg, results_next, &store1));
        assert_eq!(ssq1.period, SSQ_VALIDATE);
        let expected_validate_next = ssq1.next_ms;
        drop(store1);

        // Reboot #2: verify Seal Validation state, winner, seal ownership, and players survive.
        let (store2, _) = WorldStore::open(&db_path).unwrap();
        let store2 = Arc::new(Mutex::new(store2));
        let mut ssq2 = SevenSignsState::default();
        ssq2.hydrate_from_store(&store2);
        assert_eq!(ssq2.cycle, 1);
        assert_eq!(ssq2.period, SSQ_VALIDATE);
        assert_eq!(ssq2.winner, SIDE_DAWN);
        assert_eq!(ssq2.owners, [0, SIDE_DAWN, 0, 0]);
        assert_eq!(ssq2.previous_owners, Some([0, 0, 0, 0]));
        assert_eq!(ssq2.next_ms, expected_validate_next);
        assert_eq!(ssq2.players.len(), 2);

        // Advance Seal Validation -> Cycle 2 Preparation: old-cycle rows pruned, unclaimed kept.
        assert!(ssq2.advance_and_persist(&cfg, expected_validate_next, &store2));
        assert_eq!(ssq2.cycle, 2);
        assert_eq!(ssq2.period, SSQ_PREPARE);
        assert_eq!(ssq2.winner, 0);
        assert_eq!(ssq2.previous_owners, None);
        assert_eq!(ssq2.owners, [0, SIDE_DAWN, 0, 0]);
        assert!(ssq2.db_hydrated);
        assert!(store2.lock().unwrap().load_seven_signs_players(1).unwrap().is_empty());
        drop(store2);

        // Reboot #3: fresh SevenSignsState matches Cycle 2 with only carried-over char_a.
        let (store3, _) = WorldStore::open(&db_path).unwrap();
        let store3 = Arc::new(Mutex::new(store3));
        let mut ssq3 = SevenSignsState::default();
        ssq3.hydrate_from_store(&store3);
        assert_eq!(ssq3.cycle, 2);
        assert_eq!(ssq3.period, SSQ_PREPARE);
        assert_eq!(ssq3.winner, 0);
        assert_eq!(ssq3.owners, [0, SIDE_DAWN, 0, 0]);
        assert_eq!(ssq3.previous_owners, None);
        assert_eq!(ssq3.players.len(), 1);
        assert_eq!(
            ssq3.players.get(&char_a),
            Some(&SsqPlayer {
                side: 0,
                seal: 0,
                contribution: 0,
                count: 5,
                credit: 15,
                bonus: 0,
            })
        );
        assert!(!ssq3.players.contains_key(&char_b));

        // Un-hydrated initialize_and_persist must never clobber existing Cycle 2 state.
        let mut unhydrated = SevenSignsState::default();
        unhydrated.initialize_and_persist(&cfg, expected_validate_next + 5_000, &store3);
        assert!(!unhydrated.initialized);
        let still_c2 = store3
            .lock()
            .unwrap()
            .load_seven_signs_state()
            .unwrap()
            .expect("Cycle 2 state preserved");
        assert_eq!(still_c2.cycle, 2);
        assert_eq!(still_c2.period, SSQ_PREPARE);

        // state_dirty forces retry persistence even when no period field changed.
        ssq3.state_dirty = true;
        let retry_ts = expected_validate_next + 12_345;
        assert!(ssq3.advance_and_persist(&cfg, retry_ts, &store3));
        assert!(!ssq3.state_dirty);
        let retried = store3
            .lock()
            .unwrap()
            .load_seven_signs_state()
            .unwrap()
            .expect("retried state row");
        assert_eq!(retried.updated_at, retry_ts);
    }
}
