//! Live TCP NPC dialog & merchant oracle (ported from `scripts/live-npc-dialog-oracle.js`).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::Duration;

use rusqlite::params;
use serde_json::Value;

use crate::checker::current_env_map;
use crate::server_harness::{HarnessOptions, ServerHarness};
use crate::smokes::{
    ensure_char, err_msg, login_and_read, open_db, select_target, with_tail, SmokeConfig,
    SmokeResult, SuiteCtx,
};
use crate::wire_client::{decode_npc_html_message, decode_npc_info_header, C4WireClient};

const ACCOUNT: &str = "headless_1";
const CHAR_NAME: &str = "HeadlessChar1";

const NOQUEST_MARKERS: &[&str] = &[
    "you are either not on a quest",
    "you are not on a quest that involves this npc",
    "don't meet this npc's minimum quest requirements",
    "minimum quest requirements",
];

const QUEST_REFUSAL_MARKERS: &[&str] = &[
    "come back after reaching level",
    "come back at level",
    "return at level",
    "this task is for adventurers below level",
    "you have already completed this quest",
    "you have already completed the ",
    "you must first bring",
    "this task is for dark elves only",
    "this duty is for orcs only",
    "this quest is only for",
    "this journey is for ",
    "this adventure is for ",
    "only elves of level",
    "only dark elves of level",
    "only elves may",
    "only humans may",
    "only dwarves may",
    "only dark elves may",
    "only orcs may",
    "only mystics may",
    "only fighters may",
    "only level ",
];

fn npc_dialog_ini() -> String {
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
     progressionPreset = x1\n"
        .to_string()
}

fn load_display_id_map(data_dir: &Path) -> HashMap<i32, i32> {
    let mut raw_pairs = Vec::new();
    let mut real_self_ids = HashSet::new();
    let mut stack = vec![data_dir.join("Npcs")];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().and_then(|s| s.to_str()) == Some("json") {
                let Ok(text) = fs::read_to_string(&p) else {
                    continue;
                };
                let Ok(val) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                let list = val
                    .as_array()
                    .or_else(|| val.get("npcs").and_then(Value::as_array));
                let Some(arr) = list else {
                    continue;
                };
                for t in arr {
                    let self_id = t
                        .get("selfId")
                        .or_else(|| t.get("id"))
                        .and_then(Value::as_i64)
                        .map(|n| n as i32);
                    if let Some(sid) = self_id {
                        real_self_ids.insert(sid);
                    }
                    let disp_id = t
                        .pointer("/template/displayId")
                        .or_else(|| t.get("displayId"))
                        .and_then(Value::as_i64)
                        .map(|n| n as i32);
                    if let (Some(sid), Some(did)) = (self_id, disp_id) {
                        if did > 0 {
                            raw_pairs.push((did, sid));
                        }
                    }
                }
            }
        }
    }
    let mut map = HashMap::new();
    for (did, sid) in raw_pairs {
        if !real_self_ids.contains(&did) {
            map.insert(did, sid);
        }
    }
    map
}

fn visit_spawn_node(node: &Value, coords: &mut HashMap<i32, (i32, i32, i32)>) {
    match node {
        Value::Array(arr) => {
            for item in arr {
                visit_spawn_node(item, coords);
            }
        }
        Value::Object(obj) => {
            if let Some(Value::Array(spawns)) = obj.get("spawns") {
                for sp in spawns {
                    let sid = sp
                        .get("selfId")
                        .or_else(|| sp.get("npcId"))
                        .or_else(|| sp.get("id"))
                        .and_then(Value::as_i64)
                        .map(|n| n as i32);
                    let Some(sid) = sid else {
                        continue;
                    };
                    if let Some(Value::Array(clist)) = sp.get("coords") {
                        for c in clist {
                            let x = c.get("locX").or_else(|| c.get("x")).and_then(Value::as_i64).map(|n| n as i32);
                            let y = c.get("locY").or_else(|| c.get("y")).and_then(Value::as_i64).map(|n| n as i32);
                            let z = c.get("locZ").or_else(|| c.get("z")).and_then(Value::as_i64).map(|n| n as i32);
                            if let (Some(x), Some(y), Some(z)) = (x, y, z) {
                                if (75_000..=89_000).contains(&x) && (145_000..=155_000).contains(&y) {
                                    coords.entry(sid).or_insert((x, y, z));
                                }
                            }
                        }
                    }
                }
            }
            for v in obj.values() {
                if v.is_object() || v.is_array() {
                    visit_spawn_node(v, coords);
                }
            }
        }
        _ => {}
    }
}

