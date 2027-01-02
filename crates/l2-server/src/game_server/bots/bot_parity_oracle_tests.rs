//! Track 2 Oracle-First parity tests.
//!
//! Verifies pre-cutover JS (`b7df731ac`) parity across:
//! 1. Lossless `bot_life_state.statsJson` persistence (deep values preserved).
//! 2. Non-hunting town activities (`crafting`, `shopping`, `resting`,
//!    `traveling`, `grouped`) never reassigned by `apply_spot`, never have
//!    their activity/exp corrupted, and never get phantom cold kills (positive
//!    control: `hunting` bot DOES get reassigned and gain kills/exp).
//! 3. `NativeGeodata` virtual obstacles (Talking Island 13-vertex Center
//!    Obelisk polygon in region `17_25`, incl. near-edge checks) and wall-safe
//!    `find_path` string-pulling exercised on a serpentine maze (every
//!    consecutive segment must pass `can_walk_straight` from start to goal).
//! 4. Merchant plaza seating and idempotent `giranShopDistributionV1` migration.
//!
//! Oracle-First rule: do NOT weaken or skip any assertion below.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use l2_bot_ops_core::shop_places::{
    find_plaza, in_hole, inside_polygon, is_stall_area, is_stall_area_at, ShopPlacesRegistry,
    SPACING,
};
use serde_json::{json, Value};

use crate::config::{
    BotPopulationConfig, ClanSimulationConfig, ClanWarsConfig, GeneralConfig, SevenSignsConfig,
    SiegesConfig,
};
use crate::data_loader::LoadedWorldData;
use crate::persistence::{BotLifeRow, WorldStore};

use crate::game_server::geodata::NativeGeodata;
use super::living_world::LivingWorld;
use crate::game_server::SimulationConfig;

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
        pvp: 0,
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
    living.wave = None;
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
    living.wave = None;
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
    // The hunter starts in Giran. The first window must pay for travel,
    // never for an encounter at the remote field.
    assert_eq!(hunter.activity, "traveling");
    assert_eq!((hunter.kills, hunter.kill_progress, hunter.exp), (0, 0., 15_422_851));
    // Allow the unarmed hunter the same 15 minutes to travel and fight.
    for step in 1..=180 {
        if living.bots[living.by_id[&hunter_id]].kills > 0 {
            break;
        }
        living.tick(&world, &config, &store, now + 1_000 + step * 5_000, &[]);
    }
    let hunter = &living.bots[living.by_id[&hunter_id]];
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
    //    gaps force ~36 corners well under max_nodes=24000 (1 block = 8x8 cells).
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

