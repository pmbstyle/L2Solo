//! Live no-bots player-core smoke suite (ported from `scripts/live-no-bots-smoke.js`).

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use rusqlite::params;
use serde_json::Value;

use crate::checker::current_env_map;
use crate::perf::http_get_local;
use crate::server_harness::{HarnessOptions, ServerHarness};
use crate::smokes::{
    console_messages, ensure_account, ensure_char, err_msg, get_char_id, insert_item, kill_mob,
    latest_user_info, login_and_read, msg_int_args, open_db, query_item_amount, select_target,
    set_char_state, wait_for_char_progress_id, wait_for_mob, with_tail, SmokeConfig, SmokeResult,
    SuiteCtx,
};

const GREMLIN_TEMPLATE_ID: i32 = 5198;
const MINIA_TEMPLATE_ID: i32 = 7029;
const ARROWHEAD_ID: i64 = 963;
const ADENA_ID: i64 = 57;
const HUNT_SPOT: (i32, i32, i32) = (-71338, 258271, -3104);
const TOWN_SPOT: (i32, i32, i32) = (-83175, 243065, -3718);
const ACCOUNT: &str = "nobots_probe_1";
const CHAR_NAME: &str = "NoBotsProbe";
const QUEST_LEVEL: i64 = 10;
const QUEST_START_EXP: i64 = 48229;
const QUEST_REWARD_EXP: i32 = 2000;

fn http_json(port: u16, route: &str) -> Result<Value, String> {
    let (status, body) = http_get_local(port, route, Duration::from_secs(5))?;
    if status != 200 {
        return Err(format!("{route} returned HTTP {status}"));
    }
    serde_json::from_slice(&body).map_err(|e| format!("{route} invalid JSON: {e}"))
}

fn wait_for_live_observer(port: u16, timeout: Duration) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    let mut last_epoch = None;
    while Instant::now() < deadline {
        if let Ok(status) = http_json(port, "/observer/api/world/status") {
            let epoch = status.get("epoch").and_then(Value::as_str).map(ToString::to_string);
            if epoch.as_deref().is_some_and(|e| e.starts_with("native-")) {
                return Ok(());
            }
            last_epoch = epoch;
        }
        thread::sleep(Duration::from_millis(150));
    }
    Err(format!(
        "Observer did not publish native live projection (last epoch={last_epoch:?})"
    ))
}

fn wait_for_log_contains(harness: &ServerHarness, timeout: Duration) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if harness.saw_bots_disabled_ready() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(50));
    }
    Err(format!(
        "Server log did not contain 'l2-server ready: ... bots=disabled'; tail: {}",
        harness.log_tail()
    ))
}

struct BotStateSnapshot {
    bot_counts: BTreeMap<String, i64>,
    fixed_counts: BTreeMap<String, i64>,
    bot_characters: i64,
}

fn read_bot_state(db_path: &Path) -> Result<BotStateSnapshot, String> {
    let conn = open_db(db_path)?;
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name GLOB 'bot_*' ORDER BY name")
        .map_err(|e| format!("Query bot_* tables: {e}"))?;
    let tables: Vec<String> = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|e| format!("List bot_* tables: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Collect bot_* tables: {e}"))?;
    drop(stmt);

    let count_table = |tbl: &str| -> Result<i64, String> {
        let escaped = tbl.replace('"', "\"\"");
        conn.query_row(&format!("SELECT COUNT(*) FROM \"{escaped}\""), [], |r| r.get::<_, i64>(0))
            .map_err(|e| format!("COUNT {tbl}: {e}"))
    };

    let mut bot_counts = BTreeMap::new();
    for t in tables {
        bot_counts.insert(t.clone(), count_table(&t)?);
    }
    let mut fixed_counts = BTreeMap::new();
    for t in [
        "characters",
        "clans",
        "clan_simulation_clans",
        "afk_trade_shops",
        "afk_trade_lines",
    ] {
        fixed_counts.insert(t.to_string(), count_table(t)?);
    }
    let bot_characters = conn
        .query_row(
            "SELECT COUNT(*) FROM characters WHERE username LIKE 'bot\\_%' ESCAPE '\\'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .map_err(|e| format!("COUNT bot_* characters: {e}"))?;
    Ok(BotStateSnapshot {
        bot_counts,
        fixed_counts,
        bot_characters,
    })
}

