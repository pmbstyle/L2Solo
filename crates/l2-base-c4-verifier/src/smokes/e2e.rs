//! Live multi-client C4 E2E subsystem suite (ported from `scripts/live-c4-e2e-suite.js`).

use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{params, OptionalExtension};
use serde_json::Value;

use crate::checker::current_env_map;
use crate::server_harness::{HarnessOptions, ServerHarness};
use crate::smokes::{
    ensure_char, err_msg, get_char_id, insert_item, login_and_read, open_db, query_item_amount,
    query_item_object_id, set_char_location, wait_for_mob, with_tail, SmokeConfig, SmokeResult,
    SuiteCtx,
};
use crate::wire_client::{decode_npc_html_message, C4WireClient, NpcInfoHeader};

const OLYMPIAD_MANAGER_ID: i32 = 8688;
const MONUMENT_OF_HEROES_ID: i32 = 8690;
const FISHERMAN_KLAUS_ID: i32 = 8579;
const RIFT_RECRUIT_ID: i32 = 8488;
const GLUDIO_HERALD_ID: i32 = 12253;
const GLUDIO_CHAMBERLAIN_ID: i32 = 12121;
const WAREHOUSE_WILFORD_ID: i32 = 7005;

const OLY_SPOT: (i32, i32, i32) = (147_472, -55_232, -2_728);
const FISHERMAN_SPOT: (i32, i32, i32) = (149_278, -57_653, -2_968);
const RIFT_SPOT: (i32, i32, i32) = (-114_224, -181_504, -6_752);
const HERALD_SPOT: (i32, i32, i32) = (-15_144, 116_712, -3_216);
const CHAMBERLAIN_SPOT: (i32, i32, i32) = (22_155, 161_005, -2_666);
const WAREHOUSE_SPOT: (i32, i32, i32) = (-81_512, 243_424, -3_720);

const HERO_WEAPON_ID: i64 = 6611;
const WOLF_COLLAR_ID: i64 = 2375;
const SWORD_OF_REVOLUTION_ID: i64 = 129;
const ENCHANT_WEAPON_D_ID: i64 = 955;

fn e2e_ini() -> String {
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
     enabled = true\n\
     [ClanWars]\n\
     enabled = true\n\
     [SevenSigns]\n\
     enabled = true\n\
     botParticipation = false\n\
     [General]\n\
     maxLevel = 78\n\
     progressionPreset = x1\n\
     expRate = 1.0\n\
     spRate = 1.0\n"
        .to_string()
}

fn decode_enchant_result(body: &[u8]) -> Result<i32, String> {
    if body.len() < 5 || body[0] != 0x81 {
        return Err(format!(
            "Expected EnchantResult (0x81, >=5B), got opcode={:?} len={}",
            body.first(),
            body.len()
        ));
    }
    Ok(i32::from_le_bytes([body[1], body[2], body[3], body[4]]))
}

fn contains_ci(haystack: &str, needle: &str) -> bool {
    haystack
        .to_ascii_lowercase()
        .contains(&needle.to_ascii_lowercase())
}

fn talk_and_bypass(
    client: &mut C4WireClient,
    npc: &NpcInfoHeader,
    spot: (i32, i32, i32),
    cmd: &str,
    timeout: Duration,
) -> Result<String, String> {
    let first_seq = client.next_seq();
    client.action(npc.object_id, spot.0, spot.1, spot.2, false)?;
    let first = client.wait_packet(first_seq, timeout, |p| matches!(p.opcode, Some(0xa6 | 0x0f)))?;
    if first.opcode == Some(0xa6) {
        let open_seq = client.next_seq();
        client.action(npc.object_id, spot.0, spot.1, spot.2, false)?;
        let _ = client.wait_packet(open_seq, timeout, |p| p.opcode == Some(0x0f))?;
    }
    client.pump(Duration::from_millis(60));
    let seq = client.next_seq();
    client.bypass(cmd)?;
    let pkt = client.wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))?;
    Ok(decode_npc_html_message(&pkt.body).map_err(|e| e.to_string())?.html)
}

fn count_fishing_skills(db_path: &Path, char_id: i64) -> Result<i64, String> {
    let conn = open_db(db_path)?;
    conn.query_row(
        "SELECT COUNT(*) FROM skills WHERE characterId = ?1 AND selfId IN (1312, 1313, 1314, 1315)",
        params![char_id],
        |r| r.get(0),
    )
    .map_err(|e| format!("Count fishing skills: {e}"))
}