#[test]
fn oracle_giran_merchant_seating_covers_plaza_without_overlap() {
    let giran = find_plaza("Giran").expect("Giran plaza spec exists");
    let hole = &giran.holes[0];

    // Positive control: ShopPlacesRegistry with `is_stall_area_at` (incl. margin=60) fills all 4 quadrants.
    let mut reg = ShopPlacesRegistry::new();
    let mut cands = Vec::new();
    let mut x = 80911;
    while x <= 82947 {
        let mut y = 147662;
        while y <= 149550 {
            if is_stall_area_at(giran, f64::from(x), f64::from(y)) {
                cands.push(x);
                cands.push(y);
                cands.push(-3466);
            }
            y += SPACING;
        }
        x += SPACING;
    }
    reg.init_town("Giran", &cands).expect("init Giran plaza");
    assert!(
        reg.free_count("Giran") >= 100,
        "positive control failed: Giran plaza must have >=100 free slots"
    );

    // Check actual LivingWorld merchant seating (enough waves so Giran receives merchants too).
    let (_guard, store, world) = temp_oracle_env("giran-merchants");
    let mut config = oracle_config();
    config.bot_population.starter_bots_per_race = 4;
    config.bot_population.generated_cold_batch_size = 16;
    config.bot_population.max_playing_population = 64;
    config.bot_population.max_bots = 64;
    // Independent hardcoded Giran plaza reference constants (b7df731ac ShopPlaces.js).
    const REF_MIN_X: f64 = 80911.0;
    const REF_MAX_X: f64 = 82947.0;
    const REF_MIN_Y: f64 = 147662.0;
    const REF_MAX_Y: f64 = 149550.0;
    const REF_MARGIN: f64 = 60.0;
    const REF_HOLE: (f64, f64, f64, f64, f64) = (81667.0, 82174.0, 148354.0, 148857.0, 80.0);
    const REF_SPACING: f64 = 40.0;

    // Seed 4 Giran merchants at invalid spots so LivingWorld::initialize must seat
    // them through ensure_town_shop_places + ShopPlacesRegistry (making Giran
    // quadrant coverage strictly non-vacuous alongside starter-village waves).
    let now = 10_000_000i64;
    for seq in 301..305u64 {
        seed_bot_with_stats(
            &store,
            seq,
            "merchant",
            "Giran",
            (81920, 148600, -3466),
            "giran_oracle_seed",
            "{}",
            now,
        );
    }
    let mut living = LivingWorld::default();
    living.initialize(&world, &config, &store, now);
    for step in 0..8 {
        living.tick(&world, &config, &store, now + step * 1_500, &[]);
    }

    let all_merchants: Vec<(String, i32, i32)> = living
        .bots
        .iter()
        .filter(|b| b.activity == "merchant")
        .map(|b| (b.town.clone(), b.loc_x, b.loc_y))
        .collect();
    assert!(!all_merchants.is_empty(), "expected seeded merchants in LivingWorld");

    let mut outside_stall = Vec::new();
    let mut in_center_hole = Vec::new();
    let mut too_close = 0usize;
    let mut giran_count = 0usize;
    let mut giran_quadrants = [false; 4];
    let mid_x = (REF_MIN_X + REF_MAX_X) / 2.0;
    let mid_y = (REF_MIN_Y + REF_MAX_Y) / 2.0;
    for (i, (town, mx, my)) in all_merchants.iter().enumerate() {
        let fx = f64::from(*mx);
        let fy = f64::from(*my);
        if town == "Giran" {
            giran_count += 1;
            let in_ref_stall = fx >= REF_MIN_X + REF_MARGIN
                && fx <= REF_MAX_X - REF_MARGIN
                && fy >= REF_MIN_Y + REF_MARGIN
                && fy <= REF_MAX_Y - REF_MARGIN;
            let in_ref_hole = fx >= REF_HOLE.0 - REF_HOLE.4
                && fx <= REF_HOLE.1 + REF_HOLE.4
                && fy >= REF_HOLE.2 - REF_HOLE.4
                && fy <= REF_HOLE.3 + REF_HOLE.4;
            if !in_ref_stall {
                outside_stall.push((town.clone(), *mx, *my));
            }
            if in_ref_hole {
                in_center_hole.push((town.clone(), *mx, *my));
            }
            let q = (usize::from(fx >= mid_x) << 1) | usize::from(fy >= mid_y);
            giran_quadrants[q] = true;
        } else if let Some(plaza) = find_plaza(town) {
            if !is_stall_area(town, fx, fy) || !inside_polygon(fx, fy, plaza.boundary) {
                outside_stall.push((town.clone(), *mx, *my));
            }
            for h in plaza.holes {
                if in_hole(fx, fy, h) {
                    in_center_hole.push((town.clone(), *mx, *my));
                }
            }
        }
        for (otown, ox, oy) in &all_merchants[i + 1..] {
            if town == otown && f64::hypot(fx - f64::from(*ox), fy - f64::from(*oy)) < REF_SPACING {
                too_close += 1;
            }
        }
    }

    // Explicit Giran hole & hardcoded bounds check on ALL Registry slots + first 4 cover all 4 quadrants.
    let all_giran_slots = reg.places("Giran");
    assert!(all_giran_slots.len() >= 100);
    for p in &all_giran_slots {
        assert!(
            !in_hole(f64::from(p.loc_x), f64::from(p.loc_y), hole),
            "positive control failed: ShopPlacesRegistry returned point inside Giran hole: {p:?}"
        );
        assert!(
            f64::from(p.loc_x) >= REF_MIN_X + REF_MARGIN
                && f64::from(p.loc_x) <= REF_MAX_X - REF_MARGIN
                && f64::from(p.loc_y) >= REF_MIN_Y + REF_MARGIN
                && f64::from(p.loc_y) <= REF_MAX_Y - REF_MARGIN,
            "ShopPlacesRegistry slot outside hardcoded Giran stall area: {p:?}"
        );
    }
    let mut reg_quads = [false; 4];
    for q_idx in 0..4 {
        let slot = reg.take("Giran", &format!("oracle_reg:{q_idx}")).expect("giran slot");
        let q = (usize::from(f64::from(slot.loc_x) >= mid_x) << 1)
            | usize::from(f64::from(slot.loc_y) >= mid_y);
        reg_quads[q] = true;
    }
    assert_eq!(reg_quads, [true; 4], "first 4 Giran registry slots must cover all 4 quadrants");

    let mut failures = Vec::new();
    if giran_count < 4 {
        failures.push(format!("expected >= 4 Giran merchants seated in LivingWorld, got {giran_count}"));
    }
    if !outside_stall.is_empty() {
        failures.push(format!(
            "{}/{} merchants outside is_stall_area (incl. margin): {:?}",
            outside_stall.len(),
            all_merchants.len(),
            &outside_stall[..outside_stall.len().min(5)]
        ));
    }
    if !in_center_hole.is_empty() {
        failures.push(format!("{} merchants inside plaza hole", in_center_hole.len()));
    }
    if too_close > 0 {
        failures.push(format!("{too_close} merchant pairs closer than SPACING={SPACING}"));
    }
    if giran_quadrants != [true; 4] {
        failures.push(format!("Giran merchants ({giran_count}) missing quadrants: {giran_quadrants:?}"));
    }
    assert!(failures.is_empty(), "{}", failures.join(" | "));
}

