//! Groups 6, 7, 8 live TCP & catalog oracle:
//! - Group 6: `economy_shops_wh_trade_craft_manor`
//! - Group 7: `clans_wars_alliances_kh_sieges`
//! - Group 8: `arena_olympiad_ssq_rift_fishing_epics`
//!
//! Zero SQL outcome seeding. Opens SQLite strictly read-only.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use l2_c4_protocol::wire::PacketWriter;
use serde_json::Value;

use crate::oracles::{
    open_db_readonly, oracle_base_ini_content, oracle_env, OracleConfig, OracleCtx,
    OracleModuleResult,
};
use crate::server_harness::{HarnessOptions, ServerHarness};
use crate::smokes::{dist_2d, ensure_char, login_and_read, select_target};
use crate::wire_client::{
    decode_join_party, decode_npc_html_message, decode_npc_info_header, decode_trade_done,
    C4WireClient,
};

fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

const GROUP_ECON: &str = "economy_shops_wh_trade_craft_manor";
const GROUP_CLAN: &str = "clans_wars_alliances_kh_sieges";
const GROUP_ENDGAME: &str = "arena_olympiad_ssq_rift_fishing_epics";
const ACCOUNT_1: &str = "headless_1";
const CHAR_1: &str = "HeadlessChar1";
const ACCOUNT_2: &str = "headless_2";
const CHAR_2: &str = "HeadlessChar2";

const WAREHOUSE_WILFORD_ID: i32 = 7005;
const WAREHOUSE_SPOT: (i32, i32, i32) = (-81_512, 243_424, -3_720);
const GLUDIO_HERALD_ID: i32 = 12_253;
const HERALD_SPOT: (i32, i32, i32) = (-15_144, 116_712, -3_216);
const ENCHANT_RESULT_SUCCESS: i32 = 0;
const ENCHANT_RESULT_CANCEL_OR_FAIL: i32 = 2;
const SWORD_OF_REVOLUTION_ID: i32 = 129;
const ENCHANT_WEAPON_D_ID: i32 = 955;

fn send_purchase(client: &mut C4WireClient, list_id: i32, self_id: i32, amount: i32) -> Result<(), String> {
    // `decode_purchase` enforces an exact 9 + count*8 (17) byte body; do not 4-byte-pad via PacketWriter::finish.
    let mut buy = Vec::with_capacity(17);
    buy.push(0x1f);
    buy.extend_from_slice(&list_id.to_le_bytes());
    buy.extend_from_slice(&1i32.to_le_bytes());
    buy.extend_from_slice(&self_id.to_le_bytes());
    buy.extend_from_slice(&amount.to_le_bytes());
    client.send_raw(&buy)
}

fn decode_purchase_list_ids(body: &[u8]) -> Result<(i32, Vec<i32>), String> {
    if body.len() < 11 || body[0] != 0x11 {
        return Err(format!("invalid PurchaseList (0x11) frame len={}", body.len()));
    }
    let list_id = i32::from_le_bytes([body[5], body[6], body[7], body[8]]);
    let count_raw = i16::from_le_bytes([body[9], body[10]]);
    let count_u16 = u16::try_from(count_raw)
        .map_err(|_| format!("negative PurchaseList count: {count_raw}"))?;
    let count = usize::from(count_u16);
    let required_len = count
        .checked_mul(32)
        .and_then(|n| 11usize.checked_add(n))
        .ok_or_else(|| format!("PurchaseList length overflow for count={count}"))?;
    if required_len > body.len() {
        return Err(format!(
            "truncated PurchaseList: need {required_len} bytes for count={count}, got {}",
            body.len()
        ));
    }
    let mut ids = Vec::with_capacity(count);
    for i in 0..count {
        let off = 11 + i * 32;
        let self_id = i32::from_le_bytes([body[off + 6], body[off + 7], body[off + 8], body[off + 9]]);
        ids.push(self_id);
    }
    Ok((list_id, ids))
}

fn query_item_obj_id_ro(db_path: &Path, char_name: &str, self_id: i32) -> Result<i32, String> {
    let conn = open_db_readonly(db_path)?;
    let char_id: i64 = conn
        .query_row(
            "SELECT id FROM characters WHERE name = ?1",
            rusqlite::params![char_name],
            |r| r.get(0),
        )
        .map_err(|e| format!("read-only lookup char '{char_name}': {e}"))?;
    let item_id: i64 = conn
        .query_row(
            "SELECT id FROM items WHERE characterId = ?1 AND selfId = ?2 ORDER BY id DESC LIMIT 1",
            rusqlite::params![char_id, self_id],
            |r| r.get(0),
        )
        .map_err(|e| format!("read-only lookup item selfId={self_id}: {e}"))?;
    i32::try_from(item_id).map_err(|_| format!("item object id overflow: {item_id}"))
}

fn query_item_enchant_ro(db_path: &Path, item_obj_id: i32) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT enchant FROM items WHERE id = ?1",
        rusqlite::params![i64::from(item_obj_id)],
        |r| r.get(0),
    )
    .map_err(|e| format!("read-only lookup enchant for item id={item_obj_id}: {e}"))
}

fn wait_choose_inventory_item(
    client: &mut C4WireClient,
    since_seq: u64,
    expected_scroll_item_id: i32,
    timeout: Duration,
) -> Result<(), String> {
    let pkt = client.wait_packet(since_seq, timeout, |p| p.opcode == Some(0x6f))?;
    if pkt.body.len() < 5 {
        return Err(format!(
            "ChooseInventoryItem (0x6f) truncated (len={})",
            pkt.body.len()
        ));
    }
    let item_id = i32::from_le_bytes([pkt.body[1], pkt.body[2], pkt.body[3], pkt.body[4]]);
    if item_id != expected_scroll_item_id {
        return Err(format!(
            "ChooseInventoryItem (0x6f) scroll mismatch: expected {expected_scroll_item_id}, got {item_id}"
        ));
    }
    Ok(())
}

