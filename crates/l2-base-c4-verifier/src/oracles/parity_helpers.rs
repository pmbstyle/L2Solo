//! Shared clean-room helpers for the 4 C4 behavioral parity oracle modules.
//!
//! Strictly enforces judge/executor separation:
//! - Fresh isolated `--no-default-features` (0-bot) `ServerHarness` instances
//! - ZERO SQL `INSERT`/`UPDATE`/`DELETE` writes (read-only via `open_db_readonly`)
//! - Bounds-checked decoders and explicit error propagation (zero panics)

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use crate::oracles::{
    open_db_readonly, oracle_base_ini_content, oracle_env, oracle_env_with_geodata, OracleConfig,
    OracleCtx,
};
use crate::server_harness::{HarnessOptions, ServerHarness};
use crate::smokes::{dist_2d, select_target};
use crate::wire_client::{
    decode_die, decode_items_list, decode_npc_html_message, decode_npc_info,
    decode_npc_info_header, decode_purchase_list, decode_speak, decode_status_update,
    decode_teleport_to_location, decode_user_info, C4WireClient, ItemListEntry, NpcInfoHeader,
    NpcInfoPacket, TeleportToLocationPacket, UserInfoPacket,
};

pub(crate) const FISHING_AMBUSH_MSG: &str =
    "You have reeled in a monster instead of a peaceful catch!";
pub(crate) const FISHING_AMBUSH_MAX_ATTEMPTS: usize = 5;

pub(crate) const TRACKING_ISSUE: &str = "TON14/L2Solo#492";
pub(crate) const ATTR_CUR_HP: i32 = 9;
pub(crate) const ATTR_CUR_MP: i32 = 11;

/// Verdict payload for a single parity check: `Ok(pass_msg)` or `Err((fail_msg, evidence))`.
pub(crate) type CheckOutcome = Result<String, (String, Option<String>)>;

/// Records one structured oracle check verdict via `match` (never an unconditional `ctx.fail`).
pub(crate) fn record_check(ctx: &mut OracleCtx, id: &str, group: &str, outcome: CheckOutcome) {
    match outcome {
        Ok(msg) => ctx.pass(id, group, msg),
        Err((msg, evidence)) => ctx.fail(id, group, Some(TRACKING_ISSUE), None, msg, evidence),
    }
}

/// Converts a plain `String` error into a structured `CheckOutcome` failure.
pub(crate) fn fail_msg(msg: impl Into<String>) -> (String, Option<String>) {
    (msg.into(), None)
}

/// Converts a `String` error + evidence string into a structured `CheckOutcome` failure.
pub(crate) fn fail_ev(msg: impl Into<String>, ev: impl Into<String>) -> (String, Option<String>) {
    (msg.into(), Some(ev.into()))
}

/// Spawns an isolated 0-bot `ServerHarness` for one parity oracle module.
pub(crate) fn spawn_parity_harness(
    config: &OracleConfig,
    temp_prefix: &'static str,
    use_geodata: bool,
) -> Result<(ServerHarness, u16), String> {
    spawn_parity_harness_with_extra_ini(config, temp_prefix, use_geodata, "")
}

/// Spawns an isolated 0-bot `ServerHarness` with additional INI sections appended.
pub(crate) fn spawn_parity_harness_with_extra_ini(
    config: &OracleConfig,
    temp_prefix: &'static str,
    use_geodata: bool,
    extra_ini: &str,
) -> Result<(ServerHarness, u16), String> {
    let env = if use_geodata {
        oracle_env_with_geodata(&config.data_dir)
    } else {
        oracle_env()
    };
    let mut ini = oracle_base_ini_content().to_string();
    if !extra_ini.is_empty() {
        ini.push('\n');
        ini.push_str(extra_ini);
        ini.push('\n');
    }
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(ini),
        temp_prefix,
        ..HarnessOptions::default()
    };
    let harness = ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(45),
        &env,
    )?;
    let port = harness.game_port();
    Ok((harness, port))
}

/// Returns the canonical C4 race ID for a starting class ID.
pub(crate) fn race_for_starting_class(class_id: i32) -> i32 {
    match class_id {
        0 | 10 => 0,
        18 | 25 => 1,
        31 | 38 => 2,
        44 | 49 => 3,
        53 => 4,
        _ => 0,
    }
}

