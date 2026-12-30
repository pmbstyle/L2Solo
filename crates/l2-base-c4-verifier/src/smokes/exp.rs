//! Live TCP EXP/SP and level-up smoke suite (ported from `scripts/live-exp-smoke.js`).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use crate::checker::current_env_map;
use crate::server_harness::{HarnessOptions, ServerHarness};
use crate::smokes::{
    console_messages, ensure_account, ensure_char, err_msg, get_char_id, get_char_progress_by_name,
    kill_mob, latest_user_info, login_and_read, msg_int_args, set_char_state,
    wait_for_char_progress, wait_for_mob, with_tail, SmokeConfig, SmokeResult, SuiteCtx,
};
use crate::wire_client::{
    decode_social_action, decode_status_update, is_ex_storage_max_count, LoggedPacket,
    UserInfoHeader,
};

const GREMLIN_TEMPLATE_ID: i32 = 5198;
const HUNT_SPOT: (i32, i32, i32) = (-71338, 258271, -3104);
const SAFE_SPOT: (i32, i32, i32) = (-81392, 243424, -3720);
const KILLER_ACCOUNT: &str = "exp_probe_1";
const KILLER_NAME: &str = "ExpProbe1";
const BYSTANDER_ACCOUNT: &str = "exp_probe_2";
const BYSTANDER_NAME: &str = "ExpProbe2";
const FRESH_EXP: i64 = 29;
const FRESH_SP: i64 = 2;
const LEVEL_UP_SEED_EXP: i64 = 50;
const LEVEL_UP_LEVEL: i64 = 2;
const LEVEL_UP_EXP: i64 = 79;
const LEVEL_UP_SP: i64 = 2;
const LEVEL_UP_MAX_HP: i32 = 145;
const LEVEL_UP_MAX_MP: i32 = 45;

const FULL_STATUS_ATTRS: [i32; 22] = [
    0x01, 0x02, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17,
    0x18, 0x19, 0x1a, 0x1b, 0x21, 0x22,
];

fn exp_ini() -> String {
    "[AuthServer]\n\
     hostname = 127.0.0.1\n\
     port = 0\n\
     [GameServer]\n\
     hostname = 127.0.0.1\n\
     port = 0\n\
     allowDirectZeroAuth = true\n\
     [WorldObserver]\n\
     enabled = false\n\
     [BotPopulation]\n\
     enabled = false\n\
     [ClanSimulation]\n\
     enabled = false\n\
     [Sieges]\n\
     enabled = false\n\
     [ClanWars]\n\
     enabled = false\n\
     [SevenSigns]\n\
     enabled = false\n\
     [General]\n\
     maxLevel = 78\n\
     progressionPreset = x1\n\
     expRate = 1.0\n\
     spRate = 1.0\n"
        .to_string()
}

fn verify_gremlin_catalog_and_exp_table(data_dir: &Path) -> Result<(), String> {
    let mut found_exp_table = false;
    for rel in [
        "Templates/Experience/experience.json",
        "Templates/experience.json",
    ] {
        let p = data_dir.join(rel);
        if p.is_file() {
            let text = fs::read_to_string(&p).map_err(|e| format!("Read {}: {e}", p.display()))?;
            if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&text) {
                if arr.len() >= 2 {
                    found_exp_table = true;
                    break;
                }
            }
        }
    }
    if !found_exp_table {
        return Err("experience table missing from data/Templates/Experience/experience.json".to_string());
    }

    let npcs_dir = data_dir.join("Npcs");
    let entries = fs::read_dir(&npcs_dir)
        .map_err(|e| format!("Read {}: {e}", npcs_dir.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(Value::Array(list)) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        for npc in list {
            if npc.get("selfId").and_then(Value::as_i64) == Some(i64::from(GREMLIN_TEMPLATE_ID)) {
                let level = npc
                    .pointer("/template/level")
                    .and_then(Value::as_i64)
                    .unwrap_or(1)
                    .max(1);
                let exp = npc
                    .pointer("/rewards/exp")
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite())
                    .unwrap_or(0.0)
                    .max(0.0);
                let sp = npc
                    .pointer("/rewards/sp")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .max(0);
                let granted_exp = ((level * level) as f64 * exp).round() as i64;
                if granted_exp != FRESH_EXP || sp != FRESH_SP {
                    return Err(format!(
                        "C4 reference reward sanity failed for Gremlin: expected 29/2, got {granted_exp}/{sp}"
                    ));
                }
                return Ok(());
            }
        }
    }
    Err("Gremlin (5198) reward row missing from data/Npcs".to_string())
}