fn siege_registrations_len(db_path: &Path) -> Result<usize, String> {
    let conn = open_db(db_path)?;
    let raw: Option<String> = conn
        .query_row("SELECT state FROM castle_sieges WHERE castleId = 1", [], |r| r.get(0))
        .optional()
        .map_err(|e| format!("Query castle_sieges: {e}"))?;
    let Some(s) = raw else {
        return Ok(0);
    };
    let v: Value = serde_json::from_str(&s)
        .map_err(|e| format!("Malformed castle_sieges.state JSON: {e}"))?;
    let obj = v
        .as_object()
        .ok_or_else(|| "castle_sieges.state JSON must be an object".to_string())?;
    let regs = obj
        .get("registrations")
        .ok_or_else(|| "castle_sieges.state JSON missing 'registrations' key".to_string())?;
    let arr = regs
        .as_array()
        .ok_or_else(|| "castle_sieges.state.registrations must be an array".to_string())?;
    Ok(arr.len())
}

pub fn run(config: &SmokeConfig, ctx: &mut SuiteCtx) -> SmokeResult {
    let env = current_env_map();
    let opts = HarnessOptions {
        data_dir: Some(config.effective_data_dir()),
        ini_content: Some(e2e_ini()),
        config_path: None,
        require_observer: false,
        temp_prefix: "l2-smoke-e2e-",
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
    let port = harness.game_port();
    let timeout = config.timeout;
    ctx.pass("boot isolated l2-server", Some(format!("auth={} game={port}", harness.auth_port())));

    ensure_char(port, "headless_1", "HeadlessE2E1", timeout).map_err(|e| with_tail(e, &harness))?;
    ensure_char(port, "headless_2", "HeadlessE2E2", timeout).map_err(|e| with_tail(e, &harness))?;
    let id1 = get_char_id(&db_path, "HeadlessE2E1").map_err(|e| with_tail(e, &harness))?;
    let id2 = get_char_id(&db_path, "HeadlessE2E2").map_err(|e| with_tail(e, &harness))?;

    {
        let conn = open_db(&db_path).map_err(err_msg)?;
        conn.execute(
            "UPDATE characters SET locX = ?1, locY = ?2, locZ = ?3, level = 75, sp = 0 WHERE id = ?4",
            params![OLY_SPOT.0, OLY_SPOT.1, OLY_SPOT.2, id1],
        )
        .map_err(|e| err_msg(e.to_string()))?;
        conn.execute(
            "UPDATE characters SET locX = ?1, locY = ?2, locZ = ?3, level = 40, sp = 0 WHERE id = ?4",
            params![FISHERMAN_SPOT.0, FISHERMAN_SPOT.1, FISHERMAN_SPOT.2, id2],
        )
        .map_err(|e| err_msg(e.to_string()))?;
    }

    // 1. Olympiad & Fishing negative controls.
    let (mut c1, _) = login_and_read(port, "headless_1", true, 300, timeout).map_err(|e| with_tail(e, &harness))?;
    let oly = wait_for_mob(&mut c1, OLYMPIAD_MANAGER_ID, false, &HashSet::new(), 5000.0, timeout)
        .map_err(|e| with_tail(e, &harness))?;
    let neg_reg = talk_and_bypass(&mut c1, &oly, OLY_SPOT, "olympiad register-nonclassed", timeout)
        .map_err(|e| with_tail(e, &harness))?;
    if !neg_reg.contains("Only Noblesse characters may enter the Grand Olympiad.")
        || !neg_reg.contains("Queued: No")
    {
        return Err(with_tail(format!("Olympiad non-Noblesse rejection mismatch: {neg_reg}"), &harness));
    }
    c1.logout_graceful(Duration::from_millis(1200));
    ctx.pass("olympiad negative: non-Noblesse rejected", None);

    let (mut c2, _) = login_and_read(port, "headless_2", true, 300, timeout).map_err(|e| with_tail(e, &harness))?;
    let fish = wait_for_mob(&mut c2, FISHERMAN_KLAUS_ID, false, &HashSet::new(), 5000.0, timeout)
        .map_err(|e| with_tail(e, &harness))?;
    let info = talk_and_bypass(&mut c2, &fish, FISHERMAN_SPOT, "fisherman info", timeout)
        .map_err(|e| with_tail(e, &harness))?;
    if !info.contains("Fishermen's Guild")
        || !info.contains("Status: Idle.")
        || !info.contains("bypass -h fisherman learn")
    {
        return Err(with_tail(format!("Fisherman info HTML mismatch: {info}"), &harness));
    }
    let neg_learn = talk_and_bypass(&mut c2, &fish, FISHERMAN_SPOT, "fisherman learn", timeout)
        .map_err(|e| with_tail(e, &harness))?;
    if !neg_learn.contains("You need ")
        || !neg_learn.contains(" SP to learn these fishing skills (have 0).")
        || count_fishing_skills(&db_path, id2).map_err(|e| with_tail(e, &harness))? != 0
    {
        return Err(with_tail(
            format!("0-SP fisherman learn rejection mismatch: {neg_learn}"),
            &harness,
        ));
    }
    c2.logout_graceful(Duration::from_millis(1200));
    ctx.pass("fishing positive+negative: info HTML and 0-SP learn rejected", None);

    // Phase 2: seed Noblesse/Hero, SP, Wolf Collar, Sword + Scroll.
    harness.stop_strict("phase1 shutdown").map_err(err_msg)?;
    let now_ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    {
        let conn = open_db(&db_path).map_err(err_msg)?;
        conn.execute(
            "INSERT OR REPLACE INTO olympiad_nobles (char_id, class_id, char_name, olympiad_points, competitions_done, competitions_won, competitions_lost, is_noblesse, updated_at) VALUES (?1, 0, 'HeadlessE2E1', 18, 10, 8, 2, 1, ?2)",
            params![id1, now_ms],
        )
        .map_err(|e| err_msg(e.to_string()))?;
        conn.execute(
            "INSERT OR REPLACE INTO heroes (char_id, class_id, char_name, cycle, stand_by, abilities_active, weapon_item_id, win_count, updated_at) VALUES (?1, 0, 'HeadlessE2E1', 1, 1, 0, NULL, 1, ?2)",
            params![id1, now_ms],
        )
        .map_err(|e| err_msg(e.to_string()))?;
        conn.execute(
            "UPDATE characters SET sp = 500000 WHERE id = ?1",
            params![id2],
        )
        .map_err(|e| err_msg(e.to_string()))?;
    }
    insert_item(&db_path, id2, WOLF_COLLAR_ID, "Wolf Collar", 1, false, 0).map_err(err_msg)?;
    insert_item(&db_path, id2, SWORD_OF_REVOLUTION_ID, "Sword of Revolution", 1, false, 0).map_err(err_msg)?;
    insert_item(&db_path, id2, ENCHANT_WEAPON_D_ID, "Scroll: Enchant Weapon (Grade D)", 2, false, 0).map_err(err_msg)?;
    insert_item(&db_path, id2, 57, "Adena", 100_000, false, 0).map_err(err_msg)?;

    harness.restart(Duration::from_secs(30)).map_err(err_msg)?;
    let port = harness.game_port();

    let (mut c1, _) = login_and_read(port, "headless_1", true, 300, timeout).map_err(|e| with_tail(e, &harness))?;
    let oly = wait_for_mob(&mut c1, OLYMPIAD_MANAGER_ID, false, &HashSet::new(), 5000.0, timeout).map_err(|e| with_tail(e, &harness))?;
    let st = talk_and_bypass(&mut c1, &oly, OLY_SPOT, "olympiad status", timeout).map_err(|e| with_tail(e, &harness))?;
    if !st.contains("Noblesse: Yes") || !st.contains("Olympiad Points: 18") {
        return Err(with_tail(format!("Olympiad status HTML mismatch: {st}"), &harness));
    }
    let mon = wait_for_mob(&mut c1, MONUMENT_OF_HEROES_ID, false, &HashSet::new(), 5000.0, timeout).map_err(|e| with_tail(e, &harness))?;
    let act = talk_and_bypass(&mut c1, &mon, OLY_SPOT, "olympiad activate", timeout).map_err(|e| with_tail(e, &harness))?;
    let claim = talk_and_bypass(&mut c1, &mon, OLY_SPOT, &format!("olympiad claim-weapon {HERO_WEAPON_ID}"), timeout).map_err(|e| with_tail(e, &harness))?;
    if !act.contains("Hero status activated! Your aura now shines across the realm.")
        || !claim.contains("You have received Infinity Blade.")
        || claim.contains("Claim a Hero Weapon:")
    {
        return Err(with_tail(
            format!("Hero activation/weapon claim HTML mismatch: act={act} claim={claim}"),
            &harness,
        ));
    }
    let (abilities_active, weapon_item_id): (i64, Option<i64>) = open_db(&db_path)
        .map_err(|e| with_tail(e, &harness))?
        .query_row(
            "SELECT abilities_active, weapon_item_id FROM heroes WHERE char_id = ?1",
            params![id1],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| with_tail(format!("Query heroes row after activate/claim: {e}"), &harness))?;
    if abilities_active != 1 || weapon_item_id != Some(HERO_WEAPON_ID) {
        return Err(with_tail(
            format!("Hero DB state mismatch: abilities_active={abilities_active} weapon_item_id={weapon_item_id:?}"),
            &harness,
        ));
    }
    c1.logout_graceful(Duration::from_millis(1200));
    ctx.pass("olympiad+hero positive: status, activate, and claim Infinity Blade (6611)", None);

    let (mut c2, _) = login_and_read(port, "headless_2", true, 300, timeout).map_err(|e| with_tail(e, &harness))?;
    let fish = wait_for_mob(&mut c2, FISHERMAN_KLAUS_ID, false, &HashSet::new(), 5000.0, timeout).map_err(|e| with_tail(e, &harness))?;
    let _ = talk_and_bypass(&mut c2, &fish, FISHERMAN_SPOT, "fisherman learn", timeout).map_err(|e| with_tail(e, &harness))?;
    let learned = count_fishing_skills(&db_path, id2).map_err(|e| with_tail(e, &harness))?;
    if learned <= 0 {
        return Err(with_tail("Expected fishing skills learned with SP", &harness));
    }
    ctx.pass("fishing positive: skills learned", Some(format!("count={learned}")));

    let wh_neg = c2.next_seq();
    c2.bypass("warehouse deposit").map_err(|e| with_tail(e, &harness))?;
    let _ = c2.wait_packet(wh_neg, timeout, |p| p.opcode == Some(0x25)).map_err(|e| with_tail(e, &harness))?;
    ctx.pass("warehouse negative: far-away deposit rejected", None);

    let collar_id = query_item_object_id(&db_path, id2, WOLF_COLLAR_ID).map_err(|e| with_tail(e, &harness))?;
    let pseq = c2.next_seq();
    c2.use_item(collar_id).map_err(|e| with_tail(e, &harness))?;
    let _ = c2.wait_packet(pseq, timeout, |p| p.opcode == Some(0xb1)).map_err(|e| with_tail(e, &harness))?;
    let pet_cnt: i64 = open_db(&db_path)
        .map_err(|e| with_tail(e, &harness))?
        .query_row("SELECT COUNT(*) FROM pet_data WHERE object_id = ?1", params![collar_id], |r| r.get(0))
        .map_err(|e| with_tail(e.to_string(), &harness))?;
    if pet_cnt != 1 {
        return Err(with_tail("Expected pet_data row persisted for Wolf Collar", &harness));
    }
    ctx.pass("pet summon positive: Wolf summoned and persisted in pet_data", None);

    let sword_id = query_item_object_id(&db_path, id2, SWORD_OF_REVOLUTION_ID).map_err(|e| with_tail(e, &harness))?;
    let scroll_id = query_item_object_id(&db_path, id2, ENCHANT_WEAPON_D_ID).map_err(|e| with_tail(e, &harness))?;
    let eseq = c2.next_seq();
    c2.use_item(scroll_id).map_err(|e| with_tail(e, &harness))?;
    c2.pump(Duration::from_millis(100));
    c2.enchant_item(sword_id).map_err(|e| with_tail(e, &harness))?;
    let enc_ok_pkt = c2
        .wait_packet(eseq, timeout, |p| p.opcode == Some(0x81))
        .map_err(|e| with_tail(e, &harness))?;
    let enc_ok_code = decode_enchant_result(&enc_ok_pkt.body)
        .map_err(|e| with_tail(e, &harness))?;
    if enc_ok_code != 0 {
        return Err(with_tail(
            format!("Expected EnchantResult(0=success) for safe +1 Sword of Revolution, got {enc_ok_code}"),
            &harness,
        ));
    }
    let sword_enc: i64 = open_db(&db_path)
        .map_err(|e| with_tail(e, &harness))?
        .query_row("SELECT enchant FROM items WHERE id = ?1", params![sword_id], |r| r.get(0))
        .map_err(|e| with_tail(e.to_string(), &harness))?;
    if sword_enc != 1 {
        return Err(with_tail(format!("Expected sword enchant +1, got {sword_enc}"), &harness));
    }
    c2.logout_graceful(Duration::from_millis(1200));
    ctx.pass("enchant positive: safe +0 -> +1 upgrade persisted", None);

    // Phase 3: restart persistence + Hero weapon guard + Rift + Siege.
    harness.stop_strict("phase2 shutdown").map_err(err_msg)?;
    let hero_weapon_oid = query_item_object_id(&db_path, id1, HERO_WEAPON_ID).map_err(err_msg)?;
    let (pet_total, sword_enc_after): (i64, i64) = {
        let conn = open_db(&db_path).map_err(err_msg)?;
        let pets: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM pet_data WHERE object_id = ?1",
                params![collar_id],
                |r| r.get(0),
            )
            .map_err(|e| err_msg(e.to_string()))?;
        let enc: i64 = conn
            .query_row(
                "SELECT enchant FROM items WHERE id = ?1 AND characterId = ?2 AND selfId = ?3",
                params![sword_id, id2, SWORD_OF_REVOLUTION_ID],
                |r| r.get(0),
            )
            .map_err(|e| err_msg(format!("Post-shutdown Sword of Revolution enchant check: {e}")))?;
        (pets, enc)
    };
    if count_fishing_skills(&db_path, id2).map_err(err_msg)? <= 0
        || pet_total != 1
        || sword_enc_after != 1
    {
        return Err(err_msg(format!(
            "Restart persistence check failed: pet_total={pet_total} sword_enc_after={sword_enc_after}"
        )));
    }
    insert_item(&db_path, id1, 729, "Scroll: Enchant Weapon (Grade A)", 1, false, 0).map_err(err_msg)?;
    set_char_location(&db_path, id1, HERALD_SPOT.0, HERALD_SPOT.1, HERALD_SPOT.2).map_err(err_msg)?;
    set_char_location(&db_path, id2, RIFT_SPOT.0, RIFT_SPOT.1, RIFT_SPOT.2).map_err(err_msg)?;
    ctx.pass("restart persistence: hero weapon, fishing skills, pet, and +1 enchant survived", None);

    harness.restart(Duration::from_secs(30)).map_err(err_msg)?;
    let port = harness.game_port();
    let (mut c1, _) = login_and_read(port, "headless_1", true, 300, timeout).map_err(|e| with_tail(e, &harness))?;
    let a_scroll = query_item_object_id(&db_path, id1, 729).map_err(|e| with_tail(e, &harness))?;
    let eseq = c1.next_seq();
    c1.use_item(a_scroll).map_err(|e| with_tail(e, &harness))?;
    c1.pump(Duration::from_millis(100));
    c1.enchant_item(hero_weapon_oid).map_err(|e| with_tail(e, &harness))?;
    let enc_fail_pkt = c1
        .wait_packet(eseq, timeout, |p| p.opcode == Some(0x81))
        .map_err(|e| with_tail(e, &harness))?;
    let enc_fail_code = decode_enchant_result(&enc_fail_pkt.body)
        .map_err(|e| with_tail(e, &harness))?;
    if enc_fail_code != 2 {
        return Err(with_tail(
            format!("Expected EnchantResult(2=cancel/fail) for Hero weapon enchant, got {enc_fail_code}"),
            &harness,
        ));
    }
    let hw_enc: i64 = open_db(&db_path)
        .map_err(|e| with_tail(e, &harness))?
        .query_row("SELECT enchant FROM items WHERE id = ?1", params![hero_weapon_oid], |r| r.get(0))
        .map_err(|e| with_tail(e.to_string(), &harness))?;
    if hw_enc != 0 || query_item_amount(&db_path, id1, 729).map_err(|e| with_tail(e, &harness))? != 1 {
        return Err(with_tail("Hero weapon unenchantable guard violated", &harness));
    }
    ctx.pass("hero weapon negative: unenchantable guard held", None);

    let herald = wait_for_mob(&mut c1, GLUDIO_HERALD_ID, false, &HashSet::new(), 5000.0, timeout).map_err(|e| with_tail(e, &harness))?;
    let st = talk_and_bypass(&mut c1, &herald, HERALD_SPOT, "castle-siege status", timeout).map_err(|e| with_tail(e, &harness))?;
    let neg_siege = talk_and_bypass(&mut c1, &herald, HERALD_SPOT, "castle-siege attack", timeout).map_err(|e| with_tail(e, &harness))?;
    if !contains_ci(&st, "gludio")
        || !(st.contains("Next siege:") || st.contains("Siege active until"))
        || !neg_siege.contains("You must be a clan leader to register for this siege.")
        || contains_ci(&neg_siege, "attackers:")
        || contains_ci(&neg_siege, "your registration:")
        || siege_registrations_len(&db_path).map_err(|e| with_tail(e, &harness))? != 0
    {
        return Err(with_tail(format!("Clanless siege rejection failed: status={st} neg={neg_siege}"), &harness));
    }
    c1.logout_graceful(Duration::from_millis(1200));
    ctx.pass("siege negative: clanless registration rejected with 0 DB rows", None);

    let (mut c2, _) = login_and_read(port, "headless_2", true, 300, timeout).map_err(|e| with_tail(e, &harness))?;
    let before_rift_loc = c2.actor_loc();
    let rift = wait_for_mob(&mut c2, RIFT_RECRUIT_ID, false, &HashSet::new(), 5000.0, timeout).map_err(|e| with_tail(e, &harness))?;
    let r_st = talk_and_bypass(&mut c2, &rift, RIFT_SPOT, "rift status", timeout).map_err(|e| with_tail(e, &harness))?;
    let r_neg = talk_and_bypass(&mut c2, &rift, RIFT_SPOT, "rift enter recruit", timeout).map_err(|e| with_tail(e, &harness))?;
    c2.pump(Duration::from_millis(250));
    if !(contains_ci(&r_st, "recruit rift") || contains_ci(&r_st, "active rift"))
        || !contains_ci(&r_neg, "you must be in a party to enter the dimensional rift.")
        || c2.actor_loc() != before_rift_loc
    {
        return Err(with_tail(
            format!("Rift status/solo rejection mismatch: status={r_st} neg={r_neg} before={before_rift_loc:?} after={:?}", c2.actor_loc()),
            &harness,
        ));
    }
    c2.logout_graceful(Duration::from_millis(1200));
    ctx.pass("rift positive+negative: status HTML and solo enter rejected without teleport", None);

    // Phase 4: seed level-4 clan + move c2 to Wilford.
    harness.stop_strict("phase3 shutdown").map_err(err_msg)?;
    {
        let conn = open_db(&db_path).map_err(err_msg)?;
        conn.execute(
            "INSERT INTO clans (name, level, leaderId) VALUES ('HeadlessClanE2E', 4, ?1)",
            params![id1],
        )
        .map_err(|e| err_msg(e.to_string()))?;
        let cid = conn.last_insert_rowid();
        conn.execute("UPDATE characters SET clanId = ?1 WHERE id = ?2", params![cid, id1])
            .map_err(|e| err_msg(e.to_string()))?;
    }
    set_char_location(&db_path, id2, WAREHOUSE_SPOT.0, WAREHOUSE_SPOT.1, WAREHOUSE_SPOT.2).map_err(err_msg)?;
    harness.restart(Duration::from_secs(30)).map_err(err_msg)?;
    let port = harness.game_port();

    let (mut c1, _) = login_and_read(port, "headless_1", true, 300, timeout).map_err(|e| with_tail(e, &harness))?;
    let herald = wait_for_mob(&mut c1, GLUDIO_HERALD_ID, false, &HashSet::new(), 5000.0, timeout).map_err(|e| with_tail(e, &harness))?;
    let atk = talk_and_bypass(&mut c1, &herald, HERALD_SPOT, "castle-siege attack", timeout).map_err(|e| with_tail(e, &harness))?;
    if !atk.contains("Attackers: HeadlessClanE2E")
        || !atk.contains("Your registration: attacker.")
        || siege_registrations_len(&db_path).map_err(|e| with_tail(e, &harness))? != 1
    {
        return Err(with_tail(format!("Level-4 clan siege registration failed: {atk}"), &harness));
    }
    ctx.pass("siege positive: level-4 clan registered and persisted in castle_sieges", None);

    let cseq = c1.next_seq();
    c1.bypass("clan level-info").map_err(|e| with_tail(e, &harness))?;
    let ch_pkt = c1.wait_packet(cseq, timeout, |p| p.opcode == Some(0x0f)).map_err(|e| with_tail(e, &harness))?;
    let chtml = decode_npc_html_message(&ch_pkt.body).map_err(|e| with_tail(e.to_string(), &harness))?.html;
    if !chtml.contains("Clan Level:") || !chtml.contains("bypass -h clan level-up") {
        return Err(with_tail(format!("clan level-info HTML mismatch: {chtml}"), &harness));
    }
    c1.logout_graceful(Duration::from_millis(1200));
    ctx.pass("clan positive: level-info HTML returned", None);

    let (mut c2, _) = login_and_read(port, "headless_2", true, 300, timeout).map_err(|e| with_tail(e, &harness))?;
    let wh = wait_for_mob(&mut c2, WAREHOUSE_WILFORD_ID, false, &HashSet::new(), 5000.0, timeout).map_err(|e| with_tail(e, &harness))?;
    let oseq = c2.next_seq();
    c2.action(wh.object_id, WAREHOUSE_SPOT.0, WAREHOUSE_SPOT.1, WAREHOUSE_SPOT.2, false).map_err(|e| with_tail(e, &harness))?;
    c2.pump(Duration::from_millis(80));
    c2.action(wh.object_id, WAREHOUSE_SPOT.0, WAREHOUSE_SPOT.1, WAREHOUSE_SPOT.2, false).map_err(|e| with_tail(e, &harness))?;
    c2.pump(Duration::from_millis(100));
    c2.bypass("warehouse deposit").map_err(|e| with_tail(e, &harness))?;
    let _ = c2.wait_packet(oseq, timeout, |p| p.opcode == Some(0x41)).map_err(|e| with_tail(e, &harness))?;
    c2.logout_graceful(Duration::from_millis(1200));
    ctx.pass("warehouse positive: personal deposit window opened", None);

    // Phase 5: restart persistence for siege + Chamberlain negative.
    harness.stop_strict("phase4 shutdown").map_err(err_msg)?;
    harness.restart(Duration::from_secs(30)).map_err(err_msg)?;
    let port = harness.game_port();
    let (mut c1, _) = login_and_read(port, "headless_1", true, 300, timeout).map_err(|e| with_tail(e, &harness))?;
    let herald = wait_for_mob(&mut c1, GLUDIO_HERALD_ID, false, &HashSet::new(), 5000.0, timeout).map_err(|e| with_tail(e, &harness))?;
    let st = talk_and_bypass(&mut c1, &herald, HERALD_SPOT, "castle-siege status", timeout).map_err(|e| with_tail(e, &harness))?;
    let st_lower = st.to_ascii_lowercase();
    let has_attack_reg = st_lower
        .split("your registration:")
        .nth(1)
        .is_some_and(|rest| rest.trim_start().starts_with("attack"));
    if !st_lower.contains("headlessclane2e") || !has_attack_reg {
        return Err(with_tail("Siege registration did not persist across restart", &harness));
    }
    c1.logout_graceful(Duration::from_millis(1200));
    ctx.pass("siege restart persistence: attacker registration survived restart", None);

    harness.stop_strict("phase5 shutdown").map_err(err_msg)?;
    set_char_location(&db_path, id1, CHAMBERLAIN_SPOT.0, CHAMBERLAIN_SPOT.1, CHAMBERLAIN_SPOT.2).map_err(err_msg)?;
    harness.restart(Duration::from_secs(30)).map_err(err_msg)?;
    let port = harness.game_port();
    let (mut c1, _) = login_and_read(port, "headless_1", true, 300, timeout).map_err(|e| with_tail(e, &harness))?;
    let ch = wait_for_mob(&mut c1, GLUDIO_CHAMBERLAIN_ID, false, &HashSet::new(), 5000.0, timeout).map_err(|e| with_tail(e, &harness))?;
    let ch_html = talk_and_bypass(&mut c1, &ch, CHAMBERLAIN_SPOT, "castle-chamberlain", timeout).map_err(|e| with_tail(e, &harness))?;
    if !ch_html.contains("Only the castle owner clan may use chamberlain services.") {
        return Err(with_tail(format!("Chamberlain non-owner rejection mismatch: {ch_html}"), &harness));
    }
    c1.logout_graceful(Duration::from_millis(1200));
    ctx.pass("castle services negative: non-owner rejected by Chamberlain Crosby", None);

    harness.stop_strict("final shutdown").map_err(err_msg)?;
    ctx.pass("clean shutdown exited with code 0", None);
    harness.shutdown();
    Ok(())
}
