//! Live multi-client party & player-to-player trade smoke suite
//! (ported from `scripts/live-party-trade-smoke.js`).

use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use rusqlite::{params, OptionalExtension};
use serde_json::Value;

use crate::checker::current_env_map;
use crate::server_harness::{HarnessOptions, ServerHarness};
use crate::smokes::{
    console_messages, ensure_account, ensure_char, err_msg, get_char_id, get_char_progress_by_name,
    insert_item, kill_mob, login_and_read, msg_int_args, open_db,
    query_item_amount, query_item_object_id, query_item_rows_count, set_char_state,
    wait_for_char_progress, wait_for_mob, with_tail, SmokeConfig, SmokeResult, SuiteCtx,
};
use crate::wire_client::{
    decode_ask_for_team_up, decode_join_party, decode_party_member_position,
    decode_party_small_window_add, decode_party_small_window_all, decode_party_small_window_delete,
    decode_party_small_window_update, decode_send_trade_request, decode_speak,
    decode_status_update, decode_trade_add, decode_trade_done, decode_trade_start, C4WireClient,
};

const GREMLIN_TEMPLATE_ID: i32 = 5198;
const WOLF_TEMPLATE_ID: i32 = 120;
const WOLF_PELT_ID: i64 = 702;
const ADENA_ID: i64 = 57;
const LESSER_HEALING_POTION_ID: i64 = 1060;
const D_GRADE_SOULSHOT_ID: i64 = 1463;
const HUNT_SPOT: (i32, i32, i32) = (-71338, 258271, -3104);
const SAFE_SPOT: (i32, i32, i32) = (-81392, 243424, -3720);
const WOLF_SPOT: (i32, i32, i32) = (-82550, 250150, -3700);
const FAR_OFFSET: i32 = 4000;

fn party_trade_ini() -> String {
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

fn seed_quest_started(db_path: &Path, char_id: i64, quest_id: i64, vars_json: &str) -> Result<(), String> {
    let conn = open_db(db_path)?;
    conn.execute(
        "INSERT INTO character_quests (characterId, questId, state, variables) VALUES (?1, ?2, 'started', ?3)",
        params![char_id, quest_id, vars_json],
    )
    .map_err(|e| format!("Seed quest {quest_id}: {e}"))?;
    Ok(())
}

fn query_quest_state_cond(db_path: &Path, char_id: i64, quest_id: i64) -> Result<Option<(String, String)>, String> {
    let conn = open_db(db_path)?;
    let row = conn
        .query_row(
            "SELECT state, variables FROM character_quests WHERE characterId = ?1 AND questId = ?2",
            params![char_id, quest_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(|e| format!("Query quest {quest_id}: {e}"))?;
    let Some((state, raw)) = row else {
        return Ok(None);
    };
    let v: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("Malformed quest {quest_id} variables JSON '{raw}': {e}"))?;
    let obj = v
        .as_object()
        .ok_or_else(|| format!("Quest {quest_id} variables JSON is not an object: '{raw}'"))?;
    let cond = obj
        .get("cond")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("Quest {quest_id} variables JSON missing string 'cond': '{raw}'"))?;
    Ok(Some((state, cond.to_string())))
}

fn teleport(client: &mut C4WireClient, x: i32, y: i32, z: i32) -> Result<(), String> {
    let seq = client.next_seq();
    client.bypass(&format!("admin-teleport {x} {y} {z}"))?;
    let tp_pkt = client
        .wait_packet(seq, Duration::from_secs(5), |p| p.opcode == Some(0x28))
        .map_err(|e| format!("admin-teleport ({x},{y},{z}) missing 0x28: {e}"))?;
    let seq_app = client.next_seq().max(tp_pkt.seq.saturating_add(1));
    client.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30))?;
    let _ = client
        .wait_packet(seq_app, Duration::from_secs(5), |p| p.opcode == Some(0x04))
        .map_err(|e| format!("admin-teleport ({x},{y},{z}) missing 0x04 after 0x30: {e}"))?;
    client.pump(Duration::from_millis(350));
    Ok(())
}

fn set_level(client: &mut C4WireClient, level: i32) -> Result<(), String> {
    client.bypass(&format!("admin-set-level {level}"))?;
    client.pump(Duration::from_millis(700));
    Ok(())
}

fn assert_settled(db_path: &Path, t1_id: i64, t2_id: i64) -> Result<(), String> {
    let checks = [
        (t1_id, ADENA_ID, 90, "T1 Adena 100-30+20"),
        (t1_id, LESSER_HEALING_POTION_ID, 6, "T1 potions 10-6+2"),
        (t1_id, D_GRADE_SOULSHOT_ID, 6, "T1 D-grade soulshots 10-4"),
        (t2_id, ADENA_ID, 60, "T2 Adena 50-20+30"),
        (t2_id, LESSER_HEALING_POTION_ID, 9, "T2 potions 5-2+6"),
        (t2_id, D_GRADE_SOULSHOT_ID, 4, "T2 D-grade soulshots 0+4"),
    ];
    for (cid, item, want, label) in checks {
        let got = query_item_amount(db_path, cid, item)?;
        if got != want {
            return Err(format!("{label}: expected {want}, got {got}"));
        }
    }
    if query_item_rows_count(db_path, t1_id, LESSER_HEALING_POTION_ID)? != 1 {
        return Err("T1 potions did not merge into one stack".to_string());
    }
    if query_item_rows_count(db_path, t2_id, LESSER_HEALING_POTION_ID)? != 1 {
        return Err("T2 potions did not merge into one stack".to_string());
    }
    Ok(())
}