fn near(a: i32, b: i32) -> bool {
    a.abs_diff(b) <= 1
}

fn assert_full_status_update(
    packets: &[LoggedPacket],
    actor_id: i32,
    label: &str,
    expected: (i32, i32, i32),
    ui: &UserInfoHeader,
    after_seq: u64,
) -> Result<u64, String> {
    let (exp_lv, exp_exp, exp_sp) = expected;
    let ui_hp = ui.hp.unwrap_or(0);
    let ui_max_hp = ui.max_hp.unwrap_or(0);
    let ui_mp = ui.mp.unwrap_or(0);
    let ui_max_mp = ui.max_mp.unwrap_or(0);

    for pkt in packets.iter().filter(|p| p.seq > after_seq && p.opcode == Some(0x0e)) {
        let Ok(su) = decode_status_update(&pkt.body) else {
            continue;
        };
        if su.object_id != actor_id {
            continue;
        }
        let attrs: HashMap<i32, i32> = su.attrs.iter().map(|&(k, v)| (k, v as i32)).collect();
        let matches = attrs.get(&0x01) == Some(&exp_lv)
            && attrs.get(&0x02) == Some(&exp_exp)
            && attrs.get(&0x0d) == Some(&exp_sp)
            && attrs.get(&0x09).is_some_and(|&v| near(v, ui_hp))
            && attrs.get(&0x0a) == Some(&ui_max_hp)
            && attrs.get(&0x0b).is_some_and(|&v| near(v, ui_mp))
            && attrs.get(&0x0c) == Some(&ui_max_mp);
        if !matches {
            continue;
        }
        let missing: Vec<String> = FULL_STATUS_ATTRS
            .iter()
            .filter(|id| !attrs.contains_key(id))
            .map(|id| format!("0x{id:x}"))
            .collect();
        if !missing.is_empty() {
            return Err(format!(
                "{label}: StatusUpdate missing full-refresh attrs {missing:?}"
            ));
        }
        if let (Some(cp), Some(max_cp)) = (ui.cp, ui.max_cp) {
            if !attrs.get(&0x21).is_some_and(|&v| near(v, cp)) {
                return Err(format!(
                    "{label}: StatusUpdate cp mismatch (ui={cp}, su={:?})",
                    attrs.get(&0x21)
                ));
            }
            if !attrs.get(&0x22).is_some_and(|&v| near(v, max_cp)) {
                return Err(format!(
                    "{label}: StatusUpdate maxCp mismatch (ui={max_cp}, su={:?})",
                    attrs.get(&0x22)
                ));
            }
        }
        return Ok(pkt.seq);
    }
    Err(format!(
        "{label}: expected full player StatusUpdate (0x0e) after seq {after_seq} with level={exp_lv} exp={exp_exp} sp={exp_sp}"
    ))
}

fn assert_no_exp_messages(packets: &[LoggedPacket], since_seq: u64, label: &str) -> Result<(), String> {
    let bad: Vec<_> = console_messages(packets, since_seq, None)
        .into_iter()
        .filter(|(_, m)| m.message_id == 95 || m.message_id == 96)
        .collect();
    if !bad.is_empty() {
        return Err(format!("{label}: unexpected EXP/level messages: {bad:?}"));
    }
    Ok(())
}

