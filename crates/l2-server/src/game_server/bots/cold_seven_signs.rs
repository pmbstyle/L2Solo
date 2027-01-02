//! Layer 2 autonomous Seven Signs participation (cabal registration and seal
//! stone contribution during quest-event / competition periods).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use l2_siege_core::seven_signs::{
    self as ssq_core, SEAL_STONE_BLUE, SEAL_STONE_GREEN, SEAL_STONE_RED, SIDE_DAWN, SIDE_DUSK,
    SSQ_COMPETE,
};

use crate::data_loader::LoadedWorldData;
use crate::game_server::seven_signs::{
    contribute_seal_stones, held_unequipped_amount, register_actor_cabal, ssq_class_rank,
    ContributeError, SevenSignsState,
};
use crate::game_server::siege::CastleState;
use crate::game_server::simulation::SimulationConfig;
use crate::persistence::WorldStore;

use super::living_world::{is_seated_bot, BotState};

/// Default cadence between cold-bot Seven Signs review passes (ms).
pub(super) const COLD_SEVEN_SIGNS_REVIEW_INTERVAL_MS: i64 = 180_000;
/// Default maximum number of eligible cold bots processed per review pass.
pub(super) const COLD_SEVEN_SIGNS_MAX_PER_REVIEW: usize = 32;

const SEAL_STONE_IDS: [u32; 3] = [SEAL_STONE_BLUE, SEAL_STONE_GREEN, SEAL_STONE_RED];

/// Structured event recorded for each autonomous Seven Signs action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ColdSevenSignsEventKind {
    Registered {
        side: u8,
        seal: u8,
        fee_adena: i64,
        used_certificate: bool,
    },
    Contributed {
        side: u8,
        stone_id: u32,
        count: i64,
        points_added: i64,
        contribution_after: i64,
    },
}

/// One event emitted by [`tick_cold_seven_signs`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ColdSevenSignsEvent {
    pub bot_id: i64,
    pub bot_name: String,
    pub kind: ColdSevenSignsEventKind,
}

/// Summary returned by [`tick_cold_seven_signs`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ColdSevenSignsSummary {
    pub next_cursor: usize,
    pub scanned: usize,
    pub eligible: usize,
    pub registered: usize,
    pub contributed_bots: usize,
    pub contributed_stones: i64,
    pub contributed_points: i64,
    pub fee_adena_spent: i64,
    pub certificates_spent: usize,
    pub skipped_ineligible: usize,
    pub skipped_insufficient_fee: usize,
    pub skipped_no_stones: usize,
    pub skipped_cap: usize,
    pub skipped_rule: usize,
    pub skipped_store: usize,
    pub events: Vec<ColdSevenSignsEvent>,
}

/// Returns true when a cold bot may autonomously register or contribute seal stones.
#[inline]
pub(super) fn is_bot_seven_signs_eligible(bot: &BotState) -> bool {
    bot.phase == "cold"
        && !bot.dead
        && bot.activity != "dead"
        && !is_seated_bot(bot)
        && bot.activity != "crafting"
        && bot.activity != "party_companion"
        && bot.activity != "olympiad"
        && !matches!(bot.activity.as_str(), "siege" | "siege_defend")
        && bot.observing_raid.is_none()
}