fn load_giran_coords(data_dir: &Path) -> HashMap<i32, (i32, i32, i32)> {
    let mut coords = HashMap::new();
    let dir = data_dir.join("Npcs/Spawns");
    let Ok(entries) = fs::read_dir(dir) else {
        return coords;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&p) else {
            continue;
        };
        if let Ok(val) = serde_json::from_str::<Value>(&text) {
            visit_spawn_node(&val, &mut coords);
        }
    }
    coords
}

fn collect_known_npcs(client: &C4WireClient, disp_to_self: &HashMap<i32, i32>) -> HashMap<i32, (i32, (i32, i32, i32))> {
    let mut by_self_id = HashMap::new();
    for pkt in client.packet_log() {
        if pkt.opcode != Some(0x16) {
            continue;
        }
        if let Ok(info) = decode_npc_info_header(&pkt.body) {
            let sid = disp_to_self
                .get(&info.template_id)
                .copied()
                .unwrap_or(info.template_id);
            by_self_id.insert(sid, (info.object_id, (info.x, info.y, info.z)));
        }
    }
    by_self_id
}

fn talk_to_npc(
    client: &mut C4WireClient,
    object_id: i32,
    loc: (i32, i32, i32),
    timeout: Duration,
) -> Result<String, String> {
    select_target(client, object_id, loc.0, loc.1, loc.2, timeout)?;
    client.pump(Duration::from_millis(60));
    let seq = client.next_seq();
    client.action(object_id, loc.0, loc.1, loc.2, false)?;
    let pkt = client.wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))?;
    Ok(decode_npc_html_message(&pkt.body).map_err(|e| e.to_string())?.html)
}

struct NpcCheck<'a> {
    id: i32,
    label: &'a str,
    loc_override: Option<(i32, i32, i32)>,
    level: i64,
    class_id: i64,
    quest_setup: Option<(i64, &'a str, &'a str)>,
    expect_sub: Option<&'a str>,
    forbid_noquest: bool,
    forbid_quest_bypass: bool,
    forbid_refusal: bool,
    expect_quest_link: bool,
    bypass_cmd: Option<(&'a str, u8, Option<&'a str>)>,
    quest_link_opens: Option<&'a str>,
    test_noquest_control: bool,
    test_refusal_control: bool,
}