#[test]
fn giran_shop_distribution_relocates_invalid_bot_shops_idempotently() {
    let (guard, store, world) = temp_oracle_env("giran-dist-v1");
    let db_path = guard.0.join("test.sqlite");
    let now = 10_000_000i64;

    // Seed 4 valid quadrant shops + 2 invalid controls (hole & outside boundary).
    let seeded = [
        (1u64, 1u8, "DistSellSW", 81200, 147900),
        (2, 3, "DistBuyNW", 81200, 149200),
        (3, 3, "DistBuySE", 82600, 147900),
        (4, 1, "DistSellNE", 82600, 149200),
        (5, 1, "OracleHoleBad", 81920, 148600),
        (6, 1, "OracleOutBad", 83400, 147900),
    ];
    let mut ids = Vec::new();
    for (seq, store_type, title, x, y) in seeded {
        let id = seed_bot_with_stats(
            &store,
            seq,
            "resting",
            "Giran",
            (x, y, -3466),
            "giran_dist_test",
            "{}",
            now,
        );
        ids.push((id, store_type, title, x, y));
    }
    // Insert active afk_trade_shops + afk_trade_lines rows via SQLite directly,
    // plus negative controls (player-owned Giran shop, non-Giran bot shop, empty-line bot shop).
    let (player_shop_id, dion_shop_id, empty_bot_id, null_town_bot_id, corrupt_bot_id) = {
        let conn = rusqlite::Connection::open(&db_path).expect("open sqlite for seeding");
        for &(id, store_type, title, x, y) in &ids {
            conn.execute(
                "INSERT INTO afk_trade_shops (ownerId, storeType, status, title, town, locX, locY, locZ, head, appearanceJson, packageSale, escrowAdena, revision, createdAt, updatedAt, kind, expiresAt)
                 VALUES (?1, ?2, 'active', ?3, 'Giran', ?4, ?5, -3466, 0, '{}', 0, 50000, 1, ?6, ?6, 'shop', 0)",
                rusqlite::params![id, i64::from(store_type), title, x, y, now],
            )
            .expect("insert afk_trade_shop");
            let shop_id = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO afk_trade_lines (shopId, selfId, name, count, initialCount, price, enchant, slot, stackable, createdAt, updatedAt)
                 VALUES (?1, 1864, 'Stem', 10, 10, 100, 0, 0, 1, ?2, ?2)",
                rusqlite::params![shop_id, now],
            )
            .expect("insert afk_trade_line");
        }
        conn.execute("INSERT OR IGNORE INTO accounts (username, password) VALUES ('headless_1', 'pw')", []).unwrap();
        conn.execute(
            "INSERT INTO characters (username, name, level, classId, race, sex, face, hair, hairColor, locX, locY, locZ, hp, maxHp, mp, maxMp, exp, sp)
             VALUES ('headless_1', 'HeadlessOwner', 40, 56, 4, 0, 0, 0, 0, 81300, 148000, -3466, 900, 900, 400, 400, 15422851, 0)",
            [],
        ).unwrap();
        let pid = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO afk_trade_shops (ownerId, storeType, status, title, town, locX, locY, locZ, head, appearanceJson, packageSale, escrowAdena, revision, createdAt, updatedAt, kind, expiresAt)
             VALUES (?1, 1, 'active', 'PlayerKeep', 'Giran', 81300, 148000, -3466, 0, '{}', 0, 0, 1, ?2, ?2, 'shop', 0)",
            rusqlite::params![pid, now],
        ).unwrap();
        let psid = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO afk_trade_lines (shopId, selfId, name, count, initialCount, price, enchant, slot, stackable, createdAt, updatedAt)
             VALUES (?1, 1864, 'Stem', 1, 1, 100, 0, 0, 1, ?2, ?2)",
            rusqlite::params![psid, now],
        ).unwrap();
        drop(conn);

        let dion_bot = seed_bot_with_stats(&store, 7, "resting", "Dion", (16800, 144700, -2900), "dion_shop", "{}", now);
        let empty_bot = seed_bot_with_stats(&store, 8, "merchant", "Giran", (81920, 148600, -3466), "empty_shop", "{}", now);
        let null_town_bot = seed_bot_with_stats(&store, 9, "resting", "Giran", (81920, 148600, -3466), "null_town_shop", "{}", now);
        let corrupt_bot = seed_bot_with_stats(&store, 10, "merchant", "Giran", (81571, 148602, -3466), "corrupt_shop", "{}", now);

        let conn = rusqlite::Connection::open(&db_path).expect("open sqlite for extra seeding");
        conn.execute(
            "INSERT INTO afk_trade_shops (ownerId, storeType, status, title, town, locX, locY, locZ, head, appearanceJson, packageSale, escrowAdena, revision, createdAt, updatedAt, kind, expiresAt)
             VALUES (?1, 1, 'active', 'DionKeep', 'Dion', 16800, 144700, -2900, 0, '{}', 0, 0, 1, ?2, ?2, 'shop', 0)",
            rusqlite::params![dion_bot, now],
        ).unwrap();
        let dsid = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO afk_trade_lines (shopId, selfId, name, count, initialCount, price, enchant, slot, stackable, createdAt, updatedAt)
             VALUES (?1, 1864, 'Stem', 1, 1, 100, 0, 0, 1, ?2, ?2)",
            rusqlite::params![dsid, now],
        ).unwrap();
        conn.execute(
            "INSERT INTO afk_trade_shops (ownerId, storeType, status, title, town, locX, locY, locZ, head, appearanceJson, packageSale, escrowAdena, revision, createdAt, updatedAt, kind, expiresAt)
             VALUES (?1, 1, 'active', 'EmptySkip', 'Giran', 81920, 148600, -3466, 0, '{}', 0, 0, 1, ?2, ?2, 'shop', 0)",
            rusqlite::params![empty_bot, now],
        ).unwrap();
        conn.execute(
            "INSERT INTO afk_trade_shops (ownerId, storeType, status, title, town, locX, locY, locZ, head, appearanceJson, packageSale, escrowAdena, revision, createdAt, updatedAt, kind, expiresAt)
             VALUES (?1, 1, 'active', 'NullTownMove', NULL, 81920, 148600, -3466, 0, '{}', 0, 0, 1, ?2, ?2, 'shop', 0)",
            rusqlite::params![null_town_bot, now],
        ).unwrap();
        let ntsid = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO afk_trade_lines (shopId, selfId, name, count, initialCount, price, enchant, slot, stackable, createdAt, updatedAt)
             VALUES (?1, 1864, 'Stem', 1, 1, 100, 0, 0, 1, ?2, ?2)",
            rusqlite::params![ntsid, now],
        ).unwrap();
        conn.execute(
            "INSERT INTO afk_trade_shops (ownerId, storeType, status, title, town, locX, locY, locZ, head, appearanceJson, packageSale, escrowAdena, revision, createdAt, updatedAt, kind, expiresAt)
             VALUES (?1, 1, 'active', 'CorruptKeep', 'Giran', 81571, 148602, -3466, 0, '{}', 0, 0, 1, ?2, ?2, 'shop', 0)",
            rusqlite::params![corrupt_bot, now],
        ).unwrap();
        let csid = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO afk_trade_lines (shopId, selfId, name, count, initialCount, price, enchant, slot, stackable, createdAt, updatedAt)
             VALUES (?1, -5, 'BadLine', 1, 1, 100, 0, 0, 1, ?2, ?2)",
            rusqlite::params![csid, now],
        ).unwrap();
        (psid, dsid, empty_bot, null_town_bot, corrupt_bot)
    };

    let mut config = oracle_config();
    config.bot_population.starter_bots_per_race = 0;
    let mut living = LivingWorld::default();
    living.initialize(&world, &config, &store, now);

    assert!(
        store.lock().unwrap().has_world_meta("giranShopDistributionV1").unwrap(),
        "expected giranShopDistributionV1 marker to be persisted"
    );
    // Independent hardcoded Giran plaza constants (b7df731ac ShopPlaces.js).
    const REF_MIN_X: f64 = 80911.0;
    const REF_MAX_X: f64 = 82947.0;
    const REF_MIN_Y: f64 = 147662.0;
    const REF_MAX_Y: f64 = 149550.0;
    const REF_MARGIN: f64 = 60.0;
    const REF_HOLE: (f64, f64, f64, f64, f64) = (81667.0, 82174.0, 148354.0, 148857.0, 80.0);
    const REF_SPACING: f64 = 40.0;

    let mut quads = [false; 4];
    let mid_x = (REF_MIN_X + REF_MAX_X) / 2.0;
    let mid_y = (REF_MIN_Y + REF_MAX_Y) / 2.0;
    let mut placed_after_first = Vec::new();
    for &(id, store_type, title, _, _) in &ids {
        let bot = living.bots.iter().find(|b| b.id == id).expect("loaded shop bot");
        assert_eq!(bot.activity, "merchant");
        let shop = bot.afk_shop.as_ref().expect("afk_shop attached");
        assert_eq!(shop.store_type, store_type);
        assert_eq!(shop.title, title);
        assert_eq!(shop.revision, 2, "expected revision bump after relocation");
        let fx = f64::from(bot.loc_x);
        let fy = f64::from(bot.loc_y);
        assert!(
            fx >= REF_MIN_X + REF_MARGIN
                && fx <= REF_MAX_X - REF_MARGIN
                && fy >= REF_MIN_Y + REF_MARGIN
                && fy <= REF_MAX_Y - REF_MARGIN,
            "{title} outside hardcoded Giran stall area: ({fx}, {fy})"
        );
        let in_ref_hole = fx >= REF_HOLE.0 - REF_HOLE.4
            && fx <= REF_HOLE.1 + REF_HOLE.4
            && fy >= REF_HOLE.2 - REF_HOLE.4
            && fy <= REF_HOLE.3 + REF_HOLE.4;
        assert!(!in_ref_hole, "{title} inside hardcoded Giran hole: ({fx}, {fy})");
        quads[(usize::from(fx >= mid_x) << 1) | usize::from(fy >= mid_y)] = true;
        placed_after_first.push((id, bot.loc_x, bot.loc_y, shop.revision));
    }
    for i in 0..placed_after_first.len() {
        for j in (i + 1)..placed_after_first.len() {
            let d = f64::hypot(
                f64::from(placed_after_first[i].1 - placed_after_first[j].1),
                f64::from(placed_after_first[i].2 - placed_after_first[j].2),
            );
            assert!(d >= REF_SPACING, "relocated Giran shops closer than {REF_SPACING}: {d}");
        }
    }
    assert_eq!(quads, [true; 4], "all 4 Giran quadrants must be covered");

    // Verify persisted bot_life_state and characters coordinates directly in SQLite.
    {
        let conn = rusqlite::Connection::open(&db_path).expect("open sqlite for coord check");
        for &(id, x, y, _) in &placed_after_first {
            let life_xy: (i32, i32) = conn
                .query_row("SELECT locX, locY FROM bot_life_state WHERE characterId = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap();
            let char_xy: (i32, i32) = conn
                .query_row("SELECT locX, locY FROM characters WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap();
            assert_eq!(life_xy, (x, y), "bot_life_state coords must match relocated shop");
            assert_eq!(char_xy, (x, y), "characters coords must match relocated shop");
        }
    }

    // Verify negative controls & NULL-town handling in LivingWorld::initialize.
    {
        let conn = rusqlite::Connection::open(&db_path).expect("open sqlite for neg controls");
        let (p_rev, p_x): (i64, i32) = conn
            .query_row("SELECT revision, locX FROM afk_trade_shops WHERE id = ?1", [player_shop_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((p_rev, p_x), (1, 81300), "player-owned Giran shop must stay untouched");
        let (d_rev, d_x): (i64, i32) = conn
            .query_row("SELECT revision, locX FROM afk_trade_shops WHERE id = ?1", [dion_shop_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((d_rev, d_x), (1, 16800), "non-Giran bot shop must stay untouched");
        let empty_bot = living.bots.iter().find(|b| b.id == empty_bot_id).expect("empty shop bot");
        assert!(empty_bot.merchant_title.is_none(), "empty-line DB shop must clear synthetic merchant_title");
        assert!(empty_bot.afk_shop.is_none(), "empty-line DB shop must not attach afk_shop");
        assert_eq!(empty_bot.activity, "resting", "empty-line DB shop must not stay wedged as merchant");
        let (e_rev, e_x): (i64, i32) = conn
            .query_row("SELECT revision, locX FROM afk_trade_shops WHERE ownerId = ?1", [empty_bot_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((e_rev, e_x), (1, 81920), "empty-line DB shop must not be relocated by giranShopDistributionV1");
        let corrupt_b = living.bots.iter().find(|b| b.id == corrupt_bot_id).expect("corrupt shop bot");
        assert!(corrupt_b.merchant_title.is_none(), "corrupt DB shop must clear synthetic merchant_title");
        assert!(corrupt_b.afk_shop.is_none(), "corrupt DB shop must not attach afk_shop");
        assert_eq!(corrupt_b.activity, "resting", "corrupt DB shop must not stay stuck as merchant");
        let (c_rev, c_x): (i64, i32) = conn
            .query_row("SELECT revision, locX FROM afk_trade_shops WHERE ownerId = ?1", [corrupt_bot_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((c_rev, c_x), (1, 81571), "corrupt DB shop must not be relocated by giranShopDistributionV1");
        for &(_, x, y, _) in &placed_after_first {
            let d = f64::hypot(f64::from(x - 81571), f64::from(y - 148602));
            assert!(d >= REF_SPACING, "relocated shop must respect reserved corrupt DB shop slot: {d}");
        }
        let null_bot = living.bots.iter().find(|b| b.id == null_town_bot_id).expect("null town bot");
        let nfx = f64::from(null_bot.loc_x);
        let nfy = f64::from(null_bot.loc_y);
        assert!(
            nfx >= REF_MIN_X + REF_MARGIN && nfx <= REF_MAX_X - REF_MARGIN
                && nfy >= REF_MIN_Y + REF_MARGIN && nfy <= REF_MAX_Y - REF_MARGIN
                && !(nfx >= REF_HOLE.0 - REF_HOLE.4 && nfx <= REF_HOLE.1 + REF_HOLE.4
                     && nfy >= REF_HOLE.2 - REF_HOLE.4 && nfy <= REF_HOLE.3 + REF_HOLE.4),
            "NULL-town bot shop must be relocated into valid Giran stall area: ({nfx}, {nfy})"
        );
        assert_eq!(null_bot.afk_shop.as_ref().unwrap().revision, 2);
    }

    // Re-initialize: migration marker must prevent a second relocation/revision bump.
    let mut living2 = LivingWorld::default();
    living2.initialize(&world, &config, &store, now + 5_000);
    for (id, x, y, rev) in placed_after_first {
        let bot = living2.bots.iter().find(|b| b.id == id).expect("reloaded shop bot");
        assert_eq!((bot.loc_x, bot.loc_y), (x, y), "marker must keep coords idempotent");
        assert_eq!(bot.afk_shop.as_ref().unwrap().revision, rev, "marker must prevent rev bump");
    }
}

#[test]
fn plaza_reservation_protects_open_craft_shop_and_synthetic_merchants() {
    const REF_SPACING: f64 = 40.0;
    let mut probe = l2_bot_ops_core::shop_places::ShopPlacesRegistry::new();
    super::living_world::ensure_town_shop_places(&mut probe, "Giran", None);
    let slot0 = probe.take("Giran", "probe:0").expect("Giran slot 0");
    let slot1 = probe.take("Giran", "probe:1").expect("Giran slot 1");
    let slot2 = probe.take("Giran", "probe:2").expect("Giran slot 2");

    // Part A: giranShopDistributionV1 reserves an open craftShop with town: ""
    // and does NOT reserve a closed craftShop with town: "".
    {
        let (guard, store, world) = temp_oracle_env("craft-giran-dist");
        let db_path = guard.0.join("test.sqlite");
        let mut config = oracle_config();
        config.bot_population.starter_bots_per_race = 0;
        config.bot_population.max_playing_population = 10;
        config.bot_population.max_bots = 10;
        let now = 10_000_000i64;

        let open_crafter = seed_bot_with_stats(
            &store, 1, "crafting", "Giran", (slot0.loc_x, slot0.loc_y, slot0.loc_z),
            "craft_open", r#"{"craftShop":{"open":true,"town":""}}"#, now,
        );
        let closed_crafter = seed_bot_with_stats(
            &store, 2, "crafting", "Giran", (slot1.loc_x, slot1.loc_y, slot1.loc_z),
            "craft_closed", r#"{"craftShop":{"open":false,"town":""}}"#, now,
        );
        let afk_bot = seed_bot_with_stats(
            &store, 3, "resting", "Giran", (81920, 148600, -3466),
            "afk_hole", "{}", now,
        );
        {
            let conn = rusqlite::Connection::open(&db_path).expect("open sqlite");
            conn.execute(
                "INSERT INTO afk_trade_shops (ownerId, storeType, status, title, town, locX, locY, locZ, head, appearanceJson, packageSale, escrowAdena, revision, createdAt, updatedAt, kind, expiresAt)
                 VALUES (?1, 1, 'active', 'HoleShop', 'Giran', 81920, 148600, -3466, 0, '{}', 0, 0, 1, ?2, ?2, 'shop', 0)",
                rusqlite::params![afk_bot, now],
            ).unwrap();
            let sid = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO afk_trade_lines (shopId, selfId, name, count, initialCount, price, enchant, slot, stackable, createdAt, updatedAt)
                 VALUES (?1, 1864, 'Stem', 1, 1, 100, 0, 0, 1, ?2, ?2)",
                rusqlite::params![sid, now],
            ).unwrap();
        }
        let mut living = LivingWorld::default();
        living.initialize(&world, &config, &store, now);
        let relocated = living.bots.iter().find(|b| b.id == afk_bot).expect("relocated AFK bot");
        let dist_open = f64::hypot(
            f64::from(relocated.loc_x - slot0.loc_x),
            f64::from(relocated.loc_y - slot0.loc_y),
        );
        assert!(
            dist_open >= REF_SPACING,
            "AFK shop must not overlap open craftShop with empty town (dist={dist_open})"
        );
        let dist_closed = f64::hypot(
            f64::from(relocated.loc_x - slot1.loc_x),
            f64::from(relocated.loc_y - slot1.loc_y),
        );
        assert!(
            dist_closed < REF_SPACING,
            "closed craftShop must NOT block reuse of slot 1 (dist={dist_closed})"
        );
        assert!(living.bots.iter().any(|b| b.id == open_crafter));
        assert!(living.bots.iter().any(|b| b.id == closed_crafter));
    }

    // Part B: Pass 1 / Pass 2 (no active AFK shops) reserves later-index valid
    // synthetic merchants and open craftShops before relocating an earlier-index
    // out-of-stall synthetic merchant.
    {
        let (_guard, store, world) = temp_oracle_env("craft-pass1-pass2");
        let mut config = oracle_config();
        config.bot_population.starter_bots_per_race = 0;
        config.bot_population.max_playing_population = 10;
        config.bot_population.max_bots = 10;
        let now = 10_000_000i64;

        let hole_merchant = seed_bot_with_stats(
            &store, 11, "merchant", "Giran", (81920, 148600, -3466),
            "hole_merchant", r#"{"merchantTitle":"HoleSell"}"#, now,
        );
        let seated_merchant = seed_bot_with_stats(
            &store, 12, "merchant", "Giran", (slot0.loc_x, slot0.loc_y, slot0.loc_z),
            "seated_merchant", r#"{"merchantTitle":"SeatedSell"}"#, now,
        );
        let open_crafter = seed_bot_with_stats(
            &store, 13, "crafting", "Giran", (slot1.loc_x, slot1.loc_y, slot1.loc_z),
            "craft_open_p2", r#"{"craftShop":{"open":true,"town":""}}"#, now,
        );
        let field_merchant = seed_bot_with_stats(
            &store, 14, "merchant", "Talking Island", (-71_313, 258_271, -3104),
            "field_merchant", r#"{"merchantTitle":"FieldSell"}"#, now,
        );
        let mut living = LivingWorld::default();
        living.initialize(&world, &config, &store, now);

        let moved = living.bots.iter().find(|b| b.id == hole_merchant).expect("hole merchant");
        assert_ne!(
            (moved.loc_x, moved.loc_y),
            (81920, 148600),
            "Pass 2 must relocate out-of-stall synthetic merchant out of central hole"
        );
        assert!(
            l2_bot_ops_core::shop_places::is_stall_area(
                "Giran",
                f64::from(moved.loc_x),
                f64::from(moved.loc_y),
            ),
            "relocated hole_merchant must land inside Giran stall area: ({}, {})",
            moved.loc_x,
            moved.loc_y
        );
        assert_eq!(
            (moved.loc_x, moved.loc_y),
            (slot2.loc_x, slot2.loc_y),
            "Pass 1 must reserve slot0/slot1 before Pass 2 relocates hole_merchant onto slot2"
        );
        let d_merch = f64::hypot(
            f64::from(moved.loc_x - slot0.loc_x),
            f64::from(moved.loc_y - slot0.loc_y),
        );
        let d_craft = f64::hypot(
            f64::from(moved.loc_x - slot1.loc_x),
            f64::from(moved.loc_y - slot1.loc_y),
        );
        assert!(d_merch >= REF_SPACING, "relocated merchant overlapped later synthetic merchant: {d_merch}");
        assert!(d_craft >= REF_SPACING, "relocated merchant overlapped later open craftShop: {d_craft}");
        let stay_m = living.bots.iter().find(|b| b.id == seated_merchant).expect("seated merchant");
        assert_eq!((stay_m.loc_x, stay_m.loc_y), (slot0.loc_x, slot0.loc_y));
        let stay_c = living.bots.iter().find(|b| b.id == open_crafter).expect("open crafter");
        assert_eq!((stay_c.loc_x, stay_c.loc_y), (slot1.loc_x, slot1.loc_y));
        let stay_f = living.bots.iter().find(|b| b.id == field_merchant).expect("field merchant");
        assert_eq!(
            (stay_f.loc_x, stay_f.loc_y),
            (-71_313, 258_271),
            "off-plaza field merchant must keep persisted coordinates"
        );
    }
}

#[test]
fn oracle_hot_bot_never_walks_straight_through_wall() {
    let (guard, store, world) = temp_oracle_env("hot-wall");
    let geo_dir = guard.0.join("geodata");
    std::fs::create_dir_all(&geo_dir).expect("create geodata dir");

    // Always write a real disk-backed 20_18.l2j wall region so the server's
    // background NativeGeodata worker loads the exact same wall from disk.
    let (_idx, bytes) = build_l2j_region_bytes(-200, 200, |bx, by| bx == 10 && by == 10);
    std::fs::write(geo_dir.join("20_18.l2j"), &bytes).expect("write disk 20_18.l2j");

    let mut geo = NativeGeodata::new(geo_dir.clone());
    assert!(
        geo.has_region_for(10 * 128 + 64, 10 * 128 + 64),
        "oracle setup failed: disk-backed 20_18.l2j did not load"
    );

    let start = (8 * 128 + 64, 10 * 128 + 64, -200);
    let blocked_goal = (12 * 128 + 64, 10 * 128 + 64, -200);
    let open_goal = (8 * 128 + 64, 13 * 128 + 64, -200);

    assert!(
        !geo.can_walk_straight(start, blocked_goal),
        "oracle setup failed: start->blocked_goal must be blocked by disk geodata"
    );
    assert!(
        geo.can_walk_straight(start, open_goal),
        "oracle setup failed: start->open_goal must be clear"
    );

    let mut config = oracle_config();
    config.geodata_dir = geo_dir;
    config.bot_population.starter_bots_per_race = 0;
    config.bot_population.max_playing_population = 2;
    config.bot_population.max_bots = 2;
    let now = 10_000_000i64;

    let wall_bot_id = seed_bot_with_stats(&store, 201, "hunting", "Giran", start, "wall_test", "{}", now);
    let open_bot_id = seed_bot_with_stats(&store, 202, "hunting", "Giran", start, "open_test", "{}", now);

    let mut living = LivingWorld::default();
    living.initialize(&world, &config, &store, now);
    living.wave = None;
    living.next_persist_ms = now + 1_000_000;

    if let Some(b) = living.bots.iter_mut().find(|b| b.id == wall_bot_id) {
        b.target_x = blocked_goal.0;
        b.target_y = blocked_goal.1;
        b.target_z = blocked_goal.2;
        b.move_from = start;
        b.move_started_ms = now;
        b.move_ends_ms = now;
        b.next_resolve_ms = i64::MAX;
        b.route.clear();
    }
    if let Some(b) = living.bots.iter_mut().find(|b| b.id == open_bot_id) {
        b.target_x = open_goal.0;
        b.target_y = open_goal.1;
        b.target_z = open_goal.2;
        b.move_from = start;
        b.move_started_ms = now;
        b.move_ends_ms = now;
        b.next_resolve_ms = i64::MAX;
        b.route.clear();
    }

    // Phase 1: wait (bounded 3s deadline) for the background geodata worker to
    // load 20_18.l2j and arm approved legs (move_ends_ms > move_started_ms) on
    // both bots without advancing simulated time past the first tick.
    let observer = vec![(999_999i64, f64::from(start.0), f64::from(start.1))];
    let mut prev_wall = start;
    let mut crossed_wall = false;
    let mut wall_moved = false;
    let mut open_moved = false;
    let mut wall_armed = false;
    let mut open_armed = false;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while std::time::Instant::now() < deadline && (!wall_armed || !open_armed) {
        living.tick(&world, &config, &store, now + 1_000, &observer);
        if let Some(b) = living.bots.iter().find(|b| b.id == wall_bot_id) {
            wall_armed = b.move_ends_ms > b.move_started_ms;
            let cur = (b.loc_x, b.loc_y, b.loc_z);
            if cur != prev_wall {
                wall_moved = true;
                if !geo.can_walk_straight(prev_wall, cur) {
                    crossed_wall = true;
                }
            }
            prev_wall = cur;
        }
        if let Some(b) = living.bots.iter().find(|b| b.id == open_bot_id) {
            open_armed = b.move_ends_ms > b.move_started_ms;
            if b.loc_y > start.1 {
                open_moved = true;
            }
        }
        if !wall_armed || !open_armed {
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    }
    assert!(wall_armed, "blocked hot bot must receive an approved detour leg within 3s");
    assert!(open_armed, "open hot bot must receive an approved straight leg within 3s");

    // Phase 2: advance simulated ticks until wall_bot clears the east face of
    // block (10, 10) (x > 10*128 + 128 = 1408) or hits the step cap.
    let wall_east_edge = 10 * 128 + 128;
    let mut wall_cleared_obstacle = prev_wall.0 > wall_east_edge;
    for step in 2..=30i64 {
        living.tick(&world, &config, &store, now + step * 1_000, &observer);
        if let Some(b) = living.bots.iter().find(|b| b.id == wall_bot_id) {
            let cur = (b.loc_x, b.loc_y, b.loc_z);
            if cur != prev_wall {
                wall_moved = true;
                if !geo.can_walk_straight(prev_wall, cur) {
                    crossed_wall = true;
                }
                if cur.0 > wall_east_edge {
                    wall_cleared_obstacle = true;
                }
            }
            prev_wall = cur;
        }
        if let Some(b) = living.bots.iter().find(|b| b.id == open_bot_id) {
            if b.loc_y > start.1 {
                open_moved = true;
            }
        }
        if wall_cleared_obstacle && open_moved {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    assert!(
        open_moved,
        "positive control failed: unobstructed hot bot must move north toward open goal"
    );
    assert!(
        wall_moved && wall_cleared_obstacle,
        "blocked hot bot must reroute past wall block (10,10) x>{wall_east_edge}, ended at {prev_wall:?}"
    );
    assert!(
        !crossed_wall,
        "hot bot walked straight through a blocked disk geodata wall from {start:?} toward {blocked_goal:?}"
    );
}