fn seed_legacy_clan_fixture(db_path: &Path, player_char_id: i64) -> Result<(), String> {
    let conn = open_db(db_path)?;
    conn.execute(
        "INSERT OR IGNORE INTO accounts(username, password) VALUES ('bot_legacy_2', '')",
        [],
    )
    .map_err(|e| format!("Seed legacy account: {e}"))?;
    conn.execute(
        "INSERT INTO characters(username, name, classId, race, level, hp, maxHp, mp, maxMp, sex, face, hair, hairColor, locX, locY, locZ) \
         VALUES ('bot_legacy_2', 'LegacyBot2', 0, 0, 10, 400, 400, 300, 300, 0, 0, 0, 0, -71338, 258271, -3104)",
        [],
    )
    .map_err(|e| format!("Seed legacy bot char: {e}"))?;
    let bot_id = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO clans(name, level, leaderId) VALUES ('LegacyClan2', 0, ?1)",
        params![bot_id],
    )
    .map_err(|e| format!("Seed legacy clan: {e}"))?;
    let legacy_clan_id = conn.last_insert_rowid();
    conn.execute(
        "UPDATE characters SET clanId = ?1, clanPrivileges = 2047 WHERE id = ?2",
        params![legacy_clan_id, bot_id],
    )
    .map_err(|e| format!("Attach legacy bot clan: {e}"))?;
    conn.execute(
        "INSERT INTO bot_life_state(characterId, accountName, characterName, level, exp, sp, adena, activity, phase, \
         locX, locY, locZ, hp, maxHp, mp, maxMp, statsJson, updatedAt) \
         VALUES (?1, 'bot_legacy_2', 'LegacyBot2', 10, 500, 0, 0, 'hunting', 'cold', -71338, 258271, -3104, 400, 400, 300, 300, '{}', 1)",
        params![bot_id],
    )
    .map_err(|e| format!("Seed legacy bot_life_state: {e}"))?;
    conn.execute(
        "INSERT INTO clans(name, level, leaderId) VALUES ('PlayerClan', 0, ?1)",
        params![player_char_id],
    )
    .map_err(|e| format!("Seed player clan: {e}"))?;
    let player_clan_id = conn.last_insert_rowid();
    conn.execute(
        "UPDATE characters SET clanId = ?1, clanPrivileges = 2047 WHERE id = ?2",
        params![player_clan_id, player_char_id],
    )
    .map_err(|e| format!("Attach player clan: {e}"))?;
    Ok(())
}

fn is_json_num(v: Option<&Value>, expected: f64) -> bool {
    v.and_then(Value::as_f64).is_some_and(|n| n == expected)
}

fn is_json_zero(v: Option<&Value>) -> bool {
    is_json_num(v, 0.0)
}

fn check_zero_population(status: &Value, label: &str) -> Result<(), String> {
    let pop = status
        .get("population")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{label}: missing population object"))?;
    for key in [
        "hot", "active", "warm", "cold", "parties", "merchants", "services", "total", "persisted",
    ] {
        let val = pop.get(key);
        if !is_json_zero(val) {
            return Err(format!("{label}: population.{key} expected 0, got {val:?}"));
        }
    }
    Ok(())
}

