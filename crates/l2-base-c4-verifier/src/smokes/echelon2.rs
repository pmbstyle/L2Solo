//! Live multi-client Echelon 2 smoke suite (ported from `scripts/live-echelon2-smoke.js`).

use std::collections::HashSet;
use std::time::Duration;

use rusqlite::params;

use crate::checker::current_env_map;
use crate::server_harness::{HarnessOptions, ServerHarness};
use crate::smokes::{
    ensure_char, err_msg, get_char_id, insert_item, login_and_read, open_db, query_item_amount,
    query_item_object_id, set_char_location, wait_for_mob, with_tail, SmokeConfig, SmokeResult,
    SuiteCtx,
};
use crate::wire_client::{decode_npc_html_message, decode_speak, C4WireClient, NpcInfoHeader};

const ADENA_ID: i64 = 57;
const RECORD_OF_SEVEN_SIGNS_ID: i64 = 5707;
const RECORD_PRICE: i64 = 500;
const MANOR_MANAGER_GODDARD_ID: i32 = 8402;
const PRIEST_OF_DAWN_GODDARD_ID: i32 = 8692;
const MANOR_SPOT: (i32, i32, i32) = (145_704, -57_104, -2_976);
const PRIEST_SPOT: (i32, i32, i32) = (148_256, -55_504, -2_776);

const ACCOUNTS: [(&str, &str); 4] = [
    ("headless_1", "HeadlessChar1"),
    ("headless_2", "HeadlessChar2"),
    ("headless_3", "HeadlessChar3"),
    ("headless_4", "HeadlessChar4"),
];

fn echelon2_ini() -> String {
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
     enabled = true\n\
     botParticipation = false\n\
     [General]\n\
     maxLevel = 78\n\
     progressionPreset = x1\n\
     expRate = 1.0\n\
     spRate = 1.0\n"
        .to_string()
}

fn wait_speak(client: &mut C4WireClient, since: u64, timeout: Duration, needle: &str) -> Result<String, String> {
    let pkt = client.wait_packet(since, timeout, |p| {
        p.opcode == Some(0x4a) && decode_speak(&p.body).is_ok_and(|s| s.text.contains(needle))
    })?;
    Ok(decode_speak(&pkt.body).map_err(|e| e.to_string())?.text)
}

fn wait_html(client: &mut C4WireClient, since: u64, timeout: Duration) -> Result<String, String> {
    let pkt = client.wait_packet(since, timeout, |p| p.opcode == Some(0x0f))?;
    Ok(decode_npc_html_message(&pkt.body).map_err(|e| e.to_string())?.html)
}

fn talk_to_npc(
    client: &mut C4WireClient,
    npc: &NpcInfoHeader,
    spot: (i32, i32, i32),
    timeout: Duration,
) -> Result<String, String> {
    let since = client.next_seq();
    client.action(npc.object_id, spot.0, spot.1, spot.2, false)?;
    client.pump(Duration::from_millis(80));
    client.action(npc.object_id, spot.0, spot.1, spot.2, false)?;
    wait_html(client, since, timeout)
}

fn form_party(
    leader: &mut C4WireClient,
    member: &mut C4WireClient,
    member_name: &str,
    timeout: Duration,
) -> Result<(), String> {
    let ask_seq = member.next_seq();
    leader.ask_for_team_up(member_name, 0)?;
    let _ = member.wait_packet(ask_seq, timeout, |p| p.opcode == Some(0x39))?;
    let join_seq = leader.next_seq();
    member.answer_for_team_up(1)?;
    let _ = leader.wait_packet(join_seq, timeout, |p| p.opcode == Some(0x4f))?;
    Ok(())
}