fn deterministic_mix(id: i64, cycle: i32) -> u64 {
    let mut z = (id as u64).wrapping_add((cycle as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn choose_bot_cabal_and_seal(
    bot_id: i64,
    cycle: i32,
    castle_rules: bool,
    is_castle_owner: bool,
    dusk_count: usize,
    dawn_count: usize,
) -> (u8, u8) {
    let hash = deterministic_mix(bot_id, cycle);
    let side = if castle_rules && is_castle_owner {
        SIDE_DAWN
    } else if dusk_count < dawn_count {
        SIDE_DUSK
    } else if dawn_count < dusk_count {
        SIDE_DAWN
    } else if (hash & 1) == 0 {
        SIDE_DUSK
    } else {
        SIDE_DAWN
    };
    let seal = ((hash >> 8) % 3) as u8 + 1;
    (side, seal)
}

fn is_bot_in_castle_clan_or_ally(
    store: &Arc<Mutex<WorldStore>>,
    castles: &[CastleState],
    clan_ally_cache: &mut HashMap<i64, i64>,
    bot_clan_id: i64,
    rank: i32,
) -> bool {
    if bot_clan_id <= 0 {
        return false;
    }
    let owned_clans: Vec<i64> = castles
        .iter()
        .filter_map(|c| c.owner_clan_id.filter(|&id| id > 0))
        .collect();
    if owned_clans.is_empty() {
        return false;
    }
    let mut lookup_ally = |clan_id: i64| -> Option<i64> {
        if let Some(&ally_id) = clan_ally_cache.get(&clan_id) {
            return Some(ally_id);
        }
        let Ok(st) = store.lock() else {
            return None;
        };
        let ally_id = st.clan_by_id(clan_id).map_or(0, |c| c.ally_id);
        clan_ally_cache.insert(clan_id, ally_id);
        Some(ally_id)
    };
    let Some(actor_ally_id) = lookup_ally(bot_clan_id) else {
        return false;
    };
    for owner_clan_id in owned_clans {
        let Some(owner_ally_id) = lookup_ally(owner_clan_id) else {
            return false;
        };
        let (is_castle, _) = ssq_core::check_castle_clan_alliance_eligibility(
            owner_clan_id,
            owner_ally_id,
            bot_clan_id,
            actor_ally_id,
            rank,
        );
        if is_castle {
            return true;
        }
    }
    false
}

/// Runs one bounded autonomous Seven Signs review pass over cold bots.
///
/// Strictly gated on `config.bot_population.enabled`, `config.seven_signs.enabled`,
/// `config.seven_signs.bot_participation`, and `seven_signs.period == SSQ_COMPETE`.
/// Registration delegates to [`register_actor_cabal`] (enforcing Dawn fee, Dawn
/// certificate, castle-owner alignment, and no mid-cycle cabal switching), and seal
/// stone contribution delegates to [`contribute_seal_stones`] over real SQLite
/// inventory only (zero item or Adena minting).
#[allow(clippy::too_many_arguments)]
pub(super) fn tick_cold_seven_signs(
    world_data: &LoadedWorldData,
    config: &SimulationConfig,
    store: &Arc<Mutex<WorldStore>>,
    bots: &mut [BotState],
    castles: &[CastleState],
    seven_signs: &mut SevenSignsState,
    cursor: usize,
    max_bots_per_review: usize,
    now_ms: i64,
) -> ColdSevenSignsSummary {
    let mut summary = ColdSevenSignsSummary {
        next_cursor: cursor,
        ..ColdSevenSignsSummary::default()
    };
    if !config.bot_population.enabled
        || !config.seven_signs.enabled
        || !config.seven_signs.bot_participation
        || seven_signs.period != SSQ_COMPETE
        || bots.is_empty()
        || max_bots_per_review == 0
    {
        return summary;
    }

    let n = bots.len();
    let start = cursor % n;
    let mut scanned = 0usize;
    let mut eligible_indices = Vec::new();
    while scanned < n && eligible_indices.len() < max_bots_per_review {
        let idx = (start + scanned) % n;
        scanned += 1;
        if !is_bot_seven_signs_eligible(&bots[idx]) {
            summary.skipped_ineligible += 1;
            continue;
        }
        eligible_indices.push(idx);
    }
    summary.scanned = scanned;
    summary.eligible = eligible_indices.len();
    summary.next_cursor = (start + scanned) % n;
    if eligible_indices.is_empty() {
        return summary;
    }

    let mut dusk_count = seven_signs
        .players
        .values()
        .filter(|p| p.side == SIDE_DUSK)
        .count();
    let mut dawn_count = seven_signs
        .players
        .values()
        .filter(|p| p.side == SIDE_DAWN)
        .count();
    let mut clan_ally_cache: HashMap<i64, i64> = HashMap::new();

    for idx in eligible_indices {
        let (bot_id, bot_name, bot_class_id, bot_clan_id) = {
            let bot = &bots[idx];
            (bot.id, bot.name.clone(), bot.class_id, bot.clan_id)
        };
        let (has_dawn_cert, held_stones) = {
            let Ok(mut st) = store.lock() else {
                summary.skipped_store += 1;
                break;
            };
            // Reconcile any stray items(57) into bot_life_state.adena before checking
            // Dawn fees so canonical cold-bot wallets are never misread or wiped.
            match st.reconcile_bot_items_adena_to_life_atomic(bot_id, now_ms) {
                Ok(Some((_, drained))) if drained > 0 => {
                    bots[idx].adena = bots[idx].adena.saturating_add(drained);
                }
                Ok(_) => {}
                Err(err) => {
                    eprintln!(
                        "[cold-seven-signs] failed to reconcile Adena for bot {bot_id}: {err}"
                    );
                    summary.skipped_store += 1;
                    continue;
                }
            }
            let Some(ch) = st.character_by_id(bot_id) else {
                summary.skipped_ineligible += 1;
                continue;
            };
            (
                held_unequipped_amount(&ch.items, ssq_core::DAWN_CERTIFICATE) > 0,
                [
                    held_unequipped_amount(&ch.items, SEAL_STONE_BLUE),
                    held_unequipped_amount(&ch.items, SEAL_STONE_GREEN),
                    held_unequipped_amount(&ch.items, SEAL_STONE_RED),
                ],
            )
        };

        let existing_side = seven_signs.players.get(&bot_id).map_or(0, |p| p.side);
        let bot_side = if existing_side == 0 {
            let rank = ssq_class_rank(bot_class_id);
            let is_castle_owner = is_bot_in_castle_clan_or_ally(
                store,
                castles,
                &mut clan_ally_cache,
                bot_clan_id,
                rank,
            );
            let (target_side, target_seal) = choose_bot_cabal_and_seal(
                bot_id,
                seven_signs.cycle,
                config.seven_signs.castle_rules,
                is_castle_owner,
                dusk_count,
                dawn_count,
            );
            let prev_entry = seven_signs.players.get(&bot_id).cloned();
            let join_out = match register_actor_cabal(
                seven_signs,
                &config.seven_signs,
                bot_id,
                target_side,
                target_seal,
                rank,
                is_castle_owner,
                has_dawn_cert,
                bots[idx].adena >= config.seven_signs.dawn_fee,
                config.seven_signs.dawn_fee,
            ) {
                Ok(out) => out,
                Err("insufficient_adena") => {
                    summary.skipped_insufficient_fee += 1;
                    continue;
                }
                Err(_) => {
                    summary.skipped_rule += 1;
                    continue;
                }
            };
            let mut fee_adena = 0i64;
            let mut used_certificate = false;
            let restore_player = |seven_signs: &mut SevenSignsState| match &prev_entry {
                Some(prev) => {
                    seven_signs.players.insert(bot_id, prev.clone());
                }
                None => {
                    seven_signs.players.remove(&bot_id);
                }
            };
            if !join_out.take.is_empty() {
                let staged_fee = join_out
                    .take
                    .iter()
                    .filter(|&&(item_id, _)| item_id == ssq_core::ADENA)
                    .fold(0i64, |acc, &(_, amt)| acc.saturating_add(amt.max(0)));
                let Some(player_row) = seven_signs.player_row_for(bot_id, now_ms) else {
                    summary.skipped_store += 1;
                    restore_player(seven_signs);
                    continue;
                };
                let commit_res: Result<(), &'static str> = match store.lock() {
                    Ok(mut st) => {
                        let mut did_stage_adena = false;
                        if staged_fee > 0 {
                            match st.transfer_bot_adena_to_items_atomic(
                                bot_id,
                                staged_fee,
                                Some(bots[idx].adena),
                                now_ms,
                            ) {
                                Ok(Some(post_adena)) => {
                                    bots[idx].adena = post_adena;
                                    did_stage_adena = true;
                                }
                                Ok(None) => {
                                    // `transfer_bot_adena_to_items_atomic` returns `Ok(None)` only
                                    // when the bot row is missing, phase flipped to "hot", or an
                                    // active afk_trade_shops row exists (not fee shortfall).
                                    summary.skipped_ineligible += 1;
                                }
                                Err(err) => {
                                    eprintln!(
                                        "[cold-seven-signs] failed to stage Dawn fee for bot {bot_id}: {err}"
                                    );
                                    summary.skipped_store += 1;
                                    restore_player(seven_signs);
                                    continue;
                                }
                            }
                        }
                        if staged_fee > 0 && !did_stage_adena {
                            Err("ineligible")
                        } else if let Err(err) = st.exchange_items_and_upsert_seven_signs_player(
                            bot_id,
                            &join_out.take,
                            &[],
                            &player_row,
                        ) {
                            eprintln!(
                                "[cold-seven-signs] failed to atomically debit join items and persist registration for bot {bot_id}: {err}"
                            );
                            if did_stage_adena {
                                match st.reconcile_bot_items_adena_to_life_atomic(bot_id, now_ms) {
                                    Ok(Some((restored_adena, _))) => {
                                        bots[idx].adena = restored_adena;
                                    }
                                    Ok(None) => {}
                                    Err(rerr) => {
                                        eprintln!(
                                            "[cold-seven-signs] rollback reconcile failed for bot {bot_id}: {rerr}"
                                        );
                                    }
                                }
                            }
                            Err("store")
                        } else {
                            Ok(())
                        }
                    }
                    Err(_) => Err("store"),
                };
                if let Err(kind) = commit_res {
                    restore_player(seven_signs);
                    if kind == "store" {
                        summary.skipped_store += 1;
                    }
                    continue;
                }
                for &(item_id, amount) in &join_out.take {
                    if item_id == ssq_core::ADENA {
                        fee_adena = fee_adena.saturating_add(amount);
                    } else if item_id == ssq_core::DAWN_CERTIFICATE {
                        used_certificate = true;
                        summary.certificates_spent = summary
                            .certificates_spent
                            .saturating_add(usize::try_from(amount.max(0)).unwrap_or(0));
                    }
                }
                if fee_adena > 0 {
                    summary.fee_adena_spent = summary.fee_adena_spent.saturating_add(fee_adena);
                }
            } else if !seven_signs.persist_player(store, bot_id, now_ms) {
                summary.skipped_store += 1;
                restore_player(seven_signs);
                continue;
            }
            if join_out.side == SIDE_DUSK {
                dusk_count += 1;
            } else if join_out.side == SIDE_DAWN {
                dawn_count += 1;
            }
            summary.registered += 1;
            summary.events.push(ColdSevenSignsEvent {
                bot_id,
                bot_name: bot_name.clone(),
                kind: ColdSevenSignsEventKind::Registered {
                    side: join_out.side,
                    seal: join_out.seal,
                    fee_adena,
                    used_certificate,
                },
            });
            join_out.side
        } else {
            existing_side
        };

        if !matches!(bot_side, SIDE_DUSK | SIDE_DAWN) {
            continue;
        }
        if held_stones.iter().all(|&amt| amt <= 0) {
            summary.skipped_no_stones += 1;
            continue;
        }

        let mut bot_contributed = false;
        let mut hit_cap = false;
        for (&stone_id, &held) in SEAL_STONE_IDS.iter().zip(held_stones.iter()) {
            if held <= 0 {
                continue;
            }
            match contribute_seal_stones(
                world_data,
                store,
                seven_signs,
                &config.seven_signs,
                bot_id,
                bot_side,
                stone_id,
                None,
            ) {
                Ok(res) => {
                    bot_contributed = true;
                    summary.contributed_stones =
                        summary.contributed_stones.saturating_add(res.count);
                    summary.contributed_points =
                        summary.contributed_points.saturating_add(res.points_added);
                    summary.events.push(ColdSevenSignsEvent {
                        bot_id,
                        bot_name: bot_name.clone(),
                        kind: ColdSevenSignsEventKind::Contributed {
                            side: bot_side,
                            stone_id: res.stone_id,
                            count: res.count,
                            points_added: res.points_added,
                            contribution_after: res.contribution_after,
                        },
                    });
                }
                Err(ContributeError::Rule("contribution_limit")) => {
                    hit_cap = true;
                    break;
                }
                Err(ContributeError::InsufficientStones) => {}
                Err(ContributeError::StoreUnavailable | ContributeError::CommitFailed) => {
                    summary.skipped_store += 1;
                    break;
                }
                Err(ContributeError::Rule(_)) => {
                    summary.skipped_rule += 1;
                    break;
                }
            }
        }
        if bot_contributed {
            summary.contributed_bots += 1;
        } else if hit_cap {
            summary.skipped_cap += 1;
        }
    }

    summary
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::OnceLock;

    use l2_siege_core::seven_signs::{SSQ_PREPARE, SSQ_RESULTS, SSQ_VALIDATE};

    use crate::game_server::bots::living_world::AfkBotShop;
    use crate::game_server::seven_signs::SsqPlayer;
    use crate::persistence::AddItemSpec;

    static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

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
            Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load world data"))
        }))
    }

    fn test_env(label: &str) -> TestEnv {
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "l2_cold_ssq_{label}_{}_{}",
            std::process::id(),
            seq
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let world = shared_world();
        let (mut store, _) = WorldStore::open(&dir.join("world.sqlite")).expect("open store");
        store.set_world_data(Arc::clone(&world));
        TestEnv {
            dir,
            world,
            store: Arc::new(Mutex::new(store)),
        }
    }

    fn enabled_config() -> SimulationConfig {
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = true;
        cfg.seven_signs.enabled = true;
        cfg.seven_signs.bot_participation = true;
        cfg.seven_signs.castle_rules = true;
        cfg.seven_signs.dawn_fee = 50_000;
        cfg.seven_signs.max_contribution = 1_000_000;
        cfg
    }

    fn competing_state(cycle: i32) -> SevenSignsState {
        SevenSignsState {
            initialized: true,
            db_hydrated: true,
            cycle,
            period: SSQ_COMPETE,
            start_ms: 0,
            next_ms: 3_600_000,
            winner: 0,
            owners: [0; 4],
            previous_owners: None,
            players: HashMap::new(),
            ..SevenSignsState::default()
        }
    }

    fn make_castle(id: u32, owner_clan_id: Option<i64>) -> CastleState {
        CastleState {
            id,
            name: "Giran".to_string(),
            starts_at: 0,
            ends_at: 7_200_000,
            active: false,
            owner_clan_id,
            attacker_clan_id: None,
            tax_percent: 10,
            treasury: 0,
            registrations: Vec::new(),
            score: 0.0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            interval_ms: 86_400_000,
            lead_ms: 3_600_000,
            duration_ms: 7_200_000,
            route: None,
            route_requested: false,
        }
    }

    fn give_item(env: &TestEnv, char_id: i64, self_id: u32, amount: i64) {
        let (name, stackable) = env
            .world
            .item_wire
            .get(&self_id)
            .map(|w| (w.name.clone(), w.stackable))
            .unwrap_or_else(|| (format!("Item {self_id}"), true));
        let mut st = env.store.lock().expect("lock store");
        st.add_item(
            char_id,
            AddItemSpec {
                self_id,
                name,
                amount,
                enchant: 0,
                slot: 0,
                stackable,
            },
        )
        .expect("add item");
    }

    fn item_count(env: &TestEnv, char_id: i64, self_id: u32) -> i64 {
        let st = env.store.lock().expect("lock store");
        st.character_by_id(char_id)
            .map_or(0, |ch| held_unequipped_amount(&ch.items, self_id))
    }

    fn spawn_bot(
        env: &TestEnv,
        name: &str,
        class_id: u32,
        level: i32,
        adena: i64,
        phase: &str,
        activity: &str,
    ) -> BotState {
        let id = {
            let mut st = env.store.lock().expect("lock store");
            st.create_bot_character(
                &format!("bot_{name}"),
                name,
                0,
                0,
                class_id as i32,
                level,
                (0, 0, 0),
                100.0,
                100.0,
                100.0,
                100.0,
            )
            .expect("create bot")
        };
        {
            let mut st = env.store.lock().expect("lock store");
            st.upsert_bot_life_states(&[crate::persistence::BotLifeRow {
                character_id: id,
                account_name: format!("bot_{name}"),
                character_name: name.to_string(),
                level,
                class_id: class_id as i32,
                pvp: 0,
                exp: 0,
                sp: 0,
                adena,
                home_region: Some("human".to_string()),
                current_region: Some("human".to_string()),
                spot_id: Some("test".to_string()),
                activity: activity.to_string(),
                phase: phase.to_string(),
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                hp: 100.0,
                max_hp: 100.0,
                mp: 100.0,
                max_mp: 100.0,
                party_id: None,
                stats_json: "{}".to_string(),
                activity_started_at: Some(0),
                next_resolve_at: Some(0),
                last_resolved_at: Some(0),
                updated_at: 0,
            }])
            .expect("upsert bot life state");
        }
        BotState {
            id,
            account: format!("bot_{name}"),
            name: name.to_string(),
            class_id,
            race: 0,
            sex: 0,
            level,
            exp: 0,
            sp: 0,
            adena,
            hp: 100.0,
            max_hp: 100.0,
            mp: 100.0,
            max_mp: 100.0,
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
            next_resolve_ms: 0,
            last_resolved_ms: 0,
            activity_started_ms: 0,
            clan_id: 0,
            karma: 0,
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
            ..super::super::living_world::tests::cold_progress_bot(1, 1., 1., 1.)
        }
    }

    #[test]
    fn cold_seven_signs_registers_aligns_castle_debits_fees_and_conserves_stones() {
        let env = test_env("positive");
        let cfg = enabled_config();
        let mut ssq = competing_state(3);

        // Class 16 (Bishop) is 2nd transfer (rank 2); class 0 (Human Fighter) is base (rank 1).
        let mut castle_bot = spawn_bot(&env, "LordBot", 16, 52, 10_000, "cold", "hunting");
        let clan_id = {
            let mut st = env.store.lock().expect("lock store");
            st.create_clan("CastleKeepers", castle_bot.id)
                .expect("create clan")
                .id
        };
        castle_bot.clan_id = clan_id;
        let castles = vec![make_castle(3, Some(clan_id))];

        let fee_bot = spawn_bot(&env, "FeeBot", 16, 52, 80_000, "cold", "hunting");
        let cert_bot = spawn_bot(&env, "CertBot", 16, 52, 0, "cold", "hunting");
        let rank1_bot = spawn_bot(&env, "NoviceBot", 0, 15, 0, "cold", "hunting");

        // Real seeded inventory fixtures for seal stone contribution.
        give_item(&env, castle_bot.id, SEAL_STONE_BLUE, 10);
        give_item(&env, castle_bot.id, SEAL_STONE_GREEN, 4);
        give_item(&env, fee_bot.id, SEAL_STONE_RED, 6);
        give_item(&env, cert_bot.id, ssq_core::DAWN_CERTIFICATE, 1);
        give_item(&env, cert_bot.id, SEAL_STONE_BLUE, 5);
        give_item(&env, rank1_bot.id, SEAL_STONE_GREEN, 2);

        // Pre-seed Dusk count ahead so fee_bot and cert_bot target Dawn deterministically.
        ssq.players.insert(
            999_001,
            SsqPlayer {
                side: SIDE_DUSK,
                seal: 1,
                ..SsqPlayer::default()
            },
        );
        ssq.players.insert(
            999_002,
            SsqPlayer {
                side: SIDE_DUSK,
                seal: 2,
                ..SsqPlayer::default()
            },
        );
        ssq.players.insert(
            999_003,
            SsqPlayer {
                side: SIDE_DUSK,
                seal: 3,
                ..SsqPlayer::default()
            },
        );
        ssq.players.insert(
            999_004,
            SsqPlayer {
                side: SIDE_DUSK,
                seal: 1,
                ..SsqPlayer::default()
            },
        );

        let mut bots = vec![
            castle_bot.clone(),
            fee_bot.clone(),
            cert_bot.clone(),
            rank1_bot.clone(),
        ];

        const NOW_MS: i64 = 1_700_000_000_000;
        let db_adena = |id: i64| -> i64 {
            env.store
                .lock()
                .expect("lock store")
                .load_bot_life_states()
                .into_iter()
                .find(|r| r.character_id == id)
                .map_or(0, |r| r.adena)
        };

        // First bounded pass processes only 2 bots.
        let s1 = tick_cold_seven_signs(
            &env.world,
            &cfg,
            &env.store,
            &mut bots,
            &castles,
            &mut ssq,
            0,
            2,
            NOW_MS,
        );
        assert_eq!(s1.scanned, 2);
        assert_eq!(s1.eligible, 2);
        assert_eq!(s1.next_cursor, 2);
        assert_eq!(s1.registered, 2);
        assert_eq!(s1.contributed_bots, 2);
        assert_eq!(ssq.players[&castle_bot.id].side, SIDE_DAWN);
        assert_eq!(bots[0].adena, 10_000, "castle owner pays no Dawn fee");
        assert_eq!(db_adena(castle_bot.id), 10_000);
        assert_eq!(item_count(&env, castle_bot.id, ssq_core::ADENA), 0);
        assert_eq!(ssq.players[&castle_bot.id].contribution, 10 * 3 + 4 * 5);
        assert_eq!(item_count(&env, castle_bot.id, SEAL_STONE_BLUE), 0);
        assert_eq!(item_count(&env, castle_bot.id, SEAL_STONE_GREEN), 0);

        assert_eq!(ssq.players[&fee_bot.id].side, SIDE_DAWN);
        assert_eq!(s1.fee_adena_spent, 50_000);
        assert_eq!(bots[1].adena, 30_000);
        assert_eq!(db_adena(fee_bot.id), 30_000);
        assert_eq!(item_count(&env, fee_bot.id, ssq_core::ADENA), 0);
        assert_eq!(ssq.players[&fee_bot.id].contribution, 6 * 10);
        assert_eq!(item_count(&env, fee_bot.id, SEAL_STONE_RED), 0);
        assert!(s1.events.iter().any(|e| e.bot_id == fee_bot.id
            && matches!(
                e.kind,
                ColdSevenSignsEventKind::Registered {
                    side: SIDE_DAWN,
                    fee_adena: 50_000,
                    used_certificate: false,
                    ..
                }
            )));

        // Second bounded pass picks up cursor=2 and wraps back to 0.
        let s2 = tick_cold_seven_signs(
            &env.world,
            &cfg,
            &env.store,
            &mut bots,
            &castles,
            &mut ssq,
            s1.next_cursor,
            2,
            NOW_MS,
        );
        assert_eq!(s2.next_cursor, 0);
        assert_eq!(s2.registered, 2);
        assert_eq!(s2.certificates_spent, 1);
        assert_eq!(item_count(&env, cert_bot.id, ssq_core::DAWN_CERTIFICATE), 0);
        assert_eq!(ssq.players[&cert_bot.id].side, SIDE_DAWN);
        assert_eq!(ssq.players[&cert_bot.id].contribution, 5 * 3);
        assert_eq!(item_count(&env, cert_bot.id, SEAL_STONE_BLUE), 0);

        assert!((1..=3).contains(&ssq.players[&rank1_bot.id].seal));
        assert_eq!(ssq.players[&rank1_bot.id].contribution, 2 * 5);
        assert_eq!(item_count(&env, rank1_bot.id, SEAL_STONE_GREEN), 0);
        assert_eq!(
            s1.contributed_stones + s2.contributed_stones,
            10 + 4 + 6 + 5 + 2
        );
        assert_eq!(
            s1.contributed_points + s2.contributed_points,
            50 + 60 + 15 + 10
        );
    }

    #[test]
    fn cold_seven_signs_gates_disabled_and_non_competition_periods() {
        let env = test_env("gates");
        let bot = spawn_bot(&env, "GateBot", 0, 20, 100_000, "cold", "hunting");
        give_item(&env, bot.id, SEAL_STONE_BLUE, 5);
        let mut bots = vec![bot.clone()];
        let mut ssq = competing_state(1);

        const NOW_MS: i64 = 1_700_000_000_000;
        let mut no_bot_part = enabled_config();
        no_bot_part.seven_signs.bot_participation = false;
        let s = tick_cold_seven_signs(
            &env.world,
            &no_bot_part,
            &env.store,
            &mut bots,
            &[],
            &mut ssq,
            0,
            8,
            NOW_MS,
        );
        assert_eq!(s.scanned, 0);
        assert!(ssq.players.is_empty());

        let mut disabled_ssq = enabled_config();
        disabled_ssq.seven_signs.enabled = false;
        let s = tick_cold_seven_signs(
            &env.world,
            &disabled_ssq,
            &env.store,
            &mut bots,
            &[],
            &mut ssq,
            0,
            8,
            NOW_MS,
        );
        assert_eq!(s.scanned, 0);
        assert!(ssq.players.is_empty());

        let mut disabled_bots = enabled_config();
        disabled_bots.bot_population.enabled = false;
        let s = tick_cold_seven_signs(
            &env.world,
            &disabled_bots,
            &env.store,
            &mut bots,
            &[],
            &mut ssq,
            0,
            8,
            NOW_MS,
        );
        assert_eq!(s.scanned, 0);
        assert!(ssq.players.is_empty());

        let cfg = enabled_config();
        for period in [SSQ_PREPARE, SSQ_RESULTS, SSQ_VALIDATE] {
            ssq.period = period;
            let s = tick_cold_seven_signs(
                &env.world,
                &cfg,
                &env.store,
                &mut bots,
                &[],
                &mut ssq,
                0,
                8,
                NOW_MS,
            );
            assert_eq!(s.scanned, 0, "period {period} must be blocked");
            assert!(ssq.players.is_empty());
        }
        assert_eq!(item_count(&env, bot.id, SEAL_STONE_BLUE), 5);
    }

    #[test]
    fn cold_seven_signs_skips_ineligible_bots() {
        let env = test_env("ineligible");
        let cfg = enabled_config();
        let mut ssq = competing_state(2);

        let mut dead_flag = spawn_bot(&env, "DeadFlag", 0, 20, 0, "cold", "hunting");
        dead_flag.dead = true;
        let dead_act = spawn_bot(&env, "DeadAct", 0, 20, 0, "cold", "dead");
        let hot = spawn_bot(&env, "HotBot", 0, 20, 0, "hot", "hunting");
        let merchant = spawn_bot(&env, "MerchBot", 0, 20, 0, "cold", "merchant");
        let mut afk = spawn_bot(&env, "AfkBot", 0, 20, 0, "cold", "hunting");
        afk.afk_shop = Some(AfkBotShop {
            city: None,
            shop_id: 1,
            store_type: 1,
            title: "Shop".to_string(),
            package_sale: false,
            escrow_adena: 0,
            revision: 1,
            lines: Vec::new(),
        });
        let companion = spawn_bot(&env, "CompBot", 0, 20, 0, "cold", "party_companion");
        let siege = spawn_bot(&env, "SiegeBot", 0, 20, 0, "cold", "siege");
        let siege_def = spawn_bot(&env, "DefBot", 0, 20, 0, "cold", "siege_defend");
        let craft = spawn_bot(&env, "CraftBot", 0, 20, 0, "cold", "crafting");
        let mut raid = spawn_bot(&env, "RaidBot", 0, 20, 0, "cold", "hunting");
        raid.observing_raid = Some(25_001);

        let mut bots = vec![
            dead_flag, dead_act, hot, merchant, afk, companion, siege, siege_def, craft, raid,
        ];
        for b in &bots {
            give_item(&env, b.id, SEAL_STONE_BLUE, 3);
        }

        let summary = tick_cold_seven_signs(
            &env.world,
            &cfg,
            &env.store,
            &mut bots,
            &[],
            &mut ssq,
            0,
            16,
            1_700_000_000_000,
        );
        assert_eq!(summary.scanned, 10);
        assert_eq!(summary.eligible, 0);
        assert_eq!(summary.skipped_ineligible, 10);
        assert_eq!(summary.skipped_insufficient_fee, 0);
        assert_eq!(summary.registered, 0);
        assert_eq!(summary.contributed_bots, 0);
        assert!(ssq.players.is_empty());
        for b in &bots {
            assert_eq!(item_count(&env, b.id, SEAL_STONE_BLUE), 3);
        }
    }

    #[test]
    fn cold_seven_signs_blocks_switch_caps_contrib_zero_stones_and_enforces_dawn_fee() {
        let env = test_env("rules");
        let mut cfg = enabled_config();
        cfg.seven_signs.max_contribution = 50;
        let mut ssq = competing_state(4);

        let mut castle_bot = spawn_bot(&env, "CastleDusk", 16, 52, 100_000, "cold", "hunting");
        let clan_id = {
            let mut st = env.store.lock().expect("lock store");
            st.create_clan("OwnerClan", castle_bot.id)
                .expect("create clan")
                .id
        };
        castle_bot.clan_id = clan_id;
        assert_eq!(
            register_actor_cabal(
                &mut ssq,
                &cfg.seven_signs,
                castle_bot.id,
                SIDE_DUSK,
                1,
                ssq_class_rank(castle_bot.class_id),
                true,
                false,
                true,
                cfg.seven_signs.dawn_fee,
            ),
            Err("castle_must_join_dawn")
        );

        let pre_reg = spawn_bot(&env, "NoSwitch", 0, 20, 0, "cold", "hunting");
        ssq.players.insert(
            pre_reg.id,
            SsqPlayer {
                side: SIDE_DUSK,
                seal: 2,
                ..SsqPlayer::default()
            },
        );
        assert_eq!(
            register_actor_cabal(
                &mut ssq,
                &cfg.seven_signs,
                pre_reg.id,
                SIDE_DAWN,
                1,
                1,
                false,
                false,
                true,
                0,
            ),
            Err("invalid_join")
        );

        // Bot holds 20 Red stones (200 pts) with cap 50 -> only 5 Red debited.
        let cap_bot = spawn_bot(&env, "CapBot", 0, 25, 0, "cold", "hunting");
        give_item(&env, cap_bot.id, SEAL_STONE_RED, 20);
        // Zero-stone bot registers but contributes nothing.
        let empty_bot = spawn_bot(&env, "EmptyBot", 0, 25, 0, "cold", "hunting");
        // Non-castle rank-2 bot with insufficient Adena cannot register for Dawn.
        let poor_dawn_bot = spawn_bot(&env, "PoorDawn", 16, 52, 49_999, "cold", "hunting");
        give_item(&env, poor_dawn_bot.id, SEAL_STONE_BLUE, 5);

        const NOW_MS: i64 = 1_700_000_000_000;
        let mut bots = vec![pre_reg.clone(), cap_bot.clone(), empty_bot];
        let s1 = tick_cold_seven_signs(
            &env.world,
            &cfg,
            &env.store,
            &mut bots,
            &[],
            &mut ssq,
            0,
            10,
            NOW_MS,
        );
        assert_eq!(ssq.players[&pre_reg.id].side, SIDE_DUSK);
        assert_eq!(ssq.players[&pre_reg.id].seal, 2);
        assert_eq!(ssq.players[&cap_bot.id].contribution, 50);
        assert_eq!(item_count(&env, cap_bot.id, SEAL_STONE_RED), 15);
        assert_eq!(s1.skipped_no_stones, 2);

        // Running again on cap_bot debits zero stones and records skipped_cap.
        let mut cap_only = vec![cap_bot.clone()];
        let s2 = tick_cold_seven_signs(
            &env.world,
            &cfg,
            &env.store,
            &mut cap_only,
            &[],
            &mut ssq,
            0,
            4,
            NOW_MS,
        );
        assert_eq!(s2.contributed_bots, 0);
        assert_eq!(s2.skipped_cap, 1);
        assert_eq!(item_count(&env, cap_bot.id, SEAL_STONE_RED), 15);

        // Skew Dusk count higher so poor_dawn_bot targets Dawn and is rejected without free join.
        ssq.players.insert(
            888_001,
            SsqPlayer {
                side: SIDE_DUSK,
                seal: 1,
                ..SsqPlayer::default()
            },
        );
        ssq.players.insert(
            888_002,
            SsqPlayer {
                side: SIDE_DUSK,
                seal: 2,
                ..SsqPlayer::default()
            },
        );
        ssq.players.insert(
            888_003,
            SsqPlayer {
                side: SIDE_DUSK,
                seal: 3,
                ..SsqPlayer::default()
            },
        );
        let mut poor_only = vec![poor_dawn_bot.clone()];
        let s3 = tick_cold_seven_signs(
            &env.world,
            &cfg,
            &env.store,
            &mut poor_only,
            &[],
            &mut ssq,
            0,
            4,
            NOW_MS,
        );
        assert_eq!(s3.registered, 0);
        assert_eq!(s3.skipped_insufficient_fee, 1);
        assert_eq!(s3.skipped_ineligible, 0);
        assert!(!ssq.players.contains_key(&poor_dawn_bot.id));
        assert_eq!(poor_only[0].adena, 49_999);
        assert_eq!(item_count(&env, poor_dawn_bot.id, ssq_core::ADENA), 0);
        assert_eq!(item_count(&env, poor_dawn_bot.id, SEAL_STONE_BLUE), 5);
    }

    #[test]
    fn cold_seven_signs_reconciles_stray_items_adena_without_wiping_wallet() {
        let env = test_env("stray_adena_no_wipe");
        let cfg = enabled_config();
        let mut ssq = competing_state(5);
        // Force Dusk > Dawn so the non-castle rank-2 bot targets Dawn and pays 50,000 fee.
        for fake_id in [999_001i64, 999_002, 999_003] {
            ssq.players.insert(
                fake_id,
                SsqPlayer {
                    side: SIDE_DUSK,
                    seal: 1,
                    ..SsqPlayer::default()
                },
            );
        }
        let bot = spawn_bot(&env, "StrayWallet", 16, 52, 500_000, "cold", "hunting");
        give_item(&env, bot.id, ssq_core::ADENA, 50_000);
        let mut bots = vec![bot.clone()];
        let s = tick_cold_seven_signs(
            &env.world,
            &cfg,
            &env.store,
            &mut bots,
            &[],
            &mut ssq,
            0,
            4,
            1_700_000_000_000,
        );
        assert_eq!(s.registered, 1);
        assert_eq!(s.fee_adena_spent, 50_000);
        assert_eq!(ssq.players[&bot.id].side, SIDE_DAWN);
        // Reconciled 500,000 + 50,000 = 550,000, minus 50,000 Dawn fee = 500,000 (never 0!).
        assert_eq!(bots[0].adena, 500_000);
        let db_adena = env
            .store
            .lock()
            .expect("lock store")
            .load_bot_life_states()
            .into_iter()
            .find(|r| r.character_id == bot.id)
            .map_or(0, |r| r.adena);
        assert_eq!(db_adena, 500_000);
        assert_eq!(item_count(&env, bot.id, ssq_core::ADENA), 0);
    }

    #[test]
    fn cold_seven_signs_counts_db_phase_hot_in_skipped_ineligible() {
        let env = test_env("db_phase_hot");
        let cfg = enabled_config();
        let mut ssq = competing_state(6);
        for fake_id in [998_001i64, 998_002, 998_003] {
            ssq.players.insert(
                fake_id,
                SsqPlayer {
                    side: SIDE_DUSK,
                    seal: 1,
                    ..SsqPlayer::default()
                },
            );
        }
        let mut bot = spawn_bot(&env, "FlippedHot", 16, 52, 100_000, "hot", "hunting");
        // Simulate stale in-memory cold snapshot after DB phase flipped to "hot".
        bot.phase = "cold".to_string();
        let mut bots = vec![bot.clone()];
        let s = tick_cold_seven_signs(
            &env.world,
            &cfg,
            &env.store,
            &mut bots,
            &[],
            &mut ssq,
            0,
            4,
            1_700_000_000_000,
        );
        assert_eq!(s.registered, 0);
        assert_eq!(s.skipped_ineligible, 1);
        assert_eq!(s.skipped_insufficient_fee, 0);
        assert!(!ssq.players.contains_key(&bot.id));
    }

    #[test]
    fn choose_bot_cabal_and_seal_is_deterministic_and_balanced() {
        let a = choose_bot_cabal_and_seal(42, 7, true, false, 0, 0);
        let b = choose_bot_cabal_and_seal(42, 7, true, false, 0, 0);
        assert_eq!(a, b);
        assert!(matches!(a.0, SIDE_DUSK | SIDE_DAWN));
        assert!((1..=3).contains(&a.1));
        assert_eq!(
            choose_bot_cabal_and_seal(42, 7, true, true, 10, 0).0,
            SIDE_DAWN
        );
        assert_eq!(
            choose_bot_cabal_and_seal(42, 7, true, false, 2, 5).0,
            SIDE_DUSK
        );
        assert_eq!(
            choose_bot_cabal_and_seal(42, 7, true, false, 5, 2).0,
            SIDE_DAWN
        );
    }

    #[test]
    fn seven_signs_eligibility_excludes_olympiad_activity() {
        let env = test_env("olympiad_excl");
        let mut bot = spawn_bot(&env, "OlySsq", 0, 40, 100_000, "cold", "hunting");
        assert!(is_bot_seven_signs_eligible(&bot));
        bot.activity = "olympiad".to_string();
        assert!(!is_bot_seven_signs_eligible(&bot));
    }
}
