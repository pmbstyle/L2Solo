//! Track 2 PR 2A Oracle-First parity tests (bot state & geodata foundation).
//!
//! Verifies pre-cutover JS (`b7df731ac`) parity for PR 2A:
//! 1. Lossless `bot_life_state.statsJson` persistence (deep values preserved).
//! 2. Non-hunting town activities (`crafting`, `shopping`, `resting`,
//!    `traveling`, `grouped`) never reassigned by `apply_spot`, never have
//!    their activity/exp corrupted, and never get phantom cold kills (positive
//!    control: `hunting` bot DOES get reassigned and gain kills/exp).
//! 3. `NativeGeodata` virtual obstacles (Talking Island 13-vertex Center
//!    Obelisk polygon in region `17_25`, incl. near-edge checks) and wall-safe
//!    `find_path` string-pulling exercised on a serpentine maze (every
//!    consecutive segment must pass `can_walk_straight` from start to goal).
//!
//! Wave checks for merchant seating (PR 2B) and disk-backed hot-bot movement
//! (PR 2C) land in their respective PRs and the combined suite lands in PR 2D.
//! Oracle-First rule: do NOT weaken or skip any assertion below.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use crate::config::{
    BotPopulationConfig, ClanSimulationConfig, ClanWarsConfig, GeneralConfig, SevenSignsConfig,
    SiegesConfig,
};
use crate::data_loader::LoadedWorldData;
use crate::persistence::{BotLifeRow, WorldStore};