fn admin_shop_buy(
    client: &mut C4WireClient,
    category: &str,
    preferred_self_id: Option<i32>,
    amount: i32,
    timeout: Duration,
) -> Result<i32, String> {
    let seq_list = client.next_seq();
    client.bypass(&format!("admin-shop {category}"))?;
    let pkt = client.wait_packet(seq_list, timeout, |p| p.opcode == Some(0x11))?;
    let (list_id, ids) = decode_purchase_list_ids(&pkt.body)?;
    let chosen = match preferred_self_id {
        Some(pref) if ids.contains(&pref) => pref,
        Some(pref) => {
            return Err(format!(
                "admin-shop '{category}' did not expose expected item {pref} (count={})",
                ids.len()
            ));
        }
        None => *ids
            .first()
            .ok_or_else(|| format!("admin-shop '{category}' returned 0 items"))?,
    };
    let seq_buy = client.next_seq();
    send_purchase(client, list_id, chosen, amount)?;
    client.wait_packet(seq_buy, timeout, |p| p.opcode == Some(0x1b))?;
    Ok(chosen)
}

fn send_opcode_only(client: &mut C4WireClient, opcode: u8) -> Result<(), String> {
    client.send_packet(PacketWriter::new(opcode))
}

fn send_ssq_status(client: &mut C4WireClient, page: u8) -> Result<(), String> {
    let mut w = PacketWriter::new(0xc7);
    w.write_c(page);
    client.send_packet(w)
}

fn count_castle_sieges_ro(db_path: &Path) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row("SELECT COUNT(*) FROM castle_sieges", [], |r| r.get(0))
        .map_err(|e| format!("read-only count castle_sieges: {e}"))
}

fn count_spawn_coords(path: &Path) -> Result<usize, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
    let val: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("Failed parsing {}: {e}", path.display()))?;
    let territories = val
        .as_array()
        .ok_or_else(|| format!("{} must be a JSON array", path.display()))?;
    let mut total = 0usize;
    for terr in territories {
        if let Some(spawns) = terr.get("spawns").and_then(Value::as_array) {
            for sp in spawns {
                total += sp
                    .get("coords")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
            }
        }
    }
    Ok(total)
}

fn teleport_and_appear(
    client: &mut C4WireClient,
    x: i32,
    y: i32,
    z: i32,
    settle_ms: u64,
) -> Result<u64, String> {
    let seq = client.next_seq();
    client.bypass(&format!("admin-teleport {x} {y} {z}"))?;
    client.pump(Duration::from_millis(250));
    send_opcode_only(client, 0x30)?;
    client.pump(Duration::from_millis(settle_ms));
    Ok(seq)
}

fn talk_to_template_at(
    client: &mut C4WireClient,
    template_id: i32,
    tx: i32,
    ty: i32,
    tz: i32,
    timeout: Duration,
) -> Result<String, String> {
    let seq_tp = teleport_and_appear(client, tx, ty, tz, 450)?;
    let npc = client
        .packets_from(seq_tp)
        .filter(|p| p.opcode == Some(0x16))
        .filter_map(|p| decode_npc_info_header(&p.body).ok())
        .filter(|n| n.template_id == template_id)
        .min_by(|a, b| dist_2d(a.x, a.y, tx, ty).total_cmp(&dist_2d(b.x, b.y, tx, ty)))
        .ok_or_else(|| format!("NPC template {template_id} not seen near ({tx},{ty},{tz})"))?;
    select_target(client, npc.object_id, npc.x, npc.y, npc.z, timeout)?;
    let seq_talk = client.next_seq();
    client.action(npc.object_id, npc.x, npc.y, npc.z, false)?;
    let pkt = client.wait_packet(seq_talk, timeout, |p| p.opcode == Some(0x0f))?;
    let html = decode_npc_html_message(&pkt.body).map_err(|e| format!("decode HTML: {e:?}"))?;
    if html.npc_object_id != npc.object_id {
        return Err(format!(
            "NpcHtmlMessage npc_object_id mismatch: expected {}, got {}",
            npc.object_id, html.npc_object_id
        ));
    }
    Ok(html.html)
}