/// Logs in an account, creates `char_name` if missing, enters world, and waits for initial packets.
pub(crate) fn login_or_create_char(
    game_port: u16,
    account: &str,
    char_name: &str,
    class_id: i32,
    timeout: Duration,
) -> Result<(C4WireClient, UserInfoPacket), String> {
    let (mut client, info) =
        C4WireClient::connect_direct_zero_auth("127.0.0.1", game_port, account, timeout)?;
    let slot = if let Some(pos) = info.chars.iter().position(|c| c.name == char_name) {
        i32::try_from(pos).map_err(|_| format!("char slot overflow: {pos}"))?
    } else {
        let race = race_for_starting_class(class_id);
        let updated = client.create_char(char_name, race, 0, class_id, 0, 0, 0, timeout)?;
        let pos = updated
            .chars
            .iter()
            .position(|c| c.name == char_name)
            .ok_or_else(|| format!("created char '{char_name}' missing from lobby"))?;
        i32::try_from(pos).map_err(|_| format!("char slot overflow: {pos}"))?
    };
    let ui = client.enter_world(slot, timeout)?;
    client.pump(Duration::from_millis(250));
    Ok((client, ui))
}

/// Sends `.admin` chat command and waits for the `NpcHtmlMessage (0x0f)` response.
pub(crate) fn open_admin_panel(client: &mut C4WireClient, timeout: Duration) -> Result<(), String> {
    let seq = client.next_seq();
    client.say(".admin", 0, None)?;
    client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| format!("open .admin panel failed: {e}"))?;
    Ok(())
}

/// Sets a player's level via the `.admin` panel and waits for the updated `UserInfo (0x04)`.
pub(crate) fn admin_set_level(
    client: &mut C4WireClient,
    level: i32,
    timeout: Duration,
) -> Result<UserInfoPacket, String> {
    open_admin_panel(client, timeout)?;
    let seq = client.next_seq();
    client.bypass(&format!("admin-set-level {level}"))?;
    let pkt = client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x04))
        .map_err(|e| format!("admin-set-level {level} wait UserInfo: {e}"))?;
    let ui = decode_user_info(&pkt.body).map_err(|e| format!("decode UserInfo: {e}"))?;
    client.pump(Duration::from_millis(120));
    Ok(ui)
}

/// Grants adena via `.admin` panel and waits for `ItemsList (0x1b)`.
pub(crate) fn admin_give_adena(
    client: &mut C4WireClient,
    target_name: &str,
    amount: i64,
    timeout: Duration,
) -> Result<(), String> {
    open_admin_panel(client, timeout)?;
    let seq = client.next_seq();
    client.bypass(&format!("admin-give-adena {target_name} {amount}"))?;
    client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("admin-give-adena {target_name} {amount}: {e}"))?;
    Ok(())
}

/// Applies the full `.admin` buff bundle to the character.
pub(crate) fn admin_full_buff(client: &mut C4WireClient, timeout: Duration) -> Result<(), String> {
    open_admin_panel(client, timeout)?;
    let seq = client.next_seq();
    client.bypass("admin-full-buff")?;
    client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x7f) || p.opcode == Some(0x04))
        .map_err(|e| format!("admin-full-buff wait packet: {e}"))?;
    client.pump(Duration::from_millis(150));
    Ok(())
}

/// Restores the current character's MP to `max_mp` via `.admin` (`admin-restore-mp`).
/// Test-fixture setup only; never substitutes for or weakens the skill under test.
pub(crate) fn admin_restore_mp(
    client: &mut C4WireClient,
    actor_id: i32,
    timeout: Duration,
) -> Result<u32, String> {
    open_admin_panel(client, timeout)?;
    let seq = client.next_seq();
    client.bypass("admin-restore-mp")?;
    let pkt = client
        .wait_packet(seq, timeout, |p| {
            p.opcode == Some(0x0e)
                && crate::wire_client::decode_status_update(&p.body)
                    .is_ok_and(|su| su.object_id == actor_id && su.attrs.iter().any(|&(a, _)| a == 0x0b))
        })
        .map_err(|e| format!("admin-restore-mp wait StatusUpdate: {e}"))?;
    let su = crate::wire_client::decode_status_update(&pkt.body)
        .map_err(|e| format!("decode StatusUpdate: {e}"))?;
    su.attrs
        .iter()
        .find_map(|&(a, v)| (a == 0x0b).then_some(v))
        .ok_or_else(|| "admin-restore-mp StatusUpdate missing MP attr 0x0b".to_string())
}