use super::geodata::NativeGeodata;
use super::living_world::LivingWorld;
use super::SimulationConfig;

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn temp_oracle_env(
    tag: &str,
) -> (
    TempDirGuard,
    Arc<Mutex<WorldStore>>,
    Arc<LoadedWorldData>,
) {
    let dir = std::env::temp_dir().join(format!(
        "l2solo-track2-oracle-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create oracle temp dir");
    let (store, _) = WorldStore::open(&dir.join("test.sqlite")).expect("open temp sqlite");
    let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data");
    let world = LoadedWorldData::load_from_dir(&data_dir).expect("load world data");
    (TempDirGuard(dir), Arc::new(Mutex::new(store)), Arc::new(world))
}

#[allow(clippy::field_reassign_with_default)]
fn oracle_config() -> SimulationConfig {
    let mut config = SimulationConfig::default();
    config.general = GeneralConfig::default();
    config.seven_signs = SevenSignsConfig {
        enabled: false,
        ..SevenSignsConfig::default()
    };
    config.bot_population = BotPopulationConfig {
        enabled: true,
        starter_bots_per_race: 1,
        max_playing_population: 64,
        max_bots: 64,
        generated_cold_batch_size: 4,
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

fn seed_bot_with_stats(
    store: &Arc<Mutex<WorldStore>>,
    seq: u64,
    activity: &str,
    town: &str,
    loc: (i32, i32, i32),
    spot_id: &str,
    stats_json: &str,
    now_ms: i64,
) -> i64 {
    let account = format!("bot_headless_{seq}");
    let name = format!("HeadlessBot{seq}");
    let id = store
        .lock()
        .unwrap()
        .create_bot_character(&account, &name, 0, 0, 56, 40, loc, 900.0, 900.0, 400.0, 400.0)
        .expect("create bot character");
    let row = BotLifeRow {
        character_id: id,
        account_name: account,
        character_name: name,
        level: 40,
        class_id: 56,
        exp: 15_422_851,
        sp: 100_000,
        adena: 50_000,
        home_region: Some("dwarf".to_string()),
        current_region: Some(town.to_string()),
        spot_id: Some(spot_id.to_string()),
        activity: activity.to_string(),
        phase: "cold".to_string(),
        loc_x: loc.0,
        loc_y: loc.1,
        loc_z: loc.2,
        hp: 900.0,
        max_hp: 900.0,
        mp: 400.0,
        max_mp: 400.0,
        party_id: None,
        stats_json: stats_json.to_string(),
        activity_started_at: Some(now_ms),
        next_resolve_at: Some(now_ms),
        last_resolved_at: Some(now_ms - 5_000),
        updated_at: now_ms,
    };
    store
        .lock()
        .unwrap()
        .upsert_bot_life_states(&[row])
        .expect("seed bot_life_state");
    id
}

/// Builds a valid full 256×256-block L2J flat `.l2j` region byte buffer where
/// any `(bx, by)` block returned by `is_wall(bx, by)` is raised to `wall_z`.
fn build_l2j_region_bytes<F: Fn(usize, usize) -> bool>(
    floor_z: i16,
    wall_z: i16,
    is_wall: F,
) -> (Vec<i32>, Vec<u8>) {
    const BLOCKS: usize = 256 * 256;
    let fz = floor_z.to_le_bytes();
    let wz = wall_z.to_le_bytes();
    let mut index = vec![0i32; BLOCKS];
    let mut bytes = Vec::with_capacity(BLOCKS * 3);
    for bx in 0..256usize {
        for by in 0..256usize {
            let block_idx = (bx << 8) + by;
            index[block_idx] = bytes.len() as i32;
            bytes.push(0u8); // flat block
            if is_wall(bx, by) {
                bytes.extend_from_slice(&wz);
            } else {
                bytes.extend_from_slice(&fz);
            }
        }
    }
    (index, bytes)
}

#[test]
fn oracle_stats_json_roundtrip_preserves_extra_fields() {
    let (_guard, store, world) = temp_oracle_env("stats-json");
    let mut config = oracle_config();
    config.bot_population.starter_bots_per_race = 0;
    config.bot_population.max_playing_population = 1;
    config.bot_population.max_bots = 1;
    let now = 10_000_000i64;
    let rich_stats = json!({
        "role": "crafter",
        "town": "Giran",
        "karma": 0,
        "craftShop": { "town": "Giran", "open": true, "title": "D-grade shots" },
        "equipmentPlan": { "status": "active", "next": { "spotId": "giran_plaza" } },
        "travel": { "destination": "Dion", "etaMs": now + 60_000 },
        "tradeMeeting": { "meetingId": 42, "phase": "waiting" },
        "partyRequest": { "status": "open", "priority": "normal", "requestedAt": now, "spotId": "giran_plaza" }
    })
    .to_string();

    let bot_id = seed_bot_with_stats(
        &store,
        1,
        "crafting",
        "Giran",
        (82_000, 148_000, -3_466),
        "giran_craft_anchor",
        &rich_stats,
        now,
    );

    let mut living = LivingWorld::default();
    living.initialize(&world, &config, &store, now);
    assert!(
        living.bots.iter().any(|b| b.id == bot_id),
        "oracle setup failed: seeded bot {bot_id} was not loaded into LivingWorld"
    );
    living.next_persist_ms = now;
    living.next_wave_ms = now + 1_000_000;
    living.tick(&world, &config, &store, now + 1_000, &[]);

    // Bounded poll (up to 2s) for persisted row update instead of fixed sleep.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let saved = loop {
        let rows = store.lock().unwrap().load_bot_life_states();
        let row = rows
            .into_iter()
            .find(|r| r.character_id == bot_id)
            .expect("saved bot row");
        if row.updated_at >= now + 1_000 || std::time::Instant::now() >= deadline {
            break row;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert!(
        saved.updated_at >= now + 1_000,
        "oracle setup failed: persist did not flush within 2s"
    );

    let parsed: Value = serde_json::from_str(&saved.stats_json).expect("valid JSON");

    // Positive control: standard fields must be present with expected values.
    assert_eq!(parsed.get("role").and_then(Value::as_str), Some("crafter"));
    assert_eq!(parsed.get("town").and_then(Value::as_str), Some("Giran"));

    // Deep value preservation for extra JS-parity fields.
    assert_eq!(
        parsed.pointer("/craftShop/open").and_then(Value::as_bool),
        Some(true),
        "craftShop destroyed; saved={}",
        saved.stats_json
    );
    assert_eq!(
        parsed.pointer("/craftShop/title").and_then(Value::as_str),
        Some("D-grade shots"),
        "craftShop.title destroyed; saved={}",
        saved.stats_json
    );
    assert_eq!(
        parsed
            .pointer("/equipmentPlan/next/spotId")
            .and_then(Value::as_str),
        Some("giran_plaza"),
        "equipmentPlan destroyed; saved={}",
        saved.stats_json
    );
    assert_eq!(
        parsed.pointer("/travel/destination").and_then(Value::as_str),
        Some("Dion"),
        "travel destroyed; saved={}",
        saved.stats_json
    );
    assert_eq!(
        parsed
            .pointer("/tradeMeeting/meetingId")
            .and_then(Value::as_i64),
        Some(42),
        "tradeMeeting destroyed; saved={}",
        saved.stats_json
    );
    assert_eq!(
        parsed
            .pointer("/partyRequest/status")
            .and_then(Value::as_str),
        Some("open"),
        "partyRequest destroyed; saved={}",
        saved.stats_json
    );
}

#[test]
fn oracle_non_hunting_town_activities_not_reassigned_or_cold_killed() {
    let (_guard, store, world) = temp_oracle_env("town-activities");
    let mut config = oracle_config();
    config.bot_population.starter_bots_per_race = 0;
    config.bot_population.max_playing_population = 10;
    config.bot_population.max_bots = 10;
    let now = 10_000_000i64;
    let giran_loc = (82_050, 148_050, -3_466);

    let non_hunting = ["crafting", "shopping", "resting", "traveling", "grouped"];
    let mut ids = Vec::new();
    for (i, act) in non_hunting.iter().enumerate() {
        let spot = format!("anchor_{act}");
        let id = seed_bot_with_stats(
            &store,
            10 + i as u64,
            act,
            "Giran",
            giran_loc,
            &spot,
            "{}",
            now,
        );
        ids.push((*act, spot, id));
    }
    // Positive control: hunting bot MUST get a spot and resolve cold kills/exp.
    let hunter_id = seed_bot_with_stats(
        &store,
        99,
        "hunting",
        "Giran",
        giran_loc,
        "hunting_init",
        "{}",
        now,
    );

    let mut living = LivingWorld::default();
    living.initialize(&world, &config, &store, now);
    living.next_wave_ms = now + 1_000_000;
    living.next_persist_ms = now + 1_000_000;

    for bot in &mut living.bots {
        bot.last_resolved_ms = now - 60_000;
        bot.next_resolve_ms = now;
    }
    living.tick(&world, &config, &store, now + 1_000, &[]);

    let mut failures = Vec::new();
    for (act, expected_spot, id) in ids {
        let bot = living
            .bots
            .iter()
            .find(|b| b.id == id)
            .expect("non-hunting bot present");
        if bot.activity != act {
            failures.push(format!("activity changed: expected {act}, got {}", bot.activity));
        }
        if bot.spot_id != expected_spot {
            failures.push(format!("spot overwrite ({act}): expected {expected_spot}, got {}", bot.spot_id));
        }
        if bot.kills > 0 {
            failures.push(format!("phantom kills ({act}): kills={}", bot.kills));
        }
        if bot.exp != 15_422_851 {
            failures.push(format!("phantom exp ({act}): exp={}", bot.exp));
        }
    }

    let hunter = living
        .bots
        .iter()
        .find(|b| b.id == hunter_id)
        .expect("hunter bot present");
    assert_ne!(
        hunter.spot_id, "hunting_init",
        "positive control failed: hunting bot was not assigned a spot"
    );
    assert!(
        hunter.kills > 0 || hunter.exp > 15_422_851,
        "positive control failed: hunting bot did not progress (kills={}, exp={})",
        hunter.kills, hunter.exp
    );
    assert!(
        failures.is_empty(),
        "non-hunting town bots corrupted: {failures:?}"
    );
}

#[test]
fn oracle_geodata_obelisk_and_serpentine_string_pull_preserve_walkability() {
    // 1. Talking Island 13-vertex Center Obelisk in region 17_25 (exact coords from b7df731ac).
    let mut geo_ti = NativeGeodata::new(PathBuf::from("/nonexistent-oracle-geodata"));
    let flat_index = vec![0i32; 256 * 256];
    let z_bytes = (-3730i16).to_le_bytes();
    let flat_bytes = vec![0u8, z_bytes[0], z_bytes[1]];
    geo_ti
        .register_test_region(17, 25, flat_index, flat_bytes)
        .expect("register flat TI 17_25");

    // Positive controls: open plaza points strictly outside obelisk must be walkable.
    assert!(
        geo_ti.can_walk_straight((-84600, 244300, -3730), (-84550, 244300, -3730)),
        "positive control failed: open TI plaza must be walkable"
    );
    assert!(
        geo_ti.can_walk_straight((-83850, 243037, -3730), (-83850, 243120, -3730)),
        "positive control failed: east perimeter outside obelisk must be walkable"
    );

    // Interior & near-edge probes inside the 13-vertex obelisk polygon MUST be blocked.
    let walk_center = geo_ti.can_walk_straight((-84260, 243300, -3730), (-84260, 242980, -3730));
    let walk_edge_in = geo_ti.can_walk_straight((-84000, 243220, -3730), (-84120, 243050, -3730));

    // 2. Serpentine multi-wall maze forcing >32 real corner vertices inside region (20, 18)
    //    so NativeGeodata::find_path preserves full wall-safe routing without blind
    //    index thinning through walls. Outer walls at by = 9 and by = 15 enclose the
    //    corridor; 18 internal walls at bx = 20, 22, ..., 54 with alternating 1-block
    //    gaps force ~36 corners well under max_nodes=8000 (1 block = 8x8 cells).
    let mut geo_maze = NativeGeodata::new(PathBuf::from("/nonexistent-oracle-geodata"));
    let (idx, bytes) = build_l2j_region_bytes(-200, 200, |bx, by| {
        if !(18..=56).contains(&bx) || !(9..=15).contains(&by) {
            return false;
        }
        if by == 9 || by == 15 || bx == 18 || bx == 56 {
            return true;
        }
        if !(20..=54).contains(&bx) || (bx - 20) % 2 != 0 {
            return false;
        }
        let wall_idx = (bx - 20) / 2;
        if wall_idx % 2 == 0 {
            by <= 13 // gap at bottom (by == 14)
        } else {
            by >= 11 // gap at top (by == 10)
        }
    });
    geo_maze
        .register_test_region(20, 18, idx, bytes)
        .expect("register serpentine maze region 20_18");

    // 1 block = 128 world units. Start just inside west mouth, goal just past east mouth.
    let from = (19 * 128 + 64, 12 * 128 + 64, -200);
    let to = (55 * 128 + 64, 12 * 128 + 64, -200);
    assert!(
        !geo_maze.can_walk_straight(from, to),
        "oracle setup failed: serpentine maze must block direct straight walk"
    );
    let path = geo_maze
        .find_path(from, to)
        .expect("positive control: serpentine maze path must exist");

    let mut bad_segments = Vec::new();
    for pair in path.windows(2) {
        if !geo_maze.can_walk_straight(pair[0], pair[1]) {
            bad_segments.push((pair[0], pair[1]));
        }
    }

    let mut failures = Vec::new();
    if walk_center || walk_edge_in {
        failures.push(format!(
            "Talking Island Center Obelisk (17_25) failed to block walk-in (center_walk={walk_center}, edge_in_walk={walk_edge_in})"
        ));
    }
    let first = path.first().copied().expect("non-empty path");
    let last = path.last().copied().expect("non-empty path");
    if f64::hypot(f64::from(first.0 - from.0), f64::from(first.1 - from.1)) > 64.0
        || f64::hypot(f64::from(last.0 - to.0), f64::from(last.1 - to.1)) > 64.0
    {
        failures.push(format!(
            "serpentine path endpoints drifted: first={first:?} (from={from:?}), last={last:?} (to={to:?})"
        ));
    }
    if path.len() < 32 {
        failures.push(format!(
            "expected serpentine maze path to preserve >= 32 corner waypoints, got len={}",
            path.len()
        ));
    }
    if !bad_segments.is_empty() {
        failures.push(format!(
            "find_path produced {} unwalkable segment(s) cutting through maze walls (len={}): {:?}",
            bad_segments.len(),
            path.len(),
            &bad_segments[..bad_segments.len().min(3)]
        ));
    }
    assert!(failures.is_empty(), "{}", failures.join(" | "));
}
