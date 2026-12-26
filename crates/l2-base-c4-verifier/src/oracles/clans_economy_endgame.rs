//! Groups 6, 7, 8 live TCP & catalog oracle:
//! - Group 6: `economy_shops_wh_trade_craft_manor`
//! - Group 7: `clans_wars_alliances_kh_sieges`
//! - Group 8: `arena_olympiad_ssq_rift_fishing_epics`
//!
//! Zero SQL outcome seeding. Opens SQLite strictly read-only.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use l2_c4_protocol::wire::{js_num_to_wire_i32, PacketWriter};
use l2_clan_core::clan_hall::{
    clan_hall_can_toggle_door, clan_hall_cancel_refund, clan_hall_function_fee,
    evaluate_clan_hall_function_set, evaluate_clan_hall_regen, evaluate_clan_hall_reserve,
};
use l2_clan_core::clan_rules_ext::{
    C4_SERVER_REDECLARE_COOLDOWN_CHECK, C4_WAR_REDECLARE_COOLDOWN_DAYS,
    C4_WAR_REDECLARE_COOLDOWN_SEC, C4_WAR_TIMEOUT_MS, C4_WAR_TIMEOUT_SEC,
    PRE_CUTOVER_JS_AUTO_EXPIRY,
};
use l2_clan_core::lifecycle::{
    check_clan_level_up, clan_war_relation_bits, evaluate_alliance_cooldowns,
    evaluate_alliance_formation, ALLIANCE_CREATE_AFTER_DISSOLVE_DAYS,
    ALLIANCE_CREATION_MIN_CLAN_LEVEL, ALLIANCE_OUST_DISMISS_PENALTY_HOURS, MAX_ALLIANCE_CLANS,
};
use l2_cold_world_core::rewards::{
    drop_instance_plan, scatter_drop_point, should_roll_corpse_rewards, DropScatterOrder,
};
use l2_hot_world_core::npc_ai::{is_raid_weakened_field, weaken_raid_stat};
use l2_items_core::enchant_rules::valid_enchant_target;
use l2_items_core::extractable_items::{parse_extractable_csv, roll_products, ExtractableItemAmount, ExtractableProductGroup};
use l2_items_core::fishing::{
    fishing_rod_grade, is_fisherman_npc, try_charge_fishing_shot, FishingGrade,
    FISHING_SHOT_SKILL_IDS,
};
use l2_items_core::npc_shop_buy_lists::fetch_for_npc;
use l2_items_core::recipe_items::parse_recipes_csv;
use l2_items_core::shop_rules::{resolve_npc_price, resolve_shop_base_price, scale_npc_price};
use l2_party_core::command_channel::cc_reward_scope;
use l2_party_core::roster::{
    evaluate_party_accept, evaluate_party_invite, is_party_invite_expired, party_chat_delivery,
    DismissOutcome, LeaveOutcome, OustOutcome, PartyRoster,
};
use l2_party_core::shares::{
    bonus_index, low_level_count, party_bonus_for_levels, PARTY_QUEST_MAX_HEIGHT_DIFFERENCE,
    PARTY_QUEST_RADIUS, PARTY_REWARD_RADIUS,
};
use l2_siege_core::manor::{
    evaluate_manor_reserve, evaluate_manor_settlement, evaluate_manor_tick, evaluate_manor_trade,
    evaluate_manor_turnover, is_manor_config_window_open, ManorTradeInput,
    MANOR_CROSS_TERRITORY_FEE_PCT, MANOR_MATURE_TRANSFER_PCT,
};
use l2_siege_core::olympiad::{
    activate_hero_at_monument, award_hero_standby, evaluate_noblesse_grant,
    hero_candidate_eligible, hero_status_at_cycle_boundary, hero_weapon_item_flags,
    impound_hero_weapon, is_hero_weapon_id, noblesse_available_on_class, noblesse_eligible,
    olympiad_eligible, olympiad_hero_standby_bonus, olympiad_point_exchange,
    olympiad_point_transfer, olympiad_points_at_day, olympiad_window_open,
    reset_olympiad_season_row, select_hero_for_class, HeroStatus, NoblesseParams, OlympiadEntry,
    OlympiadParams, HERO_WEAPON_ITEM_FLAGS, OLYMPIAD_EXCHANGE_CAP_POINTS,
    OLYMPIAD_EXCHANGE_THRESHOLD, OLYMPIAD_GATE_PASSES_PER_POINT,
    OLYMPIAD_HERO_STANDBY_BONUS_POINTS, OLYMPIAD_INITIAL_POINTS, OLYMPIAD_MATCH_SECONDS,
    OLYMPIAD_MAX_MATCH_MINUTES, OLYMPIAD_PREP_SECONDS, OLYMPIAD_PRE_NOTICE_SECONDS,
};
use l2_siege_core::rift::DIMENSION_FRAGMENT_ID;
use l2_siege_core::rules::{
    check_hq_placement, check_seal_of_ruler, classify_siege_skill, evaluate_artifact_capture,
};
use l2_siege_core::seven_signs::{
    check_diamond_conservation, check_diamond_exchange, check_dungeon_access, check_record_buy,
    check_record_use, evaluate_ssq_priest_blessing, monday_start_utc, pause_ms, week_ms,
    FestivalRecord, SevenSignsCycleState, SsqPlayerRecord, DIAMOND_EXCHANGE_NPCS,
    RECORD_OF_SEVEN_SIGNS, SSQ_BLESSING_LOSER_FIGHTER, SSQ_BLESSING_LOSER_MAGE,
    SSQ_BLESSING_WINNER_FIGHTER, SSQ_BLESSING_WINNER_MAGE, SSQ_PRIEST_BLESSING_DURATION_MS,
    SSQ_PRIEST_BLESSING_RADIUS,
};
use l2_siege_core::tax::{
    display_price, display_price_at_rate, distribute_tax, purchase_charge, quote_changed,
    residence_reporter_split, shop_tax_quote, tax_limit_pct, tax_quote, CastleFinance,
};
use l2_world_data::spawn::{compute_grand_boss_respawn_delay_ms, grand_boss_respawn_hours};
use l2_world_data::zones::{
    is_in_giran_arena, GIRAN_ARENA_BOUNDS, GIRAN_ARENA_MANAGER_SPAWN_GROUP,
};
use serde_json::Value;

use crate::oracles::parity_helpers::{
    admin_change_class, admin_full_buff, admin_give_adena as ph_admin_give_adena,
    admin_shop_buy as ph_admin_shop_buy,
    admin_set_level, admin_teleport_and_appear, latest_user_info_for, login_or_create_char,
    read_char_ro,
};
use crate::oracles::{
    layer1_server_uses_crate_symbols, open_db_readonly, oracle_base_ini_content, oracle_env,
    OracleConfig, OracleCtx, OracleModuleResult,
};
use crate::server_harness::{HarnessOptions, ServerHarness};
use crate::smokes::{
    dist_2d, ensure_char, kill_mob, login_and_read, select_target, wait_for_mob,
};
use crate::wire_client::{
    decode_abnormal_status_entries, decode_ally_crest, decode_ask_for_team_up,
    decode_ask_join_ally, decode_delete_object_id, decode_die, decode_door_info,
    decode_door_status_update, decode_items_list, decode_join_party, decode_npc_html_message,
    decode_npc_info_header, decode_party_small_window_add, decode_party_small_window_all,
    decode_party_small_window_delete, decode_party_spelled, decode_private_store_list_buy,
    decode_private_store_list_sell, decode_relation_changed, decode_send_trade_request,
    decode_skills_list, decode_spawn_item, decode_speak, decode_status_update,
    decode_system_message, decode_teleport_to_location, decode_trade_done, decode_trade_start,
    decode_user_info, decode_warehouse_list, C4WireClient, SysMsgParam,
};

fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

const PHASE1_STATIC_CHECKS: &[&str] = &[
    "clans_economy_endgame::recipe_catalog_present",
    "clans_economy_endgame::clan_hall_catalog_present",
    "clans_economy_endgame::grand_boss_catalog_audit",
    "clans_economy_endgame::item_shop_numeric_audit",
];

fn matches_only_phase1_checks(config: &OracleConfig) -> bool {
    let Some(needle) = config.check_filter.as_deref() else {
        return false;
    };
    let matched = crate::oracles::matching_checks_in_module(
        crate::cli::OracleModuleName::ClansEconomyEndgame,
        needle,
    );
    !matched.is_empty() && matched.iter().all(|id| PHASE1_STATIC_CHECKS.contains(id))
}

fn is_fail_only_harness_guard(id: &str) -> bool {
    crate::c4_map::FAIL_ONLY_HARNESS_GUARD_IDS.contains(&id)
}

fn finalize_result(
    mut ctx: OracleCtx,
    config: &OracleConfig,
    aborted_check: Option<&str>,
    start: Instant,
) -> OracleModuleResult {
    if let Some(needle) = config.check_filter.as_deref() {
        let expected = crate::oracles::matching_checks_in_module(
            crate::cli::OracleModuleName::ClansEconomyEndgame,
            needle,
        );
        let seen: HashSet<String> = ctx.checks.iter().map(|c| c.id.clone()).collect();
        for exp_id in expected {
            if !seen.contains(exp_id) {
                ctx.fail(
                    exp_id,
                    GROUP_ECON,
                    None,
                    None,
                    format!("Matched check '{exp_id}' did not execute under --check '{needle}'"),
                    Some("oracle aborted early before reaching this check".to_string()),
                );
            }
        }
        ctx.checks.retain(|c| {
            config.matches_check(&c.id)
                || (c.status == crate::oracles::OracleStatus::Fail
                    && (is_fail_only_harness_guard(&c.id)
                        || aborted_check == Some(c.id.as_str())))
        });
    }
    ctx.into_result(
        &[GROUP_ECON, GROUP_CLAN, GROUP_ENDGAME],
        u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
    )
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
const GIRAN_GROCERY_HELVETIA_ID: i32 = 7081;
const GIRAN_GROCERY_SPOT: (i32, i32, i32) = (80_518, 147_922, -3_506);
const GODDARD_MANOR_MANAGER_ID: i32 = 8402;
const GODDARD_MANOR_SPOT: (i32, i32, i32) = (145_704, -57_104, -2_976);
const TI_GRAND_MASTER_BITZ_ID: i32 = 7026;
const TI_GRAND_MASTER_SPOT: (i32, i32, i32) = (-83_326, 242_964, -3_718);
const GIRAN_AUCTIONEER_ID: i32 = 7767;
const GIRAN_AUCTIONEER_SPOT: (i32, i32, i32) = (81_424, 149_728, -3_464);
const GIRAN_ARENA_MANAGER_ID: i32 = 8225;
const GIRAN_ARENA_MANAGER_SPOT: (i32, i32, i32) = (73_579, 142_709, -3_768);
const GODDARD_OLYMPIAD_MANAGER_ID: i32 = 8688;
const GODDARD_OLYMPIAD_MANAGER_SPOT: (i32, i32, i32) = (147_472, -55_232, -2_728);
const GODDARD_MONUMENT_HEROES_ID: i32 = 8690;
const GODDARD_MONUMENT_HEROES_SPOT: (i32, i32, i32) = (147_408, -55_232, -2_728);
const GODDARD_PRIEST_DAWN_ID: i32 = 8692;
const GODDARD_PRIEST_DAWN_SPOT: (i32, i32, i32) = (148_256, -55_504, -2_776);
const GODDARD_FISHERMAN_KLAUS_ID: i32 = 8579;
const GODDARD_FISHERMAN_KLAUS_SPOT: (i32, i32, i32) = (149_278, -57_653, -2_968);
const WATER_HARBOR_SPOT: (i32, i32, i32) = (-82_000, 248_000, -3_850);
const DIMENSION_KEEPER_ID: i32 = 8495;
const DIMENSION_KEEPER_SPOT: (i32, i32, i32) = (43_050, 143_869, -5_383);
const RIFT_POST_RECRUIT_ID: i32 = 8488;
const RIFT_POST_RECRUIT_SPOT: (i32, i32, i32) = (-114_224, -181_504, -6_752);
const RAID_BAL_ACCOUNT: &str = "headless_3";
const RAID_BAL_CHAR: &str = "HeadlessChar3";
const RAID_WIZ_1_ACCOUNT: &str = "headless_4";
const RAID_WIZ_1_CHAR: &str = "HeadlessChar4";
const RAID_WIZ_2_ACCOUNT: &str = "headless_5";
const RAID_WIZ_2_CHAR: &str = "HeadlessChar5";
const ARENA_KILLER_ACCOUNT: &str = "headless_6";
const ARENA_KILLER_CHAR: &str = "HeadlessChar6";
const ARENA_VICTIM_ACCOUNT: &str = "headless_7";
const ARENA_VICTIM_CHAR: &str = "HeadlessChar7";

const RAID_KUTUS_ID: i32 = 10_001;
const RAID_KUTUS_MINION_GUARD_ID: i32 = 10_002;
const RAID_PAN_DRYAD_ID: i32 = 10_019;

const HUMAN_MYSTIC_CLASS_ID: i32 = 10;
const HUMAN_WIZARD_CLASS_ID: i32 = 11;
const GHOST_STAFF_ID: i32 = 188;
const BLESSED_SPIRITSHOT_D_ID: i32 = 3948;
const RAID_WIZARD_SPELLS: &[i32] = &[1172, 1274, 1220]; // Aura Burn, Energy Bolt, Blaze
const RAID_CURSE_SKILL_IDS: &[i32] = &[4515, 4215]; // Raid Curse (silence/petrify)

const ARENA_PK_SPOTS: &[(&str, (i32, i32, i32), (i32, i32, i32))] = &[
    ("giran_arena", (73_000, 142_760, -3_768), (73_890, 142_656, -3_778)),
    ("gludin_arena", (-88_000, 142_000, -3_640), (-86_800, 142_500, -3_640)),
    ("monster_derby", (12_661, 183_400, -3_560), (14_500, 183_400, -3_560)),
    ("colosseum_1", (149_460, 46_725, -3_413), (146_900, 46_725, -3_413)),
];
const GIRAN_RENDEZVOUS: (i32, i32, i32) = (83_400, 147_943, -3_404);
const GREMLIN_TEMPLATE_ID: i32 = 5198;
const SOULSHOT_NG_ID: i32 = 1835;
const ADENA_ITEM_ID: i32 = 57;
const ENCHANT_RESULT_SUCCESS: i32 = 0;
const ENCHANT_RESULT_CANCEL_OR_FAIL: i32 = 2;
const SWORD_OF_REVOLUTION_ID: i32 = 129;
const ENCHANT_WEAPON_D_ID: i32 = 955;
const TEST_CLAN_1: &str = "HeadlessClan1";
const TEST_CLAN_2: &str = "HeadlessClan2";
const TEST_ALLY_1: &str = "HeadlessAlly1";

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

fn decode_private_store_list_sell_qty(body: &[u8], expected_obj_id: i32) -> Result<Option<u32>, String> {
    if body.len() < 17 || body[0] != 0x9b {
        return Err(format!("invalid PrivateStoreListSell (0x9b) len={}", body.len()));
    }
    let count = i32::from_le_bytes([body[13], body[14], body[15], body[16]]);
    let count_u = usize::try_from(count)
        .map_err(|_| format!("negative PrivateStoreListSell count: {count}"))?;
    let need = count_u
        .checked_mul(34)
        .and_then(|n| 17usize.checked_add(n))
        .ok_or_else(|| format!("PrivateStoreListSell overflow for count={count_u}"))?;
    if need > body.len() {
        return Err(format!("truncated PrivateStoreListSell: need {need} got {}", body.len()));
    }
    for i in 0..count_u {
        let off = 17 + i * 34;
        // encode_private_store_list_sell row layout: [class2, object_id, self_id, qty, ...]
        let oid = i32::from_le_bytes([body[off + 4], body[off + 5], body[off + 6], body[off + 7]]);
        if oid == expected_obj_id {
            let qty = u32::from_le_bytes([body[off + 12], body[off + 13], body[off + 14], body[off + 15]]);
            return Ok(Some(qty));
        }
    }
    Ok(None)
}

fn decode_purchase_list_entries(body: &[u8]) -> Result<(i32, Vec<(i32, i64)>), String> {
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
    let mut entries = Vec::with_capacity(count);
    for i in 0..count {
        let off = 11 + i * 32;
        let self_id = i32::from_le_bytes([body[off + 6], body[off + 7], body[off + 8], body[off + 9]]);
        let price = i64::from(u32::from_le_bytes([
            body[off + 28],
            body[off + 29],
            body[off + 30],
            body[off + 31],
        ]));
        entries.push((self_id, price));
    }
    Ok((list_id, entries))
}

fn decode_purchase_list_ids(body: &[u8]) -> Result<(i32, Vec<i32>), String> {
    let (list_id, entries) = decode_purchase_list_entries(body)?;
    Ok((list_id, entries.into_iter().map(|(id, _)| id).collect()))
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

fn teleport_and_appear(
    client: &mut C4WireClient,
    x: i32,
    y: i32,
    z: i32,
    timeout: Duration,
) -> Result<u64, String> {
    let actor_id = client
        .actor_id()
        .ok_or_else(|| "missing actor_id() before teleport".to_string())?;
    let seq = client.next_seq();
    client.bypass(&format!("admin-teleport {x} {y} {z}"))?;
    let tp_pkt = client.wait_packet(seq, timeout, |p| {
        p.opcode == Some(0x28)
            && decode_teleport_to_location(&p.body).is_ok_and(|tp| tp.target_id == actor_id)
    })?;
    let tp = decode_teleport_to_location(&tp_pkt.body)
        .map_err(|e| format!("decode TeleportToLocation (0x28): {e:?}"))?;
    if dist_2d(tp.x, tp.y, x, y) > 50.0 {
        return Err(format!(
            "teleport destination mismatch: got ({},{},{}) expected ({x},{y},{z})",
            tp.x, tp.y, tp.z
        ));
    }
    client.pump(Duration::from_millis(450));
    Ok(tp_pkt.seq.saturating_add(1))
}

fn read_json_file(path: &Path) -> Result<Value, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
    serde_json::from_str(&raw).map_err(|e| format!("Failed parsing {}: {e}", path.display()))
}

fn rule_vectors(doc: &Value, rule_id: &str) -> Result<Vec<Value>, String> {
    let arr = doc
        .get("vectors")
        .and_then(Value::as_array)
        .ok_or_else(|| "vector doc missing 'vectors' array".to_string())?;
    Ok(arr
        .iter()
        .filter(|v| v.get("ruleId").and_then(Value::as_str) == Some(rule_id))
        .cloned()
        .collect())
}

fn query_item_amount_ro(db_path: &Path, char_name: &str, self_id: i32) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    let char_id: i64 = conn
        .query_row(
            "SELECT id FROM characters WHERE name = ?1",
            rusqlite::params![char_name],
            |r| r.get(0),
        )
        .map_err(|e| format!("read-only lookup char '{char_name}': {e}"))?;
    let total: Option<i64> = conn
        .query_row(
            "SELECT SUM(amount) FROM items WHERE characterId = ?1 AND selfId = ?2",
            rusqlite::params![char_id, self_id],
            |r| r.get(0),
        )
        .map_err(|e| format!("read-only sum item selfId={self_id}: {e}"))?;
    Ok(total.unwrap_or(0))
}

fn query_account_wh_items_ro(
    db_path: &Path,
    account_name: &str,
) -> Result<Vec<(i64, i32, i64)>, String> {
    let conn = open_db_readonly(db_path)?;
    let mut stmt = conn
        .prepare(
            "SELECT id, selfId, amount FROM account_warehouse_items \
             WHERE accountName = ?1 COLLATE NOCASE ORDER BY id",
        )
        .map_err(|e| format!("prepare account_warehouse_items lookup: {e}"))?;
    let rows = stmt
        .query_map(rusqlite::params![account_name], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i32>(1)?, r.get::<_, i64>(2)?))
        })
        .map_err(|e| format!("query account_warehouse_items: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("collect account_warehouse_items: {e}"))?;
    Ok(rows)
}

fn query_account_wh_item_sum_ro(
    db_path: &Path,
    account_name: &str,
    self_id: i32,
) -> Result<i64, String> {
    let rows = query_account_wh_items_ro(db_path, account_name)?;
    Ok(rows
        .into_iter()
        .filter(|&(_, sid, _)| sid == self_id)
        .map(|(_, _, amt)| amt)
        .sum())
}

fn query_equipped_item_obj_id_ro(db_path: &Path, char_name: &str) -> Result<Option<i32>, String> {
    let conn = open_db_readonly(db_path)?;
    let char_id: i64 = conn
        .query_row(
            "SELECT id FROM characters WHERE name = ?1",
            rusqlite::params![char_name],
            |r| r.get(0),
        )
        .map_err(|e| format!("read-only lookup char '{char_name}': {e}"))?;
    let res = conn.query_row(
        "SELECT id FROM items WHERE characterId = ?1 AND equipped != 0 ORDER BY id LIMIT 1",
        rusqlite::params![char_id],
        |r| r.get::<_, i64>(0),
    );
    match res {
        Ok(id) => i32::try_from(id)
            .map(Some)
            .map_err(|_| format!("equipped item id overflow: {id}")),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("read-only equipped item lookup: {e}")),
    }
}

fn query_unequipped_item_obj_id_ro(
    db_path: &Path,
    char_name: &str,
    self_id: i32,
) -> Result<i32, String> {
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
            "SELECT id FROM items WHERE characterId = ?1 AND selfId = ?2 AND equipped = 0 \
             ORDER BY amount DESC, id DESC LIMIT 1",
            rusqlite::params![char_id, self_id],
            |r| r.get(0),
        )
        .map_err(|e| format!("read-only lookup unequipped item selfId={self_id}: {e}"))?;
    i32::try_from(item_id).map_err(|_| format!("item object id overflow: {item_id}"))
}

fn drain_trailing_packets(client: &mut C4WireClient) {
    client.pump(Duration::from_millis(120));
}

fn relog_oracle_client(
    slot: &mut Option<C4WireClient>,
    game_port: u16,
    account: &str,
    timeout: Duration,
) -> Result<(), String> {
    let old = slot
        .take()
        .ok_or_else(|| format!("missing client slot for relog of {account}"))?;
    old.logout_and_close_ack(timeout)?;
    let (mut fresh, _) = login_and_read(game_port, account, true, 300, timeout)?;
    fresh.say(".admin", 0, None)?;
    fresh.pump(Duration::from_millis(150));
    *slot = Some(fresh);
    Ok(())
}

fn query_clan_row_ro(db_path: &Path, clan_name: &str) -> Result<Option<(i64, i64, i64)>, String> {
    let conn = open_db_readonly(db_path)?;
    let res = conn.query_row(
        "SELECT id, level, allyId FROM clans WHERE name = ?1",
        rusqlite::params![clan_name],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    );
    match res {
        Ok(row) => Ok(Some(row)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("read-only lookup clan '{clan_name}': {e}")),
    }
}

fn count_clan_wars_ro(db_path: &Path, attacker_clan_id: i64, defender_clan_id: i64) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COUNT(*) FROM clan_wars WHERE attackerClanId = ?1 AND defenderClanId = ?2",
        rusqlite::params![attacker_clan_id, defender_clan_id],
        |r| r.get(0),
    )
    .map_err(|e| format!("read-only count clan_wars: {e}"))
}

fn query_clan_war_started_at_ro(
    db_path: &Path,
    attacker_clan_id: i64,
    defender_clan_id: i64,
) -> Result<Option<i64>, String> {
    let conn = open_db_readonly(db_path)?;
    match conn.query_row(
        "SELECT startedAt FROM clan_wars WHERE attackerClanId = ?1 AND defenderClanId = ?2",
        rusqlite::params![attacker_clan_id, defender_clan_id],
        |r| r.get(0),
    ) {
        Ok(v) => Ok(Some(v)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("read-only query clan_wars.startedAt: {e}")),
    }
}

fn read_char_exp_sp_ro(db_path: &Path, char_name: &str) -> Result<(i64, i64), String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT exp, sp FROM characters WHERE name = ?1",
        rusqlite::params![char_name],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .map_err(|e| format!("read-only exp/sp '{char_name}': {e}"))
}

fn read_char_level_mp_ro(db_path: &Path, char_name: &str) -> Result<(i64, f64, f64), String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT level, mp, maxMp FROM characters WHERE name = ?1",
        rusqlite::params![char_name],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .map_err(|e| format!("read-only level/mp/maxMp '{char_name}': {e}"))
}

fn count_char_recipes_ro(db_path: &Path, char_name: &str) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COUNT(*) FROM character_recipes cr          JOIN characters c ON c.id = cr.characterId          WHERE c.name = ?1",
        rusqlite::params![char_name],
        |r| r.get(0),
    )
    .map_err(|e| format!("read-only count character_recipes '{char_name}': {e}"))
}

fn send_recipe_item_make_info(client: &mut C4WireClient, recipe_id: i32) -> Result<(), String> {
    let mut raw = Vec::with_capacity(5);
    raw.push(0xae);
    raw.extend_from_slice(&recipe_id.to_le_bytes());
    client.send_raw(&raw)
}

fn send_recipe_item_make_self(client: &mut C4WireClient, recipe_id: i32) -> Result<(), String> {
    let mut raw = Vec::with_capacity(5);
    raw.push(0xaf);
    raw.extend_from_slice(&recipe_id.to_le_bytes());
    client.send_raw(&raw)
}

fn is_ex_fishing_start(body: &[u8]) -> bool {
    body.len() >= 3 && body[0] == 0xfe && u16::from_le_bytes([body[1], body[2]]) == 0x13
}

fn assert_fishing_skill_rejected(
    client: &mut C4WireClient,
    skill_id: i32,
    expected_msg: &str,
    label: &str,
) -> Result<(), String> {
    drain_trailing_packets(client);
    let seq = client.next_seq();
    client.skill_use(skill_id, false, false)?;
    client
        .wait_packet(seq, Duration::from_secs(3), |p| p.opcode == Some(0x25))
        .map_err(|e| format!("{label}: expected ActionFailed(0x25): {e}"))?;
    client.pump(Duration::from_millis(120));
    let saw_ex_start = client.packets_from(seq).any(|p| is_ex_fishing_start(&p.body));
    if saw_ex_start {
        return Err(format!("{label}: unexpectedly emitted ExFishingStart(0xfe:0x13)"));
    }
    let saw_msg = client.packets_from(seq).any(|p| {
        p.opcode == Some(0x4a)
            && decode_speak(&p.body).is_ok_and(|s| s.text.contains(expected_msg))
    });
    if !saw_msg {
        let texts: Vec<String> = client
            .packets_from(seq)
            .filter(|p| p.opcode == Some(0x4a))
            .map(|p| match decode_speak(&p.body) {
                Ok(sp) => format!("{:?}", sp.text),
                Err(e) => format!("<decode err {e:?}>"),
            })
            .collect();
        let ops: Vec<(u64, Option<u8>, usize)> = client.packets_from(seq.saturating_sub(8)).map(|p| (p.seq, p.opcode, p.body.len())).collect();
        return Err(format!(
            "{label}: missing Speak(0x4a) containing '{expected_msg}' (seq={seq}, recent={ops:?}, speak={texts:?})"
        ));
    }
    Ok(())
}

fn collect_data_item_self_ids(data_dir: &Path) -> Result<HashSet<u32>, String> {
    let mut ids = HashSet::new();
    for sub in ["Armors", "Others", "Weapons"] {
        let dir = data_dir.join("Items").join(sub);
        let entries = fs::read_dir(&dir)
            .map_err(|e| format!("read_dir {}: {e}", dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("read_dir entry {}: {e}", dir.display()))?;
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if name.starts_with('.') || !name.ends_with(".json") {
                continue;
            }
            let raw = fs::read_to_string(&path)
                .map_err(|e| format!("read {}: {e}", path.display()))?;
            let val: Value = serde_json::from_str(&raw)
                .map_err(|e| format!("parse {}: {e}", path.display()))?;
            let Some(arr) = val.as_array() else {
                return Err(format!("expected JSON array in {}", path.display()));
            };
            for obj in arr {
                let raw_id = obj
                    .get("selfId")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| format!("missing u64 selfId in {}", path.display()))?;
                let id = u32::try_from(raw_id)
                    .map_err(|_| format!("selfId overflow in {}: {raw_id}", path.display()))?;
                ids.insert(id);
            }
        }
    }
    Ok(ids)
}

fn audit_recipe_catalog_present(config: &OracleConfig) -> Result<String, String> {
    let recipe_path = config.data_dir.join("Recipes").join("recipes.csv");
    let raw = fs::read_to_string(&recipe_path)
        .map_err(|e| format!("Failed reading data/Recipes/recipes.csv: {e}"))?;
    let non_empty_lines = raw.lines().filter(|l| !l.trim().is_empty()).count();
    let recipes = parse_recipes_csv(&raw);
    if recipes.len() != non_empty_lines || recipes.len() != 782 {
        return Err(format!(
            "recipes.csv parse mismatch: parsed={} non_empty={non_empty_lines} (want 782)",
            recipes.len()
        ));
    }
    let item_ids = collect_data_item_self_ids(&config.data_dir)?;
    let mut dwarven = 0usize;
    let mut common = 0usize;
    let mut seen_rids = HashSet::with_capacity(recipes.len());
    let mut scroll_to_rids: HashMap<i32, Vec<i32>> = HashMap::new();
    let mut missing_refs = Vec::new();
    for rec in &recipes {
        match rec.recipe_type {
            "dwarven" => dwarven += 1,
            "common" => common += 1,
            other => return Err(format!("recipe {} unexpected type '{other}'", rec.recipe_id)),
        }
        if rec.recipe_id <= 0 || !seen_rids.insert(rec.recipe_id) {
            return Err(format!("invalid or duplicate recipe_id={}", rec.recipe_id));
        }
        if rec.recipe_item_id <= 0
            || rec.product_id <= 0
            || rec.product_count <= 0
            || rec.level < 1
            || rec.mp_cost < 0
            || !(1..=100).contains(&rec.success_rate)
            || rec.materials.is_empty()
        {
            return Err(format!(
                "recipe {} invalid core fields (scroll={} prod={} cnt={} lv={} mp={} rate={} mats={})",
                rec.recipe_id,
                rec.recipe_item_id,
                rec.product_id,
                rec.product_count,
                rec.level,
                rec.mp_cost,
                rec.success_rate,
                rec.materials.len()
            ));
        }
        scroll_to_rids
            .entry(rec.recipe_item_id)
            .or_default()
            .push(rec.recipe_id);
        for &ref_id in [rec.recipe_item_id, rec.product_id]
            .iter()
            .chain(rec.materials.iter().map(|m| &m.self_id))
            .chain(rec.npc_fee.iter().map(|m| &m.self_id))
        {
            let Ok(id_u32) = u32::try_from(ref_id) else {
                missing_refs.push((rec.recipe_id, ref_id));
                continue;
            };
            if ref_id <= 0 || !item_ids.contains(&id_u32) {
                missing_refs.push((rec.recipe_id, ref_id));
            }
        }
    }
    if dwarven != 681 || common != 101 {
        return Err(format!("recipes.csv split mismatch: dwarven={dwarven} common={common} (want 681/101)"));
    }
    let mut dup_scrolls: Vec<(i32, Vec<i32>)> = scroll_to_rids
        .into_iter()
        .filter_map(|(sid, mut rids)| {
            if rids.len() > 1 {
                rids.sort_unstable();
                Some((sid, rids))
            } else {
                None
            }
        })
        .collect();
    dup_scrolls.sort_unstable();
    if dup_scrolls != vec![(5008, vec![138, 436])] {
        return Err(format!("unexpected duplicate recipe scroll map: {dup_scrolls:?}"));
    }
    if !missing_refs.is_empty() {
        return Err(format!(
            "recipes.csv has {} unresolved item refs (sample={:?})",
            missing_refs.len(),
            &missing_refs[..missing_refs.len().min(10)]
        ));
    }
    let syms = [
        "parse_recipes_csv",
        "evaluate_recipe_scroll_learn",
        "build_material_plan",
        "check_craft_limits",
        "evaluate_craft_success_roll",
    ];
    let wired = layer1_server_uses_crate_symbols(&config.repo_root, "l2_items_core", &syms)?;
    if wired.len() != syms.len() {
        return Err(format!(
            "missing Layer-1 l2_items_core recipe kernels: found={wired:?} expected={syms:?}"
        ));
    }
    Ok(format!(
        "recipes.csv parsed {}/782 rows (dwarven={dwarven}, common={common}, dup_scroll=5008->[138,436]); 0 unresolved item refs across {} data/Items templates; wired={}/{} kernels",
        recipes.len(),
        item_ids.len(),
        wired.len(),
        syms.len()
    ))
}

fn count_manor_rows_ro(db_path: &Path, table: &str, castle_id: i64) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    let sql = match table {
        "castle_manor_production" => {
            "SELECT COUNT(*) FROM castle_manor_production WHERE castleId = ?1 AND period = 0"
        }
        "castle_manor_procure" => {
            "SELECT COUNT(*) FROM castle_manor_procure WHERE castleId = ?1 AND period = 0"
        }
        other => return Err(format!("disallowed manor table name: {other}")),
    };
    conn.query_row(sql, rusqlite::params![castle_id], |r| r.get(0))
        .map_err(|e| format!("read-only count {table}: {e}"))
}

fn count_clan_hall_bids_ro(db_path: &Path, hall_id: i64) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COUNT(*) FROM clan_hall_bids WHERE hallId = ?1",
        rusqlite::params![hall_id],
        |r| r.get(0),
    )
    .map_err(|e| format!("read-only count clan_hall_bids: {e}"))
}

fn admin_give_adena(client: &mut C4WireClient, target_name: &str, amount: i64, timeout: Duration) -> Result<(), String> {
    let seq = client.next_seq();
    client.bypass(&format!("admin-give-adena {target_name} {amount}"))?;
    client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("admin-give-adena '{target_name}' {amount} wait 0x1b: {e}"))?;
    Ok(())
}

fn audit_arena_giran_zone_vectors(vectors_dir: &Path) -> Result<usize, String> {
    let doc = read_json_file(&vectors_dir.join("arena-duel.json"))?;
    let vecs = rule_vectors(&doc, "arena.giran_zone")?;
    let mut exec_n = 0usize;
    for v in &vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if id == "arena-data-audit" {
            let bounds = exp.get("bounds").ok_or_else(|| format!("{id}: missing expected.bounds"))?;
            let b = GIRAN_ARENA_BOUNDS;
            if bounds.get("minX").and_then(Value::as_i64) != Some(i64::from(b.min_x))
                || bounds.get("maxX").and_then(Value::as_i64) != Some(i64::from(b.max_x))
                || bounds.get("minY").and_then(Value::as_i64) != Some(i64::from(b.min_y))
                || bounds.get("maxY").and_then(Value::as_i64) != Some(i64::from(b.max_y))
                || bounds.get("minZ").and_then(Value::as_i64) != Some(i64::from(b.min_z))
                || bounds.get("maxZ").and_then(Value::as_i64) != Some(i64::from(b.max_z))
            {
                return Err(format!("{id}: arena bounds mismatch: {bounds}"));
            }
            let restart = exp.get("restart").ok_or_else(|| format!("{id}: missing expected.restart"))?;
            let rx = restart.get("locX").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing restart.locX"))?;
            let ry = restart.get("locY").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing restart.locY"))?;
            let rz = restart.get("locZ").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing restart.locZ"))?;
            if (rx, ry, rz) != (73_890, 142_656, -3_778) || is_in_giran_arena(rx as f64, ry as f64, rz as f64) {
                return Err(format!("{id}: restart point mismatch or inside arena: {restart}"));
            }
            let spawn_group = exp.get("managerSpawnGroup").and_then(Value::as_str);
            if spawn_group != Some(GIRAN_ARENA_MANAGER_SPAWN_GROUP) {
                return Err(format!("{id}: managerSpawnGroup={spawn_group:?} != {GIRAN_ARENA_MANAGER_SPAWN_GROUP}"));
            }
            let lisvus_zones: Vec<i64> = exp
                .get("lisvusArenaZones")
                .and_then(Value::as_array)
                .ok_or_else(|| format!("{id}: missing expected.lisvusArenaZones"))?
                .iter()
                .map(|z| z.as_i64().ok_or_else(|| format!("{id}: bad lisvusArenaZones entry {z}")))
                .collect::<Result<_, _>>()?;
            if lisvus_zones != [11_010, 11_011, 11_012, 11_013] {
                return Err(format!("{id}: lisvusArenaZones={lisvus_zones:?} mismatch"));
            }
            let npc_id = exp.get("managerNpcSelfId").and_then(Value::as_i64);
            if npc_id != Some(i64::from(GIRAN_ARENA_MANAGER_ID)) {
                return Err(format!("{id}: managerNpcSelfId={npc_id:?} != {GIRAN_ARENA_MANAGER_ID}"));
            }
            let npc_pos = exp.get("npc").ok_or_else(|| format!("{id}: missing expected.npc"))?;
            if npc_pos.get("locX").and_then(Value::as_i64) != Some(i64::from(GIRAN_ARENA_MANAGER_SPOT.0))
                || npc_pos.get("locY").and_then(Value::as_i64) != Some(i64::from(GIRAN_ARENA_MANAGER_SPOT.1))
                || npc_pos.get("locZ").and_then(Value::as_i64) != Some(i64::from(GIRAN_ARENA_MANAGER_SPOT.2))
            {
                return Err(format!("{id}: manager coords mismatch: {npc_pos}"));
            }
            exec_n += 1;
            continue;
        }
        let x = match inp.get("x") {
            Some(Value::Null) => f64::NAN,
            Some(Value::String(s)) if s == "NaN" => f64::NAN,
            Some(v) => v.as_f64().ok_or_else(|| format!("{id}: bad x"))?,
            None => return Err(format!("{id}: missing x")),
        };
        let y = inp.get("y").and_then(Value::as_f64).ok_or_else(|| format!("{id}: bad y"))?;
        let z = inp.get("z").and_then(Value::as_f64).ok_or_else(|| format!("{id}: bad z"))?;
        let got = is_in_giran_arena(x, y, z);
        let want = exp
            .get("inside")
            .and_then(Value::as_bool)
            .ok_or_else(|| format!("{id}: missing expected.inside"))?;
        if got != want {
            return Err(format!("{id}: is_in_giran_arena({x},{y},{z})={got} != {want}"));
        }
        exec_n += 1;
    }
    if exec_n != vecs.len() || exec_n == 0 {
        return Err(format!("arena.giran_zone executed {exec_n}/{}", vecs.len()));
    }
    Ok(exec_n)
}

fn req_i64(v: &Value, key: &str, ctx: &str) -> Result<i64, String> {
    v.get(key)
        .and_then(Value::as_i64)
        .ok_or_else(|| format!("{ctx}: missing/bad integer '{key}'"))
}

fn req_bool(v: &Value, key: &str, ctx: &str) -> Result<bool, String> {
    v.get(key)
        .and_then(Value::as_bool)
        .ok_or_else(|| format!("{ctx}: missing/bad bool '{key}'"))
}

fn req_str<'a>(v: &'a Value, key: &str, ctx: &str) -> Result<&'a str, String> {
    v.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{ctx}: missing/bad string '{key}'"))
}

fn req_arr<'a>(v: &'a Value, key: &str, ctx: &str) -> Result<&'a Vec<Value>, String> {
    v.get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{ctx}: missing/bad array '{key}'"))
}

fn parse_olympiad_entry(v: &Value, id: &str) -> Result<OlympiadEntry, String> {
    Ok(OlympiadEntry {
        id: req_str(v, "id", id)?.to_string(),
        noblesse: req_bool(v, "noblesse", id)?,
        third_class: req_bool(v, "thirdClass", id)?,
        main_class: req_bool(v, "mainClass", id)?,
        level: req_i64(v, "level", id)?,
        class_id: req_i64(v, "classId", id)?,
        points: req_i64(v, "points", id)?,
        match_count: req_i64(v, "matchCount", id)?,
        wins: req_i64(v, "wins", id)?,
    })
}

fn parse_hero_status(v: &Value, ctx: &str) -> Result<HeroStatus, String> {
    Ok(HeroStatus {
        is_hero: req_bool(v, "isHero", ctx)?,
        hero_class_id: req_i64(v, "heroClassId", ctx)?,
        hero_cycle: req_i64(v, "heroCycle", ctx)?,
        hero_weapon_granted: req_bool(v, "heroWeaponGranted", ctx)?,
        stand_by: req_bool(v, "standBy", ctx)?,
        abilities_active: req_bool(v, "abilitiesActive", ctx)?,
    })
}

fn parse_ssq_owners(v: &Value, key: &str, ctx: &str) -> Result<[u8; 4], String> {
    let arr = req_arr(v, key, ctx)?;
    if arr.len() != 4 {
        return Err(format!("{ctx}: '{key}' len {} != 4", arr.len()));
    }
    let mut out = [0u8; 4];
    for (idx, item) in arr.iter().enumerate() {
        out[idx] = u8::try_from(
            item.as_u64()
                .ok_or_else(|| format!("{ctx}: bad {key}[{idx}]"))?,
        )
        .map_err(|_| format!("{ctx}: {key}[{idx}] overflow"))?;
    }
    Ok(out)
}

fn parse_ssq_cycle_state(v: &Value, ctx: &str) -> Result<SevenSignsCycleState, String> {
    let mut players = std::collections::BTreeMap::new();
    let p_obj = v
        .get("players")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{ctx}: missing players map"))?;
    for (pid_s, pv) in p_obj {
        let pid = pid_s
            .parse::<i64>()
            .map_err(|_| format!("{ctx}: bad player id '{pid_s}'"))?;
        players.insert(
            pid,
            SsqPlayerRecord {
                side: u8::try_from(req_i64(pv, "side", ctx)?).map_err(|_| format!("{ctx}: side overflow"))?,
                seal: u8::try_from(req_i64(pv, "seal", ctx)?).map_err(|_| format!("{ctx}: seal overflow"))?,
                contribution: req_i64(pv, "contribution", ctx)?,
                credit: req_i64(pv, "credit", ctx)?,
                bonus: req_i64(pv, "bonus", ctx)?,
                count: req_i64(pv, "count", ctx)?,
            },
        );
    }
    let mut records = std::collections::BTreeMap::new();
    let r_obj = v
        .get("records")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{ctx}: missing records map"))?;
    for (br_s, rv) in r_obj {
        let br = br_s
            .parse::<u8>()
            .map_err(|_| format!("{ctx}: bad bracket id '{br_s}'"))?;
        let members = req_arr(rv, "members", ctx)?
            .iter()
            .map(|m| m.as_i64().ok_or_else(|| format!("{ctx}: bad member {m}")))
            .collect::<Result<Vec<_>, _>>()?;
        records.insert(
            br,
            FestivalRecord {
                side: u8::try_from(req_i64(rv, "side", ctx)?).map_err(|_| format!("{ctx}: rec.side overflow"))?,
                members,
                score: req_i64(rv, "score", ctx)?,
            },
        );
    }
    let mut pots = std::collections::BTreeMap::new();
    let pots_obj = v
        .get("pots")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{ctx}: missing pots map"))?;
    for (br_s, pv) in pots_obj {
        let br = br_s
            .parse::<u8>()
            .map_err(|_| format!("{ctx}: bad pot bracket '{br_s}'"))?;
        pots.insert(br, pv.as_i64().ok_or_else(|| format!("{ctx}: bad pot value {pv}"))?);
    }
    let mut certificates = std::collections::BTreeMap::new();
    let cert_obj = v
        .get("certificates")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{ctx}: missing certificates map"))?;
    for (k_s, cv) in cert_obj {
        let k = k_s.parse::<i64>().map_err(|_| format!("{ctx}: bad certificate key '{k_s}'"))?;
        certificates.insert(k, cv.as_i64().ok_or_else(|| format!("{ctx}: bad certificate value {cv}"))?);
    }
    let mut runs = std::collections::BTreeMap::new();
    let runs_obj = v
        .get("runs")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{ctx}: missing runs map"))?;
    for (k_s, rv) in runs_obj {
        let k = k_s.parse::<u8>().map_err(|_| format!("{ctx}: bad run key '{k_s}'"))?;
        runs.insert(k, rv.as_i64().ok_or_else(|| format!("{ctx}: bad run value {rv}"))?);
    }
    let previous_owners = if v.get("previousOwners").is_some() {
        Some(parse_ssq_owners(v, "previousOwners", ctx)?)
    } else {
        None
    };
    let best = if let Some(best_v) = v.get("best") {
        let best_obj = best_v
            .as_object()
            .ok_or_else(|| format!("{ctx}: best must be an object"))?;
        let mut map = std::collections::BTreeMap::new();
        for (k_s, bv) in best_obj {
            let k = k_s.parse::<u8>().map_err(|_| format!("{ctx}: bad best key '{k_s}'"))?;
            map.insert(k, bv.as_i64().ok_or_else(|| format!("{ctx}: bad best value {bv}"))?);
        }
        Some(map)
    } else {
        None
    };
    Ok(SevenSignsCycleState {
        cycle: i32::try_from(req_i64(v, "cycle", ctx)?).map_err(|_| format!("{ctx}: cycle overflow"))?,
        period: u8::try_from(req_i64(v, "period", ctx)?).map_err(|_| format!("{ctx}: period overflow"))?,
        start: req_i64(v, "start", ctx)?,
        next: req_i64(v, "next", ctx)?,
        winner: u8::try_from(req_i64(v, "winner", ctx)?).map_err(|_| format!("{ctx}: winner overflow"))?,
        owners: parse_ssq_owners(v, "owners", ctx)?,
        previous_owners,
        players,
        records,
        pots,
        certificates,
        runs,
        best,
    })
}

fn check_ssq_state_matches(got: &SevenSignsCycleState, exp: &Value, ctx: &str) -> Result<(), String> {
    if i64::from(got.cycle) != req_i64(exp, "cycle", ctx)?
        || i64::from(got.period) != req_i64(exp, "period", ctx)?
        || got.start != req_i64(exp, "start", ctx)?
        || got.next != req_i64(exp, "next", ctx)?
        || i64::from(got.winner) != req_i64(exp, "winner", ctx)?
        || got.owners != parse_ssq_owners(exp, "owners", ctx)?
    {
        return Err(format!("{ctx}: cycle state header mismatch: got={got:?} exp={exp}"));
    }
    if exp.get("previousOwners").is_some() {
        let want_prev = parse_ssq_owners(exp, "previousOwners", ctx)?;
        if got.previous_owners != Some(want_prev) {
            return Err(format!("{ctx}: previousOwners={:?} != {want_prev:?}", got.previous_owners));
        }
    }
    let want_pots = exp
        .get("pots")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{ctx}: missing expected.pots"))?;
    if got.pots.len() != want_pots.len() {
        return Err(format!("{ctx}: pots len {} != {}", got.pots.len(), want_pots.len()));
    }
    for (br_s, pv) in want_pots {
        let br = br_s.parse::<u8>().map_err(|_| format!("{ctx}: bad expected pot key '{br_s}'"))?;
        let want = pv.as_i64().ok_or_else(|| format!("{ctx}: bad expected pot val"))?;
        if got.pots.get(&br).copied() != Some(want) {
            return Err(format!("{ctx}: pot[{br}]={:?} != {want}", got.pots.get(&br)));
        }
    }
    let want_players = exp
        .get("players")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{ctx}: missing expected.players"))?;
    if got.players.len() != want_players.len() {
        return Err(format!("{ctx}: players len {} != {}", got.players.len(), want_players.len()));
    }
    for (pid_s, pv) in want_players {
        let pid = pid_s.parse::<i64>().map_err(|_| format!("{ctx}: bad expected player '{pid_s}'"))?;
        let gp = got
            .players
            .get(&pid)
            .ok_or_else(|| format!("{ctx}: missing player {pid} in result"))?;
        if gp.credit != req_i64(pv, "credit", ctx)?
            || gp.bonus != req_i64(pv, "bonus", ctx)?
            || gp.count != req_i64(pv, "count", ctx)?
        {
            return Err(format!("{ctx}: player[{pid}]={gp:?} != {pv}"));
        }
        if let Some(side_v) = pv.get("side") {
            if i64::from(gp.side) != side_v.as_i64().ok_or_else(|| format!("{ctx}: bad side"))? {
                return Err(format!("{ctx}: player[{pid}].side={} != {side_v}", gp.side));
            }
        }
        if let Some(seal_v) = pv.get("seal") {
            if i64::from(gp.seal) != seal_v.as_i64().ok_or_else(|| format!("{ctx}: bad seal"))? {
                return Err(format!("{ctx}: player[{pid}].seal={} != {seal_v}", gp.seal));
            }
        }
        if let Some(contrib_v) = pv.get("contribution") {
            if gp.contribution != contrib_v.as_i64().ok_or_else(|| format!("{ctx}: bad contribution"))? {
                return Err(format!("{ctx}: player[{pid}].contribution={} != {contrib_v}", gp.contribution));
            }
        }
    }
    let want_records = exp
        .get("records")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{ctx}: missing expected.records"))?;
    if got.records.len() != want_records.len() {
        return Err(format!("{ctx}: records len {} != {}", got.records.len(), want_records.len()));
    }
    for (br_s, rv) in want_records {
        let br = br_s.parse::<u8>().map_err(|_| format!("{ctx}: bad expected record key '{br_s}'"))?;
        let gr = got
            .records
            .get(&br)
            .ok_or_else(|| format!("{ctx}: missing record[{br}] in result"))?;
        let want_members: Vec<i64> = req_arr(rv, "members", ctx)?
            .iter()
            .map(|m| m.as_i64().ok_or_else(|| format!("{ctx}: bad expected record[{br}] member {m}")))
            .collect::<Result<_, _>>()?;
        if i64::from(gr.side) != req_i64(rv, "side", ctx)?
            || gr.members != want_members
            || gr.score != req_i64(rv, "score", ctx)?
        {
            return Err(format!("{ctx}: record[{br}]={gr:?} != {rv}"));
        }
    }
    let want_certs = exp
        .get("certificates")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{ctx}: missing expected.certificates"))?;
    if got.certificates.len() != want_certs.len() {
        return Err(format!("{ctx}: certificates len {} != {}", got.certificates.len(), want_certs.len()));
    }
    for (k_s, cv) in want_certs {
        let k = k_s.parse::<i64>().map_err(|_| format!("{ctx}: bad expected cert key '{k_s}'"))?;
        let want = cv.as_i64().ok_or_else(|| format!("{ctx}: bad expected cert val"))?;
        if got.certificates.get(&k).copied() != Some(want) {
            return Err(format!("{ctx}: certificate[{k}]={:?} != {want}", got.certificates.get(&k)));
        }
    }
    let want_runs = exp
        .get("runs")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{ctx}: missing expected.runs"))?;
    if got.runs.len() != want_runs.len() {
        return Err(format!("{ctx}: runs len {} != {}", got.runs.len(), want_runs.len()));
    }
    for (k_s, rv) in want_runs {
        let k = k_s.parse::<u8>().map_err(|_| format!("{ctx}: bad expected run key '{k_s}'"))?;
        let want = rv.as_i64().ok_or_else(|| format!("{ctx}: bad expected run val"))?;
        if got.runs.get(&k).copied() != Some(want) {
            return Err(format!("{ctx}: run[{k}]={:?} != {want}", got.runs.get(&k)));
        }
    }
    if let Some(best_v) = exp.get("best") {
        let want_best = best_v
            .as_object()
            .ok_or_else(|| format!("{ctx}: expected.best must be an object"))?;
        let got_best = got
            .best
            .as_ref()
            .ok_or_else(|| format!("{ctx}: expected.best={want_best:?} but got.best=None"))?;
        if got_best.len() != want_best.len() {
            return Err(format!("{ctx}: best len {} != {}", got_best.len(), want_best.len()));
        }
        for (k_s, bv) in want_best {
            let k = k_s.parse::<u8>().map_err(|_| format!("{ctx}: bad expected best key '{k_s}'"))?;
            let want = bv.as_i64().ok_or_else(|| format!("{ctx}: bad expected best val"))?;
            if got_best.get(&k).copied() != Some(want) {
                return Err(format!("{ctx}: best[{k}]={:?} != {want}", got_best.get(&k)));
            }
        }
    }
    Ok(())
}

type OlympiadAuditCounts = ((usize, usize), (usize, usize), (usize, usize));

fn audit_olympiad_and_noblesse_vectors(vectors_dir: &Path) -> Result<OlympiadAuditCounts, String> {
    let doc = read_json_file(&vectors_dir.join("olympiad-noblesse.json"))?;
    let params = OlympiadParams::default();
    let nparams = NoblesseParams::default();

    let comp_vecs = rule_vectors(&doc, "olympiad.competition")?;
    let (mut comp_exec, mut comp_skip) = (0usize, 0usize);
    for v in &comp_vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        match id {
            "olympiad-default-params" => {
                if params.min_level != req_i64(exp, "minLevel", id)?
                    || params.requires_noblesse != req_bool(exp, "requiresNoblesse", id)?
                    || params.requires_third_class != req_bool(exp, "requiresThirdClass", id)?
                    || params.requires_main_class != req_bool(exp, "requiresMainClass", id)?
                    || params.require_positive_points != req_bool(exp, "requirePositivePoints", id)?
                    || params.hero_min_matches != req_i64(exp, "heroMinMatches", id)?
                    || params.hero_min_wins != req_i64(exp, "heroMinWins", id)?
                    || OLYMPIAD_INITIAL_POINTS != req_i64(exp, "initialPoints", id)?
                    || OLYMPIAD_EXCHANGE_THRESHOLD != req_i64(exp, "exchangeThreshold", id)?
                    || OLYMPIAD_EXCHANGE_CAP_POINTS != req_i64(exp, "exchangeCapPoints", id)?
                    || OLYMPIAD_HERO_STANDBY_BONUS_POINTS != req_i64(exp, "heroStandbyBonusPoints", id)?
                    || OLYMPIAD_PREP_SECONDS != req_i64(exp, "prepSeconds", id)?
                    || OLYMPIAD_MATCH_SECONDS != req_i64(exp, "matchSeconds", id)?
                {
                    return Err(format!("{id}: OlympiadParams/constants mismatch vs {exp}"));
                }
                comp_exec += 1;
            }
            "olympiad-match-timing" => {
                if OLYMPIAD_PREP_SECONDS != req_i64(exp, "prepSeconds", id)?
                    || OLYMPIAD_MATCH_SECONDS != req_i64(exp, "matchSeconds", id)?
                    || OLYMPIAD_PRE_NOTICE_SECONDS != req_i64(exp, "preNoticeSeconds", id)?
                    || OLYMPIAD_MAX_MATCH_MINUTES != req_i64(exp, "maxMatchMinutes", id)?
                {
                    return Err(format!("{id}: Olympiad match timing constants mismatch vs {exp}"));
                }
                comp_exec += 1;
            }
            "olympiad-eligibility-allow" | "olympiad-eligibility-deny" => {
                let cases = req_arr(inp, "cases", id)?;
                let results = req_arr(exp, "results", id)?;
                if cases.is_empty() || cases.len() != results.len() {
                    return Err(format!("{id}: cases/results empty or len mismatch ({} vs {})", cases.len(), results.len()));
                }
                for (c, r) in cases.iter().zip(results.iter()) {
                    let e = parse_olympiad_entry(c, id)?;
                    let got = olympiad_eligible(&params, &e);
                    let want = req_bool(r, "eligible", id)?;
                    if got != want {
                        return Err(format!("{id}: olympiad_eligible({})={got} != {want}", e.id));
                    }
                }
                comp_exec += 1;
            }
            "olympiad-points-reset" => {
                let day = req_i64(inp, "day", id)?;
                let got = olympiad_points_at_day(day, 3, 4);
                let want = req_i64(exp, "pointsAtDay", id)?;
                if got != want || OLYMPIAD_INITIAL_POINTS != req_i64(exp, "initialPoints", id)? {
                    return Err(format!("{id}: olympiad_points_at_day({day})={got} != {want}"));
                }
                comp_exec += 1;
            }
            "olympiad-weekly-bonus" => {
                let wp = req_i64(inp, "weeklyPoints", id)?;
                let wc = req_i64(inp, "weeklyBonusCount", id)?;
                let days = req_arr(inp, "probeDays", id)?;
                let want_pts = req_arr(exp, "pointsAtProbeDays", id)?;
                if days.is_empty() || days.len() != want_pts.len() {
                    return Err(format!("{id}: probeDays/pointsAtProbeDays empty or len mismatch"));
                }
                for (d_v, p_v) in days.iter().zip(want_pts.iter()) {
                    let day = d_v.as_i64().ok_or_else(|| format!("{id}: bad day"))?;
                    let want = p_v.as_i64().ok_or_else(|| format!("{id}: bad expected points"))?;
                    let got = olympiad_points_at_day(day, wp, wc);
                    if got != want {
                        return Err(format!("{id}: olympiad_points_at_day({day},{wp},{wc})={got} != {want}"));
                    }
                }
                comp_exec += 1;
            }
            "olympiad-month-end-nomination" => {
                let days = req_arr(inp, "probeDays", id)?;
                let want_pts = req_arr(exp, "pointsAtProbeDays", id)?;
                if days.is_empty() || days.len() != want_pts.len() {
                    return Err(format!("{id}: probeDays/pointsAtProbeDays empty or len mismatch"));
                }
                for (d_v, p_v) in days.iter().zip(want_pts.iter()) {
                    let day = d_v.as_i64().ok_or_else(|| format!("{id}: bad day"))?;
                    let want = p_v.as_i64().ok_or_else(|| format!("{id}: bad expected points"))?;
                    let got = olympiad_points_at_day(day, 3, 4);
                    if got != want {
                        return Err(format!("{id}: month-end olympiad_points_at_day({day})={got} != {want}"));
                    }
                }
                comp_exec += 1;
            }
            "olympiad-window-boundary" => {
                let sh = req_i64(inp, "windowStartHourLocal", id)?;
                let eh = req_i64(inp, "windowEndHourLocal", id)?;
                let probes = req_arr(inp, "probes", id)?;
                let results = req_arr(exp, "results", id)?;
                if probes.is_empty() || probes.len() != results.len() {
                    return Err(format!("{id}: probes/results empty or len mismatch"));
                }
                for (c, r) in probes.iter().zip(results.iter()) {
                    let min = req_i64(c, "minuteOfDay", id)?;
                    let got = olympiad_window_open(min, sh, eh);
                    let want = req_bool(r, "open", id)?;
                    if got != want {
                        return Err(format!("{id}: olympiad_window_open({min})={got} != {want}"));
                    }
                }
                comp_exec += 1;
            }
            "olympiad-transfer-180-90"
            | "olympiad-transfer-90-180"
            | "olympiad-transfer-2-2"
            | "olympiad-transfer-5-2" => {
                let wp = req_i64(inp, "winnerPoints", id)?;
                let lp = req_i64(inp, "loserPoints", id)?;
                let div = req_i64(inp, "winTransferDivisor", id)?;
                let (d, wa, la) = olympiad_point_transfer(wp, lp, div);
                if req_i64(exp, "delta", id)? != d
                    || req_i64(exp, "winnerAfter", id)? != wa
                    || req_i64(exp, "loserAfter", id)? != la
                {
                    return Err(format!("{id}: olympiad_point_transfer=({d},{wa},{la}) != {exp}"));
                }
                comp_exec += 1;
            }
            "olympiad-exchange" => {
                let probes = req_arr(inp, "probePoints", id)?;
                let can_arr = req_arr(exp, "canExchange", id)?;
                let ex_arr = req_arr(exp, "exchangeablePoints", id)?;
                let pass_arr = req_arr(exp, "gatePasses", id)?;
                if probes.is_empty()
                    || probes.len() != can_arr.len()
                    || probes.len() != ex_arr.len()
                    || probes.len() != pass_arr.len()
                {
                    return Err(format!("{id}: probe array empty or length mismatch"));
                }
                if OLYMPIAD_EXCHANGE_THRESHOLD != req_i64(exp, "thresholdPoints", id)?
                    || OLYMPIAD_EXCHANGE_CAP_POINTS != req_i64(exp, "exchangeCapPoints", id)?
                    || OLYMPIAD_GATE_PASSES_PER_POINT != req_i64(exp, "gatePassesPerPoint", id)?
                {
                    return Err(format!("{id}: exchange constants mismatch vs {exp}"));
                }
                for (((p_v, c_v), e_v), g_v) in probes.iter().zip(can_arr.iter()).zip(ex_arr.iter()).zip(pass_arr.iter()) {
                    let pts = p_v.as_i64().ok_or_else(|| format!("{id}: bad probePoints"))?;
                    let (ok, clamped, passes) = olympiad_point_exchange(pts);
                    if c_v.as_bool() != Some(ok) || e_v.as_i64() != Some(clamped) || g_v.as_i64() != Some(passes) {
                        return Err(format!("{id}: olympiad_point_exchange({pts})=({ok},{clamped},{passes}) != ({c_v},{e_v},{g_v})"));
                    }
                }
                comp_exec += 1;
            }
            "olympiad-hero-standby-bonus" => {
                let probes = req_arr(inp, "probes", id)?;
                let results = req_arr(exp, "results", id)?;
                if probes.is_empty() || probes.len() != results.len() {
                    return Err(format!("{id}: probes/results empty or len mismatch"));
                }
                for (c, r) in probes.iter().zip(results.iter()) {
                    let promo = req_bool(c, "promotionEnabled", id)?;
                    let is_hero = req_bool(c, "isHero", id)?;
                    let stand_by = req_bool(c, "standBy", id)?;
                    let (elig, active, passes) = olympiad_hero_standby_bonus(promo, is_hero, stand_by);
                    if req_bool(r, "eligible", id)? != elig
                        || req_bool(r, "active", id)? != active
                        || req_i64(r, "gatePasses", id)? != passes
                    {
                        return Err(format!("{id}: olympiad_hero_standby_bonus=({elig},{active},{passes}) != {r}"));
                    }
                }
                comp_exec += 1;
            }
            // Audit-only reference metadata vectors (no pure-core kernel).
            "olympiad-non-classed-bonus" | "olympiad-arena-and-forbidden-audit" => {
                comp_skip += 1;
            }
            other => return Err(format!("unhandled olympiad.competition vector id '{other}'")),
        }
    }
    if comp_exec + comp_skip != comp_vecs.len() || comp_exec != 14 || comp_skip != 2 {
        return Err(format!("olympiad.competition exec={comp_exec} skip={comp_skip} total={}", comp_vecs.len()));
    }

    let hero_vecs = rule_vectors(&doc, "olympiad.hero_selection_and_status")?;
    let (mut hero_exec, mut hero_skip) = (0usize, 0usize);
    for v in &hero_vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        match id {
            "hero-default-params" => {
                if params.hero_min_matches != req_i64(exp, "heroMinMatches", id)?
                    || params.hero_min_wins != req_i64(exp, "heroMinWins", id)?
                {
                    return Err(format!("{id}: hero default params mismatch vs {exp}"));
                }
                hero_exec += 1;
            }
            "hero-eligibility-boundary" => {
                let cases = req_arr(inp, "cases", id)?;
                let results = req_arr(exp, "results", id)?;
                if cases.is_empty() || cases.len() != results.len() {
                    return Err(format!("{id}: cases/results empty or len mismatch"));
                }
                for (c, r) in cases.iter().zip(results.iter()) {
                    let e = parse_olympiad_entry(c, id)?;
                    let got = hero_candidate_eligible(&params, &e);
                    let want = req_bool(r, "heroCandidate", id)?;
                    if got != want {
                        return Err(format!("{id}: hero_candidate_eligible({})={got} != {want}", e.id));
                    }
                }
                hero_exec += 1;
            }
            "hero-per-main-class-selection" => {
                let arr = req_arr(inp, "entries", id)?;
                let class_ids = req_arr(inp, "classIds", id)?;
                let sels = req_arr(exp, "selections", id)?;
                if arr.is_empty() || class_ids.is_empty() || class_ids.len() != sels.len() {
                    return Err(format!("{id}: empty or mismatched classIds/selections"));
                }
                let entries: Vec<OlympiadEntry> = arr
                    .iter()
                    .map(|c| parse_olympiad_entry(c, id))
                    .collect::<Result<_, _>>()?;
                for (cid_v, sel_v) in class_ids.iter().zip(sels.iter()) {
                    let cid = cid_v.as_i64().ok_or_else(|| format!("{id}: bad classId"))?;
                    if req_i64(sel_v, "classId", id)? != cid {
                        return Err(format!("{id}: selection classId mismatch vs {cid}"));
                    }
                    let got = select_hero_for_class(&params, cid, &entries);
                    let want: Vec<String> = req_arr(sel_v, "selectedIds", id)?
                        .iter()
                        .map(|x| x.as_str().map(str::to_string).ok_or_else(|| format!("{id}: bad selectedId")))
                        .collect::<Result<_, _>>()?;
                    if got != want {
                        return Err(format!("{id}: select_hero_for_class({cid})={got:?} != {want:?}"));
                    }
                }
                hero_exec += 1;
            }
            "hero-points-order"
            | "hero-match-count-tiebreak"
            | "hero-ineligible-candidates-ignored"
            | "hero-no-eligible-candidate" => {
                let arr = req_arr(inp, "entries", id)?;
                if arr.is_empty() {
                    return Err(format!("{id}: empty entries"));
                }
                let entries: Vec<OlympiadEntry> = arr
                    .iter()
                    .map(|c| parse_olympiad_entry(c, id))
                    .collect::<Result<_, _>>()?;
                let cid = req_i64(inp, "classId", id)?;
                let got = select_hero_for_class(&params, cid, &entries);
                let want: Vec<String> = req_arr(exp, "selectedIds", id)?
                    .iter()
                    .map(|x| x.as_str().map(str::to_string).ok_or_else(|| format!("{id}: bad selectedId")))
                    .collect::<Result<_, _>>()?;
                if got != want {
                    return Err(format!("{id}: select_hero_for_class={got:?} != {want:?}"));
                }
                if let Some(cnt_v) = exp.get("selectedCount") {
                    let want_cnt = cnt_v.as_u64().ok_or_else(|| format!("{id}: bad selectedCount"))?;
                    if u64::try_from(got.len()).ok() != Some(want_cnt) {
                        return Err(format!("{id}: selectedCount={} != {want_cnt}", got.len()));
                    }
                }
                hero_exec += 1;
            }
            "hero-exact-tie-no-hero" => {
                let cid = req_i64(inp, "classId", id)?;
                let cases = req_arr(inp, "cases", id)?;
                let results = req_arr(exp, "results", id)?;
                if cases.is_empty() || cases.len() != results.len() {
                    return Err(format!("{id}: cases/results empty or len mismatch"));
                }
                for (c, r) in cases.iter().zip(results.iter()) {
                    let arr = req_arr(c, "entries", id)?;
                    let entries: Vec<OlympiadEntry> = arr
                        .iter()
                        .map(|e| parse_olympiad_entry(e, id))
                        .collect::<Result<_, _>>()?;
                    let got = select_hero_for_class(&params, cid, &entries);
                    let want: Vec<String> = req_arr(r, "selectedIds", id)?
                        .iter()
                        .map(|x| x.as_str().map(str::to_string).ok_or_else(|| format!("{id}: bad selectedId")))
                        .collect::<Result<_, _>>()?;
                    let want_cnt = req_i64(r, "selectedCount", id)?;
                    if got != want || i64::try_from(got.len()).ok() != Some(want_cnt) {
                        return Err(format!("{id}: tie case select_hero_for_class={got:?} != {want:?} (cnt={want_cnt})"));
                    }
                }
                hero_exec += 1;
            }
            "hero-awarded-standby" => {
                let cycle = req_i64(inp, "cycle", id)?;
                let cid = req_i64(inp, "classId", id)?;
                let got = award_hero_standby(cycle, cid);
                let want = parse_hero_status(exp, id)?;
                if got != want {
                    return Err(format!("{id}: award_hero_standby={got:?} != {want:?}"));
                }
                hero_exec += 1;
            }
            "hero-monument-activation" => {
                let active_in = parse_hero_status(inp.get("activeHeroStatus").ok_or_else(|| format!("{id}: missing activeHeroStatus"))?, id)?;
                let non_in = parse_hero_status(inp.get("nonHeroStatus").ok_or_else(|| format!("{id}: missing nonHeroStatus"))?, id)?;
                let active_want = parse_hero_status(exp.get("activeHero").ok_or_else(|| format!("{id}: missing activeHero"))?, id)?;
                let non_want = parse_hero_status(exp.get("nonHeroUnchanged").ok_or_else(|| format!("{id}: missing nonHeroUnchanged"))?, id)?;
                if activate_hero_at_monument(active_in) != active_want
                    || activate_hero_at_monument(non_in) != non_want
                {
                    return Err(format!("{id}: activate_hero_at_monument mismatch"));
                }
                hero_exec += 1;
            }
            "hero-status-clear-and-preserve" => {
                let st = parse_hero_status(inp.get("status").ok_or_else(|| format!("{id}: missing status"))?, id)?;
                let probes = req_arr(inp, "probes", id)?;
                let results = req_arr(exp, "results", id)?;
                if probes.is_empty() || probes.len() != results.len() {
                    return Err(format!("{id}: probes/results empty or len mismatch"));
                }
                for (p, r) in probes.iter().zip(results.iter()) {
                    let next_cyc = req_i64(p, "nextSelectionCycle", id)?;
                    let got = hero_status_at_cycle_boundary(st, next_cyc);
                    let want = parse_hero_status(r.get("status").ok_or_else(|| format!("{id}: missing result.status"))?, id)?;
                    if got != want {
                        return Err(format!("{id}: hero_status_at_cycle_boundary({next_cyc})={got:?} != {want:?}"));
                    }
                }
                hero_exec += 1;
            }
            "hero-weapon-return-impound" => {
                let st = parse_hero_status(inp.get("status").ok_or_else(|| format!("{id}: missing status"))?, id)?;
                let got = impound_hero_weapon(st);
                let want = parse_hero_status(exp.get("afterImpound").ok_or_else(|| format!("{id}: missing afterImpound"))?, id)?;
                if got != want {
                    return Err(format!("{id}: impound_hero_weapon={got:?} != {want:?}"));
                }
                hero_exec += 1;
            }
            "hero-weapon-ids-pk-exempt" => {
                let ids = req_arr(inp, "itemIds", id)?;
                let want_exempt = req_arr(exp, "exempt", id)?;
                if ids.is_empty() || ids.len() != want_exempt.len() {
                    return Err(format!("{id}: itemIds/exempt empty or len mismatch"));
                }
                for (iv, ev) in ids.iter().zip(want_exempt.iter()) {
                    let item_id = iv.as_i64().ok_or_else(|| format!("{id}: bad itemId"))?;
                    let want = ev.as_bool().ok_or_else(|| format!("{id}: bad exempt bool"))?;
                    let got = is_hero_weapon_id(item_id);
                    if got != want {
                        return Err(format!("{id}: is_hero_weapon_id({item_id})={got} != {want}"));
                    }
                    if got && hero_weapon_item_flags(item_id) != Some(HERO_WEAPON_ITEM_FLAGS) {
                        return Err(format!("{id}: hero_weapon_item_flags({item_id}) mismatch"));
                    }
                }
                hero_exec += 1;
            }
            "hero-season-reset-all-rows" => {
                let rows = req_arr(inp, "rows", id)?;
                let results = req_arr(exp, "results", id)?;
                if rows.is_empty() || rows.len() != results.len() {
                    return Err(format!("{id}: rows/results empty or len mismatch"));
                }
                for (row, r) in rows.iter().zip(results.iter()) {
                    let got = reset_olympiad_season_row(
                        req_bool(row, "isWinner", id)?,
                        req_i64(row, "heroWinCount", id)?,
                        req_i64(row, "olympiadPoint", id)?,
                    );
                    if got.hero_type != req_i64(r, "heroType", id)?
                        || got.hero_win_count != req_i64(r, "heroWinCount", id)?
                        || got.previous_point != req_i64(r, "previousPoint", id)?
                        || got.olympiad_point != req_i64(r, "olympiadPoint", id)?
                        || got.match_count != req_i64(r, "matchCount", id)?
                        || got.olympiad_win_count != req_i64(r, "olympiadWinCount", id)?
                        || got.olympiad_lose_count != req_i64(r, "olympiadLoseCount", id)?
                    {
                        return Err(format!("{id}: reset_olympiad_season_row={got:?} != {r}"));
                    }
                }
                hero_exec += 1;
            }
            // Audit-only reference data/census vectors (no pure-core kernel).
            "hero-tiara-circlet-audit"
            | "hero-runtime-census"
            | "hero-skill-exclusion-audit"
            | "hero-weapon-passive-pvp-audit" => {
                hero_skip += 1;
            }
            other => return Err(format!("unhandled olympiad.hero_selection_and_status vector id '{other}'")),
        }
    }
    if hero_exec + hero_skip != hero_vecs.len() || hero_exec != 14 || hero_skip != 4 {
        return Err(format!("olympiad.hero_selection_and_status exec={hero_exec} skip={hero_skip} total={}", hero_vecs.len()));
    }

    let noble_vecs = rule_vectors(&doc, "noblesse.grant_and_status")?;
    let (mut noble_exec, mut noble_skip) = (0usize, 0usize);
    for v in &noble_vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        match id {
            "noblesse-default-params" => {
                if nparams.min_level != req_i64(exp, "minLevel", id)?
                    || nparams.requires_path_to_noblesse != req_bool(exp, "requiresPathToNoblesse", id)?
                    || nparams.requires_third_class != req_bool(exp, "requiresThirdClass", id)?
                {
                    return Err(format!("{id}: NoblesseParams::default mismatch vs {exp}"));
                }
                noble_exec += 1;
            }
            "noblesse-eligibility-allow" => {
                let cases = req_arr(inp, "cases", id)?;
                let results = req_arr(exp, "results", id)?;
                if cases.is_empty() || cases.len() != results.len() {
                    return Err(format!("{id}: cases/results empty or len mismatch"));
                }
                for (c, r) in cases.iter().zip(results.iter()) {
                    let sl = req_i64(c, "subclassLevel", id)?;
                    let tc = req_bool(c, "thirdClass", id)?;
                    let pd = req_bool(c, "pathQuestDone", id)?;
                    let st = req_bool(c, "status", id)?;
                    let elig_direct = noblesse_eligible(&nparams, sl, tc, pd);
                    let (elig, granted) = evaluate_noblesse_grant(&nparams, sl, tc, pd, st);
                    let want_elig = req_bool(r, "eligible", id)?;
                    let want_grant = req_bool(r, "granted", id)?;
                    if elig_direct != want_elig || elig != want_elig || granted != want_grant {
                        return Err(format!("{id}: noblesse grant=({elig_direct},{elig},{granted}) != ({want_elig},{want_grant})"));
                    }
                }
                noble_exec += 1;
            }
            "noblesse-eligibility-74-deny"
            | "noblesse-eligibility-75-without-quest-deny"
            | "noblesse-status-persists" => {
                let sl = req_i64(inp, "subclassLevel", id)?;
                let tc = req_bool(inp, "thirdClass", id)?;
                let pd = req_bool(inp, "pathQuestDone", id)?;
                let st = req_bool(inp, "status", id)?;
                let elig_direct = noblesse_eligible(&nparams, sl, tc, pd);
                let (elig, granted) = evaluate_noblesse_grant(&nparams, sl, tc, pd, st);
                let want_elig = req_bool(exp, "eligible", id)?;
                let want_grant = req_bool(exp, "granted", id)?;
                if elig_direct != want_elig || elig != want_elig || granted != want_grant {
                    return Err(format!("{id}: flat noblesse=({elig_direct},{elig},{granted}) != ({want_elig},{want_grant})"));
                }
                noble_exec += 1;
            }
            "noblesse-grant-idempotent" => {
                let cases = req_arr(inp, "cases", id)?;
                let results = req_arr(exp, "results", id)?;
                if cases.is_empty() || cases.len() != results.len() {
                    return Err(format!("{id}: cases/results empty or len mismatch"));
                }
                for (c, r) in cases.iter().zip(results.iter()) {
                    let sl = req_i64(c, "subclassLevel", id)?;
                    let tc = req_bool(c, "thirdClass", id)?;
                    let pd = req_bool(c, "pathQuestDone", id)?;
                    let st = req_bool(c, "status", id)?;
                    let (_, first) = evaluate_noblesse_grant(&nparams, sl, tc, pd, st);
                    let (_, second) = evaluate_noblesse_grant(&nparams, sl, tc, pd, first);
                    if first != req_bool(r, "firstGrant", id)?
                        || second != req_bool(r, "secondGrant", id)?
                        || (first == second) != req_bool(r, "idempotent", id)?
                    {
                        return Err(format!("{id}: idempotent grant=({first},{second}) != {r}"));
                    }
                }
                noble_exec += 1;
            }
            "noblesse-third-class-parameterized" => {
                let p_obj = inp.get("params").ok_or_else(|| format!("{id}: missing params"))?;
                let custom = NoblesseParams {
                    min_level: req_i64(p_obj, "minLevel", id)?,
                    requires_path_to_noblesse: req_bool(p_obj, "requiresPathToNoblesse", id)?,
                    requires_third_class: req_bool(p_obj, "requiresThirdClass", id)?,
                };
                let cases = req_arr(inp, "cases", id)?;
                let results = req_arr(exp, "results", id)?;
                if cases.is_empty() || cases.len() != results.len() {
                    return Err(format!("{id}: cases/results empty or len mismatch"));
                }
                for (c, r) in cases.iter().zip(results.iter()) {
                    let got = noblesse_eligible(
                        &custom,
                        req_i64(c, "subclassLevel", id)?,
                        req_bool(c, "thirdClass", id)?,
                        req_bool(c, "pathQuestDone", id)?,
                    );
                    if got != req_bool(r, "eligible", id)? {
                        return Err(format!("{id}: parameterized noblesse_eligible={got} != {r}"));
                    }
                }
                noble_exec += 1;
            }
            "noblesse-class-availability" => {
                let cases = req_arr(inp, "cases", id)?;
                let results = req_arr(exp, "results", id)?;
                if cases.is_empty() || cases.len() != results.len() {
                    return Err(format!("{id}: cases/results empty or len mismatch"));
                }
                for (c, r) in cases.iter().zip(results.iter()) {
                    let got = noblesse_available_on_class(
                        req_bool(c, "status", id)?,
                        req_bool(c, "isMainClass", id)?,
                        req_bool(c, "isSubclass", id)?,
                    );
                    if got != req_bool(r, "available", id)? {
                        return Err(format!("{id}: noblesse_available_on_class={got} != {r}"));
                    }
                }
                noble_exec += 1;
            }
            // Audit-only skill/entitlement/census metadata vectors (no pure-core kernel).
            "noblesse-skill-ids"
            | "noblesse-skill-data-blessing-fortune"
            | "noblesse-skill-data-harmony-symphony"
            | "noblesse-skill-data-siege"
            | "noblesse-skill-data-cp-potion"
            | "noblesse-entitlements"
            | "noblesse-pvp-teleport-model"
            | "noblesse-items-and-runtime-census" => {
                noble_skip += 1;
            }
            other => return Err(format!("unhandled noblesse.grant_and_status vector id '{other}'")),
        }
    }
    if noble_exec + noble_skip != noble_vecs.len() || noble_exec != 8 || noble_skip != 8 {
        return Err(format!("noblesse.grant_and_status exec={noble_exec} skip={noble_skip} total={}", noble_vecs.len()));
    }

    Ok(((comp_exec, comp_skip), (hero_exec, hero_skip), (noble_exec, noble_skip)))
}

type SevenSignsAuditCounts = ((usize, usize), (usize, usize), (usize, usize), (usize, usize));

fn audit_seven_signs_vectors(vectors_dir: &Path) -> Result<SevenSignsAuditCounts, String> {
    let doc = read_json_file(&vectors_dir.join("seven-signs.json"))?;

    let cyc_vecs = rule_vectors(&doc, "seven_signs.cycle_periods")?;
    let (mut cyc_exec, cyc_skip) = (0usize, 0usize);
    for v in &cyc_vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        match id {
            "initial-accelerated" => {
                let now = req_i64(inp, "now", id)?;
                let pm = u32::try_from(req_i64(inp, "phaseMinutes", id)?).map_err(|_| format!("{id}: phaseMinutes overflow"))?;
                let st = SevenSignsCycleState::initial(now, pm, 18);
                check_ssq_state_matches(&st, exp, id)?;
                cyc_exec += 1;
            }
            "advance-accelerated-30000"
            | "advance-accelerated-600000"
            | "advance-accelerated-630000"
            | "advance-accelerated-1200000"
            | "advance-accelerated-1230000" => {
                let now = req_i64(inp, "now", id)?;
                let pm = u32::try_from(req_i64(inp, "phaseMinutes", id)?).map_err(|_| format!("{id}: phaseMinutes overflow"))?;
                let init_v = inp.get("initial").ok_or_else(|| format!("{id}: missing initial"))?;
                let mut st = parse_ssq_cycle_state(init_v, id)?;
                st.advance(now, pm, 18);
                check_ssq_state_matches(&st, exp, id)?;
                cyc_exec += 1;
            }
            "pause-normal" => {
                let pm = u32::try_from(req_i64(inp, "phaseMinutes", id)?).map_err(|_| format!("{id}: phaseMinutes overflow"))?;
                let got = pause_ms(pm);
                let want = req_i64(exp, "pauseMs", id)?;
                if got != want {
                    return Err(format!("{id}: pause_ms({pm})={got} != {want}"));
                }
                cyc_exec += 1;
            }
            "pause-accelerated-10" => {
                let pm = u32::try_from(req_i64(inp, "phaseMinutes", id)?).map_err(|_| format!("{id}: phaseMinutes overflow"))?;
                let got_pause = pause_ms(pm);
                let got_week = week_ms(pm);
                let want_pause = req_i64(exp, "pauseMs", id)?;
                let want_week = req_i64(exp, "weekMs", id)?;
                if got_pause != want_pause || got_week != want_week {
                    return Err(format!("{id}: pause/week=({got_pause},{got_week}) != ({want_pause},{want_week})"));
                }
                cyc_exec += 1;
            }
            "normal-monday-start" => {
                let now = req_i64(inp, "now", id)?;
                let hr = u8::try_from(req_i64(inp, "changeHour", id)?).map_err(|_| format!("{id}: changeHour overflow"))?;
                let st = SevenSignsCycleState::initial(now, 0, hr);
                let expected_next = st
                    .start
                    .checked_add(pause_ms(0))
                    .ok_or_else(|| format!("{id}: start + pause_ms(0) overflow"))?;
                if st.start != req_i64(exp, "start", id)?
                    || st.next != expected_next
                    || st.next != req_i64(exp, "next", id)?
                {
                    return Err(format!("{id}: normal-monday-start mismatch: ({},{}) != {exp}", st.start, st.next));
                }
                check_ssq_state_matches(&st, exp, id)?;
                cyc_exec += 1;
            }
            "monday-utc-monday-start-utc"
            | "monday-utc-monday-after-cutover"
            | "monday-utc-sunday-before-cutover" => {
                let now = req_i64(inp, "now", id)?;
                let hr = u8::try_from(req_i64(inp, "hour", id)?).map_err(|_| format!("{id}: hour overflow"))?;
                let got = monday_start_utc(now, hr);
                let want = req_i64(exp, "monday", id)?;
                if got != want {
                    return Err(format!("{id}: monday_start_utc({now},{hr})={got} != {want}"));
                }
                cyc_exec += 1;
            }
            other => return Err(format!("unhandled seven_signs.cycle_periods vector id '{other}'")),
        }
    }
    if cyc_exec + cyc_skip != cyc_vecs.len() || cyc_exec != 12 || cyc_skip != 0 {
        return Err(format!("seven_signs.cycle_periods exec={cyc_exec} skip={cyc_skip} total={}", cyc_vecs.len()));
    }

    let dung_vecs = rule_vectors(&doc, "seven_signs.dungeon_access")?;
    let (mut dung_exec, mut dung_skip) = (0usize, 0usize);
    for v in &dung_vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if id == "npc-can-use-matrix" {
            // Audit-only descriptive NPC matrix vector (no pure-core kernel input).
            dung_skip += 1;
            continue;
        }
        let period = u8::try_from(req_i64(inp, "period", id)?).map_err(|_| format!("{id}: period overflow"))?;
        let winner = u8::try_from(req_i64(inp, "winner", id)?).map_err(|_| format!("{id}: winner overflow"))?;
        let owners = parse_ssq_owners(inp, "owners", id)?;
        let side = u8::try_from(req_i64(inp, "side", id)?).map_err(|_| format!("{id}: side overflow"))?;
        let seal = u8::try_from(req_i64(inp, "seal", id)?).map_err(|_| format!("{id}: seal overflow"))?;
        let (acc, ctrl) = check_dungeon_access(period, winner, owners, side, seal);
        if req_bool(exp, "accessible", id)? != acc || req_bool(exp, "controls", id)? != ctrl {
            return Err(format!("{id}: check_dungeon_access=({acc},{ctrl}) != {exp}"));
        }
        dung_exec += 1;
    }
    if dung_exec + dung_skip != dung_vecs.len() || dung_exec != 7 || dung_skip != 1 {
        return Err(format!("seven_signs.dungeon_access exec={dung_exec} skip={dung_skip} total={}", dung_vecs.len()));
    }

    let bless_vecs = rule_vectors(&doc, "seven_signs.priest_blessing")?;
    let (mut bless_exec, bless_skip) = (0usize, 0usize);
    for v in &bless_vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if id == "effect-table" {
            let wm = req_i64(exp.get("winnerMage").ok_or_else(|| format!("{id}: missing winnerMage"))?, "id", id)?;
            let wf = req_i64(exp.get("winnerFighter").ok_or_else(|| format!("{id}: missing winnerFighter"))?, "id", id)?;
            let lm = req_i64(exp.get("loserMage").ok_or_else(|| format!("{id}: missing loserMage"))?, "id", id)?;
            let lf = req_i64(exp.get("loserFighter").ok_or_else(|| format!("{id}: missing loserFighter"))?, "id", id)?;
            let rad = exp.get("radius").and_then(Value::as_f64).ok_or_else(|| format!("{id}: missing radius"))?;
            let dur = req_i64(exp, "durationMs", id)?;
            if !((rad - SSQ_PRIEST_BLESSING_RADIUS).abs() <= f64::EPSILON)
                || dur != SSQ_PRIEST_BLESSING_DURATION_MS
                || wm != i64::from(SSQ_BLESSING_WINNER_MAGE)
                || wf != i64::from(SSQ_BLESSING_WINNER_FIGHTER)
                || lm != i64::from(SSQ_BLESSING_LOSER_MAGE)
                || lf != i64::from(SSQ_BLESSING_LOSER_FIGHTER)
            {
                return Err(format!("{id}: priest blessing constants mismatch vs {exp}"));
            }
            bless_exec += 1;
            continue;
        }
        let (applies, eff_id, dur) = evaluate_ssq_priest_blessing(
            req_i64(inp, "period", id)?,
            req_bool(inp, "controlsGnosis", id)?,
            req_i64(inp, "side", id)?,
            req_i64(inp, "winner", id)?,
            inp.get("distance").and_then(Value::as_f64).ok_or_else(|| format!("{id}: missing distance"))?,
            req_bool(inp, "alreadyHas", id)?,
            req_bool(inp, "mage", id)?,
        );
        let want_eff = match exp.get("effectId") {
            Some(Value::Null) => None,
            Some(x) => Some(
                i32::try_from(x.as_i64().ok_or_else(|| format!("{id}: bad effectId"))?)
                    .map_err(|_| format!("{id}: effectId overflow"))?,
            ),
            None => return Err(format!("{id}: missing expected.effectId")),
        };
        if req_bool(exp, "applies", id)? != applies
            || eff_id != want_eff
            || req_i64(exp, "durationMs", id)? != dur
        {
            return Err(format!("{id}: evaluate_ssq_priest_blessing=({applies},{eff_id:?},{dur}) != {exp}"));
        }
        bless_exec += 1;
    }
    if bless_exec + bless_skip != bless_vecs.len() || bless_exec != 6 || bless_skip != 0 {
        return Err(format!("seven_signs.priest_blessing exec={bless_exec} skip={bless_skip} total={}", bless_vecs.len()));
    }

    let rec_vecs = rule_vectors(&doc, "seven_signs.record_item")?;
    let (mut rec_exec, mut rec_skip) = (0usize, 0usize);
    for v in &rec_vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        match id {
            "record-buy-ok" | "record-buy-insufficient" | "record-buy-no-slot" => {
                let out = check_record_buy(
                    req_i64(inp, "adenaHeld", id)?,
                    req_i64(inp, "adenaCost", id)?,
                    req_bool(inp, "inventoryFree", id)?,
                );
                let want_item = match exp.get("itemGained") {
                    Some(Value::Null) => None,
                    Some(x) => Some(x.as_u64().ok_or_else(|| format!("{id}: bad itemGained"))?),
                    None => return Err(format!("{id}: missing expected.itemGained")),
                };
                let want_err = exp.get("error").and_then(Value::as_str);
                if req_bool(exp, "ok", id)? != out.ok
                    || req_i64(exp, "adenaAfter", id)? != out.adena_after
                    || want_item != out.item_gained.map(u64::from)
                    || req_i64(exp, "itemCountDelta", id)? != out.item_count_delta
                    || req_bool(exp, "stateChanged", id)? != out.state_changed
                    || want_err != out.error
                {
                    return Err(format!("{id}: check_record_buy={out:?} != {exp}"));
                }
                rec_exec += 1;
            }
            "record-use-retains" => {
                let item = u32::try_from(req_i64(inp, "itemHeld", id)?).map_err(|_| format!("{id}: itemHeld overflow"))?;
                let page = req_i64(inp, "page", id)?;
                let out = check_record_use(item, page);
                if req_bool(exp, "ok", id)? != out.ok
                    || req_i64(exp, "page", id)? != out.page
                    || req_bool(exp, "itemConsumed", id)? != out.item_consumed
                    || req_bool(exp, "itemRetained", id)? != out.item_retained
                    || req_bool(exp, "stateChanged", id)? != out.state_changed
                {
                    return Err(format!("{id}: check_record_use={out:?} != {exp}"));
                }
                rec_exec += 1;
            }
            "item-source-audit" => {
                // Historical pre-cutover metadata audit vector (live buy/use checked separately).
                rec_skip += 1;
            }
            other => return Err(format!("unhandled seven_signs.record_item vector id '{other}'")),
        }
    }
    if rec_exec + rec_skip != rec_vecs.len() || rec_exec != 4 || rec_skip != 1 {
        return Err(format!("seven_signs.record_item exec={rec_exec} skip={rec_skip} total={}", rec_vecs.len()));
    }

    Ok(((cyc_exec, cyc_skip), (dung_exec, dung_skip), (bless_exec, bless_skip), (rec_exec, rec_skip)))
}

fn parse_fishing_grade(s: &str, ctx: &str) -> Result<FishingGrade, String> {
    match s {
        "none" => Ok(FishingGrade::None),
        "d" => Ok(FishingGrade::D),
        "c" => Ok(FishingGrade::C),
        "b" => Ok(FishingGrade::B),
        "a" => Ok(FishingGrade::A),
        "s" => Ok(FishingGrade::S),
        other => Err(format!("{ctx}: unknown fishing grade '{other}'")),
    }
}

fn audit_fishing_and_rift_vectors(config: &OracleConfig) -> Result<((usize, usize), (usize, usize)), String> {
    let vectors_dir = config.repo_root.join("verification").join("c4").join("oracle-vectors");
    let doc = read_json_file(&vectors_dir.join("manor-fishing-rift.json"))?;

    let fish_vecs = rule_vectors(&doc, "fishing.rod_and_shot")?;
    let (mut fish_exec, fish_skip) = (0usize, 0usize);
    for v in &fish_vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if id == "rod-grades" {
            let grades = exp
                .get("grades")
                .and_then(Value::as_object)
                .ok_or_else(|| format!("{id}: missing expected.grades"))?;
            let missing_ids: Vec<i64> = req_arr(exp, "missingRodItemTemplates", id)?
                .iter()
                .map(|x| x.as_i64().ok_or_else(|| format!("{id}: bad missingRodItemTemplates entry")))
                .collect::<Result<_, _>>()?;
            if !missing_ids.is_empty() {
                return Err(format!("{id}: missingRodItemTemplates={missing_ids:?} expected empty"));
            }
            let present_ids: Vec<i64> = req_arr(inp, "itemTemplatesPresent", id)?
                .iter()
                .map(|x| x.as_i64().ok_or_else(|| format!("{id}: bad itemTemplatesPresent entry")))
                .collect::<Result<_, _>>()?;
            if present_ids != [6529, 6530, 6531, 6532, 6533, 6534, 7560] {
                return Err(format!("{id}: itemTemplatesPresent={present_ids:?} mismatch"));
            }
            if grades.is_empty() {
                return Err(format!("{id}: empty expected.grades"));
            }
            for (rid_s, g_val) in grades {
                let rid = rid_s.parse::<i32>().map_err(|_| format!("{id}: bad rod id '{rid_s}'"))?;
                let got = fishing_rod_grade(rid).map(|g| g.as_str());
                let want = g_val.as_str().ok_or_else(|| format!("{id}: bad grade for {rid}"))?;
                if got != Some(want) {
                    return Err(format!("{id}: fishing_rod_grade({rid})={got:?} != {want}"));
                }
            }
            fish_exec += 1;
        } else if id.starts_with("enchant-immune-") {
            let item_id = i32::try_from(req_i64(inp, "itemId", id)?).map_err(|_| format!("{id}: itemId overflow"))?;
            let want_immune = req_bool(exp, "enchantImmune", id)?;
            // Pass a matching weapon/scroll pair so enchant immunity is the sole variable.
            let got_immune = !valid_enchant_target(Some("weapon"), Some("weapon"), "s", "s", item_id, 1);
            if got_immune != want_immune {
                return Err(format!("{id}: enchant immunity({item_id})={got_immune} != {want_immune}"));
            }
            fish_exec += 1;
        } else if id == "shot-ok"
            || id == "shot-no-rod"
            || id == "shot-grade-mismatch"
            || id == "shot-already-charged"
        {
            let has_rod = req_bool(inp, "hasRod", id)?;
            let rod_grade = match inp.get("rodGrade") {
                Some(Value::String(s)) => Some(parse_fishing_grade(s, id)?),
                Some(Value::Null) => None,
                Some(other) => return Err(format!("{id}: bad rodGrade {other}")),
                None => return Err(format!("{id}: missing rodGrade")),
            };
            let shot_grade = parse_fishing_grade(req_str(inp, "shotGrade", id)?, id)?;
            let already = req_bool(inp, "rodCharged", id)?;
            let out = try_charge_fishing_shot(has_rod, rod_grade, shot_grade, already);
            if req_bool(exp, "consumed", id)? != out.consumed
                || req_bool(exp, "rodCharged", id)? != out.rod_charged
                || req_bool(exp, "itemRetained", id)? != out.item_retained
                || req_bool(exp, "skillStartedBroadcast", id)? != out.skill_started_broadcast
            {
                return Err(format!("{id}: try_charge_fishing_shot={out:?} != {exp}"));
            }
            fish_exec += 1;
        } else if id == "shot-skill-catalog" {
            let ids = req_arr(inp, "skillIds", id)?;
            let want_count = req_i64(exp, "expected", id)?;
            if ids.is_empty() || i64::try_from(ids.len()).ok() != Some(want_count) {
                return Err(format!("{id}: skillIds empty or len {} != {want_count}", ids.len()));
            }
            for v_id in ids {
                let sk = i32::try_from(v_id.as_i64().ok_or_else(|| format!("{id}: bad skillId"))?)
                    .map_err(|_| format!("{id}: skillId overflow"))?;
                if !FISHING_SHOT_SKILL_IDS.contains(&sk) {
                    return Err(format!("{id}: missing fishing shot skill {sk}"));
                }
            }
            fish_exec += 1;
        } else {
            return Err(format!("unhandled fishing.rod_and_shot vector id '{id}'"));
        }
    }
    if fish_exec + fish_skip != fish_vecs.len() || fish_exec != 18 || fish_skip != 0 {
        return Err(format!("fishing.rod_and_shot exec={fish_exec} skip={fish_skip} total={}", fish_vecs.len()));
    }

    let catch_vecs = rule_vectors(&doc, "fishing.extractable_catch")?;
    for v in &catch_vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if id == "csv-census" {
            let csv_path = config.data_dir.join("ExtractableItems").join("extractable_items.csv");
            let csv_text = fs::read_to_string(&csv_path)
                .map_err(|e| format!("{id}: read {}: {e}", csv_path.display()))?;
            let entries = parse_extractable_csv(&csv_text);
            let want_rows = req_i64(exp, "rows", id)?;
            if i64::try_from(entries.len()).ok() != Some(want_rows) {
                return Err(format!("{id}: parse_extractable_csv rows={} != {want_rows}", entries.len()));
            }
            for key in ["sample6481", "sample7631", "sample7757"] {
                let sample = exp.get(key).ok_or_else(|| format!("{id}: missing {key}"))?;
                let sid = i32::try_from(req_i64(sample, "selfId", id)?).map_err(|_| format!("{id}: {key} selfId overflow"))?;
                let entry = entries
                    .iter()
                    .find(|e| e.self_id == sid)
                    .ok_or_else(|| format!("{id}: missing parsed entry for {sid}"))?;
                let want_groups = req_arr(sample, "groups", id)?;
                if entry.products.len() != want_groups.len() {
                    return Err(format!("{id}: {key} group len {} != {}", entry.products.len(), want_groups.len()));
                }
                for (gp, wp) in entry.products.iter().zip(want_groups.iter()) {
                    let single = gp.single.ok_or_else(|| format!("{id}: {key} expected single-item group"))?;
                    let want_item = i32::try_from(req_i64(wp, "item", id)?).map_err(|_| format!("{id}: item overflow"))?;
                    let want_amt = i32::try_from(req_i64(wp, "amount", id)?).map_err(|_| format!("{id}: amount overflow"))?;
                    let want_chance = wp.get("chance").and_then(Value::as_f64).ok_or_else(|| format!("{id}: missing chance"))?;
                    if single.self_id != want_item
                        || single.amount != want_amt
                        || !((gp.chance - want_chance).abs() <= 1e-6)
                    {
                        return Err(format!("{id}: {key} mismatch got=({single:?},{}) want=({want_item},{want_amt},{want_chance})", gp.chance));
                    }
                }
            }
            fish_exec += 1;
        } else if id.starts_with("roll-") {
            let rng = inp.get("rng").and_then(Value::as_f64).ok_or_else(|| format!("{id}: missing rng"))?;
            let chances = req_arr(inp, "groupChancesPercent", id)?;
            let mut groups = Vec::with_capacity(chances.len());
            for (idx, cv) in chances.iter().enumerate() {
                let chance = cv.as_f64().ok_or_else(|| format!("{id}: bad chance at {idx}"))?;
                groups.push(ExtractableProductGroup {
                    single: Some(ExtractableItemAmount {
                        self_id: 1000 + i32::try_from(idx).map_err(|_| format!("{id}: group index overflow"))?,
                        amount: 1,
                    }),
                    items: Vec::new(),
                    chance,
                });
            }
            let got = roll_products(&groups, rng);
            let want_prods = req_arr(exp, "products", id)?;
            if got.len() != want_prods.len() {
                return Err(format!("{id}: roll_products({rng})={got:?} len != {}", want_prods.len()));
            }
            for (g, w) in got.iter().zip(want_prods.iter()) {
                let wi = i32::try_from(req_i64(w, "item", id)?).map_err(|_| format!("{id}: item overflow"))?;
                let wa = i32::try_from(req_i64(w, "amount", id)?).map_err(|_| format!("{id}: amount overflow"))?;
                if g.self_id != wi || g.amount != wa {
                    return Err(format!("{id}: roll_products({rng}) item {g:?} != ({wi},{wa})"));
                }
            }
            fish_exec += 1;
        } else {
            return Err(format!("unhandled fishing.extractable_catch vector id '{id}'"));
        }
    }
    if fish_exec != 25 || fish_skip != 0 {
        return Err(format!("fishing total exec={fish_exec} skip={fish_skip} (want 25/0)"));
    }

    let rift_vecs = rule_vectors(&doc, "rift.diamond_exchange")?;
    let (mut rift_exec, rift_skip) = (0usize, 0usize);
    for v in &rift_vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if id == "diamond-catalog-census" {
            let want_n = req_i64(exp, "npcs", id)?;
            let want_ids: Vec<u32> = req_arr(exp, "npcIds", id)?
                .iter()
                .map(|x| u32::try_from(x.as_u64().ok_or_else(|| format!("{id}: bad npcId"))?).map_err(|_| format!("{id}: npcId overflow")))
                .collect::<Result<_, _>>()?;
            if i64::try_from(DIAMOND_EXCHANGE_NPCS.len()).ok() != Some(want_n)
                || DIAMOND_EXCHANGE_NPCS != want_ids.as_slice()
            {
                return Err(format!("{id}: DIAMOND_EXCHANGE_NPCS mismatch vs {want_ids:?}"));
            }
            rift_exec += 1;
        } else if id.starts_with("exchange-") {
            let out = check_diamond_exchange(
                req_bool(inp, "nearNpc", id)?,
                req_bool(inp, "inCatalog", id)?,
                req_bool(inp, "busy", id)?,
                req_i64(inp, "diamondsHeld", id)?,
                req_i64(inp, "cost", id)?,
                req_bool(inp, "recipeExists", id)?,
                req_bool(inp, "rewardStackable", id)?,
                req_bool(inp, "freeSlot", id)?,
                req_i64(inp, "currentLoad", id)?,
                req_i64(inp, "deltaMass", id)?,
                req_i64(inp, "maxLoad", id)?,
            );
            if req_bool(exp, "ok", id)? != out.ok
                || req_i64(exp, "diamondsAfter", id)? != out.diamonds_after
                || req_i64(exp, "scrollsAfter", id)? != out.scrolls_after
                || req_i64(exp, "scrollMass", id)? != out.scroll_mass
            {
                return Err(format!("{id}: check_diamond_exchange={out:?} != {exp}"));
            }
            rift_exec += 1;
        } else if id == "conservation" {
            let cases_json = req_arr(inp, "cases", id)?;
            let mut cases = Vec::with_capacity(cases_json.len());
            for c in cases_json {
                cases.push((
                    req_i64(c, "cost", id)?,
                    req_i64(c, "diamondsBefore", id)?,
                    req_i64(c, "diamondsAfter", id)?,
                    req_i64(c, "scrollsBefore", id)?,
                    req_i64(c, "scrollsAfter", id)?,
                ));
            }
            let (all_conserved, no_neg, reward) = check_diamond_conservation(&cases)
                .ok_or_else(|| format!("{id}: empty conservation cases"))?;
            if req_bool(exp, "allConserved", id)? != all_conserved
                || req_bool(exp, "noNegativeDiamonds", id)? != no_neg
                || reward != Some(req_i64(exp, "rewardCount", id)?)
            {
                return Err(format!("{id}: check_diamond_conservation=({all_conserved},{no_neg},{reward:?}) != {exp}"));
            }
            rift_exec += 1;
        } else {
            return Err(format!("unhandled rift.diamond_exchange vector id '{id}'"));
        }
    }
    if rift_exec + rift_skip != rift_vecs.len() || rift_exec != 8 || rift_skip != 0 {
        return Err(format!("rift.diamond_exchange exec={rift_exec} skip={rift_skip} total={}", rift_vecs.len()));
    }

    Ok(((fish_exec, fish_skip), (rift_exec, rift_skip)))
}

fn audit_grand_boss_catalog(config: &OracleConfig) -> Result<String, String> {
    let ref_doc = read_json_file(
        &config
            .repo_root
            .join("verification")
            .join("c4")
            .join("data-audit")
            .join("grand-boss-lisvus-reference.json"),
    )?;
    let data_doc = read_json_file(&config.data_dir.join("RaidBoss").join("c4_grand_bosses.json"))?;
    let ref_npcs = ref_doc
        .get("npcs")
        .and_then(Value::as_array)
        .ok_or_else(|| "grand-boss-lisvus-reference.json missing npcs[]".to_string())?;
    let data_npcs = data_doc
        .get("npcs")
        .and_then(Value::as_array)
        .ok_or_else(|| "data/RaidBoss/c4_grand_bosses.json missing npcs[]".to_string())?;
    if ref_npcs.is_empty() {
        return Err("grand-boss-lisvus-reference.json npcs[] is empty".to_string());
    }
    let mut by_id: HashMap<i64, &Value> = HashMap::with_capacity(data_npcs.len());
    for row in data_npcs {
        let id = row
            .get("selfId")
            .and_then(Value::as_i64)
            .ok_or_else(|| "c4_grand_bosses.json row missing selfId".to_string())?;
        if by_id.insert(id, row).is_some() {
            return Err(format!("c4_grand_bosses.json duplicate selfId {id}"));
        }
    }
    if ref_npcs.len() != data_npcs.len() {
        return Err(format!(
            "grand boss catalog count mismatch: ref={} data={}",
            ref_npcs.len(),
            data_npcs.len()
        ));
    }
    let mut seen_ref_ids = HashSet::with_capacity(ref_npcs.len());
    let mut mismatches = Vec::new();
    for r in ref_npcs {
        let id = r
            .get("selfId")
            .and_then(Value::as_i64)
            .ok_or_else(|| "grand-boss ref row missing selfId".to_string())?;
        if !seen_ref_ids.insert(id) {
            return Err(format!("grand-boss-lisvus-reference.json duplicate selfId {id}"));
        }
        let Some(d) = by_id.get(&id) else {
            mismatches.push(format!("{id}:missing_in_data"));
            continue;
        };
        let r_lvl = r.get("level").and_then(Value::as_i64);
        let d_lvl = d.get("template").and_then(|t| t.get("level")).and_then(Value::as_i64);
        let r_hp = r.get("vitals").and_then(|v| v.get("hp")).and_then(Value::as_f64);
        let d_hp = d.get("vitals").and_then(|v| v.get("maxHp")).and_then(Value::as_f64);
        let r_mp = r.get("vitals").and_then(|v| v.get("mp")).and_then(Value::as_f64);
        let d_mp = d.get("vitals").and_then(|v| v.get("maxMp")).and_then(Value::as_f64);
        if r_lvl.zip(d_lvl).is_none_or(|(a, b)| a != b)
            || r_hp.zip(d_hp).is_none_or(|(a, b)| !((a - b).abs() <= 1.0))
            || r_mp.zip(d_mp).is_none_or(|(a, b)| !((a - b).abs() <= 1.0))
        {
            mismatches.push(format!(
                "{id}:lvl({d_lvl:?}!={r_lvl:?})/hp({d_hp:?}!={r_hp:?})/mp({d_mp:?}!={r_mp:?})"
            ));
        }
        for stat_k in ["pAtk", "pDef", "mAtk", "mDef", "atkSpd", "castSpd"] {
            let rv = r.get("stats").and_then(|s| s.get(stat_k)).and_then(Value::as_f64);
            let dv = d.get("stats").and_then(|s| s.get(stat_k)).and_then(Value::as_f64);
            if rv.zip(dv).is_none_or(|(a, b)| !((a - b).abs() <= 1.0)) {
                mismatches.push(format!("{id}:stats.{stat_k}({dv:?}!={rv:?})"));
            }
        }
        for spd_k in ["walk", "run"] {
            let rv = r.get("speed").and_then(|s| s.get(spd_k)).and_then(Value::as_f64);
            let dv = d.get("speed").and_then(|s| s.get(spd_k)).and_then(Value::as_f64);
            if rv.zip(dv).is_none_or(|(a, b)| !((a - b).abs() <= 1.0)) {
                mismatches.push(format!("{id}:speed.{spd_k}({dv:?}!={rv:?})"));
            }
        }
    }
    if !mismatches.is_empty() {
        return Err(format!(
            "grand boss catalog drift vs grand-boss-lisvus-reference.json: {mismatches:?}"
        ));
    }
    // Verify all reference npcSkills tuples are covered by data skillRows.
    let ref_skills = req_arr(&ref_doc, "npcSkills", "grand-boss-lisvus-reference.json")?;
    let data_skills = req_arr(&data_doc, "skillRows", "c4_grand_bosses.json")?;
    let mut data_skill_set: HashSet<(i64, i64, i64)> = HashSet::with_capacity(data_skills.len());
    for row in data_skills {
        data_skill_set.insert((
            req_i64(row, "npcId", "skillRows")?,
            req_i64(row, "skillId", "skillRows")?,
            req_i64(row, "level", "skillRows")?,
        ));
    }
    for row in ref_skills {
        let key = (
            req_i64(row, "npcId", "npcSkills")?,
            req_i64(row, "skillId", "npcSkills")?,
            req_i64(row, "level", "npcSkills")?,
        );
        if !data_skill_set.contains(&key) {
            return Err(format!("c4_grand_bosses.json skillRows missing ref npcSkill {key:?}"));
        }
    }
    // Verify spawn.grand_boss_respawn vectors + overlay respawnHours/minions/ambient/orfenZone.
    let sr_doc = read_json_file(
        &config
            .repo_root
            .join("verification")
            .join("c4")
            .join("oracle-vectors")
            .join("spawn-respawn.json"),
    )?;
    let gbr_vecs = rule_vectors(&sr_doc, "spawn.grand_boss_respawn")?;
    let (mut gbr_exec, mut gbr_skip) = (0usize, 0usize);
    for v in &gbr_vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if id == "raid-boss-state-schema" {
            // Descriptive schema metadata vector (no pure-core respawn formula input).
            gbr_skip += 1;
            continue;
        }
        if id == "grand-boss-respawn-audit" {
            let want_rh = exp.get("respawnHours").and_then(Value::as_object).ok_or_else(|| format!("{id}: missing expected.respawnHours"))?;
            let data_rh = data_doc.get("respawnHours").and_then(Value::as_object).ok_or_else(|| format!("{id}: missing data.respawnHours"))?;
            if data_rh != want_rh {
                return Err(format!("{id}: respawnHours mismatch: data={data_rh:?} want={want_rh:?}"));
            }
            let minions_len = req_arr(&data_doc, "minions", id)?.len();
            let ambient_len = req_arr(&data_doc, "ambientSpawns", id)?.len();
            let locs_len = data_doc
                .get("locations")
                .and_then(Value::as_object)
                .ok_or_else(|| format!("{id}: missing/bad object 'locations'"))?
                .len();
            let zone_len = req_arr(&data_doc, "orfenZone", id)?.len();
            let has_lair = data_doc.get("orfenLair").is_some_and(Value::is_object);
            if i64::try_from(minions_len).ok() != Some(req_i64(exp, "minions", id)?)
                || i64::try_from(ambient_len).ok() != Some(req_i64(exp, "ambientSpawns", id)?)
                || i64::try_from(locs_len).ok() != Some(req_i64(exp, "locations", id)?)
                || i64::try_from(zone_len).ok() != Some(req_i64(exp, "orfenZonePoints", id)?)
                || has_lair != req_bool(exp, "orfenLair", id)?
            {
                return Err(format!("{id}: overlay census mismatch minions={minions_len} ambient={ambient_len} locs={locs_len} zone={zone_len} lair={has_lair}"));
            }
            gbr_exec += 1;
            continue;
        }
        if id.starts_with("boss-") {
            let npc_id = u32::try_from(req_i64(inp, "npcId", id)?).map_err(|_| format!("{id}: npcId overflow"))?;
            let roll = inp.get("roll").and_then(Value::as_f64).ok_or_else(|| format!("{id}: missing roll"))?;
            let want_hours = req_arr(exp, "hours", id)?;
            if want_hours.len() != 2 {
                return Err(format!("{id}: expected.hours len != 2"));
            }
            let h0 = u32::try_from(want_hours[0].as_i64().ok_or_else(|| format!("{id}: bad hours[0]"))?).map_err(|_| format!("{id}: hours[0] overflow"))?;
            let h1 = u32::try_from(want_hours[1].as_i64().ok_or_else(|| format!("{id}: bad hours[1]"))?).map_err(|_| format!("{id}: hours[1] overflow"))?;
            if grand_boss_respawn_hours(npc_id) != Some((h0, h1)) {
                return Err(format!("{id}: grand_boss_respawn_hours({npc_id}) mismatch vs ({h0},{h1})"));
            }
            let got_delay = compute_grand_boss_respawn_delay_ms(npc_id, roll);
            let want_delay = u64::try_from(req_i64(exp, "delayMs", id)?).map_err(|_| format!("{id}: delayMs overflow"))?;
            if got_delay != Some(want_delay) {
                return Err(format!("{id}: compute_grand_boss_respawn_delay_ms({npc_id},{roll})={got_delay:?} != {want_delay}"));
            }
            gbr_exec += 1;
            continue;
        }
        if id == "non-grand-boss-12002" || id == "ordinary-npc-20001" {
            let npc_id = u32::try_from(req_i64(inp, "npcId", id)?).map_err(|_| format!("{id}: npcId overflow"))?;
            let roll = inp.get("roll").and_then(Value::as_f64).ok_or_else(|| format!("{id}: missing roll"))?;
            if grand_boss_respawn_hours(npc_id).is_some()
                || compute_grand_boss_respawn_delay_ms(npc_id, roll).is_some()
            {
                return Err(format!("{id}: non-Grand-Boss {npc_id} must return None"));
            }
            gbr_exec += 1;
            continue;
        }
        return Err(format!("unhandled spawn.grand_boss_respawn vector id '{id}'"));
    }
    if gbr_exec + gbr_skip != gbr_vecs.len() || gbr_exec != 12 || gbr_skip != 1 {
        return Err(format!("spawn.grand_boss_respawn exec={gbr_exec} skip={gbr_skip} total={}", gbr_vecs.len()));
    }
    let syms = ["grand_boss_respawn_hours", "compute_grand_boss_respawn_delay_ms"];
    let wired = layer1_server_uses_crate_symbols(&config.repo_root, "l2_world_data", &syms)?;
    if wired.len() != syms.len() {
        return Err(format!("missing l2_world_data grand-boss respawn wiring in Layer-1 server: {wired:?}"));
    }
    Ok(format!(
        "c4_grand_bosses.json matched {}/{} Grand Bosses (level/vitals/stats/speed), {}/{} npcSkills, respawnHours+delay vecs={gbr_exec}/{}, wired={}/{}",
        ref_npcs.len(),
        data_npcs.len(),
        ref_skills.len(),
        data_skills.len(),
        gbr_vecs.len(),
        wired.len(),
        syms.len()
    ))
}

struct RaidSpawnCatalogAudit {
    standard_count: usize,
    low_level_count: usize,
    minion_row_count: usize,
    kutus_spot: (i32, i32, i32),
    pan_dryad_spot: (i32, i32, i32),
    kutus_minions: Vec<(i32, usize)>,
}

fn load_npc_templates_map(data_dir: &Path) -> Result<(HashMap<i32, Value>, HashSet<i32>), String> {
    let npcs_dir = data_dir.join("Npcs");
    let entries = fs::read_dir(&npcs_dir)
        .map_err(|e| format!("read_dir {}: {e}", npcs_dir.display()))?;
    let mut files = Vec::new();
    for entry in entries {
        let path = entry.map_err(|e| format!("read_dir entry: {e}"))?.path();
        if path.extension().and_then(|s| s.to_str()) == Some("json") && path.is_file() {
            files.push(path);
        }
    }
    files.sort();
    let mut templates = HashMap::new();
    let mut raid_boss_ids = HashSet::new();
    for path in files {
        let val = read_json_file(&path)?;
        let Some(arr) = val.as_array() else {
            continue;
        };
        for row in arr {
            let Some(sid_i64) = row.get("selfId").and_then(Value::as_i64) else {
                continue;
            };
            let sid = i32::try_from(sid_i64)
                .map_err(|_| format!("{}: selfId out of i32: {sid_i64}", path.display()))?;
            if row
                .get("template")
                .and_then(|t| t.get("raidBoss"))
                .and_then(Value::as_bool)
                == Some(true)
            {
                raid_boss_ids.insert(sid);
            }
            templates.insert(sid, row.clone());
        }
    }
    Ok((templates, raid_boss_ids))
}

fn audit_raid_boss_spawns_catalog(data_dir: &Path) -> Result<RaidSpawnCatalogAudit, String> {
    let (templates, raid_boss_tmpl_ids) = load_npc_templates_map(data_dir)?;
    let parse_spawn_file = |fname: &str, seen: &mut HashSet<i32>| -> Result<(usize, HashMap<i32, (i32, i32, i32)>), String> {
        let path = data_dir.join("Npcs").join("Spawns").join(fname);
        let root = read_json_file(&path)?;
        let groups = root
            .as_array()
            .ok_or_else(|| format!("{fname}: root must be an array"))?;
        let mut count = 0usize;
        let mut spots = HashMap::new();
        for g in groups {
            let spawns = g
                .get("spawns")
                .and_then(Value::as_array)
                .ok_or_else(|| format!("{fname}: group missing spawns[]"))?;
            for s in spawns {
                let sid_i64 = req_i64(s, "selfId", fname)?;
                let sid = i32::try_from(sid_i64)
                    .map_err(|_| format!("{fname}: selfId out of i32: {sid_i64}"))?;
                if !seen.insert(sid) {
                    return Err(format!("{fname}: duplicate raid boss spawn selfId={sid}"));
                }
                if !templates.contains_key(&sid) {
                    return Err(format!("{fname}: spawn selfId={sid} missing NPC template"));
                }
                if !raid_boss_tmpl_ids.contains(&sid) {
                    return Err(format!("{fname}: spawn selfId={sid} template.raidBoss != true"));
                }
                let total = req_i64(s, "total", fname)?;
                let respawn = req_i64(s, "respawn", fname)?;
                let bias = req_i64(s, "bias", fname)?;
                if total < 1 || respawn <= 0 || bias < 0 {
                    return Err(format!(
                        "{fname}: spawn selfId={sid} invalid total={total} respawn={respawn} bias={bias}"
                    ));
                }
                let coords = req_arr(s, "coords", fname)?;
                if coords.is_empty() {
                    return Err(format!("{fname}: spawn selfId={sid} has empty coords"));
                }
                let mut first_spot = None;
                for c in coords {
                    let x = i32::try_from(req_i64(c, "locX", fname)?)
                        .map_err(|_| format!("{fname}: selfId={sid} locX out of i32"))?;
                    let y = i32::try_from(req_i64(c, "locY", fname)?)
                        .map_err(|_| format!("{fname}: selfId={sid} locY out of i32"))?;
                    let z = i32::try_from(req_i64(c, "locZ", fname)?)
                        .map_err(|_| format!("{fname}: selfId={sid} locZ out of i32"))?;
                    if first_spot.is_none() {
                        first_spot = Some((x, y, z));
                    }
                }
                spots.insert(sid, first_spot.ok_or_else(|| format!("{fname}: missing coord"))?);
                count += 1;
            }
        }
        if count == 0 {
            return Err(format!("{fname}: 0 raid boss spawns"));
        }
        Ok((count, spots))
    };

    let mut seen_ids = HashSet::new();
    let (standard_count, std_spots) = parse_spawn_file("c4_raid_bosses.json", &mut seen_ids)?;
    let (low_level_count, low_spots) = parse_spawn_file("c4_low_level_raid_bosses.json", &mut seen_ids)?;
    if seen_ids != raid_boss_tmpl_ids {
        let missing: Vec<i32> = raid_boss_tmpl_ids.difference(&seen_ids).copied().collect();
        return Err(format!(
            "raid boss spawn set ({}) != template.raidBoss set ({}), missing={missing:?}",
            seen_ids.len(),
            raid_boss_tmpl_ids.len()
        ));
    }

    let min_path = data_dir.join("Npcs").join("Minions").join("c4_raid_bosses.json");
    let min_root = read_json_file(&min_path)?;
    let min_arr = min_root
        .as_array()
        .ok_or_else(|| "Minions/c4_raid_bosses.json root must be array".to_string())?;
    if min_arr.is_empty() {
        return Err("Minions/c4_raid_bosses.json is empty".to_string());
    }
    let mut kutus_minions = Vec::new();
    for row in min_arr {
        let boss_id = i32::try_from(req_i64(row, "bossId", "Minions/c4_raid_bosses.json")?)
            .map_err(|_| "minion bossId out of i32".to_string())?;
        let minion_id = i32::try_from(req_i64(row, "minionId", "Minions/c4_raid_bosses.json")?)
            .map_err(|_| "minion minionId out of i32".to_string())?;
        let min_n = req_i64(row, "min", "Minions/c4_raid_bosses.json")?;
        let max_n = req_i64(row, "max", "Minions/c4_raid_bosses.json")?;
        if !seen_ids.contains(&boss_id) {
            return Err(format!("Minions/c4_raid_bosses.json: bossId={boss_id} not in raid spawns"));
        }
        if !templates.contains_key(&minion_id) {
            return Err(format!("Minions/c4_raid_bosses.json: minionId={minion_id} missing template"));
        }
        if min_n < 1 || max_n < min_n {
            return Err(format!("Minions/c4_raid_bosses.json: boss={boss_id} minion={minion_id} bad [{min_n}, {max_n}]"));
        }
        if boss_id == RAID_KUTUS_ID {
            let expected_min = usize::try_from(min_n)
                .map_err(|_| format!("Kutus minion min overflow: {min_n}"))?;
            kutus_minions.push((minion_id, expected_min));
        }
    }

    let kutus_spot = std_spots
        .get(&RAID_KUTUS_ID)
        .copied()
        .ok_or_else(|| format!("Greyclaw Kutus ({RAID_KUTUS_ID}) missing from c4_raid_bosses.json"))?;
    let pan_dryad_spot = low_spots
        .get(&RAID_PAN_DRYAD_ID)
        .copied()
        .ok_or_else(|| format!("Pan Dryad ({RAID_PAN_DRYAD_ID}) missing from c4_low_level_raid_bosses.json"))?;
    if kutus_minions.is_empty() {
        return Err(format!("Greyclaw Kutus ({RAID_KUTUS_ID}) has 0 minion definitions"));
    }

    Ok(RaidSpawnCatalogAudit {
        standard_count,
        low_level_count,
        minion_row_count: min_arr.len(),
        kutus_spot,
        pan_dryad_spot,
        kutus_minions,
    })
}

fn audit_raid_entity_balance_affected_templates(
    data_dir: &Path,
    exp: &Value,
    id: &str,
) -> Result<(), String> {
    let (mut templates, raid_boss_ids) = load_npc_templates_map(data_dir)?;
    let gb_doc = read_json_file(&data_dir.join("RaidBoss").join("c4_grand_bosses.json"))?;
    if let Some(npcs) = gb_doc.get("npcs").and_then(Value::as_array) {
        for r in npcs {
            if let Some(sid_i64) = r.get("selfId").and_then(Value::as_i64) {
                let sid = i32::try_from(sid_i64)
                    .map_err(|_| format!("{id}: grand boss selfId out of i32: {sid_i64}"))?;
                templates.entry(sid).or_insert_with(|| r.clone());
            }
        }
    }
    let mut minion_ids = HashSet::new();
    for fname in ["c4_raid_bosses.json", "c4_group_leaders.json"] {
        let arr = read_json_file(&data_dir.join("Npcs").join("Minions").join(fname))?;
        for row in arr.as_array().ok_or_else(|| format!("{id}: {fname} not array"))? {
            let mid = i32::try_from(req_i64(row, "minionId", id)?)
                .map_err(|_| format!("{id}: minionId out of i32"))?;
            minion_ids.insert(mid);
        }
    }
    for row in gb_doc
        .get("minions")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{id}: c4_grand_bosses.json missing minions[]"))?
    {
        let mid = i32::try_from(req_i64(row, "minionId", id)?)
            .map_err(|_| format!("{id}: grand boss minionId out of i32"))?;
        minion_ids.insert(mid);
    }

    let mut unresolved: Vec<i64> = minion_ids
        .iter()
        .filter(|mid| !templates.contains_key(mid))
        .map(|&mid| i64::from(mid))
        .collect();
    unresolved.sort_unstable();
    let resolved_minions: HashSet<i32> = minion_ids
        .iter()
        .copied()
        .filter(|mid| templates.contains_key(mid))
        .collect();
    let union_count = raid_boss_ids.union(&resolved_minions).count();

    let want_rb = usize::try_from(req_i64(exp, "raidBossRows", id)?).map_err(|_| format!("{id}: bad raidBossRows"))?;
    let want_min = usize::try_from(req_i64(exp, "minionIds", id)?).map_err(|_| format!("{id}: bad minionIds"))?;
    let want_res = usize::try_from(req_i64(exp, "minionIdsResolvedToTemplates", id)?)
        .map_err(|_| format!("{id}: bad minionIdsResolvedToTemplates"))?;
    let want_union = usize::try_from(req_i64(exp, "affectedUnion", id)?)
        .map_err(|_| format!("{id}: bad affectedUnion"))?;
    let want_unresolved: Vec<i64> = req_arr(exp, "unresolvedMinionIds", id)?
        .iter()
        .map(|v| v.as_i64().ok_or_else(|| format!("{id}: non-int unresolvedMinionIds entry {v}")))
        .collect::<Result<_, _>>()?;
    if raid_boss_ids.len() != want_rb
        || minion_ids.len() != want_min
        || resolved_minions.len() != want_res
        || unresolved != want_unresolved
        || union_count != want_union
    {
        return Err(format!(
            "{id}: census mismatch got(rb={}, min={}, res={}, unres={unresolved:?}, union={union_count}) want(rb={want_rb}, min={want_min}, res={want_res}, unres={want_unresolved:?}, union={want_union})",
            raid_boss_ids.len(),
            minion_ids.len(),
            resolved_minions.len()
        ));
    }

    let scale = exp.get("scale").and_then(Value::as_f64).ok_or_else(|| format!("{id}: missing scale"))?;
    let sample = exp.get("sample10001").ok_or_else(|| format!("{id}: missing sample10001"))?;
    let s_raw = sample.get("raw").ok_or_else(|| format!("{id}: missing sample10001.raw"))?;
    let s_weak = sample.get("weakened").ok_or_else(|| format!("{id}: missing sample10001.weakened"))?;
    let kutus = templates
        .get(&RAID_KUTUS_ID)
        .ok_or_else(|| format!("{id}: template {RAID_KUTUS_ID} missing"))?;
    for (section, field) in [
        ("stats", "pAtk"),
        ("stats", "pDef"),
        ("stats", "mAtk"),
        ("stats", "mDef"),
        ("vitals", "maxHp"),
        ("vitals", "revHp"),
    ] {
        let actual_raw = kutus
            .get(section)
            .and_then(|s| s.get(field))
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("{id}: template {RAID_KUTUS_ID} missing {section}.{field}"))?;
        let vec_raw = s_raw
            .get(field)
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("{id}: sample10001.raw missing {field}"))?;
        let want_weak = req_i64(s_weak, field, id)?;
        if (actual_raw - vec_raw).abs() > 1e-9 {
            return Err(format!("{id}: sample10001.{field} raw={actual_raw} != vector {vec_raw}"));
        }
        let got_weak = weaken_raid_stat(actual_raw, scale);
        if got_weak != Some(want_weak) {
            return Err(format!("{id}: sample10001.{field} weaken({actual_raw},{scale})={got_weak:?} != {want_weak}"));
        }
    }
    Ok(())
}

fn audit_raid_entity_balance_vectors(config: &OracleConfig) -> Result<(usize, usize), String> {
    let vectors_dir = config.repo_root.join("verification").join("c4").join("oracle-vectors");
    let doc = read_json_file(&vectors_dir.join("npc-content-audit.json"))?;
    let vecs = rule_vectors(&doc, "npc.raid_entity_balance")?;
    let mut exec_n = 0usize;
    for v in &vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if id == "affected-templates" {
            audit_raid_entity_balance_affected_templates(&config.data_dir, exp, id)?;
            exec_n += 1;
            continue;
        }
        if id == "negative-controls" {
            let cases = req_arr(inp, "cases", id)?;
            if cases.is_empty() {
                return Err(format!("{id}: empty negative-controls cases"));
            }
            let want_max_hp = req_i64(exp, "maxHpWeakened", id)?;
            for c in cases {
                let field = req_str(c, "field", id)?;
                let val = c.get("value").and_then(Value::as_f64).ok_or_else(|| format!("{id}: missing value"))?;
                if field == "maxHp" {
                    if !is_raid_weakened_field(field) || weaken_raid_stat(val, 0.75) != Some(want_max_hp) {
                        return Err(format!("{id}: maxHp control mismatch for val={val}"));
                    }
                } else if field == "maxMp" || field == "exp" {
                    if is_raid_weakened_field(field) {
                        return Err(format!("{id}: field {field} must NOT be raid-weakened"));
                    }
                } else {
                    return Err(format!("{id}: unexpected negative-control field {field}"));
                }
            }
            exec_n += 1;
            continue;
        }
        if id.starts_with("weaken-") {
            let field = req_str(inp, "field", id)?;
            let raw = inp.get("rawValue").and_then(Value::as_f64).ok_or_else(|| format!("{id}: missing rawValue"))?;
            let scale = inp.get("scale").and_then(Value::as_f64).ok_or_else(|| format!("{id}: missing scale"))?;
            if !is_raid_weakened_field(field) {
                return Err(format!("{id}: field {field} expected raid-weakened"));
            }
            let got = weaken_raid_stat(raw, scale);
            let want = req_i64(exp, "weakened", id)?;
            if got != Some(want) {
                return Err(format!("{id}: weaken_raid_stat({raw},{scale})={got:?} != {want}"));
            }
            exec_n += 1;
            continue;
        }
        return Err(format!("unhandled npc.raid_entity_balance vector id {id}"));
    }
    let skip_n = vecs.len().saturating_sub(exec_n);
    if exec_n != vecs.len() || exec_n != 8 {
        return Err(format!("npc.raid_entity_balance exec={exec_n} skip={skip_n} total={}", vecs.len()));
    }
    Ok((exec_n, skip_n))
}

fn read_npc_hp_status(
    client: &mut C4WireClient,
    object_id: i32,
    x: i32,
    y: i32,
    z: i32,
    timeout: Duration,
) -> Result<(i64, i64), String> {
    let seq = client.next_seq();
    client.action(object_id, x, y, z, false)?;
    let su_pkt = client
        .wait_packet(seq, timeout, |p| {
            p.opcode == Some(0x0e)
                && decode_status_update(&p.body).is_ok_and(|su| su.object_id == object_id)
        })
        .map_err(|e| format!("read_npc_hp_status oid={object_id} wait 0x0e: {e}"))?;
    let su = decode_status_update(&su_pkt.body)
        .map_err(|e| format!("decode StatusUpdate(0x0e) for oid={object_id}: {e:?}"))?;
    let cur_hp = su
        .attrs
        .iter()
        .find(|(attr, _)| *attr == 9)
        .map(|(_, val)| i64::from(*val))
        .ok_or_else(|| format!("StatusUpdate(0x0e) for oid={object_id} missing CUR_HP(9): {:?}", su.attrs))?;
    let max_hp = su
        .attrs
        .iter()
        .find(|(attr, _)| *attr == 10)
        .map(|(_, val)| i64::from(*val))
        .ok_or_else(|| format!("StatusUpdate(0x0e) for oid={object_id} missing MAX_HP(10): {:?}", su.attrs))?;
    Ok((cur_hp, max_hp))
}

fn packet_attack_actor_id(body: &[u8]) -> Option<i32> {
    (body.len() >= 5 && body[0] == 0x05)
        .then(|| i32::from_le_bytes([body[1], body[2], body[3], body[4]]))
}

fn packet_move_object_id(body: &[u8]) -> Option<i32> {
    (body.len() >= 5 && body[0] == 0x01)
        .then(|| i32::from_le_bytes([body[1], body[2], body[3], body[4]]))
}

fn read_template_raw_max_hp(data_dir: &Path, file_name: &str, template_id: i32) -> Result<(i64, f64), String> {
    let doc = read_json_file(&data_dir.join("Npcs").join(file_name))?;
    let val = doc
        .as_array()
        .and_then(|arr| arr.iter().find(|r| r.get("selfId").and_then(Value::as_i64) == Some(i64::from(template_id))))
        .and_then(|r| r.get("vitals"))
        .and_then(|v| v.get("maxHp"))
        .ok_or_else(|| format!("template {template_id} missing vitals.maxHp in data/Npcs/{file_name}"))?;
    let as_int = val
        .as_i64()
        .ok_or_else(|| format!("template {template_id} vitals.maxHp in data/Npcs/{file_name} is not an integer: {val}"))?;
    let as_float = val
        .as_f64()
        .ok_or_else(|| format!("template {template_id} vitals.maxHp in data/Npcs/{file_name} is not finite f64: {val}"))?;
    Ok((as_int, as_float))
}

fn sample_raid_max_hps_on_port(
    client: &mut C4WireClient,
    kutus_spot: (i32, i32, i32),
    pan_spot: (i32, i32, i32),
    timeout: Duration,
) -> Result<(i64, i64, i64, i32, i32, i32), String> {
    let seq_k = teleport_and_appear(client, kutus_spot.0, kutus_spot.1, kutus_spot.2, timeout)?;
    client.pump(Duration::from_millis(400));
    let kutus = client
        .packets_from(seq_k)
        .filter(|p| p.opcode == Some(0x16))
        .filter_map(|p| decode_npc_info_header(&p.body).ok())
        .find(|n| n.template_id == RAID_KUTUS_ID)
        .ok_or_else(|| format!("Greyclaw Kutus ({RAID_KUTUS_ID}) NpcInfo(0x16) not seen at {kutus_spot:?}"))?;
    let guard = client
        .packets_from(seq_k)
        .filter(|p| p.opcode == Some(0x16))
        .filter_map(|p| decode_npc_info_header(&p.body).ok())
        .find(|n| n.template_id == RAID_KUTUS_MINION_GUARD_ID)
        .ok_or_else(|| format!("Guard of Kutus ({RAID_KUTUS_MINION_GUARD_ID}) NpcInfo(0x16) not seen at {kutus_spot:?}"))?;
    let (_, kutus_max) = read_npc_hp_status(client, kutus.object_id, kutus.x, kutus.y, kutus.z, timeout)?;
    let (_, guard_max) = read_npc_hp_status(client, guard.object_id, guard.x, guard.y, guard.z, timeout)?;

    let seq_p = teleport_and_appear(client, pan_spot.0, pan_spot.1, pan_spot.2, timeout)?;
    client.pump(Duration::from_millis(400));
    let pan = client
        .packets_from(seq_p)
        .filter(|p| p.opcode == Some(0x16))
        .filter_map(|p| decode_npc_info_header(&p.body).ok())
        .find(|n| n.template_id == RAID_PAN_DRYAD_ID)
        .ok_or_else(|| format!("Pan Dryad ({RAID_PAN_DRYAD_ID}) NpcInfo(0x16) not seen at {pan_spot:?}"))?;
    let (pan_cur, pan_max) = read_npc_hp_status(client, pan.object_id, pan.x, pan.y, pan.z, timeout)?;
    if pan_max <= 0 || pan_cur != pan_max {
        return Err(format!("Pan Dryad ({RAID_PAN_DRYAD_ID}) not at full HP on spawn: {pan_cur}/{pan_max}"));
    }
    Ok((kutus_max, guard_max, pan_max, pan.object_id, pan.x, pan.y))
}

fn prepare_lv31_raid_wizard(
    game_port: u16,
    account: &str,
    char_name: &str,
    timeout: Duration,
) -> Result<C4WireClient, String> {
    let (mut wiz, ui) = login_or_create_char(game_port, account, char_name, HUMAN_MYSTIC_CLASS_ID, timeout)?;
    if ui.hp <= 0 {
        wiz.restart_point(0)?;
        wiz.pump(Duration::from_millis(300));
    }
    if ui.class_id != HUMAN_WIZARD_CLASS_ID {
        admin_set_level(&mut wiz, 20, timeout)?;
        admin_change_class(&mut wiz, HUMAN_WIZARD_CLASS_ID, timeout)?;
    }
    // Lv 31 == Kutus Lv 23 + 8 (exact safe level gap; Raid Curse only fires at > +8).
    admin_set_level(&mut wiz, 31, timeout)?;
    ph_admin_give_adena(&mut wiz, char_name, 1_000_000, timeout)?;
    let staff_oid = ph_admin_shop_buy(&mut wiz, "weapon-d", GHOST_STAFF_ID, 1, timeout)?
        .into_iter()
        .find(|i| i.item_id == GHOST_STAFF_ID)
        .map(|i| i.object_id)
        .ok_or_else(|| format!("Ghost Staff ({GHOST_STAFF_ID}) missing after admin_shop_buy"))?;
    wiz.use_item(staff_oid)?;
    for item_id in [437, 470, 2411, 2425, 2449] {
        if let Some(it) = ph_admin_shop_buy(&mut wiz, "armor-d", item_id, 1, timeout)?
            .into_iter()
            .find(|i| i.item_id == item_id)
        {
            wiz.use_item(it.object_id)?;
        }
    }
    let bss_items = ph_admin_shop_buy(
        &mut wiz,
        "supply-blessed-spiritshots",
        BLESSED_SPIRITSHOT_D_ID,
        500,
        timeout,
    )?;
    let total_bss: u64 = bss_items
        .iter()
        .filter(|i| i.item_id == BLESSED_SPIRITSHOT_D_ID)
        .map(|i| u64::from(i.amount))
        .sum();
    if total_bss < 500 {
        return Err(format!("Blessed Spiritshot D ({BLESSED_SPIRITSHOT_D_ID}) count too low: {total_bss}"));
    }
    wiz.auto_soulshot(BLESSED_SPIRITSHOT_D_ID, true)?;
    admin_full_buff(&mut wiz, timeout)?;
    wiz.pump(Duration::from_millis(200));
    Ok(wiz)
}

fn kill_char_for_arena_pk(
    killer: &mut C4WireClient,
    killer_name: &str,
    victim: &mut C4WireClient,
    db_path: &Path,
    spot: (i32, i32, i32),
    timeout: Duration,
) -> Result<(i32, i64, i64), String> {
    let victim_id = victim.actor_id().ok_or_else(|| "missing victim actor_id".to_string())?;
    let victim_exp_before = read_char_ro(db_path, ARENA_VICTIM_CHAR)?.exp;
    admin_teleport_and_appear(killer, spot.0, spot.1, spot.2, timeout)?;
    admin_teleport_and_appear(victim, spot.0 + 30, spot.1, spot.2, timeout)?;
    select_target(killer, victim_id, spot.0 + 30, spot.1, spot.2, timeout)?;
    let seq_atk = killer.next_seq();
    let seq_victim = victim.next_seq();
    let mut last_send = Instant::now() - Duration::from_secs(2);
    let mut last_msg: Option<String> = None;
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut killed = false;
    while Instant::now() < deadline {
        if last_send.elapsed() >= Duration::from_millis(1600) {
            killer.attack(victim_id, spot.0 + 30, spot.1, spot.2, true)?;
            last_send = Instant::now();
        }
        let _ = killer.poll_packet(Duration::from_millis(140));
        let _ = victim.poll_packet(Duration::from_millis(80));
        if let Some(txt) = killer
            .packets_from(seq_atk)
            .filter_map(|p| match p.opcode {
                Some(0x4a) => decode_speak(&p.body).ok().map(|s| format!("speak:{}", s.text)),
                Some(0x64) => decode_system_message(&p.body)
                    .ok()
                    .map(|m| format!("sysmsg:{}", m.message_id)),
                _ => None,
            })
            .last()
        {
            last_msg = Some(txt);
        }
        if killer
            .packets_from(seq_atk)
            .chain(victim.packets_from(seq_victim))
            .any(|p| p.opcode == Some(0x06) && decode_die(&p.body).is_ok_and(|d| d.object_id == victim_id))
        {
            killed = true;
            break;
        }
    }
    if !killed {
        return Err(format!("killer failed to kill victim at {spot:?} within 20s (last_msg={last_msg:?})"));
    }
    killer.pump(Duration::from_millis(250));
    let victim_exp_after = read_char_ro(db_path, ARENA_VICTIM_CHAR)?.exp;
    let victim_exp_delta = victim_exp_after - victim_exp_before;
    victim.restart_point(0)?;
    victim.pump(Duration::from_millis(300));
    let row = read_char_ro(db_path, killer_name)?;
    let killer_id = killer.actor_id().ok_or_else(|| "missing killer actor_id".to_string())?;
    let karma = latest_user_info_for(killer, killer_id, seq_atk)
        .map_or_else(|| i32::try_from(row.karma).unwrap_or(0), |ui| ui.karma);
    Ok((karma, row.pk, victim_exp_delta))
}

fn run_arena_giran_zone_live_probe(
    game_port: u16,
    db_path: &Path,
    vectors_dir: &Path,
    repo_root: &Path,
    timeout: Duration,
) -> Result<String, String> {
    let vec_n = audit_arena_giran_zone_vectors(vectors_dir)?;
    let syms = [
        "can_use_arena_manager",
        "arena_duel_transition",
        "evaluate_arena_combat_isolation",
    ];
    let wired = layer1_server_uses_crate_symbols(repo_root, "l2_hot_world_core", &syms)?;
    if wired.len() != syms.len() {
        return Err(format!("missing l2_hot_world_core arena kernels: {wired:?}"));
    }

    let (mut c_ak, _) = login_or_create_char(game_port, ARENA_KILLER_ACCOUNT, ARENA_KILLER_CHAR, 0, timeout)?;
    let (mut c_av, _) = match login_or_create_char(game_port, ARENA_VICTIM_ACCOUNT, ARENA_VICTIM_CHAR, 0, timeout) {
        Ok(pair) => pair,
        Err(e) => {
            c_ak.logout_graceful(Duration::from_secs(2));
            return Err(format!("arena victim login failed: {e}"));
        }
    };

    let res: Result<String, String> = (|| {
        let ak_id = c_ak.actor_id().ok_or_else(|| "missing c_ak actor_id".to_string())?;
        let av_id = c_av.actor_id().ok_or_else(|| "missing c_av actor_id".to_string())?;
        let init = read_char_ro(db_path, ARENA_KILLER_CHAR)?;
        if init.karma != 0 || init.pk != 0 {
            return Err(format!("arena killer precondition dirty: karma={} pk={}", init.karma, init.pk));
        }

        admin_set_level(&mut c_ak, 75, timeout)?;
        admin_full_buff(&mut c_ak, timeout)?;
        ph_admin_give_adena(&mut c_ak, ARENA_KILLER_CHAR, 600_000, timeout)?;
        let wpn_oid = ph_admin_shop_buy(&mut c_ak, "weapon-d", 123, 1, timeout)?
            .into_iter()
            .find(|i| i.item_id == 123)
            .map(|i| i.object_id)
            .ok_or_else(|| "weapon 123 missing after admin_shop_buy".to_string())?;
        c_ak.use_item(wpn_oid)?;
        c_ak.pump(Duration::from_millis(150));
        admin_set_level(&mut c_av, 10, timeout)?;

        // 1) All 4 C4 arenas: killing victim inside each arena yields 0 karma, 0 PK, and 0 victim XP loss.
        for &(arena_name, inside_spot, _) in ARENA_PK_SPOTS {
            let (karma_after, pk_after, victim_exp_delta) =
                kill_char_for_arena_pk(&mut c_ak, ARENA_KILLER_CHAR, &mut c_av, db_path, inside_spot, timeout)?;
            let row = read_char_ro(db_path, ARENA_KILLER_CHAR)?;
            if karma_after != 0 || row.karma != 0 || pk_after != 0 {
                return Err(format!(
                    "{arena_name} awarded karma/pk inside arena: wire_karma={karma_after} db_karma={} pk={pk_after}",
                    row.karma
                ));
            }
            if victim_exp_delta != 0 {
                return Err(format!(
                    "{arena_name} penalized victim EXP inside arena: delta={victim_exp_delta}"
                ));
            }
        }

        // 2) Giran Arena Manager (8225) lifecycle + inside-arena manager refusal + 3rd-party combat isolation.
        let html = talk_to_template_at(
            &mut c_ak,
            GIRAN_ARENA_MANAGER_ID,
            GIRAN_ARENA_MANAGER_SPOT.0,
            GIRAN_ARENA_MANAGER_SPOT.1,
            GIRAN_ARENA_MANAGER_SPOT.2,
            timeout,
        )?;
        if !html.contains("Giran Arena Manager") || !html.contains("arena select") {
            return Err(format!("unexpected Arena Manager HTML: {}", truncate_chars(&html, 180)));
        }
        let seq_heal = c_ak.next_seq();
        c_ak.bypass("arena heal")?;
        let heal_pkt = c_ak.wait_packet(seq_heal, timeout, |p| p.opcode == Some(0x0f))?;
        let heal_html = decode_npc_html_message(&heal_pkt.body)
            .map_err(|e| format!("decode idle arena heal HTML: {e:?}"))?
            .html;
        if !heal_html.contains("No active arena duel.") {
            return Err(format!("unexpected idle arena heal HTML: {}", truncate_chars(&heal_html, 180)));
        }

        let seq_sel = c_ak.next_seq();
        c_ak.bypass("arena select")?;
        let sel_pkt = c_ak.wait_packet(seq_sel, timeout, |p| p.opcode == Some(0x0f))?;
        let sel_html = decode_npc_html_message(&sel_pkt.body)
            .map_err(|e| format!("decode arena select HTML: {e:?}"))?
            .html;
        if !sel_html.contains("bypass -h arena enter") {
            return Err(format!("arena select HTML missing enter link: {}", truncate_chars(&sel_html, 180)));
        }

        let seq_ent = c_ak.next_seq();
        c_ak.bypass("arena enter")?;
        let ent_pkt = c_ak.wait_packet(seq_ent, timeout, |p| p.opcode == Some(0x0f))?;
        let ent_html = decode_npc_html_message(&ent_pkt.body)
            .map_err(|e| format!("decode arena enter HTML: {e:?}"))?
            .html;
        if !ent_html.contains("Entered Giran Arena. Press Go when ready to fight!") {
            return Err(format!("unexpected arena enter HTML: {}", truncate_chars(&ent_html, 180)));
        }
        let tp_in_pkt = c_ak.wait_packet(seq_ent, timeout, |p| {
            p.opcode == Some(0x28)
                && decode_teleport_to_location(&p.body).is_ok_and(|tp| tp.target_id == ak_id)
        })?;
        let tp_in = decode_teleport_to_location(&tp_in_pkt.body)
            .map_err(|e| format!("decode arena enter 0x28: {e:?}"))?;
        if !is_in_giran_arena(f64::from(tp_in.x), f64::from(tp_in.y), f64::from(tp_in.z)) {
            return Err(format!("arena enter teleport ({},{},{}) outside Giran Arena bounds", tp_in.x, tp_in.y, tp_in.z));
        }
        c_ak.pump(Duration::from_millis(200));

        // Negative control: manager heal must be refused while inside Giran Arena.
        let seq_in_heal = c_ak.next_seq();
        c_ak.bypass("arena heal")?;
        let in_heal_pkt = c_ak.wait_packet(seq_in_heal, timeout, |p| p.opcode == Some(0x0f))?;
        let in_heal_html = decode_npc_html_message(&in_heal_pkt.body)
            .map_err(|e| format!("decode inside-arena heal HTML: {e:?}"))?
            .html;
        if !in_heal_html.contains("Move closer to the Arena Manager outside the arena.") {
            return Err(format!("inside-arena heal was not refused: {}", truncate_chars(&in_heal_html, 180)));
        }

        // Start duel (`arena go`) and verify 3rd-party combat isolation rejects c_av attacking c_ak.
        let seq_go = c_ak.next_seq();
        c_ak.bypass("arena go")?;
        let go_pkt = c_ak.wait_packet(seq_go, timeout, |p| p.opcode == Some(0x0f))?;
        let go_html = decode_npc_html_message(&go_pkt.body)
            .map_err(|e| format!("decode arena go HTML: {e:?}"))?
            .html;
        if !go_html.contains("Duel started! Fight!") {
            return Err(format!("unexpected arena go HTML: {}", truncate_chars(&go_html, 180)));
        }
        admin_teleport_and_appear(&mut c_av, tp_in.x + 30, tp_in.y, tp_in.z, timeout)?;
        c_av.pump(Duration::from_millis(250));
        let seq_iso = c_av.next_seq();
        c_av.attack(ak_id, tp_in.x, tp_in.y, tp_in.z, true)?;
        c_av.wait_packet(seq_iso, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("3rd-party attack against active arena duelist was not refused with 0x25: {e}"))?;
        c_av.pump(Duration::from_millis(150));
        if c_av
            .packets_from(seq_iso)
            .any(|p| packet_attack_actor_id(&p.body) == Some(av_id))
        {
            return Err("3rd-party attacker emitted Attack(0x05) against active arena duelist".to_string());
        }

        let seq_lv = c_ak.next_seq();
        c_ak.bypass("arena leave")?;
        let lv_pkt = c_ak.wait_packet(seq_lv, timeout, |p| p.opcode == Some(0x0f))?;
        let lv_html = decode_npc_html_message(&lv_pkt.body)
            .map_err(|e| format!("decode arena leave HTML: {e:?}"))?
            .html;
        if !lv_html.contains("Left the Giran Arena duel.") {
            return Err(format!("unexpected arena leave HTML: {}", truncate_chars(&lv_html, 180)));
        }
        let tp_out_pkt = c_ak.wait_packet(seq_lv, timeout, |p| {
            p.opcode == Some(0x28)
                && decode_teleport_to_location(&p.body).is_ok_and(|tp| tp.target_id == ak_id)
        })?;
        let tp_out = decode_teleport_to_location(&tp_out_pkt.body)
            .map_err(|e| format!("decode arena leave 0x28: {e:?}"))?;
        if is_in_giran_arena(f64::from(tp_out.x), f64::from(tp_out.y), f64::from(tp_out.z)) {
            return Err(format!("arena leave teleport ({},{},{}) still inside Giran Arena bounds", tp_out.x, tp_out.y, tp_out.z));
        }

        // 3) Negative control: killing victim just outside Giran Arena MUST award karma > 0 and pk == 1.
        let giran_outside = ARENA_PK_SPOTS[0].2;
        if is_in_giran_arena(f64::from(giran_outside.0), f64::from(giran_outside.1), f64::from(giran_outside.2)) {
            return Err(format!("giran outside spot {giran_outside:?} unexpectedly inside arena"));
        }
        let (out_karma, out_pk, out_victim_exp_delta) =
            kill_char_for_arena_pk(&mut c_ak, ARENA_KILLER_CHAR, &mut c_av, db_path, giran_outside, timeout)?;
        let out_row = read_char_ro(db_path, ARENA_KILLER_CHAR)?;
        if out_karma <= 0 || out_row.karma <= 0 || out_pk != 1 {
            return Err(format!(
                "outside Giran Arena PK did not award karma/pk: wire_karma={out_karma} db_karma={} pk={out_pk}",
                out_row.karma
            ));
        }
        if out_victim_exp_delta >= 0 {
            return Err(format!(
                "outside Giran Arena PK did not penalize victim EXP: delta={out_victim_exp_delta}"
            ));
        }

        Ok(format!(
            "arena_vecs={vec_n}; wired={}/{} kernels; 4 arenas (0 karma/0 pk/0 exp loss); manager enter({},{},{})/inside-refusal/go/isolation-0x25/leave({},{},{}); outside PK karma={out_karma} pk={out_pk} victim_exp_delta={out_victim_exp_delta}",
            wired.len(),
            syms.len(),
            tp_in.x, tp_in.y, tp_in.z,
            tp_out.x, tp_out.y, tp_out.z,
        ))
    })();
    c_ak.logout_graceful(Duration::from_secs(2));
    c_av.logout_graceful(Duration::from_secs(2));
    res
}

fn run_raid_entity_balance_true_probe(
    config: &OracleConfig,
    game_port: u16,
    gremlin_max_hp_cell: Option<i64>,
    timeout: Duration,
) -> Result<(String, RaidSpawnCatalogAudit, (i64, i64, i64)), String> {
    let (vec_n, skip_n) = audit_raid_entity_balance_vectors(config)?;
    let wired = layer1_server_uses_crate_symbols(&config.repo_root, "l2_hot_world_core", &["weaken_raid_stat"])?;
    if !wired.contains("weaken_raid_stat") {
        return Err("missing weaken_raid_stat wiring in Layer-1 server".to_string());
    }
    let catalog = audit_raid_boss_spawns_catalog(&config.data_dir)?;

    let (gremlin_raw_hp, _) = read_template_raw_max_hp(&config.data_dir, "c4_mobius_monsters.json", GREMLIN_TEMPLATE_ID)?;
    let gremlin_live_hp = gremlin_max_hp_cell
        .ok_or_else(|| "missing live Gremlin (5198) MAX_HP negative-control sample".to_string())?;
    if gremlin_live_hp != gremlin_raw_hp {
        return Err(format!("non-raid Gremlin ({GREMLIN_TEMPLATE_ID}) MAX_HP={gremlin_live_hp} != raw {gremlin_raw_hp} under raidBossBalance=true"));
    }

    let (raw_kutus, raw_kutus_f) = read_template_raw_max_hp(&config.data_dir, "c4_raid_bosses.json", RAID_KUTUS_ID)?;
    let (raw_guard, raw_guard_f) = read_template_raw_max_hp(&config.data_dir, "c4_raid_boss_minions.json", RAID_KUTUS_MINION_GUARD_ID)?;
    let (raw_pan, raw_pan_f) = read_template_raw_max_hp(&config.data_dir, "c4_low_level_raid_bosses.json", RAID_PAN_DRYAD_ID)?;
    let want_kutus = weaken_raid_stat(raw_kutus_f, 0.75)
        .ok_or_else(|| format!("weaken_raid_stat({raw_kutus_f}, 0.75) returned None"))?;
    let want_guard = weaken_raid_stat(raw_guard_f, 0.75)
        .ok_or_else(|| format!("weaken_raid_stat({raw_guard_f}, 0.75) returned None"))?;
    let want_pan = weaken_raid_stat(raw_pan_f, 0.75)
        .ok_or_else(|| format!("weaken_raid_stat({raw_pan_f}, 0.75) returned None"))?;

    let (mut c_bal, _) = login_or_create_char(game_port, RAID_BAL_ACCOUNT, RAID_BAL_CHAR, 0, timeout)?;
    let probe = (|| -> Result<String, String> {
        let (kutus_hp, guard_hp, pan_hp, pan_oid, pan_x, pan_y) =
            sample_raid_max_hps_on_port(&mut c_bal, catalog.kutus_spot, catalog.pan_dryad_spot, timeout)?;
        if kutus_hp != want_kutus {
            return Err(format!("Kutus ({RAID_KUTUS_ID}) weakened MAX_HP={kutus_hp} != {want_kutus} (raw {raw_kutus})"));
        }
        if guard_hp != want_guard {
            return Err(format!("Guard of Kutus ({RAID_KUTUS_MINION_GUARD_ID}) weakened MAX_HP={guard_hp} != {want_guard} (raw {raw_guard})"));
        }
        if pan_hp != want_pan {
            return Err(format!("Pan Dryad ({RAID_PAN_DRYAD_ID}) weakened MAX_HP={pan_hp} != {want_pan} (raw {raw_pan})"));
        }
        // Live boss AI probe: provoke Pan Dryad (10019) at safe Lv 33 (25 + 8) and verify Attack(0x05) or MoveToLocation(0x01).
        admin_set_level(&mut c_bal, 33, timeout)?;
        admin_full_buff(&mut c_bal, timeout)?;
        let seq_ai = c_bal.next_seq();
        c_bal.attack(pan_oid, pan_x, pan_y, catalog.pan_dryad_spot.2, false)?;
        c_bal
            .wait_packet(seq_ai, Duration::from_secs(6), |p| {
                packet_attack_actor_id(&p.body) == Some(pan_oid)
                    || packet_move_object_id(&p.body) == Some(pan_oid)
            })
            .map_err(|e| format!("Pan Dryad ({RAID_PAN_DRYAD_ID}) AI did not retaliate/chase: {e}"))?;
        Ok(format!(
            "vecs={vec_n}/{}(skip={skip_n}); true: Kutus={kutus_hp}, Guard={guard_hp}, Pan={pan_hp}, Gremlin={gremlin_live_hp}; Pan AI responded",
            vec_n + skip_n
        ))
    })();
    c_bal.logout_graceful(Duration::from_secs(2));
    let summary = probe?;
    Ok((summary, catalog, (raw_kutus, raw_guard, raw_pan)))
}

fn run_raid_boss_balance_raw_default_control(
    config: &OracleConfig,
    catalog: &RaidSpawnCatalogAudit,
    raw_hps: (i64, i64, i64),
    timeout: Duration,
) -> Result<String, String> {
    let raw_opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(oracle_base_ini_content().to_string()),
        require_observer: false,
        temp_prefix: "l2-oracle-raid-raw-",
        ..HarnessOptions::default()
    };
    let mut raw_harness = ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        raw_opts,
        Duration::from_secs(30),
        &oracle_env(),
    )?;
    let port = raw_harness.game_port();
    let probe = (|| -> Result<String, String> {
        let (mut c_raw, _) = login_or_create_char(port, RAID_BAL_ACCOUNT, RAID_BAL_CHAR, 0, timeout)?;
        let res = sample_raid_max_hps_on_port(&mut c_raw, catalog.kutus_spot, catalog.pan_dryad_spot, timeout);
        c_raw.logout_graceful(Duration::from_secs(2));
        let (kutus_hp, guard_hp, pan_hp, _, _, _) = res?;
        let (raw_kutus, raw_guard, raw_pan) = raw_hps;
        if kutus_hp != raw_kutus || guard_hp != raw_guard || pan_hp != raw_pan {
            return Err(format!(
                "default raidBossBalance=false scaled unexpectedly: got(Kutus={kutus_hp}, Guard={guard_hp}, Pan={pan_hp}) want({raw_kutus}, {raw_guard}, {raw_pan})"
            ));
        }
        Ok(format!("false(default): Kutus={kutus_hp}, Guard={guard_hp}, Pan={pan_hp}"))
    })();
    let stop = raw_harness.stop_keep_db();
    raw_harness.shutdown();
    if !stop.clean || stop.first_error_line.is_some() {
        return Err(format!(
            "raw raidBossBalance=false server shutdown unclean: exit={:?} err={:?}",
            stop.exit_code, stop.first_error_line
        ));
    }
    probe
}

fn run_raid_boss_spawn_encounter_probe(
    config: &OracleConfig,
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, String> {
    let catalog = audit_raid_boss_spawns_catalog(&config.data_dir)?;
    let mut w1 = prepare_lv31_raid_wizard(game_port, RAID_WIZ_1_ACCOUNT, RAID_WIZ_1_CHAR, timeout)?;
    let mut w2 = match prepare_lv31_raid_wizard(game_port, RAID_WIZ_2_ACCOUNT, RAID_WIZ_2_CHAR, timeout) {
        Ok(w) => w,
        Err(e) => {
            w1.logout_graceful(Duration::from_secs(2));
            return Err(format!("raid wizard 2 setup failed: {e}"));
        }
    };

    let outcome = (|| -> Result<String, String> {
        let w1_exp0 = read_char_ro(db_path, RAID_WIZ_1_CHAR)?.exp;
        let w2_exp0 = read_char_ro(db_path, RAID_WIZ_2_CHAR)?.exp;
        let w1_sp0 = read_char_ro(db_path, RAID_WIZ_1_CHAR)?.sp;
        let w2_sp0 = read_char_ro(db_path, RAID_WIZ_2_CHAR)?.sp;

        // Negative control: neither raid boss appears in Giran Town AOI.
        let seq_town = teleport_and_appear(&mut w1, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, timeout)?;
        w1.pump(Duration::from_millis(300));
        if w1
            .packets_from(seq_town)
            .filter(|p| p.opcode == Some(0x16))
            .filter_map(|p| decode_npc_info_header(&p.body).ok())
            .any(|n| n.template_id == RAID_KUTUS_ID || n.template_id == RAID_PAN_DRYAD_ID)
        {
            return Err("raid boss unexpectedly visible in Giran Town negative control".to_string());
        }

        // Verify low-level raid boss spawn catalog live (Pan Dryad 10019).
        let seq_pan = teleport_and_appear(&mut w1, catalog.pan_dryad_spot.0, catalog.pan_dryad_spot.1, catalog.pan_dryad_spot.2, timeout)?;
        w1.pump(Duration::from_millis(400));
        let pan = w1
            .packets_from(seq_pan)
            .filter(|p| p.opcode == Some(0x16))
            .filter_map(|p| decode_npc_info_header(&p.body).ok())
            .find(|n| n.template_id == RAID_PAN_DRYAD_ID)
            .ok_or_else(|| format!("Pan Dryad ({RAID_PAN_DRYAD_ID}) not spawned at {:?}", catalog.pan_dryad_spot))?;
        let (pan_cur, pan_max) = read_npc_hp_status(&mut w1, pan.object_id, pan.x, pan.y, pan.z, timeout)?;
        if pan_max <= 0 || pan_cur <= 0 || pan_cur > pan_max {
            return Err(format!("Pan Dryad ({RAID_PAN_DRYAD_ID}) invalid HP on spawn: {pan_cur}/{pan_max}"));
        }

        // Verify standard raid boss spawn catalog live (Greyclaw Kutus 10001 + minions 10002/10003).
        let seq_k = teleport_and_appear(&mut w1, catalog.kutus_spot.0, catalog.kutus_spot.1, catalog.kutus_spot.2, timeout)?;
        w1.pump(Duration::from_millis(500));
        let kutus = w1
            .packets_from(seq_k)
            .filter(|p| p.opcode == Some(0x16))
            .filter_map(|p| decode_npc_info_header(&p.body).ok())
            .find(|n| n.template_id == RAID_KUTUS_ID)
            .ok_or_else(|| format!("Greyclaw Kutus ({RAID_KUTUS_ID}) not spawned at {:?}", catalog.kutus_spot))?;
        let mut minion_oids: Vec<(i32, i32)> = Vec::new();
        for pkt in w1.packets_from(seq_k) {
            if pkt.opcode == Some(0x16)
                && let Ok(ni) = decode_npc_info_header(&pkt.body)
                && catalog.kutus_minions.iter().any(|(mid, _)| *mid == ni.template_id)
                && !minion_oids.iter().any(|(oid, _)| *oid == ni.object_id)
            {
                minion_oids.push((ni.object_id, ni.template_id));
            }
        }
        for &(mid, min_count) in &catalog.kutus_minions {
            let got_count = minion_oids.iter().filter(|(_, t)| *t == mid).count();
            if got_count < min_count {
                return Err(format!(
                    "Kutus ({RAID_KUTUS_ID}) minion {mid} count={got_count} < catalog min={min_count} (seen={minion_oids:?})"
                ));
            }
        }
        let (kutus_cur0, kutus_max0) =
            read_npc_hp_status(&mut w1, kutus.object_id, kutus.x, kutus.y, kutus.z, timeout)?;
        if kutus_max0 <= 0 || kutus_cur0 != kutus_max0 {
            return Err(format!("Kutus ({RAID_KUTUS_ID}) invalid initial HP: {kutus_cur0}/{kutus_max0}"));
        }

        // Bring w2 into range and execute real live raid encounter until Kutus Die(0x06).
        // Note: w1 already selected kutus via read_npc_hp_status; avoid a second click that would start melee auto-attack.
        teleport_and_appear(&mut w2, kutus.x + 80, kutus.y, kutus.z, timeout)
            .map_err(|e| format!("teleport w2 to Kutus: {e}"))?;
        select_target(&mut w2, kutus.object_id, kutus.x, kutus.y, kutus.z, timeout)
            .map_err(|e| format!("w2 select Kutus: {e}"))?;

        let seq_fight_w1 = w1.next_seq();
        let seq_fight_w2 = w2.next_seq();
        let mut min_hp = kutus_cur0;
        let mut ai_responded = false;
        let mut died = false;
        let mut spell_idx = 0usize;
        let mut last_cast = Instant::now() - Duration::from_secs(2);
        let deadline = Instant::now() + Duration::from_secs(90);
        while Instant::now() < deadline {
            if last_cast.elapsed() >= Duration::from_millis(650) {
                let spell = RAID_WIZARD_SPELLS[spell_idx % RAID_WIZARD_SPELLS.len()];
                spell_idx += 1;
                let _ = w1.skill_use(spell, false, false);
                let _ = w2.skill_use(spell, false, false);
                last_cast = Instant::now();
            }
            let _ = w1.poll_packet(Duration::from_millis(120));
            let _ = w2.poll_packet(Duration::from_millis(80));
            for p in w1.packets_from(seq_fight_w1).chain(w2.packets_from(seq_fight_w2)) {
                match p.opcode {
                    Some(0x0e) => {
                        if let Ok(su) = decode_status_update(&p.body)
                            && su.object_id == kutus.object_id
                            && let Some((_, hp)) = su.attrs.iter().find(|(a, _)| *a == 9)
                        {
                            min_hp = min_hp.min(i64::from(*hp));
                        }
                    }
                    Some(0x05) => {
                        if let Some(aid) = packet_attack_actor_id(&p.body)
                            && (aid == kutus.object_id || minion_oids.iter().any(|(oid, _)| *oid == aid))
                        {
                            ai_responded = true;
                        }
                    }
                    Some(0x01) => {
                        if let Some(oid) = packet_move_object_id(&p.body)
                            && (oid == kutus.object_id || minion_oids.iter().any(|(m, _)| *m == oid))
                        {
                            ai_responded = true;
                        }
                    }
                    Some(0x06) => {
                        if decode_die(&p.body).is_ok_and(|d| d.object_id == kutus.object_id) {
                            died = true;
                        }
                    }
                    _ => {}
                }
            }
            if died {
                break;
            }
        }
        if !died {
            return Err(format!(
                "Kutus ({RAID_KUTUS_ID}) did not die within 90s (start_hp={kutus_cur0}/{kutus_max0}, min_hp={min_hp}, ai_responded={ai_responded}, casts={spell_idx})"
            ));
        }
        if min_hp >= kutus_cur0 {
            return Err(format!("Kutus ({RAID_KUTUS_ID}) HP never visibly decreased before death ({kutus_cur0}->{min_hp})"));
        }
        if !ai_responded {
            return Err(format!("Kutus ({RAID_KUTUS_ID}) and minions never moved/attacked during live encounter"));
        }

        // Wait for immediate despawn (DeleteObject 0x12) of all linked minions on boss death.
        w1.pump(Duration::from_millis(800));
        let deleted: HashSet<i32> = w1
            .packets_from(seq_fight_w1)
            .filter(|p| p.opcode == Some(0x12))
            .filter_map(|p| decode_delete_object_id(&p.body).ok())
            .collect();
        let still_alive: Vec<(i32, i32)> = minion_oids
            .iter()
            .copied()
            .filter(|(oid, _)| !deleted.contains(oid))
            .collect();
        if !still_alive.is_empty() {
            return Err(format!("Kutus ({RAID_KUTUS_ID}) minions not despawned after boss death: {still_alive:?}"));
        }

        // Negative control: Lv 31 (23 + 8) must NOT trigger Raid Curse (4515/4215).
        let cursed = w1
            .packets_from(seq_fight_w1)
            .chain(w2.packets_from(seq_fight_w2))
            .filter(|p| p.opcode == Some(0x7f))
            .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
            .any(|entries| entries.iter().any(|&(sid, _, _)| RAID_CURSE_SKILL_IDS.contains(&sid)));
        if cursed {
            return Err("Lv 31 wizard (Kutus Lv 23 + 8) erroneously received Raid Curse (4515/4215)".to_string());
        }

        // Confirm EXP/SP reward granted and NO grand-boss raid_boss_state row written for regular boss 10001.
        let w1_after = read_char_ro(db_path, RAID_WIZ_1_CHAR)?;
        let w2_after = read_char_ro(db_path, RAID_WIZ_2_CHAR)?;
        let gained_reward = w1_after.exp > w1_exp0 || w2_after.exp > w2_exp0 || w1_after.sp > w1_sp0 || w2_after.sp > w2_sp0;
        if !gained_reward {
            return Err(format!(
                "no EXP/SP gained from Kutus kill: w1=({w1_exp0}->{}, sp {w1_sp0}->{}), w2=({w2_exp0}->{}, sp {w2_sp0}->{})",
                w1_after.exp, w1_after.sp, w2_after.exp, w2_after.sp
            ));
        }
        let conn = open_db_readonly(db_path)?;
        let gb_rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM raid_boss_state WHERE boss_id = ?1",
                rusqlite::params![RAID_KUTUS_ID],
                |r| r.get(0),
            )
            .map_err(|e| format!("query raid_boss_state for {RAID_KUTUS_ID}: {e}"))?;
        if gb_rows != 0 {
            return Err(format!("regular raid boss {RAID_KUTUS_ID} unexpectedly persisted {gb_rows} row(s) in raid_boss_state"));
        }

        Ok(format!(
            "catalog std={} low={} minions={}; Pan Dryad ({RAID_PAN_DRYAD_ID}) {pan_cur}/{pan_max}; Kutus ({RAID_KUTUS_ID}) killed {kutus_cur0}->0 (min_hp_seen={min_hp}, minions={} despawned, ai=true, curse=false, raid_boss_state=0)",
            catalog.standard_count,
            catalog.low_level_count,
            catalog.minion_row_count,
            minion_oids.len(),
        ))
    })();
    w1.logout_graceful(Duration::from_secs(2));
    w2.logout_graceful(Duration::from_secs(2));
    outcome
}

fn query_is_noblesse_ro(db_path: &Path, char_name: &str) -> Result<bool, String> {
    let conn = open_db_readonly(db_path)?;
    let char_id: i64 = conn
        .query_row(
            "SELECT id FROM characters WHERE name = ?1",
            rusqlite::params![char_name],
            |r| r.get(0),
        )
        .map_err(|e| format!("read-only char id '{char_name}': {e}"))?;
    let res = conn.query_row(
        "SELECT is_noblesse FROM olympiad_nobles WHERE char_id = ?1",
        rusqlite::params![char_id],
        |r| r.get::<_, i64>(0),
    );
    match res {
        Ok(v) => Ok(v != 0),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(false),
        Err(e) => Err(format!("read-only olympiad_nobles lookup: {e}")),
    }
}

fn audit_drop_instance_vectors(vectors_dir: &Path) -> Result<usize, String> {
    let doc = read_json_file(&vectors_dir.join("drop-instances.json"))?;
    let vecs = rule_vectors(&doc, "drop.ground_scatter_and_instances")?;
    let mut exec_n = 0usize;
    let mut skipped_n = 0usize;
    for v in &vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if inp.as_object().is_some_and(|m| m.is_empty()) {
            // Audit-only metadata vector (`rng-draw-order-audit`) with no pure function input.
            skipped_n += 1;
            continue;
        }
        if let (Some(stackable), Some(amount)) = (
            inp.get("stackable").and_then(Value::as_bool),
            inp.get("amount").and_then(Value::as_u64),
        ) {
            let (inst, inst_amt) = drop_instance_plan(stackable, amount);
            let want_inst = exp.get("instances").and_then(Value::as_u64).ok_or_else(|| format!("{id}: missing expected.instances"))?;
            let want_amt = exp.get("instanceAmount").and_then(Value::as_u64).ok_or_else(|| format!("{id}: missing expected.instanceAmount"))?;
            if inst != want_inst || inst_amt != want_amt {
                return Err(format!("{id}: drop_instance_plan=({inst},{inst_amt}) != ({want_inst},{want_amt})"));
            }
            exec_n += 1;
        } else if let (Some(order_s), Some(r1), Some(r2)) = (
            inp.get("order").and_then(Value::as_str),
            inp.get("roll1").and_then(Value::as_f64),
            inp.get("roll2").and_then(Value::as_f64),
        ) {
            let order = match order_s {
                "native-angle-radius" => DropScatterOrder::NativeAngleRadius,
                "js-radius-angle" => DropScatterOrder::JsRadiusAngle,
                other => return Err(format!("{id}: unknown scatter order '{other}'")),
            };
            let x = i32::try_from(inp.get("x").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing x"))?)
                .map_err(|_| format!("{id}: x out of i32"))?;
            let y = i32::try_from(inp.get("y").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing y"))?)
                .map_err(|_| format!("{id}: y out of i32"))?;
            let out = scatter_drop_point(x, y, r1, r2, order);
            let check = |k: &str, got: i64| -> Result<(), String> {
                let want = exp.get(k).and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing expected.{k}"))?;
                if got != want {
                    return Err(format!("{id}: {k}={got} != {want}"));
                }
                Ok(())
            };
            check("dx", i64::from(out.dx))?;
            check("dy", i64::from(out.dy))?;
            check("x", i64::from(out.x))?;
            check("y", i64::from(out.y))?;
            check("distSq", i64::from(out.dist_sq))?;
            if exp.get("withinRadius").and_then(Value::as_bool) != Some(out.within_radius) {
                return Err(format!("{id}: withinRadius={}", out.within_radius));
            }
            exec_n += 1;
        } else if let (Some(att), Some(rolled)) = (
            inp.get("attackable").and_then(Value::as_bool),
            inp.get("alreadyRolled").and_then(Value::as_bool),
        ) {
            let got = should_roll_corpse_rewards(att, rolled);
            if exp.get("rollsRewards").and_then(Value::as_bool) != Some(got) {
                return Err(format!("{id}: should_roll_corpse_rewards={got}"));
            }
            exec_n += 1;
        } else {
            return Err(format!("{id}: unhandled drop.ground_scatter_and_instances shape"));
        }
    }
    if exec_n + skipped_n != vecs.len() || skipped_n != 1 || exec_n < 14 {
        return Err(format!("drop.ground_scatter_and_instances executed {exec_n} skipped {skipped_n} total {}", vecs.len()));
    }
    Ok(exec_n)
}

fn audit_shop_price_and_item_snapshot(config: &OracleConfig) -> Result<String, String> {
    let vectors_dir = config.repo_root.join("verification").join("c4").join("oracle-vectors");
    let doc = read_json_file(&vectors_dir.join("shop-rules.json"))?;
    let vecs = rule_vectors(&doc, "shop.price_resolution")?;
    let mut exec_n = 0usize;
    for v in &vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        let base_price = if let Some(item_price) = inp.get("itemPrice").and_then(Value::as_f64) {
            let entry_base = match inp.get("entryBasePrice") {
                Some(Value::Null) | None => None,
                Some(v) => Some(
                    v.as_f64()
                        .ok_or_else(|| format!("{id}: non-f64 entryBasePrice: {v}"))?,
                ),
            };
            let resolved = resolve_shop_base_price(entry_base, item_price);
            if let Some(want_resolved) = exp.get("resolvedBase").and_then(Value::as_f64) {
                if (resolved - want_resolved).abs() > 1e-9 {
                    return Err(format!("{id}: resolve_shop_base_price({entry_base:?},{item_price})={resolved} != {want_resolved}"));
                }
            }
            resolved
        } else {
            match inp.get("basePrice") {
                Some(Value::Number(n)) => n
                    .as_f64()
                    .ok_or_else(|| format!("{id}: non-f64 basePrice"))?,
                Some(Value::String(s)) => s.trim().parse::<f64>().unwrap_or(f64::NAN),
                Some(Value::Null) => f64::NAN,
                Some(Value::Bool(b)) => {
                    if *b {
                        1.0
                    } else {
                        0.0
                    }
                }
                _ => return Err(format!("{id}: missing basePrice")),
            }
        };
        let (price, native_clamped) = resolve_npc_price(base_price);
        let want_price = exp.get("price").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing expected.price"))?;
        let want_clamped = exp.get("nativeClamped").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing expected.nativeClamped"))?;
        if price != want_price || native_clamped != want_clamped {
            return Err(format!("{id}: resolve_npc_price({base_price})=({price},{native_clamped}) != ({want_price},{want_clamped})"));
        }
        exec_n += 1;
    }
    if exec_n == 0 {
        return Err("0 executable shop.price_resolution vectors".to_string());
    }
    let snap = read_json_file(
        &config
            .repo_root
            .join("verification")
            .join("c4")
            .join("data-audit")
            .join("c4-full-item-snapshot.json"),
    )?;
    let items_arr = snap
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| "c4-full-item-snapshot.json missing items[]".to_string())?;
    let mut local_by_id: HashMap<i64, (Option<i64>, Option<i64>)> = HashMap::new();
    let items_dir = config.data_dir.join("Items");
    for sub in ["Weapons", "Armors", "Others"] {
        let dir = items_dir.join(sub);
        let entries = fs::read_dir(&dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))?;
        for entry_res in entries {
            let entry = entry_res.map_err(|e| format!("read_dir entry in {}: {e}", dir.display()))?;
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let val = read_json_file(&p)?;
            let Some(arr) = val.as_array() else {
                continue;
            };
            for row in arr {
                if let Some(sid) = row.get("selfId").and_then(Value::as_i64) {
                    let tmpl = row.get("template");
                    let price = tmpl.and_then(|t| t.get("price")).and_then(Value::as_i64);
                    let mass = tmpl.and_then(|t| t.get("mass")).and_then(Value::as_i64);
                    if let Some(prev) = local_by_id.insert(sid, (price, mass)) {
                        return Err(format!("duplicate item selfId={sid} in {}: prev={prev:?}", p.display()));
                    }
                }
            }
        }
    }
    let mut compared = 0usize;
    let mut price_mismatches = 0usize;
    let mut weight_mismatches = 0usize;
    let mut missing_local_fields = 0usize;
    for (idx, row) in items_arr.iter().enumerate() {
        let id = row
            .get("id")
            .and_then(Value::as_i64)
            .ok_or_else(|| format!("c4-full-item-snapshot.json items[{idx}] missing integer id"))?;
        if let Some(&(l_price, l_mass)) = local_by_id.get(&id) {
            let snap_price = row.get("price").and_then(Value::as_i64);
            let snap_weight = row.get("weight").and_then(Value::as_i64);
            if snap_price.is_some() && l_price.is_none() || snap_weight.is_some() && l_mass.is_none() {
                missing_local_fields += 1;
            }
            compared += 1;
            if let (Some(cp), Some(lp)) = (snap_price, l_price) {
                if cp != lp {
                    price_mismatches += 1;
                }
            }
            if let (Some(cw), Some(lw)) = (snap_weight, l_mass) {
                if cw != lw {
                    weight_mismatches += 1;
                }
            }
        }
    }
    if compared < 5000 {
        return Err(format!("item snapshot audit compared too few local items ({compared})"));
    }
    if price_mismatches > 0 || weight_mismatches > 0 || missing_local_fields > 0 {
        return Err(format!(
            "shop_price_vecs={exec_n}; c4-full-item-snapshot ({} rows, {compared} matched, missing_local_fields={missing_local_fields}) numeric drift: price_mismatches={price_mismatches} weight_mismatches={weight_mismatches}",
            items_arr.len()
        ));
    }
    Ok(format!(
        "shop_price_vecs={exec_n}; c4-full-item-snapshot matched {compared}/{} local items with 0 price/weight drift (missing_local_fields={missing_local_fields})",
        items_arr.len()
    ))
}

fn audit_shop_tax_vectors(vectors_dir: &Path) -> Result<usize, String> {
    let doc = read_json_file(&vectors_dir.join("shop-tax.json"))?;
    let vecs = rule_vectors(&doc, "shop.castle_tax")?;
    let mut exec_n = 0usize;
    let mut skipped_n = 0usize;
    let parse_castle = |val: &Value, id: &str, label: &str| -> Result<CastleFinance, String> {
        let castle_id = u32::try_from(
            val.get("castleId")
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("{id}: {label} missing castleId"))?,
        )
        .map_err(|_| format!("{id}: {label} castleId overflow"))?;
        let owner_clan_id = match val.get("ownerClanId") {
            Some(Value::Null) | None => None,
            Some(v) => Some(v.as_i64().ok_or_else(|| format!("{id}: {label} bad ownerClanId"))?),
        };
        let tax_pct = val
            .get("taxPct")
            .and_then(Value::as_i64)
            .ok_or_else(|| format!("{id}: {label} missing taxPct"))?;
        let treasury = val
            .get("treasury")
            .and_then(Value::as_i64)
            .ok_or_else(|| format!("{id}: {label} missing treasury"))?;
        Ok(CastleFinance {
            castle_id,
            owner_clan_id,
            tax_pct,
            treasury,
        })
    };
    for v in &vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if let (Some(period), Some(winner), Some(owners_strife)) = (
            inp.get("period").and_then(Value::as_i64),
            inp.get("winner").and_then(Value::as_i64),
            inp.get("ownersStrife").and_then(Value::as_i64),
        ) {
            let strife = if period == 3 && winner == owners_strife {
                u8::try_from(owners_strife)
                    .map_err(|_| format!("{id}: ownersStrife out of u8: {owners_strife}"))?
            } else {
                0u8
            };
            let got = tax_limit_pct(strife);
            if exp.get("strife").and_then(Value::as_u64) != Some(u64::from(strife))
                || exp.get("taxLimitPct").and_then(Value::as_i64) != Some(got)
            {
                return Err(format!("{id}: tax_limit_pct({strife})={got} != {exp}"));
            }
            exec_n += 1;
        } else if let (Some(base_price), Some(count), Some(tax_pct), Some(limit_pct)) = (
            inp.get("basePrice").and_then(Value::as_i64),
            inp.get("count").and_then(Value::as_i64),
            inp.get("taxPct").and_then(Value::as_i64),
            inp.get("taxLimitPct").and_then(Value::as_i64),
        ) {
            let disp_unit = display_price(base_price, tax_pct, limit_pct);
            let disp_sum = disp_unit.checked_mul(count).ok_or_else(|| format!("{id}: displaySum overflow"))?;
            let subtotal = base_price.checked_mul(count).ok_or_else(|| format!("{id}: subtotal overflow"))?;
            let ch = purchase_charge(subtotal, tax_pct, limit_pct)
                .ok_or_else(|| format!("{id}: purchase_charge returned None"))?;
            if exp.get("displayUnit").and_then(Value::as_i64) != Some(disp_unit)
                || exp.get("displaySum").and_then(Value::as_i64) != Some(disp_sum)
                || exp.get("subtotal").and_then(Value::as_i64) != Some(subtotal)
                || exp.get("tax").and_then(Value::as_i64) != Some(ch.tax)
                || exp.get("charge").and_then(Value::as_i64) != Some(ch.charge)
            {
                return Err(format!(
                    "{id}: display/charge=({disp_unit},{disp_sum},{subtotal},{},{}) != {exp}",
                    ch.tax, ch.charge
                ));
            }
            exec_n += 1;
        } else if inp.get("basePrice").and_then(Value::as_i64).is_some() {
            // Metadata-only vector (`sale-no-castle-tax`): no pure l2-siege-core::tax function exists.
            skipped_n += 1;
            continue;
        } else if let (Some(price), Some(tax_pct), Some(limit_pct)) = (
            inp.get("price").and_then(Value::as_i64),
            inp.get("taxPct").and_then(Value::as_i64),
            inp.get("taxLimitPct").and_then(Value::as_i64),
        ) {
            let tax = tax_quote(price, tax_pct, limit_pct);
            let disp = display_price(price, tax_pct, limit_pct);
            if exp.get("tax").and_then(Value::as_i64) != Some(tax)
                || exp.get("displayPrice").and_then(Value::as_i64) != Some(disp)
            {
                return Err(format!("{id}: tax_quote=({tax},{disp}) != {exp}"));
            }
            exec_n += 1;
        } else if let (Some(subtotal), Some(tax_pct), Some(limit_pct)) = (
            inp.get("subtotal").and_then(Value::as_i64),
            inp.get("taxPct").and_then(Value::as_i64),
            inp.get("taxLimitPct").and_then(Value::as_i64),
        ) {
            let res = purchase_charge(subtotal, tax_pct, limit_pct);
            let want_valid = exp
                .get("valid")
                .and_then(Value::as_bool)
                .ok_or_else(|| format!("{id}: missing expected.valid"))?;
            if res.is_some() != want_valid {
                return Err(format!("{id}: purchase_charge valid={} != {want_valid}", res.is_some()));
            }
            if let Some(c) = res {
                if exp.get("tax").and_then(Value::as_i64) != Some(c.tax)
                    || exp.get("charge").and_then(Value::as_i64) != Some(c.charge)
                {
                    return Err(format!("{id}: purchase_charge=({},{}) != {exp}", c.tax, c.charge));
                }
            }
            exec_n += 1;
        } else if let (Some(cur), Some(init)) = (inp.get("current"), inp.get("initial")) {
            let parse_q = |val: &Value, label: &str| -> Result<Option<l2_siege_core::tax::ShopTaxQuote>, String> {
                if val.is_null() {
                    return Ok(None);
                }
                let castle_id = u32::try_from(
                    val.get("castleId")
                        .and_then(Value::as_u64)
                        .ok_or_else(|| format!("{id}: {label} missing integer castleId"))?,
                )
                .map_err(|_| format!("{id}: {label} castleId overflow"))?;
                let owner_clan_id = match val.get("ownerClanId") {
                    Some(Value::Null) | None => None,
                    Some(v) => Some(
                        v.as_i64()
                            .ok_or_else(|| format!("{id}: {label} invalid ownerClanId"))?,
                    ),
                };
                let tax_pct = val
                    .get("taxPct")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| format!("{id}: {label} missing taxPct"))?;
                let limit_pct = val
                    .get("taxLimitPct")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| format!("{id}: {label} missing taxLimitPct"))?;
                Ok(shop_tax_quote(castle_id, owner_clan_id, tax_pct, limit_pct))
            };
            let q0 = parse_q(init, "initial")?;
            let q1 = parse_q(cur, "current")?;
            let got = quote_changed(q0.as_ref(), q1.as_ref());
            if exp.get("changed").and_then(Value::as_bool) != Some(got) {
                return Err(format!("{id}: quote_changed={got} != {:?}", exp.get("changed")));
            }
            let check_q = |label: &str, actual: Option<&l2_siege_core::tax::ShopTaxQuote>, key: &str| -> Result<(), String> {
                let Some(want) = exp.get(key) else {
                    return Ok(());
                };
                if want.is_null() {
                    if actual.is_some() {
                        return Err(format!("{id}: {label} expected null, got {actual:?}"));
                    }
                    return Ok(());
                }
                let Some(q) = actual else {
                    return Err(format!("{id}: {label} expected {want}, got None"));
                };
                if want.get("castleId").and_then(Value::as_u64) != Some(u64::from(q.castle_id))
                    || want.get("ownerClanId").and_then(Value::as_i64) != Some(q.owner_clan_id)
                    || want.get("rate").and_then(Value::as_i64) != Some(q.rate)
                {
                    return Err(format!("{id}: {label}={q:?} != {want}"));
                }
                Ok(())
            };
            check_q("initialQuote", q0.as_ref(), "initialQuote")?;
            check_q("currentQuote", q1.as_ref(), "currentQuote")?;
            exec_n += 1;
        } else if let (Some(seller_v), Some(tax_limit), Some(tax)) = (
            inp.get("seller"),
            inp.get("taxLimitPct").and_then(Value::as_i64),
            inp.get("tax").and_then(Value::as_i64),
        ) {
            let seller = parse_castle(seller_v, id, "seller")?;
            let aden = match inp.get("aden") {
                Some(Value::Null) | None => None,
                Some(a) => Some(parse_castle(a, id, "aden")?),
            };
            let dist = distribute_tax(seller, aden, tax_limit, tax)
                .ok_or_else(|| format!("{id}: distribute_tax returned None"))?;
            if exp.get("tribute").and_then(Value::as_i64) != Some(dist.tribute)
                || exp.get("sellerCredit").and_then(Value::as_i64) != Some(dist.seller_credit)
                || exp.get("sellerTreasury").and_then(Value::as_i64) != Some(dist.seller_treasury)
                || exp.get("adenCredit").and_then(Value::as_i64) != Some(dist.aden_credit)
                || exp.get("adenTreasury").and_then(Value::as_i64) != Some(dist.aden_treasury)
            {
                return Err(format!("{id}: distribute_tax={dist:?} != {exp}"));
            }
            exec_n += 1;
        } else if let (Some(n_tax), Some(comp), Some(parent_id), Some(trib_rate)) = (
            inp.get("nTax").and_then(Value::as_i64),
            inp.get("residenceTaxComplement").and_then(Value::as_i64),
            inp.get("parentId").and_then(Value::as_i64),
            inp.get("tributeRate").and_then(Value::as_i64),
        ) {
            let split = residence_reporter_split(n_tax, comp, parent_id, trib_rate);
            if exp.get("gross").and_then(Value::as_i64) != Some(split.gross)
                || exp.get("parentTribute").and_then(Value::as_i64) != Some(split.parent_tribute)
                || exp.get("childTemporaryIncome").and_then(Value::as_i64) != Some(split.child_temporary_income)
                || exp.get("parentIncome").and_then(Value::as_i64) != Some(split.parent_income)
                || exp.get("reportedToParent").and_then(Value::as_bool) != Some(split.reported_to_parent)
            {
                return Err(format!("{id}: residence_reporter_split={split:?} != {exp}"));
            }
            exec_n += 1;
        } else if inp.get("castleIds").and_then(Value::as_array).is_some() {
            // Metadata-only vector (`residence-tax-complement-audit`): no pure l2-siege-core::tax function exists.
            skipped_n += 1;
            continue;
        } else {
            return Err(format!("{id}: unhandled shop.castle_tax vector shape: {inp}"));
        }
    }
    if exec_n + skipped_n != vecs.len() || skipped_n != 2 {
        return Err(format!("shop.castle_tax executed {exec_n} skipped {skipped_n} total {}", vecs.len()));
    }
    Ok(exec_n)
}

fn audit_manor_vectors(vectors_dir: &Path) -> Result<usize, String> {
    let doc = read_json_file(&vectors_dir.join("manor-fishing-rift.json"))?;
    let vecs = rule_vectors(&doc, "manor.order_and_trade")?;
    let mut exec_n = 0usize;
    for v in &vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if let Some(action) = inp.get("action").and_then(Value::as_str) {
            let trade_in = ManorTradeInput {
                is_crop: action == "crop",
                amount: inp.get("amount").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing amount"))?,
                quantity: inp.get("quantity").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing quantity"))?,
                price: inp.get("price").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing price"))?,
                reward_type: inp.get("rewardType").and_then(Value::as_i64).unwrap_or(0),
                max_adena: inp.get("maxAdena").and_then(Value::as_i64).unwrap_or(i64::from(i32::MAX)),
                treasury: inp.get("treasury").and_then(Value::as_i64).unwrap_or(0),
                cross_territory: inp.get("crossTerritory").and_then(Value::as_bool).unwrap_or(false),
                reward_item_price: inp.get("rewardItemPrice").and_then(Value::as_i64).unwrap_or(0),
            };
            let out = evaluate_manor_trade(&trade_in);
            let want_rt = match exp.get("rewardType") {
                Some(Value::Null) | None => None,
                Some(val) => Some(val.as_str().ok_or_else(|| format!("{id}: bad rewardType"))?),
            };
            let want_rc = match exp.get("rewardCount") {
                Some(Value::Null) | None => None,
                Some(val) => Some(val.as_i64().ok_or_else(|| format!("{id}: bad rewardCount"))?),
            };
            if exp.get("ok").and_then(Value::as_bool) != Some(out.ok)
                || exp.get("cost").and_then(Value::as_i64).is_some_and(|w| w != out.cost)
                || exp.get("treasuryDelta").and_then(Value::as_i64) != Some(out.treasury_delta)
                || exp.get("treasuryAfter").and_then(Value::as_i64).is_some_and(|w| w != out.treasury_after)
                || exp.get("commission").and_then(Value::as_i64) != Some(out.commission)
                || (exp.get("rewardType").is_some() && want_rt != out.reward_type)
                || (exp.get("rewardCount").is_some() && want_rc != out.reward_count)
            {
                return Err(format!("{id}: evaluate_manor_trade={out:?} != {exp}"));
            }
            exec_n += 1;
        } else if let (Some(now), Some(qty), Some(starts)) = (
            inp.get("now").and_then(Value::as_i64),
            inp.get("quantity").and_then(Value::as_i64),
            inp.get("starts").and_then(Value::as_i64),
        ) {
            let (active, deleted, pending) = evaluate_manor_tick(now, starts, qty);
            if exp.get("pending").and_then(Value::as_bool) != Some(pending)
                || exp.get("active").and_then(Value::as_bool) != Some(active)
                || exp.get("deleted").and_then(Value::as_bool) != Some(deleted)
            {
                return Err(format!("{id}: evaluate_manor_tick=({active},{deleted},{pending}) != {exp}"));
            }
            exec_n += 1;
        } else if let (Some(crop), Some(seed), Some(treasury)) = (
            inp.get("cropCost").and_then(Value::as_i64),
            inp.get("seedCost").and_then(Value::as_i64),
            inp.get("treasury").and_then(Value::as_i64),
        ) {
            let (ok, treasury_after, reserved) = evaluate_manor_reserve(treasury, seed, crop);
            let want_ta = match exp.get("treasuryAfter") {
                Some(Value::Null) | None => None,
                Some(val) => Some(val.as_i64().ok_or_else(|| format!("{id}: bad treasuryAfter"))?),
            };
            if exp.get("ok").and_then(Value::as_bool) != Some(ok)
                || exp.get("reserved").and_then(Value::as_i64) != reserved
                || (exp.get("treasuryAfter").is_some() && want_ta != treasury_after)
            {
                return Err(format!("{id}: evaluate_manor_reserve=({ok},{treasury_after:?},{reserved:?}) != {exp}"));
            }
            exec_n += 1;
        } else if let (Some(mature), Some(reserved), Some(spent), Some(treasury)) = (
            inp.get("matureHarvest").and_then(Value::as_i64),
            inp.get("reserved").and_then(Value::as_i64),
            inp.get("spent").and_then(Value::as_i64),
            inp.get("treasury").and_then(Value::as_i64),
        ) {
            let (treasury_after, transferred, retained, refund, harvest_after) =
                evaluate_manor_settlement(treasury, reserved, spent, mature);
            if exp.get("treasuryAfter").and_then(Value::as_i64).is_some_and(|w| w != treasury_after)
                || exp.get("transferred").and_then(Value::as_i64).is_some_and(|w| w != transferred)
                || exp.get("retained").and_then(Value::as_i64).is_some_and(|w| w != retained)
                || exp.get("refund").and_then(Value::as_i64).is_some_and(|w| w != refund)
                || exp.get("harvestAfter").and_then(Value::as_i64).is_some_and(|w| w != harvest_after)
            {
                return Err(format!(
                    "{id}: evaluate_manor_settlement=({treasury_after},{transferred},{retained},{refund},{harvest_after}) != {exp}"
                ));
            }
            exec_n += 1;
        } else if let Some(now_ms) = inp.get("nowMs").and_then(Value::as_i64) {
            if let (Some(day_ms), Some(boundary_ms)) = (
                inp.get("dayMs").and_then(Value::as_i64),
                inp.get("boundaryMs").and_then(Value::as_i64),
            ) {
                let (turnover, next_turnover) = evaluate_manor_turnover(now_ms, day_ms, boundary_ms);
                if exp.get("turnover").and_then(Value::as_i64) != Some(turnover)
                    || exp.get("nextTurnover").and_then(Value::as_i64) != Some(next_turnover)
                {
                    return Err(format!("{id}: evaluate_manor_turnover=({turnover},{next_turnover}) != {exp}"));
                }
            } else {
                let got = is_manor_config_window_open(now_ms);
                let want = exp
                    .get("windowAllowed")
                    .and_then(Value::as_bool)
                    .ok_or_else(|| format!("{id}: missing expected.windowAllowed"))?;
                if got != want {
                    return Err(format!("{id}: is_manor_config_window_open({now_ms})={got} != {want}"));
                }
            }
            exec_n += 1;
        } else if id == "treasury-direction-confirmed" {
            if exp.get("commissionPct").and_then(Value::as_i64) != Some(MANOR_CROSS_TERRITORY_FEE_PCT)
                || exp.get("matureTransferPct").and_then(Value::as_i64) != Some(MANOR_MATURE_TRANSFER_PCT)
            {
                return Err(format!("{id}: manor constants mismatch: {exp}"));
            }
            exec_n += 1;
        } else {
            return Err(format!("{id}: unhandled manor.order_and_trade vector shape: {inp}"));
        }
    }
    if exec_n != vecs.len() {
        return Err(format!("manor.order_and_trade executed {exec_n}/{} vectors", vecs.len()));
    }
    Ok(exec_n)
}

fn audit_recipe_snapshot(config: &OracleConfig) -> Result<String, String> {
    let snap = read_json_file(
        &config
            .repo_root
            .join("verification")
            .join("c4")
            .join("data-audit")
            .join("c4-full-recipe-snapshot.json"),
    )?;
    let rows = snap
        .get("rows")
        .and_then(Value::as_array)
        .ok_or_else(|| "c4-full-recipe-snapshot.json missing rows[]".to_string())?;
    let csv_raw = fs::read_to_string(config.data_dir.join("Recipes").join("recipes.csv"))
        .map_err(|e| format!("Failed reading data/Recipes/recipes.csv: {e}"))?;
    let csv_lines: Vec<&str> = csv_raw
        .lines()
        .filter(|l| !l.trim().is_empty())
        .collect();
    if csv_lines.len() != rows.len() {
        return Err(format!(
            "recipes.csv row count={} != c4-full-recipe-snapshot rows={}",
            csv_lines.len(),
            rows.len()
        ));
    }
    let parse_recipe_items = |spec: &str, line_no: usize, label: &str| -> Result<Vec<(i64, i64)>, String> {
        let trimmed = spec.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for tok in trimmed.split(',') {
            let t = tok.trim();
            if t.is_empty() {
                continue;
            }
            let inner = t
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
                .ok_or_else(|| format!("recipes.csv line {line_no} malformed {label} token '{t}'"))?;
            let (id_s, amt_s) = inner
                .split_once('(')
                .and_then(|(a, b)| b.strip_suffix(')').map(|c| (a, c)))
                .ok_or_else(|| format!("recipes.csv line {line_no} malformed {label} token '{t}'"))?;
            let item_id = id_s
                .trim()
                .parse::<i64>()
                .map_err(|_| format!("recipes.csv line {line_no} bad {label} id '{id_s}'"))?;
            let amount = amt_s
                .trim()
                .parse::<i64>()
                .map_err(|_| format!("recipes.csv line {line_no} bad {label} amount '{amt_s}'"))?;
            out.push((item_id, amount));
        }
        Ok(out)
    };
    let parse_json_items = |val: Option<&Value>, rid: i64, label: &str| -> Result<Vec<(i64, i64)>, String> {
        let arr = val
            .and_then(Value::as_array)
            .ok_or_else(|| format!("recipe snapshot rid={rid} missing {label}[]"))?;
        let mut out = Vec::with_capacity(arr.len());
        for el in arr {
            let item_id = el
                .get("id")
                .and_then(Value::as_i64)
                .ok_or_else(|| format!("recipe snapshot rid={rid} {label} missing id"))?;
            let amount = el
                .get("amount")
                .and_then(Value::as_i64)
                .ok_or_else(|| format!("recipe snapshot rid={rid} {label} missing amount"))?;
            out.push((item_id, amount));
        }
        Ok(out)
    };
    let mut csv_by_id: HashMap<i64, (String, String, i64, i64, Vec<(i64, i64)>, i64, i64, Vec<(i64, i64)>, i64, i64)> =
        HashMap::with_capacity(csv_lines.len());
    for (idx, line) in csv_lines.iter().enumerate() {
        let cols: Vec<&str> = line.split(';').collect();
        if cols.len() < 11 {
            return Err(format!("recipes.csv line {} has {} columns (< 11)", idx + 1, cols.len()));
        }
        // Format: type;name;recipeId;scrollId;level;materials;productId;productCount;npcFee;mpCost;successRate;
        let parse_col = |c: usize, label: &str| -> Result<i64, String> {
            cols[c]
                .trim()
                .parse::<i64>()
                .map_err(|_| format!("recipes.csv line {} bad {label} '{}'", idx + 1, cols[c]))
        };
        let rtype = cols[0].trim().to_string();
        let name = cols[1].trim().to_string();
        let rid = parse_col(2, "recipeId")?;
        let scroll_id = parse_col(3, "scrollId")?;
        let level = parse_col(4, "level")?;
        let materials = parse_recipe_items(cols[5], idx + 1, "materials")?;
        let product_id = parse_col(6, "productId")?;
        let product_count = parse_col(7, "productCount")?;
        let npc_fee = parse_recipe_items(cols[8], idx + 1, "npcFee")?;
        let mp_cost = parse_col(9, "mpCost")?;
        let success_rate = parse_col(10, "successRate")?;
        if csv_by_id
            .insert(
                rid,
                (
                    rtype,
                    name,
                    scroll_id,
                    level,
                    materials,
                    product_id,
                    product_count,
                    npc_fee,
                    mp_cost,
                    success_rate,
                ),
            )
            .is_some()
        {
            return Err(format!("duplicate recipeId={rid} in recipes.csv"));
        }
    }
    if csv_by_id.len() != rows.len() {
        return Err(format!(
            "recipes.csv unique recipeIds={} != snapshot rows={}",
            csv_by_id.len(),
            rows.len()
        ));
    }
    let mut seen_snap_ids = HashSet::with_capacity(rows.len());
    let mut missing_ids = Vec::new();
    let mut field_mismatches = Vec::new();
    for (idx, r) in rows.iter().enumerate() {
        let rid = r
            .get("recipeId")
            .and_then(Value::as_i64)
            .ok_or_else(|| format!("c4-full-recipe-snapshot.json rows[{idx}] missing integer recipeId"))?;
        if !seen_snap_ids.insert(rid) {
            return Err(format!("duplicate recipeId={rid} in c4-full-recipe-snapshot.json"));
        }
        let Some((rtype, name, scroll_id, level, materials, product_id, product_count, npc_fee, mp_cost, success_rate)) =
            csv_by_id.get(&rid)
        else {
            missing_ids.push(rid);
            continue;
        };
        let snap_mats = parse_json_items(r.get("materials"), rid, "materials")?;
        let snap_fee_pub = parse_json_items(r.get("npcFeePublic"), rid, "npcFeePublic")?;
        if r.get("type").and_then(Value::as_str) != Some(rtype.as_str())
            || r.get("name").and_then(Value::as_str) != Some(name.as_str())
            || r.get("scrollId").and_then(Value::as_i64) != Some(*scroll_id)
            || r.get("level").and_then(Value::as_i64) != Some(*level)
            || snap_mats != *materials
            || r.get("productId").and_then(Value::as_i64) != Some(*product_id)
            || r.get("productCount").and_then(Value::as_i64) != Some(*product_count)
            || snap_fee_pub != *npc_fee
            || r.get("mpCost").and_then(Value::as_i64) != Some(*mp_cost)
            || r.get("successRate").and_then(Value::as_i64) != Some(*success_rate)
        {
            field_mismatches.push(rid);
        }
    }
    if !missing_ids.is_empty() || !field_mismatches.is_empty() {
        return Err(format!(
            "recipes.csv drift vs c4-full-recipe-snapshot: missing={} ({:?}) field_mismatches={} ({:?})",
            missing_ids.len(),
            &missing_ids[..missing_ids.len().min(10)],
            field_mismatches.len(),
            &field_mismatches[..field_mismatches.len().min(10)]
        ));
    }
    Ok(format!(
        "recipes.csv matched all {}/{} recipe rows (type/name/id/scroll/level/materials/product/npcFeePublic/mp/rate) in c4-full-recipe-snapshot.json",
        csv_by_id.len(),
        rows.len()
    ))
}

fn audit_party_vectors(vectors_dir: &Path) -> Result<(usize, usize), String> {
    let doc = read_json_file(&vectors_dir.join("party-state.json"))?;
    let inv_vecs = rule_vectors(&doc, "party.membership_invariants")?;
    let mut mem_n = 0usize;
    let mut mem_skipped_n = 0usize;
    let make_roster = |size: usize| -> Result<PartyRoster, String> {
        let max_id = i64::try_from(size).map_err(|_| format!("party size overflow: {size}"))?;
        let mut r = PartyRoster::new(1, 0).map_err(|e| format!("PartyRoster::new: {e:?}"))?;
        for id in 2..=max_id {
            r.add_member(id).map_err(|e| format!("add_member({id}): {e:?}"))?;
        }
        Ok(r)
    };
    for v in &inv_vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        match inp.get("scenario").and_then(Value::as_str) {
            Some("invite") => {
                let size = usize::try_from(
                    inp.get("partySize")
                        .and_then(Value::as_u64)
                        .ok_or_else(|| format!("{id}: missing partySize"))?,
                )
                .map_err(|_| format!("{id}: partySize overflow"))?;
                let (allowed, creates, size_after) = evaluate_party_invite(
                    size,
                    inp.get("requesterInParty").and_then(Value::as_bool).unwrap_or(false),
                    inp.get("requesterLeader").and_then(Value::as_bool).unwrap_or(false),
                    inp.get("targetOnline").and_then(Value::as_bool).unwrap_or(true),
                    inp.get("targetSelf").and_then(Value::as_bool).unwrap_or(false),
                    inp.get("targetInParty").and_then(Value::as_bool).unwrap_or(false),
                    inp.get("targetPending").and_then(Value::as_bool).unwrap_or(false),
                );
                if exp.get("allowed").and_then(Value::as_bool) != Some(allowed)
                    || exp.get("createsNewParty").and_then(Value::as_bool) != Some(creates)
                    || exp.get("partySizeAfter").and_then(Value::as_u64) != u64::try_from(size_after).ok()
                {
                    return Err(format!("{id}: evaluate_party_invite=({allowed},{creates},{size_after}) != {exp}"));
                }
            }
            Some("accept") => {
                let size = usize::try_from(
                    inp.get("partySize")
                        .and_then(Value::as_u64)
                        .ok_or_else(|| format!("{id}: missing partySize"))?,
                )
                .map_err(|_| format!("{id}: partySize overflow"))?;
                let (accepted, resp, size_after, _reason) = evaluate_party_accept(
                    inp.get("requesterOnline").and_then(Value::as_bool).unwrap_or(true),
                    inp.get("requesterLeader").and_then(Value::as_bool).unwrap_or(true),
                    size,
                    inp.get("targetInParty").and_then(Value::as_bool).unwrap_or(false),
                    inp.get("pendingAgeMs").and_then(Value::as_u64).unwrap_or(0),
                );
                if exp.get("accepted").and_then(Value::as_bool) != Some(accepted)
                    || exp.get("responseToRequester").and_then(Value::as_i64) != Some(i64::from(resp))
                    || exp.get("partySizeAfter").and_then(Value::as_u64) != u64::try_from(size_after).ok()
                {
                    return Err(format!("{id}: evaluate_party_accept=({accepted},{resp},{size_after}) != {exp}"));
                }
            }
            Some("leave") | Some("logout") => {
                let size = usize::try_from(
                    inp.get("size").and_then(Value::as_u64).ok_or_else(|| format!("{id}: missing size"))?,
                )
                .map_err(|_| format!("{id}: size overflow"))?;
                let idx = inp.get("memberIndex").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing memberIndex"))?;
                let mut roster = make_roster(size)?;
                let member_id = idx
                    .checked_add(1)
                    .ok_or_else(|| format!("{id}: memberIndex overflow: {idx}"))?;
                let (outcome_s, rem, new_leader) = match roster.remove_member(member_id) {
                    LeaveOutcome::Disbanded { .. } => ("disband", 0usize, None),
                    LeaveOutcome::MemberRemoved { remaining, .. } => ("remove", remaining, Some(roster.leader())),
                    LeaveOutcome::LeaderChanged { new_leader, remaining, .. } => ("promote", remaining, Some(new_leader)),
                    LeaveOutcome::NotMember => ("not_member", roster.len(), Some(roster.leader())),
                };
                if exp.get("outcome").and_then(Value::as_str) != Some(outcome_s)
                    || exp.get("remainingSize").and_then(Value::as_u64) != u64::try_from(rem).ok()
                    || (exp.get("newLeader").is_some() && exp.get("newLeader").and_then(Value::as_i64) != new_leader)
                {
                    return Err(format!("{id}: remove_member=({outcome_s},{rem},{new_leader:?}) != {exp}"));
                }
            }
            Some("oust") => {
                let size = usize::try_from(
                    inp.get("size").and_then(Value::as_u64).ok_or_else(|| format!("{id}: missing size"))?,
                )
                .map_err(|_| format!("{id}: size overflow"))?;
                let is_leader = inp.get("isLeader").and_then(Value::as_bool).unwrap_or(false);
                let target_self = inp.get("targetSelf").and_then(Value::as_bool).unwrap_or(false);
                let target_known = inp.get("targetKnown").and_then(Value::as_bool).unwrap_or(false);
                let actor = if is_leader { 1 } else { 2 };
                let target = if target_self { actor } else if target_known { 2 } else { 99 };
                let mut roster = make_roster(size)?;
                let (allowed, outcome_s, rem) = match roster.oust(actor, target) {
                    OustOutcome::MemberRemoved { remaining, .. } => (true, "remove", remaining),
                    OustOutcome::Disbanded { .. } => (true, "disband", 0),
                    OustOutcome::NotLeader | OustOutcome::CannotOustSelf | OustOutcome::NotMember => {
                        (false, "rejected", roster.len())
                    }
                };
                if exp.get("allowed").and_then(Value::as_bool) != Some(allowed)
                    || exp.get("outcome").and_then(Value::as_str) != Some(outcome_s)
                    || exp.get("remainingSize").and_then(Value::as_u64) != u64::try_from(rem).ok()
                {
                    return Err(format!("{id}: oust=({allowed},{outcome_s},{rem}) != {exp}"));
                }
            }
            Some("dismiss") => {
                let size = usize::try_from(
                    inp.get("size").and_then(Value::as_u64).ok_or_else(|| format!("{id}: missing size"))?,
                )
                .map_err(|_| format!("{id}: size overflow"))?;
                let actor = if inp.get("isLeader").and_then(Value::as_bool).unwrap_or(false) { 1 } else { 2 };
                let mut roster = make_roster(size)?;
                let (allowed, disbanded, rem) = match roster.dismiss(actor) {
                    DismissOutcome::Disbanded { .. } => (true, true, 0),
                    DismissOutcome::NotLeader | DismissOutcome::NotMember => (false, false, roster.len()),
                };
                if exp.get("allowed").and_then(Value::as_bool) != Some(allowed)
                    || exp.get("disbanded").and_then(Value::as_bool) != Some(disbanded)
                    || exp.get("remainingSize").and_then(Value::as_u64) != u64::try_from(rem).ok()
                {
                    return Err(format!("{id}: dismiss=({allowed},{disbanded},{rem}) != {exp}"));
                }
            }
            Some("change_leader") => {
                let mut roster = make_roster(3)?;
                let actor = if inp.get("isLeader").and_then(Value::as_bool).unwrap_or(false) { 1 } else { 2 };
                let target = inp.get("targetMemberId").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing targetMemberId"))?;
                let res = roster.change_leader(actor, target);
                let allowed = res.is_ok();
                if exp.get("allowed").and_then(Value::as_bool) != Some(allowed)
                    || exp.get("newLeader").and_then(Value::as_i64) != Some(roster.leader())
                {
                    return Err(format!("{id}: change_leader=({allowed},{}) != {exp}", roster.leader()));
                }
            }
            Some("timeout") => {
                let age = inp.get("pendingAgeMs").and_then(Value::as_u64).ok_or_else(|| format!("{id}: missing pendingAgeMs"))?;
                let expired = is_party_invite_expired(age);
                if exp.get("expired").and_then(Value::as_bool) != Some(expired)
                    || exp.get("blocksNewTransaction").and_then(Value::as_bool) != Some(!expired)
                {
                    return Err(format!("{id}: is_party_invite_expired({age})={expired} != {exp}"));
                }
            }
            Some("decline") | Some("dismiss_0x2d") => {
                // Protocol-contract-only vectors with no pure l2-party-core helper.
                mem_skipped_n += 1;
                continue;
            }
            Some("chat") => {
                let is_member = inp
                    .get("isMember")
                    .and_then(Value::as_bool)
                    .ok_or_else(|| format!("{id}: missing isMember"))?;
                let (delivered, failure) = party_chat_delivery(is_member);
                let want_failure = match exp.get("failure") {
                    Some(Value::Null) | None => None,
                    Some(v) => Some(v.as_str().ok_or_else(|| format!("{id}: bad failure"))?),
                };
                if exp.get("delivered").and_then(Value::as_bool) != Some(delivered)
                    || failure != want_failure
                {
                    return Err(format!(
                        "{id}: party_chat_delivery({is_member})=({delivered},{failure:?}) != {exp}"
                    ));
                }
            }
            other => return Err(format!("{id}: unhandled party.membership_invariants scenario {other:?}")),
        }
        mem_n += 1;
    }
    let scope_vecs = rule_vectors(&doc, "party.reward_scope")?;
    let mut scope_n = 0usize;
    let mut scope_skipped_n = 0usize;
    for v in &scope_vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if id == "radius-constants" {
            if exp.get("partyRewardRadius").and_then(Value::as_f64) != Some(PARTY_REWARD_RADIUS)
                || exp.get("questCreditRadius").and_then(Value::as_f64) != Some(PARTY_QUEST_RADIUS)
                || exp.get("questMaxHeightDiff").and_then(Value::as_f64) != Some(PARTY_QUEST_MAX_HEIGHT_DIFFERENCE)
            {
                return Err(format!("{id}: radius constants mismatch: {exp}"));
            }
            scope_n += 1;
            continue;
        }
        if matches!(
            id,
            "dead-offline-boundary-3d-excluded" | "raid-boss-same-pipeline" | "quest-height-400"
        ) {
            // Vectors whose primary assertions (3D/height quest recipient filtering or raid pipeline) have no exported l2-party-core helper.
            scope_skipped_n += 1;
            continue;
        }
        let pm = inp
            .get("partyMembers")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("{id}: missing partyMembers"))?;
        let mut p_ids = Vec::with_capacity(pm.len());
        let mut levels = Vec::with_capacity(pm.len());
        for m in pm {
            let mid = m.get("id").and_then(Value::as_i64).ok_or_else(|| format!("{id}: member missing id"))?;
            let lv = m.get("level").and_then(Value::as_f64).ok_or_else(|| format!("{id}: member missing level"))?;
            p_ids.push(mid);
            levels.push(lv);
        }
        let (scope, includes_cc, cc_used) = cc_reward_scope(&p_ids);
        if scope != p_ids || !cc_used || exp.get("ccMembersIncluded").and_then(Value::as_bool) != Some(includes_cc) {
            return Err(format!(
                "{id}: cc_reward_scope=({scope:?},{includes_cc},{cc_used}) != {exp}"
            ));
        }
        let got_low = low_level_count(&levels);
        let got_idx = bonus_index(&levels);
        let got_pct_f = (party_bonus_for_levels(&levels, 1.0) * 100.0).round();
        if !got_pct_f.is_finite() || got_pct_f < 0.0 || got_pct_f > 10_000.0 {
            return Err(format!("{id}: party_bonus_for_levels out of bounds: {got_pct_f}"));
        }
        let got_pct = format!("{got_pct_f:.0}").parse::<i64>().map_err(|_| format!("{id}: bad pct {got_pct_f}"))?;
        if exp.get("lowLevelCount").and_then(Value::as_u64) != u64::try_from(got_low).ok()
            || exp.get("bonusIndex").and_then(Value::as_u64) != u64::try_from(got_idx).ok()
            || exp.get("bonusPct").and_then(Value::as_i64) != Some(got_pct)
        {
            return Err(format!(
                "{id}: party bonus=(low={got_low}, idx={got_idx}, pct={got_pct}) != {exp}"
            ));
        }
        scope_n += 1;
    }
    if mem_n + mem_skipped_n != inv_vecs.len()
        || mem_skipped_n != 2
        || scope_n + scope_skipped_n != scope_vecs.len()
        || scope_skipped_n != 3
    {
        return Err(format!(
            "incomplete party vector coverage (mem={mem_n}+{mem_skipped_n}/{} scope={scope_n}+{scope_skipped_n}/{})",
            inv_vecs.len(),
            scope_vecs.len()
        ));
    }
    Ok((mem_n, scope_n))
}

fn audit_clan_level_vectors(vectors_dir: &Path) -> Result<usize, String> {
    let doc = read_json_file(&vectors_dir.join("clan-level.json"))?;
    let vecs = rule_vectors(&doc, "clan.level_up_cost")?;
    let eval_one = |id: &str, inp: &Value, exp: &Value| -> Result<(), String> {
        let level = i32::try_from(inp.get("level").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing level"))?)
            .map_err(|_| format!("{id}: level out of i32"))?;
        let is_leader = inp.get("isLeader").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing isLeader"))?;
        let dissolving = inp.get("dissolving").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing dissolving"))?;
        let sp = inp.get("sp").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing sp"))?;
        let adena = inp.get("adena").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing adena"))?;
        let proof = match inp.get("proofItemId") {
            Some(Value::Null) | None => None,
            Some(v) => Some(
                u32::try_from(v.as_u64().ok_or_else(|| format!("{id}: bad proofItemId"))?)
                    .map_err(|_| format!("{id}: proofItemId out of u32"))?,
            ),
        };
        let res = check_clan_level_up(level, is_leader, dissolving, sp, adena, proof);
        let want_ok = exp.get("ok").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing expected.ok"))?;
        match (res, want_ok) {
            (Ok(out), true) => {
                if exp.get("nextLevel").and_then(Value::as_i64) != Some(i64::from(out.next_level))
                    || exp.get("spAfter").and_then(Value::as_i64) != Some(out.sp_after)
                    || exp.get("adenaAfter").and_then(Value::as_i64) != Some(out.adena_after)
                    || exp.get("consumedItemId").and_then(Value::as_u64) != out.consumed_item_id.map(u64::from)
                {
                    return Err(format!("{id}: check_clan_level_up={out:?} != {exp}"));
                }
            }
            (Err(code), false) => {
                let want_code = exp.get("code").and_then(Value::as_str).ok_or_else(|| format!("{id}: missing expected.code"))?;
                if code != want_code {
                    return Err(format!("{id}: code='{code}' != '{want_code}'"));
                }
            }
            (other, want) => return Err(format!("{id}: ok mismatch {other:?} vs expected ok={want}")),
        }
        Ok(())
    };
    let mut exec_n = 0usize;
    for v in &vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if let (Some(f_in), Some(s_in), Some(f_exp), Some(s_exp)) = (
            inp.get("first"),
            inp.get("second"),
            exp.get("first"),
            exp.get("second"),
        ) {
            eval_one(&format!("{id}.first"), f_in, f_exp)?;
            eval_one(&format!("{id}.second"), s_in, s_exp)?;
            if exp.get("atomic").and_then(Value::as_bool) != Some(true) {
                return Err(format!("{id}: expected.atomic must be true"));
            }
        } else {
            eval_one(id, inp, exp)?;
        }
        exec_n += 1;
    }
    if exec_n != vecs.len() {
        return Err(format!("clan.level_up_cost executed {exec_n}/{} vectors", vecs.len()));
    }
    Ok(exec_n)
}

fn audit_clan_hall_functions_and_support(config: &OracleConfig) -> Result<String, String> {
    let vectors_dir = config.repo_root.join("verification").join("c4").join("oracle-vectors");
    let doc = read_json_file(&vectors_dir.join("clan-hall.json"))?;
    let vecs = rule_vectors(&doc, "clan_hall.functions")?;
    let mut exec_n = 0usize;
    let mut support_tier_count = 0usize;
    for v in &vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if id == "fee-level-tables" {
            let tables = inp
                .get("tables")
                .and_then(Value::as_object)
                .ok_or_else(|| format!("{id}: missing tables object"))?;
            for (kind, levels_val) in tables {
                let levels_obj = levels_val.as_object().ok_or_else(|| format!("{id}: table '{kind}' not object"))?;
                for (lvl_s, fee_v) in levels_obj {
                    let lvl = lvl_s.parse::<i64>().map_err(|_| format!("{id}: bad level '{lvl_s}'"))?;
                    let want_fee = fee_v.as_i64().ok_or_else(|| format!("{id}: bad fee for {kind}:{lvl}"))?;
                    let got_fee = clan_hall_function_fee(kind, lvl);
                    if got_fee != Some(want_fee) {
                        return Err(format!("{id}: fee({kind},{lvl})={got_fee:?} != {want_fee}"));
                    }
                }
            }
            let sup_doc = read_json_file(&config.data_dir.join("ClanHalls").join("support.json"))?;
            let sup_obj = sup_doc.as_object().ok_or_else(|| "support.json must be object".to_string())?;
            let want_tiers = usize::try_from(
                exp.get("supportTierCount")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| format!("{id}: missing supportTierCount"))?,
            )
            .map_err(|_| format!("{id}: supportTierCount overflow"))?;
            if sup_obj.len() != want_tiers {
                return Err(format!("support.json tiers={} != expected {want_tiers}", sup_obj.len()));
            }
            let want_buffs = inp
                .get("supportBuffs")
                .and_then(Value::as_object)
                .ok_or_else(|| format!("{id}: missing supportBuffs object"))?;
            for (tier, cnt_v) in want_buffs {
                let want_cnt = usize::try_from(
                    cnt_v.as_u64().ok_or_else(|| format!("{id}: bad supportBuffs count for tier '{tier}'"))?,
                )
                .map_err(|_| format!("{id}: supportBuffs overflow for tier '{tier}'"))?;
                let actual_cnt = sup_obj
                    .get(tier)
                    .and_then(Value::as_array)
                    .ok_or_else(|| format!("support.json missing array for tier '{tier}'"))?
                    .len();
                if actual_cnt != want_cnt {
                    return Err(format!("support.json tier '{tier}' has {actual_cnt} buffs != expected {want_cnt}"));
                }
            }
            support_tier_count = sup_obj.len();
            exec_n += 1;
        } else if inp.get("managerNpc").is_some() {
            let out = evaluate_clan_hall_function_set(
                inp.get("managerNpc").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing managerNpc"))?,
                inp.get("ownerClan").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing ownerClan"))?,
                inp.get("leader").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing leader"))?,
                inp.get("serviceDue").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing serviceDue"))?,
                inp.get("grade").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing grade"))?,
                inp.get("kind").and_then(Value::as_str).ok_or_else(|| format!("{id}: missing kind"))?,
                inp.get("level").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing level"))?,
            );
            if exp.get("ok").and_then(Value::as_bool) != Some(out.ok)
                || exp.get("enabled").and_then(Value::as_bool) != Some(out.enabled)
                || exp.get("fee").and_then(Value::as_i64) != out.fee
            {
                return Err(format!("{id}: evaluate_clan_hall_function_set={out:?} != {exp}"));
            }
            exec_n += 1;
        } else if inp.get("spendable").is_some() {
            let (disable, reserve) = evaluate_clan_hall_reserve(
                inp.get("spendable").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing spendable"))?,
                inp.get("due").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing due"))?,
                inp.get("weeklyRent").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing weeklyRent"))?,
            );
            if exp.get("disable").and_then(Value::as_bool) != Some(disable)
                || exp.get("reserve").and_then(Value::as_i64) != Some(reserve)
            {
                return Err(format!("{id}: evaluate_clan_hall_reserve=({disable},{reserve}) != {exp}"));
            }
            exec_n += 1;
        } else if inp.get("kind").is_some() && inp.get("level").is_some() {
            let (fee, mul, exp_r) = evaluate_clan_hall_regen(
                inp.get("kind").and_then(Value::as_str).ok_or_else(|| format!("{id}: missing kind"))?,
                inp.get("level").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing level"))?,
            );
            let want_mul = exp
                .get("regenMultiplier")
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("{id}: missing expected.regenMultiplier"))?;
            if fee != exp.get("fee").and_then(Value::as_i64)
                || (mul - want_mul).abs() > 1e-6
                || Some(exp_r) != exp.get("expRestore").and_then(Value::as_i64)
            {
                return Err(format!("{id}: evaluate_clan_hall_regen=({fee:?},{mul},{exp_r}) != {exp}"));
            }
            exec_n += 1;
        } else if let (Some(owner_can), Some(non_owner_can)) = (
            inp.get("ownerCanManage").and_then(Value::as_bool),
            inp.get("nonOwnerCanManage").and_then(Value::as_bool),
        ) {
            let owner_got = clan_hall_can_toggle_door(owner_can);
            let non_owner_got = clan_hall_can_toggle_door(non_owner_can);
            if exp.get("ownerToggle").and_then(Value::as_bool) != Some(owner_got)
                || exp.get("nonOwnerToggle").and_then(Value::as_bool) != Some(non_owner_got)
            {
                return Err(format!("{id}: door/leave=({owner_got},{non_owner_got}) != {exp}"));
            }
            exec_n += 1;
        } else {
            return Err(format!("{id}: unhandled clan_hall.functions vector shape: {inp}"));
        }
    }
    if exec_n != vecs.len() {
        return Err(format!("clan_hall.functions executed {exec_n}/{} vectors", vecs.len()));
    }
    // Check Bless Shield (1243) active.json MP costs match canonical C4 table across levels 1..=6.
    let active_skills = read_json_file(&config.data_dir.join("Skills").join("Active").join("active.json"))?;
    let bs_levels = active_skills
        .as_array()
        .and_then(|arr| arr.iter().find(|s| s.get("selfId").and_then(Value::as_i64) == Some(1243)))
        .and_then(|s| s.get("levels").and_then(Value::as_array))
        .ok_or_else(|| "active.json missing Bless Shield (1243) levels".to_string())?;
    let mps: Vec<i64> = bs_levels
        .iter()
        .filter_map(|l| l.get("mp").and_then(Value::as_i64))
        .collect();
    if mps != [35, 44, 52, 58, 62, 65] {
        return Err(format!(
            "Bless Shield (1243) MP cost table mismatch: got {mps:?}, expected [35, 44, 52, 58, 62, 65]"
        ));
    }
    Ok(format!(
        "clan_hall.functions vecs={exec_n}, support.json={support_tier_count} tiers, Bless Shield (1243) mp={mps:?}"
    ))
}

fn audit_siege_artifact_vectors(vectors_dir: &Path) -> Result<usize, String> {
    let doc = read_json_file(&vectors_dir.join("siege-rules.json"))?;
    let vecs = rule_vectors(&doc, "siege.artifacts_and_capture")?;
    let mut exec_n = 0usize;
    for v in &vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if let Some(seals_arr) = inp.get("seals").and_then(Value::as_array) {
            let seals: Vec<i64> = seals_arr
                .iter()
                .map(|x| x.as_i64().ok_or_else(|| format!("{id}: non-integer seal entry")))
                .collect::<Result<Vec<_>, _>>()?;
            let clan_id = inp.get("clanId").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing clanId"))?;
            let prev = inp.get("previousOwner").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing previousOwner"))?;
            let former: Vec<i64> = match inp.get("formerOwners").and_then(Value::as_array) {
                Some(a) => a
                    .iter()
                    .map(|x| x.as_i64().ok_or_else(|| format!("{id}: non-integer formerOwners entry")))
                    .collect::<Result<Vec<_>, _>>()?,
                None => Vec::new(),
            };
            let out = evaluate_artifact_capture(&seals, clan_id, prev, &former);
            if exp.get("complete").and_then(Value::as_bool) != Some(out.complete)
                || exp.get("ownershipTransferred").and_then(Value::as_bool) != Some(out.ownership_transferred)
                || exp.get("sealsClearedOnCapture").and_then(Value::as_bool) != Some(out.seals_cleared_on_capture)
            {
                return Err(format!("{id}: evaluate_artifact_capture={out:?} != {exp}"));
            }
            exec_n += 1;
        } else if inp.get("distance").is_some() {
            let level = i32::try_from(
                inp.get("level")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| format!("{id}: missing level"))?,
            )
            .map_err(|_| format!("{id}: level overflow"))?;
            let ok = check_seal_of_ruler(
                inp.get("attacker").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing attacker"))?,
                inp.get("leader").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing leader"))?,
                level,
                inp.get("distance").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing distance"))?,
                inp.get("lineOfSight").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing lineOfSight"))?,
                inp.get("outerDoorOpen").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing outerDoorOpen"))?,
                inp.get("requiredInnerOpen").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing requiredInnerOpen"))?,
                inp.get("alreadyOwnSeal").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing alreadyOwnSeal"))?,
            );
            if exp.get("ok").and_then(Value::as_bool) != Some(ok) {
                return Err(format!("{id}: check_seal_of_ruler={ok} != {exp}"));
            }
            exec_n += 1;
        } else {
            return Err(format!("{id}: unhandled siege.artifacts_and_capture vector shape: {inp}"));
        }
    }
    if exec_n != vecs.len() {
        return Err(format!("siege.artifacts_and_capture executed {exec_n}/{} vectors", vecs.len()));
    }
    Ok(exec_n)
}

fn audit_siege_hq_vectors(vectors_dir: &Path) -> Result<usize, String> {
    let doc = read_json_file(&vectors_dir.join("siege-rules.json"))?;
    let vecs = rule_vectors(&doc, "siege.headquarters_and_siege_skills")?;
    let mut exec_n = 0usize;
    for v in &vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        let skill_id = i32::try_from(
            inp.get("skillId").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing skillId"))?,
        )
        .map_err(|_| format!("{id}: skillId overflow"))?;
        let active = inp.get("active").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing active"))?;
        let attacker = inp.get("attacker").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing attacker"))?;
        let leader = inp.get("leader").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing leader"))?;
        let level = i32::try_from(
            inp.get("level").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing level"))?,
        )
        .map_err(|_| format!("{id}: level overflow"))?;
        if inp.get("inHqField").is_some() {
            let ok = check_hq_placement(
                active,
                attacker,
                leader,
                level,
                inp.get("inHqField").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing inHqField"))?,
                inp.get("inNoHqArea").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing inNoHqArea"))?,
                inp.get("inCastleGrounds").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing inCastleGrounds"))?,
                inp.get("onDryGround").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing onDryGround"))?,
                inp.get("existingHq").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing existingHq"))?,
            );
            if exp.get("ok").and_then(Value::as_bool) != Some(ok) {
                return Err(format!("{id}: check_hq_placement={ok} != {:?}", exp.get("ok")));
            }
            exec_n += 1;
        } else if let Some(want_usable) = exp.get("usable").and_then(Value::as_bool) {
            let (usable, door_only, consumes) = classify_siege_skill(skill_id, active, attacker, leader, level);
            if usable != want_usable
                || exp.get("doorOnly").and_then(Value::as_bool).is_some_and(|w| w != door_only)
                || exp.get("consumesItem").and_then(Value::as_bool).is_some_and(|w| w != consumes)
            {
                return Err(format!("{id}: classify_siege_skill=({usable},{door_only},{consumes}) != {exp}"));
            }
            exec_n += 1;
        } else {
            return Err(format!("{id}: unhandled siege.headquarters_and_siege_skills vector shape: {inp}"));
        }
    }
    if exec_n != vecs.len() {
        return Err(format!("siege.headquarters_and_siege_skills executed {exec_n}/{} vectors", vecs.len()));
    }
    Ok(exec_n)
}

fn audit_clan_war_and_ally_vectors(vectors_dir: &Path) -> Result<(usize, usize), String> {
    let doc = read_json_file(&vectors_dir.join("clan-war.json"))?;
    let policy_vecs = rule_vectors(&doc, "clan_war.period_and_cooldown")?;
    let mut policy_checked = false;
    for v in &policy_vecs {
        let vid = v.get("id").and_then(Value::as_str).unwrap_or("?");
        if vid == "policy-timers" {
            let exp = v.get("expected").ok_or_else(|| "policy-timers missing expected".to_string())?;
            if exp.get("c4WarTimeoutSec").and_then(Value::as_u64) != Some(C4_WAR_TIMEOUT_SEC)
                || exp.get("c4WarTimeoutMs").and_then(Value::as_u64) != Some(C4_WAR_TIMEOUT_MS)
                || exp.get("c4ServerRedeclareCooldownCheck").and_then(Value::as_bool)
                    != Some(C4_SERVER_REDECLARE_COOLDOWN_CHECK)
                || exp.get("publicIntendedRedeclareCooldownSec").and_then(Value::as_u64)
                    != Some(C4_WAR_REDECLARE_COOLDOWN_SEC)
                || exp.get("publicIntendedRedeclareDays").and_then(Value::as_u64)
                    != Some(u64::from(C4_WAR_REDECLARE_COOLDOWN_DAYS))
                || exp.get("preCutoverJsAutoExpiry").and_then(Value::as_bool)
                    != Some(PRE_CUTOVER_JS_AUTO_EXPIRY)
            {
                return Err(format!("policy-timers mismatch against l2_clan_core::clan_rules_ext constants: {exp}"));
            }
            policy_checked = true;
        } else {
            return Err(format!("{vid}: unhandled clan_war.period_and_cooldown vector id"));
        }
    }
    if !policy_checked {
        return Err("clan_war.period_and_cooldown missing policy-timers vector".to_string());
    }
    let rel_vecs = rule_vectors(&doc, "clan_war.relation_bits")?;
    let mut war_n = 0usize;
    for v in &rel_vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        let outgoing = inp.get("outgoing").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing outgoing"))?;
        let incoming = inp.get("incoming").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing incoming"))?;
        let (bits, auto_atk, non_decl) = clan_war_relation_bits(outgoing, incoming);
        if exp.get("bits").and_then(Value::as_u64) != Some(u64::from(bits))
            || exp.get("autoAttackable").and_then(Value::as_bool) != Some(auto_atk)
            || exp.get("nonDeclarationBitSet").and_then(Value::as_bool) != Some(non_decl)
        {
            return Err(format!(
                "{id}: clan_war_relation_bits({outgoing},{incoming})=({bits},{auto_atk},{non_decl}) != {exp}"
            ));
        }
        war_n += 1;
    }
    let ally_vecs = rule_vectors(&doc, "alliance.management")?;
    let mut ally_n = 0usize;
    for v in &ally_vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if let (Some(members), Some(max_clans_u)) = (
            inp.get("members").and_then(Value::as_array),
            inp.get("maxClans").and_then(Value::as_u64),
        ) {
            let max_clans = usize::try_from(max_clans_u).map_err(|_| format!("{id}: maxClans overflow"))?;
            let creation_level = match inp.get("creationClanLevel") {
                Some(Value::Null) | None => None,
                Some(lv) => Some(
                    i32::try_from(lv.as_i64().ok_or_else(|| format!("{id}: bad creationClanLevel"))?)
                        .map_err(|_| format!("{id}: creationClanLevel overflow"))?,
                ),
            };
            let chronicle_limit = match inp.get("chronicleLimit") {
                Some(Value::Null) | None => None,
                Some(cl) => Some(
                    usize::try_from(cl.as_u64().ok_or_else(|| format!("{id}: bad chronicleLimit"))?)
                        .map_err(|_| format!("{id}: chronicleLimit overflow"))?,
                ),
            };
            let out = evaluate_alliance_formation(members.len(), max_clans, creation_level, chronicle_limit);
            if let Some(want) = exp.get("formOk").and_then(Value::as_bool) {
                if out.form_ok != want {
                    return Err(format!("{id}: evaluate_alliance_formation={out:?} != {exp}"));
                }
            }
            if let Some(want_cnt) = exp.get("memberCount").and_then(Value::as_u64) {
                if u64::try_from(out.member_count).ok() != Some(want_cnt) {
                    return Err(format!("{id}: member_count={} != {want_cnt}", out.member_count));
                }
            }
            if let Some(want_max) = exp.get("maxAllianceClans").and_then(Value::as_u64) {
                if u64::try_from(out.max_alliance_clans).ok() != Some(want_max) {
                    return Err(format!("{id}: max_alliance_clans={} != {want_max}", out.max_alliance_clans));
                }
            }
            if let Some(want_lv) = exp.get("creationLevelOk").and_then(Value::as_bool) {
                if out.creation_level_ok != want_lv {
                    return Err(format!("{id}: creation_level_ok={} != {want_lv}", out.creation_level_ok));
                }
            }
            if let Some(want_reason) = exp.get("reason").and_then(Value::as_str) {
                if out.reason != Some(want_reason) {
                    return Err(format!("{id}: reason={:?} != Some({want_reason})", out.reason));
                }
            }
            ally_n += 1;
        } else if let (Some(days), Some(hours)) = (
            inp.get("daysSinceDissolve").and_then(Value::as_i64),
            inp.get("hoursSinceOust").and_then(Value::as_i64),
        ) {
            let (dissolve_ok, oust_ok) = evaluate_alliance_cooldowns(days, hours);
            if exp.get("createAfterDissolveOk").and_then(Value::as_bool) != Some(dissolve_ok)
                || exp.get("oustDismissPenaltyOk").and_then(Value::as_bool) != Some(oust_ok)
                || exp.get("createAfterDissolveDays").and_then(Value::as_i64) != Some(ALLIANCE_CREATE_AFTER_DISSOLVE_DAYS)
                || exp.get("oustDismissPenaltyHours").and_then(Value::as_i64) != Some(ALLIANCE_OUST_DISMISS_PENALTY_HOURS)
            {
                return Err(format!(
                    "{id}: evaluate_alliance_cooldowns({days},{hours})=({dissolve_ok},{oust_ok}) != {exp}"
                ));
            }
            ally_n += 1;
        } else if id == "gap-audit" {
            if exp.get("maxAllianceClans").and_then(Value::as_u64) != u64::try_from(MAX_ALLIANCE_CLANS).ok()
                || exp.get("creationMinClanLevel").and_then(Value::as_i64) != Some(i64::from(ALLIANCE_CREATION_MIN_CLAN_LEVEL))
                || exp.get("createAfterDissolveDays").and_then(Value::as_i64) != Some(ALLIANCE_CREATE_AFTER_DISSOLVE_DAYS)
                || exp.get("oustDismissPenaltyHours").and_then(Value::as_i64) != Some(ALLIANCE_OUST_DISMISS_PENALTY_HOURS)
            {
                return Err(format!("{id}: alliance gap-audit constants mismatch: {exp}"));
            }
            ally_n += 1;
        } else {
            return Err(format!("{id}: unhandled alliance.management vector shape: {inp}"));
        }
    }
    if war_n != rel_vecs.len() || ally_n != ally_vecs.len() {
        return Err(format!(
            "incomplete clan-war/alliance vectors (war={war_n}/{} ally={ally_n}/{})",
            rel_vecs.len(),
            ally_vecs.len()
        ));
    }
    Ok((war_n, ally_n))
}

fn wait_user_info_store_type(
    client: &mut C4WireClient,
    since_seq: u64,
    expected_actor_id: i32,
    expected_store_type: u8,
    timeout: Duration,
) -> Result<u8, String> {
    let deadline = Instant::now() + timeout;
    let mut last_seen = None;
    let mut cursor = since_seq;
    while Instant::now() < deadline {
        let rem = deadline.saturating_duration_since(Instant::now());
        if let Ok(pkt) = client.wait_packet(cursor, rem.min(Duration::from_millis(250)), |p| {
            p.opcode == Some(0x04)
                && decode_user_info(&p.body).is_ok_and(|ui| ui.actor_id == expected_actor_id)
        }) {
            cursor = pkt.seq.saturating_add(1);
            let ui = decode_user_info(&pkt.body)
                .map_err(|e| format!("decode UserInfo (0x04): {e:?}"))?;
            last_seen = Some(ui.store_type);
            if ui.store_type == expected_store_type {
                return Ok(ui.store_type);
            }
        }
    }
    Err(format!(
        "timed out waiting for UserInfo store_type={expected_store_type} (last_seen={last_seen:?})"
    ))
}

fn do_p2p_trade_transfer(
    from: &mut C4WireClient,
    to: &mut C4WireClient,
    db_path: &Path,
    from_char: &str,
    from_items: &[(i32, i32)],
    timeout: Duration,
) -> Result<(), String> {
    let to_id = to.actor_id().ok_or_else(|| "missing target actor_id".to_string())?;
    let seq_req = to.next_seq();
    from.trade_request(to_id)?;
    to.wait_packet(seq_req, timeout, |p| p.opcode == Some(0x5e))?;
    let seq_f_start = from.next_seq();
    let seq_t_start = to.next_seq();
    to.answer_trade_request(1)?;
    from.wait_packet(seq_f_start, timeout, |p| p.opcode == Some(0x1e))?;
    to.wait_packet(seq_t_start, timeout, |p| p.opcode == Some(0x1e))?;
    for &(self_id, count) in from_items {
        if count <= 0 {
            continue;
        }
        let oid = query_unequipped_item_obj_id_ro(db_path, from_char, self_id)?;
        let seq_own = from.next_seq();
        let seq_other = to.next_seq();
        from.add_trade_item(oid, count, 1)?;
        from.wait_packet(seq_own, timeout, |p| p.opcode == Some(0x20))?;
        to.wait_packet(seq_other, timeout, |p| p.opcode == Some(0x21))?;
    }
    let seq_f_done = from.next_seq();
    let seq_t_done = to.next_seq();
    from.trade_done(1)?;
    to.trade_done(1)?;
    let f_done = decode_trade_done(
        &from
            .wait_packet(seq_f_done, timeout, |p| p.opcode == Some(0x22))?
            .body,
    )
    .map_err(|e| format!("decode from TradeDone: {e:?}"))?;
    let t_done = decode_trade_done(
        &to.wait_packet(seq_t_done, timeout, |p| p.opcode == Some(0x22))?
            .body,
    )
    .map_err(|e| format!("decode to TradeDone: {e:?}"))?;
    if f_done.result != 1 || t_done.result != 1 {
        return Err(format!(
            "helper trade transfer failed: from={} to={}",
            f_done.result, t_done.result
        ));
    }
    from.pump(Duration::from_millis(120));
    to.pump(Duration::from_millis(120));
    Ok(())
}

fn run_p2p_trade_commit_cancel(
    game_port: u16,
    c1_slot: &mut Option<C4WireClient>,
    c2_slot: &mut Option<C4WireClient>,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, String> {
    let c1 = c1_slot.as_mut().ok_or_else(|| "missing c1".to_string())?;
    let c2 = c2_slot.as_mut().ok_or_else(|| "missing c2".to_string())?;
    let id1 = c1.actor_id().ok_or_else(|| "missing c1 actor_id".to_string())?;
    let id2 = c2.actor_id().ok_or_else(|| "missing c2 actor_id".to_string())?;

    teleport_and_appear(c1, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, timeout)?;
    teleport_and_appear(c2, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, timeout)?;
    admin_give_adena(c1, CHAR_1, 5_000, timeout)?;
    admin_give_adena(c2, CHAR_2, 5_000, timeout)?;
    admin_shop_buy(c1, "supply-soulshots", Some(SOULSHOT_NG_ID), 5, timeout)?;
    admin_shop_buy(c2, "supply-soulshots", Some(SOULSHOT_NG_ID), 5, timeout)?;

    let equipped_oid = match query_equipped_item_obj_id_ro(db_path, CHAR_1)? {
        Some(oid) => oid,
        None => {
            admin_shop_buy(c1, "weapon-none", Some(1), 1, timeout)?;
            let oid = query_unequipped_item_obj_id_ro(db_path, CHAR_1, 1)?;
            c1.use_item(oid)?;
            c1.pump(Duration::from_millis(200));
            query_equipped_item_obj_id_ro(db_path, CHAR_1)?
                .ok_or_else(|| "failed equipping Dagger for trade guard".to_string())?
        }
    };

    let c1_adena0 = query_item_amount_ro(db_path, CHAR_1, ADENA_ITEM_ID)?;
    let c2_adena0 = query_item_amount_ro(db_path, CHAR_2, ADENA_ITEM_ID)?;
    let c1_shots0 = query_item_amount_ro(db_path, CHAR_1, SOULSHOT_NG_ID)?;
    let c2_shots0 = query_item_amount_ro(db_path, CHAR_2, SOULSHOT_NG_ID)?;
    let c1_adena_oid = query_unequipped_item_obj_id_ro(db_path, CHAR_1, ADENA_ITEM_ID)?;
    let c2_adena_oid = query_unequipped_item_obj_id_ro(db_path, CHAR_2, ADENA_ITEM_ID)?;
    let c1_shot_oid = query_unequipped_item_obj_id_ro(db_path, CHAR_1, SOULSHOT_NG_ID)?;
    let c2_shot_oid = query_unequipped_item_obj_id_ro(db_path, CHAR_2, SOULSHOT_NG_ID)?;

    // 1. Positive commit: c1 offers 500 Adena + 2 shots; c2 offers 200 Adena + 1 shot.
    let seq_req = c2.next_seq();
    c1.trade_request(id2)?;
    let req_pkt = c2.wait_packet(seq_req, timeout, |p| p.opcode == Some(0x5e))?;
    let req = decode_send_trade_request(&req_pkt.body)
        .map_err(|e| format!("decode SendTradeRequest: {e:?}"))?;
    if req.sender_id != id1 {
        return Err(format!("SendTradeRequest sender_id={} != {id1}", req.sender_id));
    }
    let seq_s1 = c1.next_seq();
    let seq_s2 = c2.next_seq();
    c2.answer_trade_request(1)?;
    let ts1 = decode_trade_start(
        &c1.wait_packet(seq_s1, timeout, |p| p.opcode == Some(0x1e))?
            .body,
    )
    .map_err(|e| format!("decode c1 TradeStart: {e:?}"))?;
    let ts2 = decode_trade_start(
        &c2.wait_packet(seq_s2, timeout, |p| p.opcode == Some(0x1e))?
            .body,
    )
    .map_err(|e| format!("decode c2 TradeStart: {e:?}"))?;
    if ts1.partner_id != id2 || ts2.partner_id != id1 {
        return Err(format!(
            "TradeStart partner mismatch: c1->{} c2->{}",
            ts1.partner_id, ts2.partner_id
        ));
    }

    // Add valid lines on both sides.
    for (oid, count) in [(c1_adena_oid, 500), (c1_shot_oid, 2)] {
        let s_own = c1.next_seq();
        let s_oth = c2.next_seq();
        c1.add_trade_item(oid, count, 1)?;
        c1.wait_packet(s_own, timeout, |p| p.opcode == Some(0x20))?;
        c2.wait_packet(s_oth, timeout, |p| p.opcode == Some(0x21))?;
    }
    for (oid, count) in [(c2_adena_oid, 200), (c2_shot_oid, 1)] {
        let s_own = c2.next_seq();
        let s_oth = c1.next_seq();
        c2.add_trade_item(oid, count, 1)?;
        c2.wait_packet(s_own, timeout, |p| p.opcode == Some(0x20))?;
        c1.wait_packet(s_oth, timeout, |p| p.opcode == Some(0x21))?;
    }

    // Guards inside active trade before confirm: over-owned count & equipped item must fail with 0x25.
    drain_trailing_packets(c1);
    let over_amt = i32::try_from(c1_adena0.saturating_add(1).min(i64::from(i32::MAX)))
        .map_err(|_| "over_amt overflow".to_string())?;
    let seq_over = c1.next_seq();
    c1.add_trade_item(c1_adena_oid, over_amt, 1)?;
    c1.wait_packet(seq_over, Duration::from_secs(3), |p| p.opcode == Some(0x25))
        .map_err(|e| format!("over-owned AddTradeItem did not return ActionFailed (0x25): {e}"))?;

    drain_trailing_packets(c1);
    let seq_eq = c1.next_seq();
    c1.add_trade_item(equipped_oid, 1, 1)?;
    c1.wait_packet(seq_eq, Duration::from_secs(3), |p| p.opcode == Some(0x25))
        .map_err(|e| format!("equipped AddTradeItem did not return ActionFailed (0x25): {e}"))?;

    // Both confirm TradeDone(1).
    let seq_d1 = c1.next_seq();
    let seq_d2 = c2.next_seq();
    c1.trade_done(1)?;
    c2.trade_done(1)?;
    let d1 = decode_trade_done(
        &c1.wait_packet(seq_d1, timeout, |p| p.opcode == Some(0x22))?
            .body,
    )
    .map_err(|e| format!("decode c1 TradeDone(1): {e:?}"))?;
    let d2 = decode_trade_done(
        &c2.wait_packet(seq_d2, timeout, |p| p.opcode == Some(0x22))?
            .body,
    )
    .map_err(|e| format!("decode c2 TradeDone(1): {e:?}"))?;
    if d1.result != 1 || d2.result != 1 {
        return Err(format!("positive trade TradeDone mismatch: c1={} c2={}", d1.result, d2.result));
    }
    c1.wait_packet(seq_d1, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("c1 missing ItemsList (0x1b) after trade commit: {e}"))?;
    c2.wait_packet(seq_d2, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("c2 missing ItemsList (0x1b) after trade commit: {e}"))?;

    let c1_adena1 = query_item_amount_ro(db_path, CHAR_1, ADENA_ITEM_ID)?;
    let c2_adena1 = query_item_amount_ro(db_path, CHAR_2, ADENA_ITEM_ID)?;
    let c1_shots1 = query_item_amount_ro(db_path, CHAR_1, SOULSHOT_NG_ID)?;
    let c2_shots1 = query_item_amount_ro(db_path, CHAR_2, SOULSHOT_NG_ID)?;
    if c1_adena0 - c1_adena1 != 300
        || c2_adena1 - c2_adena0 != 300
        || c1_shots0 - c1_shots1 != 1
        || c2_shots1 - c2_shots0 != 1
    {
        return Err(format!(
            "positive trade SQLite mismatch: c1_adena {c1_adena0}->{c1_adena1} c2_adena {c2_adena0}->{c2_adena1} c1_shots {c1_shots0}->{c1_shots1} c2_shots {c2_shots0}->{c2_shots1}"
        ));
    }

    // Relog c2 and verify committed trade persisted on wire (0x1b) and in SQLite.
    relog_oracle_client(c2_slot, game_port, ACCOUNT_2, timeout)?;
    let c2 = c2_slot.as_mut().ok_or_else(|| "missing c2 after relog".to_string())?;
    let seq_inv = c2.next_seq();
    c2.send_packet(PacketWriter::new(0x0f))?;
    let inv_pkt = c2.wait_packet(seq_inv, timeout, |p| p.opcode == Some(0x1b))?;
    let inv_relog = decode_items_list(&inv_pkt.body)
        .map_err(|e| format!("decode c2 relog ItemsList: {e:?}"))?;
    let wire_adena: i64 = inv_relog
        .items
        .iter()
        .filter(|it| it.item_id == ADENA_ITEM_ID)
        .map(|it| i64::from(it.amount))
        .sum();
    let wire_shots: i64 = inv_relog
        .items
        .iter()
        .filter(|it| it.item_id == SOULSHOT_NG_ID)
        .map(|it| i64::from(it.amount))
        .sum();
    if wire_adena != c2_adena1 || wire_shots != c2_shots1 {
        return Err(format!(
            "c2 relog trade persistence mismatch: wire adena={wire_adena} (exp {c2_adena1}), shots={wire_shots} (exp {c2_shots1})"
        ));
    }
    teleport_and_appear(c2, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, timeout)?;

    // 2. Atomic cancel rollback: open trade, both add items & Adena, c1 cancels -> zero change.
    let c1 = c1_slot.as_mut().ok_or_else(|| "missing c1".to_string())?;
    let c1_adena_oid2 = query_unequipped_item_obj_id_ro(db_path, CHAR_1, ADENA_ITEM_ID)?;
    let c2_adena_oid2 = query_unequipped_item_obj_id_ro(db_path, CHAR_2, ADENA_ITEM_ID)?;
    let c1_shot_oid2 = query_unequipped_item_obj_id_ro(db_path, CHAR_1, SOULSHOT_NG_ID)?;
    let c2_shot_oid2 = query_unequipped_item_obj_id_ro(db_path, CHAR_2, SOULSHOT_NG_ID)?;
    let seq_req2 = c2.next_seq();
    c1.trade_request(id2)?;
    c2.wait_packet(seq_req2, timeout, |p| p.opcode == Some(0x5e))?;
    let seq_cs1 = c1.next_seq();
    let seq_cs2 = c2.next_seq();
    c2.answer_trade_request(1)?;
    c1.wait_packet(seq_cs1, timeout, |p| p.opcode == Some(0x1e))?;
    c2.wait_packet(seq_cs2, timeout, |p| p.opcode == Some(0x1e))?;
    c1.add_trade_item(c1_adena_oid2, 250, 1)?;
    c1.add_trade_item(c1_shot_oid2, 1, 1)?;
    c2.add_trade_item(c2_adena_oid2, 100, 1)?;
    c2.add_trade_item(c2_shot_oid2, 1, 1)?;
    c1.pump(Duration::from_millis(120));
    c2.pump(Duration::from_millis(120));
    let seq_cd1 = c1.next_seq();
    let seq_cd2 = c2.next_seq();
    c1.trade_done(0)?;
    let cd1 = decode_trade_done(
        &c1.wait_packet(seq_cd1, timeout, |p| p.opcode == Some(0x22))?
            .body,
    )
    .map_err(|e| format!("decode cancel c1 TradeDone: {e:?}"))?;
    let cd2 = decode_trade_done(
        &c2.wait_packet(seq_cd2, timeout, |p| p.opcode == Some(0x22))?
            .body,
    )
    .map_err(|e| format!("decode cancel c2 TradeDone: {e:?}"))?;
    if cd1.result != 0 || cd2.result != 0 {
        return Err(format!("cancel trade expected TradeDone(0), got c1={} c2={}", cd1.result, cd2.result));
    }
    if query_item_amount_ro(db_path, CHAR_1, ADENA_ITEM_ID)? != c1_adena1
        || query_item_amount_ro(db_path, CHAR_2, ADENA_ITEM_ID)? != c2_adena1
        || query_item_amount_ro(db_path, CHAR_1, SOULSHOT_NG_ID)? != c1_shots1
        || query_item_amount_ro(db_path, CHAR_2, SOULSHOT_NG_ID)? != c2_shots1
    {
        return Err("cancel trade mutated inventories or Adena".to_string());
    }

    // 3. Barrier-synced anti-dupe race: concurrent TradeDone(1) vs TradeDone(0).
    let sum_adena_before = c1_adena1 + c2_adena1;
    let sum_shots_before = c1_shots1 + c2_shots1;
    let seq_req3 = c2.next_seq();
    c1.trade_request(id2)?;
    c2.wait_packet(seq_req3, timeout, |p| p.opcode == Some(0x5e))?;
    let seq_rs1 = c1.next_seq();
    let seq_rs2 = c2.next_seq();
    c2.answer_trade_request(1)?;
    c1.wait_packet(seq_rs1, timeout, |p| p.opcode == Some(0x1e))?;
    c2.wait_packet(seq_rs2, timeout, |p| p.opcode == Some(0x1e))?;
    c1.add_trade_item(c1_adena_oid2, 200, 1)?;
    c1.add_trade_item(c1_shot_oid2, 1, 1)?;
    c2.add_trade_item(c2_adena_oid2, 100, 1)?;
    c1.pump(Duration::from_millis(120));
    c2.pump(Duration::from_millis(120));
    c1.trade_done(1)?;
    c2.pump(Duration::from_millis(120));

    let seq_rd1 = c1.next_seq();
    let seq_rd2 = c2.next_seq();
    let barrier = std::sync::Barrier::new(2);
    let (r1, r2) = {
        let c1_ref = &mut *c1;
        let c2_ref = &mut *c2;
        std::thread::scope(|s| {
            let b1 = &barrier;
            let b2 = &barrier;
            let h1 = s.spawn(move || -> Result<i32, String> {
                b1.wait();
                c2_ref.trade_done(1)?;
                let p = c2_ref.wait_packet(seq_rd2, timeout, |p| p.opcode == Some(0x22))?;
                Ok(decode_trade_done(&p.body)
                    .map_err(|e| format!("decode race c2 TradeDone: {e:?}"))?
                    .result)
            });
            let h2 = s.spawn(move || -> Result<i32, String> {
                b2.wait();
                c1_ref.trade_done(0)?;
                let p = c1_ref.wait_packet(seq_rd1, timeout, |p| p.opcode == Some(0x22))?;
                Ok(decode_trade_done(&p.body)
                    .map_err(|e| format!("decode race c1 TradeDone: {e:?}"))?
                    .result)
            });
            (
                h1.join().unwrap_or_else(|_| Err("race thread 1 panicked".to_string())),
                h2.join().unwrap_or_else(|_| Err("race thread 2 panicked".to_string())),
            )
        })
    };
    let (res_c2, res_c1) = (r1?, r2?);
    if res_c1 != res_c2 || (res_c1 != 0 && res_c1 != 1) {
        return Err(format!("race TradeDone mismatch: c1={res_c1} c2={res_c2}"));
    }
    c1.pump(Duration::from_millis(150));
    c2.pump(Duration::from_millis(150));
    let sum_adena_after = query_item_amount_ro(db_path, CHAR_1, ADENA_ITEM_ID)?
        + query_item_amount_ro(db_path, CHAR_2, ADENA_ITEM_ID)?;
    let sum_shots_after = query_item_amount_ro(db_path, CHAR_1, SOULSHOT_NG_ID)?
        + query_item_amount_ro(db_path, CHAR_2, SOULSHOT_NG_ID)?;
    if sum_adena_after != sum_adena_before || sum_shots_after != sum_shots_before {
        return Err(format!(
            "trade race conservation violated: adena {sum_adena_before}->{sum_adena_after} shots {sum_shots_before}->{sum_shots_after}"
        ));
    }

    // Verify follow-up trade request unlocks cleanly after race.
    let seq_fu = c2.next_seq();
    c1.trade_request(id2)?;
    c2.wait_packet(seq_fu, timeout, |p| p.opcode == Some(0x5e))?;
    let seq_fu_d = c1.next_seq();
    c2.answer_trade_request(0)?;
    c1.wait_packet(seq_fu_d, timeout, |p| p.opcode == Some(0x22))?;

    Ok(format!(
        "commit ok (delta 300 adena/1 shot, persisted across relog), guards ok, cancel rollback ok, race result={res_c1} conserved (adena={sum_adena_after}, shots={sum_shots_after})"
    ))
}

fn wait_party_op(
    client: &mut C4WireClient,
    since_seq: u64,
    opcode: u8,
    timeout: Duration,
    label: &str,
) -> Result<Vec<u8>, String> {
    client
        .wait_packet(since_seq, timeout, |p| p.opcode == Some(opcode))
        .map(|p| p.body)
        .map_err(|e| {
            let ops: Vec<Option<u8>> = client.packets_from(since_seq).map(|p| p.opcode).collect();
            format!("{label} missing 0x{opcode:02x}: {e} (ops={ops:02x?})")
        })
}

fn wait_party_sysmsg(
    client: &mut C4WireClient,
    since_seq: u64,
    msg_id: i32,
    expected_name: &str,
    timeout: Duration,
    label: &str,
) -> Result<(), String> {
    client
        .wait_packet(since_seq, timeout, |p| {
            p.opcode == Some(0x64)
                && decode_system_message(&p.body).is_ok_and(|m| {
                    m.message_id == msg_id
                        && matches!(m.params.first(), Some(SysMsgParam::Text(name)) if name == expected_name)
                })
        })
        .map(|_| ())
        .map_err(|e| {
            let ops: Vec<Option<u8>> = client.packets_from(since_seq).map(|p| p.opcode).collect();
            format!("{label} missing SysMsg {msg_id} for {expected_name}: {e} (ops={ops:02x?})")
        })
}

fn assert_party_action_failed(
    client: &mut C4WireClient,
    label: &str,
    send: impl FnOnce(&mut C4WireClient) -> Result<(), String>,
) -> Result<(), String> {
    drain_trailing_packets(client);
    let seq = client.next_seq();
    send(client)?;
    client
        .wait_packet(seq, Duration::from_secs(3), |p| p.opcode == Some(0x25))
        .map_err(|e| format!("{label}: expected ActionFailed (0x25): {e}"))?;
    client.pump(Duration::from_millis(120));
    if let Some(bad) = client
        .packets_from(seq)
        .find(|p| matches!(p.opcode, Some(0x39 | 0x3a | 0x4e | 0x4f | 0x50 | 0x51)))
    {
        return Err(format!(
            "{label}: rejected request unexpectedly emitted party opcode {:02x?}",
            bad.opcode
        ));
    }
    Ok(())
}

fn run_party_invite_accept_dismiss(
    game_port: u16,
    c1: &mut C4WireClient,
    c2_slot: &mut Option<C4WireClient>,
    timeout: Duration,
) -> Result<String, String> {
    const ACCOUNT_P3: &str = "headless_p3";
    const CHAR_P3: &str = "HeadlessParty3";
    const SYSMSG_JOINED_PARTY: i32 = 107;
    const SYSMSG_LEFT_PARTY: i32 = 108;
    const SYSMSG_EXPELLED_FROM_PARTY: i32 = 201;
    const SYSMSG_BECAME_PARTY_LEADER: i32 = 1384;

    let id1 = c1
        .actor_id()
        .ok_or_else(|| "missing c1 actor_id for party lifecycle".to_string())?;
    let c2_ref = c2_slot
        .as_mut()
        .ok_or_else(|| "missing c2 client for party lifecycle".to_string())?;
    let id2 = c2_ref
        .actor_id()
        .ok_or_else(|| "missing c2 actor_id for party lifecycle".to_string())?;

    ensure_char(game_port, ACCOUNT_P3, CHAR_P3, timeout)?;
    let (mut c3, _) = login_and_read(game_port, ACCOUNT_P3, false, 200, timeout)?;
    let res = (|| -> Result<String, String> {
        let id3 = c3
            .actor_id()
            .ok_or_else(|| "missing c3 actor_id for party lifecycle".to_string())?;
        let c2 = c2_slot
            .as_mut()
            .ok_or_else(|| "missing c2 client".to_string())?;
        drain_trailing_packets(c1);
        drain_trailing_packets(c2);
        drain_trailing_packets(&mut c3);

        // 1. Solo negative controls (before any party exists)
        assert_party_action_failed(c1, "self-invite", |cl| cl.ask_for_team_up(CHAR_1, 0))?;
        assert_party_action_failed(c1, "offline-invite", |cl| {
            cl.ask_for_team_up("NoSuchPartyTarget", 0)
        })?;
        assert_party_action_failed(c2, "answer-without-pending", |cl| cl.answer_for_team_up(1))?;
        assert_party_action_failed(c1, "solo-leave", |cl| cl.dismiss_party())?;
        assert_party_action_failed(c1, "solo-dismiss", |cl| cl.request_dismiss_party())?;
        assert_party_action_failed(c1, "solo-oust", |cl| cl.oust_party_member(CHAR_2))?;
        assert_party_action_failed(c1, "solo-change-leader", |cl| {
            cl.change_party_leader(CHAR_2)
        })?;

        // 2. Distribution clamp (9 -> 4) + pending-invite conflict + explicit reject (0)
        let seq_c2_rej = c2.next_seq();
        let seq_c3_conflict = c3.next_seq();
        c1.ask_for_team_up(CHAR_2, 9)?;
        let inv_pkt = c2
            .wait_packet(seq_c2_rej, timeout, |p| p.opcode == Some(0x39))
            .map_err(|e| format!("invite(9) did not emit AskForTeamUp (0x39): {e}"))?;
        let inv = decode_ask_for_team_up(&inv_pkt.body)
            .map_err(|e| format!("decode AskForTeamUp (0x39): {e:?}"))?;
        if inv.requestor_name != CHAR_1 || inv.distribution != 4 {
            return Err(format!("invite clamp mismatch: {inv:?}"));
        }
        assert_party_action_failed(c1, "pending-invite-conflict", |cl| {
            cl.ask_for_team_up(CHAR_P3, 0)
        })?;
        c3.pump(Duration::from_millis(120));
        if c3.packets_from(seq_c3_conflict).any(|p| p.opcode == Some(0x39)) {
            return Err("pending-invite conflict leaked AskForTeamUp (0x39) to c3".to_string());
        }
        let seq_c1_rej = c1.next_seq();
        c2.answer_for_team_up(0)?;
        let rej_jp = decode_join_party(
            &c1.wait_packet(seq_c1_rej, timeout, |p| p.opcode == Some(0x3a))?
                .body,
        )
        .map_err(|e| format!("decode decline JoinParty: {e}"))?;
        if rej_jp.response != 0 {
            return Err(format!("decline(0) expected JoinParty(0), got {}", rej_jp.response));
        }
        c1.pump(Duration::from_millis(120));
        if c1
            .packets_from(seq_c1_rej)
            .any(|p| matches!(p.opcode, Some(0x4e | 0x4f)))
        {
            return Err("decline(0) unexpectedly opened party window on c1".to_string());
        }
        assert_party_action_failed(c2, "re-answer-after-decline", |cl| cl.answer_for_team_up(1))?;

        // 3. Auto-refuse / busy decline (-1)
        let seq_c2_busy = c2.next_seq();
        c1.ask_for_team_up(CHAR_2, 3)?;
        let inv_busy = decode_ask_for_team_up(
            &c2.wait_packet(seq_c2_busy, timeout, |p| p.opcode == Some(0x39))?
                .body,
        )
        .map_err(|e| format!("decode busy AskForTeamUp: {e:?}"))?;
        if inv_busy.distribution != 3 {
            return Err(format!("expected dist=3 on busy invite, got {}", inv_busy.distribution));
        }
        let seq_c1_busy = c1.next_seq();
        c2.answer_for_team_up(-1)?;
        let busy_jp = decode_join_party(
            &c1.wait_packet(seq_c1_busy, timeout, |p| p.opcode == Some(0x3a))?
                .body,
        )
        .map_err(|e| format!("decode busy JoinParty: {e}"))?;
        if busy_jp.response != -1 {
            return Err(format!(
                "decline(-1) expected JoinParty(-1), got {}",
                busy_jp.response
            ));
        }

        // 4. Positive invite(dist=3) + accept (c1 + c2) + member-side negative guards
        let seq_c2_inv = c2.next_seq();
        c1.ask_for_team_up(CHAR_2, 3)?;
        let inv2 = decode_ask_for_team_up(
            &c2.wait_packet(seq_c2_inv, timeout, |p| p.opcode == Some(0x39))?
                .body,
        )
        .map_err(|e| format!("decode accept AskForTeamUp: {e:?}"))?;
        if inv2.requestor_name != CHAR_1 || inv2.distribution != 3 {
            return Err(format!("accept invite mismatch: {inv2:?}"));
        }
        let seq_c1_acc = c1.next_seq();
        let seq_c2_acc = c2.next_seq();
        c2.answer_for_team_up(1)?;
        let jp_ok = decode_join_party(
            &c1.wait_packet(seq_c1_acc, timeout, |p| p.opcode == Some(0x3a))?
                .body,
        )
        .map_err(|e| format!("decode accept JoinParty: {e}"))?;
        if jp_ok.response != 1 {
            return Err(format!("accept expected JoinParty(1), got {}", jp_ok.response));
        }
        let add_c1 = decode_party_small_window_add(
            &c1.wait_packet(seq_c1_acc, timeout, |p| p.opcode == Some(0x4f))?
                .body,
        )
        .map_err(|e| format!("decode c1 PartySmallWindowAdd (0x4f): {e:?}"))?;
        if add_c1.leader_id != id1 || add_c1.distribution != 3 || add_c1.member.id != id2 {
            return Err(format!("unexpected c1 0x4f after c2 join: {add_c1:?}"));
        }
        wait_party_sysmsg(c1, seq_c1_acc, SYSMSG_JOINED_PARTY, CHAR_2, timeout, "c1 join")?;
        let all_c2 = decode_party_small_window_all(
            &c2.wait_packet(seq_c2_acc, timeout, |p| p.opcode == Some(0x4e))?
                .body,
        )
        .map_err(|e| format!("decode c2 PartySmallWindowAll (0x4e): {e:?}"))?;
        if all_c2.leader_id != id1
            || all_c2.distribution != 3
            || !all_c2.members.iter().any(|m| m.id == id1)
        {
            return Err(format!("unexpected c2 0x4e after join: {all_c2:?}"));
        }

        assert_party_action_failed(c1, "invite-already-in-party", |cl| {
            cl.ask_for_team_up(CHAR_2, 0)
        })?;
        let seq_c3_nl = c3.next_seq();
        assert_party_action_failed(c2, "non-leader-invite", |cl| {
            cl.ask_for_team_up(CHAR_P3, 0)
        })?;
        c3.pump(Duration::from_millis(120));
        if c3.packets_from(seq_c3_nl).any(|p| p.opcode == Some(0x39)) {
            return Err("non-leader invite leaked AskForTeamUp (0x39) to c3".to_string());
        }
        assert_party_action_failed(c2, "non-leader-dismiss", |cl| cl.request_dismiss_party())?;
        assert_party_action_failed(c2, "non-leader-oust", |cl| cl.oust_party_member(CHAR_1))?;
        assert_party_action_failed(c2, "non-leader-change-leader", |cl| {
            cl.change_party_leader(CHAR_2)
        })?;

        // 5. 3rd member joins: existing party distribution (3) overrides invite arg (1)
        let seq_c3_inv = c3.next_seq();
        c1.ask_for_team_up(CHAR_P3, 1)?;
        let inv3 = decode_ask_for_team_up(
            &c3.wait_packet(seq_c3_inv, timeout, |p| p.opcode == Some(0x39))?
                .body,
        )
        .map_err(|e| format!("decode c3 AskForTeamUp: {e:?}"))?;
        if inv3.distribution != 3 {
            return Err(format!(
                "existing party dist=3 must override invite arg 1, got {}",
                inv3.distribution
            ));
        }
        let seq_c1_j3 = c1.next_seq();
        let seq_c2_j3 = c2.next_seq();
        let seq_c3_j3 = c3.next_seq();
        c3.answer_for_team_up(1)?;
        wait_party_op(c1, seq_c1_j3, 0x3a, timeout, "step5 c1 join3")?;
        let add1_c3 = decode_party_small_window_add(
            &c1.wait_packet(seq_c1_j3, timeout, |p| p.opcode == Some(0x4f))?
                .body,
        )
        .map_err(|e| format!("decode c1 0x4f for c3: {e:?}"))?;
        let add2_c3 = decode_party_small_window_add(
            &c2.wait_packet(seq_c2_j3, timeout, |p| p.opcode == Some(0x4f))?
                .body,
        )
        .map_err(|e| format!("decode c2 0x4f for c3: {e:?}"))?;
        let all_c3 = decode_party_small_window_all(
            &c3.wait_packet(seq_c3_j3, timeout, |p| p.opcode == Some(0x4e))?
                .body,
        )
        .map_err(|e| format!("decode c3 0x4e: {e:?}"))?;
        if add1_c3.member.id != id3
            || add1_c3.distribution != 3
            || add2_c3.member.id != id3
            || add2_c3.distribution != 3
            || all_c3.leader_id != id1
            || all_c3.distribution != 3
            || all_c3.members.len() != 2
        {
            return Err(format!(
                "3-member join mismatch: add1={add1_c3:?} add2={add2_c3:?} all3={all_c3:?}"
            ));
        }

        // 6. Explicit leader transfer (0xee) negative + positive + authority swap
        assert_party_action_failed(c1, "transfer-leader-to-self", |cl| {
            cl.change_party_leader(CHAR_1)
        })?;
        assert_party_action_failed(c1, "transfer-leader-to-nonmember", |cl| {
            cl.change_party_leader("NoSuchMember")
        })?;
        let seq_c1_lt = c1.next_seq();
        let seq_c2_lt = c2.next_seq();
        let seq_c3_lt = c3.next_seq();
        c1.change_party_leader(CHAR_2)?;
        for (label, cl, seq) in [
            ("c1", &mut *c1, seq_c1_lt),
            ("c2", &mut *c2, seq_c2_lt),
            ("c3", &mut c3, seq_c3_lt),
        ] {
            cl.wait_packet(seq, timeout, |p| p.opcode == Some(0x50))
                .map_err(|e| format!("{label} missing 0x50 on leader transfer: {e}"))?;
            let all = decode_party_small_window_all(
                &cl.wait_packet(seq, timeout, |p| p.opcode == Some(0x4e))?
                    .body,
            )
            .map_err(|e| format!("{label} decode 0x4e on leader transfer: {e:?}"))?;
            if all.leader_id != id2 || all.distribution != 3 {
                return Err(format!("{label} post-transfer 0x4e mismatch: {all:?}"));
            }
            wait_party_sysmsg(cl, seq, SYSMSG_BECAME_PARTY_LEADER, CHAR_2, timeout, label)?;
        }
        assert_party_action_failed(c1, "old-leader-dismiss", |cl| cl.request_dismiss_party())?;
        assert_party_action_failed(c1, "old-leader-oust", |cl| cl.oust_party_member(CHAR_P3))?;
        assert_party_action_failed(c1, "old-leader-transfer", |cl| {
            cl.change_party_leader(CHAR_1)
        })?;
        assert_party_action_failed(c2, "new-leader-self-oust", |cl| {
            cl.oust_party_member(CHAR_2)
        })?;

        // 7. Leader oust (0x2c) of c3 + re-invite + leader leave (0x2b) auto-transfer
        let seq_c1_ou = c1.next_seq();
        let seq_c2_ou = c2.next_seq();
        let seq_c3_ou = c3.next_seq();
        c2.oust_party_member(CHAR_P3)?;
        c3.wait_packet(seq_c3_ou, timeout, |p| p.opcode == Some(0x50))
            .map_err(|e| format!("ousted c3 missing 0x50: {e}"))?;
        for (label, cl, seq) in [("c1", &mut *c1, seq_c1_ou), ("c2", &mut *c2, seq_c2_ou)] {
            let del = decode_party_small_window_delete(
                &cl.wait_packet(seq, timeout, |p| p.opcode == Some(0x51))?
                    .body,
            )
            .map_err(|e| format!("{label} decode 0x51 on oust: {e:?}"))?;
            if del.id != id3 || del.name != CHAR_P3 {
                return Err(format!("{label} oust 0x51 mismatch: {del:?}"));
            }
            wait_party_sysmsg(cl, seq, SYSMSG_EXPELLED_FROM_PARTY, CHAR_P3, timeout, label)?;
        }
        // Re-invite c3 so leader c2 can leave a 3-member party (auto-transfers leadership to c1).
        let seq_c3_re = c3.next_seq();
        c2.ask_for_team_up(CHAR_P3, 0)?;
        wait_party_op(&mut c3, seq_c3_re, 0x39, timeout, "step7 c3 reinvite")?;
        let seq_c3_re_acc = c3.next_seq();
        c3.answer_for_team_up(1)?;
        let re_all3 = decode_party_small_window_all(
            &wait_party_op(&mut c3, seq_c3_re_acc, 0x4e, timeout, "step7 c3 rejoin")?,
        )
        .map_err(|e| format!("decode c3 0x4e on re-join: {e:?}"))?;
        if re_all3.leader_id != id2 {
            return Err(format!("re-join expected leader {id2}, got {}", re_all3.leader_id));
        }

        let seq_c1_ll = c1.next_seq();
        let seq_c2_ll = c2.next_seq();
        let seq_c3_ll = c3.next_seq();
        c2.dismiss_party()?;
        c2.wait_packet(seq_c2_ll, timeout, |p| p.opcode == Some(0x50))
            .map_err(|e| format!("leaving leader c2 missing 0x50: {e}"))?;
        for (label, cl, seq) in [("c1", &mut *c1, seq_c1_ll), ("c3", &mut c3, seq_c3_ll)] {
            let del = decode_party_small_window_delete(
                &cl.wait_packet(seq, timeout, |p| p.opcode == Some(0x51))?
                    .body,
            )
            .map_err(|e| format!("{label} decode 0x51 on leader leave: {e:?}"))?;
            if del.id != id2 || del.name != CHAR_2 {
                return Err(format!("{label} leader-leave 0x51 mismatch: {del:?}"));
            }
            wait_party_sysmsg(cl, seq, SYSMSG_LEFT_PARTY, CHAR_2, timeout, label)?;
            cl.wait_packet(seq, timeout, |p| p.opcode == Some(0x50))
                .map_err(|e| format!("{label} missing 0x50 refresh on leader leave: {e}"))?;
            let all = decode_party_small_window_all(
                &cl.wait_packet(seq, timeout, |p| p.opcode == Some(0x4e))?
                    .body,
            )
            .map_err(|e| format!("{label} decode 0x4e on leader leave: {e:?}"))?;
            if all.leader_id != id1 {
                return Err(format!(
                    "{label} leader leave expected auto-transfer to {id1}, got {}",
                    all.leader_id
                ));
            }
            wait_party_sysmsg(cl, seq, SYSMSG_BECAME_PARTY_LEADER, CHAR_1, timeout, label)?;
        }

        // 8. Auto-promoted leader c1 dismisses whole party (0x2d) -> both c1 and c3 receive 0x50
        let seq_c1_dis = c1.next_seq();
        let seq_c3_dis = c3.next_seq();
        c1.request_dismiss_party()?;
        wait_party_op(c1, seq_c1_dis, 0x50, timeout, "step8 c1 dismiss")?;
        wait_party_op(&mut c3, seq_c3_dis, 0x50, timeout, "step8 c3 dismiss")?;
        assert_party_action_failed(c1, "dismiss-after-disband", |cl| {
            cl.request_dismiss_party()
        })?;

        // 9. Non-leader leave in 2-member party (0x2b) disbands both + logout cleanup check
        let seq_c2_j2 = c2.next_seq();
        c1.ask_for_team_up(CHAR_2, 0)?;
        wait_party_op(c2, seq_c2_j2, 0x39, timeout, "step9a c2 inv")?;
        let seq_c1_j2 = c1.next_seq();
        c2.answer_for_team_up(1)?;
        wait_party_op(c1, seq_c1_j2, 0x4f, timeout, "step9a c1 add")?;
        let seq_c1_lv2 = c1.next_seq();
        let seq_c2_lv2 = c2.next_seq();
        c2.dismiss_party()?;
        wait_party_op(c2, seq_c2_lv2, 0x50, timeout, "step9a c2 leave")?;
        let del_lv2 = decode_party_small_window_delete(
            &wait_party_op(c1, seq_c1_lv2, 0x51, timeout, "step9a c1 del")?,
        )
        .map_err(|e| format!("decode c1 0x51 on 2-member leave: {e:?}"))?;
        if del_lv2.id != id2 || del_lv2.name != CHAR_2 {
            return Err(format!("2-member leave 0x51 mismatch: {del_lv2:?}"));
        }
        wait_party_op(c1, seq_c1_lv2, 0x50, timeout, "step9a c1 del_all")?;
        wait_party_sysmsg(c1, seq_c1_lv2, SYSMSG_LEFT_PARTY, CHAR_2, timeout, "2-member leave")?;

        // Form 2-member party, then log out c2; c1 must receive 0x51 + SysMsg 108 + 0x50 and return to solo.
        let seq_c2_j3 = c2.next_seq();
        c1.ask_for_team_up(CHAR_2, 0)?;
        wait_party_op(c2, seq_c2_j3, 0x39, timeout, "step9b c2 inv")?;
        let seq_c1_j3b = c1.next_seq();
        c2.answer_for_team_up(1)?;
        wait_party_op(c1, seq_c1_j3b, 0x4f, timeout, "step9b c1 add")?;
        let seq_c1_lo = c1.next_seq();
        let old_c2 = c2_slot
            .take()
            .ok_or_else(|| "missing c2 client for logout cleanup".to_string())?;
        old_c2.logout_and_close_ack(timeout)?;
        let del_lo = decode_party_small_window_delete(
            &wait_party_op(c1, seq_c1_lo, 0x51, timeout, "step9b c1 del")?,
        )
        .map_err(|e| format!("decode c1 0x51 on c2 logout: {e:?}"))?;
        if del_lo.id != id2 || del_lo.name != CHAR_2 {
            return Err(format!("logout 0x51 mismatch: {del_lo:?}"));
        }
        wait_party_op(c1, seq_c1_lo, 0x50, timeout, "step9b c1 del_all")?;
        wait_party_sysmsg(c1, seq_c1_lo, SYSMSG_LEFT_PARTY, CHAR_2, timeout, "c2 logout")?;
        assert_party_action_failed(c1, "dismiss-after-c2-logout", |cl| {
            cl.request_dismiss_party()
        })?;
        let (mut fresh_c2, _) = login_and_read(game_port, ACCOUNT_2, true, 300, timeout)?;
        fresh_c2.say(".admin", 0, None)?;
        fresh_c2.pump(Duration::from_millis(150));
        *c2_slot = Some(fresh_c2);

        Ok("verified solo/pending/non-leader/self/dup neg controls, clamp(9->4), reject(0/-1), accept(dist=3 preserved on 3rd join), 0xee leader transfer+authority swap, 0x2c oust(201), 0x2b leader-leave auto-transfer(108/1384)+2-member disband, 0x2d dismiss, and logout cleanup".to_string())
    })();
    let _ = c3.logout_and_close_ack(timeout);
    res
}

fn run_private_warehouse_deposit_withdraw(
    game_port: u16,
    c1_slot: &mut Option<C4WireClient>,
    c2_slot: &mut Option<C4WireClient>,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, String> {
    let c1 = c1_slot.as_mut().ok_or_else(|| "missing c1".to_string())?;
    let c2 = c2_slot.as_mut().ok_or_else(|| "missing c2".to_string())?;
    admin_give_adena(c1, CHAR_1, 2_000, timeout)?;
    admin_shop_buy(c1, "supply-soulshots", Some(SOULSHOT_NG_ID), 5, timeout)?;
    admin_shop_buy(c1, "weapon-none", Some(1), 1, timeout)?;
    admin_shop_buy(c2, "supply-soulshots", Some(SOULSHOT_NG_ID), 2, timeout)?;

    let equipped_oid = match query_equipped_item_obj_id_ro(db_path, CHAR_1)? {
        Some(oid) => oid,
        None => {
            admin_shop_buy(c1, "weapon-none", Some(1), 1, timeout)?;
            let oid = query_unequipped_item_obj_id_ro(db_path, CHAR_1, 1)?;
            c1.use_item(oid)?;
            c1.pump(Duration::from_millis(200));
            query_equipped_item_obj_id_ro(db_path, CHAR_1)?
                .ok_or_else(|| "failed equipping item for warehouse guard".to_string())?
        }
    };

    // Negative control 1: equipped item deposit rejected at Wilford (7005).
    talk_to_template_at(c1, WAREHOUSE_WILFORD_ID, WAREHOUSE_SPOT.0, WAREHOUSE_SPOT.1, WAREHOUSE_SPOT.2, timeout)?;
    let seq_dep_open = c1.next_seq();
    c1.bypass("warehouse deposit")?;
    let _ = c1.wait_packet(seq_dep_open, timeout, |p| p.opcode == Some(0x41))?;
    drain_trailing_packets(c1);
    let wh_before_neg = query_account_wh_items_ro(db_path, ACCOUNT_1)?;
    let seq_eq = c1.next_seq();
    c1.warehouse_deposit_items(&[(equipped_oid, 1)])?;
    c1.wait_packet(seq_eq, Duration::from_secs(3), |p| p.opcode == Some(0x25))
        .map_err(|e| format!("equipped warehouse deposit did not emit ActionFailed (0x25): {e}"))?;
    if query_account_wh_items_ro(db_path, ACCOUNT_1)? != wh_before_neg {
        return Err("equipped item deposit mutated account_warehouse_items".to_string());
    }

    // Negative control 2: insufficient Adena (< 30) on c2 via real P2P trade to c1 (zero SQL seeding).
    let c2_adena_cur = query_item_amount_ro(db_path, CHAR_2, ADENA_ITEM_ID)?;
    if c2_adena_cur >= 30 {
        teleport_and_appear(c2, WAREHOUSE_SPOT.0 + 25, WAREHOUSE_SPOT.1, WAREHOUSE_SPOT.2, timeout)?;
        let send_amt = i32::try_from((c2_adena_cur - 10).min(i64::from(i32::MAX)))
            .map_err(|_| "c2 drain amount overflow".to_string())?;
        do_p2p_trade_transfer(c2, c1, db_path, CHAR_2, &[(ADENA_ITEM_ID, send_amt)], timeout)?;
    }
    let c2_adena_low = query_item_amount_ro(db_path, CHAR_2, ADENA_ITEM_ID)?;
    if c2_adena_low >= 30 {
        return Err(format!("failed lowering c2 Adena below 30: got {c2_adena_low}"));
    }
    talk_to_template_at(c2, WAREHOUSE_WILFORD_ID, WAREHOUSE_SPOT.0, WAREHOUSE_SPOT.1, WAREHOUSE_SPOT.2, timeout)?;
    let seq_c2_dep = c2.next_seq();
    c2.bypass("warehouse deposit")?;
    let _ = c2.wait_packet(seq_c2_dep, timeout, |p| p.opcode == Some(0x41))?;
    drain_trailing_packets(c2);
    let c2_shot_oid = query_unequipped_item_obj_id_ro(db_path, CHAR_2, SOULSHOT_NG_ID)?;
    let c2_wh_before = query_account_wh_items_ro(db_path, ACCOUNT_2)?;
    let c2_shots_before = query_item_amount_ro(db_path, CHAR_2, SOULSHOT_NG_ID)?;
    let seq_c2_fail = c2.next_seq();
    c2.warehouse_deposit_items(&[(c2_shot_oid, 1)])?;
    c2.wait_packet(seq_c2_fail, Duration::from_secs(3), |p| p.opcode == Some(0x25))
        .map_err(|e| format!("low-Adena warehouse deposit did not emit ActionFailed (0x25): {e}"))?;
    if query_account_wh_items_ro(db_path, ACCOUNT_2)? != c2_wh_before
        || query_item_amount_ro(db_path, CHAR_2, SOULSHOT_NG_ID)? != c2_shots_before
        || query_item_amount_ro(db_path, CHAR_2, ADENA_ITEM_ID)? != c2_adena_low
    {
        return Err("low-Adena warehouse deposit mutated DB state".to_string());
    }
    // Restore c2 Adena for later checks.
    admin_give_adena(c2, CHAR_2, 5_000, timeout)?;

    // Positive multi-line deposit on c1: stackable (2 Soulshots) + non-stackable (1 Dagger) = 60 Adena fee.
    talk_to_template_at(c1, WAREHOUSE_WILFORD_ID, WAREHOUSE_SPOT.0, WAREHOUSE_SPOT.1, WAREHOUSE_SPOT.2, timeout)?;
    let seq_dep2 = c1.next_seq();
    c1.bypass("warehouse deposit")?;
    let _ = c1.wait_packet(seq_dep2, timeout, |p| p.opcode == Some(0x41))?;
    drain_trailing_packets(c1);
    let c1_shot_oid = query_unequipped_item_obj_id_ro(db_path, CHAR_1, SOULSHOT_NG_ID)?;
    let c1_dagger_oid = query_unequipped_item_obj_id_ro(db_path, CHAR_1, 1)?;
    let c1_adena0 = query_item_amount_ro(db_path, CHAR_1, ADENA_ITEM_ID)?;
    let c1_shots0 = query_item_amount_ro(db_path, CHAR_1, SOULSHOT_NG_ID)?;
    let c1_daggers0 = query_item_amount_ro(db_path, CHAR_1, 1)?;
    let wh_shots0 = query_account_wh_item_sum_ro(db_path, ACCOUNT_1, SOULSHOT_NG_ID)?;
    let wh_daggers0 = query_account_wh_item_sum_ro(db_path, ACCOUNT_1, 1)?;

    let seq_dep_ok = c1.next_seq();
    c1.warehouse_deposit_items(&[(c1_shot_oid, 2), (c1_dagger_oid, 1)])?;
    c1.wait_packet(seq_dep_ok, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("warehouse multi-line deposit did not emit ItemsList (0x1b): {e}"))?;
    c1.pump(Duration::from_millis(150));

    let c1_adena1 = query_item_amount_ro(db_path, CHAR_1, ADENA_ITEM_ID)?;
    let c1_shots1 = query_item_amount_ro(db_path, CHAR_1, SOULSHOT_NG_ID)?;
    let c1_daggers1 = query_item_amount_ro(db_path, CHAR_1, 1)?;
    let wh_shots1 = query_account_wh_item_sum_ro(db_path, ACCOUNT_1, SOULSHOT_NG_ID)?;
    let wh_daggers1 = query_account_wh_item_sum_ro(db_path, ACCOUNT_1, 1)?;
    if c1_adena0 - c1_adena1 != 60
        || c1_shots0 - c1_shots1 != 2
        || c1_daggers0 - c1_daggers1 != 1
        || wh_shots1 - wh_shots0 != 2
        || wh_daggers1 - wh_daggers0 != 1
    {
        return Err(format!(
            "warehouse deposit SQLite delta mismatch: adena {c1_adena0}->{c1_adena1} (exp -60), shots {c1_shots0}->{c1_shots1}/wh {wh_shots0}->{wh_shots1}, daggers {c1_daggers0}->{c1_daggers1}/wh {wh_daggers0}->{wh_daggers1}"
        ));
    }

    // Relog c1 and verify persistence + decoded 0x42 withdrawal list.
    relog_oracle_client(c1_slot, game_port, ACCOUNT_1, timeout)?;
    let c1 = c1_slot.as_mut().ok_or_else(|| "missing c1 after relog".to_string())?;
    talk_to_template_at(c1, WAREHOUSE_WILFORD_ID, WAREHOUSE_SPOT.0, WAREHOUSE_SPOT.1, WAREHOUSE_SPOT.2, timeout)?;
    let seq_wd_open = c1.next_seq();
    c1.bypass("warehouse withdraw")?;
    let wd_pkt = c1.wait_packet(seq_wd_open, timeout, |p| p.opcode == Some(0x42))?;
    let wd_list = decode_warehouse_list(&wd_pkt.body, 0x42)
        .map_err(|e| format!("decode 0x42 withdrawal list: {e:?}"))?;
    if wd_list.wh_type != 1 {
        return Err(format!("expected personal WH type 1, got {}", wd_list.wh_type));
    }
    let wh_shot_row = wd_list
        .items
        .iter()
        .find(|it| it.item_id == SOULSHOT_NG_ID && it.amount >= 2)
        .ok_or_else(|| format!("0x42 missing deposited Soulshots: {:?}", wd_list.items))?;
    let wh_dagger_row = wd_list
        .items
        .iter()
        .find(|it| it.item_id == 1 && it.amount == 1)
        .ok_or_else(|| format!("0x42 missing deposited Dagger: {:?}", wd_list.items))?;
    let (wh_shot_oid, wh_shot_amt) = (wh_shot_row.object_id, wh_shot_row.amount);
    let wh_dagger_oid = wh_dagger_row.object_id;

    // Negative control 3: withdrawing more than stored rejected.
    drain_trailing_packets(c1);
    let seq_over = c1.next_seq();
    c1.warehouse_withdraw_items(&[(wh_shot_oid, wh_shot_amt + 1)])?;
    c1.wait_packet(seq_over, Duration::from_secs(3), |p| p.opcode == Some(0x25))
        .map_err(|e| format!("over-withdraw did not emit ActionFailed (0x25): {e}"))?;
    if query_account_wh_item_sum_ro(db_path, ACCOUNT_1, SOULSHOT_NG_ID)? != wh_shots1 {
        return Err("over-withdraw mutated account_warehouse_items".to_string());
    }

    // Concurrent double-withdraw race: send two back-to-back 0x32 packets before reading.
    drain_trailing_packets(c1);
    let seq_race = c1.next_seq();
    c1.warehouse_withdraw_items(&[(wh_dagger_oid, 1), (wh_shot_oid, 2)])?;
    c1.warehouse_withdraw_items(&[(wh_dagger_oid, 1), (wh_shot_oid, 2)])?;
    c1.wait_packet(seq_race, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("first withdraw in double-withdraw race did not emit 0x1b: {e}"))?;
    c1.wait_packet(seq_race, Duration::from_secs(3), |p| p.opcode == Some(0x25))
        .map_err(|e| format!("second withdraw in double-withdraw race did not emit ActionFailed (0x25): {e}"))?;
    c1.pump(Duration::from_millis(150));

    let c1_shots2 = query_item_amount_ro(db_path, CHAR_1, SOULSHOT_NG_ID)?;
    let c1_daggers2 = query_item_amount_ro(db_path, CHAR_1, 1)?;
    let wh_shots2 = query_account_wh_item_sum_ro(db_path, ACCOUNT_1, SOULSHOT_NG_ID)?;
    let wh_daggers2 = query_account_wh_item_sum_ro(db_path, ACCOUNT_1, 1)?;
    if c1_shots2 != c1_shots0
        || c1_daggers2 != c1_daggers0
        || wh_shots2 != wh_shots0
        || wh_daggers2 != wh_daggers0
    {
        return Err(format!(
            "double-withdraw conservation mismatch: shots {c1_shots0}->{c1_shots2}/wh {wh_shots0}->{wh_shots2} daggers {c1_daggers0}->{c1_daggers2}/wh {wh_daggers0}->{wh_daggers2}"
        ));
    }
    Ok(format!(
        "multi-line deposit fee=60 ok, equipped/low-adena/over-withdraw rejected, relog persisted, double-withdraw race conserved (shots={c1_shots2}, daggers={c1_daggers2})"
    ))
}

fn run_private_store_buy_package(
    game_port: u16,
    c1_slot: &mut Option<C4WireClient>,
    c2_slot: &mut Option<C4WireClient>,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, String> {
    let c1 = c1_slot.as_mut().ok_or_else(|| "missing c1".to_string())?;
    let c2 = c2_slot.as_mut().ok_or_else(|| "missing c2".to_string())?;
    let id1 = c1.actor_id().ok_or_else(|| "missing c1 actor_id".to_string())?;
    let id2 = c2.actor_id().ok_or_else(|| "missing c2 actor_id".to_string())?;

    teleport_and_appear(c1, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, timeout)?;
    teleport_and_appear(c2, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, timeout)?;
    admin_give_adena(c1, CHAR_1, 5_000, timeout)?;
    admin_give_adena(c2, CHAR_2, 5_000, timeout)?;
    admin_shop_buy(c1, "supply-soulshots", Some(SOULSHOT_NG_ID), 4, timeout)?;
    admin_shop_buy(c1, "weapon-none", Some(1), 1, timeout)?;
    admin_shop_buy(c2, "supply-soulshots", Some(SOULSHOT_NG_ID), 4, timeout)?;
    admin_shop_buy(c2, "weapon-none", Some(1), 1, timeout)?;

    let c2_shot_oid = query_unequipped_item_obj_id_ro(db_path, CHAR_2, SOULSHOT_NG_ID)?;
    let c2_dagger_oid = query_unequipped_item_obj_id_ro(db_path, CHAR_2, 1)?;
    let c1_adena0 = query_item_amount_ro(db_path, CHAR_1, ADENA_ITEM_ID)?;
    let c2_adena0 = query_item_amount_ro(db_path, CHAR_2, ADENA_ITEM_ID)?;
    let c1_shots0 = query_item_amount_ro(db_path, CHAR_1, SOULSHOT_NG_ID)?;
    let c2_shots0 = query_item_amount_ro(db_path, CHAR_2, SOULSHOT_NG_ID)?;

    // Part A: Private Store Buy (0x90-0x96).
    let seq_mb = c1.next_seq();
    c1.private_store_manage_buy()?;
    c1.wait_packet(seq_mb, Duration::from_secs(3), |p| p.opcode == Some(0xb7))
        .map_err(|e| format!("0x90 did not emit PrivateStoreManageListBuy (0xb7): {e}"))?;
    let seq_msg = c1.next_seq();
    c1.set_private_store_msg_buy("Layer3a Buy")?;
    c1.wait_packet(seq_msg, Duration::from_secs(3), |p| p.opcode == Some(0xb9))?;
    let seq_pub = c1.next_seq();
    let seq_ui = c1.next_seq();
    c1.set_private_store_list_buy(&[(SOULSHOT_NG_ID, 0, 2, 150)])?;
    c1.wait_packet(seq_pub, Duration::from_secs(3), |p| p.opcode == Some(0xb9))?;
    wait_user_info_store_type(c1, seq_ui, id1, 3, Duration::from_secs(3))?;

    let buy_part_res: Result<(i64, i64, i64, i64), String> = (|| {
        let _ = c2.target_cancel();
        c2.pump(Duration::from_millis(80));
        select_target(c2, id1, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, timeout)
            .map_err(|e| format!("select_target c1 for Buy store failed: {e}"))?;
        let seq_list = c2.next_seq();
        c2.action(id1, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, false)?;
        let list_pkt = c2
            .wait_packet(seq_list, Duration::from_secs(3), |p| p.opcode == Some(0xb8))
            .map_err(|e| format!("expected PrivateStoreListBuy (0xb8): {e}"))?;
        let bl = decode_private_store_list_buy(&list_pkt.body)
            .map_err(|e| format!("decode PrivateStoreListBuy (0xb8): {e:?}"))?;
        if bl.buyer_id != id1 || !bl.items.iter().any(|&(_, sid, amt, pr)| sid == SOULSHOT_NG_ID && amt == 2 && pr == 150) {
            return Err(format!("unexpected 0xb8 payload: {bl:?}"));
        }
        drain_trailing_packets(c2);

        // Negative control 1: selling unrequested item (Dagger 1).
        let seq_neg1 = c2.next_seq();
        c2.private_store_sell(id1, &[(c2_dagger_oid, 1, 1, 150)])?;
        c2.wait_packet(seq_neg1, Duration::from_secs(3), |p| p.opcode == Some(0x25))
            .map_err(|e| format!("unrequested buy-store sell did not return 0x25: {e}"))?;
        if query_item_amount_ro(db_path, CHAR_1, ADENA_ITEM_ID)? != c1_adena0 {
            return Err("unrequested buy-store sell mutated Adena".to_string());
        }

        // Negative control 2: exceeding requested count (3 > 2).
        drain_trailing_packets(c2);
        let seq_neg2 = c2.next_seq();
        c2.private_store_sell(id1, &[(c2_shot_oid, SOULSHOT_NG_ID, 3, 150)])?;
        c2.wait_packet(seq_neg2, Duration::from_secs(3), |p| p.opcode == Some(0x25))
            .map_err(|e| format!("excess-qty buy-store sell did not return 0x25: {e}"))?;
        if query_item_amount_ro(db_path, CHAR_1, ADENA_ITEM_ID)? != c1_adena0 {
            return Err("excess-qty buy-store sell mutated Adena".to_string());
        }

        // Positive sell of 2 Soulshots @ 150 Adena.
        let seq_inv1 = c1.next_seq();
        let seq_inv2 = c2.next_seq();
        c2.private_store_sell(id1, &[(c2_shot_oid, SOULSHOT_NG_ID, 2, 150)])?;
        c1.wait_packet(seq_inv1, Duration::from_secs(3), |p| p.opcode == Some(0x1b))
            .map_err(|e| format!("buy-store c1 missing 0x1b after 0x96: {e}"))?;
        c2.wait_packet(seq_inv2, Duration::from_secs(3), |p| p.opcode == Some(0x1b))
            .map_err(|e| format!("buy-store c2 missing 0x1b after 0x96: {e}"))?;

        let c1_adena1 = query_item_amount_ro(db_path, CHAR_1, ADENA_ITEM_ID)?;
        let c2_adena1 = query_item_amount_ro(db_path, CHAR_2, ADENA_ITEM_ID)?;
        let c1_shots1 = query_item_amount_ro(db_path, CHAR_1, SOULSHOT_NG_ID)?;
        let c2_shots1 = query_item_amount_ro(db_path, CHAR_2, SOULSHOT_NG_ID)?;
        if c1_adena0 - c1_adena1 != 300
            || c2_adena1 - c2_adena0 != 300
            || c1_shots1 - c1_shots0 != 2
            || c2_shots0 - c2_shots1 != 2
        {
            return Err(format!(
                "buy-store settlement mismatch: c1_adena {c1_adena0}->{c1_adena1} c2_adena {c2_adena0}->{c2_adena1} c1_shots {c1_shots0}->{c1_shots1} c2_shots {c2_shots0}->{c2_shots1}"
            ));
        }
        Ok((c1_adena1, c2_adena1, c1_shots1, c2_shots1))
    })();
    if buy_part_res.is_err() {
        let _ = c1.private_store_quit_buy();
        c1.pump(Duration::from_millis(150));
    }
    let (c1_adena1, _c2_adena1, c1_shots1, _c2_shots1) = buy_part_res?;

    // Explicit quit-buy (0x93) must clear store_type AND unlock P2P trade.
    let seq_mb2 = c1.next_seq();
    c1.private_store_manage_buy()?;
    c1.wait_packet(seq_mb2, Duration::from_secs(3), |p| p.opcode == Some(0xb7))?;
    c1.set_private_store_list_buy(&[(SOULSHOT_NG_ID, 0, 1, 100)])?;
    c1.pump(Duration::from_millis(150));
    let seq_qb = c1.next_seq();
    c1.private_store_quit_buy()?;
    wait_user_info_store_type(c1, seq_qb, id1, 0, Duration::from_secs(3))?;
    let seq_tr = c2.next_seq();
    c1.trade_request(id2)?;
    c2.wait_packet(seq_tr, Duration::from_secs(3), |p| p.opcode == Some(0x5e))
        .map_err(|e| format!("trade_request blocked after PrivateStoreQuitBuy (0x93): {e}"))?;
    let seq_tr_d = c1.next_seq();
    c2.answer_trade_request(0)?;
    c1.wait_packet(seq_tr_d, Duration::from_secs(3), |p| p.opcode == Some(0x22))?;

    // Relog c1 to verify buy-store settlement persisted across relog.
    relog_oracle_client(c1_slot, game_port, ACCOUNT_1, timeout)?;
    let c1 = c1_slot.as_mut().ok_or_else(|| "missing c1 after relog".to_string())?;
    let seq_inv = c1.next_seq();
    c1.send_packet(PacketWriter::new(0x0f))?;
    let inv_pkt = c1.wait_packet(seq_inv, timeout, |p| p.opcode == Some(0x1b))?;
    let inv_relog = decode_items_list(&inv_pkt.body)
        .map_err(|e| format!("decode c1 relog ItemsList: {e:?}"))?;
    let wire_shots: i64 = inv_relog
        .items
        .iter()
        .filter(|it| it.item_id == SOULSHOT_NG_ID)
        .map(|it| i64::from(it.amount))
        .sum();
    let wire_adena: i64 = inv_relog
        .items
        .iter()
        .filter(|it| it.item_id == ADENA_ITEM_ID)
        .map(|it| i64::from(it.amount))
        .sum();
    if wire_shots != c1_shots1 || wire_adena != c1_adena1 {
        return Err(format!(
            "c1 buy-store relog mismatch: wire adena={wire_adena} (exp {c1_adena1}) shots={wire_shots} (exp {c1_shots1})"
        ));
    }
    teleport_and_appear(c1, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, timeout)?;

    // Part B: Package Sell (store_type = 8).
    let c1_shot_oid = query_unequipped_item_obj_id_ro(db_path, CHAR_1, SOULSHOT_NG_ID)?;
    let c1_dagger_oid = query_unequipped_item_obj_id_ro(db_path, CHAR_1, 1)?;
    let pk_c1_adena0 = query_item_amount_ro(db_path, CHAR_1, ADENA_ITEM_ID)?;
    let pk_c2_adena0 = query_item_amount_ro(db_path, CHAR_2, ADENA_ITEM_ID)?;
    let pk_c1_shots0 = query_item_amount_ro(db_path, CHAR_1, SOULSHOT_NG_ID)?;
    let pk_c2_shots0 = query_item_amount_ro(db_path, CHAR_2, SOULSHOT_NG_ID)?;
    let pk_c1_daggers0 = query_item_amount_ro(db_path, CHAR_1, 1)?;
    let pk_c2_daggers0 = query_item_amount_ro(db_path, CHAR_2, 1)?;

    let seq_ms = c1.next_seq();
    send_opcode_only(c1, 0x73)?;
    c1.wait_packet(seq_ms, Duration::from_secs(3), |p| p.opcode == Some(0x9a))?;
    let seq_mt = c1.next_seq();
    c1.set_private_store_msg_sell("Layer3a Pkg")?;
    c1.wait_packet(seq_mt, Duration::from_secs(3), |p| p.opcode == Some(0x9c))?;
    let seq_pm = c1.next_seq();
    let seq_pui = c1.next_seq();
    c1.set_private_store_list_sell(true, &[(c1_shot_oid, 2, 100), (c1_dagger_oid, 1, 300)])?;
    c1.wait_packet(seq_pm, Duration::from_secs(3), |p| p.opcode == Some(0x9c))?;

    let pkg_res: Result<(), String> = (|| {
        wait_user_info_store_type(c1, seq_pui, id1, 8, Duration::from_secs(3))
            .map_err(|e| format!("Package Sell did not advertise UserInfo store_type=8: {e}"))?;

        let _ = c2.target_cancel();
        c2.pump(Duration::from_millis(80));
        select_target(c2, id1, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, timeout)
            .map_err(|e| format!("select_target c1 for Package Sell failed: {e}"))?;
        let seq_pl = c2.next_seq();
        c2.action(id1, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, false)?;
        let pl_pkt = c2
            .wait_packet(seq_pl, Duration::from_secs(3), |p| p.opcode == Some(0x9b))
            .map_err(|e| format!("expected Package Sell PrivateStoreListSell (0x9b): {e}"))?;
        let pl = decode_private_store_list_sell(&pl_pkt.body)
            .map_err(|e| format!("decode Package Sell 0x9b: {e:?}"))?;
        if !pl.package_sale || pl.items.len() != 2 {
            return Err(format!("expected package_sale=true with 2 items, got {pl:?}"));
        }
        drain_trailing_packets(c2);

        // Negative control 1: partial item subset.
        let seq_pneg1 = c2.next_seq();
        c2.private_store_buy(id1, &[(c1_shot_oid, 2, 100)])?;
        c2.wait_packet(seq_pneg1, Duration::from_secs(3), |p| p.opcode == Some(0x25))
            .map_err(|e| format!("partial package buy (1/2 items) did not return 0x25: {e}"))?;
        if query_item_amount_ro(db_path, CHAR_1, ADENA_ITEM_ID)? != pk_c1_adena0 {
            return Err("partial package buy (1/2 items) mutated Adena".to_string());
        }

        // Negative control 2: partial quantity inside bundle.
        drain_trailing_packets(c2);
        let seq_pneg2 = c2.next_seq();
        c2.private_store_buy(id1, &[(c1_shot_oid, 1, 100), (c1_dagger_oid, 1, 300)])?;
        c2.wait_packet(seq_pneg2, Duration::from_secs(3), |p| p.opcode == Some(0x25))
            .map_err(|e| format!("partial package buy (qty 1/2) did not return 0x25: {e}"))?;
        if query_item_amount_ro(db_path, CHAR_1, ADENA_ITEM_ID)? != pk_c1_adena0 {
            return Err("partial package buy (qty 1/2) mutated Adena".to_string());
        }

        // Positive full atomic bundle buy (total = 500 Adena).
        let seq_pb1 = c1.next_seq();
        let seq_pb2 = c2.next_seq();
        c2.private_store_buy(id1, &[(c1_shot_oid, 2, 100), (c1_dagger_oid, 1, 300)])?;
        c1.wait_packet(seq_pb1, Duration::from_secs(3), |p| p.opcode == Some(0x1b))
            .map_err(|e| format!("package sell c1 missing 0x1b after 0x79: {e}"))?;
        c2.wait_packet(seq_pb2, Duration::from_secs(3), |p| p.opcode == Some(0x1b))
            .map_err(|e| format!("package sell c2 missing 0x1b after 0x79: {e}"))?;
        let pk_c1_adena1 = query_item_amount_ro(db_path, CHAR_1, ADENA_ITEM_ID)?;
        let pk_c2_adena1 = query_item_amount_ro(db_path, CHAR_2, ADENA_ITEM_ID)?;
        let pk_c1_shots1 = query_item_amount_ro(db_path, CHAR_1, SOULSHOT_NG_ID)?;
        let pk_c2_shots1 = query_item_amount_ro(db_path, CHAR_2, SOULSHOT_NG_ID)?;
        let pk_c1_daggers1 = query_item_amount_ro(db_path, CHAR_1, 1)?;
        let pk_c2_daggers1 = query_item_amount_ro(db_path, CHAR_2, 1)?;
        if pk_c1_adena1 - pk_c1_adena0 != 500
            || pk_c2_adena0 - pk_c2_adena1 != 500
            || pk_c1_shots0 - pk_c1_shots1 != 2
            || pk_c2_shots1 - pk_c2_shots0 != 2
            || pk_c1_daggers0 - pk_c1_daggers1 != 1
            || pk_c2_daggers1 - pk_c2_daggers0 != 1
        {
            return Err(format!(
                "package sell SQLite mismatch: adena c1 {pk_c1_adena0}->{pk_c1_adena1} c2 {pk_c2_adena0}->{pk_c2_adena1} shots c1 {pk_c1_shots0}->{pk_c1_shots1} c2 {pk_c2_shots0}->{pk_c2_shots1} daggers c1 {pk_c1_daggers0}->{pk_c1_daggers1} c2 {pk_c2_daggers0}->{pk_c2_daggers1}"
            ));
        }
        Ok(())
    })();
    if pkg_res.is_err() {
        let _ = send_opcode_only(c1, 0x76);
        c1.pump(Duration::from_millis(150));
    }
    pkg_res?;

    Ok("Buy store (0x90-0x96 + quit unlock + relog) and Package Sell (store_type=8, partial rejects, atomic bundle buy) passed".to_string())
}

fn talk_to_template_at(
    client: &mut C4WireClient,
    template_id: i32,
    tx: i32,
    ty: i32,
    tz: i32,
    timeout: Duration,
) -> Result<String, String> {
    let seq_tp = teleport_and_appear(client, tx, ty, tz, timeout)?;
    let npc = client
        .packets_from(seq_tp)
        .filter(|p| p.opcode == Some(0x16))
        // Non-matching or partial NpcInfo frames are skipped while searching for template_id.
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


fn format_iso_utc_from_epoch_secs(epoch_secs: i64) -> String {
    let days = epoch_secs.div_euclid(86_400);
    let secs_of_day = epoch_secs.rem_euclid(86_400);
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn query_clan_detail_ro(
    db_path: &Path,
    clan_name: &str,
) -> Result<Option<(i64, i32, i64, i32, i64, i64)>, String> {
    let conn = open_db_readonly(db_path)?;
    let res = conn.query_row(
        "SELECT id, level, allyId, allyCrestId, allyOustAt, allyDissolveAt FROM clans WHERE name = ?1",
        rusqlite::params![clan_name],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
    );
    match res {
        Ok(row) => Ok(Some(row)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("read-only lookup clan detail {clan_name}: {e}")),
    }
}

fn query_alliance_row_ro(
    db_path: &Path,
    ally_name: &str,
) -> Result<Option<(i64, i64, i32, i64)>, String> {
    let conn = open_db_readonly(db_path)?;
    let res = conn.query_row(
        "SELECT id, leaderClanId, crestId, oustPenaltyExpiry FROM alliances WHERE name = ?1",
        rusqlite::params![ally_name],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    );
    match res {
        Ok(row) => Ok(Some(row)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("read-only lookup alliance {ally_name}: {e}")),
    }
}

fn query_char_pvp_pk_karma_ro(db_path: &Path, char_name: &str) -> Result<(i32, i32, i32), String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT pvp, pk, karma FROM characters WHERE name = ?1",
        rusqlite::params![char_name],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .map_err(|e| format!("read-only pvp/pk/karma for {char_name}: {e}"))
}

fn read_castle_state_ro(db_path: &Path, castle_id: i64) -> Result<Option<Value>, String> {
    let conn = open_db_readonly(db_path)?;
    let res = conn.query_row(
        "SELECT state FROM castle_sieges WHERE castleId = ?1",
        rusqlite::params![castle_id],
        |r| r.get::<_, String>(0),
    );
    match res {
        Ok(raw) => serde_json::from_str::<Value>(&raw)
            .map(Some)
            .map_err(|e| format!("parse castle_sieges.state for castle {castle_id}: {e}")),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("read-only castle_sieges for castle {castle_id}: {e}")),
    }
}

fn open_admin_panel_local(client: &mut C4WireClient, timeout: Duration) -> Result<(), String> {
    let seq = client.next_seq();
    client.say(".admin", 0, None)?;
    client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| format!("open .admin panel: {e}"))?;
    Ok(())
}

fn admin_give_sp_local(
    client: &mut C4WireClient,
    target_name: &str,
    amount: i64,
    timeout: Duration,
) -> Result<(), String> {
    let seq = client.next_seq();
    client.bypass(&format!("admin-give-sp {target_name} {amount}"))?;
    client
        .wait_packet(seq, timeout, |p| matches!(p.opcode, Some(0x04) | Some(0x4a)))
        .map_err(|e| format!("admin-give-sp {target_name} {amount}: {e}"))?;
    client.pump(Duration::from_millis(80));
    Ok(())
}

fn admin_give_item_local(
    client: &mut C4WireClient,
    target_name: &str,
    self_id: i32,
    amount: i32,
    timeout: Duration,
) -> Result<(), String> {
    open_admin_panel_local(client, timeout)?;
    let seq = client.next_seq();
    client.bypass(&format!("admin-give-item {target_name} {self_id} {amount}"))?;
    client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("admin-give-item {target_name} {self_id} {amount}: {e}"))?;
    client.pump(Duration::from_millis(80));
    Ok(())
}

fn make_bmp_crest_36x24() -> Vec<u8> {
    const WIDTH: u32 = 36;
    const HEIGHT: u32 = 24;
    const PALETTE_ENTRIES: u32 = 16;
    const PIXEL_OFFSET: u32 = 54 + PALETTE_ENTRIES * 4;
    const FILE_LEN: u32 = PIXEL_OFFSET + WIDTH * HEIGHT;
    let mut bmp = vec![0u8; FILE_LEN as usize];
    bmp[0..2].copy_from_slice(b"BM");
    bmp[2..6].copy_from_slice(&FILE_LEN.to_le_bytes());
    bmp[10..14].copy_from_slice(&PIXEL_OFFSET.to_le_bytes());
    bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
    bmp[18..22].copy_from_slice(&WIDTH.to_le_bytes());
    bmp[22..26].copy_from_slice(&HEIGHT.to_le_bytes());
    bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
    bmp[28..30].copy_from_slice(&8u16.to_le_bytes());
    for i in 0..16u8 {
        let base = 54 + usize::from(i) * 4;
        bmp[base] = i * 17;
        bmp[base + 1] = 255 - i * 15;
        bmp[base + 2] = i * 11;
    }
    for (idx, px) in bmp[PIXEL_OFFSET as usize..].iter_mut().enumerate() {
        *px = u8::try_from(idx % usize::from(16u8)).unwrap_or(0);
    }
    bmp
}

fn wait_npc_html_text(
    client: &mut C4WireClient,
    seq: u64,
    timeout: Duration,
    ctx_label: &str,
) -> Result<String, String> {
    let pkt = client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| format!("{ctx_label} wait HTML (0x0f): {e}"))?;
    decode_npc_html_message(&pkt.body)
        .map(|m| m.html)
        .map_err(|e| format!("{ctx_label} decode HTML (0x0f): {e:?}"))
}

fn create_and_level_clan_via_gm(
    client: &mut C4WireClient,
    db_path: &Path,
    char_name: &str,
    clan_name: &str,
    target_level: i32,
    timeout: Duration,
) -> Result<i64, String> {
    open_admin_panel_local(client, timeout)?;
    let seq_lv = client.next_seq();
    client.bypass("admin-set-level 10")?;
    client
        .wait_packet(seq_lv, timeout, |p| p.opcode == Some(0x58))
        .map_err(|e| format!("{char_name} admin-set-level 10: {e}"))?;
    let total_sp = match target_level {
        0 => 0,
        1 => 50_000,
        2 => 200_000,
        3 => 800_000,
        4 => 2_200_000,
        _ => 6_000_000,
    };
    let total_adena = match target_level {
        0 => 0,
        1 => 700_000,
        _ => 3_500_000,
    };
    if total_sp > 0 {
        admin_give_sp_local(client, char_name, total_sp, timeout)?;
    }
    if total_adena > 0 {
        admin_give_adena(client, char_name, total_adena, timeout)?;
    }
    if target_level >= 3 {
        admin_give_item_local(client, char_name, 1419, 1, timeout)?;
    }
    if target_level >= 4 {
        admin_give_item_local(client, char_name, 3874, 1, timeout)?;
    }
    if target_level >= 5 {
        admin_give_item_local(client, char_name, 3870, 1, timeout)?;
    }
    let _ = talk_to_template_at(
        client,
        TI_GRAND_MASTER_BITZ_ID,
        TI_GRAND_MASTER_SPOT.0,
        TI_GRAND_MASTER_SPOT.1,
        TI_GRAND_MASTER_SPOT.2,
        timeout,
    )?;
    let seq_cr = client.next_seq();
    client.bypass(&format!("clan create {clan_name}"))?;
    client
        .wait_packet(seq_cr, timeout, |p| matches!(p.opcode, Some(0x0f) | Some(0x04)))
        .map_err(|e| format!("clan create {clan_name}: {e}"))?;
    client.pump(Duration::from_millis(120));
    for step in 1..=target_level {
        let seq_up = client.next_seq();
        client.bypass("clan level-up")?;
        client
            .wait_packet(seq_up, timeout, |p| matches!(p.opcode, Some(0x0f) | Some(0x04)))
            .map_err(|e| format!("clan level-up {clan_name} step {step}: {e}"))?;
        client.pump(Duration::from_millis(120));
    }
    let Some((clan_id, lvl, _)) = query_clan_row_ro(db_path, clan_name)? else {
        return Err(format!("clan {clan_name} missing in SQLite after live creation"));
    };
    if lvl != i64::from(target_level) {
        return Err(format!(
            "clan {clan_name} expected level {target_level}, got {lvl}"
        ));
    }
    Ok(clan_id)
}

fn run_alliance_full_lifecycle_e2e(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, String> {
    const ACCS: [&str; 4] = ["headless_al1", "headless_al2", "headless_al3", "headless_al4"];
    const CHARS: [&str; 4] = ["HeadlessAlly1", "HeadlessAlly2", "HeadlessAlly3", "HeadlessAlly4"];
    const CLANS: [&str; 4] = ["AllyClanA", "AllyClanB", "AllyClanC", "AllyClanD"];
    const ALLY_NAME: &str = "HeadlessAllyA";
    const ALLY_NAME_2: &str = "HeadlessAllyB";

    let mut clients: Vec<C4WireClient> = Vec::with_capacity(4);
    let mut actor_ids: Vec<i32> = Vec::with_capacity(4);
    for (acc, ch) in ACCS.iter().zip(CHARS.iter()) {
        let (c, ui) = login_or_create_char(game_port, acc, ch, 0, timeout)?;
        actor_ids.push(ui.actor_id);
        clients.push(c);
    }
    let out: Result<String, String> = (|| {
        let clan_a = create_and_level_clan_via_gm(&mut clients[0], db_path, CHARS[0], CLANS[0], 5, timeout)?;
        let _clan_b = create_and_level_clan_via_gm(&mut clients[1], db_path, CHARS[1], CLANS[1], 1, timeout)?;
        let _clan_c = create_and_level_clan_via_gm(&mut clients[2], db_path, CHARS[2], CLANS[2], 1, timeout)?;
        let _clan_d = create_and_level_clan_via_gm(&mut clients[3], db_path, CHARS[3], CLANS[3], 1, timeout)?;

        // Invalid alliance name rejected.
        let seq_bad = clients[0].next_seq();
        clients[0].bypass("clan ally-create !bad!")?;
        let bad_html = wait_npc_html_text(&mut clients[0], seq_bad, timeout, "invalid ally name")?;
        if !bad_html.contains("Invalid alliance name.") {
            return Err(format!("unexpected invalid ally name HTML: {}", truncate_chars(&bad_html, 160)));
        }

        // Positive: Lv5 clan creates alliance.
        let seq_cr = clients[0].next_seq();
        clients[0].bypass(&format!("clan ally-create {ALLY_NAME}"))?;
        let cr_html = wait_npc_html_text(&mut clients[0], seq_cr, timeout, "ally-create")?;
        if !cr_html.contains("has been created.") {
            return Err(format!("unexpected ally-create HTML: {}", truncate_chars(&cr_html, 160)));
        }
        clients[0].pump(Duration::from_millis(120));
        let (ally_id, leader_clan_id, crest0, oust0) = query_alliance_row_ro(db_path, ALLY_NAME)?
            .ok_or_else(|| format!("alliance {ALLY_NAME} not persisted in alliances table"))?;
        if leader_clan_id != clan_a || crest0 != 0 || oust0 != 0 {
            return Err(format!("unexpected alliance row: id={ally_id} leader={leader_clan_id} crest={crest0} oust={oust0}"));
        }

        // Duplicate create while in alliance rejected.
        let seq_dup = clients[0].next_seq();
        clients[0].bypass(&format!("clan ally-create {ALLY_NAME_2}"))?;
        let dup_html = wait_npc_html_text(&mut clients[0], seq_dup, timeout, "dup ally-create")?;
        if !dup_html.contains("already belongs to an alliance") {
            return Err(format!("unexpected duplicate ally-create HTML: {}", truncate_chars(&dup_html, 160)));
        }

        // Wire invite (0x82) -> AskJoinAlly (0xa8) -> decline (0x83, 0).
        let seq_dec_target = clients[1].next_seq();
        clients[0].request_join_ally(actor_ids[1])?;
        let ask_pkt = clients[1]
            .wait_packet(seq_dec_target, timeout, |p| p.opcode == Some(0xa8))
            .map_err(|e| format!("invite decline AskJoinAlly(0xa8): {e}"))?;
        let (req_id, req_name) = decode_ask_join_ally(&ask_pkt.body)
            .map_err(|e| format!("decode AskJoinAlly(0xa8): {e:?}"))?;
        if req_id != actor_ids[0] || req_name != CHARS[0] {
            return Err(format!("AskJoinAlly mismatch: got ({req_id}, {req_name})"));
        }
        clients[1].request_answer_join_ally(0)?;
        clients[1].pump(Duration::from_millis(120));
        let b_after_dec = query_clan_detail_ro(db_path, CLANS[1])?.ok_or("missing AllyClanB")?;
        if b_after_dec.2 != 0 {
            return Err(format!("declined clan unexpectedly joined alliance: allyId={}", b_after_dec.2));
        }

        // Wire invite (0x82) -> AskJoinAlly (0xa8) -> accept (0x83, 1).
        let seq_acc_target = clients[1].next_seq();
        clients[0].request_join_ally(actor_ids[1])?;
        clients[1]
            .wait_packet(seq_acc_target, timeout, |p| p.opcode == Some(0xa8))
            .map_err(|e| format!("invite accept AskJoinAlly(0xa8): {e}"))?;
        clients[1].request_answer_join_ally(1)?;
        clients[0].pump(Duration::from_millis(150));
        clients[1].pump(Duration::from_millis(150));
        let b_after_acc = query_clan_detail_ro(db_path, CLANS[1])?.ok_or("missing AllyClanB")?;
        if b_after_acc.2 != ally_id {
            return Err(format!("accepted clan allyId={} != {ally_id}", b_after_acc.2));
        }

        // Wire RequestAllyInfo (0x8e) -> SystemMessage (0x64) 491/492/493 showing 2 clans.
        let seq_info = clients[0].next_seq();
        clients[0].request_ally_info()?;
        clients[0]
            .wait_packet(seq_info, timeout, |p| {
                p.opcode == Some(0x64)
                    && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 491)
            })
            .map_err(|e| format!("RequestAllyInfo(0x8e) missing sysmsg 491: {e}"))?;
        clients[0].pump(Duration::from_millis(180));
        let ally_msgs: Vec<_> = clients[0]
            .packets_from(seq_info)
            .filter(|p| p.opcode == Some(0x64))
            .filter_map(|p| decode_system_message(&p.body).ok())
            .collect();
        let has_name_492 = ally_msgs.iter().any(|m| {
            m.message_id == 492
                && m.params.iter().any(|pr| matches!(pr, SysMsgParam::Text(t) if t == ALLY_NAME))
        });
        let has_online_493 = ally_msgs.iter().any(|m| m.message_id == 493);
        if !has_name_492 || !has_online_493 {
            return Err(format!("RequestAllyInfo(0x8e) missing 492/493: {ally_msgs:?}"));
        }

        // Wire RequestSetAllyCrest (0x87): oversized 3073B refused, valid BMP succeeds, RequestAllyCrest (0x88) returns 0xae.
        let seq_big = clients[0].next_seq();
        clients[0].request_set_ally_crest(&vec![0x5au8; 3073])?;
        clients[0]
            .wait_packet(seq_big, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("oversized ally crest (3073B) expected ActionFailed(0x25): {e}"))?;
        let crest_after_big = query_alliance_row_ro(db_path, ALLY_NAME)?.map(|r| r.2).unwrap_or(-1);
        if crest_after_big != 0 {
            return Err(format!("oversized ally crest mutated crestId to {crest_after_big}"));
        }
        let bmp = make_bmp_crest_36x24();
        clients[0].request_set_ally_crest(&bmp)?;
        clients[0].pump(Duration::from_millis(200));
        let crest_id = query_alliance_row_ro(db_path, ALLY_NAME)?.map(|r| r.2).unwrap_or(0);
        if crest_id <= 0 {
            return Err(format!("valid ally crest upload did not assign crestId > 0 (got {crest_id})"));
        }
        let seq_get_c = clients[0].next_seq();
        clients[0].request_ally_crest(crest_id)?;
        let c_pkt = clients[0]
            .wait_packet(seq_get_c, timeout, |p| p.opcode == Some(0xae))
            .map_err(|e| format!("RequestAllyCrest(0x88) missing AllyCrest(0xae): {e}"))?;
        let (got_cid, got_bytes) = decode_ally_crest(&c_pkt.body)
            .map_err(|e| format!("decode AllyCrest(0xae): {e:?}"))?;
        if got_cid != crest_id || got_bytes.is_empty() {
            return Err(format!("AllyCrest mismatch: id={got_cid} (expected {crest_id}) len={}", got_bytes.len()));
        }

        // Leader cannot leave alliance (0x84).
        let seq_ll = clients[0].next_seq();
        clients[0].request_withdrawal_ally()?;
        clients[0]
            .wait_packet(seq_ll, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("leader RequestWithdrawalAlly(0x84) expected 0x25: {e}"))?;
        if query_clan_detail_ro(db_path, CLANS[0])?.map(|r| r.2) != Some(ally_id) {
            return Err("leader clan left alliance via 0x84 instead of dismissing".to_string());
        }

        // Member withdraws voluntarily (0x84) -> 24h penalty blocks immediate re-invite.
        clients[1].request_withdrawal_ally()?;
        clients[1].pump(Duration::from_millis(200));
        let b_left = query_clan_detail_ro(db_path, CLANS[1])?.ok_or("missing AllyClanB after leave")?;
        if b_left.2 != 0 || b_left.4 <= 0 {
            return Err(format!("member leave failed: allyId={} allyOustAt={}", b_left.2, b_left.4));
        }
        let seq_reinv = clients[0].next_seq();
        clients[0].request_join_ally(actor_ids[1])?;
        let reinv_html = wait_npc_html_text(&mut clients[0], seq_reinv, timeout, "reinvite penalty")?;
        clients[0]
            .wait_packet(seq_reinv, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("reinvite penalized clan expected 0x25: {e}"))?;
        if !reinv_html.contains("24-hour") {
            return Err(format!("missing 24-hour penalty refusal on re-invite: {}", truncate_chars(&reinv_html, 160)));
        }

        // Join AllyClanC -> Oust (0x85) -> verify dual 24h penalty blocks inviting clean AllyClanD.
        let seq_c_acc = clients[2].next_seq();
        clients[0].request_join_ally(actor_ids[2])?;
        clients[2]
            .wait_packet(seq_c_acc, timeout, |p| p.opcode == Some(0xa8))
            .map_err(|e| format!("AllyClanC AskJoinAlly(0xa8): {e}"))?;
        clients[2].request_answer_join_ally(1)?;
        clients[2].pump(Duration::from_millis(150));
        if query_clan_detail_ro(db_path, CLANS[2])?.map(|r| r.2) != Some(ally_id) {
            return Err("AllyClanC failed to join alliance".to_string());
        }
        let before_oust_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .unwrap_or(0);
        clients[0].request_oust_ally(CLANS[2])?;
        clients[0].pump(Duration::from_millis(200));
        let c_ousted = query_clan_detail_ro(db_path, CLANS[2])?.ok_or("missing AllyClanC after oust")?;
        let ally_after_oust = query_alliance_row_ro(db_path, ALLY_NAME)?.ok_or("alliance vanished after oust")?;
        if c_ousted.2 != 0 || c_ousted.4 <= 0 || ally_after_oust.3 <= before_oust_ms {
            return Err(format!(
                "oust failed: c_ally={} c_oust_at={} ally_penalty={}",
                c_ousted.2, c_ousted.4, ally_after_oust.3
            ));
        }
        let seq_d_blk = clients[0].next_seq();
        clients[0].request_join_ally(actor_ids[3])?;
        let d_blk_html = wait_npc_html_text(&mut clients[0], seq_d_blk, timeout, "ousted ally invite D")?;
        clients[0]
            .wait_packet(seq_d_blk, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("ally-level 24h oust penalty expected 0x25: {e}"))?;
        if !d_blk_html.contains("24-hour") {
            return Err(format!("missing alliance 24-hour oust penalty HTML: {}", truncate_chars(&d_blk_html, 160)));
        }

        // Non-leader cannot dismiss (0x86); leader dismisses -> 10d create cooldown enforced.
        let seq_nd = clients[1].next_seq();
        clients[1].request_dismiss_ally()?;
        clients[1]
            .wait_packet(seq_nd, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("non-leader RequestDismissAlly(0x86) expected 0x25: {e}"))?;
        clients[0].request_dismiss_ally()?;
        clients[0].pump(Duration::from_millis(200));
        if query_alliance_row_ro(db_path, ALLY_NAME)?.is_some() {
            return Err(format!("alliance {ALLY_NAME} still exists after dismiss (0x86)"));
        }
        let a_after_dis = query_clan_detail_ro(db_path, CLANS[0])?.ok_or("missing AllyClanA after dismiss")?;
        if a_after_dis.2 != 0 || a_after_dis.5 <= 0 {
            return Err(format!("dismiss failed: allyId={} allyDissolveAt={}", a_after_dis.2, a_after_dis.5));
        }
        let seq_cd10 = clients[0].next_seq();
        clients[0].bypass(&format!("clan ally-create {ALLY_NAME_2}"))?;
        let cd10_html = wait_npc_html_text(&mut clients[0], seq_cd10, timeout, "10d dissolve cooldown")?;
        if !cd10_html.contains("10 days") {
            return Err(format!("missing 10-day alliance create cooldown: {}", truncate_chars(&cd10_html, 160)));
        }
        Ok(format!(
            "live Lv5 alliance E2E OK: create({ALLY_NAME}), decline+accept(0x82/0xa8/0x83), info(0x8e), crest(0x87>3072B refused, valid->0x88/0xae id={crest_id}), leave(0x84+24h), oust(0x85+dual 24h), dismiss(0x86+10d)"
        ))
    })();
    for mut c in clients {
        c.logout_graceful(Duration::from_secs(2));
    }
    out
}

fn recruit_clan_members_live(
    game_port: u16,
    leader: &mut C4WireClient,
    accounts: &[(&str, &[&str])],
    timeout: Duration,
) -> Result<usize, String> {
    let mut joined = 0usize;
    for &(acc, chars) in accounts {
        for &ch_name in chars {
            let (mut mem, mem_ui) = login_or_create_char(game_port, acc, ch_name, 0, timeout)?;
            let res: Result<(), String> = (|| {
                let seq_ask = mem.next_seq();
                leader.request_join_pledge(mem_ui.actor_id)?;
                mem.wait_packet(seq_ask, timeout, |p| p.opcode == Some(0x32))
                    .map_err(|e| format!("{ch_name} AskJoinPledge(0x32): {e}"))?;
                let seq_ans = mem.next_seq();
                mem.request_answer_join_pledge(1)?;
                mem.wait_packet(seq_ans, timeout, |p| matches!(p.opcode, Some(0x83) | Some(0x88) | Some(0x64)))
                    .map_err(|e| format!("{ch_name} join pledge ack: {e}"))?;
                mem.pump(Duration::from_millis(60));
                Ok(())
            })();
            mem.logout_graceful(Duration::from_secs(2));
            res?;
            joined += 1;
        }
    }
    Ok(joined)
}

fn wait_relation_for(
    client: &mut C4WireClient,
    seq: u64,
    target_id: i32,
    timeout: Duration,
    pred: impl Fn(i32, i32) -> bool,
) -> Result<(i32, i32), String> {
    let pkt = client
        .wait_packet(seq, timeout, |p| {
            p.opcode == Some(0xce)
                && decode_relation_changed(&p.body)
                    .is_ok_and(|rc| rc.actor_id == target_id && pred(rc.relation, rc.auto_attackable))
        })
        .map_err(|e| format!("wait RelationChanged(0xce) for actor {target_id}: {e}"))?;
    let rc = decode_relation_changed(&pkt.body)
        .map_err(|e| format!("decode RelationChanged(0xce): {e:?}"))?;
    Ok((rc.relation, rc.auto_attackable))
}

fn make_war_ini(epoch_offset_ms: i64) -> String {
    format!(
        "{}\n[General]\nspRate = 150000\nepochOffsetMs = {epoch_offset_ms}\n",
        oracle_base_ini_content()
    )
}

fn run_isolated_clan_war_lifecycle_e2e(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, String> {
    let arena_spot = (-28_664, 109_960, -3_696);
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(make_war_ini(0)),
        require_observer: false,
        temp_prefix: "l2-oracle-war-",
        ..HarnessOptions::default()
    };
    let env = oracle_env();
    let mut harness = ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(45),
        &env,
    )
    .map_err(|e| format!("spawn isolated clan-war server: {e}"))?;
    let game_port = harness.game_port();
    let db_path = harness.db_path().to_path_buf();
    let res = run_clan_war_full_lifecycle_e2e(&mut harness, game_port, &db_path, arena_spot, timeout);
    let stop = harness.stop_keep_db();
    harness.shutdown();
    let msg = res?;
    if !stop.clean || stop.first_error_line.is_some() {
        return Err(format!(
            "isolated clan-war server shutdown not clean: exit={:?} err={:?}",
            stop.exit_code, stop.first_error_line
        ));
    }
    Ok(msg)
}

fn run_clan_war_full_lifecycle_e2e(
    harness: &mut ServerHarness,
    game_port: u16,
    db_path: &Path,
    arena_spot: (i32, i32, i32),
    timeout: Duration,
) -> Result<String, String> {
    const WAR_CLAN_A: &str = "WarClanA";
    const WAR_CLAN_B: &str = "WarClanB";
    const WL1_ACC: &str = "headless_wl1";
    const WL1_CHAR: &str = "WarLead1";
    const WL2_ACC: &str = "headless_wl2";
    const WL2_CHAR: &str = "WarLead2";

    let a_first_13: &[(&str, &[&str])] = &[
        ("headless_wa1", &["WarMemA1", "WarMemA2", "WarMemA3", "WarMemA4", "WarMemA5"]),
        ("headless_wa2", &["WarMemA6", "WarMemA7", "WarMemA8", "WarMemA9", "WarMemA10"]),
        ("headless_wa3", &["WarMemA11", "WarMemA12", "WarMemA13"]),
    ];
    let a_last_1: &[(&str, &[&str])] = &[("headless_wa3", &["WarMemA14"])];
    let b_first_13: &[(&str, &[&str])] = &[
        ("headless_wb1", &["WarMemB1", "WarMemB2", "WarMemB3", "WarMemB4", "WarMemB5"]),
        ("headless_wb2", &["WarMemB6", "WarMemB7", "WarMemB8", "WarMemB9", "WarMemB10"]),
        ("headless_wb3", &["WarMemB11", "WarMemB12", "WarMemB13"]),
    ];
    let b_last_1: &[(&str, &[&str])] = &[("headless_wb3", &["WarMemB14"])];

    let (mut wl1, wl1_ui) = login_or_create_char(game_port, WL1_ACC, WL1_CHAR, 0, timeout)?;
    let (mut wl2, wl2_ui) = login_or_create_char(game_port, WL2_ACC, WL2_CHAR, 0, timeout)?;
    let out: Result<(i64, i64, i32, i32, i32, i32, i32, i32, i32, i32), String> = (|| {
        let clan_a = create_and_level_clan_via_gm(&mut wl1, db_path, WL1_CHAR, WAR_CLAN_A, 3, timeout)?;
        let clan_b = create_and_level_clan_via_gm(&mut wl2, db_path, WL2_CHAR, WAR_CLAN_B, 3, timeout)?;

        // Own-clan refusal.
        let seq_self = wl1.next_seq();
        wl1.clan_war_declare(WAR_CLAN_A)?;
        let self_say = wl1.wait_packet(seq_self, timeout, |p| p.opcode == Some(0x4a))?;
        if decode_speak(&self_say.body).map_err(|e| format!("{e:?}"))?.text
            != "Clan war: cannot declare war on your own clan."
        {
            return Err("own-clan war declaration returned unexpected message".to_string());
        }

        // Bring both clans to 14 members -> negative control (<15 members refused).
        let _ = recruit_clan_members_live(game_port, &mut wl1, a_first_13, timeout)?;
        let _ = recruit_clan_members_live(game_port, &mut wl2, b_first_13, timeout)?;
        let seq_m14 = wl1.next_seq();
        wl1.clan_war_declare(WAR_CLAN_B)?;
        let m14_pkt = wl1.wait_packet(seq_m14, timeout, |p| p.opcode == Some(0x4a))?;
        let m14_txt = decode_speak(&m14_pkt.body).map_err(|e| format!("{e:?}"))?.text;
        if m14_txt != "Clan war: clan must have at least 15 members." {
            return Err(format!("14-member declarer refusal mismatch: {m14_txt:?}"));
        }

        // Bring WarClanA to 15 while WarClanB is 14 -> target <15 refused.
        let _ = recruit_clan_members_live(game_port, &mut wl1, a_last_1, timeout)?;
        let seq_t14 = wl1.next_seq();
        wl1.clan_war_declare(WAR_CLAN_B)?;
        let t14_pkt = wl1.wait_packet(seq_t14, timeout, |p| p.opcode == Some(0x4a))?;
        let t14_txt = decode_speak(&t14_pkt.body).map_err(|e| format!("{e:?}"))?.text;
        if t14_txt != "Clan war: clan must have at least 15 members." {
            return Err(format!("14-member target refusal mismatch: {t14_txt:?}"));
        }

        // Bring WarClanB to 15 -> both leaders meet at non-peace arena spot.
        let _ = recruit_clan_members_live(game_port, &mut wl2, b_last_1, timeout)?;
        teleport_and_appear(&mut wl1, arena_spot.0, arena_spot.1, arena_spot.2, timeout)?;
        teleport_and_appear(&mut wl2, arena_spot.0, arena_spot.1 + 40, arena_spot.2, timeout)?;
        wl1.pump(Duration::from_millis(250));
        wl2.pump(Duration::from_millis(250));

        // Positive control: unilateral declare (0x4d) -> clan_wars row + RelationChanged 0x10000.
        let seq_d1 = wl1.next_seq();
        wl1.clan_war_declare(WAR_CLAN_B)?;
        let d1_pkt = wl1.wait_packet(seq_d1, timeout, |p| p.opcode == Some(0x4a))?;
        let d1_txt = decode_speak(&d1_pkt.body).map_err(|e| format!("{e:?}"))?.text;
        if d1_txt != format!("Clan war declared against {WAR_CLAN_B}.") {
            return Err(format!("unexpected declare confirmation: {d1_txt:?}"));
        }
        let (rel1, atk1) = wait_relation_for(&mut wl1, seq_d1, wl2_ui.actor_id, timeout, |r, a| {
            (r & 0x10000) != 0 && (r & 0x08000) == 0 && a == 1
        })?;
        if count_clan_wars_ro(db_path, clan_a, clan_b)? != 1 {
            return Err("unilateral clan war row missing in SQLite".to_string());
        }

        // Mutual war: WarLead2 returns declaration -> RelationChanged 0x18000.
        let seq_d2 = wl1.next_seq();
        wl2.clan_war_declare(WAR_CLAN_A)?;
        let (rel2, atk2) = wait_relation_for(&mut wl1, seq_d2, wl2_ui.actor_id, timeout, |r, a| {
            (r & 0x18000) == 0x18000 && a == 1
        })?;
        if count_clan_wars_ro(db_path, clan_b, clan_a)? != 1 {
            return Err("mutual clan war row missing in SQLite".to_string());
        }

        // Combat-blocked withdraw check: swing once at Lv10 so combat stance is live without killing victim.
        let (pvp_pre, pk_pre, karma_pre) = query_char_pvp_pk_karma_ro(db_path, WL1_CHAR)?;
        let seq_atk1 = wl1.next_seq();
        let (vx0, vy0, vz0) = wl2.actor_loc();
        let combat_deadline = Instant::now() + Duration::from_secs(6);
        loop {
            wl1.attack(wl2_ui.actor_id, vx0, vy0, vz0, false)?;
            wl1.pump(Duration::from_millis(450));
            let in_stance = wl1.packets_from(seq_atk1).any(|p| p.opcode == Some(0x2b));
            if in_stance || Instant::now() >= combat_deadline {
                break;
            }
        }
        let atk_msgs: Vec<_> = wl1
            .packets_from(seq_atk1)
            .map(|p| (p.opcode, if p.opcode == Some(0x64) { decode_system_message(&p.body).ok().map(|m| format!("{m:?}")) } else { None }))
            .collect();
        let seq_wb = wl1.next_seq();
        wl1.clan_war_withdraw(WAR_CLAN_B)?;
        let wb_pkt = wl1.wait_packet(seq_wb, timeout, |p| p.opcode == Some(0x4a))?;
        let wb_txt = decode_speak(&wb_pkt.body).map_err(|e| format!("{e:?}"))?.text;
        if wb_txt != "Clan war: cannot withdraw while a clan member is in combat." {
            return Err(format!("combat withdraw guard mismatch: {wb_txt:?} arena={arena_spot:?} wl1={:?} wl2={:?} atk_pkts={atk_msgs:?}", wl1.actor_loc(), wl2.actor_loc()));
        }
        wl1.wait_packet(seq_wb, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("combat withdraw guard missing ActionFailed(0x25): {e}"))?;
        if count_clan_wars_ro(db_path, clan_a, clan_b)? != 1 {
            return Err("war was dropped while member was in combat".to_string());
        }

        // Raise WarLead1 to Lv75 + full buff and equip Saber (123, NG) so mutual war kill completes quickly.
        open_admin_panel_local(&mut wl1, timeout)?;
        let seq_lv75 = wl1.next_seq();
        wl1.bypass("admin-set-level 75")?;
        wl1.wait_packet(seq_lv75, timeout, |p| p.opcode == Some(0x58))?;
        admin_full_buff(&mut wl1, timeout)?;
        let seq_saber = wl1.next_seq();
        admin_give_item_local(&mut wl1, WL1_CHAR, 123, 1, timeout)?;
        let saber_obj_id = wl1
            .packets_from(seq_saber)
            .find(|p| p.opcode == Some(0x1b))
            .filter(|p| p.body.len() >= 11)
            .map(|p| i32::from_le_bytes([p.body[7], p.body[8], p.body[9], p.body[10]]));
        if let Some(obj_id) = saber_obj_id.filter(|&id| id > 0) {
            let _ = wl1.use_item(obj_id);
            wl1.pump(Duration::from_millis(120));
        }
        let seq_kill = wl2.next_seq();
        let seq_kill_atk = wl1.next_seq();
        let kill_deadline = Instant::now() + Duration::from_secs(35);
        let mut last_atk = Instant::now() - Duration::from_secs(10);
        loop {
            if last_atk.elapsed() >= Duration::from_secs(3) {
                let (vx, vy, vz) = wl2.actor_loc();
                wl1.attack(wl2_ui.actor_id, vx, vy, vz, false)?;
                last_atk = Instant::now();
            }
            wl1.pump(Duration::from_millis(300));
            wl2.pump(Duration::from_millis(300));
            let dead = wl2.packets_from(seq_kill).any(|p| {
                p.opcode == Some(0x06)
                    && decode_die(&p.body).is_ok_and(|d| d.object_id == wl2_ui.actor_id)
            });
            if dead {
                break;
            }
            if Instant::now() >= kill_deadline {
                let dmg_cnt = wl1.packets_from(seq_kill_atk).filter(|p| p.opcode == Some(0x05)).count();
                let wl2_su: Vec<_> = wl2.packets_from(seq_kill).filter(|p| p.opcode == Some(0x0e)).filter_map(|p| decode_status_update(&p.body).ok()).filter(|su| su.object_id == wl2_ui.actor_id).map(|su| su.attrs).collect();
                let wl2_ops: Vec<_> = wl2.packets_from(seq_kill).map(|p| p.opcode).collect();
                let wl1_ops: Vec<_> = wl1.packets_from(seq_kill_atk).map(|p| p.opcode).collect();
                return Err(format!("WarLead1 did not kill WarLead2 in mutual clan war within 35s (atk_0x05={dmg_cnt} wl2_su={wl2_su:?} wl1_ops_n={} wl2_ops_n={})", wl1_ops.len(), wl2_ops.len()));
            }
        }
        wl1.pump(Duration::from_millis(200));
        let (pvp_post, pk_post, karma_post) = query_char_pvp_pk_karma_ro(db_path, WL1_CHAR)?;
        if pvp_post <= pvp_pre || pk_post != pk_pre || karma_post != karma_pre || karma_post != 0 {
            return Err(format!(
                "mutual war kill stats wrong: pvp {pvp_pre}->{pvp_post}, pk {pk_pre}->{pk_post}, karma {karma_pre}->{karma_post}"
            ));
        }

        // Revive victim via RestartPoint(0) and wait for PLAYER_STANCE_IDLE_MS (15s) to clear combat stance.
        wl2.request_restart_point(0)?;
        wl2.pump(Duration::from_millis(400));
        std::thread::sleep(Duration::from_secs(22));
        wl1.pump(Duration::from_millis(300));
        wl2.pump(Duration::from_millis(300));

        // Peace stop: both clans withdraw (0x4f) -> clan_wars rows cleared.
        let seq_w1 = wl1.next_seq();
        wl1.clan_war_withdraw(WAR_CLAN_B)?;
        let w1_pkt = wl1.wait_packet(seq_w1, timeout, |p| p.opcode == Some(0x4a))?;
        let w1_txt = decode_speak(&w1_pkt.body).map_err(|e| format!("{e:?}"))?.text;
        if w1_txt != format!("Clan war with {WAR_CLAN_B} ended.") {
            return Err(format!("WarLead1 withdraw confirmation mismatch: {w1_txt:?}"));
        }
        let seq_w2 = wl2.next_seq();
        wl2.clan_war_withdraw(WAR_CLAN_A)?;
        let w2_pkt = wl2.wait_packet(seq_w2, timeout, |p| p.opcode == Some(0x4a))?;
        let w2_txt = decode_speak(&w2_pkt.body).map_err(|e| format!("{e:?}"))?.text;
        if w2_txt != format!("Clan war with {WAR_CLAN_A} ended.") {
            return Err(format!("WarLead2 withdraw confirmation mismatch: {w2_txt:?}"));
        }
        wl1.pump(Duration::from_millis(150));
        if count_clan_wars_ro(db_path, clan_a, clan_b)? != 0
            || count_clan_wars_ro(db_path, clan_b, clan_a)? != 0
        {
            return Err("clan_wars rows remained after mutual peace withdraw".to_string());
        }

        // Canonical C4 runtime target (`C4_SERVER_REDECLARE_COOLDOWN_CHECK == false`):
        // immediate re-declaration succeeds without a 5-day block. Leave mutual war
        // active across restarts to verify live 24h timeout (negative & positive controls).
        if !C4_SERVER_REDECLARE_COOLDOWN_CHECK {
            let seq_re = wl1.next_seq();
            wl1.clan_war_declare(WAR_CLAN_B)?;
            let re_pkt = wl1.wait_packet(seq_re, timeout, |p| p.opcode == Some(0x4a))?;
            if decode_speak(&re_pkt.body).map_err(|e| format!("{e:?}"))?.text
                != format!("Clan war declared against {WAR_CLAN_B}.")
            {
                return Err("canonical immediate re-declare after peace failed".to_string());
            }
            let seq_re2 = wl2.next_seq();
            wl2.clan_war_declare(WAR_CLAN_A)?;
            let re2_pkt = wl2.wait_packet(seq_re2, timeout, |p| p.opcode == Some(0x4a))?;
            if decode_speak(&re2_pkt.body).map_err(|e| format!("{e:?}"))?.text
                != format!("Clan war declared against {WAR_CLAN_A}.")
            {
                return Err("return mutual re-declare before 24h timeout test failed".to_string());
            }
        }
        wl1.pump(Duration::from_millis(150));
        if count_clan_wars_ro(db_path, clan_a, clan_b)? != 1
            || count_clan_wars_ro(db_path, clan_b, clan_a)? != 1
        {
            return Err("expected mutual war rows active before 24h timeout restart checks".to_string());
        }
        let _ = wl1_ui;
        Ok((clan_a, clan_b, rel1, atk1, rel2, atk2, pvp_pre, pvp_post, pk_post, karma_post))
    })();
    wl1.logout_graceful(Duration::from_secs(2));
    wl2.logout_graceful(Duration::from_secs(2));
    let (clan_a, clan_b, rel1, atk1, rel2, atk2, pvp_pre, pvp_post, pk_post, karma_post) = out?;

    // Compute exact epochOffsetMs relative to persisted startedAt so timing never depends on phase-1 duration.
    let started_ab = query_clan_war_started_at_ro(db_path, clan_a, clan_b)?
        .ok_or_else(|| "missing startedAt for clan_a->clan_b war row".to_string())?;
    let started_ba = query_clan_war_started_at_ro(db_path, clan_b, clan_a)?
        .ok_or_else(|| "missing startedAt for clan_b->clan_a war row".to_string())?;
    let war_started_ms = started_ab.max(started_ba);
    let war_timeout_i64 = i64::try_from(C4_WAR_TIMEOUT_MS)
        .map_err(|_| "C4_WAR_TIMEOUT_MS exceeds i64::MAX".to_string())?;
    let now_wall_ms = || -> Result<i64, String> {
        let d = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| format!("system clock error: {e}"))?;
        i64::try_from(d.as_millis()).map_err(|_| "system clock ms exceeds i64::MAX".to_string())
    };

    // Negative control: restart at exact 24h - 300s after startedAt. War MUST remain active.
    let pre_offset_ms = war_started_ms
        .saturating_add(war_timeout_i64)
        .saturating_sub(300_000)
        .saturating_sub(now_wall_ms()?);
    harness.rewrite_ini_and_restart(&make_war_ini(pre_offset_ms), Duration::from_secs(45))?;
    let port_pre = harness.game_port();
    let (mut pre1, _pre1_ui) = login_or_create_char(port_pre, WL1_ACC, WL1_CHAR, 0, timeout)?;
    let (mut pre2, pre2_ui) = login_or_create_char(port_pre, WL2_ACC, WL2_CHAR, 0, timeout)?;
    let pre_res: Result<(), String> = (|| {
        teleport_and_appear(&mut pre1, arena_spot.0, arena_spot.1, arena_spot.2, timeout)?;
        teleport_and_appear(&mut pre2, arena_spot.0, arena_spot.1 + 40, arena_spot.2, timeout)?;
        pre1.pump(Duration::from_millis(1_200));
        if count_clan_wars_ro(db_path, clan_a, clan_b)? != 1
            || count_clan_wars_ro(db_path, clan_b, clan_a)? != 1
        {
            return Err("clan war expired prematurely at 24h - 300s".to_string());
        }
        let seq_dup = pre1.next_seq();
        pre1.clan_war_declare(WAR_CLAN_B)?;
        let dup_pkt = pre1.wait_packet(seq_dup, timeout, |p| p.opcode == Some(0x4a))?;
        let dup_txt = decode_speak(&dup_pkt.body).map_err(|e| format!("{e:?}"))?.text;
        if dup_txt != "Clan war: war already declared." {
            return Err(format!("expected already-declared at 24h - 300s, got {dup_txt:?}"));
        }
        let seq_atk = pre1.next_seq();
        let (vx, vy, vz) = pre2.actor_loc();
        pre1.attack(pre2_ui.actor_id, vx, vy, vz, false)?;
        pre1
            .wait_packet(seq_atk, timeout, |p| p.opcode == Some(0x2b))
            .map_err(|e| format!("pre-24h mutual war attack did not enter AutoAttackStart(0x2b): {e}"))?;
        Ok(())
    })();
    pre1.logout_graceful(Duration::from_secs(2));
    pre2.logout_graceful(Duration::from_secs(2));
    pre_res?;

    // Positive control: restart at exact 24h - 35s after startedAt so the boot tick retains the war
    // while both leaders log in and stand face-to-face, then the very next 60s tick_clan_wars fires
    // at 24h + 25s and MUST delete both DB rows, clear player_clan_wars, AND push RelationChanged(0xce)
    // clearing 0x18000 / auto_attackable=0 directly to both online clients without any withdraw packet.
    let post_offset_ms = war_started_ms
        .saturating_add(war_timeout_i64)
        .saturating_sub(35_000)
        .saturating_sub(now_wall_ms()?);
    harness.rewrite_ini_and_restart(&make_war_ini(post_offset_ms), Duration::from_secs(45))?;
    let port_post = harness.game_port();
    let (mut post1, post1_ui) = login_or_create_char(port_post, WL1_ACC, WL1_CHAR, 0, timeout)?;
    let (mut post2, post2_ui) = login_or_create_char(port_post, WL2_ACC, WL2_CHAR, 0, timeout)?;
    let post_res: Result<(), String> = (|| {
        teleport_and_appear(&mut post1, arena_spot.0, arena_spot.1, arena_spot.2, timeout)?;
        teleport_and_appear(&mut post2, arena_spot.0, arena_spot.1 + 40, arena_spot.2, timeout)?;
        let seq_exp1 = post1.next_seq();
        let seq_exp2 = post2.next_seq();
        post1.pump(Duration::from_millis(300));
        post2.pump(Duration::from_millis(300));
        if count_clan_wars_ro(db_path, clan_a, clan_b)? != 1
            || count_clan_wars_ro(db_path, clan_b, clan_a)? != 1
        {
            return Err("clan war expired prematurely at 24h - 35s boot tick".to_string());
        }
        let exp_deadline = Instant::now() + Duration::from_secs(85);
        let mut rel1_cleared = false;
        let mut rel2_cleared = false;
        loop {
            post1.pump(Duration::from_millis(300));
            post2.pump(Duration::from_millis(300));
            if !rel1_cleared {
                rel1_cleared = post1.packets_from(seq_exp1).any(|p| {
                    p.opcode == Some(0xce)
                        && decode_relation_changed(&p.body).is_ok_and(|rc| {
                            rc.actor_id == post2_ui.actor_id
                                && (rc.relation & 0x18000) == 0
                                && rc.auto_attackable == 0
                        })
                });
            }
            if !rel2_cleared {
                rel2_cleared = post2.packets_from(seq_exp2).any(|p| {
                    p.opcode == Some(0xce)
                        && decode_relation_changed(&p.body).is_ok_and(|rc| {
                            rc.actor_id == post1_ui.actor_id
                                && (rc.relation & 0x18000) == 0
                                && rc.auto_attackable == 0
                        })
                });
            }
            let db_ab = count_clan_wars_ro(db_path, clan_a, clan_b)?;
            let db_ba = count_clan_wars_ro(db_path, clan_b, clan_a)?;
            if db_ab == 0 && db_ba == 0 && rel1_cleared && rel2_cleared {
                break;
            }
            if Instant::now() >= exp_deadline {
                return Err(format!(
                    "live 24h tick_clan_wars expiry incomplete: db_ab={db_ab} db_ba={db_ba} rel1_cleared={rel1_cleared} rel2_cleared={rel2_cleared}"
                ));
            }
        }
        let seq_wf = post1.next_seq();
        post1.clan_war_withdraw(WAR_CLAN_B)?;
        let wf_pkt = post1.wait_packet(seq_wf, timeout, |p| p.opcode == Some(0x4a))?;
        let wf_txt = decode_speak(&wf_pkt.body).map_err(|e| format!("{e:?}"))?.text;
        if wf_txt != "Clan war: war not found." {
            return Err(format!("post-24h withdraw expected war not found, got {wf_txt:?}"));
        }
        let seq_noatk = post1.next_seq();
        let (vx, vy, vz) = post2.actor_loc();
        post1.attack(post2_ui.actor_id, vx, vy, vz, false)?;
        post1
            .wait_packet(seq_noatk, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("post-24h unforced attack expected ActionFailed(0x25): {e}"))?;
        post1.pump(Duration::from_millis(250));
        if post1.packets_from(seq_noatk).any(|p| p.opcode == Some(0x2b)) {
            return Err("post-24h unforced attack unexpectedly entered AutoAttackStart(0x2b)".to_string());
        }
        Ok(())
    })();
    post1.logout_graceful(Duration::from_secs(2));
    post2.logout_graceful(Duration::from_secs(2));
    post_res?;

    Ok(format!(
        "live 15-member war E2E OK: own+14m refused, 0x4d rel={rel1:#x}(atk={atk1})->mutual {rel2:#x}(atk={atk2}), combat withdraw refused, kill pvp={pvp_pre}->{pvp_post} pk={pk_post} karma={karma_post}, 0x4f peace stop+redeclare, 24h-300s kept(db=1,atk=2b), live tick_clan_wars 24h+25s expired(db=0,both 0xce cleared,withdraw not-found,atk=25)"
    ))
}

fn run_isolated_siege_lifecycle_e2e(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<(String, String), String> {
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .ok_or_else(|| "system clock out of range".to_string())?;
    let gludio_start_iso = format_iso_utc_from_epoch_secs(now_secs + 180);
    let make_siege_ini_local = |epoch_offset_ms: i64| -> String {
        format!(
            "{}\n[General]\nspRate = 150000\nepochOffsetMs = {epoch_offset_ms}\n[Sieges]\nenabled = true\nbotSieges = false\ngludioFirstStartAt = {gludio_start_iso}\nregistrationLeadMinutes = 0\ndurationMinutes = 30\ndoorHpScale = 0.00001\nsealCastMs = 500\n",
            oracle_base_ini_content()
        )
    };
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(make_siege_ini_local(0)),
        require_observer: false,
        temp_prefix: "l2-oracle-siege-",
        ..HarnessOptions::default()
    };
    let env = oracle_env();
    let mut harness = ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(45),
        &env,
    )
    .map_err(|e| format!("spawn isolated siege server: {e}"))?;
    let game_port = harness.game_port();
    let db_path = harness.db_path().to_path_buf();

    // Phase 1: Registration window (180s headroom, gludioFirstStartAt only, zero CI race).
    let phase1: Result<i64, String> = (|| {
        let rows0 = count_castle_sieges_ro(&db_path)?;
        if rows0 != 0 {
            return Err(format!("fresh siege server expected 0 castle_sieges rows, got {rows0}"));
        }
        let (mut sg1, _sg1_ui) = login_or_create_char(game_port, "headless_sg1", "SiegeLead1", 0, timeout)?;
        let (mut sg2, _sg2_ui) = login_or_create_char(game_port, "headless_sg2", "SiegeLead2", 0, timeout)?;
        let inner: Result<i64, String> = (|| {
            // 2. Clanless negative control.
            let _ = talk_to_template_at(&mut sg1, GLUDIO_HERALD_ID, HERALD_SPOT.0, HERALD_SPOT.1, HERALD_SPOT.2, timeout)?;
            let seq_neg0 = sg1.next_seq();
            sg1.bypass("castle-siege attack")?;
            let neg0_html = wait_npc_html_text(&mut sg1, seq_neg0, timeout, "clanless siege attack")?;
            if !neg0_html.contains("You must be a clan leader to register for this siege.")
                || count_castle_sieges_ro(&db_path)? != 0
            {
                return Err(format!("clanless siege refusal failed: {}", truncate_chars(&neg0_html, 160)));
            }

            // 3. Create Lv2 clan -> level-4 refusal negative control.
            let clan1_id = create_and_level_clan_via_gm(&mut sg1, &db_path, "SiegeLead1", "SiegeClan1", 2, timeout)?;
            let _ = talk_to_template_at(&mut sg1, GLUDIO_HERALD_ID, HERALD_SPOT.0, HERALD_SPOT.1, HERALD_SPOT.2, timeout)?;
            let seq_lv2 = sg1.next_seq();
            sg1.bypass("castle-siege attack")?;
            let lv2_html = wait_npc_html_text(&mut sg1, seq_lv2, timeout, "lv2 siege attack")?;
            if !lv2_html.to_ascii_lowercase().contains("level 4") || count_castle_sieges_ro(&db_path)? != 0 {
                return Err(format!("lv2 siege refusal failed: {}", truncate_chars(&lv2_html, 160)));
            }

            // 4. Advance SiegeClan1 2->3->4 and verify siege leader skills 246 & 247 granted.
            admin_give_sp_local(&mut sg1, "SiegeLead1", 2_000_000, timeout)?;
            admin_give_item_local(&mut sg1, "SiegeLead1", 1419, 1, timeout)?;
            admin_give_item_local(&mut sg1, "SiegeLead1", 3874, 1, timeout)?;
            let _ = talk_to_template_at(&mut sg1, TI_GRAND_MASTER_BITZ_ID, TI_GRAND_MASTER_SPOT.0, TI_GRAND_MASTER_SPOT.1, TI_GRAND_MASTER_SPOT.2, timeout)?;
            for step in 3..=4 {
                let seq_up = sg1.next_seq();
                sg1.bypass("clan level-up")?;
                sg1.wait_packet(seq_up, timeout, |p| matches!(p.opcode, Some(0x0f) | Some(0x04)))
                    .map_err(|e| format!("SiegeClan1 level-up to {step}: {e}"))?;
                sg1.pump(Duration::from_millis(120));
            }
            if query_clan_row_ro(&db_path, "SiegeClan1")?.map(|r| r.1) != Some(4) {
                return Err("SiegeClan1 failed reaching level 4".to_string());
            }
            let seq_sk = sg1.next_seq();
            sg1.send_packet(PacketWriter::new(0x3f))?;
            let sk_pkt = sg1.wait_packet(seq_sk, timeout, |p| p.opcode == Some(0x58))?;
            let skills = decode_skills_list(&sk_pkt.body).map_err(|e| format!("decode SkillsList: {e:?}"))?;
            if !skills.skills.iter().any(|s| s.id == 246) || !skills.skills.iter().any(|s| s.id == 247) {
                return Err("Lv4 clan leader missing Seal of Ruler (246) or Build HQ (247)".to_string());
            }

            // Prepare sg2 clan (Lv4) while window is still open so we only test active-siege lock afterward.
            let _clan2_id = create_and_level_clan_via_gm(&mut sg2, &db_path, "SiegeLead2", "SiegeClan2", 4, timeout)?;

            // 5. Positive register -> castle_sieges transitions 0 -> 1 row.
            let _ = talk_to_template_at(&mut sg1, GLUDIO_HERALD_ID, HERALD_SPOT.0, HERALD_SPOT.1, HERALD_SPOT.2, timeout)?;
            let seq_reg = sg1.next_seq();
            sg1.bypass("castle-siege attack")?;
            let reg_html = wait_npc_html_text(&mut sg1, seq_reg, timeout, "lv4 siege attack")?;
            if !reg_html.contains("Your registration: attacker.") || !reg_html.contains("SiegeClan1") {
                return Err(format!("Lv4 attack registration failed: {}", truncate_chars(&reg_html, 180)));
            }
            let rows_reg = count_castle_sieges_ro(&db_path)?;
            let reg_json = read_castle_state_ro(&db_path, 1)?.ok_or("Gludio row missing after attack registration")?;
            let has_c1_reg = reg_json
                .get("registrations")
                .and_then(Value::as_array)
                .is_some_and(|arr| arr.iter().any(|e| e.get("clanId").and_then(Value::as_i64) == Some(clan1_id)));
            if rows_reg != 1 || !has_c1_reg {
                return Err(format!("castle_sieges missing attacker registration: rows={rows_reg} json={reg_json}"));
            }

            // 6. Cancel -> clears registration, then re-register persists again.
            let seq_can = sg1.next_seq();
            sg1.bypass("castle-siege cancel")?;
            let can_html = wait_npc_html_text(&mut sg1, seq_can, timeout, "siege cancel")?;
            if can_html.contains("Your registration: attacker.") {
                return Err("siege cancel did not remove registration from Herald HTML".to_string());
            }
            let can_json = read_castle_state_ro(&db_path, 1)?.ok_or("Gludio row missing after cancel")?;
            let can_empty = can_json
                .get("registrations")
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty);
            if !can_empty {
                return Err(format!("cancel did not clear DB registrations: {can_json}"));
            }
            let seq_rereg = sg1.next_seq();
            sg1.bypass("castle-siege attack")?;
            let rereg_html = wait_npc_html_text(&mut sg1, seq_rereg, timeout, "siege re-register")?;
            if !rereg_html.contains("Your registration: attacker.") {
                return Err(format!("re-register failed: {}", truncate_chars(&rereg_html, 160)));
            }

            Ok(clan1_id)
        })();
        sg1.logout_graceful(Duration::from_secs(2));
        sg2.logout_graceful(Duration::from_secs(2));
        inner
    })();
    let clan1_id = match phase1 {
        Ok(id) => id,
        Err(err) => {
            let _ = harness.stop_keep_db();
            harness.shutdown();
            return Err(err);
        }
    };

    // Phase 2: Deterministically advance past gludioFirstStartAt via epochOffsetMs restart (zero wall-clock wait).
    if let Err(err) = harness.rewrite_ini_and_restart(&make_siege_ini_local(190_000), Duration::from_secs(45)) {
        harness.shutdown();
        return Err(format!("restart siege server into active window: {err}"));
    }
    let active_port = harness.game_port();
    let res: Result<(String, String), String> = (|| {
        let (mut sg1, _sg1_ui) = login_or_create_char(active_port, "headless_sg1", "SiegeLead1", 0, timeout)?;
        let (mut sg2, _sg2_ui) = login_or_create_char(active_port, "headless_sg2", "SiegeLead2", 0, timeout)?;
        let inner: Result<(String, String), String> = (|| {
            let _ = talk_to_template_at(&mut sg1, GLUDIO_HERALD_ID, HERALD_SPOT.0, HERALD_SPOT.1, HERALD_SPOT.2, timeout)?;
            let active_deadline = Instant::now() + Duration::from_secs(15);
            loop {
                let seq_st = sg1.next_seq();
                sg1.bypass("castle-siege status")?;
                let st_html = wait_npc_html_text(&mut sg1, seq_st, timeout, "siege status poll")?;
                if st_html.contains("Siege active until") {
                    break;
                }
                if Instant::now() >= active_deadline {
                    return Err(format!("Gludio siege did not activate after epochOffsetMs restart ({gludio_start_iso}): {}", truncate_chars(&st_html, 160)));
                }
                std::thread::sleep(Duration::from_millis(400));
            }

            // 8. Negative control during active siege: SiegeClan2 cannot register.
            let _ = talk_to_template_at(&mut sg2, GLUDIO_HERALD_ID, HERALD_SPOT.0, HERALD_SPOT.1, HERALD_SPOT.2, timeout)?;
            let seq_act_neg = sg2.next_seq();
            sg2.bypass("castle-siege attack")?;
            let act_neg_html = wait_npc_html_text(&mut sg2, seq_act_neg, timeout, "active siege neg")?;
            if act_neg_html.contains("Your registration: attacker.")
                || !act_neg_html.to_ascii_lowercase().contains("closed")
            {
                return Err(format!("active siege did not reject registration: {}", truncate_chars(&act_neg_html, 160)));
            }

            // Raise sg1 to Lv75 so castle guards do not kill it before Seal of Ruler capture.
            open_admin_panel_local(&mut sg1, timeout)?;
            let seq_lv75 = sg1.next_seq();
            sg1.bypass("admin-set-level 75")?;
            sg1.wait_packet(seq_lv75, timeout, |p| p.opcode == Some(0x58))?;

            // 9. Break Gludio outer door (19210001 / 19210002) via live melee Attack (0x0a).
            let seq_door = sg1.next_seq();
            teleport_and_appear(&mut sg1, -18_416, 113_140, -2_787, timeout)?;
            sg1.pump(Duration::from_millis(350));
            let door_oid = sg1
                .packets_from(seq_door)
                .filter(|p| p.opcode == Some(0x4c))
                .filter_map(|p| decode_door_info(&p.body).ok())
                .find(|d| d.door_id == 19_210_001 || d.door_id == 19_210_002)
                .map(|d| d.object_id)
                .ok_or_else(|| "Gludio outer DoorInfo(0x4c) not observed near (-18416, 113140, -2787)".to_string())?;
            let door_deadline = Instant::now() + Duration::from_secs(15);
            let seq_d_atk = sg1.next_seq();
            loop {
                sg1.attack(door_oid, -18_416, 113_065, -2_787, false)?;
                sg1.pump(Duration::from_millis(400));
                let broken = sg1.packets_from(seq_d_atk).any(|p| {
                    p.opcode == Some(0x4d)
                        && decode_door_status_update(&p.body)
                            .is_ok_and(|ds| ds.object_id == door_oid && ds.hp <= 0)
                });
                if broken {
                    break;
                }
                if Instant::now() >= door_deadline {
                    return Err(format!("failed destroying Gludio outer door oid={door_oid} within 15s"));
                }
            }

            // 10. Cast Seal of Ruler (246) on Gludio Holy Artifact (7250) -> ownership transfer.
            let seq_art = sg1.next_seq();
            teleport_and_appear(&mut sg1, -18_065, 107_972, -2_480, timeout)?;
            sg1.pump(Duration::from_millis(350));
            let art_hdr = sg1
                .packets_from(seq_art)
                .filter(|p| p.opcode == Some(0x16))
                .filter_map(|p| decode_npc_info_header(&p.body).ok())
                .find(|n| n.template_id == 7_250)
                .ok_or_else(|| "Gludio Holy Artifact (7250) NpcInfo(0x16) not observed".to_string())?;
            let seq_seal = sg1.next_seq();
            sg1.action(art_hdr.object_id, art_hdr.x, art_hdr.y, art_hdr.z, false)?;
            sg1.pump(Duration::from_millis(120));
            sg1.skill_use(246, false, false)?;
            let cap_deadline = Instant::now() + Duration::from_secs(15);
            loop {
                if let Some(st) = read_castle_state_ro(&db_path, 1)? {
                    if st.get("ownerClanId").and_then(Value::as_i64) == Some(clan1_id) {
                        break;
                    }
                }
                if Instant::now() >= cap_deadline {
                    let cur = read_castle_state_ro(&db_path, 1)?;
                    let seal_pkts: Vec<_> = sg1
                        .packets_from(seq_seal)
                        .filter(|p| matches!(p.opcode, Some(0x25) | Some(0x48) | Some(0x49) | Some(0x64) | Some(0x4a) | Some(0xa6) | Some(0x58) | Some(0x06)))
                        .map(|p| {
                            let detail = if p.opcode == Some(0x64) {
                                decode_system_message(&p.body).ok().map(|m| format!("{m:?}"))
                            } else if p.opcode == Some(0x4a) {
                                decode_speak(&p.body).ok().map(|m| m.text)
                            } else {
                                None
                            };
                            (p.opcode.map(|o| format!("{o:#x}")), detail)
                        })
                        .collect();
                    return Err(format!("Seal of Ruler (246) did not persist ownerClanId={clan1_id}: {cur:?} sg1={:?} art={:?} pkts={seal_pkts:?}", sg1.actor_loc(), (art_hdr.object_id, art_hdr.x, art_hdr.y, art_hdr.z)));
                }
                sg1.pump(Duration::from_millis(350));
            }

            // 11. Confirm Herald status HTML reports new owner SiegeClan1.
            let _ = talk_to_template_at(&mut sg1, GLUDIO_HERALD_ID, HERALD_SPOT.0, HERALD_SPOT.1, HERALD_SPOT.2, timeout)?;
            let seq_own = sg1.next_seq();
            sg1.bypass("castle-siege status")?;
            let own_html = wait_npc_html_text(&mut sg1, seq_own, timeout, "post-capture status")?;
            if !own_html.contains("Castle owner: SiegeClan1") {
                return Err(format!("post-capture Herald HTML missing owner SiegeClan1: {}", truncate_chars(&own_html, 180)));
            }

            let herald_msg = "Gludio Herald E2E OK: clanless+Lv2 refused, Lv4 attack register/cancel/re-register, active-siege lock rejected SiegeClan2, Seal 246 owner=SiegeClan1".to_string();
            let db_msg = format!("castle_sieges DB E2E OK: 0 rows -> registered(1,clan={clan1_id}) -> cancelled([]) -> re-registered -> active -> outer door destroyed -> captured(ownerClanId={clan1_id})");
            Ok((herald_msg, db_msg))
        })();
        sg1.logout_graceful(Duration::from_secs(2));
        sg2.logout_graceful(Duration::from_secs(2));
        inner
    })();

    let stop = harness.stop_keep_db();
    harness.shutdown();
    let (herald_msg, db_msg) = res?;
    if !stop.clean || stop.first_error_line.is_some() {
        return Err(format!(
            "isolated siege server shutdown not clean: exit={:?} err={:?}",
            stop.exit_code, stop.first_error_line
        ));
    }
    Ok((herald_msg, db_msg))
}

pub fn run(config: &OracleConfig) -> OracleModuleResult {
    let start = Instant::now();
    let mut ctx = OracleCtx::new("clans_economy_endgame");
    ctx.set_progress(config.progress);

    // 1. Static catalog + pure Layer-1 core audits (Recipes, Items, ClanHalls, Raid Bosses)
    let vectors_dir = config.repo_root.join("verification").join("c4").join("oracle-vectors");
    match audit_recipe_catalog_present(config) {
        Ok(msg) => ctx.pass_with_rule(
            "clans_economy_endgame::recipe_catalog_present",
            GROUP_ECON,
            "quest.recipe_field_contract",
            msg,
        ),
        Err(err) => ctx.fail(
            "clans_economy_endgame::recipe_catalog_present",
            GROUP_ECON,
            None,
            Some("quest.recipe_field_contract"),
            "Recipe catalog parse, item-template closure, or Layer-1 wiring check failed",
            Some(err),
        ),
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

    // Replaced gap: grand_boss_catalog_audit (data/RaidBoss/c4_grand_bosses.json vs grand-boss-lisvus-reference.json)
    match audit_grand_boss_catalog(config) {
        Ok(msg) => ctx.pass_with_rule(
            "clans_economy_endgame::grand_boss_catalog_audit",
            GROUP_ENDGAME,
            "npc.grand_boss_overlay",
            msg,
        ),
        Err(err) => ctx.fail(
            "clans_economy_endgame::grand_boss_catalog_audit",
            GROUP_ENDGAME,
            None,
            Some("npc.grand_boss_overlay"),
            "Grand Boss catalog audit failed against reference snapshot",
            Some(err),
        ),
    }

    // Hoist Seven Signs and Fishing/Rift vector audits once per run (instead of re-parsing large JSONs).
    let ssq_vec_res = audit_seven_signs_vectors(&vectors_dir);
    let fish_rift_vec_res = audit_fishing_and_rift_vectors(config);

    // Replaced gap: item_shop_numeric_audit (shop.price_resolution + c4-full-item-snapshot.json)
    match audit_shop_price_and_item_snapshot(config) {
        Ok(msg) => ctx.pass_with_rule(
            "clans_economy_endgame::item_shop_numeric_audit",
            GROUP_ECON,
            "shop.price_resolution",
            msg,
        ),
        Err(err) => ctx.fail(
            "clans_economy_endgame::item_shop_numeric_audit",
            GROUP_ECON,
            Some("TON14/L2Solo#359"),
            Some("shop.price_resolution"),
            "Canonical C4 item snapshot or shop price resolution audit failed",
            Some(err),
        ),
    }

    if matches_only_phase1_checks(config) {
        return finalize_result(ctx, config, None, start);
    }

    // 2. Spawn isolated zero-bot server for live TCP checks across Groups 6, 7, 8
    // Enable high spRate solely in the isolated test .ini so 2 real Gremlin kills yield enough SP for
    // live clan level-up 0->1 (30k SP) and 1->2 (150k SP) positive controls with ZERO SQL seeding.
    // Enable raidBossBalance (defaults to false) so apply_raid_boss_balance() exercises live 0.75x scaling on Pan Dryad (10019).
    let env = oracle_env();
    let endgame_ini = format!(
        "{}\n[General]\nspRate = 150000\nraidBossBalance = true\n",
        oracle_base_ini_content()
    );
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(endgame_ini),
        require_observer: false,
        temp_prefix: "l2-oracle-endgame-",
        ..HarnessOptions::default()
    };

    let _slot = config.acquire_server_slot();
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
            return finalize_result(ctx, config, None, start);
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
        return finalize_result(ctx, config, None, start);
    }

    let mut aborted_check: Option<&str> = None;
    let mut raid_bal_true_res: Option<Result<(String, RaidSpawnCatalogAudit, (i64, i64, i64)), String>> = None;
    let mut deferred_shop_tax_ownerless_outer: Option<Result<String, String>> = None;
    let mut deferred_herald_base_res: Option<Result<(), String>> = None;
    let mut deferred_siege_db_zero_res: Option<Result<i64, String>> = None;
    let mut deferred_war_base_res: Option<Result<(usize, bool, String), String>> = None;
    match (
        login_and_read(game_port, ACCOUNT_1, true, 300, timeout),
        login_and_read(game_port, ACCOUNT_2, true, 300, timeout),
    ) {
        (Ok((mut c1, _)), Ok((mut c2, _))) => 'session: {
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

            // Replaced gap: party_reward_scope + party_lifecycle (pure core + live 2-member party EXP/SP in-range vs out-of-range + PartySpelled 0xee)
            let mut gremlin_max_hp_cell: Option<i64> = None;
            let pscope_res: Result<(String, bool), String> = (|| {
                let (mem_n, scope_n) = audit_party_vectors(&vectors_dir)?;
                let (c1_exp0, c1_sp0) = read_char_exp_sp_ro(&db_path, CHAR_1)?;
                let (c2_exp0, c2_sp0) = read_char_exp_sp_ro(&db_path, CHAR_2)?;
                let c1_pos = c1
                    .packet_log()
                    .iter()
                    .rev()
                    .find(|p| p.opcode == Some(0x04))
                    .ok_or_else(|| "missing c1 UserInfo (0x04)".to_string())?;
                let c1_ui = decode_user_info(&c1_pos.body)
                    .map_err(|e| format!("decode c1 UserInfo: {e:?}"))?;
                teleport_and_appear(&mut c2, c1_ui.x, c1_ui.y, c1_ui.z, timeout)
                    .map_err(|e| format!("tp c2 to c1: {e}"))?;
                let seq_inv = c2.next_seq();
                c1.ask_for_team_up(CHAR_2, 1)?;
                c2.wait_packet(seq_inv, Duration::from_secs(3), |p| p.opcode == Some(0x39))
                    .map_err(|e| format!("wait c2 AskForTeamUp (0x39): {e}"))?;
                let seq_acc = c1.next_seq();
                let seq_win = c2.next_seq();
                c2.answer_for_team_up(1)?;
                let jp = decode_join_party(
                    &c1.wait_packet(seq_acc, Duration::from_secs(3), |p| p.opcode == Some(0x3a))
                        .map_err(|e| format!("wait c1 JoinParty (0x3a): {e}"))?.body,
                )
                .map_err(|e| format!("decode JoinParty: {e}"))?;
                if jp.response != 1 {
                    return Err(format!("JoinParty expected 1, got {}", jp.response));
                }
                let pwin_pkt = c2.wait_packet(seq_win, Duration::from_secs(3), |p| p.opcode == Some(0x4e))
                    .map_err(|e| format!("wait c2 PartySmallWindowAll (0x4e): {e}"))?;
                let pwin = decode_party_small_window_all(&pwin_pkt.body)
                    .map_err(|e| format!("decode PartySmallWindowAll (0x4e): {e:?}"))?;
                if pwin.distribution != 1 {
                    return Err(format!(
                        "PartySmallWindowAll distribution mismatch: expected 1 (Random), got {}",
                        pwin.distribution
                    ));
                }
                // Positive control: Gremlin kill with c2 in range grants EXP and SP to BOTH c1 and c2.
                // Also capture non-raid Gremlin (5198) live MAX_HP from kill_mob's target-select StatusUpdate(0x0e).
                let mut killed_ids = HashSet::new();
                let mob1 = wait_for_mob(&mut c1, GREMLIN_TEMPLATE_ID, true, &killed_ids, 1500.0, timeout)?;
                // Co-locate c1 and c2 at mob1's exact spawn cell so geodata cliffs/steps never block straight-line approach.
                teleport_and_appear(&mut c1, mob1.x, mob1.y, mob1.z, timeout)
                    .map_err(|e| format!("tp c1 to mob1: {e}"))?;
                teleport_and_appear(&mut c2, mob1.x, mob1.y, mob1.z, timeout)
                    .map_err(|e| format!("tp c2 to mob1: {e}"))?;
                let seq_before_gkill = c1.next_seq();
                killed_ids.insert(mob1.object_id);
                kill_mob(&mut c1, &mob1, Duration::from_secs(45), 400)
                    .map_err(|e| {
                        let ops: Vec<Option<u8>> = c1.packets_from(seq_before_gkill).map(|p| p.opcode).collect();
                        format!("kill_mob mob1 ({}, {}, {}, {}): {e} ops={ops:02x?}", mob1.object_id, mob1.x, mob1.y, mob1.z)
                    })?;
                gremlin_max_hp_cell = c1
                    .packets_from(seq_before_gkill)
                    .filter(|p| p.opcode == Some(0x0e))
                    // Skip StatusUpdate frames for other entities while locating mob1's MAX_HP(10).
                    .filter_map(|p| decode_status_update(&p.body).ok())
                    .filter(|su| su.object_id == mob1.object_id)
                    .flat_map(|su| su.attrs)
                    .find(|(attr, _)| *attr == 10)
                    .map(|(_, val)| i64::from(val));
                c2.pump(Duration::from_millis(300));
                let (c1_exp1, c1_sp1) = read_char_exp_sp_ro(&db_path, CHAR_1)?;
                let (c2_exp1, c2_sp1) = read_char_exp_sp_ro(&db_path, CHAR_2)?;
                if c1_exp1 <= c1_exp0 || c2_exp1 <= c2_exp0 || c1_sp1 <= c1_sp0 || c2_sp1 <= c2_sp0 {
                    return Err(format!(
                        "in-range party Gremlin kill did not share EXP/SP: c1 exp={c1_exp0}->{c1_exp1} sp={c1_sp0}->{c1_sp1}, c2 exp={c2_exp0}->{c2_exp1} sp={c2_sp0}->{c2_sp1}"
                    ));
                }
                // Negative control: refresh c1's post-kill position and place c2 > 3000 units away; c2 must gain 0 EXP/SP on second kill.
                let (c1_now_x, c1_now_y, c1_now_z) = c1.actor_loc();
                let c2_far = (c1_now_x.saturating_add(4500), c1_now_y, c1_now_z);
                teleport_and_appear(&mut c2, c2_far.0, c2_far.1, c2_far.2, timeout)
                    .map_err(|e| format!("tp c2 far: {e}"))?;
                let mob2 = wait_for_mob(&mut c1, GREMLIN_TEMPLATE_ID, true, &killed_ids, 1500.0, timeout)?;
                let mob2_dist = dist_2d(mob2.x, mob2.y, c2_far.0, c2_far.1);
                if mob2_dist <= PARTY_REWARD_RADIUS {
                    return Err(format!("setup error: mob2 only {mob2_dist:.1} units from out-of-range c2"));
                }
                killed_ids.insert(mob2.object_id);
                teleport_and_appear(&mut c1, mob2.x, mob2.y, mob2.z, timeout)
                    .map_err(|e| format!("tp c1 to mob2: {e}"))?;
                kill_mob(&mut c1, &mob2, Duration::from_secs(45), 400)
                    .map_err(|e| format!("kill_mob mob2: {e}"))?;
                c2.pump(Duration::from_millis(300));
                let (c1_exp2, c1_sp2) = read_char_exp_sp_ro(&db_path, CHAR_1)?;
                let (c2_exp2, c2_sp2) = read_char_exp_sp_ro(&db_path, CHAR_2)?;
                if c1_exp2 <= c1_exp1 || c1_sp2 <= c1_sp1 || c2_exp2 != c2_exp1 || c2_sp2 != c2_sp1 {
                    return Err(format!(
                        "out-of-range party kill leaked EXP/SP (dist={mob2_dist:.0}): c1 exp={c1_exp1}->{c1_exp2} sp={c1_sp1}->{c1_sp2}, c2 exp={c2_exp1}->{c2_exp2} sp={c2_sp1}->{c2_sp2}"
                    ));
                }
                // Verify PartySpelled (0xee) via real admin-full-buff bypass + confirmed AbnormalStatusUpdate (0x7f) on c1.
                // Explicitly co-locate BOTH c1 and c2 at GIRAN_RENDEZVOUS (avoiding stale pre-combat c1.actor_loc() after MoveToLocation).
                let c1_id = c1.actor_id().ok_or_else(|| "missing c1 actor_id".to_string())?;
                teleport_and_appear(&mut c1, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, timeout)
                    .map_err(|e| format!("tp c1 to giran: {e}"))?;
                teleport_and_appear(&mut c2, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, timeout)
                    .map_err(|e| format!("tp c2 to giran: {e}"))?;
                let seq_abn = c1.next_seq();
                let seq_spelled = c2.next_seq();
                c1.bypass("admin-full-buff")?;
                let abn_pkt = c1
                    .wait_packet(seq_abn, Duration::from_secs(3), |p| p.opcode == Some(0x7f))
                    .map_err(|e| format!("admin-full-buff did not emit AbnormalStatusUpdate (0x7f) on c1: {e}"))?;
                let abn_entries = decode_abnormal_status_entries(&abn_pkt.body)
                    .map_err(|e| format!("decode c1 AbnormalStatusUpdate (0x7f): {e:?}"))?;
                if abn_entries.is_empty() {
                    return Err("admin-full-buff applied 0 effects on c1".to_string());
                }
                let abn_by_skill: std::collections::HashMap<i32, i16> = abn_entries
                    .iter()
                    .map(|&(sid, lv, _)| (sid, lv))
                    .collect();
                let seq_self_spelled = seq_abn;
                c1.pump(Duration::from_millis(200));
                c2.pump(Duration::from_millis(500));
                let matched_party_spelled = c2
                    .packets_from(seq_spelled)
                    .filter_map(|p| decode_party_spelled(&p.body).ok())
                    .find(|ps| {
                        ps.summon == 0
                            && ps.object_id == c1_id
                            && ps.entries.iter().any(|&(sid, lv, dur)| {
                                dur > 0 && abn_by_skill.get(&sid) == Some(&lv)
                            })
                    });
                let saw_party_spelled = matched_party_spelled.is_some();
                let self_got_party_spelled = c1.packets_from(seq_self_spelled).any(|p| {
                    decode_party_spelled(&p.body)
                        .is_ok_and(|ps| ps.summon == 0 && ps.object_id == c1_id)
                });
                if self_got_party_spelled {
                    return Err("PartySpelled (0xee) was echoed back to caster c1 for itself".to_string());
                }
                let seq_dis1 = c1.next_seq();
                let seq_dis2 = c2.next_seq();
                c1.request_dismiss_party()?;
                c1.wait_packet(seq_dis1, Duration::from_secs(3), |p| p.opcode == Some(0x50))
                    .map_err(|e| format!("wait c1 PartySmallWindowDeleteAll (0x50): {e}"))?;
                c2.wait_packet(seq_dis2, Duration::from_secs(3), |p| p.opcode == Some(0x50))
                    .map_err(|e| format!("wait c2 PartySmallWindowDeleteAll (0x50): {e}"))?;
                // Negative control: after party dismissal, refreshing buffs on c1 must NOT send PartySpelled (0xee) to c2.
                let seq_abn_after = c1.next_seq();
                let seq_spelled_after = c2.next_seq();
                c1.bypass("admin-full-buff")?;
                c1.wait_packet(seq_abn_after, Duration::from_secs(3), |p| p.opcode == Some(0x7f))
                    .map_err(|e| format!("post-dismiss admin-full-buff did not emit 0x7f on c1: {e}"))?;
                c2.pump(Duration::from_millis(400));
                let leaked_after_dismiss = c2.packets_from(seq_spelled_after).any(|p| {
                    decode_party_spelled(&p.body)
                        .is_ok_and(|ps| ps.summon == 0 && ps.object_id == c1_id)
                });
                if leaked_after_dismiss {
                    return Err("PartySpelled (0xee) leaked to former party member c2 after dismiss".to_string());
                }
                Ok((
                    format!(
                        "party vecs(mem={mem_n} scope={scope_n}); dist=1; in-range EXP/SP c1=({c1_exp0}->{c1_exp1},{c1_sp0}->{c1_sp1}) c2=({c2_exp0}->{c2_exp1},{c2_sp0}->{c2_sp1}); out-of-range(dist={mob2_dist:.0}) c2=({c2_exp1}->{c2_exp2},{c2_sp1}->{c2_sp2}); c1_buffs={}; party_spelled_0xee={saw_party_spelled}; self_echo=false; post_dismiss_leak=false",
                        abn_entries.len()
                    ),
                    saw_party_spelled,
                ))
            })();
            match pscope_res {
                Ok((msg, saw_spelled)) => {
                    ctx.pass_with_rule(
                        "clans_economy_endgame::party_reward_scope",
                        GROUP_CLAN,
                        "party.reward_scope",
                        msg.clone(),
                    );
                    if saw_spelled {
                        ctx.pass_with_rule(
                            "clans_economy_endgame::party_lifecycle",
                            GROUP_CLAN,
                            "party.membership_invariants",
                            msg,
                        );
                    } else {
                        ctx.fail(
                            "clans_economy_endgame::party_lifecycle",
                            GROUP_CLAN,
                            Some("TON14/L2Solo#298"),
                            Some("party.membership_invariants"),
                            "admin-full-buff landed on c1, but PartySpelled (0xee) was not emitted to party member c2",
                            Some(msg),
                        );
                    }
                }
                Err(err) => {
                    // Best-effort dismiss so party state does not leak into later checks.
                    let _ = c1.request_dismiss_party();
                    c1.pump(Duration::from_millis(150));
                    c2.pump(Duration::from_millis(150));
                    ctx.fail(
                        "clans_economy_endgame::party_reward_scope",
                        GROUP_CLAN,
                        Some("TON14/L2Solo#298"),
                        Some("party.reward_scope"),
                        "Party reward scope vector or live EXP/SP split check failed",
                        Some(err.clone()),
                    );
                    ctx.fail(
                        "clans_economy_endgame::party_lifecycle",
                        GROUP_CLAN,
                        Some("TON14/L2Solo#298"),
                        Some("party.membership_invariants"),
                        "Party lifecycle vector or live PartySmallWindowAll/PartySpelled check failed",
                        Some(err),
                    );
                }
            }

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
            let tp_res = teleport_and_appear(&mut c1, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, timeout)
                .and_then(|_| teleport_and_appear(&mut c2, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, timeout));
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
                    drain_trailing_packets(&mut c1);
                    let seq_self = c1.next_seq();
                    let self_neg_ok = c1
                        .trade_request(id1)
                        .and_then(|()| c1.wait_packet(seq_self, Duration::from_secs(3), |p| p.opcode == Some(0x25)).map(|_| ()))
                        .is_ok();
                    let self_no_open = !c1.packets_from(seq_self).any(|p| p.opcode == Some(0x1e) || p.opcode == Some(0x5e));
                    // Positive control on the same fixture: real request -> accept -> TradeStart -> clean cancel.
                    let self_pos_res: Result<(), String> = (|| {
                        let seq_p_req = c2.next_seq();
                        c1.trade_request(id2)?;
                        let req = decode_send_trade_request(
                            &c2.wait_packet(seq_p_req, Duration::from_secs(3), |p| p.opcode == Some(0x5e))?.body,
                        )
                        .map_err(|e| format!("decode 0x5e: {e:?}"))?;
                        if req.sender_id != id1 {
                            return Err(format!("sender_id {} != {id1}", req.sender_id));
                        }
                        let seq_s1 = c1.next_seq();
                        let seq_s2 = c2.next_seq();
                        c2.answer_trade_request(1)?;
                        c1.wait_packet(seq_s1, Duration::from_secs(3), |p| p.opcode == Some(0x1e))?;
                        c2.wait_packet(seq_s2, Duration::from_secs(3), |p| p.opcode == Some(0x1e))?;
                        let seq_d1 = c1.next_seq();
                        let seq_d2 = c2.next_seq();
                        c1.trade_done(0)?;
                        c1.wait_packet(seq_d1, Duration::from_secs(3), |p| p.opcode == Some(0x22))?;
                        c2.wait_packet(seq_d2, Duration::from_secs(3), |p| p.opcode == Some(0x22))?;
                        Ok(())
                    })();
                    if self_neg_ok && self_no_open && self_pos_res.is_ok() {
                        ctx.pass(
                            "clans_economy_endgame::trade_self_rejected",
                            GROUP_ECON,
                            "Self-trade returned ActionFailed (0x25) paired with live positive trade-open control",
                        );
                    } else {
                        ctx.fail(
                            "clans_economy_endgame::trade_self_rejected",
                            GROUP_ECON,
                            None,
                            None,
                            "Self-trade refusal or positive trade-open control failed",
                            Some(format!("neg_ok={self_neg_ok} no_open={self_no_open} pos={self_pos_res:?}")),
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
                            // Follow-up re-request + accept confirms declining cleanly unlocked both players' trade state.
                            let followup_res: Result<(), String> = (|| {
                                let done = dec_res?;
                                if done.result != 0 {
                                    return Err(format!("expected TradeDone(0), got {}", done.result));
                                }
                                let seq_req2 = c2.next_seq();
                                c1.trade_request(id2)?;
                                c2.wait_packet(seq_req2, Duration::from_secs(3), |p| p.opcode == Some(0x5e))?;
                                let seq_s1 = c1.next_seq();
                                let seq_s2 = c2.next_seq();
                                c2.answer_trade_request(1)?;
                                c1.wait_packet(seq_s1, Duration::from_secs(3), |p| p.opcode == Some(0x1e))?;
                                c2.wait_packet(seq_s2, Duration::from_secs(3), |p| p.opcode == Some(0x1e))?;
                                let seq_d1 = c1.next_seq();
                                let seq_d2 = c2.next_seq();
                                c1.trade_done(0)?;
                                c1.wait_packet(seq_d1, Duration::from_secs(3), |p| p.opcode == Some(0x22))?;
                                c2.wait_packet(seq_d2, Duration::from_secs(3), |p| p.opcode == Some(0x22))?;
                                Ok(())
                            })();
                            match followup_res {
                                Ok(()) => {
                                    ctx.pass(
                                        "clans_economy_endgame::trade_request_decline",
                                        GROUP_ECON,
                                        "Trade request (0x5e) + decline -> TradeDone(0) + follow-up accept unlocked cleanly",
                                    );
                                }
                                Err(err) => {
                                    ctx.fail(
                                        "clans_economy_endgame::trade_request_decline",
                                        GROUP_ECON,
                                        None,
                                        None,
                                        "Trade decline or follow-up re-request/accept failed",
                                        Some(err),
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

            let mut c1_slot = Some(c1);
            let mut c2_slot = Some(c2);
            match run_p2p_trade_commit_cancel(game_port, &mut c1_slot, &mut c2_slot, &db_path, timeout) {
                Ok(msg) => ctx.pass(
                    "clans_economy_endgame::p2p_trade_commit_cancel",
                    GROUP_ECON,
                    msg,
                ),
                Err(err) => ctx.fail(
                    "clans_economy_endgame::p2p_trade_commit_cancel",
                    GROUP_ECON,
                    Some("TON14/L2Solo#492"),
                    None,
                    "P2P trade commit/cancel/race/relog check failed",
                    Some(err),
                ),
            }
            let (Some(mut c1), Some(mut c2)) = (c1_slot.take(), c2_slot.take()) else {
                aborted_check = Some("clans_economy_endgame::p2p_trade_commit_cancel");
                if let Some(mut c) = c1_slot.take() {
                    c.logout_graceful(Duration::from_secs(2));
                }
                if let Some(mut c) = c2_slot.take() {
                    c.logout_graceful(Duration::from_secs(2));
                }
                break 'session;
            };

            // Replaced gap: ground_drop_lifecycle (drop-instances.json + negative control + live 2-client drop debit / pickup race / conservation)
            let drop_lc_res: Result<String, String> = (|| {
                let vec_n = audit_drop_instance_vectors(&vectors_dir)?;
                admin_shop_buy(&mut c1, "supply-soulshots", Some(SOULSHOT_NG_ID), 2, timeout)?;
                let shot_oid = query_item_obj_id_ro(&db_path, CHAR_1, SOULSHOT_NG_ID)?;
                let total_before = query_item_amount_ro(&db_path, CHAR_1, SOULSHOT_NG_ID)?
                    + query_item_amount_ro(&db_path, CHAR_2, SOULSHOT_NG_ID)?;
                let (drop_x, drop_y, drop_z) = c1.actor_loc();
                // Negative control: dropping an invalid object ID must not spawn a ground item or mutate totals.
                let seq_bad = c1.next_seq();
                c1.drop_item(0x7fff_1234, 1, drop_x, drop_y, drop_z)?;
                c1.pump(Duration::from_millis(200));
                if c1.packets_from(seq_bad).any(|p| p.opcode == Some(0x0b)) {
                    return Err("invalid object ID drop unexpectedly emitted SpawnItem (0x0b)".to_string());
                }
                let total_after_bad = query_item_amount_ro(&db_path, CHAR_1, SOULSHOT_NG_ID)?
                    + query_item_amount_ro(&db_path, CHAR_2, SOULSHOT_NG_ID)?;
                if total_after_bad != total_before {
                    return Err(format!(
                        "invalid drop mutated Soulshot NG total: {total_before} -> {total_after_bad}"
                    ));
                }
                let seq_c1 = c1.next_seq();
                let seq_c2 = c2.next_seq();
                c1.drop_item(shot_oid, 1, drop_x, drop_y, drop_z)?;
                let sp1 = decode_spawn_item(
                    &c1.wait_packet(seq_c1, timeout, |p| {
                        decode_spawn_item(&p.body).is_ok_and(|s| s.item_id == SOULSHOT_NG_ID)
                    })?.body,
                )
                .map_err(|e| format!("decode c1 SpawnItem (0x0b): {e:?}"))?;
                let sp2 = decode_spawn_item(
                    &c2.wait_packet(seq_c2, timeout, |p| {
                        decode_spawn_item(&p.body).is_ok_and(|s| s.item_id == SOULSHOT_NG_ID)
                    })?.body,
                )
                .map_err(|e| format!("decode c2 SpawnItem (0x0b): {e:?}"))?;
                if sp1.object_id != sp2.object_id || sp1.amount != 1 {
                    return Err(format!("SpawnItem mismatch: c1={sp1:?} c2={sp2:?}"));
                }
                // Verify real SQLite debit immediately after SpawnItem (0x0b), BEFORE pickup.
                let total_after_drop = query_item_amount_ro(&db_path, CHAR_1, SOULSHOT_NG_ID)?
                    + query_item_amount_ro(&db_path, CHAR_2, SOULSHOT_NG_ID)?;
                if total_after_drop != total_before - 1 {
                    return Err(format!(
                        "drop did not debit inventory in SQLite before pickup: before={total_before} after_drop={total_after_drop}"
                    ));
                }
                let seq_del_c1 = c1.next_seq();
                let seq_del_c2 = c2.next_seq();
                c1.action(sp1.object_id, sp1.x, sp1.y, sp1.z, false)?;
                c2.action(sp1.object_id, sp1.x, sp1.y, sp1.z, false)?;
                c1.wait_packet(seq_del_c1, timeout, |p| {
                    p.opcode == Some(0x12) && decode_delete_object_id(&p.body).ok() == Some(sp1.object_id)
                })?;
                c2.wait_packet(seq_del_c2, timeout, |p| {
                    p.opcode == Some(0x12) && decode_delete_object_id(&p.body).ok() == Some(sp1.object_id)
                })?;
                c1.pump(Duration::from_millis(200));
                c2.pump(Duration::from_millis(200));
                let c1_after = query_item_amount_ro(&db_path, CHAR_1, SOULSHOT_NG_ID)?;
                let c2_after = query_item_amount_ro(&db_path, CHAR_2, SOULSHOT_NG_ID)?;
                if c1_after + c2_after != total_before {
                    return Err(format!(
                        "item conservation violated on ground pickup race: before={total_before} after={} (c1={c1_after} c2={c2_after})",
                        c1_after + c2_after
                    ));
                }
                Ok(format!(
                    "drop_vecs={vec_n}; invalid drop rejected; SpawnItem(0x0b) obj={} debited SQLite ({total_before}->{total_after_drop}), DeleteObject(0x12) seen by both, conserved ({total_before} -> {c1_after}+{c2_after})",
                    sp1.object_id
                ))
            })();
            match drop_lc_res {
                Ok(msg) => ctx.pass_with_rule(
                    "clans_economy_endgame::ground_drop_lifecycle",
                    GROUP_ECON,
                    "drop.ground_scatter_and_instances",
                    msg,
                ),
                Err(err) => ctx.fail(
                    "clans_economy_endgame::ground_drop_lifecycle",
                    GROUP_ECON,
                    Some("TON14/L2Solo#485"),
                    Some("drop.ground_scatter_and_instances"),
                    "Ground item drop/pickup race or vector audit failed",
                    Some(err),
                ),
            }

            // Replaced gap: shop_castle_tax (pure-core tax vectors + ALL Helvetia LIST_54/55 entries + live overridden-item buy + ownerless negative controls; positive >0% tax runs on an isolated harness after shared shutdown)
            let tax_res: Result<String, String> = (|| {
                let vec_n = audit_shop_tax_vectors(&vectors_dir)?;
                admin_give_adena(&mut c1, CHAR_1, 10_000, timeout)?;
                let adena_before = query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)?;
                let _html = talk_to_template_at(
                    &mut c1,
                    GIRAN_GROCERY_HELVETIA_ID,
                    GIRAN_GROCERY_SPOT.0,
                    GIRAN_GROCERY_SPOT.1,
                    GIRAN_GROCERY_SPOT.2,
                    timeout,
                )?;
                let seq_list = c1.next_seq();
                c1.bypass("buy-shop npc")?;
                let list_pkt = c1.wait_packet(seq_list, timeout, |p| p.opcode == Some(0x11))?;
                let (list_id, entries) = decode_purchase_list_entries(&list_pkt.body)?;
                if entries.is_empty() {
                    return Err("Helvetia PurchaseList (0x11) returned 0 entries".to_string());
                }
                let snap_doc = read_json_file(
                    &config
                        .repo_root
                        .join("verification")
                        .join("c4")
                        .join("data-audit")
                        .join("c4-full-item-snapshot.json"),
                )?;
                let snap_items = snap_doc
                    .get("items")
                    .and_then(Value::as_array)
                    .ok_or_else(|| "c4-full-item-snapshot.json missing items[]".to_string())?;
                let mut snap_prices: HashMap<i32, f64> = HashMap::with_capacity(snap_items.len());
                for (idx, r) in snap_items.iter().enumerate() {
                    let id_i64 = r
                        .get("id")
                        .and_then(Value::as_i64)
                        .ok_or_else(|| format!("c4-full-item-snapshot.json items[{idx}] missing integer id"))?;
                    let id = i32::try_from(id_i64)
                        .map_err(|_| format!("c4-full-item-snapshot.json items[{idx}] id out of i32: {id_i64}"))?;
                    match r.get("price") {
                        Some(Value::Null) | None => {}
                        Some(pv) => {
                            let p = pv.as_f64().ok_or_else(|| {
                                format!("c4-full-item-snapshot.json items[{idx}] id={id} non-numeric price: {pv}")
                            })?;
                            snap_prices.insert(id, p);
                        }
                    }
                }
                let raw_list: HashMap<i32, Option<f64>> = fetch_for_npc(GIRAN_GROCERY_HELVETIA_ID)
                    .into_iter()
                    .map(|e| (e.self_id, e.base_price))
                    .collect();
                if raw_list.is_empty() {
                    return Err(format!(
                        "l2_items_core::npc_shop_buy_lists::fetch_for_npc({GIRAN_GROCERY_HELVETIA_ID}) returned empty"
                    ));
                }
                let mut seen_ids: HashSet<i32> = HashSet::with_capacity(entries.len());
                let mut duplicate_ids = Vec::new();
                let mut overridden_choice: Option<(i32, i64, f64, f64)> = None;
                let mut price_mismatches = Vec::new();
                for &(item_id, unit_price) in &entries {
                    if !seen_ids.insert(item_id) {
                        duplicate_ids.push(item_id);
                        continue;
                    }
                    let Some(&entry_base) = raw_list.get(&item_id) else {
                        price_mismatches.push(format!("{item_id}:missing_in_raw_list"));
                        continue;
                    };
                    let snap_base = *snap_prices.get(&item_id).ok_or_else(|| {
                        format!("Helvetia item {item_id} missing price in c4-full-item-snapshot.json")
                    })?;
                    let resolved_base = resolve_shop_base_price(entry_base, snap_base);
                    let expected_un_taxed = scale_npc_price(resolved_base);
                    if unit_price != expected_un_taxed {
                        price_mismatches.push(format!(
                            "{item_id}:got={unit_price}!=exp={expected_un_taxed}(raw={entry_base:?},snap={snap_base})"
                        ));
                    }
                    if overridden_choice.is_none()
                        && unit_price > 0
                        && unit_price <= adena_before
                        && entry_base.is_some_and(|eb| (eb - snap_base).abs() > f64::EPSILON)
                    {
                        overridden_choice = Some((item_id, unit_price, entry_base.unwrap_or(0.0), snap_base));
                    }
                }
                if !duplicate_ids.is_empty() || seen_ids.len() != raw_list.len() {
                    return Err(format!(
                        "Helvetia ({GIRAN_GROCERY_HELVETIA_ID}) buy-list completeness mismatch: returned={} unique={} expected_raw={} duplicates={duplicate_ids:?}",
                        entries.len(),
                        seen_ids.len(),
                        raw_list.len()
                    ));
                }
                if !price_mismatches.is_empty() {
                    return Err(format!(
                        "Helvetia ({GIRAN_GROCERY_HELVETIA_ID}) ownerless 0%-tax price drift across {} entries: {:?}",
                        entries.len(),
                        &price_mismatches[..price_mismatches.len().min(8)]
                    ));
                }
                let tax_syms = ["shop_tax_quote", "purchase_charge", "distribute_tax", "quote_changed"];
                let tax_wired = layer1_server_uses_crate_symbols(&config.repo_root, "l2_siege_core", &tax_syms)?;
                if tax_wired.len() != tax_syms.len() {
                    return Err(format!(
                        "Layer-1 server missing l2_siege_core tax kernels: wired={tax_wired:?} expected={tax_syms:?}"
                    ));
                }
                let (item_id, unit_price, raw_base, snap_base) = overridden_choice.ok_or_else(|| {
                    format!(
                        "no affordable LIST_54-overridden item found in Helvetia buy list (entries={})",
                        entries.len()
                    )
                })?;
                let qty_before = query_item_amount_ro(&db_path, CHAR_1, item_id)?;
                let seq_buy = c1.next_seq();
                send_purchase(&mut c1, list_id, item_id, 1)?;
                c1.wait_packet(seq_buy, timeout, |p| p.opcode == Some(0x1b))?;
                let adena_after = query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)?;
                let qty_after = query_item_amount_ro(&db_path, CHAR_1, item_id)?;
                let delta = adena_before - adena_after;
                if delta != unit_price || qty_after - qty_before != 1 {
                    return Err(format!(
                        "Helvetia overridden buy mismatch item={item_id}: delta={delta} expected={unit_price} qty={qty_before}->{qty_after}"
                    ));
                }
                // Ownerless negative controls: wrong list_id and bogus item_id must return 0x25 with zero mutation.
                let seq_bad_list = c1.next_seq();
                send_purchase(&mut c1, list_id + 1, item_id, 1)?;
                c1.wait_packet(seq_bad_list, timeout, |p| p.opcode == Some(0x25))
                    .map_err(|e| format!("Helvetia wrong list_id not rejected 0x25: {e}"))?;
                let seq_bad_item = c1.next_seq();
                send_purchase(&mut c1, list_id, 999_999, 1)?;
                c1.wait_packet(seq_bad_item, timeout, |p| p.opcode == Some(0x25))
                    .map_err(|e| format!("Helvetia bogus item 999999 not rejected 0x25: {e}"))?;
                let (own0, _, tr0, inc0) = read_castle_finance_ro_local(&db_path, 3)?;
                if query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)? != adena_after
                    || query_item_amount_ro(&db_path, CHAR_1, item_id)? != qty_after
                    || own0.is_some()
                    || tr0 != 0
                    || inc0 != 0
                {
                    return Err(format!(
                        "Helvetia ownerless negative control mutated state: own={own0:?} tr={tr0} inc={inc0}"
                    ));
                }
                Ok(format!(
                    "shop_tax_vecs={vec_n}; verified all {} Helvetia ({GIRAN_GROCERY_HELVETIA_ID}) entries vs resolve_shop_base_price (0% ownerless tax); bought overridden item={item_id} raw_base={raw_base} (snap={snap_base}) charged={delta} qty={qty_before}->{qty_after}; wrong list_id & bogus item rejected 0x25",
                    entries.len()
                ))
            })();
            deferred_shop_tax_ownerless_outer = Some(tax_res);

            // Replaced gap: manor_order_and_trade (pure-core manor vectors + live Goddard Manor Manager 8402 state & negative controls)
            let manor_res: Result<String, String> = (|| {
                let vec_n = audit_manor_vectors(&vectors_dir)?;
                let html = talk_to_template_at(
                    &mut c1,
                    GODDARD_MANOR_MANAGER_ID,
                    GODDARD_MANOR_SPOT.0,
                    GODDARD_MANOR_SPOT.1,
                    GODDARD_MANOR_SPOT.2,
                    timeout,
                )?;
                if !html.contains("Manor Manager")
                    || !html.contains("manor seed_info")
                    || !html.contains("manor crop_info")
                    || html.contains("manor configure")
                {
                    return Err(format!(
                        "unexpected Manor Manager main HTML for non-lord: {}",
                        truncate_chars(&html, 180)
                    ));
                }
                let goddard_castle_id = 7i64;
                let prod_rows = count_manor_rows_ro(&db_path, "castle_manor_production", goddard_castle_id)?;
                let proc_rows = count_manor_rows_ro(&db_path, "castle_manor_procure", goddard_castle_id)?;
                let seq_seed = c1.next_seq();
                c1.bypass("manor seed_info")?;
                let seed_pkt = c1.wait_packet(seq_seed, timeout, |p| p.opcode == Some(0x0f))?;
                let seed_html = decode_npc_html_message(&seed_pkt.body)
                    .map_err(|e| format!("decode manor seed_info HTML: {e:?}"))?
                    .html;
                let seed_ok = if prod_rows == 0 {
                    seed_html.contains("Goddard Seeds")
                        && seed_html.contains("No seeds are currently offered.")
                } else {
                    seed_html.contains("Goddard Seeds") && seed_html.contains("manor buy_seed")
                };
                if !seed_ok {
                    return Err(format!(
                        "manor seed_info HTML disagrees with DB (prod_rows={prod_rows}): {}",
                        truncate_chars(&seed_html, 180)
                    ));
                }
                let seq_crop = c1.next_seq();
                c1.bypass("manor crop_info")?;
                let crop_pkt = c1.wait_packet(seq_crop, timeout, |p| p.opcode == Some(0x0f))?;
                let crop_html = decode_npc_html_message(&crop_pkt.body)
                    .map_err(|e| format!("decode manor crop_info HTML: {e:?}"))?
                    .html;
                let crop_ok = if proc_rows == 0 {
                    crop_html.contains("Goddard Crops")
                        && crop_html.contains("No crops are currently procured.")
                } else {
                    crop_html.contains("Goddard Crops") && crop_html.contains("manor sell_crop")
                };
                if !crop_ok {
                    return Err(format!(
                        "manor crop_info HTML disagrees with DB (proc_rows={proc_rows}): {}",
                        truncate_chars(&crop_html, 180)
                    ));
                }
                let adena_before = query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)?;
                let seq_bad_buy = c1.next_seq();
                c1.bypass("manor buy_seed 999999 1")?;
                let bad_buy_pkt = c1.wait_packet(seq_bad_buy, timeout, |p| p.opcode == Some(0x0f))?;
                let bad_buy_html = decode_npc_html_message(&bad_buy_pkt.body)
                    .map_err(|e| format!("decode manor buy_seed refusal HTML: {e:?}"))?
                    .html;
                if !bad_buy_html.contains("This castle does not offer that seed.") {
                    return Err(format!(
                        "unexpected manor buy_seed unoffered refusal HTML: {}",
                        truncate_chars(&bad_buy_html, 180)
                    ));
                }
                let adena_after = query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)?;
                if adena_after != adena_before {
                    return Err(format!(
                        "rejected manor buy_seed altered Adena: {adena_before} -> {adena_after}"
                    ));
                }
                let seq_approve = c1.next_seq();
                c1.bypass("manor approve")?;
                let approve_pkt = c1.wait_packet(seq_approve, timeout, |p| p.opcode == Some(0x0f))?;
                let approve_html = decode_npc_html_message(&approve_pkt.body)
                    .map_err(|e| format!("decode manor approve refusal HTML: {e:?}"))?
                    .html;
                if !approve_html.contains("Only the castle lord can approve the manor.") {
                    return Err(format!(
                        "unexpected non-lord manor approve HTML: {}",
                        truncate_chars(&approve_html, 180)
                    ));
                }
                let manor_syms = [
                    "evaluate_manor_trade",
                    "evaluate_manor_tick",
                    "evaluate_manor_reserve",
                    "evaluate_manor_settlement",
                    "evaluate_manor_turnover",
                ];
                let manor_wired = layer1_server_uses_crate_symbols(&config.repo_root, "l2_siege_core", &manor_syms)?;
                if manor_wired.len() != manor_syms.len() {
                    return Err(format!(
                        "Layer-1 server missing l2_siege_core manor kernels: wired={manor_wired:?} expected={manor_syms:?}"
                    ));
                }
                Ok(format!(
                    "manor_vecs={vec_n}; wired={}/{} kernels; Goddard Manor Manager ({GODDARD_MANOR_MANAGER_ID}) prod_rows={prod_rows} proc_rows={proc_rows} empty state corroborated, buy_seed 999999 rejected (0 Adena debit), non-lord approve rejected",
                    manor_wired.len(),
                    manor_syms.len()
                ))
            })();
            match manor_res {
                Ok(msg) => ctx.pass_with_rule(
                    "clans_economy_endgame::manor_order_and_trade",
                    GROUP_ECON,
                    "manor.order_and_trade",
                    msg,
                ),
                Err(err) => ctx.fail(
                    "clans_economy_endgame::manor_order_and_trade",
                    GROUP_ECON,
                    None,
                    Some("manor.order_and_trade"),
                    "Manor vector audit or live Manor Manager dialog failed",
                    Some(err),
                ),
            }

            // Replaced gap: recipe_catalog_audit (c4-full-recipe-snapshot.json + live non-crafter 0xac/0xae/0xaf negative controls)
            let recipe_res: Result<String, String> = (|| {
                let snap_msg = audit_recipe_snapshot(config)?;
                let (lvl_before, mp_before, _) = read_char_level_mp_ro(&db_path, CHAR_1)?;
                if lvl_before >= 5 {
                    return Err(format!("setup drift: expected non-crafter level < 5, got {lvl_before}"));
                }
                let rec_rows_before = count_char_recipes_ro(&db_path, CHAR_1)?;
                // Drain trailing companion ActionFailed(0x25) emitted by send_npc_html in preceding manor_order_and_trade.
                for (book_type, label) in [(0, "dwarven"), (1, "common")] {
                    drain_trailing_packets(&mut c1);
                    let seq = c1.next_seq();
                    c1.recipe_book_open(book_type)?;
                    c1.wait_packet(seq, Duration::from_secs(3), |p| p.opcode == Some(0x25))
                        .map_err(|e| format!("non-crafter RecipeBookOpen(0xac,{book_type} {label}) expected ActionFailed(0x25): {e}"))?;
                    c1.pump(Duration::from_millis(120));
                    if c1.packets_from(seq).any(|p| p.opcode == Some(0xd6)) {
                        return Err(format!("non-crafter RecipeBookOpen(0xac,{book_type} {label}) unexpectedly emitted 0xd6"));
                    }
                }
                for (rid, label) in [(1, "valid unlearned #1"), (999_999, "unknown #999999")] {
                    drain_trailing_packets(&mut c1);
                    let seq_i = c1.next_seq();
                    send_recipe_item_make_info(&mut c1, rid)?;
                    c1.wait_packet(seq_i, Duration::from_secs(3), |p| p.opcode == Some(0x25))
                        .map_err(|e| format!("non-crafter RecipeItemMakeInfo(0xae,{label}) expected ActionFailed(0x25): {e}"))?;
                    c1.pump(Duration::from_millis(120));
                    if c1.packets_from(seq_i).any(|p| p.opcode == Some(0xd7)) {
                        return Err(format!("non-crafter RecipeItemMakeInfo(0xae,{label}) unexpectedly emitted 0xd7"));
                    }
                    drain_trailing_packets(&mut c1);
                    let seq_m = c1.next_seq();
                    send_recipe_item_make_self(&mut c1, rid)?;
                    c1.wait_packet(seq_m, Duration::from_secs(3), |p| p.opcode == Some(0x25))
                        .map_err(|e| format!("non-crafter RecipeItemMakeSelf(0xaf,{label}) expected ActionFailed(0x25): {e}"))?;
                    c1.pump(Duration::from_millis(120));
                    if c1.packets_from(seq_m).any(|p| p.opcode == Some(0xd7)) {
                        return Err(format!("non-crafter RecipeItemMakeSelf(0xaf,{label}) unexpectedly emitted 0xd7"));
                    }
                }
                let (_, mp_after, _) = read_char_level_mp_ro(&db_path, CHAR_1)?;
                let rec_rows_after = count_char_recipes_ro(&db_path, CHAR_1)?;
                if rec_rows_before != 0 || rec_rows_after != 0 || (mp_after - mp_before).abs() > 1e-6 {
                    return Err(format!(
                        "non-crafter negative controls mutated state: recipes {rec_rows_before}->{rec_rows_after} mp {mp_before}->{mp_after}"
                    ));
                }
                Ok(format!(
                    "{snap_msg}; non-crafter (lv={lvl_before}) 0xac(0/1), 0xae(1/999999), and 0xaf(1/999999) returned exact ActionFailed(0x25) with 0xd6/0xd7 absent and DB unchanged"
                ))
            })();
            match recipe_res {
                Ok(msg) => ctx.pass_with_rule(
                    "clans_economy_endgame::recipe_catalog_audit",
                    GROUP_ECON,
                    "quest.recipe_field_contract",
                    msg,
                ),
                Err(err) => ctx.fail(
                    "clans_economy_endgame::recipe_catalog_audit",
                    GROUP_ECON,
                    None,
                    Some("quest.recipe_field_contract"),
                    "Recipe snapshot audit or live RecipeBookOpen probe failed",
                    Some(err),
                ),
            }

            // Group 6: Warehouse negative (far-away deposit -> exact ActionFailed 0x25, no 0x41) + positive roundtrip
            // + multi-line deposit/withdraw/30-Adena fee/relog/double-withdraw race.
            let _ = admin_shop_buy(&mut c1, "supply-soulshots", Some(SOULSHOT_NG_ID), 2, timeout);
            let _ = admin_give_adena(&mut c1, CHAR_1, 500, timeout);
            drain_trailing_packets(&mut c1);
            let seq_wh_neg = c1.next_seq();
            let wh_neg_res = c1
                .bypass("warehouse deposit")
                .and_then(|()| c1.wait_packet(seq_wh_neg, Duration::from_secs(3), |p| p.opcode == Some(0x25)).map(|_| ()));
            let wh_neg_opened = c1
                .packets_from(seq_wh_neg)
                .any(|p| p.opcode == Some(0x41));

            let wh_pos_res: Result<String, String> = (|| {
                let html = talk_to_template_at(
                    &mut c1,
                    WAREHOUSE_WILFORD_ID,
                    WAREHOUSE_SPOT.0,
                    WAREHOUSE_SPOT.1,
                    WAREHOUSE_SPOT.2,
                    timeout,
                )?;
                if !html.to_ascii_lowercase().contains("warehouse") {
                    return Err(format!("unexpected Wilford HTML: {}", truncate_chars(&html, 120)));
                }
                let seq_open = c1.next_seq();
                c1.bypass("warehouse deposit")?;
                let dep_pkt = c1.wait_packet(seq_open, timeout, |p| p.opcode == Some(0x41))?;
                let dep_list = decode_warehouse_list(&dep_pkt.body, 0x41)
                    .map_err(|e| format!("decode WareHouseDepositList (0x41): {e:?}"))?;
                let shot_oid = query_unequipped_item_obj_id_ro(&db_path, CHAR_1, SOULSHOT_NG_ID)?;
                if dep_list.wh_type != 1 || !dep_list.items.iter().any(|it| it.object_id == shot_oid && it.item_id == SOULSHOT_NG_ID) {
                    return Err(format!("0x41 header/items mismatch: wh_type={} shot_oid={shot_oid}", dep_list.wh_type));
                }
                let adena0 = query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)?;
                let shots0 = query_item_amount_ro(&db_path, CHAR_1, SOULSHOT_NG_ID)?;
                let wh0 = query_account_wh_item_sum_ro(&db_path, ACCOUNT_1, SOULSHOT_NG_ID)?;
                drain_trailing_packets(&mut c1);
                let seq_dep = c1.next_seq();
                c1.warehouse_deposit_items(&[(shot_oid, 1)])?;
                c1.wait_packet(seq_dep, timeout, |p| p.opcode == Some(0x1b))?;
                let adena1 = query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)?;
                let shots1 = query_item_amount_ro(&db_path, CHAR_1, SOULSHOT_NG_ID)?;
                let wh1 = query_account_wh_item_sum_ro(&db_path, ACCOUNT_1, SOULSHOT_NG_ID)?;
                if adena0 - adena1 != 30 || shots0 - shots1 != 1 || wh1 - wh0 != 1 {
                    return Err(format!(
                        "warehouse_open_positive deposit delta mismatch: adena {adena0}->{adena1} shots {shots0}->{shots1} wh {wh0}->{wh1}"
                    ));
                }
                let seq_wd_open = c1.next_seq();
                c1.bypass("warehouse withdraw")?;
                let wd_pkt = c1.wait_packet(seq_wd_open, timeout, |p| p.opcode == Some(0x42))?;
                let wd_list = decode_warehouse_list(&wd_pkt.body, 0x42)
                    .map_err(|e| format!("decode WareHouseWithdrawalList (0x42): {e:?}"))?;
                let wh_shot = wd_list
                    .items
                    .iter()
                    .find(|it| it.item_id == SOULSHOT_NG_ID && it.amount >= 1)
                    .ok_or_else(|| format!("0x42 missing deposited Soulshot: {:?}", wd_list.items))?;
                if wd_list.wh_type != 1 {
                    return Err(format!("0x42 unexpected wh_type={}", wd_list.wh_type));
                }
                let seq_wd = c1.next_seq();
                c1.warehouse_withdraw_items(&[(wh_shot.object_id, 1)])?;
                c1.wait_packet(seq_wd, timeout, |p| p.opcode == Some(0x1b))?;
                let adena2 = query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)?;
                let shots2 = query_item_amount_ro(&db_path, CHAR_1, SOULSHOT_NG_ID)?;
                let wh2 = query_account_wh_item_sum_ro(&db_path, ACCOUNT_1, SOULSHOT_NG_ID)?;
                if adena2 != adena1 || shots2 != shots0 || wh2 != wh0 {
                    return Err(format!(
                        "warehouse_open_positive withdraw delta mismatch: adena {adena1}->{adena2} shots {shots0}->{shots2} wh {wh0}->{wh2}"
                    ));
                }
                Ok(format!(
                    "decoded 0x41/0x42 at Wilford (7005), deposit+withdraw roundtrip conserved (fee=30, shots={shots2})"
                ))
            })();

            if wh_neg_res.is_ok() && !wh_neg_opened && wh_pos_res.is_ok() {
                ctx.pass(
                    "clans_economy_endgame::warehouse_far_rejected",
                    GROUP_ECON,
                    "Far-away warehouse deposit returned ActionFailed (0x25) with no 0x41, paired with live in-range deposit/withdraw positive control",
                );
            } else {
                ctx.fail(
                    "clans_economy_endgame::warehouse_far_rejected",
                    GROUP_ECON,
                    None,
                    None,
                    "Warehouse far refusal or in-range positive control failed",
                    Some(format!("neg={wh_neg_res:?} saw_0x41={wh_neg_opened} pos={wh_pos_res:?}")),
                );
            }
            match wh_pos_res {
                Ok(msg) => {
                    ctx.pass(
                        "clans_economy_endgame::warehouse_open_positive",
                        GROUP_ECON,
                        msg,
                    );
                }
                Err(err) => {
                    ctx.fail(
                        "clans_economy_endgame::warehouse_open_positive",
                        GROUP_ECON,
                        None,
                        None,
                        "Warehouse deposit/withdraw positive roundtrip failed at Wilford (7005)",
                        Some(err),
                    );
                }
            }

            let mut c1_slot = Some(c1);
            let mut c2_slot = Some(c2);
            match run_private_warehouse_deposit_withdraw(game_port, &mut c1_slot, &mut c2_slot, &db_path, timeout) {
                Ok(msg) => ctx.pass(
                    "clans_economy_endgame::private_warehouse_deposit_withdraw",
                    GROUP_ECON,
                    msg,
                ),
                Err(err) => ctx.fail(
                    "clans_economy_endgame::private_warehouse_deposit_withdraw",
                    GROUP_ECON,
                    Some("TON14/L2Solo#492"),
                    None,
                    "Private warehouse deposit/withdraw/fee/relog/race check failed",
                    Some(err),
                ),
            }
            let (Some(mut c1), Some(c2)) = (c1_slot.take(), c2_slot.take()) else {
                aborted_check = Some("clans_economy_endgame::private_warehouse_deposit_withdraw");
                if let Some(mut c) = c1_slot.take() {
                    c.logout_graceful(Duration::from_secs(2));
                }
                if let Some(mut c) = c2_slot.take() {
                    c.logout_graceful(Duration::from_secs(2));
                }
                break 'session;
            };

            // Group 7: Full party membership lifecycle (positive & negative controls + leader transfer + logout cleanup)
            let mut c2_party_slot = Some(c2);
            match run_party_invite_accept_dismiss(game_port, &mut c1, &mut c2_party_slot, timeout) {
                Ok(msg) => ctx.pass_with_rule(
                    "clans_economy_endgame::party_invite_accept_dismiss",
                    GROUP_CLAN,
                    "party.membership_invariants",
                    msg,
                ),
                Err(err) => ctx.fail(
                    "clans_economy_endgame::party_invite_accept_dismiss",
                    GROUP_CLAN,
                    Some("TON14/L2Solo#298"),
                    Some("party.membership_invariants"),
                    "Full party membership lifecycle check failed live over TCP",
                    Some(err),
                ),
            }
            let Some(mut c2) = c2_party_slot.take() else {
                aborted_check = Some("clans_economy_endgame::party_invite_accept_dismiss");
                c1.logout_graceful(Duration::from_secs(2));
                break 'session;
            };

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
            deferred_herald_base_res = Some(herald_res);
            deferred_siege_db_zero_res = Some(count_castle_sieges_ro(&db_path));

            // Group 7: Clan lifecycle (live 0->1 and 1->2 positive controls + negative controls), clan hall Auctioneer, war, alliance, and siege
            let clan_lvl_res: Result<String, String> = (|| {
                let vec_n = audit_clan_level_vectors(&vectors_dir)?;
                // C4 requires CLAN_CREATE_MIN_LEVEL (10) to create a clan. admin-set-level preserves earned SP.
                let seq_lv1 = c1.next_seq();
                c1.bypass("admin-set-level 10")?;
                c1.wait_packet(seq_lv1, timeout, |p| p.opcode == Some(0x58))?;
                let (_exp_pre, sp_pre) = read_char_exp_sp_ro(&db_path, CHAR_1)?;
                if sp_pre < 180_000 {
                    return Err(format!(
                        "setup error: expected >= 180000 SP from 2 Gremlin kills (spRate=150000), got {sp_pre}"
                    ));
                }
                let _html = talk_to_template_at(
                    &mut c1,
                    TI_GRAND_MASTER_BITZ_ID,
                    TI_GRAND_MASTER_SPOT.0,
                    TI_GRAND_MASTER_SPOT.1,
                    TI_GRAND_MASTER_SPOT.2,
                    timeout,
                )?;
                let seq_cr = c1.next_seq();
                c1.bypass(&format!("clan create {TEST_CLAN_1}"))?;
                c1.wait_packet(seq_cr, timeout, |p| matches!(p.opcode, Some(0x0f) | Some(0x04)))?;
                c1.pump(Duration::from_millis(200));
                let Some((clan1_id, lvl0, _ally0)) = query_clan_row_ro(&db_path, TEST_CLAN_1)? else {
                    return Err(format!("clan '{TEST_CLAN_1}' not created in SQLite after Grand Master bypass"));
                };
                if lvl0 != 0 {
                    return Err(format!("new clan '{TEST_CLAN_1}' expected level 0, got {lvl0}"));
                }
                // Negative control 1: level-up with SP >= 30k but Adena < 650k must return exact insufficient_adena refusal.
                let seq_lu0 = c1.next_seq();
                c1.bypass("clan level-up")?;
                let lu0_pkt = c1.wait_packet(seq_lu0, timeout, |p| p.opcode == Some(0x0f))?;
                let lu0_html = decode_npc_html_message(&lu0_pkt.body)
                    .map_err(|e| format!("decode clan level-up refusal HTML: {e:?}"))?
                    .html;
                if !lu0_html.contains("You do not have enough Adena to increase the clan level.") {
                    return Err(format!(
                        "unexpected clan level-up insufficient_adena HTML: {}",
                        truncate_chars(&lu0_html, 180)
                    ));
                }
                let lvl_neg = query_clan_row_ro(&db_path, TEST_CLAN_1)?.map(|r| r.1);
                if lvl_neg != Some(0) {
                    return Err(format!("rejected clan level-up changed level to {lvl_neg:?}"));
                }
                // Positive control 1: 0 -> 1 costs 30,000 SP + 650,000 Adena.
                let adena_b1 = query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)?;
                let (_, sp_b1) = read_char_exp_sp_ro(&db_path, CHAR_1)?;
                admin_give_adena(&mut c1, CHAR_1, 650_000, timeout)?;
                let adena_g1 = query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)?;
                let seq_up1 = c1.next_seq();
                c1.bypass("clan level-up")?;
                c1.wait_packet(seq_up1, timeout, |p| matches!(p.opcode, Some(0x0f) | Some(0x04)))?;
                c1.pump(Duration::from_millis(200));
                let lvl1 = query_clan_row_ro(&db_path, TEST_CLAN_1)?.map(|r| r.1);
                let (_, sp_a1) = read_char_exp_sp_ro(&db_path, CHAR_1)?;
                let adena_a1 = query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)?;
                if lvl1 != Some(1) || sp_b1 - sp_a1 != 30_000 || adena_g1 - adena_a1 != 650_000 {
                    return Err(format!(
                        "clan level-up 0->1 failed: lvl={lvl1:?} sp={sp_b1}->{sp_a1} (delta {}) adena={adena_g1}->{adena_a1} (delta {}, pre={adena_b1})",
                        sp_b1 - sp_a1,
                        adena_g1 - adena_a1
                    ));
                }
                // Positive control 2: 1 -> 2 costs 150,000 SP + 2,500,000 Adena.
                let (_, sp_b2) = read_char_exp_sp_ro(&db_path, CHAR_1)?;
                admin_give_adena(&mut c1, CHAR_1, 2_500_000, timeout)?;
                let adena_g2 = query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)?;
                let seq_up2 = c1.next_seq();
                c1.bypass("clan level-up")?;
                c1.wait_packet(seq_up2, timeout, |p| matches!(p.opcode, Some(0x0f) | Some(0x04)))?;
                c1.pump(Duration::from_millis(200));
                let lvl2 = query_clan_row_ro(&db_path, TEST_CLAN_1)?.map(|r| r.1);
                let (_, sp_a2) = read_char_exp_sp_ro(&db_path, CHAR_1)?;
                let adena_a2 = query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)?;
                if lvl2 != Some(2) || sp_b2 - sp_a2 != 150_000 || adena_g2 - adena_a2 != 2_500_000 {
                    return Err(format!(
                        "clan level-up 1->2 failed: lvl={lvl2:?} sp={sp_b2}->{sp_a2} (delta {}) adena={adena_g2}->{adena_a2} (delta {})",
                        sp_b2 - sp_a2,
                        adena_g2 - adena_a2
                    ));
                }
                // Negative control 2: 2 -> 3 without 500k SP / Blood Mark (1419) must refuse and stay level 2.
                let seq_lu2 = c1.next_seq();
                c1.bypass("clan level-up")?;
                let lu2_pkt = c1.wait_packet(seq_lu2, timeout, |p| p.opcode == Some(0x0f))?;
                let lu2_html = decode_npc_html_message(&lu2_pkt.body)
                    .map_err(|e| format!("decode clan 2->3 refusal HTML: {e:?}"))?
                    .html;
                let expected_refusal = if sp_a2 < 500_000 {
                    "You do not have enough SP to increase the clan level."
                } else {
                    "You are missing the required proof item."
                };
                if !lu2_html.contains(expected_refusal) {
                    return Err(format!(
                        "unexpected clan 2->3 refusal HTML (sp={sp_a2}): {}",
                        truncate_chars(&lu2_html, 180)
                    ));
                }
                let lvl_after2 = query_clan_row_ro(&db_path, TEST_CLAN_1)?.map(|r| r.1);
                if lvl_after2 != Some(2) {
                    return Err(format!("rejected clan 2->3 changed level to {lvl_after2:?}"));
                }
                Ok(format!(
                    "clan_level_vecs={vec_n}; live '{TEST_CLAN_1}' (id={clan1_id}) verified neg(insufficient_adena)->pos(0->1: -30k SP/-650k Adena)->pos(1->2: -150k SP/-2.5M Adena)->neg(2->3 refused, sp_rem={sp_a2})"
                ))
            })();
            match clan_lvl_res {
                Ok(msg) => ctx.pass_with_rule(
                    "clans_economy_endgame::clan_level_up_cost",
                    GROUP_CLAN,
                    "clan.level_up_cost",
                    msg,
                ),
                Err(err) => ctx.fail(
                    "clans_economy_endgame::clan_level_up_cost",
                    GROUP_CLAN,
                    None,
                    Some("clan.level_up_cost"),
                    "Clan level-up vector audit or live 0->1->2 check failed",
                    Some(err),
                ),
            }

            // Replaced gap: clan_hall_functions (pure-core vectors + support.json + Bless Shield 1243 MP + live Auctioneer 7767 TCP controls)
            let ch_res: Result<String, String> = (|| {
                let audit_msg = audit_clan_hall_functions_and_support(config)?;
                let ch_cat = read_json_file(&config.data_dir.join("ClanHalls").join("catalog.json"))?;
                let first_hall = ch_cat
                    .get("halls")
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                    .ok_or_else(|| "ClanHalls/catalog.json missing halls[0]".to_string())?;
                let hall_id = first_hall
                    .get("id")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| "halls[0] missing id".to_string())?;
                let hall_name = first_hall
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "halls[0] missing name".to_string())?;
                let hall_town = first_hall
                    .get("town")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "halls[0] missing town".to_string())?;
                let hall_grade = first_hall
                    .get("grade")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| "halls[0] missing grade".to_string())?;
                let hall_min_bid = first_hall
                    .get("minimumBid")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| "halls[0] missing minimumBid".to_string())?;
                let _greet = talk_to_template_at(
                    &mut c1,
                    GIRAN_AUCTIONEER_ID,
                    GIRAN_AUCTIONEER_SPOT.0,
                    GIRAN_AUCTIONEER_SPOT.1,
                    GIRAN_AUCTIONEER_SPOT.2,
                    timeout,
                )?;
                let seq_list = c1.next_seq();
                c1.bypass("clan-hall list 0")?;
                let list_pkt = c1.wait_packet(seq_list, timeout, |p| p.opcode == Some(0x0f))?;
                let list_html = decode_npc_html_message(&list_pkt.body)
                    .map_err(|e| format!("decode clan-hall list HTML: {e:?}"))?
                    .html;
                if !list_html.contains("Clan Hall Auctions (page 1 /")
                    || !list_html.contains(&format!("clan-hall info {hall_id}"))
                    || !list_html.contains(hall_name)
                {
                    return Err(format!(
                        "unexpected clan-hall list 0 HTML: {}",
                        truncate_chars(&list_html, 180)
                    ));
                }
                let seq_info = c1.next_seq();
                c1.bypass(&format!("clan-hall info {hall_id}"))?;
                let info_pkt = c1.wait_packet(seq_info, timeout, |p| p.opcode == Some(0x0f))?;
                let info_html = decode_npc_html_message(&info_pkt.body)
                    .map_err(|e| format!("decode clan-hall info HTML: {e:?}"))?
                    .html;
                if !info_html.contains(hall_name)
                    || !info_html.contains(hall_town)
                    || !info_html.contains(&format!("Grade {hall_grade}"))
                    || !info_html.contains(&format!("Min Bid: {hall_min_bid}"))
                {
                    return Err(format!(
                        "unexpected clan-hall info {hall_id} HTML: {}",
                        truncate_chars(&info_html, 180)
                    ));
                }
                // Negative control 1: bid below minimum must be rejected and persist 0 rows in clan_hall_bids.
                let seq_bid = c1.next_seq();
                c1.bypass(&format!("clan-hall bid {hall_id} 1"))?;
                let bid_pkt = c1.wait_packet(seq_bid, timeout, |p| p.opcode == Some(0x0f))?;
                let bid_html = decode_npc_html_message(&bid_pkt.body)
                    .map_err(|e| format!("decode clan-hall bid refusal HTML: {e:?}"))?
                    .html;
                let bid_rows = count_clan_hall_bids_ro(&db_path, hall_id)?;
                if !bid_html.contains("Bid rejected") || bid_rows != 0 {
                    return Err(format!(
                        "low bid not properly rejected (bid_rows={bid_rows}): {}",
                        truncate_chars(&bid_html, 180)
                    ));
                }
                // Negative control 2: setting a hall function at Auctioneer (non-manager NPC) must be rejected.
                let seq_func = c1.next_seq();
                c1.bypass(&format!("clan-hall func {hall_id} hp 10"))?;
                let func_pkt = c1.wait_packet(seq_func, timeout, |p| p.opcode == Some(0x0f))?;
                let func_html = decode_npc_html_message(&func_pkt.body)
                    .map_err(|e| format!("decode clan-hall func refusal HTML: {e:?}"))?
                    .html;
                if !func_html.contains("This NPC does not offer that clan hall service.") {
                    return Err(format!(
                        "unexpected clan-hall func wrong-NPC HTML: {}",
                        truncate_chars(&func_html, 180)
                    ));
                }
                // Positive control: Lv2 clan leader places a valid bid on hall_id and cancels it (exact Adena debit + 10% cancel fee refund).
                admin_give_adena(&mut c1, CHAR_1, hall_min_bid, timeout)?;
                let adena_pre_bid = query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)?;
                let seq_pbid = c1.next_seq();
                c1.bypass(&format!("clan-hall bid {hall_id} {hall_min_bid}"))?;
                let pbid_pkt = c1.wait_packet(seq_pbid, timeout, |p| p.opcode == Some(0x0f))?;
                let pbid_html = decode_npc_html_message(&pbid_pkt.body)
                    .map_err(|e| format!("decode positive clan-hall bid HTML: {e:?}"))?
                    .html;
                let want_bid_msg = format!("Placed bid of {hall_min_bid} Adena on {hall_name}.");
                let bids_after_place = count_clan_hall_bids_ro(&db_path, hall_id)?;
                let adena_post_bid = query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)?;
                if !pbid_html.contains(&want_bid_msg)
                    || bids_after_place != 1
                    || adena_pre_bid - adena_post_bid != hall_min_bid
                {
                    return Err(format!(
                        "positive Lv2 clan-hall bid failed: bids={bids_after_place} adena={adena_pre_bid}->{adena_post_bid} (want -{hall_min_bid}) html={}",
                        truncate_chars(&pbid_html, 180)
                    ));
                }
                let (expected_refund, expected_fee) = clan_hall_cancel_refund(hall_min_bid);
                let seq_cbid = c1.next_seq();
                c1.bypass(&format!("clan-hall cancel-bid {hall_id}"))?;
                let cbid_pkt = c1.wait_packet(seq_cbid, timeout, |p| p.opcode == Some(0x0f))?;
                let cbid_html = decode_npc_html_message(&cbid_pkt.body)
                    .map_err(|e| format!("decode clan-hall cancel-bid HTML: {e:?}"))?
                    .html;
                let want_cancel_msg = format!(
                    "Bid cancelled. Refunded {expected_refund} Adena (cancellation fee {expected_fee})."
                );
                let bids_after_cancel = count_clan_hall_bids_ro(&db_path, hall_id)?;
                let adena_post_cancel = query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)?;
                if !cbid_html.contains(&want_cancel_msg)
                    || bids_after_cancel != 0
                    || adena_post_cancel - adena_post_bid != expected_refund
                {
                    return Err(format!(
                        "clan-hall cancel-bid failed: bids={bids_after_cancel} adena={adena_post_bid}->{adena_post_cancel} (want +{expected_refund}, fee={expected_fee}) html={}",
                        truncate_chars(&cbid_html, 180)
                    ));
                }
                let ch_syms = [
                    "evaluate_clan_hall_function_set",
                    "clan_hall_function_fee",
                    "evaluate_clan_hall_regen",
                ];
                let ch_wired = layer1_server_uses_crate_symbols(&config.repo_root, "l2_clan_core", &ch_syms)?;
                if ch_wired.len() != ch_syms.len() {
                    return Err(format!(
                        "Layer-1 server missing l2_clan_core clan_hall kernels: wired={ch_wired:?} expected={ch_syms:?}"
                    ));
                }
                Ok(format!(
                    "{audit_msg}; wired={}/{} kernels; live Auctioneer ({GIRAN_AUCTIONEER_ID}) list/info({hall_id} {hall_name}) OK, low bid rejected, wrong-NPC func rejected, Lv2 bid({hall_min_bid})+cancel(refund={expected_refund},fee={expected_fee}) verified",
                    ch_wired.len(),
                    ch_syms.len()
                ))
            })();
            match ch_res {
                Ok(msg) => ctx.pass_with_rule(
                    "clans_economy_endgame::clan_hall_functions",
                    GROUP_CLAN,
                    "clan_hall.functions",
                    msg,
                ),
                Err(err) => ctx.fail(
                    "clans_economy_endgame::clan_hall_functions",
                    GROUP_CLAN,
                    Some("TON14/L2Solo#212"),
                    Some("clan_hall.functions"),
                    "Clan Hall function audit or live Auctioneer (7767) check failed",
                    Some(err),
                ),
            }

            // Replaced gap: alliance_management (independent closure so clan-war failures never mask alliance checks)
            let ally_res: Result<String, String> = (|| {
                let (_war_n, ally_n) = audit_clan_war_and_ally_vectors(&vectors_dir)?;
                let Some((_, _, ally1_before)) = query_clan_row_ro(&db_path, TEST_CLAN_1)? else {
                    return Err(format!("missing prerequisite clan '{TEST_CLAN_1}'"));
                };
                // Alliance positive controls (ally-menu / ally-info) + negative control at clan level 2 (canonical min is level 5).
                let _html1 = talk_to_template_at(
                    &mut c1,
                    TI_GRAND_MASTER_BITZ_ID,
                    TI_GRAND_MASTER_SPOT.0,
                    TI_GRAND_MASTER_SPOT.1,
                    TI_GRAND_MASTER_SPOT.2,
                    timeout,
                )?;
                let seq_am = c1.next_seq();
                c1.bypass("clan ally-menu")?;
                let am_pkt = c1.wait_packet(seq_am, timeout, |p| p.opcode == Some(0x0f))?;
                let am_html = decode_npc_html_message(&am_pkt.body)
                    .map_err(|e| format!("decode ally-menu HTML: {e:?}"))?
                    .html;
                if !am_html.contains("clan ally-info") || !am_html.contains("clan ally-dismiss") {
                    return Err(format!(
                        "unexpected ally-menu HTML: {}",
                        truncate_chars(&am_html, 180)
                    ));
                }
                let seq_ai = c1.next_seq();
                c1.bypass("clan ally-info")?;
                let ai_pkt = c1.wait_packet(seq_ai, timeout, |p| p.opcode == Some(0x0f))?;
                let ai_html = decode_npc_html_message(&ai_pkt.body)
                    .map_err(|e| format!("decode ally-info HTML: {e:?}"))?
                    .html;
                if !ai_html.contains("Your clan does not belong to an alliance.") {
                    return Err(format!(
                        "unexpected unallied ally-info HTML: {}",
                        truncate_chars(&ai_html, 180)
                    ));
                }
                let seq_al = c1.next_seq();
                c1.bypass(&format!("clan ally-create {TEST_ALLY_1}"))?;
                let al_pkt = c1.wait_packet(seq_al, timeout, |p| p.opcode == Some(0x0f))?;
                let al_html = decode_npc_html_message(&al_pkt.body)
                    .map_err(|e| format!("decode ally-create refusal HTML: {e:?}"))?
                    .html;
                if !al_html.contains("Your clan must be at least level 5 to create an alliance.") {
                    return Err(format!(
                        "unexpected alliance level-2 refusal HTML: {}",
                        truncate_chars(&al_html, 180)
                    ));
                }
                c1.pump(Duration::from_millis(150));
                let ally1_after = query_clan_row_ro(&db_path, TEST_CLAN_1)?.map(|r| r.2).unwrap_or(-1);
                if ally1_after != 0 || ally1_before != 0 {
                    return Err(format!("level-2 clan unexpectedly created alliance (allyId {ally1_before}->{ally1_after})"));
                }
                let ally_syms = [
                    "evaluate_alliance_formation",
                    "evaluate_alliance_cooldowns",
                    "evaluate_alliance_identity",
                ];
                let ally_wired = layer1_server_uses_crate_symbols(&config.repo_root, "l2_clan_core", &ally_syms)?;
                if ally_wired.len() != ally_syms.len() {
                    return Err(format!(
                        "Layer-1 server missing l2_clan_core alliance kernels: wired={ally_wired:?} expected={ally_syms:?}"
                    ));
                }
                let full_ally_msg = run_alliance_full_lifecycle_e2e(game_port, &db_path, timeout)?;
                Ok(format!(
                    "alliance_vecs={ally_n}; wired={}/{} kernels; level-2 refusal OK; {full_ally_msg}",
                    ally_wired.len(),
                    ally_syms.len()
                ))
            })();
            match ally_res {
                Ok(ally_msg) => ctx.pass_with_rule(
                    "clans_economy_endgame::alliance_management",
                    GROUP_CLAN,
                    "alliance.management",
                    ally_msg,
                ),
                Err(err) => ctx.fail(
                    "clans_economy_endgame::alliance_management",
                    GROUP_CLAN,
                    None,
                    Some("alliance.management"),
                    "Alliance vector audit or live level-5 gate check failed",
                    Some(err),
                ),
            }

            // Replaced gap: clan_war_lifecycle (independent closure: pure-core vectors + live 0x4d refusals + real kernel wiring check)
            let clan_war_res: Result<(usize, bool, String), String> = (|| {
                let (war_n, _ally_n) = audit_clan_war_and_ally_vectors(&vectors_dir)?;
                let Some((clan1_id, _, _)) = query_clan_row_ro(&db_path, TEST_CLAN_1)? else {
                    return Err(format!("missing prerequisite clan '{TEST_CLAN_1}'"));
                };
                // Create second clan (raise c2 to CLAN_CREATE_MIN_LEVEL 10 first) and probe unpadded ClanWarDeclare (0x4d).
                let seq_lv2 = c2.next_seq();
                c2.bypass("admin-set-level 10")?;
                c2.wait_packet(seq_lv2, timeout, |p| p.opcode == Some(0x58))?;
                let _html2 = talk_to_template_at(
                    &mut c2,
                    TI_GRAND_MASTER_BITZ_ID,
                    TI_GRAND_MASTER_SPOT.0,
                    TI_GRAND_MASTER_SPOT.1,
                    TI_GRAND_MASTER_SPOT.2,
                    timeout,
                )?;
                let seq_cr2 = c2.next_seq();
                c2.bypass(&format!("clan create {TEST_CLAN_2}"))?;
                c2.wait_packet(seq_cr2, timeout, |p| matches!(p.opcode, Some(0x0f) | Some(0x04)))?;
                c2.pump(Duration::from_millis(200));
                let Some((clan2_id, _, _)) = query_clan_row_ro(&db_path, TEST_CLAN_2)? else {
                    return Err(format!("clan '{TEST_CLAN_2}' not created in SQLite"));
                };
                // Negative control A: unknown clan name.
                let seq_unk = c1.next_seq();
                c1.clan_war_declare("NoSuchClan999")?;
                let unk_say_pkt = c1
                    .wait_packet(seq_unk, Duration::from_secs(3), |p| p.opcode == Some(0x4a))
                    .map_err(|e| format!("unknown ClanWarDeclare(0x4d) did not emit Speak (0x4a): {e}"))?;
                let unk_say = decode_speak(&unk_say_pkt.body)
                    .map_err(|e| format!("decode unknown ClanWarDeclare Speak (0x4a): {e:?}"))?;
                if unk_say.text != "Clan war: clan not found." {
                    return Err(format!("unexpected unknown-clan war refusal: {:?}", unk_say.text));
                }
                c1.wait_packet(seq_unk, Duration::from_secs(3), |p| p.opcode == Some(0x25))?;
                // Negative control B: level-2 clan declaring on TEST_CLAN_2.
                let seq_war = c1.next_seq();
                c1.clan_war_declare(TEST_CLAN_2)?;
                let war_say_pkt = c1
                    .wait_packet(seq_war, Duration::from_secs(3), |p| p.opcode == Some(0x4a))
                    .map_err(|e| format!("ClanWarDeclare(0x4d) did not emit Speak (0x4a) refusal: {e}"))?;
                let war_say = decode_speak(&war_say_pkt.body)
                    .map_err(|e| format!("decode ClanWarDeclare refusal Speak (0x4a): {e:?}"))?;
                if war_say.text != "Clan war: clan level must be at least 3." {
                    return Err(format!(
                        "unexpected ClanWarDeclare refusal text: {:?} (expected 'Clan war: clan level must be at least 3.')",
                        war_say.text
                    ));
                }
                c1.wait_packet(seq_war, Duration::from_secs(3), |p| p.opcode == Some(0x25))
                    .map_err(|e| format!("ClanWarDeclare(0x4d) did not emit ActionFailed (0x25): {e}"))?;
                c1.pump(Duration::from_millis(150));
                let war_rows = count_clan_wars_ro(&db_path, clan1_id, clan2_id)?;
                if war_rows != 0 {
                    return Err(format!(
                        "level-2 clan '{TEST_CLAN_1}' unexpectedly declared war on '{TEST_CLAN_2}' (clan_wars rows={war_rows})"
                    ));
                }
                let war_syms = ["C4_WAR_TIMEOUT_MS", "clan_war_expired"];
                let war_wired = layer1_server_uses_crate_symbols(&config.repo_root, "l2_clan_core", &war_syms)?;
                let has_timeout =
                    war_wired.contains("C4_WAR_TIMEOUT_MS") && war_wired.contains("clan_war_expired");
                let wiring_detail = format!(
                    "has_timeout={has_timeout} wired={war_wired:?} redeclare_cooldown_check={C4_SERVER_REDECLARE_COOLDOWN_CHECK}"
                );
                Ok((war_n, has_timeout, wiring_detail))
            })();
            deferred_war_base_res = Some(clan_war_res);

            // Replaced gap: siege_artifacts_capture (pure core + live level-2 clan rejected by Gludio Herald)
            let siege_art_res: Result<String, String> = (|| {
                let vec_n = audit_siege_artifact_vectors(&vectors_dir)?;
                let _html = talk_to_template_at(
                    &mut c1,
                    GLUDIO_HERALD_ID,
                    HERALD_SPOT.0,
                    HERALD_SPOT.1,
                    HERALD_SPOT.2,
                    timeout,
                )?;
                let seq_att = c1.next_seq();
                c1.bypass("castle-siege attack")?;
                let pkt = c1.wait_packet(seq_att, timeout, |p| p.opcode == Some(0x0f))?;
                let html = decode_npc_html_message(&pkt.body)
                    .map_err(|e| format!("decode siege attack HTML: {e:?}"))?
                    .html;
                let siege_rows = count_castle_sieges_ro(&db_path)?;
                if siege_rows != 0
                    || html.contains("Your registration: attacker.<br>")
                    || !html.to_ascii_lowercase().contains("level 4")
                {
                    return Err(format!(
                        "level-2 clan LEADER did not receive expected level-4 refusal (rows={siege_rows}, html={})",
                        truncate_chars(&html, 160)
                    ));
                }
                Ok(format!(
                    "siege_artifact_vecs={vec_n}; level-2 clan leader registration rejected with explicit level-4 message (castle_sieges=0)"
                ))
            })();
            match siege_art_res {
                Ok(msg) => ctx.pass_with_rule(
                    "clans_economy_endgame::siege_artifacts_capture",
                    GROUP_CLAN,
                    "siege.artifacts_and_capture",
                    msg,
                ),
                Err(err) => ctx.fail(
                    "clans_economy_endgame::siege_artifacts_capture",
                    GROUP_CLAN,
                    None,
                    Some("siege.artifacts_and_capture"),
                    "Siege artifact vector audit or live registration prerequisite check failed",
                    Some(err),
                ),
            }

            // Positive control for RecipeBookOpen (0xac, 1 -> 0xd6) at level 10 (every class learns Create Common Item 1320 at level 5),
            // paired with non-dwarf dwarven-book refusal and unlearned/unknown 0xae/0xaf negative controls.
            let recipe_pos_res: Result<String, String> = (|| {
                let (lvl, _, db_max_mp) = read_char_level_mp_ro(&db_path, CHAR_1)?;
                if lvl < 5 {
                    return Err(format!("setup drift: expected level >= 5 for Create Common Item, got {lvl}"));
                }
                let expected_max_mp = js_num_to_wire_i32(db_max_mp.max(0.0));
                let rec_rows = count_char_recipes_ro(&db_path, CHAR_1)?;
                if rec_rows != 0 {
                    return Err(format!("setup drift: expected 0 registered recipes, got {rec_rows}"));
                }
                // Drain trailing companion ActionFailed(0x25) emitted by send_npc_html in preceding siege_artifacts_capture.
                drain_trailing_packets(&mut c1);
                // Negative control: non-dwarf still cannot open Dwarven recipe book (0xac, 0).
                let seq_d = c1.next_seq();
                c1.recipe_book_open(0)?;
                c1.wait_packet(seq_d, Duration::from_secs(3), |p| p.opcode == Some(0x25))
                    .map_err(|e| format!("level-{lvl} non-dwarf RecipeBookOpen(0xac,0) expected ActionFailed(0x25): {e}"))?;
                c1.pump(Duration::from_millis(120));
                if c1.packets_from(seq_d).any(|p| p.opcode == Some(0xd6)) {
                    return Err("level-10 non-dwarf RecipeBookOpen(0xac,0) unexpectedly emitted 0xd6".to_string());
                }
                // Positive control: Common book (0xac, 1 -> 0xd6).
                drain_trailing_packets(&mut c1);
                let seq_c = c1.next_seq();
                c1.recipe_book_open(1)?;
                let pkt = c1
                    .wait_packet(seq_c, Duration::from_secs(3), |p| p.opcode == Some(0xd6))
                    .map_err(|e| format!("level-{lvl} RecipeBookOpen(0xac,1) did not emit RecipeBookItemList(0xd6): {e}"))?;
                if pkt.body.len() < 13 {
                    return Err(format!("RecipeBookItemList(0xd6) truncated: len={}", pkt.body.len()));
                }
                let book_type = i32::from_le_bytes([pkt.body[1], pkt.body[2], pkt.body[3], pkt.body[4]]);
                let max_mp = i32::from_le_bytes([pkt.body[5], pkt.body[6], pkt.body[7], pkt.body[8]]);
                let rec_count = i32::from_le_bytes([pkt.body[9], pkt.body[10], pkt.body[11], pkt.body[12]]);
                let rec_count_u = usize::try_from(rec_count)
                    .map_err(|_| format!("negative RecipeBookItemList count: {rec_count}"))?;
                let need = rec_count_u
                    .checked_mul(8)
                    .and_then(|n| 13usize.checked_add(n))
                    .ok_or_else(|| format!("RecipeBookItemList length overflow for count={rec_count_u}"))?;
                let pad_delta = pkt.body.len().checked_sub(need);
                if book_type != 1
                    || max_mp != expected_max_mp
                    || rec_count_u != 0
                    || !pad_delta.is_some_and(|d| d <= 15)
                    || pkt.body.len() % 8 != 0
                {
                    return Err(format!(
                        "RecipeBookItemList(0xd6) mismatch: book_type={book_type} max_mp={max_mp} (db={expected_max_mp}) count={rec_count_u} need={need} len={}",
                        pkt.body.len()
                    ));
                }
                // Unlearned common recipe (686 mk_lesser_healing_potion) and unknown recipe (999999) reject 0xae & 0xaf.
                for (rid, label) in [(686, "common unlearned #686"), (999_999, "unknown #999999")] {
                    drain_trailing_packets(&mut c1);
                    let seq_i = c1.next_seq();
                    send_recipe_item_make_info(&mut c1, rid)?;
                    c1.wait_packet(seq_i, Duration::from_secs(3), |p| p.opcode == Some(0x25))
                        .map_err(|e| format!("level-{lvl} RecipeItemMakeInfo(0xae,{label}) expected 0x25: {e}"))?;
                    c1.pump(Duration::from_millis(120));
                    if c1.packets_from(seq_i).any(|p| p.opcode == Some(0xd7)) {
                        return Err(format!("level-{lvl} RecipeItemMakeInfo(0xae,{label}) unexpectedly emitted 0xd7"));
                    }
                    drain_trailing_packets(&mut c1);
                    let seq_m = c1.next_seq();
                    send_recipe_item_make_self(&mut c1, rid)?;
                    c1.wait_packet(seq_m, Duration::from_secs(3), |p| p.opcode == Some(0x25))
                        .map_err(|e| format!("level-{lvl} RecipeItemMakeSelf(0xaf,{label}) expected 0x25: {e}"))?;
                    c1.pump(Duration::from_millis(120));
                    if c1.packets_from(seq_m).any(|p| p.opcode == Some(0xd7)) {
                        return Err(format!("level-{lvl} RecipeItemMakeSelf(0xaf,{label}) unexpectedly emitted 0xd7"));
                    }
                }
                let rec_rows_after = count_char_recipes_ro(&db_path, CHAR_1)?;
                if rec_rows_after != 0 {
                    return Err(format!("unexpected character_recipes mutation: {rec_rows_after}"));
                }
                Ok(format!(
                    "lv={lvl} common 0xac(1)->0xd6 book_type=1 max_mp={max_mp}==db count=0 len={}; dwarven 0xac(0) and 0xae/0xaf(686/999999) returned 0x25",
                    pkt.body.len()
                ))
            })();
            match recipe_pos_res {
                Ok(msg) => ctx.pass(
                    "clans_economy_endgame::recipe_book_open_positive",
                    GROUP_ECON,
                    msg,
                ),
                Err(err) => ctx.fail(
                    "clans_economy_endgame::recipe_book_open_positive",
                    GROUP_ECON,
                    None,
                    Some("quest.recipe_field_contract"),
                    "Level-10 common RecipeBookOpen(0xac,1) positive control failed",
                    Some(err),
                ),
            }

            // Replaced gap: siege_hq_and_skills (all 17 pure-core vectors + fresh post-clan RequestSkillList 0x3f -> SkillsList 0x58 check)
            let siege_hq_res: Result<String, String> = (|| {
                let vec_n = audit_siege_hq_vectors(&vectors_dir)?;
                let seq_req = c1.next_seq();
                send_opcode_only(&mut c1, 0x3f)?;
                let skills_pkt = c1
                    .wait_packet(seq_req, Duration::from_secs(3), |p| p.opcode == Some(0x58))
                    .map_err(|e| format!("RequestSkillList(0x3f) did not return fresh SkillsList(0x58): {e}"))?;
                let sl = decode_skills_list(&skills_pkt.body)
                    .map_err(|e| format!("decode SkillsList (0x58): {e:?}"))?;
                if sl.skills.is_empty() || !sl.skills.iter().any(|s| matches!(s.id, 3 | 141 | 142 | 239)) {
                    return Err(format!(
                        "fresh post-clan SkillsList(0x58) missing expected starter fighter skill (count={})",
                        sl.skills.len()
                    ));
                }
                if sl.skills.iter().any(|s| s.id == 247) {
                    return Err("level-2 clan leader unexpectedly possesses Build Headquarters (247) in fresh post-clan SkillsList (0x58)".to_string());
                }
                let siege_syms = [
                    "check_hq_placement",
                    "check_seal_of_ruler",
                    "evaluate_artifact_capture",
                ];
                let siege_wired = layer1_server_uses_crate_symbols(&config.repo_root, "l2_siege_core", &siege_syms)?;
                if siege_wired.len() != siege_syms.len() {
                    return Err(format!(
                        "Layer-1 server missing l2_siege_core siege kernels: wired={siege_wired:?} expected={siege_syms:?}"
                    ));
                }
                Ok(format!(
                    "siege_hq_vecs={vec_n}; wired={}/{} kernels; fresh post-clan RequestSkillList(0x3f)->SkillsList(0x58) entitlement smoke has starter skills ({}) and no skill 247 (active-siege HQ placement requires level-4+ siege)",
                    siege_wired.len(),
                    siege_syms.len(),
                    sl.skills.len()
                ))
            })();
            match siege_hq_res {
                Ok(msg) => ctx.pass_with_rule(
                    "clans_economy_endgame::siege_hq_and_skills",
                    GROUP_CLAN,
                    "siege.headquarters_and_siege_skills",
                    msg,
                ),
                Err(err) => ctx.fail(
                    "clans_economy_endgame::siege_hq_and_skills",
                    GROUP_CLAN,
                    None,
                    Some("siege.headquarters_and_siege_skills"),
                    "Siege HQ/skills vector audit or live outside-siege negative control failed",
                    Some(err),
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

            // Group 8: Replaced remaining 9 live Endgame gaps BEFORE private_store_manage_sell/quit (clean session!)
            // 1) arena_giran_zone (isolated chars: 12 vectors + wired kernels + 4-arena PK/karma/EXP contrast + manager isolation + outside PK control)
            let arena_res = run_arena_giran_zone_live_probe(
                game_port,
                &db_path,
                &vectors_dir,
                &config.repo_root,
                timeout,
            );
            match arena_res {
                Ok(msg) => ctx.pass_with_rule("clans_economy_endgame::arena_giran_zone", GROUP_ENDGAME, "arena.giran_zone", msg),
                Err(err) => ctx.fail("clans_economy_endgame::arena_giran_zone", GROUP_ENDGAME, None, Some("arena.giran_zone"), "Giran Arena zone, manager isolation, or 4-arena PK/karma contrast failed", Some(err)),
            }

            // 2) olympiad_competition, 3) olympiad_hero_status, 4) noblesse_grant_and_status
            let oly_all_res = audit_olympiad_and_noblesse_vectors(&vectors_dir);
            let oly_comp_res: Result<String, String> = (|| {
                let ((comp_n, _), _, _) = oly_all_res.as_ref().map_err(Clone::clone)?;
                let syms = ["olympiad_eligible", "olympiad_window_open", "olympiad_point_exchange"];
                let wired = layer1_server_uses_crate_symbols(&config.repo_root, "l2_siege_core", &syms)?;
                if wired.len() != syms.len() {
                    return Err(format!("missing l2_siege_core olympiad kernels: {wired:?}"));
                }
                let html = talk_to_template_at(
                    &mut c1,
                    GODDARD_OLYMPIAD_MANAGER_ID,
                    GODDARD_OLYMPIAD_MANAGER_SPOT.0,
                    GODDARD_OLYMPIAD_MANAGER_SPOT.1,
                    GODDARD_OLYMPIAD_MANAGER_SPOT.2,
                    timeout,
                )?;
                if !html.contains("Grand Olympiad Manager:") || !html.contains("olympiad register-classed") {
                    return Err(format!("unexpected Olympiad Manager HTML: {}", truncate_chars(&html, 180)));
                }
                let seq_reg = c1.next_seq();
                c1.bypass("olympiad register-classed")?;
                let reg_pkt = c1.wait_packet(seq_reg, timeout, |p| p.opcode == Some(0x0f))?;
                let reg_html = decode_npc_html_message(&reg_pkt.body)
                    .map_err(|e| format!("decode olympiad register HTML: {e:?}"))?
                    .html;
                let exact_refusal = reg_html.contains("The Grand Olympiad competition window is currently closed.")
                    || reg_html.contains("Only Noblesse characters may enter the Grand Olympiad.");
                if !exact_refusal || !reg_html.contains("Queued: No") {
                    return Err(format!("olympiad register-classed lacked exact refusal notice: {}", truncate_chars(&reg_html, 180)));
                }
                Ok(format!(
                    "olympiad_vecs={comp_n}; wired={}/{} kernels; Goddard Manager ({GODDARD_OLYMPIAD_MANAGER_ID}) returned exact refusal notice",
                    wired.len(),
                    syms.len()
                ))
            })();
            match oly_comp_res {
                Ok(msg) => ctx.pass_with_rule("clans_economy_endgame::olympiad_competition", GROUP_ENDGAME, "olympiad.competition", msg),
                Err(err) => ctx.fail("clans_economy_endgame::olympiad_competition", GROUP_ENDGAME, None, Some("olympiad.competition"), "Olympiad competition vector or live manager check failed", Some(err)),
            }

            let noble_res: Result<String, String> = (|| {
                let (_, _, (noble_n, _)) = oly_all_res.as_ref().map_err(Clone::clone)?;
                let wired = layer1_server_uses_crate_symbols(&config.repo_root, "l2_siege_core", &["evaluate_noblesse_grant"])?;
                if !wired.contains("evaluate_noblesse_grant") {
                    return Err("missing evaluate_noblesse_grant wiring in Layer-1 server".to_string());
                }
                let _html = talk_to_template_at(
                    &mut c1,
                    GODDARD_OLYMPIAD_MANAGER_ID,
                    GODDARD_OLYMPIAD_MANAGER_SPOT.0,
                    GODDARD_OLYMPIAD_MANAGER_SPOT.1,
                    GODDARD_OLYMPIAD_MANAGER_SPOT.2,
                    timeout,
                )?;
                let seq_nb = c1.next_seq();
                c1.bypass("olympiad request-noblesse")?;
                let nb_pkt = c1.wait_packet(seq_nb, timeout, |p| p.opcode == Some(0x0f))?;
                let nb_html = decode_npc_html_message(&nb_pkt.body)
                    .map_err(|e| format!("decode request-noblesse HTML: {e:?}"))?
                    .html;
                let is_noble = query_is_noblesse_ro(&db_path, CHAR_1)?;
                if is_noble || !nb_html.contains("You do not meet the Noblesse requirements (level 75+ and Path to Noblesse).") {
                    return Err(format!("ineligible Lv10 request-noblesse lacked exact refusal (db={is_noble}): {}", truncate_chars(&nb_html, 180)));
                }
                Ok(format!(
                    "noblesse_vecs={noble_n}; evaluate_noblesse_grant wired; Lv10 request-noblesse returned exact refusal (db is_noblesse=false)"
                ))
            })();
            match noble_res {
                Ok(msg) => ctx.pass_with_rule("clans_economy_endgame::noblesse_grant_and_status", GROUP_ENDGAME, "noblesse.grant_and_status", msg),
                Err(err) => ctx.fail("clans_economy_endgame::noblesse_grant_and_status", GROUP_ENDGAME, None, Some("noblesse.grant_and_status"), "Noblesse vector or live eligibility check failed", Some(err)),
            }

            let hero_res: Result<String, String> = (|| {
                let (_, (hero_n, _), _) = oly_all_res.as_ref().map_err(Clone::clone)?;
                let wired = layer1_server_uses_crate_symbols(&config.repo_root, "l2_siege_core", &["select_hero_for_class"])?;
                if !wired.contains("select_hero_for_class") {
                    return Err("missing select_hero_for_class wiring in Layer-1 server".to_string());
                }
                let html = talk_to_template_at(
                    &mut c1,
                    GODDARD_MONUMENT_HEROES_ID,
                    GODDARD_MONUMENT_HEROES_SPOT.0,
                    GODDARD_MONUMENT_HEROES_SPOT.1,
                    GODDARD_MONUMENT_HEROES_SPOT.2,
                    timeout,
                )?;
                if !html.contains("Monument of Heroes:") || !html.contains("No current Heroes have been selected.") {
                    return Err(format!("unexpected Monument of Heroes HTML: {}", truncate_chars(&html, 180)));
                }
                let seq_act = c1.next_seq();
                c1.bypass("olympiad activate")?;
                let act_html_pkt = c1.wait_packet(seq_act, Duration::from_secs(3), |p| p.opcode == Some(0x0f))?;
                let act_html = decode_npc_html_message(&act_html_pkt.body)
                    .map_err(|e| format!("decode olympiad activate HTML: {e:?}"))?
                    .html;
                c1.wait_packet(seq_act, Duration::from_secs(3), |p| p.opcode == Some(0x25))
                    .map_err(|e| format!("non-hero olympiad activate did not emit ActionFailed(0x25): {e}"))?;
                if !act_html.contains("character is not a hero") {
                    return Err(format!("non-hero activate lacked exact refusal notice: {}", truncate_chars(&act_html, 180)));
                }
                let seq_wpn = c1.next_seq();
                c1.bypass("olympiad claim-weapon 6611")?;
                let wpn_html_pkt = c1.wait_packet(seq_wpn, Duration::from_secs(3), |p| p.opcode == Some(0x0f))?;
                let wpn_html = decode_npc_html_message(&wpn_html_pkt.body)
                    .map_err(|e| format!("decode olympiad claim-weapon HTML: {e:?}"))?
                    .html;
                c1.wait_packet(seq_wpn, Duration::from_secs(3), |p| p.opcode == Some(0x25))
                    .map_err(|e| format!("non-hero olympiad claim-weapon did not emit ActionFailed(0x25): {e}"))?;
                if !wpn_html.contains("character is not a hero") {
                    return Err(format!("non-hero claim-weapon lacked exact refusal notice: {}", truncate_chars(&wpn_html, 180)));
                }
                let hero_wpn_qty = query_item_amount_ro(&db_path, CHAR_1, 6611)?;
                if hero_wpn_qty != 0 {
                    return Err(format!("non-hero unexpectedly received Infinity weapon 6611 qty={hero_wpn_qty}"));
                }
                Ok(format!(
                    "hero_vecs={hero_n}; select_hero_for_class wired; Monument ({GODDARD_MONUMENT_HEROES_ID}) empty list OK, non-hero activate+claim-weapon returned exact refusal + 0x25 and qty(6611)=0"
                ))
            })();
            match hero_res {
                Ok(msg) => ctx.pass_with_rule("clans_economy_endgame::olympiad_hero_status", GROUP_ENDGAME, "olympiad.hero_selection_and_status", msg),
                Err(err) => ctx.fail("clans_economy_endgame::olympiad_hero_status", GROUP_ENDGAME, None, Some("olympiad.hero_selection_and_status"), "Olympiad Hero vector or live Monument check failed", Some(err)),
            }

            // 5) seven_signs_cycle (invalid pages 0/99 ignored via FIFO barrier + all 4 SSQStatus pages 1..=4 with period <= 3)
            let ssq_cyc_res: Result<String, String> = (|| {
                let ((cyc_n, _), _, _, _) = ssq_vec_res.as_ref().map_err(Clone::clone)?;
                let syms = ["compute_standings", "strife_owner"];
                let wired = layer1_server_uses_crate_symbols(&config.repo_root, "l2_siege_core", &syms)?;
                if wired.len() != syms.len() {
                    return Err(format!("missing l2_siege_core seven_signs kernels: {wired:?}"));
                }
                // FIFO barrier: invalid pages 0 and 99 must emit zero 0xf5 packets before page 1 replies.
                let seq_p1 = c1.next_seq();
                send_ssq_status(&mut c1, 0)?;
                send_ssq_status(&mut c1, 99)?;
                send_ssq_status(&mut c1, 1)?;
                let _p1 = c1.wait_packet(seq_p1, Duration::from_secs(3), |p| p.opcode == Some(0xf5))?;
                c1.pump(Duration::from_millis(80));
                let p1_replies: Vec<_> = c1.packets_from(seq_p1).filter(|p| p.opcode == Some(0xf5)).collect();
                if p1_replies.len() != 1 {
                    return Err(format!("expected exactly 1 SSQStatus(0xf5) for [0,99,1], got {}", p1_replies.len()));
                }
                if p1_replies[0].body.len() < 3
                    || p1_replies[0].body.get(1).copied() != Some(1)
                    || !p1_replies[0].body.get(2).is_some_and(|&per| per <= 3)
                {
                    return Err(format!("SSQStatus page=1 invalid header: {:?}", &p1_replies[0].body[..p1_replies[0].body.len().min(4)]));
                }
                for page in 2u8..=4 {
                    let seq_p = c1.next_seq();
                    send_ssq_status(&mut c1, page)?;
                    let pkt = c1.wait_packet(seq_p, Duration::from_secs(3), |p| p.opcode == Some(0xf5))?;
                    if pkt.body.len() < 3
                        || pkt.body.get(1).copied() != Some(page)
                        || !pkt.body.get(2).is_some_and(|&per| per <= 3)
                    {
                        return Err(format!("SSQStatus page/period mismatch for page={page}: len={} body1={:?} period={:?}", pkt.body.len(), pkt.body.get(1), pkt.body.get(2)));
                    }
                }
                Ok(format!(
                    "ssq_cycle_vecs={cyc_n}; wired={}/{} kernels; RequestSsqStatus(0xc7) ignored [0,99] and returned valid 0xf5 (period 0..=3) for pages 1..=4",
                    wired.len(),
                    syms.len()
                ))
            })();
            match ssq_cyc_res {
                Ok(msg) => ctx.pass_with_rule("clans_economy_endgame::seven_signs_cycle", GROUP_ENDGAME, "seven_signs.cycle_periods", msg),
                Err(err) => ctx.fail("clans_economy_endgame::seven_signs_cycle", GROUP_ENDGAME, None, Some("seven_signs.cycle_periods"), "Seven Signs cycle vector or 4-page SSQStatus check failed", Some(err)),
            }

            // 6) seven_signs_record_item (live Goddard Priest of Dawn 8692 buy Record 5707 for 500 Adena + UseItem -> 0xf5 page=1 retained!)
            let ssq_rec_res: Result<String, String> = (|| {
                let (_, _, _, (rec_n, _)) = ssq_vec_res.as_ref().map_err(Clone::clone)?;
                let syms = ["check_record_buy"];
                let wired = layer1_server_uses_crate_symbols(&config.repo_root, "l2_siege_core", &syms)?;
                if wired.len() != syms.len() {
                    return Err(format!("missing l2_siege_core record_item kernels: {wired:?}"));
                }
                let html = talk_to_template_at(
                    &mut c1,
                    GODDARD_PRIEST_DAWN_ID,
                    GODDARD_PRIEST_DAWN_SPOT.0,
                    GODDARD_PRIEST_DAWN_SPOT.1,
                    GODDARD_PRIEST_DAWN_SPOT.2,
                    timeout,
                )?;
                if !html.contains("Priest of Dawn") || !html.contains("seven-signs record") {
                    return Err(format!("unexpected Priest of Dawn HTML: {}", truncate_chars(&html, 180)));
                }
                let rec_id = i32::try_from(RECORD_OF_SEVEN_SIGNS)
                    .map_err(|_| "RECORD_OF_SEVEN_SIGNS overflow i32".to_string())?;
                let adena_before = query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)?;
                let rec_before = query_item_amount_ro(&db_path, CHAR_1, rec_id)?;
                let seq_buy = c1.next_seq();
                c1.bypass("seven-signs record")?;
                c1.wait_packet(seq_buy, timeout, |p| p.opcode == Some(0x0f))?;
                c1.pump(Duration::from_millis(150));
                let adena_after = query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)?;
                let rec_after = query_item_amount_ro(&db_path, CHAR_1, rec_id)?;
                if adena_before - adena_after != 500 || rec_after - rec_before != 1 {
                    return Err(format!(
                        "Record of Seven Signs (5707) purchase mismatch: adena={adena_before}->{adena_after} count={rec_before}->{rec_after}"
                    ));
                }
                let rec_oid = query_item_obj_id_ro(&db_path, CHAR_1, rec_id)?;
                let seq_use = c1.next_seq();
                c1.use_item(rec_oid)?;
                let use_pkt = c1
                    .wait_packet(seq_use, Duration::from_secs(3), |p| p.opcode == Some(0xf5))
                    .map_err(|e| format!("UseItem Record 5707 did not emit SSQStatus(0xf5): {e}"))?;
                if use_pkt.body.get(1).copied() != Some(1)
                    || !use_pkt.body.get(2).is_some_and(|&per| per <= 3)
                {
                    return Err(format!("UseItem Record 5707 emitted bad 0xf5 header: {:?}", &use_pkt.body[..use_pkt.body.len().min(4)]));
                }
                let rec_post_use = query_item_amount_ro(&db_path, CHAR_1, rec_id)?;
                if rec_post_use != rec_after {
                    return Err(format!("Record of Seven Signs (5707) was consumed on use: {rec_after}->{rec_post_use}"));
                }
                Ok(format!(
                    "ssq_record_vecs={rec_n}; wired={}/{} kernels; Priest of Dawn ({GODDARD_PRIEST_DAWN_ID}) sold 5707 (-500 Adena, count {rec_before}->{rec_after}); UseItem emitted 0xf5 page=1 and retained item",
                    wired.len(),
                    syms.len()
                ))
            })();
            match ssq_rec_res {
                Ok(msg) => ctx.pass_with_rule("clans_economy_endgame::seven_signs_record_item", GROUP_ENDGAME, "seven_signs.record_item", msg),
                Err(err) => ctx.fail("clans_economy_endgame::seven_signs_record_item", GROUP_ENDGAME, None, Some("seven_signs.record_item"), "Seven Signs Record item vector or live buy/use check failed", Some(err)),
            }

            // 7) fishing_activity (live Goddard Fisherman Klaus 8579 learn 1312..=1315 for 400 SP + pre/post-learn cast, water no-rod & range neg controls)
            let fish_res: Result<String, String> = (|| {
                let ((fish_n, _), _) = fish_rift_vec_res.as_ref().map_err(Clone::clone)?;
                let syms = [
                    "validate_fishing_start",
                    "can_award_fish_catch",
                    "try_charge_fishing_shot",
                    "fishing_rod_grade",
                    "fishing_shot_grade",
                    "fishing_shot_skill_id",
                    "is_fishing_lure",
                    "is_fishing_active_skill",
                    "is_fisherman_npc",
                ];
                let wired = layer1_server_uses_crate_symbols(&config.repo_root, "l2_items_core", &syms)?;
                if wired.len() != syms.len() {
                    return Err(format!("missing l2_items_core fishing kernels: found={wired:?} expected={syms:?}"));
                }
                let klaus_u32 = u32::try_from(GODDARD_FISHERMAN_KLAUS_ID)
                    .map_err(|_| "GODDARD_FISHERMAN_KLAUS_ID overflow u32".to_string())?;
                if !is_fisherman_npc(klaus_u32) {
                    return Err("setup error: Klaus (8579) not classified as fisherman NPC".to_string());
                }
                // Negative control: unlearned Fishing (1312) rejected with exact message + ActionFailed(0x25).
                assert_fishing_skill_rejected(
                    &mut c1,
                    1312,
                    "You have not learned this fishing skill.",
                    "pre-learn Fishing(1312)",
                )?;
                let html = talk_to_template_at(
                    &mut c1,
                    GODDARD_FISHERMAN_KLAUS_ID,
                    GODDARD_FISHERMAN_KLAUS_SPOT.0,
                    GODDARD_FISHERMAN_KLAUS_SPOT.1,
                    GODDARD_FISHERMAN_KLAUS_SPOT.2,
                    timeout,
                )?;
                if !html.contains("fisherman learn") || !html.contains("fisherman info") {
                    return Err(format!("unexpected Fisherman Klaus HTML: {}", truncate_chars(&html, 180)));
                }
                // Info and unknown-sub bypass controls.
                let seq_info = c1.next_seq();
                c1.bypass("fisherman info")?;
                let info_pkt = c1.wait_packet(seq_info, timeout, |p| p.opcode == Some(0x0f))?;
                let info_html = decode_npc_html_message(&info_pkt.body)
                    .map_err(|e| format!("decode fisherman info HTML: {e:?}"))?
                    .html;
                if !info_html.contains("Status: Idle.") {
                    return Err(format!("unexpected fisherman info HTML: {}", truncate_chars(&info_html, 160)));
                }
                let seq_unk = c1.next_seq();
                c1.bypass("fisherman bogus")?;
                let unk_pkt = c1.wait_packet(seq_unk, timeout, |p| p.opcode == Some(0x0f))?;
                let unk_html = decode_npc_html_message(&unk_pkt.body)
                    .map_err(|e| format!("decode fisherman bogus HTML: {e:?}"))?
                    .html;
                if !unk_html.contains("Unknown fishing guild action.") {
                    return Err(format!("unexpected fisherman bogus HTML: {}", truncate_chars(&unk_html, 160)));
                }
                let (_, sp_before) = read_char_exp_sp_ro(&db_path, CHAR_1)?;
                let seq_learn = c1.next_seq();
                c1.bypass("fisherman learn")?;
                c1.wait_packet(seq_learn, timeout, |p| p.opcode == Some(0x0f))?;
                c1.pump(Duration::from_millis(150));
                let (_, sp_after) = read_char_exp_sp_ro(&db_path, CHAR_1)?;
                if sp_before - sp_after != 400 {
                    return Err(format!("fisherman learn SP debit mismatch: {sp_before}->{sp_after} (want -400)"));
                }
                let seq_sk = c1.next_seq();
                send_opcode_only(&mut c1, 0x3f)?;
                let sk_pkt = c1.wait_packet(seq_sk, Duration::from_secs(3), |p| p.opcode == Some(0x58))?;
                let sl = decode_skills_list(&sk_pkt.body).map_err(|e| format!("decode SkillsList: {e:?}"))?;
                for sid in [1312, 1313, 1314, 1315] {
                    if !sl.skills.iter().any(|s| s.id == sid) {
                        return Err(format!("SkillsList(0x58) missing learned fishing skill {sid}"));
                    }
                }
                // Negative control: re-learn is idempotent (0 extra SP debit).
                let seq_re = c1.next_seq();
                c1.bypass("fisherman learn")?;
                let re_pkt = c1.wait_packet(seq_re, timeout, |p| p.opcode == Some(0x0f))?;
                let re_html = decode_npc_html_message(&re_pkt.body).map_err(|e| format!("decode re-learn HTML: {e:?}"))?.html;
                let (_, sp_re) = read_char_exp_sp_ro(&db_path, CHAR_1)?;
                if !re_html.contains("You have already learned all rank 1 fishing skills.") || sp_re != sp_after {
                    return Err(format!("fisherman re-learn not idempotent (sp {sp_after}->{sp_re}): {}", truncate_chars(&re_html, 160)));
                }
                // Post-learn negative controls: dry-land cast, Pumping/Reeling outside fight, water-zone cast without rod, out-of-range bypass.
                assert_fishing_skill_rejected(
                    &mut c1,
                    1312,
                    "You can't fish here. Move closer to water.",
                    "dry-land Fishing(1312)",
                )?;
                assert_fishing_skill_rejected(
                    &mut c1,
                    1313,
                    "You are not currently fishing.",
                    "idle Pumping(1313)",
                )?;
                assert_fishing_skill_rejected(
                    &mut c1,
                    1314,
                    "You are not currently fishing.",
                    "idle Reeling(1314)",
                )?;
                // Confirm active_npc_talk is still bound to Klaus before walking >250u away (movement preserves active_npc_talk).
                drain_trailing_packets(&mut c1);
                let seq_still = c1.next_seq();
                c1.bypass("fisherman info")?;
                let still_pkt = c1.wait_packet(seq_still, timeout, |p| p.opcode == Some(0x0f))?;
                let still_html = decode_npc_html_message(&still_pkt.body)
                    .map_err(|e| format!("decode pre-walk fisherman info HTML: {e:?}"))?
                    .html;
                if !still_html.contains("Status: Idle.") {
                    return Err(format!("expected active Klaus dialog before walk: {}", truncate_chars(&still_html, 160)));
                }
                let c1_oid = c1
                    .actor_id()
                    .ok_or_else(|| "missing c1 actor_id before out-of-range walk".to_string())?;
                let (cur_x, cur_y, cur_z) = c1.actor_loc();
                // Walk 400 units toward Goddard Priest of Dawn (148256, -55504, -2776), exceeding NPC_INTERACT_RANGE_3D (250).
                let (walk_x, walk_y, walk_z) = (cur_x - 172, cur_y + 361, cur_z);
                drain_trailing_packets(&mut c1);
                let seq_walk = c1.next_seq();
                c1.walk(walk_x, walk_y, walk_z, cur_x, cur_y, cur_z)?;
                let move_pkt = c1
                    .wait_packet(seq_walk, Duration::from_secs(3), |p| {
                        p.opcode == Some(0x01)
                            && p.body.len() >= 13
                            && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == c1_oid
                    })
                    .map_err(|e| format!("out-of-range walk MoveToLocation(0x01) for obj={c1_oid}: {e}"))?;
                let got_dst_x = i32::from_le_bytes([move_pkt.body[5], move_pkt.body[6], move_pkt.body[7], move_pkt.body[8]]);
                let got_dst_y = i32::from_le_bytes([move_pkt.body[9], move_pkt.body[10], move_pkt.body[11], move_pkt.body[12]]);
                let walk_dist = dist_2d(
                    got_dst_x,
                    got_dst_y,
                    GODDARD_FISHERMAN_KLAUS_SPOT.0,
                    GODDARD_FISHERMAN_KLAUS_SPOT.1,
                );
                if walk_dist <= 300.0 {
                    return Err(format!("walk destination too close to Klaus: dist={walk_dist:.1}"));
                }
                // Let hot_world advance movement past 250 units (4.2s * >=100 u/s > 250u).
                c1.pump(Duration::from_millis(4200));
                drain_trailing_packets(&mut c1);
                let seq_far = c1.next_seq();
                c1.bypass("fisherman learn")?;
                c1.wait_packet(seq_far, Duration::from_secs(3), |p| p.opcode == Some(0x25))
                    .map_err(|e| format!("out-of-range fisherman learn (dist={walk_dist:.1}) expected ActionFailed(0x25): {e}"))?;
                c1.pump(Duration::from_millis(120));
                if c1.packets_from(seq_far).any(|p| p.opcode == Some(0x0f)) {
                    return Err("out-of-range fisherman learn unexpectedly emitted 0x0f HTML".to_string());
                }
                // Teleport clears active_npc_talk = None; verify water-zone no-rod cast and no-active-dialog bypass refusal.
                teleport_and_appear(
                    &mut c1,
                    WATER_HARBOR_SPOT.0,
                    WATER_HARBOR_SPOT.1,
                    WATER_HARBOR_SPOT.2,
                    timeout,
                )?;
                assert_fishing_skill_rejected(
                    &mut c1,
                    1312,
                    "You need to equip a fishing rod to fish.",
                    "water-zone no-rod Fishing(1312)",
                )?;
                drain_trailing_packets(&mut c1);
                let seq_nodlg = c1.next_seq();
                c1.bypass("fisherman learn")?;
                c1.wait_packet(seq_nodlg, Duration::from_secs(3), |p| p.opcode == Some(0x25))
                    .map_err(|e| format!("no-active-dialog fisherman learn expected ActionFailed(0x25): {e}"))?;
                c1.pump(Duration::from_millis(120));
                if c1.packets_from(seq_nodlg).any(|p| p.opcode == Some(0x0f)) {
                    return Err("no-active-dialog fisherman learn unexpectedly emitted 0x0f HTML".to_string());
                }
                let (_, sp_final) = read_char_exp_sp_ro(&db_path, CHAR_1)?;
                if sp_final != sp_after {
                    return Err(format!("fishing negative controls mutated SP: {sp_after}->{sp_final}"));
                }
                Ok(format!(
                    "fishing_vecs={fish_n}; wired={}/{} kernels; Klaus ({GODDARD_FISHERMAN_KLAUS_ID}) info/unknown/learn 1312..=1315 (-400 SP)/re-learn(0 SP); pre-learn/dry-land/idle-pump-reel/out-of-range(dist={walk_dist:.0})/water-no-rod/no-active-dialog controls passed",
                    wired.len(),
                    syms.len()
                ))
            })();
            match fish_res {
                Ok(msg) => ctx.pass_with_rule("clans_economy_endgame::fishing_activity", GROUP_ENDGAME, "fishing.activity", msg),
                Err(err) => ctx.fail("clans_economy_endgame::fishing_activity", GROUP_ENDGAME, None, Some("fishing.activity"), "Fishing vector or live Fisherman Klaus check failed", Some(err)),
            }

            // 8) rift_passage_access (Dimension Keeper 8495 + Rift Post Recruit 8488 live negative controls + wiring)
            let rift_res: Result<String, String> = (|| {
                let (_, (rift_n, _)) = fish_rift_vec_res.as_ref().map_err(Clone::clone)?;
                let syms = ["validate_rift_passage", "validate_rift_entry"];
                let wired = layer1_server_uses_crate_symbols(&config.repo_root, "l2_siege_core", &syms)?;
                if wired.len() != syms.len() {
                    return Err(format!("missing l2_siege_core rift kernels: {wired:?}"));
                }
                let dk_html = talk_to_template_at(
                    &mut c1,
                    DIMENSION_KEEPER_ID,
                    DIMENSION_KEEPER_SPOT.0,
                    DIMENSION_KEEPER_SPOT.1,
                    DIMENSION_KEEPER_SPOT.2,
                    timeout,
                )?;
                if !dk_html.contains("Dimension Keeper:") || !dk_html.contains("rift passage") {
                    return Err(format!("unexpected Dimension Keeper HTML: {}", truncate_chars(&dk_html, 180)));
                }
                let seq_pass = c1.next_seq();
                c1.bypass("rift passage")?;
                c1.wait_packet(seq_pass, Duration::from_secs(3), |p| p.opcode == Some(0x25))
                    .map_err(|e| format!("Lv10 / 0-fragment rift passage did not emit ActionFailed(0x25): {e}"))?;
                let pass_html_pkt = c1.wait_packet(seq_pass, Duration::from_secs(3), |p| p.opcode == Some(0x0f))?;
                let pass_html = decode_npc_html_message(&pass_html_pkt.body)
                    .map_err(|e| format!("decode rift passage refusal HTML: {e:?}"))?
                    .html;
                c1.pump(Duration::from_millis(80));
                if !pass_html.contains("The rift will not hold anyone below level 20.") {
                    return Err(format!("rift passage lacked exact level-20 refusal notice: {}", truncate_chars(&pass_html, 180)));
                }
                if c1.packets_from(seq_pass).any(|p| p.opcode == Some(0x28)) {
                    return Err("refused rift passage unexpectedly emitted TeleportToLocation(0x28)".to_string());
                }
                let rp_html = talk_to_template_at(
                    &mut c1,
                    RIFT_POST_RECRUIT_ID,
                    RIFT_POST_RECRUIT_SPOT.0,
                    RIFT_POST_RECRUIT_SPOT.1,
                    RIFT_POST_RECRUIT_SPOT.2,
                    timeout,
                )?;
                if !rp_html.contains("Recruit Rift") || !rp_html.contains("rift enter recruit") {
                    return Err(format!("unexpected Rift Post Recruit HTML: {}", truncate_chars(&rp_html, 180)));
                }
                let seq_solo = c1.next_seq();
                c1.bypass("rift enter recruit")?;
                c1.wait_packet(seq_solo, Duration::from_secs(3), |p| p.opcode == Some(0x25))
                    .map_err(|e| format!("solo rift enter recruit did not emit ActionFailed(0x25): {e}"))?;
                let solo_html_pkt = c1.wait_packet(seq_solo, Duration::from_secs(3), |p| p.opcode == Some(0x0f))?;
                let solo_html = decode_npc_html_message(&solo_html_pkt.body)
                    .map_err(|e| format!("decode solo rift enter HTML: {e:?}"))?
                    .html;
                c1.pump(Duration::from_millis(80));
                if !solo_html.contains("You must be in a party to enter the Dimensional Rift.") {
                    return Err(format!("solo rift enter lacked exact NotInParty notice: {}", truncate_chars(&solo_html, 180)));
                }
                if c1.packets_from(seq_solo).any(|p| p.opcode == Some(0x28)) {
                    return Err("refused solo rift enter unexpectedly emitted TeleportToLocation(0x28)".to_string());
                }
                let seq_spoof = c1.next_seq();
                c1.bypass("rift enter hero")?;
                c1.wait_packet(seq_spoof, Duration::from_secs(3), |p| p.opcode == Some(0x25))
                    .map_err(|e| format!("spoofed rift enter hero at Recruit NPC did not emit ActionFailed(0x25): {e}"))?;
                c1.pump(Duration::from_millis(80));
                if c1.packets_from(seq_spoof).any(|p| p.opcode == Some(0x0f)) {
                    return Err("spoofed rift enter hero emitted NpcHtmlMessage(0x0f) (fell past spoof guard into try_enter_rift)".to_string());
                }
                if c1.packets_from(seq_spoof).any(|p| p.opcode == Some(0x28)) {
                    return Err("refused spoofed rift enter unexpectedly emitted TeleportToLocation(0x28)".to_string());
                }
                Ok(format!(
                    "rift_vecs={rift_n}; wired={}/{} kernels (frag={DIMENSION_FRAGMENT_ID}); DK({DIMENSION_KEEPER_ID}) passage + RiftPost({RIFT_POST_RECRUIT_ID}) solo/spoof refused with exact notices + 0x25 + no 0x28",
                    wired.len(),
                    syms.len()
                ))
            })();
            match rift_res {
                Ok(msg) => ctx.pass_with_rule("clans_economy_endgame::rift_passage_access", GROUP_ENDGAME, "rift.passage_access", msg),
                Err(err) => ctx.fail("clans_economy_endgame::rift_passage_access", GROUP_ENDGAME, None, Some("rift.passage_access"), "Rift vector or live Dimension Keeper/Rift Post check failed", Some(err)),
            }

            // 9) raid_entity_balance_audit (8/8 vectors + weaken_raid_stat wiring + live 0.75x Kutus/Guard/Pan Dryad + Pan AI + Gremlin 1.0x; raw default control runs after harness shutdown)
            raid_bal_true_res = Some(run_raid_entity_balance_true_probe(
                config,
                game_port,
                gremlin_max_hp_cell,
                timeout,
            ));

            // 9b) raid_boss_spawns_present (full 179-boss + 284-minion catalog closure + Giran negative control + live Kutus 10001 encounter, kill, minion despawn, EXP/SP, no Raid Curse at +8, no raid_boss_state row)
            match run_raid_boss_spawn_encounter_probe(config, game_port, &db_path, timeout) {
                Ok(msg) => ctx.pass("clans_economy_endgame::raid_boss_spawns_present", GROUP_ENDGAME, msg),
                Err(err) => ctx.fail(
                    "clans_economy_endgame::raid_boss_spawns_present",
                    GROUP_ENDGAME,
                    None,
                    Some("npc.grand_boss_overlay"),
                    "Raid boss spawn catalog closure or live Kutus/Pan Dryad encounter failed",
                    Some(err),
                ),
            }

            // 10) seven_signs_dungeon_access (live Ziggurat 8095 negative control: unregistered side=0 must NOT teleport into Necropolis)
            let dung_res: Result<String, String> = (|| {
                let (_, (dung_n, _), _, _) = ssq_vec_res.as_ref().map_err(Clone::clone)?;
                let wired = layer1_server_uses_crate_symbols(
                    &config.repo_root,
                    "l2_siege_core",
                    &["check_dungeon_access"],
                )?;
                let z_html = talk_to_template_at(
                    &mut c1,
                    8095,
                    -41_564,
                    209_356,
                    -5_088,
                    timeout,
                )?;
                if !z_html.contains("seven-signs-dungeon-teleport") {
                    return Err(format!("Ziggurat (8095) HTML missing seven-signs-dungeon-teleport: {}", truncate_chars(&z_html, 180)));
                }
                let seq_dung = c1.next_seq();
                c1.bypass("seven-signs-dungeon-teleport")?;
                let saw_fail = c1
                    .wait_packet(seq_dung, Duration::from_millis(500), |p| p.opcode == Some(0x25))
                    .is_ok();
                c1.pump(Duration::from_millis(120));
                let leaked_tp = c1.packets_from(seq_dung).any(|p| p.opcode == Some(0x28));
                if leaked_tp || !saw_fail {
                    return Err(format!(
                        "unregistered player (side=0) was NOT blocked by Ziggurat (8095): leaked_0x28={leaked_tp} saw_0x25={saw_fail} wired={}",
                        wired.contains("check_dungeon_access")
                    ));
                }
                if !wired.contains("check_dungeon_access") {
                    return Err(format!("vecs={dung_n} live blocked but check_dungeon_access not wired in Layer-1 server"));
                }
                Ok(format!("seven_signs.dungeon_access vecs={dung_n}; check_dungeon_access wired and unregistered Ziggurat(8095) entry refused (0x25, no 0x28)"))
            })();
            match dung_res {
                Ok(msg) => ctx.pass_with_rule("clans_economy_endgame::seven_signs_dungeon_access", GROUP_ENDGAME, "seven_signs.dungeon_access", msg),
                Err(err) => ctx.fail("clans_economy_endgame::seven_signs_dungeon_access", GROUP_ENDGAME, None, Some("seven_signs.dungeon_access"), "Unregistered player was allowed past Ziggurat (8095) or check_dungeon_access is unwired", Some(err)),
            }

            // 11) seven_signs_priest_blessing (vectors + parsed data/World/c4_seven_signs.json locations["8093"]/["8094"] + wiring + live NpcInfo spawn check)
            let bless_res: Result<String, String> = (|| {
                let (_, _, (bless_n, _), _) = ssq_vec_res.as_ref().map_err(Clone::clone)?;
                let wired = layer1_server_uses_crate_symbols(
                    &config.repo_root,
                    "l2_siege_core",
                    &["evaluate_ssq_priest_blessing"],
                )?;
                let ssq_world = read_json_file(&config.data_dir.join("World").join("c4_seven_signs.json"))?;
                let locs = ssq_world
                    .get("locations")
                    .and_then(Value::as_object)
                    .ok_or_else(|| "c4_seven_signs.json missing locations object".to_string())?;
                let first_spot = |npc_id: &str| -> Result<(i32, i32, i32), String> {
                    let arr = locs
                        .get(npc_id)
                        .and_then(Value::as_array)
                        .filter(|a| !a.is_empty())
                        .ok_or_else(|| format!("c4_seven_signs.json missing non-empty locations.{npc_id}"))?;
                    let row = arr[0]
                        .as_array()
                        .filter(|r| r.len() >= 3)
                        .ok_or_else(|| format!("c4_seven_signs.json bad coord tuple for {npc_id}"))?;
                    Ok((
                        i32::try_from(row[0].as_i64().ok_or_else(|| format!("{npc_id}: bad x"))?).map_err(|_| format!("{npc_id}: x overflow"))?,
                        i32::try_from(row[1].as_i64().ok_or_else(|| format!("{npc_id}: bad y"))?).map_err(|_| format!("{npc_id}: y overflow"))?,
                        i32::try_from(row[2].as_i64().ok_or_else(|| format!("{npc_id}: bad z"))?).map_err(|_| format!("{npc_id}: z overflow"))?,
                    ))
                };
                let (px, py, pz) = first_spot("8093")?;
                let (ox, oy, oz) = first_spot("8094")?;
                let seq_p = teleport_and_appear(&mut c1, px, py, pz, timeout)?;
                let live_8093 = c1
                    .packets_from(seq_p)
                    .filter(|p| p.opcode == Some(0x16))
                    // Skip non-NpcInfo or truncated frames while checking Preacher(8093) spawn.
                    .filter_map(|p| decode_npc_info_header(&p.body).ok())
                    .any(|n| n.template_id == 8093);
                let seq_o = teleport_and_appear(&mut c1, ox, oy, oz, timeout)?;
                let live_8094 = c1
                    .packets_from(seq_o)
                    .filter(|p| p.opcode == Some(0x16))
                    // Skip non-NpcInfo or truncated frames while checking Orator(8094) spawn.
                    .filter_map(|p| decode_npc_info_header(&p.body).ok())
                    .any(|n| n.template_id == 8094);
                let is_wired = wired.contains("evaluate_ssq_priest_blessing");
                if !is_wired || !live_8093 || !live_8094 {
                    return Err(format!(
                        "vecs={bless_n} wired={is_wired} live_preacher_8093={live_8093} live_orator_8094={live_8094}"
                    ));
                }
                Ok(format!(
                    "seven_signs.priest_blessing vecs={bless_n}; evaluate_ssq_priest_blessing wired and live Preacher(8093)/Orator(8094) spawned"
                ))
            })();
            match bless_res {
                Ok(msg) => ctx.pass_with_rule("clans_economy_endgame::seven_signs_priest_blessing", GROUP_ENDGAME, "seven_signs.priest_blessing", msg),
                Err(err) => ctx.fail("clans_economy_endgame::seven_signs_priest_blessing", GROUP_ENDGAME, None, Some("seven_signs.priest_blessing"), "Layer-1 server lacks wired evaluate_ssq_priest_blessing and/or live Preacher(8093)/Orator(8094) spawns", Some(err)),
            }

            // Replaced gap: private_store_partial_sell_revision (TON14/L2Solo#485)
            // Runs BEFORE final private_store_quit_unlocks_trade check so store state is isolated at end of session.
            let ps_partial_res: Result<String, String> = (|| {
                let id1 = c1.actor_id().ok_or_else(|| "missing c1 actor_id".to_string())?;
                teleport_and_appear(&mut c1, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, timeout)?;
                teleport_and_appear(&mut c2, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, timeout)?;
                admin_give_adena(&mut c2, CHAR_2, 5_000, timeout)?;
                admin_shop_buy(&mut c1, "supply-soulshots", Some(SOULSHOT_NG_ID), 4, timeout)?;
                let shot_oid = query_item_obj_id_ro(&db_path, CHAR_1, SOULSHOT_NG_ID)?;
                let c1_adena0 = query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)?;
                let c2_adena0 = query_item_amount_ro(&db_path, CHAR_2, ADENA_ITEM_ID)?;
                let c1_shots0 = query_item_amount_ro(&db_path, CHAR_1, SOULSHOT_NG_ID)?;
                let c2_shots0 = query_item_amount_ro(&db_path, CHAR_2, SOULSHOT_NG_ID)?;
                // 1) Open private sell store selling qty=2 at 100 Adena each.
                let seq_mgr = c1.next_seq();
                send_opcode_only(&mut c1, 0x73)?;
                c1.wait_packet(seq_mgr, Duration::from_secs(3), |p| p.opcode == Some(0x9a))?;
                let seq_msg = c1.next_seq();
                c1.set_private_store_list_sell(false, &[(shot_oid, 2, 100)])?;
                c1.wait_packet(seq_msg, Duration::from_secs(3), |p| p.opcode == Some(0x9c))
                    .map_err(|e| format!("expected PrivateStoreMsg (0x9c) after SetPrivateStoreListSell: {e}"))?;
                // Inner closure guarantees best-effort 0x76 quit even if interact/partial-buy fails early.
                let partial_buy_res: Result<(i64, i64, i64, i64), String> = (|| {
                    select_target(&mut c2, id1, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, timeout)?;
                    let seq_list = c2.next_seq();
                    c2.action(id1, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, false)?;
                    let list_pkt = c2
                        .wait_packet(seq_list, Duration::from_secs(3), |p| p.opcode == Some(0x9b))
                        .map_err(|e| format!("expected PrivateStoreListSell (0x9b) on buyer interact: {e}"))?;
                    if decode_private_store_list_sell_qty(&list_pkt.body, shot_oid)? != Some(2) {
                        return Err("initial PrivateStoreListSell (0x9b) did not advertise qty=2".to_string());
                    }
                    let seq_c1_inv = c1.next_seq();
                    let seq_c2_inv = c2.next_seq();
                    c2.private_store_buy(id1, &[(shot_oid, 1, 100)])?;
                    c1.wait_packet(seq_c1_inv, Duration::from_secs(3), |p| p.opcode == Some(0x1b))
                        .map_err(|e| format!("seller did not receive ItemsList (0x1b) after partial buy: {e}"))?;
                    c2.wait_packet(seq_c2_inv, Duration::from_secs(3), |p| p.opcode == Some(0x1b))
                        .map_err(|e| format!("buyer did not receive ItemsList (0x1b) after partial buy: {e}"))?;
                    let c1_adena1 = query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)?;
                    let c2_adena1 = query_item_amount_ro(&db_path, CHAR_2, ADENA_ITEM_ID)?;
                    let c1_shots1 = query_item_amount_ro(&db_path, CHAR_1, SOULSHOT_NG_ID)?;
                    let c2_shots1 = query_item_amount_ro(&db_path, CHAR_2, SOULSHOT_NG_ID)?;
                    if c1_adena1 - c1_adena0 != 100
                        || c2_adena0 - c2_adena1 != 100
                        || c1_shots0 - c1_shots1 != 1
                        || c2_shots1 - c2_shots0 != 1
                    {
                        return Err(format!(
                            "partial sell conservation mismatch: c1_adena {c1_adena0}->{c1_adena1} c2_adena {c2_adena0}->{c2_adena1} c1_shots {c1_shots0}->{c1_shots1} c2_shots {c2_shots0}->{c2_shots1}"
                        ));
                    }
                    // Re-interact to confirm PrivateStoreListSell (0x9b) updated remaining quantity from 2 to 1.
                    let seq_list2 = c2.next_seq();
                    c2.action(id1, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, false)?;
                    let list_pkt2 = c2
                        .wait_packet(seq_list2, Duration::from_secs(3), |p| p.opcode == Some(0x9b))
                        .map_err(|e| format!("expected refreshed PrivateStoreListSell (0x9b) after partial buy: {e}"))?;
                    let rem_qty = decode_private_store_list_sell_qty(&list_pkt2.body, shot_oid)?;
                    if rem_qty != Some(1) {
                        return Err(format!("refreshed PrivateStoreListSell (0x9b) expected qty=1, got {rem_qty:?}"));
                    }
                    Ok((c1_adena1, c2_adena1, c1_shots1, c2_shots1))
                })();
                // Always quit the store (0x76) cleanly before inspecting the partial buy result.
                let quit_res = send_opcode_only(&mut c1, 0x76);
                c1.pump(Duration::from_millis(200));
                let (c1_adena1, c2_adena1, c1_shots1, c2_shots1) = partial_buy_res?;
                quit_res?;
                // 3) Try buying the remaining 1 after quit (closed-store negative control): must emit ActionFailed (0x25) and conserve both items and Adena.
                let seq_stale = c2.next_seq();
                c2.private_store_buy(id1, &[(shot_oid, 1, 100)])?;
                c2.wait_packet(seq_stale, Duration::from_secs(3), |p| p.opcode == Some(0x25))
                    .map_err(|e| format!("post-quit private_store_buy did not return ActionFailed (0x25): {e}"))?;
                let c1_adena2 = query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)?;
                let c2_adena2 = query_item_amount_ro(&db_path, CHAR_2, ADENA_ITEM_ID)?;
                let c1_shots2 = query_item_amount_ro(&db_path, CHAR_1, SOULSHOT_NG_ID)?;
                let c2_shots2 = query_item_amount_ro(&db_path, CHAR_2, SOULSHOT_NG_ID)?;
                if c1_shots2 != c1_shots1
                    || c2_shots2 != c2_shots1
                    || c1_adena2 != c1_adena1
                    || c2_adena2 != c2_adena1
                {
                    return Err(format!(
                        "closed-store buy mutated state after PrivateStoreQuitSell (0x76): c1_adena {c1_adena1}->{c1_adena2} c2_adena {c2_adena1}->{c2_adena2} c1_shots {c1_shots1}->{c1_shots2} c2_shots {c2_shots1}->{c2_shots2}"
                    ));
                }
                Ok(format!(
                    "partial sell ok (adena +100/-100, shots -1/+1); refreshed 0x9b qty 2->1; post-quit buy rejected with ActionFailed(0x25) (shots={c1_shots2}, adena={c1_adena2}/{c2_adena2})"
                ))
            })();
            match ps_partial_res {
                Ok(msg) => ctx.pass(
                    "clans_economy_endgame::private_store_partial_sell_revision",
                    GROUP_ECON,
                    msg,
                ),
                Err(err) => ctx.fail(
                    "clans_economy_endgame::private_store_partial_sell_revision",
                    GROUP_ECON,
                    Some("TON14/L2Solo#485"),
                    None,
                    "Private store partial-sell or post-quit stale revision check failed",
                    Some(err),
                ),
            }

            // Group 6 (isolated at the END of the session):
            // 1) private_store_manage_sell: full live sell setup (0x73 -> 0x77 -> 0x74), buyer 0x9b/0x79, exact SQLite delta, clean quit (0x76).
            let ps_manage_res: Result<String, String> = (|| {
                let id1 = c1.actor_id().ok_or_else(|| "missing c1 actor_id".to_string())?;
                teleport_and_appear(&mut c1, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, timeout)?;
                teleport_and_appear(&mut c2, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, timeout)?;
                admin_give_adena(&mut c2, CHAR_2, 2_000, timeout)?;
                admin_shop_buy(&mut c1, "supply-soulshots", Some(SOULSHOT_NG_ID), 3, timeout)?;
                let shot_oid = query_unequipped_item_obj_id_ro(&db_path, CHAR_1, SOULSHOT_NG_ID)?;
                let c1_adena0 = query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)?;
                let c2_adena0 = query_item_amount_ro(&db_path, CHAR_2, ADENA_ITEM_ID)?;
                let c1_shots0 = query_item_amount_ro(&db_path, CHAR_1, SOULSHOT_NG_ID)?;
                let c2_shots0 = query_item_amount_ro(&db_path, CHAR_2, SOULSHOT_NG_ID)?;

                let seq_ms = c1.next_seq();
                send_opcode_only(&mut c1, 0x73)?;
                c1.wait_packet(seq_ms, Duration::from_secs(3), |p| p.opcode == Some(0x9a))?;
                let seq_mt = c1.next_seq();
                c1.set_private_store_msg_sell("Layer3a Sell")?;
                c1.wait_packet(seq_mt, Duration::from_secs(3), |p| p.opcode == Some(0x9c))?;
                let seq_pub = c1.next_seq();
                c1.set_private_store_list_sell(false, &[(shot_oid, 2, 120)])?;
                c1.wait_packet(seq_pub, Duration::from_secs(3), |p| p.opcode == Some(0x9c))?;

                let buy_res: Result<(), String> = (|| {
                    select_target(&mut c2, id1, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, timeout)?;
                    let seq_list = c2.next_seq();
                    c2.action(id1, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, false)?;
                    let list_pkt = c2.wait_packet(seq_list, Duration::from_secs(3), |p| p.opcode == Some(0x9b))?;
                    let sl = decode_private_store_list_sell(&list_pkt.body)
                        .map_err(|e| format!("decode 0x9b: {e:?}"))?;
                    if sl.package_sale || !sl.items.iter().any(|&(oid, _, qty, pr)| oid == shot_oid && qty == 2 && pr == 120) {
                        return Err(format!("unexpected 0x9b sell payload: {sl:?}"));
                    }
                    let seq_i1 = c1.next_seq();
                    let seq_i2 = c2.next_seq();
                    c2.private_store_buy(id1, &[(shot_oid, 1, 120)])?;
                    c1.wait_packet(seq_i1, Duration::from_secs(3), |p| p.opcode == Some(0x1b))?;
                    c2.wait_packet(seq_i2, Duration::from_secs(3), |p| p.opcode == Some(0x1b))?;
                    let c1_adena1 = query_item_amount_ro(&db_path, CHAR_1, ADENA_ITEM_ID)?;
                    let c2_adena1 = query_item_amount_ro(&db_path, CHAR_2, ADENA_ITEM_ID)?;
                    let c1_shots1 = query_item_amount_ro(&db_path, CHAR_1, SOULSHOT_NG_ID)?;
                    let c2_shots1 = query_item_amount_ro(&db_path, CHAR_2, SOULSHOT_NG_ID)?;
                    if c1_adena1 - c1_adena0 != 120
                        || c2_adena0 - c2_adena1 != 120
                        || c1_shots0 - c1_shots1 != 1
                        || c2_shots1 - c2_shots0 != 1
                    {
                        return Err(format!(
                            "sell store SQLite mismatch: adena c1 {c1_adena0}->{c1_adena1} c2 {c2_adena0}->{c2_adena1} shots c1 {c1_shots0}->{c1_shots1} c2 {c2_shots0}->{c2_shots1}"
                        ));
                    }
                    Ok(())
                })();
                let seq_q = c1.next_seq();
                let quit_ok = send_opcode_only(&mut c1, 0x76);
                let ui_q = wait_user_info_store_type(&mut c1, seq_q, id1, 0, Duration::from_secs(3));
                buy_res?;
                quit_ok?;
                ui_q?;
                Ok("Private sell store setup (0x73/0x77/0x74), buyer 0x9b/0x79 (+120/-120 adena, -1/+1 shot), and clean quit (0x76) passed".to_string())
            })();
            match ps_manage_res {
                Ok(msg) => ctx.pass(
                    "clans_economy_endgame::private_store_manage_sell",
                    GROUP_ECON,
                    msg,
                ),
                Err(err) => ctx.fail(
                    "clans_economy_endgame::private_store_manage_sell",
                    GROUP_ECON,
                    Some("TON14/L2Solo#485"),
                    None,
                    "Private store live sell lifecycle failed",
                    Some(err),
                ),
            }

            // 2) private_store_buy_package: Buy store (0x90-0x96) + Package Sell (store_type=8).
            let mut c1_slot = Some(c1);
            let mut c2_slot = Some(c2);
            match run_private_store_buy_package(game_port, &mut c1_slot, &mut c2_slot, &db_path, timeout) {
                Ok(msg) => ctx.pass(
                    "clans_economy_endgame::private_store_buy_package",
                    GROUP_ECON,
                    msg,
                ),
                Err(err) => ctx.fail(
                    "clans_economy_endgame::private_store_buy_package",
                    GROUP_ECON,
                    Some("TON14/L2Solo#492"),
                    None,
                    "Private Store Buy or Package Sell check failed",
                    Some(err),
                ),
            }
            let (Some(mut c1), Some(mut c2)) = (c1_slot.take(), c2_slot.take()) else {
                aborted_check = Some("clans_economy_endgame::private_store_buy_package");
                if let Some(mut c) = c1_slot.take() {
                    c.logout_graceful(Duration::from_secs(2));
                }
                if let Some(mut c) = c2_slot.take() {
                    c.logout_graceful(Duration::from_secs(2));
                }
                break 'session;
            };

            // 3) Regression pin for real server bug TON14/L2Solo#485 (quit_sell_store never clears session.private_store = None).
            let seq_ps = c1.next_seq();
            let ps_res = send_opcode_only(&mut c1, 0x73)
                .and_then(|()| c1.wait_packet(seq_ps, Duration::from_secs(3), |p| p.opcode == Some(0x9a)).map(|_| ()));
            let quit_res = send_opcode_only(&mut c1, 0x76);
            c1.pump(Duration::from_millis(150));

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
                let retp_res = teleport_and_appear(&mut c1, GIRAN_RENDEZVOUS.0, GIRAN_RENDEZVOUS.1, GIRAN_RENDEZVOUS.2, timeout);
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
                                        Some(format!("quit_sell_store leaves session.private_store set (c2={post_quit_res:?}, c1_0x25={})", c1_af.is_ok())),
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

            if let Err(err) = c1.logout_and_close_ack(timeout) {
                ctx.fail(
                    "clans_economy_endgame::c1_logout_ack",
                    GROUP_ECON,
                    None,
                    None,
                    "c1 oracle client failed LogoutSuccess (0x7e) acknowledgment",
                    Some(err),
                );
            }
            if let Err(err) = c2.logout_and_close_ack(timeout) {
                ctx.fail(
                    "clans_economy_endgame::c2_logout_ack",
                    GROUP_ECON,
                    None,
                    None,
                    "c2 oracle client failed LogoutSuccess (0x7e) acknowledgment",
                    Some(err),
                );
            }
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

    let run_raid_bal = config.check_filter.is_none()
        || config.matches_check("clans_economy_endgame::raid_entity_balance_audit");
    if run_raid_bal {
        let final_res: Result<String, String> = (|| match raid_bal_true_res {
            Some(Ok((true_msg, catalog, raw_hps))) => {
                let raw_msg = run_raid_boss_balance_raw_default_control(config, &catalog, raw_hps, timeout)?;
                Ok(format!("{true_msg}; {raw_msg}"))
            }
            Some(Err(err)) => Err(err),
            None => Err("raid_entity_balance_audit did not execute inside live session".to_string()),
        })();
        match final_res {
            Ok(msg) => ctx.pass_with_rule(
                "clans_economy_endgame::raid_entity_balance_audit",
                GROUP_ENDGAME,
                "npc.raid_entity_balance",
                msg,
            ),
            Err(err) => ctx.fail(
                "clans_economy_endgame::raid_entity_balance_audit",
                GROUP_ENDGAME,
                None,
                Some("npc.raid_entity_balance"),
                "Raid entity balance vector, live 0.75x scaling/AI, or raw default control failed",
                Some(err),
            ),
        }
    }

    if config.check_filter.is_none()
        || config.matches_check("clans_economy_endgame::clan_war_lifecycle")
    {
        match (deferred_war_base_res, run_isolated_clan_war_lifecycle_e2e(config, timeout)) {
            (Some(Ok((war_n, true, wiring_detail))), Ok(full_war_msg)) => ctx.pass_with_rule(
                "clans_economy_endgame::clan_war_lifecycle",
                GROUP_CLAN,
                "clan_war.period_and_cooldown",
                format!("clan_war_vecs={war_n}; unknown+level-2 refused; {full_war_msg}; {wiring_detail}"),
            ),
            (Some(Ok((_, false, wiring_detail))), _) => ctx.fail(
                "clans_economy_endgame::clan_war_lifecycle",
                GROUP_CLAN,
                Some("TON14/L2Solo#364"),
                Some("clan_war.period_and_cooldown"),
                "Layer-1 server does not wire C4 clan-war timeout/re-declare cooldown rules",
                Some(wiring_detail),
            ),
            (base, iso) => ctx.fail(
                "clans_economy_endgame::clan_war_lifecycle",
                GROUP_CLAN,
                Some("TON14/L2Solo#364"),
                Some("clan_war.period_and_cooldown"),
                "Clan war vector audit, live lifecycle, or 24h timeout check failed",
                Some(format!("base={base:?} iso={iso:?}")),
            ),
        }
    }

    let run_siege_checks = config.check_filter.is_none()
        || config.matches_check("clans_economy_endgame::siege_herald_clanless_rejected")
        || config.matches_check("clans_economy_endgame::siege_db_clean");
    if run_siege_checks {
        let iso_siege = run_isolated_siege_lifecycle_e2e(config, timeout);
        if config.check_filter.is_none()
            || config.matches_check("clans_economy_endgame::siege_herald_clanless_rejected")
        {
            match (&deferred_herald_base_res, &iso_siege) {
                (Some(Ok(())), Ok((herald_msg, _))) => ctx.pass_with_rule(
                    "clans_economy_endgame::siege_herald_clanless_rejected",
                    GROUP_CLAN,
                    "siege.artifacts_and_capture",
                    format!("main clanless refusal OK; {herald_msg}"),
                ),
                (base, iso) => ctx.fail(
                    "clans_economy_endgame::siege_herald_clanless_rejected",
                    GROUP_CLAN,
                    None,
                    Some("siege.artifacts_and_capture"),
                    "Gludio Siege Herald registration/capture lifecycle check failed",
                    Some(format!("base={base:?} iso={iso:?}")),
                ),
            }
        }
        if config.check_filter.is_none()
            || config.matches_check("clans_economy_endgame::siege_db_clean")
        {
            match (&deferred_siege_db_zero_res, &iso_siege) {
                (Some(Ok(0)), Ok((_, db_msg))) => ctx.pass_with_rule(
                    "clans_economy_endgame::siege_db_clean",
                    GROUP_CLAN,
                    "siege.artifacts_and_capture",
                    format!("main fresh DB=0 rows; {db_msg}"),
                ),
                (base, iso) => ctx.fail(
                    "clans_economy_endgame::siege_db_clean",
                    GROUP_CLAN,
                    None,
                    Some("siege.artifacts_and_capture"),
                    "castle_sieges clean boot or state transition check failed",
                    Some(format!("base={base:?} iso={iso:?}")),
                ),
            }
        }
    }

    if config.matches_check("clans_economy_endgame::shop_castle_tax") {
        let combined = match deferred_shop_tax_ownerless_outer {
            Some(Ok(ownerless_msg)) => verify_helvetia_positive_castle_tax_live(config, &mut ctx, timeout)
                .map(|pos_msg| format!("{ownerless_msg}; {pos_msg}")),
            Some(Err(err)) => Err(err),
            None => Err("clans_economy_endgame::shop_castle_tax ownerless phase did not execute".to_string()),
        };
        match combined {
            Ok(msg) => ctx.pass_with_rule(
                "clans_economy_endgame::shop_castle_tax",
                GROUP_ECON,
                "shop.castle_tax",
                msg,
            ),
            Err(err) => ctx.fail(
                "clans_economy_endgame::shop_castle_tax",
                GROUP_ECON,
                Some("TON14/L2Solo#359"),
                Some("shop.castle_tax"),
                "Castle tax vector audit or live NPC shop tax check failed",
                Some(err),
            ),
        }
    }

    finalize_result(ctx, config, aborted_check, start)
}

fn read_castle_finance_ro_local(
    db_path: &Path,
    castle_id: i64,
) -> Result<(Option<i64>, Option<i64>, i64, i64), String> {
    let conn = open_db_readonly(db_path)?;
    let raw: Option<String> = conn
        .query_row(
            "SELECT state FROM castle_sieges WHERE castleId = ?1",
            rusqlite::params![castle_id],
            |r| r.get(0),
        )
        .ok();
    let (owner, tax, treasury) = if let Some(json_raw) = raw {
        let val: Value =
            serde_json::from_str(&json_raw).map_err(|e| format!("castle state json: {e}"))?;
        let owner = val.get("ownerClanId").and_then(Value::as_i64);
        let res = val.get("residence");
        let tax = res.and_then(|r| r.get("tax")).and_then(Value::as_i64);
        let treasury = res
            .and_then(|r| r.get("treasury"))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        (owner, tax, treasury)
    } else {
        (None, None, 0)
    };
    let income_sum: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(amount), 0) FROM castle_tax_income WHERE castleId = ?1",
            rusqlite::params![castle_id],
            |r| r.get(0),
        )
        .map_err(|e| format!("castle_tax_income sum: {e}"))?;
    Ok((owner, tax, treasury, income_sum))
}

fn verify_helvetia_positive_castle_tax_live(
    config: &OracleConfig,
    ctx: &mut OracleCtx,
    timeout: Duration,
) -> Result<String, String> {
    use crate::oracles::parity_helpers::{admin_set_level, open_admin_panel, spawn_parity_harness};

    let (mut harness, game_port) = spawn_parity_harness(config, "l2-oracle-econ-tax-", false)?;
    let db_path = harness.db_path().to_path_buf();

    const ACC_1: &str = "headless_st1";
    const CHAR_1: &str = "HeadlessSt1";
    const ACC_2: &str = "headless_st2";
    const CHAR_2: &str = "HeadlessSt2";
    const GRAND_MASTER_BITZ_ID: i32 = 7026;
    const GRAND_MASTER_BITZ_SPOT: (i32, i32, i32) = (-83_326, 242_964, -3_718);
    const GIRAN_CHAMBERLAIN_ID: i32 = 12_152;
    const GIRAN_CHAMBERLAIN_SPOT: (i32, i32, i32) = (117_110, 144_970, -2_544);
    const GIRAN_CASTLE_ID: i64 = 3;

    let res: Result<String, String> = (|| {
        ensure_char(game_port, ACC_1, CHAR_1, timeout)?;
        ensure_char(game_port, ACC_2, CHAR_2, timeout)?;
        let (mut t1, _) = login_and_read(game_port, ACC_1, true, 300, timeout)?;
        let (mut t2, _) = match login_and_read(game_port, ACC_2, true, 300, timeout) {
            Ok(pair) => pair,
            Err(e) => {
                t1.close_now();
                return Err(e);
            }
        };

        let inner: Result<String, String> = (|| {
            admin_give_adena(&mut t1, CHAR_1, 500_000, timeout)?;
            admin_give_adena(&mut t2, CHAR_2, 500_000, timeout)?;

            // Pick an ownerless Helvetia item with base_price >= 100 so 15% and 10% floor taxes are strictly > 0.
            let _ = talk_to_template_at(
                &mut t2,
                GIRAN_GROCERY_HELVETIA_ID,
                GIRAN_GROCERY_SPOT.0,
                GIRAN_GROCERY_SPOT.1,
                GIRAN_GROCERY_SPOT.2,
                timeout,
            )?;
            let sq = t2.next_seq();
            t2.bypass("buy-shop npc")?;
            let p_list0 = t2.wait_packet(sq, timeout, |p| p.opcode == Some(0x11))?;
            let _ = t2.wait_packet(p_list0.seq.saturating_add(1), timeout, |p| p.opcode == Some(0x25))?;
            let (_, entries0) = decode_purchase_list_entries(&p_list0.body)?;
            let &(item_id, base_price) = entries0
                .iter()
                .find(|&&(_, p)| p >= 100 && p <= 50_000)
                .ok_or_else(|| "Helvetia has no item in [100, 50000] for positive tax check".to_string())?;
            let (own0, _, tr0, inc0) = read_castle_finance_ro_local(&db_path, GIRAN_CASTLE_ID)?;
            if own0.is_some() || tr0 != 0 || inc0 != 0 {
                return Err(format!("Giran baseline not ownerless/empty: own={own0:?} tr={tr0} inc={inc0}"));
            }

            // Non-admin guard: active_admin_panel cleared by NPC talk; admin-castle-owner must fail.
            let _ = talk_to_template_at(
                &mut t1,
                GIRAN_GROCERY_HELVETIA_ID,
                GIRAN_GROCERY_SPOT.0,
                GIRAN_GROCERY_SPOT.1,
                GIRAN_GROCERY_SPOT.2,
                timeout,
            )?;
            let sq = t1.next_seq();
            t1.bypass(&format!("admin-castle-owner {GIRAN_CASTLE_ID} 15"))?;
            t1.wait_packet(sq, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| format!("admin-castle-owner without .admin open not refused 0x25: {e}"))?;

            // Create ShopTaxClan via Bitz and assign Giran (3) at 15% tax via .admin sandbox.
            admin_set_level(&mut t1, 20, timeout)?;
            let _ = talk_to_template_at(
                &mut t1,
                GRAND_MASTER_BITZ_ID,
                GRAND_MASTER_BITZ_SPOT.0,
                GRAND_MASTER_BITZ_SPOT.1,
                GRAND_MASTER_BITZ_SPOT.2,
                timeout,
            )?;
            let sq = t1.next_seq();
            t1.bypass("clan create ShopTaxClan")?;
            let p_clan = t1.wait_packet(sq, timeout, |p| p.opcode == Some(0x0f))?;
            let h_clan = decode_npc_html_message(&p_clan.body).map_err(|e| format!("decode clan html: {e}"))?;
            if !h_clan.html.contains("ShopTaxClan") || !h_clan.html.contains("has been created") {
                return Err(format!("ShopTaxClan creation HTML unexpected: {}", h_clan.html));
            }
            let conn = open_db_readonly(&db_path)?;
            let clan_id: i64 = conn
                .query_row(
                    "SELECT id FROM clans WHERE name = ?1",
                    rusqlite::params!["ShopTaxClan"],
                    |r| r.get(0),
                )
                .map_err(|e| format!("read ShopTaxClan id: {e}"))?;
            drop(conn);
            open_admin_panel(&mut t1, timeout)?;
            let sq = t1.next_seq();
            t1.bypass(&format!("admin-castle-owner {GIRAN_CASTLE_ID} 15"))?;
            let _ = t1.wait_packet(sq, timeout, |p| p.opcode == Some(0x0f))?;
            let (own15, tax15, tr15, inc15) = read_castle_finance_ro_local(&db_path, GIRAN_CASTLE_ID)?;
            if own15 != Some(clan_id) || tax15 != Some(15) || tr15 != 0 || inc15 != 0 {
                return Err(format!("Giran 15% assignment mismatch: own={own15:?} tax={tax15:?} tr={tr15} inc={inc15}"));
            }

            // Verify Helvetia 15% display price (> base_price).
            let _ = talk_to_template_at(
                &mut t2,
                GIRAN_GROCERY_HELVETIA_ID,
                GIRAN_GROCERY_SPOT.0,
                GIRAN_GROCERY_SPOT.1,
                GIRAN_GROCERY_SPOT.2,
                timeout,
            )?;
            let sq = t2.next_seq();
            t2.bypass("buy-shop npc")?;
            let p_list15 = t2.wait_packet(sq, timeout, |p| p.opcode == Some(0x11))?;
            let _ = t2.wait_packet(p_list15.seq.saturating_add(1), timeout, |p| p.opcode == Some(0x25))?;
            let (list15_id, entries15) = decode_purchase_list_entries(&p_list15.body)?;
            let p15 = entries15
                .iter()
                .find(|&&(id, _)| id == item_id)
                .ok_or_else(|| format!("Helvetia 15% list missing item {item_id}"))?
                .1;
            let exp_p15 = display_price_at_rate(base_price, 15);
            if p15 != exp_p15 || p15 <= base_price {
                return Err(format!("Helvetia 15% price mismatch item={item_id}: got={p15} exp={exp_p15} base={base_price}"));
            }

            // Stale-quote negative control: change Giran tax 15% -> 10% via Chamberlain Saul (12152) while t2 holds list15 open.
            let t2_ad_pre = query_item_amount_ro(&db_path, CHAR_2, ADENA_ITEM_ID)?;
            let t2_qty_pre = query_item_amount_ro(&db_path, CHAR_2, item_id)?;
            let ch_html = talk_to_template_at(
                &mut t1,
                GIRAN_CHAMBERLAIN_ID,
                GIRAN_CHAMBERLAIN_SPOT.0,
                GIRAN_CHAMBERLAIN_SPOT.1,
                GIRAN_CHAMBERLAIN_SPOT.2,
                timeout,
            )?;
            if !ch_html.contains("Tax rate: 15%") {
                return Err(format!("Giran Chamberlain HTML missing Tax rate: 15%: {ch_html}"));
            }
            let sq = t1.next_seq();
            t1.bypass("castle-chamberlain tax 10")?;
            let p_tax10 = t1.wait_packet(sq, timeout, |p| p.opcode == Some(0x0f))?;
            let h_tax10 = decode_npc_html_message(&p_tax10.body).map_err(|e| format!("decode tax10 html: {e}"))?;
            if !h_tax10.html.contains("Tax rate: 10%") {
                return Err(format!("Giran Chamberlain did not switch to 10%: {}", h_tax10.html));
            }
            let sq = t2.next_seq();
            send_purchase(&mut t2, list15_id, item_id, 1)?;
            let p_stale = t2.wait_packet(sq, timeout, |p| {
                p.opcode == Some(0x4a)
                    && decode_speak(&p.body).is_ok_and(|sp| sp.text.contains("shop quote has changed"))
            })?;
            let _ = t2.wait_packet(p_stale.seq.saturating_add(1), timeout, |p| p.opcode == Some(0x25))?;
            let (_, _, tr_stale, inc_stale) = read_castle_finance_ro_local(&db_path, GIRAN_CASTLE_ID)?;
            if query_item_amount_ro(&db_path, CHAR_2, ADENA_ITEM_ID)? != t2_ad_pre
                || query_item_amount_ro(&db_path, CHAR_2, item_id)? != t2_qty_pre
                || tr_stale != 0
                || inc_stale != 0
            {
                return Err("Helvetia stale-quote buy mutated player or treasury state".to_string());
            }

            // Reopen Helvetia at 10% tax, reject bogus item, then buy 1x and verify treasury + income ledger.
            let _ = talk_to_template_at(
                &mut t2,
                GIRAN_GROCERY_HELVETIA_ID,
                GIRAN_GROCERY_SPOT.0,
                GIRAN_GROCERY_SPOT.1,
                GIRAN_GROCERY_SPOT.2,
                timeout,
            )?;
            let sq = t2.next_seq();
            t2.bypass("buy-shop npc")?;
            let p_list10 = t2.wait_packet(sq, timeout, |p| p.opcode == Some(0x11))?;
            let _ = t2.wait_packet(p_list10.seq.saturating_add(1), timeout, |p| p.opcode == Some(0x25))?;
            let (list10_id, entries10) = decode_purchase_list_entries(&p_list10.body)?;
            let p10 = entries10
                .iter()
                .find(|&&(id, _)| id == item_id)
                .ok_or_else(|| format!("Helvetia 10% list missing item {item_id}"))?
                .1;
            let exp_tax10 = (base_price * 10) / 100;
            let exp_p10 = base_price + exp_tax10;
            if p10 != exp_p10 || exp_tax10 <= 0 {
                return Err(format!("Helvetia 10% price mismatch item={item_id}: got={p10} exp={exp_p10} tax={exp_tax10}"));
            }
            let sq_bad = t2.next_seq();
            send_purchase(&mut t2, list10_id, 999_999, 1)?;
            let p_bad = t2.wait_packet(sq_bad, timeout, |p| {
                p.opcode == Some(0x4a)
                    && decode_speak(&p.body).is_ok_and(|sp| sp.text.contains("Unknown shop item"))
            })?;
            let _ = t2.wait_packet(p_bad.seq.saturating_add(1), timeout, |p| p.opcode == Some(0x25))?;
            let (_, _, tr_bad, inc_bad) = read_castle_finance_ro_local(&db_path, GIRAN_CASTLE_ID)?;
            if tr_bad != 0 || inc_bad != 0 {
                return Err(format!("taxed bogus item mutated treasury: tr={tr_bad} inc={inc_bad}"));
            }

            let sq_buy = t2.next_seq();
            send_purchase(&mut t2, list10_id, item_id, 1)?;
            let _ = t2.wait_packet(sq_buy, timeout, |p| p.opcode == Some(0x1b))?;
            let t2_ad_post = query_item_amount_ro(&db_path, CHAR_2, ADENA_ITEM_ID)?;
            let t2_qty_post = query_item_amount_ro(&db_path, CHAR_2, item_id)?;
            let (_, _, tr10, inc10) = read_castle_finance_ro_local(&db_path, GIRAN_CASTLE_ID)?;
            if t2_ad_pre - t2_ad_post != exp_p10
                || t2_qty_post - t2_qty_pre != 1
                || tr10 != exp_tax10
                || inc10 != exp_tax10
            {
                return Err(format!(
                    "Helvetia 10% taxed buy mismatch: delta={} exp={exp_p10} qty={t2_qty_pre}->{t2_qty_post} tr={tr10} inc={inc10} exp_tax={exp_tax10}",
                    t2_ad_pre - t2_ad_post
                ));
            }
            Ok(format!(
                "Helvetia(7081) Giran positive tax live: item={item_id} base={base_price} -> 15%={exp_p15} -> stale-quote refused -> 10%={exp_p10} (tax={exp_tax10}), bogus item refused, treasury={tr10} income={inc10}"
            ))
        })();

        t1.logout_graceful(Duration::from_secs(2));
        t2.logout_graceful(Duration::from_secs(2));
        inner
    })();

    let stop = harness.stop_keep_db();
    if !stop.clean {
        ctx.server_log_tail = Some(stop.log_full.clone());
        return Err(format!("Helvetia positive-tax harness shutdown unclean: {}", stop.log_full));
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn econ_and_clan_pure_core_audits_pass_against_repo_vectors() {
        let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(std::path::Path::parent)
            .expect("repo root")
            .to_path_buf();
        let vectors_dir = repo_root.join("verification").join("c4").join("oracle-vectors");
        let cfg = OracleConfig {
            data_dir: repo_root.join("data"),
            repo_root,
            binary_path: std::path::PathBuf::new(),
            timeout: Duration::from_secs(5),
            check_filter: None,
            progress: false,
            server_slots: OracleConfig::default_server_slots(),
        };
        assert_eq!(audit_drop_instance_vectors(&vectors_dir).unwrap(), 14);
        assert_eq!(audit_shop_tax_vectors(&vectors_dir).unwrap(), 54);
        assert_eq!(audit_manor_vectors(&vectors_dir).unwrap(), 38);
        let (mem_n, scope_n) = audit_party_vectors(&vectors_dir).unwrap();
        assert_eq!(mem_n, 30);
        assert_eq!(scope_n, 4);
        assert_eq!(audit_clan_level_vectors(&vectors_dir).unwrap(), 13);
        assert_eq!(audit_siege_artifact_vectors(&vectors_dir).unwrap(), 15);
        assert_eq!(audit_siege_hq_vectors(&vectors_dir).unwrap(), 17);
        let (war_n, ally_n) = audit_clan_war_and_ally_vectors(&vectors_dir).unwrap();
        assert_eq!(war_n, 4);
        assert_eq!(ally_n, 7);
        assert_eq!(audit_arena_giran_zone_vectors(&vectors_dir).unwrap(), 12);
        assert_eq!(
            audit_olympiad_and_noblesse_vectors(&vectors_dir).unwrap(),
            ((14, 2), (14, 4), (8, 8))
        );
        assert_eq!(
            audit_seven_signs_vectors(&vectors_dir).unwrap(),
            ((12, 0), (7, 1), (6, 0), (4, 1))
        );
        assert_eq!(
            audit_fishing_and_rift_vectors(&cfg).unwrap(),
            ((25, 0), (8, 0))
        );
        audit_grand_boss_catalog(&cfg).unwrap();
        assert_eq!(audit_raid_entity_balance_vectors(&cfg).unwrap(), (8, 0));
        let rb_cat = audit_raid_boss_spawns_catalog(&cfg.data_dir).unwrap();
        assert_eq!(rb_cat.standard_count, 174);
        assert_eq!(rb_cat.low_level_count, 5);
        assert_eq!(rb_cat.minion_row_count, 284);
        assert!(audit_clan_hall_functions_and_support(&cfg).is_ok());
        assert!(audit_recipe_catalog_present(&cfg).is_ok());
        assert!(audit_recipe_snapshot(&cfg).is_ok());
        // Must either report clean 0 drift or explicit numeric drift (never missing files/parse errors).
        match audit_shop_price_and_item_snapshot(&cfg) {
            Ok(msg) => assert!(msg.contains("0 price/weight drift"), "unexpected ok: {msg}"),
            Err(err) => assert!(
                err.contains("price_mismatches=") && err.contains("weight_mismatches="),
                "unexpected item/shop audit error: {err}"
            ),
        }
        // Verify decode_private_store_list_sell_qty matches encode_private_store_list_sell row layout.
        let mut ps9b = vec![0x9bu8];
        ps9b.extend_from_slice(&2_000_000i32.to_le_bytes()); // seller_id
        ps9b.extend_from_slice(&0i32.to_le_bytes()); // package_sale
        ps9b.extend_from_slice(&10_000u32.to_le_bytes()); // adena
        ps9b.extend_from_slice(&1i32.to_le_bytes()); // count
        let mut row = [0u8; 34];
        row[0..4].copy_from_slice(&4i32.to_le_bytes()); // class2
        row[4..8].copy_from_slice(&4_000_014i32.to_le_bytes()); // object_id
        row[8..12].copy_from_slice(&1835i32.to_le_bytes()); // self_id
        row[12..16].copy_from_slice(&2u32.to_le_bytes()); // qty
        ps9b.extend_from_slice(&row);
        assert_eq!(decode_private_store_list_sell_qty(&ps9b, 4_000_014).unwrap(), Some(2));
        assert_eq!(decode_private_store_list_sell_qty(&ps9b, 9_999_999).unwrap(), None);
        assert!(decode_private_store_list_sell_qty(&ps9b[..30], 4_000_014).is_err());
        // Verify decode_purchase_list_entries handles unsigned u32 prices > i32::MAX and rejects truncation.
        let mut pl = vec![0x11u8, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0];
        pl.resize(11 + 32, 0);
        pl[11 + 6..11 + 10].copy_from_slice(&42i32.to_le_bytes());
        pl[11 + 28..11 + 32].copy_from_slice(&3_000_000_000u32.to_le_bytes());
        let (lid, entries) = decode_purchase_list_entries(&pl).unwrap();
        assert_eq!(lid, 1);
        assert_eq!(entries, vec![(42, 3_000_000_000)]);
        assert!(decode_purchase_list_entries(&pl[..20]).is_err());

        // Verify finalize_result retains fail-only guards, aborted_check failures, and fails unexecuted matched checks.
        let make_cfg = |filter: &str| OracleConfig {
            data_dir: cfg.data_dir.clone(),
            repo_root: cfg.repo_root.clone(),
            binary_path: std::path::PathBuf::from("unused"),
            timeout: Duration::from_secs(1),
            check_filter: Some(filter.to_string()),
            progress: false,
            server_slots: OracleConfig::default_server_slots(),
        };
        let mut ctx_mixed_login = OracleCtx::new("clans_economy_endgame");
        ctx_mixed_login.pass("clans_economy_endgame::recipe_catalog_present", GROUP_ECON, "ok");
        ctx_mixed_login.fail("clans_economy_endgame::login", GROUP_ECON, None, None, "login failed", None);
        let res_login = finalize_result(ctx_mixed_login, &make_cfg("recipe"), None, Instant::now());
        assert!(res_login.fail_count >= 3, "expected login + 2 unexecuted recipe checks to fail: {res_login:?}");
        assert!(res_login.checks.iter().any(|c| c.id == "clans_economy_endgame::login" && c.status == crate::oracles::OracleStatus::Fail));
        assert!(res_login.checks.iter().any(|c| c.id == "clans_economy_endgame::recipe_catalog_audit" && c.status == crate::oracles::OracleStatus::Fail));
        assert!(res_login.checks.iter().any(|c| c.id == "clans_economy_endgame::recipe_book_open_positive" && c.status == crate::oracles::OracleStatus::Fail));

        let mut ctx_logout = OracleCtx::new("clans_economy_endgame");
        ctx_logout.pass("clans_economy_endgame::fishing_activity", GROUP_ENDGAME, "ok");
        ctx_logout.fail("clans_economy_endgame::c1_logout_ack", GROUP_ECON, None, None, "logout failed", None);
        let res_logout = finalize_result(ctx_logout, &make_cfg("fishing_activity"), None, Instant::now());
        assert_eq!(res_logout.pass_count, 1);
        assert_eq!(res_logout.fail_count, 1);
        assert!(res_logout.checks.iter().any(|c| c.id == "clans_economy_endgame::c1_logout_ack" && c.status == crate::oracles::OracleStatus::Fail));

        let mut ctx_abort = OracleCtx::new("clans_economy_endgame");
        ctx_abort.pass("clans_economy_endgame::recipe_catalog_present", GROUP_ECON, "ok");
        ctx_abort.fail("clans_economy_endgame::p2p_trade_commit_cancel", GROUP_ECON, None, None, "relog aborted", None);
        let res_abort = finalize_result(
            ctx_abort,
            &make_cfg("recipe_catalog"),
            Some("clans_economy_endgame::p2p_trade_commit_cancel"),
            Instant::now(),
        );
        assert_eq!(res_abort.pass_count, 1);
        assert_eq!(res_abort.fail_count, 2);
        assert!(res_abort.checks.iter().any(|c| c.id == "clans_economy_endgame::p2p_trade_commit_cancel" && c.status == crate::oracles::OracleStatus::Fail));
        assert!(res_abort.checks.iter().any(|c| c.id == "clans_economy_endgame::recipe_catalog_audit" && c.status == crate::oracles::OracleStatus::Fail));

        let mut ctx_ok = OracleCtx::new("clans_economy_endgame");
        ctx_ok.pass("clans_economy_endgame::recipe_catalog_present", GROUP_ECON, "ok");
        let res_ok = finalize_result(ctx_ok, &make_cfg("recipe_catalog_present"), None, Instant::now());
        assert_eq!(res_ok.pass_count, 1);
        assert_eq!(res_ok.fail_count, 0);
    }

    #[test]
    #[ignore = "requires built --no-default-features l2-server binary (set L2_ORACLE_BINARY)"]
    fn live_clans_economy_endgame_oracle() {
        let bin = std::env::var("L2_ORACLE_BINARY")
            .map(std::path::PathBuf::from)
            .expect("set L2_ORACLE_BINARY to built l2-server path");
        let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(std::path::Path::parent)
            .expect("repo root")
            .to_path_buf();
        let cfg = OracleConfig {
            data_dir: repo_root.join("data"),
            repo_root,
            binary_path: bin,
            timeout: Duration::from_secs(8),
            check_filter: None,
            progress: false,
            server_slots: OracleConfig::default_server_slots(),
        };
        let res = run(&cfg);
        println!(
            "CLANS_ECON_ENDGAME: pass={} fail={}",
            res.pass_count, res.fail_count
        );
        for c in &res.checks {
            println!("  [{:?}] {} — {} | {:?}", c.status, c.id, c.message, c.evidence);
        }
        let mut failed_ids: Vec<&str> = res
            .checks
            .iter()
            .filter(|c| c.status == crate::oracles::OracleStatus::Fail)
            .map(|c| c.id.as_str())
            .collect();
        failed_ids.sort_unstable();
        let mut expected_failed = vec![
            "clans_economy_endgame::seven_signs_priest_blessing",
            "clans_economy_endgame::item_shop_numeric_audit",
            "clans_economy_endgame::party_lifecycle",
            "clans_economy_endgame::siege_artifacts_capture",
        ];
        expected_failed.sort_unstable();
        assert_eq!(
            failed_ids, expected_failed,
            "unexpected failing checks: {failed_ids:?}"
        );
        assert!(res.pass_count >= 41);
        assert!(res
            .checks
            .iter()
            .all(|c| c.id != "clans_economy_endgame::clean_shutdown"));
    }

    #[test]
    fn raid_boss_spawn_catalog_rejects_corrupt_entries() {
        let base = std::env::temp_dir().join(format!(
            "l2-raid-cat-neg-{}",
            std::process::id()
        ));
        let write_fixture = |sub: &str, raid_flag: bool, respawn: i64, dup: bool, min_n: i64, max_n: i64| -> std::path::PathBuf {
            let dir = base.join(sub);
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("Npcs/Spawns")).unwrap();
            std::fs::create_dir_all(dir.join("Npcs/Minions")).unwrap();
            let tmpls = serde_json::json!([
                {"selfId": 10001, "template": {"raidBoss": raid_flag}},
                {"selfId": 10019, "template": {"raidBoss": true}},
                {"selfId": 10002, "template": {"raidBoss": false}}
            ]);
            std::fs::write(dir.join("Npcs/test.json"), tmpls.to_string()).unwrap();
            let mut std_spawns = vec![serde_json::json!({
                "selfId": 10001, "total": 1, "respawn": respawn, "bias": 0,
                "coords": [{"locX": 1, "locY": 2, "locZ": 3}]
            })];
            if dup {
                std_spawns.push(std_spawns[0].clone());
            }
            std::fs::write(
                dir.join("Npcs/Spawns/c4_raid_bosses.json"),
                serde_json::json!([{"spawns": std_spawns}]).to_string(),
            ).unwrap();
            std::fs::write(
                dir.join("Npcs/Spawns/c4_low_level_raid_bosses.json"),
                serde_json::json!([{"spawns": [{
                    "selfId": 10019, "total": 1, "respawn": 3600, "bias": 0,
                    "coords": [{"locX": 4, "locY": 5, "locZ": 6}]
                }]}]).to_string(),
            ).unwrap();
            std::fs::write(
                dir.join("Npcs/Minions/c4_raid_bosses.json"),
                serde_json::json!([{"bossId": 10001, "minionId": 10002, "min": min_n, "max": max_n}]).to_string(),
            ).unwrap();
            dir
        };
        let ok_dir = write_fixture("ok", true, 3600, false, 1, 2);
        assert!(audit_raid_boss_spawns_catalog(&ok_dir).is_ok());
        assert!(audit_raid_boss_spawns_catalog(&write_fixture("not_rb", false, 3600, false, 1, 2)).is_err());
        assert!(audit_raid_boss_spawns_catalog(&write_fixture("bad_respawn", true, 0, false, 1, 2)).is_err());
        assert!(audit_raid_boss_spawns_catalog(&write_fixture("dup_id", true, 3600, true, 1, 2)).is_err());
        assert!(audit_raid_boss_spawns_catalog(&write_fixture("bad_min_max", true, 3600, false, 3, 2)).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }
}
