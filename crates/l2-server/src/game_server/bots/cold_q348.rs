//! Cold quest preparation only. Boss combat, death and loot belong to
//! the live raid and NPC systems, even when no player is nearby.
use super::living_world::{BotState, is_non_hunting_town_activity, is_seated_bot};
use crate::data_loader::LoadedWorldData;
use crate::game_server::SimulationConfig;
use crate::persistence::{AddItemSpec, ItemOwnershipSnapshot, WorldStore};
use crate::warehouse_limits::inventory_capacity;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

pub(super) const REVIEW_MS: i64 = 30_000;
/// Expand Inventory passive skill id (`persistence::tx_inventory_slot_limit`).
const SKILL_EXPAND_INVENTORY: u32 = 1372;
/// Canonical C4 Baium lair entry key consumed per participant at Angelic Vortex (`12571`).
/// Public ref: https://l2hub.info/c4/items/4295
pub(super) const BLOODED_FABRIC_ITEM_ID: u32 = 4_295;
/// Minimum character level required for Q348 (`An Arrogant Search`, Blooded Fabric `4295`).
/// Public ref: https://l2hub.info/c4/quests/348
pub(super) const Q348_MIN_LEVEL: i32 = 60;
/// Cooldown (ms) before a bot that earned `Blooded Fabric (4295)` via autonomous
/// cold Q348 may repeat the quest (6 real hours).
pub(super) const Q348_COOLDOWN_MS: i64 = 6 * 3_600_000;
/// Maximum autonomous cold Q348 completions executed per review tick.
pub(super) const Q348_MAX_PER_REVIEW: usize = 2;
/// Maximum bots inspected per review tick in autonomous cold Q348 so large
/// populations stay strictly bounded O(1) per tick.
pub(super) const Q348_MAX_SCAN_PER_REVIEW: usize = 64;