/// Spawns a real NPC template via `.admin` panel (`admin-spawn`) and waits for its `NpcInfo (0x16)`.
pub(crate) fn admin_spawn_npc(
    client: &mut C4WireClient,
    template_id: i32,
    x: i32,
    y: i32,
    z: i32,
    timeout: Duration,
) -> Result<NpcInfoHeader, String> {
    open_admin_panel(client, timeout)?;
    let seq = client.next_seq();
    client.bypass(&format!("admin-spawn {template_id} {x} {y} {z}"))?;
    let pkt = client
        .wait_packet(seq, timeout, |p| {
            p.opcode == Some(0x16)
                && decode_npc_info_header(&p.body)
                    .is_ok_and(|ni| ni.template_id == template_id && dist_2d(ni.x, ni.y, x, y) <= 150.0)
        })
        .map_err(|e| format!("admin-spawn {template_id} at ({x},{y},{z}) wait NpcInfo: {e}"))?;
    decode_npc_info_header(&pkt.body).map_err(|e| format!("decode NpcInfo: {e}"))
}

/// Teleports via `.admin` panel and verifies `TeleportToLocation (0x28)` arrives near destination.
pub(crate) fn admin_teleport_and_appear(
    client: &mut C4WireClient,
    x: i32,
    y: i32,
    z: i32,
    timeout: Duration,
) -> Result<u64, String> {
    let actor_id = client
        .actor_id()
        .ok_or_else(|| "missing actor_id before teleport".to_string())?;
    open_admin_panel(client, timeout)?;
    let seq = client.next_seq();
    client.bypass(&format!("admin-teleport {x} {y} {z}"))?;
    let tp_pkt = client
        .wait_packet(seq, timeout, |p| {
            p.opcode == Some(0x28)
                && decode_teleport_to_location(&p.body).is_ok_and(|tp| tp.target_id == actor_id)
        })
        .map_err(|e| {
            let ops: Vec<String> = client
                .packets_from(seq)
                .filter_map(|p| p.opcode.map(|op| format!("0x{op:02x}")))
                .collect();
            let died = client.packet_log().iter().rev().any(|p| {
                p.opcode == Some(0x06)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == actor_id
            });
            format!("admin-teleport ({x},{y},{z}) wait 0x28: {e} (actor_id={actor_id} died={died} observed_ops={ops:?})")
        })?;
    let tp = decode_teleport_to_location(&tp_pkt.body)
        .map_err(|e| format!("decode TeleportToLocation: {e}"))?;
    if dist_2d(tp.x, tp.y, x, y) > 100.0 {
        return Err(format!(
            "teleport mismatch: got ({},{},{}), expected ({x},{y},{z})",
            tp.x, tp.y, tp.z
        ));
    }
    let seq_app = client.next_seq().max(tp_pkt.seq.saturating_add(1));
    client.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30))?;
    client
        .wait_packet(seq_app, timeout, |p| p.opcode == Some(0x04))
        .map_err(|e| format!("wait UserInfo (0x04) after Appearing (0x30): {e}"))?;
    client.pump(Duration::from_millis(350));
    Ok(tp_pkt.seq.saturating_add(1))
}

/// Sends `RestartPoint(point_type)`, waits for `TeleportToLocation(0x28)` for `actor_id`,
/// sends `Appearing(0x30)`, and waits for the resulting `UserInfo(0x04)` for `actor_id`
/// so callers never rely on the server's 10s fallback timeout.
pub(crate) fn restart_point_and_appear(
    client: &mut C4WireClient,
    actor_id: i32,
    point_type: i32,
    timeout: Duration,
) -> Result<(TeleportToLocationPacket, UserInfoPacket), String> {
    let seq = client.next_seq();
    client.restart_point(point_type)?;
    let tp_pkt = client
        .wait_packet(seq, timeout, |p| {
            p.opcode == Some(0x28)
                && decode_teleport_to_location(&p.body).is_ok_and(|tp| tp.target_id == actor_id)
        })
        .map_err(|e| {
            format!(
                "restart_point({point_type}) missing TeleportToLocation(0x28) for {actor_id}: {e}"
            )
        })?;
    let tp = decode_teleport_to_location(&tp_pkt.body)
        .map_err(|e| format!("decode TeleportToLocation(0x28): {e}"))?;
    let seq_app = client.next_seq().max(tp_pkt.seq.saturating_add(1));
    client.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30))?;
    let ui_pkt = client
        .wait_packet(seq_app, timeout, |p| {
            p.opcode == Some(0x04)
                && decode_user_info(&p.body).is_ok_and(|ui| ui.actor_id == actor_id)
        })
        .map_err(|e| {
            format!(
                "restart_point({point_type}) missing UserInfo(0x04) after Appearing(0x30) for {actor_id}: {e}"
            )
        })?;
    let ui = decode_user_info(&ui_pkt.body)
        .map_err(|e| format!("decode UserInfo(0x04): {e}"))?;
    Ok((tp, ui))
}