pub fn run(config: &SmokeConfig, ctx: &mut SuiteCtx) -> SmokeResult {
    let profile = config.repo_root.join("config/profiles/c4-player.ini");
    if !profile.is_file() {
        return Err(err_msg(format!(
            "No-bots profile not found: {}",
            profile.display()
        )));
    }
    let env = current_env_map();
    let opts = HarnessOptions {
        data_dir: Some(config.effective_data_dir()),
        ini_content: None,
        config_path: Some(profile),
        require_observer: true,
        temp_prefix: "l2-smoke-no-bots-",
    };
    let mut harness = ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(30),
        &env,
    )
    .map_err(err_msg)?;
    let db_path = harness.db_path().to_path_buf();
    let game_port = harness.game_port();
    let obs_port = harness.observer_port();
    let timeout = config.timeout;
    ctx.pass(
        "boot isolated no-bots server on ephemeral ports",
        Some(format!("auth={} game={game_port} obs={obs_port}", harness.auth_port())),
    );

    if harness.is_external() {
        if !ctx.quiet {
            println!("[SKIP] no-bots: startup log check skipped on external endpoint");
        }
    } else {
        wait_for_log_contains(&harness, Duration::from_secs(5))
            .map_err(|e| with_tail(e, &harness))?;
        ctx.pass("startup log advertises bots=disabled", None);
    }

    let check_observer = !harness.is_external() || obs_port > 0;
    if check_observer {
        wait_for_live_observer(obs_port, Duration::from_secs(10)).map_err(|e| with_tail(e, &harness))?;
        thread::sleep(Duration::from_millis(1200));
    } else if !ctx.quiet {
        println!("[SKIP] no-bots: observer HTTP checks skipped on external endpoint (no observer port)");
    }

    // 1. Fresh DB empty.
    let initial = read_bot_state(&db_path).map_err(|e| with_tail(e, &harness))?;
    if !initial.bot_counts.contains_key("bot_life_state")
        || !initial.bot_counts.contains_key("bot_background_parties")
    {
        return Err(with_tail("Missing expected bot_* schema tables", &harness));
    }
    for (tbl, cnt) in initial.bot_counts.iter().chain(initial.fixed_counts.iter()) {
        if *cnt != 0 {
            return Err(with_tail(format!("Table {tbl} must start empty, got {cnt}"), &harness));
        }
    }
    if initial.bot_characters != 0 {
        return Err(with_tail("No bot_* characters may exist", &harness));
    }
    ctx.pass(
        "fresh DB has 0 characters/clans/bot_* rows and 0 AFK shops",
        Some(format!("botTables={}", initial.bot_counts.len())),
    );

    // 2. Observer reports zero bots/merchants/clans.
    if check_observer {
        let status = http_json(obs_port, "/observer/api/world/status").map_err(|e| with_tail(e, &harness))?;
        check_zero_population(&status, "initial status").map_err(|e| with_tail(e, &harness))?;
        let bootstrap = http_json(obs_port, "/observer/api/world/bootstrap").map_err(|e| with_tail(e, &harness))?;
        let snapshot = http_json(obs_port, "/observer/api/snapshot").map_err(|e| with_tail(e, &harness))?;
        let market = http_json(obs_port, "/observer/api/market").map_err(|e| with_tail(e, &harness))?;
        let clans = http_json(obs_port, "/observer/api/clans").map_err(|e| with_tail(e, &harness))?;
        let clan_wars = http_json(obs_port, "/observer/api/clans/wars").map_err(|e| with_tail(e, &harness))?;
        if bootstrap.get("bots").and_then(Value::as_array).is_none_or(|a| !a.is_empty())
            || bootstrap.get("players").and_then(Value::as_array).is_none_or(|a| !a.is_empty())
            || snapshot.get("bots").and_then(Value::as_array).is_none_or(|a| !a.is_empty())
            || snapshot.get("players").and_then(Value::as_array).is_none_or(|a| !a.is_empty())
            || !is_json_zero(snapshot.pointer("/population/merchants"))
            || market.get("stores").and_then(Value::as_array).is_none_or(|a| !a.is_empty())
            || market.get("items").and_then(Value::as_array).is_none_or(|a| !a.is_empty())
            || market.pointer("/transactions/recent").and_then(Value::as_array).is_none_or(|a| !a.is_empty())
            || clans.get("total").and_then(Value::as_i64) != Some(0)
            || clans.get("clans").and_then(Value::as_array).is_none_or(|a| !a.is_empty())
            || clan_wars.get("enabled").and_then(Value::as_bool) != Some(false)
        {
            return Err(with_tail("Observer initial no-bots state mismatch", &harness));
        }
        ctx.pass("observer reports 0 bot population, 0 merchants, 0 AFK stores, 0 clans", None);
    }

    // 3. Create char over TCP + kill Gremlin.
    ensure_account(&db_path, ACCOUNT).map_err(|e| with_tail(e, &harness))?;
    ensure_char(game_port, ACCOUNT, CHAR_NAME, timeout).map_err(|e| with_tail(e, &harness))?;
    let char_id = get_char_id(&db_path, CHAR_NAME).map_err(|e| with_tail(e, &harness))?;
    set_char_state(&db_path, char_id, HUNT_SPOT.0, HUNT_SPOT.1, HUNT_SPOT.2, 1, 0, 0, 120, 126, 36, 38)
        .map_err(|e| with_tail(e, &harness))?;
    let (mut hunter, h_ui) = login_and_read(game_port, ACCOUNT, true, 900, timeout).map_err(|e| with_tail(e, &harness))?;
    if (h_ui.level, h_ui.exp, h_ui.sp) != (Some(1), Some(0), Some(0)) {
        return Err(with_tail("Player must enter at 1/0/0", &harness));
    }
    let gremlin = wait_for_mob(&mut hunter, GREMLIN_TEMPLATE_ID, true, &HashSet::new(), 700.0, Duration::from_secs(8))
        .map_err(|e| with_tail(e, &harness))?;
    let (seq_atk, die_pkt) = kill_mob(&mut hunter, &gremlin, Duration::from_secs(20), 1000)
        .map_err(|e| with_tail(e, &harness))?;
    let m95 = console_messages(hunter.packet_log(), seq_atk, Some(95));
    if m95.is_empty() || msg_int_args(&m95[0].1) != vec![29, 2] {
        return Err(with_tail(format!("Gremlin kill reward mismatch: {m95:?}"), &harness));
    }
    let _ = wait_for_char_progress_id(&db_path, char_id, Duration::from_secs(8), |r| {
        r.level == 1 && r.exp == 29 && r.sp == 2
    })
    .map_err(|e| with_tail(e, &harness))?;
    let post_ui = latest_user_info(&hunter.packets_from(die_pkt.seq).cloned().collect::<Vec<_>>());
    if post_ui.and_then(|(_, u)| u.exp) != Some(29) {
        return Err(with_tail("UserInfo must reflect 29 EXP", &harness));
    }
    hunter.logout_graceful(Duration::from_millis(1500));
    ctx.pass("player killed Gremlin over TCP for 29 EXP / 2 SP", None);

    // 4. Q303 start & turn-in at Minia.
    set_char_state(
        &db_path,
        char_id,
        TOWN_SPOT.0,
        TOWN_SPOT.1,
        TOWN_SPOT.2,
        QUEST_LEVEL,
        QUEST_START_EXP,
        0,
        400,
        400,
        300,
        300,
    )
    .map_err(|e| with_tail(e, &harness))?;
    insert_item(&db_path, char_id, ARROWHEAD_ID, "Arrowhead", 10, false, 0)
        .map_err(|e| with_tail(e, &harness))?;
    let (mut hero, hero_ui) = login_and_read(game_port, ACCOUNT, true, 900, timeout).map_err(|e| with_tail(e, &harness))?;
    if (hero_ui.level, hero_ui.exp) != (Some(QUEST_LEVEL as i32), Some(QUEST_START_EXP as i32)) {
        return Err(with_tail("Quest hero must enter at 10/48229", &harness));
    }
    let minia = wait_for_mob(&mut hero, MINIA_TEMPLATE_ID, false, &HashSet::new(), 900.0, Duration::from_secs(9))
        .map_err(|e| with_tail(e, &harness))?;
    select_target(&mut hero, minia.object_id, minia.x, minia.y, minia.z, Duration::from_secs(3))
        .map_err(|e| with_tail(e, &harness))?;
    let html_seq = hero.next_seq();
    hero.action(minia.object_id, minia.x, minia.y, minia.z, false)
        .map_err(|e| with_tail(e, &harness))?;
    let _ = hero.wait_packet(html_seq, Duration::from_secs(5), |p| p.opcode == Some(0x0f))
        .map_err(|e| with_tail(e, &harness))?;
    hero.bypass("quest 303 start").map_err(|e| with_tail(e, &harness))?;
    hero.pump(Duration::from_millis(500));
    let turn_seq = hero.next_seq();
    hero.bypass("quest 303 show_quest").map_err(|e| with_tail(e, &harness))?;
    let q95_pkt = hero
        .wait_packet(turn_seq, Duration::from_secs(9), |p| {
            p.opcode == Some(0x64)
                && crate::wire_client::decode_system_message(&p.body)
                    .is_ok_and(|m| m.message_id == 95)
        })
        .map_err(|e| with_tail(e, &harness))?;
    let q95 = crate::wire_client::decode_system_message(&q95_pkt.body)
        .map_err(|e| with_tail(e.to_string(), &harness))?;
    hero.pump(Duration::from_millis(900));
    if msg_int_args(&q95) != vec![QUEST_REWARD_EXP, 0] {
        return Err(with_tail(format!("Q303 reward args mismatch: {q95:?}"), &harness));
    }
    let _ = wait_for_char_progress_id(&db_path, char_id, Duration::from_secs(8), |r| {
        r.level == QUEST_LEVEL && r.exp == QUEST_START_EXP + i64::from(QUEST_REWARD_EXP) && r.sp == 0
    })
    .map_err(|e| with_tail(e, &harness))?;
    if query_item_amount(&db_path, char_id, ARROWHEAD_ID).map_err(|e| with_tail(e, &harness))? != 0
        || query_item_amount(&db_path, char_id, ADENA_ID).map_err(|e| with_tail(e, &harness))? < 1000
    {
        return Err(with_tail("Q303 arrowhead consumption / Adena grant mismatch", &harness));
    }
    hero.logout_graceful(Duration::from_millis(1500));
    ctx.pass("Q303 quest start/turn-in over TCP granted 2000 EXP, 0 SP and 1000 Adena", None);

    // 5. Bot state still empty after player activity.
    thread::sleep(Duration::from_millis(1500));
    let final_db = read_bot_state(&db_path).map_err(|e| with_tail(e, &harness))?;
    for (tbl, cnt) in &final_db.bot_counts {
        if *cnt != 0 {
            return Err(with_tail(format!("Bot table {tbl} grew to {cnt}"), &harness));
        }
    }
    for tbl in [
        "clans",
        "clan_simulation_clans",
        "afk_trade_shops",
        "afk_trade_lines",
    ] {
        if final_db.fixed_counts.get(tbl).copied().unwrap_or(-1) != 0 {
            return Err(with_tail(format!("Table {tbl} must stay empty"), &harness));
        }
    }
    if final_db.fixed_counts.get("characters").copied() != Some(1) || final_db.bot_characters != 0 {
        return Err(with_tail("Only the player character may exist", &harness));
    }
    if check_observer {
        let f_status = http_json(obs_port, "/observer/api/world/status").map_err(|e| with_tail(e, &harness))?;
        check_zero_population(&f_status, "final status").map_err(|e| with_tail(e, &harness))?;
        let f_snap = http_json(obs_port, "/observer/api/snapshot").map_err(|e| with_tail(e, &harness))?;
        let f_market = http_json(obs_port, "/observer/api/market").map_err(|e| with_tail(e, &harness))?;
        if f_snap.get("bots").and_then(Value::as_array).is_none_or(|a| !a.is_empty())
            || f_snap.get("players").and_then(Value::as_array).is_none_or(|a| !a.is_empty())
            || f_market.get("stores").and_then(Value::as_array).is_none_or(|a| !a.is_empty())
        {
            return Err(with_tail("Final observer snapshot/market must have 0 bots, 0 players, and 0 AFK stores", &harness));
        }
        ctx.pass("no bot rows, merchants, or observer population appeared after player activity", None);
    } else {
        ctx.pass("no bot rows or merchants appeared after player activity", None);
    }

    // 6. Legacy DB fixture: old bot rows preserved but excluded; genuine player clan reported.
    if harness.is_external() {
        if !ctx.quiet {
            println!("[SKIP] no-bots: log-tail and legacy restart checks skipped on external endpoint");
        }
        harness.shutdown();
        return Ok(());
    }
    let stop1 = harness.stop_strict("first shutdown").map_err(err_msg)?;
    if !stop1.saw_bots_disabled_ready {
        return Err(err_msg("First boot startup log missing 'l2-server ready: ... bots=disabled'"));
    }
    if let Some(err_line) = stop1.first_error_line {
        return Err(err_msg(format!(
            "First boot server log contained error/panic: {err_line}"
        )));
    }
    seed_legacy_clan_fixture(&db_path, char_id).map_err(err_msg)?;
    harness.restart(Duration::from_secs(30)).map_err(err_msg)?;
    let leg_obs = harness.observer_port();
    wait_for_live_observer(leg_obs, Duration::from_secs(10)).map_err(|e| with_tail(e, &harness))?;
    thread::sleep(Duration::from_millis(1200));

    let leg_clans = http_json(leg_obs, "/observer/api/clans").map_err(|e| with_tail(e, &harness))?;
    let leg_clans_arr = leg_clans
        .get("clans")
        .and_then(Value::as_array)
        .ok_or_else(|| with_tail(format!("Legacy observer clans missing array: {leg_clans}"), &harness))?;
    if !is_json_num(leg_clans.get("total"), 1.0)
        || leg_clans_arr.len() != 1
        || !is_json_num(leg_clans.pointer("/totals/autonomous"), 0.0)
        || !is_json_num(leg_clans.pointer("/totals/playerManaged"), 1.0)
        || !is_json_num(leg_clans.pointer("/totals/bots"), 0.0)
        || !is_json_num(leg_clans.pointer("/totals/players"), 1.0)
    {
        return Err(with_tail(format!("Legacy observer clans mismatch: {leg_clans}"), &harness));
    }
    let clan0 = leg_clans
        .pointer("/clans/0")
        .ok_or_else(|| with_tail("Missing player clan entry", &harness))?;
    if clan0.get("name").and_then(Value::as_str) != Some("PlayerClan")
        || clan0.get("playerManaged").and_then(Value::as_bool) != Some(true)
        || clan0.get("autonomous").and_then(Value::as_bool) != Some(false)
        || !is_json_num(clan0.get("bots"), 0.0)
        || !is_json_num(clan0.get("players"), 1.0)
    {
        return Err(with_tail(format!("Legacy player clan view mismatch: {clan0}"), &harness));
    }
    let leg_db = read_bot_state(&db_path).map_err(|e| with_tail(e, &harness))?;
    if leg_db.fixed_counts.get("clans").copied() != Some(2)
        || leg_db.fixed_counts.get("characters").copied() != Some(2)
        || leg_db.bot_counts.get("bot_life_state").copied() != Some(1)
        || leg_db.bot_characters != 1
    {
        return Err(with_tail("Legacy DB rows must be preserved untouched", &harness));
    }
    let leg_status = http_json(leg_obs, "/observer/api/world/status").map_err(|e| with_tail(e, &harness))?;
    check_zero_population(&leg_status, "legacy status").map_err(|e| with_tail(e, &harness))?;
    let leg_snap = http_json(leg_obs, "/observer/api/snapshot").map_err(|e| with_tail(e, &harness))?;
    if leg_snap
        .get("bots")
        .and_then(Value::as_array)
        .is_none_or(|a| !a.is_empty())
    {
        return Err(with_tail(format!("Legacy observer snapshot must have 0 bots: {leg_snap}"), &harness));
    }
    ctx.pass("legacy bot clan/bot_life_state rows preserved but excluded; player clan reported", None);

    // 7. Clean shutdown + sticky full-session log check across the entire boot.
    let stop2 = harness.stop_strict("final shutdown").map_err(err_msg)?;
    if !stop2.saw_bots_disabled_ready {
        return Err(err_msg("Restarted boot startup log missing 'l2-server ready: ... bots=disabled'"));
    }
    if let Some(err_line) = stop2.first_error_line {
        return Err(err_msg(format!(
            "Restarted boot server log contained error/panic: {err_line}"
        )));
    }
    ctx.pass("clean shutdown with no server log errors", Some(format!("exit={:?}", stop2.exit_code)));
    harness.shutdown();
    Ok(())
}