pub fn run(config: &SmokeConfig, ctx: &mut SuiteCtx) -> SmokeResult {
    let data_dir = config.effective_data_dir();
    verify_gremlin_catalog_and_exp_table(&data_dir).map_err(err_msg)?;

    let env = current_env_map();
    let opts = HarnessOptions {
        data_dir: Some(data_dir),
        ini_content: Some(exp_ini()),
        config_path: None,
        require_observer: false,
        temp_prefix: "l2-smoke-exp-",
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
    ctx.pass(
        "boot isolated l2-server",
        Some(format!("auth={} game={}", harness.auth_port(), game_port)),
    );

    ensure_account(&db_path, KILLER_ACCOUNT).map_err(|e| with_tail(e, &harness))?;
    ensure_account(&db_path, BYSTANDER_ACCOUNT).map_err(|e| with_tail(e, &harness))?;
    ensure_char(game_port, KILLER_ACCOUNT, KILLER_NAME, config.timeout)
        .map_err(|e| with_tail(e, &harness))?;
    ensure_char(game_port, BYSTANDER_ACCOUNT, BYSTANDER_NAME, config.timeout)
        .map_err(|e| with_tail(e, &harness))?;

    let killer_id = get_char_id(&db_path, KILLER_NAME).map_err(|e| with_tail(e, &harness))?;
    let bystander_id = get_char_id(&db_path, BYSTANDER_NAME).map_err(|e| with_tail(e, &harness))?;
    set_char_state(
        &db_path,
        killer_id,
        HUNT_SPOT.0,
        HUNT_SPOT.1,
        HUNT_SPOT.2,
        1,
        0,
        0,
        120,
        126,
        36,
        38,
    )
    .map_err(|e| with_tail(e, &harness))?;
    set_char_state(
        &db_path,
        bystander_id,
        SAFE_SPOT.0,
        SAFE_SPOT.1,
        SAFE_SPOT.2,
        1,
        0,
        0,
        120,
        126,
        36,
        38,
    )
    .map_err(|e| with_tail(e, &harness))?;

    // Negative control: bystander starts at 1/0/0.
    let (mut bystander, b_ui) = login_and_read(game_port, BYSTANDER_ACCOUNT, true, 700, config.timeout)
        .map_err(|e| with_tail(e, &harness))?;
    assert_no_exp_messages(bystander.packet_log(), 0, "bystander login")
        .map_err(|e| with_tail(e, &harness))?;
    if (b_ui.level, b_ui.exp, b_ui.sp) != (Some(1), Some(0), Some(0)) {
        return Err(with_tail(
            format!("Bystander must start at 1/0/0, got {:?}/{:?}/{:?}", b_ui.level, b_ui.exp, b_ui.sp),
            &harness,
        ));
    }

    // Fresh kill scenario.
    let (mut fresh, f_ui) = login_and_read(game_port, KILLER_ACCOUNT, true, 700, config.timeout)
        .map_err(|e| with_tail(e, &harness))?;
    assert_no_exp_messages(fresh.packet_log(), 0, "fresh login")
        .map_err(|e| with_tail(e, &harness))?;
    if (f_ui.level, f_ui.exp, f_ui.sp) != (Some(1), Some(0), Some(0)) {
        return Err(with_tail("Fresh character must start at 1/0/0", &harness));
    }
    fresh.pump(Duration::from_millis(1200));
    assert_no_exp_messages(fresh.packet_log(), 0, "fresh idle before kill")
        .map_err(|e| with_tail(e, &harness))?;
    ctx.pass("negative control: idle fresh character gains no EXP", None);

    let exclude = HashSet::new();
    let target = wait_for_mob(
        &mut fresh,
        GREMLIN_TEMPLATE_ID,
        true,
        &exclude,
        700.0,
        Duration::from_secs(8),
    )
    .map_err(|e| with_tail(e, &harness))?;
    let first_kill_target_id = target.object_id;
    let (seq_atk, die_pkt) = kill_mob(&mut fresh, &target, Duration::from_secs(20), 1400)
        .map_err(|e| with_tail(e, &harness))?;

    let m95 = console_messages(fresh.packet_log(), seq_atk, Some(95));
    if m95.len() != 1 || msg_int_args(&m95[0].1) != vec![29, 2] {
        return Err(with_tail(
            format!("Fresh kill must emit exactly one SystemMessage 95 [29,2], got {m95:?}"),
            &harness,
        ));
    }
    if die_pkt.seq >= m95[0].0 {
        return Err(with_tail("Die must precede SystemMessage 95", &harness));
    }
    if !console_messages(fresh.packet_log(), seq_atk, Some(96)).is_empty() {
        return Err(with_tail("Fresh kill at 29 EXP must not emit SystemMessage 96", &harness));
    }
    let has_lvl_social = fresh
        .packets_from(seq_atk)
        .any(|p| p.opcode == Some(0x2d) && decode_social_action(&p.body).is_ok_and(|s| s.action_id == 15));
    if has_lvl_social {
        return Err(with_tail("Fresh kill must not emit SocialAction(15)", &harness));
    }
    let post_window: Vec<LoggedPacket> = fresh.packets_from(seq_atk).cloned().collect();
    let (ui_seq, ui_state) = latest_user_info(&post_window)
        .ok_or_else(|| with_tail("Fresh kill must emit refreshed UserInfo", &harness))?;
    if m95[0].0 >= ui_seq {
        return Err(with_tail("UserInfo must follow SystemMessage 95", &harness));
    }
    if (ui_state.level, ui_state.exp, ui_state.sp) != (Some(1), Some(29), Some(2)) {
        return Err(with_tail(
            format!("Fresh kill UserInfo mismatch: {:?}", (ui_state.level, ui_state.exp, ui_state.sp)),
            &harness,
        ));
    }
    let su_seq = assert_full_status_update(
        &post_window,
        killer_id as i32,
        "Fresh kill",
        (1, 29, 2),
        &ui_state,
        ui_seq,
    )
    .map_err(|e| with_tail(e, &harness))?;
    ctx.pass(
        "fresh kill: Die -> SystemMessage 95 [29,2] -> UserInfo -> full StatusUpdate",
        Some(format!("die={} msg95={} ui={} su={}", die_pkt.seq, m95[0].0, ui_seq, su_seq)),
    );

    let fresh_db = wait_for_char_progress(&db_path, KILLER_NAME, Duration::from_secs(8), |r| {
        r.level == 1 && r.exp == FRESH_EXP && r.sp == FRESH_SP
    })
    .map_err(|e| with_tail(e, &harness))?;
    ctx.pass(
        "fresh kill persisted to SQLite characters.exp/sp/level",
        Some(format!("{}/{}/{}", fresh_db.level, fresh_db.exp, fresh_db.sp)),
    );

    // Bystander negative control.
    bystander.pump(Duration::from_millis(600));
    assert_no_exp_messages(bystander.packet_log(), 0, "bystander during kill")
        .map_err(|e| with_tail(e, &harness))?;
    let (_, b_after) = latest_user_info(bystander.packet_log())
        .ok_or_else(|| with_tail("bystander UserInfo missing", &harness))?;
    if (b_after.level, b_after.exp, b_after.sp) != (Some(1), Some(0), Some(0)) {
        return Err(with_tail("Bystander gained EXP from another player's kill", &harness));
    }
    let b_db = get_char_progress_by_name(&db_path, BYSTANDER_NAME)
        .map_err(|e| with_tail(e, &harness))?
        .ok_or_else(|| with_tail("Bystander DB row missing", &harness))?;
    if (b_db.level, b_db.exp, b_db.sp) != (1, 0, 0) {
        return Err(with_tail("Bystander DB progress mutated", &harness));
    }
    ctx.pass("negative control: bystander online during kill gains no EXP", None);

    fresh.logout_graceful(Duration::from_millis(1500));
    bystander.logout_graceful(Duration::from_millis(1500));

    // Relogin persistence after fresh kill.
    let (mut relog1, r1_ui) = login_and_read(game_port, KILLER_ACCOUNT, true, 700, config.timeout)
        .map_err(|e| with_tail(e, &harness))?;
    if (r1_ui.level, r1_ui.exp, r1_ui.sp) != (Some(1), Some(29), Some(2)) {
        return Err(with_tail(
            format!("Relogin mismatch: expected 1/29/2, got {:?}", (r1_ui.level, r1_ui.exp, r1_ui.sp)),
            &harness,
        ));
    }
    relog1.logout_graceful(Duration::from_millis(1500));
    ctx.pass("relogin restored level 1 / exp 29 / sp 2", None);

    // Level-up crossing: start fixture at 50 EXP offline, kill one Gremlin -> 2/79/2.
    set_char_state(
        &db_path,
        killer_id,
        HUNT_SPOT.0,
        HUNT_SPOT.1,
        HUNT_SPOT.2,
        1,
        LEVEL_UP_SEED_EXP,
        0,
        120,
        126,
        36,
        38,
    )
    .map_err(|e| with_tail(e, &harness))?;

    let (mut lvl_cli, l0_ui) = login_and_read(game_port, KILLER_ACCOUNT, true, 700, config.timeout)
        .map_err(|e| with_tail(e, &harness))?;
    if (l0_ui.level, l0_ui.exp, l0_ui.sp) != (Some(1), Some(50), Some(0)) {
        return Err(with_tail("Level-up fixture must enter at 1/50/0", &harness));
    }
    let mut exclude2 = HashSet::new();
    exclude2.insert(first_kill_target_id);
    let target2 = wait_for_mob(
        &mut lvl_cli,
        GREMLIN_TEMPLATE_ID,
        true,
        &exclude2,
        700.0,
        Duration::from_secs(8),
    )
    .map_err(|e| with_tail(e, &harness))?;
    let (seq_atk2, die2) = kill_mob(&mut lvl_cli, &target2, Duration::from_secs(20), 1400)
        .map_err(|e| with_tail(e, &harness))?;
    let win2: Vec<LoggedPacket> = lvl_cli.packets_from(seq_atk2).cloned().collect();
    let l95 = console_messages(&win2, seq_atk2, Some(95));
    let l96 = console_messages(&win2, seq_atk2, Some(96));
    if l95.len() != 1 || msg_int_args(&l95[0].1) != vec![29, 2] {
        return Err(with_tail(format!("Level-up SystemMessage 95 mismatch: {l95:?}"), &harness));
    }
    if l96.len() != 1 {
        return Err(with_tail(format!("Level-up must emit exactly one SystemMessage 96, got {l96:?}"), &harness));
    }
    let social_seq = win2
        .iter()
        .find_map(|p| {
            if p.opcode != Some(0x2d) {
                return None;
            }
            let s = decode_social_action(&p.body).ok()?;
            (s.action_id == 15 && s.object_id == killer_id as i32).then_some(p.seq)
        })
        .ok_or_else(|| {
            with_tail(
                format!("Level-up kill must emit SocialAction(15) for killer_id={killer_id}"),
                &harness,
            )
        })?;
    if !(die2.seq < l95[0].0 && l95[0].0 < social_seq && social_seq < l96[0].0) {
        return Err(with_tail("Expected order Die -> 95 -> SocialAction(15) -> 96", &harness));
    }
    let (ui2_seq, ui2) = latest_user_info(&win2)
        .ok_or_else(|| with_tail("Level-up kill must emit UserInfo", &harness))?;
    if l96[0].0 >= ui2_seq {
        return Err(with_tail("UserInfo must follow SystemMessage 96", &harness));
    }
    if (
        ui2.level,
        ui2.exp,
        ui2.sp,
        ui2.max_hp,
        ui2.hp,
        ui2.max_mp,
        ui2.mp,
    ) != (
        Some(2),
        Some(79),
        Some(2),
        Some(LEVEL_UP_MAX_HP),
        Some(LEVEL_UP_MAX_HP),
        Some(LEVEL_UP_MAX_MP),
        Some(LEVEL_UP_MAX_MP),
    ) {
        return Err(with_tail(
            format!("Level-up UserInfo mismatch: {ui2:?}"),
            &harness,
        ));
    }
    let skills_seq = win2
        .iter()
        .find(|p| p.opcode == Some(0x58) && p.seq > ui2_seq)
        .map(|p| p.seq)
        .ok_or_else(|| with_tail("Level-up must emit SkillsList (0x58) after UserInfo", &harness))?;
    let ex_seq = win2
        .iter()
        .find(|p| is_ex_storage_max_count(p) && p.seq > skills_seq)
        .map(|p| p.seq)
        .ok_or_else(|| with_tail("Level-up must emit ExStorageMaxCount (0xfe 0x2e) after SkillsList", &harness))?;
    let _ = assert_full_status_update(
        &win2,
        killer_id as i32,
        "Level-up kill",
        (2, 79, 2),
        &ui2,
        ex_seq,
    )
    .map_err(|e| with_tail(e, &harness))?;
    ctx.pass(
        "level-up kill: 95 -> SocialAction(15) -> 96 -> UserInfo(2/79/2, 145/45) -> SkillsList -> ExStorageMaxCount -> full StatusUpdate",
        None,
    );

    let lvl_db = wait_for_char_progress(&db_path, KILLER_NAME, Duration::from_secs(8), |r| {
        r.level == LEVEL_UP_LEVEL && r.exp == LEVEL_UP_EXP && r.sp == LEVEL_UP_SP
    })
    .map_err(|e| with_tail(e, &harness))?;
    ctx.pass(
        "level-up persisted to SQLite characters.exp/sp/level",
        Some(format!("{}/{}/{}", lvl_db.level, lvl_db.exp, lvl_db.sp)),
    );
    lvl_cli.logout_graceful(Duration::from_millis(1500));

    // Relogin persistence after level-up.
    let (mut relog2, r2_ui) = login_and_read(game_port, KILLER_ACCOUNT, true, 700, config.timeout)
        .map_err(|e| with_tail(e, &harness))?;
    if (r2_ui.level, r2_ui.exp, r2_ui.sp) != (Some(2), Some(79), Some(2)) {
        return Err(with_tail("Relogin after level-up mismatch", &harness));
    }
    relog2.logout_graceful(Duration::from_millis(1500));
    ctx.pass("relogin restored level 2 / exp 79 / sp 2", None);

    // Clean shutdown + restart over the same DB.
    if harness.is_external() {
        if !ctx.quiet {
            println!("[SKIP] exp: clean restart-relogin skipped on external endpoint");
        }
    } else {
        let stop1 = harness.stop_strict("clean restart").map_err(err_msg)?;
        ctx.pass(
            "clean shutdown exited with code 0 (no SIGTERM/SIGKILL fallback)",
            Some(format!("exit={:?}", stop1.exit_code)),
        );

        harness.restart(Duration::from_secs(30)).map_err(err_msg)?;
        let port2 = harness.game_port();
        ctx.pass(
            "clean restart on the same database",
            Some(format!("auth={} game={}", harness.auth_port(), port2)),
        );

        let (mut after_restart, ar_ui) = login_and_read(port2, KILLER_ACCOUNT, true, 700, config.timeout)
            .map_err(|e| with_tail(e, &harness))?;
        if (ar_ui.level, ar_ui.exp, ar_ui.sp) != (Some(2), Some(79), Some(2)) {
            return Err(with_tail("Restart did not restore level 2 / exp 79 / sp 2", &harness));
        }
        let db_restart = get_char_progress_by_name(&db_path, KILLER_NAME)
            .map_err(|e| with_tail(e, &harness))?
            .ok_or_else(|| with_tail("DB row missing after restart", &harness))?;
        if (db_restart.level, db_restart.exp, db_restart.sp) != (2, 79, 2) {
            return Err(with_tail("SQLite row mismatch after restart", &harness));
        }
        after_restart.logout_graceful(Duration::from_millis(1500));
        ctx.pass("restart restored level 2 / exp 79 / sp 2 and SQLite row", None);
    }

    let _ = harness.stop_strict("final shutdown").map_err(err_msg)?;
    harness.shutdown();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn verify_gremlin_accepts_float_exp_and_rejects_mismatch() {
        let base = std::env::temp_dir().join(format!(
            "l2-exp-smoke-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let exp_dir = base.join("Templates/Experience");
        let npcs_dir = base.join("Npcs");
        fs::create_dir_all(&exp_dir).unwrap();
        fs::create_dir_all(&npcs_dir).unwrap();
        fs::write(exp_dir.join("experience.json"), "[0, 68]").unwrap();
        fs::write(
            npcs_dir.join("c4_mobius_monsters.json"),
            r#"[{"selfId": 5198, "template": {"level": 1}, "rewards": {"exp": 29.39, "sp": 2}}]"#,
        )
        .unwrap();
        assert!(verify_gremlin_catalog_and_exp_table(&base).is_ok());

        // Verify level^2 scaling and rounding (2^2 * 7.2 = 28.8 -> 29, not floor 28).
        fs::write(
            npcs_dir.join("c4_mobius_monsters.json"),
            r#"[{"selfId": 5198, "template": {"level": 2}, "rewards": {"exp": 7.2, "sp": 2}}]"#,
        )
        .unwrap();
        assert!(verify_gremlin_catalog_and_exp_table(&base).is_ok());

        // Negative control: wrong reward fails loudly.
        fs::write(
            npcs_dir.join("c4_mobius_monsters.json"),
            r#"[{"selfId": 5198, "template": {"level": 1}, "rewards": {"exp": 20.0, "sp": 2}}]"#,
        )
        .unwrap();
        let err = verify_gremlin_catalog_and_exp_table(&base).unwrap_err();
        assert!(err.contains("20/2"), "unexpected error: {err}");
        let _ = fs::remove_dir_all(&base);
    }
}