/// Sends exact-length `Purchase (0x1f)` frame (`9 + 1*8 = 17` bytes).
pub(crate) fn send_purchase_raw(
    client: &mut C4WireClient,
    list_id: i32,
    self_id: i32,
    amount: i32,
) -> Result<(), String> {
    let mut buy = Vec::with_capacity(17);
    buy.push(0x1f);
    buy.extend_from_slice(&list_id.to_le_bytes());
    buy.extend_from_slice(&1i32.to_le_bytes());
    buy.extend_from_slice(&self_id.to_le_bytes());
    buy.extend_from_slice(&amount.to_le_bytes());
    client.send_raw(&buy)
}

/// Buys `amount` of `self_id` from `.admin` shop category `category`.
pub(crate) fn admin_shop_buy(
    client: &mut C4WireClient,
    category: &str,
    self_id: i32,
    amount: i32,
    timeout: Duration,
) -> Result<Vec<ItemListEntry>, String> {
    open_admin_panel(client, timeout)?;
    let seq_list = client.next_seq();
    client.bypass(&format!("admin-shop {category}"))?;
    let pkt = client
        .wait_packet(seq_list, timeout, |p| p.opcode == Some(0x11))
        .map_err(|e| format!("admin-shop '{category}' wait PurchaseList: {e}"))?;
    let pl = decode_purchase_list(&pkt.body).map_err(|e| format!("decode PurchaseList: {e}"))?;
    if !pl.entries.iter().any(|(id, _)| *id == self_id) {
        return Err(format!(
            "admin-shop '{category}' does not contain item {self_id} (count={})",
            pl.entries.len()
        ));
    }
    let seq_buy = client.next_seq();
    send_purchase_raw(client, pl.list_id, self_id, amount)?;
    let inv_pkt = client
        .wait_packet(seq_buy, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("admin-shop buy item {self_id} wait ItemsList: {e}"))?;
    let inv = decode_items_list(&inv_pkt.body).map_err(|e| format!("decode ItemsList: {e}"))?;
    Ok(inv.items)
}

/// Teleports near `(x, y, z)`, finds an NPC matching `template_id`, selects it, and opens dialog.
pub(crate) fn talk_to_npc_at(
    client: &mut C4WireClient,
    template_id: i32,
    spot: (i32, i32, i32),
    timeout: Duration,
) -> Result<(i32, String), String> {
    let since_tp = admin_teleport_and_appear(client, spot.0, spot.1, spot.2, timeout)?;
    let deadline = Instant::now() + timeout;
    let npc = loop {
        let dead: HashSet<i32> = client
            .packets_from(since_tp)
            .filter_map(|p| {
                (p.opcode == Some(0x06) && p.body.len() >= 5)
                    .then(|| i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]))
            })
            .collect();
        let (ax, ay, _) = client.actor_loc();
        let mut seen: HashMap<i32, (NpcInfoHeader, f64)> = HashMap::new();
        for pkt in client.packets_from(since_tp) {
            if pkt.opcode == Some(0x16)
                && let Ok(info) = decode_npc_info_header(&pkt.body)
                && info.template_id == template_id
                && !dead.contains(&info.object_id)
            {
                let d = dist_2d(info.x, info.y, ax, ay);
                if d <= 2500.0 {
                    seen.insert(info.object_id, (info, d));
                }
            }
        }
        if let Some((best, _)) = seen
            .into_values()
            .min_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.object_id.cmp(&b.0.object_id)))
        {
            break best;
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "wait for NPC {template_id} at {spot:?}: no fresh NpcInfo(0x16) within 2500 units of {:?}",
                client.actor_loc()
            ));
        }
        let _ = client.poll_packet(Duration::from_millis(120));
    };
    select_target(client, npc.object_id, npc.x, npc.y, npc.z, timeout)
        .map_err(|e| format!("select NPC {template_id}: {e}"))?;
    let seq = client.next_seq();
    client.action(npc.object_id, npc.x, npc.y, npc.z, false)?;
    let html_pkt = client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| format!("talk NPC {template_id} wait NpcHtmlMessage: {e}"))?;
    let html = decode_npc_html_message(&html_pkt.body)
        .map_err(|e| format!("decode NpcHtmlMessage: {e}"))?;
    Ok((npc.object_id, html.html))
}