pub fn run(config: &SmokeConfig, ctx: &mut SuiteCtx) -> SmokeResult {
    let env = current_env_map();
    let opts = HarnessOptions {
        data_dir: Some(config.effective_data_dir()),
        ini_content: Some(party_trade_ini()),
        config_path: None,
        require_observer: false,
        temp_prefix: "l2-smoke-party-trade-",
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
    ctx.pass(
        "boot isolated l2-server",
        Some(format!("auth={} game={port}", harness.auth_port())),
    );

    let chars = [
        ("headless_1", "PartyOne"),
        ("headless_2", "PartyTwo"),
        ("headless_3", "PartyThree"),
        ("headless_4", "QuestOne"),
        ("headless_5", "QuestTwo"),
        ("headless_6", "TradeOne"),
        ("headless_7", "TradeTwo"),
    ];
    for (acc, name) in chars {
        ensure_account(&db_path, acc).map_err(|e| with_tail(e, &harness))?;
        ensure_char(port, acc, name, timeout).map_err(|e| with_tail(e, &harness))?;
    }
    let id_p1 = get_char_id(&db_path, "PartyOne").map_err(|e| with_tail(e, &harness))?;
    let id_p2 = get_char_id(&db_path, "PartyTwo").map_err(|e| with_tail(e, &harness))?;
    let id_p3 = get_char_id(&db_path, "PartyThree").map_err(|e| with_tail(e, &harness))?;
    let id_q1 = get_char_id(&db_path, "QuestOne").map_err(|e| with_tail(e, &harness))?;
    let id_q2 = get_char_id(&db_path, "QuestTwo").map_err(|e| with_tail(e, &harness))?;
    let id_t1 = get_char_id(&db_path, "TradeOne").map_err(|e| with_tail(e, &harness))?;
    let id_t2 = get_char_id(&db_path, "TradeTwo").map_err(|e| with_tail(e, &harness))?;

    for id in [id_p1, id_p2, id_p3] {
        set_char_state(&db_path, id, HUNT_SPOT.0, HUNT_SPOT.1, HUNT_SPOT.2, 1, 0, 0, 120, 126, 36, 38)
            .map_err(|e| with_tail(e, &harness))?;
    }
    for id in [id_q1, id_q2] {
        set_char_state(&db_path, id, WOLF_SPOT.0, WOLF_SPOT.1, WOLF_SPOT.2, 1, 0, 0, 120, 126, 36, 38)
            .map_err(|e| with_tail(e, &harness))?;
        insert_item(&db_path, id, WOLF_PELT_ID, "Wolf Pelt", 39, false, 0)
            .map_err(|e| with_tail(e, &harness))?;
        seed_quest_started(&db_path, id, 258, r#"{"cond":"1","revision":"0"}"#)
            .map_err(|e| with_tail(e, &harness))?;
    }
    for id in [id_t1, id_t2] {
        set_char_state(&db_path, id, SAFE_SPOT.0, SAFE_SPOT.1, SAFE_SPOT.2, 1, 0, 0, 120, 126, 36, 38)
            .map_err(|e| with_tail(e, &harness))?;
    }
    insert_item(&db_path, id_t1, ADENA_ID, "Adena", 100, false, 0).map_err(|e| with_tail(e, &harness))?;
    insert_item(&db_path, id_t1, LESSER_HEALING_POTION_ID, "Lesser Healing Potion", 10, false, 0).map_err(|e| with_tail(e, &harness))?;
    insert_item(&db_path, id_t1, D_GRADE_SOULSHOT_ID, "Soulshot: D-Grade", 10, false, 0).map_err(|e| with_tail(e, &harness))?;
    insert_item(&db_path, id_t2, ADENA_ID, "Adena", 50, false, 0).map_err(|e| with_tail(e, &harness))?;
    insert_item(&db_path, id_t2, LESSER_HEALING_POTION_ID, "Lesser Healing Potion", 5, false, 0).map_err(|e| with_tail(e, &harness))?;

    // --- 1. Party lifecycle ---
    let (mut a, a_ui) = login_and_read(port, "headless_1", true, 700, timeout).map_err(|e| with_tail(e, &harness))?;
    let (mut b, _) = login_and_read(port, "headless_2", true, 700, timeout).map_err(|e| with_tail(e, &harness))?;
    let (mut c, _) = login_and_read(port, "headless_3", true, 700, timeout).map_err(|e| with_tail(e, &harness))?;
    let a_id = id_p1 as i32;
    let b_id = id_p2 as i32;
    let c_id = id_p3 as i32;
    if a_ui.object_id != Some(a_id) {
        return Err(with_tail(
            format!("PartyOne actor_id mismatch: expected {a_id}, got {:?}", a_ui.object_id),
            &harness,
        ));
    }
    a.pump(Duration::from_millis(600));
    b.pump(Duration::from_millis(300));
    c.pump(Duration::from_millis(300));

    // Invite A -> B (distribution 2).
    let seq_b0 = b.next_seq();
    a.ask_for_team_up("PartyTwo", 2).map_err(|e| with_tail(e, &harness))?;
    let ask_pkt = b.wait_packet(seq_b0, timeout, |p| p.opcode == Some(0x39)).map_err(|e| with_tail(e, &harness))?;
    let ask = decode_ask_for_team_up(&ask_pkt.body).map_err(|e| with_tail(e.to_string(), &harness))?;
    if ask.requestor_name != "PartyOne" || ask.distribution != 2 {
        return Err(with_tail(format!("AskForTeamUp mismatch: {ask:?}"), &harness));
    }
    ctx.pass("invite: target receives AskForTeamUp(0x39) with requestor name and distribution", None);

    // Accept A <- B.
    let seq_a1 = a.next_seq();
    let seq_b1 = b.next_seq();
    b.answer_for_team_up(1).map_err(|e| with_tail(e, &harness))?;
    let b_all_pkt = b.wait_packet(seq_b1, timeout, |p| p.opcode == Some(0x4e)).map_err(|e| with_tail(e, &harness))?;
    let a_add_pkt = a.wait_packet(seq_a1, timeout, |p| p.opcode == Some(0x4f)).map_err(|e| with_tail(e, &harness))?;
    let a_join_pkt = a.wait_packet(seq_a1, timeout, |p| p.opcode == Some(0x3a)).map_err(|e| with_tail(e, &harness))?;
    a.pump(Duration::from_millis(400));
    b.pump(Duration::from_millis(200));
    let b_all = decode_party_small_window_all(&b_all_pkt.body).map_err(|e| with_tail(e.to_string(), &harness))?;
    let a_add = decode_party_small_window_add(&a_add_pkt.body).map_err(|e| with_tail(e.to_string(), &harness))?;
    let a_join = decode_join_party(&a_join_pkt.body).map_err(|e| with_tail(e.to_string(), &harness))?;
    if a_join.response != 1
        || b_all.leader_id != a_id
        || b_all.distribution != 2
        || b_all.count != 1
        || b_all.members.iter().map(|m| m.name.as_str()).collect::<Vec<_>>() != vec!["PartyOne"]
        || a_add.leader_id != a_id
        || a_add.distribution != 2
        || a_add.member.id != b_id
        || a_add.member.name != "PartyTwo"
        || a_add.member.level != 1
        || a_add.member.class_id != 0
        || a_add.member.max_hp <= 0
        || a_add.member.hp <= 0
    {
        return Err(with_tail("Party accept window payload mismatch", &harness));
    }
    let a_pos_pkt = a
        .packets_from(seq_a1)
        .find(|p| p.opcode == Some(0xa7))
        .ok_or_else(|| with_tail("PartyMemberPosition missing after accept", &harness))?;
    let a_pos = decode_party_member_position(&a_pos_pkt.body).map_err(|e| with_tail(e.to_string(), &harness))?;
    let mut pos_ids: Vec<i32> = a_pos.members.iter().map(|m| m.id).collect();
    pos_ids.sort();
    let mut want_ids = vec![a_id, b_id];
    want_ids.sort();
    if a_pos.count != 2 || pos_ids != want_ids {
        return Err(with_tail(format!("PartyMemberPosition mismatch: {a_pos:?}"), &harness));
    }
    if a.packets_from(seq_a1).any(|p| p.opcode == Some(0x25))
        || b.packets_from(seq_b1).any(|p| p.opcode == Some(0x25))
    {
        return Err(with_tail("Unexpected ActionFailed during party accept", &harness));
    }
    ctx.pass("accept: JoinParty(1), PartySmallWindowAll, PartySmallWindowAdd and PartyMemberPosition", None);

    // Decline C.
    let seq_c_ask = c.next_seq();
    a.ask_for_team_up("PartyThree", 2).map_err(|e| with_tail(e, &harness))?;
    let _ = c.wait_packet(seq_c_ask, timeout, |p| p.opcode == Some(0x39)).map_err(|e| with_tail(e, &harness))?;
    let seq_a_dec = a.next_seq();
    c.answer_for_team_up(0).map_err(|e| with_tail(e, &harness))?;
    let dec_pkt = a.wait_packet(seq_a_dec, timeout, |p| p.opcode == Some(0x3a)).map_err(|e| with_tail(e, &harness))?;
    if decode_join_party(&dec_pkt.body).map_err(|e| with_tail(e.to_string(), &harness))?.response != 0 {
        return Err(with_tail("Decline must emit JoinParty(0)", &harness));
    }
    c.pump(Duration::from_millis(300));
    if c.packets_from(seq_c_ask).any(|p| p.opcode == Some(0x4e)) {
        return Err(with_tail("Declined target must not receive PartySmallWindowAll", &harness));
    }
    ctx.pass("decline: requestor receives JoinParty(0), target receives no party window", None);

    // Invite guards: C4 emits JoinParty(0) + SystemMessage (154 = only leader, 160 = already in party).
    let seq_b_inv = b.next_seq();
    b.ask_for_team_up("PartyThree", 0).map_err(|e| with_tail(e, &harness))?;
    let b_rej = b.wait_packet(seq_b_inv, timeout, |p| p.opcode == Some(0x3a)).map_err(|e| with_tail(e, &harness))?;
    if decode_join_party(&b_rej.body).map_err(|e| with_tail(e.to_string(), &harness))?.response != 0 {
        return Err(with_tail("Non-leader invite must emit JoinParty(0)", &harness));
    }
    let _ = b
        .wait_packet(seq_b_inv, timeout, |p| {
            p.opcode == Some(0x64)
                && crate::wire_client::decode_system_message(&p.body)
                    .is_ok_and(|m| m.message_id == 154)
        })
        .map_err(|e| with_tail(e, &harness))?;
    let seq_a_dup = a.next_seq();
    a.ask_for_team_up("PartyTwo", 0).map_err(|e| with_tail(e, &harness))?;
    let a_rej = a.wait_packet(seq_a_dup, timeout, |p| p.opcode == Some(0x3a)).map_err(|e| with_tail(e, &harness))?;
    if decode_join_party(&a_rej.body).map_err(|e| with_tail(e.to_string(), &harness))?.response != 0 {
        return Err(with_tail("Already-in-party invite must emit JoinParty(0)", &harness));
    }
    let _ = a
        .wait_packet(seq_a_dup, timeout, |p| {
            p.opcode == Some(0x64)
                && crate::wire_client::decode_system_message(&p.body)
                    .is_ok_and(|m| m.message_id == 160)
        })
        .map_err(|e| with_tail(e, &harness))?;
    ctx.pass("invite guards: non-leader (154) and already-in-party target (160) both emit JoinParty(0)", None);

    // Third member joins.
    let seq_c2 = c.next_seq();
    let seq_a2 = a.next_seq();
    let seq_b2 = b.next_seq();
    a.ask_for_team_up("PartyThree", 2).map_err(|e| with_tail(e, &harness))?;
    let _ = c.wait_packet(seq_c2, timeout, |p| p.opcode == Some(0x39)).map_err(|e| with_tail(e, &harness))?;
    c.answer_for_team_up(1).map_err(|e| with_tail(e, &harness))?;
    let c_all_pkt = c.wait_packet(seq_c2, timeout, |p| p.opcode == Some(0x4e)).map_err(|e| with_tail(e, &harness))?;
    let a_add_c = a.wait_packet(seq_a2, timeout, |p| p.opcode == Some(0x4f)).map_err(|e| with_tail(e, &harness))?;
    let b_add_c = b.wait_packet(seq_b2, timeout, |p| p.opcode == Some(0x4f)).map_err(|e| with_tail(e, &harness))?;
    let _ = a.wait_packet(seq_a2, timeout, |p| p.opcode == Some(0x3a)).map_err(|e| with_tail(e, &harness))?;
    let c_all = decode_party_small_window_all(&c_all_pkt.body).map_err(|e| with_tail(e.to_string(), &harness))?;
    let mut c_names: Vec<&str> = c_all.members.iter().map(|m| m.name.as_str()).collect();
    c_names.sort();
    if decode_party_small_window_add(&a_add_c.body).map_err(|e| with_tail(e.to_string(), &harness))?.member.name != "PartyThree"
        || decode_party_small_window_add(&b_add_c.body).map_err(|e| with_tail(e.to_string(), &harness))?.member.name != "PartyThree"
        || c_all.leader_id != a_id
        || c_all.count != 2
        || c_names != vec!["PartyOne", "PartyTwo"]
    {
        return Err(with_tail("3-member party join window mismatch", &harness));
    }
    ctx.pass("third member joins: Add to existing, All(2) to new member", None);

    // Party chat.
    let seq_ca = a.next_seq();
    let seq_cb = b.next_seq();
    let seq_cc = c.next_seq();
    b.say("party hello", 3, None).map_err(|e| with_tail(e, &harness))?;
    let is_party_hello = |p: &crate::wire_client::LoggedPacket| {
        p.opcode == Some(0x4a)
            && decode_speak(&p.body).is_ok_and(|s| s.text == "party hello" && s.kind == 3 && s.speaker == "PartyTwo" && s.speaker_id == b_id)
    };
    let _ = a.wait_packet(seq_ca, timeout, is_party_hello).map_err(|e| with_tail(e, &harness))?;
    let _ = b.wait_packet(seq_cb, timeout, is_party_hello).map_err(|e| with_tail(e, &harness))?;
    let _ = c.wait_packet(seq_cc, timeout, is_party_hello).map_err(|e| with_tail(e, &harness))?;
    ctx.pass("party chat: Speak(3) relayed to every party member including speaker", None);

    // HUD update on level change.
    let seq_ha = a.next_seq();
    let seq_hc = c.next_seq();
    set_level(&mut b, 2).map_err(|e| with_tail(e, &harness))?;
    let is_b_lv2 = |p: &crate::wire_client::LoggedPacket| {
        p.opcode == Some(0x52)
            && decode_party_small_window_update(&p.body).is_ok_and(|u| u.id == b_id && u.level == 2)
    };
    let hud_a = a.wait_packet(seq_ha, timeout, is_b_lv2).map_err(|e| with_tail(e, &harness))?;
    let _ = c.wait_packet(seq_hc, timeout, is_b_lv2).map_err(|e| with_tail(e, &harness))?;
    if decode_party_small_window_update(&hud_a.body).map_err(|e| with_tail(e.to_string(), &harness))?.max_hp <= 126 {
        return Err(with_tail("Level-up HUD must carry increased max_hp", &harness));
    }
    ctx.pass("party HUD: level change emits PartySmallWindowUpdate to other members", None);
    set_level(&mut b, 1).map_err(|e| with_tail(e, &harness))?;

    // PartyMemberPosition after move.
    let seq_pa = a.next_seq();
    teleport(&mut b, HUNT_SPOT.0 + 350, HUNT_SPOT.1, HUNT_SPOT.2).map_err(|e| with_tail(e, &harness))?;
    let pos_pkt = a
        .wait_packet(seq_pa, timeout, |p| {
            p.opcode == Some(0xa7)
                && decode_party_member_position(&p.body).is_ok_and(|pm| {
                    pm.count == 3
                        && pm.members.iter().any(|m| m.id == b_id && (m.x - (HUNT_SPOT.0 + 350)).abs() <= 20)
                })
        })
        .map_err(|e| with_tail(e, &harness))?;
    let _ = pos_pkt;
    ctx.pass("party AoI: PartyMemberPosition follows a member move", None);

    // Oust C.
    let seq_oa = a.next_seq();
    let seq_ob = b.next_seq();
    let seq_oc = c.next_seq();
    a.oust_party_member("PartyThree").map_err(|e| with_tail(e, &harness))?;
    let _ = c.wait_packet(seq_oc, timeout, |p| p.opcode == Some(0x50)).map_err(|e| with_tail(e, &harness))?;
    let del_a = a.wait_packet(seq_oa, timeout, |p| p.opcode == Some(0x51)).map_err(|e| with_tail(e, &harness))?;
    let del_b = b.wait_packet(seq_ob, timeout, |p| p.opcode == Some(0x51)).map_err(|e| with_tail(e, &harness))?;
    let da = decode_party_small_window_delete(&del_a.body).map_err(|e| with_tail(e.to_string(), &harness))?;
    let db = decode_party_small_window_delete(&del_b.body).map_err(|e| with_tail(e.to_string(), &harness))?;
    if da.id != c_id || da.name != "PartyThree" || db.id != c_id || db.name != "PartyThree" {
        return Err(with_tail("Oust Delete packet mismatch", &harness));
    }
    let seq_cd = c.next_seq();
    c.dismiss_party().map_err(|e| with_tail(e, &harness))?;
    let _ = c.wait_packet(seq_cd, timeout, |p| p.opcode == Some(0x25)).map_err(|e| with_tail(e, &harness))?;
    let seq_ci = c.next_seq();
    c.ask_for_team_up("PartyOne", 0).map_err(|e| with_tail(e, &harness))?;
    let c_rej = c.wait_packet(seq_ci, timeout, |p| p.opcode == Some(0x3a)).map_err(|e| with_tail(e, &harness))?;
    if decode_join_party(&c_rej.body).map_err(|e| with_tail(e.to_string(), &harness))?.response != 0 {
        return Err(with_tail("Kicked member invite to PartyOne must emit JoinParty(0)", &harness));
    }
    let _ = c
        .wait_packet(seq_ci, timeout, |p| {
            p.opcode == Some(0x64)
                && crate::wire_client::decode_system_message(&p.body)
                    .is_ok_and(|m| m.message_id == 160)
        })
        .map_err(|e| with_tail(e, &harness))?;
    ctx.pass("oust: DeleteAll to kicked, Delete to remaining, kicked has no party state", None);

    // Re-invite C, leader A leaves -> B becomes leader.
    let seq_cr = c.next_seq();
    let seq_ar = a.next_seq();
    a.ask_for_team_up("PartyThree", 2).map_err(|e| with_tail(e, &harness))?;
    let _ = c.wait_packet(seq_cr, timeout, |p| p.opcode == Some(0x39)).map_err(|e| with_tail(e, &harness))?;
    c.answer_for_team_up(1).map_err(|e| with_tail(e, &harness))?;
    let _ = c.wait_packet(seq_cr, timeout, |p| p.opcode == Some(0x4e)).map_err(|e| with_tail(e, &harness))?;
    let _ = a.wait_packet(seq_ar, timeout, |p| p.opcode == Some(0x3a)).map_err(|e| with_tail(e, &harness))?;
    a.pump(Duration::from_millis(300));
    let seq_la = a.next_seq();
    let seq_lb = b.next_seq();
    let seq_lc = c.next_seq();
    a.dismiss_party().map_err(|e| with_tail(e, &harness))?;
    let _ = a.wait_packet(seq_la, timeout, |p| p.opcode == Some(0x50)).map_err(|e| with_tail(e, &harness))?;
    let b_nl = b
        .wait_packet(seq_lb, timeout, |p| {
            p.opcode == Some(0x4e)
                && decode_party_small_window_all(&p.body).is_ok_and(|w| w.leader_id == b_id)
        })
        .map_err(|e| with_tail(e, &harness))?;
    let c_nl = c
        .wait_packet(seq_lc, timeout, |p| {
            p.opcode == Some(0x4e)
                && decode_party_small_window_all(&p.body).is_ok_and(|w| w.leader_id == b_id)
        })
        .map_err(|e| with_tail(e, &harness))?;
    if decode_party_small_window_all(&b_nl.body).map_err(|e| with_tail(e.to_string(), &harness))?.members.iter().map(|m| m.name.as_str()).collect::<Vec<_>>() != vec!["PartyThree"]
        || decode_party_small_window_all(&c_nl.body).map_err(|e| with_tail(e.to_string(), &harness))?.members.iter().map(|m| m.name.as_str()).collect::<Vec<_>>() != vec!["PartyTwo"]
        || !b.packets_from(seq_lb).any(|p| p.opcode == Some(0x51))
    {
        return Err(with_tail("Leader leave reassignment mismatch", &harness));
    }
    ctx.pass("leader leave: leadership passes to next member with refreshed windows", None);

    // Leader dismiss (0x2d).
    let seq_db = b.next_seq();
    let seq_dc = c.next_seq();
    b.request_dismiss_party().map_err(|e| with_tail(e, &harness))?;
    let _ = b.wait_packet(seq_db, timeout, |p| p.opcode == Some(0x50)).map_err(|e| with_tail(e, &harness))?;
    let _ = c.wait_packet(seq_dc, timeout, |p| p.opcode == Some(0x50)).map_err(|e| with_tail(e, &harness))?;
    ctx.pass("leader dismiss (0x2d): every remaining member receives DeleteAll", None);

    // Party relogin cleanup.
    let seq_ai = a.next_seq();
    let seq_bi = b.next_seq();
    a.ask_for_team_up("PartyTwo", 0).map_err(|e| with_tail(e, &harness))?;
    let _ = b.wait_packet(seq_bi, timeout, |p| p.opcode == Some(0x39)).map_err(|e| with_tail(e, &harness))?;
    b.answer_for_team_up(1).map_err(|e| with_tail(e, &harness))?;
    let _ = a.wait_packet(seq_ai, timeout, |p| p.opcode == Some(0x3a)).map_err(|e| with_tail(e, &harness))?;
    a.pump(Duration::from_millis(300));
    let seq_a_lo = a.next_seq();
    b.logout_graceful(Duration::from_millis(1500));
    let _ = a
        .wait_packet(seq_a_lo, timeout, |p| {
            p.opcode == Some(0x51) && decode_party_small_window_delete(&p.body).is_ok_and(|d| d.id == b_id)
        })
        .map_err(|e| with_tail(e, &harness))?;
    let _ = a.wait_packet(seq_a_lo, timeout, |p| p.opcode == Some(0x50)).map_err(|e| with_tail(e, &harness))?;
    let (mut b_back, _) = login_and_read(port, "headless_2", true, 500, timeout).map_err(|e| with_tail(e, &harness))?;
    if b_back.packet_log().iter().any(|p| matches!(p.opcode, Some(0x4e | 0x4f)))
        || !b_back.packet_log().iter().any(|p| p.opcode == Some(0x50))
    {
        return Err(with_tail("Relogin after logout must have reset party window only", &harness));
    }
    ctx.pass("logout cleanup: offline member removed, 2-member party ends; relogin clean", None);
    c.logout_graceful(Duration::from_millis(1500));

    // --- 2. Party EXP/SP split ---
    let seq_a3 = a.next_seq();
    let seq_b3 = b_back.next_seq();
    a.ask_for_team_up("PartyTwo", 0).map_err(|e| with_tail(e, &harness))?;
    let _ = b_back.wait_packet(seq_b3, timeout, |p| p.opcode == Some(0x39)).map_err(|e| with_tail(e, &harness))?;
    b_back.answer_for_team_up(1).map_err(|e| with_tail(e, &harness))?;
    let _ = a.wait_packet(seq_a3, timeout, |p| p.opcode == Some(0x3a)).map_err(|e| with_tail(e, &harness))?;
    let _ = b_back.wait_packet(seq_b3, timeout, |p| p.opcode == Some(0x4e)).map_err(|e| with_tail(e, &harness))?;
    a.pump(Duration::from_millis(400));

    let mut dead_gremlins = HashSet::new();
    let g1 = wait_for_mob(&mut a, GREMLIN_TEMPLATE_ID, true, &dead_gremlins, 700.0, Duration::from_secs(10))
        .map_err(|e| with_tail(e, &harness))?;
    dead_gremlins.insert(g1.object_id);
    let seq_ka1 = a.next_seq();
    let seq_kb1 = b_back.next_seq();
    let _ = kill_mob(&mut a, &g1, Duration::from_secs(25), 1600).map_err(|e| with_tail(e, &harness))?;
    b_back.pump(Duration::from_millis(400));
    let ae1 = console_messages(a.packet_log(), seq_ka1, Some(95));
    let be1 = console_messages(b_back.packet_log(), seq_kb1, Some(95));
    if ae1.len() != 1 || msg_int_args(&ae1[0].1) != vec![19, 1] || be1.len() != 1 || msg_int_args(&be1[0].1) != vec![19, 1] {
        return Err(with_tail(format!("Party split mismatch: A={ae1:?} B={be1:?}"), &harness));
    }
    let _ = wait_for_char_progress(&db_path, "PartyOne", Duration::from_secs(8), |r| r.exp == 19 && r.sp == 1)
        .map_err(|e| with_tail(e, &harness))?;
    let _ = wait_for_char_progress(&db_path, "PartyTwo", Duration::from_secs(8), |r| r.exp == 19 && r.sp == 1)
        .map_err(|e| with_tail(e, &harness))?;
    let a_post: Vec<_> = a.packets_from(seq_ka1).cloned().collect();
    let b_post: Vec<_> = b_back.packets_from(seq_kb1).cloned().collect();
    let a_ui_post = crate::smokes::latest_user_info(&a_post)
        .ok_or_else(|| with_tail("PartyOne missing refreshed UserInfo after party kill", &harness))?.1;
    let b_ui_post = crate::smokes::latest_user_info(&b_post)
        .ok_or_else(|| with_tail("PartyTwo missing refreshed UserInfo after party kill", &harness))?.1;
    if (a_ui_post.level, a_ui_post.exp, a_ui_post.sp) != (Some(1), Some(19), Some(1))
        || (b_ui_post.level, b_ui_post.exp, b_ui_post.sp) != (Some(1), Some(19), Some(1))
    {
        return Err(with_tail(
            format!(
                "Party kill UserInfo mismatch: A={:?} B={:?}",
                (a_ui_post.level, a_ui_post.exp, a_ui_post.sp),
                (b_ui_post.level, b_ui_post.exp, b_ui_post.sp)
            ),
            &harness,
        ));
    }
    let has_su_for = |pkts: &[crate::wire_client::LoggedPacket], obj_id: i32| {
        pkts.iter().any(|p| {
            p.opcode == Some(0x0e)
                && decode_status_update(&p.body).is_ok_and(|su| su.object_id == obj_id)
        })
    };
    if !has_su_for(&a_post, a_id) || !has_su_for(&b_post, b_id) {
        return Err(with_tail("Party kill missing StatusUpdate(0x0e) for PartyOne or PartyTwo", &harness));
    }
    ctx.pass("party of 2 (level 1) kills Gremlin: each gets 19 EXP / 1 SP (29.39 * 1.30 / 2 floor), UserInfo+StatusUpdate, DB rows", None);

    // Out-of-range negative control -> solo 29/2.
    teleport(&mut b_back, HUNT_SPOT.0 + FAR_OFFSET, HUNT_SPOT.1, HUNT_SPOT.2)
        .map_err(|e| with_tail(e, &harness))?;
    let g2 = wait_for_mob(&mut a, GREMLIN_TEMPLATE_ID, true, &dead_gremlins, 700.0, Duration::from_secs(10))
        .map_err(|e| with_tail(e, &harness))?;
    dead_gremlins.insert(g2.object_id);
    let seq_fa = a.next_seq();
    let seq_fb = b_back.next_seq();
    let _ = kill_mob(&mut a, &g2, Duration::from_secs(25), 1600).map_err(|e| with_tail(e, &harness))?;
    b_back.pump(Duration::from_millis(400));
    let afe = console_messages(a.packet_log(), seq_fa, Some(95));
    let bfe = console_messages(b_back.packet_log(), seq_fb, Some(95));
    if afe.len() != 1 || msg_int_args(&afe[0].1) != vec![29, 2] || !bfe.is_empty() {
        return Err(with_tail(format!("Out-of-range party split mismatch: A={afe:?} B={bfe:?}"), &harness));
    }
    let _ = wait_for_char_progress(&db_path, "PartyOne", Duration::from_secs(8), |r| r.exp == 48 && r.sp == 3)
        .map_err(|e| with_tail(e, &harness))?;
    let b_stay = get_char_progress_by_name(&db_path, "PartyTwo")
        .map_err(|e| with_tail(e, &harness))?
        .ok_or_else(|| with_tail("PartyTwo DB row missing after out-of-range kill", &harness))?;
    if (b_stay.exp, b_stay.sp) != (19, 1) {
        return Err(with_tail("Out-of-range member DB EXP changed", &harness));
    }
    ctx.pass("negative control: out-of-range party member gets no EXP/SP; killer gets solo 29/2", None);

    // Level gap check: level-20 B vs level-1 A.
    teleport(&mut b_back, HUNT_SPOT.0 + 350, HUNT_SPOT.1, HUNT_SPOT.2).map_err(|e| with_tail(e, &harness))?;
    set_level(&mut b_back, 20).map_err(|e| with_tail(e, &harness))?;
    let b_before_gap = get_char_progress_by_name(&db_path, "PartyTwo")
        .map_err(|e| with_tail(e, &harness))?
        .ok_or_else(|| with_tail("PartyTwo DB row missing before level-gap kill", &harness))?;
    let g3 = wait_for_mob(&mut a, GREMLIN_TEMPLATE_ID, true, &dead_gremlins, 700.0, Duration::from_secs(10))
        .map_err(|e| with_tail(e, &harness))?;
    let seq_ga = a.next_seq();
    let seq_gb = b_back.next_seq();
    let _ = kill_mob(&mut a, &g3, Duration::from_secs(25), 1600).map_err(|e| with_tail(e, &harness))?;
    b_back.pump(Duration::from_millis(400));
    let age = console_messages(a.packet_log(), seq_ga, Some(95));
    let bge = console_messages(b_back.packet_log(), seq_gb, Some(95));
    if age.len() != 1 || msg_int_args(&age[0].1) != vec![0, 0] || bge.len() != 1 || msg_int_args(&bge[0].1) != vec![2, 0] {
        return Err(with_tail(format!("Level gap split mismatch: A={age:?} B={bge:?}"), &harness));
    }
    let _ = wait_for_char_progress(&db_path, "PartyTwo", Duration::from_secs(8), |r| r.exp == b_before_gap.exp + 2)
        .map_err(|e| with_tail(e, &harness))?;
    let a_after_gap = get_char_progress_by_name(&db_path, "PartyOne")
        .map_err(|e| with_tail(e, &harness))?
        .ok_or_else(|| with_tail("PartyOne DB row missing after level-gap kill", &harness))?;
    if (a_after_gap.exp, a_after_gap.sp) != (48, 3) {
        return Err(with_tail(
            format!("Level-1 killer DB progress drifted during level-gap kill: expected 48/3, got {}/{}", a_after_gap.exp, a_after_gap.sp),
            &harness,
        ));
    }
    ctx.pass("level gap (C4 v2.1): level-1 killer 0/0 (DB 48/3), level-20 member 2/0", None);

    a.logout_graceful(Duration::from_millis(1500));
    b_back.logout_graceful(Duration::from_millis(1500));

    // --- 3. Party quest kill credit (Q258 Bring Wolf Pelts) ---
    let (mut q1, _) = login_and_read(port, "headless_4", true, 600, timeout).map_err(|e| with_tail(e, &harness))?;
    let (mut q2, _) = login_and_read(port, "headless_5", true, 600, timeout).map_err(|e| with_tail(e, &harness))?;
    set_level(&mut q1, 10).map_err(|e| with_tail(e, &harness))?;
    set_level(&mut q2, 10).map_err(|e| with_tail(e, &harness))?;
    let seq_q2 = q2.next_seq();
    q1.ask_for_team_up("QuestTwo", 0).map_err(|e| with_tail(e, &harness))?;
    let _ = q2.wait_packet(seq_q2, timeout, |p| p.opcode == Some(0x39)).map_err(|e| with_tail(e, &harness))?;
    q2.answer_for_team_up(1).map_err(|e| with_tail(e, &harness))?;
    let _ = q2.wait_packet(seq_q2, timeout, |p| p.opcode == Some(0x4e)).map_err(|e| with_tail(e, &harness))?;
    q1.pump(Duration::from_millis(400));

    let wolf = wait_for_mob(&mut q1, WOLF_TEMPLATE_ID, true, &HashSet::new(), 1800.0, Duration::from_secs(12))
        .map_err(|e| with_tail(e, &harness))?;
    teleport(&mut q1, wolf.x + 40, wolf.y, wolf.z).map_err(|e| with_tail(e, &harness))?;
    let seq_qk1 = q1.next_seq();
    let seq_qk2 = q2.next_seq();
    let _ = kill_mob(&mut q1, &wolf, Duration::from_secs(25), 1600).map_err(|e| with_tail(e, &harness))?;
    q2.pump(Duration::from_millis(400));
    if !q1.packets_from(seq_qk1).any(|p| p.opcode == Some(0x80))
        || !q2.packets_from(seq_qk2).any(|p| p.opcode == Some(0x80))
        || !q1.packets_from(seq_qk1).any(|p| p.opcode == Some(0x98))
        || !q2.packets_from(seq_qk2).any(|p| p.opcode == Some(0x98))
    {
        return Err(with_tail("Party quest credit missing QuestList/PlaySound", &harness));
    }
    if query_item_amount(&db_path, id_q1, WOLF_PELT_ID).map_err(|e| with_tail(e, &harness))? != 40
        || query_item_amount(&db_path, id_q2, WOLF_PELT_ID).map_err(|e| with_tail(e, &harness))? != 40
    {
        return Err(with_tail("Party quest credit must grant 40th pelt to both members", &harness));
    }
    if query_quest_state_cond(&db_path, id_q1, 258).map_err(|e| with_tail(e, &harness))? != Some(("started".into(), "2".into()))
        || query_quest_state_cond(&db_path, id_q2, 258).map_err(|e| with_tail(e, &harness))? != Some(("started".into(), "2".into()))
    {
        return Err(with_tail("Q258 must advance cond 1 -> 2 for both members", &harness));
    }
    if console_messages(q1.packet_log(), seq_qk1, Some(95)).len() != 1
        || console_messages(q2.packet_log(), seq_qk2, Some(95)).len() != 1
    {
        return Err(with_tail("Both party members must receive EXP/SP for wolf kill", &harness));
    }
    ctx.pass("party quest credit (Q258): both get QuestList, sound, 40 pelts, cond 2, EXP/SP", None);
    q1.logout_graceful(Duration::from_millis(1500));
    q2.logout_graceful(Duration::from_millis(1500));

    // --- 4. Player-to-player trade ---
    let (mut t1, _) = login_and_read(port, "headless_6", true, 700, timeout).map_err(|e| with_tail(e, &harness))?;
    let (mut t2, _) = login_and_read(port, "headless_7", true, 700, timeout).map_err(|e| with_tail(e, &harness))?;
    let t1_id = id_t1 as i32;
    let t2_id = id_t2 as i32;
    t1.pump(Duration::from_millis(500));

    let t1_adena = query_item_object_id(&db_path, id_t1, ADENA_ID).map_err(|e| with_tail(e, &harness))?;
    let t1_potion = query_item_object_id(&db_path, id_t1, LESSER_HEALING_POTION_ID).map_err(|e| with_tail(e, &harness))?;
    let t1_shot = query_item_object_id(&db_path, id_t1, D_GRADE_SOULSHOT_ID).map_err(|e| with_tail(e, &harness))?;
    let t2_adena = query_item_object_id(&db_path, id_t2, ADENA_ID).map_err(|e| with_tail(e, &harness))?;
    let t2_potion = query_item_object_id(&db_path, id_t2, LESSER_HEALING_POTION_ID).map_err(|e| with_tail(e, &harness))?;

    // Trade guards: self, unknown, out-of-range.
    let s = t1.next_seq();
    t1.trade_request(t1_id).map_err(|e| with_tail(e, &harness))?;
    let _ = t1.wait_packet(s, timeout, |p| p.opcode == Some(0x25)).map_err(|e| with_tail(e, &harness))?;
    let s = t1.next_seq();
    t1.trade_request(99_999_999).map_err(|e| with_tail(e, &harness))?;
    let _ = t1.wait_packet(s, timeout, |p| p.opcode == Some(0x25)).map_err(|e| with_tail(e, &harness))?;
    teleport(&mut t2, SAFE_SPOT.0 + 500, SAFE_SPOT.1, SAFE_SPOT.2).map_err(|e| with_tail(e, &harness))?;
    let s = t1.next_seq();
    t1.trade_request(t2_id).map_err(|e| with_tail(e, &harness))?;
    let _ = t1.wait_packet(s, timeout, |p| p.opcode == Some(0x25)).map_err(|e| with_tail(e, &harness))?;
    teleport(&mut t2, SAFE_SPOT.0, SAFE_SPOT.1, SAFE_SPOT.2).map_err(|e| with_tail(e, &harness))?;
    ctx.pass("trade guards: self, unknown, and out-of-range return ActionFailed", None);

    // Request + decline.
    let sb = t2.next_seq();
    t1.trade_request(t2_id).map_err(|e| with_tail(e, &harness))?;
    let req_pkt = t2.wait_packet(sb, timeout, |p| p.opcode == Some(0x5e)).map_err(|e| with_tail(e, &harness))?;
    if decode_send_trade_request(&req_pkt.body).map_err(|e| with_tail(e.to_string(), &harness))?.sender_id != t1_id {
        return Err(with_tail("TradeRequest sender_id mismatch", &harness));
    }
    let sa = t1.next_seq();
    t2.answer_trade_request(0).map_err(|e| with_tail(e, &harness))?;
    let dec = t1.wait_packet(sa, timeout, |p| p.opcode == Some(0x22)).map_err(|e| with_tail(e, &harness))?;
    if decode_trade_done(&dec.body).map_err(|e| with_tail(e.to_string(), &harness))?.result != 0 {
        return Err(with_tail("Declined trade must emit TradeDone(0)", &harness));
    }
    t1.pump(Duration::from_millis(250));
    if t1.packets_from(sa).any(|p| p.opcode == Some(0x1e)) || t2.packets_from(sb).any(|p| p.opcode == Some(0x1e)) {
        return Err(with_tail("Declined trade must not open TradeStart", &harness));
    }
    ctx.pass("trade request: SendTradeRequest(0x5e) and decline -> TradeDone(0)", None);

    // Open escrow, negative add guards, cancel.
    let sb = t2.next_seq();
    t1.trade_request(t2_id).map_err(|e| with_tail(e, &harness))?;
    let _ = t2.wait_packet(sb, timeout, |p| p.opcode == Some(0x5e)).map_err(|e| with_tail(e, &harness))?;
    let sa = t1.next_seq();
    t2.answer_trade_request(1).map_err(|e| with_tail(e, &harness))?;
    let ts_a = decode_trade_start(&t1.wait_packet(sa, timeout, |p| p.opcode == Some(0x1e)).map_err(|e| with_tail(e, &harness))?.body)
        .map_err(|e| with_tail(e.to_string(), &harness))?;
    let ts_b = decode_trade_start(&t2.wait_packet(sb, timeout, |p| p.opcode == Some(0x1e)).map_err(|e| with_tail(e, &harness))?.body)
        .map_err(|e| with_tail(e.to_string(), &harness))?;
    if ts_a.partner_id != t2_id
        || ts_b.partner_id != t1_id
        || !ts_a.items.iter().any(|i| i.item_id == ADENA_ID as i32 && i.amount == 100)
        || !ts_a.items.iter().any(|i| i.item_id == LESSER_HEALING_POTION_ID as i32 && i.amount == 10)
        || !ts_a.items.iter().any(|i| i.item_id == D_GRADE_SOULSHOT_ID as i32 && i.amount == 10)
        || !ts_b.items.iter().any(|i| i.item_id == ADENA_ID as i32 && i.amount == 50)
        || ts_b.items.iter().any(|i| i.item_id == D_GRADE_SOULSHOT_ID as i32)
    {
        return Err(with_tail("TradeStart inventory list mismatch", &harness));
    }
    let sa = t1.next_seq();
    let sb = t2.next_seq();
    t1.add_trade_item(t1_adena, 5, 0).map_err(|e| with_tail(e, &harness))?;
    let own = decode_trade_add(&t1.wait_packet(sa, timeout, |p| p.opcode == Some(0x20)).map_err(|e| with_tail(e, &harness))?.body, 0x20)
        .map_err(|e| with_tail(e.to_string(), &harness))?;
    let _ = t1.wait_packet(sa, timeout, |p| p.opcode == Some(0x74)).map_err(|e| with_tail(e, &harness))?;
    let oth = decode_trade_add(&t2.wait_packet(sb, timeout, |p| p.opcode == Some(0x21)).map_err(|e| with_tail(e, &harness))?.body, 0x21)
        .map_err(|e| with_tail(e.to_string(), &harness))?;
    if own.item.object_id != t1_adena || own.item.amount != 5 || oth.item.object_id != t1_adena || oth.item.amount != 5 {
        return Err(with_tail("TradeOwnAdd/TradeOtherAdd mismatch", &harness));
    }
    // Duplicate, over-count, unknown object.
    for (oid, cnt) in [(t1_adena, 5), (t1_potion, 999), (99_999_999, 1)] {
        let s = t1.next_seq();
        t1.add_trade_item(oid, cnt, 0).map_err(|e| with_tail(e, &harness))?;
        let _ = t1.wait_packet(s, timeout, |p| p.opcode == Some(0x25)).map_err(|e| with_tail(e, &harness))?;
    }
    let s = t2.next_seq();
    t2.add_trade_item(t2_adena, 60, 0).map_err(|e| with_tail(e, &harness))?;
    let _ = t2.wait_packet(s, timeout, |p| p.opcode == Some(0x25)).map_err(|e| with_tail(e, &harness))?;
    let sa = t1.next_seq();
    let sb = t2.next_seq();
    t1.trade_done(0).map_err(|e| with_tail(e, &harness))?;
    if decode_trade_done(&t1.wait_packet(sa, timeout, |p| p.opcode == Some(0x22)).map_err(|e| with_tail(e, &harness))?.body).map_err(|e| with_tail(e.to_string(), &harness))?.result != 0
        || decode_trade_done(&t2.wait_packet(sb, timeout, |p| p.opcode == Some(0x22)).map_err(|e| with_tail(e, &harness))?.body).map_err(|e| with_tail(e.to_string(), &harness))?.result != 0
    {
        return Err(with_tail("Trade cancel must emit TradeDone(0) on both", &harness));
    }
    if query_item_amount(&db_path, id_t1, ADENA_ID).map_err(|e| with_tail(e, &harness))? != 100
        || query_item_amount(&db_path, id_t2, ADENA_ID).map_err(|e| with_tail(e, &harness))? != 50
    {
        return Err(with_tail("Cancelled trade mutated Adena", &harness));
    }
    ctx.pass("trade add guards and cancel -> TradeDone(0), inventories untouched", None);

    // Out-of-range mid-trade cancels escrow.
    let sb = t2.next_seq();
    let sa = t1.next_seq();
    t1.trade_request(t2_id).map_err(|e| with_tail(e, &harness))?;
    let _ = t2.wait_packet(sb, timeout, |p| p.opcode == Some(0x5e)).map_err(|e| with_tail(e, &harness))?;
    t2.answer_trade_request(1).map_err(|e| with_tail(e, &harness))?;
    let _ = t1.wait_packet(sa, timeout, |p| p.opcode == Some(0x1e)).map_err(|e| with_tail(e, &harness))?;
    let _ = t2.wait_packet(sb, timeout, |p| p.opcode == Some(0x1e)).map_err(|e| with_tail(e, &harness))?;
    let sa = t1.next_seq();
    teleport(&mut t2, SAFE_SPOT.0 + 500, SAFE_SPOT.1, SAFE_SPOT.2).map_err(|e| with_tail(e, &harness))?;
    let oor = t1.wait_packet(sa, Duration::from_secs(4), |p| p.opcode == Some(0x22)).map_err(|e| with_tail(e, &harness))?;
    if decode_trade_done(&oor.body).map_err(|e| with_tail(e.to_string(), &harness))?.result != 0 {
        return Err(with_tail("Out-of-range trade cancel must emit TradeDone(0)", &harness));
    }
    teleport(&mut t2, SAFE_SPOT.0, SAFE_SPOT.1, SAFE_SPOT.2).map_err(|e| with_tail(e, &harness))?;
    ctx.pass("trade safety: moving out of range cancels open escrow", None);

    // Logout mid-trade cancels for partner.
    let sb = t2.next_seq();
    let sa = t1.next_seq();
    t1.trade_request(t2_id).map_err(|e| with_tail(e, &harness))?;
    let _ = t2.wait_packet(sb, timeout, |p| p.opcode == Some(0x5e)).map_err(|e| with_tail(e, &harness))?;
    t2.answer_trade_request(1).map_err(|e| with_tail(e, &harness))?;
    let _ = t1.wait_packet(sa, timeout, |p| p.opcode == Some(0x1e)).map_err(|e| with_tail(e, &harness))?;
    let _ = t2.wait_packet(sb, timeout, |p| p.opcode == Some(0x1e)).map_err(|e| with_tail(e, &harness))?;
    let sa = t1.next_seq();
    t1.add_trade_item(t1_adena, 10, 0).map_err(|e| with_tail(e, &harness))?;
    let _ = t1.wait_packet(sa, timeout, |p| p.opcode == Some(0x20)).map_err(|e| with_tail(e, &harness))?;
    let _ = t2.wait_packet(sb, timeout, |p| p.opcode == Some(0x21)).map_err(|e| with_tail(e, &harness))?;
    let sb_lo = t2.next_seq();
    t1.logout_graceful(Duration::from_millis(1500));
    let lo_done = t2.wait_packet(sb_lo, Duration::from_secs(4), |p| p.opcode == Some(0x22)).map_err(|e| with_tail(e, &harness))?;
    if decode_trade_done(&lo_done.body).map_err(|e| with_tail(e.to_string(), &harness))?.result != 0
        || query_item_amount(&db_path, id_t1, ADENA_ID).map_err(|e| with_tail(e, &harness))? != 100
    {
        return Err(with_tail("Logout mid-trade must cancel cleanly without moving items", &harness));
    }
    ctx.pass("trade safety: logout during trade cancels for partner and moves no items", None);

    // Full two-sided settlement.
    let (mut t1b, _) = login_and_read(port, "headless_6", true, 600, timeout).map_err(|e| with_tail(e, &harness))?;
    let sb = t2.next_seq();
    t1b.trade_request(t2_id).map_err(|e| with_tail(e, &harness))?;
    let _ = t2.wait_packet(sb, timeout, |p| p.opcode == Some(0x5e)).map_err(|e| with_tail(e, &harness))?;
    let sa = t1b.next_seq();
    t2.answer_trade_request(1).map_err(|e| with_tail(e, &harness))?;
    let _ = t1b.wait_packet(sa, timeout, |p| p.opcode == Some(0x1e)).map_err(|e| with_tail(e, &harness))?;
    let _ = t2.wait_packet(sb, timeout, |p| p.opcode == Some(0x1e)).map_err(|e| with_tail(e, &harness))?;

    for (oid, amt) in [(t1_adena, 30), (t1_potion, 6), (t1_shot, 4)] {
        let sa = t1b.next_seq();
        let sb = t2.next_seq();
        t1b.add_trade_item(oid, amt, 0).map_err(|e| with_tail(e, &harness))?;
        let _ = t1b.wait_packet(sa, timeout, |p| p.opcode == Some(0x20)).map_err(|e| with_tail(e, &harness))?;
        let _ = t1b.wait_packet(sa, timeout, |p| p.opcode == Some(0x74)).map_err(|e| with_tail(e, &harness))?;
        let _ = t2.wait_packet(sb, timeout, |p| p.opcode == Some(0x21)).map_err(|e| with_tail(e, &harness))?;
    }
    for (oid, amt) in [(t2_adena, 20), (t2_potion, 2)] {
        let sb = t2.next_seq();
        let sa = t1b.next_seq();
        t2.add_trade_item(oid, amt, 0).map_err(|e| with_tail(e, &harness))?;
        let _ = t2.wait_packet(sb, timeout, |p| p.opcode == Some(0x20)).map_err(|e| with_tail(e, &harness))?;
        let _ = t2.wait_packet(sb, timeout, |p| p.opcode == Some(0x74)).map_err(|e| with_tail(e, &harness))?;
        let _ = t1b.wait_packet(sa, timeout, |p| p.opcode == Some(0x21)).map_err(|e| with_tail(e, &harness))?;
    }

    let sa = t1b.next_seq();
    let sb = t2.next_seq();
    t1b.trade_done(1).map_err(|e| with_tail(e, &harness))?;
    let _ = t2.wait_packet(sb, timeout, |p| p.opcode == Some(0x64)).map_err(|e| with_tail(e, &harness))?;
    let s_lock = t1b.next_seq();
    t1b.add_trade_item(t1_shot, 1, 0).map_err(|e| with_tail(e, &harness))?;
    let _ = t1b.wait_packet(s_lock, timeout, |p| p.opcode == Some(0x25)).map_err(|e| with_tail(e, &harness))?;
    t2.trade_done(1).map_err(|e| with_tail(e, &harness))?;
    let _ = t1b
        .wait_packet(sa, Duration::from_secs(5), |p| {
            p.opcode == Some(0x22) && decode_trade_done(&p.body).is_ok_and(|d| d.result == 1)
        })
        .map_err(|e| with_tail(e, &harness))?;
    let _ = t2
        .wait_packet(sb, Duration::from_secs(5), |p| {
            p.opcode == Some(0x22) && decode_trade_done(&p.body).is_ok_and(|d| d.result == 1)
        })
        .map_err(|e| with_tail(e, &harness))?;
    t1b.pump(Duration::from_millis(500));
    t2.pump(Duration::from_millis(500));
    assert_settled(&db_path, id_t1, id_t2).map_err(|e| with_tail(e, &harness))?;
    let has_load = |c: &C4WireClient, since: u64| {
        c.packets_from(since).any(|p| p.opcode == Some(0x04))
            && c.packets_from(since).any(|p| p.opcode == Some(0x1b))
            && c.packets_from(since).any(|p| {
                p.opcode == Some(0x0e)
                    && decode_status_update(&p.body).is_ok_and(|su| su.attrs.iter().any(|&(k, _)| k == 0x0e))
            })
    };
    if !has_load(&t1b, sa) || !has_load(&t2, sb) {
        return Err(with_tail("Trade settle missing UserInfo/ItemsList/StatusUpdate(cur_load)", &harness));
    }
    ctx.pass("trade settle: atomic swap + refreshed UserInfo/ItemsList/load", None);

    // Relogin persistence.
    t1b.logout_graceful(Duration::from_millis(1500));
    t2.logout_graceful(Duration::from_millis(1500));
    let (mut t1c, u1) = login_and_read(port, "headless_6", true, 500, timeout).map_err(|e| with_tail(e, &harness))?;
    let (mut t2c, u2) = login_and_read(port, "headless_7", true, 500, timeout).map_err(|e| with_tail(e, &harness))?;
    assert_settled(&db_path, id_t1, id_t2).map_err(|e| with_tail(e, &harness))?;
    if u1.level != Some(1) || u2.level != Some(1) {
        return Err(with_tail("Relogin level mismatch after trade", &harness));
    }
    t1c.logout_graceful(Duration::from_millis(1500));
    t2c.logout_graceful(Duration::from_millis(1500));
    ctx.pass("trade persistence: relogin restores settled stack amounts", None);

    let stop = harness.stop_strict("clean shutdown").map_err(err_msg)?;
    ctx.pass("clean shutdown exit 0", Some(format!("exit={:?}", stop.exit_code)));
    harness.shutdown();
    Ok(())
}