pub fn run(config: &OracleConfig) -> OracleModuleResult {
    let start = Instant::now();
    let mut ctx = OracleCtx::new("clans_economy_endgame");

    // 1. Static catalog audits (Recipes, ClanHalls, Raid Bosses)
    let recipe_path = config.data_dir.join("Recipes").join("recipes.csv");
    match fs::read_to_string(&recipe_path) {
        Ok(raw) => {
            let rows = raw.lines().filter(|l| !l.trim().is_empty()).count();
            if rows > 100 {
                ctx.pass(
                    "clans_economy_endgame::recipe_catalog_present",
                    GROUP_ECON,
                    format!("data/Recipes/recipes.csv loaded ({rows} lines)"),
                );
            } else {
                ctx.fail(
                    "clans_economy_endgame::recipe_catalog_present",
                    GROUP_ECON,
                    None,
                    Some("quest.recipe_field_contract"),
                    "data/Recipes/recipes.csv unexpectedly small",
                    Some(format!("rows={rows}")),
                );
            }
        }
        Err(e) => {
            ctx.fail(
                "clans_economy_endgame::recipe_catalog_present",
                GROUP_ECON,
                None,
                Some("quest.recipe_field_contract"),
                "Failed reading data/Recipes/recipes.csv",
                Some(e.to_string()),
            );
        }
    }

    let ch_path = config.data_dir.join("ClanHalls").join("catalog.json");
    match fs::read_to_string(&ch_path)
        .map_err(|e| e.to_string())
        .and_then(|raw| serde_json::from_str::<Value>(&raw).map_err(|e| e.to_string()))
    {
        Ok(val) => {
            let count = val
                .get("halls")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            if count > 0 {
                ctx.pass(
                    "clans_economy_endgame::clan_hall_catalog_present",
                    GROUP_CLAN,
                    format!("data/ClanHalls/catalog.json defines {count} clan halls"),
                );
            } else {
                ctx.fail(
                    "clans_economy_endgame::clan_hall_catalog_present",
                    GROUP_CLAN,
                    Some("TON14/L2Solo#212"),
                    Some("clan_hall.functions"),
                    "data/ClanHalls/catalog.json has 0 clan halls",
                    None,
                );
            }
        }
        Err(err) => {
            ctx.fail(
                "clans_economy_endgame::clan_hall_catalog_present",
                GROUP_CLAN,
                Some("TON14/L2Solo#212"),
                Some("clan_hall.functions"),
                "Failed parsing data/ClanHalls/catalog.json",
                Some(err),
            );
        }
    }

    let rb_path = config
        .data_dir
        .join("Npcs")
        .join("Spawns")
        .join("c4_raid_bosses.json");
    let lrb_path = config
        .data_dir
        .join("Npcs")
        .join("Spawns")
        .join("c4_low_level_raid_bosses.json");
    match (count_spawn_coords(&rb_path), count_spawn_coords(&lrb_path)) {
        (Ok(rb_n), Ok(lrb_n)) if rb_n > 0 && lrb_n > 0 => {
            ctx.pass(
                "clans_economy_endgame::raid_boss_spawns_present",
                GROUP_ENDGAME,
                format!("Parsed raid boss spawns: c4_raid_bosses={rb_n}, c4_low_level_raid_bosses={lrb_n}"),
            );
        }
        (rb_r, lrb_r) => {
            ctx.fail(
                "clans_economy_endgame::raid_boss_spawns_present",
                GROUP_ENDGAME,
                None,
                Some("npc.grand_boss_overlay"),
                "Raid boss spawn catalog missing, malformed, or empty",
                Some(format!("c4_raid_bosses={rb_r:?} c4_low_level_raid_bosses={lrb_r:?}")),
            );
        }
    }

    // 2. Spawn isolated zero-bot server for live TCP checks across Groups 6, 7, 8
    let env = oracle_env();
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(oracle_base_ini_content().to_string()),
        require_observer: false,
        temp_prefix: "l2-oracle-endgame-",
        ..HarnessOptions::default()
    };

    let mut harness = match ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(30),
        &env,
    ) {
        Ok(h) => h,
        Err(err) => {
            ctx.fail(
                "clans_economy_endgame::server_boot",
                GROUP_ECON,
                None,
                None,
                "Failed to spawn isolated base-game l2-server",
                Some(err),
            );
            return ctx.into_result(
                &[GROUP_ECON, GROUP_CLAN, GROUP_ENDGAME],
                u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
            );
        }
    };

    let game_port = harness.game_port();
    let db_path = harness.db_path().to_path_buf();
    let timeout = config.timeout;

    if let Err(err) = ensure_char(game_port, ACCOUNT_1, CHAR_1, timeout)
        .and_then(|()| ensure_char(game_port, ACCOUNT_2, CHAR_2, timeout))
    {
        ctx.fail(
            "clans_economy_endgame::char_setup",
            GROUP_ECON,
            None,
            None,
            "Failed creating oracle characters",
            Some(err),
        );
        ctx.server_log_tail = Some(harness.log_tail());
        harness.shutdown();
        return ctx.into_result(
            &[GROUP_ECON, GROUP_CLAN, GROUP_ENDGAME],
            u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        );
    }

    match (
        login_and_read(game_port, ACCOUNT_1, true, 300, timeout),
        login_and_read(game_port, ACCOUNT_2, true, 300, timeout),
    ) {
        (Ok((mut c1, _)), Ok((mut c2, _))) => {
            if let Err(err) = c1.say(".admin", 0, None).and_then(|()| c2.say(".admin", 0, None)) {
                ctx.fail(
                    "clans_economy_endgame::admin_open",
                    GROUP_ECON,
                    None,
                    None,
                    "Failed opening .admin panel for isolated oracle clients",
                    Some(err),
                );
            }
            c1.pump(Duration::from_millis(200));
            c2.pump(Duration::from_millis(200));

            // Run enchant_unarmed_rejected FIRST on a clean session (before 0x73/0x76 pollutes session.private_store).
            let seq_enc = c1.next_seq();
            match c1
                .enchant_item(0x7fff_1234)
                .and_then(|()| c1.wait_packet(seq_enc, timeout, |p| p.opcode == Some(0x81)))
            {
                Err(err) => ctx.fail(
                    "clans_economy_endgame::enchant_unarmed_rejected",
                    GROUP_ECON,
                    None,
                    None,
                    "Unarmed enchant_item did not return EnchantResult (0x81)",
                    Some(err),
                ),
                Ok(pkt) => {
                    let code = (pkt.body.len() >= 5)
                        .then(|| i32::from_le_bytes([pkt.body[1], pkt.body[2], pkt.body[3], pkt.body[4]]));
                    if code == Some(ENCHANT_RESULT_CANCEL_OR_FAIL) {
                        ctx.pass(
                            "clans_economy_endgame::enchant_unarmed_rejected",
                            GROUP_ECON,
                            "Unarmed EnchantItem returned exact EnchantResult(2) CANCEL_OR_FAIL on clean session",
                        );
                    } else {
                        ctx.fail(
                            "clans_economy_endgame::enchant_unarmed_rejected",
                            GROUP_ECON,
                            None,
                            None,
                            "Expected exact EnchantResult(2) for unarmed EnchantItem",
                            Some(format!("code={code:?}")),
                        );
                    }
                }
            }

            // Armed invalid-object-ID negative control + real +1 safe enchant positive control via 0-Adena admin-shop (zero SQL seeding).
            let enchant_setup = admin_shop_buy(
                &mut c1,
                "weapon-d",
                Some(SWORD_OF_REVOLUTION_ID),
                1,
                timeout,
            )
            .and_then(|weapon_self_id| {
                let scroll_self_id = admin_shop_buy(
                    &mut c1,
                    "enchant-weapon-normal",
                    Some(ENCHANT_WEAPON_D_ID),
                    2,
                    timeout,
                )?;
                c1.pump(Duration::from_millis(150));
                let weapon_obj_id = query_item_obj_id_ro(&db_path, CHAR_1, weapon_self_id)?;
                let scroll_obj_id = query_item_obj_id_ro(&db_path, CHAR_1, scroll_self_id)?;
                Ok((weapon_obj_id, scroll_obj_id))
            });
            match enchant_setup {
                Err(err) => {
                    ctx.fail(
                        "clans_economy_endgame::enchant_armed_invalid_object",
                        GROUP_ECON,
                        None,
                        None,
                        "Failed buying D-grade weapon/scroll via admin-shop for enchant controls",
                        Some(err.clone()),
                    );
                    ctx.fail(
                        "clans_economy_endgame::enchant_safe_plus_one_positive",
                        GROUP_ECON,
                        None,
                        None,
                        "Failed buying D-grade weapon/scroll via admin-shop for enchant controls",
                        Some(err),
                    );
                }
                Ok((weapon_obj_id, scroll_obj_id)) => {
                    // Armed invalid-object-ID negative control: use scroll -> wait ChooseInventoryItem (0x6f) with scroll item ID -> enchant(0x7fff_1234) -> EnchantResult(2)
                    let seq_arm_neg = c1.next_seq();
                    let arm_neg_res = c1
                        .use_item(scroll_obj_id)
                        .and_then(|()| {
                            wait_choose_inventory_item(
                                &mut c1,
                                seq_arm_neg,
                                ENCHANT_WEAPON_D_ID,
                                timeout,
                            )
                        })
                        .and_then(|()| {
                            let seq_enc = c1.next_seq();
                            c1.enchant_item(0x7fff_1234).and_then(|()| {
                                c1.wait_packet(seq_enc, timeout, |p| p.opcode == Some(0x81))
                            })
                        });
                    match arm_neg_res {
                        Ok(pkt) => {
                            let code = (pkt.body.len() >= 5).then(|| {
                                i32::from_le_bytes([pkt.body[1], pkt.body[2], pkt.body[3], pkt.body[4]])
                            });
                            if code == Some(ENCHANT_RESULT_CANCEL_OR_FAIL) {
                                ctx.pass(
                                    "clans_economy_endgame::enchant_armed_invalid_object",
                                    GROUP_ECON,
                                    "Armed EnchantItem on invalid object ID returned exact EnchantResult(2) CANCEL_OR_FAIL",
                                );
                            } else {
                                ctx.fail(
                                    "clans_economy_endgame::enchant_armed_invalid_object",
                                    GROUP_ECON,
                                    None,
                                    None,
                                    "Expected exact EnchantResult(2) for armed invalid object ID",
                                    Some(format!("code={code:?}")),
                                );
                            }
                        }
                        Err(err) => {
                            ctx.fail(
                                "clans_economy_endgame::enchant_armed_invalid_object",
                                GROUP_ECON,
                                None,
                                None,
                                "Armed invalid enchant_item did not return EnchantResult (0x81)",
                                Some(err),
                            );
                        }
                    }

                    // Positive +1 safe enchant control: re-arm scroll -> wait ChooseInventoryItem (0x6f) -> enchant real D-grade weapon -> EnchantResult(0) + DB items.enchant == 1
                    let seq_arm_pos = c1.next_seq();
                    let arm_pos_res = c1
                        .use_item(scroll_obj_id)
                        .and_then(|()| {
                            wait_choose_inventory_item(
                                &mut c1,
                                seq_arm_pos,
                                ENCHANT_WEAPON_D_ID,
                                timeout,
                            )
                        })
                        .and_then(|()| {
                            let seq_enc = c1.next_seq();
                            c1.enchant_item(weapon_obj_id).and_then(|()| {
                                c1.wait_packet(seq_enc, timeout, |p| p.opcode == Some(0x81))
                            })
                        });
                    match arm_pos_res {
                        Ok(pkt) => {
                            let code = (pkt.body.len() >= 5).then(|| {
                                i32::from_le_bytes([pkt.body[1], pkt.body[2], pkt.body[3], pkt.body[4]])
                            });
                            let db_enchant = query_item_enchant_ro(&db_path, weapon_obj_id);
                            if code == Some(ENCHANT_RESULT_SUCCESS)
                                && matches!(db_enchant, Ok(1))
                            {
                                ctx.pass(
                                    "clans_economy_endgame::enchant_safe_plus_one_positive",
                                    GROUP_ECON,
                                    "Safe +0 -> +1 D-grade enchant via admin-shop returned EnchantResult(0) and persisted items.enchant=1 (read-only verified)",
                                );
                            } else {
                                ctx.fail(
                                    "clans_economy_endgame::enchant_safe_plus_one_positive",
                                    GROUP_ECON,
                                    None,
                                    None,
                                    "Safe +1 enchant check failed",
                                    Some(format!("code={code:?} db_enchant={db_enchant:?}")),
                                );
                            }
                        }
                        Err(err) => {
                            ctx.fail(
                                "clans_economy_endgame::enchant_safe_plus_one_positive",
                                GROUP_ECON,
                                None,
                                None,
                                "Safe +1 enchant_item did not return EnchantResult (0x81)",
                                Some(err),
                            );
                        }
                    }
                }
            }

            // Run trade request/decline BEFORE private_store_manage_sell so we can verify both:
            // (a) healthy trade request/decline works, and (b) private_store quit (0x76) unlocks trade (real bug TON14/L2Solo#485).
            let tp_res = teleport_and_appear(&mut c1, 83_400, 147_943, -3_404, 650)
                .and_then(|_| teleport_and_appear(&mut c2, 83_400, 147_943, -3_404, 650));
            c1.pump(Duration::from_millis(500));
            c2.pump(Duration::from_millis(500));
            if let Err(err) = tp_res {
                ctx.fail(
                    "clans_economy_endgame::giran_rendezvous",
                    GROUP_ECON,
                    None,
                    None,
                    "Failed teleporting oracle clients to Giran rendezvous",
                    Some(err),
                );
            }

            let trade_ids = (c1.actor_id(), c2.actor_id());
            match trade_ids {
                (Some(id1), Some(id2)) => {
                    let seq_self = c1.next_seq();
                    let self_res = c1
                        .trade_request(id1)
                        .and_then(|()| c1.wait_packet(seq_self, Duration::from_secs(3), |p| p.opcode == Some(0x25)).map(|_| ()));
                    if self_res.is_ok() {
                        ctx.pass(
                            "clans_economy_endgame::trade_self_rejected",
                            GROUP_ECON,
                            "Self-trade request returned ActionFailed (0x25)",
                        );
                    } else {
                        ctx.fail(
                            "clans_economy_endgame::trade_self_rejected",
                            GROUP_ECON,
                            None,
                            None,
                            "Self-trade request did not return ActionFailed (0x25)",
                            Some(format!("{self_res:?}")),
                        );
                    }

                    let seq_req = c2.next_seq();
                    let req_res = c1
                        .trade_request(id2)
                        .and_then(|()| c2.wait_packet(seq_req, Duration::from_secs(3), |p| p.opcode == Some(0x5e)).map(|_| ()));
                    match req_res {
                        Err(err) => {
                            ctx.fail(
                                "clans_economy_endgame::trade_request_decline",
                                GROUP_ECON,
                                None,
                                None,
                                "Target did not receive SendTradeRequest (0x5e)",
                                Some(format!(
                                    "err={err} c1_loc={:?} c2_loc={:?} id1={id1} id2={id2}",
                                    c1.actor_loc(),
                                    c2.actor_loc()
                                )),
                            );
                        }
                        Ok(()) => {
                            let seq_done = c1.next_seq();
                            let dec_res = c2
                                .answer_trade_request(0)
                                .and_then(|()| c1.wait_packet(seq_done, Duration::from_secs(3), |p| p.opcode == Some(0x22)))
                                .and_then(|p| {
                                    decode_trade_done(&p.body)
                                        .map_err(|e| format!("decode TradeDone: {e}"))
                                });
                            match dec_res {
                                Ok(done) if done.result == 0 => {
                                    ctx.pass(
                                        "clans_economy_endgame::trade_request_decline",
                                        GROUP_ECON,
                                        "Trade request (0x5e) + decline -> TradeDone(0) confirmed",
                                    );
                                }
                                other => {
                                    ctx.fail(
                                        "clans_economy_endgame::trade_request_decline",
                                        GROUP_ECON,
                                        None,
                                        None,
                                        "Trade decline did not return TradeDone(0)",
                                        Some(format!("{other:?}")),
                                    );
                                }
                            }
                        }
                    }
                }
                (id1, id2) => {
                    ctx.fail(
                        "clans_economy_endgame::trade_self_rejected",
                        GROUP_ECON,
                        None,
                        None,
                        "Missing actor_id() on trade oracle client",
                        Some(format!("id1={id1:?} id2={id2:?}")),
                    );
                    ctx.fail(
                        "clans_economy_endgame::trade_request_decline",
                        GROUP_ECON,
                        None,
                        None,
                        "Missing actor_id() on trade oracle client",
                        Some(format!("id1={id1:?} id2={id2:?}")),
                    );
                }
            }

            // Group 6: Warehouse negative (far-away deposit -> exact ActionFailed 0x25, no 0x41) + positive (Wilford 7005 opens 0x41)
            // Executed on a clean session BEFORE private_store_manage_sell/quit so neither session.private_store nor stale 0x25 can interfere.
            let seq_wh_neg = c1.next_seq();
            let wh_neg_res = c1
                .bypass("warehouse deposit")
                .and_then(|()| c1.wait_packet(seq_wh_neg, Duration::from_secs(3), |p| p.opcode == Some(0x25)).map(|_| ()));
            let wh_neg_opened = c1
                .packets_from(seq_wh_neg)
                .any(|p| p.opcode == Some(0x41));
            if wh_neg_res.is_ok() && !wh_neg_opened {
                ctx.pass(
                    "clans_economy_endgame::warehouse_far_rejected",
                    GROUP_ECON,
                    "No-dialog warehouse deposit returned exact ActionFailed (0x25) with no 0x41",
                );
            } else {
                ctx.fail(
                    "clans_economy_endgame::warehouse_far_rejected",
                    GROUP_ECON,
                    None,
                    None,
                    "No-dialog warehouse deposit did not return ActionFailed (0x25) without 0x41",
                    Some(format!("res={wh_neg_res:?} saw_0x41={wh_neg_opened}")),
                );
            }

            let wh_pos_res = talk_to_template_at(
                &mut c1,
                WAREHOUSE_WILFORD_ID,
                WAREHOUSE_SPOT.0,
                WAREHOUSE_SPOT.1,
                WAREHOUSE_SPOT.2,
                timeout,
            )
            .and_then(|html| {
                if !html.to_ascii_lowercase().contains("warehouse") {
                    return Err(format!("unexpected Wilford HTML: {}", truncate_chars(&html, 120)));
                }
                let seq_open = c1.next_seq();
                c1.bypass("warehouse deposit")?;
                c1.wait_packet(seq_open, timeout, |p| p.opcode == Some(0x41))?;
                Ok(())
            });
            if wh_pos_res.is_ok() {
                ctx.pass(
                    "clans_economy_endgame::warehouse_open_positive",
                    GROUP_ECON,
                    "Warehouse Keeper Wilford (7005) opened WareHouseDepositList (0x41)",
                );
            } else {
                ctx.fail(
                    "clans_economy_endgame::warehouse_open_positive",
                    GROUP_ECON,
                    None,
                    None,
                    "Warehouse positive control failed at Wilford (7005)",
                    Some(format!("{wh_pos_res:?}")),
                );
            }

            // Group 7: Party invite + accept + dismiss (clean session)
            let seq_pinv = c2.next_seq();
            let pinv_res = c1
                .ask_for_team_up(CHAR_2, 0)
                .and_then(|()| c2.wait_packet(seq_pinv, Duration::from_secs(3), |p| p.opcode == Some(0x39)).map(|_| ()));
            match pinv_res {
                Err(err) => {
                    ctx.fail(
                        "clans_economy_endgame::party_invite_accept_dismiss",
                        GROUP_CLAN,
                        Some("TON14/L2Solo#298"),
                        Some("party.membership_invariants"),
                        "Party invite did not emit AskForTeamUp (0x39)",
                        Some(err),
                    );
                }
                Ok(()) => {
                    let seq_acc = c1.next_seq();
                    let acc_res = c2
                        .answer_for_team_up(1)
                        .and_then(|()| c1.wait_packet(seq_acc, Duration::from_secs(3), |p| p.opcode == Some(0x3a)))
                        .and_then(|p| {
                            decode_join_party(&p.body)
                                .map_err(|e| format!("decode JoinParty: {e}"))
                        });
                    if matches!(acc_res, Ok(ref jp) if jp.response == 1) {
                        let seq_dis_c1 = c1.next_seq();
                        let seq_dis_c2 = c2.next_seq();
                        let dis_res = c1
                            .request_dismiss_party()
                            .and_then(|()| c1.wait_packet(seq_dis_c1, Duration::from_secs(3), |p| p.opcode == Some(0x50)).map(|_| ()))
                            .and_then(|()| c2.wait_packet(seq_dis_c2, Duration::from_secs(3), |p| p.opcode == Some(0x50)).map(|_| ()));
                        if dis_res.is_ok() {
                            ctx.pass(
                                "clans_economy_endgame::party_invite_accept_dismiss",
                                GROUP_CLAN,
                                "Party invite (0x39) -> JoinParty(1) -> dismiss DeleteAll (0x50) on both members confirmed",
                            );
                        } else {
                            ctx.fail(
                                "clans_economy_endgame::party_invite_accept_dismiss",
                                GROUP_CLAN,
                                Some("TON14/L2Solo#298"),
                                Some("party.membership_invariants"),
                                "Party dismiss DeleteAll (0x50) failed",
                                Some(format!("dismiss_0x50={dis_res:?}")),
                            );
                        }
                    } else {
                        ctx.fail(
                            "clans_economy_endgame::party_invite_accept_dismiss",
                            GROUP_CLAN,
                            Some("TON14/L2Solo#298"),
                            Some("party.membership_invariants"),
                            "Party accept did not return JoinParty(1)",
                            Some(format!("join_party={acc_res:?}")),
                        );
                    }
                }
            }

            // Group 7: Independent Gludio Siege Herald (12253) live dialog + clanless rejection check (NO fallback masking!)
            let herald_res = talk_to_template_at(
                &mut c1,
                GLUDIO_HERALD_ID,
                HERALD_SPOT.0,
                HERALD_SPOT.1,
                HERALD_SPOT.2,
                timeout,
            )
            .and_then(|_greeting| {
                let seq_st = c1.next_seq();
                c1.bypass("castle-siege status")?;
                let st_pkt = c1.wait_packet(seq_st, timeout, |p| p.opcode == Some(0x0f))?;
                let st_html = decode_npc_html_message(&st_pkt.body)
                    .map_err(|e| format!("decode siege status HTML: {e:?}"))?
                    .html;
                let seq_neg = c1.next_seq();
                c1.bypass("castle-siege attack")?;
                let neg_pkt = c1.wait_packet(seq_neg, timeout, |p| p.opcode == Some(0x0f))?;
                let neg_html = decode_npc_html_message(&neg_pkt.body)
                    .map_err(|e| format!("decode siege neg HTML: {e:?}"))?
                    .html;
                if !st_html.to_ascii_lowercase().contains("gludio")
                    || !(st_html.contains("Next siege:") || st_html.contains("Siege active until"))
                {
                    return Err(format!("unexpected siege status HTML: {}", truncate_chars(&st_html, 180)));
                }
                if !neg_html.contains("You must be a clan leader to register for this siege.") {
                    return Err(format!("missing clanless siege rejection HTML: {}", truncate_chars(&neg_html, 180)));
                }
                Ok(())
            });
            if herald_res.is_ok() {
                ctx.pass(
                    "clans_economy_endgame::siege_herald_clanless_rejected",
                    GROUP_CLAN,
                    "Gludio Siege Herald (12253) returned status HTML and rejected clanless registration",
                );
            } else {
                ctx.fail(
                    "clans_economy_endgame::siege_herald_clanless_rejected",
                    GROUP_CLAN,
                    None,
                    Some("siege.artifacts_and_capture"),
                    "Gludio Siege Herald (12253) status or clanless rejection check failed",
                    Some(format!("{herald_res:?}")),
                );
            }

            // Independent read-only DB check: 0 rows in castle_sieges on fresh 0-bot server
            match count_castle_sieges_ro(&db_path) {
                Ok(0) => ctx.pass(
                    "clans_economy_endgame::siege_db_clean",
                    GROUP_CLAN,
                    "castle_sieges table has 0 rows with zero-bot config (read-only verified)",
                ),
                Ok(n) => ctx.fail(
                    "clans_economy_endgame::siege_db_clean",
                    GROUP_CLAN,
                    None,
                    Some("siege.artifacts_and_capture"),
                    "Unexpected rows in castle_sieges on fresh base-game server",
                    Some(format!("rows={n}")),
                ),
                Err(e) => ctx.fail(
                    "clans_economy_endgame::siege_db_clean",
                    GROUP_CLAN,
                    None,
                    None,
                    "Failed querying castle_sieges read-only",
                    Some(e),
                ),
            }

            // Group 8: Seven Signs status packet check (0xc7): FIFO barrier sending invalid pages 0/99 immediately before page 1
            let seq_ssq = c1.next_seq();
            let ssq_pos_res = send_ssq_status(&mut c1, 0)
                .and_then(|()| send_ssq_status(&mut c1, 99))
                .and_then(|()| send_ssq_status(&mut c1, 1))
                .and_then(|()| c1.wait_packet(seq_ssq, Duration::from_secs(3), |p| p.opcode == Some(0xf5)));
            c1.pump(Duration::from_millis(80));
            let ssq_packets: Vec<(usize, Option<u8>, Option<u8>)> = c1
                .packets_from(seq_ssq)
                .filter(|p| p.opcode == Some(0xf5))
                .map(|p| (p.body.len(), p.body.get(1).copied(), p.body.get(2).copied()))
                .collect();
            match ssq_pos_res {
                Ok(_)
                    if ssq_packets.len() == 1
                        && ssq_packets[0].0 >= 3
                        && ssq_packets[0].1 == Some(1)
                        && matches!(ssq_packets[0].2, Some(0..=3)) =>
                {
                    ctx.pass(
                        "clans_economy_endgame::ssq_status_response",
                        GROUP_ENDGAME,
                        format!(
                            "RequestSsqStatus (0xc7) ignored pages 0/99 (FIFO barrier) and returned exactly 1 SSQStatus (0xf5) page=1 period={}",
                            ssq_packets[0].2.unwrap_or(0)
                        ),
                    );
                }
                Ok(_) => {
                    ctx.fail(
                        "clans_economy_endgame::ssq_status_response",
                        GROUP_ENDGAME,
                        None,
                        Some("seven_signs.cycle_periods"),
                        "RequestSsqStatus (0xc7) returned unexpected SSQStatus count or page",
                        Some(format!("ssq_packets={ssq_packets:?}")),
                    );
                }
                Err(err) => {
                    ctx.fail(
                        "clans_economy_endgame::ssq_status_response",
                        GROUP_ENDGAME,
                        None,
                        Some("seven_signs.cycle_periods"),
                        "RequestSsqStatus (0xc7, page=1) did not return SSQStatus (0xf5)",
                        Some(err),
                    );
                }
            }

            // Group 6 (isolated at the END of the session): PrivateStoreManageSell (0x73) + Quit (0x76)
            // + regression pin for real server bug TON14/L2Solo#485 (quit_sell_store never clears session.private_store = None).
            let seq_ps = c1.next_seq();
            let ps_res = send_opcode_only(&mut c1, 0x73)
                .and_then(|()| c1.wait_packet(seq_ps, Duration::from_secs(3), |p| p.opcode == Some(0x9a)).map(|_| ()));
            let quit_res = send_opcode_only(&mut c1, 0x76);
            c1.pump(Duration::from_millis(150));
            if ps_res.is_ok() && quit_res.is_ok() {
                ctx.pass(
                    "clans_economy_endgame::private_store_manage_sell",
                    GROUP_ECON,
                    "PrivateStoreManageSell (0x73) emitted PrivateStoreManageListSell (0x9a) and quit (0x76) sent",
                );
            } else {
                ctx.fail(
                    "clans_economy_endgame::private_store_manage_sell",
                    GROUP_ECON,
                    Some("TON14/L2Solo#485"),
                    None,
                    "PrivateStoreManageSell (0x73) did not emit exact opcode 0x9a or quit failed",
                    Some(format!("manage={ps_res:?} quit={quit_res:?}")),
                );
            }

            if ps_res.is_err() || quit_res.is_err() {
                ctx.fail(
                    "clans_economy_endgame::private_store_quit_unlocks_trade",
                    GROUP_ECON,
                    Some("TON14/L2Solo#485"),
                    None,
                    "Private store precondition failed before post-quit trade unlock check",
                    Some(format!("manage={ps_res:?} quit={quit_res:?}")),
                );
            } else {
                // Re-teleport c1 back to Giran rendezvous (83400, 147943, -3404) next to c2 before post-quit trade check.
                let retp_res = teleport_and_appear(&mut c1, 83_400, 147_943, -3_404, 500);
                c2.pump(Duration::from_millis(250));
                match (retp_res, trade_ids) {
                    (Err(err), _) => {
                        ctx.fail(
                            "clans_economy_endgame::private_store_quit_unlocks_trade",
                            GROUP_ECON,
                            Some("TON14/L2Solo#485"),
                            None,
                            "Failed returning c1 to Giran rendezvous for post-quit trade check",
                            Some(err),
                        );
                    }
                    (Ok(_), (Some(_id1), Some(id2))) => {
                        let seq_c1_after = c1.next_seq();
                        let seq_c2_after = c2.next_seq();
                        match c1.trade_request(id2) {
                            Err(err) => {
                                ctx.fail(
                                    "clans_economy_endgame::private_store_quit_unlocks_trade",
                                    GROUP_ECON,
                                    Some("TON14/L2Solo#485"),
                                    None,
                                    "Failed sending post-quit trade_request (0x15)",
                                    Some(err),
                                );
                            }
                            Ok(()) => {
                                let post_quit_res = c2
                                    .wait_packet(seq_c2_after, Duration::from_secs(2), |p| {
                                        p.opcode == Some(0x5e)
                                    })
                                    .map(|_| ());
                                if post_quit_res.is_ok() {
                                    let seq_c1_done = c1.next_seq();
                                    match c2.answer_trade_request(0).and_then(|()| {
                                        c1.wait_packet(seq_c1_done, Duration::from_secs(3), |p| {
                                            p.opcode == Some(0x22)
                                        })
                                        .and_then(|p| {
                                            decode_trade_done(&p.body)
                                                .map_err(|e| format!("decode TradeDone: {e}"))
                                        })
                                    }) {
                                        Ok(done) if done.result == 0 => {
                                            ctx.pass(
                                                "clans_economy_endgame::private_store_quit_unlocks_trade",
                                                GROUP_ECON,
                                                "After PrivateStoreQuitSell (0x76), player-to-player trade request succeeded and declined cleanly",
                                            );
                                        }
                                        other => {
                                            ctx.fail(
                                                "clans_economy_endgame::private_store_quit_unlocks_trade",
                                                GROUP_ECON,
                                                Some("TON14/L2Solo#485"),
                                                None,
                                                "Post-quit trade request opened but decline cleanup failed",
                                                Some(format!("{other:?}")),
                                            );
                                        }
                                    }
                                } else {
                                    // Consume the ActionFailed (0x25) emitted on c1 by the rejected trade_request so the socket stays clean.
                                    let c1_af = c1.wait_packet(
                                        seq_c1_after,
                                        Duration::from_secs(2),
                                        |p| p.opcode == Some(0x25),
                                    );
                                    ctx.fail(
                                        "clans_economy_endgame::private_store_quit_unlocks_trade",
                                        GROUP_ECON,
                                        Some("TON14/L2Solo#485"),
                                        None,
                                        "After PrivateStoreQuitSell (0x76), trade_request is permanently blocked (quit_sell_store leaves session.private_store = Some(...))",
                                        Some(format!("crates/l2-server/src/game_server/private_store.rs:284-311 & trade.rs:148-156 (c2={post_quit_res:?}, c1_0x25={})", c1_af.is_ok())),
                                    );
                                }
                            }
                        }
                    }
                    (Ok(_), (id1, id2)) => {
                        ctx.fail(
                            "clans_economy_endgame::private_store_quit_unlocks_trade",
                            GROUP_ECON,
                            Some("TON14/L2Solo#485"),
                            None,
                            "Missing actor_id() for post-quit trade unlock check",
                            Some(format!("id1={id1:?} id2={id2:?}")),
                        );
                    }
                }
            }

            let _ = c1.logout_and_close(timeout);
            let _ = c2.logout_and_close(timeout);
        }
        (Err(e), _) | (_, Err(e)) => {
            ctx.fail(
                "clans_economy_endgame::login",
                GROUP_ECON,
                None,
                None,
                "Failed logging in economy/endgame oracle clients",
                Some(e),
            );
        }
    }

    // Honest tracked gaps across Groups 6, 7, 8 (matching RULE_COVERAGE_MATRIX)
    ctx.gap(
        "clans_economy_endgame::ground_drop_lifecycle",
        GROUP_ECON,
        Some("TON14/L2Solo#485"),
        Some("drop.ground_scatter_and_instances"),
        "Ground item scatter, pickup race, and TTL decay oracle not yet verified (TON14/L2Solo#485)",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::private_store_partial_sell_revision",
        GROUP_ECON,
        Some("TON14/L2Solo#485"),
        None,
        "Private store partial-sell revision guard remains tracked in TON14/L2Solo#485",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::item_shop_numeric_audit",
        GROUP_ECON,
        Some("TON14/L2Solo#359"),
        Some("shop.price_resolution"),
        "Canonical C4 item and NPC shop numeric audit remains open (TON14/L2Solo#359)",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::shop_castle_tax",
        GROUP_ECON,
        Some("TON14/L2Solo#359"),
        Some("shop.castle_tax"),
        "Castle tax shop quote resolution remains unsupported in conformance",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::manor_order_and_trade",
        GROUP_ECON,
        None,
        Some("manor.order_and_trade"),
        "Manor crop/seed order and trade cycle lacks end-to-end live TCP oracle",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::recipe_catalog_audit",
        GROUP_ECON,
        None,
        Some("quest.recipe_field_contract"),
        "Full recipe field contract remains unsupported in conformance",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::party_lifecycle",
        GROUP_CLAN,
        Some("TON14/L2Solo#298"),
        Some("party.membership_invariants"),
        "Party loot modes and PartySpelled follow-ups remain open (TON14/L2Solo#298)",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::party_reward_scope",
        GROUP_CLAN,
        Some("TON14/L2Solo#298"),
        Some("party.reward_scope"),
        "Full party loot distribution mode matrix remains unsupported in conformance (TON14/L2Solo#298)",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::clan_level_up_cost",
        GROUP_CLAN,
        None,
        Some("clan.level_up_cost"),
        "Clan level-up cost full progression oracle remains unsupported in conformance",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::clan_hall_functions",
        GROUP_CLAN,
        Some("TON14/L2Solo#212"),
        Some("clan_hall.functions"),
        "Clan Hall upgrade fees and Bless Shield MP cost parity follow-ups remain open (TON14/L2Solo#212)",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::clan_war_lifecycle",
        GROUP_CLAN,
        None,
        Some("clan_war.period_and_cooldown"),
        "Clan war declaration, 24h expiry, and cooldown lifecycle lacks live TCP oracle",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::alliance_management",
        GROUP_CLAN,
        None,
        Some("alliance.management"),
        "Alliance creation/invite/oust/dissolve lacks live TCP oracle",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::siege_artifacts_capture",
        GROUP_CLAN,
        None,
        Some("siege.artifacts_and_capture"),
        "Full castle siege artifact capture and ownership transfer lacks live TCP oracle",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::siege_hq_and_skills",
        GROUP_CLAN,
        None,
        Some("siege.headquarters_and_siege_skills"),
        "Siege HQ placement and siege skills lack live TCP oracle",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::arena_giran_zone",
        GROUP_ENDGAME,
        None,
        Some("arena.giran_zone"),
        "Arena combat/death without EXP loss lacks full live TCP oracle",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::olympiad_competition",
        GROUP_ENDGAME,
        None,
        Some("olympiad.competition"),
        "Full Olympiad match start/combat/point settlement cannot run over unseeded TCP yet",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::olympiad_hero_status",
        GROUP_ENDGAME,
        None,
        Some("olympiad.hero_selection_and_status"),
        "Olympiad hero selection cycle lacks unseeded live TCP oracle",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::noblesse_grant_and_status",
        GROUP_ENDGAME,
        None,
        Some("noblesse.grant_and_status"),
        "Noblesse grant and status transition lacks unseeded live TCP oracle",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::seven_signs_cycle",
        GROUP_ENDGAME,
        None,
        Some("seven_signs.cycle_periods"),
        "Full Seven Signs competition/seal period cycle remains unsupported in conformance",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::seven_signs_dungeon_access",
        GROUP_ENDGAME,
        None,
        Some("seven_signs.dungeon_access"),
        "Seven Signs catacomb/necropolis access control lacks live TCP oracle",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::seven_signs_priest_blessing",
        GROUP_ENDGAME,
        None,
        Some("seven_signs.priest_blessing"),
        "Seven Signs priest blessing flow lacks live TCP oracle",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::seven_signs_record_item",
        GROUP_ENDGAME,
        None,
        Some("seven_signs.record_item"),
        "Seven Signs record item purchase/use remains unsupported in conformance",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::rift_passage_access",
        GROUP_ENDGAME,
        None,
        Some("rift.passage_access"),
        "Full multi-party Dimensional Rift entry and room progression lacks live TCP oracle",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::fishing_activity",
        GROUP_ENDGAME,
        None,
        Some("fishing.activity"),
        "Full fishing cast/combat/reel loop lacks live TCP oracle",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::grand_boss_catalog_audit",
        GROUP_ENDGAME,
        None,
        Some("npc.grand_boss_overlay"),
        "Grand boss overlay and respawn mechanics lack live TCP fight oracle",
        None,
    );
    ctx.gap(
        "clans_economy_endgame::raid_entity_balance_audit",
        GROUP_ENDGAME,
        None,
        Some("npc.raid_entity_balance"),
        "Raid entity balance remains unsupported in conformance",
        None,
    );

    let stop = harness.stop_keep_db();
    if !stop.clean || stop.first_error_line.is_some() {
        ctx.fail(
            "clans_economy_endgame::clean_shutdown",
            GROUP_ECON,
            None,
            None,
            "Server shutdown was not clean after economy/endgame oracle",
            Some(format!(
                "exit={:?} err={:?}",
                stop.exit_code, stop.first_error_line
            )),
        );
        ctx.server_log_tail = Some(harness.log_tail());
    }
    harness.shutdown();

    ctx.into_result(
        &[GROUP_ECON, GROUP_CLAN, GROUP_ENDGAME],
        u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
    )
}