pub fn run(config: &SmokeConfig, ctx: &mut SuiteCtx) -> SmokeResult {
    let data_dir = config.effective_data_dir();
    let env = current_env_map();
    let opts = HarnessOptions {
        data_dir: Some(data_dir.clone()),
        ini_content: Some(npc_dialog_ini()),
        config_path: None,
        require_observer: false,
        temp_prefix: "l2-smoke-npc-dialog-",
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

    ensure_char(port, ACCOUNT, CHAR_NAME, timeout).map_err(|e| with_tail(e, &harness))?;
    let disp_to_self = load_display_id_map(&data_dir);
    let giran = load_giran_coords(&data_dir);

    let checks = vec![
        NpcCheck {
            id: 7081,
            label: "Helvetia (buy-shop)",
            loc_override: None,
            level: 76,
            class_id: 2,
            quest_setup: None,
            expect_sub: Some("buy-shop"),
            forbid_noquest: true,
            forbid_quest_bypass: true,
            forbid_refusal: false,
            expect_quest_link: false,
            bypass_cmd: Some(("buy-shop npc", 0x11, None)),
            quest_link_opens: None,
            test_noquest_control: false,
            test_refusal_control: false,
        },
        NpcCheck {
            id: 7094,
            label: "Gentler (buy-shop)",
            loc_override: None,
            level: 76,
            class_id: 2,
            quest_setup: None,
            expect_sub: Some("buy-shop"),
            forbid_noquest: true,
            forbid_quest_bypass: true,
            forbid_refusal: false,
            expect_quest_link: false,
            bypass_cmd: Some(("sell-shop", 0x10, None)),
            quest_link_opens: None,
            test_noquest_control: false,
            test_refusal_control: false,
        },
        NpcCheck {
            id: 7097,
            label: "Galladucci (luxury multisell + active Q43 cond=4)",
            loc_override: None,
            level: 76,
            class_id: 2,
            quest_setup: Some((43, "started", r#"{"cond":"4"}"#)),
            expect_sub: Some("multisell 7097"),
            forbid_noquest: true,
            forbid_quest_bypass: true,
            forbid_refusal: false,
            expect_quest_link: true,
            bypass_cmd: Some(("multisell 7097", 0xd0, None)),
            quest_link_opens: Some("bypass -h quest 43"),
            test_noquest_control: false,
            test_refusal_control: false,
        },
        NpcCheck {
            id: 7098,
            label: "Alexandria (luxury multisell)",
            loc_override: None,
            level: 76,
            class_id: 2,
            quest_setup: None,
            expect_sub: Some("multisell 7098"),
            forbid_noquest: true,
            forbid_quest_bypass: true,
            forbid_refusal: false,
            expect_quest_link: true,
            bypass_cmd: Some(("multisell 7098", 0xd0, None)),
            quest_link_opens: None,
            test_noquest_control: false,
            test_refusal_control: false,
        },
        NpcCheck {
            id: 7120,
            label: "Maximilian (temple priest Lv76)",
            loc_override: None,
            level: 76,
            class_id: 2,
            quest_setup: None,
            expect_sub: Some("change-class"),
            forbid_noquest: true,
            forbid_quest_bypass: true,
            forbid_refusal: false,
            expect_quest_link: true,
            bypass_cmd: Some(("change-class menu human", 0x0f, Some("change-class"))),
            quest_link_opens: None,
            test_noquest_control: false,
            test_refusal_control: false,
        },
        NpcCheck {
            id: 7300,
            label: "Pushkin (dual-sword multisell smith)",
            loc_override: None,
            level: 76,
            class_id: 2,
            quest_setup: None,
            expect_sub: Some("multisell 7300"),
            forbid_noquest: true,
            forbid_quest_bypass: true,
            forbid_refusal: false,
            expect_quest_link: true,
            bypass_cmd: Some(("multisell 7300", 0xd0, None)),
            quest_link_opens: None,
            test_noquest_control: false,
            test_refusal_control: false,
        },
        NpcCheck {
            id: 7086,
            label: "Taurin (warehouse)",
            loc_override: None,
            level: 76,
            class_id: 2,
            quest_setup: None,
            expect_sub: Some("warehouse deposit"),
            forbid_noquest: true,
            forbid_quest_bypass: true,
            forbid_refusal: false,
            expect_quest_link: false,
            bypass_cmd: Some(("warehouse deposit", 0x41, None)),
            quest_link_opens: None,
            test_noquest_control: false,
            test_refusal_control: false,
        },
        NpcCheck {
            id: 7512,
            label: "Kusto (non-HTML NPC)",
            loc_override: None,
            level: 76,
            class_id: 2,
            quest_setup: None,
            expect_sub: None,
            forbid_noquest: true,
            forbid_quest_bypass: true,
            forbid_refusal: true,
            expect_quest_link: false,
            bypass_cmd: None,
            quest_link_opens: None,
            test_noquest_control: true,
            test_refusal_control: false,
        },
        NpcCheck {
            id: 7109,
            label: "Hannavalt (non-HTML Grand Master)",
            loc_override: None,
            level: 76,
            class_id: 2,
            quest_setup: None,
            expect_sub: Some("Hannavalt"),
            forbid_noquest: true,
            forbid_quest_bypass: true,
            forbid_refusal: true,
            expect_quest_link: true,
            bypass_cmd: None,
            quest_link_opens: None,
            test_noquest_control: false,
            test_refusal_control: false,
        },
        NpcCheck {
            id: 7115,
            label: "Jurek (non-HTML Grand Magister)",
            loc_override: None,
            level: 76,
            class_id: 2,
            quest_setup: None,
            expect_sub: Some("Jurek"),
            forbid_noquest: true,
            forbid_quest_bypass: true,
            forbid_refusal: true,
            expect_quest_link: true,
            bypass_cmd: None,
            quest_link_opens: None,
            test_noquest_control: false,
            test_refusal_control: false,
        },
        NpcCheck {
            id: 7141,
            label: "Talloth (DE non-service Lv1 Human refusal positive control)",
            loc_override: Some((11_012, 14_128, -4_242)),
            level: 1,
            class_id: 0,
            quest_setup: None,
            expect_sub: Some("Talloth"),
            forbid_noquest: true,
            forbid_quest_bypass: true,
            forbid_refusal: true,
            expect_quest_link: true,
            bypass_cmd: None,
            quest_link_opens: None,
            test_noquest_control: false,
            test_refusal_control: true,
        },
    ];

    let mut failures = Vec::new();
    for chk in &checks {
        let Some(loc) = chk.loc_override.or_else(|| giran.get(&chk.id).copied()) else {
            failures.push(format!("{} {}: coordinates not found in Giran spawns", chk.id, chk.label));
            continue;
        };
        {
            let conn = open_db(&db_path).map_err(|e| with_tail(e, &harness))?;
            conn.execute(
                "UPDATE characters SET locX = ?1, locY = ?2, locZ = ?3, level = ?4, classId = ?5 WHERE name = ?6",
                params![loc.0, loc.1, loc.2, chk.level, chk.class_id, CHAR_NAME],
            )
            .map_err(|e| with_tail(e.to_string(), &harness))?;
            let cid: i64 = conn
                .query_row("SELECT id FROM characters WHERE name = ?1", params![CHAR_NAME], |r| r.get(0))
                .map_err(|e| with_tail(e.to_string(), &harness))?;
            conn.execute("DELETE FROM character_quests WHERE characterId = ?1", params![cid])
                .map_err(|e| with_tail(e.to_string(), &harness))?;
            if let Some((qid, state, vars)) = chk.quest_setup {
                conn.execute(
                    "INSERT INTO character_quests (characterId, questId, state, variables) VALUES (?1, ?2, ?3, ?4)",
                    params![cid, qid, state, vars],
                )
                .map_err(|e| with_tail(e.to_string(), &harness))?;
            }
        }
        let (mut client, _) = login_and_read(port, ACCOUNT, true, 300, timeout)
            .map_err(|e| with_tail(e, &harness))?;
        let known = collect_known_npcs(&client, &disp_to_self);
        let Some(&(oid, nloc)) = known.get(&chk.id) else {
            client.logout_graceful(Duration::from_millis(800));
            failures.push(format!("{} {}: NPC not visible at {loc:?}", chk.id, chk.label));
            continue;
        };
        let html = match talk_to_npc(&mut client, oid, nloc, timeout) {
            Ok(h) => h,
            Err(e) => {
                client.logout_graceful(Duration::from_millis(800));
                failures.push(format!("{} {}: {e}", chk.id, chk.label));
                continue;
            }
        };
        let lower = html.to_ascii_lowercase();
        let mut notes = Vec::new();
        if let Some(sub) = chk.expect_sub {
            if !lower.contains(&sub.to_ascii_lowercase()) {
                notes.push(format!("missing \"{sub}\""));
            }
        }
        if chk.forbid_quest_bypass
            && (lower.contains("bypass -h quest ") || lower.contains("bypass quest "))
        {
            notes.push("unexpected quest bypass (quest hijack!)".to_string());
        }
        if chk.forbid_noquest && NOQUEST_MARKERS.iter().any(|m| lower.contains(m)) {
            notes.push("direct click returned noquest text".to_string());
        }
        if chk.forbid_refusal && QUEST_REFUSAL_MARKERS.iter().any(|m| lower.contains(m)) {
            notes.push("direct click returned quest refusal text".to_string());
        }
        if chk.expect_quest_link && !lower.contains(&format!("html {}-quest", chk.id)) {
            notes.push(format!("missing Quest link \"html {}-quest\"", chk.id));
        }
        if notes.is_empty() {
            if let Some((cmd, op, sub)) = chk.bypass_cmd {
                let s = client.next_seq();
                if let Err(e) = client.bypass(cmd) {
                    notes.push(e);
                } else {
                    match client.wait_packet(s, timeout, |p| p.opcode == Some(op)) {
                        Ok(pkt) => {
                            if let Some(expect_sub) = sub {
                                let bhtml = decode_npc_html_message(&pkt.body)
                                    .map(|m| m.html.to_ascii_lowercase())
                                    .unwrap_or_default();
                                if !bhtml.contains(&expect_sub.to_ascii_lowercase()) {
                                    notes.push(format!("bypass \"{cmd}\" HTML missing \"{expect_sub}\""));
                                }
                            }
                        }
                        Err(e) => notes.push(e),
                    }
                }
            }
        }
        if notes.is_empty() {
            if let Some(expect_q) = chk.quest_link_opens {
                let s = client.next_seq();
                if let Err(e) = client.bypass(&format!("html {}-quest", chk.id)) {
                    notes.push(e);
                } else {
                    match client.wait_packet(s, timeout, |p| p.opcode == Some(0x0f)) {
                        Ok(pkt) => {
                            let qhtml = decode_npc_html_message(&pkt.body)
                                .map(|m| m.html.to_ascii_lowercase())
                                .unwrap_or_default();
                            if !qhtml.contains(&expect_q.to_ascii_lowercase()) {
                                notes.push(format!("positive control failed: QuestLink missing \"{expect_q}\""));
                            }
                        }
                        Err(e) => notes.push(e),
                    }
                }
            }
        }
        if notes.is_empty() && chk.test_noquest_control {
            let s = client.next_seq();
            if let Err(e) = client.bypass(&format!("html {}-quest", chk.id)) {
                notes.push(e);
            } else {
                match client.wait_packet(s, timeout, |p| p.opcode == Some(0x0f)) {
                    Ok(pkt) => {
                        let qhtml = decode_npc_html_message(&pkt.body)
                            .map(|m| m.html.to_ascii_lowercase())
                            .unwrap_or_default();
                        if !NOQUEST_MARKERS.iter().any(|m| qhtml.contains(m)) {
                            notes.push("positive control failed: explicit QuestLink did not emit noquest".to_string());
                        }
                    }
                    Err(e) => notes.push(e),
                }
            }
        }
        if notes.is_empty() && chk.test_refusal_control {
            let s = client.next_seq();
            if let Err(e) = client.bypass(&format!("html {}-quest", chk.id)) {
                notes.push(e);
            } else {
                match client.wait_packet(s, timeout, |p| p.opcode == Some(0x0f)) {
                    Ok(pkt) => {
                        let qhtml = decode_npc_html_message(&pkt.body)
                            .map(|m| m.html.to_ascii_lowercase())
                            .unwrap_or_default();
                        if !QUEST_REFUSAL_MARKERS.iter().any(|m| qhtml.contains(m)) {
                            notes.push("positive control failed: explicit QuestLink did not emit refusal".to_string());
                        }
                    }
                    Err(e) => notes.push(e),
                }
            }
        }
        client.logout_graceful(Duration::from_millis(800));
        if notes.is_empty() {
            ctx.pass(format!("[{}] {}", chk.id, chk.label), None);
        } else {
            failures.push(format!("[{}] {} -> {}", chk.id, chk.label, notes.join("; ")));
        }
    }

    harness.stop_strict("final shutdown").map_err(err_msg)?;
    harness.shutdown();
    if !failures.is_empty() {
        return Err(err_msg(format!(
            "NPC dialog oracle failed ({}/{}):\n{}",
            failures.len(),
            checks.len(),
            failures.join("\n")
        )));
    }
    Ok(())
}