/// Changes a character's class via `.admin` (`change-class <class_id>`).
pub(crate) fn admin_change_class(
    client: &mut C4WireClient,
    class_id: i32,
    timeout: Duration,
) -> Result<(), String> {
    open_admin_panel(client, timeout)?;
    let seq = client.next_seq();
    client.bypass(&format!("change-class {class_id}"))?;
    let pkt = client
        .wait_packet(seq, timeout, |p| {
            matches!(p.opcode, Some(0x58 | 0x04 | 0x0f))
        })
        .map_err(|e| format!("change-class {class_id} wait skills/user_info/html: {e}"))?;
    if pkt.opcode == Some(0x0f) {
        // Give the server a brief moment to deliver accompanying 0x58/0x04 on success.
        client.pump(Duration::from_millis(250));
        let got_state = client
            .packets_from(seq)
            .any(|p| p.opcode == Some(0x58) || p.opcode == Some(0x04));
        if !got_state {
            let html = decode_npc_html_message(&pkt.body)
                .map(|h| h.html)
                .unwrap_or_else(|_| "<undecodable html>".to_string());
            return Err(format!("change-class {class_id} rejected: {html}"));
        }
    }
    client.pump(Duration::from_millis(180));
    Ok(())
}

/// Forms a party between `leader` and `member`, explicitly confirming `PartySmallWindowAll (0x4e)`.
pub(crate) fn form_party(
    leader: &mut C4WireClient,
    member: &mut C4WireClient,
    member_name: &str,
    distribution: i32,
    timeout: Duration,
) -> Result<(), String> {
    // Clear any leftover party state on either client from a previous check.
    let _ = leader.request_dismiss_party();
    let _ = member.request_dismiss_party();
    let _ = leader.dismiss_party();
    let _ = member.dismiss_party();
    leader.pump(Duration::from_millis(200));
    member.pump(Duration::from_millis(200));

    let seq_leader = leader.next_seq();
    let seq_member = member.next_seq();
    leader.ask_for_team_up(member_name, distribution)?;
    if let Err(e) = member.wait_packet(seq_member, timeout, |p| p.opcode == Some(0x39)) {
        leader.pump(Duration::from_millis(200));
        let l_fail = leader.packets_from(seq_leader).any(|p| p.opcode == Some(0x25));
        let l_msgs: Vec<i32> = leader
            .packets_from(seq_leader)
            .filter(|p| p.opcode == Some(0x64))
            .filter_map(|p| crate::wire_client::decode_system_message(&p.body).ok().map(|m| m.message_id))
            .collect();
        return Err(format!(
            "party invite (0x39) did not arrive at {member_name}: {e} (leader_0x25={l_fail}, leader_sysmsgs={l_msgs:?})"
        ));
    }
    member.answer_for_team_up(1)?;
    member
        .wait_packet(seq_member, timeout, |p| p.opcode == Some(0x4e))
        .map_err(|e| format!("PartySmallWindowAll (0x4e) did not arrive at {member_name}: {e}"))?;
    leader
        .wait_packet(seq_leader, timeout, |p| matches!(p.opcode, Some(0x4e | 0x4f)))
        .map_err(|e| format!("PartySmallWindowAll/Add (0x4e/0x4f) did not arrive at leader: {e}"))?;
    leader.pump(Duration::from_millis(120));
    Ok(())
}

/// Returns the latest decoded `UserInfo (0x04)` for `actor_id` received at or after `since_seq`.
pub(crate) fn latest_user_info_for(
    client: &C4WireClient,
    actor_id: i32,
    since_seq: u64,
) -> Option<UserInfoPacket> {
    client
        .packet_log()
        .iter()
        .rev()
        .take_while(|p| p.seq >= since_seq)
        .find_map(|p| {
            (p.opcode == Some(0x04))
                .then(|| decode_user_info(&p.body).ok())
                .flatten()
                .filter(|ui| ui.actor_id == actor_id)
        })
}

/// Reads the latest `(cur_hp, cur_mp)` from `StatusUpdate (0x0e)` packets since `since_seq`.
pub(crate) fn latest_hp_mp_for(
    client: &C4WireClient,
    actor_id: i32,
    since_seq: u64,
) -> (Option<u32>, Option<u32>) {
    let mut hp = None;
    let mut mp = None;
    for pkt in client.packets_from(since_seq) {
        if pkt.opcode == Some(0x0e)
            && let Ok(su) = decode_status_update(&pkt.body)
            && su.object_id == actor_id
        {
            for (attr, val) in su.attrs {
                if attr == ATTR_CUR_HP {
                    hp = Some(val);
                } else if attr == ATTR_CUR_MP {
                    mp = Some(val);
                }
            }
        }
    }
    (hp, mp)
}