pub fn run(config: &SmokeConfig, ctx: &mut SuiteCtx) -> SmokeResult {
    let env = current_env_map();
    let opts = HarnessOptions {
        data_dir: Some(config.effective_data_dir()),
        ini_content: Some(echelon2_ini()),
        config_path: None,
        require_observer: false,
        temp_prefix: "l2-smoke-echelon2-",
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

    for (acc, name) in ACCOUNTS {
        ensure_char(port, acc, name, timeout).map_err(|e| with_tail(e, &harness))?;
    }
    let id1 = get_char_id(&db_path, ACCOUNTS[0].1).map_err(|e| with_tail(e, &harness))?;
    let id2 = get_char_id(&db_path, ACCOUNTS[1].1).map_err(|e| with_tail(e, &harness))?;
    let id3 = get_char_id(&db_path, ACCOUNTS[2].1).map_err(|e| with_tail(e, &harness))?;
    let id4 = get_char_id(&db_path, ACCOUNTS[3].1).map_err(|e| with_tail(e, &harness))?;

    // Phase 1: negative control — clanless .cc create.
    let (mut probe, _) = login_and_read(port, ACCOUNTS[0].0, true, 300, timeout).map_err(|e| with_tail(e, &harness))?;
    let seq = probe.next_seq();
    probe.say(".cc create", 0, None).map_err(|e| with_tail(e, &harness))?;
    let _ = probe.wait_packet(seq, timeout, |p| p.opcode == Some(0x25)).map_err(|e| with_tail(e, &harness))?;
    let _ = wait_speak(&mut probe, seq, timeout, "Cannot create command channel").map_err(|e| with_tail(e, &harness))?;
    probe.logout_graceful(Duration::from_millis(1200));
    ctx.pass("cc.create.negative_no_clan", None);

    harness.stop_strict("phase1 shutdown").map_err(err_msg)?;
    ctx.pass("server.phase1_clean_stop", None);

    // Seed level-5 clan + Adena + locations.
    {
        let conn = open_db(&db_path).map_err(err_msg)?;
        conn.execute(
            "INSERT INTO clans (name, level, leaderId) VALUES ('HeadlessClan', 5, ?1)",
            params![id1],
        )
        .map_err(|e| err_msg(format!("Seed clan: {e}")))?;
        let clan_id = conn.last_insert_rowid();
        conn.execute(
            "UPDATE characters SET clanId = ?1 WHERE id = ?2",
            params![clan_id, id1],
        )
        .map_err(|e| err_msg(format!("Attach clan: {e}")))?;
    }
    insert_item(&db_path, id1, ADENA_ID, "Adena", 10_000, false, 0).map_err(err_msg)?;
    set_char_location(&db_path, id1, MANOR_SPOT.0, MANOR_SPOT.1, MANOR_SPOT.2).map_err(err_msg)?;
    set_char_location(&db_path, id2, PRIEST_SPOT.0, PRIEST_SPOT.1, PRIEST_SPOT.2).map_err(err_msg)?;
    set_char_location(&db_path, id3, MANOR_SPOT.0, MANOR_SPOT.1, MANOR_SPOT.2).map_err(err_msg)?;
    set_char_location(&db_path, id4, MANOR_SPOT.0, MANOR_SPOT.1, MANOR_SPOT.2).map_err(err_msg)?;

    harness.restart(Duration::from_secs(30)).map_err(err_msg)?;
    let port = harness.game_port();

    let (mut c1, _) = login_and_read(port, ACCOUNTS[0].0, true, 400, timeout).map_err(|e| with_tail(e, &harness))?;
    let (mut c2, _) = login_and_read(port, ACCOUNTS[1].0, true, 400, timeout).map_err(|e| with_tail(e, &harness))?;
    let (mut c3, _) = login_and_read(port, ACCOUNTS[2].0, true, 400, timeout).map_err(|e| with_tail(e, &harness))?;
    let (mut c4, _) = login_and_read(port, ACCOUNTS[3].0, true, 400, timeout).map_err(|e| with_tail(e, &harness))?;

    // Phase 2: Command Channel consent flow.
    form_party(&mut c1, &mut c2, ACCOUNTS[1].1, timeout).map_err(|e| with_tail(e, &harness))?;
    form_party(&mut c3, &mut c4, ACCOUNTS[3].1, timeout).map_err(|e| with_tail(e, &harness))?;
    let s = c1.next_seq();
    c1.say(".cc create", 0, None).map_err(|e| with_tail(e, &harness))?;
    let msg = wait_speak(&mut c1, s, timeout, "Command channel #").map_err(|e| with_tail(e, &harness))?;
    if !msg.contains("opened") {
        return Err(with_tail(format!("Unexpected .cc create msg: {msg}"), &harness));
    }
    ctx.pass("cc.create.positive_level5_clan", None);

    let inv1 = c3.next_seq();
    c1.say(&format!(".cc invite {}", ACCOUNTS[2].1), 0, None).map_err(|e| with_tail(e, &harness))?;
    let _ = wait_speak(&mut c3, inv1, timeout, "invites your party to command channel").map_err(|e| with_tail(e, &harness))?;
    let dec = c3.next_seq();
    c3.say(".cc decline", 0, None).map_err(|e| with_tail(e, &harness))?;
    let _ = wait_speak(&mut c3, dec, timeout, "Command channel invitation declined").map_err(|e| with_tail(e, &harness))?;
    let lv_neg = c3.next_seq();
    c3.say(".cc leave", 0, None).map_err(|e| with_tail(e, &harness))?;
    let _ = c3.wait_packet(lv_neg, timeout, |p| p.opcode == Some(0x25)).map_err(|e| with_tail(e, &harness))?;
    let _ = wait_speak(&mut c3, lv_neg, timeout, "Your party is not in a command channel.").map_err(|e| with_tail(e, &harness))?;
    ctx.pass("cc.invite_decline.negative_stays_out", None);

    let inv2 = c3.next_seq();
    c1.say(&format!(".cc invite {}", ACCOUNTS[2].1), 0, None).map_err(|e| with_tail(e, &harness))?;
    let _ = wait_speak(&mut c3, inv2, timeout, "invites your party to command channel").map_err(|e| with_tail(e, &harness))?;
    let acc = c3.next_seq();
    c3.say(".cc accept", 0, None).map_err(|e| with_tail(e, &harness))?;
    let acc_msg = wait_speak(&mut c3, acc, timeout, "Your party joined command channel #").map_err(|e| with_tail(e, &harness))?;
    if !acc_msg.contains("2 parties") {
        return Err(with_tail(format!("Expected 2 parties in CC accept msg: {acc_msg}"), &harness));
    }
    ctx.pass("cc.invite_accept.positive_joined", None);
    let lv = c3.next_seq();
    c3.say(".cc leave", 0, None).map_err(|e| with_tail(e, &harness))?;
    let _ = wait_speak(&mut c3, lv, timeout, "Command channel #").map_err(|e| with_tail(e, &harness))?;

    // Phase 3: Castle Manor Manager.
    let manor = wait_for_mob(&mut c1, MANOR_MANAGER_GODDARD_ID, false, &HashSet::new(), 5000.0, timeout)
        .map_err(|e| with_tail(e, &harness))?;
    let manor_html = talk_to_npc(&mut c1, &manor, MANOR_SPOT, timeout).map_err(|e| with_tail(e, &harness))?;
    if !manor_html.contains("Manor Manager")
        || !manor_html.contains("bypass -h manor seed_info")
        || manor_html.contains("bypass -h manor configure")
    {
        return Err(with_tail("Manor Manager non-lord HTML mismatch", &harness));
    }
    ctx.pass("manor.talk.positive_non_lord_html", None);

    let s = c1.next_seq();
    c1.bypass("manor seed_info").map_err(|e| with_tail(e, &harness))?;
    let seed_html = wait_html(&mut c1, s, timeout).map_err(|e| with_tail(e, &harness))?;
    if !seed_html.contains("bypass -h manor menu") {
        return Err(with_tail("manor seed_info HTML missing Back link", &harness));
    }
    ctx.pass("manor.seed_info.positive_html", None);

    let s = c1.next_seq();
    c1.bypass("manor configure").map_err(|e| with_tail(e, &harness))?;
    let cfg_html = wait_html(&mut c1, s, timeout).map_err(|e| with_tail(e, &harness))?;
    if !cfg_html.contains("Only the castle lord can configure the manor.") || cfg_html.contains("Manor Configuration") {
        return Err(with_tail("manor configure non-lord rejection mismatch", &harness));
    }
    ctx.pass("manor.configure.negative_non_lord_denied", None);

    let ws = c1.next_seq();
    c1.walk(MANOR_SPOT.0 + 400, MANOR_SPOT.1 + 250, MANOR_SPOT.2, MANOR_SPOT.0, MANOR_SPOT.1, MANOR_SPOT.2)
        .map_err(|e| with_tail(e, &harness))?;
    let _ = c1.wait_packet(ws, timeout, |p| p.opcode == Some(0x01)).map_err(|e| with_tail(e, &harness))?;
    c1.pump(Duration::from_millis(4200));
    let fs = c1.next_seq();
    c1.bypass("manor menu").map_err(|e| with_tail(e, &harness))?;
    let _ = c1.wait_packet(fs, timeout, |p| p.opcode == Some(0x25)).map_err(|e| with_tail(e, &harness))?;
    c1.pump(Duration::from_millis(250));
    if c1.packets_from(fs).any(|p| p.opcode == Some(0x0f)) {
        return Err(with_tail("Out-of-range manor bypass emitted NpcHtml", &harness));
    }
    ctx.pass("manor.bypass.negative_out_of_range", None);

    // Phase 4: Seven Signs Priest.
    let priest = wait_for_mob(&mut c2, PRIEST_OF_DAWN_GODDARD_ID, false, &HashSet::new(), 5000.0, timeout)
        .map_err(|e| with_tail(e, &harness))?;
    let priest_html = talk_to_npc(&mut c2, &priest, PRIEST_SPOT, timeout).map_err(|e| with_tail(e, &harness))?;
    if !priest_html.contains("Priest of Dawn") || !priest_html.contains("bypass -h seven-signs record") {
        return Err(with_tail("Priest of Dawn HTML mismatch", &harness));
    }
    let s = c2.next_seq();
    c2.bypass("seven-signs record").map_err(|e| with_tail(e, &harness))?;
    let buy_neg = wait_html(&mut c2, s, timeout).map_err(|e| with_tail(e, &harness))?;
    if !buy_neg.contains("You do not have enough Adena.")
        || query_item_amount(&db_path, id2, RECORD_OF_SEVEN_SIGNS_ID).map_err(|e| with_tail(e, &harness))? != 0
    {
        return Err(with_tail("Seven Signs insufficient Adena check failed", &harness));
    }
    ctx.pass("seven_signs.record_buy.negative_insufficient_adena", None);

    for c in [&mut c1, &mut c2, &mut c3, &mut c4] {
        c.logout_graceful(Duration::from_millis(1200));
    }
    harness.stop_strict("phase3 shutdown").map_err(err_msg)?;
    ctx.pass("server.phase3_clean_stop", None);

    set_char_location(&db_path, id1, PRIEST_SPOT.0, PRIEST_SPOT.1, PRIEST_SPOT.2).map_err(err_msg)?;
    harness.restart(Duration::from_secs(30)).map_err(err_msg)?;
    let port = harness.game_port();
    let (mut c1b, _) = login_and_read(port, ACCOUNTS[0].0, true, 400, timeout).map_err(|e| with_tail(e, &harness))?;
    let priest_b = wait_for_mob(&mut c1b, PRIEST_OF_DAWN_GODDARD_ID, false, &HashSet::new(), 5000.0, timeout)
        .map_err(|e| with_tail(e, &harness))?;
    let _ = talk_to_npc(&mut c1b, &priest_b, PRIEST_SPOT, timeout).map_err(|e| with_tail(e, &harness))?;
    let s = c1b.next_seq();
    c1b.bypass("seven-signs record").map_err(|e| with_tail(e, &harness))?;
    let buy_ok = wait_html(&mut c1b, s, timeout).map_err(|e| with_tail(e, &harness))?;
    if !buy_ok.contains("Purchased Record of the Seven Signs.")
        || query_item_amount(&db_path, id1, RECORD_OF_SEVEN_SIGNS_ID).map_err(|e| with_tail(e, &harness))? != 1
        || query_item_amount(&db_path, id1, ADENA_ID).map_err(|e| with_tail(e, &harness))? != 10_000 - RECORD_PRICE
    {
        return Err(with_tail("Seven Signs record purchase failed", &harness));
    }
    ctx.pass("seven_signs.record_buy.positive_persisted", None);

    c1b.logout_graceful(Duration::from_millis(1200));
    harness.stop_strict("post-purchase shutdown").map_err(err_msg)?;
    ctx.pass("server.post_purchase_clean_stop", None);

    if query_item_amount(&db_path, id1, RECORD_OF_SEVEN_SIGNS_ID).map_err(err_msg)? != 1
        || query_item_amount(&db_path, id1, ADENA_ID).map_err(err_msg)? != 10_000 - RECORD_PRICE
    {
        return Err(err_msg("Record of Seven Signs / Adena did not survive restart"));
    }
    harness.restart(Duration::from_secs(30)).map_err(err_msg)?;
    let port = harness.game_port();
    let (mut c1c, _) = login_and_read(port, ACCOUNTS[0].0, true, 400, timeout).map_err(|e| with_tail(e, &harness))?;
    let rec_obj = query_item_object_id(&db_path, id1, RECORD_OF_SEVEN_SIGNS_ID).map_err(|e| with_tail(e, &harness))?;
    let s = c1c.next_seq();
    c1c.use_item(rec_obj).map_err(|e| with_tail(e, &harness))?;
    let ssq = c1c.wait_packet(s, timeout, |p| p.opcode == Some(0xf5)).map_err(|e| with_tail(e, &harness))?;
    if ssq.body.len() < 2 || ssq.body[1] != 1 {
        return Err(with_tail("Expected SSQStatus (0xf5) page 1", &harness));
    }
    ctx.pass("seven_signs.record_use.positive_ssq_status", None);

    c1c.logout_graceful(Duration::from_millis(1200));
    harness.stop_strict("final shutdown").map_err(err_msg)?;
    ctx.pass("server.final_clean_stop", None);
    harness.shutdown();
    Ok(())
}