#[derive(Default)]
pub(super) struct Preparation {
    q348_cooldown_until_ms: HashMap<i64, i64>,
    q348_cursor: usize,
    pub next_review_ms: i64,
}
#[inline]
fn is_siege_activity(activity: &str) -> bool {
    matches!(activity, "siege" | "siege_defend")
}
fn is_bot_raid_activity_eligible(bot: &BotState) -> bool {
    bot.phase == "cold"
        && bot.available_for_endgame()
        && !bot.dead
        && bot.activity != "dead"
        && bot.activity != "party_companion"
        && !is_siege_activity(&bot.activity)
        && !is_non_hunting_town_activity(&bot.activity)
        && !is_seated_bot(bot)
}
pub(super) fn tick_cold_q348_fabrics_with_snapshot(
    _world: &LoadedWorldData,
    config: &SimulationConfig,
    store: &Arc<Mutex<WorldStore>>,
    cold_state: &mut Preparation,
    bots: &[BotState],
    excluded_ids: &HashSet<i64>,
    epoch_now_ms: i64,
) -> (usize, Option<HashMap<i64, ItemOwnershipSnapshot>>) {
    if !(config.bot_population.enabled && config.bot_population.opportunistic_raids_enabled) {
        return (0, None);
    }
    let bot_count = bots.len();
    if bot_count == 0 {
        return (0, None);
    }
    let start = cold_state.q348_cursor % bot_count;
    let scan_cap = bot_count.min(Q348_MAX_SCAN_PER_REVIEW);
    let mut scanned = 0usize;
    let mut awarded = 0usize;
    let mut store_guard = None;
    let mut ownership: Option<HashMap<i64, ItemOwnershipSnapshot>> = None;

    while scanned < scan_cap && awarded < Q348_MAX_PER_REVIEW {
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
            && bot.hp / bot.max_hp >= 0.70;
        let mp_ok = bot.max_mp.is_finite()
            && bot.max_mp > 0.0
            && bot.mp.is_finite()
            && bot.mp / bot.max_mp >= 0.40;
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
                    return (0, None);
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
                    return (0, None);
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
    (awarded, ownership)
}

#[cfg(test)]
pub(super) fn tick_cold_q348_fabrics(
    world: &LoadedWorldData,
    config: &SimulationConfig,
    store: &Arc<Mutex<WorldStore>>,
    cold_state: &mut Preparation,
    bots: &[BotState],
    excluded_ids: &HashSet<i64>,
    epoch_now_ms: i64,
) -> usize {
    tick_cold_q348_fabrics_with_snapshot(
        world,
        config,
        store,
        cold_state,
        bots,
        excluded_ids,
        epoch_now_ms,
    )
    .0
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::BotLifeRow;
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

    fn enabled_cfg() -> SimulationConfig {
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = true;
        cfg.bot_population.opportunistic_raids_enabled = true;
        cfg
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
    #[test]
    fn autonomous_cold_q348_acquires_max_one_fabric_enforces_level_cooldown_and_olympiad() {
        let env = test_env("cold_q348");
        let now = 1_700_000_000_000i64;
        let cfg = enabled_cfg();
        let mut state = Preparation::default();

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
            tick_cold_q348_fabrics(
                &env.world,
                &disabled,
                &env.store,
                &mut state,
                &bots,
                &olympiad_busy,
                now
            ),
            0
        );

        // Tick 1: bounded batch Q348_MAX_PER_REVIEW = 2 -> ok1 (Lv60) & ok2 (Lv75) only.
        assert_eq!(
            tick_cold_q348_fabrics(
                &env.world,
                &cfg,
                &env.store,
                &mut state,
                &bots,
                &olympiad_busy,
                now
            ),
            Q348_MAX_PER_REVIEW
        );
        // Tick 2: ok3 acquires 1 fabric; ok1/ok2/has_one/equipped_one stay capped at 1; ineligible bots stay at 0.
        assert_eq!(
            tick_cold_q348_fabrics(
                &env.world,
                &cfg,
                &env.store,
                &mut state,
                &bots,
                &olympiad_busy,
                now + 30_000
            ),
            1
        );
        // Tick 3: nothing left to award.
        assert_eq!(
            tick_cold_q348_fabrics(
                &env.world,
                &cfg,
                &env.store,
                &mut state,
                &bots,
                &olympiad_busy,
                now + 60_000
            ),
            0
        );
        {
            let st = env.store.lock().unwrap();
            assert_eq!(fabric_count(&st, bots[0].id), 0, "Lv59 must be refused");
            assert_eq!(
                fabric_count(&st, bots[1].id),
                0,
                "Olympiad/session bot must be refused"
            );
            assert_eq!(
                fabric_count(&st, bots[2].id),
                0,
                "non-hunting bot must be refused"
            );
            assert_eq!(
                fabric_count(&st, bots[3].id),
                1,
                "bot already holding 4295 must stay capped at 1"
            );
            assert_eq!(
                fabric_count(&st, bots[4].id),
                1,
                "bot with equipped 4295 must stay capped at 1"
            );
            assert_eq!(
                fabric_count(&st, bots[5].id),
                0,
                "low-HP bot must be refused"
            );
            assert_eq!(
                fabric_count(&st, bots[6].id),
                0,
                "low-MP bot must be refused"
            );
            assert_eq!(
                fabric_count(&st, bots[7].id),
                0,
                "full-inventory bot must be skipped"
            );
            assert_eq!(
                fabric_count(&st, bots[8].id),
                1,
                "Lv60 bot must earn 1 fabric"
            );
            assert_eq!(
                fabric_count(&st, bots[9].id),
                1,
                "Lv75 bot must earn 1 fabric"
            );
            assert_eq!(
                fabric_count(&st, bots[10].id),
                1,
                "third eligible bot earns 1 on next tick"
            );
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
    }
    #[test]
    fn q348_scan_cap_bounds_per_tick_work_and_updates_fabric_snapshot() {
        let env = test_env("q348_scan_cap_reuse");
        let now = 1_700_000_000_000i64;
        let cfg = enabled_cfg();
        let mut state = Preparation::default();

        // First Q348_MAX_SCAN_PER_REVIEW bots already hold 4295; last 7 are eligible Lv75 bots with 0 fabric.
        let total_bots = Q348_MAX_SCAN_PER_REVIEW + 7;
        let mut bots = Vec::with_capacity(total_bots);
        for i in 0..total_bots {
            let b = spawn_bot(&env, &format!("cap_{i}"), 75, "cold", "hunting", now);
            if i < Q348_MAX_SCAN_PER_REVIEW {
                grant_blooded_fabric(&env, b.id, 1);
            }
            bots.push(b);
        }
        let empty = HashSet::new();

        // Tick 1: hits bounded scan cap before reaching the 7 eligible bots -> 0 awards, cursor advances exactly.
        let (awarded_1, snap_1) = tick_cold_q348_fabrics_with_snapshot(
            &env.world, &cfg, &env.store, &mut state, &bots, &empty, now,
        );
        assert_eq!(awarded_1, 0);
        assert_eq!(state.q348_cursor, Q348_MAX_SCAN_PER_REVIEW);
        let snap_1 = snap_1.expect("Q348 fetched bulk 4295 ownership snapshot");
        assert_eq!(snap_1.len(), Q348_MAX_SCAN_PER_REVIEW);

        // Tick 2: starts at cursor, awards first Q348_MAX_PER_REVIEW=2 eligible bots and updates snapshot in place.
        let (awarded_2, snap_2) = tick_cold_q348_fabrics_with_snapshot(
            &env.world,
            &cfg,
            &env.store,
            &mut state,
            &bots,
            &empty,
            now + 30_000,
        );
        assert_eq!(awarded_2, Q348_MAX_PER_REVIEW);
        let snap_2 = snap_2.expect("Q348 snapshot");
        for i in Q348_MAX_SCAN_PER_REVIEW..(Q348_MAX_SCAN_PER_REVIEW + Q348_MAX_PER_REVIEW) {
            let entry = snap_2
                .get(&bots[i].id)
                .expect("awarded bot present in snapshot");
            assert!(entry.has_any);
            assert_eq!(entry.unequipped_amount, 1);
        }
    }
}