/// Reads the authoritative latest HP for `actor_id` across both `UserInfo (0x04)`
/// and `StatusUpdate (0x0e)` in chronological packet order.
pub(crate) fn latest_actor_hp(
    client: &C4WireClient,
    actor_id: i32,
    since_seq: u64,
) -> Option<u32> {
    let mut hp = None;
    for pkt in client.packets_from(since_seq) {
        if pkt.opcode == Some(0x04)
            && let Ok(ui) = decode_user_info(&pkt.body)
            && ui.actor_id == actor_id
            && let Ok(val) = u32::try_from(ui.hp)
        {
            hp = Some(val);
        } else if pkt.opcode == Some(0x0e)
            && let Ok(su) = decode_status_update(&pkt.body)
            && su.object_id == actor_id
            && let Some(&(_, val)) = su.attrs.iter().find(|(a, _)| *a == ATTR_CUR_HP)
        {
            hp = Some(val);
        }
    }
    hp
}

/// Stops active and queued melee auto-attacks by clearing the target and issuing
/// a short move step away from `origin`.
pub(crate) fn stop_auto_attack(
    client: &mut C4WireClient,
    origin: (i32, i32, i32),
) -> Result<(), String> {
    client.target_cancel()?;
    client.walk(
        origin.0.saturating_sub(60),
        origin.1,
        origin.2,
        origin.0,
        origin.1,
        origin.2,
    )?;
    client.pump(Duration::from_millis(300));
    Ok(())
}

// --- Strictly read-only SQLite helpers (`OpenFlags::SQLITE_OPEN_READ_ONLY`) ---

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CharRoRow {
    pub id: i64,
    pub level: i64,
    pub exp: i64,
    pub sp: i64,
    pub pvp: i64,
    pub pk: i64,
    pub karma: i64,
    pub clan_id: i64,
    pub clan_join_expiry: i64,
    pub clan_create_expiry: i64,
}

pub(crate) fn read_char_ro(db_path: &Path, char_name: &str) -> Result<CharRoRow, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT id, level, exp, sp, pvp, pk, karma, clanId, clanJoinExpiryTime, clanCreateExpiryTime \
         FROM characters WHERE name = ?1",
        rusqlite::params![char_name],
        |r| {
            Ok(CharRoRow {
                id: r.get(0)?,
                level: r.get(1)?,
                exp: r.get(2)?,
                sp: r.get(3)?,
                pvp: r.get(4)?,
                pk: r.get(5)?,
                karma: r.get(6)?,
                clan_id: r.get(7)?,
                clan_join_expiry: r.get(8)?,
                clan_create_expiry: r.get(9)?,
            })
        },
    )
    .map_err(|e| format!("read-only character query '{char_name}': {e}"))
}

pub(crate) fn count_table_rows_ro(db_path: &Path, table: &str) -> Result<i64, String> {
    let sql = match table {
        "castle_sieges" => "SELECT COUNT(*) FROM castle_sieges",
        "clan_halls" => "SELECT COUNT(*) FROM clan_halls",
        "clan_hall_bids" => "SELECT COUNT(*) FROM clan_hall_bids",
        "clan_warehouse_items" => "SELECT COUNT(*) FROM clan_warehouse_items",
        "olympiad_nobles" => "SELECT COUNT(*) FROM olympiad_nobles",
        "olympiad_fights" => "SELECT COUNT(*) FROM olympiad_fights",
        "raid_boss_state" => "SELECT COUNT(*) FROM raid_boss_state",
        other => return Err(format!("disallowed table name for read-only count: {other}")),
    };
    let conn = open_db_readonly(db_path)?;
    conn.query_row(sql, [], |r| r.get(0))
        .map_err(|e| format!("read-only count {table}: {e}"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ClanRoRow {
    pub id: i64,
    pub level: i64,
    pub leader_id: i64,
    pub dissolving_expiry: i64,
    pub char_penalty_expiry: i64,
    pub ally_id: i64,
    pub ally_oust_at: i64,
    pub ally_dissolve_at: i64,
    pub crest_id: i64,
}

pub(crate) fn read_clan_ro(db_path: &Path, clan_name: &str) -> Result<Option<ClanRoRow>, String> {
    let conn = open_db_readonly(db_path)?;
    let res = conn.query_row(
        "SELECT id, level, leaderId, dissolvingExpiryTime, charPenaltyExpiryTime, \
         allyId, allyOustAt, allyDissolveAt, crestId FROM clans WHERE name = ?1",
        rusqlite::params![clan_name],
        |r| {
            Ok(ClanRoRow {
                id: r.get(0)?,
                level: r.get(1)?,
                leader_id: r.get(2)?,
                dissolving_expiry: r.get(3)?,
                char_penalty_expiry: r.get(4)?,
                ally_id: r.get(5)?,
                ally_oust_at: r.get(6)?,
                ally_dissolve_at: r.get(7)?,
                crest_id: r.get(8)?,
            })
        },
    );
    match res {
        Ok(row) => Ok(Some(row)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("read-only clan query '{clan_name}': {e}")),
    }
}

pub(crate) fn read_char_adena_ro(db_path: &Path, char_name: &str) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COALESCE(SUM(i.amount), 0) FROM items i \
         JOIN characters c ON c.id = i.characterId \
         WHERE c.name = ?1 AND i.selfId = 57 AND i.amount > 0",
        rusqlite::params![char_name],
        |r| r.get(0),
    )
    .map_err(|e| format!("read-only adena query '{char_name}': {e}"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PetRoRow {
    pub object_id: i64,
    pub level: i64,
    pub exp: i64,
    pub sp: i64,
    pub fed: i64,
    pub dead: i64,
    pub lost_exp: i64,
}

pub(crate) fn read_pet_row_ro(db_path: &Path, npc_id: i32) -> Result<Option<PetRoRow>, String> {
    let conn = open_db_readonly(db_path)?;
    let res = conn.query_row(
        "SELECT object_id, level, exp, sp, fed, dead, lost_exp FROM pet_data WHERE npc_id = ?1 ORDER BY object_id DESC LIMIT 1",
        rusqlite::params![npc_id],
        |r| {
            Ok(PetRoRow {
                object_id: r.get(0)?,
                level: r.get(1)?,
                exp: r.get(2)?,
                sp: r.get(3)?,
                fed: r.get(4)?,
                dead: r.get(5)?,
                lost_exp: r.get(6)?,
            })
        },
    );
    match res {
        Ok(row) => Ok(Some(row)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("read-only pet_data row query npc_id={npc_id}: {e}")),
    }
}

pub(crate) fn read_pet_fed_ro(db_path: &Path, npc_id: i32) -> Result<Option<i64>, String> {
    let conn = open_db_readonly(db_path)?;
    let res = conn.query_row(
        "SELECT fed FROM pet_data WHERE npc_id = ?1 ORDER BY object_id DESC LIMIT 1",
        rusqlite::params![npc_id],
        |r| r.get(0),
    );
    match res {
        Ok(fed) => Ok(Some(fed)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("read-only pet_data query npc_id={npc_id}: {e}")),
    }
}

/// Checks if a freshly bootstrapped server can be stopped cleanly and logs the tail on error.
pub(crate) fn finalize_harness(ctx: &mut OracleCtx, mut harness: ServerHarness) {
    let status = harness.stop_keep_db();
    if !status.clean {
        ctx.server_log_tail = Some(status.log_full);
    }
}

/// Returns `true` when `(npc_id, dead)` identifies a live C4 fishing ambush monster (`13245..=13252`).
pub(crate) fn is_live_fishing_ambush_npc(npc_id: i32, dead: bool) -> bool {
    let base_id = if npc_id >= 1_000_000 {
        npc_id - 1_000_000
    } else {
        npc_id
    };
    !dead && (13_245..=13_252).contains(&base_id)
}

/// Verifies that a fishing `win=false` after `fish_hp == 0` was caused by the intentional 5% C4
/// fishing monster ambush since `since_seq`: exact Speak message, live `13245..=13252` NpcInfo,
/// and unchanged extractable fish count.
pub(crate) fn verify_fishing_ambush_since(
    client: &mut C4WireClient,
    since_seq: u64,
    fish_before: i64,
    fish_after: i64,
) -> Result<NpcInfoPacket, String> {
    client.pump(Duration::from_millis(300));
    let saw_ambush_msg = client.packets_from(since_seq).any(|p| {
        p.opcode == Some(0x4a) && decode_speak(&p.body).is_ok_and(|s| s.text == FISHING_AMBUSH_MSG)
    });
    let ambush_mob = client
        .packets_from(since_seq)
        .filter(|p| p.opcode == Some(0x16))
        .filter_map(|p| decode_npc_info(&p.body).ok())
        .find(|n| is_live_fishing_ambush_npc(n.npc_id, n.dead));
    if !saw_ambush_msg || fish_after != fish_before {
        return Err(format!(
            "fishing catch returned win=false without verified monster ambush: ambush_msg={saw_ambush_msg} ambush_mob={ambush_mob:?} fish={fish_before}->{fish_after}"
        ));
    }
    ambush_mob.ok_or_else(|| {
        format!(
            "fishing catch returned win=false without live ambush monster (13245..=13252) in NpcInfo(0x16): ambush_msg={saw_ambush_msg} fish={fish_before}->{fish_after}"
        )
    })
}

/// Picks a non-rod weapon object ID from `items` to clear a fishing ambush monster, preferring
/// starter weapon `1` before falling back to any right-hand or two-hand non-rod weapon.
pub(crate) fn find_non_rod_weapon_oid(items: &[ItemListEntry]) -> Option<i32> {
    items
        .iter()
        .find(|i| i.item_id == 1)
        .or_else(|| {
            items.iter().find(|i| {
                (i.body_part == (1u32 << 7) || i.body_part == (1u32 << 14))
                    && !(6529..=6534).contains(&i.item_id)
            })
        })
        .map(|i| i.object_id)
}

/// Kills a fishing ambush monster WITHOUT picking up drops, then re-equips `rod_oid` and verifies
/// it in `ItemsList (0x1b)`.
pub(crate) fn clear_fishing_ambush_monster(
    client: &mut C4WireClient,
    mob: &NpcInfoPacket,
    combat_weapon_oid: i32,
    rod_oid: i32,
    timeout: Duration,
) -> Result<(), String> {
    if combat_weapon_oid == rod_oid {
        return Err(format!(
            "refusing to clear fishing ambush monster with rod object_id={rod_oid} as combat weapon"
        ));
    }
    let seq_eq_wpn = client.next_seq();
    client.use_item(combat_weapon_oid)?;
    let wpn_pkt = client
        .wait_packet(seq_eq_wpn, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("equip combat weapon ({combat_weapon_oid}) for ambush cleanup missing 0x1b: {e}"))?;
    let wpn_inv = decode_items_list(&wpn_pkt.body)
        .map_err(|e| format!("decode ItemsList after ambush weapon equip: {e}"))?;
    if !wpn_inv
        .items
        .iter()
        .any(|i| i.object_id == combat_weapon_oid && i.equipped)
    {
        return Err(format!(
            "combat weapon ({combat_weapon_oid}) did not equip for ambush cleanup"
        ));
    }

    let seq = client.next_seq();
    let my_id = client.actor_id().unwrap_or(0);
    select_target(client, mob.object_id, mob.x, mob.y, mob.z, Duration::from_secs(5))?;
    let mut died = false;
    let mut actor_died = false;
    let mut last_send = Instant::now() - Duration::from_secs(2);
    let mut sends = 0usize;
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        if last_send.elapsed() >= Duration::from_millis(1100) {
            client.attack(mob.object_id, mob.x, mob.y, mob.z, false)?;
            last_send = Instant::now();
            sends += 1;
        }
        let _ = client.poll_packet(Duration::from_millis(150));
        if client
            .packets_from(seq)
            .any(|p| p.opcode == Some(0x06) && decode_die(&p.body).is_ok_and(|d| d.object_id == mob.object_id))
        {
            died = true;
            break;
        }
        if my_id != 0
            && client
                .packets_from(seq)
                .any(|p| p.opcode == Some(0x06) && decode_die(&p.body).is_ok_and(|d| d.object_id == my_id))
        {
            actor_died = true;
            break;
        }
    }
    if !died {
        let reason = if actor_died {
            "actor died before fishing ambush monster"
        } else {
            "fishing ambush monster did not die before timeout"
        };
        return Err(format!(
            "{reason}: mob={} npc_id={} @({},{},{}) my_id={my_id} sends={sends}",
            mob.object_id, mob.npc_id, mob.x, mob.y, mob.z
        ));
    }
    // Intentionally leave all ambush drops on the ground so looted shots/lures never skew assertions.
    client.pump(Duration::from_millis(350));

    let seq_rerod = client.next_seq();
    client.use_item(rod_oid)?;
    let rerod_pkt = client
        .wait_packet(seq_rerod, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("re-equip fishing rod ({rod_oid}) after ambush missing 0x1b: {e}"))?;
    let rerod_inv = decode_items_list(&rerod_pkt.body)
        .map_err(|e| format!("decode ItemsList after ambush rod re-equip: {e}"))?;
    if !rerod_inv.items.iter().any(|i| i.object_id == rod_oid && i.equipped) {
        return Err(format!(
            "fishing rod ({rod_oid}) was not re-equipped after ambush cleanup"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::is_live_fishing_ambush_npc;

    #[test]
    fn fishing_ambush_npc_filter_matches_live_c4_range_only() {
        assert!(is_live_fishing_ambush_npc(13_245, false));
        assert!(is_live_fishing_ambush_npc(13_252, false));
        assert!(is_live_fishing_ambush_npc(1_013_245, false));
        assert!(is_live_fishing_ambush_npc(1_013_252, false));
        assert!(!is_live_fishing_ambush_npc(13_244, false));
        assert!(!is_live_fishing_ambush_npc(13_253, false));
        assert!(!is_live_fishing_ambush_npc(1_013_244, false));
        assert!(!is_live_fishing_ambush_npc(1_013_253, false));
        assert!(!is_live_fishing_ambush_npc(13_245, true));
        assert!(!is_live_fishing_ambush_npc(1_013_246, true));
    }
}
