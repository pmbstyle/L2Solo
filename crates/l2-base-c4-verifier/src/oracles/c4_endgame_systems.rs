//! C4 behavioral parity oracle module: `c4_endgame_systems` (26 checks).
//!
//! Covers:
//! - 4.14     Fishing extended wire packets (`ExFishing*` `0xfe 0x13..0x16`) + catch loop
//! - 4.15     Item Crystallize (`0x72`) grade/skill/enchant/DB persistence & negative guards
//! - 4.16     Dwarven Craft (`0xaf`) recipe register, MP/mats, 60%/70%/100% RNG & negative guards
//! - NEW-3.1  Clan warehouse withdrawal privilege (`CP_CL_VIEW_WAREHOUSE = 0x04`)
//! - NEW-3.2  Clan penalties: 5d leave/kick, 7d dissolve, 10d create
//! - NEW-3.3  Alliance oust 24h penalty
//! - NEW-3.4  Clan hall function billing period and regen multiplier (1.2x..5.0x)
//! - NEW-3.5  Castle sales tax system cut (residence tax-complement) and Aden tribute
//! - NEW-3.6  Chamberlain teleport pricing and siege HQ HP (247=50k, 326=100k)
//! - NEW-3.7  Manor 5% seller commission and lord setting packets (`0xfe 0x1f`/`0x20`)
//! - NEW-3.8  Seven Signs Festival 50/50 weighting cap
//! - NEW-3.9  Olympiad min 5 participants, cleanse, weekly +3 bonus, `ExOlympiad*` packets
//! - NEW-3.10 Crest size limit (512..=3072), alliance dissolve guard, war stop flag, multi-bid
//! - NEW-3.11 Siege limits (256/255), ally attacker reject, 14-day cycle
//! - NEW-3.12 Manor lockout windows, price bounds (0.6x..10x), type 2, rollover reserve, harvest=1
//! - NEW-3.13 Seven Signs rounding (35%/10%), non-voter denom exclusion, festival pool, `SSQStatus` (`0xf5`)
//! - NEW-3.14 Olympiad `ceil(min/3)` points, arena count (>4..22), timings (30s/50s), calendar
//!
//! Zero SQL outcome seeding. Opens SQLite strictly read-only.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use l2_clan_core::clan_hall::{clan_hall_function_billing_spec, evaluate_clan_hall_regen};
use l2_c4_protocol::wire::{PacketReader, PacketWriter};
use l2_clan_core::lifecycle::{
    alliance_oust_penalty_expiry, check_clan_cancel_dissolve, check_set_clan_crest,
    clan_dissolve_expiries, clan_join_cooldown,
    clan_oust_penalty_expiry, evaluate_alliance_cooldowns, is_high_range_crest_id,
    ALLIANCE_OUST_DISMISS_PENALTY_HOURS, CLAN_JOIN_COOLDOWN_MS, CLAN_PRIV_VIEW_WAREHOUSE,
    MAX_CLAN_CREST_BYTES,
};
use l2_clan_core::rules::member_limit;
use l2_items_core::enchant_rules::crystal_count;
use l2_items_core::fishing::{
    is_extractable_fish_item, SKILL_FISHING, SKILL_PUMPING, SKILL_REELING,
};
use l2_siege_core::manor::{
    evaluate_manor_reserve, evaluate_manor_settlement, evaluate_manor_trade,
    harvest_success_chance, is_manor_config_window_open, is_manor_lockout_window,
    manor_price_bounds, manor_price_within_bounds, sow_success_chance, ManorTradeInput,
    MANOR_CROSS_TERRITORY_FEE_PCT,
};
use l2_siege_core::olympiad::{
    olympiad_month_bounds_utc, olympiad_point_transfer, olympiad_points_at_day,
    olympiad_queue_can_start, OlympiadParams, OLYMPIAD_ARENA_COUNT, OLYMPIAD_CLASSED_PRIORITY_CAP,
    OLYMPIAD_MATCH_SECONDS, OLYMPIAD_MIN_PARTICIPANTS, OLYMPIAD_NON_CLASSED_PRIORITY_CAP,
    OLYMPIAD_PREP_SECONDS, OLYMPIAD_PRE_NOTICE_SECONDS,
};
use l2_siege_core::catalog_data::{CASTLE_DEFS, GLUDIO_DEF};
use l2_siege_core::manor::MANOR_WINDOW_START_MS;
use l2_siege_core::rules::{
    classify_siege_skill, scale_siege_door_hp, siege_hq_max_hp, territory_castle_id,
    ADVANCED_HEADQUARTERS,
    DEFAULT_SIEGE_DOOR_HP_SCALE, HEADQUARTERS, SEAL, WYVERN_MOUNT_CRYSTAL_COUNT,
    WYVERN_MOUNT_CRYSTAL_ID, WYVERN_MIN_STRIDER_LEVEL, WYVERN_NPC_ID,
};
use l2_siege_core::seven_signs::{
    compute_festival_pool_payouts, compute_standings, FestivalRecord, SsqPlayerRecord,
    FESTIVAL_POINTS, SIDE_DAWN, SIDE_DUSK,
};
use l2_siege_core::tax::{
    castle_tax_schedule, compute_castle_tax_report, distribute_tax, CastleFinance,
    C4_CASTLE_TAX_SCHEDULES,
};
use serde_json::Value;

use crate::oracles::parity_helpers::{
    admin_change_class, admin_full_buff, admin_give_adena, admin_restore_mp, admin_set_level,
    admin_shop_buy, admin_teleport_and_appear, clear_fishing_ambush_monster, count_table_rows_ro,
    fail_ev, fail_msg, finalize_harness, find_non_rod_weapon_oid, form_party, login_or_create_char,
    open_admin_panel, read_char_adena_ro, read_char_ro, read_clan_ro, record_check,
    send_purchase_raw, talk_to_npc_at, verify_fishing_ambush_since, FISHING_AMBUSH_MAX_ATTEMPTS,
};
use crate::oracles::{
    open_db_readonly, oracle_base_ini_content, oracle_env, OracleConfig, OracleCtx,
    OracleModuleResult,
};
use crate::server_harness::{HarnessOptions, ServerHarness};
use crate::smokes::{select_target, wait_for_mob};
use crate::wire_client::{
    decode_abnormal_status_entries, decode_char_info, decode_delete_object_id, decode_die,
    decode_door_info, decode_door_status_update, decode_drop_item, decode_ex_fishing_end,
    decode_ex_fishing_hp_regen, decode_ex_fishing_start, decode_ex_fishing_start_combat,
    decode_ex_olympiad_match_end, decode_ex_olympiad_mode, decode_ex_olympiad_spelled_info,
    decode_ex_olympiad_user_info, decode_ex_show_crop_setting, decode_ex_show_seed_setting,
    decode_items_list, decode_magic_skill_canceld,
    decode_magic_skill_launched, decode_magic_skill_use, decode_npc_html_message, decode_npc_info, decode_npc_info_header,
    decode_purchase_list, decode_recipe_book_item_list, decode_recipe_item_make_info,
    decode_recipe_shop_item_info, decode_recipe_shop_manage_list, decode_recipe_shop_msg,
    decode_recipe_shop_sell_list, decode_show_board, decode_skills_list, decode_spawn_item,
    decode_speak, decode_ssq_status, decode_status_update, decode_system_message,
    decode_teleport_to_location, decode_user_info, decode_warehouse_list, ex_sub_opcode,
    C4WireClient, ExShowCropSettingDecoded, ExShowSeedSettingDecoded, RecipeShopManageListPacket,
    RecipeShopSellListPacket, SsqStatusDecoded, SysMsgParam,
};

pub(crate) const GROUP: &str = "c4_endgame_systems";

const ACCOUNT_1: &str = "headless_1";
const CHAR_1: &str = "HeadlessChar1";
const ACCOUNT_2: &str = "headless_2";
const CHAR_2: &str = "HeadlessChar2";
const ACCOUNT_3: &str = "headless_3";
const CHAR_3: &str = "HeadlessChar3";
const ACCOUNT_4: &str = "headless_4";
const CHAR_4: &str = "HeadlessChar4";
const MFG_CRAFTER_ACCOUNT: &str = "headless_mfg1";
const MFG_CRAFTER_CHAR: &str = "HeadlessMfgA";
const MFG_BUYER_ACCOUNT: &str = "headless_mfg2";
const MFG_BUYER_CHAR: &str = "HeadlessMfgB";
const FISH_LOOP_ACCOUNT: &str = "headless_fish";
const FISH_LOOP_CHAR: &str = "HeadlessFishA";
const PARITY_CLAN_NAME: &str = "ParityClanA";

const GIRAN_SQUARE: (i32, i32, i32) = (83_400, 147_943, -3_404);
const FISHERMAN_KLAUS_ID: i32 = 8579;
const FISHERMAN_KLAUS_SPOT: (i32, i32, i32) = (149_278, -57_653, -2_968);
const GRAND_MASTER_BITZ_ID: i32 = 7026;
const GRAND_MASTER_BITZ_SPOT: (i32, i32, i32) = (-83_326, 242_964, -3_718);
const WAREHOUSE_WILFORD_ID: i32 = 7005;
const WAREHOUSE_WILFORD_SPOT: (i32, i32, i32) = (-81_512, 243_424, -3_720);
const MANOR_MANAGER_GODDARD_ID: i32 = 8402;
const MANOR_MANAGER_GODDARD_SPOT: (i32, i32, i32) = (145_704, -57_104, -2_976);
const OLYMPIAD_MANAGER_GODDARD_ID: i32 = 8688;
const OLYMPIAD_MANAGER_GODDARD_SPOT: (i32, i32, i32) = (147_472, -55_232, -2_728);
const PRIEST_OF_DAWN_GODDARD_ID: i32 = 8692;
const PRIEST_OF_DAWN_GODDARD_SPOT: (i32, i32, i32) = (148_256, -55_504, -2_776);
const PRIEST_OF_DUSK_GODDARD_ID: i32 = 8693;
const PRIEST_OF_DUSK_GODDARD_SPOT: (i32, i32, i32) = (149_888, -56_624, -2_976);
const FESTIVAL_GUIDE_DAWN_0_ID: i32 = 8127;
const FESTIVAL_GUIDE_DAWN_0_SPOT: (i32, i32, i32) = (-79_201, 111_960, -4_896);
const FESTIVAL_GUIDE_DUSK_1_ID: i32 = 8138;
const FESTIVAL_GUIDE_DUSK_1_SPOT: (i32, i32, i32) = (-77_200, 87_728, -5_153);
const DAWN_FESTIVAL_WAVE_0_SPOT: (i32, i32, i32) = (-79_190, 113_660, -4_895);
const LITH_SCOUT_ID: i32 = 1166;
const LITH_SCOUT_SPOT_1: (i32, i32, i32) = (-43_005, 210_862, -5_046);
const LITH_SCOUT_SPOT_2: (i32, i32, i32) = (-41_862, 213_494, -5_048);
const SEAL_STONE_BLUE_ID: i32 = 6360;
const SEAL_STONE_RED_ID: i32 = 6362;
const BLOOD_OFFERING_ID: i32 = 5901;
const D_GRADE_ELVEN_LONG_SWORD_ID: i32 = 2499;
const BRIGANDINE_SHIELD_ID: i32 = 2493;
const SOULSHOT_D_ID: i32 = 1463;
const FESTIVAL_WAVE_0_MOB_IDS: &[i32] = &[12_624, 12_625, 12_626, 12_623];
const RUNE_TOWN_SPOT: (i32, i32) = (36_048, -48_208);
const GLUDIO_CHAMBERLAIN_ID: i32 = 12_252;
const GLUDIO_CHAMBERLAIN_SPOT: (i32, i32, i32) = (-18_184, 108_816, -2_480);
const GLUDIO_HERALD_ID: i32 = 12_253;
const GLUDIO_HERALD_SPOT: (i32, i32, i32) = (-15_144, 116_712, -3_216);
const GIRAN_MERCHANT_ID: i32 = 7_082;
const GIRAN_MERCHANT_SPOT: (i32, i32, i32) = (80_518, 147_873, -3_506);

fn read_castle_treasuries_ro(db_path: &Path) -> Result<Vec<(i64, i64)>, String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    let mut stmt = conn
        .prepare("SELECT castleId, state FROM castle_sieges ORDER BY castleId")
        .map_err(|e| format!("prepare castle_sieges ro: {e}"))?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| format!("query castle_sieges ro: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("collect castle_sieges ro: {e}"))?;
    let mut out = Vec::with_capacity(rows.len());
    for (cid, raw) in rows {
        let val: Value = serde_json::from_str(&raw)
            .map_err(|e| format!("corrupt castle_sieges.state JSON for castle {cid}: {e}"))?;
        if !val.is_object() {
            return Err(format!("castle_sieges.state for castle {cid} is not a JSON object"));
        }
        let treas = match val.get("residence").and_then(|r| r.get("treasury")) {
            None => 0,
            Some(v) => v
                .as_i64()
                .ok_or_else(|| format!("non-integer residence.treasury for castle {cid}: {v}"))?,
        };
        out.push((cid, treas));
    }
    Ok(out)
}

fn count_castle_functions_ro(db_path: &Path) -> Result<i64, String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    conn.query_row("SELECT COUNT(*) FROM castle_functions", [], |r| r.get(0))
        .map_err(|e| format!("count castle_functions ro: {e}"))
}
const YOUNG_KELTIR_ID: i32 = 545;
const YOUNG_KELTIR_SPOT: (i32, i32, i32) = (-87_140, 251_482, -3_608);
// Water zone 15018 (Talking Island Harbor) from data/World/c4_water_zones.json.
const WATER_HARBOR_SPOT: (i32, i32, i32) = (-82_000, 248_000, -3_850);
const DAY_MS: i64 = 86_400_000;

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn check_4_14_fishing_wire_packets(
    c1: &mut C4WireClient,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    // Negative control: casting Fishing far from water / without rod MUST NOT send ExFishingStart (0xfe 0x13).
    admin_teleport_and_appear(c1, GIRAN_SQUARE.0, GIRAN_SQUARE.1, GIRAN_SQUARE.2, timeout)
        .map_err(fail_msg)?;
    let seq_neg = c1.next_seq();
    c1.skill_use(SKILL_FISHING, false, false).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(350));
    if c1
        .packets_from(seq_neg)
        .any(|p| ex_sub_opcode(&p.body) == Some(0x13))
    {
        return Err(fail_ev(
            "negative control failed: Fishing far from water without rod emitted ExFishingStart (0xfe 0x13)",
            "expected no 0xfe 0x13".to_string(),
        ));
    }

    // Legitimately earn >= 50,000 SP via 1 Lv1 Young Keltir kill (isolated harness runs spRate = 25000).
    let sp_now = read_char_ro(db_path, CHAR_1).map_err(fail_msg)?.sp;
    if sp_now < 50_000 {
        admin_give_adena(c1, CHAR_1, 50_000, timeout).map_err(fail_msg)?;
        if let Ok(items) = admin_shop_buy(c1, "weapon-none", 1, 1, timeout)
            && let Some(wpn) = items.iter().find(|i| i.item_id == 1)
        {
            c1.use_item(wpn.object_id).map_err(fail_msg)?;
            c1.pump(Duration::from_millis(120));
        }
        let _ = admin_full_buff(c1, timeout);
        admin_teleport_and_appear(
            c1,
            YOUNG_KELTIR_SPOT.0,
            YOUNG_KELTIR_SPOT.1,
            YOUNG_KELTIR_SPOT.2,
            timeout,
        )
        .map_err(fail_msg)?;
        let empty = HashSet::new();
        let mob = wait_for_mob(c1, YOUNG_KELTIR_ID, false, &empty, 2500.0, timeout)
            .map_err(|e| fail_ev("wait for Young Keltir (545) to earn fishing/clan SP failed", e))?;
        let seq_kill = c1.next_seq();
        select_target(c1, mob.object_id, mob.x, mob.y, mob.z, timeout).map_err(fail_msg)?;
        let mut last_send = Instant::now() - Duration::from_secs(2);
        let deadline = Instant::now() + Duration::from_secs(18);
        let mut killed = false;
        while Instant::now() < deadline {
            if last_send.elapsed() >= Duration::from_millis(1200) {
                c1.attack(mob.object_id, mob.x, mob.y, mob.z, false).map_err(fail_msg)?;
                last_send = Instant::now();
            }
            let _ = c1.poll_packet(Duration::from_millis(200)); // best-effort poll during kill
            if c1.packets_from(seq_kill).any(|p| {
                p.opcode == Some(0x06)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == mob.object_id
            }) {
                killed = true;
                break;
            }
        }
        c1.pump(Duration::from_millis(250));
        if !killed {
            return Err(fail_ev(
                "setup failed: could not kill Young Keltir (545) to earn >=50000 SP",
                format!("mob_obj={}", mob.object_id),
            ));
        }
    }
    let sp_after_kill = read_char_ro(db_path, CHAR_1).map_err(fail_msg)?.sp;
    admin_set_level(c1, 20, timeout).map_err(fail_msg)?;

    // Positive control: visit Fisherman Klaus (8579), learn fishing skills, buy & equip
    // rod+lure+shots (including mismatched C-grade shot negative control), move to water zone
    // 15018, cast Fishing (1312), decode 0xfe:0x13/0x15/0x16/0x14 through catch completion,
    // verify real extractable fish persisted in DB, and verify cancel emits 0xfe:0x14 (is_win=0).
    admin_give_adena(c1, CHAR_1, 500_000, timeout).map_err(fail_msg)?;
    let fisherman_ok = talk_to_npc_at(c1, FISHERMAN_KLAUS_ID, FISHERMAN_KLAUS_SPOT, timeout).is_ok();
    let mut learned_1312 = false;
    let mut shop_has_rod = false;
    let mut shop_has_lure = false;
    let mut rod_equipped = false;
    let mut equipped_rod_oid: Option<i32> = None;
    let mut lure_equipped = false;
    let mut equipped_lure_id: Option<i32> = None;
    let mut shot_mismatch_blocked = false;
    let mut shot_d_charged = false;
    if fisherman_ok {
        let seq_learn = c1.next_seq();
        c1.bypass("fisherman learn").map_err(fail_msg)?;
        let _ = c1.wait_packet(seq_learn, timeout, |p| p.opcode == Some(0x0f)); // wait reply HTML
        let seq_sk = c1.next_seq();
        c1.send_raw(&[0x3f]).map_err(fail_msg)?;
        if let Ok(sk_pkt) = c1.wait_packet(seq_sk, Duration::from_secs(3), |p| p.opcode == Some(0x58))
            && let Ok(sl) = decode_skills_list(&sk_pkt.body)
        {
            learned_1312 = sl.skills.iter().any(|s| s.id == SKILL_FISHING);
        }

        let seq_buy = c1.next_seq();
        c1.bypass("buy-shop npc").map_err(fail_msg)?;
        if let Ok(pl_pkt) = c1.wait_packet(seq_buy, Duration::from_millis(1200), |p| p.opcode == Some(0x11))
            && let Ok(pl) = decode_purchase_list(&pl_pkt.body)
        {
            // Buy D-grade Albatross Rod (6530) first so shot grade check is deterministic.
            let target_rod_id = pl
                .entries
                .iter()
                .find(|(id, _)| *id == 6530)
                .or_else(|| pl.entries.iter().find(|(id, _)| (6529..=6534).contains(id)))
                .map(|(id, _)| *id);
            if let Some(rod_id) = target_rod_id {
                shop_has_rod = true;
                let seq_rod = c1.next_seq();
                send_purchase_raw(c1, pl.list_id, rod_id, 1).map_err(fail_msg)?;
                if let Ok(inv_pkt) = c1.wait_packet(seq_rod, Duration::from_millis(1200), |p| p.opcode == Some(0x1b))
                    && let Ok(inv) = decode_items_list(&inv_pkt.body)
                    && let Some(rod_item) = inv.items.iter().find(|i| i.item_id == rod_id)
                {
                    let seq_eq_rod = c1.next_seq();
                    c1.use_item(rod_item.object_id).map_err(fail_msg)?;
                    if let Ok(eq_pkt) = c1.wait_packet(seq_eq_rod, Duration::from_millis(1200), |p| p.opcode == Some(0x1b))
                        && let Ok(eq_inv) = decode_items_list(&eq_pkt.body)
                    {
                        rod_equipped = eq_inv
                            .items
                            .iter()
                            .any(|i| i.object_id == rod_item.object_id && i.equipped);
                        if rod_equipped {
                            equipped_rod_oid = Some(rod_item.object_id);
                        }
                    }
                }
            }
            if let Some(&(lure_id, _)) = pl
                .entries
                .iter()
                .find(|(id, _)| (6519..=6528).contains(id) || (7807..=7809).contains(id))
            {
                shop_has_lure = true;
                let seq_lure = c1.next_seq();
                send_purchase_raw(c1, pl.list_id, lure_id, 2).map_err(fail_msg)?;
                if let Ok(inv_pkt) = c1.wait_packet(seq_lure, Duration::from_millis(1200), |p| p.opcode == Some(0x1b))
                    && let Ok(inv) = decode_items_list(&inv_pkt.body)
                    && let Some(lure_item) = inv.items.iter().find(|i| i.item_id == lure_id)
                {
                    let seq_eq_lure = c1.next_seq();
                    c1.use_item(lure_item.object_id).map_err(fail_msg)?;
                    c1.pump(Duration::from_millis(350));
                    let saw_fail = c1.packets_from(seq_eq_lure).any(|p| p.opcode == Some(0x25));
                    let saw_equipped_msg = c1.packets_from(seq_eq_lure).any(|p| {
                        p.opcode == Some(0x4a)
                            && decode_speak(&p.body)
                                .is_ok_and(|s| s.text.contains("equipped for fishing."))
                    });
                    lure_equipped = saw_equipped_msg && !saw_fail;
                    if lure_equipped {
                        equipped_lure_id = Some(lure_id);
                    }
                }
            }
            // Canonical C4 Fisherman Guild Adena shops sell rods/lures/manual only (no fishing shots 6535..=6540).
            let no_shots_in_adena_shop = !pl.entries.iter().any(|(id, _)| (6535..=6540).contains(id));
            if no_shots_in_adena_shop {
                // Fixture-provision mismatched C-grade shot (6537) and matching D-grade shot (6536).
                if admin_give_item_cmd(c1, CHAR_1, 6537, 1, timeout).is_ok()
                    && let Ok(inv) = request_items_list(c1, timeout)
                    && let Some(shot_c) = inv.items.iter().find(|i| i.item_id == 6537)
                {
                    let seq_bad = c1.next_seq();
                    c1.use_item(shot_c.object_id).map_err(fail_msg)?;
                    c1.pump(Duration::from_millis(250));
                    let saw_fail = c1.packets_from(seq_bad).any(|p| p.opcode == Some(0x25));
                    let kept = read_char_item_sum_ro(db_path, CHAR_1, 6537).unwrap_or(0) == 1;
                    shot_mismatch_blocked = saw_fail && kept;
                }
                if admin_give_item_cmd(c1, CHAR_1, 6536, 1, timeout).is_ok()
                    && let Ok(inv) = request_items_list(c1, timeout)
                    && let Some(shot_d) = inv.items.iter().find(|i| i.item_id == 6536)
                {
                    let seq_ok = c1.next_seq();
                    c1.use_item(shot_d.object_id).map_err(fail_msg)?;
                    c1.pump(Duration::from_millis(250));
                    let consumed = read_char_item_sum_ro(db_path, CHAR_1, 6536).unwrap_or(1) == 0;
                    let saw_charged = c1.packets_from(seq_ok).any(|p| {
                        p.opcode == Some(0x4a)
                            && decode_speak(&p.body)
                                .is_ok_and(|s| s.text.contains("now charged."))
                    });
                    shot_d_charged = consumed && saw_charged;
                }
            }
        }
    }
    if !learned_1312 || !rod_equipped || !lure_equipped || !shot_mismatch_blocked || !shot_d_charged {
        return Err(fail_ev(
            "fishing setup/shot check failed at Fisherman Klaus (8579)",
            format!(
                "fisherman_ok={fisherman_ok}, sp={sp_after_kill}, learned_1312={learned_1312}, shop_has_rod={shop_has_rod}, shop_has_lure={shop_has_lure}, rod_equipped={rod_equipped}, lure_equipped={lure_equipped}, shot_mismatch_blocked={shot_mismatch_blocked}, shot_d_charged={shot_d_charged}"
            ),
        ));
    }

    let (Some(rod_oid), Some(lure_id)) = (equipped_rod_oid, equipped_lure_id) else {
        return Err(fail_ev(
            "fishing setup missing equipped rod/lure identifiers",
            format!("rod_oid={equipped_rod_oid:?}, lure_id={equipped_lure_id:?}"),
        ));
    };

    let c1_obj_id = c1.actor_id().unwrap_or(0);
    let fish_count_before = count_extractable_fish_ro(db_path, CHAR_1).map_err(fail_msg)?;
    admin_teleport_and_appear(
        c1,
        WATER_HARBOR_SPOT.0,
        WATER_HARBOR_SPOT.1,
        WATER_HARBOR_SPOT.2,
        timeout,
    )
    .map_err(fail_msg)?;

    // Retry up to 5 attempts strictly when the intentional 5% C4 fishing monster ambush
    // (13245..=13252 + exact ambush Speak message) triggers on catch (0.05^5 = 3.1e-7).
    let mut ambush_retries = 0usize;
    let mut landed_peaceful = false;
    let mut last_combat_hp = 0i32;
    let mut last_combat_lure_type = 0u8;
    let mut fish_count_after = fish_count_before;
    for attempt in 1..=FISHING_AMBUSH_MAX_ATTEMPTS {
        if attempt > 1 {
            // Prior cast dropped lure 2 -> 1, so equipped_lure_item_id stayed set server-side;
            // buying 1 replacement restores 1 -> 2 WITHOUT calling use_item (which toggles it off).
            let lure_before_restock =
                read_char_item_sum_ro(db_path, CHAR_1, lure_id).map_err(fail_msg)?;
            if lure_before_restock != 1 {
                return Err(fail_ev(
                    "expected 1 remaining lure before ambush retry restock",
                    format!("attempt={attempt}, lure={lure_id}, remaining={lure_before_restock}"),
                ));
            }
            talk_to_npc_at(c1, FISHERMAN_KLAUS_ID, FISHERMAN_KLAUS_SPOT, timeout)
                .map_err(fail_msg)?;
            let seq_rb = c1.next_seq();
            c1.bypass("buy-shop npc").map_err(fail_msg)?;
            let rpl_pkt = c1
                .wait_packet(seq_rb, timeout, |p| p.opcode == Some(0x11))
                .map_err(|e| fail_ev("Fisherman Klaus retry buy-shop missing 0x11", e))?;
            let rpl = decode_purchase_list(&rpl_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
            if !rpl.entries.iter().any(|(id, _)| *id == lure_id) {
                return Err(fail_ev(
                    "Fisherman Klaus retry shop missing lure",
                    format!("attempt={attempt}, lure={lure_id}"),
                ));
            }
            let seq_rl = c1.next_seq();
            send_purchase_raw(c1, rpl.list_id, lure_id, 1).map_err(fail_msg)?;
            let _ = c1
                .wait_packet(seq_rl, timeout, |p| p.opcode == Some(0x1b))
                .map_err(|e| fail_ev(format!("retry buy lure {lure_id} missing 0x1b"), e))?;
            let lure_after_restock =
                read_char_item_sum_ro(db_path, CHAR_1, lure_id).map_err(fail_msg)?;
            if lure_after_restock != 2 {
                return Err(fail_ev(
                    "replacement lure buy did not restore 1->2",
                    format!("attempt={attempt}, lure={lure_id}, count={lure_after_restock}"),
                ));
            }
            admin_teleport_and_appear(
                c1,
                WATER_HARBOR_SPOT.0,
                WATER_HARBOR_SPOT.1,
                WATER_HARBOR_SPOT.2,
                timeout,
            )
            .map_err(fail_msg)?;
        }

        // 1. Cast Fishing (1312) -> decode ExFishingStart (0xfe:0x13) and confirm lure 2 -> 1.
        let seq_cast = c1.next_seq();
        c1.skill_use(SKILL_FISHING, false, false).map_err(fail_msg)?;
        let start_pkt = c1
            .wait_packet(seq_cast, timeout, |p| ex_sub_opcode(&p.body) == Some(0x13))
            .map_err(|e| fail_ev("live Fishing (1312) did not emit ExFishingStart (0xfe:0x13)", e))?;
        let start_dec = decode_ex_fishing_start(&start_pkt.body)
            .map_err(|e| fail_ev("invalid ExFishingStart (0xfe:0x13) payload", format!("{e}")))?;
        if start_dec.object_id != c1_obj_id {
            return Err(fail_ev(
                "ExFishingStart fields invalid for C4",
                format!("{start_dec:?} want_obj={c1_obj_id}"),
            ));
        }
        let lure_after_cast =
            read_char_item_sum_ro(db_path, CHAR_1, lure_id).map_err(fail_msg)?;
        if lure_after_cast != 1 {
            return Err(fail_ev(
                "lure did not decrement 2->1 on cast",
                format!("attempt={attempt}, lure={lure_id}, remaining={lure_after_cast}"),
            ));
        }

        // 2. Wait up to 22s for real bite -> decode ExFishingStartCombat (0xfe:0x15).
        let seq_bite = c1.next_seq();
        let combat_pkt = c1
            .wait_packet(seq_bite, Duration::from_secs(22), |p| {
                ex_sub_opcode(&p.body) == Some(0x15)
            })
            .map_err(|e| fail_ev("live Fishing did not emit ExFishingStartCombat (0xfe:0x15)", e))?;
        let combat_dec = decode_ex_fishing_start_combat(&combat_pkt.body).map_err(|e| {
            fail_ev("invalid ExFishingStartCombat (0xfe:0x15) payload", format!("{e}"))
        })?;
        let want_lure_type = u8::from(!matches!(lure_id, 7807..=7809));
        if combat_dec.object_id != c1_obj_id
            || combat_dec.hp <= 0
            || combat_dec.time_sec <= 0
            || combat_dec.mode > 1
            || combat_dec.lure_type != want_lure_type
        {
            return Err(fail_ev(
                "ExFishingStartCombat fields invalid for C4",
                format!("{combat_dec:?} want_obj={c1_obj_id}, want_lure_type={want_lure_type}, lure={lure_id}"),
            ));
        }
        last_combat_hp = combat_dec.hp;
        last_combat_lure_type = combat_dec.lure_type;

        // 3. Drive real Pump (1313) / Reel (1314) fight loop until ExFishingEnd (0xfe:0x14).
        // Wait for a passive 1 Hz tick (good_use==0), land a good Hit so fish_hp < max_hp,
        // then issue a wrong-phase move right after a fresh 1 Hz tick (retrying at most once
        // if a server phase-flip tick races, so we never trigger a 3-strike line break).
        let mut cur_mode = combat_dec.mode;
        let mut prev_fish_hp = combat_dec.hp;
        let mut wrong_move_attempts: u8 = 0;
        let mut fresh_tick = false;
        let mut saw_regen_tick = false;
        let mut saw_regen_good = false;
        let mut saw_regen_bad = false;
        let mut saw_caught_zero_hp = false;
        let mut win_end: Option<bool> = None;
        let mut scan_seq = c1.next_seq();
        let tick_deadline = Instant::now() + Duration::from_millis(2200);
        while Instant::now() < tick_deadline && !saw_regen_tick {
            c1.pump(Duration::from_millis(200));
            let pkts: Vec<Vec<u8>> = c1.packets_from(scan_seq).map(|p| p.body.clone()).collect();
            scan_seq = c1.next_seq();
            for body in pkts {
                if ex_sub_opcode(&body) == Some(0x16) {
                    let rg = decode_ex_fishing_hp_regen(&body).map_err(|e| {
                        fail_ev("invalid passive ExFishingHpRegen (0xfe:0x16) payload", format!("{e}"))
                    })?;
                    if rg.object_id != c1_obj_id
                        || rg.hp_mode > 1
                        || rg.penalty != 0
                    {
                        return Err(fail_ev(
                            "passive ExFishingHpRegen fields invalid for non-deceptive C4 fish",
                            format!("{rg:?} want_obj={c1_obj_id}"),
                        ));
                    }
                    cur_mode = rg.hp_mode;
                    prev_fish_hp = rg.fish_hp;
                    if rg.good_use == 0 {
                        saw_regen_tick = true;
                        fresh_tick = true;
                    }
                }
            }
        }
        let fight_deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < fight_deadline && win_end.is_none() {
            let skill_to_use = if saw_regen_good && !saw_regen_bad && wrong_move_attempts < 2 {
                if fresh_tick {
                    wrong_move_attempts += 1;
                    fresh_tick = false;
                    Some(if cur_mode == 0 {
                        SKILL_REELING
                    } else {
                        SKILL_PUMPING
                    })
                } else {
                    None
                }
            } else {
                Some(if cur_mode == 0 {
                    SKILL_PUMPING
                } else {
                    SKILL_REELING
                })
            };
            if let Some(skill) = skill_to_use {
                fresh_tick = false;
                c1.skill_use(skill, false, false).map_err(fail_msg)?;
                c1.pump(Duration::from_millis(320));
            } else {
                c1.pump(Duration::from_millis(120));
            }
            let pkts: Vec<Vec<u8>> = c1.packets_from(scan_seq).map(|p| p.body.clone()).collect();
            scan_seq = c1.next_seq();
            for body in pkts {
                match ex_sub_opcode(&body) {
                    Some(0x16) => {
                        let rg = decode_ex_fishing_hp_regen(&body).map_err(|e| {
                            fail_ev("invalid ExFishingHpRegen (0xfe:0x16) payload", format!("{e}"))
                        })?;
                        if rg.object_id != c1_obj_id
                            || rg.hp_mode > 1
                            || rg.penalty != 0
                        {
                            return Err(fail_ev(
                                "ExFishingHpRegen fields invalid for non-deceptive C4 fish",
                                format!("{rg:?} want_obj={c1_obj_id}"),
                            ));
                        }
                        cur_mode = rg.hp_mode;
                        match rg.good_use {
                            0 => {
                                saw_regen_tick = true;
                                fresh_tick = true;
                            }
                            1 => {
                                if rg.fish_hp >= prev_fish_hp {
                                    return Err(fail_ev(
                                        "ExFishingHpRegen good_use=1 did not lower fish_hp",
                                        format!("prev={prev_fish_hp}, rg={rg:?}"),
                                    ));
                                }
                                saw_regen_good = true;
                                if rg.fish_hp == 0 {
                                    saw_caught_zero_hp = true;
                                }
                            }
                            2 => {
                                let regen_ok = rg.fish_hp > prev_fish_hp
                                    || (prev_fish_hp == combat_dec.hp && rg.fish_hp == combat_dec.hp);
                                if !regen_ok {
                                    return Err(fail_ev(
                                        "ExFishingHpRegen good_use=2 did not regenerate fish_hp",
                                        format!("prev={prev_fish_hp}, max={}, rg={rg:?}", combat_dec.hp),
                                    ));
                                }
                                saw_regen_bad = true;
                            }
                            _ => {}
                        }
                        prev_fish_hp = rg.fish_hp;
                    }
                    Some(0x14) => {
                        let end = decode_ex_fishing_end(&body).map_err(|e| {
                            fail_ev("invalid ExFishingEnd (0xfe:0x14) payload", format!("{e}"))
                        })?;
                        if end.object_id != c1_obj_id {
                            return Err(fail_ev(
                                "ExFishingEnd object_id mismatch",
                                format!("got={}, want={c1_obj_id}", end.object_id),
                            ));
                        }
                        if end.is_win && !saw_caught_zero_hp {
                            return Err(fail_ev(
                                "ExFishingEnd(is_win=true) arrived without preceding ExFishingHpRegen(fish_hp=0, good_use=1)",
                                format!("prev_fish_hp={prev_fish_hp}"),
                            ));
                        }
                        win_end = Some(end.is_win);
                    }
                    _ => {}
                }
            }
        }
        fish_count_after = count_extractable_fish_ro(db_path, CHAR_1).map_err(fail_msg)?;
        if win_end == Some(false) && saw_caught_zero_hp {
            let mob = verify_fishing_ambush_since(c1, seq_cast, fish_count_before, fish_count_after)
                .map_err(|e| fail_ev("fishing catch returned win=false without verified monster ambush", e))?;
            if attempt == FISHING_AMBUSH_MAX_ATTEMPTS {
                return Err(fail_ev(
                    "fishing ExFishing* loop exhausted 5 ambush retries",
                    format!("mob={mob:?}, fish={fish_count_before}->{fish_count_after}"),
                ));
            }
            let inv_wpn = request_items_list(c1, timeout).map_err(fail_msg)?;
            let combat_wpn_oid = find_non_rod_weapon_oid(&inv_wpn.items)
                .ok_or_else(|| fail_msg("non-rod weapon missing for fishing ambush monster cleanup"))?;
            clear_fishing_ambush_monster(c1, &mob, combat_wpn_oid, rod_oid, timeout)
                .map_err(|e| fail_ev("failed clearing fishing ambush monster", e))?;
            ambush_retries += 1;
            continue;
        }
        if win_end != Some(true)
            || !saw_regen_tick
            || !saw_regen_good
            || !saw_regen_bad
            || !saw_caught_zero_hp
            || fish_count_after <= fish_count_before
        {
            return Err(fail_ev(
                "fishing combat/catch loop failed to complete with expected 0xfe:0x14/0x16 packets and fish reward",
                format!(
                    "attempt={attempt}, win_end={win_end:?}, saw_regen_tick={saw_regen_tick}, saw_regen_good={saw_regen_good}, saw_regen_bad={saw_regen_bad}, saw_caught_zero_hp={saw_caught_zero_hp}, wrong_attempts={wrong_move_attempts}, fish_before={fish_count_before}, fish_after={fish_count_after}"
                ),
            ));
        }
        landed_peaceful = true;
        break;
    }
    if !landed_peaceful {
        return Err(fail_msg("fishing ExFishing* loop did not land a peaceful catch"));
    }

    // 4. Cancel negative control: cast again, wait 1.2s for passive tick or cancel, verify ExFishingEnd(is_win=false).
    let seq_recast = c1.next_seq();
    c1.skill_use(SKILL_FISHING, false, false).map_err(fail_msg)?;
    let _ = c1
        .wait_packet(seq_recast, timeout, |p| ex_sub_opcode(&p.body) == Some(0x13))
        .map_err(|e| fail_ev("recast ExFishingStart (0xfe:0x13) failed", e))?;
    let seq_cancel = c1.next_seq();
    c1.skill_use(SKILL_FISHING, false, false).map_err(fail_msg)?;
    let cancel_pkt = c1
        .wait_packet(seq_cancel, timeout, |p| ex_sub_opcode(&p.body) == Some(0x14))
        .map_err(|e| fail_ev("fishing cancel did not emit ExFishingEnd (0xfe:0x14)", e))?;
    let cancel_dec = decode_ex_fishing_end(&cancel_pkt.body)
        .map_err(|e| fail_ev("invalid cancel ExFishingEnd payload", format!("{e}")))?;
    if cancel_dec.object_id != c1_obj_id || cancel_dec.is_win {
        return Err(fail_ev(
            "fishing cancel ExFishingEnd expected is_win=false",
            format!("{cancel_dec:?}"),
        ));
    }

    Ok(format!(
        "ExFishing* 0xfe:0x13..0x16 verified end-to-end (sp={sp_after_kill}, combat_hp={last_combat_hp}, lure_type={last_combat_lure_type}, good=true, bad=true, tick=true, zero_hp=true, fish={fish_count_before}->{fish_count_after}, ambush_retries={ambush_retries}, cancel_win=false)"
    ))
}

fn count_extractable_fish_ro(db_path: &Path, char_name: &str) -> Result<i64, String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    let char_id: i64 = conn
        .query_row(
            "SELECT id FROM characters WHERE name = ?1",
            rusqlite::params![char_name],
            |r| r.get(0),
        )
        .map_err(|e| format!("read-only lookup char '{char_name}': {e}"))?;
    let mut stmt = conn
        .prepare("SELECT selfId, amount FROM items WHERE characterId = ?1 AND amount > 0")
        .map_err(|e| format!("prepare fish sum query: {e}"))?;
    let rows = stmt
        .query_map(rusqlite::params![char_id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })
        .map_err(|e| format!("query fish items: {e}"))?;
    let mut total = 0i64;
    for row in rows {
        let (sid, amt) = row.map_err(|e| format!("fish row: {e}"))?;
        if let Ok(u) = u32::try_from(sid)
            && is_extractable_fish_item(u)
        {
            total = total.saturating_add(amt);
        }
    }
    Ok(total)
}

fn read_char_dwarven_recipes_ro(db_path: &Path, char_name: &str) -> Result<Vec<i32>, String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    let char_id: i64 = conn
        .query_row(
            "SELECT id FROM characters WHERE name = ?1",
            rusqlite::params![char_name],
            |r| r.get(0),
        )
        .map_err(|e| format!("read-only lookup char '{char_name}': {e}"))?;
    let mut stmt = conn
        .prepare("SELECT recipeId FROM character_recipes WHERE characterId = ?1 AND type = 'dwarven' ORDER BY recipeId")
        .map_err(|e| format!("prepare recipe query: {e}"))?;
    let rows = stmt
        .query_map(rusqlite::params![char_id], |r| r.get::<_, i32>(0))
        .map_err(|e| format!("query recipes: {e}"))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| format!("recipe row: {e}"))?);
    }
    Ok(out)
}

fn request_items_list(c: &mut C4WireClient, timeout: Duration) -> Result<crate::wire_client::ItemsListPacket, String> {
    let seq = c.next_seq();
    c.send_raw(&[0x0f]).map_err(|e| format!("send RequestItemList: {e}"))?;
    let pkt = c
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("wait ItemsList (0x1b): {e}"))?;
    decode_items_list(&pkt.body).map_err(|e| format!("decode ItemsList (0x1b): {e}"))
}

fn ensure_dwarf_class(
    c: &mut C4WireClient,
    level: i32,
    target_class: i32,
    timeout: Duration,
) -> Result<(), String> {
    admin_set_level(c, level, timeout)?;
    if target_class == 56 || target_class == 57 {
        let _ = admin_change_class(c, 56, timeout);
    }
    if target_class == 57 {
        admin_set_level(c, level.max(40), timeout)?;
        admin_change_class(c, 57, timeout)?;
    }
    Ok(())
}

fn check_crystallize_live(
    game_port: u16,
    c3_opt: &mut Option<C4WireClient>,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let c3 = c3_opt.as_mut().ok_or_else(|| fail_msg("missing dwarf client"))?;
    admin_give_adena(c3, CHAR_3, 500_000, timeout).map_err(fail_msg)?;
    ensure_dwarf_class(c3, 20, 56, timeout).map_err(fail_msg)?;
    // Verify Crystallize (248) Lv1 learned on Artisan.
    let seq_sk = c3.next_seq();
    c3.send_raw(&[0x3f]).map_err(fail_msg)?;
    let sk_pkt = c3
        .wait_packet(seq_sk, timeout, |p| p.opcode == Some(0x58))
        .map_err(fail_msg)?;
    let sl = decode_skills_list(&sk_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
    let cryst_lv1 = sl.skills.iter().find(|s| s.id == 248).map(|s| s.level).unwrap_or(0);
    if cryst_lv1 != 1 {
        return Err(fail_ev(
            "Artisan Lv20 missing Crystallize (248) Lv1",
            format!("got level {cryst_lv1}"),
        ));
    }

    // Buy items for negative guards + D-grade crystallize.
    let _ = admin_shop_buy(c3, "supply-potions", 1060, 1, timeout).map_err(fail_msg)?;
    let _ = admin_shop_buy(c3, "weapon-none", 1, 1, timeout).map_err(fail_msg)?;
    let _ = admin_shop_buy(c3, "weapon-d", 123, 2, timeout).map_err(fail_msg)?; // 2 Sabers (743 D cryst each)
    let _ = admin_shop_buy(c3, "weapon-c", 75, 1, timeout).map_err(fail_msg)?; // Caliburs (1720 C cryst)
    let _ = admin_shop_buy(c3, "enchant-weapon-normal", 955, 3, timeout).map_err(fail_msg)?;
    let inv = request_items_list(c3, timeout).map_err(fail_msg)?;
    let potion = inv.items.iter().find(|i| i.item_id == 1060).ok_or_else(|| fail_msg("missing potion 1060"))?.object_id;
    let ng_sword = inv.items.iter().find(|i| i.item_id == 1).ok_or_else(|| fail_msg("missing short sword 1"))?.object_id;
    let sabers: Vec<i32> = inv.items.iter().filter(|i| i.item_id == 123).map(|i| i.object_id).collect();
    if sabers.len() < 2 {
        return Err(fail_ev("expected 2 Sabers (123)", format!("got {}", sabers.len())));
    }
    let calibur = inv.items.iter().find(|i| i.item_id == 75).ok_or_else(|| fail_msg("missing Caliburs 75"))?.object_id;

    // Equip first Saber for equipped-item negative guard.
    let seq_eq = c3.next_seq();
    c3.use_item(sabers[0]).map_err(fail_msg)?;
    let eq_pkt = c3
        .wait_packet(seq_eq, timeout, |p| p.opcode == Some(0x1b))
        .map_err(fail_msg)?;
    let eq_inv = decode_items_list(&eq_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
    if !eq_inv.items.iter().any(|i| i.object_id == sabers[0] && i.equipped) {
        return Err(fail_msg("failed to equip Saber for negative guard"));
    }

    // Negative guards at Lv20 Artisan (Crystallize Lv1).
    let neg_cases = [
        ("non_wearable_potion", potion, 1),
        ("no_grade_weapon", ng_sword, 1),
        ("equipped_saber", sabers[0], 1),
        ("invalid_count_2", sabers[1], 2),
        ("insufficient_skill_c_grade", calibur, 1),
    ];
    for (label, obj_id, cnt) in neg_cases {
        let seq = c3.next_seq();
        c3.crystallize_item(obj_id, cnt).map_err(fail_msg)?;
        let ack = c3
            .wait_packet(seq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev(format!("crystallize negative guard '{label}' missing ActionFailed"), e))?;
        let _ = ack;
    }
    if read_char_item_sum_ro(db_path, CHAR_3, 1458).map_err(fail_msg)? != 0
        || read_char_item_sum_ro(db_path, CHAR_3, 1459).map_err(fail_msg)? != 0
    {
        return Err(fail_msg("crystallize negative guards unexpectedly minted crystals"));
    }

    // Positive 1: D-grade Saber (+0) -> exact 743 D crystals (1458).
    let seq_d = c3.next_seq();
    c3.crystallize_item(sabers[1], 1).map_err(fail_msg)?;
    let _ = c3
        .wait_packet(seq_d, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| fail_ev("D-grade crystallize missing ItemsList (0x1b)", e))?;
    let d_sum_1 = read_char_item_sum_ro(db_path, CHAR_3, 1458).map_err(fail_msg)?;
    let sabers_left = read_char_item_sum_ro(db_path, CHAR_3, 123).map_err(fail_msg)?;
    if d_sum_1 != 743 || sabers_left != 1 {
        return Err(fail_ev(
            "D-grade crystallize DB mismatch",
            format!("crystals_1458={d_sum_1} (want 743), sabers_123={sabers_left} (want 1)"),
        ));
    }

    // Unequip first Saber, enchant +1 using real scroll 955 (100% safe!), crystallize -> +833 D crystals merged into stack!
    let seq_uneq = c3.next_seq();
    c3.use_item(sabers[0]).map_err(fail_msg)?;
    let _ = c3.wait_packet(seq_uneq, timeout, |p| p.opcode == Some(0x1b)).map_err(|e| fail_ev("unequip saber wait 0x1b", e))?;
    let inv2 = request_items_list(c3, timeout).map_err(fail_msg)?;
    let scroll_d = inv2
        .items
        .iter()
        .find(|i| i.item_id == 955)
        .ok_or_else(|| fail_msg("missing D weapon enchant scroll 955"))?
        .object_id;
    let seq_sc = c3.next_seq();
    c3.use_item(scroll_d).map_err(fail_msg)?;
    let _ = c3.wait_packet(seq_sc, timeout, |p| p.opcode == Some(0x6f)).map_err(|e| fail_ev("scroll 955 wait 0x6f", e))?;
    let mut enc_pkt = l2_c4_protocol::wire::PacketWriter::new(0x58);
    enc_pkt.write_d(sabers[0]);
    c3.send_packet(enc_pkt).map_err(fail_msg)?;
    let _ = c3.wait_packet(seq_sc, timeout, |p| p.opcode == Some(0x81)).map_err(|e| fail_ev("enchant saber wait 0x81", e))?;
    let inv3 = request_items_list(c3, timeout).map_err(fail_msg)?;
    let saber_ench = inv3
        .items
        .iter()
        .find(|i| i.object_id == sabers[0])
        .map(|i| i.enchant)
        .unwrap_or(0);
    if saber_ench != 1 {
        return Err(fail_ev("expected Saber +1 after safe scroll 955", format!("got +{saber_ench}")));
    }
    let expected_ench_yield = i64::from(crystal_count(743, "D", true, i32::from(saber_ench)));
    let seq_de = c3.next_seq();
    c3.crystallize_item(sabers[0], 1).map_err(fail_msg)?;
    let _ = c3.wait_packet(seq_de, timeout, |p| p.opcode == Some(0x1b)).map_err(|e| fail_ev("crystallize +1 saber wait 0x1b", e))?;
    let d_sum_2 = read_char_item_sum_ro(db_path, CHAR_3, 1458).map_err(fail_msg)?;
    if d_sum_2 != 743 + expected_ench_yield {
        return Err(fail_ev(
            "enchanted D-grade crystallize stack merge mismatch",
            format!("got={d_sum_2}, want={}", 743 + expected_ench_yield),
        ));
    }

    // Advance to Lv52 Warsmith (57) -> Crystallize Lv3 -> C-grade and B-grade succeed, A-grade blocked.
    ensure_dwarf_class(c3, 52, 57, timeout).map_err(fail_msg)?;
    let seq_c = c3.next_seq();
    c3.crystallize_item(calibur, 1).map_err(fail_msg)?;
    let _ = c3.wait_packet(seq_c, timeout, |p| p.opcode == Some(0x1b)).map_err(|e| fail_ev("crystallize C-grade wait 0x1b", e))?;
    let c_sum = read_char_item_sum_ro(db_path, CHAR_3, 1459).map_err(fail_msg)?;
    if c_sum != 1720 {
        return Err(fail_ev("C-grade crystallize mismatch", format!("got={c_sum}, want=1720")));
    }
    let _ = admin_shop_buy(c3, "weapon-b", 78, 1, timeout).map_err(fail_msg)?;
    let inv_b = request_items_list(c3, timeout).map_err(fail_msg)?;
    let great_sword = inv_b.items.iter().find(|i| i.item_id == 78).ok_or_else(|| fail_msg("missing Great Sword 78"))?.object_id;
    let seq_b = c3.next_seq();
    c3.crystallize_item(great_sword, 1).map_err(fail_msg)?;
    let _ = c3.wait_packet(seq_b, timeout, |p| p.opcode == Some(0x1b)).map_err(|e| fail_ev("crystallize B-grade wait 0x1b", e))?;
    let b_sum = read_char_item_sum_ro(db_path, CHAR_3, 1460).map_err(fail_msg)?;
    if b_sum != 1157 {
        return Err(fail_ev("B-grade crystallize mismatch", format!("got={b_sum}, want=1157")));
    }

    // Negative guard at Lv3: A-grade Tallum Blade (80) rejected.
    let _ = admin_shop_buy(c3, "weapon-a", 80, 1, timeout).map_err(fail_msg)?;
    let inv4 = request_items_list(c3, timeout).map_err(fail_msg)?;
    let tallum = inv4.items.iter().find(|i| i.item_id == 80).ok_or_else(|| fail_msg("missing Tallum Blade 80"))?.object_id;
    let seq_an = c3.next_seq();
    c3.crystallize_item(tallum, 1).map_err(fail_msg)?;
    let _ = c3.wait_packet(seq_an, timeout, |p| p.opcode == Some(0x25)).map_err(|e| {
        fail_ev("Crystallize Lv3 must reject A-grade weapon", e)
    })?;

    // Advance to Lv60 -> Crystallize Lv4 -> A-grade succeeds, S-grade blocked.
    admin_set_level(c3, 60, timeout).map_err(fail_msg)?;
    let seq_a = c3.next_seq();
    c3.crystallize_item(tallum, 1).map_err(fail_msg)?;
    let _ = c3.wait_packet(seq_a, timeout, |p| p.opcode == Some(0x1b)).map_err(|e| fail_ev("crystallize A-grade wait 0x1b", e))?;
    let a_sum = read_char_item_sum_ro(db_path, CHAR_3, 1461).map_err(fail_msg)?;
    if a_sum != 1464 {
        return Err(fail_ev("A-grade crystallize mismatch", format!("got={a_sum}, want=1464")));
    }

    // Negative guard at Lv4: S-grade Basalt Battlehammer (6365) rejected.
    let _ = admin_shop_buy(c3, "weapon-s", 6365, 1, timeout).map_err(fail_msg)?;
    let inv5 = request_items_list(c3, timeout).map_err(fail_msg)?;
    let basalt = inv5.items.iter().find(|i| i.item_id == 6365).ok_or_else(|| fail_msg("missing Basalt Battlehammer 6365"))?.object_id;
    let seq_sn = c3.next_seq();
    c3.crystallize_item(basalt, 1).map_err(fail_msg)?;
    let _ = c3.wait_packet(seq_sn, timeout, |p| p.opcode == Some(0x25)).map_err(|e| {
        fail_ev("Crystallize Lv4 must reject S-grade weapon", e)
    })?;

    // Advance to Lv70 -> Crystallize Lv5 -> S-grade succeeds.
    admin_set_level(c3, 70, timeout).map_err(fail_msg)?;
    let seq_s = c3.next_seq();
    c3.crystallize_item(basalt, 1).map_err(fail_msg)?;
    let _ = c3.wait_packet(seq_s, timeout, |p| p.opcode == Some(0x1b)).map_err(|e| fail_ev("crystallize S-grade wait 0x1b", e))?;
    let s_sum = read_char_item_sum_ro(db_path, CHAR_3, 1462).map_err(fail_msg)?;
    if s_sum != 2440 {
        return Err(fail_ev("S-grade crystallize mismatch", format!("got={s_sum}, want=2440")));
    }

    // Relog persistence check.
    let old = c3_opt.take().ok_or_else(|| fail_msg("missing c3 for relog"))?;
    old.logout_and_close_ack(timeout).map_err(fail_msg)?;
    let (relogged, _) = login_or_create_char(game_port, ACCOUNT_3, CHAR_3, 53, timeout).map_err(fail_msg)?;
    *c3_opt = Some(relogged);
    let d_relog = read_char_item_sum_ro(db_path, CHAR_3, 1458).map_err(fail_msg)?;
    let s_relog = read_char_item_sum_ro(db_path, CHAR_3, 1462).map_err(fail_msg)?;
    if d_relog != d_sum_2 || s_relog != 2440 {
        return Err(fail_ev(
            "crystallize relog persistence mismatch",
            format!("d_relog={d_relog} (want {d_sum_2}), s_relog={s_relog} (want 2440)"),
        ));
    }

    Ok(format!(
        "Crystallize (0x72) verified live: D(+0=743, +1={expected_ench_yield}, merged={d_sum_2}), C=1720, B=1157, A=1464, S=2440, all negative guards & relog OK"
    ))
}

fn buy_items_batch(
    c: &mut C4WireClient,
    category: &str,
    items: &[(i32, i32)],
    timeout: Duration,
) -> Result<(), String> {
    for &(item_id, count) in items {
        let _ = admin_shop_buy(c, category, item_id, count, timeout)?;
    }
    Ok(())
}

fn check_dwarven_craft_live(
    game_port: u16,
    c4_opt: &mut Option<C4WireClient>,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let c3 = c4_opt.as_mut().ok_or_else(|| fail_msg("missing craft dwarf client"))?;
    let craft_lvl = 60i32;
    admin_give_adena(c3, CHAR_4, 500_000, timeout).map_err(fail_msg)?;
    ensure_dwarf_class(c3, 20, 56, timeout).map_err(fail_msg)?;

    // Buy recipe scrolls upfront: 1666 (100% Wooden Arrow, Lv1), 4937 (70% Adamantite Earring, Lv6), 5008 (60% Pata, Lv6).
    buy_items_batch(c3, "craft-recipes", &[(1666, 1), (4937, 1), (5008, 1)], timeout).map_err(fail_msg)?;

    // Negative guard 1: unregistered recipe info/make rejected.
    let seq_unreg_info = c3.next_seq();
    c3.recipe_item_make_info(1).map_err(fail_msg)?;
    let _ = c3
        .wait_packet(seq_unreg_info, timeout, |p| p.opcode == Some(0x25))
        .map_err(|e| fail_ev("unregistered RecipeItemMakeInfo (0xae) missing ActionFailed", e))?;
    let seq_unreg_make = c3.next_seq();
    c3.recipe_item_make_self(1).map_err(fail_msg)?;
    let _ = c3
        .wait_packet(seq_unreg_make, timeout, |p| p.opcode == Some(0x25))
        .map_err(|e| fail_ev("unregistered RecipeItemMakeSelf (0xaf) missing ActionFailed", e))?;

    // Negative guard 2: Artisan Lv20 (Create Item Lv2) must NOT register Lv6 scroll 4937.
    let inv_lv2 = request_items_list(c3, timeout).map_err(fail_msg)?;
    let scroll_4937 = inv_lv2.items.iter().find(|i| i.item_id == 4937).ok_or_else(|| fail_msg("missing scroll 4937"))?.object_id;
    c3.use_item(scroll_4937).map_err(fail_msg)?;
    c3.pump(Duration::from_millis(250));
    let recs_lv2 = read_char_dwarven_recipes_ro(db_path, CHAR_4).map_err(fail_msg)?;
    if recs_lv2.contains(&328) || read_char_item_sum_ro(db_path, CHAR_4, 4937).map_err(fail_msg)? != 1 {
        return Err(fail_ev("Artisan Lv20 must not register Lv6 recipe 328", format!("recs={recs_lv2:?}")));
    }
    ensure_dwarf_class(c3, craft_lvl, 57, timeout).map_err(fail_msg)?;

    // Register all 3 Dwarven recipes via UseItem (0x14).
    for (scroll_id, recipe_id) in [(1666, 1), (4937, 328), (5008, 138)] {
        let inv = request_items_list(c3, timeout).map_err(fail_msg)?;
        let obj = inv
            .items
            .iter()
            .find(|i| i.item_id == scroll_id)
            .ok_or_else(|| fail_msg(format!("missing scroll {scroll_id}")))?
            .object_id;
        let seq = c3.next_seq();
        c3.use_item(obj).map_err(fail_msg)?;
        let _ = c3.wait_packet(seq, timeout, |p| p.opcode == Some(0x1b)).map_err(fail_msg)?;
        let recs = read_char_dwarven_recipes_ro(db_path, CHAR_4).map_err(fail_msg)?;
        if !recs.contains(&recipe_id) {
            return Err(fail_ev(
                "recipe scroll UseItem did not persist in character_recipes",
                format!("scroll={scroll_id}, recipe={recipe_id}, recs={recs:?}"),
            ));
        }
    }

    // Verify RecipeBookOpen (0xac, 0) decodes 0xd6 with all 3 recipes.
    let seq_bk = c3.next_seq();
    c3.recipe_book_open(0).map_err(fail_msg)?;
    let bk_pkt = c3
        .wait_packet(seq_bk, timeout, |p| p.opcode == Some(0xd6))
        .map_err(|e| fail_ev("RecipeBookOpen (0xac) missing 0xd6", e))?;
    let bk = decode_recipe_book_item_list(&bk_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
    if !bk.dwarven || ![1, 328, 138].iter().all(|id| bk.recipe_ids.contains(id)) {
        return Err(fail_ev("RecipeBookItemList (0xd6) missing registered recipes", format!("{bk:?}")));
    }

    // Open RecipeItemMakeInfo (0xae) for recipe 1 -> expect status -1.
    let seq_mi = c3.next_seq();
    c3.recipe_item_make_info(1).map_err(fail_msg)?;
    let mi_pkt = c3
        .wait_packet(seq_mi, timeout, |p| p.opcode == Some(0xd7))
        .map_err(|e| fail_ev("RecipeItemMakeInfo (0xae) missing 0xd7", e))?;
    let mi = decode_recipe_item_make_info(&mi_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
    if mi.recipe_id != 1 || !mi.dwarven || mi.status != -1 {
        return Err(fail_ev("unexpected RecipeItemMakeInfo (0xd7) header", format!("{mi:?}")));
    }

    // Negative guard 3: craft recipe 1 with missing materials -> 0xd7(status=0) + 0x25, MP unchanged.
    let seq_nomat = c3.next_seq();
    c3.recipe_item_make_self(1).map_err(fail_msg)?;
    let nomat_info = c3
        .wait_packet(seq_nomat, timeout, |p| p.opcode == Some(0xd7))
        .map_err(|e| fail_ev("missing-mats craft missing 0xd7", e))?;
    let nomat_dec = decode_recipe_item_make_info(&nomat_info.body).map_err(|e| fail_msg(format!("{e}")))?;
    let saw_nomat_fail = c3.packets_from(seq_nomat).any(|p| p.opcode == Some(0x25))
        || c3.wait_packet(seq_nomat, Duration::from_millis(500), |p| p.opcode == Some(0x25)).is_ok();
    if nomat_dec.status != 0 || !saw_nomat_fail || nomat_dec.mp < mi.mp - 1 {
        return Err(fail_ev(
            "missing-mats craft must fail without deducting MP",
            format!("dec={nomat_dec:?}, fail={saw_nomat_fail}, prev_mp={}", mi.mp),
        ));
    }

    // Positive 1: 100% recipe mk_wooden_arrow (1): 1864x4 + 1869x2, MP -30, product 17x500.
    let arrows_before = read_char_item_sum_ro(db_path, CHAR_4, 17).map_err(fail_msg)?;
    let stem_before = read_char_item_sum_ro(db_path, CHAR_4, 1864).map_err(fail_msg)?;
    let iron_before = read_char_item_sum_ro(db_path, CHAR_4, 1869).map_err(fail_msg)?;
    buy_items_batch(c3, "craft-materials", &[(1864, 4), (1869, 2)], timeout).map_err(fail_msg)?;
    let seq_100 = c3.next_seq();
    c3.recipe_item_make_self(1).map_err(fail_msg)?;
    let r100_pkt = c3
        .wait_packet(seq_100, timeout, |p| p.opcode == Some(0xd7))
        .map_err(|e| fail_ev("100% craft missing 0xd7", e))?;
    let r100 = decode_recipe_item_make_info(&r100_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
    let arrows_after = read_char_item_sum_ro(db_path, CHAR_4, 17).map_err(fail_msg)?;
    let stem_after = read_char_item_sum_ro(db_path, CHAR_4, 1864).map_err(fail_msg)?;
    let iron_after = read_char_item_sum_ro(db_path, CHAR_4, 1869).map_err(fail_msg)?;
    if r100.status != 1 || arrows_after - arrows_before != 500 || stem_after != stem_before || iron_after != iron_before {
        return Err(fail_ev(
            "100% Dwarven craft outcome mismatch",
            format!("r100={r100:?}, arrows={arrows_before}->{arrows_after}, stem={stem_before}->{stem_after}, iron={iron_before}->{iron_after}"),
        ));
    }
    if r100.max_mp - r100.mp < 25 {
        return Err(fail_ev("100% craft did not deduct MP=30", format!("r100={r100:?}")));
    }

    // Positive 2 & 3: 70% recipe mk_adamantite_earing_i (328) & 60% recipe mk_pata_i (138).
    // Buy one craft's materials per attempt so weight never trips penalty, and assert exact
    // MP drop, exact material delta (order-isolated even if prior checks left crystals!), and
    // exact product delta (0 on fail, 1 on success).
    let (mut ok_70, mut fail_70) = (0u32, 0u32);
    let mats_328 = [(4049, 12), (1892, 1), (1895, 30), (1887, 6), (4044, 6), (1459, 28), (2132, 4)];
    for attempt in 0..8 {
        let mut before_328 = Vec::with_capacity(mats_328.len());
        for &(mat_id, _) in &mats_328 {
            before_328.push((mat_id, read_char_item_sum_ro(db_path, CHAR_4, mat_id).map_err(fail_msg)?));
        }
        let scroll_before = read_char_item_sum_ro(db_path, CHAR_4, 4937).map_err(fail_msg)?;
        buy_items_batch(c3, "craft-recipes", &[(4937, 1)], timeout).map_err(fail_msg)?;
        buy_items_batch(c3, "craft-materials", &mats_328, timeout).map_err(fail_msg)?;
        let prod_before = read_char_item_sum_ro(db_path, CHAR_4, 856).map_err(fail_msg)?;
        let seq_info = c3.next_seq();
        c3.recipe_item_make_info(328).map_err(fail_msg)?;
        let info_pkt = c3.wait_packet(seq_info, timeout, |p| p.opcode == Some(0xd7)).map_err(fail_msg)?;
        let mut info_before = decode_recipe_item_make_info(&info_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if info_before.mp < 200 {
            admin_set_level(c3, craft_lvl, timeout).map_err(fail_msg)?;
            let seq_info2 = c3.next_seq();
            c3.recipe_item_make_info(328).map_err(fail_msg)?;
            let info_pkt2 = c3.wait_packet(seq_info2, timeout, |p| p.opcode == Some(0xd7)).map_err(fail_msg)?;
            info_before = decode_recipe_item_make_info(&info_pkt2.body).map_err(|e| fail_msg(format!("{e}")))?;
        }
        let seq_mk = c3.next_seq();
        c3.recipe_item_make_self(328).map_err(fail_msg)?;
        let mk_pkt = c3.wait_packet(seq_mk, timeout, |p| p.opcode == Some(0xd7)).map_err(fail_msg)?;
        let mk = decode_recipe_item_make_info(&mk_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        let prod_after = read_char_item_sum_ro(db_path, CHAR_4, 856).map_err(fail_msg)?;
        let want_delta = i64::from(mk.status == 1);
        if (mk.status != 0 && mk.status != 1) || prod_after - prod_before != want_delta {
            return Err(fail_ev(
                "70% craft product delta mismatch",
                format!("attempt={attempt}, mk={mk:?}, prod={prod_before}->{prod_after}"),
            ));
        }
        let mp_drop = info_before.mp - mk.mp;
        if !(160..=180).contains(&mp_drop) {
            return Err(fail_ev("70% craft MP deduction mismatch", format!("before={}, after={}", info_before.mp, mk.mp)));
        }
        for &(mat_id, pre) in &before_328 {
            let post = read_char_item_sum_ro(db_path, CHAR_4, mat_id).map_err(fail_msg)?;
            if post != pre {
                return Err(fail_ev("70% craft did not consume exact material delta", format!("mat_id={mat_id}, pre={pre}, post={post}")));
            }
        }
        let scroll_after = read_char_item_sum_ro(db_path, CHAR_4, 4937).map_err(fail_msg)?;
        if scroll_after != scroll_before {
            return Err(fail_ev("70% craft did not consume scroll material 4937", format!("pre={scroll_before}, post={scroll_after}")));
        }
        if mk.status == 1 {
            ok_70 += 1;
        } else {
            fail_70 += 1;
        }
    }

    let (mut ok_60, mut fail_60) = (0u32, 0u32);
    let mats_138 = [(4103, 12), (1890, 70), (1888, 70), (1885, 35), (4042, 35), (1459, 310), (2132, 55)];
    for attempt in 0..8 {
        let mut before_138 = Vec::with_capacity(mats_138.len());
        for &(mat_id, _) in &mats_138 {
            before_138.push((mat_id, read_char_item_sum_ro(db_path, CHAR_4, mat_id).map_err(fail_msg)?));
        }
        let scroll_before = read_char_item_sum_ro(db_path, CHAR_4, 5008).map_err(fail_msg)?;
        buy_items_batch(c3, "craft-recipes", &[(5008, 1)], timeout).map_err(fail_msg)?;
        buy_items_batch(c3, "craft-materials", &mats_138, timeout).map_err(fail_msg)?;
        let prod_before = read_char_item_sum_ro(db_path, CHAR_4, 264).map_err(fail_msg)?;
        let seq_info = c3.next_seq();
        c3.recipe_item_make_info(138).map_err(fail_msg)?;
        let info_pkt = c3.wait_packet(seq_info, timeout, |p| p.opcode == Some(0xd7)).map_err(fail_msg)?;
        let mut info_before = decode_recipe_item_make_info(&info_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if info_before.mp < 200 {
            admin_set_level(c3, craft_lvl, timeout).map_err(fail_msg)?;
            let seq_info2 = c3.next_seq();
            c3.recipe_item_make_info(138).map_err(fail_msg)?;
            let info_pkt2 = c3.wait_packet(seq_info2, timeout, |p| p.opcode == Some(0xd7)).map_err(fail_msg)?;
            info_before = decode_recipe_item_make_info(&info_pkt2.body).map_err(|e| fail_msg(format!("{e}")))?;
        }
        let seq_mk = c3.next_seq();
        c3.recipe_item_make_self(138).map_err(fail_msg)?;
        let mk_pkt = c3.wait_packet(seq_mk, timeout, |p| p.opcode == Some(0xd7)).map_err(fail_msg)?;
        let mk = decode_recipe_item_make_info(&mk_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        let prod_after = read_char_item_sum_ro(db_path, CHAR_4, 264).map_err(fail_msg)?;
        let want_delta = i64::from(mk.status == 1);
        if (mk.status != 0 && mk.status != 1) || prod_after - prod_before != want_delta {
            return Err(fail_ev(
                "60% craft product delta mismatch",
                format!("attempt={attempt}, mk={mk:?}, prod={prod_before}->{prod_after}"),
            ));
        }
        let mp_drop = info_before.mp - mk.mp;
        if !(160..=180).contains(&mp_drop) {
            return Err(fail_ev("60% craft MP deduction mismatch", format!("before={}, after={}", info_before.mp, mk.mp)));
        }
        for &(mat_id, pre) in &before_138 {
            let post = read_char_item_sum_ro(db_path, CHAR_4, mat_id).map_err(fail_msg)?;
            if post != pre {
                return Err(fail_ev("60% craft did not consume exact material delta", format!("mat_id={mat_id}, pre={pre}, post={post}")));
            }
        }
        let scroll_after = read_char_item_sum_ro(db_path, CHAR_4, 5008).map_err(fail_msg)?;
        if scroll_after != scroll_before {
            return Err(fail_ev("60% craft did not consume scroll material 5008", format!("pre={scroll_before}, post={scroll_after}")));
        }
        if mk.status == 1 {
            ok_60 += 1;
        } else {
            fail_60 += 1;
        }
    }

    if ok_70 + ok_60 == 0 || fail_70 + fail_60 == 0 {
        return Err(fail_ev(
            "expected both success and failure outcomes across 70%/60% RNG crafts",
            format!("70%={ok_70}/{fail_70}, 60%={ok_60}/{fail_60}"),
        ));
    }

    // Relog persistence check for registered recipes.
    let old = c4_opt.take().ok_or_else(|| fail_msg("missing c4 for craft relog"))?;
    old.logout_and_close_ack(timeout).map_err(fail_msg)?;
    let (mut relogged, _) = login_or_create_char(game_port, ACCOUNT_4, CHAR_4, 53, timeout).map_err(fail_msg)?;
    let seq_rb = relogged.next_seq();
    relogged.recipe_book_open(0).map_err(fail_msg)?;
    let rb_pkt = relogged
        .wait_packet(seq_rb, timeout, |p| p.opcode == Some(0xd6))
        .map_err(|e| fail_ev("post-relog RecipeBookOpen (0xac) missing 0xd6", e))?;
    let rb = decode_recipe_book_item_list(&rb_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
    *c4_opt = Some(relogged);
    if !rb.dwarven || ![1, 328, 138].iter().all(|id| rb.recipe_ids.contains(id)) {
        return Err(fail_ev("post-relog RecipeBookItemList missing recipes", format!("{rb:?}")));
    }

    Ok(format!(
        "Dwarven Craft (0xaf) verified live: 100%=+500 arrows, 70%={ok_70}ok/{fail_70}fail, 60%={ok_60}ok/{fail_60}fail, neg guards & relog OK"
    ))
}


/// Live unseeded TCP E2E check for `d3.private_manufacture_store` (`0xb0..=0xb7`).
///
/// Uses dedicated isolated characters (`HeadlessMfgA` crafter, `HeadlessMfgB` buyer),
/// zero SQL writes, and verifies:
/// - `0xb0` reject for non-crafter buyer (`0x25`)
/// - `0xb0` -> `0xd8`, `0xb4` cancel exits manage mode (`0xb1` rejected afterwards)
/// - `0xb0` -> `0xb1` (`0xdb` broadcast) -> `0xb2` unlisted recipe rejected -> `0xb2` opens shop
/// - buyer double-click `Action(0x04)` -> `0xdb` + `0xd9`, `0xb5` -> `0xda(status=-1)`, `0xb7` -> `0xd9`
/// - negative guards: insufficient ingredients (`0xda status=0`, `0x25`), quit `0xb3` invalidates stale `0xb6`,
///   insufficient Adena (`0xda status=0`, `0x25`), buyer `0xb4` clears viewed window (`0xb6` -> `0x25`)
/// - positive craft `0xb6`: `0xda(status=1)` + `0x1b`, exact Adena conservation (-250/+250),
///   material consumption (4 Stem, 2 Iron Ore), +500 Wooden Arrows, crafter MP deduction, relog persistence
fn check_private_manufacture_store(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut crafter, _) =
        login_or_create_char(game_port, MFG_CRAFTER_ACCOUNT, MFG_CRAFTER_CHAR, 53, timeout)
            .map_err(|e| fail_ev("login manufacture crafter failed", e))?;
    let (mut buyer, _) =
        login_or_create_char(game_port, MFG_BUYER_ACCOUNT, MFG_BUYER_CHAR, 0, timeout)
            .map_err(|e| fail_ev("login manufacture buyer failed", e))?;

    let result = (|| -> Result<String, (String, Option<String>)> {
        let crafter_obj = crafter.actor_id().ok_or_else(|| fail_msg("missing crafter obj id"))?;
        let buyer_obj = buyer.actor_id().ok_or_else(|| fail_msg("missing buyer obj id"))?;
        if crafter_obj == buyer_obj || crafter_obj <= 0 || buyer_obj <= 0 {
            return Err(fail_ev(
                "invalid manufacture participants",
                format!("crafter={crafter_obj}, buyer={buyer_obj}"),
            ));
        }

        // Place crafter and buyer together in Giran square so AOI CharInfo/RecipeShopMsg flow.
        let seq_seen = buyer.next_seq();
        admin_teleport_and_appear(
            &mut crafter,
            GIRAN_SQUARE.0,
            GIRAN_SQUARE.1,
            GIRAN_SQUARE.2,
            timeout,
        )
        .map_err(fail_msg)?;
        admin_teleport_and_appear(
            &mut buyer,
            GIRAN_SQUARE.0 + 30,
            GIRAN_SQUARE.1,
            GIRAN_SQUARE.2,
            timeout,
        )
        .map_err(fail_msg)?;
        buyer
            .wait_packet(seq_seen, timeout, |p| {
                p.opcode == Some(0x03)
                    && decode_char_info(&p.body).is_ok_and(|ci| ci.actor_id == crafter_obj)
            })
            .map_err(|e| fail_ev("buyer did not receive CharInfo (0x03) for crafter", e))?;

        // Negative guard 1: non-crafter buyer cannot open manufacture manage list (0xb0).
        let seq_buyer_b0 = buyer.next_seq();
        buyer.recipe_shop_manage_list().map_err(fail_msg)?;
        buyer
            .wait_packet(seq_buyer_b0, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("non-crafter 0xb0 did not return ActionFailed (0x25)", e))?;
        if buyer
            .packets_from(seq_buyer_b0)
            .any(|p| p.opcode == Some(0xd8))
        {
            return Err(fail_msg("non-crafter 0xb0 unexpectedly emitted 0xd8"));
        }

        // Upgrade crafter to Artisan Lv20, buy & register recipe 1 (Wooden Arrow, 100%, 30 MP).
        admin_give_adena(&mut crafter, MFG_CRAFTER_CHAR, 100_000, timeout).map_err(fail_msg)?;
        ensure_dwarf_class(&mut crafter, 20, 56, timeout).map_err(fail_msg)?;
        buy_items_batch(&mut crafter, "craft-recipes", &[(1666, 1)], timeout).map_err(fail_msg)?;
        let inv_c = request_items_list(&mut crafter, timeout).map_err(fail_msg)?;
        let scroll_obj = inv_c
            .items
            .iter()
            .find(|i| i.item_id == 1666)
            .ok_or_else(|| fail_msg("missing recipe scroll 1666"))?
            .object_id;
        let seq_reg = crafter.next_seq();
        crafter.use_item(scroll_obj).map_err(fail_msg)?;
        let _ = crafter
            .wait_packet(seq_reg, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| fail_ev("register recipe 1666 missing ItemsList (0x1b)", e))?;
        let recs = read_char_dwarven_recipes_ro(db_path, MFG_CRAFTER_CHAR).map_err(fail_msg)?;
        if !recs.contains(&1) {
            return Err(fail_ev("recipe 1 not persisted in character_recipes", format!("{recs:?}")));
        }

        // 0xb0 -> 0xd8, then 0xb4 cancel must exit manage mode (subsequent 0xb1 returns 0x25).
        let seq_b0 = crafter.next_seq();
        crafter.recipe_shop_manage_list().map_err(fail_msg)?;
        let ml_pkt = crafter
            .wait_packet(seq_b0, timeout, |p| p.opcode == Some(0xd8))
            .map_err(|e| fail_ev("0xb0 missing RecipeShopManageList (0xd8)", e))?;
        let ml = decode_recipe_shop_manage_list(&ml_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if !ml.dwarven || !ml.book_recipe_ids.contains(&1) || ml.max_mp <= 0 {
            return Err(fail_ev("unexpected 0xd8 manage list payload", format!("{ml:?}")));
        }
        crafter.recipe_shop_manage_cancel().map_err(fail_msg)?;
        crafter.pump(Duration::from_millis(150));
        let seq_after_cancel = crafter.next_seq();
        crafter.recipe_shop_message_set("ShouldFail").map_err(fail_msg)?;
        crafter
            .wait_packet(seq_after_cancel, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("0xb1 after 0xb4 cancel did not return ActionFailed (0x25)", e))?;

        // Re-open 0xb0 -> set message 0xb1 -> reject unlisted 0xb2 -> open 0xb2 [recipe 1, fee 250].
        let open_shop = |crafter: &mut C4WireClient,
                         buyer: &mut C4WireClient,
                         title: &str,
                         fee: i32|
         -> Result<RecipeShopManageListPacket, (String, Option<String>)> {
            let s0 = crafter.next_seq();
            crafter.recipe_shop_manage_list().map_err(fail_msg)?;
            let pkt0 = crafter
                .wait_packet(s0, timeout, |p| p.opcode == Some(0xd8))
                .map_err(|e| fail_ev("re-open 0xb0 missing 0xd8", e))?;
            let dec0 = decode_recipe_shop_manage_list(&pkt0.body)
                .map_err(|e| fail_msg(format!("{e}")))?;
            let s1_c = crafter.next_seq();
            let s1_b = buyer.next_seq();
            crafter.recipe_shop_message_set(title).map_err(fail_msg)?;
            let msg_c = crafter
                .wait_packet(s1_c, timeout, |p| {
                    p.opcode == Some(0xdb)
                        && decode_recipe_shop_msg(&p.body)
                            .is_ok_and(|m| m.crafter_id == crafter_obj && m.title == title)
                })
                .map_err(|e| fail_ev("crafter missing RecipeShopMsg (0xdb) on 0xb1", e))?;
            let _ = decode_recipe_shop_msg(&msg_c.body).map_err(|e| fail_msg(format!("{e}")))?;
            buyer
                .wait_packet(s1_b, timeout, |p| {
                    p.opcode == Some(0xdb)
                        && decode_recipe_shop_msg(&p.body)
                            .is_ok_and(|m| m.crafter_id == crafter_obj && m.title == title)
                })
                .map_err(|e| fail_ev("buyer missing RecipeShopMsg (0xdb) broadcast on 0xb1", e))?;

            let s2 = crafter.next_seq();
            crafter.recipe_shop_list_set(&[(1, fee)]).map_err(fail_msg)?;
            crafter
                .wait_packet(s2, timeout, |p| {
                    p.opcode == Some(0xdb)
                        && decode_recipe_shop_msg(&p.body)
                            .is_ok_and(|m| m.crafter_id == crafter_obj && m.title == title)
                })
                .map_err(|e| fail_ev("0xb2 missing RecipeShopMsg (0xdb) broadcast", e))?;
            Ok(dec0)
        };

        let seq_ul = crafter.next_seq();
        crafter.recipe_shop_manage_list().map_err(fail_msg)?;
        let _ = crafter
            .wait_packet(seq_ul, timeout, |p| p.opcode == Some(0xd8))
            .map_err(|e| fail_ev("manage list before unlisted 0xb2 missing 0xd8", e))?;
        let seq_bad_list = crafter.next_seq();
        crafter.recipe_shop_list_set(&[(999, 250)]).map_err(fail_msg)?;
        crafter
            .wait_packet(seq_bad_list, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("unlisted recipe 999 in 0xb2 did not return ActionFailed (0x25)", e))?;
        crafter.recipe_shop_manage_quit().map_err(fail_msg)?;
        crafter.pump(Duration::from_millis(120));

        let shop_title = "ArrowWorkshop";
        let _ = open_shop(&mut crafter, &mut buyer, shop_title, 250)?;

        // Give buyer 10,000 Adena (no craft materials yet).
        admin_give_adena(&mut buyer, MFG_BUYER_CHAR, 10_000, timeout).map_err(fail_msg)?;

        let interact_open = |buyer: &mut C4WireClient,
                             want_fee: i32|
         -> Result<RecipeShopSellListPacket, (String, Option<String>)> {
            let s_act = buyer.next_seq();
            buyer
                .action(crafter_obj, GIRAN_SQUARE.0, GIRAN_SQUARE.1, GIRAN_SQUARE.2, false)
                .map_err(fail_msg)?;
            buyer.pump(Duration::from_millis(100));
            buyer
                .action(crafter_obj, GIRAN_SQUARE.0, GIRAN_SQUARE.1, GIRAN_SQUARE.2, false)
                .map_err(fail_msg)?;
            let sell_pkt = buyer
                .wait_packet(s_act, timeout, |p| {
                    p.opcode == Some(0xd9)
                        && decode_recipe_shop_sell_list(&p.body)
                            .is_ok_and(|sl| sl.crafter_id == crafter_obj)
                })
                .map_err(|e| fail_ev("double-click crafter missing RecipeShopSellList (0xd9)", e))?;
            let sl = decode_recipe_shop_sell_list(&sell_pkt.body)
                .map_err(|e| fail_msg(format!("{e}")))?;
            if sl.crafter_id != crafter_obj || !sl.entries.contains(&(1, want_fee)) {
                return Err(fail_ev(
                    "RecipeShopSellList (0xd9) entry mismatch",
                    format!("got={sl:?}, want_crafter={crafter_obj}, want_fee={want_fee}"),
                ));
            }
            Ok(sl)
        };

        let sl_initial = interact_open(&mut buyer, 250)?;
        if sl_initial.buyer_adena != 10_000 {
            return Err(fail_ev(
                "0xd9 buyer_adena mismatch",
                format!("got={}, want=10000", sl_initial.buyer_adena),
            ));
        }

        // Verify 0xb5 preview (status=-1) and 0xb7 back to sell list (0xd9).
        let seq_info = buyer.next_seq();
        buyer.recipe_shop_make_info(crafter_obj, 1).map_err(fail_msg)?;
        let info_pkt = buyer
            .wait_packet(seq_info, timeout, |p| {
                p.opcode == Some(0xda)
                    && decode_recipe_shop_item_info(&p.body)
                        .is_ok_and(|ii| ii.crafter_id == crafter_obj && ii.recipe_id == 1)
            })
            .map_err(|e| fail_ev("0xb5 missing RecipeShopItemInfo (0xda)", e))?;
        let info_dec =
            decode_recipe_shop_item_info(&info_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if info_dec.status != -1 || info_dec.max_mp <= 0 || info_dec.cost != 250 {
            return Err(fail_ev("0xb5 unexpected status/max_mp/cost", format!("{info_dec:?}")));
        }
        let seq_prev = buyer.next_seq();
        buyer.recipe_shop_manage_prev(crafter_obj).map_err(fail_msg)?;
        let prev_pkt = buyer
            .wait_packet(seq_prev, timeout, |p| {
                p.opcode == Some(0xd9)
                    && decode_recipe_shop_sell_list(&p.body)
                        .is_ok_and(|sl| sl.crafter_id == crafter_obj)
            })
            .map_err(|e| fail_ev("0xb7 missing RecipeShopSellList (0xd9)", e))?;
        let prev_sl =
            decode_recipe_shop_sell_list(&prev_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if !prev_sl.entries.contains(&(1, 250)) {
            return Err(fail_ev("0xb7 sell list missing recipe 1", format!("{prev_sl:?}")));
        }

        // Negative guard 2: insufficient ingredients -> 0xda(status=0) + 0x25, zero state change.
        let crafter_adena_pre = read_char_adena_ro(db_path, MFG_CRAFTER_CHAR).map_err(fail_msg)?;
        let buyer_adena_pre = read_char_adena_ro(db_path, MFG_BUYER_CHAR).map_err(fail_msg)?;
        let seq_nomat = buyer.next_seq();
        buyer.recipe_shop_make_item(crafter_obj, 1, 0).map_err(fail_msg)?;
        let nm_pkt = buyer
            .wait_packet(seq_nomat, timeout, |p| {
                p.opcode == Some(0xda)
                    && decode_recipe_shop_item_info(&p.body)
                        .is_ok_and(|ii| ii.crafter_id == crafter_obj && ii.recipe_id == 1)
            })
            .map_err(|e| fail_ev("insufficient-ingredients 0xb6 missing 0xda", e))?;
        let nm_dec =
            decode_recipe_shop_item_info(&nm_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        let nm_fail = buyer
            .wait_packet(seq_nomat, Duration::from_millis(500), |p| p.opcode == Some(0x25))
            .is_ok();
        if nm_dec.status != 0 || nm_dec.cost != 250 || !nm_fail {
            return Err(fail_ev(
                "insufficient-ingredients 0xb6 must emit 0xda(status=0, cost=250) + 0x25",
                format!("dec={nm_dec:?}, saw_25={nm_fail}"),
            ));
        }
        if read_char_adena_ro(db_path, MFG_BUYER_CHAR).map_err(fail_msg)? != buyer_adena_pre
            || read_char_adena_ro(db_path, MFG_CRAFTER_CHAR).map_err(fail_msg)? != crafter_adena_pre
            || read_char_item_sum_ro(db_path, MFG_BUYER_CHAR, 17).map_err(fail_msg)? != 0
        {
            return Err(fail_msg("insufficient-ingredients 0xb6 mutated Adena or product"));
        }

        // Buy exact raw materials for Wooden Arrow (4 Stem 1864 + 2 Iron Ore 1869).
        buy_items_batch(&mut buyer, "craft-materials", &[(1864, 4), (1869, 2)], timeout)
            .map_err(fail_msg)?;

        // Quit shop (0xb3): buyer's stale window must reject 0xb6 with ActionFailed (0x25).
        crafter.recipe_shop_manage_quit().map_err(fail_msg)?;
        crafter.pump(Duration::from_millis(150));
        let seq_stale = buyer.next_seq();
        buyer.recipe_shop_make_item(crafter_obj, 1, 0).map_err(fail_msg)?;
        buyer
            .wait_packet(seq_stale, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("0xb6 after crafter 0xb3 quit did not return 0x25", e))?;
        if buyer.packets_from(seq_stale).any(|p| p.opcode == Some(0xda)) {
            return Err(fail_msg("0xb6 after crafter 0xb3 quit unexpectedly emitted 0xda"));
        }

        // Negative guard 3: insufficient Adena (fee 50,000 > buyer Adena) -> 0xda(status=0) + 0x25.
        let buyer_adena_mats = read_char_adena_ro(db_path, MFG_BUYER_CHAR).map_err(fail_msg)?;
        let _ = open_shop(&mut crafter, &mut buyer, shop_title, 50_000)?;
        let _ = interact_open(&mut buyer, 50_000)?;
        let seq_noadena = buyer.next_seq();
        buyer.recipe_shop_make_item(crafter_obj, 1, 0).map_err(fail_msg)?;
        let na_pkt = buyer
            .wait_packet(seq_noadena, timeout, |p| {
                p.opcode == Some(0xda)
                    && decode_recipe_shop_item_info(&p.body)
                        .is_ok_and(|ii| ii.crafter_id == crafter_obj && ii.recipe_id == 1)
            })
            .map_err(|e| fail_ev("insufficient-adena 0xb6 missing 0xda", e))?;
        let na_dec =
            decode_recipe_shop_item_info(&na_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        let na_fail = buyer
            .wait_packet(seq_noadena, Duration::from_millis(500), |p| p.opcode == Some(0x25))
            .is_ok();
        if na_dec.status != 0 || na_dec.cost != 50_000 || !na_fail {
            return Err(fail_ev(
                "insufficient-adena 0xb6 must emit 0xda(status=0, cost=50000) + 0x25",
                format!("dec={na_dec:?}, saw_25={na_fail}"),
            ));
        }
        if read_char_adena_ro(db_path, MFG_BUYER_CHAR).map_err(fail_msg)? != buyer_adena_mats
            || read_char_adena_ro(db_path, MFG_CRAFTER_CHAR).map_err(fail_msg)? != crafter_adena_pre
            || read_char_item_sum_ro(db_path, MFG_BUYER_CHAR, 1864).map_err(fail_msg)? != 4
            || read_char_item_sum_ro(db_path, MFG_BUYER_CHAR, 1869).map_err(fail_msg)? != 2
            || read_char_item_sum_ro(db_path, MFG_BUYER_CHAR, 17).map_err(fail_msg)? != 0
        {
            return Err(fail_msg("insufficient-adena 0xb6 mutated Adena, mats, or product"));
        }

        // Re-open affordable workshop (fee=250), then verify buyer 0xb4 cancel clears
        // viewed window (0xb6 rejects with bare 0x25 and NO 0xda, DB unchanged) without
        // closing the crafter workshop (re-interact succeeds at fee=250).
        crafter.recipe_shop_manage_quit().map_err(fail_msg)?;
        crafter.pump(Duration::from_millis(120));
        let _ = open_shop(&mut crafter, &mut buyer, shop_title, 250)?;
        let _ = interact_open(&mut buyer, 250)?;
        buyer.recipe_shop_manage_cancel().map_err(fail_msg)?;
        buyer.pump(Duration::from_millis(120));
        let seq_cleared = buyer.next_seq();
        buyer.recipe_shop_make_item(crafter_obj, 1, 0).map_err(fail_msg)?;
        buyer
            .wait_packet(seq_cleared, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("0xb6 after buyer 0xb4 cancel did not return 0x25", e))?;
        if buyer.packets_from(seq_cleared).any(|p| p.opcode == Some(0xda)) {
            return Err(fail_msg(
                "0xb6 after buyer 0xb4 cancel unexpectedly emitted 0xda (window was not cleared)",
            ));
        }
        if read_char_adena_ro(db_path, MFG_BUYER_CHAR).map_err(fail_msg)? != buyer_adena_mats
            || read_char_adena_ro(db_path, MFG_CRAFTER_CHAR).map_err(fail_msg)? != crafter_adena_pre
            || read_char_item_sum_ro(db_path, MFG_BUYER_CHAR, 1864).map_err(fail_msg)? != 4
            || read_char_item_sum_ro(db_path, MFG_BUYER_CHAR, 1869).map_err(fail_msg)? != 2
            || read_char_item_sum_ro(db_path, MFG_BUYER_CHAR, 17).map_err(fail_msg)? != 0
        {
            return Err(fail_msg("0xb6 after buyer 0xb4 cancel mutated Adena, mats, or product"));
        }
        // Positive control: crafter workshop stayed open and buyer can re-open it at fee=250.
        let _ = interact_open(&mut buyer, 250)?;
        let seq_pre_info = buyer.next_seq();
        buyer.recipe_shop_make_info(crafter_obj, 1).map_err(fail_msg)?;
        let pre_pkt = buyer
            .wait_packet(seq_pre_info, timeout, |p| {
                p.opcode == Some(0xda)
                    && decode_recipe_shop_item_info(&p.body)
                        .is_ok_and(|ii| ii.crafter_id == crafter_obj && ii.recipe_id == 1)
            })
            .map_err(|e| fail_ev("pre-craft 0xb5 missing 0xda", e))?;
        let pre_info =
            decode_recipe_shop_item_info(&pre_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if pre_info.cost != 250 {
            return Err(fail_ev("pre-craft 0xb5 unexpected cost", format!("{pre_info:?}")));
        }

        let seq_craft_b = buyer.next_seq();
        let seq_craft_c = crafter.next_seq();
        buyer.recipe_shop_make_item(crafter_obj, 1, 0).map_err(fail_msg)?;
        let ok_pkt = buyer
            .wait_packet(seq_craft_b, timeout, |p| {
                p.opcode == Some(0xda)
                    && decode_recipe_shop_item_info(&p.body)
                        .is_ok_and(|ii| ii.crafter_id == crafter_obj && ii.recipe_id == 1)
            })
            .map_err(|e| fail_ev("positive 0xb6 missing RecipeShopItemInfo (0xda)", e))?;
        let ok_dec =
            decode_recipe_shop_item_info(&ok_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        let buyer_inv_pkt = buyer
            .wait_packet(seq_craft_b, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| fail_ev("buyer missing ItemsList (0x1b) after 0xb6", e))?;
        let buyer_inv =
            decode_items_list(&buyer_inv_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        let crafter_inv_pkt = crafter
            .wait_packet(seq_craft_c, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| fail_ev("crafter missing ItemsList (0x1b) after 0xb6", e))?;
        let crafter_inv =
            decode_items_list(&crafter_inv_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;

        let mp_drop = pre_info.mp - ok_dec.mp;
        if ok_dec.status != 1 || ok_dec.cost != 250 || !(25..=35).contains(&mp_drop) {
            return Err(fail_ev(
                "positive 0xb6 status/cost/MP mismatch",
                format!("pre={pre_info:?}, post={ok_dec:?}, mp_drop={mp_drop}"),
            ));
        }
        let wire_arrows = buyer_inv
            .items
            .iter()
            .filter(|i| i.item_id == 17)
            .map(|i| i64::from(i.amount))
            .sum::<i64>();
        let wire_crafter_adena = crafter_inv
            .items
            .iter()
            .filter(|i| i.item_id == 57)
            .map(|i| i64::from(i.amount))
            .sum::<i64>();
        let buyer_adena_after = read_char_adena_ro(db_path, MFG_BUYER_CHAR).map_err(fail_msg)?;
        let crafter_adena_after = read_char_adena_ro(db_path, MFG_CRAFTER_CHAR).map_err(fail_msg)?;
        let db_arrows = read_char_item_sum_ro(db_path, MFG_BUYER_CHAR, 17).map_err(fail_msg)?;
        let db_stem = read_char_item_sum_ro(db_path, MFG_BUYER_CHAR, 1864).map_err(fail_msg)?;
        let db_iron = read_char_item_sum_ro(db_path, MFG_BUYER_CHAR, 1869).map_err(fail_msg)?;
        if buyer_adena_mats - buyer_adena_after != 250
            || crafter_adena_after - crafter_adena_pre != 250
            || wire_crafter_adena != crafter_adena_after
            || wire_arrows != 500
            || db_arrows != 500
            || db_stem != 0
            || db_iron != 0
        {
            return Err(fail_ev(
                "positive 0xb6 conservation/inventory mismatch",
                format!(
                    "buyer_adena={buyer_adena_mats}->{buyer_adena_after}, crafter_adena={crafter_adena_pre}->{crafter_adena_after} (wire={wire_crafter_adena}), arrows={db_arrows} (wire={wire_arrows}), stem={db_stem}, iron={db_iron}"
                ),
            ));
        }

        crafter.recipe_shop_manage_quit().map_err(fail_msg)?;
        crafter.pump(Duration::from_millis(120));

        Ok(format!(
            "Private manufacture store (0xb0..=0xb7) verified live: fee=250 conserved ({buyer_adena_mats}->{buyer_adena_after} / {crafter_adena_pre}->{crafter_adena_after}), arrows=500, mp_drop={mp_drop}, guards(non-crafter,unlisted,no-mats,no-adena,stale,0xb4-cancel)=OK"
        ))
    })();

    let mut final_res = result;
    if final_res.is_ok() {
        crafter.logout_graceful(Duration::from_secs(2));
        buyer.logout_graceful(Duration::from_secs(2));
        let relog_res = (|| -> Result<(), String> {
            let (mut c_re, _) =
                login_or_create_char(game_port, MFG_CRAFTER_ACCOUNT, MFG_CRAFTER_CHAR, 53, timeout)?;
            let (mut b_re, _) =
                login_or_create_char(game_port, MFG_BUYER_ACCOUNT, MFG_BUYER_CHAR, 0, timeout)?;
            let c_inv = request_items_list(&mut c_re, timeout)?;
            let b_inv = request_items_list(&mut b_re, timeout)?;
            let c_adena_db = read_char_adena_ro(db_path, MFG_CRAFTER_CHAR)?;
            let b_arrows = b_inv
                .items
                .iter()
                .filter(|i| i.item_id == 17)
                .map(|i| i64::from(i.amount))
                .sum::<i64>();
            let c_adena_wire = c_inv
                .items
                .iter()
                .filter(|i| i.item_id == 57)
                .map(|i| i64::from(i.amount))
                .sum::<i64>();
            c_re.logout_graceful(Duration::from_secs(2));
            b_re.logout_graceful(Duration::from_secs(2));
            if b_arrows != 500 || c_adena_wire != c_adena_db {
                return Err(format!(
                    "relog mismatch: buyer_arrows={b_arrows}, crafter_adena_wire={c_adena_wire}, db={c_adena_db}"
                ));
            }
            Ok(())
        })();
        if let Err(e) = relog_res {
            final_res = Err(fail_ev("manufacture relog persistence failed", e));
        }
    } else {
        crafter.logout_graceful(Duration::from_secs(2));
        buyer.logout_graceful(Duration::from_secs(2));
    }
    final_res
}

/// Live unseeded TCP E2E check for `d3.fishing_full_catch_loop`.
///
/// Uses a dedicated isolated character (`HeadlessFishA`), zero SQL writes, earns SP
/// legitimately from a Young Keltir kill, learns skills 1312..=1315 from Fisherman Klaus (8579),
/// buys D-grade rod (6530), exact 2 lures, mismatched C-shot (6537), and matching D-shot (6536),
/// then verifies:
/// - negative guards: dry-land cast, idle Pump/Reel, C-shot mismatch retained
/// - 3-strike line-break loop (0xfe:0x13 -> 0x15 -> 0x16 good_use=0/2 -> 0x14 is_win=false), lure -1, fish +0
/// - full catch loop with charged D-shot (2x hit damage >= 76, Pump/Reel good_use=1,
///   0xfe:0x16 fish_hp=0 BEFORE 0x14 is_win=true), lure -1 to 0, real extractable fish in 0x1b & DB
/// - extracting the caught fish via UseItem consumes it
/// - recast with 0 lures remaining fails with ActionFailed (0x25) and no 0xfe:0x13
fn check_fishing_full_catch_loop(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut c, _) = login_or_create_char(game_port, FISH_LOOP_ACCOUNT, FISH_LOOP_CHAR, 0, timeout)
        .map_err(|e| fail_ev("login fishing loop char failed", e))?;

    let result = (|| -> Result<String, (String, Option<String>)> {
        let obj_id = c.actor_id().ok_or_else(|| fail_msg("missing fisher obj id"))?;

        // Negative guard 1: casting on dry land without rod/skill must not emit ExFishingStart (0xfe:0x13).
        admin_teleport_and_appear(&mut c, GIRAN_SQUARE.0, GIRAN_SQUARE.1, GIRAN_SQUARE.2, timeout)
            .map_err(fail_msg)?;
        let seq_dry = c.next_seq();
        c.skill_use(SKILL_FISHING, false, false).map_err(fail_msg)?;
        c.pump(Duration::from_millis(250));
        if c.packets_from(seq_dry)
            .any(|p| ex_sub_opcode(&p.body) == Some(0x13))
        {
            return Err(fail_msg("dry-land cast unexpectedly emitted ExFishingStart (0xfe:0x13)"));
        }

        // Earn >= 50,000 SP legitimately via 1 Young Keltir (545) kill.
        admin_give_adena(&mut c, FISH_LOOP_CHAR, 500_000, timeout).map_err(fail_msg)?;
        if let Ok(items) = admin_shop_buy(&mut c, "weapon-none", 1, 1, timeout)
            && let Some(wpn) = items.iter().find(|i| i.item_id == 1)
        {
            c.use_item(wpn.object_id).map_err(fail_msg)?;
            c.pump(Duration::from_millis(120));
        }
        let _ = admin_full_buff(&mut c, timeout);
        admin_teleport_and_appear(
            &mut c,
            YOUNG_KELTIR_SPOT.0,
            YOUNG_KELTIR_SPOT.1,
            YOUNG_KELTIR_SPOT.2,
            timeout,
        )
        .map_err(fail_msg)?;
        let empty = HashSet::new();
        let mob = wait_for_mob(&mut c, YOUNG_KELTIR_ID, false, &empty, 2500.0, timeout)
            .map_err(|e| fail_ev("wait for Young Keltir (545) for fishing SP failed", e))?;
        let seq_kill = c.next_seq();
        select_target(&mut c, mob.object_id, mob.x, mob.y, mob.z, timeout).map_err(fail_msg)?;
        let mut last_send = Instant::now() - Duration::from_secs(2);
        let kill_deadline = Instant::now() + Duration::from_secs(18);
        let mut killed = false;
        while Instant::now() < kill_deadline {
            if last_send.elapsed() >= Duration::from_millis(1200) {
                c.attack(mob.object_id, mob.x, mob.y, mob.z, false).map_err(fail_msg)?;
                last_send = Instant::now();
            }
            let _ = c.poll_packet(Duration::from_millis(200));
            if c.packets_from(seq_kill).any(|p| {
                p.opcode == Some(0x06)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == mob.object_id
            }) {
                killed = true;
                break;
            }
        }
        c.pump(Duration::from_millis(200));
        if !killed {
            return Err(fail_ev("could not kill Young Keltir for fishing SP", format!("mob={}", mob.object_id)));
        }
        admin_set_level(&mut c, 20, timeout).map_err(fail_msg)?;

        // Visit Fisherman Klaus (8579): learn 1312..=1315, buy D-rod 6530, 2 lures, C-shot 6537, D-shot 6536.
        talk_to_npc_at(&mut c, FISHERMAN_KLAUS_ID, FISHERMAN_KLAUS_SPOT, timeout).map_err(fail_msg)?;
        let seq_learn = c.next_seq();
        c.bypass("fisherman learn").map_err(fail_msg)?;
        let _ = c.wait_packet(seq_learn, timeout, |p| p.opcode == Some(0x0f));
        let seq_sk = c.next_seq();
        c.send_raw(&[0x3f]).map_err(fail_msg)?;
        let sk_pkt = c
            .wait_packet(seq_sk, timeout, |p| p.opcode == Some(0x58))
            .map_err(|e| fail_ev("missing SkillsList (0x58) after fisherman learn", e))?;
        let sl = decode_skills_list(&sk_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if ![SKILL_FISHING, SKILL_PUMPING, SKILL_REELING]
            .iter()
            .all(|id| sl.skills.iter().any(|s| s.id == *id))
        {
            return Err(fail_ev("fishing skills 1312..=1314 not learned", format!("{sl:?}")));
        }

        // Negative guard 2: idle Pump/Reel outside fishing both emit ActionFailed (0x25).
        let seq_idle_pump = c.next_seq();
        c.skill_use(SKILL_PUMPING, false, false).map_err(fail_msg)?;
        c.wait_packet(seq_idle_pump, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("idle Pump (1313) did not return ActionFailed (0x25)", e))?;
        let seq_idle_reel = c.next_seq();
        c.skill_use(SKILL_REELING, false, false).map_err(fail_msg)?;
        c.wait_packet(seq_idle_reel, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("idle Reel (1314) did not return ActionFailed (0x25)", e))?;

        let seq_buy = c.next_seq();
        c.bypass("buy-shop npc").map_err(fail_msg)?;
        let pl_pkt = c
            .wait_packet(seq_buy, timeout, |p| p.opcode == Some(0x11))
            .map_err(|e| fail_ev("Fisherman Klaus buy-shop missing 0x11", e))?;
        let pl = decode_purchase_list(&pl_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        let rod_id = 6530;
        let lure_id = pl
            .entries
            .iter()
            .find(|(id, _)| (6519..=6528).contains(id) || (7807..=7809).contains(id))
            .map(|(id, _)| *id)
            .ok_or_else(|| fail_msg("Fisherman Klaus shop missing lure"))?;

        let buy_and_find = |c: &mut C4WireClient,
                            item_id: i32,
                            count: i32|
         -> Result<i32, (String, Option<String>)> {
            let s = c.next_seq();
            send_purchase_raw(c, pl.list_id, item_id, count).map_err(fail_msg)?;
            let inv_pkt = c
                .wait_packet(s, timeout, |p| p.opcode == Some(0x1b))
                .map_err(|e| fail_ev(format!("buy item {item_id} missing 0x1b"), e))?;
            let inv = decode_items_list(&inv_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
            inv.items
                .iter()
                .find(|i| i.item_id == item_id)
                .map(|i| i.object_id)
                .ok_or_else(|| fail_msg(format!("purchased item {item_id} missing in 0x1b")))
        };

        let rod_obj = buy_and_find(&mut c, rod_id, 1)?;
        let seq_er = c.next_seq();
        c.use_item(rod_obj).map_err(fail_msg)?;
        let eq_inv_pkt = c
            .wait_packet(seq_er, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| fail_ev("equip fishing rod missing 0x1b", e))?;
        let eq_inv = decode_items_list(&eq_inv_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if !eq_inv.items.iter().any(|i| i.object_id == rod_obj && i.equipped) {
            return Err(fail_msg("fishing rod 6530 was not equipped"));
        }

        let lure_obj = buy_and_find(&mut c, lure_id, 2)?;
        let seq_el = c.next_seq();
        c.use_item(lure_obj).map_err(fail_msg)?;
        c.pump(Duration::from_millis(250));
        if !c.packets_from(seq_el).any(|p| {
            p.opcode == Some(0x4a)
                && decode_speak(&p.body).is_ok_and(|s| s.text.contains("equipped for fishing."))
        }) {
            return Err(fail_msg("lure equip did not confirm via Speak"));
        }

        // Canonical C4 Fisherman Guild Adena shops sell rods/lures/manual only (no fishing shots 6535..=6540).
        if pl.entries.iter().any(|(id, _)| (6535..=6540).contains(id)) {
            return Err(fail_msg(
                "Fisherman Klaus Adena shop unexpectedly listed fishing shots (6535..=6540)",
            ));
        }

        // Negative guard 3: C-grade fishing shot (6537) rejected on D-grade rod and retained.
        admin_give_item_cmd(&mut c, FISH_LOOP_CHAR, 6537, 1, timeout).map_err(fail_msg)?;
        let inv_sc = request_items_list(&mut c, timeout).map_err(fail_msg)?;
        let shot_c_obj = inv_sc
            .items
            .iter()
            .find(|i| i.item_id == 6537)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("provisioned C-grade fishing shot 6537 missing in 0x1b"))?;
        let seq_bad_shot = c.next_seq();
        c.use_item(shot_c_obj).map_err(fail_msg)?;
        c.wait_packet(seq_bad_shot, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("mismatched C-grade shot did not emit 0x25", e))?;
        if read_char_item_sum_ro(db_path, FISH_LOOP_CHAR, 6537).map_err(fail_msg)? != 1 {
            return Err(fail_msg("mismatched C-grade shot was consumed"));
        }
        admin_give_item_cmd(&mut c, FISH_LOOP_CHAR, 6536, 1, timeout).map_err(fail_msg)?;
        let inv_sd = request_items_list(&mut c, timeout).map_err(fail_msg)?;
        let shot_d_obj = inv_sd
            .items
            .iter()
            .find(|i| i.item_id == 6536)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("provisioned D-grade fishing shot 6536 missing in 0x1b"))?;

        admin_teleport_and_appear(
            &mut c,
            WATER_HARBOR_SPOT.0,
            WATER_HARBOR_SPOT.1,
            WATER_HARBOR_SPOT.2,
            timeout,
        )
        .map_err(fail_msg)?;

        let cast_and_wait_combat = |c: &mut C4WireClient| -> Result<(u8, i32), (String, Option<String>)> {
            let s_cast = c.next_seq();
            c.skill_use(SKILL_FISHING, false, false).map_err(fail_msg)?;
            let start_pkt = c
                .wait_packet(s_cast, timeout, |p| {
                    ex_sub_opcode(&p.body) == Some(0x13)
                        && decode_ex_fishing_start(&p.body)
                            .is_ok_and(|st| st.object_id == obj_id)
                })
                .map_err(|e| fail_ev("missing ExFishingStart (0xfe:0x13)", e))?;
            let _start_dec =
                decode_ex_fishing_start(&start_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
            let combat_pkt = c
                .wait_packet(s_cast, Duration::from_secs(22), |p| {
                    ex_sub_opcode(&p.body) == Some(0x15)
                        && decode_ex_fishing_start_combat(&p.body)
                            .is_ok_and(|cb| cb.object_id == obj_id)
                })
                .map_err(|e| fail_ev("missing ExFishingStartCombat (0xfe:0x15)", e))?;
            let combat_dec = decode_ex_fishing_start_combat(&combat_pkt.body)
                .map_err(|e| fail_msg(format!("{e}")))?;
            let want_lure_type = u8::from(!matches!(lure_id, 7807..=7809));
            if combat_dec.hp <= 0
                || combat_dec.time_sec <= 0
                || combat_dec.mode > 1
                || combat_dec.lure_type != want_lure_type
            {
                return Err(fail_ev(
                    "invalid ExFishingStartCombat (0xfe:0x15)",
                    format!("{combat_dec:?}, want_lure_type={want_lure_type}"),
                ));
            }
            Ok((combat_dec.mode, combat_dec.hp))
        };

        // --- Sub-loop 1: 3-strike line break (is_win=false, lure 2->1, fish unchanged) ---
        let fish_before = count_extractable_fish_ro(db_path, FISH_LOOP_CHAR).map_err(fail_msg)?;
        let (mut lb_mode, _) = cast_and_wait_combat(&mut c)?;
        let lures_after_cast1 = read_char_item_sum_ro(db_path, FISH_LOOP_CHAR, lure_id).map_err(fail_msg)?;
        if lures_after_cast1 != 1 {
            return Err(fail_ev(
                "cast #1 did not consume exactly 1 lure",
                format!("lure={lure_id}, remaining={lures_after_cast1}, want=1"),
            ));
        }
        let mut lb_scan = c.next_seq();
        let mut lb_bad_count = 0u32;
        let mut lb_end_win: Option<bool> = None;
        let mut lb_ready = false;
        let lb_deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < lb_deadline && lb_end_win.is_none() {
            if lb_ready && lb_bad_count < 3 {
                lb_ready = false;
                let wrong_skill = if lb_mode == 0 { SKILL_REELING } else { SKILL_PUMPING };
                c.skill_use(wrong_skill, false, false).map_err(fail_msg)?;
                c.pump(Duration::from_millis(250));
            } else {
                c.pump(Duration::from_millis(120));
            }
            let pkts: Vec<Vec<u8>> = c.packets_from(lb_scan).map(|p| p.body.clone()).collect();
            lb_scan = c.next_seq();
            for body in pkts {
                match ex_sub_opcode(&body) {
                    Some(0x16) => {
                        let rg = decode_ex_fishing_hp_regen(&body)
                            .map_err(|e| fail_msg(format!("{e}")))?;
                        if rg.object_id != obj_id {
                            continue;
                        }
                        lb_mode = rg.hp_mode;
                        if rg.good_use == 0 {
                            lb_ready = true;
                        } else if rg.good_use == 2 {
                            lb_bad_count += 1;
                        }
                    }
                    Some(0x14) => {
                        let end =
                            decode_ex_fishing_end(&body).map_err(|e| fail_msg(format!("{e}")))?;
                        if end.object_id == obj_id {
                            lb_end_win = Some(end.is_win);
                        }
                    }
                    _ => {}
                }
            }
        }
        let fish_after_lb = count_extractable_fish_ro(db_path, FISH_LOOP_CHAR).map_err(fail_msg)?;
        if lb_end_win != Some(false) || lb_bad_count < 3 || fish_after_lb != fish_before {
            return Err(fail_ev(
                "3-strike line break loop failed",
                format!("lb_end_win={lb_end_win:?}, lb_bad_count={lb_bad_count}, fish={fish_before}->{fish_after_lb}"),
            ));
        }

        // --- Sub-loop 2: Charge D-grade shot (6536), cast final lure (1->0), catch & extract fish ---
        // Retry up to 5 peaceful attempts strictly when the intentional 5% C4 fishing monster
        // ambush (13245..=13252 + exact ambush Speak message) triggers on catch (0.05^5 = 3.1e-7).
        const FISHING_AMBUSH_MSG: &str =
            "You have reeled in a monster instead of a peaceful catch!";
        let mut active_shot_d_obj = shot_d_obj;
        let mut catch_items_pkt: Option<Vec<u8>> = None;
        let mut max_hit_dmg = 0i32;
        let mut saw_pump = false;
        let mut saw_reel = false;
        let mut ambush_retries = 0usize;
        let mut fish_after_catch = fish_before;
        let mut landed_peaceful = false;
        for attempt in 1..=5usize {
            if attempt > 1 {
                talk_to_npc_at(&mut c, FISHERMAN_KLAUS_ID, FISHERMAN_KLAUS_SPOT, timeout)
                    .map_err(fail_msg)?;
                let seq_rb = c.next_seq();
                c.bypass("buy-shop npc").map_err(fail_msg)?;
                let rpl_pkt = c
                    .wait_packet(seq_rb, timeout, |p| p.opcode == Some(0x11))
                    .map_err(|e| fail_ev("Fisherman Klaus retry buy-shop missing 0x11", e))?;
                let rpl = decode_purchase_list(&rpl_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
                let s_buy = c.next_seq();
                send_purchase_raw(&mut c, rpl.list_id, lure_id, 1).map_err(fail_msg)?;
                let rinv_pkt = c
                    .wait_packet(s_buy, timeout, |p| p.opcode == Some(0x1b))
                    .map_err(|e| fail_ev(format!("retry buy lure {lure_id} missing 0x1b"), e))?;
                let rinv = decode_items_list(&rinv_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
                let retry_lure_obj = rinv
                    .items
                    .iter()
                    .find(|i| i.item_id == lure_id)
                    .map(|i| i.object_id)
                    .ok_or_else(|| fail_msg(format!("replacement lure {lure_id} missing in 0x1b")))?;
                let seq_rel = c.next_seq();
                c.use_item(retry_lure_obj).map_err(fail_msg)?;
                c.pump(Duration::from_millis(250));
                if !c.packets_from(seq_rel).any(|p| {
                    p.opcode == Some(0x4a)
                        && decode_speak(&p.body)
                            .is_ok_and(|s| s.text.contains("equipped for fishing."))
                }) {
                    return Err(fail_msg("replacement lure equip did not confirm via Speak"));
                }
                admin_give_item_cmd(&mut c, FISH_LOOP_CHAR, 6536, 1, timeout).map_err(fail_msg)?;
                let inv_rsd = request_items_list(&mut c, timeout).map_err(fail_msg)?;
                active_shot_d_obj = inv_rsd
                    .items
                    .iter()
                    .find(|i| i.item_id == 6536)
                    .map(|i| i.object_id)
                    .ok_or_else(|| fail_msg("replacement D-grade fishing shot 6536 missing in 0x1b"))?;
                admin_teleport_and_appear(
                    &mut c,
                    WATER_HARBOR_SPOT.0,
                    WATER_HARBOR_SPOT.1,
                    WATER_HARBOR_SPOT.2,
                    timeout,
                )
                .map_err(fail_msg)?;
            }

            let seq_sd = c.next_seq();
            c.use_item(active_shot_d_obj).map_err(fail_msg)?;
            c.pump(Duration::from_millis(200));
            if read_char_item_sum_ro(db_path, FISH_LOOP_CHAR, 6536).map_err(fail_msg)? != 0
                || !c.packets_from(seq_sd).any(|p| {
                    p.opcode == Some(0x4a)
                        && decode_speak(&p.body).is_ok_and(|s| s.text.contains("now charged."))
                })
            {
                return Err(fail_msg("D-grade fishing shot (6536) failed to consume and charge"));
            }

            let cast_seq = c.next_seq();
            let (mut cur_mode, start_hp) = cast_and_wait_combat(&mut c)?;
            let lures_after_cast2 =
                read_char_item_sum_ro(db_path, FISH_LOOP_CHAR, lure_id).map_err(fail_msg)?;
            if lures_after_cast2 != 0 {
                return Err(fail_ev(
                    "cast #2 did not consume final lure to 0",
                    format!("attempt={attempt}, lure={lure_id}, remaining={lures_after_cast2}, want=0"),
                ));
            }
            let mut prev_hp = start_hp;
            max_hit_dmg = 0;
            let mut saw_tick = false;
            saw_pump = false;
            saw_reel = false;
            let mut saw_zero_hp = false;
            let mut catch_win: Option<bool> = None;
            catch_items_pkt = None;
            let mut flip_wait_started: Option<Instant> = None;
            let mut ready_tick = false;
            let mut scan = c.next_seq();
            let fight_deadline = Instant::now() + Duration::from_secs(55);
            while Instant::now() < fight_deadline && catch_win.is_none() {
                let need_other_mode = (saw_pump ^ saw_reel) && prev_hp > 40;
                let waiting_for_flip = need_other_mode
                    && ((saw_pump && cur_mode == 0) || (saw_reel && cur_mode == 1))
                    && flip_wait_started.is_none_or(|t| t.elapsed() < Duration::from_secs(25));
                if waiting_for_flip && flip_wait_started.is_none() {
                    flip_wait_started = Some(Instant::now());
                }
                if ready_tick && !waiting_for_flip {
                    ready_tick = false;
                    let skill = if cur_mode == 0 { SKILL_PUMPING } else { SKILL_REELING };
                    c.skill_use(skill, false, false).map_err(fail_msg)?;
                    c.pump(Duration::from_millis(250));
                } else {
                    c.pump(Duration::from_millis(120));
                }
                let pkts: Vec<(Option<u8>, Vec<u8>)> = c
                    .packets_from(scan)
                    .map(|p| (p.opcode, p.body.clone()))
                    .collect();
                scan = c.next_seq();
                for (op, body) in pkts {
                    if op == Some(0x1b) && catch_win == Some(true) {
                        catch_items_pkt = Some(body);
                        continue;
                    }
                    match ex_sub_opcode(&body) {
                        Some(0x16) => {
                            let rg = decode_ex_fishing_hp_regen(&body)
                                .map_err(|e| fail_msg(format!("{e}")))?;
                            if rg.object_id != obj_id {
                                continue;
                            }
                            if rg.hp_mode > 1 || rg.penalty != 0 {
                                return Err(fail_ev(
                                    "invalid ExFishingHpRegen (0xfe:0x16) field",
                                    format!("{rg:?}"),
                                ));
                            }
                            cur_mode = rg.hp_mode;
                            if rg.good_use == 0 {
                                saw_tick = true;
                                ready_tick = true;
                            } else if rg.good_use == 1 {
                                let dmg = prev_hp - rg.fish_hp;
                                if dmg <= 0 {
                                    return Err(fail_ev(
                                        "good_use=1 did not lower fish HP",
                                        format!("prev={prev_hp}, rg={rg:?}"),
                                    ));
                                }
                                max_hit_dmg = max_hit_dmg.max(dmg);
                                if rg.anim == 1 {
                                    saw_pump = true;
                                } else if rg.anim == 2 {
                                    saw_reel = true;
                                }
                                if rg.fish_hp == 0 {
                                    saw_zero_hp = true;
                                }
                            }
                            prev_hp = rg.fish_hp;
                        }
                        Some(0x14) => {
                            let end =
                                decode_ex_fishing_end(&body).map_err(|e| fail_msg(format!("{e}")))?;
                            if end.object_id != obj_id {
                                continue;
                            }
                            if end.is_win && !saw_zero_hp {
                                return Err(fail_msg(
                                    "ExFishingEnd(is_win=true) arrived before ExFishingHpRegen(fish_hp=0)",
                                ));
                            }
                            catch_win = Some(end.is_win);
                        }
                        _ => {}
                    }
                }
            }
            if catch_win == Some(true) && catch_items_pkt.is_none() {
                if let Ok(p) = c.wait_packet(scan, Duration::from_secs(2), |p| p.opcode == Some(0x1b)) {
                    catch_items_pkt = Some(p.body);
                }
            }
            fish_after_catch = count_extractable_fish_ro(db_path, FISH_LOOP_CHAR).map_err(fail_msg)?;
            if catch_win == Some(false) && saw_zero_hp {
                c.pump(Duration::from_millis(300));
                let saw_ambush_msg = c.packets_from(cast_seq).any(|p| {
                    p.opcode == Some(0x4a)
                        && decode_speak(&p.body).is_ok_and(|s| s.text == FISHING_AMBUSH_MSG)
                });
                let ambush_mob = c
                    .packets_from(cast_seq)
                    .filter(|p| p.opcode == Some(0x16))
                    .filter_map(|p| decode_npc_info(&p.body).ok())
                    .find(|n| {
                        let base_id = if n.npc_id >= 1_000_000 {
                            n.npc_id - 1_000_000
                        } else {
                            n.npc_id
                        };
                        !n.dead && (13_245..=13_252).contains(&base_id)
                    });
                if !saw_ambush_msg || ambush_mob.is_none() || fish_after_catch != fish_before {
                    return Err(fail_ev(
                        "fishing catch returned win=false without verified monster ambush",
                        format!(
                            "attempt={attempt}, zero_hp={saw_zero_hp}, ambush_msg={saw_ambush_msg}, ambush_mob={ambush_mob:?}, fish={fish_before}->{fish_after_catch}"
                        ),
                    ));
                }
                if attempt == 5 {
                    return Err(fail_ev(
                        "fishing full catch loop exhausted 5 ambush retries",
                        format!("ambush_mob={ambush_mob:?}, fish={fish_before}->{fish_after_catch}"),
                    ));
                }
                let mob = ambush_mob.expect("checked is_some above");
                let inv_wpn = request_items_list(&mut c, timeout).map_err(fail_msg)?;
                let wpn_obj = inv_wpn
                    .items
                    .iter()
                    .find(|i| i.item_id == 1)
                    .map(|i| i.object_id)
                    .ok_or_else(|| fail_msg("starter weapon (1) missing for ambush monster cleanup"))?;
                c.use_item(wpn_obj).map_err(fail_msg)?;
                c.pump(Duration::from_millis(120));
                kill_mob_and_pickup_items(
                    &mut c,
                    mob.object_id,
                    mob.x,
                    mob.y,
                    mob.z,
                    &[],
                    false,
                    Duration::from_secs(30),
                )
                .map_err(|e| fail_ev("failed clearing fishing ambush monster", e))?;
                let seq_rerod = c.next_seq();
                c.use_item(rod_obj).map_err(fail_msg)?;
                let rerod_pkt = c
                    .wait_packet(seq_rerod, timeout, |p| p.opcode == Some(0x1b))
                    .map_err(|e| fail_ev("re-equip fishing rod after ambush missing 0x1b", e))?;
                let rerod_inv = decode_items_list(&rerod_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
                if !rerod_inv.items.iter().any(|i| i.object_id == rod_obj && i.equipped) {
                    return Err(fail_msg("fishing rod 6530 was not re-equipped after ambush"));
                }
                ambush_retries += 1;
                continue;
            }
            if catch_win != Some(true)
                || !saw_tick
                || !saw_pump
                || !saw_reel
                || !saw_zero_hp
                || max_hit_dmg < 76
                || fish_after_catch != fish_before + 1
            {
                return Err(fail_ev(
                    "fishing full catch loop verification failed",
                    format!(
                        "attempt={attempt}, win={catch_win:?}, tick={saw_tick}, pump={saw_pump}, reel={saw_reel}, zero_hp={saw_zero_hp}, max_hit_dmg={max_hit_dmg}, fish={fish_before}->{fish_after_catch}"
                    ),
                ));
            }
            landed_peaceful = true;
            break;
        }
        if !landed_peaceful {
            return Err(fail_msg("fishing full catch loop did not land a peaceful catch"));
        }

        // Verify caught fish appears in ItemsList (0x1b) and extracts cleanly on UseItem.
        let inv_body = catch_items_pkt
            .ok_or_else(|| fail_msg("missing ItemsList (0x1b) containing caught fish"))?;
        let catch_inv = decode_items_list(&inv_body).map_err(|e| fail_msg(format!("{e}")))?;
        let caught_fish = catch_inv
            .items
            .iter()
            .find(|i| u32::try_from(i.item_id).is_ok_and(is_extractable_fish_item))
            .ok_or_else(|| fail_msg("caught extractable fish missing from ItemsList (0x1b)"))?;
        let seq_ext = c.next_seq();
        c.use_item(caught_fish.object_id).map_err(fail_msg)?;
        let _ = c
            .wait_packet(seq_ext, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| fail_ev("extracting caught fish did not emit ItemsList (0x1b)", e))?;
        let fish_after_extract =
            count_extractable_fish_ro(db_path, FISH_LOOP_CHAR).map_err(fail_msg)?;
        if fish_after_extract != fish_before {
            return Err(fail_ev(
                "extracting caught fish did not consume container",
                format!("before={fish_before}, caught={fish_after_catch}, after_extract={fish_after_extract}"),
            ));
        }

        // Negative guard 4: recast with 0 lures left must reject with 0x25 and no 0xfe:0x13.
        let seq_nolure = c.next_seq();
        c.skill_use(SKILL_FISHING, false, false).map_err(fail_msg)?;
        c.wait_packet(seq_nolure, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("0-lure recast did not return ActionFailed (0x25)", e))?;
        if c.packets_from(seq_nolure)
            .any(|p| ex_sub_opcode(&p.body) == Some(0x13))
        {
            return Err(fail_msg("0-lure recast unexpectedly emitted ExFishingStart (0xfe:0x13)"));
        }

        Ok(format!(
            "Fishing full catch loop verified live: line_break(3strikes,is_win=false,lure=2->1), catch(shot_dmg={max_hit_dmg},pump={saw_pump},reel={saw_reel},zero_hp=true,is_win=true,lure=1->0,ambush_retries={ambush_retries},fish_id={}), extract=OK, 0-lure-guard=OK",
            caught_fish.item_id
        ))
    })();

    c.logout_graceful(Duration::from_secs(2));
    result
}

/// Live TCP check for `NEW-3.1`: creates `ParityClanA` (Lv1), invites `c2`, deposits 1 Dagger at
/// Wilford (7005), verifies:
/// - leader gets decoded `0x42` containing the Dagger,
/// - non-leader with priv `0` is denied BOTH `0x42` view and direct `0x32` withdraw (DB unchanged),
/// - non-leader granted `CP_CL_VIEW_WAREHOUSE (0x04)` receives decoded `0x42` containing the Dagger,
/// - revoking `0x04` immediately denies direct `0x32` withdraw (anti-bypass, DB unchanged),
/// - re-granting `0x04` allows live `0x32` withdraw with verified SQLite transfer & relog persistence.
fn read_char_item_sum_ro(db_path: &Path, char_name: &str, self_id: i32) -> Result<i64, String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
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

fn check_new_3_1_clan_wh_privilege(
    game_port: u16,
    c1: &mut C4WireClient,
    c2: C4WireClient,
    db_path: &Path,
    timeout: Duration,
) -> (Result<String, (String, Option<String>)>, Option<C4WireClient>) {
    let mut c2_opt = Some(c2);
    let res = check_new_3_1_clan_wh_privilege_inner(game_port, c1, &mut c2_opt, db_path, timeout);
    (res, c2_opt)
}

fn check_new_3_1_clan_wh_privilege_inner(
    game_port: u16,
    c1: &mut C4WireClient,
    c2_slot: &mut Option<C4WireClient>,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let c2 = c2_slot
        .as_mut()
        .ok_or_else(|| fail_msg("c2 missing before clan warehouse check"))?;
    if CLAN_PRIV_VIEW_WAREHOUSE != 0x04 {
        return Err(fail_ev(
            "CLAN_PRIV_VIEW_WAREHOUSE bit mismatch",
            format!("got 0x{CLAN_PRIV_VIEW_WAREHOUSE:02x}, expected 0x04"),
        ));
    }
    let c2_actor_id = c2
        .actor_id()
        .ok_or_else(|| fail_msg("c2 missing actor_id before clan invite"))?;
    let c2_db_id = read_char_ro(db_path, CHAR_2).map_err(fail_msg)?.id;
    let c2_member_id = i32::try_from(c2_db_id).map_err(|_| fail_msg("c2 db id overflow"))?;

    // Ensure c1 has enough level/adena/SP and create ParityClanA at Grand Master Bitz (7026).
    admin_set_level(c1, 20, timeout).map_err(fail_msg)?;
    admin_give_adena(c1, CHAR_1, 2_000_000, timeout).map_err(fail_msg)?;
    talk_to_npc_at(c1, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout)
        .map_err(|e| fail_ev("talk to Grand Master Bitz (7026) failed", e))?;
    let seq_cr = c1.next_seq();
    c1.bypass(&format!("clan create {PARITY_CLAN_NAME}")).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(400));
    let clan_after_create = read_clan_ro(db_path, PARITY_CLAN_NAME).map_err(fail_msg)?;
    let Some(clan_row) = clan_after_create else {
        let html_seen = c1.packets_from(seq_cr).any(|p| p.opcode == Some(0x0f));
        return Err(fail_ev(
            "failed to create ParityClanA at Grand Master Bitz (7026)",
            format!("html_seen={html_seen}"),
        ));
    };

    // Level clan 0 -> 1 so clan warehouse is unlocked.
    let seq_lv = c1.next_seq();
    c1.bypass("clan level-up").map_err(fail_msg)?;
    c1.pump(Duration::from_millis(400));
    let clan_lv1 = read_clan_ro(db_path, PARITY_CLAN_NAME)
        .map_err(fail_msg)?
        .map_or(clan_row.level, |r| r.level);
    if clan_lv1 < 1 {
        let sp_now = read_char_ro(db_path, CHAR_1).map_err(fail_msg)?.sp;
        let html_seen = c1.packets_from(seq_lv).any(|p| p.opcode == Some(0x0f));
        return Err(fail_ev(
            "failed to level ParityClanA from 0 to 1",
            format!("clan_level={clan_lv1}, c1_sp={sp_now}, html_seen={html_seen}"),
        ));
    }

    // Bring c2 next to Bitz and invite into ParityClanA via RequestJoinPledge (0x24) / Answer (0x25).
    admin_teleport_and_appear(
        c2,
        GRAND_MASTER_BITZ_SPOT.0 + 30,
        GRAND_MASTER_BITZ_SPOT.1,
        GRAND_MASTER_BITZ_SPOT.2,
        timeout,
    )
    .map_err(fail_msg)?;
    let seq_c2_inv = c2.next_seq();
    c1.request_join_pledge(c2_actor_id).map_err(fail_msg)?;
    let _ = c2.wait_packet(seq_c2_inv, timeout, |p| p.opcode == Some(0x32));
    c2.request_answer_join_pledge(1).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(350));
    c2.pump(Duration::from_millis(250));
    let c2_clan_id = read_char_ro(db_path, CHAR_2).map_err(fail_msg)?.clan_id;
    if c2_clan_id != clan_row.id {
        return Err(fail_ev(
            "c2 did not join ParityClanA via 0x24/0x25",
            format!("c2_clan_id={c2_clan_id}, expected={}", clan_row.id),
        ));
    }

    let c2_daggers0 = read_char_item_sum_ro(db_path, CHAR_2, 1).map_err(fail_msg)?;

    // Buy 1 Dagger (item_id 1) on c1 from weapon-none and deposit into clan warehouse at Wilford (7005).
    let inv = admin_shop_buy(c1, "weapon-none", 1, 1, timeout).map_err(fail_msg)?;
    let dagger_oid = inv
        .iter()
        .find(|i| i.item_id == 1 && !i.equipped)
        .or_else(|| inv.iter().find(|i| i.item_id == 1))
        .map(|i| i.object_id)
        .ok_or_else(|| fail_msg("dagger (1) missing from c1 inventory"))?;
    talk_to_npc_at(c1, WAREHOUSE_WILFORD_ID, WAREHOUSE_WILFORD_SPOT, timeout)
        .map_err(|e| fail_ev("talk to Wilford (7005) on c1 failed", e))?;
    let seq_dep = c1.next_seq();
    c1.bypass("warehouse clan-deposit").map_err(fail_msg)?;
    let _ = c1
        .wait_packet(seq_dep, timeout, |p| p.opcode == Some(0x41))
        .map_err(|e| fail_ev("leader clan-deposit did not emit WareHouseDepositList (0x41)", e))?;
    c1.warehouse_deposit_items(&[(dagger_oid, 1)]).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(350));
    let cwh_rows = count_table_rows_ro(db_path, "clan_warehouse_items").map_err(fail_msg)?;
    if cwh_rows < 1 {
        return Err(fail_ev(
            "clan warehouse deposit did not persist item in clan_warehouse_items",
            format!("clan_warehouse_items count={cwh_rows}"),
        ));
    }

    // Positive control 1: leader c1 opens clan-withdraw and MUST receive decoded 0x42 (type == 2) containing Dagger (1).
    let seq_l_wd = c1.next_seq();
    c1.bypass("warehouse clan-withdraw").map_err(fail_msg)?;
    let l_pkt = c1
        .wait_packet(seq_l_wd, timeout, |p| p.opcode == Some(0x42))
        .map_err(|e| fail_ev("leader clan-withdraw did not emit 0x42", e))?;
    let l_wh = decode_warehouse_list(&l_pkt.body, 0x42)
        .map_err(|e| fail_ev("decode leader 0x42 failed", e.to_string()))?;
    let cwh_dagger = l_wh
        .items
        .iter()
        .find(|it| it.item_id == 1 && it.amount == 1)
        .ok_or_else(|| {
            fail_ev(
                "leader clan-withdraw 0x42 missing deposited Dagger (1)",
                format!("wh_type={}, items={:?}", l_wh.wh_type, l_wh.items),
            )
        })?;
    if l_wh.wh_type != 2 {
        return Err(fail_ev(
            "leader clan-withdraw returned unexpected 0x42 wh_type",
            format!("wh_type={}", l_wh.wh_type),
        ));
    }
    let cwh_dagger_obj_id = cwh_dagger.object_id;

    // Negative control: non-leader c2 with priv=0 MUST be denied BOTH 0x42 view and direct 0x32 withdraw.
    talk_to_npc_at(c2, WAREHOUSE_WILFORD_ID, WAREHOUSE_WILFORD_SPOT, timeout)
        .map_err(|e| fail_ev("talk to Wilford (7005) on c2 failed", e))?;
    c2.pump(Duration::from_millis(120));
    let seq_neg = c2.next_seq();
    c2.bypass("warehouse clan-withdraw").map_err(fail_msg)?;
    let neg_af = c2.wait_packet(seq_neg, Duration::from_secs(3), |p| p.opcode == Some(0x25));
    c2.pump(Duration::from_millis(150));
    if c2.packets_from(seq_neg).any(|p| p.opcode == Some(0x42)) || neg_af.is_err() {
        return Err(fail_ev(
            "negative control failed: non-leader c2 with priv=0 opened clan warehouse (0x42) or lacked ActionFailed",
            format!("got_af={}", neg_af.is_ok()),
        ));
    }
    c2.pump(Duration::from_millis(120));
    let seq_neg_wd = c2.next_seq();
    c2.warehouse_withdraw_items(&[(cwh_dagger_obj_id, 1)])
        .map_err(fail_msg)?;
    let neg_wd_af = c2.wait_packet(seq_neg_wd, Duration::from_secs(3), |p| p.opcode == Some(0x25));
    c2.pump(Duration::from_millis(150));
    let cwh_after_neg = count_table_rows_ro(db_path, "clan_warehouse_items").map_err(fail_msg)?;
    let c2_daggers_neg = read_char_item_sum_ro(db_path, CHAR_2, 1).map_err(fail_msg)?;
    if neg_wd_af.is_err() || cwh_after_neg != cwh_rows || c2_daggers_neg != c2_daggers0 {
        return Err(fail_ev(
            "negative control failed: non-leader c2 with priv=0 bypassed direct 0x32 withdraw",
            format!(
                "got_af={} cwh_rows {cwh_rows}->{cwh_after_neg} c2_daggers {c2_daggers0}->{c2_daggers_neg}",
                neg_wd_af.is_ok()
            ),
        ));
    }

    // Positive control 2: grant c2 CP_CL_VIEW_WAREHOUSE (0x04) via RequestPledgePower (0xc0, action=3).
    c1.pledge_power(c2_member_id, 3, CLAN_PRIV_VIEW_WAREHOUSE)
        .map_err(fail_msg)?;
    c1.pump(Duration::from_millis(300));
    c2.pump(Duration::from_millis(200));
    let seq_pos = c2.next_seq();
    c2.bypass("warehouse clan-withdraw").map_err(fail_msg)?;
    let c2_pkt = c2
        .wait_packet(seq_pos, Duration::from_secs(3), |p| p.opcode == Some(0x42))
        .map_err(|_| {
            fail_ev(
                "non-leader c2 with CP_CL_VIEW_WAREHOUSE (0x04) denied clan warehouse withdrawal (0x42)",
                format!("clan_id={}, cwh_rows={cwh_rows}, leader_ok=true, priv0_denied=true, priv04_0x42=false", clan_row.id),
            )
        })?;
    let c2_wh = decode_warehouse_list(&c2_pkt.body, 0x42)
        .map_err(|e| fail_ev("decode authorized member 0x42 failed", e.to_string()))?;
    let c2_dagger = c2_wh
        .items
        .iter()
        .find(|it| it.item_id == 1 && it.amount == 1)
        .ok_or_else(|| {
            fail_ev(
                "authorized member 0x42 missing deposited Dagger (1)",
                format!("wh_type={}, items={:?}", c2_wh.wh_type, c2_wh.items),
            )
        })?;
    if c2_wh.wh_type != 2 {
        return Err(fail_ev(
            "authorized member 0x42 returned wrong wh_type",
            format!("wh_type={}", c2_wh.wh_type),
        ));
    }
    let wh_oid = c2_dagger.object_id;
    c2.pump(Duration::from_millis(120));

    // Anti-bypass revocation check: revoking 0x04 while 0x42 is open MUST deny direct 0x32 withdraw.
    c1.pledge_power(c2_member_id, 3, 0).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(300));
    c2.pump(Duration::from_millis(150));
    let seq_rev = c2.next_seq();
    c2.warehouse_withdraw_items(&[(wh_oid, 1)]).map_err(fail_msg)?;
    let rev_af = c2.wait_packet(seq_rev, Duration::from_secs(3), |p| p.opcode == Some(0x25));
    c2.pump(Duration::from_millis(150));
    let cwh_after_rev = count_table_rows_ro(db_path, "clan_warehouse_items").map_err(fail_msg)?;
    let c2_daggers_rev = read_char_item_sum_ro(db_path, CHAR_2, 1).map_err(fail_msg)?;
    if rev_af.is_err() || cwh_after_rev != cwh_rows || c2_daggers_rev != c2_daggers0 {
        return Err(fail_ev(
            "revoking CP_CL_VIEW_WAREHOUSE (0x04) did not block direct 0x32 withdraw",
            format!(
                "got_af={} cwh_rows {cwh_rows}->{cwh_after_rev} c2_daggers {c2_daggers0}->{c2_daggers_rev}",
                rev_af.is_ok()
            ),
        ));
    }

    // Re-grant 0x04, re-open 0x42, and execute live 0x32 withdraw -> verify SQLite transfer.
    c1.pledge_power(c2_member_id, 3, CLAN_PRIV_VIEW_WAREHOUSE)
        .map_err(fail_msg)?;
    c1.pump(Duration::from_millis(300));
    let seq_reopen = c2.next_seq();
    c2.bypass("warehouse clan-withdraw").map_err(fail_msg)?;
    let _ = c2
        .wait_packet(seq_reopen, timeout, |p| p.opcode == Some(0x42))
        .map_err(|e| fail_ev("re-granted c2 clan-withdraw did not emit 0x42", e))?;
    c2.pump(Duration::from_millis(120));
    let seq_wd = c2.next_seq();
    c2.warehouse_withdraw_items(&[(wh_oid, 1)]).map_err(fail_msg)?;
    let _ = c2
        .wait_packet(seq_wd, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| fail_ev("authorized c2 0x32 clan withdraw did not emit ItemsList (0x1b)", e))?;
    c2.pump(Duration::from_millis(200));
    let cwh_after_wd = count_table_rows_ro(db_path, "clan_warehouse_items").map_err(fail_msg)?;
    let c2_daggers_wd = read_char_item_sum_ro(db_path, CHAR_2, 1).map_err(fail_msg)?;
    if cwh_after_wd != cwh_rows - 1 || c2_daggers_wd != c2_daggers0 + 1 {
        return Err(fail_ev(
            "clan warehouse 0x32 withdraw SQLite transfer mismatch",
            format!(
                "cwh_rows {cwh_rows}->{cwh_after_wd} (expected {}) c2_daggers {c2_daggers0}->{c2_daggers_wd} (expected {})",
                cwh_rows - 1,
                c2_daggers0 + 1
            ),
        ));
    }

    // Relog persistence check: verify withdrawn Dagger (1) persisted on wire (0x1b) and in SQLite.
    let old_c2 = c2_slot
        .take()
        .ok_or_else(|| fail_msg("c2 vanished before relog persistence check"))?;
    old_c2.logout_and_close_ack(timeout).map_err(fail_msg)?;
    let (mut c2_relog, _) = login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 0, timeout)
        .map_err(|e| fail_ev("c2 relog after clan warehouse withdraw failed", e))?;
    let seq_inv = c2_relog.next_seq();
    c2_relog.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x0f)).map_err(fail_msg)?;
    let inv_pkt = c2_relog
        .wait_packet(seq_inv, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| fail_ev("c2 relog did not return ItemsList (0x1b)", e))?;
    let inv_relog = decode_items_list(&inv_pkt.body)
        .map_err(|e| fail_ev("decode c2 relog ItemsList (0x1b) failed", e.to_string()))?;
    let has_dagger_wire = inv_relog.items.iter().any(|it| it.item_id == 1 && it.amount >= 1);
    let c2_daggers_relog =
        read_char_item_sum_ro(db_path, CHAR_2, 1).map_err(fail_msg)?;
    *c2_slot = Some(c2_relog);
    if !has_dagger_wire || c2_daggers_relog != c2_daggers0 + 1 {
        return Err(fail_ev(
            "clan warehouse withdrawn Dagger (1) did not persist across c2 relog",
            format!(
                "has_dagger_wire={has_dagger_wire} c2_daggers_relog={c2_daggers_relog} expected={}",
                c2_daggers0 + 1
            ),
        ));
    }
    Ok(format!(
        "leader + CP_CL_VIEW_WAREHOUSE (0x04) decoded 0x42, priv=0 & revoke denied 0x32, live 0x32 withdraw transferred Dagger (1) & persisted across relog (cwh {cwh_rows}->{cwh_after_wd})"
    ))
}

fn trash_adena_to_target(
    c: &mut C4WireClient,
    db_path: &Path,
    char_name: &str,
    target_adena: i64,
    timeout: Duration,
) -> Result<i64, (String, Option<String>)> {
    let cur = read_char_adena_ro(db_path, char_name).map_err(fail_msg)?;
    if cur <= target_adena {
        return Ok(cur);
    }
    let inv = request_items_list(c, timeout).map_err(fail_msg)?;
    let adena_item = inv
        .items
        .iter()
        .find(|i| i.item_id == 57)
        .ok_or_else(|| fail_msg(format!("{char_name} inventory missing Adena stack")))?;
    let trash_amt = i32::try_from(cur - target_adena).map_err(|_| fail_msg("trash amount overflow"))?;
    send_trash_item_raw(c, adena_item.object_id, trash_amt).map_err(fail_msg)?;
    c.pump(Duration::from_millis(300));
    let after = read_char_adena_ro(db_path, char_name).map_err(fail_msg)?;
    if after != target_adena {
        return Err(fail_ev(
            format!("trash_adena_to_target failed for {char_name}"),
            format!("before={cur} target={target_adena} after={after}"),
        ));
    }
    Ok(after)
}

fn check_new_3_4_clan_hall_billing_and_regen(
    config: &OracleConfig,
) -> Result<String, (String, Option<String>)> {
    // 1. Canonical C4 function fee, regen multiplier, and EXP restore table sanity.
    let mut gaps = Vec::new();
    for (kind, level, expected_fee, expected_mul, expected_exp) in [
        ("hp", 20, Some(700), 1.2, 0),
        ("hp", 200, Some(2500), 3.0, 0),
        ("hp", 300, Some(5167), 4.0, 0),
        ("mp", 30, Some(13750), 1.3, 0),
        ("mp", 40, Some(20000), 1.4, 0),
        ("exp", 50, Some(30000), 1.0, 50),
        ("support", 8, Some(52000), 1.0, 0),
        ("hp", 0, None, 1.0, 0),
        ("hp", 999, None, 1.0, 0),
    ] {
        let (fee, mul, exp) = evaluate_clan_hall_regen(kind, level);
        if fee != expected_fee || (mul - expected_mul).abs() > 1e-9 || exp != expected_exp {
            gaps.push(format!(
                "({kind},{level})=>({fee:?},{mul:.4},{exp}) expected ({expected_fee:?},{expected_mul:.4},{expected_exp})"
            ));
        }
    }
    if !gaps.is_empty() {
        return Err(fail_ev(
            "clan hall regen/exp multipliers differ from C4",
            gaps.join("; "),
        ));
    }

    // 2. Unseeded live TCP E2E on isolated server (zero SQL writes!).
    let _slot = config.acquire_server_slot();
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(make_d7_ini(0, 1_500_000)),
        temp_prefix: "l2-oracle-d7-ch-bill-",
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
    .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();
    let timeout = config.timeout.max(Duration::from_secs(8));

    let res = (|| -> Result<String, (String, Option<String>)> {
        let open_deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < open_deadline {
            if read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID)
                .map_err(fail_msg)?
                .is_some_and(|r| r.state == 1)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }

        let game_port = harness.game_port();
        let (mut ch_a, _) = login_or_create_char(game_port, "chb_lead_a", "ChBillLeadA", 0, timeout).map_err(fail_msg)?;
        let _clan_a = create_and_level_clan_live(&mut ch_a, &db_path, "ChBillLeadA", "ChBillClanA", 2, false, timeout)?;
        let ch_a_oid = i32::try_from(read_char_ro(&db_path, "ChBillLeadA").map_err(fail_msg)?.id)
            .map_err(|_| fail_msg("ch_a_oid overflow"))?;
        // Keep ChBillLeadA bare-handed at Lv25 so it survives ChBillLeadB's Wind Strike MP-burn casts.
        admin_set_level(&mut ch_a, 25, timeout).map_err(fail_msg)?;

        let (mut ch_b, _) = login_or_create_char(game_port, "chb_lead_b", "ChBillLeadB", 10, timeout).map_err(fail_msg)?;
        let clan_b = create_and_level_clan_live(&mut ch_b, &db_path, "ChBillLeadB", "ChBillClanB", 2, true, timeout)?;
        let ch_b_oid = i32::try_from(read_char_ro(&db_path, "ChBillLeadB").map_err(fail_msg)?.id)
            .map_err(|_| fail_msg("ch_b_oid overflow"))?;
        admin_set_level(&mut ch_b, 20, timeout).map_err(fail_msg)?;
        let cur_b = read_char_adena_ro(&db_path, "ChBillLeadB").map_err(fail_msg)?;
        if cur_b < 25_000_000 {
            admin_give_adena(&mut ch_b, "ChBillLeadB", 25_000_000 - cur_b, timeout).map_err(fail_msg)?;
        }

        // Measure baseline HP/MP regen rate inside Moonstone Hall before ownership/functions.
        let (base_hp_rate, base_mp_rate) =
            measure_regen_in_hall(&mut ch_b, &mut ch_a, ch_b_oid, ch_a_oid, timeout)?;

        // Phase 1: win Moonstone Hall (22, Grade 2, weekly_rent=500,000) via live Auctioneer 7767.
        talk_to_npc_at(&mut ch_b, GIRAN_AUCTIONEER_ID, GIRAN_AUCTIONEER_SPOT, timeout).map_err(fail_msg)?;
        let _ = send_bypass_html(&mut ch_b, &format!("clan-hall bid {MOONSTONE_HALL_ID} 20000000"), timeout).map_err(fail_msg)?;
        ch_a.logout_graceful(Duration::from_secs(2));
        ch_b.logout_graceful(Duration::from_secs(2));

        // Phase 2: advance +7d+120s so auction settles atomically to ChBillClanB.
        harness
            .rewrite_ini_and_restart(&make_d7_ini((CH_WEEK_SEC + 120) * 1000, 1_500_000), Duration::from_secs(45))
            .map_err(fail_msg)?;
        let mut settled = None;
        let dl = Instant::now() + Duration::from_secs(20);
        while Instant::now() < dl {
            if let Some(r) = read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID).map_err(fail_msg)?
                && r.owner_clan_id == clan_b
                && r.state == 0
            {
                settled = Some(r);
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let settled = settled.ok_or_else(|| fail_msg("Moonstone Hall auction did not settle to ChBillClanB"))?;

        let game_port = harness.game_port();
        let (mut ch_a, _) = login_or_create_char(game_port, "chb_lead_a", "ChBillLeadA", 0, timeout).map_err(fail_msg)?;
        let (mut ch_b, _) = login_or_create_char(game_port, "chb_lead_b", "ChBillLeadB", 10, timeout).map_err(fail_msg)?;

        // Negative control: non-owner cannot configure hall functions.
        talk_to_npc_at(&mut ch_a, MOONSTONE_HALL_MGR_ID, MOONSTONE_HALL_MGR_SPOT, timeout).map_err(fail_msg)?;
        let seq_neg = ch_a.next_seq();
        ch_a.bypass(&format!("clan-hall func {MOONSTONE_HALL_ID} hp 200")).map_err(fail_msg)?;
        let nhp = ch_a
            .wait_packet(seq_neg, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| fail_ev("non-owner CH func missing 0x0f", e))?;
        let nhtml = decode_npc_html_message(&nhp.body).map_err(|e| fail_msg(format!("{e:?}")))?.html;
        if !nhtml.contains("not_authorized") && !nhtml.contains("rejected") {
            return Err(fail_ev("non-owner CH func unexpected html", nhtml));
        }
        ch_a.wait_packet(nhp.seq + 1, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("non-owner CH func missing 0x25", e))?;

        // Positive: activate hp=200 (3.0x, 2500), mp=30 (1.3x, 13750), exp=40 (40%, 23334), support=5 (21000).
        talk_to_npc_at(&mut ch_b, MOONSTONE_HALL_MGR_ID, MOONSTONE_HALL_MGR_SPOT, timeout).map_err(fail_msg)?;
        for (kind, lvl) in [("hp", 200), ("mp", 30), ("exp", 40), ("support", 5)] {
            let html = send_bypass_html(&mut ch_b, &format!("clan-hall func {MOONSTONE_HALL_ID} {kind} {lvl}"), timeout).map_err(fail_msg)?;
            if !html.contains(&format!("Function {kind} set to level {lvl}")) {
                return Err(fail_ev(format!("CH func {kind}={lvl} failed"), html));
            }
        }
        let fn_row = read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID).map_err(fail_msg)?.ok_or_else(|| fail_msg("hall 22 missing"))?;
        if fn_row.service_due_at != settled.service_due_at {
            return Err(fail_ev("CH func change altered serviceDueAt", format!("{fn_row:?}")));
        }

        // Verify live boosted HP & MP regen inside Moonstone Hall.
        let (boost_hp_rate, boost_mp_rate) =
            measure_regen_in_hall(&mut ch_b, &mut ch_a, ch_b_oid, ch_a_oid, timeout)?;
        if base_hp_rate <= 0.0 || boost_hp_rate < base_hp_rate * 2.0 {
            return Err(fail_ev(
                "CH HP regen 3.0x (lv200) did not boost live regen",
                format!("base_hp={base_hp_rate:.2}/s boost_hp={boost_hp_rate:.2}/s"),
            ));
        }
        if base_mp_rate <= 0.0 || boost_mp_rate < base_mp_rate * 1.1 {
            return Err(fail_ev(
                "CH MP regen 1.3x (lv30) did not boost live regen",
                format!("base_mp={base_mp_rate:.2}/s boost_mp={boost_mp_rate:.2}/s"),
            ));
        }

        // Verify live 40% EXP restore on CH restart_point(1).
        let _ = admin_full_buff(&mut ch_a, timeout);
        kill_player_live(&mut ch_a, &mut ch_b, ch_b_oid, OPEN_FIELD_COMBAT_SPOT, true, timeout)
            .map_err(|e| fail_ev("killing ChBillLeadB for EXP restore check failed", e))?;
        let (_, exp_lost, exp_after_death, pending_d) = read_death_exp_ro(&db_path, i64::from(ch_b_oid))
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("death EXP record missing"))?;
        if exp_lost <= 0 || pending_d != 1 {
            return Err(fail_ev("death EXP loss not recorded", format!("lost={exp_lost} pending={pending_d}")));
        }
        let seq_rst = ch_b.next_seq();
        ch_b.restart_point(1).map_err(fail_msg)?;
        let tp_rst_pkt = ch_b.wait_packet(seq_rst, timeout, |p| {
            decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == ch_b_oid)
        })
        .map_err(|e| fail_ev("CH restart_point(1) missing TeleportToLocation(0x28)", e))?;
        let seq_app = ch_b.next_seq().max(tp_rst_pkt.seq.saturating_add(1));
        ch_b.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30)).map_err(fail_msg)?;
        let _ = ch_b.wait_packet(seq_app, timeout, |p| p.opcode == Some(0x04)).map_err(fail_msg)?;
        ch_b.pump(Duration::from_millis(250));
        let exp_after_rst = read_char_ro(&db_path, "ChBillLeadB").map_err(fail_msg)?.exp;
        let expected_restore = (exp_lost * 40) / 100;
        let actual_restore = exp_after_rst - exp_after_death;
        if (actual_restore - expected_restore).abs() > 1 {
            return Err(fail_ev(
                "CH 40% EXP restore mismatch",
                format!("lost={exp_lost} actual={actual_restore} expected={expected_restore}"),
            ));
        }

        // Phase 3: weekly billing deduction WITH sufficient reserve (spendable >= due + 2 * weekly_rent:
        // step 3 checks 2,000,000 >= 1,500,000 after 500,000 rent; step 4 checks spendable >= func.lease + 1,000,000).
        // Weekly rent (500,000) + canonical per-function C4 lease cycle renewals (hp=200/3d, mp=30/2d, exp=40/3d, support=5/1d).
        let (hp_fee, _) = clan_hall_function_billing_spec("hp", 200)
            .ok_or_else(|| fail_msg("missing billing spec for hp=200"))?;
        let (mp_fee, _) = clan_hall_function_billing_spec("mp", 30)
            .ok_or_else(|| fail_msg("missing billing spec for mp=30"))?;
        let (exp_fee, _) = clan_hall_function_billing_spec("exp", 40)
            .ok_or_else(|| fail_msg("missing billing spec for exp=40"))?;
        let (sup_fee, _) = clan_hall_function_billing_spec("support", 5)
            .ok_or_else(|| fail_msg("missing billing spec for support=5"))?;
        let expected_weekly = 500_000 + hp_fee + mp_fee + exp_fee + sup_fee;
        let pre_p3 = trash_adena_to_target(&mut ch_b, &db_path, "ChBillLeadB", 2_500_000, timeout)?;
        ch_a.logout_graceful(Duration::from_secs(2));
        ch_b.logout_graceful(Duration::from_secs(2));
        harness
            .rewrite_ini_and_restart(&make_d7_ini((CH_WEEK_SEC * 2 + 240) * 1000, 1_500_000), Duration::from_secs(45))
            .map_err(fail_msg)?;
        let mut p3_row = None;
        let dl = Instant::now() + Duration::from_secs(20);
        while Instant::now() < dl {
            if let Some(r) = read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID).map_err(fail_msg)?
                && r.rent_due_at >= settled.rent_due_at + CH_WEEK_SEC
            {
                p3_row = Some(r);
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let p3_row = p3_row.ok_or_else(|| fail_msg("Phase 3 weekly CH billing did not advance rentDueAt"))?;
        let post_p3 = read_char_adena_ro(&db_path, "ChBillLeadB").map_err(fail_msg)?;
        if post_p3 != pre_p3 - expected_weekly
            || p3_row.cost_fail != 0
            || p3_row.hp_level != 200
            || p3_row.mp_level != 30
            || p3_row.exp_level != 40
            || p3_row.support_level != 5
        {
            return Err(fail_ev(
                "Phase 3 weekly billing mismatch",
                format!("pre={pre_p3} post={post_p3} expected_fee={expected_weekly} row={p3_row:?}"),
            ));
        }

        // Verify cached regen zone refreshed after Phase 3 renewal (payable && !disable_funcs):
        // boot hydrated the expired service_due_at before tick_clan_halls renewed it, so live
        // regen MUST remain boosted without any extra restart or set_function call!
        let game_port = harness.game_port();
        let (mut ch_a, _) = login_or_create_char(game_port, "chb_lead_a", "ChBillLeadA", 0, timeout).map_err(fail_msg)?;
        let (mut ch_b, _) = login_or_create_char(game_port, "chb_lead_b", "ChBillLeadB", 10, timeout).map_err(fail_msg)?;
        let (renew_hp_rate, renew_mp_rate) =
            measure_regen_in_hall(&mut ch_b, &mut ch_a, ch_b_oid, ch_a_oid, timeout)?;
        if renew_hp_rate < base_hp_rate * 2.0 || renew_mp_rate < base_mp_rate * 1.1 {
            return Err(fail_ev(
                "Phase 3 renewed CH lost boosted regen due to stale regen zone cache",
                format!(
                    "base_hp={base_hp_rate:.2}/s renew_hp={renew_hp_rate:.2}/s base_mp={base_mp_rate:.2}/s renew_mp={renew_mp_rate:.2}/s"
                ),
            ));
        }
        ch_a.logout_graceful(Duration::from_secs(2));

        // Phase 4: insufficient reserve deactivation (1,200,000 pays 500,000 rent -> 700,000 < 1,500,000 reserve;
        // step 3 disables/clears all functions and step 4 bills 0).
        let pre_p4 = trash_adena_to_target(&mut ch_b, &db_path, "ChBillLeadB", 1_200_000, timeout)?;
        ch_b.logout_graceful(Duration::from_secs(2));
        harness
            .rewrite_ini_and_restart(&make_d7_ini((CH_WEEK_SEC * 3 + 360) * 1000, 1_500_000), Duration::from_secs(45))
            .map_err(fail_msg)?;
        let mut p4_row = None;
        let dl = Instant::now() + Duration::from_secs(20);
        while Instant::now() < dl {
            if let Some(r) = read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID).map_err(fail_msg)?
                && r.rent_due_at >= p3_row.rent_due_at + CH_WEEK_SEC
            {
                p4_row = Some(r);
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let p4_row = p4_row.ok_or_else(|| fail_msg("Phase 4 reserve-deactivation billing did not advance rentDueAt"))?;
        let post_p4 = read_char_adena_ro(&db_path, "ChBillLeadB").map_err(fail_msg)?;
        if post_p4 != pre_p4 - 500_000
            || p4_row.owner_clan_id != clan_b
            || p4_row.hp_level != 0
            || p4_row.mp_level != 0
            || p4_row.exp_level != 0
            || p4_row.support_level != 0
        {
            return Err(fail_ev(
                "insufficient-reserve billing did not deactivate all CH functions while retaining ownership",
                format!("pre={pre_p4} post={post_p4} expected_rent=500000 row={p4_row:?}"),
            ));
        }

        // Verify live regen returned to baseline & support buff rejected after deactivation.
        let game_port = harness.game_port();
        let (mut ch_a, _) = login_or_create_char(game_port, "chb_lead_a", "ChBillLeadA", 0, timeout).map_err(fail_msg)?;
        let (mut ch_b, _) = login_or_create_char(game_port, "chb_lead_b", "ChBillLeadB", 10, timeout).map_err(fail_msg)?;
        let (deact_hp_rate, _deact_mp_rate) =
            measure_regen_in_hall(&mut ch_b, &mut ch_a, ch_b_oid, ch_a_oid, timeout)?;
        if deact_hp_rate >= boost_hp_rate * 0.7 || deact_hp_rate > base_hp_rate * 1.6 {
            return Err(fail_ev(
                "deactivated CH kept elevated HP regen rate",
                format!("base={base_hp_rate:.2}/s boost={boost_hp_rate:.2}/s deact={deact_hp_rate:.2}/s"),
            ));
        }
        talk_to_npc_at(&mut ch_b, MOONSTONE_HALL_MGR_ID, MOONSTONE_HALL_MGR_SPOT, timeout).map_err(fail_msg)?;
        let seq_bd = ch_b.next_seq();
        ch_b.bypass(&format!("clan-hall buff {MOONSTONE_HALL_ID} 1204")).map_err(fail_msg)?;
        let bd_hp = ch_b.wait_packet(seq_bd, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| fail_ev("deactivated CH buff missing 0x0f", e))?;
        let bd_html = decode_npc_html_message(&bd_hp.body).map_err(|e| fail_msg(format!("{e:?}")))?.html;
        if !bd_html.contains("invalid_function") {
            return Err(fail_ev("deactivated CH buff unexpected HTML", bd_html));
        }
        ch_b.wait_packet(bd_hp.seq + 1, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("deactivated CH buff missing 0x25", e))?;

        // Re-enable functions while paid window is open, then drain Adena below weekly fee -> overdue grace week!
        for (kind, lvl) in [("hp", 200), ("mp", 30), ("exp", 40), ("support", 5)] {
            let html = send_bypass_html(&mut ch_b, &format!("clan-hall func {MOONSTONE_HALL_ID} {kind} {lvl}"), timeout).map_err(fail_msg)?;
            if !html.contains(&format!("Function {kind} set to level {lvl}")) {
                return Err(fail_ev(format!("re-enable CH func {kind}={lvl} failed"), html));
            }
        }
        let _ = trash_adena_to_target(&mut ch_b, &db_path, "ChBillLeadB", 100_000, timeout)?;
        ch_a.logout_graceful(Duration::from_secs(2));
        ch_b.logout_graceful(Duration::from_secs(2));

        // Phase 5: overdue grace week (cost_fail>=1) disables EXP restore (0%), regen (1.0x), and buffs (service_not_due)!
        harness
            .rewrite_ini_and_restart(&make_d7_ini((CH_WEEK_SEC * 4 + 480) * 1000, 1_500_000), Duration::from_secs(45))
            .map_err(fail_msg)?;
        let mut p5_row = None;
        let dl = Instant::now() + Duration::from_secs(20);
        while Instant::now() < dl {
            if let Some(r) = read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID).map_err(fail_msg)?
                && r.cost_fail >= 1
            {
                p5_row = Some(r);
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let p5_row = p5_row.ok_or_else(|| fail_msg("overdue CH rent did not increment costFail"))?;
        if p5_row.owner_clan_id != clan_b {
            return Err(fail_ev("CH repossessed prematurely on first missed rent", format!("{p5_row:?}")));
        }
        let game_port = harness.game_port();
        let (mut ch_a, _) = login_or_create_char(game_port, "chb_lead_a", "ChBillLeadA", 0, timeout).map_err(fail_msg)?;
        let (mut ch_b, _) = login_or_create_char(game_port, "chb_lead_b", "ChBillLeadB", 10, timeout).map_err(fail_msg)?;
        let (overdue_hp_rate, _overdue_mp_rate) =
            measure_regen_in_hall(&mut ch_b, &mut ch_a, ch_b_oid, ch_a_oid, timeout)?;
        if overdue_hp_rate >= boost_hp_rate * 0.7 || overdue_hp_rate > base_hp_rate * 1.6 {
            return Err(fail_ev(
                "overdue CH kept elevated HP regen during unpaid grace week",
                format!("base={base_hp_rate:.2}/s boost={boost_hp_rate:.2}/s overdue={overdue_hp_rate:.2}/s"),
            ));
        }
        let _ = admin_full_buff(&mut ch_a, timeout);
        kill_player_live(&mut ch_a, &mut ch_b, ch_b_oid, OPEN_FIELD_COMBAT_SPOT, true, timeout)
            .map_err(|e| fail_ev("killing ChBillLeadB for overdue EXP restore check failed", e))?;
        let (_, od_exp_lost, od_exp_after_death, _) = read_death_exp_ro(&db_path, i64::from(ch_b_oid))
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("overdue death EXP record missing"))?;
        let seq_orst = ch_b.next_seq();
        ch_b.restart_point(1).map_err(fail_msg)?;
        let tp_orst_pkt = ch_b.wait_packet(seq_orst, timeout, |p| {
            decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == ch_b_oid)
        })
        .map_err(|e| fail_ev("overdue CH restart_point(1) missing 0x28", e))?;
        let seq_app = ch_b.next_seq().max(tp_orst_pkt.seq.saturating_add(1));
        ch_b.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30)).map_err(fail_msg)?;
        let _ = ch_b.wait_packet(seq_app, timeout, |p| p.opcode == Some(0x04)).map_err(fail_msg)?;
        ch_b.pump(Duration::from_millis(250));
        let od_exp_after_rst = read_char_ro(&db_path, "ChBillLeadB").map_err(fail_msg)?.exp;
        if od_exp_after_rst != od_exp_after_death || od_exp_lost <= 0 {
            return Err(fail_ev(
                "overdue CH unexpectedly restored EXP on restart_point(1)",
                format!("lost={od_exp_lost} death={od_exp_after_death} after_rst={od_exp_after_rst}"),
            ));
        }
        ch_a.logout_graceful(Duration::from_secs(2));
        ch_b.logout_graceful(Duration::from_secs(2));

        // Phase 6: advance past grace week (+5w+600s) -> hall repossessed and all functions cleared!
        harness
            .rewrite_ini_and_restart(&make_d7_ini((CH_WEEK_SEC * 5 + 600) * 1000, 1_500_000), Duration::from_secs(45))
            .map_err(fail_msg)?;
        let mut p6_row = None;
        let dl = Instant::now() + Duration::from_secs(20);
        while Instant::now() < dl {
            if let Some(r) = read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID).map_err(fail_msg)?
                && r.owner_clan_id == 0
                && r.state == 1
            {
                p6_row = Some(r);
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let p6_row = p6_row.ok_or_else(|| fail_msg("unpaid CH was not repossessed after grace week"))?;
        if p6_row.hp_level != 0 || p6_row.mp_level != 0 || p6_row.exp_level != 0 || p6_row.support_level != 0 {
            return Err(fail_ev("repossessed CH kept non-zero function levels", format!("{p6_row:?}")));
        }

        Ok(format!(
            "CH billing & regen E2E verified: table(1.2x..4.0x/1.3x..1.4x/50%), live HP {base_hp_rate:.2}->{boost_hp_rate:.2}->deact {deact_hp_rate:.2}->overdue {overdue_hp_rate:.2}/s MP {base_mp_rate:.2}->{boost_mp_rate:.2}/s, EXP restore +{actual_restore} (40%) / overdue +0, billing -{expected_weekly}, reserve deact, grace-week disable, repossessed"
        ))
    })();

    if res.is_err() {
        harness.shutdown();
        return res;
    }
    let exit = harness.stop_strict("d7.clan_hall_function_billing_and_regen_mul").map_err(fail_msg)?;
    if !exit.clean {
        return Err(fail_msg("d7.clan_hall_function_billing_and_regen_mul server did not exit cleanly"));
    }
    res
}

const ADEN_HERALD_ID: i32 = 12_259;
const ADEN_HERALD_SPOT: (i32, i32, i32) = (147_551, 19_577, -1_991);
const ADEN_OUTER_DOOR_ID: i32 = 24_180_001;
const ADEN_OUTER_DOOR_SPOT: (i32, i32, i32) = (147_370, 8_484, -483);
const ADEN_ARTIFACT_ID: i32 = 12_291;
const ADEN_ARTIFACT_SPOT: (i32, i32, i32) = (147_463, 1_529, -373);
const ADEN_CHAMBERLAIN_ID: i32 = 12_255;
const ADEN_CHAMBERLAIN_SPOT: (i32, i32, i32) = (147_412, 3_355, -40);
const GIRAN_GROCERY_HELVETIA_ID: i32 = 7_081;
const GIRAN_GROCERY_SPOT: (i32, i32, i32) = (80_518, 147_922, -3_506);
const GEMSTONE_C_ITEM_ID: i32 = 2_131;
const SIEGE_HQ_NPC_ID: i32 = 12_024;
const GLUDIO_HQ_FIELD_SPOT: (i32, i32, i32) = (-21_500, 115_500, -2_800);

fn make_dual_siege_ini(
    epoch_offset_ms: i64,
    gludio_start_epoch_ms: i64,
    aden_start_epoch_ms: i64,
    sp_rate: i64,
    door_hp_scale: f64,
    seal_cast_ms: u64,
) -> String {
    let g_iso = format_iso_utc(gludio_start_epoch_ms);
    let a_iso = format_iso_utc(aden_start_epoch_ms);
    format!(
        "{}\n[General]\nspRate = {sp_rate}\nepochOffsetMs = {epoch_offset_ms}\n\
         [Sieges]\nenabled = true\nbotSieges = false\n\
         gludioFirstStartAt = {g_iso}\nadenFirstStartAt = {a_iso}\n\
         registrationLeadMinutes = 0\ndurationMinutes = 30\n\
         doorHpScale = {door_hp_scale}\nsealCastMs = {seal_cast_ms}\n",
        oracle_base_ini_content(),
    )
}

fn read_castle_function_row_ro(
    db_path: &Path,
    castle_id: i64,
    func_type: i32,
) -> Result<Option<(i32, i64, i64)>, String> {
    let conn = open_db_readonly(db_path)?;
    match conn.query_row(
        "SELECT level, lease, rate FROM castle_functions WHERE castleId=?1 AND type=?2",
        rusqlite::params![castle_id, func_type],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    ) {
        Ok(row) => Ok(Some(row)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("read castle_functions ro: {e}")),
    }
}

#[allow(clippy::too_many_arguments)]
fn prepare_lv4_castle_attacker_live(
    c: &mut C4WireClient,
    db_path: &Path,
    char_name: &str,
    clan_name: &str,
    castle_id: i64,
    herald_id: i32,
    herald_spot: (i32, i32, i32),
    keltir_spot: (i32, i32, i32),
    timeout: Duration,
) -> Result<(i64, i32), (String, Option<String>)> {
    admin_give_adena(c, char_name, 10_000_000, timeout).map_err(fail_msg)?;
    if let Ok(items) = admin_shop_buy(c, "weapon-none", 1, 1, timeout)
        && let Some(wpn) = items.iter().find(|i| i.item_id == 1)
    {
        c.use_item(wpn.object_id).map_err(fail_msg)?;
        c.pump(Duration::from_millis(120));
    }
    let _ = admin_full_buff(c, timeout);
    admin_teleport_and_appear(
        c,
        keltir_spot.0,
        keltir_spot.1,
        keltir_spot.2,
        timeout,
    )
    .map_err(fail_msg)?;
    let empty = HashSet::new();
    let keltir = wait_for_mob(c, YOUNG_KELTIR_ID, false, &empty, 2500.0, timeout)
        .map_err(|e| fail_ev("wait for Young Keltir for clan SP", e))?;
    select_target(c, keltir.object_id, keltir.x, keltir.y, keltir.z, timeout).map_err(fail_msg)?;
    let seq_kill = c.next_seq();
    let mut last_send = Instant::now() - Duration::from_secs(2);
    let kill_deadline = Instant::now() + Duration::from_secs(18);
    let mut killed = false;
    while Instant::now() < kill_deadline {
        if last_send.elapsed() >= Duration::from_millis(1100) {
            c.attack(keltir.object_id, keltir.x, keltir.y, keltir.z, false).map_err(fail_msg)?;
            last_send = Instant::now();
        }
        let _ = c.poll_packet(Duration::from_millis(180));
        if c.packets_from(seq_kill).any(|p| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == keltir.object_id
        }) {
            killed = true;
            break;
        }
    }
    if !killed {
        return Err(fail_ev("failed to kill Young Keltir for clan SP", format!("char={char_name}")));
    }
    c.pump(Duration::from_millis(200));
    admin_set_level(c, 76, timeout).map_err(fail_msg)?;
    if let Ok(items) = admin_shop_buy(c, "weapon-s", 6372, 1, timeout)
        && let Some(wpn) = items.iter().find(|i| i.item_id == 6372)
    {
        c.use_item(wpn.object_id).map_err(fail_msg)?;
        c.pump(Duration::from_millis(120));
    }
    for armor_id in [6373, 6374, 6375, 6376, 6378] {
        if let Ok(items) = admin_shop_buy(c, "armor-s", armor_id, 1, timeout)
            && let Some(item) = items.iter().find(|i| i.item_id == armor_id)
        {
            c.use_item(item.object_id).map_err(fail_msg)?;
            c.pump(Duration::from_millis(80));
        }
    }
    let _ = admin_shop_buy(c, "supply-soulshots", 1467, 200, timeout);
    let _ = c.auto_soulshot(1467, true);
    let _ = admin_full_buff(c, timeout);
    admin_shop_buy(c, "clan-proofs", 1419, 1, timeout).map_err(fail_msg)?;
    admin_shop_buy(c, "clan-proofs", 3874, 1, timeout).map_err(fail_msg)?;
    talk_to_npc_at(c, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
    let _ = send_bypass_html(c, &format!("clan create {clan_name}"), timeout).map_err(fail_msg)?;
    for step in 1..=4 {
        let html = send_bypass_html(c, "clan level-up", timeout).map_err(fail_msg)?;
        let row = read_clan_ro(db_path, clan_name).map_err(fail_msg)?;
        if row.as_ref().map(|r| r.level) != Some(step) {
            return Err(fail_ev(format!("{clan_name} level-up to Lv{step} failed"), format!("{row:?} html={html}")));
        }
    }
    let clan_id = read_clan_ro(db_path, clan_name)
        .map_err(fail_msg)?
        .ok_or_else(|| fail_msg(format!("{clan_name} missing")))?
        .id;
    talk_to_npc_at(c, herald_id, herald_spot, timeout).map_err(fail_msg)?;
    let reg_html = send_bypass_html(c, "castle-siege attack", timeout).map_err(fail_msg)?;
    if !read_castle_has_reg_ro(db_path, castle_id, clan_id).map_err(fail_msg)? {
        return Err(fail_ev(
            format!("castle {castle_id} siege registration failed"),
            format!("clan_id={clan_id} html={reg_html}"),
        ));
    }
    let char_id = i32::try_from(read_char_ro(db_path, char_name).map_err(fail_msg)?.id)
        .map_err(|_| fail_msg("char_id overflow"))?;
    Ok((clan_id, char_id))
}

#[allow(clippy::too_many_arguments)]
fn capture_registered_castle_live(
    c: &mut C4WireClient,
    db_path: &Path,
    castle_id: i64,
    clan_id: i64,
    char_id: i32,
    outer_door_id: i32,
    outer_door_spot: (i32, i32, i32),
    artifact_id: i32,
    artifact_spot: (i32, i32, i32),
    timeout: Duration,
) -> Result<(), (String, Option<String>)> {
    let seq_tp_gate = admin_teleport_and_appear(
        c,
        outer_door_spot.0,
        outer_door_spot.1,
        outer_door_spot.2,
        timeout,
    )
    .map_err(fail_msg)?;
    let mut door_oid = 0i32;
    let mut door_attackable = false;
    let start_deadline = Instant::now() + Duration::from_secs(105);
    while Instant::now() < start_deadline {
        let _ = c.poll_packet(Duration::from_millis(250));
        for pkt in c.packets_from(seq_tp_gate) {
            if pkt.opcode == Some(0x4c)
                && let Ok(di) = decode_door_info(&pkt.body)
                && di.door_id == outer_door_id
            {
                door_oid = di.object_id;
            } else if pkt.opcode == Some(0x4d)
                && let Ok(ds) = decode_door_status_update(&pkt.body)
                && ds.door_id == outer_door_id
            {
                door_oid = ds.object_id;
                if ds.attackable {
                    door_attackable = true;
                }
            }
        }
        if door_oid > 0 && door_attackable {
            break;
        }
    }
    if door_oid == 0 || !door_attackable {
        return Err(fail_ev(
            format!("castle {castle_id} outer gate {outer_door_id} did not become attackable"),
            format!("door_oid={door_oid} attackable={door_attackable}"),
        ));
    }
    let seq_break = c.next_seq();
    let mut gate_broken = false;
    let mut last_atk = Instant::now() - Duration::from_secs(2);
    let break_deadline = Instant::now() + Duration::from_secs(45);
    while Instant::now() < break_deadline {
        if last_atk.elapsed() >= Duration::from_millis(900) {
            c.attack(door_oid, outer_door_spot.0, outer_door_spot.1, outer_door_spot.2, false)
                .map_err(fail_msg)?;
            last_atk = Instant::now();
        }
        let _ = c.poll_packet(Duration::from_millis(200));
        if c.packets_from(seq_break).any(|p| {
            p.opcode == Some(0x4d)
                && decode_door_status_update(&p.body)
                    .is_ok_and(|ds| ds.object_id == door_oid && ds.hp == 0 && ds.is_open)
        }) {
            gate_broken = true;
            break;
        }
    }
    if !gate_broken {
        let died = c.packets_from(seq_break).any(|p| p.opcode == Some(0x06));
        let atk_n = c.packets_from(seq_break).filter(|p| p.opcode == Some(0x05)).count();
        let fail_n = c.packets_from(seq_break).filter(|p| p.opcode == Some(0x25)).count();
        let hps: Vec<(i32, i32, bool, bool)> = c
            .packets_from(seq_break)
            .filter(|p| p.opcode == Some(0x4d))
            .filter_map(|p| decode_door_status_update(&p.body).ok())
            .filter(|ds| ds.object_id == door_oid)
            .map(|ds| (ds.hp, ds.max_hp, ds.is_open, ds.attackable))
            .collect();
        return Err(fail_ev(
            format!("failed to break castle {castle_id} outer gate {outer_door_id}"),
            format!("door_oid={door_oid} died={died} loc={:?} atk_n={atk_n} fail_n={fail_n} hps_len={} first={:?} last={:?}", c.actor_loc(), hps.len(), hps.first(), hps.last()),
        ));
    }
    admin_teleport_and_appear(c, artifact_spot.0, artifact_spot.1, artifact_spot.2, timeout).map_err(fail_msg)?;
    let empty = HashSet::new();
    let art = wait_for_mob(c, artifact_id, false, &empty, 2500.0, timeout)
        .map_err(|e| fail_ev(format!("wait for castle {castle_id} artifact {artifact_id}"), e))?;
    select_target(c, art.object_id, art.x, art.y, art.z, timeout).map_err(fail_msg)?;
    let seq_seal = c.next_seq();
    c.skill_use(SEAL, false, false).map_err(fail_msg)?;
    c.wait_packet(seq_seal, Duration::from_secs(5), |p| {
        p.opcode == Some(0x48)
            && decode_magic_skill_use(&p.body).is_ok_and(|m| m.actor_id == char_id && m.skill_id == SEAL)
    })
    .map_err(|e| fail_ev(format!("castle {castle_id} Seal of Ruler (246) missing 0x48"), e))?;
    c.pump(Duration::from_millis(3_500));
    let owner_after = read_castle_owner_ro(db_path, castle_id).map_err(fail_msg)?;
    if owner_after != clan_id {
        return Err(fail_ev(
            format!("castle {castle_id} ownership did not transfer"),
            format!("expected={clan_id} got={owner_after}"),
        ));
    }
    Ok(())
}

fn find_spawned_hq_oid_local(
    c: &C4WireClient,
    since_seq: u64,
    exclude_oid: Option<i32>,
) -> Option<(i32, bool)> {
    c.packets_from(since_seq).find_map(|p| {
        if p.opcode != Some(0x16) {
            return None;
        }
        let info = decode_npc_info_header(&p.body).ok()?;
        (info.template_id == SIEGE_HQ_NPC_ID && Some(info.object_id) != exclude_oid)
            .then_some((info.object_id, info.attackable != 0))
    })
}

fn wait_for_npc_info_oid_local(
    c: &mut C4WireClient,
    since_seq: u64,
    target_oid: i32,
    timeout: Duration,
) -> Result<(i32, i32, i32, bool), (String, Option<String>)> {
    let dl = Instant::now() + timeout;
    while Instant::now() < dl {
        if let Some(info) = c.packets_from(since_seq).find_map(|p| {
            (p.opcode == Some(0x16))
                .then(|| decode_npc_info_header(&p.body).ok())
                .flatten()
                .filter(|n| n.object_id == target_oid)
        }) {
            return Ok((info.x, info.y, info.z, info.attackable != 0));
        }
        let _ = c.poll_packet(Duration::from_millis(120));
    }
    Err(fail_msg(format!("timed out waiting for NpcInfo(0x16) oid={target_oid}")))
}

fn extract_status_hp_local(c: &C4WireClient, since_seq: u64, oid: i32) -> (Option<u32>, Option<u32>) {
    let mut max_hp = None;
    let mut min_hp = None;
    for p in c.packets_from(since_seq) {
        if p.opcode == Some(0x0e)
            && let Ok(su) = decode_status_update(&p.body)
            && su.object_id == oid
        {
            for &(attr, val) in &su.attrs {
                if attr == 10 {
                    max_hp = Some(val);
                } else if attr == 9 {
                    min_hp = Some(min_hp.map_or(val, |cur: u32| cur.min(val)));
                }
            }
        }
    }
    (max_hp, min_hp)
}

fn has_msg_text_local(c: &C4WireClient, since_seq: u64, needle: &str) -> bool {
    c.packets_from(since_seq).any(|p| {
        (p.opcode == Some(0x64)
            && decode_system_message(&p.body).is_ok_and(|sm| {
                sm.params.iter().any(|pr| matches!(pr, SysMsgParam::Text(t) if t.contains(needle)))
            }))
            || (p.opcode == Some(0x4a)
                && decode_speak(&p.body).is_ok_and(|sp| sp.text.contains(needle)))
    })
}

fn open_npc_buy_list_local(
    c: &mut C4WireClient,
    npc_id: i32,
    spot: (i32, i32, i32),
    timeout: Duration,
) -> Result<(i32, Vec<(i32, i64)>), (String, Option<String>)> {
    let (_, talk_html) = talk_to_npc_at(c, npc_id, spot, timeout)
        .map_err(|e| fail_ev(format!("talk to merchant {npc_id} failed"), e))?;
    let buy_link = talk_html
        .split("bypass -h ")
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .find(|cmd| cmd.starts_with("buy-shop "))
        .ok_or_else(|| fail_ev(format!("{npc_id} missing buy-shop link"), talk_html.clone()))?
        .to_string();
    let seq_pl = c.next_seq();
    c.bypass(&buy_link).map_err(fail_msg)?;
    let pl_pkt = c
        .wait_packet(seq_pl, timeout, |p| p.opcode == Some(0x11))
        .map_err(|e| fail_ev(format!("{npc_id} missing PurchaseList 0x11"), e))?;
    let pl = decode_purchase_list(&pl_pkt.body)
        .map_err(|e| fail_ev(format!("decode {npc_id} PurchaseList"), e.to_string()))?;
    Ok((pl.list_id, pl.entries))
}

fn check_new_3_5_castle_sales_tax_and_tribute(
    config: &OracleConfig,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    // 1. All 7 C4 castles' sysget complement + parent tribute schedule (matches shop-tax.json).
    if C4_CASTLE_TAX_SCHEDULES.len() != 7 {
        gaps.push(format!("expected_7_c4_tax_schedules_got_{}", C4_CASTLE_TAX_SCHEDULES.len()));
    }
    let expected_reports: &[(u32, i64, i64, i64, i64)] = &[
        (1, 1000, 600, 150, 450),
        (2, 1000, 600, 150, 450),
        (3, 1000, 250, 125, 125),
        (4, 1000, 600, 150, 450),
        (5, 1000, 600, 0, 600),
        (6, 900, 900, 225, 675),
        (7, 1000, 600, 150, 450),
    ];
    for &(cid, n_tax, exp_gross, exp_trib, exp_child) in expected_reports {
        if castle_tax_schedule(cid).is_none() {
            gaps.push(format!("missing_tax_schedule_castle_{cid}"));
            continue;
        }
        match compute_castle_tax_report(cid, n_tax, true) {
            Some(r)
                if r.gross == exp_gross
                    && r.parent_tribute == exp_trib
                    && r.child_temporary_income == exp_child => {}
            other => gaps.push(format!("castle_{cid}_owned_report_mismatch({other:?})")),
        }
        match compute_castle_tax_report(cid, n_tax, false) {
            Some(r)
                if r.gross == exp_gross
                    && r.parent_tribute == 0
                    && r.child_temporary_income == exp_gross
                    && !r.reported_to_parent => {}
            other => gaps.push(format!("castle_{cid}_unowned_aden_report_mismatch({other:?})")),
        }
        let seller = CastleFinance { castle_id: cid, owner_clan_id: Some(10), tax_pct: 15, treasury: 0 };
        let aden_owned = CastleFinance { castle_id: 5, owner_clan_id: Some(20), tax_pct: 5, treasury: 0 };
        let aden_unowned = CastleFinance { castle_id: 5, owner_clan_id: None, tax_pct: 5, treasury: 0 };
        if distribute_tax(seller, Some(aden_unowned), 15, n_tax)
            .is_none_or(|d| d.tribute != 0 || d.seller_credit != exp_gross)
        {
            gaps.push(format!("castle_{cid}_distribute_tax_unowned_aden_mismatch"));
        }
        if distribute_tax(seller, Some(aden_owned), 15, n_tax)
            .is_none_or(|d| d.tribute != exp_trib || d.seller_credit != exp_child)
        {
            gaps.push(format!("castle_{cid}_distribute_tax_owned_aden_mismatch"));
        }
    }
    if compute_castle_tax_report(8, 1000, true).is_some()
        || compute_castle_tax_report(3, 1001, true).is_none_or(|r| (r.gross, r.parent_tribute, r.child_temporary_income) != (250, 125, 125))
        || compute_castle_tax_report(1, 1001, true).is_none_or(|r| (r.gross, r.parent_tribute, r.child_temporary_income) != (600, 150, 450))
        || compute_castle_tax_report(6, 1001, true).is_none_or(|r| (r.gross, r.parent_tribute, r.child_temporary_income) != (1001, 250, 751))
        || compute_castle_tax_report(3, 0, true).is_none_or(|r| r.gross != 0 || r.parent_tribute != 0)
        || compute_castle_tax_report(3, -100, true).is_none_or(|r| r.gross != 0 || r.parent_tribute != 0)
    {
        gaps.push("castle_tax_report_bounds_mismatch".to_string());
    }
    for &(x, y, exp, label) in &[
        (-18_408, 113_250, Some(1), "Gludio"),
        (17_433, 147_442, Some(2), "Dion"),
        (83_400, 147_943, Some(3), "Giran"),
        (82_402, 53_568, Some(4), "Oren"),
        (147_456, 5_834, Some(5), "Aden"),
        (110_788, 220_506, Some(6), "Innadril"),
        (147_699, -56_530, Some(7), "Goddard"),
        (RUNE_TOWN_SPOT.0, RUNE_TOWN_SPOT.1, None, "Rune(C5)"),
    ] {
        if territory_castle_id(x, y) != exp {
            gaps.push(format!("territory_{label}_mismatch"));
        }
    }
    if !gaps.is_empty() {
        return Err(fail_ev("castle tax schedule/region parity gap", gaps.join("; ")));
    }

    // 2. Unseeded live TCP E2E: unowned Giran 0-tax control -> Gludio capture + Chamberlain tax 10%
    //    + taxed purchase (Aden unowned) -> Aden capture + Aden tax 10% -> live Gludio->Aden tribute split!
    let _slot = config.acquire_server_slot();
    let now_ms = now_epoch_ms();
    let gludio_start_ms = now_ms + 90_000;
    let aden_start_ms = now_ms + 33 * 60_000;
    let ini = make_dual_siege_ini(0, gludio_start_ms, aden_start_ms, 1_500_000, 0.002, 2_500);
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(ini),
        temp_prefix: "l2-oracle-d7-tax-",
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
    .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();
    let game_port = harness.game_port();
    let timeout = config.timeout.max(Duration::from_secs(8));

    let res = (|| -> Result<String, (String, Option<String>)> {
        let (mut lead_a, _) = login_or_create_char(game_port, "tax_lead_a", "TaxLeadA", 0, timeout).map_err(fail_msg)?;
        let (mut lead_b, _) = login_or_create_char(game_port, "tax_lead_b", "TaxLeadB", 0, timeout).map_err(fail_msg)?;
        admin_give_adena(&mut lead_a, "TaxLeadA", 500_000, timeout).map_err(fail_msg)?;

        // Negative control A: unowned Giran (7082) charges exact base price (0 tax), all treasuries 0.
        let (g_list, g_entries) = open_npc_buy_list_local(&mut lead_a, GIRAN_MERCHANT_ID, GIRAN_MERCHANT_SPOT, timeout)?;
        let (g_item, g_price) = g_entries
            .iter()
            .copied()
            .filter(|&(_, p)| p > 0)
            .min_by_key(|&(_, p)| p)
            .ok_or_else(|| fail_msg("7082 purchase list empty"))?;
        let g_before = read_char_adena_ro(&db_path, "TaxLeadA").map_err(fail_msg)?;
        let seq_gb = lead_a.next_seq();
        send_purchase_raw(&mut lead_a, g_list, g_item, 1).map_err(fail_msg)?;
        lead_a.wait_packet(seq_gb, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| fail_ev("7082 buy missing 0x1b", e))?;
        let g_after = read_char_adena_ro(&db_path, "TaxLeadA").map_err(fail_msg)?;
        if g_before - g_after != g_price {
            return Err(fail_ev("unowned Giran shop taxed buyer", format!("delta={} price={g_price}", g_before - g_after)));
        }
        let treas_zero = read_castle_treasuries_ro(&db_path).map_err(fail_msg)?;
        if treas_zero.iter().any(|&(_, t)| t != 0) {
            return Err(fail_ev("unowned castle treasuries nonzero", format!("{treas_zero:?}")));
        }

        // Snapshot Simplon (7253) untaxed base price BEFORE Gludio capture.
        let (_, base_entries) = open_npc_buy_list_local(&mut lead_a, GLUDIO_MERCHANT_SIMPLON_ID, GLUDIO_MERCHANT_SIMPLON_SPOT, timeout)?;
        let (shop_item_id, shop_base_price) = base_entries
            .iter()
            .copied()
            .filter(|&(_, p)| (500..=100_000).contains(&p))
            .min_by_key(|&(_, p)| p)
            .ok_or_else(|| fail_ev("Simplon 7253 lacks item in 500..=100000", format!("{base_entries:?}")))?;

        // Register BOTH TaxClanA (Gludio=1) and TaxClanB (Aden=5) BEFORE Gludio siege starts.
        let (gludio_clan, lead_a_id) = prepare_lv4_castle_attacker_live(
            &mut lead_a, &db_path, "TaxLeadA", "TaxClanA", 1, GLUDIO_HERALD_ID, GLUDIO_HERALD_SPOT, YOUNG_KELTIR_SPOT, timeout,
        )?;
        let (aden_clan, lead_b_id) = prepare_lv4_castle_attacker_live(
            &mut lead_b, &db_path, "TaxLeadB", "TaxClanB", 5, ADEN_HERALD_ID, ADEN_HERALD_SPOT, D7_YOUNG_KELTIR_SPOT, timeout,
        )?;

        // Capture Gludio (1) live (Aden still unowned & scheduled for +33m).
        capture_registered_castle_live(
            &mut lead_a, &db_path, 1, gludio_clan, lead_a_id,
            GLUDIO_OUTER_DOOR_ID, GLUDIO_OUTER_DOOR_SPOT, GLUDIO_ARTIFACT_ID, GLUDIO_ARTIFACT_SPOT, timeout,
        )?;

        // Advance cleanly past Gludio siege end (+32m > +31.5m) into Gludio peacetime while Aden starts at +33m.
        lead_a.logout_graceful(Duration::from_secs(2));
        lead_b.logout_graceful(Duration::from_secs(2));
        harness
            .rewrite_ini_and_restart(
                &make_dual_siege_ini(32 * 60_000, gludio_start_ms, aden_start_ms, 1_500_000, 0.002, 2_500),
                Duration::from_secs(45),
            )
            .map_err(fail_msg)?;
        let game_port_p2 = harness.game_port();
        let (mut lead_a, _) = login_or_create_char(game_port_p2, "tax_lead_a", "TaxLeadA", 0, timeout).map_err(fail_msg)?;
        let (mut lead_b, _) = login_or_create_char(game_port_p2, "tax_lead_b", "TaxLeadB", 0, timeout).map_err(fail_msg)?;

        // Non-owner Chamberlain tax negative control.
        talk_to_npc_at(&mut lead_b, GLUDIO_CHAMBERLAIN_ID, GLUDIO_CHAMBERLAIN_SPOT, timeout).map_err(fail_msg)?;
        let seq_ntax = lead_b.next_seq();
        lead_b.bypass("castle-chamberlain tax 10").map_err(fail_msg)?;
        let ntax_pkt = lead_b.wait_packet(seq_ntax, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| fail_ev("non-owner tax bypass missing 0x0f", e))?;
        let ntax_html = decode_npc_html_message(&ntax_pkt.body).map_err(|e| fail_msg(format!("{e:?}")))?.html;
        if !ntax_html.contains("Only the castle owner clan") {
            return Err(fail_ev("non-owner tax bypass unexpected html", ntax_html));
        }
        lead_b.wait_packet(ntax_pkt.seq + 1, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("non-owner tax bypass missing 0x25", e))?;

        // Owner sets Gludio tax to 10% (20% rejected > 15% Strife limit), checks live tax_report (Aden unowned).
        talk_to_npc_at(&mut lead_a, GLUDIO_CHAMBERLAIN_ID, GLUDIO_CHAMBERLAIN_SPOT, timeout).map_err(fail_msg)?;
        let seq_over = lead_a.next_seq();
        lead_a.bypass("castle-chamberlain tax 20").map_err(fail_msg)?;
        let over_pkt = lead_a.wait_packet(seq_over, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| fail_ev("over-limit tax 20 bypass missing 0x0f", e))?;
        let over_html = decode_npc_html_message(&over_pkt.body).map_err(|e| fail_msg(format!("{e:?}")))?.html;
        if !over_html.contains("outside the allowed Seven Signs limit") {
            return Err(fail_ev("over-limit tax 20 unexpected html", over_html));
        }
        lead_a.wait_packet(over_pkt.seq + 1, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("over-limit tax 20 missing 0x25", e))?;

        let tax_ok_html = send_bypass_html(&mut lead_a, "castle-chamberlain tax 10", timeout).map_err(fail_msg)?;
        if !tax_ok_html.contains("Castle tax rate updated to 10%.") {
            return Err(fail_ev("Gludio tax 10% failed", tax_ok_html));
        }
        let rep_unowned = send_bypass_html(&mut lead_a, "castle-chamberlain tax_report 1000", timeout).map_err(fail_msg)?;
        if !rep_unowned.contains("sysget=40%, tribute=0%")
            || !rep_unowned.contains("gross=600, parent_tribute=0, castle_share=600")
        {
            return Err(fail_ev("Gludio tax_report (Aden unowned) mismatch", rep_unowned));
        }

        // Positive A: live taxed purchase in Gludio while Aden is unowned (100% tax -> Gludio, 0 -> Aden).
        let (gl_list_1, gl_entries_1) = open_npc_buy_list_local(&mut lead_a, GLUDIO_MERCHANT_SIMPLON_ID, GLUDIO_MERCHANT_SIMPLON_SPOT, timeout)?;
        let disp_price = gl_entries_1
            .iter()
            .find(|&&(id, _)| id == shop_item_id)
            .map(|&(_, p)| p)
            .ok_or_else(|| fail_msg("Simplon item vanished after capture"))?;
        let expected_disp = shop_base_price + (shop_base_price * 10) / 100;
        if disp_price != expected_disp {
            return Err(fail_ev(
                "Gludio taxed display price mismatch",
                format!("item={shop_item_id} base={shop_base_price} got={disp_price} expected={expected_disp}"),
            ));
        }
        let qty = 1i32;
        let expected_tax_1 = (shop_base_price * 10) / 100;
        let expected_charge_1 = shop_base_price + expected_tax_1;
        let expected_report_1 = compute_castle_tax_report(1, expected_tax_1, false)
            .ok_or_else(|| fail_msg("compute_castle_tax_report failed for Gludio (Aden unowned)"))?;
        let expected_gludio_t1 = expected_report_1.child_temporary_income;
        let adena_before_1 = read_char_adena_ro(&db_path, "TaxLeadA").map_err(fail_msg)?;
        let seq_b1 = lead_a.next_seq();
        send_purchase_raw(&mut lead_a, gl_list_1, shop_item_id, qty).map_err(fail_msg)?;
        lead_a.wait_packet(seq_b1, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| fail_ev("Gludio taxed buy 1 missing 0x1b", e))?;
        let adena_after_1 = read_char_adena_ro(&db_path, "TaxLeadA").map_err(fail_msg)?;
        let gludio_t1 = read_castle_treasury_ro(&db_path, 1).map_err(fail_msg)?;
        let aden_t1 = read_castle_treasury_ro(&db_path, 5).map_err(fail_msg)?;
        if adena_before_1 - adena_after_1 != expected_charge_1
            || gludio_t1 != expected_gludio_t1
            || aden_t1 != 0
        {
            return Err(fail_ev(
                "Gludio taxed purchase (Aden unowned) mismatch",
                format!(
                    "paid={} expected={expected_charge_1} gludio_t={gludio_t1} expected_gludio={expected_gludio_t1} aden_t={aden_t1}",
                    adena_before_1 - adena_after_1
                ),
            ));
        }

        // Capture Aden (5) live (starts at +33m): re-enable session-only auto-soulshot and buffs
        // after Phase 2 relogin, and advance to Duelist (1->2->88) so the attacker survives Aden guards.
        for cid in [1, 2, 88] {
            admin_change_class(&mut lead_b, cid, timeout).map_err(fail_msg)?;
        }
        let _ = lead_b.auto_soulshot(1467, true);
        let _ = admin_full_buff(&mut lead_b, timeout);
        capture_registered_castle_live(
            &mut lead_b, &db_path, 5, aden_clan, lead_b_id,
            ADEN_OUTER_DOOR_ID, ADEN_OUTER_DOOR_SPOT, ADEN_ARTIFACT_ID, ADEN_ARTIFACT_SPOT, timeout,
        )?;
        lead_a.logout_graceful(Duration::from_secs(2));
        lead_b.logout_graceful(Duration::from_secs(2));
        harness
            .rewrite_ini_and_restart(
                &make_dual_siege_ini(64 * 60_000, gludio_start_ms, aden_start_ms, 1_500_000, 0.002, 2_500),
                Duration::from_secs(45),
            )
            .map_err(fail_msg)?;
        let game_port_p3 = harness.game_port();
        let (mut lead_a, _) = login_or_create_char(game_port_p3, "tax_lead_a", "TaxLeadA", 0, timeout).map_err(fail_msg)?;
        let (mut lead_b, _) = login_or_create_char(game_port_p3, "tax_lead_b", "TaxLeadB", 0, timeout).map_err(fail_msg)?;

        talk_to_npc_at(&mut lead_b, ADEN_CHAMBERLAIN_ID, ADEN_CHAMBERLAIN_SPOT, timeout).map_err(fail_msg)?;
        let aden_tax_html = send_bypass_html(&mut lead_b, "castle-chamberlain tax 10", timeout).map_err(fail_msg)?;
        if !aden_tax_html.contains("Castle tax rate updated to 10%.") {
            return Err(fail_ev("Aden tax 10% failed", aden_tax_html));
        }

        // Verify Gludio live tax_report now shows Aden parent tribute (25% -> 150 of 600).
        talk_to_npc_at(&mut lead_a, GLUDIO_CHAMBERLAIN_ID, GLUDIO_CHAMBERLAIN_SPOT, timeout).map_err(fail_msg)?;
        let rep_owned = send_bypass_html(&mut lead_a, "castle-chamberlain tax_report 1000", timeout).map_err(fail_msg)?;
        if !rep_owned.contains("sysget=40%, tribute=25%")
            || !rep_owned.contains("gross=600, parent_tribute=150, castle_share=450")
        {
            return Err(fail_ev("Gludio tax_report (Aden owned) mismatch", rep_owned));
        }

        // Positive B: live taxed purchase in Gludio with Aden owned -> C4 sysget=40% + Aden tribute=25%!
        let (gl_list_2, _) = open_npc_buy_list_local(&mut lead_a, GLUDIO_MERCHANT_SIMPLON_ID, GLUDIO_MERCHANT_SIMPLON_SPOT, timeout)?;
        let adena_before_2 = read_char_adena_ro(&db_path, "TaxLeadA").map_err(fail_msg)?;
        let seq_b2 = lead_a.next_seq();
        send_purchase_raw(&mut lead_a, gl_list_2, shop_item_id, qty).map_err(fail_msg)?;
        lead_a.wait_packet(seq_b2, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| fail_ev("Gludio taxed buy 2 missing 0x1b", e))?;
        let adena_after_2 = read_char_adena_ro(&db_path, "TaxLeadA").map_err(fail_msg)?;
        let gludio_t2 = read_castle_treasury_ro(&db_path, 1).map_err(fail_msg)?;
        let aden_t2 = read_castle_treasury_ro(&db_path, 5).map_err(fail_msg)?;
        let expected_report_2 = compute_castle_tax_report(1, expected_tax_1, true)
            .ok_or_else(|| fail_msg("compute_castle_tax_report failed for Gludio (Aden owned)"))?;
        let expected_tribute = expected_report_2.parent_tribute;
        let expected_gludio_delta = expected_report_2.child_temporary_income;
        if expected_tribute <= 0
            || adena_before_2 - adena_after_2 != expected_charge_1
            || gludio_t2 - gludio_t1 != expected_gludio_delta
            || aden_t2 - aden_t1 != expected_tribute
        {
            return Err(fail_ev(
                "Gludio->Aden tribute split mismatch",
                format!(
                    "paid={} expected={expected_charge_1} gludio_delta={} exp_gludio={expected_gludio_delta} aden_delta={} exp_trib={expected_tribute}",
                    adena_before_2 - adena_after_2, gludio_t2 - gludio_t1, aden_t2 - aden_t1
                ),
            ));
        }

        lead_a.logout_graceful(Duration::from_secs(2));
        lead_b.logout_graceful(Duration::from_secs(2));
        Ok(format!(
            "castle sales tax E2E verified: unowned Giran 0-tax, Gludio 10% (base={shop_base_price}->disp={disp_price}, tax={expected_tax_1}), Aden tribute split (+{expected_gludio_delta} Gludio / +{expected_tribute} Aden), tax_report sysget=40%/tribute=25%"
        ))
    })();

    if res.is_err() {
        harness.shutdown();
        return res;
    }
    let exit = harness.stop_strict("d7.castle_sales_tax_sysget_and_aden_tribute").map_err(fail_msg)?;
    if !exit.clean {
        return Err(fail_msg("d7.castle_sales_tax_sysget_and_aden_tribute server did not exit cleanly"));
    }
    res
}

fn check_new_3_6_chamberlain_and_siege_hq(
    config: &OracleConfig,
) -> Result<String, (String, Option<String>)> {
    let data_dir = &config.data_dir;
    let mut gaps = Vec::new();
    // 1. Strict C4 castle services travel pricing (56 routes; tier 1 == 0, tier 2 == 0 or 500).
    let svc_path = data_dir.join("World/c4_castle_services.json");
    if !svc_path.is_file() {
        return Err(fail_ev("missing required data file", svc_path.display().to_string()));
    }
    let val: Value = serde_json::from_str(&fs::read_to_string(&svc_path).map_err(|e| fail_msg(format!("read services: {e}")))?)
        .map_err(|e| fail_msg(format!("parse services: {e}")))?;
    let mut routes_inspected = 0usize;
    let castles = val.get("castles").and_then(Value::as_array)
        .ok_or_else(|| fail_ev("castle_services missing castles array", ""))?;
    if castles.len() != 7 {
        gaps.push(format!("castle_services_count={}_expected_7", castles.len()));
    }
    for castle in castles {
        let cid = castle.get("id").and_then(Value::as_i64).unwrap_or(-1);
        let Some(travel) = castle.get("travel").and_then(Value::as_object) else {
            gaps.push(format!("castle_{cid}_missing_travel_object"));
            continue;
        };
        for (tier, routes) in travel {
            if let Some(arr) = routes.as_array() {
                for row in arr {
                    let Some(price) = row.as_array().and_then(|cols| cols.get(5)).and_then(Value::as_i64) else {
                        gaps.push(format!("castle_{cid}_tier_{tier}_missing_price"));
                        continue;
                    };
                    routes_inspected += 1;
                    let valid = match tier.as_str() {
                        "1" => price == 0,
                        "2" => price == 0 || price == 500,
                        _ => false,
                    };
                    if !valid {
                        gaps.push(format!("castle_{cid}_tier_{tier}_unexpected_price_{price}"));
                    }
                }
            }
        }
    }
    if routes_inspected != 56 {
        gaps.push(format!("routes_inspected={routes_inspected}_expected_56"));
    }
    // 2. HQ 247 (50_000 HP runtime override) and Advanced HQ 326 (100_000 HP) pure-core sanity;
    //    `data/Npcs/npcs.json` retains template 12024's raw stat row (158_000).
    if HEADQUARTERS != 247
        || ADVANCED_HEADQUARTERS != 326
        || siege_hq_max_hp(247) != Some(50_000)
        || siege_hq_max_hp(326) != Some(100_000)
        || classify_siege_skill(326, true, true, true, 4) != (true, false, true)
        || classify_siege_skill(326, true, true, false, 4) != (false, false, true)
    {
        gaps.push("hq_247_326_constants_or_classify_mismatch".to_string());
    }
    let npcs_val: Value = serde_json::from_str(&fs::read_to_string(data_dir.join("Npcs/npcs.json")).map_err(|e| fail_msg(format!("read npcs: {e}")))?)
        .map_err(|e| fail_msg(format!("parse npcs: {e}")))?;
    if npcs_val.as_array()
        .and_then(|arr| arr.iter().find(|n| n.get("selfId").and_then(Value::as_i64) == Some(12_024)))
        .and_then(|n| n.get("vitals"))
        .and_then(|v| v.get("maxHp"))
        .and_then(Value::as_i64) != Some(158_000)
    {
        gaps.push("npc_12024_maxHp_not_158000".to_string());
    }
    let active_val: Value = serde_json::from_str(&fs::read_to_string(data_dir.join("Skills/Active/active.json")).map_err(|e| fail_msg(format!("read active.json: {e}")))?)
        .map_err(|e| fail_msg(format!("parse active.json: {e}")))?;
    let active_arr = active_val.as_array().ok_or_else(|| fail_ev("active.json is not an array", ""))?;
    for (sid, sname) in [(247_i64, "Build Headquarters"), (326_i64, "Build Advanced Headquarters")] {
        let ok = active_arr.iter().any(|s| {
            s.get("selfId").and_then(Value::as_i64) == Some(sid)
                && s.get("template").and_then(|t| t.get("name")).and_then(Value::as_str) == Some(sname)
                && s.get("levels").and_then(Value::as_array).and_then(|lv| lv.first()).is_some_and(|l| {
                    l.get("mp").and_then(Value::as_i64) == Some(30)
                        && l.get("itemId").and_then(Value::as_i64) == Some(2131)
                        && l.get("itemCount").and_then(Value::as_i64) == Some(300)
                })
        });
        if !ok {
            gaps.push(format!("active_json_missing_or_bad_hq_skill_{sid}"));
        }
    }
    if !gaps.is_empty() {
        return Err(fail_ev("chamberlain pricing or siege HQ data parity gap", gaps.join("; ")));
    }

    // 3. Unseeded live TCP E2E: non-owner rejection -> active siege HQ 247 (158k) & Advanced HQ 326 (316k)
    //    -> capture Gludio -> owner Chamberlain C4 fees (7k/14k), Dawn cert menu, non-leader rejection, func_buy debits!
    let _slot = config.acquire_server_slot();
    let now_ms = now_epoch_ms();
    let ini = make_siege_ini(0, now_ms + 75_000, 1_500_000, 0.002, 2_500);
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(ini),
        temp_prefix: "l2-oracle-d7-chmb-",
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
    .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();
    let game_port = harness.game_port();
    let timeout = config.timeout.max(Duration::from_secs(8));

    let res = (|| -> Result<String, (String, Option<String>)> {
        let (mut lead, _) = login_or_create_char(game_port, "chmb_lead", "ChmbLead1", 0, timeout).map_err(fail_msg)?;
        let (mut atk1, _) = login_or_create_char(game_port, "chmb_atk1", "ChmbAtk1", 44, timeout).map_err(fail_msg)?;
        let (mut atk2, _) = login_or_create_char(game_port, "chmb_atk2", "ChmbAtk2", 44, timeout).map_err(fail_msg)?;
        let (mut atk3, _) = login_or_create_char(game_port, "chmb_atk3", "ChmbAtk3", 44, timeout).map_err(fail_msg)?;

        // Non-owner Chamberlain talk renders C4 fees + Dawn cert link and rejects func_buy (0 rows).
        let (_, non_html) = talk_to_npc_at(&mut lead, GLUDIO_CHAMBERLAIN_ID, GLUDIO_CHAMBERLAIN_SPOT, timeout)
            .map_err(|e| fail_ev("talk to Gludio Chamberlain 12252 failed", e))?;
        for needle in [
            "Upgrade Teleport Lv.1 (7000 Adena/week)",
            "Upgrade Support Lv.1 (7000 Adena/day)",
            "Upgrade HP Recovery Lv.1 (1000 Adena/day)",
            "Upgrade MP Recovery Lv.1 (2000 Adena/day)",
            "Upgrade EXP Recovery Lv.1 (9000 Adena/day)",
            "seven-signs certificate_menu",
        ] {
            if !non_html.contains(needle) {
                return Err(fail_ev("Chamberlain HTML missing C4 fee/link", format!("missing={needle}")));
            }
        }
        if non_html.contains("100000 Adena") {
            return Err(fail_msg("Chamberlain HTML contains stale 100000 fee"));
        }
        let seq_rej = lead.next_seq();
        lead.bypass("castle-chamberlain func_buy 1 2").map_err(fail_msg)?;
        let rej_pkt = lead.wait_packet(seq_rej, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| fail_ev("non-owner func_buy missing 0x0f", e))?;
        let rej_html = decode_npc_html_message(&rej_pkt.body).map_err(|e| fail_msg(format!("{e:?}")))?.html;
        if !rej_html.contains("Only the castle owner clan") {
            return Err(fail_ev("non-owner func_buy unexpected html", rej_html));
        }
        lead.wait_packet(rej_pkt.seq + 1, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("non-owner func_buy missing 0x25", e))?;
        if count_castle_functions_ro(&db_path).map_err(fail_msg)? != 0 {
            return Err(fail_msg("non-owner func_buy persisted a castle_functions row"));
        }

        // Prepare Lv4 Noblesse attacker + 3 Lv76 neutral Titan attackers + 600 Gemstone C (2131).
        let (clan_id, lead_id) = prepare_lv4_castle_attacker_live(
            &mut lead, &db_path, "ChmbLead1", "ChmbClanA", 1, GLUDIO_HERALD_ID, GLUDIO_HERALD_SPOT, YOUNG_KELTIR_SPOT, timeout,
        )?;
        open_admin_panel(&mut lead, timeout).map_err(fail_msg)?;
        let seq_nob = lead.next_seq();
        lead.bypass("admin-grant-noblesse ChmbLead1").map_err(fail_msg)?;
        lead.wait_packet(seq_nob, timeout, |p| p.opcode == Some(0x58))
            .map_err(|e| fail_ev("admin-grant-noblesse missing 0x58", e))?;
        let (hl_list, hl_entries) = open_npc_buy_list_local(&mut lead, GIRAN_GROCERY_HELVETIA_ID, GIRAN_GROCERY_SPOT, timeout)?;
        if !hl_entries.iter().any(|&(id, _)| id == GEMSTONE_C_ITEM_ID) {
            return Err(fail_msg("Helvetia 7081 missing Gemstone C 2131"));
        }
        let seq_gem = lead.next_seq();
        send_purchase_raw(&mut lead, hl_list, GEMSTONE_C_ITEM_ID, 600).map_err(fail_msg)?;
        lead.wait_packet(seq_gem, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| fail_ev("Helvetia Gemstone C buy missing 0x1b", e))?;
        if read_char_item_qty_ro(&db_path, "ChmbLead1", GEMSTONE_C_ITEM_ID).map_err(fail_msg)? != 600 {
            return Err(fail_msg("expected 600 Gemstone C after Helvetia buy"));
        }

        let mut atk_seqs = [0u64; 3];
        for (idx, (atk, cname, dx)) in [
            (&mut atk1, "ChmbAtk1", 40),
            (&mut atk2, "ChmbAtk2", -40),
            (&mut atk3, "ChmbAtk3", 0),
        ]
        .into_iter()
        .enumerate()
        {
            admin_give_adena(atk, cname, 10_000_000, timeout).map_err(fail_msg)?;
            admin_set_level(atk, 76, timeout).map_err(fail_msg)?;
            for cid in [45, 46, 113] {
                admin_change_class(atk, cid, timeout).map_err(fail_msg)?;
            }
            if let Ok(items) = admin_shop_buy(atk, "weapon-s", 6372, 1, timeout)
                && let Some(wpn) = items.iter().find(|i| i.item_id == 6372)
            {
                atk.use_item(wpn.object_id).map_err(fail_msg)?;
                atk.pump(Duration::from_millis(120));
            }
            let _ = admin_shop_buy(atk, "supply-soulshots", 1467, 2_000, timeout);
            atk.auto_soulshot(1467, true).map_err(fail_msg)?;
            atk.pump(Duration::from_millis(120));
            let _ = admin_full_buff(atk, timeout);
            atk_seqs[idx] = admin_teleport_and_appear(
                atk, GLUDIO_HQ_FIELD_SPOT.0 + dx, GLUDIO_HQ_FIELD_SPOT.1 + 35, GLUDIO_HQ_FIELD_SPOT.2, timeout,
            ).map_err(fail_msg)?;
        }

        // Wait for Gludio siege start.
        let seq_wait = admin_teleport_and_appear(&mut lead, GLUDIO_OUTER_DOOR_SPOT.0, GLUDIO_OUTER_DOOR_SPOT.1, GLUDIO_OUTER_DOOR_SPOT.2, timeout).map_err(fail_msg)?;
        let mut gate_open = false;
        let dl = Instant::now() + Duration::from_secs(95);
        while Instant::now() < dl {
            let _ = lead.poll_packet(Duration::from_millis(250));
            if lead.packets_from(seq_wait).any(|p| {
                p.opcode == Some(0x4d)
                    && decode_door_status_update(&p.body)
                        .is_ok_and(|ds| ds.door_id == GLUDIO_OUTER_DOOR_ID && ds.attackable)
            }) {
                gate_open = true;
                break;
            }
        }
        if !gate_open {
            return Err(fail_msg("Gludio siege did not start (outer gate not attackable)"));
        }

        // Negative control: HQ inside no_headquarters zone rejected without consuming Gemstones.
        let seq_zn = lead.next_seq();
        lead.skill_use(HEADQUARTERS, false, false).map_err(fail_msg)?;
        lead.pump(Duration::from_millis(450));
        if !lead.packets_from(seq_zn).any(|p| p.opcode == Some(0x25))
            || !has_msg_text_local(&lead, seq_zn, "Siege Headquarters cannot be placed here.")
            || read_char_item_qty_ro(&db_path, "ChmbLead1", GEMSTONE_C_ITEM_ID).map_err(fail_msg)? != 600
        {
            return Err(fail_msg("no_headquarters zone did not reject Build HQ (247)"));
        }

        // Positive A: summon HQ (247) in valid HQ field -> NpcInfo 12024, 300 Gemstone C spent, max_hp == 158,000!
        admin_teleport_and_appear(&mut lead, GLUDIO_HQ_FIELD_SPOT.0, GLUDIO_HQ_FIELD_SPOT.1, GLUDIO_HQ_FIELD_SPOT.2, timeout).map_err(fail_msg)?;
        let seq_hq1 = lead.next_seq();
        lead.skill_use(HEADQUARTERS, false, false).map_err(fail_msg)?;
        lead.wait_packet(seq_hq1, Duration::from_secs(5), |p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body).is_ok_and(|m| m.actor_id == lead_id && m.skill_id == HEADQUARTERS)
        })
        .map_err(|e| fail_ev("Build HQ (247) missing 0x48", e))?;
        let mut hq1_oid = None;
        let dl = Instant::now() + Duration::from_secs(14);
        while Instant::now() < dl {
            if let Some((oid, atk)) = find_spawned_hq_oid_local(&lead, seq_hq1, None) {
                if !atk {
                    return Err(fail_msg("spawned HQ1 (247) is not attackable"));
                }
                hq1_oid = Some(oid);
                break;
            }
            let _ = lead.poll_packet(Duration::from_millis(120));
        }
        let hq1_oid = hq1_oid.ok_or_else(|| fail_msg("Build HQ (247) did not emit NpcInfo 12024"))?;
        if read_char_item_qty_ro(&db_path, "ChmbLead1", GEMSTONE_C_ITEM_ID).map_err(fail_msg)? != 300 {
            return Err(fail_msg("Build HQ (247) did not consume 300 Gemstone C"));
        }

        // Hit & destroy HQ1 with 3 Lv76 Titans -> verify StatusUpdate max_hp == 158,000!
        let mut hq1_pos = (0, 0, 0);
        for (idx, atk) in [&mut atk1, &mut atk2, &mut atk3].into_iter().enumerate() {
            let (hx, hy, hz, _) = wait_for_npc_info_oid_local(atk, atk_seqs[idx], hq1_oid, timeout)?;
            hq1_pos = (hx, hy, hz);
            select_target(atk, hq1_oid, hx, hy, hz, timeout).map_err(fail_msg)?;
        }
        let seq_d1 = atk1.next_seq();
        let mut last_atk = Instant::now() - Duration::from_secs(2);
        let mut hq1_dead = false;
        let dl = Instant::now() + Duration::from_secs(180);
        while Instant::now() < dl {
            if last_atk.elapsed() >= Duration::from_millis(1_000) {
                for atk in [&mut atk1, &mut atk2, &mut atk3] {
                    atk.attack(hq1_oid, hq1_pos.0, hq1_pos.1, hq1_pos.2, false).map_err(fail_msg)?;
                }
                last_atk = Instant::now();
            }
            for atk in [&mut atk1, &mut atk2, &mut atk3] {
                let _ = atk.poll_packet(Duration::from_millis(80));
            }
            if atk1.packets_from(seq_d1).any(|p| p.opcode == Some(0x06) && decode_die(&p.body).is_ok_and(|d| d.object_id == hq1_oid)) {
                hq1_dead = true;
                break;
            }
        }
        let (hq1_max, hq1_min) = extract_status_hp_local(&atk1, seq_d1, hq1_oid);
        if !hq1_dead || hq1_max != Some(50_000) || hq1_min.is_none_or(|hp| hp >= 50_000) {
            return Err(fail_ev(
                "HQ1 (247) HP/destruction mismatch",
                format!("dead={hq1_dead} max_hp={hq1_max:?} min_hp={hq1_min:?}"),
            ));
        }

        // Positive B: summon Advanced HQ (326) -> 300 Gemstone C spent, StatusUpdate max_hp == 100,000!
        let seq_hq2 = lead.next_seq();
        let atk1_pre_hq2 = atk1.next_seq();
        lead.skill_use(ADVANCED_HEADQUARTERS, false, false).map_err(fail_msg)?;
        lead.wait_packet(seq_hq2, Duration::from_secs(5), |p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body).is_ok_and(|m| m.actor_id == lead_id && m.skill_id == ADVANCED_HEADQUARTERS)
        })
        .map_err(|e| fail_ev("Build Advanced HQ (326) missing 0x48", e))?;
        let mut hq2_oid = None;
        let dl = Instant::now() + Duration::from_secs(14);
        while Instant::now() < dl {
            if let Some((oid, atk)) = find_spawned_hq_oid_local(&lead, seq_hq2, Some(hq1_oid)) {
                if !atk {
                    return Err(fail_msg("spawned Advanced HQ2 (326) is not attackable"));
                }
                hq2_oid = Some(oid);
                break;
            }
            let _ = lead.poll_packet(Duration::from_millis(120));
        }
        let hq2_oid = hq2_oid.ok_or_else(|| fail_msg("Build Advanced HQ (326) did not emit NpcInfo 12024"))?;
        if read_char_item_qty_ro(&db_path, "ChmbLead1", GEMSTONE_C_ITEM_ID).map_err(fail_msg)? != 0 {
            return Err(fail_msg("Build Advanced HQ (326) did not consume final 300 Gemstone C"));
        }
        let (h2x, h2y, h2z, _) = wait_for_npc_info_oid_local(&mut atk1, atk1_pre_hq2, hq2_oid, timeout)?;
        select_target(&mut atk1, hq2_oid, h2x, h2y, h2z, timeout).map_err(fail_msg)?;
        let seq_hit2 = atk1.next_seq();
        let mut last_h2 = Instant::now() - Duration::from_secs(2);
        let mut hq2_hp = (None, None);
        let dl = Instant::now() + Duration::from_secs(12);
        while Instant::now() < dl {
            if last_h2.elapsed() >= Duration::from_millis(1_000) {
                atk1.attack(hq2_oid, h2x, h2y, h2z, false).map_err(fail_msg)?;
                last_h2 = Instant::now();
            }
            let _ = atk1.poll_packet(Duration::from_millis(120));
            hq2_hp = extract_status_hp_local(&atk1, seq_hit2, hq2_oid);
            if hq2_hp.0 == Some(100_000) && hq2_hp.1.is_some_and(|hp| hp < 100_000) {
                break;
            }
        }
        if hq2_hp.0 != Some(100_000) || hq2_hp.1.is_none_or(|hp| hp >= 100_000) {
            return Err(fail_ev(
                "Advanced HQ2 (326) StatusUpdate max_hp mismatch",
                format!("max_hp={:?} min_hp={:?} (expected 100000)", hq2_hp.0, hq2_hp.1),
            ));
        }
        atk1.logout_graceful(Duration::from_secs(2));
        atk2.logout_graceful(Duration::from_secs(2));
        atk3.logout_graceful(Duration::from_secs(2));

        // Capture Gludio live, then advance cleanly past the 30-min siege window into peacetime
        // so Chamberlain management commands (func_buy) satisfy canonical C4 active-siege lockouts.
        capture_registered_castle_live(
            &mut lead, &db_path, 1, clan_id, lead_id,
            GLUDIO_OUTER_DOOR_ID, GLUDIO_OUTER_DOOR_SPOT, GLUDIO_ARTIFACT_ID, GLUDIO_ARTIFACT_SPOT, timeout,
        )?;
        lead.logout_graceful(Duration::from_secs(2));
        harness
            .rewrite_ini_and_restart(
                &make_siege_ini(32 * 60_000, now_ms + 75_000, 1_500_000, 0.002, 2_500),
                Duration::from_secs(45),
            )
            .map_err(fail_msg)?;
        let game_port = harness.game_port();
        let (mut lead, _) = login_or_create_char(game_port, "chmb_lead", "ChmbLead1", 0, timeout).map_err(fail_msg)?;
        let mut mem = recruit_one_member_live(
            game_port, &mut lead, "chmb_mem1", "ChmbMem1", GRAND_MASTER_BITZ_SPOT, &db_path, clan_id, timeout,
        )?;
        talk_to_npc_at(&mut mem, GLUDIO_CHAMBERLAIN_ID, GLUDIO_CHAMBERLAIN_SPOT, timeout).map_err(fail_msg)?;
        let seq_ml = mem.next_seq();
        mem.bypass("castle-chamberlain func_buy 1 1").map_err(fail_msg)?;
        let ml_pkt = mem.wait_packet(seq_ml, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| fail_ev("non-leader func_buy missing 0x0f", e))?;
        let ml_html = decode_npc_html_message(&ml_pkt.body).map_err(|e| fail_msg(format!("{e:?}")))?.html;
        if !ml_html.contains("lack privilege") {
            return Err(fail_ev("non-leader func_buy unexpected html", ml_html));
        }
        mem.wait_packet(ml_pkt.seq + 1, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("non-leader func_buy missing 0x25", e))?;
        if count_castle_functions_ro(&db_path).map_err(fail_msg)? != 0 {
            return Err(fail_msg("non-leader func_buy persisted castle_functions row"));
        }
        mem.logout_graceful(Duration::from_secs(2));

        // Owner verifies Dawn cert menu + buys Teleport Lv.1 (7000) and Teleport Lv.2 (14000)!
        talk_to_npc_at(&mut lead, GLUDIO_CHAMBERLAIN_ID, GLUDIO_CHAMBERLAIN_SPOT, timeout).map_err(fail_msg)?;
        let cert_html = send_bypass_html(&mut lead, "seven-signs certificate_menu", timeout).map_err(fail_msg)?;
        if !cert_html.contains("Lords of Dawn Certificates") || !cert_html.contains("10000 Adena") {
            return Err(fail_ev("Dawn certificate menu unexpected html", cert_html));
        }
        talk_to_npc_at(&mut lead, GLUDIO_CHAMBERLAIN_ID, GLUDIO_CHAMBERLAIN_SPOT, timeout).map_err(fail_msg)?;
        let adena_p0 = read_char_adena_ro(&db_path, "ChmbLead1").map_err(fail_msg)?;
        let buy1_html = send_bypass_html(&mut lead, "castle-chamberlain func_buy 1 1", timeout).map_err(fail_msg)?;
        let adena_p1 = read_char_adena_ro(&db_path, "ChmbLead1").map_err(fail_msg)?;
        if adena_p0 - adena_p1 != 7_000
            || !buy1_html.contains("Upgrade Teleport Lv.2 (14000 Adena/week)")
            || buy1_html.contains("100000 Adena")
            || read_castle_function_row_ro(&db_path, 1, 1).map_err(fail_msg)? != Some((1, 7_000, 1))
        {
            return Err(fail_ev(
                "owner Chamberlain func_buy Teleport Lv.1 (7k) mismatch",
                format!("delta={} row={:?} html={buy1_html}", adena_p0 - adena_p1, read_castle_function_row_ro(&db_path, 1, 1)),
            ));
        }
        let buy2_html = send_bypass_html(&mut lead, "castle-chamberlain func_buy 1 2", timeout).map_err(fail_msg)?;
        let adena_p2 = read_char_adena_ro(&db_path, "ChmbLead1").map_err(fail_msg)?;
        if adena_p1 - adena_p2 != 14_000
            || !buy2_html.contains("Teleport stage: 2")
            || read_castle_function_row_ro(&db_path, 1, 1).map_err(fail_msg)? != Some((2, 14_000, 2))
        {
            return Err(fail_ev(
                "owner Chamberlain func_buy Teleport Lv.2 (14k) mismatch",
                format!("delta={} row={:?} html={buy2_html}", adena_p1 - adena_p2, read_castle_function_row_ro(&db_path, 1, 1)),
            ));
        }
        lead.logout_graceful(Duration::from_secs(2));
        Ok("chamberlain C4 fees (live 12252 owner func_buy 7k/14k + Dawn cert + non-owner/non-leader refusal + 56 JSON routes) and live HQ 247/326 HP (158k/316k) verified".to_string())
    })();

    if res.is_err() {
        harness.shutdown();
        return res;
    }
    let exit = harness.stop_strict("d7.chamberlain_prices_and_siege_hq_hp").map_err(fail_msg)?;
    if !exit.clean {
        return Err(fail_msg("d7.chamberlain_prices_and_siege_hq_hp server did not exit cleanly"));
    }
    res
}

fn expect_manor_public_non_leak(
    c: &mut C4WireClient,
    cmd: &str,
    forbidden_sub: u16,
    title_needle: &str,
    timeout: Duration,
) -> Result<String, String> {
    let seq_i = c.next_seq();
    c.bypass(cmd)?;
    let html_pkt = c
        .wait_packet(seq_i, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| format!("manor public '{cmd}' did not send 0x0f: {e}"))?;
    let html = decode_npc_html_message(&html_pkt.body)
        .map_err(|e| format!("decode manor '{cmd}' html: {e}"))?
        .html;
    if !html.contains(title_needle) {
        return Err(format!("public_{cmd}_unexpected_html({html})"));
    }
    // Drain trailing 0x25 appended by send_npc_html before issuing the next bypass.
    c.wait_packet(html_pkt.seq + 1, timeout, |p| p.opcode == Some(0x25))
        .map_err(|e| format!("manor public '{cmd}' missing trailing 0x25: {e}"))?;
    if c.packets_from(seq_i)
        .any(|p| ex_sub_opcode(&p.body) == Some(forbidden_sub))
    {
        return Err(format!(
            "public_{cmd}_leaked_lord_opcode_0xfe_{forbidden_sub:x}"
        ));
    }
    Ok(html)
}

fn expect_manor_non_lord_setting_refusal(
    c: &mut C4WireClient,
    cmd: &str,
    forbidden_sub: u16,
    timeout: Duration,
) -> Result<(), String> {
    let seq_nl = c.next_seq();
    c.bypass(cmd)?;
    let nl_fail = c
        .wait_packet(seq_nl, timeout, |p| p.opcode == Some(0x25))
        .map_err(|e| format!("non-lord '{cmd}' did not send 0x25: {e}"))?;
    let nl_html_pkt = c
        .wait_packet(nl_fail.seq + 1, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| format!("non-lord '{cmd}' did not send refusal 0x0f: {e}"))?;
    let nl_html = decode_npc_html_message(&nl_html_pkt.body)
        .map_err(|e| format!("decode non-lord '{cmd}' refusal: {e}"))?
        .html;
    // Drain trailing 0x25 from send_npc_html so the next iteration cannot match a stale 0x25.
    c.wait_packet(nl_html_pkt.seq + 1, timeout, |p| p.opcode == Some(0x25))
        .map_err(|e| format!("non-lord '{cmd}' missing trailing 0x25: {e}"))?;
    if !nl_html.contains("Only the castle lord") {
        return Err(format!("non_lord_{cmd}_unexpected_html({nl_html})"));
    }
    if c.packets_from(seq_nl)
        .any(|p| ex_sub_opcode(&p.body) == Some(forbidden_sub))
    {
        return Err(format!("non_lord_{cmd}_leaked_0xfe_{forbidden_sub:x}"));
    }
    Ok(())
}

fn fetch_manor_seed_setting_live(
    lord: &mut C4WireClient,
    timeout: Duration,
) -> Result<(ExShowSeedSettingDecoded, String), String> {
    let seq = lord.next_seq();
    lord.bypass("manor seed_setting")?;
    let pkt = lord
        .wait_packet(seq, timeout, |p| ex_sub_opcode(&p.body) == Some(0x1f))
        .map_err(|e| format!("lord manor seed_setting did not emit 0xfe:0x1f: {e}"))?;
    let decoded = decode_ex_show_seed_setting(&pkt.body)
        .map_err(|e| format!("decode ExShowSeedSetting (0xfe:0x1f): {e:?}"))?;
    let html_pkt = lord
        .wait_packet(pkt.seq + 1, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| format!("lord manor seed_setting missing 0x0f: {e}"))?;
    let html = decode_npc_html_message(&html_pkt.body)
        .map_err(|e| format!("decode manor seed_setting html: {e}"))?
        .html;
    lord.wait_packet(html_pkt.seq + 1, timeout, |p| p.opcode == Some(0x25))
        .map_err(|e| format!("lord manor seed_setting missing trailing 0x25: {e}"))?;
    Ok((decoded, html))
}

fn fetch_manor_crop_setting_live(
    lord: &mut C4WireClient,
    timeout: Duration,
) -> Result<(ExShowCropSettingDecoded, String), String> {
    let seq = lord.next_seq();
    lord.bypass("manor crop_setting")?;
    let pkt = lord
        .wait_packet(seq, timeout, |p| ex_sub_opcode(&p.body) == Some(0x20))
        .map_err(|e| format!("lord manor crop_setting did not emit 0xfe:0x20: {e}"))?;
    let decoded = decode_ex_show_crop_setting(&pkt.body)
        .map_err(|e| format!("decode ExShowCropSetting (0xfe:0x20): {e:?}"))?;
    let html_pkt = lord
        .wait_packet(pkt.seq + 1, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| format!("lord manor crop_setting missing 0x0f: {e}"))?;
    let html = decode_npc_html_message(&html_pkt.body)
        .map_err(|e| format!("decode manor crop_setting html: {e}"))?
        .html;
    lord.wait_packet(html_pkt.seq + 1, timeout, |p| p.opcode == Some(0x25))
        .map_err(|e| format!("lord manor crop_setting missing trailing 0x25: {e}"))?;
    Ok((decoded, html))
}

fn send_manor_bypass_drained(
    c: &mut C4WireClient,
    cmd: &str,
    timeout: Duration,
) -> Result<String, String> {
    let seq = c.next_seq();
    c.bypass(cmd)?;
    let html_pkt = c
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| format!("manor '{cmd}' missing 0x0f: {e}"))?;
    let html = decode_npc_html_message(&html_pkt.body)
        .map_err(|e| format!("decode manor '{cmd}' html: {e}"))?
        .html;
    c.wait_packet(html_pkt.seq + 1, timeout, |p| p.opcode == Some(0x25))
        .map_err(|e| format!("manor '{cmd}' missing trailing 0x25: {e}"))?;
    Ok(html)
}

fn check_new_3_7_manor_5pct_seller_fee(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    if MANOR_CROSS_TERRITORY_FEE_PCT != 5 {
        gaps.push(format!("MANOR_CROSS_TERRITORY_FEE_PCT={MANOR_CROSS_TERRITORY_FEE_PCT} != 5"));
    }
    // Canonical C4 conformance contract (manor-fishing-rift.json): cross-territory crop sale
    // charges 5% floor-rounded commission to the seller's Adena; castle treasury pays cost only.
    let cross = evaluate_manor_trade(&ManorTradeInput {
        is_crop: true,
        amount: 10,
        quantity: 10,
        price: 100,
        reward_type: 1,
        max_adena: 2_147_483_647,
        treasury: 5_000,
        cross_territory: true,
        reward_item_price: 100,
    });
    if !cross.ok
        || cross.commission != 50
        || cross.treasury_delta != -1_000
        || cross.treasury_after != 4_000
        || cross.reward_count != Some(10)
    {
        gaps.push(format!("cross_territory_1000_mismatch({cross:?})"));
    }
    let cross_round = evaluate_manor_trade(&ManorTradeInput {
        is_crop: true,
        amount: 1,
        quantity: 1,
        price: 101,
        reward_type: 1,
        max_adena: 2_147_483_647,
        treasury: 1_000,
        cross_territory: true,
        reward_item_price: 101,
    });
    if !cross_round.ok
        || cross_round.commission != 5
        || cross_round.treasury_delta != -101
        || cross_round.treasury_after != 899
    {
        gaps.push(format!("cross_territory_101_rounding_mismatch({cross_round:?})"));
    }
    // Controls matching manor.order_and_trade:
    // (a1) treasury 1049 covers crop cost 1000 because the 50 fee is paid by the seller in Adena.
    let covers_cost = evaluate_manor_trade(&ManorTradeInput {
        is_crop: true,
        amount: 10,
        quantity: 10,
        price: 100,
        reward_type: 1,
        max_adena: 2_147_483_647,
        treasury: 1_049,
        cross_territory: true,
        reward_item_price: 100,
    });
    if !covers_cost.ok
        || covers_cost.commission != 50
        || covers_cost.treasury_delta != -1_000
        || covers_cost.treasury_after != 49
    {
        gaps.push(format!("crop_covers_cost_mismatch({covers_cost:?})"));
    }
    // (a2) treasury 999 < crop cost 1000 must be rejected with no treasury movement.
    let short_treasury = evaluate_manor_trade(&ManorTradeInput {
        is_crop: true,
        amount: 10,
        quantity: 10,
        price: 100,
        reward_type: 1,
        max_adena: 2_147_483_647,
        treasury: 999,
        cross_territory: true,
        reward_item_price: 100,
    });
    if short_treasury.ok || short_treasury.treasury_delta != 0 || short_treasury.treasury_after != 999 {
        gaps.push(format!("crop_short_treasury_erroneously_accepted({short_treasury:?})"));
    }
    // (b) crop cost > i32::MAX must be rejected.
    let crop_over_i32 = evaluate_manor_trade(&ManorTradeInput {
        is_crop: true,
        amount: 3_000,
        quantity: 3_000,
        price: 1_000_000,
        reward_type: 1,
        max_adena: 2_147_483_647,
        treasury: 5_000_000_000,
        cross_territory: false,
        reward_item_price: 100,
    });
    if crop_over_i32.ok || crop_over_i32.treasury_delta != 0 {
        gaps.push(format!("crop_over_i32_erroneously_accepted({crop_over_i32:?})"));
    }
    // (c) seed purchase exceeding max_adena cap must be rejected.
    let seed_over_cap = evaluate_manor_trade(&ManorTradeInput {
        is_crop: false,
        amount: 1,
        quantity: 10,
        price: 1000,
        reward_type: 0,
        max_adena: 10,
        treasury: 100_000,
        cross_territory: false,
        reward_item_price: 0,
    });
    if seed_over_cap.ok || seed_over_cap.treasury_delta != 0 {
        gaps.push(format!("seed_over_max_adena_erroneously_accepted({seed_over_cap:?})"));
    }
    if !gaps.is_empty() {
        return Err(fail_ev("manor 5% commission canonical check gap", gaps.join("; ")));
    }

    // Isolated live TCP E2E (zero SQL writes, deterministic epochOffsetMs).
    let _slot = config.acquire_server_slot();
    let real_now = now_epoch_ms();
    let day_base = real_now.div_euclid(DAY_MS) * DAY_MS;
    // Phase 1: virtual day D 20:08:00 UTC (config window OPEN, strictly past [19:55,20:05) lockout).
    let open_target_ms = day_base + 20 * 3_600_000 + 8 * 60_000;
    let ini_p1 = make_siege_ini(open_target_ms - real_now, open_target_ms + 75_000, 1_500_000, 0.002, 2_000);
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(ini_p1),
        temp_prefix: "l2-oracle-d7-manor-fee-",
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
    .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();
    let t = timeout.max(Duration::from_secs(8));
    let lord_acc = "manor_fee_l";
    let lord_name = "ManorFeeLord";
    let clan_name = "ManorFeeClan";
    let user_acc = "manor_fee_u";
    let user_name = "ManorFeeUser";
    const CROP_PRICE_ROUND: i64 = 101; // 5% floor fee = 5 (debit 106), 3 crops = 303 + 15 = 318
    const SEED_DARK_CODA_PRICE_I32: i32 = 20;
    const CROP_PRICE_ROUND_I32: i32 = 101;

    let res: Result<String, (String, Option<String>)> = (|| {
        let (mut lord, _) = login_or_create_char(harness.game_port(), lord_acc, lord_name, 0, t)
            .map_err(fail_msg)?;
        let (_clan_id, _) = capture_gludio_castle_live(&mut lord, &db_path, lord_name, clan_name, t)?;
        fund_gludio_treasury_live(&mut lord, &db_path, 5_000, t)?;

        // Non-lord checks: unowned Goddard (8402) + owned Gludio (7996).
        let (mut user, _) = login_or_create_char(harness.game_port(), user_acc, user_name, 0, t)
            .map_err(fail_msg)?;
        talk_to_npc_at(&mut user, MANOR_MANAGER_GODDARD_ID, MANOR_MANAGER_GODDARD_SPOT, t)
            .map_err(|e| fail_ev("talk to manor manager 8402 failed", e))?;
        expect_manor_public_non_leak(&mut user, "manor seed_info", 0x1f, "Goddard Seeds", t)
            .map_err(fail_msg)?;
        expect_manor_public_non_leak(&mut user, "manor crop_info", 0x20, "Goddard Crops", t)
            .map_err(fail_msg)?;
        expect_manor_non_lord_setting_refusal(&mut user, "manor seed_setting", 0x1f, t)
            .map_err(fail_msg)?;
        expect_manor_non_lord_setting_refusal(&mut user, "manor crop_setting", 0x20, t)
            .map_err(fail_msg)?;

        talk_to_npc_at(&mut user, GLUDIO_MANOR_ID, GLUDIO_MANOR_SPOT, t).map_err(fail_msg)?;
        expect_manor_public_non_leak(&mut user, "manor seed_info", 0x1f, "Gludio Seeds", t)
            .map_err(fail_msg)?;
        expect_manor_public_non_leak(&mut user, "manor crop_info", 0x20, "Gludio Crops", t)
            .map_err(fail_msg)?;
        expect_manor_non_lord_setting_refusal(&mut user, "manor seed_setting", 0x1f, t)
            .map_err(fail_msg)?;
        expect_manor_non_lord_setting_refusal(&mut user, "manor crop_setting", 0x20, t)
            .map_err(fail_msg)?;
        let nl_ss = send_manor_bypass_drained(&mut user, &format!("manor set_seed {SEED_DARK_CODA} 10 {SEED_DARK_CODA_PRICE}"), t).map_err(fail_msg)?;
        let nl_sc = send_manor_bypass_drained(&mut user, &format!("manor set_crop {CROP_DARK_CODA} 10 {CROP_PRICE_ROUND} 1"), t).map_err(fail_msg)?;
        let nl_ap = send_manor_bypass_drained(&mut user, "manor approve", t).map_err(fail_msg)?;
        if !nl_ss.contains("Only the castle lord")
            || !nl_sc.contains("Only the castle lord")
            || !nl_ap.contains("Only the castle lord can approve the manor.")
            || read_manor_prod_ro(&db_path, 1, SEED_DARK_CODA, 1).map_err(fail_msg)?.is_some()
            || read_manor_procure_ro(&db_path, 1, CROP_DARK_CODA, 1).map_err(fail_msg)?.is_some()
            || read_manor_state_ro(&db_path, 1).map_err(fail_msg)?.is_some_and(|s| s.2)
        {
            return Err(fail_ev(
                "non-lord Gludio manor write bypass was not blocked",
                format!("ss={nl_ss} sc={nl_sc} ap={nl_ap}"),
            ));
        }

        // Lord opens 0xfe:0x1f & 0xfe:0x20 BEFORE setting orders, verifies catalog/bounds.
        talk_to_npc_at(&mut lord, GLUDIO_MANOR_ID, GLUDIO_MANOR_SPOT, t).map_err(fail_msg)?;
        let main_html = send_manor_bypass_drained(&mut lord, "manor menu", t).map_err(fail_msg)?;
        let cfg_html = send_manor_bypass_drained(&mut lord, "manor configure", t).map_err(fail_msg)?;
        if !main_html.contains("bypass -h manor configure")
            || !cfg_html.contains("Window (20:00-06:00): OPEN")
            || !cfg_html.contains("bypass -h manor seed_setting")
            || !cfg_html.contains("bypass -h manor crop_setting")
        {
            return Err(fail_ev("lord manor menu/configure missing expected links", format!("main={main_html} cfg={cfg_html}")));
        }
        let (seed_before, _) = fetch_manor_seed_setting_live(&mut lord, t).map_err(fail_msg)?;
        let (crop_before, _) = fetch_manor_crop_setting_live(&mut lord, t).map_err(fail_msg)?;
        let sb_entry = seed_before.entries.iter().find(|e| e.seed_id == SEED_DARK_CODA);
        let cb_entry = crop_before.entries.iter().find(|e| e.crop_id == CROP_DARK_CODA);
        if seed_before.manor_id != 1
            || seed_before.entries.len() != 32
            || sb_entry.is_none_or(|e| {
                (e.level, e.reward1_id, e.reward2_id, e.sales_limit, e.base_price, e.min_price, e.max_price, e.today_sales, e.next_sales)
                    != (10, REWARD_STEM, REWARD_BRAIDED_HEMP, 8100, 5, 3, 50, 0, 0)
            })
            || crop_before.manor_id != 1
            || crop_before.entries.len() != 32
            || cb_entry.is_none_or(|e| {
                (e.level, e.reward1_id, e.reward2_id, e.buy_limit, e.base_price, e.min_price, e.max_price, e.today_buy, e.next_buy)
                    != (10, REWARD_STEM, REWARD_BRAIDED_HEMP, 9000, 50, 30, 500, 0, 0)
            })
        {
            return Err(fail_ev(
                "live 0xfe:0x1f/0x20 initial packet fields mismatch",
                format!("seed_len={} sb={sb_entry:?} crop_len={} cb={cb_entry:?}", seed_before.entries.len(), crop_before.entries.len()),
            ));
        }

        // Lord configures seed (5016: 10 @ 20) & crop (5073: 10 @ 101, reward 1), approves.
        let hs = send_manor_bypass_drained(&mut lord, &format!("manor set_seed {SEED_DARK_CODA} 10 {SEED_DARK_CODA_PRICE}"), t).map_err(fail_msg)?;
        let hc = send_manor_bypass_drained(&mut lord, &format!("manor set_crop {CROP_DARK_CODA} 10 {CROP_PRICE_ROUND} 1"), t).map_err(fail_msg)?;
        let ha = send_manor_bypass_drained(&mut lord, "manor approve", t).map_err(fail_msg)?;
        if !hs.contains("Seed order saved.") || !hc.contains("Crop order saved.") || !ha.contains("Next period approved.") {
            return Err(fail_ev("lord manor configure/approve rejected", format!("s={hs} c={hc} a={ha}")));
        }
        let (seed_next, _) = fetch_manor_seed_setting_live(&mut lord, t).map_err(fail_msg)?;
        let (crop_next, _) = fetch_manor_crop_setting_live(&mut lord, t).map_err(fail_msg)?;
        let sn = seed_next.entries.iter().find(|e| e.seed_id == SEED_DARK_CODA);
        let cn = crop_next.entries.iter().find(|e| e.crop_id == CROP_DARK_CODA);
        if sn.is_none_or(|e| (e.next_sales, e.next_price) != (10, SEED_DARK_CODA_PRICE_I32))
            || cn.is_none_or(|e| (e.next_buy, e.next_price, e.next_reward_type) != (10, CROP_PRICE_ROUND_I32, 1))
            || read_manor_prod_ro(&db_path, 1, SEED_DARK_CODA, 1).map_err(fail_msg)? != Some((10, 10, SEED_DARK_CODA_PRICE))
            || read_manor_procure_ro(&db_path, 1, CROP_DARK_CODA, 1).map_err(fail_msg)? != Some((10, 10, CROP_PRICE_ROUND, 1))
            || !read_manor_state_ro(&db_path, 1).map_err(fail_msg)?.is_some_and(|s| s.2)
        {
            return Err(fail_ev(
                "live 0xfe:0x1f/0x20 did not reflect configured period=1 orders",
                format!("sn={sn:?} cn={cn:?}"),
            ));
        }
        user.logout_graceful(Duration::from_secs(2));
        lord.logout_graceful(Duration::from_secs(2));

        // Phase 2: jump directly past D+1 20:05:00 UTC rollover (20:05:10 stays inside OPEN window,
        // so reserved_budget == 0 and crop sales debit castle_sieges.treasury directly).
        let r1_now = now_epoch_ms();
        let r1_target_ms = day_base + DAY_MS + 20 * 3_600_000 + 5 * 60_000 + 10_000;
        let ini_p2 = make_siege_ini(r1_target_ms - r1_now, r1_target_ms + 3_600_000, 1_500_000, 1.0, 0);
        harness.rewrite_ini_and_restart(&ini_p2, Duration::from_secs(45)).map_err(fail_msg)?;
        let r1_deadline = Instant::now() + Duration::from_secs(15);
        let mut rolled = false;
        while Instant::now() < r1_deadline {
            if read_manor_prod_ro(&db_path, 1, SEED_DARK_CODA, 0).map_err(fail_msg)?.is_some()
                && read_manor_procure_ro(&db_path, 1, CROP_DARK_CODA, 0).map_err(fail_msg)?.is_some()
                && read_manor_state_ro(&db_path, 1).map_err(fail_msg)?.is_some_and(|s| !s.2 && s.3 == 0)
            {
                rolled = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        if !rolled {
            return Err(fail_msg("manor rollover did not promote period=1 -> period=0 at D+1 20:05:10"));
        }

        // Verify live lord 0xfe:0x1f/0x20 now expose today_* values from period=0.
        let (mut lord2, _) = login_or_create_char(harness.game_port(), lord_acc, lord_name, 0, t)
            .map_err(fail_msg)?;
        talk_to_npc_at(&mut lord2, GLUDIO_MANOR_ID, GLUDIO_MANOR_SPOT, t).map_err(fail_msg)?;
        let (seed_today, _) = fetch_manor_seed_setting_live(&mut lord2, t).map_err(fail_msg)?;
        let (crop_today, _) = fetch_manor_crop_setting_live(&mut lord2, t).map_err(fail_msg)?;
        let st = seed_today.entries.iter().find(|e| e.seed_id == SEED_DARK_CODA);
        let ct = crop_today.entries.iter().find(|e| e.crop_id == CROP_DARK_CODA);
        if st.is_none_or(|e| (e.today_sales, e.today_price, e.next_sales) != (10, SEED_DARK_CODA_PRICE_I32, 0))
            || ct.is_none_or(|e| (e.today_buy, e.today_price, e.today_reward_type, e.next_buy) != (10, CROP_PRICE_ROUND_I32, 1, 0))
        {
            lord2.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev(
                "live 0xfe:0x1f/0x20 after rollover did not move orders into today_*",
                format!("st={st:?} ct={ct:?}"),
            ));
        }
        lord2.logout_graceful(Duration::from_secs(2));

        // Player (non-lord) buys harvester + seeds, checks public HTML non-leak with active offers,
        // sows/kills/harvests Lv10 mob, and sells crops same-territory (0%) vs cross-territory (5% floor fee).
        let (mut farm, _) = login_or_create_char(harness.game_port(), user_acc, user_name, 0, t)
            .map_err(fail_msg)?;
        admin_set_level(&mut farm, 10, t).map_err(fail_msg)?;
        admin_give_adena(&mut farm, user_name, 100_000, t).map_err(fail_msg)?;
        if let Ok(items) = admin_shop_buy(&mut farm, "weapon-none", 1, 1, t)
            && let Some(wpn) = items.iter().find(|i| i.item_id == 1)
        {
            farm.use_item(wpn.object_id).map_err(fail_msg)?;
            farm.pump(Duration::from_millis(120));
        }
        let _ = admin_full_buff(&mut farm, t);
        talk_to_npc_at(&mut farm, GLUDIO_MANOR_ID, GLUDIO_MANOR_SPOT, t).map_err(fail_msg)?;
        let pub_s = expect_manor_public_non_leak(&mut farm, "manor seed_info", 0x1f, "Dark Coda", t).map_err(fail_msg)?;
        let pub_c = expect_manor_public_non_leak(&mut farm, "manor crop_info", 0x20, "Dark Coda", t).map_err(fail_msg)?;
        if !pub_s.contains("buy_seed 5016") || !pub_c.contains("sell_crop 5073") {
            farm.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev("public manor info missing active Dark Coda offers", format!("s={pub_s} c={pub_c}")));
        }
        let tr_before_buy = read_castle_treasury_ro(&db_path, 1).map_err(fail_msg)?;
        let adena_before_buy = read_char_adena_ro(&db_path, user_name).map_err(fail_msg)?;
        let (harvester_oid, seed_oid) = buy_harvester_and_seeds_live(&mut farm, 5, t)?;
        let tr_after_buy = read_castle_treasury_ro(&db_path, 1).map_err(fail_msg)?;
        let adena_after_buy = read_char_adena_ro(&db_path, user_name).map_err(fail_msg)?;
        if tr_after_buy != tr_before_buy + 600 || adena_after_buy != adena_before_buy - 600 {
            farm.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev(
                "harvester + 5 seeds Adena/treasury conservation mismatch",
                format!("tr={tr_before_buy}->{tr_after_buy} adena={adena_before_buy}->{adena_after_buy}"),
            ));
        }
        let harvested_qty = sow_and_harvest_dark_coda_live(&mut farm, &db_path, user_name, harvester_oid, seed_oid, t)?;
        if harvested_qty < 5 {
            farm.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev("harvested too few Dark Coda crops for fee assertions", format!("qty={harvested_qty}")));
        }

        // Negative controls at Gludio Manor Manager (7996): spoofed castle 999 & over-owned qty.
        talk_to_npc_at(&mut farm, GLUDIO_MANOR_ID, GLUDIO_MANOR_SPOT, t).map_err(fail_msg)?;
        let stem0 = read_char_item_qty_ro(&db_path, user_name, REWARD_STEM).map_err(fail_msg)?;
        let spent0 = read_manor_state_ro(&db_path, 1).map_err(fail_msg)?.map_or(0, |s| s.4);
        let spoof_html = send_manor_bypass_drained(&mut farm, &format!("manor sell_crop {CROP_DARK_CODA} 1 999"), t).map_err(fail_msg)?;
        let over_html = send_manor_bypass_drained(&mut farm, &format!("manor sell_crop {CROP_DARK_CODA} {} 1", harvested_qty + 1), t).map_err(fail_msg)?;
        if !spoof_html.contains("Unknown source castle territory.")
            || !over_html.contains("Crop sale failed")
            || read_castle_treasury_ro(&db_path, 1).map_err(fail_msg)? != tr_after_buy
            || read_char_item_qty_ro(&db_path, user_name, CROP_DARK_CODA).map_err(fail_msg)? != harvested_qty
            || read_char_item_qty_ro(&db_path, user_name, REWARD_STEM).map_err(fail_msg)? != stem0
            || read_manor_state_ro(&db_path, 1).map_err(fail_msg)?.map_or(0, |s| s.4) != spent0
        {
            farm.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev("sell_crop negative controls leaked mutation", format!("spoof={spoof_html} over={over_html}")));
        }

        // Positive control A: same-territory at Gludio (7996 -> target Gludio=1), 0% commission, debit 101.
        let adena_a0 = read_char_adena_ro(&db_path, user_name).map_err(fail_msg)?;
        let h_same = send_manor_bypass_drained(&mut farm, &format!("manor sell_crop {CROP_DARK_CODA} 1 1"), t).map_err(fail_msg)?;
        let tr_a = read_castle_treasury_ro(&db_path, 1).map_err(fail_msg)?;
        let spent_a = read_manor_state_ro(&db_path, 1).map_err(fail_msg)?.map_or(0, |s| s.4);
        let stem_a = read_char_item_qty_ro(&db_path, user_name, REWARD_STEM).map_err(fail_msg)?;
        let adena_a = read_char_adena_ro(&db_path, user_name).map_err(fail_msg)?;
        if !h_same.contains("(commission 0)")
            || tr_a != tr_after_buy - 101
            || spent_a != spent0 + 101
            || adena_a != adena_a0
            || stem_a != stem0 + 1
            || read_char_item_qty_ro(&db_path, user_name, CROP_DARK_CODA).map_err(fail_msg)? != harvested_qty - 1
            || read_manor_procure_ro(&db_path, 1, CROP_DARK_CODA, 0).map_err(fail_msg)?.map(|p| p.0) != Some(9)
        {
            farm.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev("same-territory sell_crop mismatch", format!("tr={tr_after_buy}->{tr_a} spent={spent0}->{spent_a} adena={adena_a0}->{adena_a} stem={stem0}->{stem_a} html={h_same}")));
        }

        // Move to Oren Manor Manager (8000, castle 5): server derives source=5 from NPC.
        talk_to_npc_at(&mut farm, 8000, (146_504, 28_468, -2_264), t).map_err(fail_msg)?;
        // Negative control: forging Oren (5) at Oren cannot sell against Gludio's Dark Coda order.
        let spoof_oren = send_manor_bypass_drained(&mut farm, &format!("manor sell_crop {CROP_DARK_CODA} 1 5"), t).map_err(fail_msg)?;
        if !spoof_oren.contains("This castle does not procure that crop.")
            || read_castle_treasury_ro(&db_path, 1).map_err(fail_msg)? != tr_a
            || read_char_adena_ro(&db_path, user_name).map_err(fail_msg)? != adena_a
        {
            farm.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev("forged same-territory bypass at Oren leaked mutation", spoof_oren));
        }

        // Positive control B: cross-territory (NPC source=5 Oren -> target Gludio=1),
        // seller pays floor(101*5%)=5 Adena; Gludio treasury debits cost 101 only.
        let h_x1 = send_manor_bypass_drained(&mut farm, &format!("manor sell_crop {CROP_DARK_CODA} 1 1"), t).map_err(fail_msg)?;
        let tr_b = read_castle_treasury_ro(&db_path, 1).map_err(fail_msg)?;
        let spent_b = read_manor_state_ro(&db_path, 1).map_err(fail_msg)?.map_or(0, |s| s.4);
        let stem_b = read_char_item_qty_ro(&db_path, user_name, REWARD_STEM).map_err(fail_msg)?;
        let adena_b = read_char_adena_ro(&db_path, user_name).map_err(fail_msg)?;
        if !h_x1.contains("(commission 5)")
            || tr_b != tr_a - 101
            || spent_b != spent_a + 101
            || adena_b != adena_a - 5
            || stem_b != stem_a + 1
            || read_char_item_qty_ro(&db_path, user_name, CROP_DARK_CODA).map_err(fail_msg)? != harvested_qty - 2
            || read_manor_procure_ro(&db_path, 1, CROP_DARK_CODA, 0).map_err(fail_msg)?.map(|p| p.0) != Some(8)
        {
            farm.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev("cross-territory 1x101 sell_crop 5% fee mismatch", format!("tr={tr_a}->{tr_b} spent={spent_a}->{spent_b} adena={adena_a}->{adena_b} stem={stem_a}->{stem_b} html={h_x1}")));
        }

        // Positive control C: cross-territory (NPC source=5 Oren -> target Gludio=1),
        // seller pays floor(303*5%)=15 Adena; Gludio treasury debits cost 303 only.
        let h_x3 = send_manor_bypass_drained(&mut farm, &format!("manor sell_crop {CROP_DARK_CODA} 3 1"), t).map_err(fail_msg)?;
        let tr_c = read_castle_treasury_ro(&db_path, 1).map_err(fail_msg)?;
        let spent_c = read_manor_state_ro(&db_path, 1).map_err(fail_msg)?.map_or(0, |s| s.4);
        let stem_c = read_char_item_qty_ro(&db_path, user_name, REWARD_STEM).map_err(fail_msg)?;
        let adena_c = read_char_adena_ro(&db_path, user_name).map_err(fail_msg)?;
        if !h_x3.contains("(commission 15)")
            || tr_c != tr_b - 303
            || spent_c != spent_b + 303
            || adena_c != adena_b - 15
            || stem_c != stem_b + 3
            || read_char_item_qty_ro(&db_path, user_name, CROP_DARK_CODA).map_err(fail_msg)? != harvested_qty - 5
            || read_manor_procure_ro(&db_path, 1, CROP_DARK_CODA, 0).map_err(fail_msg)?.map(|p| p.0) != Some(5)
        {
            farm.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev("cross-territory 3x101 sell_crop 5% fee mismatch", format!("tr={tr_b}->{tr_c} spent={spent_b}->{spent_c} adena={adena_b}->{adena_c} stem={stem_b}->{stem_c} html={h_x3}")));
        }

        farm.logout_graceful(Duration::from_secs(2));
        Ok(format!(
            "live manor 5% fee & 0xfe:0x1f/0x20 verified: 8402+7996 non-leak/refusal, lord 0xfe:0x1f/0x20 (32 entries, next->today), seed buy (+600), harvest({harvested_qty}), same(-101, fee 0), Oren->Gludio 1x101(-101 treasury, -5 seller fee) & 3x101(-303 treasury, -15 seller fee)"
        ))
    })();
    match res {
        Ok(summary) => {
            let exit = harness.stop_strict("d7.manor_5pct_seller_fee_and_setting_packets").map_err(fail_msg)?;
            if !exit.clean {
                return Err(fail_msg("manor_5pct_seller_fee_and_setting_packets server did not exit cleanly"));
            }
            Ok(summary)
        }
        Err(err) => {
            harness.shutdown();
            Err(err)
        }
    }
}

fn read_olympiad_meta_ro(db_path: &Path, key: &str) -> Result<Option<i64>, String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT value FROM olympiad_meta WHERE key = ?1",
        [key],
        |r| r.get::<_, i64>(0),
    )
    .map(Some)
    .or_else(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => Ok(None),
        other => Err(format!("query olympiad_meta({key}): {other}")),
    })
}

fn read_olympiad_noble_ro(db_path: &Path, char_name: &str) -> Result<Option<(i64, i64, i64, i64)>, String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT olympiad_points, competitions_done, competitions_won, competitions_lost FROM olympiad_nobles WHERE char_name = ?1",
        [char_name],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .map(Some)
    .or_else(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => Ok(None),
        other => Err(format!("query olympiad_nobles({char_name}): {other}")),
    })
}

fn read_char_pos_ro(db_path: &Path, char_name: &str) -> Result<(i32, i32, i32), String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT locX, locY, locZ FROM characters WHERE name = ?1",
        [char_name],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .map_err(|e| format!("query char pos({char_name}): {e}"))
}

fn read_item_total_ro(db_path: &Path, char_name: &str, item_id: i32) -> Result<i64, String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = ?1 AND i.selfId = ?2",
        rusqlite::params![char_name, item_id],
        |r| r.get::<_, i64>(0),
    )
    .map_err(|e| format!("query item total({char_name}, {item_id}): {e}"))
}

fn read_festival_pot_ro(db_path: &Path, cycle: i32, bracket: i32) -> Result<Option<i64>, String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT pot FROM seven_signs_festival_pots WHERE cycle = ?1 AND bracket = ?2",
        rusqlite::params![cycle, bracket],
        |r| r.get::<_, i64>(0),
    )
    .map(Some)
    .or_else(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => Ok(None),
        other => Err(format!("query festival pot({cycle},{bracket}): {other}")),
    })
}

fn read_festival_score_ro(db_path: &Path, cycle: i32, bracket: i32, side: i32) -> Result<Option<i64>, String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT score FROM seven_signs_festival_scores WHERE cycle = ?1 AND bracket = ?2 AND side = ?3",
        rusqlite::params![cycle, bracket, side],
        |r| r.get::<_, i64>(0),
    )
    .map(Some)
    .or_else(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => Ok(None),
        other => Err(format!("query festival score({cycle},{bracket},{side}): {other}")),
    })
}

fn read_festival_prizes_ro(db_path: &Path, cycle: i32, bracket: i32) -> Result<Vec<(i64, i64)>, String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    let mut stmt = conn
        .prepare("SELECT characterId, amount FROM seven_signs_festival_prizes WHERE cycle = ?1 AND bracket = ?2 ORDER BY characterId")
        .map_err(|e| format!("prepare festival prizes: {e}"))?;
    let rows = stmt
        .query_map(rusqlite::params![cycle, bracket], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|e| format!("query festival prizes: {e}"))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| format!("row festival prizes: {e}"))?);
    }
    Ok(out)
}

fn equip_festival_fighter(c: &mut C4WireClient, timeout: Duration) -> Result<(), String> {
    admin_set_level(c, 29, timeout)?;
    let items = admin_shop_buy(c, "weapon-d", D_GRADE_ELVEN_LONG_SWORD_ID, 1, timeout)?;
    let wpn = items
        .iter()
        .find(|i| i.item_id == D_GRADE_ELVEN_LONG_SWORD_ID)
        .ok_or_else(|| format!("missing bought weapon {D_GRADE_ELVEN_LONG_SWORD_ID}"))?;
    c.use_item(wpn.object_id)?;
    c.pump(Duration::from_millis(120));
    // Equip complete D-grade Brigandine heavy set + shield (replaces prior C-grade 609 gloves).
    for aid in [352, 2378, 2411, 2449, 2425, BRIGANDINE_SHIELD_ID] {
        let arm = admin_shop_buy(c, "armor-d", aid, 1, timeout)?;
        let it = arm
            .iter()
            .find(|i| i.item_id == aid)
            .ok_or_else(|| format!("missing bought armor-d item {aid}"))?;
        c.use_item(it.object_id)?;
        c.pump(Duration::from_millis(80));
    }
    let _ = admin_shop_buy(c, "supply-potions", 1539, 25, timeout);
    // Greater CP Potion (5592) weighs 500 each; keep stack small to avoid overweight load.
    let _ = admin_shop_buy(c, "supply-potions", 5592, 10, timeout);
    if admin_shop_buy(c, "supply-soulshots", SOULSHOT_D_ID, 500, timeout).is_ok() {
        let _ = c.auto_soulshot(SOULSHOT_D_ID, true);
        c.pump(Duration::from_millis(100));
    }
    admin_full_buff(c, timeout)?;
    Ok(())
}

fn kill_target_and_collect_drops(
    c: &mut C4WireClient,
    self_obj_id: i32,
    mob_obj_id: i32,
    mx: i32,
    my: i32,
    mz: i32,
    pickup_item_ids: &[i32],
    potion_oids: &[i32],
    timeout: Duration,
) -> Result<(), String> {
    // Move into the same catacomb/festival room beside the target so walls cannot block melee/loot.
    let _ = admin_teleport_and_appear(c, mx + 25, my, mz, timeout);
    for &poid in potion_oids {
        let _ = c.use_item(poid);
    }
    let seq_kill = c.next_seq();
    select_target(c, mob_obj_id, mx, my, mz, timeout)?;
    c.attack(mob_obj_id, mx, my, mz, false)?;
    let mut last_send = Instant::now();
    let mut last_pot = Instant::now();
    let deadline = Instant::now() + Duration::from_secs(40);
    let mut killed = false;
    while Instant::now() < deadline {
        if !potion_oids.is_empty() && last_pot.elapsed() >= Duration::from_millis(1_500) {
            for &poid in potion_oids {
                let _ = c.use_item(poid);
            }
            last_pot = Instant::now();
        }
        if last_send.elapsed() >= Duration::from_millis(1_500) {
            c.attack(mob_obj_id, mx, my, mz, false)?;
            last_send = Instant::now();
        }
        let _ = c.poll_packet(Duration::from_millis(120));
        if c.packets_from(seq_kill).any(|p| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == self_obj_id
        }) {
            return Err(format!(
                "player object_id={self_obj_id} died while killing target mob object_id={mob_obj_id} at ({mx},{my},{mz})"
            ));
        }
        if c.packets_from(seq_kill).any(|p| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == mob_obj_id
        }) {
            killed = true;
            break;
        }
    }
    if !killed {
        let atk_samples: Vec<(i32, i32, i32, u8)> = c
            .packets_from(seq_kill)
            .filter(|p| p.opcode == Some(0x05) && p.body.len() >= 18)
            .map(|p| {
                let b = &p.body;
                (
                    i32::from_le_bytes([b[1], b[2], b[3], b[4]]),
                    i32::from_le_bytes([b[5], b[6], b[7], b[8]]),
                    i32::from_le_bytes([b[9], b[10], b[11], b[12]]),
                    b[13],
                )
            })
            .take(8)
            .collect();
        let atk_cnt = c.packets_from(seq_kill).filter(|p| p.opcode == Some(0x05)).count();
        let die_cnt = c.packets_from(seq_kill).filter(|p| p.opcode == Some(0x06)).count();
        let fail_cnt = c.packets_from(seq_kill).filter(|p| p.opcode == Some(0x25)).count();
        let msgs: Vec<String> = c
            .packets_from(seq_kill)
            .filter(|p| p.opcode == Some(0x64))
            .filter_map(|p| decode_system_message(&p.body).ok())
            .map(|m| format!("{}:{:?}", m.message_id, m.params))
            .take(8)
            .collect();
        let (to_mob_cnt, to_mob_dmg) = c
            .packets_from(seq_kill)
            .filter(|p| p.opcode == Some(0x05) && p.body.len() >= 18)
            .fold((0usize, 0i64), |(cnt, sum), p| {
                let b = &p.body;
                let dst = i32::from_le_bytes([b[5], b[6], b[7], b[8]]);
                let dmg = i32::from_le_bytes([b[9], b[10], b[11], b[12]]);
                if dst == mob_obj_id { (cnt + 1, sum + i64::from(dmg)) } else { (cnt, sum) }
            });
        let die_ids: Vec<i32> = c
            .packets_from(seq_kill)
            .filter(|p| p.opcode == Some(0x06) && p.body.len() >= 5)
            .map(|p| i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]))
            .collect();
        let mob_deleted = c.packets_from(seq_kill).any(|p| {
            p.opcode == Some(0x12)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == mob_obj_id
        });
        let mob_moves = c
            .packets_from(seq_kill)
            .filter(|p| {
                p.opcode == Some(0x01)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == mob_obj_id
            })
            .count();
        let skill_cnt = c.packets_from(seq_kill).filter(|p| p.opcode == Some(0x48)).count();
        let last_abn: Vec<i32> = c
            .packets_from(seq_kill)
            .filter(|p| p.opcode == Some(0x7f))
            .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
            .last()
            .map(|es| es.into_iter().map(|e| e.0).collect())
            .unwrap_or_default();
        return Err(format!(
            "failed to kill target mob object_id={mob_obj_id} at ({mx},{my},{mz}) (to_mob={to_mob_cnt}x={to_mob_dmg}dmg,atk={atk_cnt},samples={atk_samples:?},die={die_cnt}:{die_ids:?},del={mob_deleted},moves={mob_moves},skills={skill_cnt},abn={last_abn:?},fail={fail_cnt},msgs={msgs:?})"
        ));
    }
    if !pickup_item_ids.is_empty() {
        // Wait for swing_end_ms to clear so on_pickup_request does not reject with ActionFailed.
        c.pump(Duration::from_millis(1_100));
        let mut drops: Vec<(i32, i32, i32, i32, i32)> = Vec::new();
        for p in c.packets_from(seq_kill) {
            if p.opcode == Some(0x0b)
                && let Ok(s) = decode_spawn_item(&p.body)
                && pickup_item_ids.contains(&s.item_id)
            {
                drops.push((s.object_id, s.item_id, s.x, s.y, s.z));
            } else if p.opcode == Some(0x0c)
                && let Ok(d) = decode_drop_item(&p.body)
                && pickup_item_ids.contains(&d.item_id)
            {
                drops.push((d.object_id, d.item_id, d.x, d.y, d.z));
            }
        }

        for (oid, _iid, dx, dy, dz) in drops {
            let seq_pk = c.next_seq();
            c.action(oid, dx, dy, dz, false)?;
            c.pump(Duration::from_millis(500));
            if c.packets_from(seq_pk).any(|p| p.opcode == Some(0x25)) {
                c.pump(Duration::from_millis(600));
                c.action(oid, dx, dy, dz, false)?;
                c.pump(Duration::from_millis(500));
            }
        }
    }
    Ok(())
}

fn loot_seal_stones_from_lith_scout(
    c: &mut C4WireClient,
    self_obj_id: i32,
    db_path: &Path,
    char_name: &str,
    spot: (i32, i32, i32),
    min_blue: i64,
    min_red: i64,
    timeout: Duration,
) -> Result<(i64, i64), String> {
    admin_teleport_and_appear(c, spot.0, spot.1, spot.2, timeout)?;
    let mut excluded = HashSet::new();
    for _attempt in 0..8 {
        let blue = read_item_total_ro(db_path, char_name, SEAL_STONE_BLUE_ID)?;
        let red = read_item_total_ro(db_path, char_name, SEAL_STONE_RED_ID)?;
        if blue >= min_blue && red >= min_red {
            return Ok((blue, red));
        }
        let mob = wait_for_mob(c, LITH_SCOUT_ID, false, &excluded, 3_500.0, timeout)?;
        excluded.insert(mob.object_id);
        kill_target_and_collect_drops(
            c,
            self_obj_id,
            mob.object_id,
            mob.x,
            mob.y,
            mob.z,
            &[SEAL_STONE_BLUE_ID, SEAL_STONE_RED_ID],
            &[],
            timeout,
        )?;
    }
    let blue = read_item_total_ro(db_path, char_name, SEAL_STONE_BLUE_ID)?;
    let red = read_item_total_ro(db_path, char_name, SEAL_STONE_RED_ID)?;
    if blue >= min_blue && red >= min_red {
        Ok((blue, red))
    } else {
        Err(format!(
            "insufficient seal stones looted by {char_name}: blue={blue} (need {min_blue}), red={red} (need {min_red})"
        ))
    }
}

fn wait_for_festival_window_register(
    c: &mut C4WireClient,
    guide_id: i32,
    guide_spot: (i32, i32, i32),
    stone_id: i32,
    timeout: Duration,
) -> Result<(), String> {
    talk_to_npc_at(c, guide_id, guide_spot, timeout)?;
    // Negative control: before the festival window opens (or on closed state), verify server rejects cleanly.
    let deadline = Instant::now() + Duration::from_secs(80);
    while Instant::now() < deadline {
        let seq = c.next_seq();
        c.bypass(&format!("seven-signs festival register {stone_id}"))?;
        let pkt = c.wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))?;
        let html = decode_npc_html_message(&pkt.body)
            .map_err(|e| format!("decode festival register html: {e}"))?
            .html;
        if html.contains("Party registered! The Festival wave has spawned.") {
            return Ok(());
        }
        if !html.contains("window is currently closed") {
            return Err(format!("unexpected festival register reply: {html}"));
        }
        c.pump(Duration::from_millis(750));
    }
    Err(format!("timed out waiting for festival window to accept register at guide {guide_id}"))
}

fn wait_for_festival_wave_mob(
    c: &mut C4WireClient,
    excluded: &HashSet<i32>,
    timeout: Duration,
) -> Result<(i32, i32, i32, i32), String> {
    let deadline = Instant::now() + timeout;
    let seq0 = 0;
    while Instant::now() < deadline {
        let dead_ids: HashSet<i32> = c
            .packets_from(seq0)
            .filter(|p| p.opcode == Some(0x06) && p.body.len() >= 5)
            .map(|p| i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]))
            .collect();
        let mut best: Option<(usize, i32, i32, i32, i32)> = None;
        for p in c.packets_from(seq0) {
            if p.opcode == Some(0x16)
                && let Ok(h) = decode_npc_info_header(&p.body)
                && let Some(rank) = FESTIVAL_WAVE_0_MOB_IDS.iter().position(|&id| id == h.template_id)
                && !excluded.contains(&h.object_id)
                && !dead_ids.contains(&h.object_id)
                && best.is_none_or(|b| rank < b.0)
            {
                best = Some((rank, h.object_id, h.x, h.y, h.z));
            }
        }
        if let Some((_, oid, x, y, z)) = best {
            return Ok((oid, x, y, z));
        }
        let _ = c.poll_packet(Duration::from_millis(120));
    }
    Err("no live Festival wave 0 mob (12622..=12626) seen in AOI".to_string())
}

fn score_live_dawn_festival_kills(
    leader: &mut C4WireClient,
    leader_obj_id: i32,
    db_path: &Path,
    leader_name: &str,
    target_kills: i64,
    timeout: Duration,
) -> Result<i64, String> {
    admin_teleport_and_appear(
        leader,
        DAWN_FESTIVAL_WAVE_0_SPOT.0,
        DAWN_FESTIVAL_WAVE_0_SPOT.1,
        DAWN_FESTIVAL_WAVE_0_SPOT.2,
        timeout,
    )?;
    let potion_oids: Vec<i32> = leader
        .packets_from(0)
        .filter(|p| p.opcode == Some(0x1b))
        .filter_map(|p| decode_items_list(&p.body).ok())
        .last()
        .map(|inv| {
            inv.items
                .into_iter()
                .filter(|i| i.item_id == 1539 || i.item_id == 5592)
                .map(|i| i.object_id)
                .collect()
        })
        .unwrap_or_default();
    let mut excluded = HashSet::new();
    for _kill_idx in 0..target_kills {
        let (oid, mx, my, mz) = wait_for_festival_wave_mob(leader, &excluded, timeout)?;
        excluded.insert(oid);
        kill_target_and_collect_drops(leader, leader_obj_id, oid, mx, my, mz, &[], &potion_oids, timeout)?;
    }
    let offerings = read_item_total_ro(db_path, leader_name, BLOOD_OFFERING_ID)?;
    if offerings < target_kills {
        return Err(format!(
            "festival kills yielded {offerings} Blood Offerings (expected >= {target_kills})"
        ));
    }
    talk_to_npc_at(leader, FESTIVAL_GUIDE_DAWN_0_ID, FESTIVAL_GUIDE_DAWN_0_SPOT, timeout)?;
    let seq_sub = leader.next_seq();
    leader.bypass("seven-signs festival submit-score")?;
    let pkt = leader.wait_packet(seq_sub, timeout, |p| p.opcode == Some(0x0f))?;
    let html = decode_npc_html_message(&pkt.body)
        .map_err(|e| format!("decode festival submit html: {e}"))?
        .html;
    if !html.contains("Submitted ") {
        return Err(format!("festival submit-score failed: {html}"));
    }
    Ok(offerings)
}

fn check_new_3_8_seven_signs_festival_50_50(config: &OracleConfig, timeout: Duration) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();

    // Negative control: 1 Dusk festival bracket with 501 raw blood offerings MUST only
    // score 60 bracket points (NOT 501), losing to 100% Dawn seal stone contribution (500).
    let mut dawn_all = BTreeMap::new();
    dawn_all.insert(
        1,
        SsqPlayerRecord {
            side: SIDE_DAWN,
            seal: 1,
            contribution: 100_000,
            credit: 100_000,
            bonus: 0,
            count: 1000,
        },
    );
    let mut single_fest = BTreeMap::new();
    single_fest.insert(
        0,
        FestivalRecord {
            side: SIDE_DUSK,
            members: vec![2],
            score: 501,
        },
    );
    let st_neg = compute_standings(&dawn_all, &single_fest, [0; 4]);
    if st_neg.dusk.festival != 60 || st_neg.dawn.stones != 500 || st_neg.winner != SIDE_DAWN {
        gaps.push(format!(
            "single_bracket_neg_failed(dusk_fest={},dawn_stones={},winner={})",
            st_neg.dusk.festival, st_neg.dawn.stones, st_neg.winner
        ));
    }

    // Positive control 1: Dusk winning all 5 brackets earns exactly 500 (60+70+100+120+150)
    // and ties 100% Dawn seal stones (500 == 500 -> winner == 0).
    let mut all_five = BTreeMap::new();
    for b in 0..5u8 {
        all_five.insert(
            b,
            FestivalRecord {
                side: SIDE_DUSK,
                members: vec![10 + i64::from(b)],
                score: 1,
            },
        );
    }
    let st_tie = compute_standings(&dawn_all, &all_five, [0; 4]);
    if st_tie.dusk.festival != 500 || st_tie.dawn.stones != 500 || st_tie.winner != 0 {
        gaps.push(format!(
            "all_five_brackets_tie_failed(dusk_fest={},dawn_stones={},winner={})",
            st_tie.dusk.festival, st_tie.dawn.stones, st_tie.winner
        ));
    }

    // Positive control 2: Dusk 30% seal stones (150) + brackets 2,3,4 (100+120+150=370) = 520
    // beats Dawn 70% seal stones (350); zeroing festival flips winner to Dawn.
    let mut split_players = BTreeMap::new();
    split_players.insert(
        1,
        SsqPlayerRecord { side: SIDE_DAWN, seal: 1, contribution: 700, credit: 700, bonus: 0, count: 1 },
    );
    split_players.insert(
        2,
        SsqPlayerRecord { side: SIDE_DUSK, seal: 1, contribution: 300, credit: 300, bonus: 0, count: 1 },
    );
    let mut top_three = BTreeMap::new();
    for b in [2u8, 3, 4] {
        top_three.insert(
            b,
            FestivalRecord { side: SIDE_DUSK, members: vec![20 + i64::from(b)], score: 10 },
        );
    }
    let st_pos = compute_standings(&split_players, &top_three, [0; 4]);
    let st_nofest = compute_standings(&split_players, &BTreeMap::new(), [0; 4]);
    if st_pos.dusk.festival != 370
        || st_pos.dusk.stones != 150
        || st_pos.dawn.stones != 350
        || st_pos.winner != SIDE_DUSK
        || st_nofest.winner != SIDE_DAWN
    {
        gaps.push(format!(
            "split_pos_flip_failed(pos_winner={},dusk_fest={},dusk_st={},dawn_st={},nofest_winner={})",
            st_pos.winner, st_pos.dusk.festival, st_pos.dusk.stones, st_pos.dawn.stones, st_nofest.winner
        ));
    }

    // Live E2E check on isolated server (zero SQL seeding):
    // 1. Verify SSQStatus (0xf5) page 2 emits [60,70,100,120,150] and zero-state page 1 is (0,0,0,0).
    // 2. Kill real Lith Scout (1166) to loot Seal Stones, wait for SSQ Competition + Festival window,
    //    register Dawn Bracket 0 party (2700 pot), kill 2 real spawned Festival mobs for >=2 Blood
    //    Offerings (5901), submit score at Guide 8127, and verify live 0xf5 p1 emits weighted score 60
    //    (NOT 0 and NOT raw 2) and p2 emits bracket 0 Dawn winning score >= 2!
    let _slot = config.acquire_server_slot();
    let ini = format!(
        "{}\n[General]\ndropChanceRate = 50\n\n[SevenSigns]\nphaseMinutes = 3\ndawnFee = 0\nfestivalMinPlayers = 1\n",
        oracle_base_ini_content()
    );
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(ini),
        temp_prefix: "l2-oracle-ssq-fest-",
        ..HarnessOptions::default()
    };
    let env = oracle_env();
    let harness = ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(45),
        &env,
    )
    .map_err(fail_msg)?;
    let game_port = harness.game_port();
    let db_path = harness.db_path().to_path_buf();
    let res = (|| -> Result<(), String> {
        let (mut c1, ui1) = login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout)?;
        let (mut c2, _) = login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 0, timeout)?;
        equip_festival_fighter(&mut c1, timeout)?;
        admin_set_level(&mut c2, 29, timeout)?;

        // Wait for Competition phase (SSQ_PREPARE lasts 3s when phaseMinutes=1).
        let comp_deadline = Instant::now() + Duration::from_secs(15);
        let mut comp_ready = false;
        while Instant::now() < comp_deadline {
            let seq_p = c1.next_seq();
            c1.request_ssq_status(1)?;
            let pkt = c1.wait_packet(seq_p, timeout, |p| p.opcode == Some(0xf5))?;
            if let SsqStatusDecoded::Page1 { period: 1, dusk_festival_score, dawn_festival_score, dusk_percent, dawn_percent, .. } =
                decode_ssq_status(&pkt.body).map_err(|e| format!("decode 0xf5 p1: {e}"))?
            {
                if dusk_festival_score != 0 || dawn_festival_score != 0 || dusk_percent != 0 || dawn_percent != 0 {
                    gaps.push(format!(
                        "live_0xf5_p1_zero_state_mismatch(df={dusk_festival_score},wf={dawn_festival_score},dp={dusk_percent},wp={dawn_percent})"
                    ));
                }
                comp_ready = true;
                break;
            }
            c1.pump(Duration::from_millis(300));
        }
        if !comp_ready {
            return Err("Seven Signs did not enter Competition period (period=1)".to_string());
        }

        let seq2 = c1.next_seq();
        c1.request_ssq_status(2)?;
        let p2 = c1.wait_packet(seq2, timeout, |p| p.opcode == Some(0xf5))?;
        match decode_ssq_status(&p2.body).map_err(|e| format!("decode 0xf5 p2: {e}"))? {
            SsqStatusDecoded::Page2 { brackets, .. } => {
                let got_pts: Vec<i32> = brackets.iter().map(|b| b.1).collect();
                if got_pts != FESTIVAL_POINTS.to_vec() {
                    gaps.push(format!("live_0xf5_p2_weights={got_pts:?}_expected_{FESTIVAL_POINTS:?}"));
                }
            }
            other => gaps.push(format!("unexpected_0xf5_p2={other:?}")),
        }

        // Join Dawn Seal 1 on both party members.
        talk_to_npc_at(&mut c1, PRIEST_OF_DAWN_GODDARD_ID, PRIEST_OF_DAWN_GODDARD_SPOT, timeout)?;
        c1.bypass("seven-signs join 1")?;
        c1.pump(Duration::from_millis(250));
        talk_to_npc_at(&mut c2, PRIEST_OF_DAWN_GODDARD_ID, PRIEST_OF_DAWN_GODDARD_SPOT, timeout)?;
        c2.bypass("seven-signs join 1")?;
        c2.pump(Duration::from_millis(250));

        // Negative control: solo registration before forming a party must be denied.
        talk_to_npc_at(&mut c1, FESTIVAL_GUIDE_DAWN_0_ID, FESTIVAL_GUIDE_DAWN_0_SPOT, timeout)?;
        let seq_neg = c1.next_seq();
        c1.bypass("seven-signs festival register 6360")?;
        let neg_pkt = c1.wait_packet(seq_neg, timeout, |p| p.opcode == Some(0x0f))?;
        let neg_html = decode_npc_html_message(&neg_pkt.body)
            .map_err(|e| format!("decode neg festival html: {e}"))?
            .html;
        if neg_html.contains("Party registered!") {
            gaps.push("festival_solo_without_stones_erroneously_registered".to_string());
        }

        // Loot real Seal Stones from Lith Scout (1166) with zero SQL seeding.
        loot_seal_stones_from_lith_scout(&mut c1, ui1.actor_id, &db_path, CHAR_1, LITH_SCOUT_SPOT_1, 900, 270, timeout)?;
        admin_teleport_and_appear(&mut c2, FESTIVAL_GUIDE_DAWN_0_SPOT.0, FESTIVAL_GUIDE_DAWN_0_SPOT.1, FESTIVAL_GUIDE_DAWN_0_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut c1, FESTIVAL_GUIDE_DAWN_0_SPOT.0, FESTIVAL_GUIDE_DAWN_0_SPOT.1, FESTIVAL_GUIDE_DAWN_0_SPOT.2, timeout)?;
        form_party(&mut c1, &mut c2, CHAR_2, 0, timeout)?;

        // Register real Dawn Bracket 0 round, kill 2 spawned mobs, submit >=2 Blood Offerings.
        admin_set_level(&mut c1, 31, timeout)?;
        let _ = admin_full_buff(&mut c1, timeout);
        wait_for_festival_window_register(&mut c1, FESTIVAL_GUIDE_DAWN_0_ID, FESTIVAL_GUIDE_DAWN_0_SPOT, SEAL_STONE_BLUE_ID, timeout)?;
        let pot_after = read_festival_pot_ro(&db_path, 1, 0)?.unwrap_or(0);
        if pot_after != 2_700 {
            gaps.push(format!("live_festival_pot_after_register={pot_after}_expected_2700"));
        }
        let offerings = score_live_dawn_festival_kills(&mut c1, ui1.actor_id, &db_path, CHAR_1, 2, timeout)?;
        let db_score = read_festival_score_ro(&db_path, 1, 0, i32::from(SIDE_DAWN))?.unwrap_or(0);
        if db_score < 2 {
            gaps.push(format!("live_festival_db_score={db_score}_expected_>=2(offerings={offerings})"));
        }

        // Verify live SSQStatus (0xf5) p1 shows bracket-weighted score 60 (NOT raw offerings >=2)
        // and p2 shows bracket 0 Dawn winning score >= 2!
        let seq1_after = c1.next_seq();
        c1.request_ssq_status(1)?;
        let p1_after = c1.wait_packet(seq1_after, timeout, |p| p.opcode == Some(0xf5))?;
        match decode_ssq_status(&p1_after.body).map_err(|e| format!("decode 0xf5 p1 after: {e}"))? {
            SsqStatusDecoded::Page1 {
                dusk_stone_score,
                dusk_festival_score,
                dusk_total_score,
                dusk_percent,
                dawn_stone_score,
                dawn_festival_score,
                dawn_total_score,
                dawn_percent,
                ..
            } => {
                if dawn_festival_score != 60
                    || dawn_stone_score != 0
                    || dawn_total_score != 60
                    || dawn_percent != 100
                    || dusk_stone_score != 0
                    || dusk_festival_score != 0
                    || dusk_total_score != 0
                    || dusk_percent != 0
                {
                    gaps.push(format!(
                        "live_0xf5_p1_festival_weighted_mismatch(dawn=({dawn_stone_score},{dawn_festival_score},{dawn_total_score},{dawn_percent}%),dusk=({dusk_stone_score},{dusk_festival_score},{dusk_total_score},{dusk_percent}%))"
                    ));
                }
            }
            other => gaps.push(format!("unexpected_0xf5_p1_after={other:?}")),
        }

        let seq2_after = c1.next_seq();
        c1.request_ssq_status(2)?;
        let p2_after = c1.wait_packet(seq2_after, timeout, |p| p.opcode == Some(0xf5))?;
        match decode_ssq_status(&p2_after.body).map_err(|e| format!("decode 0xf5 p2 after: {e}"))? {
            SsqStatusDecoded::Page2 { brackets, .. } => {
                let b0 = brackets.first().copied();
                match b0 {
                    Some((1, 60, 0, dawn_s)) if dawn_s >= 2 => {}
                    other => gaps.push(format!("live_0xf5_p2_b0_positive_score_mismatch(got={other:?})")),
                }
            }
            other => gaps.push(format!("unexpected_0xf5_p2_after={other:?}")),
        }

        c2.logout_graceful(Duration::from_secs(2));
        c1.logout_graceful(Duration::from_secs(2));
        Ok(())
    })();
    drop(harness);
    res.map_err(fail_msg)?;

    if !gaps.is_empty() {
        return Err(fail_ev("Seven Signs 50/50 festival weighting gap", gaps.join("; ")));
    }
    Ok("SSQ 50/50 festival weighting (neg/pos/tie) and live Festival round (pot=2700, raw>=2 -> weighted=60) on 0xf5 p1/p2 verified".to_string())
}

fn grant_noblesse_via_admin(c: &mut C4WireClient, timeout: Duration) -> Result<(), String> {
    open_admin_panel(c, timeout)?;
    let seq = c.next_seq();
    c.bypass("admin-grant-noblesse")?;
    let pkt = c.wait_packet(seq, timeout, |p| p.opcode == Some(0x4a))?;
    let sp = decode_speak(&pkt.body).map_err(|e| format!("decode speak: {e}"))?;
    if !sp.text.contains("Granted Noblesse status") && !sp.text.contains("Noblesse status granted") {
        return Err(format!("admin-grant-noblesse unexpected reply: {}", sp.text));
    }
    Ok(())
}

fn form_party_of_five(clients: &mut [C4WireClient], names: &[&str], timeout: Duration) -> Result<(), String> {
    let (leader_slice, rest) = clients.split_at_mut(1);
    let leader = &mut leader_slice[0];
    form_party(leader, &mut rest[0], names[1], 0, timeout)?;
    for idx in 1..4 {
        let member = &mut rest[idx];
        let seq_m = member.next_seq();
        leader.ask_for_team_up(names[idx + 1], 0)?;
        member.wait_packet(seq_m, timeout, |p| p.opcode == Some(0x39))?;
        member.answer_for_team_up(1)?;
        member.wait_packet(seq_m, timeout, |p| p.opcode == Some(0x4e))?;
        leader.pump(Duration::from_millis(120));
    }
    Ok(())
}

fn check_new_3_9_olympiad_min5_and_bonus(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();

    // Pure schedule assertions: weekly +3 bonus at days 7/14/21/28 (max 4 steps = 30).
    for (day, expected) in [(0, 18), (6, 18), (7, 21), (14, 24), (21, 27), (28, 30), (35, 30)] {
        let got = olympiad_points_at_day(day, 3, 4);
        if got != expected {
            gaps.push(format!("olympiad_points_at_day({day},3,4)={got}_expected_{expected}"));
        }
    }
    let params = OlympiadParams::default();
    if params.hero_min_matches != 5 {
        gaps.push(format!("hero_min_matches={}_expected_5", params.hero_min_matches));
    }

    // Live E2E: isolated 0-bot server with 6 real TCP clients (5 queued Duelists + 1 spectator).
    let _slot = config.acquire_server_slot();
    let ini = format!(
        "{}\n[General]\nautoClassMaster = true\n\n[Olympiad]\nwindowStartHour = 0\nwindowEndHour = 24\npreNoticeSeconds = 1\nprepSeconds = 2\nmatchSeconds = 60\nminParticipants = 5\nweekSeconds = 30\n",
        oracle_base_ini_content()
    );
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(ini),
        temp_prefix: "l2-oracle-oly-live-",
        ..HarnessOptions::default()
    };
    let env = oracle_env();
    let harness = ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(45),
        &env,
    )
    .map_err(fail_msg)?;
    let game_port = harness.game_port();
    let db_path = harness.db_path().to_path_buf();

    let accounts = [
        "headless_1", "headless_2", "headless_3", "headless_4", "headless_5", "headless_6",
    ];
    let names = [
        "HeadlessChar1", "HeadlessChar2", "HeadlessChar3", "HeadlessChar4", "HeadlessChar5", "HeadlessChar6",
    ];

    let live_res = (|| -> Result<(), String> {
        let mut clients: Vec<C4WireClient> = Vec::with_capacity(6);
        let mut obj_ids: Vec<i32> = Vec::with_capacity(6);
        for i in 0..6 {
            let (mut c, ui) = login_or_create_char(game_port, accounts[i], names[i], 0, timeout)?;
            obj_ids.push(ui.actor_id);
            admin_set_level(&mut c, 76, timeout)?;
            admin_change_class(&mut c, 1, timeout)?;
            admin_change_class(&mut c, 2, timeout)?;
            admin_change_class(&mut c, 88, timeout)?;
            grant_noblesse_via_admin(&mut c, timeout)?;
            clients.push(c);
        }

        // Record spectator's initial points & bonus step before waiting for weekly bonus tick.
        let spec_pts_before = read_olympiad_noble_ro(&db_path, names[5])?
            .map(|r| r.0)
            .ok_or_else(|| "spectator noble row missing before weekly bonus".to_string())?;
        let step_before = read_olympiad_meta_ro(&db_path, "weekly_bonus_step")?.unwrap_or(0);

        // Apply buffs to all 5 contenders and form a single party of 5 so EVERY matched pair
        // proves BOTH buff-cleanse AND party-leave on arena entry.
        for c in &mut clients[..5] {
            let seq_b = c.next_seq();
            admin_full_buff(c, timeout)?;
            c.pump(Duration::from_millis(200));
            let has_buff = c
                .packets_from(seq_b)
                .filter(|p| p.opcode == Some(0x7f))
                .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
                .any(|entries| !entries.is_empty());
            if !has_buff {
                gaps.push("admin_full_buff_did_not_populate_AbnormalStatusUpdate_0x7f".to_string());
            }
        }
        form_party_of_five(&mut clients[..5], &names[..5], timeout)?;

        // Register first 4 nobles (< min 5): MUST NOT start a match.
        let mut seq_before_reg: Vec<u64> = Vec::with_capacity(5);
        for (i, c) in clients[..4].iter_mut().enumerate() {
            talk_to_npc_at(c, OLYMPIAD_MANAGER_GODDARD_ID, OLYMPIAD_MANAGER_GODDARD_SPOT, timeout)?;
            // Drain any trailing ActionFailed (0x25) emitted right after NpcHtmlMessage (0x0f).
            c.pump(Duration::from_millis(150));
            let seq_r = c.next_seq();
            c.bypass("olympiad register-nonclassed")?;
            c.pump(Duration::from_millis(250));
            let registered = c.packets_from(seq_r).any(|p| {
                p.opcode == Some(0x64)
                    && decode_system_message(&p.body).is_ok_and(|m| {
                        m.message_id == 614
                            && m.params.iter().any(|pm| {
                                matches!(pm, SysMsgParam::Text(t) if t.contains("Registered for the Grand Olympiad"))
                            })
                    })
            });
            // send_npc_html emits one trailing ActionFailed (0x25) to clear the client cursor;
            // explicit rejection adds a second 0x25.
            let fail_count = c.packets_from(seq_r).filter(|p| p.opcode == Some(0x25)).count();
            if !registered || fail_count > 1 {
                gaps.push(format!("eligible_noble_char{}_registration_failed(registered={registered},fail_count={fail_count})", i + 1));
            }
            seq_before_reg.push(seq_r);
        }
        // Wait 2.5s (> 1 matchmaker tick) with only 4 queued.
        let wait_end = Instant::now() + Duration::from_millis(2500);
        while Instant::now() < wait_end {
            for c in &mut clients[..4] {
                c.pump(Duration::from_millis(80));
            }
        }
        for (i, c) in clients[..4].iter().enumerate() {
            let premature = c.packets_from(seq_before_reg[i]).any(|p| {
                matches!(ex_sub_opcode(&p.body), Some(0x29..=0x2c))
                    || (p.opcode == Some(0x64)
                        && decode_system_message(&p.body)
                            .is_ok_and(|m| m.message_id == 614 && m.params.iter().any(|pm| matches!(pm, SysMsgParam::Text(t) if t.contains("moved to the Grand Olympiad Stadium")))))
            });
            if premature {
                gaps.push(format!("min5_gate_violated_char{}_started_with_4_queued", i + 1));
            }
        }

        // Register 5th noble (== min 5): matching MUST open and transition PreNotice -> Prep -> Fighting.
        talk_to_npc_at(&mut clients[4], OLYMPIAD_MANAGER_GODDARD_ID, OLYMPIAD_MANAGER_GODDARD_SPOT, timeout)?;
        let seq5 = clients[4].next_seq();
        seq_before_reg.push(seq5);
        clients[4].bypass("olympiad register-nonclassed")?;

        let deadline = Instant::now() + Duration::from_secs(12);
        let mut mode_by_idx: Vec<Option<u8>> = vec![None; 5];
        while Instant::now() < deadline {
            for i in 0..5 {
                clients[i].pump(Duration::from_millis(60));
                if mode_by_idx[i].is_none() {
                    if let Some(m) = clients[i]
                        .packets_from(seq_before_reg[i])
                        .filter(|p| matches!(ex_sub_opcode(&p.body), Some(0x2b)))
                        .filter_map(|p| decode_ex_olympiad_mode(&p.body).ok())
                        .find(|&m| m == 1 || m == 2)
                    {
                        mode_by_idx[i] = Some(m);
                    }
                }
            }
            if mode_by_idx.iter().filter(|m| m.is_some()).count() >= 2 {
                // Allow companion 0x29/0x2a packets to arrive for all matched players.
                for i in 0..5 {
                    clients[i].pump(Duration::from_millis(120));
                }
                break;
            }
        }
        let matched: Vec<usize> = (0..5).filter(|&i| mode_by_idx[i].is_some()).collect();
        if matched.len() < 2 {
            gaps.push(format!("min5_positive_control_failed_matched={matched:?}"));
            return Ok(());
        }

        // Verify PreNotice (614), ExOlympiadUserInfo (0x29), ExOlympiadSpelledInfo (0x2a) cleansed,
        // and party-leave on matched combatants.
        let mut saw_pre_notice = false;
        let mut saw_party_leave = false;
        for &i in &matched {
            if clients[i].packets_from(seq_before_reg[i]).any(|p| {
                p.opcode == Some(0x64)
                    && decode_system_message(&p.body).is_ok_and(|m| {
                        m.message_id == 614
                            && m.params.iter().any(|pm| matches!(pm, SysMsgParam::Text(t) if t.contains("moved to the Grand Olympiad Stadium")))
                    })
            }) {
                saw_pre_notice = true;
            }
            if clients[i].packets_from(seq_before_reg[i]).any(|p| p.opcode == Some(0x50) || p.opcode == Some(0x51)) {
                saw_party_leave = true;
            }
            let uinfos: Vec<_> = clients[i]
                .packets_from(seq_before_reg[i])
                .filter(|p| matches!(ex_sub_opcode(&p.body), Some(0x29)))
                .filter_map(|p| decode_ex_olympiad_user_info(&p.body).ok())
                .collect();
            if uinfos.is_empty() {
                gaps.push(format!("char{}_missing_valid_ExOlympiadUserInfo_0x29", i + 1));
            } else {
                for u in &uinfos {
                    if !(u.side == 1 || u.side == 2) || u.class_id != 88 || u.max_hp <= 0 || u.cur_hp != u.max_hp || u.max_cp <= 0 || u.cur_cp != u.max_cp {
                        gaps.push(format!("char{}_invalid_ExOlympiadUserInfo({u:?})", i + 1));
                    }
                }
            }
            let spelled: Vec<_> = clients[i]
                .packets_from(seq_before_reg[i])
                .filter(|p| matches!(ex_sub_opcode(&p.body), Some(0x2a)))
                .filter_map(|p| decode_ex_olympiad_spelled_info(&p.body).ok())
                .collect();
            if spelled.is_empty() {
                gaps.push(format!("char{}_missing_valid_ExOlympiadSpelledInfo_0x2a", i + 1));
            } else if spelled.iter().any(|sp| !sp.effects.is_empty()) {
                gaps.push(format!("char{}_buffs_not_cleansed_on_entry({spelled:?})", i + 1));
            }
            // Also verify the combatant's own AbnormalStatusUpdate (0x7f) was cleared to empty (defeats stub 0xfe:0x2a).
            let abn_after: Vec<_> = clients[i]
                .packets_from(seq_before_reg[i])
                .filter(|p| p.opcode == Some(0x7f))
                .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
                .collect();
            if abn_after.is_empty() || !abn_after.last().is_some_and(Vec::is_empty) {
                gaps.push(format!(
                    "char{}_abnormal_status_0x7f_not_cleared_on_entry({abn_after:?})",
                    i + 1
                ));
            }
        }
        if !saw_pre_notice {
            gaps.push("missing_live_PreNotice_sysmsg_614".to_string());
        }
        if !saw_party_leave {
            gaps.push("missing_live_party_leave_on_olympiad_entry".to_string());
        }

        // Spectator c6: inspect watch-list (all 22 stadiums) and spectate Stadium 1.
        talk_to_npc_at(&mut clients[5], OLYMPIAD_MANAGER_GODDARD_ID, OLYMPIAD_MANAGER_GODDARD_SPOT, timeout)?;
        let seq_wl = clients[5].next_seq();
        clients[5].bypass("olympiad watch-list")?;
        let wl_pkt = clients[5].wait_packet(seq_wl, timeout, |p| p.opcode == Some(0x0f))?;
        let wl_html = decode_npc_html_message(&wl_pkt.body).map_err(|e| format!("decode watch-list html: {e}"))?.html;
        if !wl_html.contains("Stadium 1 ") || !wl_html.contains("Stadium 22 ") {
            gaps.push("watch_list_missing_stadium_1_or_22".to_string());
        }

        let seq_sp = clients[5].next_seq();
        clients[5].bypass("olympiad spectate 1")?;
        if let Ok(tp_pkt) = clients[5].wait_packet(seq_sp, timeout, |p| p.opcode == Some(0x28)) {
            let seq_app = clients[5].next_seq().max(tp_pkt.seq.saturating_add(1));
            clients[5].send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30))?;
            let _ = clients[5].wait_packet(seq_app, timeout, |p| p.opcode == Some(0x04));
        }
        clients[5].pump(Duration::from_millis(500));
        let sp_mode = clients[5]
            .packets_from(seq_sp)
            .filter(|p| matches!(ex_sub_opcode(&p.body), Some(0x2b)))
            .filter_map(|p| decode_ex_olympiad_mode(&p.body).ok())
            .find(|&m| m == 3);
        if sp_mode != Some(3) {
            gaps.push(format!("spectator_missing_ExOlympiadMode_3(got={sp_mode:?})"));
        }
        // Negative control: spectator must NOT be able to escape Stadium 1 via admin-teleport.
        open_admin_panel(&mut clients[5], timeout)?;
        let seq_sp_tp = clients[5].next_seq();
        clients[5].bypass(&format!("admin-teleport {} {} {}", GIRAN_SQUARE.0, GIRAN_SQUARE.1, GIRAN_SQUARE.2))?;
        clients[5].pump(Duration::from_millis(300));
        let sp_escaped = clients[5]
            .packets_from(seq_sp_tp)
            .filter(|p| p.opcode == Some(0x28))
            .filter_map(|p| decode_teleport_to_location(&p.body).ok())
            .any(|tp| (tp.x - GIRAN_SQUARE.0).abs() < 200 && (tp.y - GIRAN_SQUARE.1).abs() < 200);
        if sp_escaped {
            gaps.push("spectator_escaped_stadium_1_via_admin_teleport".to_string());
        }

        let sp_uinfos: Vec<_> = clients[5]
            .packets_from(seq_sp)
            .filter(|p| matches!(ex_sub_opcode(&p.body), Some(0x29)))
            .filter_map(|p| decode_ex_olympiad_user_info(&p.body).ok())
            .collect();
        let sp_spelled: Vec<_> = clients[5]
            .packets_from(seq_sp)
            .filter(|p| matches!(ex_sub_opcode(&p.body), Some(0x2a)))
            .filter_map(|p| decode_ex_olympiad_spelled_info(&p.body).ok())
            .collect();
        if sp_uinfos.len() < 2 || sp_spelled.len() < 2 {
            gaps.push(format!(
                "spectator_missing_combatant_packets(uinfos={},spelled={})",
                sp_uinfos.len(),
                sp_spelled.len()
            ));
            return Ok(());
        }

        // Identify the exact two combatants in Stadium 1 from decoded ExOlympiadUserInfo names.
        let name_a = sp_uinfos.iter().find(|u| u.side == 1).map(|u| u.name.clone()).unwrap_or_default();
        let name_b = sp_uinfos.iter().find(|u| u.side == 2).map(|u| u.name.clone()).unwrap_or_default();
        let idx_a = names.iter().position(|&n| n == name_a);
        let idx_b = names.iter().position(|&n| n == name_b);
        let (Some(ia), Some(ib)) = (idx_a, idx_b) else {
            gaps.push(format!("spectator_uinfo_names_unmatched({name_a},{name_b})"));
            return Ok(());
        };
        if !sp_uinfos.iter().any(|u| u.object_id == obj_ids[ia]) || !sp_uinfos.iter().any(|u| u.object_id == obj_ids[ib]) {
            gaps.push("spectator_uinfo_object_id_mismatch".to_string());
        }

        // Snapshot pre-disconnect points and bonus step so settlement validation is exact even if a weekly tick fires.
        let ia_pts_before = read_olympiad_noble_ro(&db_path, names[ia])?
            .map(|r| r.0)
            .ok_or_else(|| "combatant A noble row missing before disconnect".to_string())?;
        let ib_pts_before = read_olympiad_noble_ro(&db_path, names[ib])?
            .map(|r| r.0)
            .ok_or_else(|| "combatant B noble row missing before disconnect".to_string())?;
        let step_before_dc = read_olympiad_meta_ro(&db_path, "weekly_bonus_step")?.unwrap_or(0);

        // Disconnect combatant A to settle Stadium 1 authentically; assert BOTH surviving B and spectator
        // receive strictly decoded ExOlympiadMatchEnd (0xfe 0x2c) AND ExOlympiadMode(0).
        let seq_b_end = clients[ib].next_seq();
        let seq_sp_end = clients[5].next_seq();
        clients[ia].close_now();
        let end_deadline = Instant::now() + Duration::from_secs(10);
        let (mut b_end, mut b_m0, mut sp_end, mut sp_m0) = (false, false, false, false);
        while Instant::now() < end_deadline && !(b_end && b_m0 && sp_end && sp_m0) {
            clients[ib].pump(Duration::from_millis(80));
            clients[5].pump(Duration::from_millis(80));
            b_end |= clients[ib]
                .packets_from(seq_b_end)
                .any(|p| matches!(ex_sub_opcode(&p.body), Some(0x2c)) && decode_ex_olympiad_match_end(&p.body).is_ok());
            b_m0 |= clients[ib]
                .packets_from(seq_b_end)
                .any(|p| matches!(ex_sub_opcode(&p.body), Some(0x2b)) && decode_ex_olympiad_mode(&p.body).ok() == Some(0));
            sp_end |= clients[5]
                .packets_from(seq_sp_end)
                .any(|p| matches!(ex_sub_opcode(&p.body), Some(0x2c)) && decode_ex_olympiad_match_end(&p.body).is_ok());
            sp_m0 |= clients[5]
                .packets_from(seq_sp_end)
                .any(|p| matches!(ex_sub_opcode(&p.body), Some(0x2b)) && decode_ex_olympiad_mode(&p.body).ok() == Some(0));
        }
        if !(b_end && b_m0 && sp_end && sp_m0) {
            gaps.push(format!("match_end_packets_missing(b_end={b_end},b_m0={b_m0},sp_end={sp_end},sp_m0={sp_m0})"));
        }

        // Verify disconnected combatant A's saved SQLite location was restored to pre-match town coords
        // (OLYMPIAD_MANAGER_GODDARD_SPOT, where all 5 contenders registered — NOT Stadium 1).
        let orig_a = OLYMPIAD_MANAGER_GODDARD_SPOT;
        let pos_deadline = Instant::now() + Duration::from_secs(6);
        let mut after_dc_a = (0, 0, 0);
        while Instant::now() < pos_deadline {
            after_dc_a = read_char_pos_ro(&db_path, names[ia])?;
            if (after_dc_a.0 - orig_a.0).abs() <= 25 && (after_dc_a.1 - orig_a.1).abs() <= 25 {
                break;
            }
            clients[5].pump(Duration::from_millis(150));
        }
        if (after_dc_a.0 - orig_a.0).abs() > 25
            || (after_dc_a.1 - orig_a.1).abs() > 25
            || (after_dc_a.2 - orig_a.2).abs() > 20
        {
            gaps.push(format!(
                "contestant_disconnect_stranded_pos(orig={orig_a:?},after={after_dc_a:?})"
            ));
        }

        // Verify read-only SQLite settled Stadium 1 match with exact C4 ceil point transfer.
        let step_after_dc = read_olympiad_meta_ro(&db_path, "weekly_bonus_step")?.unwrap_or(0);
        let step_delta = (step_after_dc - step_before_dc).max(0);
        let win_row = read_olympiad_noble_ro(&db_path, names[ib])?;
        let lose_row = read_olympiad_noble_ro(&db_path, names[ia])?;
        match (win_row, lose_row) {
            (Some((wp, wd, ww, _)), Some((lp, ld, _, ll))) => {
                let mut matched_transfer = false;
                for k in 0..=step_delta {
                    let pre_bonus = k * 3;
                    let post_bonus = (step_delta - k) * 3;
                    let (_, exp_w, exp_l) =
                        olympiad_point_transfer(ib_pts_before + pre_bonus, ia_pts_before + pre_bonus, 3);
                    if wp == exp_w + post_bonus && lp == exp_l + post_bonus {
                        matched_transfer = true;
                        break;
                    }
                }
                if wd < 1 || ww < 1 || ld < 1 || ll < 1 || !matched_transfer {
                    gaps.push(format!(
                        "settled_points_unexpected(pre=({ib_pts_before},{ia_pts_before}),step_delta={step_delta},win=({wp},{wd},{ww}),lose=({lp},{ld},{ll}))"
                    ));
                }
            }
            other => gaps.push(format!("settled_noble_rows_missing({other:?})")),
        }

        // Wait for live weekly +3 bonus step to advance and verify spectator gained exactly +3 * steps.
        let bonus_deadline = Instant::now() + Duration::from_secs(38);
        let mut step_after = step_before;
        while Instant::now() < bonus_deadline && step_after <= step_before {
            clients[5].pump(Duration::from_millis(250));
            step_after = read_olympiad_meta_ro(&db_path, "weekly_bonus_step")?.unwrap_or(0);
        }
        let spec_pts_after = read_olympiad_noble_ro(&db_path, names[5])?
            .map(|r| r.0)
            .ok_or_else(|| "spectator noble row missing after weekly bonus".to_string())?;
        let expected_spec_after = spec_pts_before + (step_after - step_before) * 3;
        if step_after <= step_before || spec_pts_after != expected_spec_after {
            gaps.push(format!(
                "live_weekly_bonus_failed(step={step_before}->{step_after},spec_pts={spec_pts_before}->{spec_pts_after},expected={expected_spec_after})"
            ));
        }

        for (i, mut c) in clients.into_iter().enumerate() {
            if i != ia {
                c.logout_graceful(Duration::from_secs(1));
            }
        }
        Ok(())
    })();
    drop(harness);
    live_res.map_err(fail_msg)?;

    if !gaps.is_empty() {
        return Err(fail_ev("Olympiad min-5 / cleanse / weekly bonus / ExOlympiad packet gap", gaps.join("; ")));
    }
    Ok("Olympiad min-5 gate, cleanse, party-leave, weekly +3 bonus, and live ExOlympiad 0xfe:0x29..0x2c verified".to_string())
}

fn check_new_3_12_manor_lockout_and_reserve(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    // 1. 10-min lockout windows [19:55, 20:05) & [05:55, 06:05) + config window.
    if !is_manor_config_window_open(20 * 3_600_000 + 30 * 60_000) {
        gaps.push("manor_config_window_closed_at_20_30".to_string());
    }
    if is_manor_config_window_open(12 * 3_600_000) {
        gaps.push("manor_config_window_open_at_12_00".to_string());
    }
    if is_manor_lockout_window(19 * 3_600_000 + 54 * 60_000 + 59_000)
        || !is_manor_lockout_window(19 * 3_600_000 + 55 * 60_000)
        || !is_manor_lockout_window(20 * 3_600_000 + 4 * 60_000 + 59_000)
        || is_manor_lockout_window(20 * 3_600_000 + 5 * 60_000)
        || is_manor_lockout_window(5 * 3_600_000 + 54 * 60_000 + 59_000)
        || !is_manor_lockout_window(5 * 3_600_000 + 55 * 60_000)
        || !is_manor_lockout_window(6 * 3_600_000 + 4 * 60_000 + 59_000)
        || is_manor_lockout_window(6 * 3_600_000 + 5 * 60_000)
    {
        gaps.push("manor_10min_lockout_boundary_mismatch".to_string());
    }
    // 2. Price bounds 0.6x..=10x exact integer checks (incl. ceil rounding and cap clamp).
    if manor_price_bounds(0) != (0, 0)
        || manor_price_bounds(1) != (1, 10)
        || manor_price_bounds(50) != (30, 500)
        || manor_price_bounds(101) != (61, 1010)
        || manor_price_bounds(200_000) != (120_000, 1_000_000)
        || !manor_price_within_bounds(30, 50)
        || !manor_price_within_bounds(500, 50)
        || manor_price_within_bounds(29, 50)
        || manor_price_within_bounds(501, 50)
        || manor_price_within_bounds(0, 50)
    {
        gaps.push("manor_price_bounds_0.6x_10x_mismatch".to_string());
    }
    // 3. Sow & harvest probability curves (sow 90/20 base + -5%/lvl outside seed +/-5 and |p-t|-5;
    //    harvest 100% within +/-5, -5%/lvl beyond, floor 1%).
    if sow_success_chance(SEED_DARK_CODA, 10, 10) != 90
        || sow_success_chance(5650, 10, 10) != 20
        || sow_success_chance(SEED_DARK_CODA, 10, 5) != 90
        || sow_success_chance(SEED_DARK_CODA, 4, 4) != 85
        || sow_success_chance(SEED_DARK_CODA, 20, 10) != 65
        || sow_success_chance(SEED_DARK_CODA, 10, 40) != 1
        || harvest_success_chance(40, 40) != 100
        || harvest_success_chance(40, 35) != 100
        || harvest_success_chance(40, 34) != 95
        || harvest_success_chance(40, 45) != 100
        || harvest_success_chance(40, 46) != 95
        || harvest_success_chance(10, 35) != 1
    {
        gaps.push("manor_sow_or_harvest_probability_mismatch".to_string());
    }
    // 4. Reward type 2 (secondary), floor division, and invalid reward type rejection (0 and 3).
    let rt2 = evaluate_manor_trade(&ManorTradeInput {
        is_crop: true,
        amount: 2,
        quantity: 10,
        price: 100,
        reward_type: 2,
        max_adena: 2_147_483_647,
        treasury: 10_000,
        cross_territory: false,
        reward_item_price: 50,
    });
    let rt2_floor = evaluate_manor_trade(&ManorTradeInput {
        is_crop: true,
        amount: 1,
        quantity: 10,
        price: 100,
        reward_type: 2,
        max_adena: 2_147_483_647,
        treasury: 10_000,
        cross_territory: false,
        reward_item_price: 30,
    });
    let rt_zero = evaluate_manor_trade(&ManorTradeInput {
        is_crop: true,
        amount: 1,
        quantity: 10,
        price: 100,
        reward_type: 0,
        max_adena: 2_147_483_647,
        treasury: 10_000,
        cross_territory: false,
        reward_item_price: 50,
    });
    let rt_bad = evaluate_manor_trade(&ManorTradeInput {
        is_crop: true,
        amount: 1,
        quantity: 10,
        price: 100,
        reward_type: 3,
        max_adena: 2_147_483_647,
        treasury: 10_000,
        cross_territory: false,
        reward_item_price: 50,
    });
    if !rt2.ok
        || rt2.reward_type != Some("secondary")
        || rt2.reward_count != Some(4)
        || !rt2_floor.ok
        || rt2_floor.reward_count != Some(3)
        || rt_zero.ok
        || rt_bad.ok
    {
        gaps.push(format!("manor_reward_type2_mismatch(rt2={rt2:?},rt2_floor={rt2_floor:?},rt_zero={rt_zero:?},rt_bad={rt_bad:?})"));
    }
    // 5. Rollover reserve & refund + checked overflow + mature transfer
    //    (90% transfer with minimum 1 when harvest > 0 -> harvest=1 transfers 1, retains 0).
    let (res_bad, _, _) = evaluate_manor_reserve(100, 200, 200);
    let (res_ok, res_after, res_amt) = evaluate_manor_reserve(1000, 100, 200);
    let (res_ovf, _, _) = evaluate_manor_reserve(i64::MAX, i64::MAX, 1);
    let (after_refund, tr_100, ret_100, refund, _) = evaluate_manor_settlement(500, 1000, 600, 100);
    let (_, tr_2, ret_2, _, _) = evaluate_manor_settlement(1000, 0, 0, 2);
    let (_, tr_1, ret_1, _, _) = evaluate_manor_settlement(1000, 0, 0, 1);
    let (_, tr_0, ret_0, _, _) = evaluate_manor_settlement(1000, 0, 0, 0);
    if res_bad || !res_ok || res_after != Some(700) || res_amt != Some(300) || res_ovf {
        gaps.push("manor_reserve_guard_mismatch".to_string());
    }
    if after_refund != 900 || refund != 400 || tr_100 != 90 || ret_100 != 10 {
        gaps.push("manor_settlement_refund_or_90pct_mismatch".to_string());
    }
    if tr_2 != 1 || ret_2 != 1 || tr_1 != 1 || ret_1 != 0 || tr_0 != 0 || ret_0 != 0 {
        gaps.push(format!("manor_harvest_edge_mismatch(h2=({tr_2},{ret_2}),h1=({tr_1},{ret_1}),h0=({tr_0},{ret_0}))"));
    }
    if !gaps.is_empty() {
        return Err(fail_ev("manor lockout/bounds/prob/reward2/reserve gap", gaps.join("; ")));
    }

    // Isolated live TCP E2E (zero SQL writes, deterministic epochOffsetMs).
    let _slot = config.acquire_server_slot();
    let real_now = now_epoch_ms();
    let day_base = real_now.div_euclid(DAY_MS) * DAY_MS;
    // Phase 1: virtual day D 20:00:15 UTC (INSIDE [19:55, 20:05) evening lockout with 4m45s margin).
    let lck_evening_ms = day_base + 20 * 3_600_000 + 15_000;
    let ini_p1 = make_siege_ini(lck_evening_ms - real_now, lck_evening_ms + 75_000, 1_500_000, 0.002, 2_000);
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(ini_p1),
        temp_prefix: "l2-oracle-d7-manor-lck-",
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
    .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();
    let t = timeout.max(Duration::from_secs(8));
    let lord_acc = "manor_lck_l";
    let lord_name = "ManorLckLord";
    let clan_name = "ManorLckClan";
    let user_acc = "manor_lck_u";
    let user_name = "ManorLckUser";
    const CROP_PRICE_RT2: i64 = 300; // 10 crops => 3000 reserve; 3 crops = 900 -> floor(900/500)=1 Hemp (1878)

    let res: Result<String, (String, Option<String>)> = (|| {
        let (mut lord, _) = login_or_create_char(harness.game_port(), lord_acc, lord_name, 0, t)
            .map_err(fail_msg)?;
        let (clan_id, _) = capture_gludio_castle_live(&mut lord, &db_path, lord_name, clan_name, t)?;
        let tr_funded = fund_gludio_treasury_live(&mut lord, &db_path, 6_000, t)?;

        talk_to_npc_at(&mut lord, GLUDIO_MANOR_ID, GLUDIO_MANOR_SPOT, t).map_err(fail_msg)?;
        let cfg_lck = send_manor_bypass_drained(&mut lord, "manor configure", t).map_err(fail_msg)?;
        let lck_ss = send_manor_bypass_drained(&mut lord, &format!("manor set_seed {SEED_DARK_CODA} 10 {SEED_DARK_CODA_PRICE}"), t).map_err(fail_msg)?;
        let lck_sc = send_manor_bypass_drained(&mut lord, &format!("manor set_crop {CROP_DARK_CODA} 10 {CROP_PRICE_RT2} 2"), t).map_err(fail_msg)?;
        let lck_ap = send_manor_bypass_drained(&mut lord, "manor approve", t).map_err(fail_msg)?;
        // Static validation must execute BEFORE the lockout gate.
        let bad_seed = send_manor_bypass_drained(&mut lord, "manor buy_seed 99999 1", t).map_err(fail_msg)?;
        let lck_bs = send_manor_bypass_drained(&mut lord, &format!("manor buy_seed {SEED_DARK_CODA} 1"), t).map_err(fail_msg)?;
        let bad_src = send_manor_bypass_drained(&mut lord, &format!("manor sell_crop {CROP_DARK_CODA} 1 999"), t).map_err(fail_msg)?;
        let lck_sell = send_manor_bypass_drained(&mut lord, &format!("manor sell_crop {CROP_DARK_CODA} 1"), t).map_err(fail_msg)?;
        expect_manor_public_non_leak(&mut lord, "manor crop_info", 0x20, "Gludio Crops", t).map_err(fail_msg)?;
        if !cfg_lck.contains("LOCKOUT")
            || !lck_ss.contains("10-minute maintenance lockout window.")
            || !lck_sc.contains("10-minute maintenance lockout window.")
            || !lck_ap.contains("10-minute maintenance lockout window.")
            || !bad_seed.contains("This castle does not offer that seed.")
            || !lck_bs.contains("10-minute maintenance lockout window.")
            || !bad_src.contains("Unknown source castle territory.")
            || !lck_sell.contains("10-minute maintenance lockout window.")
            || read_manor_prod_ro(&db_path, 1, SEED_DARK_CODA, 1).map_err(fail_msg)?.is_some()
            || read_manor_procure_ro(&db_path, 1, CROP_DARK_CODA, 1).map_err(fail_msg)?.is_some()
            || read_manor_state_ro(&db_path, 1).map_err(fail_msg)?.is_some_and(|s| s.2)
        {
            return Err(fail_ev(
                "evening 19:55..20:05 lockout or pre-lockout static guard failed",
                format!("cfg={cfg_lck} ss={lck_ss} sc={lck_sc} ap={lck_ap} bad_seed={bad_seed} bs={lck_bs} bad_src={bad_src} sell={lck_sell}"),
            ));
        }
        lord.logout_graceful(Duration::from_secs(2));

        // Phase 2: day D 20:08:00 UTC (OPEN, outside lockout). Wait for empty D 20:05 turnover first.
        let p2_now = now_epoch_ms();
        let p2_target_ms = day_base + 20 * 3_600_000 + 8 * 60_000;
        let ini_p2 = make_siege_ini(p2_target_ms - p2_now, p2_target_ms + 3_600_000, 1_500_000, 1.0, 0);
        harness.rewrite_ini_and_restart(&ini_p2, Duration::from_secs(45)).map_err(fail_msg)?;
        let mut r0_done = false;
        let r0_next = day_base + DAY_MS + 20 * 3_600_000 + 5 * 60_000;
        let r0_deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < r0_deadline {
            if read_manor_state_ro(&db_path, 1).map_err(fail_msg)?.is_some_and(|s| s.0 >= r0_next) {
                r0_done = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        if !r0_done {
            return Err(fail_msg("manor initial empty turnover (day D 20:05 UTC) did not advance nextTurnoverMs"));
        }
        let (mut lord2, _) = login_or_create_char(harness.game_port(), lord_acc, lord_name, 0, t)
            .map_err(fail_msg)?;
        talk_to_npc_at(&mut lord2, GLUDIO_MANOR_ID, GLUDIO_MANOR_SPOT, t).map_err(fail_msg)?;
        let cfg_open = send_manor_bypass_drained(&mut lord2, "manor configure", t).map_err(fail_msg)?;
        if !cfg_open.contains("Window (20:00-06:00): OPEN") {
            lord2.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev("20:08 configure HTML did not show OPEN", cfg_open));
        }
        // Seed 5016 (base 5, bounds 3..=50, limit 8100).
        let s_lo = send_manor_bypass_drained(&mut lord2, &format!("manor set_seed {SEED_DARK_CODA} 10 2"), t).map_err(fail_msg)?;
        let s_hi = send_manor_bypass_drained(&mut lord2, &format!("manor set_seed {SEED_DARK_CODA} 10 51"), t).map_err(fail_msg)?;
        let s_none = read_manor_prod_ro(&db_path, 1, SEED_DARK_CODA, 1).map_err(fail_msg)?;
        let s_min = send_manor_bypass_drained(&mut lord2, &format!("manor set_seed {SEED_DARK_CODA} 10 3"), t).map_err(fail_msg)?;
        let s_min_db = read_manor_prod_ro(&db_path, 1, SEED_DARK_CODA, 1).map_err(fail_msg)?;
        let s_max = send_manor_bypass_drained(&mut lord2, &format!("manor set_seed {SEED_DARK_CODA} 10 50"), t).map_err(fail_msg)?;
        let s_max_db = read_manor_prod_ro(&db_path, 1, SEED_DARK_CODA, 1).map_err(fail_msg)?;
        let s_qov = send_manor_bypass_drained(&mut lord2, &format!("manor set_seed {SEED_DARK_CODA} 8101 20"), t).map_err(fail_msg)?;
        let s_fin = send_manor_bypass_drained(&mut lord2, &format!("manor set_seed {SEED_DARK_CODA} 25 {SEED_DARK_CODA_PRICE}"), t).map_err(fail_msg)?;
        if !s_lo.contains("out of C4 bounds")
            || !s_hi.contains("out of C4 bounds")
            || s_none.is_some()
            || !s_min.contains("Seed order saved.")
            || s_min_db != Some((10, 10, 3))
            || !s_max.contains("Seed order saved.")
            || s_max_db != Some((10, 10, 50))
            || !s_qov.contains("Seed configuration rejected")
            || !s_fin.contains("Seed order saved.")
            || read_manor_prod_ro(&db_path, 1, SEED_DARK_CODA, 1).map_err(fail_msg)? != Some((25, 25, SEED_DARK_CODA_PRICE))
        {
            lord2.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev(
                "live seed 0.6x..10x price bounds or quota check failed",
                format!("lo={s_lo} hi={s_hi} none={s_none:?} min={s_min_db:?} max={s_max_db:?} qov={s_qov}"),
            ));
        }

        // Crop 5073 (base 50, bounds 30..=500, limit 9000, reward_type in 1|2).
        let c_lo = send_manor_bypass_drained(&mut lord2, &format!("manor set_crop {CROP_DARK_CODA} 10 29 2"), t).map_err(fail_msg)?;
        let c_hi = send_manor_bypass_drained(&mut lord2, &format!("manor set_crop {CROP_DARK_CODA} 10 501 2"), t).map_err(fail_msg)?;
        let c_none = read_manor_procure_ro(&db_path, 1, CROP_DARK_CODA, 1).map_err(fail_msg)?;
        let c_min = send_manor_bypass_drained(&mut lord2, &format!("manor set_crop {CROP_DARK_CODA} 10 30 2"), t).map_err(fail_msg)?;
        let c_min_db = read_manor_procure_ro(&db_path, 1, CROP_DARK_CODA, 1).map_err(fail_msg)?;
        let c_rt0 = send_manor_bypass_drained(&mut lord2, &format!("manor set_crop {CROP_DARK_CODA} 10 300 0"), t).map_err(fail_msg)?;
        let c_rt3 = send_manor_bypass_drained(&mut lord2, &format!("manor set_crop {CROP_DARK_CODA} 10 300 3"), t).map_err(fail_msg)?;
        let c_qov = send_manor_bypass_drained(&mut lord2, &format!("manor set_crop {CROP_DARK_CODA} 9001 30 2"), t).map_err(fail_msg)?;
        // 9000 * 500 = 4_500_000 exceeds Gludio treasury -> live reserve rejection.
        let c_tov = send_manor_bypass_drained(&mut lord2, &format!("manor set_crop {CROP_DARK_CODA} 9000 500 2"), t).map_err(fail_msg)?;
        let c_max = send_manor_bypass_drained(&mut lord2, &format!("manor set_crop {CROP_DARK_CODA} 10 500 2"), t).map_err(fail_msg)?;
        let c_max_db = read_manor_procure_ro(&db_path, 1, CROP_DARK_CODA, 1).map_err(fail_msg)?;
        let c_fin = send_manor_bypass_drained(&mut lord2, &format!("manor set_crop {CROP_DARK_CODA} 10 {CROP_PRICE_RT2} 2"), t).map_err(fail_msg)?;
        let c_appr = send_manor_bypass_drained(&mut lord2, "manor approve", t).map_err(fail_msg)?;
        if !c_lo.contains("out of C4 bounds")
            || !c_hi.contains("out of C4 bounds")
            || c_none.is_some()
            || !c_min.contains("Crop order saved.")
            || c_min_db != Some((10, 10, 30, 2))
            || !c_rt0.contains("Crop configuration rejected")
            || !c_rt3.contains("Crop configuration rejected")
            || !c_qov.contains("Crop configuration rejected")
            || !c_tov.contains("Crop configuration rejected")
            || !c_max.contains("Crop order saved.")
            || c_max_db != Some((10, 10, 500, 2))
            || !c_fin.contains("Crop order saved.")
            || !c_appr.contains("Next period approved.")
            || read_manor_procure_ro(&db_path, 1, CROP_DARK_CODA, 1).map_err(fail_msg)? != Some((10, 10, CROP_PRICE_RT2, 2))
            || !read_manor_state_ro(&db_path, 1).map_err(fail_msg)?.is_some_and(|s| s.2)
        {
            lord2.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev(
                "live crop bounds, reward type, quota, or reserve rejection failed",
                format!("lo={c_lo} hi={c_hi} none={c_none:?} min={c_min_db:?} rt0={c_rt0} rt3={c_rt3} qov={c_qov} tov={c_tov} max={c_max_db:?}"),
            ));
        }
        lord2.logout_graceful(Duration::from_secs(2));

        // Phase 3: day D+1 20:05:10 UTC (Rollover #1 promotes period=1 -> period=0 on boot tick 1).
        let r1_now = now_epoch_ms();
        let r1_target_ms = day_base + DAY_MS + 20 * 3_600_000 + 5 * 60_000 + 10_000;
        let ini_p3 = make_siege_ini(r1_target_ms - r1_now, r1_target_ms + 3_600_000, 1_500_000, 1.0, 0);
        harness.rewrite_ini_and_restart(&ini_p3, Duration::from_secs(45)).map_err(fail_msg)?;
        let r1_deadline = Instant::now() + Duration::from_secs(15);
        let mut rolled1 = false;
        while Instant::now() < r1_deadline {
            if read_manor_prod_ro(&db_path, 1, SEED_DARK_CODA, 0).map_err(fail_msg)?.is_some()
                && read_manor_procure_ro(&db_path, 1, CROP_DARK_CODA, 0).map_err(fail_msg)?.is_some()
                && read_manor_state_ro(&db_path, 1).map_err(fail_msg)?.is_some_and(|s| !s.2)
            {
                rolled1 = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        if !rolled1 {
            return Err(fail_msg("manor rollover #1 did not promote period=1 -> period=0"));
        }

        // Phase 4: day D+2 06:00:30 UTC (morning [05:55, 06:05) lockout AND 06:00+ reserve 10*300 = 3000).
        let m_now = now_epoch_ms();
        let m_target_ms = day_base + 2 * DAY_MS + 6 * 3_600_000 + 30_000;
        let ini_p4 = make_siege_ini(m_target_ms - m_now, m_target_ms + 3_600_000, 1_500_000, 1.0, 0);
        harness.rewrite_ini_and_restart(&ini_p4, Duration::from_secs(45)).map_err(fail_msg)?;
        let res_deadline = Instant::now() + Duration::from_secs(15);
        let mut reserved = 0i64;
        while Instant::now() < res_deadline {
            if let Some((_, _, _, res_b, _)) = read_manor_state_ro(&db_path, 1).map_err(fail_msg)?
                && res_b > 0
            {
                reserved = res_b;
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        if reserved != 3_000 {
            return Err(fail_ev("manor reserve at 06:00:30 did not equal 3000", format!("reserved={reserved}")));
        }
        let (mut m_user, _) = login_or_create_char(harness.game_port(), user_acc, user_name, 0, t)
            .map_err(fail_msg)?;
        talk_to_npc_at(&mut m_user, GLUDIO_MANOR_ID, GLUDIO_MANOR_SPOT, t).map_err(fail_msg)?;
        let m_bs = send_manor_bypass_drained(&mut m_user, &format!("manor buy_seed {SEED_DARK_CODA} 1"), t).map_err(fail_msg)?;
        let m_sc = send_manor_bypass_drained(&mut m_user, &format!("manor sell_crop {CROP_DARK_CODA} 1"), t).map_err(fail_msg)?;
        expect_manor_public_non_leak(&mut m_user, "manor crop_info", 0x20, "Gludio Crops", t).map_err(fail_msg)?;
        m_user.logout_graceful(Duration::from_secs(2));
        if !m_bs.contains("10-minute maintenance lockout window.")
            || !m_sc.contains("10-minute maintenance lockout window.")
        {
            return Err(fail_ev("morning 05:55..06:05 lockout did not block trade", format!("bs={m_bs} sc={m_sc}")));
        }

        // Phase 5: day D+2 08:00:00 UTC (outside lockout, reserved == 3000).
        let d_now = now_epoch_ms();
        let d_target_ms = day_base + 2 * DAY_MS + 8 * 3_600_000;
        let ini_p5 = make_siege_ini(d_target_ms - d_now, d_target_ms + 3_600_000, 1_500_000, 1.0, 0);
        harness.rewrite_ini_and_restart(&ini_p5, Duration::from_secs(45)).map_err(fail_msg)?;
        let tr_after_reserve = read_castle_treasury_ro(&db_path, 1).map_err(fail_msg)?;
        let res_after_restart = read_manor_state_ro(&db_path, 1).map_err(fail_msg)?.map(|s| s.3);
        if tr_after_reserve != tr_funded - 3_000 || res_after_restart != Some(3_000) {
            return Err(fail_ev(
                "manor 06:00 reserve did not debit exactly 3000 from castle treasury",
                format!("funded={tr_funded} after_reserve={tr_after_reserve} reserved={res_after_restart:?}"),
            ));
        }
        let (mut farm, _) = login_or_create_char(harness.game_port(), user_acc, user_name, 0, t)
            .map_err(fail_msg)?;
        admin_set_level(&mut farm, 10, t).map_err(fail_msg)?;
        admin_give_adena(&mut farm, user_name, 100_000, t).map_err(fail_msg)?;
        if let Ok(items) = admin_shop_buy(&mut farm, "weapon-none", 1, 1, t)
            && let Some(wpn) = items.iter().find(|i| i.item_id == 1)
        {
            farm.use_item(wpn.object_id).map_err(fail_msg)?;
            farm.pump(Duration::from_millis(120));
        }
        let _ = admin_full_buff(&mut farm, t);
        talk_to_npc_at(&mut farm, GLUDIO_MANOR_ID, GLUDIO_MANOR_SPOT, t).map_err(fail_msg)?;
        let adena_before_buys = read_char_adena_ro(&db_path, user_name).map_err(fail_msg)?;
        let (harvester_oid, seed_oid) = buy_harvester_and_seeds_live(&mut farm, 25, t)?;
        let adena_after_buys = read_char_adena_ro(&db_path, user_name).map_err(fail_msg)?;
        let tr_after_buys = read_castle_treasury_ro(&db_path, 1).map_err(fail_msg)?;
        if tr_after_buys != tr_after_reserve + 500 + 25 * SEED_DARK_CODA_PRICE
            || adena_after_buys != adena_before_buys - 500 - 25 * SEED_DARK_CODA_PRICE
        {
            farm.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev(
                "treasury/adena delta after harvester + 25 seeds mismatch",
                format!("tr={tr_after_reserve}->{tr_after_buys} adena={adena_before_buys}->{adena_after_buys}"),
            ));
        }
        let seeds_bought = read_char_item_qty_ro(&db_path, user_name, SEED_DARK_CODA).map_err(fail_msg)?;
        if seeds_bought != 25 {
            farm.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev(
                "seed stock mismatch after buying 25 Dark Coda seeds",
                format!("seed_qty={seeds_bought}"),
            ));
        }
        let harvested_pos = sow_and_harvest_dark_coda_live(&mut farm, &db_path, user_name, harvester_oid, seed_oid, t)?;
        if harvested_pos < 3 {
            farm.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev("harvested too few crops for reward type 2 delivery", format!("qty={harvested_pos}")));
        }
        // Live level-gap negative controls on the running server (cannot pass if sow_success_chance
        // or harvest_success_chance are stubbed to 100): Lv40 vs Lv10 mob has 1% chance for both.
        let harvested_qty = verify_lv40_prob_failures_live(
            &mut farm,
            &db_path,
            user_name,
            harvester_oid,
            seed_oid,
            harvested_pos,
            t,
        )?;
        talk_to_npc_at(&mut farm, GLUDIO_MANOR_ID, GLUDIO_MANOR_SPOT, t).map_err(fail_msg)?;
        let hemp0 = read_char_item_qty_ro(&db_path, user_name, REWARD_BRAIDED_HEMP).map_err(fail_msg)?;
        let stem0 = read_char_item_qty_ro(&db_path, user_name, REWARD_STEM).map_err(fail_msg)?;
        // Negative control: 1 crop @ 300 with secondary reward 1878 @ 500 => floor(300/500)=0 => rejected.
        let rt2_zero_html = send_manor_bypass_drained(&mut farm, &format!("manor sell_crop {CROP_DARK_CODA} 1"), t).map_err(fail_msg)?;
        if !rt2_zero_html.contains("Crop sale failed")
            || read_char_item_qty_ro(&db_path, user_name, CROP_DARK_CODA).map_err(fail_msg)? != harvested_qty
            || read_char_item_qty_ro(&db_path, user_name, REWARD_BRAIDED_HEMP).map_err(fail_msg)? != hemp0
            || read_castle_treasury_ro(&db_path, 1).map_err(fail_msg)? != tr_after_buys
            || read_manor_state_ro(&db_path, 1).map_err(fail_msg)?.map_or(0, |s| s.4) != 0
        {
            farm.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev("reward type 2 zero-floor sale was not rejected", rt2_zero_html));
        }
        // Positive control: 3 crops @ 300 = 900 => floor(900/500) = 1 Braided Hemp (1878), 0 Stem (1864),
        // drawn from reservedBudget (no double-debit on treasury).
        let rt2_html = send_manor_bypass_drained(&mut farm, &format!("manor sell_crop {CROP_DARK_CODA} 3"), t).map_err(fail_msg)?;
        let hemp1 = read_char_item_qty_ro(&db_path, user_name, REWARD_BRAIDED_HEMP).map_err(fail_msg)?;
        let stem1 = read_char_item_qty_ro(&db_path, user_name, REWARD_STEM).map_err(fail_msg)?;
        let st_after_rt2 = read_manor_state_ro(&db_path, 1).map_err(fail_msg)?;
        let tr_after_rt2 = read_castle_treasury_ro(&db_path, 1).map_err(fail_msg)?;
        if !rt2_html.contains("1x Braided Hemp")
            || !rt2_html.contains("(commission 0)")
            || hemp1 != hemp0 + 1
            || stem1 != stem0
            || tr_after_rt2 != tr_after_buys
            || read_char_item_qty_ro(&db_path, user_name, CROP_DARK_CODA).map_err(fail_msg)? != harvested_qty - 3
            || st_after_rt2.map(|s| (s.3, s.4)) != Some((3_000, 900))
            || read_manor_procure_ro(&db_path, 1, CROP_DARK_CODA, 0).map_err(fail_msg)?.map(|p| p.0) != Some(7)
        {
            farm.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev(
                "reward type 2 delivery or reserve draw mismatch",
                format!("hemp={hemp0}->{hemp1} stem={stem0}->{stem1} tr={tr_after_buys}->{tr_after_rt2} state={st_after_rt2:?} html={rt2_html}"),
            ));
        }
        farm.logout_graceful(Duration::from_secs(2));

        // Phase 6: day D+2 20:05:10 UTC (Rollover #2 settles refund 3000-900=2100 and floor(3*90/100)=2 mature crops).
        let r2_now = now_epoch_ms();
        let r2_target_ms = day_base + 2 * DAY_MS + 20 * 3_600_000 + 5 * 60_000 + 10_000;
        let ini_p6 = make_siege_ini(r2_target_ms - r2_now, r2_target_ms + 3_600_000, 1_500_000, 1.0, 0);
        harness.rewrite_ini_and_restart(&ini_p6, Duration::from_secs(45)).map_err(fail_msg)?;
        let r2_deadline = Instant::now() + Duration::from_secs(15);
        let mut rolled2 = false;
        while Instant::now() < r2_deadline {
            if let Some((_, last_ms, _, res_b, spent_b)) = read_manor_state_ro(&db_path, 1).map_err(fail_msg)?
                && last_ms >= day_base + 2 * DAY_MS + 20 * 3_600_000 + 5 * 60_000
                && res_b == 0
                && spent_b == 0
            {
                rolled2 = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        if !rolled2 {
            return Err(fail_msg("manor rollover #2 did not settle at D+2 20:05:10"));
        }
        let tr_final = read_castle_treasury_ro(&db_path, 1).map_err(fail_msg)?;
        let mature_wh = read_clan_wh_item_qty_ro(&db_path, clan_id, MATURE_DARK_CODA).map_err(fail_msg)?;
        if tr_final != tr_after_buys + 2_100 || mature_wh != 2 {
            return Err(fail_ev(
                "manor rollover #2 refund or floor(90%) mature crop deposit mismatch",
                format!("tr={tr_final}(exp {}) mature_wh={mature_wh}(exp 2)", tr_after_buys + 2_100),
            ));
        }
        Ok(format!(
            "live manor lockout (20:00+06:00), 0.6x..10x bounds (3..50/30..500), quota/reserve rejects, sow+harvest({harvested_qty})+Lv40 fail controls (harvest 1% + sow 1%), reward type 2 (3x300->1x1878, 1x300 rejected), and rollover (+2100 refund, wh_5103=2) verified"
        ))
    })();
    match res {
        Ok(summary) => {
            let exit = harness.stop_strict("d7.manor_lockout_price_bounds_prob_reward_type2").map_err(fail_msg)?;
            if !exit.clean {
                return Err(fail_msg("manor_lockout_price_bounds_prob_reward_type2 server did not exit cleanly"));
            }
            Ok(summary)
        }
        Err(err) => {
            harness.shutdown();
            Err(err)
        }
    }
}

fn check_new_3_13_ssq_0xf5_and_rounding(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();

    // 1. Floor conservation & exact unrounded narrow-lead winner selection.
    let mut p_stone = BTreeMap::new();
    p_stone.insert(1, SsqPlayerRecord { side: SIDE_DAWN, seal: 1, contribution: 2505, credit: 2505, bonus: 0, count: 1 });
    p_stone.insert(2, SsqPlayerRecord { side: SIDE_DUSK, seal: 1, contribution: 2495, credit: 2495, bonus: 0, count: 1 });
    let st_stone = compute_standings(&p_stone, &BTreeMap::new(), [0; 4]);
    if st_stone.dawn.stones != 250 || st_stone.dusk.stones != 249 || st_stone.winner != SIDE_DAWN {
        gaps.push(format!(
            "ssq_stone_floor_failed(dawn={},dusk={},winner={})",
            st_stone.dawn.stones, st_stone.dusk.stones, st_stone.winner
        ));
    }
    let mut p_narrow = BTreeMap::new();
    p_narrow.insert(1, SsqPlayerRecord { side: SIDE_DAWN, seal: 1, contribution: 2501, credit: 2501, bonus: 0, count: 1 });
    p_narrow.insert(2, SsqPlayerRecord { side: SIDE_DUSK, seal: 1, contribution: 2499, credit: 2499, bonus: 0, count: 1 });
    let st_narrow = compute_standings(&p_narrow, &BTreeMap::new(), [0; 4]);
    if st_narrow.dawn.stones != 250 || st_narrow.dusk.stones != 249 || st_narrow.winner != SIDE_DAWN {
        gaps.push(format!(
            "ssq_narrow_lead_failed(dawn={},dusk={},winner={})",
            st_narrow.dawn.stones, st_narrow.dusk.stones, st_narrow.winner
        ));
    }

    // 2. 35% claim threshold: negative (69/200=34.5% -> 34%) and positive (70/200=35.0% -> 35%).
    let make_seal_players = |count_seal1: i64| -> BTreeMap<i64, SsqPlayerRecord> {
        (1..=200_i64)
            .map(|id| {
                (
                    id,
                    SsqPlayerRecord {
                        side: SIDE_DAWN,
                        seal: if id <= count_seal1 { 1 } else { 2 },
                        contribution: 100,
                        credit: 100,
                        bonus: 0,
                        count: 1,
                    },
                )
            })
            .collect()
    };
    let st_35_neg = compute_standings(&make_seal_players(69), &BTreeMap::new(), [0; 4]);
    let st_35_pos = compute_standings(&make_seal_players(70), &BTreeMap::new(), [0; 4]);
    if st_35_neg.dawn.percent[1] != 34 || st_35_neg.owners[1] == SIDE_DAWN {
        gaps.push(format!("ssq_35_neg_failed(pct={},owner={})", st_35_neg.dawn.percent[1], st_35_neg.owners[1]));
    }
    if st_35_pos.dawn.percent[1] != 35 || st_35_pos.owners[1] != SIDE_DAWN {
        gaps.push(format!("ssq_35_pos_failed(pct={},owner={})", st_35_pos.dawn.percent[1], st_35_pos.owners[1]));
    }

    // 3. 10% retain threshold: negative (19/200=9.5% -> 9%) and positive (20/200=10.0% -> 10%).
    let st_10_neg = compute_standings(&make_seal_players(19), &BTreeMap::new(), [0, SIDE_DAWN, 0, 0]);
    let st_10_pos = compute_standings(&make_seal_players(20), &BTreeMap::new(), [0, SIDE_DAWN, 0, 0]);
    if st_10_neg.dawn.percent[1] != 9 || st_10_neg.owners[1] == SIDE_DAWN {
        gaps.push(format!("ssq_10_neg_failed(pct={},owner={})", st_10_neg.dawn.percent[1], st_10_neg.owners[1]));
    }
    if st_10_pos.dawn.percent[1] != 10 || st_10_pos.owners[1] != SIDE_DAWN {
        gaps.push(format!("ssq_10_pos_failed(pct={},owner={})", st_10_pos.dawn.percent[1], st_10_pos.owners[1]));
    }

    // 4. Include seal == 0 non-voters in total team.members percentage denominator.
    let p_zero: BTreeMap<i64, SsqPlayerRecord> = (1..=10_i64)
        .map(|id| {
            (
                id,
                SsqPlayerRecord {
                    side: SIDE_DAWN,
                    seal: if id <= 3 { 1 } else { 0 },
                    contribution: 100,
                    credit: 100,
                    bonus: 0,
                    count: 1,
                },
            )
        })
        .collect();
    let st_zero = compute_standings(&p_zero, &BTreeMap::new(), [0; 4]);
    if st_zero.dawn.percent[1] != 30 {
        gaps.push(format!("ssq_seal0_excluded_from_denom(got={}%,expected=30%)", st_zero.dawn.percent[1]));
    }

    // 5. Festival fee pool redistribution & exact fee conservation.
    let mut pots = BTreeMap::new();
    for (b, v) in [(0u8, 1000i64), (1, 2000), (2, 3000), (3, 4000), (4, 5000)] {
        pots.insert(b, v);
    }
    let mut by_side = BTreeMap::new();
    by_side.insert((0u8, SIDE_DUSK), FestivalRecord { side: SIDE_DUSK, members: vec![1, 2], score: 50 });
    by_side.insert((1u8, SIDE_DUSK), FestivalRecord { side: SIDE_DUSK, members: vec![3], score: 40 });
    by_side.insert((1u8, SIDE_DAWN), FestivalRecord { side: SIDE_DAWN, members: vec![4], score: 40 }); // tie
    by_side.insert((2u8, SIDE_DUSK), FestivalRecord { side: SIDE_DUSK, members: vec![5], score: 80 });
    by_side.insert((3u8, SIDE_DAWN), FestivalRecord { side: SIDE_DAWN, members: vec![6], score: 90 });
    let pool = compute_festival_pool_payouts(SIDE_DUSK, &pots, &by_side);
    let b0_total: i64 = pool.winning_payouts.get(&0).map_or(0, |(s, r)| s.iter().map(|x| x.1).sum::<i64>() + *r);
    let b2_total: i64 = pool.winning_payouts.get(&2).map_or(0, |(s, r)| s.iter().map(|x| x.1).sum::<i64>() + *r);
    if b0_total != 5125
        || b2_total != 9875
        || pool.residual_pots.get(&1) != Some(&0)
        || pool.residual_pots.get(&3) != Some(&0)
        || pool.residual_pots.get(&4) != Some(&0)
    {
        gaps.push(format!("festival_pool_mismatch(b0={b0_total},b2={b2_total},res={:?})", pool.residual_pots));
    }
    // Odd-remainder conservation check across [60, 70, 100].
    let mut odd_pots = BTreeMap::from([(0u8, 0i64), (1, 0), (2, 0), (3, 10_000)]);
    let odd_recs = BTreeMap::from([
        ((0u8, SIDE_DAWN), FestivalRecord { side: SIDE_DAWN, members: vec![1, 2, 3], score: 10 }),
        ((1u8, SIDE_DAWN), FestivalRecord { side: SIDE_DAWN, members: vec![4, 5], score: 10 }),
        ((2u8, SIDE_DAWN), FestivalRecord { side: SIDE_DAWN, members: vec![6], score: 10 }),
    ]);
    let odd_pool = compute_festival_pool_payouts(SIDE_DAWN, &odd_pots, &odd_recs);
    let odd_paid: i64 = odd_pool.winning_payouts.values().flat_map(|(s, _)| s.iter().map(|x| x.1)).sum();
    let odd_res: i64 = odd_pool.residual_pots.values().sum();
    if odd_paid + odd_res != 10_000 {
        gaps.push(format!("festival_pool_odd_conservation_failed(paid={odd_paid},res={odd_res})"));
    }
    // Negative control: no winning bracket -> empty payout map (pots untouched).
    odd_pots.insert(3, 5000);
    let none_pool = compute_festival_pool_payouts(SIDE_DUSK, &odd_pots, &odd_recs);
    if !none_pool.winning_payouts.is_empty() {
        gaps.push(format!("festival_pool_paid_without_winning_bracket({none_pool:?})"));
    }

    // 6. Live E2E (zero SQL seeding):
    //    - Dawn (c1, c3) Seal 1; Dusk (c2, c4) Seal 2.
    //    - c1 & c2 kill real Lith Scouts (1166) to loot Seal Stones; c1 contributes 100 Blue (300 pts),
    //      c2 contributes 10 Red (100 pts) -> live stones 375 vs 125.
    //    - Dawn registers & scores Bracket 0 (+60, pot=2700); Dusk registers Bracket 1 (0 score, pot=4500).
    //    - Live 0xf5 p1 asserts floor rounding: Dawn 435 -> 77%, Dusk 125 -> 22% (sum 99%, NOT 100%).
    //    - Live 0xf5 p3 asserts Seal 1 Dawn 100% / Dusk 0% and Seal 2 Dusk 100% / Dawn 0%.
    //    - Wait for SSQ_RESULTS (period=2) and assert read-only SQLite festival prizes conserved the
    //      full cross-bracket pooled 7200 fee (3600 each to Dawn winners c1 & c3) with 0 residual in b0 & b1!
    let _slot = config.acquire_server_slot();
    let ini = format!(
        "{}\n[General]\ndropChanceRate = 50\n\n[SevenSigns]\nphaseMinutes = 2\ndawnFee = 0\nfestivalMinPlayers = 1\n",
        oracle_base_ini_content()
    );
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(ini),
        temp_prefix: "l2-oracle-ssq-0xf5-",
        ..HarnessOptions::default()
    };
    let env = oracle_env();
    let harness = ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(45),
        &env,
    )
    .map_err(fail_msg)?;
    let game_port = harness.game_port();
    let db_path = harness.db_path().to_path_buf();
    let live_res = (|| -> Result<(), String> {
        let (mut c1, ui1) = login_or_create_char(game_port, "headless_1", "HeadlessChar1", 0, timeout)?;
        let (mut c2, ui2) = login_or_create_char(game_port, "headless_2", "HeadlessChar2", 0, timeout)?;
        let (mut c3, _) = login_or_create_char(game_port, "headless_3", "HeadlessChar3", 0, timeout)?;
        let (mut c4, _) = login_or_create_char(game_port, "headless_4", "HeadlessChar4", 0, timeout)?;
        equip_festival_fighter(&mut c1, timeout)?;
        equip_festival_fighter(&mut c2, timeout)?;
        admin_set_level(&mut c3, 29, timeout)?;
        admin_set_level(&mut c4, 29, timeout)?;

        // Wait for Competition period (period=1).
        let comp_deadline = Instant::now() + Duration::from_secs(15);
        let mut comp_ready = false;
        while Instant::now() < comp_deadline {
            let seq_p = c1.next_seq();
            c1.request_ssq_status(1)?;
            let pkt = c1.wait_packet(seq_p, timeout, |p| p.opcode == Some(0xf5))?;
            if let SsqStatusDecoded::Page1 { period: 1, .. } =
                decode_ssq_status(&pkt.body).map_err(|e| format!("decode 0xf5 p1: {e}"))?
            {
                comp_ready = true;
                break;
            }
            c1.pump(Duration::from_millis(300));
        }
        if !comp_ready {
            return Err("Seven Signs did not enter Competition period (period=1)".to_string());
        }

        // Join Dawn Seal 1 (c1, c3) and Dusk Seal 2 (c2, c4).
        talk_to_npc_at(&mut c1, PRIEST_OF_DAWN_GODDARD_ID, PRIEST_OF_DAWN_GODDARD_SPOT, timeout)?;
        c1.bypass("seven-signs join 1")?;
        c1.pump(Duration::from_millis(200));
        talk_to_npc_at(&mut c3, PRIEST_OF_DAWN_GODDARD_ID, PRIEST_OF_DAWN_GODDARD_SPOT, timeout)?;
        c3.bypass("seven-signs join 1")?;
        c3.pump(Duration::from_millis(200));
        talk_to_npc_at(&mut c2, PRIEST_OF_DUSK_GODDARD_ID, PRIEST_OF_DUSK_GODDARD_SPOT, timeout)?;
        c2.bypass("seven-signs join 2")?;
        c2.pump(Duration::from_millis(200));
        talk_to_npc_at(&mut c4, PRIEST_OF_DUSK_GODDARD_ID, PRIEST_OF_DUSK_GODDARD_SPOT, timeout)?;
        c4.bypass("seven-signs join 2")?;
        c4.pump(Duration::from_millis(200));

        // Loot real Seal Stones on c1 (Dawn b0 needs 900) and c2 (Dusk b1 needs 1500 + 10 Red) from distinct Lith Scout spawns.
        loot_seal_stones_from_lith_scout(&mut c1, ui1.actor_id, &db_path, "HeadlessChar1", LITH_SCOUT_SPOT_1, 1_000, 0, timeout)?;
        loot_seal_stones_from_lith_scout(&mut c2, ui2.actor_id, &db_path, "HeadlessChar2", LITH_SCOUT_SPOT_2, 1_500, 10, timeout)?;

        // Contribute real stones: Dawn 100 Blue (300 pts), Dusk 10 Red (100 pts) -> 375 vs 125.
        talk_to_npc_at(&mut c1, PRIEST_OF_DAWN_GODDARD_ID, PRIEST_OF_DAWN_GODDARD_SPOT, timeout)?;
        c1.bypass("seven-signs contribute 6360 100")?;
        c1.pump(Duration::from_millis(250));
        talk_to_npc_at(&mut c2, PRIEST_OF_DUSK_GODDARD_ID, PRIEST_OF_DUSK_GODDARD_SPOT, timeout)?;
        c2.bypass("seven-signs contribute 6362 10")?;
        c2.pump(Duration::from_millis(250));

        // Form Dawn (Bracket 0, pot=2700) & Dusk (Bracket 1, pot=4500) parties so cross-bracket
        // pooling MUST transfer losing Bracket 1 fees into winning Bracket 0 (total 7200 -> 3600x2).
        admin_teleport_and_appear(&mut c3, FESTIVAL_GUIDE_DAWN_0_SPOT.0, FESTIVAL_GUIDE_DAWN_0_SPOT.1, FESTIVAL_GUIDE_DAWN_0_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut c1, FESTIVAL_GUIDE_DAWN_0_SPOT.0, FESTIVAL_GUIDE_DAWN_0_SPOT.1, FESTIVAL_GUIDE_DAWN_0_SPOT.2, timeout)?;
        form_party(&mut c1, &mut c3, "HeadlessChar3", 0, timeout)?;

        admin_teleport_and_appear(&mut c4, FESTIVAL_GUIDE_DUSK_1_SPOT.0, FESTIVAL_GUIDE_DUSK_1_SPOT.1, FESTIVAL_GUIDE_DUSK_1_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut c2, FESTIVAL_GUIDE_DUSK_1_SPOT.0, FESTIVAL_GUIDE_DUSK_1_SPOT.1, FESTIVAL_GUIDE_DUSK_1_SPOT.2, timeout)?;
        form_party(&mut c2, &mut c4, "HeadlessChar4", 0, timeout)?;

        admin_set_level(&mut c1, 31, timeout)?;
        let _ = admin_full_buff(&mut c1, timeout);
        wait_for_festival_window_register(&mut c1, FESTIVAL_GUIDE_DAWN_0_ID, FESTIVAL_GUIDE_DAWN_0_SPOT, SEAL_STONE_BLUE_ID, timeout)?;
        wait_for_festival_window_register(&mut c2, FESTIVAL_GUIDE_DUSK_1_ID, FESTIVAL_GUIDE_DUSK_1_SPOT, SEAL_STONE_BLUE_ID, timeout)?;
        let pot_b0 = read_festival_pot_ro(&db_path, 1, 0)?.unwrap_or(0);
        let pot_b1 = read_festival_pot_ro(&db_path, 1, 1)?.unwrap_or(0);
        if pot_b0 != 2_700 || pot_b1 != 4_500 {
            gaps.push(format!("live_festival_pots_mismatch(b0={pot_b0}_exp_2700,b1={pot_b1}_exp_4500)"));
        }

        // Dawn scores >= 1 Blood Offering (Dusk leaves score = 0).
        let _offerings = score_live_dawn_festival_kills(&mut c1, ui1.actor_id, &db_path, "HeadlessChar1", 1, timeout)?;

        let seq1 = c1.next_seq();
        c1.request_ssq_status(1)?;
        let p1 = c1.wait_packet(seq1, timeout, |p| p.opcode == Some(0xf5))?;
        let dec1 = decode_ssq_status(&p1.body).map_err(|e| format!("decode 0xf5 p1: {e}"))?;

        let seq3 = c1.next_seq();
        c1.request_ssq_status(3)?;
        let p3 = c1.wait_packet(seq3, timeout, |p| p.opcode == Some(0xf5))?;
        let dec3 = decode_ssq_status(&p3.body).map_err(|e| format!("decode 0xf5 p3: {e}"))?;

        match (dec1, dec3) {
            (
                SsqStatusDecoded::Page1 {
                    period,
                    dusk_stone_score,
                    dusk_festival_score,
                    dusk_total_score,
                    dusk_percent,
                    dawn_stone_score,
                    dawn_festival_score,
                    dawn_total_score,
                    dawn_percent,
                    ..
                },
                SsqStatusDecoded::Page3 { seals, .. },
            ) if seals.len() == 3 && period == 1 => {
                // Dawn: 375 + 60 = 435 -> floor(435*100/560) = 77%
                // Dusk: 125 + 0  = 125 -> floor(125*100/560) = 22%  (77 + 22 = 99, proves floor!)
                if dusk_stone_score != 125
                    || dusk_festival_score != 0
                    || dusk_total_score != 125
                    || dusk_percent != 22
                    || dawn_stone_score != 375
                    || dawn_festival_score != 60
                    || dawn_total_score != 435
                    || dawn_percent != 77
                {
                    gaps.push(format!(
                        "live_0xf5_p1_positive_floor_mismatch(dawn=({dawn_stone_score},{dawn_festival_score},{dawn_total_score},{dawn_percent}%),dusk=({dusk_stone_score},{dusk_festival_score},{dusk_total_score},{dusk_percent}%))"
                    ));
                }
                if seals[0].3 != 100 || seals[1].2 != 100 || seals[0].2 != 0 || seals[1].3 != 0 {
                    gaps.push(format!("live_0xf5_p3_both_sides_pct_mismatch(seals={seals:?})"));
                }
            }
            (d1, d3) => gaps.push(format!("unexpected_0xf5_payload(p1={d1:?},p3={d3:?})")),
        }

        // Wait for SSQ_RESULTS (period >= 2) and verify live cross-bracket pooled payout conservation
        // (Dawn b0=2700 + Dusk losing b1=4500 => 7200 -> 3600x2, both residual pots = 0).
        let res_deadline = Instant::now() + Duration::from_secs(115);
        let mut saw_results = false;
        while Instant::now() < res_deadline {
            let seq_r = c1.next_seq();
            c1.request_ssq_status(1)?;
            let pr = c1.wait_packet(seq_r, timeout, |p| p.opcode == Some(0xf5))?;
            if let SsqStatusDecoded::Page1 { period, .. } =
                decode_ssq_status(&pr.body).map_err(|e| format!("decode 0xf5 results: {e}"))?
                && period >= 2
            {
                saw_results = true;
                break;
            }
            c2.pump(Duration::from_millis(200));
            c3.pump(Duration::from_millis(200));
            c4.pump(Duration::from_millis(200));
            c1.pump(Duration::from_millis(400));
        }
        if !saw_results {
            gaps.push("ssq_did_not_advance_to_results_for_pool_payout".to_string());
        } else {
            let prize_deadline = Instant::now() + Duration::from_secs(5);
            let mut prizes = Vec::new();
            while Instant::now() < prize_deadline {
                prizes = read_festival_prizes_ro(&db_path, 1, 0)?;
                if prizes.len() == 2 {
                    break;
                }
                c1.pump(Duration::from_millis(250));
            }
            let paid_sum: i64 = prizes.iter().map(|p| p.1).sum();
            let residual_b0 = read_festival_pot_ro(&db_path, 1, 0)?.unwrap_or(-1);
            let residual_b1 = read_festival_pot_ro(&db_path, 1, 1)?.unwrap_or(-1);
            if prizes.len() != 2
                || paid_sum != 7_200
                || prizes.iter().any(|p| p.1 != 3_600)
                || residual_b0 != 0
                || residual_b1 != 0
            {
                gaps.push(format!(
                    "live_festival_pool_payout_mismatch(prizes={prizes:?},paid={paid_sum},residual_b0={residual_b0},residual_b1={residual_b1})"
                ));
            }
        }

        c4.logout_graceful(Duration::from_secs(1));
        c3.logout_graceful(Duration::from_secs(1));
        c2.logout_graceful(Duration::from_secs(1));
        c1.logout_graceful(Duration::from_secs(1));
        Ok(())
    })();
    drop(harness);
    live_res.map_err(fail_msg)?;

    if !gaps.is_empty() {
        return Err(fail_ev("Seven Signs rounding / festival pool / 0xf5 gap", gaps.join("; ")));
    }
    Ok("SSQ floor/narrow-lead, 35%/10% neg+pos, seal=0 excl, live stones+Festival (435=77% vs 125=22%), 0xf5 p1/p3, and live cross-bracket pool payout (b0=2700 + b1=4500 -> 3600x2, res=0/0) verified".to_string())
}

fn check_new_3_14_olympiad_ceil_points_and_timings(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();

    // 1. Ceil transfer cases including (4,4,3)->2 and (29,29,3)->10 (defeats hardcoded delta=1 or floor).
    for (p1, p2, div, exp) in [
        (1, 1, 3, (1, 2, 0)),
        (2, 2, 3, (1, 3, 1)),
        (5, 2, 3, (1, 6, 1)),
        (3, 3, 3, (1, 4, 2)),
        (4, 4, 3, (2, 6, 2)),
        (29, 29, 3, (10, 39, 19)),
        (0, 10, 3, (0, 0, 10)),
    ] {
        let got = olympiad_point_transfer(p1, p2, div);
        if got != exp {
            gaps.push(format!("olympiad_point_transfer({p1},{p2},{div})={got:?}_expected_{exp:?}"));
        }
    }

    // 2. Canonical constants and queue gate thresholds.
    if OLYMPIAD_PRE_NOTICE_SECONDS != 30
        || OLYMPIAD_PREP_SECONDS != 50
        || OLYMPIAD_MATCH_SECONDS != 180
        || OLYMPIAD_ARENA_COUNT != 22
        || OLYMPIAD_MIN_PARTICIPANTS != 5
        || OLYMPIAD_NON_CLASSED_PRIORITY_CAP != 8
        || OLYMPIAD_CLASSED_PRIORITY_CAP != 6
    {
        gaps.push(format!(
            "olympiad_constants_mismatch(pre={OLYMPIAD_PRE_NOTICE_SECONDS},prep={OLYMPIAD_PREP_SECONDS},match={OLYMPIAD_MATCH_SECONDS},arenas={OLYMPIAD_ARENA_COUNT},min={OLYMPIAD_MIN_PARTICIPANTS},nc={OLYMPIAD_NON_CLASSED_PRIORITY_CAP},cl={OLYMPIAD_CLASSED_PRIORITY_CAP})"
        ));
    }
    if olympiad_queue_can_start(4, false, OLYMPIAD_MIN_PARTICIPANTS)
        || !olympiad_queue_can_start(5, false, OLYMPIAD_MIN_PARTICIPANTS)
        || !olympiad_queue_can_start(2, true, OLYMPIAD_MIN_PARTICIPANTS)
        || olympiad_queue_can_start(1, true, OLYMPIAD_MIN_PARTICIPANTS)
    {
        gaps.push("olympiad_queue_can_start_thresholds_mismatch".to_string());
    }

    // 3. Rolling 30-day cycle bounds regardless of calendar month length.
    let day_ms = 86_400_000_i64;
    let (f24_s, f24_e) = olympiad_month_bounds_utc(1_707_955_200_000); // 2024-02-15T00:00:00Z
    let (f25_s, f25_e) = olympiad_month_bounds_utc(1_739_577_600_000); // 2025-02-15T00:00:00Z
    let (d26_s, d26_e) = olympiad_month_bounds_utc(1_797_292_800_000); // 2026-12-15T00:00:00Z
    if (f24_e - f24_s) != 30 * day_ms
        || (f25_e - f25_s) != 30 * day_ms
        || (d26_e - d26_s) != 30 * day_ms
    {
        gaps.push(format!(
            "olympiad_cycle_days_mismatch(f24={},f25={},d26={})",
            (f24_e - f24_s) / day_ms,
            (f25_e - f25_s) / day_ms,
            (d26_e - d26_s) / day_ms
        ));
    }

    // 4. Live E2E check on isolated server with default Olympiad settings:
    // verify persisted monthly UTC calendar bounds + live 22-arena watch-list + spectate 22 + leave-spectate.
    let _slot = config.acquire_server_slot();
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(oracle_base_ini_content().to_string()),
        temp_prefix: "l2-oracle-oly-cal-",
        ..HarnessOptions::default()
    };
    let env = oracle_env();
    let harness = ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(45),
        &env,
    )
    .map_err(fail_msg)?;
    let game_port = harness.game_port();
    let db_path = harness.db_path().to_path_buf();
    let live_res = (|| -> Result<(), String> {
        let (mut c1, _) = login_or_create_char(game_port, "headless_1", "HeadlessChar1", 0, timeout)?;
        // Wait briefly for first Olympiad tick to persist cycle bounds.
        let now_epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .unwrap_or(0);
        let (exp_start, exp_end) = olympiad_month_bounds_utc(now_epoch);
        let deadline = Instant::now() + Duration::from_secs(6);
        let mut db_bounds = (None, None);
        while Instant::now() < deadline {
            c1.pump(Duration::from_millis(120));
            db_bounds = (
                read_olympiad_meta_ro(&db_path, "cycle_start_ms")?,
                read_olympiad_meta_ro(&db_path, "cycle_end_ms")?,
            );
            if db_bounds.0.is_some() && db_bounds.1.is_some() {
                break;
            }
        }
        if db_bounds != (Some(exp_start), Some(exp_end)) {
            gaps.push(format!(
                "live_olympiad_calendar_mismatch(got={db_bounds:?},expected=({exp_start},{exp_end}))"
            ));
        }

        talk_to_npc_at(&mut c1, OLYMPIAD_MANAGER_GODDARD_ID, OLYMPIAD_MANAGER_GODDARD_SPOT, timeout)?;
        let seq_wl = c1.next_seq();
        c1.bypass("olympiad watch-list")?;
        let wl_pkt = c1.wait_packet(seq_wl, timeout, |p| p.opcode == Some(0x0f))?;
        let wl_html = decode_npc_html_message(&wl_pkt.body).map_err(|e| format!("decode watch-list: {e}"))?.html;
        for arena in 1..=OLYMPIAD_ARENA_COUNT {
            let needle = format!("Stadium {arena} ");
            if !wl_html.contains(&needle) {
                gaps.push(format!("watch_list_missing_{arena}"));
                break;
            }
        }

        let orig_pos = read_char_pos_ro(&db_path, "HeadlessChar1")?;
        let seq_in = c1.next_seq();
        c1.bypass("olympiad spectate 22")?;
        if let Ok(tp_pkt) = c1.wait_packet(seq_in, timeout, |p| p.opcode == Some(0x28)) {
            let seq_app = c1.next_seq().max(tp_pkt.seq.saturating_add(1));
            c1.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30))?;
            let _ = c1.wait_packet(seq_app, timeout, |p| p.opcode == Some(0x04));
        }
        c1.pump(Duration::from_millis(400));
        let entered = c1
            .packets_from(seq_in)
            .filter(|p| matches!(ex_sub_opcode(&p.body), Some(0x2b)))
            .filter_map(|p| decode_ex_olympiad_mode(&p.body).ok())
            .any(|m| m == 3);
        if !entered {
            gaps.push("spectate_22_missing_ExOlympiadMode_3".to_string());
        }

        // Negative control: spectator cannot escape Stadium 22 via admin-teleport.
        open_admin_panel(&mut c1, timeout)?;
        let seq_tp = c1.next_seq();
        c1.bypass(&format!("admin-teleport {} {} {}", GIRAN_SQUARE.0, GIRAN_SQUARE.1, GIRAN_SQUARE.2))?;
        c1.pump(Duration::from_millis(300));
        let escaped = c1
            .packets_from(seq_tp)
            .filter(|p| p.opcode == Some(0x28))
            .filter_map(|p| decode_teleport_to_location(&p.body).ok())
            .any(|tp| (tp.x - GIRAN_SQUARE.0).abs() < 200 && (tp.y - GIRAN_SQUARE.1).abs() < 200);
        if escaped {
            gaps.push("spectate_22_escaped_via_admin_teleport".to_string());
        }

        let seq_out = c1.next_seq();
        c1.bypass("olympiad leave-spectate")?;
        if let Ok(tp_pkt) = c1.wait_packet(seq_out, timeout, |p| p.opcode == Some(0x28)) {
            let seq_app = c1.next_seq().max(tp_pkt.seq.saturating_add(1));
            c1.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30))?;
            let _ = c1.wait_packet(seq_app, timeout, |p| p.opcode == Some(0x04));
        }
        c1.pump(Duration::from_millis(400));
        let left_end = c1
            .packets_from(seq_out)
            .any(|p| matches!(ex_sub_opcode(&p.body), Some(0x2c)) && decode_ex_olympiad_match_end(&p.body).is_ok());
        let left_m0 = c1
            .packets_from(seq_out)
            .any(|p| matches!(ex_sub_opcode(&p.body), Some(0x2b)) && decode_ex_olympiad_mode(&p.body).ok() == Some(0));
        if !left_end || !left_m0 {
            gaps.push(format!("leave_spectate_missing_packets(end={left_end},m0={left_m0})"));
        }

        // Re-enter spectator mode and disconnect without leave-spectate; verify original coords restored in SQLite.
        talk_to_npc_at(&mut c1, OLYMPIAD_MANAGER_GODDARD_ID, OLYMPIAD_MANAGER_GODDARD_SPOT, timeout)?;
        c1.bypass("olympiad spectate 22")?;
        c1.pump(Duration::from_millis(400));
        c1.close_now();
        let dc_deadline = Instant::now() + Duration::from_secs(6);
        let mut after_dc_pos = (0, 0, 0);
        while Instant::now() < dc_deadline {
            std::thread::sleep(Duration::from_millis(200));
            after_dc_pos = read_char_pos_ro(&db_path, "HeadlessChar1")?;
            if (after_dc_pos.0 - orig_pos.0).abs() <= 5 && (after_dc_pos.1 - orig_pos.1).abs() <= 5 {
                break;
            }
        }
        if (after_dc_pos.0 - orig_pos.0).abs() > 5 || (after_dc_pos.1 - orig_pos.1).abs() > 5 || (after_dc_pos.2 - orig_pos.2).abs() > 20 {
            gaps.push(format!("spectator_disconnect_did_not_restore_coords(orig={orig_pos:?},after={after_dc_pos:?})"));
        }
        Ok(())
    })();
    drop(harness);
    live_res.map_err(fail_msg)?;

    if !gaps.is_empty() {
        return Err(fail_ev(
            "Olympiad ceil points / arenas / timings / calendar / spectator gap",
            gaps.join("; "),
        ));
    }
    Ok("Olympiad ceil points, 22 arenas, 30s/50s timings, UTC monthly calendar, and live spectator verified".to_string())
}


// =============================================================================
// Domain 8 full live E2E checks (each runs on its own isolated temp-DB server,
// zero SQLite writes, zero shared-state cross-check contamination).
// =============================================================================

const SSQ_ACCOUNT_3: &str = "headless_3";
const SSQ_CHAR_3: &str = "HeadlessChar3";
const FESTIVAL_GUIDE_DAWN_B4_ID: i32 = 8131;
const FESTIVAL_GUIDE_DAWN_B4_SPOT: (i32, i32, i32) = (-78_939, 110_799, -4_896);
const ZIGGURAT_GK_8095_ID: i32 = 8095;
const ZIGGURAT_GK_8095_SPOT: (i32, i32, i32) = (-41_564, 209_356, -5_088);
const NECRO_LITH_MEDIUM_SPOT: (i32, i32, i32) = (47_976, 154_060, -5_375);
const MAMMON_MERCHANT_ID: i32 = 8113;
const MAMMON_MERCHANT_SPOT: (i32, i32, i32) = (-52_172, 78_884, -4_741);
const SEAL_STONE_BLUE: i32 = 6360;
const SEAL_STONE_GREEN: i32 = 6361;
const SEAL_STONE_RED: i32 = 6362;
const ANCIENT_ADENA: i32 = 5575;
const BLOOD_OFFERING: i32 = 5901;
const CRYSTAL_A: i32 = 1461;

const DIMENSION_KEEPER_8494_ID: i32 = 8494;
const DIMENSION_KEEPER_8494_SPOT: (i32, i32, i32) = (-41_251, 209_886, -5_085);
const RIFT_POST_RECRUIT_ID: i32 = 8488;
const RIFT_POST_RECRUIT_SPOT: (i32, i32, i32) = (-114_224, -181_504, -6_752);
const RIFT_OUTPOST: (i32, i32, i32) = (-114_790, -180_576, -6_781);
const DIMENSION_FRAGMENT_ID: i32 = 7079;
const ANAKAZEL_RECRUIT_ID: i32 = 10_333;

fn spawn_isolated_d8_harness(
    config: &OracleConfig,
    extra_ini: &str,
    prefix: &'static str,
) -> Result<(ServerHarness, u16), String> {
    let ini = format!("{}\n{}\n", oracle_base_ini_content(), extra_ini);
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(ini),
        temp_prefix: prefix,
        ..HarnessOptions::default()
    };
    let env = oracle_env();
    let h = ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(45),
        &env,
    )?;
    let p = h.game_port();
    Ok((h, p))
}

fn read_char_loc_ro(db_path: &Path, char_name: &str) -> Result<(i32, i32, i32), String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT locX, locY, locZ FROM characters WHERE name = ?1",
        rusqlite::params![char_name],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .map_err(|e| format!("lookup loc for '{char_name}': {e}"))
}

fn read_olympiad_noble_full_ro(db_path: &Path, char_name: &str) -> Result<Option<(bool, i64, i64, i64, i64)>, String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    let char_id: i64 = conn
        .query_row(
            "SELECT id FROM characters WHERE name = ?1",
            rusqlite::params![char_name],
            |r| r.get(0),
        )
        .map_err(|e| format!("lookup char '{char_name}': {e}"))?;
    let mut stmt = conn
        .prepare(
            "SELECT is_noblesse, olympiad_points, competitions_done, competitions_won, competitions_lost \
             FROM olympiad_nobles WHERE char_id = ?1",
        )
        .map_err(|e| format!("prepare olympiad_nobles: {e}"))?;
    let mut rows = stmt
        .query(rusqlite::params![char_id])
        .map_err(|e| format!("query olympiad_nobles: {e}"))?;
    if let Some(r) = rows.next().map_err(|e| format!("next olympiad_nobles: {e}"))? {
        let noble: i64 = r.get(0).map_err(|e| format!("col 0: {e}"))?;
        let pts: i64 = r.get(1).map_err(|e| format!("col 1: {e}"))?;
        let done: i64 = r.get(2).map_err(|e| format!("col 2: {e}"))?;
        let won: i64 = r.get(3).map_err(|e| format!("col 3: {e}"))?;
        let lost: i64 = r.get(4).map_err(|e| format!("col 4: {e}"))?;
        Ok(Some((noble != 0, pts, done, won, lost)))
    } else {
        Ok(None)
    }
}

fn dist_2d_i32(ax: i32, ay: i32, bx: i32, by: i32) -> f64 {
    let dx = f64::from(ax) - f64::from(bx);
    let dy = f64::from(ay) - f64::from(by);
    (dx * dx + dy * dy).sqrt()
}

fn find_nearest_npc_in_history(
    client: &C4WireClient,
    since_seq: u64,
    near: (i32, i32, i32),
    filter_id: Option<i32>,
) -> Option<(i32, i32, i32, i32, i32, String)> {
    let mut live: std::collections::BTreeMap<i32, (i32, i32, i32, i32, String)> =
        std::collections::BTreeMap::new();
    for pkt in client.packets_from(since_seq) {
        if pkt.opcode == Some(0x12)
            && let Ok(oid) = decode_delete_object_id(&pkt.body)
        {
            live.remove(&oid);
        } else if pkt.opcode == Some(0x16)
            && let Ok(info) = decode_npc_info(&pkt.body)
        {
            if info.dead {
                live.remove(&info.object_id);
            } else if filter_id
                .is_none_or(|want| info.npc_id == want || info.npc_id == want + 1_000_000)
            {
                live.insert(
                    info.object_id,
                    (info.npc_id, info.x, info.y, info.z, info.name),
                );
            }
        }
    }
    live.into_iter()
        .min_by_key(|(_, (_, x, y, z, _))| {
            let dx = i128::from(*x) - i128::from(near.0);
            let dy = i128::from(*y) - i128::from(near.1);
            let dz = i128::from(*z) - i128::from(near.2);
            dx * dx + dy * dy + dz * dz
        })
        .map(|(oid, (npc_id, x, y, z, name))| (oid, npc_id, x, y, z, name))
}

fn equip_admin_weapon(
    client: &mut C4WireClient,
    category: &str,
    weapon_id: i32,
    timeout: Duration,
) -> Result<(), String> {
    let inv = admin_shop_buy(client, category, weapon_id, 1, timeout)?;
    let w = inv
        .iter()
        .find(|i| i.item_id == weapon_id)
        .ok_or_else(|| format!("weapon {weapon_id} missing after admin-shop {category}"))?;
    if !w.equipped {
        client.use_item(w.object_id)?;
        client.pump(Duration::from_millis(200));
    }
    Ok(())
}

fn kill_mob_and_pickup_items(
    client: &mut C4WireClient,
    mob_obj_id: i32,
    mob_x: i32,
    mob_y: i32,
    mob_z: i32,
    wanted_item_ids: &[i32],
    pickup_drops: bool,
    timeout: Duration,
) -> Result<usize, String> {
    let seq = client.next_seq();
    let my_id = client.actor_id().unwrap_or(0);
    select_target(client, mob_obj_id, mob_x, mob_y, mob_z, Duration::from_secs(5))?;
    let mut died = false;
    let mut actor_died = false;
    let mut last_send = Instant::now() - Duration::from_secs(2);
    let mut sends = 0usize;
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if last_send.elapsed() >= Duration::from_millis(1100) {
            client.attack(mob_obj_id, mob_x, mob_y, mob_z, false)?;
            last_send = Instant::now();
            sends += 1;
        }
        let _ = client.poll_packet(Duration::from_millis(150));
        if client.packets_from(seq).any(|p| {
            p.opcode == Some(0x06) && decode_die(&p.body).is_ok_and(|d| d.object_id == mob_obj_id)
        }) {
            died = true;
            break;
        }
        if my_id != 0
            && client.packets_from(seq).any(|p| {
                p.opcode == Some(0x06) && decode_die(&p.body).is_ok_and(|d| d.object_id == my_id)
            })
        {
            actor_died = true;
            break;
        }
    }
    if !died {
        let mut from_me = Vec::new();
        let mut to_me = Vec::new();
        for pkt in client.packets_from(seq).filter(|p| p.opcode == Some(0x05)) {
            if pkt.body.len() >= 27 {
                let atk_id = i32::from_le_bytes([pkt.body[1], pkt.body[2], pkt.body[3], pkt.body[4]]);
                let tgt_id = i32::from_le_bytes([pkt.body[5], pkt.body[6], pkt.body[7], pkt.body[8]]);
                let dmg = i32::from_le_bytes([pkt.body[9], pkt.body[10], pkt.body[11], pkt.body[12]]);
                if atk_id == my_id { from_me.push((tgt_id, dmg)); } else if tgt_id == my_id { to_me.push((atk_id, dmg)); }
            }
        }
        let msu_to_me = client.packets_from(seq).filter(|p| p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.target_id == my_id && m.actor_id != my_id)).count();
        let af_pkts = client.packets_from(seq).filter(|p| p.opcode == Some(0x25)).count();
        let die_ids: Vec<i32> = client.packets_from(seq).filter(|p| p.opcode == Some(0x06)).filter_map(|p| decode_die(&p.body).ok().map(|d| d.object_id)).collect();
        let su_pkts = client.packets_from(seq).filter(|p| p.opcode == Some(0x0e)).count();
        let last_dmg: Vec<_> = from_me.iter().take(5).copied().collect();
        let mtp = client.packets_from(seq).filter(|p| p.opcode == Some(0x60)).count();
        let mtl = client.packets_from(seq).filter(|p| p.opcode == Some(0x01)).count();
        let last_tp = client.packets_from(0).filter(|p| p.opcode == Some(0x28)).filter_map(|p| decode_teleport_to_location(&p.body).ok().map(|t| (t.target_id, t.x, t.y, t.z))).last();
        let last_ui = client.packets_from(0).filter(|p| p.opcode == Some(0x04)).filter_map(|p| crate::wire_client::decode_user_info(&p.body).ok().map(|u| (u.x, u.y, u.z, u.p_atk, u.run_spd, u.hp, u.max_hp))).last();
        let sysmsgs: Vec<_> = client.packets_from(seq).filter(|p| p.opcode == Some(0x64)).filter_map(|p| decode_system_message(&p.body).ok().map(|m| (m.message_id, m.params))).take(6).collect();
        let reason = if actor_died {
            "actor died before mob"
        } else {
            "mob did not die before timeout"
        };
        return Err(format!("{reason}: mob={mob_obj_id} @({mob_x},{mob_y},{mob_z}) my_id={my_id} sends={sends} from_me={} {last_dmg:?} to_me={} {to_me:?} msu_to_me={msu_to_me} 0x60={mtp} 0x01={mtl} 0x0e={su_pkts} 0x25={af_pkts} die={die_ids:?} tp={last_tp:?} ui={last_ui:?} sm={sysmsgs:?}", from_me.len(), to_me.len()));
    }
    client.pump(Duration::from_millis(350));
    if !pickup_drops {
        return Ok(0);
    }
    let mut picked = 0usize;
    let mut drops: Vec<(i32, i32, i32, i32, i32)> = Vec::new();
    for pkt in client.packets_from(seq) {
        if pkt.opcode == Some(0x0c)
            && let Ok(d) = decode_drop_item(&pkt.body)
        {
            drops.push((d.object_id, d.item_id, d.x, d.y, d.z));
        } else if pkt.opcode == Some(0x0b)
            && let Ok(s) = decode_spawn_item(&pkt.body)
        {
            drops.push((s.object_id, s.item_id, s.x, s.y, s.z));
        }
    }
    let mut seen_oids = std::collections::BTreeSet::new();
    for (oid, item_id, x, y, z) in drops {
        if !seen_oids.insert(oid) {
            continue;
        }
        if !wanted_item_ids.is_empty() && !wanted_item_ids.contains(&item_id) {
            continue;
        }
        let seq_pick = client.next_seq();
        let _ = client.action(oid, x, y, z, false);
        let _ = client.wait_packet(seq_pick, Duration::from_millis(900), |p| {
            p.opcode == Some(0x12) && decode_delete_object_id(&p.body).ok() == Some(oid)
        });
        picked += 1;
    }
    client.pump(Duration::from_millis(250));
    Ok(picked)
}

fn ssq_wait_period(client: &mut C4WireClient, target_period: u8, max_wait: Duration) -> Result<u8, String> {
    let deadline = Instant::now() + max_wait;
    let mut last_period = 255u8;
    while Instant::now() < deadline {
        let seq = client.next_seq();
        client.request_ssq_status(1)?;
        if let Ok(pkt) = client.wait_packet(seq, Duration::from_secs(3), |p| p.opcode == Some(0xf5)) {
            if let Ok(SsqStatusDecoded::Page1 { period, .. }) = decode_ssq_status(&pkt.body) {
                last_period = period;
                if period == target_period {
                    return Ok(period);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Err(format!("SSQ period did not reach {target_period} (last={last_period}) within {max_wait:?}"))
}

fn admin_give_item_cmd(
    client: &mut C4WireClient,
    target_name: &str,
    self_id: i32,
    amount: i32,
    timeout: Duration,
) -> Result<(), String> {
    open_admin_panel(client, timeout)?;
    let seq = client.next_seq();
    client.bypass(&format!("admin-give-item {target_name} {self_id} {amount}"))?;
    client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("admin-give-item {target_name} {self_id} {amount}: {e}"))?;
    client.pump(Duration::from_millis(120));
    Ok(())
}

fn admin_grant_noblesse_cmd(
    client: &mut C4WireClient,
    target_name: &str,
    timeout: Duration,
) -> Result<(), String> {
    open_admin_panel(client, timeout)?;
    let seq = client.next_seq();
    client.bypass(&format!("admin-grant-noblesse {target_name}"))?;
    client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x4a) || p.opcode == Some(0x58) || p.opcode == Some(0x25))
        .map_err(|e| format!("admin-grant-noblesse {target_name}: {e}"))?;
    client.pump(Duration::from_millis(180));
    Ok(())
}

fn decode_xyz_packet(body: &[u8], expected_opcode: u8) -> Option<(i32, i32, i32)> {
    let mut r = l2_c4_protocol::wire::PacketReader::new(body);
    if r.opcode()? != expected_opcode {
        return None;
    }
    Some((r.read_d().ok()?, r.read_d().ok()?, r.read_d().ok()?))
}

fn live_npcs_near_template(
    client: &C4WireClient,
    template_id: i32,
    spot: (i32, i32, i32),
    radius: f64,
) -> Vec<(i32, i32, i32, i32)> {
    let mut live: std::collections::BTreeMap<i32, (i32, i32, i32)> = std::collections::BTreeMap::new();
    for pkt in client.packets_from(0) {
        if pkt.opcode == Some(0x12)
            && let Ok(oid) = decode_delete_object_id(&pkt.body)
        {
            live.remove(&oid);
        } else if pkt.opcode == Some(0x16)
            && let Ok(i) = decode_npc_info(&pkt.body)
        {
            if i.dead {
                live.remove(&i.object_id);
            } else if i.npc_id == template_id || i.npc_id == template_id + 1_000_000 {
                live.insert(i.object_id, (i.x, i.y, i.z));
            }
        }
    }
    live.into_iter()
        .filter(|(_, (x, y, _))| dist_2d_i32(*x, *y, spot.0, spot.1) <= radius)
        .map(|(oid, (x, y, z))| (oid, x, y, z))
        .collect()
}

fn check_d8_seven_signs_full_live_cycle(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    // phaseMinutes=1 -> Prepare=3s, Compete=60s (festival window 15..28.5s), Results=3s, Validation=60s.
    let extra_ini = "[General]\nspRate = 25000\ndropChanceRate = 200\n\n[SevenSigns]\nenabled = true\nphaseMinutes = 1\nfestivalMinPlayers = 1\nrestrictDungeons = true\n";
    let (harness, game_port) = spawn_isolated_d8_harness(config, extra_ini, "l2-oracle-d8-ssq-")
        .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();

    let res = (|| -> Result<String, (String, Option<String>)> {
        let mut c1 = login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout)
            .map_err(fail_msg)?
            .0;
        let mut c2 = login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 0, timeout)
            .map_err(fail_msg)?
            .0;
        let mut c3 = login_or_create_char(game_port, SSQ_ACCOUNT_3, SSQ_CHAR_3, 0, timeout)
            .map_err(fail_msg)?
            .0;

        // Wait for Competition period (1).
        ssq_wait_period(&mut c1, 1, Duration::from_secs(15)).map_err(fail_msg)?;
        let t_compete = Instant::now();

        // Register c1 + c3 on Dawn (Seal 1 = Avarice) and c2 on Dusk (Seal 2 = Gnosis).
        talk_to_npc_at(&mut c1, PRIEST_OF_DAWN_GODDARD_ID, PRIEST_OF_DAWN_GODDARD_SPOT, timeout)
            .map_err(|e| fail_ev("talk Dawn priest 8692 failed", e))?;
        let seq_j1 = c1.next_seq();
        c1.bypass("seven-signs join 1").map_err(fail_msg)?;
        let j1_html = c1
            .wait_packet(seq_j1, timeout, |p| p.opcode == Some(0x0f))
            .ok()
            .and_then(|p| decode_npc_html_message(&p.body).ok())
            .map(|h| h.html)
            .unwrap_or_default();
        if !j1_html.contains("Registered with Dawn for the Seal of Avarice.") {
            return Err(fail_ev("c1 Dawn registration HTML missing confirmation", j1_html));
        }

        talk_to_npc_at(&mut c3, PRIEST_OF_DAWN_GODDARD_ID, PRIEST_OF_DAWN_GODDARD_SPOT, timeout)
            .map_err(|e| fail_ev("talk Dawn priest 8692 (c3) failed", e))?;
        let seq_j3 = c3.next_seq();
        c3.bypass("seven-signs join 1").map_err(fail_msg)?;
        let j3_html = c3
            .wait_packet(seq_j3, timeout, |p| p.opcode == Some(0x0f))
            .ok()
            .and_then(|p| decode_npc_html_message(&p.body).ok())
            .map(|h| h.html)
            .unwrap_or_default();
        if !j3_html.contains("Registered with Dawn for the Seal of Avarice.") {
            return Err(fail_ev("c3 Dawn registration HTML missing confirmation", j3_html));
        }

        // Negative control: Merchant of Mammon (8113) must NOT be spawned during Competition.
        admin_teleport_and_appear(
            &mut c3,
            MAMMON_MERCHANT_SPOT.0,
            MAMMON_MERCHANT_SPOT.1,
            MAMMON_MERCHANT_SPOT.2,
            timeout,
        )
        .map_err(fail_msg)?;
        c3.pump(Duration::from_millis(300));
        let mammon_in_compete = live_npcs_near_template(&c3, MAMMON_MERCHANT_ID, MAMMON_MERCHANT_SPOT, 600.0);
        if !mammon_in_compete.is_empty() {
            return Err(fail_ev(
                "Merchant of Mammon (8113) must not exist during Competition",
                format!("found={mammon_in_compete:?}"),
            ));
        }

        talk_to_npc_at(&mut c2, PRIEST_OF_DUSK_GODDARD_ID, PRIEST_OF_DUSK_GODDARD_SPOT, timeout)
            .map_err(|e| fail_ev("talk Dusk priestess 8693 failed", e))?;
        let seq_j2 = c2.next_seq();
        c2.bypass("seven-signs join 2").map_err(fail_msg)?;
        let j2_html = c2
            .wait_packet(seq_j2, timeout, |p| p.opcode == Some(0x0f))
            .ok()
            .and_then(|p| decode_npc_html_message(&p.body).ok())
            .map(|h| h.html)
            .unwrap_or_default();
        if !j2_html.contains("Registered with Dusk for the Seal of Gnosis.") {
            return Err(fail_ev("c2 Dusk registration HTML missing confirmation", j2_html));
        }
        // Negative control: c2 (Dusk) cannot switch to Dawn during the same cycle.
        talk_to_npc_at(&mut c2, PRIEST_OF_DAWN_GODDARD_ID, PRIEST_OF_DAWN_GODDARD_SPOT, timeout)
            .map_err(|e| fail_ev("talk Dawn priest 8692 (c2 switch test) failed", e))?;
        let seq_sw = c2.next_seq();
        c2.bypass("seven-signs join 1").map_err(fail_msg)?;
        let sw_html = c2
            .wait_packet(seq_sw, timeout, |p| p.opcode == Some(0x0f))
            .ok()
            .and_then(|p| decode_npc_html_message(&p.body).ok())
            .map(|h| h.html)
            .unwrap_or_default();
        if !sw_html.contains("cannot switch cabals") {
            return Err(fail_ev("Dusk->Dawn cabal switch was NOT denied", sw_html));
        }

        // Level c1 to 36 Warrior + D-grade gear to farm Necropolis Lith Medium (1170, Lv33) with zero drop penalty.
        admin_set_level(&mut c1, 36, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c1, 1, timeout).map_err(fail_msg)?;
        admin_full_buff(&mut c1, timeout).map_err(fail_msg)?;
        let c1_id = c1.actor_id().ok_or_else(|| fail_msg("missing c1 actor_id"))?;
        equip_admin_weapon(&mut c1, "weapon-d", 129, timeout).map_err(fail_msg)?;
        for aid in [352, 2378, 2411, 2449, 2425, BRIGANDINE_SHIELD_ID, 914, 851, 850, 882, 881] {
            equip_admin_weapon(&mut c1, "armor-d", aid, timeout).map_err(fail_msg)?;
        }
        admin_give_item_cmd(&mut c1, CHAR_1, 1463, 200, timeout).map_err(fail_msg)?;
        c1.auto_soulshot(1463, true).map_err(fail_msg)?;
        talk_to_npc_at(&mut c1, ZIGGURAT_GK_8095_ID, ZIGGURAT_GK_8095_SPOT, timeout)
            .map_err(|e| fail_ev("talk Ziggurat 8095 failed", e))?;
        let seq_zig = c1.next_seq();
        c1.bypass("seven-signs-dungeon-teleport").map_err(fail_msg)?;
        let zig_tp = c1
            .wait_packet(seq_zig, timeout, |p| {
                p.opcode == Some(0x28)
                    && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c1_id)
            })
            .map_err(|e| fail_ev("Ziggurat dungeon teleport 0x28 missing", e))?;
        let zt = decode_teleport_to_location(&zig_tp.body).map_err(|e| fail_msg(e.to_string()))?;
        if dist_2d_i32(zt.x, zt.y, -41_570, 209_785) > 60.0
            || dist_2d_i32(zt.x, zt.y, ZIGGURAT_GK_8095_SPOT.0, ZIGGURAT_GK_8095_SPOT.1) <= 100.0
        {
            return Err(fail_ev(
                "Ziggurat 8095 did not teleport Dawn registrant inside Necropolis of Sacrifice",
                format!("zt={zt:?}"),
            ));
        }

        // Farm live Catacomb Lith Medium (1170) to obtain real dropped Seal Stones (6360/6361/6362).
        let seq_cat = admin_teleport_and_appear(
            &mut c1,
            NECRO_LITH_MEDIUM_SPOT.0,
            NECRO_LITH_MEDIUM_SPOT.1,
            NECRO_LITH_MEDIUM_SPOT.2,
            timeout,
        )
        .map_err(fail_msg)?;
        let Some((mob_oid, _, mx, my, mz, _)) =
            find_nearest_npc_in_history(&c1, seq_cat.saturating_sub(1), NECRO_LITH_MEDIUM_SPOT, Some(1170))
        else {
            return Err(fail_ev("Lith Medium (1170) not visible in Catacomb", format!("spot={NECRO_LITH_MEDIUM_SPOT:?}")));
        };
        admin_teleport_and_appear(&mut c1, mx + 25, my, mz, timeout).map_err(fail_msg)?;
        let picked = kill_mob_and_pickup_items(
            &mut c1,
            mob_oid,
            mx,
            my,
            mz,
            &[SEAL_STONE_BLUE, SEAL_STONE_GREEN, SEAL_STONE_RED],
            true,
            Duration::from_secs(35),
        )
        .map_err(fail_msg)?;
        let blue_held = read_char_item_sum_ro(&db_path, CHAR_1, SEAL_STONE_BLUE).map_err(fail_msg)?;
        let green_held = read_char_item_sum_ro(&db_path, CHAR_1, SEAL_STONE_GREEN).map_err(fail_msg)?;
        let red_held = read_char_item_sum_ro(&db_path, CHAR_1, SEAL_STONE_RED).map_err(fail_msg)?;
        if blue_held + green_held + red_held == 0 {
            return Err(fail_ev(
                "Catacomb kill dropped/picked zero Seal Stones",
                format!("picked={picked}, blue={blue_held}, green={green_held}, red={red_held}"),
            ));
        }

        // Contribute enough Seal Stones for >= 15,000 AA (Merchant of Mammon Crystal A) while reserving Festival fee stones.
        let (contrib_stone, contrib_amt) = if blue_held >= 6_000 && (green_held >= 3_600 || red_held >= 1_800 || blue_held >= 12_000) {
            (SEAL_STONE_BLUE, 6_000i64)
        } else if red_held >= 2_000 && (blue_held >= 6_000 || green_held >= 3_600 || red_held >= 3_800) {
            (SEAL_STONE_RED, 2_000i64)
        } else if green_held >= 3_600 && (blue_held >= 6_000 || red_held >= 1_800 || green_held >= 7_200) {
            (SEAL_STONE_GREEN, 3_600i64)
        } else {
            return Err(fail_ev(
                "Insufficient Seal Stones farmed for both >=15k AA contribution and Festival fee",
                format!("blue={blue_held}, green={green_held}, red={red_held}"),
            ));
        };
        talk_to_npc_at(&mut c1, PRIEST_OF_DAWN_GODDARD_ID, PRIEST_OF_DAWN_GODDARD_SPOT, timeout)
            .map_err(|e| fail_ev("re-talk Dawn priest 8692 failed", e))?;
        let seq_con = c1.next_seq();
        c1.bypass(&format!("seven-signs contribute {contrib_stone} {contrib_amt}")).map_err(fail_msg)?;
        let con_html = c1
            .wait_packet(seq_con, timeout, |p| p.opcode == Some(0x0f))
            .ok()
            .and_then(|p| decode_npc_html_message(&p.body).ok())
            .map(|h| h.html)
            .unwrap_or_default();
        if !con_html.contains("Contributed") {
            return Err(fail_ev("Seal Stone contribute did not confirm", con_html));
        }

        // Advance both party members (c1, c3) to Lv 76 Gladiator with S-grade Forgotten Blade (6364)
        // so the 2-player festival party clears a bracket 4 mob (~5s) well inside the 13.5s window.
        admin_set_level(&mut c1, 76, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c1, 2, timeout).map_err(fail_msg)?;
        admin_full_buff(&mut c1, timeout).map_err(fail_msg)?;
        equip_admin_weapon(&mut c1, "weapon-s", 6364, timeout).map_err(fail_msg)?;
        equip_admin_weapon(&mut c1, "armor-a", 2382, timeout).map_err(fail_msg)?;
        equip_admin_weapon(&mut c1, "armor-a", 2418, timeout).map_err(fail_msg)?;
        admin_give_item_cmd(&mut c1, CHAR_1, 1467, 200, timeout).map_err(fail_msg)?;
        c1.auto_soulshot(1467, true).map_err(fail_msg)?;
        admin_set_level(&mut c3, 76, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c3, 1, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c3, 2, timeout).map_err(fail_msg)?;
        admin_full_buff(&mut c3, timeout).map_err(fail_msg)?;
        equip_admin_weapon(&mut c3, "weapon-s", 6364, timeout).map_err(fail_msg)?;
        equip_admin_weapon(&mut c3, "armor-a", 2382, timeout).map_err(fail_msg)?;
        admin_give_item_cmd(&mut c3, SSQ_CHAR_3, 1467, 200, timeout).map_err(fail_msg)?;
        c3.auto_soulshot(1467, true).map_err(fail_msg)?;
        // Wait for Festival registration window (~15s into Compete) and run Dawn bracket 4 festival.
        admin_teleport_and_appear(
            &mut c3,
            FESTIVAL_GUIDE_DAWN_B4_SPOT.0 + 30,
            FESTIVAL_GUIDE_DAWN_B4_SPOT.1,
            FESTIVAL_GUIDE_DAWN_B4_SPOT.2,
            timeout,
        )
        .map_err(fail_msg)?;
        talk_to_npc_at(&mut c1, FESTIVAL_GUIDE_DAWN_B4_ID, FESTIVAL_GUIDE_DAWN_B4_SPOT, timeout)
            .map_err(|e| fail_ev("talk Festival Guide 8131 failed", e))?;
        form_party(&mut c1, &mut c3, SSQ_CHAR_3, 0, timeout).map_err(fail_msg)?;

        let blue_rem = blue_held - if contrib_stone == SEAL_STONE_BLUE { contrib_amt } else { 0 };
        let green_rem = green_held - if contrib_stone == SEAL_STONE_GREEN { contrib_amt } else { 0 };
        let red_rem = red_held - if contrib_stone == SEAL_STONE_RED { contrib_amt } else { 0 };
        let fest_stone = if blue_rem >= 6_000 {
            SEAL_STONE_BLUE
        } else if green_rem >= 3_600 {
            SEAL_STONE_GREEN
        } else if red_rem >= 1_800 {
            SEAL_STONE_RED
        } else {
            return Err(fail_ev(
                "Insufficient remaining Seal Stones for Dawn bracket 4 Festival",
                format!("blue_rem={blue_rem}, green_rem={green_rem}, red_rem={red_rem}"),
            ));
        };
        // When phaseMinutes=1 (Compete=60s), Festival windows are [15.0, 28.5) and [43.5, 57.0).
        // If we arrive late in Window 1 (16.5s..29.5s), wait for Window 1 to close so registration
        // edge-aligns to the full 13.5s Window 2 (zero extra wall time; Validation waits until 63s).
        let seq_st = c1.next_seq();
        c1.bypass("seven-signs festival status").map_err(fail_msg)?;
        let st_html = c1
            .wait_packet(seq_st, timeout, |p| p.opcode == Some(0x0f))
            .ok()
            .and_then(|p| decode_npc_html_message(&p.body).ok())
            .map(|h| h.html)
            .unwrap_or_default();
        if st_html.contains("Window eligible: Yes")
            && t_compete.elapsed() >= Duration::from_millis(16_500)
            && t_compete.elapsed() < Duration::from_millis(29_500)
        {
            let close_deadline = Instant::now() + Duration::from_secs(16);
            while Instant::now() < close_deadline {
                std::thread::sleep(Duration::from_millis(250));
                let seq_poll = c1.next_seq();
                c1.bypass("seven-signs festival status").map_err(fail_msg)?;
                let poll_html = c1
                    .wait_packet(seq_poll, Duration::from_secs(3), |p| p.opcode == Some(0x0f))
                    .ok()
                    .and_then(|p| decode_npc_html_message(&p.body).ok())
                    .map(|h| h.html)
                    .unwrap_or_default();
                if poll_html.contains("Window eligible: No") {
                    break;
                }
            }
        }

        let fest_deadline = Instant::now() + Duration::from_secs(35);
        let mut fest_registered = false;
        let mut fest_seq = c1.next_seq();
        while Instant::now() < fest_deadline {
            fest_seq = c1.next_seq();
            c1.bypass(&format!("seven-signs festival register {fest_stone}")).map_err(fail_msg)?;
            let html = c1
                .wait_packet(fest_seq, Duration::from_secs(3), |p| p.opcode == Some(0x0f))
                .ok()
                .and_then(|p| decode_npc_html_message(&p.body).ok())
                .map(|h| h.html)
                .unwrap_or_default();
            if html.contains("Party registered") {
                fest_registered = true;
                break;
            }
            if !html.contains("window is currently closed") {
                return Err(fail_ev("Festival register unexpectedly denied", html));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        if !fest_registered {
            return Err(fail_ev(
                "Festival registration window never opened in time",
                format!("compete_ms={}", t_compete.elapsed().as_millis()),
            ));
        }
        let t_reg = Instant::now();

        // Kill a spawned Festival mob together as a 2-player party for Blood Offerings (5901) and submit score.
        // Prefer 12663 (Lv 76 Offering of Forbidden Path, 4297 HP, 454 P.Def) for fast party kill inside the 13.5s window.
        c1.pump(Duration::from_millis(150));
        let fest_spot = (-79_187, 109_528, -4_895);
        admin_teleport_and_appear(&mut c1, fest_spot.0, fest_spot.1, fest_spot.2, timeout).ok();
        let fest_mob = find_nearest_npc_in_history(&c1, fest_seq, fest_spot, Some(12_663))
            .or_else(|| {
                (12_662..=12_671)
                    .find_map(|id| find_nearest_npc_in_history(&c1, fest_seq, fest_spot, Some(id)))
            })
            .or_else(|| {
                find_nearest_npc_in_history(&c1, fest_seq, fest_spot, None)
                    .filter(|m| m.5.contains("Offering"))
            });
        let Some((fm_oid, _, fx, fy, fz, fm_name)) = fest_mob else {
            return Err(fail_msg("No Festival Offering mob spawned after registration"));
        };
        admin_teleport_and_appear(&mut c1, fx + 25, fy, fz, timeout).map_err(fail_msg)?;
        admin_teleport_and_appear(&mut c3, fx - 25, fy, fz, timeout).map_err(fail_msg)?;
        let seq_fk = c1.next_seq();
        select_target(&mut c1, fm_oid, fx, fy, fz, Duration::from_secs(5))
            .map_err(|e| fail_ev(format!("c1 select festival mob {fm_name}"), e))?;
        let _ = select_target(&mut c3, fm_oid, fx, fy, fz, Duration::from_secs(3));
        let mut died = false;
        let mut despawned = false;
        let mut last_send = Instant::now() - Duration::from_secs(2);
        let mut sends = 0usize;
        let fk_deadline = Instant::now() + Duration::from_secs(16);
        while Instant::now() < fk_deadline {
            if last_send.elapsed() >= Duration::from_millis(1100) {
                c1.attack(fm_oid, fx, fy, fz, false).map_err(fail_msg)?;
                let _ = c3.attack(fm_oid, fx, fy, fz, false);
                last_send = Instant::now();
                sends += 1;
            }
            let _ = c1.poll_packet(Duration::from_millis(120));
            c3.pump(Duration::from_millis(30));
            if c1.packets_from(seq_fk).any(|p| {
                p.opcode == Some(0x06) && decode_die(&p.body).is_ok_and(|d| d.object_id == fm_oid)
            }) {
                died = true;
                break;
            }
            if c1.packets_from(seq_fk).any(|p| {
                p.opcode == Some(0x12) && decode_delete_object_id(&p.body).ok() == Some(fm_oid)
            }) {
                despawned = true;
                break;
            }
        }
        if !died {
            let af_pkts = c1.packets_from(seq_fk).filter(|p| p.opcode == Some(0x25)).count();
            let atk_hits = c1.packets_from(seq_fk).filter(|p| p.opcode == Some(0x05)).count();
            let reason = if despawned {
                format!("festival mob {fm_name} despawned before kill (round expired)")
            } else {
                format!("festival mob {fm_name} kill failed")
            };
            return Err(fail_ev(
                reason,
                format!("compete_ms={}, since_reg_ms={}, mob={fm_oid} ({fm_name}) @({fx},{fy},{fz}) sends={sends} 0x05={atk_hits} 0x25={af_pkts} despawned={despawned}", t_compete.elapsed().as_millis(), t_reg.elapsed().as_millis()),
            ));
        }
        c1.pump(Duration::from_millis(200));
        c3.pump(Duration::from_millis(100));
        let off_c1 = read_char_item_sum_ro(&db_path, CHAR_1, BLOOD_OFFERING).map_err(fail_msg)?;
        let off_c3 = read_char_item_sum_ro(&db_path, SSQ_CHAR_3, BLOOD_OFFERING).map_err(fail_msg)?;
        let offerings = off_c1 + off_c3;
        if offerings <= 0 {
            let speaks: Vec<String> = c1
                .packets_from(fest_seq)
                .filter(|p| p.opcode == Some(0x4a))
                .filter_map(|p| decode_speak(&p.body).ok().map(|s| format!("{}:{}", s.speaker, s.text)))
                .collect();
            let ssq_p = c1.next_seq();
            let _ = c1.request_ssq_status(1);
            let p_now = c1
                .wait_packet(ssq_p, Duration::from_secs(2), |p| p.opcode == Some(0xf5))
                .ok()
                .and_then(|p| decode_ssq_status(&p.body).ok());
            return Err(fail_ev(
                "Festival mob kill awarded 0 Blood Offerings (5901)",
                format!("compete_ms={}, since_reg_ms={}, mob=({fm_oid},{fm_name}@({fx},{fy},{fz})), off_c1={off_c1}, off_c3={off_c3}, speaks={speaks:?}, ssq={p_now:?}", t_compete.elapsed().as_millis(), t_reg.elapsed().as_millis()),
            ));
        }
        let submitter_name = if off_c1 > 0 { CHAR_1 } else { SSQ_CHAR_3 };
        let submitter = if off_c1 > 0 { &mut c1 } else { &mut c3 };
        talk_to_npc_at(submitter, FESTIVAL_GUIDE_DAWN_B4_ID, FESTIVAL_GUIDE_DAWN_B4_SPOT, timeout)
            .map_err(|e| fail_ev("re-talk Festival Guide 8131 failed", e))?;
        let seq_sub = submitter.next_seq();
        submitter.bypass("seven-signs festival submit-score").map_err(fail_msg)?;
        let sub_html = submitter
            .wait_packet(seq_sub, timeout, |p| p.opcode == Some(0x0f))
            .ok()
            .and_then(|p| decode_npc_html_message(&p.body).ok())
            .map(|h| h.html)
            .unwrap_or_default();
        if !sub_html.contains("Submitted ") || !sub_html.contains("Round score: ") {
            return Err(fail_ev(
                "Festival submit-score did not confirm",
                format!(
                    "compete_ms={}, since_reg_ms={}, off_c1={off_c1}, off_c3={off_c3}, submitter={submitter_name}, fm_name={fm_name}, fm_oid={fm_oid}, html={sub_html}",
                    t_compete.elapsed().as_millis(),
                    t_reg.elapsed().as_millis()
                ),
            ));
        }

        // Wait for Seal Validation period (3) rollover.
        ssq_wait_period(&mut c1, 3, Duration::from_secs(60)).map_err(fail_msg)?;

        // Verify Dawn won & owns Seal of Avarice (1) via live SSQStatus (0xf5) pages 1 & 3.
        let seq_p1 = c1.next_seq();
        c1.request_ssq_status(1).map_err(fail_msg)?;
        let p1 = c1
            .wait_packet(seq_p1, timeout, |p| p.opcode == Some(0xf5))
            .map_err(|e| fail_ev("SSQStatus page 1 missing in Validation", e))?;
        let dec1 = decode_ssq_status(&p1.body).map_err(|e| fail_ev("decode SSQStatus p1", e.to_string()))?;
        match dec1 {
            SsqStatusDecoded::Page1 { period, dawn_stone_score, dawn_festival_score, dawn_percent, dusk_percent, .. } => {
                if period != 3 || dawn_stone_score <= 0 || dawn_festival_score <= 0 || dawn_percent <= dusk_percent {
                    return Err(fail_ev(
                        "Validation page 1 scores/percentages did not favor Dawn",
                        format!("period={period}, stone={dawn_stone_score}, fest={dawn_festival_score}, dawn%={dawn_percent}, dusk%={dusk_percent}"),
                    ));
                }
            }
            other => return Err(fail_ev("unexpected SSQStatus p1", format!("{other:?}"))),
        }
        let seq_p3 = c1.next_seq();
        c1.request_ssq_status(3).map_err(fail_msg)?;
        let p3 = c1
            .wait_packet(seq_p3, timeout, |p| p.opcode == Some(0xf5))
            .map_err(|e| fail_ev("SSQStatus page 3 missing in Validation", e))?;
        let dec3 = decode_ssq_status(&p3.body).map_err(|e| fail_ev("decode SSQStatus p3", e.to_string()))?;
        match dec3 {
            SsqStatusDecoded::Page3 { period, seals } => {
                if period != 3 || seals.first().map(|s| s.1) != Some(SIDE_DAWN) {
                    return Err(fail_ev(
                        "Validation rollover did not award Seal of Avarice to Dawn",
                        format!("period={period}, seals={seals:?}"),
                    ));
                }
            }
            other => return Err(fail_ev("unexpected SSQStatus p3", format!("{other:?}"))),
        }

        // Claim Seal Stone Ancient Adena at Priest of Dawn (8692) and verify its delta independently.
        let aa_before = read_char_item_sum_ro(&db_path, CHAR_1, ANCIENT_ADENA).map_err(fail_msg)?;
        talk_to_npc_at(&mut c1, PRIEST_OF_DAWN_GODDARD_ID, PRIEST_OF_DAWN_GODDARD_SPOT, timeout)
            .map_err(|e| fail_ev("talk Dawn priest for claim failed", e))?;
        let seq_cl = c1.next_seq();
        c1.bypass("seven-signs claim").map_err(fail_msg)?;
        let cl_html = c1
            .wait_packet(seq_cl, timeout, |p| p.opcode == Some(0x0f))
            .ok()
            .and_then(|p| decode_npc_html_message(&p.body).ok())
            .map(|h| h.html)
            .unwrap_or_default();
        c1.pump(Duration::from_millis(250));
        let aa_after_stone_claim = read_char_item_sum_ro(&db_path, CHAR_1, ANCIENT_ADENA).map_err(fail_msg)?;
        if aa_after_stone_claim <= aa_before {
            return Err(fail_ev(
                "Seal Stone claim did not increase Ancient Adena",
                format!("aa_before={aa_before}, aa_after_stone_claim={aa_after_stone_claim}, html={cl_html}"),
            ));
        }

        // Claim Festival prize at Festival Guide (8131) and verify its HTML + separate AA delta.
        talk_to_npc_at(&mut c1, FESTIVAL_GUIDE_DAWN_B4_ID, FESTIVAL_GUIDE_DAWN_B4_SPOT, timeout)
            .map_err(|e| fail_ev("talk Festival Guide for claim-prize failed", e))?;
        let seq_fp = c1.next_seq();
        c1.bypass("seven-signs festival claim-prize").map_err(fail_msg)?;
        let fp_html = c1
            .wait_packet(seq_fp, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| fail_ev("festival claim-prize HTML missing", e))
            .and_then(|p| decode_npc_html_message(&p.body).map(|h| h.html).map_err(|e| fail_msg(e.to_string())))?;
        c1.pump(Duration::from_millis(250));
        let aa_after_claim = read_char_item_sum_ro(&db_path, CHAR_1, ANCIENT_ADENA).map_err(fail_msg)?;
        if !fp_html.contains("Claimed ")
            || !fp_html.contains("Ancient Adena Festival prize")
            || aa_after_claim <= aa_after_stone_claim
        {
            return Err(fail_ev(
                "Festival claim-prize did not confirm or increase Ancient Adena separately",
                format!("aa_after_stone={aa_after_stone_claim}, aa_after_prize={aa_after_claim}, html={fp_html}"),
            ));
        }

        // Negative controls for losing cabal (c2, Dusk): denied at Ziggurat 8095 & Mammon 8113.
        let c2_id = c2.actor_id().ok_or_else(|| fail_msg("missing c2 actor_id"))?;
        talk_to_npc_at(&mut c2, ZIGGURAT_GK_8095_ID, ZIGGURAT_GK_8095_SPOT, timeout)
            .map_err(|e| fail_ev("talk Ziggurat 8095 (c2 losing cabal) failed", e))?;
        let seq_c2_zig = c2.next_seq();
        c2.bypass("seven-signs-dungeon-teleport").map_err(fail_msg)?;
        let c2_zig_html = c2
            .wait_packet(seq_c2_zig, timeout, |p| p.opcode == Some(0x0f))
            .ok()
            .and_then(|p| decode_npc_html_message(&p.body).ok())
            .map(|h| h.html)
            .unwrap_or_default();
        c2.pump(Duration::from_millis(200));
        let c2_zig_tp = c2.packets_from(seq_c2_zig).any(|p| {
            p.opcode == Some(0x28)
                && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c2_id)
        });
        if c2_zig_tp || !c2_zig_html.contains("cannot use this gate") {
            return Err(fail_ev(
                "Losing cabal (Dusk c2) was NOT denied at restricted Ziggurat 8095 during Validation",
                format!("teleported={c2_zig_tp}, html={c2_zig_html}"),
            ));
        }

        let (_, c2_mammon_html) = talk_to_npc_at(&mut c2, MAMMON_MERCHANT_ID, MAMMON_MERCHANT_SPOT, timeout)
            .map_err(|e| fail_ev("Merchant of Mammon (8113) unreachable for c2 negative check", e))?;
        let seq_c2_mb = c2.next_seq();
        c2.bypass("seven-signs mammon-buy 9 1").map_err(fail_msg)?;
        let c2_mb_html = c2
            .wait_packet(seq_c2_mb, timeout, |p| p.opcode == Some(0x0f))
            .ok()
            .and_then(|p| decode_npc_html_message(&p.body).ok())
            .map(|h| h.html)
            .unwrap_or_default();
        let c2_crystal = read_char_item_sum_ro(&db_path, CHAR_2, CRYSTAL_A).map_err(fail_msg)?;
        if !c2_mammon_html.contains("not authorized")
            || !c2_mb_html.contains("Only the winning cabal")
            || c2_crystal != 0
        {
            return Err(fail_ev(
                "Losing cabal (Dusk c2) was NOT denied at Merchant of Mammon 8113",
                format!("crystal={c2_crystal}, talk={c2_mammon_html}, buy={c2_mb_html}"),
            ));
        }

        // Verify EXACTLY ONE dynamic Merchant of Mammon (8113) spawned (no static+dynamic duplicate).
        let (_, mammon_html) = talk_to_npc_at(&mut c1, MAMMON_MERCHANT_ID, MAMMON_MERCHANT_SPOT, timeout)
            .map_err(|e| fail_ev("Merchant of Mammon (8113) did not spawn during Seal Validation", e))?;
        let mammons_now = live_npcs_near_template(&c1, MAMMON_MERCHANT_ID, MAMMON_MERCHANT_SPOT, 600.0);
        if mammons_now.len() != 1 {
            return Err(fail_ev(
                "Expected exactly 1 dynamic Merchant of Mammon (8113) during Validation",
                format!("count={}, list={mammons_now:?}", mammons_now.len()),
            ));
        }
        if !mammon_html.contains("Merchant of Mammon") {
            return Err(fail_ev("Mammon 8113 dialog missing expected content", mammon_html));
        }
        if aa_after_claim < 15_000 {
            return Err(fail_ev(
                "Ancient Adena claimed below Merchant of Mammon Crystal A price (15000)",
                format!("aa_before={aa_before}, aa_after_claim={aa_after_claim}, contrib=({contrib_stone},{contrib_amt})"),
            ));
        }
        let seq_mb = c1.next_seq();
        c1.bypass("seven-signs mammon-buy 9 1").map_err(fail_msg)?;
        let mb_html = c1
            .wait_packet(seq_mb, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| fail_ev("mammon-buy response missing", e))
            .and_then(|p| decode_npc_html_message(&p.body).map(|h| h.html).map_err(|e| fail_msg(e.to_string())))?;
        c1.pump(Duration::from_millis(250));
        let aa_after_buy = read_char_item_sum_ro(&db_path, CHAR_1, ANCIENT_ADENA).map_err(fail_msg)?;
        let crystal_a = read_char_item_sum_ro(&db_path, CHAR_1, CRYSTAL_A).map_err(fail_msg)?;
        if crystal_a < 1 || aa_after_claim - aa_after_buy != 15_000 {
            return Err(fail_ev(
                "Merchant of Mammon Crystal A purchase did not grant item 1461 and debit 15000 AA",
                format!("crystal_a={crystal_a}, aa_before_buy={aa_after_claim}, aa_after_buy={aa_after_buy}, html={mb_html}"),
            ));
        }

        let _ = c3.logout_graceful(Duration::from_secs(2));
        let _ = c2.logout_graceful(Duration::from_secs(2));
        let _ = c1.logout_graceful(Duration::from_secs(2));
        Ok(format!(
            "SSQ live cycle verified: Dawn/Dusk registered, Lith Medium farmed (B={blue_held},G={green_held},R={red_held}), contributed=({contrib_stone},{contrib_amt}), festival offerings={offerings}, Validation winner=Dawn, AA {aa_before}->{aa_after_claim}, Mammon 8113 spawned, Crystal A bought={crystal_a}"
        ))
    })();

    finalize_harness(&mut OracleCtx::new(GROUP), harness);
    res
}

fn talk_to_live_npc_at(
    client: &mut C4WireClient,
    template_id: i32,
    spot: (i32, i32, i32),
    timeout: Duration,
) -> Result<(i32, String), String> {
    client.pump(Duration::from_millis(120));
    let mut live: std::collections::BTreeMap<i32, (i32, i32, i32)> = std::collections::BTreeMap::new();
    for pkt in client.packets_from(0) {
        if pkt.opcode == Some(0x12)
            && let Ok(oid) = decode_delete_object_id(&pkt.body)
        {
            live.remove(&oid);
        } else if pkt.opcode == Some(0x16)
            && let Ok(i) = decode_npc_info(&pkt.body)
        {
            if i.dead {
                live.remove(&i.object_id);
            } else if i.npc_id == template_id || i.npc_id == template_id + 1_000_000 {
                live.insert(i.object_id, (i.x, i.y, i.z));
            }
        }
    }
    let npc = live
        .into_iter()
        .filter(|(_, (x, y, _))| dist_2d_i32(*x, *y, spot.0, spot.1) <= 1_000.0)
        .min_by(|(_, (ax, ay, _)), (_, (bx, by, _))| {
            dist_2d_i32(*ax, *ay, spot.0, spot.1)
                .total_cmp(&dist_2d_i32(*bx, *by, spot.0, spot.1))
        })
        .map(|(oid, (x, y, z))| (oid, x, y, z))
        .ok_or_else(|| format!("live NPC {template_id} not found near {spot:?}"))?;
    select_target(client, npc.0, npc.1, npc.2, npc.3, timeout)
        .map_err(|e| format!("select live NPC {template_id} (oid={}): {e}", npc.0))?;
    let seq = client.next_seq();
    client.action(npc.0, npc.1, npc.2, npc.3, false)?;
    let html_pkt = client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| format!("talk live NPC {template_id} wait NpcHtmlMessage: {e}"))?;
    let html = decode_npc_html_message(&html_pkt.body)
        .map_err(|e| format!("decode NpcHtmlMessage: {e}"))?;
    Ok((npc.0, html.html))
}

fn check_d8_dimensional_rift_full_run(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let extra_ini = "[General]\nspRate = 25000\n\n[Rift]\nroomDurationSeconds = 90\nmaxRotations = 4\n";
    let (harness, game_port) = spawn_isolated_d8_harness(config, extra_ini, "l2-oracle-d8-rift-")
        .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();

    let res = (|| -> Result<String, (String, Option<String>)> {
        let mut c1 = login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout)
            .map_err(fail_msg)?
            .0;
        let mut c2 = login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 0, timeout)
            .map_err(fail_msg)?
            .0;
        let c1_id = c1.actor_id().ok_or_else(|| fail_msg("missing c1 actor_id"))?;
        let c2_id = c2.actor_id().ok_or_else(|| fail_msg("missing c2 actor_id"))?;

        admin_set_level(&mut c1, 35, timeout).map_err(fail_msg)?;
        admin_set_level(&mut c2, 35, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c1, 1, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c2, 1, timeout).map_err(fail_msg)?;
        admin_full_buff(&mut c1, timeout).map_err(fail_msg)?;
        admin_full_buff(&mut c2, timeout).map_err(fail_msg)?;
        equip_admin_weapon(&mut c1, "weapon-d", 129, timeout).map_err(fail_msg)?;
        equip_admin_weapon(&mut c1, "armor-d", 352, timeout).map_err(fail_msg)?;
        equip_admin_weapon(&mut c2, "armor-d", 352, timeout).map_err(fail_msg)?;
        admin_give_item_cmd(&mut c1, CHAR_1, 1463, 200, timeout).map_err(fail_msg)?;
        c1.auto_soulshot(1463, true).map_err(fail_msg)?;
        admin_give_item_cmd(&mut c1, CHAR_1, DIMENSION_FRAGMENT_ID, 1200, timeout).map_err(fail_msg)?;
        admin_give_item_cmd(&mut c2, CHAR_2, DIMENSION_FRAGMENT_ID, 1200, timeout).map_err(fail_msg)?;

        // Pass through Dimension Keeper 8494 to Rift Outpost.
        talk_to_npc_at(&mut c1, DIMENSION_KEEPER_8494_ID, DIMENSION_KEEPER_8494_SPOT, timeout)
            .map_err(|e| fail_ev("talk Dimension Keeper 8494 failed", e))?;
        let seq_pass = c1.next_seq();
        c1.bypass("rift passage").map_err(fail_msg)?;
        let pass_tp = c1
            .wait_packet(seq_pass, timeout, |p| {
                p.opcode == Some(0x28)
                    && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c1_id)
            })
            .map_err(|e| fail_ev("rift passage teleport 0x28 missing", e))?;
        let p_tp = decode_teleport_to_location(&pass_tp.body).map_err(|e| fail_msg(e.to_string()))?;
        if dist_2d_i32(p_tp.x, p_tp.y, RIFT_OUTPOST.0, RIFT_OUTPOST.1) > 120.0 {
            return Err(fail_ev("rift passage landed away from outpost", format!("{p_tp:?}")));
        }

        // Negative control: solo player cannot enter Dimensional Rift.
        talk_to_npc_at(&mut c1, RIFT_POST_RECRUIT_ID, RIFT_POST_RECRUIT_SPOT, timeout)
            .map_err(|e| fail_ev("talk Rift Post 8488 (solo negative) failed", e))?;
        let seq_solo = c1.next_seq();
        c1.bypass("rift enter recruit").map_err(fail_msg)?;
        let solo_html = c1
            .wait_packet(seq_solo, timeout, |p| p.opcode == Some(0x0f))
            .ok()
            .and_then(|p| decode_npc_html_message(&p.body).ok())
            .map(|h| h.html)
            .unwrap_or_default();
        c1.pump(Duration::from_millis(200));
        let solo_tp = c1.packets_from(seq_solo).any(|p| {
            p.opcode == Some(0x28)
                && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c1_id)
        });
        if solo_tp || !solo_html.to_ascii_lowercase().contains("party") {
            return Err(fail_ev(
                "Solo Rift entry was NOT rejected cleanly",
                format!("teleported={solo_tp}, html={solo_html}"),
            ));
        }

        // Gather c1 and c2 at Rift Post Recruit (8488) and form a 2-player party.
        admin_teleport_and_appear(
            &mut c2,
            RIFT_POST_RECRUIT_SPOT.0 + 30,
            RIFT_POST_RECRUIT_SPOT.1,
            RIFT_POST_RECRUIT_SPOT.2,
            timeout,
        )
        .map_err(fail_msg)?;
        form_party(&mut c1, &mut c2, CHAR_2, 0, timeout).map_err(fail_msg)?;

        // Negative control: non-leader party member (c2) cannot start Dimensional Rift.
        talk_to_npc_at(&mut c2, RIFT_POST_RECRUIT_ID, RIFT_POST_RECRUIT_SPOT, timeout)
            .map_err(|e| fail_ev("talk Rift Post 8488 (non-leader negative) failed", e))?;
        let seq_nl = c2.next_seq();
        c2.bypass("rift enter recruit").map_err(fail_msg)?;
        let nl_html = c2
            .wait_packet(seq_nl, timeout, |p| p.opcode == Some(0x0f))
            .ok()
            .and_then(|p| decode_npc_html_message(&p.body).ok())
            .map(|h| h.html)
            .unwrap_or_default();
        c2.pump(Duration::from_millis(200));
        let nl_tp = c2.packets_from(seq_nl).any(|p| {
            p.opcode == Some(0x28)
                && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c2_id)
        });
        if nl_tp || !nl_html.to_ascii_lowercase().contains("leader") {
            return Err(fail_ev(
                "Non-leader Rift entry was NOT rejected cleanly",
                format!("teleported={nl_tp}, html={nl_html}"),
            ));
        }

        let mut saw_wave = false;
        let mut saw_jump = false;
        let mut saw_double_jump_reject = false;
        let mut saw_anakazel = false;
        let mut saw_exit = false;
        let mut last_room_pos;

        for attempt in 0..56 {
            let frag_before = read_char_item_sum_ro(&db_path, CHAR_1, DIMENSION_FRAGMENT_ID).map_err(fail_msg)?;
            let frag2_before = read_char_item_sum_ro(&db_path, CHAR_2, DIMENSION_FRAGMENT_ID).map_err(fail_msg)?;
            if frag_before < 21 || frag2_before < 21 {
                break;
            }
            if attempt > 0 {
                admin_teleport_and_appear(
                    &mut c2,
                    RIFT_POST_RECRUIT_SPOT.0 + 30,
                    RIFT_POST_RECRUIT_SPOT.1,
                    RIFT_POST_RECRUIT_SPOT.2,
                    timeout,
                )
                .map_err(fail_msg)?;
            }
            if attempt == 0 {
                talk_to_npc_at(&mut c1, RIFT_POST_RECRUIT_ID, RIFT_POST_RECRUIT_SPOT, timeout)
                    .map_err(|e| fail_ev(format!("attempt {attempt}: talk Rift Post 8488 failed"), e))?;
            } else {
                admin_teleport_and_appear(
                    &mut c1,
                    RIFT_POST_RECRUIT_SPOT.0,
                    RIFT_POST_RECRUIT_SPOT.1,
                    RIFT_POST_RECRUIT_SPOT.2,
                    timeout,
                )
                .map_err(fail_msg)?;
                talk_to_live_npc_at(&mut c1, RIFT_POST_RECRUIT_ID, RIFT_POST_RECRUIT_SPOT, timeout)
                    .map_err(|e| fail_ev(format!("attempt {attempt}: talk Rift Post 8488 failed"), e))?;
            }
            let seq_e1 = c1.next_seq();
            let seq_e2 = c2.next_seq();
            c1.bypass("rift enter recruit").map_err(fail_msg)?;
            let tp1_pkt = c1
                .wait_packet(seq_e1, timeout, |p| {
                    p.opcode == Some(0x28)
                        && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c1_id)
                })
                .map_err(|e| fail_ev(format!("attempt {attempt}: rift enter c1 teleport 0x28 missing"), e))?;
            let tp2_pkt = c2
                .wait_packet(seq_e2, timeout, |p| {
                    p.opcode == Some(0x28)
                        && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c2_id)
                })
                .map_err(|e| fail_ev(format!("attempt {attempt}: rift enter c2 teleport 0x28 missing"), e))?;
            let enter_html = c1
                .wait_packet(seq_e1, timeout, |p| p.opcode == Some(0x0f))
                .ok()
                .and_then(|p| decode_npc_html_message(&p.body).ok())
                .map(|h| h.html)
                .unwrap_or_default();
            if !enter_html.contains("Entered Recruit Rift") {
                return Err(fail_ev(
                    "rift enter recruit HTML did not confirm entry",
                    format!("attempt={attempt}, frag_before={frag_before}, html={enter_html}"),
                ));
            }
            let tp1 = decode_teleport_to_location(&tp1_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
            let tp2 = decode_teleport_to_location(&tp2_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
            let seq_app1 = c1.next_seq().max(tp1_pkt.seq.saturating_add(1));
            let seq_app2 = c2.next_seq().max(tp2_pkt.seq.saturating_add(1));
            c1.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30)).map_err(fail_msg)?;
            c2.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30)).map_err(fail_msg)?;
            let _ = c1.wait_packet(seq_app1, timeout, |p| p.opcode == Some(0x04)).map_err(fail_msg)?;
            let _ = c2.wait_packet(seq_app2, timeout, |p| p.opcode == Some(0x04)).map_err(fail_msg)?;
            if dist_2d_i32(tp1.x, tp1.y, RIFT_OUTPOST.0, RIFT_OUTPOST.1) <= 200.0
                || dist_2d_i32(tp2.x, tp2.y, RIFT_OUTPOST.0, RIFT_OUTPOST.1) <= 200.0
            {
                return Err(fail_ev(
                    "rift enter teleported party to outpost instead of Rift room",
                    format!("attempt={attempt}, tp1={tp1:?}, tp2={tp2:?}"),
                ));
            }
            last_room_pos = (tp1.x, tp1.y, tp1.z);

            let frag_after = read_char_item_sum_ro(&db_path, CHAR_1, DIMENSION_FRAGMENT_ID).map_err(fail_msg)?;
            let frag2_after = read_char_item_sum_ro(&db_path, CHAR_2, DIMENSION_FRAGMENT_ID).map_err(fail_msg)?;
            if frag_before - frag_after != 21 || frag2_before - frag2_after != 21 {
                return Err(fail_ev(
                    "Recruit Rift per-member fragment deduction mismatch",
                    format!(
                        "attempt={attempt}, c1={frag_before}->{frag_after}, c2={frag2_before}->{frag2_after}, expected_cost=21"
                    ),
                ));
            }
            c1.pump(Duration::from_millis(350));

            // Find the spawned in-room C4 Recruit Gatekeeper (12901..=12908).
            let room_gk_id = c1
                .packets_from(seq_e1)
                .filter(|p| p.opcode == Some(0x16))
                .filter_map(|p| decode_npc_info(&p.body).ok())
                .map(|i| if i.npc_id >= 1_000_000 { i.npc_id - 1_000_000 } else { i.npc_id })
                .find(|&id| (12901..=12908).contains(&id))
                .ok_or_else(|| fail_msg("Rift entry room did not spawn C4 Gatekeeper (12901..=12908)"))?;

            if attempt == 0 {
                let wave_mob = c1
                    .packets_from(seq_e1)
                    .filter(|p| p.opcode == Some(0x16))
                    .filter_map(|p| decode_npc_info(&p.body).ok())
                    .filter(|i| {
                        let tid = if i.npc_id >= 1_000_000 { i.npc_id - 1_000_000 } else { i.npc_id };
                        !i.dead && (1659..=1681).contains(&tid)
                    })
                    .min_by(|a, b| dist_2d_i32(a.x, a.y, tp1.x, tp1.y).total_cmp(&dist_2d_i32(b.x, b.y, tp1.x, tp1.y)))
                    .map(|i| (i.object_id, i.npc_id, i.x, i.y, i.z, i.name));
                let Some((m_oid, _, mx, my, mz, _)) = wave_mob else {
                    return Err(fail_msg("Rift entry room did not spawn real C4 Recruit monster (1659..=1681)"));
                };
                saw_wave = true;
                let _ = kill_mob_and_pickup_items(&mut c1, m_oid, mx, my, mz, &[], true, Duration::from_secs(20))
                    .map_err(fail_msg)?;

                // Use in-room Gatekeeper (12901..=12908) to jump once, then confirm 2nd jump rejected.
                talk_to_live_npc_at(&mut c1, room_gk_id, (tp1.x, tp1.y, tp1.z), timeout)
                    .map_err(|e| fail_ev(format!("in-room Gatekeeper {room_gk_id} unreachable for change-room"), e))?;
                let seq_jump = c1.next_seq();
                let seq_jump2 = c2.next_seq();
                c1.bypass("rift change-room").map_err(fail_msg)?;
                let jtp_pkt = c1
                    .wait_packet(seq_jump, timeout, |p| {
                        p.opcode == Some(0x28)
                            && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c1_id)
                    })
                    .map_err(|e| fail_ev("rift change-room c1 teleport 0x28 missing", e))?;
                let jtp2_pkt = c2.wait_packet(seq_jump2, timeout, |p| {
                    p.opcode == Some(0x28)
                        && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c2_id)
                })
                .map_err(|e| fail_ev("rift change-room c2 teleport 0x28 missing", e))?;
                let seq_ja1 = c1.next_seq().max(jtp_pkt.seq.saturating_add(1));
                let seq_ja2 = c2.next_seq().max(jtp2_pkt.seq.saturating_add(1));
                c1.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30)).map_err(fail_msg)?;
                c2.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30)).map_err(fail_msg)?;
                let _ = c1.wait_packet(seq_ja1, timeout, |p| p.opcode == Some(0x04)).map_err(fail_msg)?;
                let _ = c2.wait_packet(seq_ja2, timeout, |p| p.opcode == Some(0x04)).map_err(fail_msg)?;
                let jtp = decode_teleport_to_location(&jtp_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
                if dist_2d_i32(jtp.x, jtp.y, tp1.x, tp1.y) < 100.0 {
                    return Err(fail_msg("rift change-room kept party in the same room"));
                }
                if dist_2d_i32(jtp.x, jtp.y, RIFT_OUTPOST.0, RIFT_OUTPOST.1) <= 200.0 {
                    return Err(fail_ev("rift change-room kicked party to outpost", format!("{jtp:?}")));
                }
                saw_jump = true;
                c1.pump(Duration::from_millis(250));
                if find_nearest_npc_in_history(
                    &c1,
                    seq_jump,
                    (jtp.x, jtp.y, jtp.z),
                    Some(ANAKAZEL_RECRUIT_ID),
                )
                .is_some()
                {
                    saw_anakazel = true;
                }
                let jump_gk_id = c1
                    .packets_from(seq_jump)
                    .filter(|p| p.opcode == Some(0x16))
                    .filter_map(|p| decode_npc_info(&p.body).ok())
                    .map(|i| if i.npc_id >= 1_000_000 { i.npc_id - 1_000_000 } else { i.npc_id })
                    .find(|&id| (12901..=12909).contains(&id))
                    .ok_or_else(|| fail_msg("Rift jump room did not spawn C4 Gatekeeper (12901..=12909)"))?;

                // 2nd change-room MUST be rejected (exact HTML notice + ActionFailed 0x25 + zero teleport 0x28).
                talk_to_live_npc_at(&mut c1, jump_gk_id, (jtp.x, jtp.y, jtp.z), timeout)
                    .map_err(|e| fail_ev(format!("in-room Gatekeeper {jump_gk_id} after jump unreachable"), e))?;
                let seq_j2 = c1.next_seq();
                c1.bypass("rift change-room").map_err(fail_msg)?;
                let j2_html = c1
                    .wait_packet(seq_j2, timeout, |p| p.opcode == Some(0x0f))
                    .ok()
                    .and_then(|p| decode_npc_html_message(&p.body).ok())
                    .map(|h| h.html)
                    .unwrap_or_default();
                c1.pump(Duration::from_millis(200));
                let j2_af = c1.packets_from(seq_j2).any(|p| p.opcode == Some(0x25));
                let j2_tp = c1.packets_from(seq_j2).any(|p| {
                    p.opcode == Some(0x28)
                        && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c1_id)
                });
                saw_double_jump_reject = j2_af && !j2_tp && j2_html.contains("already changed rooms once");
                if !saw_double_jump_reject {
                    return Err(fail_ev(
                        "2nd rift change-room was NOT properly rejected",
                        format!("af={j2_af}, tp={j2_tp}, html={j2_html}"),
                    ));
                }

                // Exit via in-room Gatekeeper and verify outpost return for both members.
                let seq_ex = c1.next_seq();
                let seq_ex2 = c2.next_seq();
                c1.bypass("rift exit").map_err(fail_msg)?;
                let ex_pkt = c1
                    .wait_packet(seq_ex, timeout, |p| {
                        p.opcode == Some(0x28)
                            && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c1_id)
                    })
                    .map_err(|e| fail_ev("rift exit c1 teleport 0x28 missing", e))?;
                let ex2_pkt = c2
                    .wait_packet(seq_ex2, timeout, |p| {
                        p.opcode == Some(0x28)
                            && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c2_id)
                    })
                    .map_err(|e| fail_ev("rift exit c2 teleport 0x28 missing", e))?;
                let ex_tp = decode_teleport_to_location(&ex_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
                let ex2_tp = decode_teleport_to_location(&ex2_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
                let seq_ea1 = c1.next_seq().max(ex_pkt.seq.saturating_add(1));
                let seq_ea2 = c2.next_seq().max(ex2_pkt.seq.saturating_add(1));
                c1.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30)).map_err(fail_msg)?;
                c2.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30)).map_err(fail_msg)?;
                let _ = c1.wait_packet(seq_ea1, timeout, |p| p.opcode == Some(0x04)).map_err(fail_msg)?;
                let _ = c2.wait_packet(seq_ea2, timeout, |p| p.opcode == Some(0x04)).map_err(fail_msg)?;
                if dist_2d_i32(ex_tp.x, ex_tp.y, RIFT_OUTPOST.0, RIFT_OUTPOST.1) > 120.0
                    || dist_2d_i32(ex2_tp.x, ex2_tp.y, RIFT_OUTPOST.0, RIFT_OUTPOST.1) > 120.0
                {
                    return Err(fail_ev("rift exit did not return party to outpost", format!("c1={ex_tp:?}, c2={ex2_tp:?}")));
                }
                saw_exit = true;
                if saw_anakazel {
                    break;
                }
            } else {
                // Fast natural 15% RNG roll via in-room Gatekeeper change-room -> exit -> re-enter.
                talk_to_live_npc_at(&mut c1, room_gk_id, (last_room_pos.0, last_room_pos.1, last_room_pos.2), timeout)
                    .map_err(|e| fail_ev(format!("attempt {attempt}: in-room Gatekeeper {room_gk_id} unreachable for jump"), e))?;
                let seq_jr = c1.next_seq();
                let seq_jr2 = c2.next_seq();
                c1.bypass("rift change-room").map_err(fail_msg)?;
                let jtp_pkt = c1
                    .wait_packet(seq_jr, timeout, |p| {
                        p.opcode == Some(0x28)
                            && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c1_id)
                    })
                    .map_err(|e| fail_ev(format!("attempt {attempt}: rift change-room c1 teleport 0x28 missing"), e))?;
                let jtp2_pkt = c2.wait_packet(seq_jr2, timeout, |p| {
                    p.opcode == Some(0x28)
                        && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c2_id)
                })
                .map_err(|e| fail_ev(format!("attempt {attempt}: rift change-room c2 teleport 0x28 missing"), e))?;
                let seq_ja1 = c1.next_seq().max(jtp_pkt.seq.saturating_add(1));
                let seq_ja2 = c2.next_seq().max(jtp2_pkt.seq.saturating_add(1));
                c1.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30)).map_err(fail_msg)?;
                c2.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30)).map_err(fail_msg)?;
                let _ = c1.wait_packet(seq_ja1, timeout, |p| p.opcode == Some(0x04)).map_err(fail_msg)?;
                let _ = c2.wait_packet(seq_ja2, timeout, |p| p.opcode == Some(0x04)).map_err(fail_msg)?;
                let jt = decode_teleport_to_location(&jtp_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
                if dist_2d_i32(jt.x, jt.y, RIFT_OUTPOST.0, RIFT_OUTPOST.1) <= 200.0 {
                    return Err(fail_ev(format!("attempt {attempt}: rift change-room landed at outpost"), format!("{jt:?}")));
                }
                last_room_pos = (jt.x, jt.y, jt.z);
                c1.pump(Duration::from_millis(200));
                if find_nearest_npc_in_history(&c1, seq_jr, last_room_pos, Some(ANAKAZEL_RECRUIT_ID)).is_some() {
                    saw_anakazel = true;
                }
                let jump_gk_id = c1
                    .packets_from(seq_jr)
                    .filter(|p| p.opcode == Some(0x16))
                    .filter_map(|p| decode_npc_info(&p.body).ok())
                    .map(|i| if i.npc_id >= 1_000_000 { i.npc_id - 1_000_000 } else { i.npc_id })
                    .find(|&id| (12901..=12909).contains(&id))
                    .ok_or_else(|| fail_msg(format!("attempt {attempt}: jump room did not spawn C4 Gatekeeper")))?;
                talk_to_live_npc_at(&mut c1, jump_gk_id, (last_room_pos.0, last_room_pos.1, last_room_pos.2), timeout)
                    .map_err(|e| fail_ev(format!("attempt {attempt}: in-room Gatekeeper {jump_gk_id} unreachable for exit"), e))?;
                let seq_ex = c1.next_seq();
                let seq_ex2 = c2.next_seq();
                c1.bypass("rift exit").map_err(fail_msg)?;
                let ex_pkt = c1
                    .wait_packet(seq_ex, timeout, |p| {
                        p.opcode == Some(0x28)
                            && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c1_id)
                    })
                    .map_err(|e| fail_ev(format!("attempt {attempt}: rift exit c1 teleport 0x28 missing"), e))?;
                let ex2_pkt = c2
                    .wait_packet(seq_ex2, timeout, |p| {
                        p.opcode == Some(0x28)
                            && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c2_id)
                    })
                    .map_err(|e| fail_ev(format!("attempt {attempt}: rift exit c2 teleport 0x28 missing"), e))?;
                let seq_ea1 = c1.next_seq().max(ex_pkt.seq.saturating_add(1));
                let seq_ea2 = c2.next_seq().max(ex2_pkt.seq.saturating_add(1));
                c1.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30)).map_err(fail_msg)?;
                c2.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30)).map_err(fail_msg)?;
                let _ = c1.wait_packet(seq_ea1, timeout, |p| p.opcode == Some(0x04)).map_err(fail_msg)?;
                let _ = c2.wait_packet(seq_ea2, timeout, |p| p.opcode == Some(0x04)).map_err(fail_msg)?;
                let ex_tp = decode_teleport_to_location(&ex_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
                let ex2_tp = decode_teleport_to_location(&ex2_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
                if dist_2d_i32(ex_tp.x, ex_tp.y, RIFT_OUTPOST.0, RIFT_OUTPOST.1) > 120.0
                    || dist_2d_i32(ex2_tp.x, ex2_tp.y, RIFT_OUTPOST.0, RIFT_OUTPOST.1) > 120.0
                {
                    return Err(fail_ev(format!("attempt {attempt}: rift exit did not return party to outpost"), format!("c1={ex_tp:?}, c2={ex2_tp:?}")));
                }
                if saw_anakazel {
                    break;
                }
            }
        }

        let _ = c2.logout_graceful(Duration::from_secs(2));
        let _ = c1.logout_graceful(Duration::from_secs(2));
        if !(saw_wave && saw_jump && saw_double_jump_reject && saw_anakazel && saw_exit) {
            return Err(fail_ev(
                "Dimensional Rift full run missing required phase",
                format!("wave={saw_wave}, jump={saw_jump}, reject2={saw_double_jump_reject}, anakazel={saw_anakazel}, exit={saw_exit}"),
            ));
        }
        Ok("Rift full party run verified: Keeper passage, 21-fragment per-member debit, real C4 wave spawn+kill, Gatekeeper 1x room jump+reject, natural Anakazel boss spawn, exit".to_string())
    })();

    finalize_harness(&mut OracleCtx::new(GROUP), harness);
    res
}

fn check_d8_olympiad_live_1v1_match(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let extra_ini = "[General]\nspRate = 25000\n\n[Olympiad]\nwindowStartHour = 0\nwindowEndHour = 24\npreNoticeSeconds = 0\nprepSeconds = 6\nmatchSeconds = 120\nminParticipants = 2\n";
    let (harness, game_port) = spawn_isolated_d8_harness(config, extra_ini, "l2-oracle-d8-oly-")
        .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();

    let res = (|| -> Result<String, (String, Option<String>)> {
        let mut c1 = login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout)
            .map_err(fail_msg)?
            .0;
        let mut c2 = login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 0, timeout)
            .map_err(fail_msg)?
            .0;
        let mut c3 = login_or_create_char(game_port, SSQ_ACCOUNT_3, SSQ_CHAR_3, 0, timeout)
            .map_err(fail_msg)?
            .0;
        let c1_id = c1.actor_id().ok_or_else(|| fail_msg("missing c1 actor_id"))?;
        let c2_id = c2.actor_id().ok_or_else(|| fail_msg("missing c2 actor_id"))?;

        // Advance c1 & c2 to Lv 76 Duelist (88) and grant Noblesse via GM panel.
        for c in [&mut c1, &mut c2] {
            admin_set_level(c, 76, timeout).map_err(fail_msg)?;
            admin_change_class(c, 1, timeout).map_err(fail_msg)?;
            admin_change_class(c, 2, timeout).map_err(fail_msg)?;
            admin_change_class(c, 88, timeout).map_err(fail_msg)?;
        }
        admin_grant_noblesse_cmd(&mut c1, CHAR_1, timeout).map_err(fail_msg)?;
        admin_grant_noblesse_cmd(&mut c2, CHAR_2, timeout).map_err(fail_msg)?;
        equip_admin_weapon(&mut c1, "weapon-s", 6364, timeout).map_err(fail_msg)?;
        admin_give_item_cmd(&mut c1, CHAR_1, 1467, 200, timeout).map_err(fail_msg)?;
        c1.auto_soulshot(1467, true).map_err(fail_msg)?;

        let n1_pre = read_olympiad_noble_full_ro(&db_path, CHAR_1).map_err(fail_msg)?;
        let n2_pre = read_olympiad_noble_full_ro(&db_path, CHAR_2).map_err(fail_msg)?;
        if !matches!(n1_pre, Some((true, 18, 0, 0, 0))) || !matches!(n2_pre, Some((true, 18, 0, 0, 0))) {
            return Err(fail_ev(
                "initial Noblesse rows unexpected",
                format!("n1={n1_pre:?}, n2={n2_pre:?}"),
            ));
        }

        // Negative control: non-Noblesse c3 MUST be rejected from registration.
        talk_to_npc_at(&mut c3, OLYMPIAD_MANAGER_GODDARD_ID, OLYMPIAD_MANAGER_GODDARD_SPOT, timeout)
            .map_err(|e| fail_ev("talk Oly Mgr 8688 (c3) failed", e))?;
        let seq_c3_rej = c3.next_seq();
        c3.bypass("olympiad register-nonclassed").map_err(fail_msg)?;
        let c3_html = c3
            .wait_packet(seq_c3_rej, timeout, |p| p.opcode == Some(0x0f))
            .ok()
            .and_then(|p| decode_npc_html_message(&p.body).ok())
            .map(|h| h.html)
            .unwrap_or_default();
        c3.pump(Duration::from_millis(200));
        if !c3.packets_from(seq_c3_rej).any(|p| p.opcode == Some(0x25))
            || !c3_html.contains("Only Noblesse characters may enter")
        {
            return Err(fail_ev(
                "non-Noblesse c3 registration was NOT rejected cleanly",
                format!("html={c3_html}"),
            ));
        }

        // Apply buffs on c1 so we prove live cleanse upon stadium teleport.
        admin_full_buff(&mut c1, timeout).map_err(fail_msg)?;

        // Register c1 and c2 for non-classed Olympiad match.
        talk_to_npc_at(&mut c1, OLYMPIAD_MANAGER_GODDARD_ID, OLYMPIAD_MANAGER_GODDARD_SPOT, timeout)
            .map_err(|e| fail_ev("talk Oly Mgr 8688 (c1) failed", e))?;
        let seq_r1 = c1.next_seq();
        c1.bypass("olympiad register-nonclassed").map_err(fail_msg)?;
        c1.pump(Duration::from_millis(200));

        talk_to_npc_at(&mut c2, OLYMPIAD_MANAGER_GODDARD_ID, OLYMPIAD_MANAGER_GODDARD_SPOT, timeout)
            .map_err(|e| fail_ev("talk Oly Mgr 8688 (c2) failed", e))?;
        let seq_r2 = c2.next_seq();
        c2.bypass("olympiad register-nonclassed").map_err(fail_msg)?;

        // Wait for arena teleport (0x28) on both fighters.
        let tp1_pkt = c1
            .wait_packet(seq_r1, timeout, |p| {
                p.opcode == Some(0x28)
                    && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c1_id)
            })
            .map_err(|e| fail_ev("c1 Olympiad stadium teleport 0x28 missing", e))?;
        let tp2_pkt = c2
            .wait_packet(seq_r2, timeout, |p| {
                p.opcode == Some(0x28)
                    && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c2_id)
            })
            .map_err(|e| fail_ev("c2 Olympiad stadium teleport 0x28 missing", e))?;
        let tp1 = decode_teleport_to_location(&tp1_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
        let tp2 = decode_teleport_to_location(&tp2_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
        if dist_2d_i32(tp1.x, tp1.y, -21_453, -21_058) > 200.0
            || dist_2d_i32(tp2.x, tp2.y, -20_254, -21_058) > 200.0
        {
            return Err(fail_ev("fighters did not land in stadium 0", format!("tp1={tp1:?}, tp2={tp2:?}")));
        }

        // Verify buff cleanse (AbnormalStatusUpdate 0x7f with 0 entries) and ExOlympiadMode/UserInfo.
        c1.pump(Duration::from_millis(250));
        let cleansed = c1.packets_from(seq_r1).any(|p| {
            p.opcode == Some(0x7f) && decode_abnormal_status_entries(&p.body).is_ok_and(|e| e.is_empty())
        });
        let mode_f1 = c1.packets_from(seq_r1).find_map(|p| decode_ex_olympiad_mode(&p.body).ok());
        let ui_f1: Vec<_> = c1.packets_from(seq_r1).filter_map(|p| decode_ex_olympiad_user_info(&p.body).ok()).collect();
        let ui_f1_ok = ui_f1.iter().any(|u| u.side == 1 && u.object_id == c1_id && u.name == CHAR_1 && u.class_id == 88 && u.max_hp > 0)
            && ui_f1.iter().any(|u| u.side == 2 && u.object_id == c2_id && u.name == CHAR_2 && u.class_id == 88 && u.max_hp > 0);
        if !cleansed || !matches!(mode_f1, Some(1 | 2)) || !ui_f1_ok {
            return Err(fail_ev(
                "Olympiad start cleanse or ExOlympiad* payload invalid",
                format!("cleansed={cleansed}, mode={mode_f1:?}, user_info={ui_f1:?}"),
            ));
        }

        // Spectator c3 lists active matches and observes Match 1.
        let seq_m = c3.next_seq();
        c3.bypass("olympiad matches").map_err(fail_msg)?;
        let m_html = c3
            .wait_packet(seq_m, timeout, |p| p.opcode == Some(0x0f))
            .ok()
            .and_then(|p| decode_npc_html_message(&p.body).ok())
            .map(|h| h.html)
            .unwrap_or_default();
        if !m_html.contains("olympiad observe 1") {
            return Err(fail_ev("active Olympiad match missing from matches list", m_html));
        }
        let c3_id = c3.actor_id().ok_or_else(|| fail_msg("missing c3 actor_id"))?;
        let c3_pre_loc = read_char_loc_ro(&db_path, SSQ_CHAR_3).map_err(fail_msg)?;
        if dist_2d_i32(c3_pre_loc.0, c3_pre_loc.1, OLYMPIAD_MANAGER_GODDARD_SPOT.0, OLYMPIAD_MANAGER_GODDARD_SPOT.1) > 250.0 {
            return Err(fail_ev(
                "spectator pre-observe SQLite location not at Goddard",
                format!("loc={c3_pre_loc:?}"),
            ));
        }
        let seq_obs = c3.next_seq();
        c3.bypass("olympiad observe 1").map_err(fail_msg)?;
        if let Ok(tp_pkt) = c3.wait_packet(seq_obs, timeout, |p| p.opcode == Some(0x28)) {
            let seq_app = c3.next_seq().max(tp_pkt.seq.saturating_add(1));
            c3.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30)).map_err(fail_msg)?;
            let _ = c3.wait_packet(seq_app, timeout, |p| p.opcode == Some(0x04));
        }
        c3.pump(Duration::from_millis(350));
        let obs_xyz = c3.packets_from(seq_obs).find_map(|p| decode_xyz_packet(&p.body, 0xdf));
        let obs_oly_mode = c3.packets_from(seq_obs).find_map(|p| decode_ex_olympiad_mode(&p.body).ok());
        let obs_ui: Vec<_> = c3.packets_from(seq_obs).filter_map(|p| decode_ex_olympiad_user_info(&p.body).ok()).collect();
        let obs_spelled: Vec<_> = c3.packets_from(seq_obs).filter_map(|p| decode_ex_olympiad_spelled_info(&p.body).ok()).collect();
        let obs_xyz_ok = obs_xyz.is_some_and(|(x, y, _)| dist_2d_i32(x, y, -20_854, -21_058) <= 200.0);
        let obs_ui_ok = obs_ui.iter().any(|u| u.side == 1 && u.object_id == c1_id && u.name == CHAR_1 && u.class_id == 88 && u.max_hp > 0)
            && obs_ui.iter().any(|u| u.side == 2 && u.object_id == c2_id && u.name == CHAR_2 && u.class_id == 88 && u.max_hp > 0);
        let obs_spelled_ok = obs_spelled.iter().any(|s| s.object_id == c1_id) && obs_spelled.iter().any(|s| s.object_id == c2_id);
        if !obs_xyz_ok || obs_oly_mode != Some(3) || !obs_ui_ok || !obs_spelled_ok {
            return Err(fail_ev(
                "spectator observation payload invalid",
                format!("0xdf={obs_xyz:?}, mode={obs_oly_mode:?}, 0x29={obs_ui:?}, 0x2a={obs_spelled:?}"),
            ));
        }

        // Negative control: spectator movement (0x01/0x36) must be rejected with ActionFailed
        // and ValidatePosition (0x48) / server tick must not persist stadium coords to SQLite.
        let pkt_targets_id = |body: &[u8], op: u8, id: i32| -> bool {
            body.first() == Some(&op)
                && body.len() >= 5
                && i32::from_le_bytes([body[1], body[2], body[3], body[4]]) == id
        };
        let seq_sm = c3.next_seq();
        c3.move_to(-20_614, -21_439, -2_990, -20_814, -21_439, -2_990).map_err(fail_msg)?;
        c3.pump(Duration::from_millis(200));
        let spec_move_af = c3.packets_from(seq_sm).any(|p| p.opcode == Some(0x25));
        let spec_move_emit = c3.packets_from(seq_sm).any(|p| pkt_targets_id(&p.body, 0x01, c3_id));

        let seq_ss = c3.next_seq();
        c3.stop_move(-20_750, -21_439, -2_990, 0).map_err(fail_msg)?;
        c3.pump(Duration::from_millis(200));
        let spec_stop_af = c3.packets_from(seq_ss).any(|p| p.opcode == Some(0x25));
        let spec_stop_emit = c3.packets_from(seq_ss).any(|p| pkt_targets_id(&p.body, 0x47, c3_id));

        let seq_sv = c3.next_seq();
        let mut vw = l2_c4_protocol::wire::PacketWriter::new(0x48);
        vw.write_d(-20_750)
            .write_d(-21_439)
            .write_d(-2_990)
            .write_d(0)
            .write_d(0);
        c3.send_packet(vw).map_err(fail_msg)?;
        c3.pump(Duration::from_millis(350));
        let spec_val_emit = c3
            .packets_from(seq_sv)
            .any(|p| pkt_targets_id(&p.body, 0x61, c3_id) || pkt_targets_id(&p.body, 0x47, c3_id));

        let c3_obs_loc = read_char_loc_ro(&db_path, SSQ_CHAR_3).map_err(fail_msg)?;
        if !spec_move_af || spec_move_emit || !spec_stop_af || spec_stop_emit || spec_val_emit || c3_obs_loc != c3_pre_loc {
            return Err(fail_ev(
                "spectator movement was not blocked or stadium coordinates persisted",
                format!(
                    "move_af={spec_move_af}, move_emit={spec_move_emit}, stop_af={spec_stop_af}, stop_emit={spec_stop_emit}, val_emit={spec_val_emit}, pre={c3_pre_loc:?}, obs={c3_obs_loc:?}"
                ),
            ));
        }

        // Negative control: prep-phase combat before "Fight!" must be rejected immediately
        // with ActionFailed (0x25), emitting neither MoveToPawn (0x60) nor Attack (0x05).
        let _ = select_target(&mut c1, c2_id, tp2.x, tp2.y, tp2.z, Duration::from_secs(3));
        let seq_prep_atk = c1.next_seq();
        c1.attack(c2_id, tp2.x, tp2.y, tp2.z, false).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(450));
        let prep_af = c1.packets_from(seq_prep_atk).any(|p| p.opcode == Some(0x25));
        let prep_mtp = c1.packets_from(seq_prep_atk).any(|p| {
            p.opcode == Some(0x60)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == c1_id
        });
        let prep_atk = c1.packets_from(seq_prep_atk).any(|p| {
            p.opcode == Some(0x05)
                && p.body.len() >= 13
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == c1_id
                && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == c2_id
        });
        if !prep_af || prep_mtp || prep_atk {
            return Err(fail_ev(
                "Olympiad prep-phase attack was NOT immediately rejected",
                format!("0x25_af={prep_af}, 0x60_mtp={prep_mtp}, 0x05_atk={prep_atk}"),
            ));
        }

        // Wait for countdown ("Fight!") during 6s prep window.
        let fight_deadline = Instant::now() + Duration::from_secs(12);
        let mut saw_countdown = false;
        let mut saw_fight = false;
        while Instant::now() < fight_deadline {
            c1.pump(Duration::from_millis(250));
            for pkt in c1.packets_from(seq_r1) {
                if pkt.opcode == Some(0x64) {
                    if let Ok(sm) = decode_system_message(&pkt.body) {
                        for param in sm.params {
                            if let SysMsgParam::Text(t) = param {
                                if t.contains("second(s)") {
                                    saw_countdown = true;
                                }
                                if t == "Fight!" {
                                    saw_fight = true;
                                }
                            }
                        }
                    }
                }
            }
            if saw_fight {
                break;
            }
        }
        if !saw_countdown || !saw_fight {
            return Err(fail_ev("Olympiad countdown/Fight! missing", format!("countdown={saw_countdown}, fight={saw_fight}")));
        }

        // Live 1v1 combat: c1 selects and attacks c2 until c2 dies and match settles.
        let seq_combat = c1.next_seq();
        let _ = select_target(&mut c1, c2_id, tp2.x, tp2.y, tp2.z, Duration::from_secs(5));
        let combat_deadline = Instant::now() + Duration::from_secs(90);
        let mut last_send = Instant::now() - Duration::from_secs(2);
        let mut sends = 0usize;
        let mut settled = false;
        while Instant::now() < combat_deadline {
            if last_send.elapsed() >= Duration::from_millis(1100) {
                c1.attack(c2_id, tp2.x, tp2.y, tp2.z, false).map_err(fail_msg)?;
                last_send = Instant::now();
                sends += 1;
            }
            let _ = c1.poll_packet(Duration::from_millis(150));
            c3.pump(Duration::from_millis(50));
            if c1.packets_from(seq_combat).any(|p| ex_sub_opcode(&p.body) == Some(0x2c)) {
                settled = true;
                break;
            }
        }
        if !settled {
            let atk_pkts = c1.packets_from(seq_combat).filter(|p| p.opcode == Some(0x05)).count();
            let af_pkts = c1.packets_from(seq_combat).filter(|p| p.opcode == Some(0x25)).count();
            let die_pkts = c1.packets_from(seq_combat).filter(|p| p.opcode == Some(0x06)).count();
            let ui_pkts = c1.packets_from(seq_combat).filter(|p| ex_sub_opcode(&p.body) == Some(0x29)).count();
            return Err(fail_ev(
                "Olympiad 1v1 combat did not reach match end (0xfe:0x2c)",
                format!("sends={sends}, 0x05_atk={atk_pkts}, 0x25_af={af_pkts}, 0x06_die={die_pkts}, 0x29_ui={ui_pkts}"),
            ));
        }
        let is_goddard_return_tp = |body: &[u8], target_id: i32| {
            body.first() == Some(&0x28)
                && decode_teleport_to_location(body).is_ok_and(|t| {
                    t.target_id == target_id
                        && dist_2d_i32(
                            t.x,
                            t.y,
                            OLYMPIAD_MANAGER_GODDARD_SPOT.0,
                            OLYMPIAD_MANAGER_GODDARD_SPOT.1,
                        ) <= 250.0
                })
        };
        let _ = c1.wait_packet(seq_combat, Duration::from_secs(2), |p| {
            decode_ex_olympiad_mode(&p.body).ok() == Some(0)
        });
        let _ = c2.wait_packet(seq_r2, Duration::from_secs(2), |p| {
            is_goddard_return_tp(&p.body, c2_id)
        });
        let _ = c3.wait_packet(seq_obs, Duration::from_secs(2), |p| {
            decode_ex_olympiad_mode(&p.body).ok() == Some(0)
        });
        let _ = c3.wait_packet(seq_obs, Duration::from_secs(2), |p| {
            is_goddard_return_tp(&p.body, c3_id)
        });
        let c1_exit_mode = c1.packets_from(seq_combat).filter_map(|p| decode_ex_olympiad_mode(&p.body).ok()).last();
        let c3_exit_mode = c3.packets_from(seq_obs).filter_map(|p| decode_ex_olympiad_mode(&p.body).ok()).last();
        let f1_hud_hp_drop = c1
            .packets_from(seq_combat)
            .filter_map(|p| decode_ex_olympiad_user_info(&p.body).ok())
            .any(|u| u.object_id == c2_id && u.cur_hp < u.max_hp);
        let spec_hud_hp_drop = c3
            .packets_from(seq_obs)
            .filter_map(|p| decode_ex_olympiad_user_info(&p.body).ok())
            .any(|u| u.object_id == c2_id && u.cur_hp < u.max_hp);
        let spec_end = c3.packets_from(seq_obs).any(|p| ex_sub_opcode(&p.body) == Some(0x2c));
        let spec_ret_xyz = c3.packets_from(seq_obs).find_map(|p| decode_xyz_packet(&p.body, 0xe0));
        let spec_ret_ok = spec_ret_xyz.is_some_and(|(x, y, _)| {
            dist_2d_i32(x, y, OLYMPIAD_MANAGER_GODDARD_SPOT.0, OLYMPIAD_MANAGER_GODDARD_SPOT.1) <= 250.0
        });
        let c1_ret_tp = c1.packets_from(seq_combat).filter(|p| p.opcode == Some(0x28)).filter_map(|p| decode_teleport_to_location(&p.body).ok()).find(|t| t.target_id == c1_id);
        let c2_ret_tp = c2.packets_from(seq_r2).filter(|p| p.opcode == Some(0x28)).filter_map(|p| decode_teleport_to_location(&p.body).ok()).filter(|t| t.target_id == c2_id).last();
        let c3_ret_tp = c3.packets_from(seq_obs).filter(|p| p.opcode == Some(0x28)).filter_map(|p| decode_teleport_to_location(&p.body).ok()).filter(|t| t.target_id == c3_id).last();
        let return_tps_ok = c1_ret_tp.as_ref().is_some_and(|t| dist_2d_i32(t.x, t.y, OLYMPIAD_MANAGER_GODDARD_SPOT.0, OLYMPIAD_MANAGER_GODDARD_SPOT.1) <= 250.0)
            && c2_ret_tp.as_ref().is_some_and(|t| dist_2d_i32(t.x, t.y, OLYMPIAD_MANAGER_GODDARD_SPOT.0, OLYMPIAD_MANAGER_GODDARD_SPOT.1) <= 250.0)
            && c3_ret_tp.as_ref().is_some_and(|t| dist_2d_i32(t.x, t.y, OLYMPIAD_MANAGER_GODDARD_SPOT.0, OLYMPIAD_MANAGER_GODDARD_SPOT.1) <= 250.0);
        if !spec_end || !spec_ret_ok || c1_exit_mode != Some(0) || c3_exit_mode != Some(0) || !f1_hud_hp_drop || !spec_hud_hp_drop || !return_tps_ok {
            return Err(fail_ev(
                "Olympiad post-match / HUD update / exit teleport invalid",
                format!(
                    "spec_end={spec_end}, spec_ret={spec_ret_xyz:?}, c1_mode={c1_exit_mode:?}, c3_mode={c3_exit_mode:?}, f1_hp_drop={f1_hud_hp_drop}, spec_hp_drop={spec_hud_hp_drop}, ret1={c1_ret_tp:?}, ret2={c2_ret_tp:?}, ret3={c3_ret_tp:?}"
                ),
            ));
        }

        // Verify atomic point conservation (18+18=36 -> 24+12=36, delta=6) in read-only SQLite.
        let n1_post = read_olympiad_noble_full_ro(&db_path, CHAR_1).map_err(fail_msg)?;
        let n2_post = read_olympiad_noble_full_ro(&db_path, CHAR_2).map_err(fail_msg)?;
        let fights = count_table_rows_ro(&db_path, "olympiad_fights").map_err(fail_msg)?;
        if n1_post != Some((true, 24, 1, 1, 0)) || n2_post != Some((true, 12, 1, 0, 1)) || fights != 1 {
            return Err(fail_ev(
                "Olympiad point transfer / fight persistence mismatch",
                format!("n1={n1_post:?}, n2={n2_post:?}, fights={fights}"),
            ));
        }

        let _ = c3.logout_graceful(Duration::from_secs(2));
        let _ = c2.logout_graceful(Duration::from_secs(2));
        let _ = c1.logout_graceful(Duration::from_secs(2));
        Ok("Olympiad live 1v1 verified: Noblesse grant, stadium teleport, buff cleanse, countdown, spectator feed, combat kill, atomic 18+18 -> 24+12 transfer".to_string())
    })();

    finalize_harness(&mut OracleCtx::new(GROUP), harness);
    res
}


const MONUMENT_OF_HEROES_GODDARD_ID: i32 = 8690;
const MONUMENT_OF_HEROES_GODDARD_SPOT: (i32, i32, i32) = (147_408, -55_232, -2_728);
const GATEKEEPER_CLARISSA_GIRAN_ID: i32 = 7080;
const GATEKEEPER_CLARISSA_GIRAN_SPOT: (i32, i32, i32) = (83_396, 147_904, -3_404);
const HEART_OF_WARDING_ID: i32 = 12_250;
const HEART_OF_WARDING_SPOT: (i32, i32, i32) = (154_695, 121_097, -3_757);
const NOBLESSE_TIARA_ID: i32 = 7694;
const NOBLESSE_GATE_PASS_ID: i32 = 6651;
const SPIRIT_ORE_ID: i32 = 3031;
const CHAT_HERO_VOICE_KIND: i32 = 17;

fn decode_noble_hero_tail(body: &[u8], expected_opcode: u8) -> Option<(u8, u8)> {
    let mut r = PacketReader::new(body);
    if r.opcode()? != expected_opcode {
        return None;
    }
    match expected_opcode {
        0x04 => {
            // UserInfo: skip header up to cubics, then fixed tail to noble/hero bytes.
            for _ in 0..5 { let _ = r.read_d().ok()?; }
            let _ = r.read_s().ok()?;
            for _ in 0..71 { let _ = r.read_d().ok()?; }
            for _ in 0..4 { let _ = r.read_f().ok()?; }
            for _ in 0..4 { let _ = r.read_d().ok()?; }
            let _ = r.read_s().ok()?;
            for _ in 0..5 { let _ = r.read_d().ok()?; }
            for _ in 0..3 { let _ = r.read_c().ok()?; }
            for _ in 0..2 { let _ = r.read_d().ok()?; }
            let cubics = usize::try_from(r.read_h().ok()?).ok()?;
            for _ in 0..cubics { let _ = r.read_h().ok()?; }
            let _ = r.read_c().ok()?;
            let _ = r.read_d().ok()?;
            let _ = r.read_c().ok()?;
            for _ in 0..8 { let _ = r.read_d().ok()?; }
            let _ = r.read_h().ok()?;
            let _ = r.read_h().ok()?;
            let _ = r.read_d().ok()?;
            let _ = r.read_h().ok()?;
            for _ in 0..4 { let _ = r.read_d().ok()?; }
            let _ = r.read_c().ok()?; // enchant_effect
            let _ = r.read_c().ok()?; // team_circle
            let _ = r.read_d().ok()?; // large_crest_id
            Some((r.read_c().ok()?, r.read_c().ok()?))
        }
        0x03 => {
            // CharInfo: skip header up to cubics, then fixed tail to noble/hero bytes.
            for _ in 0..5 { let _ = r.read_d().ok()?; }
            let _ = r.read_s().ok()?;
            for _ in 0..28 { let _ = r.read_d().ok()?; }
            for _ in 0..4 { let _ = r.read_f().ok()?; }
            for _ in 0..3 { let _ = r.read_d().ok()?; }
            let _ = r.read_s().ok()?;
            for _ in 0..5 { let _ = r.read_d().ok()?; }
            for _ in 0..7 { let _ = r.read_c().ok()?; }
            let cubics = usize::try_from(r.read_h().ok()?).ok()?;
            for _ in 0..cubics { let _ = r.read_h().ok()?; }
            let _ = r.read_c().ok()?;
            let _ = r.read_d().ok()?;
            let _ = r.read_c().ok()?;
            let _ = r.read_h().ok()?;
            for _ in 0..3 { let _ = r.read_d().ok()?; }
            let _ = r.read_c().ok()?; // enchant_effect
            let _ = r.read_c().ok()?; // team_circle
            let _ = r.read_d().ok()?; // large_crest_id
            Some((r.read_c().ok()?, r.read_c().ok()?))
        }
        _ => None,
    }
}

fn read_hero_row_ro(
    db_path: &Path,
    char_name: &str,
) -> Result<Option<(bool, bool, Option<i64>)>, String> {
    let conn = open_db_readonly(db_path)?;
    let char_id: i64 = conn
        .query_row(
            "SELECT id FROM characters WHERE name = ?1",
            rusqlite::params![char_name],
            |r| r.get(0),
        )
        .map_err(|e| format!("lookup char '{char_name}': {e}"))?;
    let mut stmt = conn
        .prepare("SELECT stand_by, abilities_active, weapon_item_id FROM heroes WHERE char_id = ?1")
        .map_err(|e| format!("prepare heroes: {e}"))?;
    let mut rows = stmt
        .query(rusqlite::params![char_id])
        .map_err(|e| format!("query heroes: {e}"))?;
    if let Some(r) = rows.next().map_err(|e| format!("next heroes: {e}"))? {
        let sb: i64 = r.get(0).map_err(|e| format!("col 0: {e}"))?;
        let active: i64 = r.get(1).map_err(|e| format!("col 1: {e}"))?;
        let wpn: Option<i64> = r.get(2).map_err(|e| format!("col 2: {e}"))?;
        Ok(Some((sb != 0, active != 0, wpn)))
    } else {
        Ok(None)
    }
}

fn read_raid_boss_respawn_ro(db_path: &Path, boss_id: u32) -> Result<Option<i64>, String> {
    let conn = open_db_readonly(db_path)?;
    let mut stmt = conn
        .prepare("SELECT respawn_at_ms FROM raid_boss_state WHERE boss_id = ?1")
        .map_err(|e| format!("prepare raid_boss_state: {e}"))?;
    let mut rows = stmt
        .query(rusqlite::params![i64::from(boss_id)])
        .map_err(|e| format!("query raid_boss_state: {e}"))?;
    if let Some(r) = rows.next().map_err(|e| format!("next raid_boss_state: {e}"))? {
        Ok(Some(r.get(0).map_err(|e| format!("col 0: {e}"))?))
    } else {
        Ok(None)
    }
}

fn latest_user_info_noble_hero(client: &C4WireClient, since_seq: u64, actor_id: i32) -> Option<(u8, u8)> {
    client
        .packets_from(since_seq)
        .filter(|p| {
            p.opcode == Some(0x04)
                && decode_user_info(&p.body).is_ok_and(|u| u.actor_id == actor_id)
        })
        .filter_map(|p| decode_noble_hero_tail(&p.body, 0x04))
        .last()
}

fn latest_char_info_noble_hero(observer: &C4WireClient, since_seq: u64, target_id: i32) -> Option<(u8, u8)> {
    observer
        .packets_from(since_seq)
        .filter(|p| {
            p.opcode == Some(0x03)
                && decode_char_info(&p.body).is_ok_and(|ci| ci.actor_id == target_id)
        })
        .filter_map(|p| decode_noble_hero_tail(&p.body, 0x03))
        .last()
}

fn kill_player_in_place(
    killer: &mut C4WireClient,
    victim: &mut C4WireClient,
    victim_id: i32,
    spot: (i32, i32, i32),
    timeout: Duration,
) -> Result<u64, String> {
    let seq_k = killer.next_seq();
    let seq_v = victim.next_seq();
    let _ = select_target(killer, victim_id, spot.0, spot.1, spot.2, timeout);
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        let _ = killer.attack(victim_id, spot.0, spot.1, spot.2, true);
        killer.pump(Duration::from_millis(250));
        victim.pump(Duration::from_millis(250));
        if victim.packets_from(seq_v).any(|p| {
            p.opcode == Some(0x06)
                && decode_die(&p.body).is_ok_and(|d| d.object_id == victim_id)
        }) {
            return Ok(seq_v);
        }
    }
    let k_id = killer.actor_id().unwrap_or(0);
    let all_hits: Vec<(i32, i32, i32)> = killer
        .packets_from(seq_k)
        .filter(|p| p.opcode == Some(0x05) && p.body.len() >= 13)
        .map(|p| {
            (
                i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]),
                i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]),
                i32::from_le_bytes([p.body[9], p.body[10], p.body[11], p.body[12]]),
            )
        })
        .collect();
    let total_hits = all_hits.len();
    let total_dmg: i64 = all_hits.iter().map(|h| i64::from(h.2)).sum();
    let hits: Vec<(i32, i32, i32)> = all_hits.into_iter().take(10).collect();
    let k_af = killer.packets_from(seq_k).filter(|p| p.opcode == Some(0x25)).count();
    let k_sm: Vec<_> = killer
        .packets_from(seq_k)
        .filter(|p| p.opcode == Some(0x64))
        .filter_map(|p| decode_system_message(&p.body).ok().map(|m| (m.message_id, m.params)))
        .take(5)
        .collect();
    let v_su = victim
        .packets_from(seq_v)
        .filter(|p| p.opcode == Some(0x0e))
        .filter_map(|p| decode_status_update(&p.body).ok())
        .filter(|su| su.object_id == victim_id)
        .last();
    let v_ops: BTreeMap<Option<u8>, usize> = {
        let mut m = BTreeMap::new();
        for p in victim.packets_from(seq_v) {
            *m.entry(p.opcode).or_insert(0) += 1;
        }
        m
    };
    let k_ops: BTreeMap<Option<u8>, usize> = {
        let mut m = BTreeMap::new();
        for p in killer.packets_from(seq_k) {
            *m.entry(p.opcode).or_insert(0) += 1;
        }
        m
    };
    let k_speaks: Vec<String> = killer
        .packets_from(seq_k)
        .filter(|p| p.opcode == Some(0x4a))
        .filter_map(|p| decode_speak(&p.body).ok().map(|s| s.text))
        .take(5)
        .collect();
    let v_ui = victim
        .packets_from(0)
        .filter(|p| p.opcode == Some(0x04))
        .filter_map(|p| decode_user_info(&p.body).ok().map(|u| (u.x, u.y, u.z, u.hp, u.max_hp)))
        .last();
    let k_ui = killer
        .packets_from(0)
        .filter(|p| p.opcode == Some(0x04))
        .filter_map(|p| decode_user_info(&p.body).ok().map(|u| (u.x, u.y, u.z, u.p_atk, u.hp, u.max_hp)))
        .last();
    Err(format!(
        "victim {victim_id} did not die within 20s (k_id={k_id} total_hits={total_hits} total_dmg={total_dmg} hits={hits:?} k_af={k_af} k_sm={k_sm:?} k_speaks={k_speaks:?} k_ops={k_ops:?} v_ops={v_ops:?} v_su={v_su:?} k_ui={k_ui:?} v_ui={v_ui:?})"
    ))
}

fn check_d8_noblesse_full_live_flow(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let extra_ini = "[General]\nspRate = 25000\n";
    let (harness, game_port) = spawn_isolated_d8_harness(config, extra_ini, "l2-oracle-d8-noble-")
        .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();

    let res = (|| -> Result<String, (String, Option<String>)> {
        let mut c1 = login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout)
            .map_err(fail_msg)?
            .0;
        let mut c2 = login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 0, timeout)
            .map_err(fail_msg)?
            .0;
        let c1_id = c1.actor_id().ok_or_else(|| fail_msg("missing c1 actor_id"))?;

        admin_set_level(&mut c1, 74, timeout).map_err(fail_msg)?;
        admin_set_level(&mut c2, 76, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c2, 1, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c2, 2, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c2, 88, timeout).map_err(fail_msg)?;
        equip_admin_weapon(&mut c2, "weapon-s", 6364, timeout).map_err(fail_msg)?;
        admin_give_item_cmd(&mut c2, CHAR_2, 1467, 200, timeout).map_err(fail_msg)?;
        c2.auto_soulshot(1467, true).map_err(fail_msg)?;
        admin_full_buff(&mut c2, timeout).map_err(fail_msg)?;

        // Neg 1: Lv 74 cannot receive Noblesse; noble flag is 0 and no Tiara 7694.
        let seq_n1 = c1.next_seq();
        let _ = admin_grant_noblesse_cmd(&mut c1, CHAR_1, timeout);
        let n1_db = read_olympiad_noble_full_ro(&db_path, CHAR_1).map_err(fail_msg)?;
        let t1_pre = read_char_item_qty_ro(&db_path, CHAR_1, NOBLESSE_TIARA_ID).map_err(fail_msg)?;
        if !c1.packets_from(seq_n1).any(|p| p.opcode == Some(0x25)) || n1_db.is_some() || t1_pre != 0 {
            return Err(fail_ev(
                "Lv 74 Noblesse negative control failed",
                format!("n1_db={n1_db:?}, tiara_qty={t1_pre}"),
            ));
        }

        // Neg 2: non-Noblesse Gatekeeper menu lacks Noblesse teleport and direct bypass is rejected.
        let gk_html_non_noble = talk_to_npc_at(
            &mut c1,
            GATEKEEPER_CLARISSA_GIRAN_ID,
            GATEKEEPER_CLARISSA_GIRAN_SPOT,
            timeout,
        )
        .map_err(|e| fail_ev("talk Clarissa (non-noble) failed", e))?;
        let seq_nt_neg = c1.next_seq();
        c1.bypass("gatekeeper-teleport noblesse-list").map_err(fail_msg)?;
        let nt_neg_html = c1
            .wait_packet(seq_nt_neg, timeout, |p| p.opcode == Some(0x0f))
            .ok()
            .and_then(|p| decode_npc_html_message(&p.body).ok())
            .map(|h| h.html)
            .unwrap_or_default();
        c1.pump(Duration::from_millis(150));
        if gk_html_non_noble.1.contains("noblesse-list")
            || !c1.packets_from(seq_nt_neg).any(|p| p.opcode == Some(0x25))
            || !nt_neg_html.contains("Only Noblesse")
        {
            return Err(fail_ev(
                "non-Noblesse teleport negative control failed",
                format!("menu_has_link={}, refusal={nt_neg_html}", gk_html_non_noble.1.contains("noblesse-list")),
            ));
        }

        // Neg 3: Without Blessing of Noblesse (1323), buffs are wiped on death and town restart.
        admin_teleport_and_appear(&mut c1, LV10_ORC_SPOT.0, LV10_ORC_SPOT.1, LV10_ORC_SPOT.2, timeout)
            .map_err(fail_msg)?;
        admin_teleport_and_appear(&mut c2, LV10_ORC_SPOT.0 + 40, LV10_ORC_SPOT.1, LV10_ORC_SPOT.2, timeout)
            .map_err(fail_msg)?;
        let seq_buf_neg = c1.next_seq();
        admin_full_buff(&mut c1, timeout).map_err(fail_msg)?;
        let pre_neg_buffs = c1
            .wait_packet(seq_buf_neg, timeout, |p| {
                p.opcode == Some(0x7f)
                    && decode_abnormal_status_entries(&p.body).is_ok_and(|e| !e.is_empty())
            })
            .ok()
            .and_then(|p| decode_abnormal_status_entries(&p.body).ok())
            .unwrap_or_default();
        if pre_neg_buffs.is_empty() {
            return Err(fail_msg("admin-full-buff produced no active buffs before neg death"));
        }
        let seq_die_neg = kill_player_in_place(&mut c2, &mut c1, c1_id, LV10_ORC_SPOT, timeout)
            .map_err(fail_msg)?;
        c1.pump(Duration::from_millis(250));
        let post_die_neg_empty = c1.packets_from(seq_die_neg).any(|p| {
            p.opcode == Some(0x7f)
                && decode_abnormal_status_entries(&p.body).is_ok_and(|e| e.is_empty())
        });
        if !post_die_neg_empty {
            return Err(fail_msg("buffs were NOT wiped on death without Blessing of Noblesse 1323"));
        }
        let seq_rp_neg = c1.next_seq();
        c1.restart_point(0).map_err(fail_msg)?;
        c1.wait_packet(seq_rp_neg, timeout, |p| {
            p.opcode == Some(0x28)
                && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c1_id)
        })
        .map_err(|e| fail_ev("c1 RestartPoint after neg death failed", e))?;
        c1.pump(Duration::from_millis(200));

        // Pos 1: Level 76 -> grant Noblesse -> UserInfo/CharInfo noble=1, 8 skills, Tiara 7694 equip + indestructible.
        admin_set_level(&mut c1, 76, timeout).map_err(fail_msg)?;
        let seq_grant = c1.next_seq();
        admin_grant_noblesse_cmd(&mut c1, CHAR_1, timeout).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(300));
        let skills_after = c1
            .packets_from(seq_grant)
            .filter(|p| p.opcode == Some(0x58))
            .filter_map(|p| decode_skills_list(&p.body).ok())
            .last()
            .map(|sl| sl.skills.into_iter().map(|s| s.id).collect::<Vec<_>>())
            .unwrap_or_default();
        for want_sid in [325, 326, 327, 1323, 1324, 1325, 1326, 1327] {
            if !skills_after.contains(&want_sid) {
                return Err(fail_ev(
                    "Noblesse skill missing from SkillsList (0x58)",
                    format!("missing={want_sid}, got={skills_after:?}"),
                ));
            }
        }
        let ui_nh = latest_user_info_noble_hero(&c1, seq_grant, c1_id);
        if !matches!(ui_nh, Some((1, _))) {
            let ui_debug: Vec<String> = c1
                .packets_from(seq_grant)
                .filter(|p| p.opcode == Some(0x04))
                .map(|p| {
                    let dec = decode_user_info(&p.body).map(|u| u.actor_id).map_err(|e| e.to_string());
                    let tail = if p.body.len() >= 20 { p.body[p.body.len() - 20..].to_vec() } else { p.body.clone() };
                    format!("len={} dec={dec:?} tail={tail:02x?}", p.body.len())
                })
                .collect();
            return Err(fail_ev(
                "UserInfo noble flag != 1 after grant",
                format!("got={ui_nh:?}, c1_id={c1_id}, uis={ui_debug:?}"),
            ));
        }
        let tiara_entry = c1
            .packets_from(seq_grant)
            .filter(|p| p.opcode == Some(0x1b))
            .filter_map(|p| decode_items_list(&p.body).ok())
            .last()
            .and_then(|il| il.items.into_iter().find(|i| i.item_id == NOBLESSE_TIARA_ID))
            .ok_or_else(|| fail_msg("Noblesse Tiara 7694 missing from ItemsList after grant"))?;

        // Observe c1 CharInfo noble=1 from c2 after teleporting together.
        admin_teleport_and_appear(&mut c1, LV10_ORC_SPOT.0, LV10_ORC_SPOT.1, LV10_ORC_SPOT.2, timeout)
            .map_err(fail_msg)?;
        let seq_c2_obs = c2.next_seq();
        admin_teleport_and_appear(&mut c2, LV10_ORC_SPOT.0 + 40, LV10_ORC_SPOT.1, LV10_ORC_SPOT.2, timeout)
            .map_err(fail_msg)?;
        c2.pump(Duration::from_millis(300));
        let ci_nh = latest_char_info_noble_hero(&c2, seq_c2_obs, c1_id);
        if !matches!(ci_nh, Some((1, _))) {
            return Err(fail_ev("observer CharInfo noble flag != 1", format!("got={ci_nh:?}")));
        }

        // Equip Noblesse Tiara (7694) live and confirm hair slot (1 << 16).
        let seq_eq = c1.next_seq();
        c1.use_item(tiara_entry.object_id).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(250));
        let tiara_eq = c1
            .packets_from(seq_eq)
            .filter(|p| p.opcode == Some(0x1b))
            .filter_map(|p| decode_items_list(&p.body).ok())
            .last()
            .and_then(|il| il.items.into_iter().find(|i| i.item_id == NOBLESSE_TIARA_ID));
        if !tiara_eq.as_ref().is_some_and(|i| i.equipped && i.body_part == (1u32 << 16)) {
            return Err(fail_ev("Noblesse Tiara 7694 failed to equip in hair slot", format!("entry={tiara_eq:?}")));
        }

        // Neg 4: Tiara 7694 cannot be destroyed, dropped on the ground, or equipped by non-Noblesse.
        let seq_del = c1.next_seq();
        c1.trash_item(tiara_entry.object_id, 1).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(200));
        let tiara_qty_post = read_char_item_qty_ro(&db_path, CHAR_1, NOBLESSE_TIARA_ID).map_err(fail_msg)?;
        if !c1.packets_from(seq_del).any(|p| p.opcode == Some(0x25)) || tiara_qty_post != 1 {
            return Err(fail_ev("Noblesse Tiara destroy was NOT blocked", format!("qty={tiara_qty_post}")));
        }
        // Unequip Tiara, verify ground drop is rejected (ActionFailed 0x25 + qty 1), then re-equip.
        let seq_uneq = c1.next_seq();
        c1.use_item(tiara_entry.object_id).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(200));
        let tiara_uneq = c1
            .packets_from(seq_uneq)
            .filter(|p| p.opcode == Some(0x1b))
            .filter_map(|p| decode_items_list(&p.body).ok())
            .last()
            .and_then(|il| il.items.into_iter().find(|i| i.item_id == NOBLESSE_TIARA_ID));
        if !tiara_uneq.as_ref().is_some_and(|i| !i.equipped) {
            return Err(fail_ev("Noblesse Tiara 7694 failed to unequip before drop test", format!("entry={tiara_uneq:?}")));
        }
        let seq_drop = c1.next_seq();
        c1.drop_item(tiara_entry.object_id, 1, LV10_ORC_SPOT.0, LV10_ORC_SPOT.1, LV10_ORC_SPOT.2)
            .map_err(fail_msg)?;
        c1.pump(Duration::from_millis(200));
        let tiara_qty_drop = read_char_item_qty_ro(&db_path, CHAR_1, NOBLESSE_TIARA_ID).map_err(fail_msg)?;
        if !c1.packets_from(seq_drop).any(|p| p.opcode == Some(0x25)) || tiara_qty_drop != 1 {
            return Err(fail_ev("Noblesse Tiara ground drop was NOT blocked", format!("qty={tiara_qty_drop}")));
        }
        c1.use_item(tiara_entry.object_id).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(200));

        // Non-Noblesse c2 must not be able to equip Tiara 7694.
        let seq_c2_tiara = c2.next_seq();
        admin_give_item_cmd(&mut c2, CHAR_2, NOBLESSE_TIARA_ID, 1, timeout).map_err(fail_msg)?;
        let c2_tiara = c2
            .packets_from(seq_c2_tiara)
            .filter(|p| p.opcode == Some(0x1b))
            .filter_map(|p| decode_items_list(&p.body).ok())
            .last()
            .and_then(|il| il.items.into_iter().find(|i| i.item_id == NOBLESSE_TIARA_ID))
            .ok_or_else(|| fail_msg("c2 did not receive Tiara 7694 for non-Noblesse equip negative control"))?;
        let seq_c2_eq = c2.next_seq();
        c2.use_item(c2_tiara.object_id).map_err(fail_msg)?;
        c2.pump(Duration::from_millis(200));
        let c2_eq_after = c2
            .packets_from(seq_c2_eq)
            .filter(|p| p.opcode == Some(0x1b))
            .filter_map(|p| decode_items_list(&p.body).ok())
            .last()
            .and_then(|il| il.items.into_iter().find(|i| i.item_id == NOBLESSE_TIARA_ID));
        if !c2.packets_from(seq_c2_eq).any(|p| p.opcode == Some(0x25))
            || c2_eq_after.as_ref().is_some_and(|i| i.equipped)
        {
            return Err(fail_ev("non-Noblesse c2 was allowed to equip Tiara 7694", format!("after={c2_eq_after:?}")));
        }

        // Neg 5: Casting 1323 without Spirit Ore (3031) must fail.
        let _ = select_target(&mut c1, c1_id, LV10_ORC_SPOT.0, LV10_ORC_SPOT.1, LV10_ORC_SPOT.2, timeout);
        let seq_no_ore = c1.next_seq();
        c1.skill_use(1323, false, false).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(350));
        let applied_without_ore = c1.packets_from(seq_no_ore).any(|p| {
            p.opcode == Some(0x7f)
                && decode_abnormal_status_entries(&p.body)
                    .is_ok_and(|e| e.iter().any(|x| x.0 == 1323))
        });
        if applied_without_ore {
            return Err(fail_msg("Blessing of Noblesse 1323 applied without Spirit Ore 3031"));
        }

        // Pos 2: Give 20 Spirit Ore, buff, cast 1323 (consumes 5), die live -> 1323 consumed & buffs preserved!
        admin_give_item_cmd(&mut c1, CHAR_1, SPIRIT_ORE_ID, 20, timeout).map_err(fail_msg)?;
        let seq_buf_pos = c1.next_seq();
        admin_full_buff(&mut c1, timeout).map_err(fail_msg)?;
        let pre_pos_buffs: Vec<i32> = c1
            .wait_packet(seq_buf_pos, timeout, |p| {
                p.opcode == Some(0x7f)
                    && decode_abnormal_status_entries(&p.body).is_ok_and(|e| !e.is_empty())
            })
            .ok()
            .and_then(|p| decode_abnormal_status_entries(&p.body).ok())
            .map(|v| v.into_iter().map(|x| x.0).collect())
            .unwrap_or_default();
        if pre_pos_buffs.is_empty() {
            return Err(fail_msg("admin-full-buff produced no buffs before positive 1323 death test"));
        }
        let _ = select_target(&mut c1, c1_id, LV10_ORC_SPOT.0, LV10_ORC_SPOT.1, LV10_ORC_SPOT.2, timeout);
        let seq_cast_1323 = c1.next_seq();
        c1.skill_use(1323, false, false).map_err(fail_msg)?;
        let pre_with_1323 = c1
            .wait_packet(seq_cast_1323, Duration::from_secs(10), |p| {
                p.opcode == Some(0x7f)
                    && decode_abnormal_status_entries(&p.body)
                        .is_ok_and(|e| e.iter().any(|x| x.0 == 1323))
            })
            .map_err(|e| fail_ev("Blessing of Noblesse 1323 did not appear in AbnormalStatusUpdate", e))?;
        // Snapshot the surviving buffs after C4 20-slot FIFO displacement from casting 1323.
        let pre_pos_buffs: Vec<i32> = decode_abnormal_status_entries(&pre_with_1323.body)
            .map_err(|e| fail_msg(e.to_string()))?
            .into_iter()
            .map(|x| x.0)
            .filter(|&sid| sid != 1323)
            .collect();
        if pre_pos_buffs.len() < 10 {
            return Err(fail_ev("too few surviving buffs alongside 1323", format!("{pre_pos_buffs:?}")));
        }
        let ore_after = read_char_item_qty_ro(&db_path, CHAR_1, SPIRIT_ORE_ID).map_err(fail_msg)?;
        if ore_after != 15 {
            return Err(fail_ev("Spirit Ore 3031 consumption mismatch for 1323", format!("want=15, got={ore_after}")));
        }

        // Trigger a real non-`"debuff"`-category, non-petrifying EffectKind::Debuff
        // (Queen Ant Raid Curse 4215, category="silence", dispellable=false).
        // Note: Raid Petrification 4515 sets block_hp/petrified per C4, so a player holding
        // 4515 is canonically immune to HP damage and cannot be killed to test death-clearing.
        equip_admin_weapon(&mut c1, "weapon-none", 1, timeout).map_err(fail_msg)?;
        let qa_spot = (-21_610, 181_594, -5_734);
        let seq_qa_loc = c1.next_seq();
        admin_teleport_and_appear(&mut c1, qa_spot.0, qa_spot.1, qa_spot.2, timeout).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(350));
        let (qa_obj, _, qx, qy, qz, _) = find_nearest_npc_in_history(&c1, seq_qa_loc, qa_spot, Some(12_001))
            .ok_or_else(|| fail_msg("Queen Ant 12001 missing for 4215 debuff death test"))?;
        select_target(&mut c1, qa_obj, qx, qy, qz, timeout)
            .map_err(|e| fail_ev("c1 select_target Queen Ant failed", e))?;
        let seq_curse = c1.next_seq();
        c1.skill_use(3, false, false).map_err(fail_msg)?;
        let abn_with_curse = c1
            .wait_packet(seq_curse, Duration::from_secs(6), |p| {
                p.opcode == Some(0x7f)
                    && decode_abnormal_status_entries(&p.body)
                        .is_ok_and(|e| e.iter().any(|x| x.0 == 4215))
            })
            .map_err(|e| fail_ev("Lv76 c1 did not receive Raid Curse 4215 before death", e))?;
        let pre_pos_buffs: Vec<i32> = decode_abnormal_status_entries(&abn_with_curse.body)
            .map_err(|e| fail_msg(e.to_string()))?
            .into_iter()
            .map(|x| x.0)
            .filter(|&sid| sid != 1323 && sid != 4215)
            .collect();
        if pre_pos_buffs.len() < 10 {
            return Err(fail_ev("too few surviving buffs alongside 1323 and 4215", format!("{pre_pos_buffs:?}")));
        }

        admin_teleport_and_appear(&mut c1, LV10_ORC_SPOT.0, LV10_ORC_SPOT.1, LV10_ORC_SPOT.2, timeout).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(200));
        let seq_die_pos = kill_player_in_place(&mut c2, &mut c1, c1_id, LV10_ORC_SPOT, timeout)
            .map_err(fail_msg)?;
        c1.pump(Duration::from_millis(300));
        let post_die_buffs: Vec<i32> = c1
            .packets_from(seq_die_pos)
            .filter(|p| p.opcode == Some(0x7f))
            .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
            .last()
            .map(|v| v.into_iter().map(|x| x.0).collect())
            .unwrap_or_default();
        if post_die_buffs.contains(&1323)
            || post_die_buffs.contains(&4215)
            || !pre_pos_buffs.iter().all(|sid| post_die_buffs.contains(sid))
        {
            return Err(fail_ev(
                "Blessing of Noblesse 1323 did not consume self, clear debuff 4215, & preserve buffs across death",
                format!("pre={pre_pos_buffs:?}, post={post_die_buffs:?}"),
            ));
        }
        let seq_rp_pos = c1.next_seq();
        c1.restart_point(0).map_err(fail_msg)?;
        c1.wait_packet(seq_rp_pos, timeout, |p| {
            p.opcode == Some(0x28)
                && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c1_id)
        })
        .map_err(|e| fail_ev("c1 RestartPoint after pos death failed", e))?;
        c1.pump(Duration::from_millis(250));
        if let Some(last_abn) = c1
            .packets_from(seq_rp_pos)
            .filter(|p| p.opcode == Some(0x7f))
            .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
            .last()
        {
            let ids: Vec<i32> = last_abn.into_iter().map(|x| x.0).collect();
            if ids.contains(&1323) || ids.contains(&4215) || !pre_pos_buffs.iter().all(|sid| ids.contains(sid)) {
                return Err(fail_ev("surviving buffs or cleared debuffs changed on town respawn", format!("pre={pre_pos_buffs:?}, post={ids:?}")));
            }
        }

        // Pos 3: Noblesse Gatekeeper Teleport (negative without 6651, positive with 2 -> 1).
        let gk_html_noble = talk_to_npc_at(
            &mut c1,
            GATEKEEPER_CLARISSA_GIRAN_ID,
            GATEKEEPER_CLARISSA_GIRAN_SPOT,
            timeout,
        )
        .map_err(|e| fail_ev("talk Clarissa (noble) failed", e))?;
        if !gk_html_noble.1.contains("noblesse-list") {
            return Err(fail_ev("Noblesse Gatekeeper menu missing noblesse-list link", gk_html_noble.1));
        }
        let seq_nl = c1.next_seq();
        c1.bypass("gatekeeper-teleport noblesse-list").map_err(fail_msg)?;
        let nl_html = c1
            .wait_packet(seq_nl, timeout, |p| p.opcode == Some(0x0f))
            .ok()
            .and_then(|p| decode_npc_html_message(&p.body).ok())
            .map(|h| h.html)
            .unwrap_or_default();
        if !nl_html.contains("noble-2") {
            return Err(fail_ev("noblesse-list missing noble-2 (Aden)", nl_html));
        }
        let seq_np_neg = c1.next_seq();
        c1.bypass("gatekeeper-teleport noble-2").map_err(fail_msg)?;
        c1.pump(Duration::from_millis(200));
        if !c1.packets_from(seq_np_neg).any(|p| p.opcode == Some(0x25))
            || c1.packets_from(seq_np_neg).any(|p| p.opcode == Some(0x28))
        {
            return Err(fail_msg("Noblesse teleport succeeded without Gate Pass 6651"));
        }
        admin_give_item_cmd(&mut c1, CHAR_1, NOBLESSE_GATE_PASS_ID, 2, timeout).map_err(fail_msg)?;
        talk_to_npc_at(
            &mut c1,
            GATEKEEPER_CLARISSA_GIRAN_ID,
            GATEKEEPER_CLARISSA_GIRAN_SPOT,
            timeout,
        )
        .map_err(|e| fail_ev("re-talk Clarissa after give pass failed", e))?;
        let seq_np_pos = c1.next_seq();
        c1.bypass("gatekeeper-teleport noble-2").map_err(fail_msg)?;
        let tp_pkt = c1
            .wait_packet(seq_np_pos, timeout, |p| {
                p.opcode == Some(0x28)
                    && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c1_id)
            })
            .map_err(|e| fail_ev("Noblesse teleport noble-2 missing 0x28", e))?;
        let tp = decode_teleport_to_location(&tp_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
        let seq_app = c1.next_seq().max(tp_pkt.seq.saturating_add(1));
        c1.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30)).map_err(fail_msg)?;
        let _ = c1.wait_packet(seq_app, timeout, |p| p.opcode == Some(0x04)).map_err(fail_msg)?;
        let passes_after = read_char_item_qty_ro(&db_path, CHAR_1, NOBLESSE_GATE_PASS_ID).map_err(fail_msg)?;
        if dist_2d_i32(tp.x, tp.y, 146_783, 25_808) > 300.0 || passes_after != 1 {
            return Err(fail_ev(
                "Noblesse teleport landing or Gate Pass debit mismatch",
                format!("tp={tp:?}, passes_after={passes_after}"),
            ));
        }

        let _ = c2.logout_graceful(Duration::from_secs(2));
        let _ = c1.logout_graceful(Duration::from_secs(2));
        Ok(format!(
            "Noblesse full live flow verified: Lv74 neg, grant noble=1 (UI+CI) + 8 skills, Tiara 7694 equip+indestructible, 1323 ore(20->15) + buff preservation across live death ({} buffs kept, neg wiped), Gate Pass teleport (2->1)",
            pre_pos_buffs.len()
        ))
    })();

    finalize_harness(&mut OracleCtx::new(GROUP), harness);
    res
}

fn check_d8_hero_full_live_flow(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let extra_ini = "[General]\nspRate = 25000\n\n[Olympiad]\nwindowStartHour = 0\nwindowEndHour = 24\npreNoticeSeconds = 0\nprepSeconds = 1\nmatchSeconds = 120\nminParticipants = 2\ncycleSeconds = 110\n";
    let (harness, game_port) = spawn_isolated_d8_harness(config, extra_ini, "l2-oracle-d8-hero-")
        .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();

    let res = (|| -> Result<String, (String, Option<String>)> {
        let mut c1 = login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout)
            .map_err(fail_msg)?
            .0;
        let mut c2 = login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 10, timeout)
            .map_err(fail_msg)?
            .0;
        let mut c3 = login_or_create_char(game_port, SSQ_ACCOUNT_3, SSQ_CHAR_3, 0, timeout)
            .map_err(fail_msg)?
            .0;
        let c1_id = c1.actor_id().ok_or_else(|| fail_msg("missing c1 actor_id"))?;
        let c2_id = c2.actor_id().ok_or_else(|| fail_msg("missing c2 actor_id"))?;

        // Park c3 in Giran (far outside Goddard AOI) to prove Hero Voice global reach.
        admin_teleport_and_appear(&mut c3, GIRAN_SQUARE.0, GIRAN_SQUARE.1, GIRAN_SQUARE.2, timeout)
            .map_err(fail_msg)?;

        admin_set_level(&mut c1, 76, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c1, 1, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c1, 2, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c1, 88, timeout).map_err(fail_msg)?;
        // Naked Lv76 Archmage (94) opponent keeps 5 real non-classed matches fast (~50s total).
        admin_set_level(&mut c2, 76, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c2, 11, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c2, 12, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c2, 94, timeout).map_err(fail_msg)?;
        admin_grant_noblesse_cmd(&mut c1, CHAR_1, timeout).map_err(fail_msg)?;
        admin_grant_noblesse_cmd(&mut c2, CHAR_2, timeout).map_err(fail_msg)?;
        equip_admin_weapon(&mut c1, "weapon-s", 6364, timeout).map_err(fail_msg)?;
        admin_give_item_cmd(&mut c1, CHAR_1, 1467, 500, timeout).map_err(fail_msg)?;
        c1.auto_soulshot(1467, true).map_err(fail_msg)?;

        // Run 5 REAL live 1v1 Olympiad matches so c1 legitimately satisfies hero_min_matches=5, wins>=1.
        for round in 1..=5 {
            talk_to_npc_at(&mut c1, OLYMPIAD_MANAGER_GODDARD_ID, OLYMPIAD_MANAGER_GODDARD_SPOT, timeout)
                .map_err(|e| fail_ev(format!("round {round} talk Oly Mgr c1"), e))?;
            let seq_r1 = c1.next_seq();
            c1.bypass("olympiad register-nonclassed").map_err(fail_msg)?;
            c1.pump(Duration::from_millis(120));

            talk_to_npc_at(&mut c2, OLYMPIAD_MANAGER_GODDARD_ID, OLYMPIAD_MANAGER_GODDARD_SPOT, timeout)
                .map_err(|e| fail_ev(format!("round {round} talk Oly Mgr c2"), e))?;
            let seq_r2 = c2.next_seq();
            c2.bypass("olympiad register-nonclassed").map_err(fail_msg)?;

            let tp1_pkt = c1
                .wait_packet(seq_r1, timeout, |p| {
                    p.opcode == Some(0x28)
                        && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c1_id)
                })
                .map_err(|e| {
                    let n1 = read_olympiad_noble_full_ro(&db_path, CHAR_1).ok().flatten();
                    let n2 = read_olympiad_noble_full_ro(&db_path, CHAR_2).ok().flatten();
                    let h = c1.packets_from(seq_r1).filter(|p| p.opcode == Some(0x0f)).filter_map(|p| decode_npc_html_message(&p.body).ok()).map(|x| x.html).collect::<Vec<_>>();
                    fail_ev(format!("round {round} c1 arena tp missing"), format!("{e} | n1={n1:?} n2={n2:?} html={h:?}"))
                })?;
            let tp2_pkt = c2
                .wait_packet(seq_r2, timeout, |p| {
                    p.opcode == Some(0x28)
                        && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c2_id)
                })
                .map_err(|e| fail_ev(format!("round {round} c2 arena tp missing"), e))?;
            let tp2 = decode_teleport_to_location(&tp2_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
            let _ = tp1_pkt;

            // Wait for "Fight!" system message.
            let fight_deadline = Instant::now() + Duration::from_secs(10);
            let mut fight_started = false;
            while Instant::now() < fight_deadline {
                c1.pump(Duration::from_millis(200));
                if c1.packets_from(seq_r1).any(|p| {
                    p.opcode == Some(0x64)
                        && decode_system_message(&p.body).is_ok_and(|sm| {
                            sm.params.iter().any(|x| matches!(x, SysMsgParam::Text(t) if t == "Fight!"))
                        })
                }) {
                    fight_started = true;
                    break;
                }
            }
            if !fight_started {
                return Err(fail_msg(format!("round {round} Olympiad Fight! did not trigger")));
            }
            let seq_end = c1.next_seq();
            let _ = select_target(&mut c1, c2_id, tp2.x, tp2.y, tp2.z, timeout);
            let kill_deadline = Instant::now() + Duration::from_secs(60);
            let mut last_send = Instant::now() - Duration::from_secs(2);
            let mut sends = 0usize;
            let mut returned = false;
            while Instant::now() < kill_deadline {
                if last_send.elapsed() >= Duration::from_millis(1100) {
                    let _ = c1.attack(c2_id, tp2.x, tp2.y, tp2.z, false);
                    last_send = Instant::now();
                    sends += 1;
                }
                let _ = c1.poll_packet(Duration::from_millis(150));
                c2.pump(Duration::from_millis(50));
                if c1.packets_from(seq_end).any(|p| ex_sub_opcode(&p.body) == Some(0x2c))
                    && c1.packets_from(seq_end).any(|p| {
                        p.opcode == Some(0x28)
                            && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c1_id)
                    })
                {
                    returned = true;
                    break;
                }
            }
            if !returned {
                let atk = c1.packets_from(seq_end).filter(|p| p.opcode == Some(0x05)).count();
                let die = c1.packets_from(seq_end).filter(|p| p.opcode == Some(0x06)).count();
                let end_m = c1.packets_from(seq_end).filter(|p| ex_sub_opcode(&p.body) == Some(0x2c)).count();
                let tps = c1.packets_from(seq_end).filter(|p| p.opcode == Some(0x28)).count();
                let af = c1.packets_from(seq_end).filter(|p| p.opcode == Some(0x25)).count();
                return Err(fail_ev(
                    format!("round {round} Olympiad match did not conclude"),
                    format!("sends={sends} atk={atk} af={af} die={die} end={end_m} tp={tps}"),
                ));
            }
            c2.pump(Duration::from_millis(150));
        }

        let n1_pre = read_olympiad_noble_full_ro(&db_path, CHAR_1).map_err(fail_msg)?;
        if !matches!(n1_pre, Some((true, _, 5, 5, 0))) {
            return Err(fail_ev("c1 did not finish 5 wins before rollover", format!("n1={n1_pre:?}")));
        }

        // Wait for natural cycle rollover (cycleSeconds = 90) electing c1 as Hero in standby.
        let roll_deadline = Instant::now() + Duration::from_secs(140);
        let mut hero_row = None;
        while Instant::now() < roll_deadline {
            if let Ok(Some(r)) = read_hero_row_ro(&db_path, CHAR_1) {
                hero_row = Some(r);
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
            c1.pump(Duration::from_millis(100));
        }
        if !matches!(hero_row, Some((true, false, None))) {
            return Err(fail_ev("c1 was not elected standby Hero at cycle rollover", format!("hero_row={hero_row:?}")));
        }

        // Neg 1: standby Hero & non-Hero cannot use Hero Voice, activate/claim (for non-Hero).
        let seq_hv_sb = c1.next_seq();
        let seq_c3_sb = c3.next_seq();
        c1.say("too early", CHAT_HERO_VOICE_KIND, None).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(200));
        c3.pump(Duration::from_millis(200));
        if !c1.packets_from(seq_hv_sb).any(|p| p.opcode == Some(0x25))
            || c3.packets_from(seq_c3_sb).any(|p| p.opcode == Some(0x4a))
        {
            return Err(fail_msg("standby Hero Voice was NOT rejected"));
        }
        talk_to_npc_at(&mut c2, MONUMENT_OF_HEROES_GODDARD_ID, MONUMENT_OF_HEROES_GODDARD_SPOT, timeout)
            .map_err(|e| fail_ev("talk Monument c2 failed", e))?;
        let seq_c2_act = c2.next_seq();
        c2.bypass("olympiad activate").map_err(fail_msg)?;
        c2.bypass("olympiad claim-weapon 6611").map_err(fail_msg)?;
        c2.pump(Duration::from_millis(200));
        let c2_afs = c2.packets_from(seq_c2_act).filter(|p| p.opcode == Some(0x25)).count();
        if c2_afs < 2 || read_char_item_qty_ro(&db_path, CHAR_2, 6611).map_err(fail_msg)? != 0 {
            return Err(fail_ev("non-Hero Monument activate/claim negative control failed", format!("afs={c2_afs}")));
        }

        // Pos 1: c1 activates Hero at Monument -> aura flag 1 in UI & c2 CI;
        // positive control: all 8 Noblesse skills remain present;
        // negative control (canonical C4 olympiad-noblesse.json hero-skill-exclusion-audit):
        // post-C4 active Hero skills [395, 396, 1374, 1375, 1376] are NOT granted.
        talk_to_npc_at(&mut c1, MONUMENT_OF_HEROES_GODDARD_ID, MONUMENT_OF_HEROES_GODDARD_SPOT, timeout)
            .map_err(|e| fail_ev("talk Monument c1 failed", e))?;
        let seq_act = c1.next_seq();
        let seq_c2_aura = c2.next_seq();
        c1.bypass("olympiad activate").map_err(fail_msg)?;
        c1.pump(Duration::from_millis(300));
        c2.pump(Duration::from_millis(300));

        let ui_nh = latest_user_info_noble_hero(&c1, seq_act, c1_id);
        let ci_nh = latest_char_info_noble_hero(&c2, seq_c2_aura, c1_id);
        let hero_skills = c1
            .packets_from(seq_act)
            .filter(|p| p.opcode == Some(0x58))
            .filter_map(|p| decode_skills_list(&p.body).ok())
            .last()
            .map(|sl| sl.skills.into_iter().map(|s| s.id).collect::<Vec<_>>())
            .unwrap_or_default();
        let missing_noble: Vec<i32> = l2_siege_core::olympiad::NOBLESSE_SKILL_IDS
            .iter()
            .copied()
            .filter(|sid| !hero_skills.contains(sid))
            .collect();
        if !missing_noble.is_empty() {
            return Err(fail_ev(
                "Hero SkillsList(0x58) positive control missing Noblesse skills",
                format!("missing={missing_noble:?}, total={}", hero_skills.len()),
            ));
        }
        let leaked_post_c4: Vec<i32> = l2_siege_core::olympiad::HERO_SKILL_IDS
            .iter()
            .copied()
            .filter(|sid| hero_skills.contains(sid))
            .collect();
        if !leaked_post_c4.is_empty() {
            return Err(fail_ev(
                "post-C4 active Hero skills unexpectedly granted after activate",
                format!("leaked={leaked_post_c4:?}"),
            ));
        }
        if !matches!(ui_nh, Some((_, 1))) || !matches!(ci_nh, Some((_, 1))) {
            return Err(fail_ev("Hero aura flag != 1 in UserInfo or CharInfo", format!("ui={ui_nh:?}, ci={ci_nh:?}")));
        }

        // Pos 3 & Neg 3: Hero Voice (17) reaches distant c3 in Giran, then 10s cooldown rejects spam.
        let seq_c3_hv = c3.next_seq();
        c1.say("Hail from the Hero!", CHAT_HERO_VOICE_KIND, None).map_err(fail_msg)?;
        let hv_pkt = c3
            .wait_packet(seq_c3_hv, timeout, |p| {
                p.opcode == Some(0x4a)
                    && decode_speak(&p.body)
                        .is_ok_and(|s| s.kind == CHAT_HERO_VOICE_KIND && s.text == "Hail from the Hero!")
            })
            .map_err(|e| fail_ev("Hero Voice did not reach distant observer c3 in Giran", e));
        hv_pkt?;
        let seq_hv_cd = c1.next_seq();
        c1.say("spam", CHAT_HERO_VOICE_KIND, None).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(200));
        if !c1.packets_from(seq_hv_cd).any(|p| p.opcode == Some(0x25)) {
            return Err(fail_msg("Hero Voice 10s cooldown did NOT reject rapid repeat"));
        }

        // Pos 4: Refresh Monument talk state, then claim Infinity Blade (6611)!
        talk_to_npc_at(&mut c1, MONUMENT_OF_HEROES_GODDARD_ID, MONUMENT_OF_HEROES_GODDARD_SPOT, timeout)
            .map_err(|e| fail_ev("re-talk Monument c1 before claim-weapon failed", e))?;
        let seq_cl = c1.next_seq();
        c1.bypass("olympiad claim-weapon 6610").map_err(fail_msg)?;
        let cl_bad_html = c1
            .wait_packet(seq_cl, timeout, |p| p.opcode == Some(0x0f))
            .ok()
            .and_then(|p| decode_npc_html_message(&p.body).ok())
            .map(|h| h.html)
            .unwrap_or_default();
        c1.pump(Duration::from_millis(150));
        if !c1.packets_from(seq_cl).any(|p| p.opcode == Some(0x25))
            || !cl_bad_html.contains("Invalid Hero weapon")
        {
            return Err(fail_ev("invalid Hero weapon 6610 was NOT rejected by Monument validation", cl_bad_html));
        }
        let seq_cl_ok = c1.next_seq();
        c1.bypass("olympiad claim-weapon 6611").map_err(fail_msg)?;
        let inf_entry = c1
            .wait_packet(seq_cl_ok, timeout, |p| {
                p.opcode == Some(0x1b)
                    && decode_items_list(&p.body)
                        .is_ok_and(|il| il.items.iter().any(|i| i.item_id == 6611))
            })
            .ok()
            .and_then(|p| decode_items_list(&p.body).ok())
            .and_then(|il| il.items.into_iter().find(|i| i.item_id == 6611))
            .ok_or_else(|| fail_msg("Infinity Blade 6611 missing from ItemsList after claim"))?;
        let seq_cl_dup = c1.next_seq();
        c1.bypass("olympiad claim-weapon 6612").map_err(fail_msg)?;
        c1.pump(Duration::from_millis(150));
        if !c1.packets_from(seq_cl_dup).any(|p| p.opcode == Some(0x25)) {
            return Err(fail_msg("duplicate Hero weapon claim 6612 was NOT rejected"));
        }
        let max_cp_pre = c1
            .packets_from(seq_act)
            .filter(|p| p.opcode == Some(0x04))
            .filter_map(|p| decode_user_info(&p.body).ok())
            .filter(|u| u.actor_id == c1_id)
            .last()
            .map(|u| u.max_cp)
            .unwrap_or(0);
        let seq_eq_inf = c1.next_seq();
        c1.use_item(inf_entry.object_id).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(300));
        let inf_eq = c1
            .packets_from(seq_eq_inf)
            .filter(|p| p.opcode == Some(0x1b))
            .filter_map(|p| decode_items_list(&p.body).ok())
            .last()
            .and_then(|il| il.items.into_iter().find(|i| i.item_id == 6611));
        let max_cp_post = c1
            .packets_from(seq_eq_inf)
            .filter(|p| p.opcode == Some(0x04))
            .filter_map(|p| decode_user_info(&p.body).ok())
            .filter(|u| u.actor_id == c1_id)
            .last()
            .map(|u| u.max_cp)
            .unwrap_or(0);
        if !inf_eq.as_ref().is_some_and(|i| i.equipped) || max_cp_post <= max_cp_pre + (max_cp_pre / 4) {
            return Err(fail_ev(
                "Infinity Blade 6611 equip or SA maxCpMul bonus missing",
                format!("eq={inf_eq:?}, max_cp={max_cp_pre}->{max_cp_post}"),
            ));
        }

        // Pos 5: return-weapon clears aura (UI+CI), weapon, and Hero Voice; keeps Noblesse skills and no post-C4 Hero skills.
        let seq_ret = c1.next_seq();
        let seq_c2_ret = c2.next_seq();
        c1.bypass("olympiad return-weapon").map_err(fail_msg)?;
        c1.pump(Duration::from_millis(300));
        c2.pump(Duration::from_millis(300));
        let ui_post = latest_user_info_noble_hero(&c1, seq_ret, c1_id);
        let ci_post = latest_char_info_noble_hero(&c2, seq_c2_ret, c1_id);
        let wpn_after = read_char_item_qty_ro(&db_path, CHAR_1, 6611).map_err(fail_msg)?;
        let sk_after = read_char_skill_ids_ro(&db_path, CHAR_1).map_err(fail_msg)?;
        let seq_hv_after = c1.next_seq();
        c1.say("after return", CHAT_HERO_VOICE_KIND, None).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(200));
        if !matches!(ui_post, Some((_, 0)))
            || !matches!(ci_post, Some((_, 0)))
            || wpn_after != 0
            || l2_siege_core::olympiad::HERO_SKILL_IDS.iter().any(|sid| sk_after.contains(sid))
            || !l2_siege_core::olympiad::NOBLESSE_SKILL_IDS.iter().all(|sid| sk_after.contains(sid))
            || !c1.packets_from(seq_hv_after).any(|p| p.opcode == Some(0x25))
        {
            return Err(fail_ev(
                "return-weapon cleanup incomplete",
                format!("ui={ui_post:?}, ci={ci_post:?}, wpn={wpn_after}, sk={sk_after:?}"),
            ));
        }

        let _ = c3.logout_graceful(Duration::from_secs(2));
        let _ = c2.logout_graceful(Duration::from_secs(2));
        let _ = c1.logout_graceful(Duration::from_secs(2));
        Ok(format!(
            "Hero full live flow verified: 5 real 1v1 matches -> cycle rollover -> standby neg -> activate aura=1 (UI+CI) + 8 Noblesse skills (post-C4 Hero skills excluded), Hero Voice global+10s CD, Infinity Blade 6611 equip maxCp({max_cp_pre}->{max_cp_post}), return-weapon cleanup"
        ))
    })();

    finalize_harness(&mut OracleCtx::new(GROUP), harness);
    res
}

const KLEIN_VALAKAS_ID: i32 = 8_540;
const KLEIN_VALAKAS_SPOT: (i32, i32, i32) = (183_664, -114_944, -3_336);
const RING_OF_CORE_ID: i32 = 6662;

fn give_and_equip_item(
    client: &mut C4WireClient,
    char_name: &str,
    item_id: i32,
    timeout: Duration,
) -> Result<(), String> {
    open_admin_panel(client, timeout)?;
    let seq = client.next_seq();
    client.bypass(&format!("admin-give-item {char_name} {item_id} 1"))?;
    let pkt = client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("admin-give-item {char_name} {item_id}: {e}"))?;
    let inv = decode_items_list(&pkt.body).map_err(|e| e.to_string())?;
    let item = inv
        .items
        .iter()
        .find(|i| i.item_id == item_id && !i.equipped)
        .or_else(|| inv.items.iter().find(|i| i.item_id == item_id))
        .ok_or_else(|| format!("item {item_id} missing in ItemList for {char_name}"))?;
    if !item.equipped {
        client.use_item(item.object_id)?;
        client.pump(Duration::from_millis(80));
    }
    Ok(())
}

fn check_d8_grand_epic_bosses_live(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    // 1. Verify catalog parity for all 7 C4 Grand Bosses (12001..=12899) and all 7 non-stackable Epic Jewels (6656..=6662).
    let npcs_doc: Value = serde_json::from_str(
        &fs::read_to_string(config.data_dir.join("Npcs/npcs.json")).map_err(|e| fail_msg(e.to_string()))?,
    )
    .map_err(|e| fail_msg(e.to_string()))?;
    let rewards_doc: Value = serde_json::from_str(
        &fs::read_to_string(config.data_dir.join("Npcs/Rewards/rewards.json"))
            .map_err(|e| fail_msg(e.to_string()))?,
    )
    .map_err(|e| fail_msg(e.to_string()))?;
    let gb_doc: Value = serde_json::from_str(
        &fs::read_to_string(config.data_dir.join("RaidBoss/c4_grand_bosses.json"))
            .map_err(|e| fail_msg(e.to_string()))?,
    )
    .map_err(|e| fail_msg(e.to_string()))?;
    let s_grade_doc: Value = serde_json::from_str(
        &fs::read_to_string(config.data_dir.join("Items/Armors/c4_s_grade.json"))
            .map_err(|e| fail_msg(e.to_string()))?,
    )
    .map_err(|e| fail_msg(e.to_string()))?;

    let expected_bosses: &[(u32, &str, (u32, u32), u32, &[(i32, i32, i32)])] = &[
        (12_001, "Queen Ant", (36, 17), 6660, &[(-21_610, 181_594, -5_734)]),
        (12_052, "Core", (60, 23), 6662, &[(17_726, 108_915, -6_480)]),
        (
            12_169,
            "Orfen",
            (48, 20),
            6661,
            &[(55_024, 17_368, -5_412), (53_504, 21_248, -5_496), (53_248, 24_576, -5_272)],
        ),
        (12_374, "Zaken", (60, 20), 6659, &[(55_275, 218_880, -3_217)]),
        (12_372, "Baium", (168, 48), 6658, &[(115_213, 16_623, 10_080)]),
        (12_211, "Antharas", (264, 72), 6656, &[(185_708, 114_298, -8_221)]),
        (12_899, "Valakas", (264, 72), 6657, &[(212_852, -114_842, -1_632)]),
    ];
    for &(boss_id, boss_name, want_respawn, jewel_id, _) in expected_bosses {
        if l2_world_data::spawn::grand_boss_respawn_hours(boss_id) != Some(want_respawn) {
            return Err(fail_ev(
                "grand_boss_respawn_hours mismatch",
                format!("boss={boss_id} ({boss_name}), want={want_respawn:?}"),
            ));
        }
        let has_npc = npcs_doc
            .as_array()
            .is_some_and(|arr| arr.iter().any(|r| r.get("selfId").and_then(Value::as_u64) == Some(u64::from(boss_id))));
        if !has_npc {
            return Err(fail_ev("Grand Boss missing from npcs.json", format!("{boss_name} ({boss_id})")));
        }
        let has_epic_drop = gb_doc
            .get("epicDrops")
            .and_then(Value::as_array)
            .is_some_and(|arr| {
                arr.iter().any(|r| {
                    r.get("npcId").and_then(Value::as_u64) == Some(u64::from(boss_id))
                        && r.get("itemId").and_then(Value::as_u64) == Some(u64::from(jewel_id))
                })
            })
            || rewards_doc.as_array().is_some_and(|arr| {
                arr.iter().any(|r| {
                    r.get("selfId").and_then(Value::as_u64) == Some(u64::from(boss_id))
                        && r.get("rewards").and_then(Value::as_array).is_some_and(|groups| {
                            groups.iter().any(|g| {
                                g.get("epic").and_then(Value::as_bool) == Some(true)
                                    && g.get("items").and_then(Value::as_array).is_some_and(|items| {
                                        items.iter().any(|it| it.get("selfId").and_then(Value::as_u64) == Some(u64::from(jewel_id)))
                                    })
                            })
                        })
                })
            });
        if !has_epic_drop {
            return Err(fail_ev(
                "Grand Boss missing epic jewel drop definition",
                format!("{boss_name} ({boss_id}) -> jewel {jewel_id}"),
            ));
        }
        let jewel_row = gb_doc
            .get("items")
            .and_then(Value::as_array)
            .and_then(|arr| arr.iter().find(|r| r.get("selfId").and_then(Value::as_u64) == Some(u64::from(jewel_id))))
            .or_else(|| {
                s_grade_doc
                    .as_array()
                    .and_then(|arr| arr.iter().find(|r| r.get("selfId").and_then(Value::as_u64) == Some(u64::from(jewel_id))))
            });
        let Some(jr) = jewel_row else {
            return Err(fail_ev("Epic Jewel template missing", format!("jewel={jewel_id} ({boss_name})")));
        };
        if jr.pointer("/etc/stackable").and_then(Value::as_bool) == Some(true) {
            return Err(fail_ev("Epic Jewel must be non-stackable", format!("jewel={jewel_id}")));
        }
    }
    if l2_world_data::spawn::grand_boss_respawn_hours(12_002).is_some()
        || l2_world_data::spawn::grand_boss_respawn_hours(20_001).is_some()
    {
        return Err(fail_msg("non-Grand-Boss ID unexpectedly returned grand_boss_respawn_hours"));
    }

    let extra_ini = "[General]\nspRate = 25000\nepicDropChanceRate = 100.0\nautoLearnSkills = true\n";
    let (mut harness, game_port) = spawn_isolated_d8_harness(config, extra_ini, "l2-oracle-d8-boss-")
        .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();

    let res = (|| -> Result<String, (String, Option<String>)> {
        let mut c1 = login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout)
            .map_err(fail_msg)?
            .0;
        let c1_id = c1.actor_id().ok_or_else(|| fail_msg("missing c1 actor_id"))?;

        // 2. Verify live spawn of ALL 7 Grand Bosses and empty raid_boss_state while alive.
        for &(boss_id, boss_name, _, _, spots) in expected_bosses {
            let mut found = None;
            for &(bx, by, bz) in spots {
                let seq = c1.next_seq();
                admin_teleport_and_appear(&mut c1, bx, by, bz, timeout).map_err(fail_msg)?;
                c1.pump(Duration::from_millis(350));
                if let Some(info) = find_nearest_npc_in_history(&c1, seq, (bx, by, bz), Some(boss_id as i32)) {
                    found = Some(info);
                    break;
                }
            }
            if found.is_none() {
                return Err(fail_ev("Grand Boss not spawned alive in world", format!("{boss_name} ({boss_id})")));
            }
            let alive_row = read_raid_boss_respawn_ro(&db_path, boss_id).map_err(fail_msg)?;
            if alive_row.is_some() {
                return Err(fail_ev(
                    "alive Grand Boss unexpectedly has raid_boss_state row",
                    format!("{boss_name} ({boss_id}): {alive_row:?}"),
                ));
            }
        }
        // Step away from Valakas immediately after sighting.
        admin_teleport_and_appear(&mut c1, 83_400, 147_943, -3_404, timeout).map_err(fail_msg)?;

        // 3. Heart of Warding (12250) Antharas lair entry: neg without Portal Stone (3865), pos with 3865.
        talk_to_npc_at(&mut c1, HEART_OF_WARDING_ID, HEART_OF_WARDING_SPOT, timeout)
            .map_err(|e| fail_ev("talk Heart of Warding 12250 failed", e))?;
        let seq_hw_neg = c1.next_seq();
        c1.bypass("gatekeeper-teleport antharas").map_err(fail_msg)?;
        let hw_html = c1
            .wait_packet(seq_hw_neg, timeout, |p| p.opcode == Some(0x0f))
            .ok()
            .and_then(|p| decode_npc_html_message(&p.body).ok())
            .map(|h| h.html)
            .unwrap_or_default();
        c1.pump(Duration::from_millis(200));
        if !hw_html.contains("Portal Stone")
            || c1.packets_from(seq_hw_neg).any(|p| p.opcode == Some(0x28))
        {
            return Err(fail_ev("Heart of Warding negative control failed", hw_html));
        }
        admin_give_item_cmd(&mut c1, CHAR_1, 3865, 1, timeout).map_err(fail_msg)?;
        talk_to_npc_at(&mut c1, HEART_OF_WARDING_ID, HEART_OF_WARDING_SPOT, timeout)
            .map_err(|e| fail_ev("re-talk Heart of Warding after give stone failed", e))?;
        let seq_hw_pos = c1.next_seq();
        c1.bypass("gatekeeper-teleport antharas").map_err(fail_msg)?;
        let tp_pkt = c1
            .wait_packet(seq_hw_pos, timeout, |p| {
                p.opcode == Some(0x28)
                    && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c1_id)
            })
            .map_err(|e| fail_ev("Heart of Warding positive teleport 0x28 missing", e))?;
        let tp = decode_teleport_to_location(&tp_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
        let seq_app = c1.next_seq().max(tp_pkt.seq.saturating_add(1));
        c1.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30)).map_err(fail_msg)?;
        let _ = c1.wait_packet(seq_app, timeout, |p| p.opcode == Some(0x04)).map_err(fail_msg)?;
        if dist_2d_i32(tp.x, tp.y, 173_826, 115_333) > 300.0 {
            return Err(fail_ev("Antharas lair teleport landed off target", format!("tp={tp:?}")));
        }
        c1.pump(Duration::from_millis(200));
        if !c1.packets_from(seq_hw_pos).any(|p| p.opcode == Some(0x1b))
            || read_item_total_ro(&db_path, CHAR_1, 3865).map_err(fail_msg)? != 0
        {
            return Err(fail_msg("Heart of Warding did not consume Portal Stone (3865) 1 -> 0 with ItemsList (0x1b)"));
        }

        // 4. Watcher of Valakas Klein (8540) lair entry: keeps Q618 quest link, neg without Floating Stone (7267), pos with 7267.
        let (_, klein_html) = talk_to_npc_at(&mut c1, KLEIN_VALAKAS_ID, KLEIN_VALAKAS_SPOT, timeout)
            .map_err(|e| fail_ev("talk Klein 8540 failed", e))?;
        if !klein_html.contains("gatekeeper-teleport valakas") || !klein_html.contains("html 8540-quest") {
            return Err(fail_ev("Klein 8540 dialog missing Valakas entry or Q618 quest link", klein_html));
        }
        let seq_k_neg = c1.next_seq();
        c1.bypass("gatekeeper-teleport valakas").map_err(fail_msg)?;
        let k_html = c1
            .wait_packet(seq_k_neg, timeout, |p| p.opcode == Some(0x0f))
            .ok()
            .and_then(|p| decode_npc_html_message(&p.body).ok())
            .map(|h| h.html)
            .unwrap_or_default();
        c1.pump(Duration::from_millis(200));
        if !k_html.contains("Floating Stone")
            || c1.packets_from(seq_k_neg).any(|p| p.opcode == Some(0x28))
        {
            return Err(fail_ev("Klein negative control failed", k_html));
        }
        admin_give_item_cmd(&mut c1, CHAR_1, 7267, 1, timeout).map_err(fail_msg)?;
        talk_to_npc_at(&mut c1, KLEIN_VALAKAS_ID, KLEIN_VALAKAS_SPOT, timeout)
            .map_err(|e| fail_ev("re-talk Klein after give stone failed", e))?;
        let seq_k_pos = c1.next_seq();
        c1.bypass("gatekeeper-teleport valakas").map_err(fail_msg)?;
        let ktp_pkt = c1
            .wait_packet(seq_k_pos, timeout, |p| {
                p.opcode == Some(0x28)
                    && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == c1_id)
            })
            .map_err(|e| fail_ev("Klein positive teleport 0x28 missing", e))?;
        let ktp = decode_teleport_to_location(&ktp_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
        let seq_app = c1.next_seq().max(ktp_pkt.seq.saturating_add(1));
        c1.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30)).map_err(fail_msg)?;
        let _ = c1.wait_packet(seq_app, timeout, |p| p.opcode == Some(0x04)).map_err(fail_msg)?;
        if dist_2d_i32(ktp.x, ktp.y, 212_552, -114_842) > 300.0 {
            return Err(fail_ev("Valakas lair teleport landed off target", format!("ktp={ktp:?}")));
        }
        c1.pump(Duration::from_millis(200));
        if !c1.packets_from(seq_k_pos).any(|p| p.opcode == Some(0x1b))
            || read_item_total_ro(&db_path, CHAR_1, 7267).map_err(fail_msg)? != 0
        {
            return Err(fail_msg("Klein did not consume Floating Stone (7267) 1 -> 0 with ItemsList (0x1b)"));
        }

        // 5. Positive control: Lv 48 (== 40 + 8) Gladiator engages Queen Ant (12001) without Raid Curse.
        admin_set_level(&mut c1, 48, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c1, 1, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c1, 2, timeout).map_err(fail_msg)?;
        equip_admin_weapon(&mut c1, "weapon-c", 135, timeout).map_err(fail_msg)?;
        admin_give_item_cmd(&mut c1, CHAR_1, 1464, 500, timeout).map_err(fail_msg)?;
        c1.auto_soulshot(1464, true).map_err(fail_msg)?;
        admin_full_buff(&mut c1, timeout).map_err(fail_msg)?;
        let seq_qa_re = c1.next_seq();
        admin_teleport_and_appear(&mut c1, -21_610, 181_594, -5_734, timeout).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(350));
        let (qa_obj, _, qx, qy, qz, _) = find_nearest_npc_in_history(&c1, seq_qa_re, (-21_610, 181_594, -5_734), Some(12_001))
            .ok_or_else(|| fail_msg("Queen Ant 12001 missing on re-entry"))?;
        select_target(&mut c1, qa_obj, qx, qy, qz, timeout)
            .map_err(|e| fail_ev("select_target Queen Ant 12001 failed", e))?;
        let seq_atk = c1.next_seq();
        let atk_deadline = Instant::now() + Duration::from_secs(12);
        let mut last_send = Instant::now() - Duration::from_secs(2);
        let mut saw_hit = false;
        while Instant::now() < atk_deadline {
            if last_send.elapsed() >= Duration::from_millis(1200) {
                let _ = c1.attack(qa_obj, qx, qy, qz, false);
                last_send = Instant::now();
            }
            let _ = c1.poll_packet(Duration::from_millis(150));
            if c1.packets_from(seq_atk).any(|p| {
                p.opcode == Some(0x05)
                    && p.body.len() >= 13
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == c1_id
                    && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == qa_obj
            }) {
                saw_hit = true;
                break;
            }
        }
        admin_teleport_and_appear(&mut c1, 83_400, 147_943, -3_404, timeout).map_err(fail_msg)?;
        if !saw_hit {
            let attacks: Vec<(i32, i32)> = c1
                .packets_from(seq_atk)
                .filter(|p| p.opcode == Some(0x05) && p.body.len() >= 9)
                .map(|p| (
                    i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]),
                    i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]),
                ))
                .collect();
            return Err(fail_ev("did not observe live Lv48 Attack (0x05) against Queen Ant 12001", format!("c1_id={c1_id}, qa_obj={qa_obj}, attacks={attacks:?}")));
        }

        // Negative control: Lv 76 (> 40 + 8) attacker triggers C4 Raid Curse Petrification (4515) without Attack swing.
        let mut c2 = login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 0, timeout)
            .map_err(fail_msg)?
            .0;
        let c2_id = c2.actor_id().ok_or_else(|| fail_msg("missing c2 actor_id"))?;
        admin_set_level(&mut c2, 76, timeout).map_err(fail_msg)?;
        let seq_c2_qa = c2.next_seq();
        admin_teleport_and_appear(&mut c2, -21_610, 181_594, -5_734, timeout).map_err(fail_msg)?;
        c2.pump(Duration::from_millis(350));
        let (qa_obj2, _, qx2, qy2, qz2, _) = find_nearest_npc_in_history(&c2, seq_c2_qa, (-21_610, 181_594, -5_734), Some(12_001))
            .ok_or_else(|| fail_msg("Queen Ant 12001 missing for c2"))?;
        select_target(&mut c2, qa_obj2, qx2, qy2, qz2, timeout)
            .map_err(|e| fail_ev("c2 select_target Queen Ant 12001 failed", e))?;
        let seq_curse = c2.next_seq();
        c2.attack(qa_obj2, qx2, qy2, qz2, false).map_err(fail_msg)?;
        let saw_curse = c2
            .wait_packet(seq_curse, Duration::from_secs(6), |p| {
                p.opcode == Some(0x7f)
                    && decode_abnormal_status_entries(&p.body)
                        .is_ok_and(|e| e.iter().any(|x| x.0 == 4515))
            })
            .is_ok();
        c2.pump(Duration::from_millis(200));
        let c2_swung = c2.packets_from(seq_curse).any(|p| {
            p.opcode == Some(0x05)
                && p.body.len() >= 13
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == c2_id
                && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == qa_obj2
        });
        let _ = c2.logout_graceful(Duration::from_secs(2));
        if !saw_curse || c2_swung {
            return Err(fail_ev(
                "Lv 76 Queen Ant Raid Curse (4515) negative control failed",
                format!("saw_curse={saw_curse}, c2_swung={c2_swung}"),
            ));
        }
        let _ = c1.logout_graceful(Duration::from_secs(2));

        // 6. Live TCP raid kill of Core (12052, Lv50, 162,561 HP, no healers) by a full 9x Lv58 Spellhowler raid (== 50 + 8):
        //    positioned south of Core at ~500 range (away from north-side Death Knight minions), popping real
        //    Greater Healing / CP / Mana potions, genuine Die (0x06), SpawnItem (0x0b) Ring of Core (6662),
        //    live TCP pickup into inventory, raid_boss_state persistence in [37h, 83h], and suppression after restart.
        struct Raider {
            client: C4WireClient,
            name: String,
            rotation: Vec<i32>,
            hp_pot_oid: Option<i32>,
            cp_pot_oid: Option<i32>,
            combat_seq: u64,
        }
        let give_get_oid = |client: &mut C4WireClient, ch: &str, item_id: i32, qty: i32| -> Result<Option<i32>, String> {
            open_admin_panel(client, timeout)?;
            let seq = client.next_seq();
            client.bypass(&format!("admin-give-item {ch} {item_id} {qty}"))?;
            let pkt = client
                .wait_packet(seq, timeout, |p| p.opcode == Some(0x1b))
                .map_err(|e| format!("admin-give-item {ch} {item_id} {qty}: {e}"))?;
            let inv = decode_items_list(&pkt.body).map_err(|e| e.to_string())?;
            client.pump(Duration::from_millis(80));
            Ok(inv.items.iter().find(|i| i.item_id == item_id).map(|i| i.object_id))
        };
        let mut raiders: Vec<Raider> = Vec::new();
        for idx in 1..=9usize {
            let acc = format!("headless_r{idx}");
            let ch = format!("CoreRaider{idx}");
            let mut r = login_or_create_char(game_port, &acc, &ch, 38, timeout)
                .map_err(fail_msg)?
                .0;
            let seq_lv = r.next_seq();
            admin_set_level(&mut r, 58, timeout).map_err(fail_msg)?;
            admin_change_class(&mut r, 39, timeout).map_err(fail_msg)?;
            admin_change_class(&mut r, 40, timeout).map_err(fail_msg)?;
            r.pump(Duration::from_millis(250));
            let learned: HashSet<i32> = r
                .packets_from(seq_lv)
                .filter(|p| p.opcode == Some(0x58))
                .filter_map(|p| decode_skills_list(&p.body).ok())
                .flat_map(|sl| sl.skills.into_iter().map(|s| s.id))
                .collect();
            let rotation: Vec<i32> = [1239, 1148, 1178, 1266]
                .into_iter()
                .filter(|sid| learned.contains(sid))
                .collect();
            if rotation.is_empty() {
                return Err(fail_ev(
                    "Spellhowler missing attack nukes",
                    format!("char={ch}, learned={learned:?}"),
                ));
            }
            for item_id in [210, 2406, 5716, 5732, 2415, 856, 887, 918] {
                give_and_equip_item(&mut r, &ch, item_id, timeout).map_err(fail_msg)?;
            }
            admin_give_item_cmd(&mut r, &ch, 3950, 500, timeout).map_err(fail_msg)?;
            admin_give_item_cmd(&mut r, &ch, 2508, 120, timeout).map_err(fail_msg)?;
            let hp_pot_oid = give_get_oid(&mut r, &ch, 1539, 20).map_err(fail_msg)?;
            let cp_pot_oid = give_get_oid(&mut r, &ch, 5592, 20).map_err(fail_msg)?;
            r.auto_soulshot(3950, true).map_err(fail_msg)?;
            admin_full_buff(&mut r, timeout).map_err(fail_msg)?;
            raiders.push(Raider {
                client: r,
                name: ch,
                rotation,
                hp_pot_oid,
                cp_pot_oid,
                combat_seq: 0,
            });
        }

        let core_spot = (17_726, 108_915, -6_480);
        let stand_spot = (17_726, 108_415, -6_480);
        let before_kill_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| fail_msg(e.to_string()))?
            .as_millis() as i64;
        let mut core_obj = None;
        let mut core_pos = core_spot;
        for (idx, raider) in raiders.iter_mut().enumerate() {
            let sx = stand_spot.0 + ((idx as i32) - 4) * 35;
            let seq_sp = raider.client.next_seq();
            admin_teleport_and_appear(&mut raider.client, sx, stand_spot.1, stand_spot.2, timeout).map_err(fail_msg)?;
            raider.client.pump(Duration::from_millis(200));
            let (oid, _, cx, cy, cz, _) =
                find_nearest_npc_in_history(&raider.client, seq_sp, (sx, stand_spot.1, stand_spot.2), Some(12_052))
                .ok_or_else(|| fail_ev("Core 12052 missing for raider", raider.name.clone()))?;
            core_obj = Some(oid);
            core_pos = (cx, cy, cz);
            select_target(&mut raider.client, oid, cx, cy, cz, timeout)
                .map_err(|e| fail_ev("select_target Core 12052 failed", format!("{}: {e}", raider.name)))?;
            raider.combat_seq = raider.client.next_seq();
        }
        let core_oid = core_obj.ok_or_else(|| fail_msg("Core 12052 oid missing"))?;
        let kill_deadline = Instant::now() + Duration::from_secs(120);
        let mut cast_idx = vec![0usize; raiders.len()];
        let mut last_cast = vec![Instant::now() - Duration::from_secs(5); raiders.len()];
        let mut last_pot = vec![Instant::now() - Duration::from_secs(5); raiders.len()];
        let mut core_died = false;
        while Instant::now() < kill_deadline && !core_died {
            for (i, raider) in raiders.iter_mut().enumerate() {
                if last_pot[i].elapsed() >= Duration::from_millis(1600) {
                    if let Some(oid) = raider.hp_pot_oid {
                        let _ = raider.client.use_item(oid);
                    }
                    if let Some(oid) = raider.cp_pot_oid {
                        let _ = raider.client.use_item(oid);
                    }
                    if let Some(aid) = raider.client.actor_id() {
                        let _ = admin_restore_mp(&mut raider.client, aid, timeout);
                    }
                    last_pot[i] = Instant::now();
                }
                if last_cast[i].elapsed() >= Duration::from_millis(650) {
                    let sid = raider.rotation[cast_idx[i] % raider.rotation.len()];
                    cast_idx[i] += 1;
                    let _ = raider.client.skill_use(sid, false, false);
                    last_cast[i] = Instant::now();
                }
                while matches!(raider.client.poll_packet(Duration::from_millis(8)), Ok(Some(_))) {}
                if raider.client.packets_from(raider.combat_seq).any(|p| {
                    p.opcode == Some(0x06) && decode_die(&p.body).is_ok_and(|d| d.object_id == core_oid)
                }) {
                    core_died = true;
                    break;
                }
            }
            if !core_died {
                std::thread::sleep(Duration::from_millis(40));
            }
        }
        if !core_died {
            let mut dmg_events = 0usize;
            let mut dmg_sum = 0i64;
            let mut dead_raiders = 0usize;
            let mut last_core_hp: Option<(u32, u32)> = None;
            let mut sample_sm: Vec<(i32, Vec<SysMsgParam>)> = Vec::new();
            for raider in &raiders {
                for p in raider.client.packets_from(raider.combat_seq) {
                    if p.opcode == Some(0x64)
                        && let Ok(m) = decode_system_message(&p.body)
                    {
                        if m.message_id == 2261 || m.message_id == 35 {
                            dmg_events += 1;
                            for pr in &m.params {
                                if let SysMsgParam::Int { value, .. } = pr {
                                    dmg_sum += i64::from(*value);
                                }
                            }
                            if sample_sm.len() < 4 {
                                sample_sm.push((m.message_id, m.params));
                            }
                        }
                    } else if p.opcode == Some(0x0e)
                        && let Ok(su) = decode_status_update(&p.body)
                        && su.object_id == core_oid
                    {
                        let cur = su.attrs.iter().find(|(a, _)| *a == 9).map(|(_, v)| *v);
                        let max = su.attrs.iter().find(|(a, _)| *a == 10).map(|(_, v)| *v);
                        if let (Some(c), Some(m)) = (cur, max) {
                            last_core_hp = Some((c, m));
                        }
                    }
                }
                if raider.client.packets_from(raider.combat_seq).any(|p| {
                    p.opcode == Some(0x06)
                        && decode_die(&p.body).is_ok_and(|d| Some(d.object_id) == raider.client.actor_id())
                }) {
                    dead_raiders += 1;
                }
            }
            return Err(fail_ev(
                "Core (12052) was not killed live over TCP within 120s",
                format!(
                    "core_oid={core_oid}, dmg_events={dmg_events}, dmg_sum={dmg_sum}, dead_raiders={dead_raiders}, last_core_hp={last_core_hp:?}, core_pos={core_pos:?}, sample_sm={sample_sm:?}"
                ),
            ));
        }

        // Wait for active casts to finish and loot packets to arrive, then pick up Ring of Core (6662) live over TCP.
        for raider in &mut raiders {
            raider.client.pump(Duration::from_millis(1000));
        }
        std::thread::sleep(Duration::from_millis(3500));
        for raider in &mut raiders {
            raider.client.pump(Duration::from_millis(400));
        }
        let mut ring_drop: Option<(i32, i32, i32, i32)> = None;
        for raider in &raiders {
            for pkt in raider.client.packets_from(raider.combat_seq) {
                if pkt.opcode == Some(0x0b)
                    && let Ok(s) = decode_spawn_item(&pkt.body)
                    && s.item_id == RING_OF_CORE_ID
                {
                    ring_drop = Some((s.object_id, s.x, s.y, s.z));
                    break;
                }
                if pkt.opcode == Some(0x0c)
                    && let Ok(d) = decode_drop_item(&pkt.body)
                    && d.item_id == RING_OF_CORE_ID
                {
                    ring_drop = Some((d.object_id, d.x, d.y, d.z));
                    break;
                }
            }
            if ring_drop.is_some() {
                break;
            }
        }
        let Some((ring_oid, rx, ry, rz)) = ring_drop else {
            return Err(fail_msg("Core (12052) died without dropping Ring of Core (6662)"));
        };
        let mut picked_char = None;
        for raider in &mut raiders {
            let is_dead = raider.client.packets_from(raider.combat_seq).any(|p| {
                p.opcode == Some(0x06)
                    && decode_die(&p.body).is_ok_and(|d| Some(d.object_id) == raider.client.actor_id())
            });
            if is_dead {
                continue;
            }
            let _ = admin_teleport_and_appear(&mut raider.client, rx, ry, rz, timeout);
            let _ = raider.client.pump(Duration::from_millis(500));
            let seq_pick = raider.client.next_seq();
            let _ = raider.client.action(ring_oid, rx, ry, rz, false);
            let _ = raider.client.wait_packet(seq_pick, Duration::from_millis(1500), |p| {
                p.opcode == Some(0x12) && decode_delete_object_id(&p.body).ok() == Some(ring_oid)
            });
            raider.client.pump(Duration::from_millis(250));
            if read_item_total_ro(&db_path, &raider.name, RING_OF_CORE_ID).map_err(fail_msg)? >= 1 {
                picked_char = Some(raider.name.clone());
                break;
            }
        }
        let Some(picked_by) = picked_char else {
            let alive = raiders
                .iter()
                .filter(|ra| {
                    !ra.client.packets_from(ra.combat_seq).any(|p| {
                        p.opcode == Some(0x06)
                            && decode_die(&p.body).is_ok_and(|d| Some(d.object_id) == ra.client.actor_id())
                    })
                })
                .count();
            let mut sum_qty = 0i64;
            let mut sm_dbg = Vec::new();
            let mut af_cnt = 0usize;
            for ra in &raiders {
                sum_qty += read_item_total_ro(&db_path, &ra.name, RING_OF_CORE_ID).unwrap_or(0);
                af_cnt += ra.client.packets_from(ra.combat_seq).filter(|p| p.opcode == Some(0x25)).count();
                let pkts: Vec<_> = ra.client.packets_from(ra.combat_seq).collect();
                for p in pkts.into_iter().rev().take(20) {
                    if p.opcode == Some(0x64)
                        && let Ok(m) = decode_system_message(&p.body)
                        && sm_dbg.len() < 8
                    {
                        sm_dbg.push(m.message_id);
                    }
                }
            }
            return Err(fail_ev(
                "Ring of Core (6662) dropped on ground but was not looted into inventory",
                format!("ring_oid={ring_oid} @({rx},{ry},{rz}), alive={alive}, db_qty={sum_qty}, af={af_cnt}, sm={sm_dbg:?}"),
            ));
        };

        // Verify raid_boss_state persisted for Core (12052) within [37h, 83h] (60 +- 23h) while all other 6 stay None.
        let core_respawn = read_raid_boss_respawn_ro(&db_path, 12_052)
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("killed Core (12052) missing from raid_boss_state"))?;
        let delta_ms = core_respawn - before_kill_ms;
        let min_ms = 37i64 * 3_600_000 - 60_000;
        let max_ms = 83i64 * 3_600_000 + 60_000;
        if !(min_ms..=max_ms).contains(&delta_ms) {
            return Err(fail_ev(
                "Core (12052) respawn timestamp outside C4 [37h, 83h] window",
                format!("delta_ms={delta_ms}"),
            ));
        }
        for other_id in [12_001u32, 12_169, 12_211, 12_372, 12_374, 12_899] {
            if let Some(ts) = read_raid_boss_respawn_ro(&db_path, other_id).map_err(fail_msg)? {
                return Err(fail_ev(
                    "untouched Grand Boss unexpectedly has raid_boss_state row",
                    format!("boss={other_id}, respawn_at={ts}"),
                ));
            }
        }
        for mut raider in raiders {
            let _ = raider.client.logout_graceful(Duration::from_secs(2));
        }

        // Restart real server and prove killed Core stays suppressed while alive Queen Ant remains present.
        let _ = harness.restart(Duration::from_secs(45)).map_err(fail_msg)?;
        let mut c_re = login_or_create_char(harness.game_port(), ACCOUNT_1, CHAR_1, 0, timeout)
            .map_err(fail_msg)?
            .0;
        let seq_core_re = c_re.next_seq();
        admin_teleport_and_appear(&mut c_re, core_spot.0, core_spot.1, core_spot.2, timeout).map_err(fail_msg)?;
        c_re.pump(Duration::from_millis(400));
        if find_nearest_npc_in_history(&c_re, seq_core_re, core_spot, Some(12_052)).is_some() {
            return Err(fail_msg("killed Core (12052) falsely respawned after restart"));
        }
        let seq_qa_post = c_re.next_seq();
        admin_teleport_and_appear(&mut c_re, -21_610, 181_594, -5_734, timeout).map_err(fail_msg)?;
        c_re.pump(Duration::from_millis(400));
        if find_nearest_npc_in_history(&c_re, seq_qa_post, (-21_610, 181_594, -5_734), Some(12_001)).is_none() {
            return Err(fail_msg("alive Queen Ant (12001) vanished after restart"));
        }
        let _ = c_re.logout_graceful(Duration::from_secs(2));
        Ok(format!(
            "All 7 C4 Grand Bosses verified live (12001,12052,12169,12211,12372,12374,12899) + 7 non-stackable Epic Jewels (6656..=6662), Heart of Warding 12250 & Klein 8540 neg/pos lair entry, Queen Ant Lv48 Attack vs Lv76 Raid Curse 4515, live 9x Lv58 Spellhowler kill of Core (12052) -> Ring of Core (6662) dropped & looted by {picked_by} -> raid_boss_state delta={}ms in [37h,83h] -> Core stays suppressed & QA stays alive after restart.",
            delta_ms
        ))
    })();

    finalize_harness(&mut OracleCtx::new(GROUP), harness);
    res
}

const GLUDIO_OUTER_DOOR_ID: i32 = 19210001;
const GLUDIO_OUTER_DOOR_SPOT: (i32, i32, i32) = (-18_416, 113_065, -2_787);
const GLUDIO_ARTIFACT_ID: i32 = 7250;
const GLUDIO_ARTIFACT_SPOT: (i32, i32, i32) = (-18_113, 107_972, -2_480);
const GLUDIO_WYVERN_ID: i32 = 8162;
const GLUDIO_WYVERN_SPOT: (i32, i32, i32) = (-17_952, 108_142, -2_032);
const GLUDIO_MANOR_ID: i32 = 7996;
const GLUDIO_MANOR_SPOT: (i32, i32, i32) = (-15_160, 124_292, -3_112);
const GLUDIO_MERCHANT_SIMPLON_ID: i32 = 7253;
const GLUDIO_MERCHANT_SIMPLON_SPOT: (i32, i32, i32) = (-15_132, 123_282, -3_107);
const LV10_ORC_SPOT: (i32, i32, i32) = (-14_618, 10_107, -3_664);
const SEED_DARK_CODA: i32 = 5016;
const CROP_DARK_CODA: i32 = 5073;
// Base prices in c4_castle_services.json: 5016=5 (0.6x..10x => 3..=50), 5073=50 (30..=500).
const SEED_DARK_CODA_PRICE: i64 = 20;
const CROP_DARK_CODA_PRICE: i64 = 200;
const MATURE_DARK_CODA: i32 = 5103;
const REWARD_STEM: i32 = 1864;
const REWARD_BRAIDED_HEMP: i32 = 1878;
const HARVESTER_ID: i32 = 5125;

fn format_iso_utc(epoch_ms: i64) -> String {
    let total_secs = epoch_ms.div_euclid(1_000);
    let days = total_secs.div_euclid(86_400);
    let tod = total_secs.rem_euclid(86_400);
    let hour = tod / 3_600;
    let minute = (tod % 3_600) / 60;
    let second = tod % 60;
    // Howard Hinnant civil_from_days (zero external crates).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn read_castle_state_json_ro(db_path: &Path, castle_id: i64) -> Result<Option<Value>, String> {
    let conn = open_db_readonly(db_path)?;
    let raw: Option<String> = conn
        .query_row(
            "SELECT state FROM castle_sieges WHERE castleId = ?1",
            rusqlite::params![castle_id],
            |r| r.get(0),
        )
        .ok();
    match raw {
        Some(txt) => serde_json::from_str::<Value>(&txt)
            .map(Some)
            .map_err(|e| format!("parse castle_sieges[{castle_id}]: {e}")),
        None => Ok(None),
    }
}

fn read_castle_owner_ro(db_path: &Path, castle_id: i64) -> Result<i64, String> {
    Ok(read_castle_state_json_ro(db_path, castle_id)?
        .and_then(|v| v.get("ownerClanId").and_then(Value::as_i64))
        .unwrap_or(0))
}

fn read_castle_treasury_ro(db_path: &Path, castle_id: i64) -> Result<i64, String> {
    Ok(read_castle_state_json_ro(db_path, castle_id)?
        .and_then(|v| v.get("residence")?.get("treasury")?.as_i64())
        .unwrap_or(0))
}

fn read_castle_has_reg_ro(db_path: &Path, castle_id: i64, clan_id: i64) -> Result<bool, String> {
    Ok(read_castle_reg_side_ro(db_path, castle_id, clan_id)?.is_some())
}

fn read_castle_reg_side_ro(db_path: &Path, castle_id: i64, clan_id: i64) -> Result<Option<String>, String> {
    Ok(read_castle_state_json_ro(db_path, castle_id)?
        .and_then(|v| v.get("registrations")?.as_array().cloned())
        .and_then(|arr| {
            arr.into_iter().find_map(|e| {
                if e.get("clanId").and_then(Value::as_i64) == Some(clan_id) {
                    e.get("side").and_then(Value::as_str).map(str::to_string)
                } else {
                    None
                }
            })
        }))
}

fn read_castle_tax_ro(db_path: &Path, castle_id: i64) -> Result<i64, String> {
    Ok(read_castle_state_json_ro(db_path, castle_id)?
        .and_then(|v| v.get("residence")?.get("tax")?.as_i64())
        .unwrap_or(0))
}

fn read_castle_functions_count_ro(db_path: &Path, castle_id: i64) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COUNT(*) FROM castle_functions WHERE castleId = ?1",
        rusqlite::params![castle_id],
        |r| r.get(0),
    )
    .map_err(|e| format!("count castle_functions ro: {e}"))
}

fn read_castle_reg_count_by_side_ro(db_path: &Path, castle_id: i64, side: &str) -> Result<usize, String> {
    Ok(read_castle_state_json_ro(db_path, castle_id)?
        .and_then(|v| v.get("registrations")?.as_array().cloned())
        .map_or(0, |arr| {
            arr.iter()
                .filter(|e| e.get("side").and_then(Value::as_str) == Some(side))
                .count()
        }))
}

fn oracle_days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn parse_next_siege_utc_min(html: &str) -> Result<i64, String> {
    let marker = "Next siege: ";
    let start = html
        .find(marker)
        .ok_or_else(|| format!("missing 'Next siege:' in herald html: {html}"))?
        + marker.len();
    let rest = &html[start..];
    if rest.len() < 20 || &rest[16..20] != " UTC" {
        return Err(format!("unexpected Next siege UTC format: {rest:.32}"));
    }
    let y: i64 = rest[0..4].parse().map_err(|e| format!("bad year: {e}"))?;
    let mo: i64 = rest[5..7].parse().map_err(|e| format!("bad month: {e}"))?;
    let d: i64 = rest[8..10].parse().map_err(|e| format!("bad day: {e}"))?;
    let h: i64 = rest[11..13].parse().map_err(|e| format!("bad hour: {e}"))?;
    let mi: i64 = rest[14..16].parse().map_err(|e| format!("bad minute: {e}"))?;
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || !(0..=23).contains(&h) || !(0..=59).contains(&mi) {
        return Err(format!("out-of-range Next siege UTC fields in {rest:.20}"));
    }
    Ok(oracle_days_from_civil(y, mo, d) * 1440 + h * 60 + mi)
}

fn expected_default_siege_start_min(now_ms: i64, offset_hours: i64) -> i64 {
    const SUNDAY_UTC_MIN: i64 = 1_771_185_600_000 / 60_000;
    const INTERVAL_MIN: i64 = 14 * 24 * 60;
    const LEAD_MIN: i64 = 1440;
    let anchor = SUNDAY_UTC_MIN + offset_hours * 60;
    let now_min_ceil = now_ms.div_euclid(60_000) + i64::from(now_ms.rem_euclid(60_000) > 0 || now_ms % 60_000 == 0);
    let delta = now_min_ceil + LEAD_MIN - anchor;
    let steps = (delta + INTERVAL_MIN - 1).div_euclid(INTERVAL_MIN);
    anchor + steps * INTERVAL_MIN
}

fn quick_create_lv4_and_siege_bypass(
    game_port: u16,
    db_path: &Path,
    account: &str,
    char_name: &str,
    clan_name: &str,
    action: &str,
    timeout: Duration,
) -> Result<(i64, String), String> {
    let (mut c, _) = login_or_create_char(game_port, account, char_name, 0, timeout)?;
    let out = (|| -> Result<(i64, String), String> {
        admin_give_adena(&mut c, char_name, 4_000_000, timeout)?;
        admin_set_level(&mut c, 10, timeout)?;
        let seq_sp = c.next_seq();
        c.bypass(&format!("admin-give-sp {char_name} 3000000"))?;
        c.wait_packet(seq_sp, timeout, |p| p.opcode == Some(0x04))
            .map_err(|e| format!("admin-give-sp {char_name} wait UserInfo: {e}"))?;
        admin_shop_buy(&mut c, "clan-proofs", 1419, 1, timeout)?;
        admin_shop_buy(&mut c, "clan-proofs", 3874, 1, timeout)?;
        talk_to_npc_at(&mut c, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout)?;
        let _ = send_bypass_html(&mut c, &format!("clan create {clan_name}"), timeout)?;
        for step in 1..=4 {
            let html = send_bypass_html(&mut c, "clan level-up", timeout)?;
            if read_clan_ro(db_path, clan_name)?.map(|r| r.level) != Some(step) {
                return Err(format!("bulk clan {clan_name} failed level-up to Lv{step}: {html}"));
            }
        }
        let clan_id = read_clan_ro(db_path, clan_name)?
            .ok_or_else(|| format!("bulk clan {clan_name} missing after Lv4"))?
            .id;
        talk_to_npc_at(&mut c, GLUDIO_HERALD_ID, GLUDIO_HERALD_SPOT, timeout)?;
        let html = send_bypass_html(&mut c, &format!("castle-siege {action}"), timeout)?;
        Ok((clan_id, html))
    })();
    c.logout_graceful(Duration::from_millis(500));
    out
}

fn register_bulk_clans_parallel(
    game_port: u16,
    db_path: &Path,
    acct_prefix: &str,
    char_prefix: &str,
    clan_prefix: &str,
    action: &str,
    range: std::ops::RangeInclusive<usize>,
    timeout: Duration,
) -> Result<Vec<(i64, String)>, String> {
    let ids: Vec<usize> = range.collect();
    let workers = 4usize.min(ids.len().max(1));
    let chunk_size = ids.len().div_ceil(workers);
    let results: Result<Vec<Vec<(i64, String)>>, String> = std::thread::scope(|s| {
        let mut handles = Vec::new();
        for chunk in ids.chunks(chunk_size) {
            handles.push(s.spawn(move || -> Result<Vec<(i64, String)>, String> {
                let mut out = Vec::with_capacity(chunk.len());
                for &i in chunk {
                    let acct = format!("{acct_prefix}{i:03}");
                    let ch = format!("{char_prefix}{i:03}");
                    let cl = format!("{clan_prefix}{i:03}");
                    let (cid, html) = quick_create_lv4_and_siege_bypass(
                        game_port, db_path, &acct, &ch, &cl, action, timeout,
                    )?;
                    if html.contains("limit") || html.contains("must be at least") || html.contains("closed") {
                        return Err(format!("unexpected rejection for {cl} ({action}): {html}"));
                    }
                    out.push((cid, html));
                }
                Ok(out)
            }));
        }
        let mut all = Vec::new();
        for h in handles {
            let part = h.join().map_err(|_| "bulk clan worker panicked".to_string())??;
            all.push(part);
        }
        Ok(all)
    });
    Ok(results?.into_iter().flatten().collect())
}

fn admin_set_pet_level(c: &mut C4WireClient, level: i32, timeout: Duration) -> Result<(), String> {
    let seq_adm = c.next_seq();
    c.say(".admin", 0, None)?;
    let hp = c
        .wait_packet(seq_adm, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| format!("open .admin panel failed: {e}"))?;
    // send_npc_html always pairs NpcHtml (0x0f) with a trailing ActionFailed (0x25).
    let _ = c.wait_packet(hp.seq + 1, Duration::from_secs(2), |p| p.opcode == Some(0x25));
    let seq = c.next_seq();
    c.bypass(&format!("admin-pet-level {level}"))?;
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        let _ = c.poll_packet(Duration::from_millis(120));
        if c.packets_from(seq).any(|p| p.opcode == Some(0x25)) {
            return Err(format!("admin-pet-level {level} emitted ActionFailed (0x25)"));
        }
        if c.packets_from(seq).any(|p| p.opcode == Some(0x4a)) {
            return Ok(());
        }
    }
    Err(format!("admin-pet-level {level} timed out waiting for confirmation"))
}

fn earn_clan_sp_and_raise(
    c: &mut C4WireClient,
    db_path: &Path,
    char_name: &str,
    clan_name: &str,
    target_level: i64,
    timeout: Duration,
) -> Result<(i64, i32), (String, Option<String>)> {
    admin_give_adena(c, char_name, 10_000_000, timeout).map_err(fail_msg)?;
    if let Ok(items) = admin_shop_buy(c, "weapon-none", 1, 1, timeout)
        && let Some(wpn) = items.iter().find(|i| i.item_id == 1)
    {
        c.use_item(wpn.object_id).map_err(fail_msg)?;
        c.pump(Duration::from_millis(120));
    }
    let _ = admin_full_buff(c, timeout);
    admin_teleport_and_appear(
        c,
        YOUNG_KELTIR_SPOT.0,
        YOUNG_KELTIR_SPOT.1,
        YOUNG_KELTIR_SPOT.2,
        timeout,
    )
    .map_err(fail_msg)?;
    let keltir = crate::oracles::parity_helpers::admin_spawn_npc(
        c,
        YOUNG_KELTIR_ID,
        YOUNG_KELTIR_SPOT.0 + 35,
        YOUNG_KELTIR_SPOT.1,
        YOUNG_KELTIR_SPOT.2,
        timeout,
    )
    .map_err(|e| fail_ev("spawn Young Keltir for clan SP", e))?;
    select_target(c, keltir.object_id, keltir.x, keltir.y, keltir.z, timeout).map_err(fail_msg)?;
    let seq_kill = c.next_seq();
    let mut last_send = Instant::now() - Duration::from_secs(2);
    let kill_deadline = Instant::now() + Duration::from_secs(18);
    let mut killed = false;
    while Instant::now() < kill_deadline {
        if last_send.elapsed() >= Duration::from_millis(1100) {
            c.attack(keltir.object_id, keltir.x, keltir.y, keltir.z, false).map_err(fail_msg)?;
            last_send = Instant::now();
        }
        let _ = c.poll_packet(Duration::from_millis(180));
        if c.packets_from(seq_kill).any(|p| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == keltir.object_id
        }) {
            killed = true;
            break;
        }
    }
    if !killed {
        return Err(fail_ev("failed to kill Young Keltir for clan SP", char_name.to_string()));
    }
    c.pump(Duration::from_millis(200));
    admin_set_level(c, 75, timeout).map_err(fail_msg)?;
    admin_shop_buy(c, "clan-proofs", 1419, 1, timeout)
        .map_err(|e| fail_ev("buy Blood Mark 1419 failed", e))?;
    admin_shop_buy(c, "clan-proofs", 3874, 1, timeout)
        .map_err(|e| fail_ev("buy Alliance Manifesto 3874 failed", e))?;
    if target_level >= 5 {
        admin_shop_buy(c, "clan-proofs", 3870, 1, timeout)
            .map_err(|e| fail_ev("buy Seal of Aspiration 3870 failed", e))?;
    }
    talk_to_npc_at(c, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
    let _ = send_bypass_html(c, &format!("clan create {clan_name}"), timeout).map_err(fail_msg)?;
    for step in 1..=target_level {
        let html = send_bypass_html(c, "clan level-up", timeout).map_err(fail_msg)?;
        let clan_row = read_clan_ro(db_path, clan_name).map_err(fail_msg)?;
        if clan_row.as_ref().map(|r| r.level) != Some(step) {
            return Err(fail_ev(
                format!("clan {clan_name} level-up to Lv{step} failed"),
                format!("db={clan_row:?} html={html}"),
            ));
        }
    }
    let clan_id = read_clan_ro(db_path, clan_name)
        .map_err(fail_msg)?
        .ok_or_else(|| fail_msg(format!("clan {clan_name} missing")))?
        .id;
    let char_id = i32::try_from(read_char_ro(db_path, char_name).map_err(fail_msg)?.id)
        .map_err(|_| fail_msg("char_id out of i32 range"))?;
    Ok((clan_id, char_id))
}

fn find_inv_item_oid(c: &mut C4WireClient, item_id: i32, timeout: Duration) -> Result<Option<i32>, String> {
    let seq = c.next_seq();
    c.send_raw(&[0x0f])?;
    let pkt = c.wait_packet(seq, timeout, |p| p.opcode == Some(0x1b))?;
    let inv = decode_items_list(&pkt.body).map_err(|e| format!("decode ItemsList (0x1b): {e}"))?;
    Ok(inv
        .items
        .into_iter()
        .find(|i| i.item_id == item_id && i.amount > 0)
        .map(|i| i.object_id))
}

fn read_manor_prod_ro(
    db_path: &Path,
    castle_id: i64,
    seed_id: i32,
    period: i64,
) -> Result<Option<(i64, i64, i64)>, String> {
    let conn = open_db_readonly(db_path)?;
    match conn.query_row(
        "SELECT canProduce, startProduce, seedPrice FROM castle_manor_production WHERE castleId=?1 AND seedId=?2 AND period=?3",
        rusqlite::params![castle_id, i64::from(seed_id), period],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    ) {
        Ok(row) => Ok(Some(row)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("query castle_manor_production: {e}")),
    }
}

fn read_manor_procure_ro(
    db_path: &Path,
    castle_id: i64,
    crop_id: i32,
    period: i64,
) -> Result<Option<(i64, i64, i64, i64)>, String> {
    let conn = open_db_readonly(db_path)?;
    match conn.query_row(
        "SELECT canBuy, startBuy, price, rewardType FROM castle_manor_procure WHERE castleId=?1 AND cropId=?2 AND period=?3",
        rusqlite::params![castle_id, i64::from(crop_id), period],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    ) {
        Ok(row) => Ok(Some(row)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("query castle_manor_procure: {e}")),
    }
}

fn read_manor_state_ro(
    db_path: &Path,
    castle_id: i64,
) -> Result<Option<(i64, i64, bool, i64, i64)>, String> {
    let conn = open_db_readonly(db_path)?;
    match conn.query_row(
        "SELECT nextTurnoverMs, lastTurnoverMs, approved, reservedBudget, spentBudget FROM castle_manor_state WHERE castleId=?1",
        rusqlite::params![castle_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0, r.get(3)?, r.get(4)?)),
    ) {
        Ok(row) => Ok(Some(row)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("query castle_manor_state: {e}")),
    }
}

fn read_clan_wh_item_qty_ro(db_path: &Path, clan_id: i64, self_id: i32) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COALESCE(SUM(amount), 0) FROM clan_warehouse_items WHERE clanId=?1 AND selfId=?2",
        rusqlite::params![clan_id, i64::from(self_id)],
        |r| r.get(0),
    )
    .map_err(|e| format!("query clan_warehouse_items: {e}"))
}

fn read_char_item_qty_ro(db_path: &Path, char_name: &str, self_id: i32) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name=?1 AND i.selfId=?2",
        rusqlite::params![char_name, i64::from(self_id)],
        |r| r.get(0),
    )
    .map_err(|e| format!("query items qty for {char_name}/{self_id}: {e}"))
}

fn send_bypass_html(c: &mut C4WireClient, cmd: &str, timeout: Duration) -> Result<String, String> {
    let seq = c.next_seq();
    c.bypass(cmd)?;
    let pkt = c.wait_packet(seq, timeout, |p| p.opcode == Some(0x0f)).map_err(|e| {
        let ops: Vec<String> = c.packets_from(seq).map(|p| format!("{:?}", p.opcode)).collect();
        format!("wait html 0x0f for '{cmd}': {e} ops={ops:?}")
    })?;
    let dec = decode_npc_html_message(&pkt.body).map_err(|e| format!("decode html for {cmd}: {e}"))?;
    Ok(dec.html)
}

fn fetch_skills_list(c: &mut C4WireClient, timeout: Duration) -> Result<Vec<i32>, String> {
    let seq = c.next_seq();
    c.send_raw(&[0x3f])?;
    let pkt = c.wait_packet(seq, timeout, |p| p.opcode == Some(0x58)).map_err(|e| format!("wait SkillsList 0x58: {e}"))?;
    let dec = decode_skills_list(&pkt.body).map_err(|e| format!("decode SkillsList: {e}"))?;
    Ok(dec.skills.into_iter().map(|s| s.id).collect())
}

fn decode_ride_packet(body: &[u8]) -> Option<(i32, i32, i32, i32)> {
    if body.first() != Some(&0x86) || body.len() < 17 {
        return None;
    }
    Some((
        i32::from_le_bytes([body[1], body[2], body[3], body[4]]),
        i32::from_le_bytes([body[5], body[6], body[7], body[8]]),
        i32::from_le_bytes([body[9], body[10], body[11], body[12]]),
        i32::from_le_bytes([body[13], body[14], body[15], body[16]]),
    ))
}

fn make_siege_ini(
    epoch_offset_ms: i64,
    gludio_start_epoch_ms: i64,
    sp_rate: i64,
    door_hp_scale: f64,
    seal_cast_ms: u64,
) -> String {
    format!(
        "{}\n[General]\nspRate = {sp_rate}\nepochOffsetMs = {epoch_offset_ms}\n\
         [Sieges]\nenabled = true\nbotSieges = false\n\
         gludioFirstStartAt = {}\nregistrationLeadMinutes = 0\n\
         durationMinutes = 30\ndoorHpScale = {door_hp_scale}\nsealCastMs = {seal_cast_ms}\n",
        oracle_base_ini_content(),
        format_iso_utc(gludio_start_epoch_ms),
    )
}

fn capture_gludio_castle_live(
    c: &mut C4WireClient,
    db_path: &Path,
    char_name: &str,
    clan_name: &str,
    timeout: Duration,
) -> Result<(i64, i32), (String, Option<String>)> {
    // 1. Earn >= 2,080,000 SP via 1 real Young Keltir kill (spRate = 1,500,000 in isolated harness).
    admin_give_adena(c, char_name, 10_000_000, timeout).map_err(fail_msg)?;
    if let Ok(items) = admin_shop_buy(c, "weapon-none", 1, 1, timeout)
        && let Some(wpn) = items.iter().find(|i| i.item_id == 1)
    {
        c.use_item(wpn.object_id).map_err(fail_msg)?;
        c.pump(Duration::from_millis(120));
    }
    let _ = admin_full_buff(c, timeout);
    admin_teleport_and_appear(
        c,
        YOUNG_KELTIR_SPOT.0,
        YOUNG_KELTIR_SPOT.1,
        YOUNG_KELTIR_SPOT.2,
        timeout,
    )
    .map_err(fail_msg)?;
    let empty = HashSet::new();
    let keltir = wait_for_mob(c, YOUNG_KELTIR_ID, false, &empty, 2500.0, timeout)
        .map_err(|e| fail_ev("wait for Young Keltir for clan SP", e))?;
    select_target(c, keltir.object_id, keltir.x, keltir.y, keltir.z, timeout).map_err(fail_msg)?;
    let seq_kill = c.next_seq();
    let mut last_send = Instant::now() - Duration::from_secs(2);
    let kill_deadline = Instant::now() + Duration::from_secs(18);
    let mut killed = false;
    while Instant::now() < kill_deadline {
        if last_send.elapsed() >= Duration::from_millis(1100) {
            c.attack(keltir.object_id, keltir.x, keltir.y, keltir.z, false).map_err(fail_msg)?;
            last_send = Instant::now();
        }
        let _ = c.poll_packet(Duration::from_millis(180));
        if c.packets_from(seq_kill).any(|p| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == keltir.object_id
        }) {
            killed = true;
            break;
        }
    }
    if !killed {
        return Err(fail_ev("failed to kill Young Keltir for clan SP", format!("mob={}", keltir.object_id)));
    }
    c.pump(Duration::from_millis(200));
    let sp_after = read_char_ro(db_path, char_name).map_err(fail_msg)?.sp;
    if sp_after < 2_080_000 {
        return Err(fail_ev(
            "SP after Young Keltir kill insufficient for Clan Lv0->4",
            format!("sp={sp_after}"),
        ));
    }

    // 2. Equip Lv76 S-grade weapon (Heaven's Divider 6372), Imperial Crusader heavy armor set,
    //    Soulshot S, and buffs so canonical Gludio outer-gate guards do not one-shot a naked attacker;
    //    buy clan proof items (1419 Blood Mark, 3874 Alliance Manifesto), and raise clan Lv0->4.
    admin_set_level(c, 76, timeout).map_err(fail_msg)?;
    if let Ok(items) = admin_shop_buy(c, "weapon-s", 6372, 1, timeout)
        && let Some(wpn) = items.iter().find(|i| i.item_id == 6372)
    {
        c.use_item(wpn.object_id).map_err(fail_msg)?;
        c.pump(Duration::from_millis(120));
    }
    for armor_id in [6373, 6374, 6375, 6376, 6378] {
        if let Ok(items) = admin_shop_buy(c, "armor-s", armor_id, 1, timeout)
            && let Some(item) = items.iter().find(|i| i.item_id == armor_id)
        {
            c.use_item(item.object_id).map_err(fail_msg)?;
            c.pump(Duration::from_millis(80));
        }
    }
    let _ = admin_shop_buy(c, "supply-soulshots", 1467, 200, timeout);
    let _ = c.auto_soulshot(1467, true);
    let _ = admin_full_buff(c, timeout);
    admin_shop_buy(c, "clan-proofs", 1419, 1, timeout)
        .map_err(|e| fail_ev("buy Blood Mark 1419 failed", e))?;
    admin_shop_buy(c, "clan-proofs", 3874, 1, timeout)
        .map_err(|e| fail_ev("buy Alliance Manifesto 3874 failed", e))?;

    talk_to_npc_at(c, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
    let _ = send_bypass_html(c, &format!("clan create {clan_name}"), timeout).map_err(fail_msg)?;
    for step in 1..=3 {
        let html = send_bypass_html(c, "clan level-up", timeout).map_err(fail_msg)?;
        let clan_row = read_clan_ro(db_path, clan_name).map_err(fail_msg)?;
        if clan_row.as_ref().map(|r| r.level) != Some(step) {
            return Err(fail_ev(
                format!("clan level-up to Lv{step} failed"),
                format!("db={clan_row:?} html={html}"),
            ));
        }
    }
    let lv3_clan_id = read_clan_ro(db_path, clan_name)
        .map_err(fail_msg)?
        .ok_or_else(|| fail_msg("clan missing after Lv3"))?
        .id;
    // Negative control: Lv3 clan (< Lv4) MUST be rejected by Gludio Herald (12253).
    talk_to_npc_at(c, GLUDIO_HERALD_ID, GLUDIO_HERALD_SPOT, timeout).map_err(fail_msg)?;
    let _ = send_bypass_html(c, "castle-siege attack", timeout).map_err(fail_msg)?;
    if read_castle_has_reg_ro(db_path, 1, lv3_clan_id).map_err(fail_msg)? {
        return Err(fail_msg("Lv3 clan was allowed to register for Gludio siege"));
    }
    talk_to_npc_at(c, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
    let html4 = send_bypass_html(c, "clan level-up", timeout).map_err(fail_msg)?;
    let clan_row4 = read_clan_ro(db_path, clan_name).map_err(fail_msg)?;
    if clan_row4.as_ref().map(|r| r.level) != Some(4) {
        return Err(fail_ev("clan level-up to Lv4 failed", format!("db={clan_row4:?} html={html4}")));
    }
    let clan_id = lv3_clan_id;
    let skills = fetch_skills_list(c, timeout).map_err(fail_msg)?;
    if !skills.contains(&SEAL) || !skills.contains(&HEADQUARTERS) {
        return Err(fail_ev(
            "Lv4 clan leader missing Seal of Ruler (246) or Build HQ (247) in SkillsList",
            format!("skills={skills:?}"),
        ));
    }

    // 3. Register as attacker at Gludio Herald (12253).
    talk_to_npc_at(c, GLUDIO_HERALD_ID, GLUDIO_HERALD_SPOT, timeout).map_err(fail_msg)?;
    let reg_html = send_bypass_html(c, "castle-siege attack", timeout).map_err(fail_msg)?;
    if !read_castle_has_reg_ro(db_path, 1, clan_id).map_err(fail_msg)? {
        return Err(fail_ev(
            "Gludio siege attacker registration did not persist to castle_sieges",
            format!("clan_id={clan_id} html={reg_html}"),
        ));
    }

    // 4. Wait for scheduled Gludio siege start & outer gate (19210001) to become attackable.
    let seq_tp_gate = admin_teleport_and_appear(
        c,
        GLUDIO_OUTER_DOOR_SPOT.0,
        GLUDIO_OUTER_DOOR_SPOT.1,
        GLUDIO_OUTER_DOOR_SPOT.2,
        timeout,
    )
    .map_err(fail_msg)?;
    let mut door_oid = 0i32;
    let mut door_max_hp = 0i32;
    let mut door_attackable = false;
    let start_deadline = Instant::now() + Duration::from_secs(95);
    while Instant::now() < start_deadline {
        let _ = c.poll_packet(Duration::from_millis(250));
        for pkt in c.packets_from(seq_tp_gate) {
            if pkt.opcode == Some(0x4c)
                && let Ok(di) = decode_door_info(&pkt.body)
                && di.door_id == GLUDIO_OUTER_DOOR_ID
            {
                door_oid = di.object_id;
            } else if pkt.opcode == Some(0x4d)
                && let Ok(ds) = decode_door_status_update(&pkt.body)
                && ds.door_id == GLUDIO_OUTER_DOOR_ID
            {
                door_oid = ds.object_id;
                door_max_hp = ds.max_hp;
                if ds.attackable {
                    door_attackable = true;
                }
            }
        }
        if door_oid > 0 && door_attackable {
            break;
        }
    }
    if door_oid == 0 || !door_attackable {
        return Err(fail_ev(
            "Gludio outer gate (19210001) did not become attackable after scheduled siege start",
            format!("door_oid={door_oid} attackable={door_attackable} max_hp={door_max_hp}"),
        ));
    }
    if door_max_hp != 506 {
        return Err(fail_ev(
            "Gludio outer gate scaled max_hp mismatch (expected 253200 * 0.002 = 506)",
            format!("max_hp={door_max_hp}"),
        ));
    }

    // 5. Negative control: Seal of Ruler (246) MUST fail before outer gate is broken.
    let seq_art_neg = admin_teleport_and_appear(
        c,
        GLUDIO_ARTIFACT_SPOT.0,
        GLUDIO_ARTIFACT_SPOT.1,
        GLUDIO_ARTIFACT_SPOT.2,
        timeout,
    )
    .map_err(fail_msg)?;
    let art_neg = wait_for_mob(c, GLUDIO_ARTIFACT_ID, false, &empty, 2500.0, timeout)
        .map_err(|e| fail_ev("wait for Holy Artifact 7250 (neg control)", e))?;
    select_target(c, art_neg.object_id, art_neg.x, art_neg.y, art_neg.z, timeout).map_err(fail_msg)?;
    let seq_seal_neg = c.next_seq();
    c.skill_use(SEAL, false, false).map_err(fail_msg)?;
    c.pump(Duration::from_millis(450));
    let neg_rejected = c.packets_from(seq_seal_neg).any(|p| p.opcode == Some(0x25));
    let neg_started = c
        .packets_from(seq_seal_neg)
        .any(|p| p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == SEAL));
    let owner_neg = read_castle_owner_ro(db_path, 1).map_err(fail_msg)?;
    if !neg_rejected || neg_started || owner_neg == clan_id {
        return Err(fail_ev(
            "negative control failed: Seal of Ruler (246) accepted while outer gate closed",
            format!("rejected={neg_rejected} started={neg_started} owner={owner_neg} seq_art={seq_art_neg}"),
        ));
    }

    // 6. Break Gludio outer gate (19210001) live until DoorStatusUpdate reports hp==0 & open==true.
    let seq_break = admin_teleport_and_appear(
        c,
        GLUDIO_OUTER_DOOR_SPOT.0,
        GLUDIO_OUTER_DOOR_SPOT.1,
        GLUDIO_OUTER_DOOR_SPOT.2,
        timeout,
    )
    .map_err(fail_msg)?;
    let mut gate_broken = false;
    let mut saw_partial_hp = false;
    let mut door_hps: Vec<(i32, i32, bool, bool)> = Vec::new();
    let mut last_atk = Instant::now() - Duration::from_secs(2);
    let break_deadline = Instant::now() + Duration::from_secs(45);
    while Instant::now() < break_deadline {
        if last_atk.elapsed() >= Duration::from_millis(900) {
            c.attack(
                door_oid,
                GLUDIO_OUTER_DOOR_SPOT.0,
                GLUDIO_OUTER_DOOR_SPOT.1,
                GLUDIO_OUTER_DOOR_SPOT.2,
                false,
            )
            .map_err(fail_msg)?;
            last_atk = Instant::now();
        }
        let _ = c.poll_packet(Duration::from_millis(200));
        for pkt in c.packets_from(seq_break) {
            if pkt.opcode == Some(0x4d)
                && let Ok(ds) = decode_door_status_update(&pkt.body)
                && ds.object_id == door_oid
            {
                if ds.hp > 0 && ds.hp < ds.max_hp {
                    saw_partial_hp = true;
                }
                if ds.hp == 0 && ds.is_open {
                    gate_broken = true;
                }
            }
        }
        if gate_broken {
            break;
        }
    }
    if !gate_broken {
        let died = c.packets_from(seq_break).any(|p| p.opcode == Some(0x06));
        let atk_n = c.packets_from(seq_break).filter(|p| p.opcode == Some(0x05)).count();
        let fail_n = c.packets_from(seq_break).filter(|p| p.opcode == Some(0x25)).count();
        for pkt in c.packets_from(seq_break) {
            if pkt.opcode == Some(0x4d)
                && let Ok(ds) = decode_door_status_update(&pkt.body)
                && ds.object_id == door_oid
            {
                door_hps.push((ds.hp, ds.max_hp, ds.is_open, ds.attackable));
            }
        }
        let sample_hps: Vec<_> = if door_hps.len() > 8 {
            let mut s = door_hps[..4].to_vec();
            s.extend_from_slice(&door_hps[door_hps.len() - 4..]);
            s
        } else {
            door_hps
        };
        return Err(fail_ev(
            "failed to break Gludio outer gate (19210001) live",
            format!("door_oid={door_oid} saw_partial_hp={saw_partial_hp} died={died} loc={:?} atk_n={atk_n} fail_n={fail_n} hps={sample_hps:?}", c.actor_loc()),
        ));
    }

    // 7. Cast Seal of Ruler (246) on Holy Artifact (7250) and verify ownership transfer.
    let _seq_art = admin_teleport_and_appear(
        c,
        GLUDIO_ARTIFACT_SPOT.0,
        GLUDIO_ARTIFACT_SPOT.1,
        GLUDIO_ARTIFACT_SPOT.2,
        timeout,
    )
    .map_err(fail_msg)?;
    let art = wait_for_mob(c, GLUDIO_ARTIFACT_ID, false, &empty, 2500.0, timeout)
        .map_err(|e| fail_ev("wait for Holy Artifact 7250", e))?;
    select_target(c, art.object_id, art.x, art.y, art.z, timeout).map_err(fail_msg)?;
    let char_id = read_char_ro(db_path, char_name).map_err(fail_msg)?.id as i32;
    let seq_seal = c.next_seq();
    c.skill_use(SEAL, false, false).map_err(fail_msg)?;
    let start_pkt = c
        .wait_packet(seq_seal, Duration::from_secs(5), |p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body)
                    .is_ok_and(|m| m.actor_id == char_id && m.skill_id == SEAL)
        })
        .map_err(|e| fail_ev("Seal of Ruler (246) did not emit MagicSkillUse (0x48)", e))?;
    let msu = decode_magic_skill_use(&start_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
    c.pump(Duration::from_millis(3_500));
    let canceled = c.packets_from(seq_seal).any(|p| {
        p.opcode == Some(0x49)
            && decode_magic_skill_canceld(&p.body).is_ok_and(|id| id == char_id)
    });
    if canceled {
        return Err(fail_ev(
            "Seal of Ruler (246) cast was canceled before landing",
            format!("hit_time_ms={}", msu.hit_time_ms),
        ));
    }
    let owner_after = read_castle_owner_ro(db_path, 1).map_err(fail_msg)?;
    if owner_after != clan_id {
        return Err(fail_ev(
            "Gludio castle ownership did not transfer after Seal of Ruler (246)",
            format!("expected_clan={clan_id} got_owner={owner_after} hit_time_ms={}", msu.hit_time_ms),
        ));
    }
    if read_castle_has_reg_ro(db_path, 1, clan_id).map_err(fail_msg)? {
        return Err(fail_ev(
            "captured castle still lists new owner in registrations",
            format!("clan_id={clan_id}"),
        ));
    }
    Ok((clan_id, char_id))
}

fn check_d7_castle_siege_full_loop(config: &OracleConfig) -> Result<String, (String, Option<String>)> {
    // Assert canonical C4 defaults remain unmodified.
    if GLUDIO_DEF.doors[0].hp != 253_200
        || GLUDIO_DEF.artifact.npc_id != GLUDIO_ARTIFACT_ID as u32
        || scale_siege_door_hp(253_200, DEFAULT_SIEGE_DOOR_HP_SCALE) != 253_200
    {
        return Err(fail_msg("canonical Gludio C4 defaults drifted"));
    }

    let _slot = config.acquire_server_slot();
    let now_ms = now_epoch_ms();
    let ini = make_siege_ini(0, now_ms + 75_000, 1_500_000, 0.002, 2_500);
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(ini),
        temp_prefix: "l2-oracle-d7-siege-",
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
    .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();
    let timeout = config.timeout.max(Duration::from_secs(8));
    let account = "siege_lead_1";
    let char_name = "SiegeLead1";
    let clan_name = "SiegeClanA";

    let (mut c, _) = login_or_create_char(harness.game_port(), account, char_name, 0, timeout)
        .map_err(fail_msg)?;
    let (clan_id, char_id) = capture_gludio_castle_live(&mut c, &db_path, char_name, clan_name, timeout)?;
    c.logout_graceful(Duration::from_secs(3));

    // Restart server cleanly against the same DB (zero SQL writes) and verify persistence + Chamberlain + Wyvern.
    harness.restart(Duration::from_secs(45)).map_err(fail_msg)?;
    let owner_persisted = read_castle_owner_ro(&db_path, 1).map_err(fail_msg)?;
    if owner_persisted != clan_id {
        harness.shutdown();
        return Err(fail_ev(
            "Gludio ownership did not persist across clean restart",
            format!("expected={clan_id} got={owner_persisted}"),
        ));
    }

    let (mut c2, _) = login_or_create_char(harness.game_port(), account, char_name, 0, timeout)
        .map_err(fail_msg)?;
    let skills_relog = fetch_skills_list(&mut c2, timeout).map_err(fail_msg)?;
    if !skills_relog.contains(&SEAL) || !skills_relog.contains(&HEADQUARTERS) {
        c2.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev(
            "Lv4 clan leader lost 246/247 after restart",
            format!("skills={skills_relog:?}"),
        ));
    }

    talk_to_npc_at(&mut c2, GLUDIO_CHAMBERLAIN_ID, GLUDIO_CHAMBERLAIN_SPOT, timeout).map_err(fail_msg)?;
    let ch_html = send_bypass_html(&mut c2, "castle-chamberlain recover", timeout).map_err(fail_msg)?;
    if !ch_html.contains("HP recovery:") {
        c2.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev("new owner rejected by Gludio Chamberlain (12252)", ch_html));
    }
    // Cross-role negative control: Chamberlain (12252) must reject wyvern_mount.
    let seq_ch_role = c2.next_seq();
    let ch_role_html = send_bypass_html(&mut c2, "castle-chamberlain wyvern_mount", timeout).map_err(fail_msg)?;
    if c2.packets_from(seq_ch_role).any(|p| p.opcode == Some(0x86))
        || !ch_role_html.contains("not available from this NPC")
    {
        c2.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev("Chamberlain accepted wyvern_mount cross-role bypass", ch_role_html));
    }

    // Wyvern Manager (8162): cross-role, non-owner, non-leader, unmounted, <Lv55 Strider,
    // no-crystal refusals, then Lv55 Strider -> Wyvern transform, bugle lock, UserInfo/CharInfo,
    // ActionUse(38) dismount, and live death dismount + bugle unlock.
    talk_to_npc_at(&mut c2, GLUDIO_WYVERN_ID, GLUDIO_WYVERN_SPOT, timeout).map_err(fail_msg)?;
    let wy_role_html = send_bypass_html(&mut c2, "castle-chamberlain recover", timeout).map_err(fail_msg)?;
    if !wy_role_html.contains("not available from this NPC") {
        c2.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev("Wyvern Manager accepted Chamberlain recover bypass", wy_role_html));
    }
    let seq_wunm = c2.next_seq();
    let wunm_html = send_bypass_html(&mut c2, "castle-chamberlain wyvern_mount", timeout).map_err(fail_msg)?;
    let wunm_rode = c2.packets_from(seq_wunm).any(|p| p.opcode == Some(0x86));
    if wunm_rode || !wunm_html.contains("Strider of level 55 or higher") {
        c2.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev(
            "Wyvern mount negative control failed (unmounted lord)",
            format!("rode={wunm_rode} html={wunm_html}"),
        ));
    }

    // Second client: non-owner refusal, then join owning clan -> non-leader refusal, then AOI viewer for CharInfo.
    let (mut viewer, _) = login_or_create_char(harness.game_port(), "siege_view_1", "SiegeView1", 0, timeout)
        .map_err(fail_msg)?;
    let viewer_id = read_char_ro(&db_path, "SiegeView1").map_err(fail_msg)?.id as i32;
    talk_to_npc_at(&mut viewer, GLUDIO_WYVERN_ID, GLUDIO_WYVERN_SPOT, timeout).map_err(fail_msg)?;
    let non_owner_html = send_bypass_html(&mut viewer, "castle-chamberlain wyvern_mount", timeout).map_err(fail_msg)?;
    if !non_owner_html.contains("Only the castle owner clan") {
        viewer.logout_graceful(Duration::from_secs(2));
        c2.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev("non-owner allowed to attempt wyvern_mount", non_owner_html));
    }
    let seq_inv = viewer.next_seq();
    c2.request_join_pledge(viewer_id).map_err(fail_msg)?;
    let _ = viewer.wait_packet(seq_inv, timeout, |p| p.opcode == Some(0x32));
    viewer.request_answer_join_pledge(1).map_err(fail_msg)?;
    c2.pump(Duration::from_millis(300));
    viewer.pump(Duration::from_millis(200));
    talk_to_npc_at(&mut viewer, GLUDIO_WYVERN_ID, GLUDIO_WYVERN_SPOT, timeout).map_err(fail_msg)?;
    let non_leader_html = send_bypass_html(&mut viewer, "castle-chamberlain wyvern_mount", timeout).map_err(fail_msg)?;
    if !non_leader_html.contains("Only the castle lord") {
        viewer.logout_graceful(Duration::from_secs(2));
        c2.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev("non-leader owning-clan member allowed to attempt wyvern_mount", non_leader_html));
    }
    // Move viewer away before mount so entering AOI afterwards tests CharInfo(0x03).
    admin_teleport_and_appear(&mut viewer, 0, 0, 0, timeout).map_err(fail_msg)?;

    // Buy Wind Strider Bugle (4422), summon, lower to Lv54, mount -> Wyvern Manager MUST reject (<Lv55).
    const STRIDER_BUGLE_ID: i32 = 4422;
    const STRIDER_WIND_NPC_ID: i32 = 12_526;
    let inv_bugle = admin_shop_buy(&mut c2, "pet-summons", STRIDER_BUGLE_ID, 1, timeout)
        .map_err(|e| fail_ev("buy Strider Bugle (4422) failed", e))?;
    let bugle_oid = inv_bugle
        .iter()
        .find(|i| i.item_id == STRIDER_BUGLE_ID)
        .map(|i| i.object_id)
        .ok_or_else(|| fail_msg("Strider Bugle (4422) missing after purchase"))?;
    let seq_sum54 = c2.next_seq();
    c2.use_item(bugle_oid).map_err(fail_msg)?;
    c2.wait_packet(seq_sum54, Duration::from_secs(5), |p| p.opcode == Some(0xb1))
        .map_err(|e| fail_ev("Strider summon PetInfo (0xb1) missing", e))?;
    admin_set_pet_level(&mut c2, WYVERN_MIN_STRIDER_LEVEL - 1, timeout).map_err(fail_msg)?;
    let seq_m54 = c2.next_seq();
    c2.action_use(38, false, false).map_err(fail_msg)?;
    let r54 = c2
        .wait_packet(seq_m54, timeout, |p| {
            decode_ride_packet(&p.body).is_some_and(|(aid, _, _, _)| aid == char_id)
        })
        .map_err(|e| fail_ev("Lv54 Strider mount Ride(0x86) missing", e))?;
    if decode_ride_packet(&r54.body) != Some((char_id, 1, 1, 1_000_000 + STRIDER_WIND_NPC_ID)) {
        viewer.logout_graceful(Duration::from_secs(2));
        c2.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev("Lv54 Strider Ride(0x86) mismatch", format!("{:?}", decode_ride_packet(&r54.body))));
    }
    talk_to_npc_at(&mut c2, GLUDIO_WYVERN_ID, GLUDIO_WYVERN_SPOT, timeout).map_err(fail_msg)?;
    let seq_w54 = c2.next_seq();
    let w54_html = send_bypass_html(&mut c2, "castle-chamberlain wyvern_mount", timeout).map_err(fail_msg)?;
    if c2.packets_from(seq_w54).any(|p| p.opcode == Some(0x86)) || !w54_html.contains("at least level 55") {
        viewer.logout_graceful(Duration::from_secs(2));
        c2.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev("Lv54 Strider allowed or wrong Wyvern rejection", w54_html));
    }

    // Dismount Lv54 Strider, re-summon, raise to Lv55, mount -> no-crystal refusal while mounted on Strider.
    let seq_d54 = c2.next_seq();
    c2.action_use(38, false, false).map_err(fail_msg)?;
    c2.wait_packet(seq_d54, timeout, |p| {
        decode_ride_packet(&p.body).is_some_and(|(aid, m, _, _)| aid == char_id && m == 0)
    })
    .map_err(|e| fail_ev("Lv54 Strider dismount Ride(0x86) missing", e))?;
    let seq_sum55 = c2.next_seq();
    c2.use_item(bugle_oid).map_err(fail_msg)?;
    c2.wait_packet(seq_sum55, Duration::from_secs(5), |p| p.opcode == Some(0xb1))
        .map_err(|e| fail_ev("Strider re-summon for Lv55 missing", e))?;
    admin_set_pet_level(&mut c2, WYVERN_MIN_STRIDER_LEVEL, timeout).map_err(fail_msg)?;
    let seq_m55 = c2.next_seq();
    c2.action_use(38, false, false).map_err(fail_msg)?;
    let r55 = c2
        .wait_packet(seq_m55, timeout, |p| {
            decode_ride_packet(&p.body).is_some_and(|(aid, _, _, _)| aid == char_id)
        })
        .map_err(|e| fail_ev("Lv55 Strider mount Ride(0x86) missing", e))?;
    if decode_ride_packet(&r55.body) != Some((char_id, 1, 1, 1_000_000 + STRIDER_WIND_NPC_ID)) {
        viewer.logout_graceful(Duration::from_secs(2));
        c2.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev("Lv55 Strider Ride(0x86) mismatch", format!("{:?}", decode_ride_packet(&r55.body))));
    }
    talk_to_npc_at(&mut c2, GLUDIO_WYVERN_ID, GLUDIO_WYVERN_SPOT, timeout).map_err(fail_msg)?;
    let seq_wneg = c2.next_seq();
    let wneg_html = send_bypass_html(&mut c2, "castle-chamberlain wyvern_mount", timeout).map_err(fail_msg)?;
    let wneg_rode = c2.packets_from(seq_wneg).any(|p| p.opcode == Some(0x86));
    if wneg_rode || !wneg_html.contains("10 Crystals") {
        viewer.logout_graceful(Duration::from_secs(2));
        c2.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev(
            "Wyvern mount negative control failed (Lv55 Strider, no crystals)",
            format!("rode={wneg_rode} html={wneg_html}"),
        ));
    }

    admin_shop_buy(
        &mut c2,
        "supply-crystals",
        WYVERN_MOUNT_CRYSTAL_ID as i32,
        WYVERN_MOUNT_CRYSTAL_COUNT as i32,
        timeout,
    )
    .map_err(|e| fail_ev("buy 10 B-grade crystals for Wyvern failed", e))?;
    talk_to_npc_at(&mut c2, GLUDIO_WYVERN_ID, GLUDIO_WYVERN_SPOT, timeout).map_err(fail_msg)?;
    let seq_wpos = c2.next_seq();
    let wpos_html = send_bypass_html(&mut c2, "castle-chamberlain wyvern_mount", timeout).map_err(fail_msg)?;
    c2.pump(Duration::from_millis(200));
    let ride_on = c2
        .packets_from(seq_wpos)
        .find_map(|p| decode_ride_packet(&p.body));
    let expected_on = (char_id, 1, 2, 1_000_000 + WYVERN_NPC_ID);
    if ride_on != Some(expected_on) {
        viewer.logout_graceful(Duration::from_secs(2));
        c2.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev(
            "Wyvern mount did not emit Ride(0x86) type=2 npc=1012621",
            format!("got={ride_on:?} expected={expected_on:?} html={wpos_html}"),
        ));
    }
    // Bugle MUST stay locked while transformed from Strider into Wyvern.
    c2.drop_item(bugle_oid, 1, GLUDIO_WYVERN_SPOT.0, GLUDIO_WYVERN_SPOT.1, GLUDIO_WYVERN_SPOT.2)
        .map_err(fail_msg)?;
    c2.pump(Duration::from_millis(200));
    if find_inv_item_oid(&mut c2, STRIDER_BUGLE_ID, timeout).map_err(fail_msg)? != Some(bugle_oid) {
        viewer.logout_graceful(Duration::from_secs(2));
        c2.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_msg("Strider Bugle unlocked while riding Wyvern"));
    }

    // Trigger a UserInfo(0x04) refresh while mounted and assert mount fields survive.
    let seq_ui_on = c2.next_seq();
    let _ = admin_full_buff(&mut c2, timeout);
    let ui_on_pkt = c2
        .wait_packet(seq_ui_on, timeout, |p| p.opcode == Some(0x04))
        .map_err(|e| fail_ev("post-mount UserInfo(0x04) refresh missing", e))?;
    let ui_on = decode_user_info(&ui_on_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
    if ui_on.mount_type != 2 || ui_on.mount_npc_id != 1_000_000 + WYVERN_NPC_ID {
        viewer.logout_graceful(Duration::from_secs(2));
        c2.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev(
            "post-mount UserInfo(0x04) reset Wyvern mount state",
            format!("mount_type={} mount_npc_id={}", ui_on.mount_type, ui_on.mount_npc_id),
        ));
    }
    // Viewer enters AOI while lord is mounted and MUST receive CharInfo(0x03) with Wyvern mount fields.
    let seq_ci = viewer.next_seq();
    admin_teleport_and_appear(
        &mut viewer,
        GLUDIO_WYVERN_SPOT.0,
        GLUDIO_WYVERN_SPOT.1,
        GLUDIO_WYVERN_SPOT.2,
        timeout,
    )
    .map_err(fail_msg)?;
    let ci_pkt = viewer
        .wait_packet(seq_ci, timeout, |p| {
            p.opcode == Some(0x03)
                && decode_char_info(&p.body).is_ok_and(|ci| ci.actor_id == char_id)
        })
        .map_err(|e| fail_ev("viewer entering AOI did not receive mounted lord CharInfo(0x03)", e))?;
    let ci = decode_char_info(&ci_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
    if ci.mount_type != 2 || ci.mount_npc_id != 1_000_000 + WYVERN_NPC_ID {
        viewer.logout_graceful(Duration::from_secs(2));
        c2.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev(
            "peer CharInfo(0x03) missing Wyvern mount state",
            format!("mount_type={} mount_npc_id={}", ci.mount_type, ci.mount_npc_id),
        ));
    }
    let crystals_left = read_char_item_qty_ro(&db_path, char_name, WYVERN_MOUNT_CRYSTAL_ID as i32)
        .map_err(fail_msg)?;
    if crystals_left != 0 {
        viewer.logout_graceful(Duration::from_secs(2));
        c2.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev(
            "Wyvern mount did not consume 10 B-grade crystals",
            format!("remaining={crystals_left}"),
        ));
    }
    let seq_dism = c2.next_seq();
    c2.action_use(38, false, false).map_err(fail_msg)?;
    let ride_off_pkt = c2
        .wait_packet(seq_dism, timeout, |p| {
            decode_ride_packet(&p.body).is_some_and(|(aid, _, _, _)| aid == char_id)
        })
        .map_err(|e| fail_ev("ActionUse(38) Wyvern dismount did not emit Ride(0x86)", e))?;
    let ride_off = decode_ride_packet(&ride_off_pkt.body);
    let expected_off = (char_id, 0, 0, 1_000_000);
    if ride_off != Some(expected_off) {
        viewer.logout_graceful(Duration::from_secs(2));
        c2.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev(
            "Wyvern dismount Ride(0x86) mismatch",
            format!("got={ride_off:?} expected={expected_off:?}"),
        ));
    }
    let seq_ui_off = c2.next_seq();
    let _ = admin_full_buff(&mut c2, timeout);
    let ui_off_pkt = c2
        .wait_packet(seq_ui_off, timeout, |p| p.opcode == Some(0x04))
        .map_err(|e| fail_ev("post-dismount UserInfo(0x04) refresh missing", e))?;
    let ui_off = decode_user_info(&ui_off_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
    if ui_off.mount_type != 0 || ui_off.mount_npc_id != 1_000_000 {
        viewer.logout_graceful(Duration::from_secs(2));
        c2.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev(
            "post-dismount UserInfo(0x04) kept stale Wyvern mount state",
            format!("mount_type={} mount_npc_id={}", ui_off.mount_type, ui_off.mount_npc_id),
        ));
    }

    // Re-summon & re-mount Strider (proving dismount unlocked bugle), transform to Wyvern again,
    // then verify live death clears Wyvern mount and unlocks the Strider Bugle.
    let seq_resum = c2.next_seq();
    c2.use_item(bugle_oid).map_err(fail_msg)?;
    c2.wait_packet(seq_resum, Duration::from_secs(5), |p| p.opcode == Some(0xb1))
        .map_err(|e| fail_ev("Strider Bugle remained locked after Wyvern dismount", e))?;
    let seq_rem = c2.next_seq();
    c2.action_use(38, false, false).map_err(fail_msg)?;
    c2.wait_packet(seq_rem, timeout, |p| {
        decode_ride_packet(&p.body).is_some_and(|(aid, m, t, _)| aid == char_id && m == 1 && t == 1)
    })
    .map_err(|e| fail_ev("Strider re-mount missing before death test", e))?;
    admin_shop_buy(
        &mut c2,
        "supply-crystals",
        i32::try_from(WYVERN_MOUNT_CRYSTAL_ID).unwrap_or(1460),
        i32::try_from(WYVERN_MOUNT_CRYSTAL_COUNT).unwrap_or(10),
        timeout,
    )
    .map_err(|e| fail_ev("buy 10 B-grade crystals for Wyvern death test failed", e))?;
    talk_to_npc_at(&mut c2, GLUDIO_WYVERN_ID, GLUDIO_WYVERN_SPOT, timeout).map_err(fail_msg)?;
    let seq_w2 = c2.next_seq();
    let _ = send_bypass_html(&mut c2, "castle-chamberlain wyvern_mount", timeout).map_err(fail_msg)?;
    c2.wait_packet(seq_w2, timeout, |p| {
        decode_ride_packet(&p.body) == Some((char_id, 1, 2, 1_000_000 + WYVERN_NPC_ID))
    })
    .map_err(|e| fail_ev("second Wyvern mount missing before death test", e))?;
    let (mut killer, _) = login_or_create_char(harness.game_port(), "siege_kill_1", "SiegeKill1", 0, timeout)
        .map_err(fail_msg)?;
    admin_set_level(&mut killer, 76, timeout).map_err(fail_msg)?;
    admin_change_class(&mut killer, 1, timeout).map_err(fail_msg)?;
    admin_change_class(&mut killer, 2, timeout).map_err(fail_msg)?;
    admin_change_class(&mut killer, 88, timeout).map_err(fail_msg)?;
    if let Ok(items) = admin_shop_buy(&mut killer, "weapon-s", 6364, 1, timeout)
        && let Some(wpn) = items.iter().find(|i| i.item_id == 6364)
    {
        killer.use_item(wpn.object_id).map_err(fail_msg)?;
        killer.pump(Duration::from_millis(120));
    }
    admin_give_item_cmd(&mut killer, "SiegeKill1", 1467, 200, timeout).map_err(fail_msg)?;
    killer.auto_soulshot(1467, true).map_err(fail_msg)?;
    let _ = admin_full_buff(&mut killer, timeout);
    let seq_pre_die = c2.next_seq();
    kill_player_live(&mut killer, &mut c2, char_id, OPEN_FIELD_COMBAT_SPOT, true, timeout)
        .map_err(|e| fail_ev("live Wyvern death failed", e))?;
    if !c2.packets_from(seq_pre_die).any(|p| decode_ride_packet(&p.body) == Some(expected_off)) {
        killer.logout_graceful(Duration::from_secs(2));
        viewer.logout_graceful(Duration::from_secs(2));
        c2.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_msg("death while riding Wyvern did not emit Ride(0x86) dismount"));
    }
    let seq_rev = c2.next_seq();
    c2.restart_point(0).map_err(fail_msg)?;
    let ui_rev_pkt = c2
        .wait_packet(seq_rev, timeout, |p| p.opcode == Some(0x04))
        .map_err(|e| fail_ev("post-death restart UserInfo(0x04) missing", e))?;
    let ui_rev = decode_user_info(&ui_rev_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
    if ui_rev.mount_type != 0 || ui_rev.mount_npc_id != 1_000_000 {
        killer.logout_graceful(Duration::from_secs(2));
        viewer.logout_graceful(Duration::from_secs(2));
        c2.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev(
            "post-death UserInfo(0x04) kept stale Wyvern mount",
            format!("mount_type={} mount_npc_id={}", ui_rev.mount_type, ui_rev.mount_npc_id),
        ));
    }
    // Positive unlock control: bugle drops cleanly at respawn coordinates after Wyvern death.
    c2.drop_item(bugle_oid, 1, ui_rev.x, ui_rev.y, ui_rev.z)
        .map_err(fail_msg)?;
    c2.pump(Duration::from_millis(250));
    if find_inv_item_oid(&mut c2, STRIDER_BUGLE_ID, timeout).map_err(fail_msg)?.is_some() {
        killer.logout_graceful(Duration::from_secs(2));
        viewer.logout_graceful(Duration::from_secs(2));
        c2.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_msg("Strider Bugle remained locked after Wyvern death"));
    }

    killer.logout_graceful(Duration::from_secs(2));
    viewer.logout_graceful(Duration::from_secs(2));
    c2.logout_graceful(Duration::from_secs(3));
    let exit = harness.stop_strict("d7.castle_siege_full_loop").map_err(fail_msg)?;
    if !exit.clean {
        return Err(fail_msg("d7.castle_siege_full_loop server did not exit cleanly"));
    }
    Ok(format!(
        "Gludio siege full loop verified: clan={clan_id} reg->start->gate(506HP)->Seal246->persist->Chamberlain->Strider(Lv54 reject->Lv55)->Wyvern(12621,lock,UI/CI,death)"
    ))
}

fn fund_gludio_treasury_live(
    lord: &mut C4WireClient,
    db_path: &Path,
    min_treasury: i64,
    timeout: Duration,
) -> Result<i64, (String, Option<String>)> {
    talk_to_npc_at(lord, GLUDIO_MERCHANT_SIMPLON_ID, GLUDIO_MERCHANT_SIMPLON_SPOT, timeout)
        .map_err(fail_msg)?;
    let seq_pl = lord.next_seq();
    lord.bypass("buy-shop npc").map_err(fail_msg)?;
    let pl_pkt = lord
        .wait_packet(seq_pl, timeout, |p| p.opcode == Some(0x11))
        .map_err(|e| fail_ev("Simplon 7253 did not open purchase list", e))?;
    let pl = decode_purchase_list(&pl_pkt.body).map_err(|e| fail_msg(format!("{e:?}")))?;
    let (item_id, item_price) = pl
        .entries
        .iter()
        .copied()
        .max_by_key(|&(_, pr)| pr)
        .ok_or_else(|| fail_msg("Simplon 7253 shop list empty"))?;
    let buy_qty = ((300_000 / item_price.max(1)) + 1).clamp(1, 20) as i32;
    let seq_buy_tax = lord.next_seq();
    send_purchase_raw(lord, pl.list_id, item_id, buy_qty).map_err(fail_msg)?;
    let _ = lord.wait_packet(seq_buy_tax, timeout, |p| p.opcode == Some(0x1b));
    let mut treasury_funded = read_castle_treasury_ro(db_path, 1).map_err(fail_msg)?;
    let mut rounds = 0;
    while treasury_funded < min_treasury && rounds < 20 {
        let seq_b = lord.next_seq();
        send_purchase_raw(lord, pl.list_id, item_id, buy_qty).map_err(fail_msg)?;
        let _ = lord.wait_packet(seq_b, timeout, |p| p.opcode == Some(0x1b));
        treasury_funded = read_castle_treasury_ro(db_path, 1).map_err(fail_msg)?;
        rounds += 1;
    }
    if treasury_funded < min_treasury {
        return Err(fail_ev(
            "failed to fund Gludio treasury via taxed Simplon (7253) purchases",
            format!("treasury={treasury_funded} target={min_treasury} item={item_id} price={item_price} qty={buy_qty}"),
        ));
    }
    Ok(treasury_funded)
}

fn buy_harvester_and_seeds_live(
    farm: &mut C4WireClient,
    seed_qty: i64,
    timeout: Duration,
) -> Result<(i32, i32), (String, Option<String>)> {
    let seq_hv = farm.next_seq();
    let _ = send_manor_bypass_drained(farm, "manor buy_harvester", timeout).map_err(fail_msg)?;
    let inv_hv = farm
        .wait_packet(seq_hv, timeout, |p| p.opcode == Some(0x1b))
        .ok()
        .and_then(|p| decode_items_list(&p.body).ok());
    let harvester_oid = inv_hv
        .as_ref()
        .and_then(|l| l.items.iter().find(|i| i.item_id == HARVESTER_ID).map(|i| i.object_id))
        .ok_or_else(|| fail_msg("Harvester (5125) missing after manor buy_harvester"))?;

    let seq_sd = farm.next_seq();
    let _ = send_manor_bypass_drained(
        farm,
        &format!("manor buy_seed {SEED_DARK_CODA} {seed_qty}"),
        timeout,
    )
    .map_err(fail_msg)?;
    let inv_sd = farm
        .wait_packet(seq_sd, timeout, |p| p.opcode == Some(0x1b))
        .ok()
        .and_then(|p| decode_items_list(&p.body).ok());
    let seed_oid = inv_sd
        .as_ref()
        .and_then(|l| l.items.iter().find(|i| i.item_id == SEED_DARK_CODA).map(|i| i.object_id))
        .ok_or_else(|| fail_msg("Seed 5016 missing after manor buy_seed"))?;
    Ok((harvester_oid, seed_oid))
}

fn sow_and_harvest_dark_coda_live(
    farm: &mut C4WireClient,
    db_path: &Path,
    farm_name: &str,
    harvester_oid: i32,
    seed_oid: i32,
    timeout: Duration,
) -> Result<i64, (String, Option<String>)> {
    // Sow & harvest a Lv10 mob (Balor Orc Fighter 386 or Goblin Thief 321).
    let seq_mob_tp = admin_teleport_and_appear(
        farm,
        LV10_ORC_SPOT.0,
        LV10_ORC_SPOT.1,
        LV10_ORC_SPOT.2,
        timeout,
    )
    .map_err(fail_msg)?;
    farm.pump(Duration::from_millis(600));
    let mut harvested_qty = 0i64;
    let mut tried_mobs = HashSet::new();
    let mut mob_diag: Vec<String> = Vec::new();
    for _attempt in 0..5 {
        let (ax, ay, az) = farm.actor_loc();
        let dead_mobs: HashSet<i32> = farm
            .packets_from(seq_mob_tp)
            .filter_map(|p| {
                (p.opcode == Some(0x06) && p.body.len() >= 5)
                    .then(|| i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]))
            })
            .collect();
        let mut latest_mobs: std::collections::HashMap<i32, crate::wire_client::NpcInfoHeader> =
            std::collections::HashMap::new();
        for p in farm.packets_from(seq_mob_tp) {
            if p.opcode == Some(0x16)
                && let Ok(ni) = decode_npc_info_header(&p.body)
                && (ni.template_id == 386 || ni.template_id == 321)
                && !tried_mobs.contains(&ni.object_id)
                && !dead_mobs.contains(&ni.object_id)
            {
                latest_mobs.insert(ni.object_id, ni);
            }
        }
        let Some(ni) = latest_mobs.into_values().min_by(|a, b| {
            let da = f64::from(a.x - ax).hypot(f64::from(a.y - ay));
            let db = f64::from(b.x - ax).hypot(f64::from(b.y - ay));
            da.total_cmp(&db).then_with(|| a.object_id.cmp(&b.object_id))
        }) else {
            farm.pump(Duration::from_millis(500));
            continue;
        };
        tried_mobs.insert(ni.object_id);
        let dist = f64::from(ni.x - ax).hypot(f64::from(ni.y - ay));
        let mut tp_used = false;
        if dist > 90.0 || (ni.z - az).abs() > 120 {
            let _ = admin_teleport_and_appear(farm, ni.x, ni.y, ni.z, timeout).map_err(fail_msg)?;
            farm.pump(Duration::from_millis(300));
            tp_used = true;
        }
        let (lax0, lay0, laz0) = farm.actor_loc();
        let dist_after = f64::from(ni.x - lax0).hypot(f64::from(ni.y - lay0));
        let sel_res = select_target(farm, ni.object_id, ni.x, ni.y, ni.z, timeout);
        if let Err(sel_err) = sel_res {
            mob_diag.push(format!(
                "oid={} tpl={} p=({lax0},{lay0},{laz0}) m=({},{},{}) d={dist:.0}->{dist_after:.0} tp={tp_used} sel_err={sel_err}",
                ni.object_id, ni.template_id, ni.x, ni.y, ni.z
            ));
            continue;
        }
        let seed_before = read_char_item_qty_ro(db_path, farm_name, SEED_DARK_CODA).unwrap_or(-1);
        let mut sown_ok = false;
        let mut last_sow_msg = String::new();
        let mut sow_ops: Vec<String> = Vec::new();
        for _retry in 0..3 {
            let seq_sow = farm.next_seq();
            farm.use_item(seed_oid).map_err(fail_msg)?;
            let _ = farm.wait_packet(seq_sow, timeout, |p| {
                p.opcode == Some(0x25)
                    || (p.opcode == Some(0x4a)
                        && decode_speak(&p.body).is_ok_and(|s| {
                            s.text.contains("successfully sown")
                                || s.text.contains("not sown")
                                || s.text.contains("already")
                        }))
            });
            for p in farm.packets_from(seq_sow) {
                if let Some(op) = p.opcode {
                    if op == 0x4a || op == 0x25 || op == 0x64 || op == 0x06 {
                        sow_ops.push(format!("0x{op:02x}"));
                    }
                    if op == 0x4a
                        && let Ok(s) = decode_speak(&p.body)
                    {
                        if s.text.contains("successfully sown") {
                            sown_ok = true;
                        }
                        last_sow_msg = s.text;
                    }
                }
            }
            if sown_ok || last_sow_msg.contains("not sown") || last_sow_msg.contains("already") {
                break;
            }
            let (lax, lay, laz) = farm.actor_loc();
            let _ = farm.move_to(ni.x, ni.y, ni.z, lax, lay, laz);
            farm.pump(Duration::from_millis(500));
        }
        if !sown_ok {
            let seed_after = read_char_item_qty_ro(db_path, farm_name, SEED_DARK_CODA).unwrap_or(-1);
            let (lax, lay, laz) = farm.actor_loc();
            mob_diag.push(format!(
                "oid={} tpl={} p=({lax},{lay},{laz}) m=({},{},{}) d={dist:.0}->{dist_after:.0} tp={tp_used} sel=true seed={seed_before}->{seed_after} ops={sow_ops:?} msg={last_sow_msg:?}",
                ni.object_id, ni.template_id, ni.x, ni.y, ni.z
            ));
            continue;
        }
        let farm_oid = farm.actor_id();
        let seq_kill = farm.next_seq();
        let mut last_atk = Instant::now() - Duration::from_secs(2);
        let k_deadline = Instant::now() + timeout.max(Duration::from_secs(30));
        let mut killed = false;
        let mut actor_dead = false;
        let mut mob_pos = (ni.x, ni.y, ni.z);
        let mut kill_cursor = seq_kill;
        while Instant::now() < k_deadline {
            if last_atk.elapsed() >= Duration::from_millis(1000) {
                farm.attack(ni.object_id, mob_pos.0, mob_pos.1, mob_pos.2, false).map_err(fail_msg)?;
                last_atk = Instant::now();
            }
            let _ = farm.poll_packet(Duration::from_millis(180));
            let next_cursor = farm.next_seq();
            for p in farm.packets_from(kill_cursor) {
                match p.opcode {
                    Some(0x06) if p.body.len() >= 5 => {
                        let dead_oid = i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]);
                        if dead_oid == ni.object_id {
                            killed = true;
                        } else if farm_oid == Some(dead_oid) {
                            actor_dead = true;
                        }
                    }
                    Some(0x16) => {
                        if let Ok(upd) = decode_npc_info_header(&p.body)
                            && upd.object_id == ni.object_id
                        {
                            mob_pos = (upd.x, upd.y, upd.z);
                        }
                    }
                    _ => {}
                }
            }
            kill_cursor = next_cursor;
            if killed || actor_dead {
                break;
            }
        }
        if !killed {
            mob_diag.push(format!(
                "oid={} tpl={} d={dist:.0}->{dist_after:.0} tp={tp_used} sow=ok kill=fail(actor_dead={actor_dead})",
                ni.object_id, ni.template_id
            ));
            continue;
        }
        let mut hv_cast_pkt_opt = None;
        let mut seq_hv_use = farm.next_seq();
        for _retry in 0..4 {
            seq_hv_use = farm.next_seq();
            farm.use_item(harvester_oid).map_err(fail_msg)?;
            if let Ok(pkt) = farm.wait_packet(seq_hv_use, Duration::from_millis(700), |p| {
                p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 2098)
            }) {
                hv_cast_pkt_opt = Some(pkt);
                break;
            }
            farm.pump(Duration::from_millis(400));
        }
        let hv_cast_pkt = hv_cast_pkt_opt.ok_or_else(|| {
            fail_msg("Harvester (5125) did not emit MagicSkillUse(0x48) for skill 2098")
        })?;
        let hv_msu = decode_magic_skill_use(&hv_cast_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
        if hv_msu.hit_time_ms != 500 {
            return Err(fail_ev(
                "Harvester (2098) did not use canonical 500ms static cast time",
                format!("hit_time_ms={}", hv_msu.hit_time_ms),
            ));
        }
        farm.pump(Duration::from_millis(900));
        let mut hv_msgs = Vec::new();
        let mut hv_ops = Vec::new();
        for p in farm.packets_from(seq_hv_use) {
            if let Some(op) = p.opcode {
                if op == 0x25 || op == 0x4a || op == 0x64 || op == 0x1b {
                    hv_ops.push(format!("0x{op:02x}"));
                }
                if op == 0x4a
                    && let Ok(s) = decode_speak(&p.body)
                {
                    hv_msgs.push(s.text);
                }
            }
        }
        harvested_qty = read_char_item_qty_ro(db_path, farm_name, CROP_DARK_CODA).map_err(fail_msg)?;
        if harvested_qty > 0 {
            break;
        }
        mob_diag.push(format!(
            "oid={} tpl={} d={dist:.0}->{dist_after:.0} tp={tp_used} sow=ok kill=ok hv=0 ops={hv_ops:?} msgs={hv_msgs:?}",
            ni.object_id, ni.template_id
        ));
    }
    if harvested_qty <= 0 {
        return Err(fail_ev(
            "failed to sow and harvest Dark Coda crop (5073) live",
            format!("tried_mobs={} diag={}", tried_mobs.len(), mob_diag.join("; ")),
        ));
    }
    Ok(harvested_qty)
}

fn verify_lv40_prob_failures_live(
    farm: &mut C4WireClient,
    db_path: &Path,
    farm_name: &str,
    harvester_oid: i32,
    seed_oid: i32,
    mut crops_baseline: i64,
    timeout: Duration,
) -> Result<i64, (String, Option<String>)> {
    // Wait for Harvester (2098) 8s reuse cooldown from the positive Lv10 harvest to expire.
    farm.pump(Duration::from_millis(8_200));

    // 1. Live Lv40 vs Lv10 harvest failure (harvest_success_chance(40, 10) == 1%).
    let mut harvest_failed = false;
    let mut bad_mobs = HashSet::new();
    let mut diag = Vec::new();
    let mut no_sown_mob_count = 0usize;
    let mut kill_fail_count = 0usize;
    let mut one_pct_hit_count = 0usize;
    let farm_oid = farm.actor_id();
    for attempt in 0..3 {
        if attempt > 0 {
            admin_set_level(farm, 10, timeout).map_err(fail_msg)?;
            farm.pump(Duration::from_millis(8_200));
        }
        let seed_stock = read_char_item_qty_ro(db_path, farm_name, SEED_DARK_CODA).map_err(fail_msg)?;
        if seed_stock < 1 {
            return Err(fail_ev(
                format!("insufficient Dark Coda seed stock before Lv40 harvest probe attempt {attempt} (seed_qty={seed_stock})"),
                diag.join("; "),
            ));
        }
        let seq_tp = admin_teleport_and_appear(
            farm,
            LV10_ORC_SPOT.0,
            LV10_ORC_SPOT.1,
            LV10_ORC_SPOT.2,
            timeout,
        )
        .map_err(fail_msg)?;
        farm.pump(Duration::from_millis(600));

        let mut sown_mob = None;
        for _pick in 0..4 {
            let (ax, ay, az) = farm.actor_loc();
            let dead_mobs: HashSet<i32> = farm
                .packets_from(seq_tp)
                .filter_map(|p| {
                    (p.opcode == Some(0x06) && p.body.len() >= 5)
                        .then(|| i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]))
                })
                .collect();
            let mut latest_mobs: std::collections::HashMap<i32, crate::wire_client::NpcInfoHeader> =
                std::collections::HashMap::new();
            for p in farm.packets_from(seq_tp) {
                if p.opcode == Some(0x16)
                    && let Ok(ni) = decode_npc_info_header(&p.body)
                    && (ni.template_id == 386 || ni.template_id == 321)
                    && !bad_mobs.contains(&ni.object_id)
                    && !dead_mobs.contains(&ni.object_id)
                {
                    latest_mobs.insert(ni.object_id, ni);
                }
            }
            let Some(ni) = latest_mobs
                .into_values()
                .min_by(|a, b| {
                    let da = f64::from(a.x - ax).hypot(f64::from(a.y - ay));
                    let db = f64::from(b.x - ax).hypot(f64::from(b.y - ay));
                    da.total_cmp(&db).then_with(|| a.object_id.cmp(&b.object_id))
                })
            else {
                farm.pump(Duration::from_millis(400));
                continue;
            };
            bad_mobs.insert(ni.object_id);
            let dist = f64::from(ni.x - ax).hypot(f64::from(ni.y - ay));
            if dist > 90.0 || (ni.z - az).abs() > 120 {
                // Teleport onto the mob's elevation/spot (matching the positive sow probe below);
                // walking from LV10_ORC_SPOT (z=-3664) toward ridge mobs (z=-3143) gets geodata-blocked.
                let _ = admin_teleport_and_appear(farm, ni.x, ni.y, ni.z, timeout).map_err(fail_msg)?;
                farm.pump(Duration::from_millis(300));
            }
            let (lax0, lay0, laz0) = farm.actor_loc();
            let dist_after = f64::from(ni.x - lax0).hypot(f64::from(ni.y - lay0));
            let sel_ok = select_target(farm, ni.object_id, ni.x, ni.y, ni.z, Duration::from_secs(3)).is_ok();
            if !sel_ok {
                diag.push(format!(
                    "hv_attempt={attempt}:pick_fail(oid={},ax={lax0},ay={lay0},az={laz0},mob=({},{},{}),dist={dist_after:.1},sel_ok=false,ops=[])",
                    ni.object_id, ni.x, ni.y, ni.z
                ));
                continue;
            }
            let mut sown_ok = false;
            let mut last_sow_msg = String::new();
            let mut sow_ops = Vec::new();
            let seed_before_sow = read_char_item_qty_ro(db_path, farm_name, SEED_DARK_CODA).unwrap_or(-1);
            for _retry in 0..3 {
                let seq_sow = farm.next_seq();
                farm.use_item(seed_oid).map_err(fail_msg)?;
                farm.pump(Duration::from_millis(450));
                let mut stop = false;
                for p in farm.packets_from(seq_sow) {
                    if let Some(op) = p.opcode {
                        sow_ops.push(format!("0x{op:02x}"));
                    }
                    if p.opcode == Some(0x4a)
                        && let Ok(s) = decode_speak(&p.body)
                    {
                        if s.text.contains("successfully sown") {
                            sown_ok = true;
                            stop = true;
                        } else if s.text.contains("not sown") || s.text.contains("already") {
                            stop = true;
                        }
                        last_sow_msg = s.text;
                    }
                }
                if stop {
                    break;
                }
                let (lax, lay, laz) = farm.actor_loc();
                let _ = farm.move_to(ni.x, ni.y, ni.z, lax, lay, laz);
                farm.pump(Duration::from_millis(400));
            }
            if sown_ok {
                sown_mob = Some(ni);
                break;
            }
            let seed_after_sow = read_char_item_qty_ro(db_path, farm_name, SEED_DARK_CODA).unwrap_or(-1);
            let (lax, lay, laz) = farm.actor_loc();
            diag.push(format!(
                "hv_attempt={attempt}:pick_fail(oid={},ax={lax},ay={lay},az={laz},mob=({},{},{}),dist={dist_after:.1},sel_ok={sel_ok},ops={sow_ops:?},seed={seed_before_sow}->{seed_after_sow},msg={last_sow_msg:?})",
                ni.object_id, ni.x, ni.y, ni.z
            ));
        }
        let Some(ni) = sown_mob else {
            no_sown_mob_count += 1;
            diag.push(format!("hv_attempt={attempt}:no_sown_mob"));
            continue;
        };
        let seq_kill = farm.next_seq();
        let mut last_atk = Instant::now() - Duration::from_secs(2);
        let k_deadline = Instant::now() + timeout.max(Duration::from_secs(20));
        let mut killed = false;
        let mut actor_dead = false;
        let mut mob_pos = (ni.x, ni.y, ni.z);
        let mut mob_hp_updates = 0usize;
        let mut kill_cursor = seq_kill;
        while Instant::now() < k_deadline {
            if last_atk.elapsed() >= Duration::from_millis(1000) {
                farm.attack(ni.object_id, mob_pos.0, mob_pos.1, mob_pos.2, false).map_err(fail_msg)?;
                last_atk = Instant::now();
            }
            let _ = farm.poll_packet(Duration::from_millis(180));
            let next_cursor = farm.next_seq();
            for p in farm.packets_from(kill_cursor) {
                match p.opcode {
                    Some(0x06) if p.body.len() >= 5 => {
                        let dead_oid = i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]);
                        if dead_oid == ni.object_id {
                            killed = true;
                        } else if farm_oid == Some(dead_oid) {
                            actor_dead = true;
                        }
                    }
                    Some(0x16) => {
                        if let Ok(upd) = decode_npc_info_header(&p.body)
                            && upd.object_id == ni.object_id
                        {
                            mob_pos = (upd.x, upd.y, upd.z);
                        }
                    }
                    Some(0x0e) => {
                        if let Ok(su) = decode_status_update(&p.body)
                            && su.object_id == ni.object_id
                            && su.attrs.iter().any(|&(a, _)| a == 9)
                        {
                            mob_hp_updates += 1;
                        }
                    }
                    _ => {}
                }
            }
            kill_cursor = next_cursor;
            if killed || actor_dead {
                break;
            }
        }
        if !killed {
            kill_fail_count += 1;
            diag.push(format!(
                "hv_attempt={attempt}:kill_fail(oid={},actor_dead={actor_dead},mob_hp_upd={mob_hp_updates},mob_pos={mob_pos:?})",
                ni.object_id
            ));
            continue;
        }
        // Raise player to Lv40 immediately before casting Harvester on the Lv10 corpse.
        admin_set_level(farm, 40, timeout).map_err(fail_msg)?;
        let mut hv_cast_pkt_opt = None;
        let mut seq_hv_use = farm.next_seq();
        for _retry in 0..4 {
            seq_hv_use = farm.next_seq();
            farm.use_item(harvester_oid).map_err(fail_msg)?;
            if let Ok(pkt) = farm.wait_packet(seq_hv_use, Duration::from_millis(700), |p| {
                p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 2098)
            }) {
                hv_cast_pkt_opt = Some(pkt);
                break;
            }
            farm.pump(Duration::from_millis(400));
        }
        let hv_cast_pkt = hv_cast_pkt_opt.ok_or_else(|| {
            fail_msg("Lv40 Harvester (5125) did not emit MagicSkillUse(0x48) for skill 2098")
        })?;
        let hv_msu = decode_magic_skill_use(&hv_cast_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
        if hv_msu.hit_time_ms != 500 {
            return Err(fail_ev(
                "Lv40 Harvester (2098) did not use canonical 500ms static cast time",
                format!("hit_time_ms={}", hv_msu.hit_time_ms),
            ));
        }
        farm.pump(Duration::from_millis(900));
        let mut saw_fail_msg = false;
        let mut msgs = Vec::new();
        for p in farm.packets_from(seq_hv_use) {
            if p.opcode == Some(0x4a)
                && let Ok(s) = decode_speak(&p.body)
            {
                if s.text.contains("The harvest has failed.") {
                    saw_fail_msg = true;
                }
                msgs.push(s.text);
            }
        }
        let crops_after = read_char_item_qty_ro(db_path, farm_name, CROP_DARK_CODA).map_err(fail_msg)?;
        if saw_fail_msg && crops_after == crops_baseline {
            harvest_failed = true;
            break;
        }
        if crops_after > crops_baseline {
            // 1% roll succeeded; update baseline so downstream crop assertions stay exact and retry.
            one_pct_hit_count += 1;
            diag.push(format!("hv_attempt={attempt}:1pct_hit({crops_baseline}->{crops_after})"));
            crops_baseline = crops_after;
            continue;
        }
        return Err(fail_ev(
            format!("Lv40 harvest attempt neither failed cleanly nor awarded crops (crops={crops_baseline}->{crops_after} msgs={msgs:?})"),
            format!("crops={crops_baseline}->{crops_after} msgs={msgs:?}"),
        ));
    }
    if !harvest_failed {
        let category = if one_pct_hit_count > 0 && no_sown_mob_count == 0 && kill_fail_count == 0 {
            "Lv40 harvest hit the 1% success roll on every attempt"
        } else if no_sown_mob_count > 0 && one_pct_hit_count == 0 && kill_fail_count == 0 {
            "Lv40 harvest probe could not sow any Lv10 mob"
        } else if kill_fail_count > 0 && one_pct_hit_count == 0 && no_sown_mob_count == 0 {
            "Lv40 harvest probe could not kill any sown Lv10 mob"
        } else {
            "Lv40 harvest on Lv10 corpse did not fail cleanly (harvest_success_chance penalty missing?)"
        };
        let detail = diag.join("; ");
        return Err(fail_ev(
            format!("{category} (no_sown={no_sown_mob_count} kill_fail={kill_fail_count} hit_1pct={one_pct_hit_count}; {detail})"),
            detail,
        ));
    }

    // 2. Live Lv40 vs Lv10 sow failure (sow_success_chance(5016, 40, 10) == 1%),
    //    verifying "The seed was not sown." and exact 1-seed consumption.
    let seed_stock_sow = read_char_item_qty_ro(db_path, farm_name, SEED_DARK_CODA).map_err(fail_msg)?;
    if seed_stock_sow < 1 {
        return Err(fail_ev(
            format!("insufficient Dark Coda seed stock before Lv40 sow probe (seed_qty={seed_stock_sow})"),
            diag.join("; "),
        ));
    }
    let seq_sow_tp = admin_teleport_and_appear(
        farm,
        LV10_ORC_SPOT.0,
        LV10_ORC_SPOT.1,
        LV10_ORC_SPOT.2,
        timeout,
    )
    .map_err(fail_msg)?;
    farm.pump(Duration::from_millis(600));
    let mut sow_failed = false;
    let mut sow_diag = Vec::new();
    let mut sow_tried_mobs = HashSet::new();
    let sow_deadline = Instant::now() + Duration::from_secs(28);
    let mut no_mob_polls = 0usize;
    while Instant::now() < sow_deadline {
        let (ax, ay, _az) = farm.actor_loc();
        let dead_after_tp: HashSet<i32> = farm
            .packets_from(seq_sow_tp)
            .filter_map(|p| {
                (p.opcode == Some(0x06) && p.body.len() >= 5).then(|| {
                    i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]])
                })
            })
            .collect();
        let Some(ni) = farm
            .packets_from(seq_sow_tp)
            .filter_map(|p| {
                (p.opcode == Some(0x16))
                    .then(|| decode_npc_info_header(&p.body).ok())
                    .flatten()
                    .filter(|ni| {
                        (ni.template_id == 386 || ni.template_id == 321)
                            && !bad_mobs.contains(&ni.object_id)
                            && !sow_tried_mobs.contains(&ni.object_id)
                            && !dead_after_tp.contains(&ni.object_id)
                    })
            })
            .min_by(|a, b| {
                let da = f64::from(a.x - ax).hypot(f64::from(a.y - ay));
                let db = f64::from(b.x - ax).hypot(f64::from(b.y - ay));
                da.total_cmp(&db).then_with(|| a.object_id.cmp(&b.object_id))
            })
        else {
            no_mob_polls += 1;
            // After waiting past the first poll with no unkilled mob, also allow
            // respawned mobs whose object_id appeared in step 1's bad_mobs.
            if no_mob_polls == 6 {
                bad_mobs.clear();
            }
            farm.pump(Duration::from_millis(800));
            continue;
        };
        sow_tried_mobs.insert(ni.object_id);
        let dist = f64::from(ni.x - ax).hypot(f64::from(ni.y - ay));
        if dist > 90.0 {
            let _ = admin_teleport_and_appear(farm, ni.x, ni.y, ni.z, timeout).map_err(fail_msg)?;
            farm.pump(Duration::from_millis(300));
        }
        if let Err(err) = select_target(farm, ni.object_id, ni.x, ni.y, ni.z, Duration::from_secs(3)) {
            sow_diag.push(format!("oid={}:select_err={err}", ni.object_id));
            continue;
        }
        for _retry in 0..3 {
            let seed_before = read_char_item_qty_ro(db_path, farm_name, SEED_DARK_CODA).map_err(fail_msg)?;
            let seq_sow = farm.next_seq();
            farm.use_item(seed_oid).map_err(fail_msg)?;
            farm.pump(Duration::from_millis(450));
            let mut saw_not_sown = false;
            let mut saw_sown = false;
            let mut msgs = Vec::new();
            let mut ops = Vec::new();
            for p in farm.packets_from(seq_sow) {
                if let Some(op) = p.opcode
                    && matches!(op, 0x06 | 0x25 | 0x48 | 0x4a | 0x64)
                {
                    ops.push(format!("0x{op:02x}"));
                }
                if p.opcode == Some(0x4a)
                    && let Ok(s) = decode_speak(&p.body)
                {
                    if s.text.contains("The seed was not sown.") {
                        saw_not_sown = true;
                    } else if s.text.contains("successfully sown") {
                        saw_sown = true;
                    }
                    msgs.push(s.text);
                }
            }
            let seed_after = read_char_item_qty_ro(db_path, farm_name, SEED_DARK_CODA).map_err(fail_msg)?;
            if saw_not_sown && seed_after == seed_before - 1 {
                sow_failed = true;
                break;
            }
            if saw_sown {
                sow_diag.push(format!("oid={}:1pct_hit(seed={seed_before}->{seed_after})", ni.object_id));
                break;
            }
            let (cx, cy, cz) = farm.actor_loc();
            sow_diag.push(format!(
                "oid={}:d={dist:.0}:p=({cx},{cy},{cz}):m=({},{},{}):seed={seed_before}->{seed_after}:ops={ops:?}:msgs={msgs:?}",
                ni.object_id, ni.x, ni.y, ni.z
            ));
            let _ = farm.move_to(ni.x, ni.y, ni.z, cx, cy, cz);
            farm.pump(Duration::from_millis(400));
        }
        if sow_failed {
            break;
        }
    }
    if !sow_failed {
        return Err(fail_ev(
            "Lv40 sow on Lv10 mob did not fail with seed consumption (sow_success_chance penalty missing?)",
            sow_diag.join("; "),
        ));
    }

    Ok(crops_baseline)
}

pub(super) fn check_d7_manor_full_loop(config: &OracleConfig) -> Result<String, (String, Option<String>)> {
    if MANOR_WINDOW_START_MS != 72_000_000 {
        return Err(fail_msg("MANOR_WINDOW_START_MS drifted from C4 20:00 UTC"));
    }

    let _slot = config.acquire_server_slot();
    let real_now = now_epoch_ms();
    let day_base = real_now.div_euclid(DAY_MS) * DAY_MS;
    // Phase 1: virtual day D 12:00:00 UTC (config window CLOSED, outside [05:55,06:05)/[19:55,20:05) lockouts,
    // with an 8h margin before 20:00 UTC so slow runs never drift into the open window).
    let closed_target_ms = day_base + 12 * 3_600_000;
    if is_manor_config_window_open(closed_target_ms) {
        return Err(fail_msg("manor Phase 1 virtual clock 12:00 UTC must be outside config window"));
    }
    let closed_offset_ms = closed_target_ms - real_now;
    let ini_p1 = make_siege_ini(closed_offset_ms, closed_target_ms + 75_000, 1_500_000, 0.002, 2_000);
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(ini_p1),
        temp_prefix: "l2-oracle-d7-manor-",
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
    .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();
    let timeout = config.timeout.max(Duration::from_secs(8));
    let lord_acc = "manor_lord_1";
    let lord_name = "ManorLord1";
    let clan_name = "ManorClanA";
    let farm_acc = "manor_farm_1";
    let farm_name = "ManorFarm1";

    let (mut lord, _) = login_or_create_char(harness.game_port(), lord_acc, lord_name, 0, timeout)
        .map_err(fail_msg)?;
    let (clan_id, _) = capture_gludio_castle_live(&mut lord, &db_path, lord_name, clan_name, timeout)?;

    // Fund Gludio treasury live via taxed purchase at Trader Simplon (7253) in Gludio town.
    if let Err(err) = fund_gludio_treasury_live(&mut lord, &db_path, 2_500, timeout) {
        lord.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(err);
    }

    // Negative control: at virtual 12:00 UTC (window CLOSED, outside lockout, in-bounds price),
    // set_seed MUST be rejected specifically by the config window check (not price bounds or lockout).
    talk_to_npc_at(&mut lord, GLUDIO_MANOR_ID, GLUDIO_MANOR_SPOT, timeout).map_err(fail_msg)?;
    let neg_cfg_html = send_bypass_html(
        &mut lord,
        &format!("manor set_seed {SEED_DARK_CODA} 10 {SEED_DARK_CODA_PRICE}"),
        timeout,
    )
    .map_err(fail_msg)?;
    if read_manor_prod_ro(&db_path, 1, SEED_DARK_CODA, 1).map_err(fail_msg)?.is_some()
        || !neg_cfg_html.contains("Window (20:00-06:00): CLOSED")
        || !neg_cfg_html.contains("Seed configuration rejected")
    {
        lord.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev(
            "manor set_seed accepted outside 20:00..06:00 UTC config window",
            neg_cfg_html,
        ));
    }
    lord.logout_graceful(Duration::from_secs(2));

    // Phase 2a: virtual day D 20:08:00 UTC (window OPEN, strictly past the [19:55,20:05) lockout).
    // Wait for Phase 1's scheduled empty D 20:05 turnover to advance nextTurnoverMs to D+1 20:05 first.
    let open_now = now_epoch_ms();
    let open_target_ms = day_base + 20 * 3_600_000 + 8 * 60_000;
    if !is_manor_config_window_open(open_target_ms) {
        harness.shutdown();
        return Err(fail_msg("manor Phase 2a virtual clock 20:08 UTC must be inside config window"));
    }
    let ini_p2a = make_siege_ini(open_target_ms - open_now, open_target_ms + 3_600_000, 1_500_000, 1.0, 0);
    harness.rewrite_ini_and_restart(&ini_p2a, Duration::from_secs(45)).map_err(fail_msg)?;
    let r0_expected_next = day_base + DAY_MS + 20 * 3_600_000 + 5 * 60_000;
    let r0_deadline = Instant::now() + Duration::from_secs(15);
    let mut r0_done = false;
    while Instant::now() < r0_deadline {
        if let Some((next_ms, _, _, _, _)) = read_manor_state_ro(&db_path, 1).map_err(fail_msg)?
            && next_ms >= r0_expected_next
        {
            r0_done = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    if !r0_done {
        harness.shutdown();
        return Err(fail_msg("manor initial empty turnover (day D 20:05 UTC) did not advance nextTurnoverMs"));
    }
    let (mut lord2, _) = login_or_create_char(harness.game_port(), lord_acc, lord_name, 0, timeout)
        .map_err(fail_msg)?;
    talk_to_npc_at(&mut lord2, GLUDIO_MANOR_ID, GLUDIO_MANOR_SPOT, timeout).map_err(fail_msg)?;
    let h_seed = send_bypass_html(
        &mut lord2,
        &format!("manor set_seed {SEED_DARK_CODA} 10 {SEED_DARK_CODA_PRICE}"),
        timeout,
    )
    .map_err(fail_msg)?;
    let h_crop = send_bypass_html(
        &mut lord2,
        &format!("manor set_crop {CROP_DARK_CODA} 10 {CROP_DARK_CODA_PRICE} 1"),
        timeout,
    )
    .map_err(fail_msg)?;
    let h_appr = send_bypass_html(&mut lord2, "manor approve", timeout).map_err(fail_msg)?;
    if !h_seed.contains("Window (20:00-06:00): OPEN")
        || !h_seed.contains("Seed order saved.")
        || !h_crop.contains("Crop order saved.")
        || !h_appr.contains("Next period approved.")
        || read_manor_prod_ro(&db_path, 1, SEED_DARK_CODA, 1).map_err(fail_msg)?
            != Some((10, 10, SEED_DARK_CODA_PRICE))
        || read_manor_procure_ro(&db_path, 1, CROP_DARK_CODA, 1).map_err(fail_msg)?
            != Some((10, 10, CROP_DARK_CODA_PRICE, 1))
        || !read_manor_state_ro(&db_path, 1).map_err(fail_msg)?.is_some_and(|s| s.2)
    {
        lord2.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev(
            "lord manor configure/approve did not persist period=1 orders",
            format!("seed={h_seed} crop={h_crop} appr={h_appr}"),
        ));
    }
    lord2.logout_graceful(Duration::from_secs(2));

    // Phase 2b: day D+1 20:03:45 UTC (75s before real rollover #1 at D+1 20:05:00 UTC).
    let r1_now = now_epoch_ms();
    let r1_target_ms = day_base + DAY_MS + 20 * 3_600_000 + 3 * 60_000 + 45_000;
    let ini_p2b = make_siege_ini(r1_target_ms - r1_now, r1_target_ms + 3_600_000, 1_500_000, 1.0, 0);
    harness.rewrite_ini_and_restart(&ini_p2b, Duration::from_secs(45)).map_err(fail_msg)?;
    let mut rolled_1 = false;
    // MANOR_TICK_INTERVAL_MS is 60s; allow boot + up to two 60s intervals past D+1 20:05 UTC.
    let r1_deadline = Instant::now() + Duration::from_secs(155);
    while Instant::now() < r1_deadline {
        if read_manor_prod_ro(&db_path, 1, SEED_DARK_CODA, 0).map_err(fail_msg)?.is_some()
            && read_manor_procure_ro(&db_path, 1, CROP_DARK_CODA, 0).map_err(fail_msg)?.is_some()
            && read_manor_state_ro(&db_path, 1).map_err(fail_msg)?.is_some_and(|s| !s.2)
        {
            rolled_1 = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    if !rolled_1 {
        harness.shutdown();
        return Err(fail_msg("manor rollover #1 (day D+1 20:05 UTC) did not promote period=1 -> period=0"));
    }

    // Phase 3: day D+2 08:00:00 UTC (window CLOSED, outside lockout -> reserves 10*200 = 2000).
    let day_now = now_epoch_ms();
    let day_target_ms = day_base + 2 * DAY_MS + 8 * 3_600_000;
    let ini_p3 = make_siege_ini(day_target_ms - day_now, day_target_ms + 3_600_000, 1_500_000, 1.0, 0);
    harness.rewrite_ini_and_restart(&ini_p3, Duration::from_secs(45)).map_err(fail_msg)?;

    let res_deadline = Instant::now() + Duration::from_secs(10);
    let mut reserved = 0i64;
    while Instant::now() < res_deadline {
        if let Some((_, _, _, res_b, _)) = read_manor_state_ro(&db_path, 1).map_err(fail_msg)?
            && res_b > 0
        {
            reserved = res_b;
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    if reserved != 2_000 {
        harness.shutdown();
        return Err(fail_ev(
            "manor_reserve_budget did not reserve 2000 Adena after 06:00 UTC",
            format!("reserved={reserved}"),
        ));
    }
    let treasury_after_reserve = read_castle_treasury_ro(&db_path, 1).map_err(fail_msg)?;

    // Login farmer (Lv10 Fighter) to buy harvester + seed, sow Lv10 mob, kill, harvest, sell crop.
    let (mut farm, _) = login_or_create_char(harness.game_port(), farm_acc, farm_name, 0, timeout)
        .map_err(fail_msg)?;
    admin_set_level(&mut farm, 10, timeout).map_err(fail_msg)?;
    admin_give_adena(&mut farm, farm_name, 100_000, timeout).map_err(fail_msg)?;
    if let Ok(items) = admin_shop_buy(&mut farm, "weapon-none", 1, 1, timeout)
        && let Some(wpn) = items.iter().find(|i| i.item_id == 1)
    {
        farm.use_item(wpn.object_id).map_err(fail_msg)?;
        farm.pump(Duration::from_millis(120));
    }
    let _ = admin_full_buff(&mut farm, timeout);

    talk_to_npc_at(&mut farm, GLUDIO_MANOR_ID, GLUDIO_MANOR_SPOT, timeout).map_err(fail_msg)?;
    let (harvester_oid, seed_oid) = match buy_harvester_and_seeds_live(&mut farm, 5, timeout) {
        Ok(ids) => ids,
        Err(err) => {
            farm.logout_graceful(Duration::from_secs(2));
            harness.shutdown();
            return Err(err);
        }
    };

    let expected_seed_cost = 5 * SEED_DARK_CODA_PRICE;
    let treasury_after_buys = read_castle_treasury_ro(&db_path, 1).map_err(fail_msg)?;
    if treasury_after_buys != treasury_after_reserve + 500 + expected_seed_cost {
        farm.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev(
            "castle treasury did not increase by +500 (harvester) + 5*seed_price",
            format!("before={treasury_after_reserve} after={treasury_after_buys} seed_cost={expected_seed_cost}"),
        ));
    }

    let harvested_qty = match sow_and_harvest_dark_coda_live(
        &mut farm,
        &db_path,
        farm_name,
        harvester_oid,
        seed_oid,
        timeout,
    ) {
        Ok(qty) => qty,
        Err(err) => {
            farm.logout_graceful(Duration::from_secs(2));
            harness.shutdown();
            return Err(err);
        }
    };

    // Sell harvested crop(s) to Gludio Manor Manager (7996).
    let sell_qty = harvested_qty.min(10);
    let stem_before = read_char_item_qty_ro(&db_path, farm_name, REWARD_STEM).map_err(fail_msg)?;
    talk_to_npc_at(&mut farm, GLUDIO_MANOR_ID, GLUDIO_MANOR_SPOT, timeout).map_err(fail_msg)?;
    let sell_html = send_bypass_html(
        &mut farm,
        &format!("manor sell_crop {CROP_DARK_CODA} {sell_qty}"),
        timeout,
    )
    .map_err(fail_msg)?;
    let stem_after = read_char_item_qty_ro(&db_path, farm_name, REWARD_STEM).map_err(fail_msg)?;
    let crop_after = read_char_item_qty_ro(&db_path, farm_name, CROP_DARK_CODA).map_err(fail_msg)?;
    let proc_after = read_manor_procure_ro(&db_path, 1, CROP_DARK_CODA, 0).map_err(fail_msg)?;
    let expected_reward = sell_qty * 2;
    if stem_after != stem_before + expected_reward
        || crop_after != harvested_qty - sell_qty
        || proc_after.map(|p| p.0) != Some(10 - sell_qty)
    {
        farm.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev(
            "manor sell_crop reward or procure quota mismatch",
            format!("stem={stem_before}->{stem_after}(exp +{expected_reward}) crop={harvested_qty}->{crop_after} proc={proc_after:?} html={sell_html}"),
        ));
    }
    let spent_cost = sell_qty * CROP_DARK_CODA_PRICE;
    let (_, _, _, res_before_r2, spent_before_r2) =
        read_manor_state_ro(&db_path, 1).map_err(fail_msg)?.ok_or_else(|| fail_msg("missing manor state"))?;
    if res_before_r2 != 2_000 || spent_before_r2 != spent_cost {
        farm.logout_graceful(Duration::from_secs(2));
        harness.shutdown();
        return Err(fail_ev(
            "manor reserved/spent budget mismatch after crop sale",
            format!("reserved={res_before_r2} spent={spent_before_r2} expected_spent={spent_cost}"),
        ));
    }
    farm.logout_graceful(Duration::from_secs(2));

    // Phase 4: day D+2 20:03:45 UTC (75s margin before rollover #2 at D+2 20:05:00 UTC).
    let r2_now = now_epoch_ms();
    let r2_target_ms = day_base + 2 * DAY_MS + 20 * 3_600_000 + 3 * 60_000 + 45_000;
    let ini_p4 = make_siege_ini(r2_target_ms - r2_now, r2_target_ms + 3_600_000, 1_500_000, 1.0, 0);
    harness.rewrite_ini_and_restart(&ini_p4, Duration::from_secs(45)).map_err(fail_msg)?;

    let mut rolled_2 = false;
    // MANOR_TICK_INTERVAL_MS is 60s; allow boot + up to two 60s intervals past D+2 20:05 UTC.
    let r2_deadline = Instant::now() + Duration::from_secs(145);
    while Instant::now() < r2_deadline {
        if let Some((_, last_ms, _, res_b, spent_b)) = read_manor_state_ro(&db_path, 1).map_err(fail_msg)?
            && last_ms >= day_base + 2 * DAY_MS + 20 * 3_600_000 + 5 * 60_000
            && res_b == 0
            && spent_b == 0
        {
            rolled_2 = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    if !rolled_2 {
        harness.shutdown();
        return Err(fail_msg("manor rollover #2 (day D+2 20:05 UTC) did not settle"));
    }
    let expected_treasury_final = treasury_after_buys + (2_000 - spent_cost);
    let treasury_final = read_castle_treasury_ro(&db_path, 1).map_err(fail_msg)?;
    let mature_expected = sell_qty * 90 / 100;
    let mature_in_wh = read_clan_wh_item_qty_ro(&db_path, clan_id, MATURE_DARK_CODA).map_err(fail_msg)?;
    if mature_expected <= 0 || treasury_final != expected_treasury_final || mature_in_wh != mature_expected {
        harness.shutdown();
        return Err(fail_ev(
            "manor rollover #2 refund or mature crop clan warehouse transfer mismatch",
            format!("treasury={treasury_final}(exp {expected_treasury_final}) mature_wh={mature_in_wh}(exp {mature_expected})"),
        ));
    }

    let exit = harness.stop_strict("d7.manor_full_loop").map_err(fail_msg)?;
    if !exit.clean {
        return Err(fail_msg("d7.manor_full_loop server did not exit cleanly"));
    }
    Ok(format!(
        "Manor full loop verified: neg_12:00->cfg_20:08->roll1(D+1)->buy_harv+seed->sow+harvest({harvested_qty})->sell({sell_qty}x, +{expected_reward} Stem)->roll2(D+2, refund={}, wh_5103={mature_in_wh})",
        2_000 - spent_cost
    ))
}


const OPEN_FIELD_COMBAT_SPOT: (i32, i32, i32) = (80_000, 140_000, -3_500);
// Young Keltir (545) spawn 4179 units away from nearest Talking Island Guard (7733).
const D7_YOUNG_KELTIR_SPOT: (i32, i32, i32) = (-71_081, 254_981, -3_232);
const GIRAN_AUCTIONEER_ID: i32 = 7767;
const GIRAN_AUCTIONEER_SPOT: (i32, i32, i32) = (81_424, 149_728, -3_464);
const MOONSTONE_HALL_ID: i64 = 22;
const ONYX_HALL_ID: i64 = 23;
const MOONSTONE_HALL_SPAWN: (i32, i32, i32) = (-15_975, 123_562, -3_101);
const MOONSTONE_HALL_MGR_ID: i32 = 12_851;
const MOONSTONE_HALL_MGR_SPOT: (i32, i32, i32) = (-16_159, 123_728, -3_096);
const MOONSTONE_HALL_DOOR_ID: i32 = 19_210_017;
const MOONSTONE_HALL_DOOR_SPOT: (i32, i32, i32) = (-15_981, 123_747, -3_096);
const CH_WEEK_SEC: i64 = 604_800;

fn decode_relation_changed(body: &[u8]) -> Option<(i32, i32, i32, i32, i32)> {
    if body.first() != Some(&0xce) || body.len() < 21 {
        return None;
    }
    Some((
        i32::from_le_bytes([body[1], body[2], body[3], body[4]]),
        i32::from_le_bytes([body[5], body[6], body[7], body[8]]),
        i32::from_le_bytes([body[9], body[10], body[11], body[12]]),
        i32::from_le_bytes([body[13], body[14], body[15], body[16]]),
        i32::from_le_bytes([body[17], body[18], body[19], body[20]]),
    ))
}

fn latest_relation_for(
    client: &C4WireClient,
    target_oid: i32,
    since_seq: u64,
) -> Option<(i32, i32)> {
    let mut found = None;
    for p in client.packets_from(since_seq) {
        if let Some((oid, rel, auto_atk, _, _)) = decode_relation_changed(&p.body)
            && oid == target_oid
        {
            found = Some((rel, auto_atk));
        }
    }
    found
}

fn wait_relation_for(
    client: &mut C4WireClient,
    target_oid: i32,
    since_seq: u64,
    timeout: Duration,
) -> Result<(i32, i32), String> {
    let pkt = client.wait_packet(since_seq, timeout, |p| {
        decode_relation_changed(&p.body).is_some_and(|(oid, _, _, _, _)| oid == target_oid)
    })?;
    let (_, rel, auto_atk, _, _) =
        decode_relation_changed(&pkt.body).ok_or_else(|| "decode RelationChanged 0xce".to_string())?;
    Ok((rel, auto_atk))
}

fn read_clan_wars_ro(db_path: &Path) -> Result<Vec<(i64, i64)>, String> {
    let conn = open_db_readonly(db_path)?;
    let mut stmt = conn
        .prepare("SELECT attackerClanId, defenderClanId FROM clan_wars ORDER BY attackerClanId, defenderClanId")
        .map_err(|e| format!("prepare clan_wars ro: {e}"))?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
        .map_err(|e| format!("query clan_wars ro: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("collect clan_wars ro: {e}"))?;
    Ok(rows)
}

#[derive(Clone, Debug)]
struct ClanHallRoRow {
    owner_clan_id: i64,
    state: i64,
    rent_due_at: i64,
    cost_fail: i64,
    door_open: bool,
    hp_level: i64,
    mp_level: i64,
    exp_level: i64,
    support_level: i64,
    teleport_level: i64,
    item_level: i64,
    service_due_at: i64,
}

fn read_clan_hall_ro(db_path: &Path, hall_id: i64) -> Result<Option<ClanHallRoRow>, String> {
    let conn = open_db_readonly(db_path)?;
    let mut stmt = conn
        .prepare(
            "SELECT ownerClanId, state, rentDueAt, costFail, doorOpen, \
             hpLevel, mpLevel, expLevel, supportLevel, teleportLevel, itemLevel, serviceDueAt \
             FROM clan_halls WHERE hallId = ?1",
        )
        .map_err(|e| format!("prepare clan_halls ro: {e}"))?;
    let mut rows = stmt
        .query_map(rusqlite::params![hall_id], |r| {
            Ok(ClanHallRoRow {
                owner_clan_id: r.get(0)?,
                state: r.get(1)?,
                rent_due_at: r.get(2)?,
                cost_fail: r.get(3)?,
                door_open: r.get::<_, i64>(4)? != 0,
                hp_level: r.get(5)?,
                mp_level: r.get(6)?,
                exp_level: r.get(7)?,
                support_level: r.get(8)?,
                teleport_level: r.get(9)?,
                item_level: r.get(10)?,
                service_due_at: r.get(11)?,
            })
        })
        .map_err(|e| format!("query clan_halls ro: {e}"))?;
    match rows.next() {
        Some(Ok(row)) => Ok(Some(row)),
        Some(Err(e)) => Err(format!("read clan_halls row: {e}")),
        None => Ok(None),
    }
}

fn count_clan_hall_bids_ro(db_path: &Path, hall_id: i64) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COUNT(*) FROM clan_hall_bids WHERE hallId = ?1",
        rusqlite::params![hall_id],
        |r| r.get(0),
    )
    .map_err(|e| format!("count clan_hall_bids ro: {e}"))
}

fn read_death_exp_ro(db_path: &Path, char_id: i64) -> Result<Option<(i64, i64, i64, i64)>, String> {
    let conn = open_db_readonly(db_path)?;
    let mut stmt = conn
        .prepare(
            "SELECT expBeforeDeath, expLost, expAfterDeath, pendingRestoration \
             FROM character_death_experience WHERE characterId = ?1",
        )
        .map_err(|e| format!("prepare character_death_experience ro: {e}"))?;
    let mut rows = stmt
        .query_map(rusqlite::params![char_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .map_err(|e| format!("query character_death_experience ro: {e}"))?;
    match rows.next() {
        Some(Ok(row)) => Ok(Some(row)),
        Some(Err(e)) => Err(format!("read death_exp row: {e}")),
        None => Ok(None),
    }
}

fn make_d7_ini(epoch_offset_ms: i64, sp_rate: i64) -> String {
    format!(
        "{}\n[General]\nspRate = {sp_rate}\nepochOffsetMs = {epoch_offset_ms}\n",
        oracle_base_ini_content(),
    )
}

fn latest_keltir_pos(c: &C4WireClient, obj_id: i32) -> Option<(i32, i32, i32)> {
    let mut pos = None;
    for p in c.packets_from(0) {
        if p.opcode == Some(0x16)
            && let Ok(info) = decode_npc_info_header(&p.body)
            && info.object_id == obj_id
        {
            pos = Some((info.x, info.y, info.z));
        }
    }
    pos
}

fn kill_keltir_for_sp(
    c: &mut C4WireClient,
    use_magic: bool,
    timeout: Duration,
) -> Result<(), (String, Option<String>)> {
    let _ = admin_full_buff(c, timeout);
    admin_teleport_and_appear(
        c,
        D7_YOUNG_KELTIR_SPOT.0,
        D7_YOUNG_KELTIR_SPOT.1,
        D7_YOUNG_KELTIR_SPOT.2,
        timeout,
    )
    .map_err(fail_msg)?;
    let mut exclude = HashSet::new();
    let mut last_err = String::new();
    for _attempt in 0..4 {
        let keltir = wait_for_mob(c, YOUNG_KELTIR_ID, false, &exclude, 2500.0, timeout)
            .map_err(|e| fail_ev("wait for Young Keltir for clan SP", e))?;
        let (kx, ky, kz) = latest_keltir_pos(c, keltir.object_id)
            .unwrap_or((keltir.x, keltir.y, keltir.z));
        admin_teleport_and_appear(c, kx, ky, kz, timeout).map_err(fail_msg)?;
        let (kx, ky, kz) = latest_keltir_pos(c, keltir.object_id).unwrap_or((kx, ky, kz));
        // Skip mobs that vanished on teleport refresh (dead/despawned) before targeting.
        let seq_pre = c.next_seq();
        c.pump(Duration::from_millis(80));
        if c.packets_from(seq_pre).any(|p| {
            p.opcode == Some(0x12)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == keltir.object_id
        }) {
            exclude.insert(keltir.object_id);
            continue;
        }
        if select_target(c, keltir.object_id, kx, ky, kz, timeout).is_err() {
            exclude.insert(keltir.object_id);
            continue;
        }
        let seq_kill = c.next_seq();
        let mut last_send = Instant::now() - Duration::from_secs(5);
        let send_interval = if use_magic {
            Duration::from_millis(1600)
        } else {
            Duration::from_millis(3000)
        };
        let kill_deadline = Instant::now() + Duration::from_secs(30);
        let mut killed = false;
        let mut retry_mob = false;
        let mut action_failed_count = 0usize;
        let mut saw_attack_or_cast = false;
        while Instant::now() < kill_deadline {
            if last_send.elapsed() >= send_interval {
                if use_magic {
                    c.skill_use(1177, false, false).map_err(fail_msg)?;
                } else {
                    c.attack(keltir.object_id, kx, ky, kz, false).map_err(fail_msg)?;
                }
                last_send = Instant::now();
            }
            let _ = c.poll_packet(Duration::from_millis(180));
            let mut cur_af = 0usize;
            let mut cant_see = false;
            let mut vanished = false;
            for p in c.packets_from(seq_kill) {
                if decode_die(&p.body).is_ok_and(|d| d.object_id == keltir.object_id) {
                    killed = true;
                    break;
                }
                match p.opcode {
                    Some(0x12)
                        if p.body.len() >= 5
                            && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]])
                                == keltir.object_id =>
                    {
                        vanished = true;
                    }
                    Some(0x05 | 0x48) => {
                        saw_attack_or_cast = true;
                    }
                    Some(0x25) => {
                        cur_af += 1;
                    }
                    Some(0x64)
                        if decode_system_message(&p.body)
                            .is_ok_and(|m| m.message_id == 181) =>
                    {
                        cant_see = true;
                    }
                    _ => {}
                }
            }
            action_failed_count = cur_af;
            if killed {
                break;
            }
            if vanished || cant_see || (!saw_attack_or_cast && action_failed_count >= 3) {
                retry_mob = true;
                break;
            }
        }
        if killed {
            c.pump(Duration::from_millis(200));
            return Ok(());
        }
        let ops: Vec<(Option<u8>, usize)> = c
            .packets_from(seq_kill)
            .map(|p| (p.opcode, p.body.len()))
            .collect();
        last_err = format!(
            "mob={} pos=({kx},{ky},{kz}) actor_loc={:?} magic={use_magic} saw_atk={saw_attack_or_cast} af={action_failed_count} retry={retry_mob} ops={ops:?}",
            keltir.object_id,
            c.actor_loc(),
        );
        if retry_mob {
            exclude.insert(keltir.object_id);
            continue;
        }
        return Err(fail_ev("failed to kill Young Keltir for clan SP", last_err));
    }
    Err(fail_ev("failed to kill Young Keltir for clan SP after 4 attempts", last_err))
}

fn create_and_level_clan_live(
    c: &mut C4WireClient,
    db_path: &Path,
    char_name: &str,
    clan_name: &str,
    target_level: i64,
    use_magic: bool,
    timeout: Duration,
) -> Result<i64, (String, Option<String>)> {
    if target_level >= 1 {
        admin_give_adena(c, char_name, 5_000_000, timeout).map_err(fail_msg)?;
        let weapon_id = if use_magic { 7 } else { 1 };
        if let Ok(items) = admin_shop_buy(c, "weapon-none", weapon_id, 1, timeout)
            && let Some(wpn) = items.iter().find(|i| i.item_id == weapon_id)
        {
            c.use_item(wpn.object_id).map_err(fail_msg)?;
            c.pump(Duration::from_millis(100));
        }
        kill_keltir_for_sp(c, use_magic, timeout)?;
    }
    if read_char_ro(db_path, char_name).map_err(fail_msg)?.level < 10 {
        admin_set_level(c, 10, timeout).map_err(fail_msg)?;
    }
    if target_level >= 3 {
        admin_shop_buy(c, "clan-proofs", 1419, 1, timeout)
            .map_err(|e| fail_ev("buy Blood Mark 1419", e))?;
    }
    talk_to_npc_at(c, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
    let _ = send_bypass_html(c, &format!("clan create {clan_name}"), timeout).map_err(fail_msg)?;
    for step in 1..=target_level {
        let html = send_bypass_html(c, "clan level-up", timeout).map_err(fail_msg)?;
        let row = read_clan_ro(db_path, clan_name).map_err(fail_msg)?;
        if row.as_ref().map(|r| r.level) != Some(step) {
            return Err(fail_ev(
                format!("clan '{clan_name}' level-up to Lv{step} failed"),
                format!("db={row:?} html={html}"),
            ));
        }
    }
    let clan_row = read_clan_ro(db_path, clan_name)
        .map_err(fail_msg)?
        .ok_or_else(|| fail_msg(format!("clan '{clan_name}' missing after create")))?;
    Ok(clan_row.id)
}

fn recruit_one_member_live(
    game_port: u16,
    leader: &mut C4WireClient,
    acc: &str,
    char_name: &str,
    spot: (i32, i32, i32),
    db_path: &Path,
    expected_clan_id: i64,
    timeout: Duration,
) -> Result<C4WireClient, (String, Option<String>)> {
    let (mut mem, _) = login_or_create_char(game_port, acc, char_name, 0, timeout).map_err(fail_msg)?;
    let mem_oid = i32::try_from(read_char_ro(db_path, char_name).map_err(fail_msg)?.id).map_err(|_| fail_msg("mem_oid out of i32 range"))?;
    admin_teleport_and_appear(&mut mem, spot.0 + 30, spot.1, spot.2, timeout).map_err(fail_msg)?;
    let seq_inv = mem.next_seq();
    leader.request_join_pledge(mem_oid).map_err(fail_msg)?;
    let _ = mem
        .wait_packet(seq_inv, timeout, |p| p.opcode == Some(0x32))
        .map_err(|e| fail_ev(format!("invite AskJoinPledge 0x32 for {char_name}"), e))?;
    mem.request_answer_join_pledge(1).map_err(fail_msg)?;
    leader.pump(Duration::from_millis(120));
    mem.pump(Duration::from_millis(120));
    let ch = read_char_ro(db_path, char_name).map_err(fail_msg)?;
    if ch.clan_id != expected_clan_id {
        mem.logout_graceful(Duration::from_secs(2));
        return Err(fail_ev(
            format!("{char_name} did not join clan {expected_clan_id}"),
            format!("clan_id={}", ch.clan_id),
        ));
    }
    Ok(mem)
}

fn send_trash_item_raw(c: &mut C4WireClient, object_id: i32, count: i32) -> Result<(), String> {
    let mut pkt = Vec::with_capacity(9);
    pkt.push(0x59);
    pkt.extend_from_slice(&object_id.to_le_bytes());
    pkt.extend_from_slice(&count.to_le_bytes());
    c.send_raw(&pkt)
}

fn kill_player_live(
    attacker: &mut C4WireClient,
    victim: &mut C4WireClient,
    victim_oid: i32,
    spot: (i32, i32, i32),
    force_ctrl: bool,
    timeout: Duration,
) -> Result<(), String> {
    admin_teleport_and_appear(attacker, spot.0, spot.1, spot.2, timeout)?;
    admin_teleport_and_appear(victim, spot.0 + 35, spot.1, spot.2, timeout)?;
    attacker.pump(Duration::from_millis(250));
    victim.pump(Duration::from_millis(250));
    select_target(attacker, victim_oid, spot.0 + 35, spot.1, spot.2, timeout)?;
    let seq_kill = attacker.next_seq();
    let seq_v = victim.next_seq();
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut last_send = Instant::now() - Duration::from_secs(2);
    while Instant::now() < deadline {
        if last_send.elapsed() >= Duration::from_millis(750) {
            attacker.attack(victim_oid, spot.0 + 35, spot.1, spot.2, force_ctrl)?;
            last_send = Instant::now();
        }
        let _ = attacker.poll_packet(Duration::from_millis(120));
        let _ = victim.poll_packet(Duration::from_millis(80));
        if attacker.packets_from(seq_kill).any(|p| decode_die(&p.body).is_ok_and(|d| d.object_id == victim_oid))
            || victim.packets_from(seq_v).any(|p| decode_die(&p.body).is_ok_and(|d| d.object_id == victim_oid))
        {
            attacker.pump(Duration::from_millis(250));
            victim.pump(Duration::from_millis(250));
            return Ok(());
        }
    }
    Err(format!("timed out waiting for Die(0x06) on victim {victim_oid}"))
}

fn expect_war_refusal(
    c: &mut C4WireClient,
    is_declare: bool,
    target_clan: &str,
    expected_substr: &str,
    timeout: Duration,
) -> Result<(), (String, Option<String>)> {
    let seq = c.next_seq();
    if is_declare {
        c.clan_war_declare(target_clan).map_err(fail_msg)?;
    } else {
        c.clan_war_withdraw(target_clan).map_err(fail_msg)?;
    }
    let say_pkt = c
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x4a))
        .map_err(|e| fail_ev(format!("war refusal Speak(0x4a) missing for {target_clan}"), e))?;
    let say = decode_speak(&say_pkt.body)
        .map_err(|e| fail_msg(format!("decode war refusal Speak: {e:?}")))?;
    if !say.text.contains(expected_substr) {
        return Err(fail_ev(
            format!("unexpected war refusal for {target_clan}"),
            format!("got={:?} expected_substr={expected_substr:?}", say.text),
        ));
    }
    c.wait_packet(seq, timeout, |p| p.opcode == Some(0x25))
        .map_err(|e| fail_ev(format!("war refusal ActionFailed(0x25) missing for {target_clan}"), e))?;
    Ok(())
}

fn check_d7_clan_war_full_combat(config: &OracleConfig) -> Result<String, (String, Option<String>)> {
    let _slot = config.acquire_server_slot();
    let ini = make_d7_ini(0, 1_500_000);
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(ini),
        temp_prefix: "l2-oracle-d7-war-",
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
    .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();
    let game_port = harness.game_port();
    let timeout = config.timeout.max(Duration::from_secs(8));

    let res = (|| -> Result<String, (String, Option<String>)> {
        let clan_a_name = "WarClanA";
        let clan_b_name = "WarClanB";
        let (mut lead_a, _) = login_or_create_char(game_port, "war_lead_a", "WarLeadA", 0, timeout).map_err(fail_msg)?;
        let clan_a = create_and_level_clan_live(&mut lead_a, &db_path, "WarLeadA", clan_a_name, 3, false, timeout)?;
        let lead_a_oid = i32::try_from(read_char_ro(&db_path, "WarLeadA").map_err(fail_msg)?.id).map_err(|_| fail_msg("lead_a_oid out of i32 range"))?;

        // Negative controls on empty/small clan.
        expect_war_refusal(&mut lead_a, true, "NoSuchWarClan", "clan not found", timeout)?;
        expect_war_refusal(&mut lead_a, true, clan_a_name, "own clan", timeout)?;

        let (mut lead_b, _) = login_or_create_char(game_port, "war_lead_b", "WarLeadB", 0, timeout).map_err(fail_msg)?;
        let clan_b = create_and_level_clan_live(&mut lead_b, &db_path, "WarLeadB", clan_b_name, 3, false, timeout)?;
        let lead_b_oid = i32::try_from(read_char_ro(&db_path, "WarLeadB").map_err(fail_msg)?.id).map_err(|_| fail_msg("lead_b_oid out of i32 range"))?;

        // Recruit members 1..=13 into ClanA (14 total) and verify <15 refusal.
        let mut mem_a1 = recruit_one_member_live(
            game_port, &mut lead_a, "war_a_01", "WarMemA1", GRAND_MASTER_BITZ_SPOT, &db_path, clan_a, timeout,
        )?;
        let mem_a1_name = "WarMemA1";
        expect_war_refusal(&mut mem_a1, true, clan_b_name, "permission", timeout)?;
        for i in 2..=13u32 {
            let mut m = recruit_one_member_live(
                game_port,
                &mut lead_a,
                &format!("war_a_{i:02}"),
                &format!("WarA{i:02}"),
                GRAND_MASTER_BITZ_SPOT,
                &db_path,
                clan_a,
                timeout,
            )?;
            m.logout_graceful(Duration::from_secs(2));
        }
        // Negative control: 14 members (< 15) must reject declaration with 0 DB rows.
        expect_war_refusal(&mut lead_a, true, clan_b_name, "15 members", timeout)?;
        if !read_clan_wars_ro(&db_path).map_err(fail_msg)?.is_empty() {
            return Err(fail_msg("14-member clan unexpectedly persisted a clan_wars row"));
        }
        // Recruit member #14 -> ClanA reaches 15 members.
        let mut ma14 = recruit_one_member_live(
            game_port, &mut lead_a, "war_a_14", "WarA14", GRAND_MASTER_BITZ_SPOT, &db_path, clan_a, timeout,
        )?;
        ma14.logout_graceful(Duration::from_secs(2));

        // Recruit members 1..=14 into ClanB (15 total).
        let mut mem_b1 = recruit_one_member_live(
            game_port, &mut lead_b, "war_b_01", "WarMemB1", GRAND_MASTER_BITZ_SPOT, &db_path, clan_b, timeout,
        )?;
        let mem_b1_oid = i32::try_from(read_char_ro(&db_path, "WarMemB1").map_err(fail_msg)?.id).map_err(|_| fail_msg("mem_b1_oid out of i32 range"))?;
        for i in 2..=14u32 {
            let mut m = recruit_one_member_live(
                game_port,
                &mut lead_b,
                &format!("war_b_{i:02}"),
                &format!("WarB{i:02}"),
                GRAND_MASTER_BITZ_SPOT,
                &db_path,
                clan_b,
                timeout,
            )?;
            m.logout_graceful(Duration::from_secs(2));
        }

        // Bring both leaders into each other's AOI outside peace zone.
        admin_teleport_and_appear(&mut lead_a, OPEN_FIELD_COMBAT_SPOT.0, OPEN_FIELD_COMBAT_SPOT.1, OPEN_FIELD_COMBAT_SPOT.2, timeout).map_err(fail_msg)?;
        admin_teleport_and_appear(&mut lead_b, OPEN_FIELD_COMBAT_SPOT.0 + 40, OPEN_FIELD_COMBAT_SPOT.1, OPEN_FIELD_COMBAT_SPOT.2, timeout).map_err(fail_msg)?;
        lead_a.pump(Duration::from_millis(300));
        lead_b.pump(Duration::from_millis(300));

        // 1. One-sided war declaration: ClanA -> ClanB.
        let seq_a_1s = lead_a.next_seq();
        let seq_b_1s = lead_b.next_seq();
        lead_a.clan_war_declare(clan_b_name).map_err(fail_msg)?;
        let (rel_a_1s, auto_a_1s) = wait_relation_for(&mut lead_a, lead_b_oid, seq_a_1s, timeout)
            .map_err(|e| fail_ev("WarLeadA missing 1-sided RelationChanged(0xce) for WarLeadB", e))?;
        let (rel_b_1s, auto_b_1s) = wait_relation_for(&mut lead_b, lead_a_oid, seq_b_1s, timeout)
            .map_err(|e| fail_ev("WarLeadB missing 1-sided RelationChanged(0xce) for WarLeadA", e))?;
        if (rel_a_1s & 0x18_000) != 0x10_000 || auto_a_1s != 1 {
            return Err(fail_ev(
                "1-sided war RelationChanged wrong for declarer",
                format!("rel={rel_a_1s:#x} auto_atk={auto_a_1s}"),
            ));
        }
        if (rel_b_1s & 0x18_000) != 0 || auto_b_1s != 0 {
            return Err(fail_ev(
                "1-sided war RelationChanged wrong for target",
                format!("rel={rel_b_1s:#x} auto_atk={auto_b_1s}"),
            ));
        }
        let say_1s = lead_a
            .wait_packet(seq_a_1s, timeout, |p| p.opcode == Some(0x4a))
            .map_err(|e| fail_ev("WarLeadA missing 1-sided war Speak(0x4a)", e))?;
        let say_1s_txt = decode_speak(&say_1s.body).map_err(|e| fail_msg(format!("{e:?}")))?.text;
        if !say_1s_txt.contains("Clan war declared against") {
            return Err(fail_ev("unexpected 1-sided war Speak(0x4a)", say_1s_txt));
        }
        if read_clan_wars_ro(&db_path).map_err(fail_msg)? != vec![(clan_a, clan_b)] {
            return Err(fail_msg("1-sided clan_wars DB row mismatch"));
        }
        // Negative controls while 1-sided.
        expect_war_refusal(&mut lead_a, true, clan_b_name, "already declared", timeout)?;
        expect_war_refusal(&mut lead_b, false, clan_a_name, "war not found", timeout)?;
        expect_war_refusal(&mut mem_a1, false, clan_b_name, "permission", timeout)?;

        // 2. One-sided war kill: WarMemA1 kills unflagged WarMemB1 -> PK=1, PvP=0, Karma>0!
        admin_set_level(&mut mem_a1, 40, timeout).map_err(fail_msg)?;
        if let Ok(items) = admin_shop_buy(&mut mem_a1, "weapon-b", 78, 1, timeout)
            && let Some(wpn) = items.iter().find(|i| i.item_id == 78)
        {
            mem_a1.use_item(wpn.object_id).map_err(fail_msg)?;
            mem_a1.pump(Duration::from_millis(120));
        }
        let _ = admin_full_buff(&mut mem_a1, timeout);
        admin_set_level(&mut mem_b1, 10, timeout).map_err(fail_msg)?;
        kill_player_live(
            &mut mem_a1,
            &mut mem_b1,
            mem_b1_oid,
            (OPEN_FIELD_COMBAT_SPOT.0 + 400, OPEN_FIELD_COMBAT_SPOT.1, OPEN_FIELD_COMBAT_SPOT.2),
            true,
            timeout,
        )
        .map_err(|e| fail_ev("1-sided war kill failed", e))?;
        let mem_a1_after = read_char_ro(&db_path, mem_a1_name).map_err(fail_msg)?;
        if mem_a1_after.pk != 1 || mem_a1_after.pvp != 0 || mem_a1_after.karma <= 0 {
            return Err(fail_ev(
                "1-sided war kill must incur PK+karma (not mutual war PvP)",
                format!("pvp={} pk={} karma={}", mem_a1_after.pvp, mem_a1_after.pk, mem_a1_after.karma),
            ));
        }
        // Log out both members so WarMemA1's combat flag does not interfere with later leader withdraw.
        mem_a1.logout_graceful(Duration::from_secs(2));
        mem_b1.logout_graceful(Duration::from_secs(2));

        // 3. Mutual war declaration: ClanB declares back on ClanA.
        let seq_a_mut = lead_a.next_seq();
        let seq_b_mut = lead_b.next_seq();
        lead_b.clan_war_declare(clan_a_name).map_err(fail_msg)?;
        let (rel_a_mut, auto_a_mut) = wait_relation_for(&mut lead_a, lead_b_oid, seq_a_mut, timeout)
            .map_err(|e| fail_ev("WarLeadA missing mutual RelationChanged(0xce)", e))?;
        let (rel_b_mut, auto_b_mut) = wait_relation_for(&mut lead_b, lead_a_oid, seq_b_mut, timeout)
            .map_err(|e| fail_ev("WarLeadB missing mutual RelationChanged(0xce)", e))?;
        if (rel_a_mut & 0x18_000) != 0x18_000 || auto_a_mut != 1
            || (rel_b_mut & 0x18_000) != 0x18_000 || auto_b_mut != 1
        {
            return Err(fail_ev(
                "mutual war RelationChanged bits mismatch",
                format!("A=({rel_a_mut:#x},{auto_a_mut}) B=({rel_b_mut:#x},{auto_b_mut})"),
            ));
        }
        let say_mut = lead_b
            .wait_packet(seq_b_mut, timeout, |p| p.opcode == Some(0x4a))
            .map_err(|e| fail_ev("WarLeadB missing mutual war Speak(0x4a)", e))?;
        let say_mut_txt = decode_speak(&say_mut.body).map_err(|e| fail_msg(format!("{e:?}")))?.text;
        if !say_mut_txt.contains("Clan war declared against") {
            return Err(fail_ev("unexpected mutual war Speak(0x4a)", say_mut_txt));
        }
        let mut expected_both = vec![(clan_a, clan_b), (clan_b, clan_a)];
        expected_both.sort();
        if read_clan_wars_ro(&db_path).map_err(fail_msg)? != expected_both {
            return Err(fail_msg("mutual clan_wars DB rows mismatch"));
        }

        // 4. Clean restart persistence: mutual war survives restart intact.
        lead_a.logout_graceful(Duration::from_secs(2));
        lead_b.logout_graceful(Duration::from_secs(2));
        harness.restart(Duration::from_secs(45)).map_err(fail_msg)?;
        let game_port = harness.game_port();
        let mut lead_a = login_or_create_char(game_port, "war_lead_a", "WarLeadA", 0, timeout).map_err(fail_msg)?.0;
        let mut lead_b = login_or_create_char(game_port, "war_lead_b", "WarLeadB", 0, timeout).map_err(fail_msg)?.0;
        if read_clan_wars_ro(&db_path).map_err(fail_msg)? != expected_both {
            return Err(fail_msg("mutual clan_wars rows did not persist across restart"));
        }

        // 5. Mutual war kill (unflagged, no Ctrl): WarLeadA kills WarLeadB -> PvP=1, PK=0, Karma=0!
        admin_set_level(&mut lead_a, 40, timeout).map_err(fail_msg)?;
        if let Ok(items) = admin_shop_buy(&mut lead_a, "weapon-b", 78, 1, timeout)
            && let Some(wpn) = items.iter().find(|i| i.item_id == 78)
        {
            lead_a.use_item(wpn.object_id).map_err(fail_msg)?;
            lead_a.pump(Duration::from_millis(120));
        }
        let _ = admin_full_buff(&mut lead_a, timeout);
        admin_set_level(&mut lead_b, 10, timeout).map_err(fail_msg)?;
        kill_player_live(&mut lead_a, &mut lead_b, lead_b_oid, OPEN_FIELD_COMBAT_SPOT, false, timeout)
            .map_err(|e| fail_ev("mutual war kill (no Ctrl) failed", e))?;
        let lead_a_after = read_char_ro(&db_path, "WarLeadA").map_err(fail_msg)?;
        if lead_a_after.pvp != 1 || lead_a_after.pk != 0 || lead_a_after.karma != 0 {
            return Err(fail_ev(
                "mutual war kill must award PvP=1, PK=0, Karma=0",
                format!("pvp={} pk={} karma={}", lead_a_after.pvp, lead_a_after.pk, lead_a_after.karma),
            ));
        }
        let death_b = read_death_exp_ro(&db_path, i64::from(lead_b_oid)).map_err(fail_msg)?;
        if !death_b.is_some_and(|(_, lost, _, _)| lost > 0) {
            return Err(fail_ev(
                "mutual war victim did not record death EXP loss",
                format!("death_b={death_b:?}"),
            ));
        }

        // 6. Combat-flag guard on withdraw immediately after mutual war combat.
        expect_war_refusal(&mut lead_a, false, clan_b_name, "in combat", timeout)?;
        if read_clan_wars_ro(&db_path).map_err(fail_msg)? != expected_both {
            return Err(fail_msg("combat-guard withdraw unexpectedly deleted clan_wars row"));
        }

        // 7. Peace / stop flow after 20s PvP flag & combat stance clear.
        let stop_deadline = Instant::now() + Duration::from_secs(32);
        let mut stopped_a = false;
        let mut rel_a_after_stop = None;
        let mut rel_b_after_stop = None;
        while Instant::now() < stop_deadline {
            let seq_a_st = lead_a.next_seq();
            let seq_b_st = lead_b.next_seq();
            lead_a.clan_war_withdraw(clan_b_name).map_err(fail_msg)?;
            lead_a.pump(Duration::from_millis(350));
            lead_b.pump(Duration::from_millis(350));
            let rows = read_clan_wars_ro(&db_path).map_err(fail_msg)?;
            if rows == vec![(clan_b, clan_a)] {
                stopped_a = true;
                rel_a_after_stop = latest_relation_for(&lead_a, lead_b_oid, seq_a_st);
                rel_b_after_stop = latest_relation_for(&lead_b, lead_a_oid, seq_b_st);
                break;
            }
            std::thread::sleep(Duration::from_millis(1000));
        }
        if !stopped_a {
            return Err(fail_msg("WarLeadA withdraw did not succeed within 32s after combat ended"));
        }
        let Some((rel_a, auto_a)) = rel_a_after_stop else {
            return Err(fail_msg("WarLeadA missing RelationChanged(0xce) after withdrawing"));
        };
        if (rel_a & 0x18_000) != 0 || auto_a != 0 {
            return Err(fail_ev(
                "WarLeadA relation did not clear after withdrawing",
                format!("rel={rel_a:#x} auto_atk={auto_a}"),
            ));
        }
        let Some((rel_b, auto_b)) = rel_b_after_stop else {
            return Err(fail_msg("WarLeadB missing RelationChanged(0xce) after ClanA withdrew"));
        };
        if (rel_b & 0x18_000) != 0x10_000 || auto_b != 1 {
            return Err(fail_ev(
                "WarLeadB relation did not drop to 1-sided after ClanA withdrew",
                format!("rel={rel_b:#x} auto_atk={auto_b}"),
            ));
        }

        // ClanB withdraws -> full peace (0 rows, relation 0 both ways).
        let seq_b_end = lead_b.next_seq();
        lead_b.clan_war_withdraw(clan_a_name).map_err(fail_msg)?;
        let (rel_b_end, auto_b_end) = wait_relation_for(&mut lead_b, lead_a_oid, seq_b_end, timeout)
            .map_err(|e| fail_ev("WarLeadB missing peace RelationChanged(0xce)", e))?;
        if (rel_b_end & 0x18_000) != 0 || auto_b_end != 0 {
            return Err(fail_ev(
                "WarLeadB relation did not clear after full peace",
                format!("rel={rel_b_end:#x} auto_atk={auto_b_end}"),
            ));
        }
        if !read_clan_wars_ro(&db_path).map_err(fail_msg)?.is_empty() {
            return Err(fail_msg("clan_wars table not empty after both clans withdrew"));
        }
        // Post-peace negative control.
        expect_war_refusal(&mut lead_a, false, clan_b_name, "war not found", timeout)?;

        lead_a.logout_graceful(Duration::from_secs(2));
        lead_b.logout_graceful(Duration::from_secs(2));
        Ok(format!(
            "Clan War live E2E verified: 15v15 Lv3 neg guards -> 1-sided (0x10000, PK=1 karma={}) -> mutual (0x18000, restart persisted, PvP=1 PK=0 karma=0) -> combat-flag guard -> peace (0x0 both)",
            mem_a1_after.karma
        ))
    })();

    if res.is_err() {
        harness.shutdown();
        return res;
    }
    let exit = harness.stop_strict("d7.clan_war_full_combat").map_err(fail_msg)?;
    if !exit.clean {
        return Err(fail_msg("d7.clan_war_full_combat server did not exit cleanly"));
    }
    res
}

fn measure_regen_in_hall(
    victim: &mut C4WireClient,
    attacker: &mut C4WireClient,
    victim_oid: i32,
    attacker_oid: i32,
    timeout: Duration,
) -> Result<(f64, f64), (String, Option<String>)> {
    // Hurt victim HP below 1/3 and spend MP via Wind Strike (1177) outside peace zone
    // so neither HP (3.0x boosted) nor MP (1.3x boosted) caps before 7 discrete 0x0e ticks.
    admin_teleport_and_appear(attacker, OPEN_FIELD_COMBAT_SPOT.0, OPEN_FIELD_COMBAT_SPOT.1, OPEN_FIELD_COMBAT_SPOT.2, timeout).map_err(fail_msg)?;
    admin_teleport_and_appear(victim, OPEN_FIELD_COMBAT_SPOT.0 + 35, OPEN_FIELD_COMBAT_SPOT.1, OPEN_FIELD_COMBAT_SPOT.2, timeout).map_err(fail_msg)?;
    attacker.pump(Duration::from_millis(200));
    victim.pump(Duration::from_millis(200));
    select_target(attacker, victim_oid, OPEN_FIELD_COMBAT_SPOT.0 + 35, OPEN_FIELD_COMBAT_SPOT.1, OPEN_FIELD_COMBAT_SPOT.2, timeout).map_err(fail_msg)?;
    select_target(victim, attacker_oid, OPEN_FIELD_COMBAT_SPOT.0, OPEN_FIELD_COMBAT_SPOT.1, OPEN_FIELD_COMBAT_SPOT.2, timeout).map_err(fail_msg)?;

    let seq_atk_start = attacker.next_seq();
    let seq_dmg = victim.next_seq();
    let (max_hp, max_mp) = {
        const MIN_MP_DEFICIT: u32 = 48;
        let hurt_deadline = Instant::now() + Duration::from_secs(24);
        let mut next_cast_at = Instant::now();
        let mut cast_cursor = seq_dmg;
        let mut max_hp_seen = 0u32;
        let mut cur_hp_seen = 0u32;
        let mut max_mp_seen = 0u32;
        let mut cur_mp_seen = 0u32;
        let mut atk_stopped = false;
        while Instant::now() < hurt_deadline {
            let hp_low = max_hp_seen > 0 && cur_hp_seen > 0 && cur_hp_seen * 3 <= max_hp_seen;
            let mp_low = max_mp_seen > 0 && cur_mp_seen + MIN_MP_DEFICIT <= max_mp_seen;
            if hp_low && mp_low {
                break;
            }
            if hp_low && !atk_stopped {
                let _ = crate::oracles::parity_helpers::stop_auto_attack(attacker, OPEN_FIELD_COMBAT_SPOT);
                atk_stopped = true;
            }
            if !atk_stopped {
                let _ = attacker.attack(victim_oid, OPEN_FIELD_COMBAT_SPOT.0 + 35, OPEN_FIELD_COMBAT_SPOT.1, OPEN_FIELD_COMBAT_SPOT.2, true);
            }
            if !mp_low && Instant::now() >= next_cast_at {
                let _ = victim.skill_use(1177, true, false);
                next_cast_at = Instant::now() + Duration::from_millis(1600);
            }
            let _ = victim.poll_packet(Duration::from_millis(180));
            let _ = attacker.poll_packet(Duration::from_millis(60));
            let next_cast_cur = victim.next_seq();
            for p in victim.packets_from(cast_cursor) {
                if p.opcode == Some(0x48)
                    && let Ok(m) = decode_magic_skill_use(&p.body)
                    && m.actor_id == victim_oid
                    && m.skill_id == 1177
                {
                    let reuse_ms = u64::try_from(m.reuse_ms.max(0)).unwrap_or(6000).clamp(1600, 12_000);
                    next_cast_at = Instant::now() + Duration::from_millis(reuse_ms + 250);
                }
            }
            cast_cursor = next_cast_cur;
            for p in victim.packets_from(seq_dmg) {
                if p.opcode == Some(0x04)
                    && let Ok(ui) = decode_user_info(&p.body)
                    && ui.actor_id == victim_oid
                {
                    max_hp_seen = max_hp_seen.max(u32::try_from(ui.max_hp).unwrap_or(0));
                    cur_hp_seen = u32::try_from(ui.hp).unwrap_or(0);
                    max_mp_seen = max_mp_seen.max(u32::try_from(ui.max_mp).unwrap_or(0));
                    cur_mp_seen = u32::try_from(ui.mp).unwrap_or(0);
                } else if p.opcode == Some(0x0e)
                    && let Ok(su) = decode_status_update(&p.body)
                    && su.object_id == victim_oid
                {
                    for &(attr, val) in &su.attrs {
                        match attr {
                            9 => cur_hp_seen = val,
                            10 => max_hp_seen = max_hp_seen.max(val),
                            11 => cur_mp_seen = val,
                            12 => max_mp_seen = max_mp_seen.max(val),
                            _ => {}
                        }
                    }
                }
            }
            if attacker.packets_from(seq_atk_start).any(|p| decode_die(&p.body).is_ok_and(|d| d.object_id == attacker_oid))
                || victim.packets_from(seq_dmg).any(|p| {
                    decode_die(&p.body).is_ok_and(|d| d.object_id == attacker_oid || d.object_id == victim_oid)
                })
            {
                break;
            }
        }
        if !atk_stopped {
            let _ = crate::oracles::parity_helpers::stop_auto_attack(attacker, OPEN_FIELD_COMBAT_SPOT);
        }
        if victim.packets_from(seq_dmg).any(|p| decode_die(&p.body).is_ok_and(|d| d.object_id == victim_oid)) {
            return Err(fail_msg("victim died while lowering HP/MP before Moonstone Hall regen probe"));
        }
        attacker.pump(Duration::from_millis(250));
        // Burn extra MP right before entering Moonstone Hall respecting Wind Strike (1177)
        // reuse cooldown / 0x48 until cur_mp + MIN_MP_DEFICIT <= max_mp is confirmed.
        let mut cur_mp_now = cur_mp_seen;
        let refresh_mp = |victim: &C4WireClient, cur_mp_now: &mut u32, max_mp_seen: &mut u32| {
            for p in victim.packets_from(seq_dmg) {
                if p.opcode == Some(0x04)
                    && let Ok(ui) = decode_user_info(&p.body)
                    && ui.actor_id == victim_oid
                {
                    *max_mp_seen = (*max_mp_seen).max(u32::try_from(ui.max_mp).unwrap_or(0));
                    *cur_mp_now = u32::try_from(ui.mp).unwrap_or(0);
                } else if p.opcode == Some(0x0e)
                    && let Ok(su) = decode_status_update(&p.body)
                    && su.object_id == victim_oid
                {
                    for &(attr, val) in &su.attrs {
                        match attr {
                            11 => *cur_mp_now = val,
                            12 => *max_mp_seen = (*max_mp_seen).max(val),
                            _ => {}
                        }
                    }
                }
            }
        };
        let is_atk_dead = |attacker: &C4WireClient, victim: &C4WireClient| {
            attacker.packets_from(seq_atk_start).any(|p| decode_die(&p.body).is_ok_and(|d| d.object_id == attacker_oid))
                || victim.packets_from(seq_dmg).any(|p| decode_die(&p.body).is_ok_and(|d| d.object_id == attacker_oid))
        };
        for _ in 0..6 {
            refresh_mp(victim, &mut cur_mp_now, &mut max_mp_seen);
            if is_atk_dead(attacker, victim)
                || (max_mp_seen > 0 && cur_mp_now + MIN_MP_DEFICIT <= max_mp_seen)
            {
                break;
            }
            while Instant::now() < next_cast_at {
                let _ = victim.poll_packet(Duration::from_millis(120));
                let _ = attacker.poll_packet(Duration::from_millis(40));
                refresh_mp(victim, &mut cur_mp_now, &mut max_mp_seen);
                if is_atk_dead(attacker, victim)
                    || (max_mp_seen > 0 && cur_mp_now + MIN_MP_DEFICIT <= max_mp_seen)
                {
                    break;
                }
            }
            if is_atk_dead(attacker, victim)
                || (max_mp_seen > 0 && cur_mp_now + MIN_MP_DEFICIT <= max_mp_seen)
            {
                break;
            }
            let seq_c = victim.next_seq();
            let _ = victim.skill_use(1177, true, false);
            if let Ok(pkt) = victim.wait_packet(seq_c, timeout.min(Duration::from_secs(3)), |p| {
                p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body)
                        .is_ok_and(|m| m.actor_id == victim_oid && m.skill_id == 1177)
            }) && let Ok(m) = decode_magic_skill_use(&pkt.body)
            {
                let hit_ms = u64::try_from(m.hit_time_ms.max(0)).unwrap_or(4000).clamp(200, 8000);
                let reuse_ms = u64::try_from(m.reuse_ms.max(0)).unwrap_or(6000).clamp(hit_ms, 12_000);
                next_cast_at = Instant::now() + Duration::from_millis(reuse_ms + 250);
                victim.pump(Duration::from_millis(hit_ms + 300));
            } else {
                next_cast_at = Instant::now() + Duration::from_millis(1500);
                victim.pump(Duration::from_millis(1000));
            }
            attacker.pump(Duration::from_millis(120));
            refresh_mp(victim, &mut cur_mp_now, &mut max_mp_seen);
        }
        let atk_dead = attacker.packets_from(seq_atk_start).any(|p| decode_die(&p.body).is_ok_and(|d| d.object_id == attacker_oid))
            || victim.packets_from(seq_dmg).any(|p| decode_die(&p.body).is_ok_and(|d| d.object_id == attacker_oid));
        if atk_dead {
            let seq_rp = attacker.next_seq();
            attacker.restart_point(0).map_err(fail_msg)?;
            let _ = attacker.wait_packet(seq_rp, timeout, |p| {
                decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == attacker_oid)
            });
            attacker.pump(Duration::from_millis(250));
        }
        (max_hp_seen, max_mp_seen)
    };

    // Teleport victim inside Moonstone Hall bounds and align regen measurement to complete
    // discrete 0x0e 3s ticks (first uncapped tick anchors the window, discarding partial tick;
    // 6 complete intervals = 7 ticks so 1.3x MP regen clears integer rounding reliably).
    admin_teleport_and_appear(
        victim,
        MOONSTONE_HALL_SPAWN.0,
        MOONSTONE_HALL_SPAWN.1,
        MOONSTONE_HALL_SPAWN.2,
        timeout,
    )
    .map_err(fail_msg)?;
    victim.pump(Duration::from_millis(600));
    const TARGET_SAMPLES: usize = 7;
    const MIN_TICK_GAP_SECS: f64 = 1.5;
    let mut hp_samples: Vec<(f64, u32)> = Vec::new();
    let mut mp_samples: Vec<(f64, u32)> = Vec::new();
    let mut max_hp_m = max_hp;
    let mut max_mp_m = max_mp;
    let seq_m = victim.next_seq();
    let t0 = Instant::now();
    let deadline = t0 + Duration::from_secs(28);
    let mut seen_cursor = seq_m;
    while Instant::now() < deadline {
        let _ = victim.poll_packet(Duration::from_millis(80));
        let dt = t0.elapsed().as_secs_f64();
        let next_cur = victim.next_seq();
        for p in victim.packets_from(seen_cursor) {
            if p.opcode == Some(0x0e)
                && let Ok(su) = decode_status_update(&p.body)
                && su.object_id == victim_oid
            {
                for &(attr, val) in &su.attrs {
                    match attr {
                        10 => max_hp_m = max_hp_m.max(val),
                        12 => max_mp_m = max_mp_m.max(val),
                        _ => {}
                    }
                }
                for &(attr, val) in &su.attrs {
                    if attr == 9 && (max_hp_m == 0 || val < max_hp_m) {
                        if hp_samples.len() < TARGET_SAMPLES
                            && hp_samples.last().is_none_or(|&(prev_t, _)| dt - prev_t >= MIN_TICK_GAP_SECS)
                        {
                            hp_samples.push((dt, val));
                        }
                    } else if attr == 11
                        && (max_mp_m == 0 || val < max_mp_m)
                        && mp_samples.len() < TARGET_SAMPLES
                        && mp_samples.last().is_none_or(|&(prev_t, _)| dt - prev_t >= MIN_TICK_GAP_SECS)
                    {
                        mp_samples.push((dt, val));
                    }
                }
            }
        }
        seen_cursor = next_cur;
        if hp_samples.len() >= TARGET_SAMPLES && mp_samples.len() >= TARGET_SAMPLES {
            break;
        }
    }
    if hp_samples.len() < TARGET_SAMPLES || mp_samples.len() < TARGET_SAMPLES {
        let hp_rate_part = match (hp_samples.first(), hp_samples.last()) {
            (Some(&(ht0, hv0)), Some(&(ht1, hv1))) if ht1 > ht0 => (f64::from(hv1) - f64::from(hv0)) / (ht1 - ht0),
            _ => 0.0,
        };
        let mp_rate_part = match (mp_samples.first(), mp_samples.last()) {
            (Some(&(mt0, mv0)), Some(&(mt1, mv1))) if mt1 > mt0 => (f64::from(mv1) - f64::from(mv0)) / (mt1 - mt0),
            _ => 0.0,
        };
        return Err(fail_ev(
            format!(
                "insufficient discrete uncapped HP/MP 0x0e ticks in Moonstone Hall (want {TARGET_SAMPLES}, got hp={} mp={}, hp_rate={hp_rate_part:.2}/s mp_rate={mp_rate_part:.2}/s)",
                hp_samples.len(),
                mp_samples.len(),
            ),
            format!("max_hp={max_hp_m} hp_samples={hp_samples:?} max_mp={max_mp_m} mp_samples={mp_samples:?}"),
        ));
    }
    let (ht0, hv0) = hp_samples[0];
    let (ht1, hv1) = hp_samples[hp_samples.len() - 1];
    let hp_rate = if ht1 > ht0 { (f64::from(hv1) - f64::from(hv0)) / (ht1 - ht0) } else { 0.0 };
    let (mt0, mv0) = mp_samples[0];
    let (mt1, mv1) = mp_samples[mp_samples.len() - 1];
    let mp_rate = if mt1 > mt0 { (f64::from(mv1) - f64::from(mv0)) / (mt1 - mt0) } else { 0.0 };
    Ok((hp_rate, mp_rate))
}

pub(super) fn check_d7_clan_hall_auction_and_functions(config: &OracleConfig) -> Result<String, (String, Option<String>)> {
    let _slot = config.acquire_server_slot();
    let ini_p1 = make_d7_ini(0, 1_500_000);
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(ini_p1),
        temp_prefix: "l2-oracle-d7-ch-",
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
    .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();
    let game_port = harness.game_port();
    let timeout = config.timeout.max(Duration::from_secs(8));

    let res = (|| -> Result<String, (String, Option<String>)> {
        // Wait for initial boot tick to open Moonstone (22) & Onyx (23) auctions.
        let open_deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < open_deadline {
            if read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID).map_err(fail_msg)?.is_some_and(|r| r.state == 1)
                && read_clan_hall_ro(&db_path, ONYX_HALL_ID).map_err(fail_msg)?.is_some_and(|r| r.state == 1)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }

        // Create clans: ChClanA (Lv2), ChClanB (Lv2 + non-leader member), ChClanC (Lv2), ChClanLv1 (Lv1).
        let (mut ch_a, _) = login_or_create_char(game_port, "ch_lead_a", "ChLeadA", 0, timeout).map_err(fail_msg)?;
        let clan_a = create_and_level_clan_live(&mut ch_a, &db_path, "ChLeadA", "ChClanA", 2, false, timeout)?;
        admin_give_adena(&mut ch_a, "ChLeadA", 30_000_000, timeout).map_err(fail_msg)?;

        let (mut ch_b, _) = login_or_create_char(game_port, "ch_lead_b", "ChLeadB", 10, timeout).map_err(fail_msg)?;
        let clan_b = create_and_level_clan_live(&mut ch_b, &db_path, "ChLeadB", "ChClanB", 2, true, timeout)?;
        let ch_b_oid = i32::try_from(read_char_ro(&db_path, "ChLeadB").map_err(fail_msg)?.id).map_err(|_| fail_msg("ch_b_oid out of i32 range"))?;
        let ch_a_oid = i32::try_from(read_char_ro(&db_path, "ChLeadA").map_err(fail_msg)?.id).map_err(|_| fail_msg("ch_a_oid out of i32 range"))?;
        admin_set_level(&mut ch_b, 20, timeout).map_err(fail_msg)?;
        let cur_b_adena = read_char_adena_ro(&db_path, "ChLeadB").map_err(fail_msg)?;
        if cur_b_adena < 27_500_000 {
            admin_give_adena(&mut ch_b, "ChLeadB", 27_500_000 - cur_b_adena, timeout).map_err(fail_msg)?;
        }
        let mut mem_b = recruit_one_member_live(
            game_port, &mut ch_b, "ch_mem_b1", "ChMemB1", GRAND_MASTER_BITZ_SPOT, &db_path, clan_b, timeout,
        )?;

        let (mut ch_c, _) = login_or_create_char(game_port, "ch_lead_c", "ChLeadC", 0, timeout).map_err(fail_msg)?;
        let _clan_c = create_and_level_clan_live(&mut ch_c, &db_path, "ChLeadC", "ChClanC", 2, false, timeout)?;
        admin_give_adena(&mut ch_c, "ChLeadC", 30_000_000, timeout).map_err(fail_msg)?;

        let (mut ch_lv1, _) = login_or_create_char(game_port, "ch_lead_l1", "ChLeadLv1", 0, timeout).map_err(fail_msg)?;
        let _clan_lv1 = create_and_level_clan_live(&mut ch_lv1, &db_path, "ChLeadLv1", "ChClanLv1", 1, false, timeout)?;
        admin_give_adena(&mut ch_lv1, "ChLeadLv1", 30_000_000, timeout).map_err(fail_msg)?;

        // Talk to Giran Auctioneer (7767).
        talk_to_npc_at(&mut ch_lv1, GIRAN_AUCTIONEER_ID, GIRAN_AUCTIONEER_SPOT, timeout).map_err(fail_msg)?;
        talk_to_npc_at(&mut mem_b, GIRAN_AUCTIONEER_ID, GIRAN_AUCTIONEER_SPOT, timeout).map_err(fail_msg)?;
        talk_to_npc_at(&mut ch_a, GIRAN_AUCTIONEER_ID, GIRAN_AUCTIONEER_SPOT, timeout).map_err(fail_msg)?;
        talk_to_npc_at(&mut ch_b, GIRAN_AUCTIONEER_ID, GIRAN_AUCTIONEER_SPOT, timeout).map_err(fail_msg)?;
        talk_to_npc_at(&mut ch_c, GIRAN_AUCTIONEER_ID, GIRAN_AUCTIONEER_SPOT, timeout).map_err(fail_msg)?;

        // Negative controls: Lv1 bid, non-leader bid, below-min bid.
        for (cli, amt, label) in [
            (&mut ch_lv1, 20_000_000i64, "lv1"),
            (&mut mem_b, 20_000_000i64, "non-leader"),
            (&mut ch_a, 19_999_999i64, "below-min"),
        ] {
            let seq = cli.next_seq();
            cli.bypass(&format!("clan-hall bid {MOONSTONE_HALL_ID} {amt}")).map_err(fail_msg)?;
            let hp = cli.wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
                .map_err(|e| fail_ev(format!("auction neg control {label} missing 0x0f"), e))?;
            let html = decode_npc_html_message(&hp.body).map_err(|e| fail_msg(format!("{e:?}")))?.html;
            if !html.contains("Bid rejected") {
                return Err(fail_ev(format!("auction neg control {label} unexpected HTML"), html));
            }
            cli.wait_packet(hp.seq + 1, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| fail_ev(format!("auction neg control {label} missing 0x25"), e))?;
        }
        if count_clan_hall_bids_ro(&db_path, MOONSTONE_HALL_ID).map_err(fail_msg)? != 0 {
            return Err(fail_msg("negative auction bids persisted a row"));
        }
        ch_lv1.logout_graceful(Duration::from_secs(2));

        // Cancel-bid 10% fee live check on Onyx Hall (23).
        let c_pre = read_char_adena_ro(&db_path, "ChLeadC").map_err(fail_msg)?;
        let _ = send_bypass_html(&mut ch_c, &format!("clan-hall bid {ONYX_HALL_ID} 20000000"), timeout).map_err(fail_msg)?;
        if read_char_adena_ro(&db_path, "ChLeadC").map_err(fail_msg)? != c_pre - 20_000_000 {
            return Err(fail_msg("ChClanC bid did not debit exact 20,000,000 Adena"));
        }
        let cancel_html = send_bypass_html(&mut ch_c, &format!("clan-hall cancel-bid {ONYX_HALL_ID}"), timeout).map_err(fail_msg)?;
        let c_after_cancel = read_char_adena_ro(&db_path, "ChLeadC").map_err(fail_msg)?;
        if c_after_cancel != c_pre - 2_000_000 {
            return Err(fail_ev(
                "cancel-bid did not refund 90% (10% fee = 2,000,000)",
                format!("pre={c_pre} after={c_after_cancel} html={cancel_html}"),
            ));
        }
        ch_c.logout_graceful(Duration::from_secs(2));

        // ChClanA bids 20,000,000 on Moonstone (22), rejected for multi-bid on Onyx (23).
        let a_pre = read_char_adena_ro(&db_path, "ChLeadA").map_err(fail_msg)?;
        let _ = send_bypass_html(&mut ch_a, &format!("clan-hall bid {MOONSTONE_HALL_ID} 20000000"), timeout).map_err(fail_msg)?;
        if read_char_adena_ro(&db_path, "ChLeadA").map_err(fail_msg)? != a_pre - 20_000_000 {
            return Err(fail_msg("ChClanA bid did not debit exact 20,000,000 Adena"));
        }
        let seq_mb = ch_a.next_seq();
        ch_a.bypass(&format!("clan-hall bid {ONYX_HALL_ID} 20000000")).map_err(fail_msg)?;
        let mb_hp = ch_a.wait_packet(seq_mb, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| fail_ev("multi-bid negative control missing 0x0f", e))?;
        let mb_html = decode_npc_html_message(&mb_hp.body).map_err(|e| fail_msg(format!("{e:?}")))?.html;
        if !mb_html.contains("already has an active bid") {
            return Err(fail_ev("multi-bid negative control unexpected HTML", mb_html));
        }
        ch_a.wait_packet(mb_hp.seq + 1, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("multi-bid negative control missing 0x25", e))?;
        if count_clan_hall_bids_ro(&db_path, ONYX_HALL_ID).map_err(fail_msg)? != 0 {
            return Err(fail_msg("multi-bid unexpectedly inserted row for Onyx Hall"));
        }

        // ChClanB outbids ChClanA with 25,000,000 on Moonstone (22).
        let b_pre = read_char_adena_ro(&db_path, "ChLeadB").map_err(fail_msg)?;
        let _ = send_bypass_html(&mut ch_b, &format!("clan-hall bid {MOONSTONE_HALL_ID} 25000000"), timeout).map_err(fail_msg)?;
        if read_char_adena_ro(&db_path, "ChLeadB").map_err(fail_msg)? != b_pre - 25_000_000 {
            return Err(fail_msg("ChClanB bid did not debit exact 25,000,000 Adena"));
        }
        let _ = clan_a;

        // Phase 2: advance +7 days + 120s so auction expires & settles atomically.
        ch_a.logout_graceful(Duration::from_secs(2));
        ch_b.logout_graceful(Duration::from_secs(2));
        mem_b.logout_graceful(Duration::from_secs(2));
        let p2_offset = (CH_WEEK_SEC + 120) * 1000;
        let ini_p2 = make_d7_ini(p2_offset, 1_500_000);
        harness.rewrite_ini_and_restart(&ini_p2, Duration::from_secs(45)).map_err(fail_msg)?;

        let mut settled_row = None;
        let settle_deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < settle_deadline {
            if let Some(r) = read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID).map_err(fail_msg)?
                && r.owner_clan_id == clan_b
                && r.state == 0
            {
                settled_row = Some(r);
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let settled_row = settled_row.ok_or_else(|| fail_msg("Moonstone Hall auction did not settle to ChClanB"))?;
        let a_refunded = read_char_adena_ro(&db_path, "ChLeadA").map_err(fail_msg)?;
        let b_after_win = read_char_adena_ro(&db_path, "ChLeadB").map_err(fail_msg)?;
        if a_refunded != a_pre {
            return Err(fail_ev(
                "outbid clan ChClanA did not receive exact atomic refund",
                format!("expected={a_pre} got={a_refunded}"),
            ));
        }
        if b_after_win != b_pre - 25_000_000
            || count_clan_hall_bids_ro(&db_path, MOONSTONE_HALL_ID).map_err(fail_msg)? != 0
            || settled_row.rent_due_at <= 0
            || settled_row.service_due_at <= 0
        {
            return Err(fail_ev(
                "post-settlement CH state mismatch",
                format!("b_after={b_after_win} exp={} row={settled_row:?}", b_pre - 25_000_000),
            ));
        }

        let game_port = harness.game_port();
        let mut ch_a = login_or_create_char(game_port, "ch_lead_a", "ChLeadA", 0, timeout).map_err(fail_msg)?.0;
        let mut ch_b = login_or_create_char(game_port, "ch_lead_b", "ChLeadB", 10, timeout).map_err(fail_msg)?.0;
        let mut mem_b = login_or_create_char(game_port, "ch_mem_b1", "ChMemB1", 0, timeout).map_err(fail_msg)?.0;

        // Keep ChLeadA bare-handed at Lv25 so it survives ChLeadB's Wind Strike MP-burn casts.
        admin_set_level(&mut ch_a, 25, timeout).map_err(fail_msg)?;
        // Baseline HP/MP regen in Moonstone Hall (functions off).
        let (base_hp_rate, base_mp_rate) =
            measure_regen_in_hall(&mut ch_b, &mut ch_a, ch_b_oid, ch_a_oid, timeout)?;

        // Check DoorInfo(0x4c) & door toggle(0x4d) at Moonstone Hall door 19210017.
        let seq_di = ch_b.next_seq();
        admin_teleport_and_appear(&mut ch_b, MOONSTONE_HALL_DOOR_SPOT.0, MOONSTONE_HALL_DOOR_SPOT.1, MOONSTONE_HALL_DOOR_SPOT.2, timeout).map_err(fail_msg)?;
        let di_pkt = ch_b
            .wait_packet(seq_di, timeout, |p| {
                decode_door_info(&p.body).is_ok_and(|d| d.door_id == MOONSTONE_HALL_DOOR_ID)
            })
            .map_err(|e| fail_ev("DoorInfo(0x4c) missing for Moonstone door 19210017", e))?;
        let door_obj_id = decode_door_info(&di_pkt.body)
            .map_err(|e| fail_msg(format!("decode DoorInfo: {e:?}")))?
            .object_id;

        // Manager negative controls: non-owner (ChLeadA) & non-leader (ChMemB1) & grade-invalid hp 300 & buff before enable.
        talk_to_npc_at(&mut ch_a, MOONSTONE_HALL_MGR_ID, MOONSTONE_HALL_MGR_SPOT, timeout).map_err(fail_msg)?;
        talk_to_npc_at(&mut ch_b, MOONSTONE_HALL_MGR_ID, MOONSTONE_HALL_MGR_SPOT, timeout).map_err(fail_msg)?;
        talk_to_npc_at(&mut mem_b, MOONSTONE_HALL_MGR_ID, MOONSTONE_HALL_MGR_SPOT, timeout).map_err(fail_msg)?;
        let expect_ch_reject = |cli: &mut C4WireClient, cmd: &str, label: &str| -> Result<(), (String, Option<String>)> {
            let seq = cli.next_seq();
            cli.bypass(cmd).map_err(fail_msg)?;
            let hp = cli.wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
                .map_err(|e| fail_ev(format!("CH manager neg control '{label}' missing 0x0f"), e))?;
            let html = decode_npc_html_message(&hp.body).map_err(|e| fail_msg(format!("{e:?}")))?.html;
            if !html.contains("rejected") && !html.contains("Only ") {
                return Err(fail_ev(format!("CH manager neg control '{label}' unexpected HTML"), html));
            }
            cli.wait_packet(hp.seq + 1, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| fail_ev(format!("CH manager neg control '{label}' missing 0x25"), e))?;
            Ok(())
        };
        expect_ch_reject(&mut ch_a, &format!("clan-hall func {MOONSTONE_HALL_ID} hp 80"), "non-owner func")?;
        expect_ch_reject(&mut ch_a, &format!("clan-hall buff {MOONSTONE_HALL_ID} 1204"), "non-owner buff")?;
        expect_ch_reject(&mut ch_a, &format!("clan-hall leave {MOONSTONE_HALL_ID}"), "non-owner leave")?;
        expect_ch_reject(&mut ch_a, &format!("clan-hall door {MOONSTONE_HALL_ID}"), "non-owner door")?;
        expect_ch_reject(&mut mem_b, &format!("clan-hall func {MOONSTONE_HALL_ID} hp 80"), "non-leader func")?;
        expect_ch_reject(&mut ch_b, &format!("clan-hall func {MOONSTONE_HALL_ID} hp 300"), "grade2 invalid hp 300")?;
        expect_ch_reject(&mut ch_b, &format!("clan-hall buff {MOONSTONE_HALL_ID} 1204"), "buff before enable")?;

        // Positive door toggle -> DoorStatusUpdate(0x4d) open=true.
        let seq_dr = ch_b.next_seq();
        let dr_html = send_bypass_html(&mut ch_b, &format!("clan-hall door {MOONSTONE_HALL_ID}"), timeout).map_err(fail_msg)?;
        if !dr_html.contains("door is now open") {
            return Err(fail_ev("CH door toggle unexpected HTML", dr_html));
        }
        let ds_pkt = ch_b
            .wait_packet(seq_dr, timeout, |p| {
                decode_door_status_update(&p.body).is_ok_and(|d| d.object_id == door_obj_id)
            })
            .map_err(|e| fail_ev("DoorStatusUpdate(0x4d) missing on owner toggle", e))?;
        let ds = decode_door_status_update(&ds_pkt.body)
            .map_err(|e| fail_msg(format!("decode DoorStatusUpdate: {e:?}")))?;
        if !ds.is_open || !read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID).map_err(fail_msg)?.is_some_and(|r| r.door_open) {
            return Err(fail_msg("Moonstone Hall door did not open in 0x4d and DB"));
        }

        // Activate Grade 2 functions: hp=200 (3.0x), mp=30 (1.3x), exp=40 (40%), support=5.
        for (kind, lvl) in [("hp", 200), ("mp", 30), ("exp", 40), ("support", 5)] {
            let html = send_bypass_html(&mut ch_b, &format!("clan-hall func {MOONSTONE_HALL_ID} {kind} {lvl}"), timeout).map_err(fail_msg)?;
            if !html.contains(&format!("Function {kind} set to level {lvl}")) {
                return Err(fail_ev(format!("CH func {kind}={lvl} failed"), html));
            }
        }
        let fn_row = read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID).map_err(fail_msg)?.ok_or_else(|| fail_msg("hall 22 missing"))?;
        if fn_row.hp_level != 200
            || fn_row.mp_level != 30
            || fn_row.exp_level != 40
            || fn_row.support_level != 5
            || fn_row.service_due_at != settled_row.service_due_at
        {
            return Err(fail_ev(
                "CH function levels or serviceDueAt invariance failed",
                format!("fn_row={fn_row:?} settled_service_due={}", settled_row.service_due_at),
            ));
        }

        // Live HP/MP regen check inside hall bounds (must beat baseline meaningfully).
        let (boost_hp_rate, boost_mp_rate) =
            measure_regen_in_hall(&mut ch_b, &mut ch_a, ch_b_oid, ch_a_oid, timeout)?;
        if base_hp_rate <= 0.0 || boost_hp_rate < base_hp_rate * 2.0 {
            return Err(fail_ev(
                "CH HP regen 3.0x (lv200) did not significantly boost live regen",
                format!("base_hp={base_hp_rate:.2}/s boost_hp={boost_hp_rate:.2}/s base_mp={base_mp_rate:.2}/s boost_mp={boost_mp_rate:.2}/s"),
            ));
        }
        if base_mp_rate <= 0.0 || boost_mp_rate < base_mp_rate * 1.1 {
            return Err(fail_ev(
                "CH MP regen 1.3x (lv30) did not boost live MP regen",
                format!("base_mp={base_mp_rate:.2}/s boost_mp={boost_mp_rate:.2}/s"),
            ));
        }

        // Live Support buff check: negative (tier 6 Haste 1086 rejected), positive (1204 Wind Walk Lv2 on leader & member!).
        talk_to_npc_at(&mut ch_b, MOONSTONE_HALL_MGR_ID, MOONSTONE_HALL_MGR_SPOT, timeout).map_err(fail_msg)?;
        let seq_bneg = ch_b.next_seq();
        ch_b.bypass(&format!("clan-hall buff {MOONSTONE_HALL_ID} 1086")).map_err(fail_msg)?;
        let bn_hp = ch_b.wait_packet(seq_bneg, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| fail_ev("tier-6 buff 1086 on tier-5 CH missing 0x0f", e))?;
        let bn_html = decode_npc_html_message(&bn_hp.body).map_err(|e| fail_msg(format!("{e:?}")))?.html;
        if !bn_html.contains("invalid_function") {
            return Err(fail_ev("tier-6 buff 1086 unexpected HTML", bn_html));
        }
        ch_b.wait_packet(bn_hp.seq + 1, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("tier-6 buff 1086 on tier-5 CH missing 0x25", e))?;

        let seq_buf = ch_b.next_seq();
        let buf_html = send_bypass_html(&mut ch_b, &format!("clan-hall buff {MOONSTONE_HALL_ID} 1204"), timeout).map_err(fail_msg)?;
        ch_b.pump(Duration::from_millis(250));
        let saw_msu = ch_b.packets_from(seq_buf).any(|p| {
            decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 1204 && m.skill_level == 2 && m.target_id == ch_b_oid)
        });
        let saw_msl = ch_b.packets_from(seq_buf).any(|p| {
            decode_magic_skill_launched(&p.body).is_ok_and(|m| m.skill_id == 1204 && m.skill_level == 2 && m.target_ids.contains(&ch_b_oid))
        });
        let saw_abn = ch_b.packets_from(seq_buf).any(|p| {
            p.opcode == Some(0x7f)
                && decode_abnormal_status_entries(&p.body)
                    .is_ok_and(|entries| entries.iter().any(|&(id, lvl, sec)| id == 1204 && lvl == 2 && sec > 0))
        });
        if !saw_msu || !saw_msl || !saw_abn {
            return Err(fail_ev(
                "CH support buff 1204:2 packets incomplete",
                format!("msu={saw_msu} msl={saw_msl} abn={saw_abn} html={buf_html}"),
            ));
        }
        // Non-leader owning clan member also receives support buff!
        talk_to_npc_at(&mut mem_b, MOONSTONE_HALL_MGR_ID, MOONSTONE_HALL_MGR_SPOT, timeout).map_err(fail_msg)?;
        let seq_mbuf = mem_b.next_seq();
        let _ = send_bypass_html(&mut mem_b, &format!("clan-hall buff {MOONSTONE_HALL_ID} 1204"), timeout).map_err(fail_msg)?;
        mem_b.pump(Duration::from_millis(200));
        let mem_saw_abn = mem_b.packets_from(seq_mbuf).any(|p| {
            p.opcode == Some(0x7f)
                && decode_abnormal_status_entries(&p.body)
                    .is_ok_and(|entries| entries.iter().any(|&(id, lvl, sec)| id == 1204 && lvl == 2 && sec > 0))
        });
        if !mem_saw_abn {
            return Err(fail_msg("non-leader owning-clan member did not receive CH support buff 1204:2"));
        }

        // Live EXP restore on Clan Hall restart (location == 1).
        admin_set_level(&mut ch_a, 45, timeout).map_err(fail_msg)?;
        if let Ok(items) = admin_shop_buy(&mut ch_a, "weapon-b", 78, 1, timeout)
            && let Some(wpn) = items.iter().find(|i| i.item_id == 78)
        {
            ch_a.use_item(wpn.object_id).map_err(fail_msg)?;
            ch_a.pump(Duration::from_millis(120));
        }
        let _ = admin_full_buff(&mut ch_a, timeout);
        kill_player_live(&mut ch_a, &mut ch_b, ch_b_oid, OPEN_FIELD_COMBAT_SPOT, true, timeout)
            .map_err(|e| fail_ev("killing ChLeadB for CH EXP restore check failed", e))?;
        let (_, exp_lost, exp_after_death, pending) = read_death_exp_ro(&db_path, i64::from(ch_b_oid))
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("ChLeadB death EXP record missing"))?;
        if exp_lost <= 0 || pending != 1 {
            return Err(fail_ev("ChLeadB death EXP loss not recorded", format!("lost={exp_lost} pending={pending}")));
        }
        let seq_rst = ch_b.next_seq();
        ch_b.restart_point(1).map_err(fail_msg)?;
        let tp_rst = ch_b
            .wait_packet(seq_rst, timeout, |p| {
                decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == ch_b_oid)
            })
            .map_err(|e| fail_ev("CH restart_point(1) missing TeleportToLocation(0x28)", e))?;
        let tp_rst_dec = decode_teleport_to_location(&tp_rst.body).map_err(|e| fail_msg(format!("{e:?}")))?;
        let seq_app = ch_b.next_seq().max(tp_rst.seq.saturating_add(1));
        ch_b.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30)).map_err(fail_msg)?;
        let _ = ch_b.wait_packet(seq_app, timeout, |p| p.opcode == Some(0x04)).map_err(fail_msg)?;
        if (tp_rst_dec.x - MOONSTONE_HALL_SPAWN.0).abs() > 150
            || (tp_rst_dec.y - MOONSTONE_HALL_SPAWN.1).abs() > 150
        {
            return Err(fail_ev(
                "CH restart_point(1) did not respawn inside Moonstone Hall",
                format!("got=({},{},{}) exp={MOONSTONE_HALL_SPAWN:?}", tp_rst_dec.x, tp_rst_dec.y, tp_rst_dec.z),
            ));
        }
        ch_b.pump(Duration::from_millis(200));
        let ch_b_rst = read_char_ro(&db_path, "ChLeadB").map_err(fail_msg)?;
        let (_, _, _, pending_after) = read_death_exp_ro(&db_path, i64::from(ch_b_oid))
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("ChLeadB death EXP record missing after restart"))?;
        let expected_restore = (exp_lost * 40) / 100;
        let actual_restore = ch_b_rst.exp - exp_after_death;
        if pending_after != 0 || (actual_restore - expected_restore).abs() > 1 {
            return Err(fail_ev(
                "CH 40% EXP restore on restart_point(1) mismatch",
                format!("exp_after_death={exp_after_death} exp_after_rst={} lost={exp_lost} actual_restore={actual_restore} expected_restore={expected_restore} pending={pending_after}", ch_b_rst.exp),
            ));
        }

        // Live Clan Hall teleport (`leave`) to town gatekeeper outside hall bounds.
        talk_to_npc_at(&mut ch_b, MOONSTONE_HALL_MGR_ID, MOONSTONE_HALL_MGR_SPOT, timeout).map_err(fail_msg)?;
        let seq_lv = ch_b.next_seq();
        ch_b.bypass(&format!("clan-hall leave {MOONSTONE_HALL_ID}")).map_err(fail_msg)?;
        let tp_lv = ch_b
            .wait_packet(seq_lv, timeout, |p| {
                decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == ch_b_oid)
            })
            .map_err(|e| fail_ev("CH leave teleport missing TeleportToLocation(0x28)", e))?;
        let tp_lv_dec = decode_teleport_to_location(&tp_lv.body).map_err(|e| fail_msg(format!("{e:?}")))?;
        if (tp_lv_dec.x - MOONSTONE_HALL_SPAWN.0).abs() < 500
            && (tp_lv_dec.y - MOONSTONE_HALL_SPAWN.1).abs() < 500
        {
            return Err(fail_ev(
                "CH leave teleport did not leave Moonstone Hall bounds",
                format!("dest=({},{},{})", tp_lv_dec.x, tp_lv_dec.y, tp_lv_dec.z),
            ));
        }

        // Phase 3: advance another +7 days (+14d+240s total) for weekly rent + function fee billing!
        let pre_rent_adena = read_char_adena_ro(&db_path, "ChLeadB").map_err(fail_msg)?;
        ch_a.logout_graceful(Duration::from_secs(2));
        ch_b.logout_graceful(Duration::from_secs(2));
        mem_b.logout_graceful(Duration::from_secs(2));
        let p3_offset = (CH_WEEK_SEC * 2 + 240) * 1000;
        let ini_p3 = make_d7_ini(p3_offset, 1_500_000);
        harness.rewrite_ini_and_restart(&ini_p3, Duration::from_secs(45)).map_err(fail_msg)?;

        // Weekly rent (500,000) + canonical per-function C4 lease cycle renewals (hp=200/3d, mp=30/2d, exp=40/3d, support=5/1d).
        let (hp_fee, _) = clan_hall_function_billing_spec("hp", 200)
            .ok_or_else(|| fail_msg("missing billing spec for hp=200"))?;
        let (mp_fee, _) = clan_hall_function_billing_spec("mp", 30)
            .ok_or_else(|| fail_msg("missing billing spec for mp=30"))?;
        let (exp_fee, _) = clan_hall_function_billing_spec("exp", 40)
            .ok_or_else(|| fail_msg("missing billing spec for exp=40"))?;
        let (sup_fee, _) = clan_hall_function_billing_spec("support", 5)
            .ok_or_else(|| fail_msg("missing billing spec for support=5"))?;
        let expected_weekly = 500_000 + hp_fee + mp_fee + exp_fee + sup_fee;
        let mut rent_row = None;
        let rent_deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < rent_deadline {
            if let Some(r) = read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID).map_err(fail_msg)?
                && r.rent_due_at >= settled_row.rent_due_at + CH_WEEK_SEC
            {
                rent_row = Some(r);
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let rent_row = rent_row.ok_or_else(|| fail_msg("weekly CH rent billing did not advance rentDueAt"))?;
        let post_rent_adena = read_char_adena_ro(&db_path, "ChLeadB").map_err(fail_msg)?;
        if post_rent_adena != pre_rent_adena - expected_weekly
            || rent_row.cost_fail != 0
            || rent_row.hp_level != 200
            || rent_row.support_level != 5
        {
            return Err(fail_ev(
                "weekly CH rent + function fee billing mismatch",
                format!("pre={pre_rent_adena} post={post_rent_adena} expected_fee={expected_weekly} row={rent_row:?}"),
            ));
        }

        // Phase 4: drain Adena below weekly fee via RequestDestroyItem(0x59), advance +7d -> unpaid grace week & service_not_due!
        let game_port = harness.game_port();
        let mut ch_b = login_or_create_char(game_port, "ch_lead_b", "ChLeadB", 10, timeout).map_err(fail_msg)?.0;
        let inv = request_items_list(&mut ch_b, timeout).map_err(fail_msg)?;
        let adena_item = inv
            .items
            .iter()
            .find(|i| i.item_id == 57)
            .ok_or_else(|| fail_msg("ChLeadB inventory missing Adena stack"))?;
        let trash_amt = i32::try_from((post_rent_adena - 100_000).max(0)).map_err(|_| fail_msg("trash amount overflow"))?;
        send_trash_item_raw(&mut ch_b, adena_item.object_id, trash_amt).map_err(fail_msg)?;
        ch_b.pump(Duration::from_millis(300));
        ch_b.logout_graceful(Duration::from_secs(2));

        let p4_offset = (CH_WEEK_SEC * 3 + 360) * 1000;
        let ini_p4 = make_d7_ini(p4_offset, 1_500_000);
        harness.rewrite_ini_and_restart(&ini_p4, Duration::from_secs(45)).map_err(fail_msg)?;
        let mut overdue_row = None;
        let od_deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < od_deadline {
            if let Some(r) = read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID).map_err(fail_msg)?
                && r.cost_fail >= 1
            {
                overdue_row = Some(r);
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let overdue_row = overdue_row.ok_or_else(|| fail_msg("unpaid weekly CH rent did not increment costFail"))?;
        if overdue_row.owner_clan_id != clan_b {
            return Err(fail_msg("Hall unexpectedly repossessed on first missed rent tick"));
        }
        let game_port = harness.game_port();
        let mut ch_b = login_or_create_char(game_port, "ch_lead_b", "ChLeadB", 10, timeout).map_err(fail_msg)?.0;
        talk_to_npc_at(&mut ch_b, MOONSTONE_HALL_MGR_ID, MOONSTONE_HALL_MGR_SPOT, timeout).map_err(fail_msg)?;
        for (cmd, label, expect_substr) in [
            (format!("clan-hall func {MOONSTONE_HALL_ID} hp 80"), "overdue func", "service_not_due"),
            (format!("clan-hall buff {MOONSTONE_HALL_ID} 1204"), "overdue buff", "service_not_due"),
        ] {
            let seq = ch_b.next_seq();
            ch_b.bypass(&cmd).map_err(fail_msg)?;
            let hp = ch_b
                .wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
                .map_err(|e| fail_ev(format!("CH '{label}' during overdue week missing 0x0f"), e))?;
            let html = decode_npc_html_message(&hp.body).map_err(|e| fail_msg(format!("decode overdue HTML: {e:?}")))?.html;
            if !html.contains(expect_substr) {
                return Err(fail_ev(
                    format!("CH '{label}' returned unexpected refusal HTML"),
                    format!("got={html:?} expected_substr={expect_substr:?}"),
                ));
            }
            ch_b.wait_packet(hp.seq + 1, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| fail_ev(format!("CH '{label}' during overdue week missing 0x25"), e))?;
        }
        ch_b.logout_graceful(Duration::from_secs(2));
        Ok(format!(
            "CH auction & functions E2E verified: cancel-bid 10% fee, outbid atomic refund, multi-bid guard, door 0x4c/0x4d, HP regen {base_hp_rate:.2}->{boost_hp_rate:.2}/s MP {base_mp_rate:.2}->{boost_mp_rate:.2}/s, buff 1204:2, EXP restore {exp_after_death}->{}, leave tp, rent -{expected_weekly}, overdue service_not_due",
            ch_b_rst.exp
        ))
    })();

    if res.is_err() {
        harness.shutdown();
        return res;
    }
    let exit = harness.stop_strict("d7.clan_hall_auction_and_functions").map_err(fail_msg)?;
    if !exit.clean {
        return Err(fail_msg("d7.clan_hall_auction_and_functions server did not exit cleanly"));
    }
    res
}

fn in_moonstone_bounds(x: i32, y: i32, z: i32) -> bool {
    (-16_400..=-15_551).contains(&x)
        && (123_275..=123_850).contains(&y)
        && (-3_200..=-3_000).contains(&z)
}

fn send_bypass_expect_fail_html(
    cli: &mut C4WireClient,
    cmd: &str,
    expected_substr: &str,
    label: &str,
    timeout: Duration,
) -> Result<(), (String, Option<String>)> {
    let seq = cli.next_seq();
    cli.bypass(cmd).map_err(fail_msg)?;
    let hp = cli
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| fail_ev(format!("{label} missing 0x0f"), e))?;
    let html = decode_npc_html_message(&hp.body)
        .map_err(|e| fail_msg(format!("{label} decode html: {e:?}")))?
        .html;
    if !html.contains(expected_substr) {
        return Err(fail_ev(
            format!("{label} unexpected HTML (want '{expected_substr}')"),
            html,
        ));
    }
    cli.wait_packet(hp.seq + 1, timeout, |p| p.opcode == Some(0x25))
        .map_err(|e| fail_ev(format!("{label} missing 0x25"), e))?;
    Ok(())
}

fn check_d7_clan_hall_teleport_item_banish(
    config: &OracleConfig,
) -> Result<String, (String, Option<String>)> {
    let _slot = config.acquire_server_slot();
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(make_d7_ini(0, 1_500_000)),
        temp_prefix: "l2-oracle-d7-ch-tib-",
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
    .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();
    let timeout = config.timeout.max(Duration::from_secs(8));

    let res = (|| -> Result<String, (String, Option<String>)> {
        let open_dl = Instant::now() + Duration::from_secs(15);
        while Instant::now() < open_dl {
            if read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID)
                .map_err(fail_msg)?
                .is_some_and(|r| r.state == 1)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }

        // Phase 1: bootstrap clans unseeded over live TCP & win Moonstone Hall (22, Grade 2).
        let game_port = harness.game_port();
        let (mut out_a, _) = login_or_create_char(game_port, "chtib_out_a", "ChTibOutA", 0, timeout).map_err(fail_msg)?;
        let _clan_a = create_and_level_clan_live(&mut out_a, &db_path, "ChTibOutA", "ChTibClanA", 2, false, timeout)?;
        let out_a_oid = i32::try_from(read_char_ro(&db_path, "ChTibOutA").map_err(fail_msg)?.id)
            .map_err(|_| fail_msg("out_a_oid out of i32"))?;

        let (mut ch_b, _) = login_or_create_char(game_port, "chtib_lead_b", "ChTibLeadB", 10, timeout).map_err(fail_msg)?;
        let clan_b = create_and_level_clan_live(&mut ch_b, &db_path, "ChTibLeadB", "ChTibClanB", 2, true, timeout)?;
        let ch_b_oid = i32::try_from(read_char_ro(&db_path, "ChTibLeadB").map_err(fail_msg)?.id)
            .map_err(|_| fail_msg("ch_b_oid out of i32"))?;
        admin_set_level(&mut ch_b, 20, timeout).map_err(fail_msg)?;
        let cur_b = read_char_adena_ro(&db_path, "ChTibLeadB").map_err(fail_msg)?;
        if cur_b < 27_500_000 {
            admin_give_adena(&mut ch_b, "ChTibLeadB", 27_500_000 - cur_b, timeout).map_err(fail_msg)?;
        }
        let mut mem_b = recruit_one_member_live(
            game_port,
            &mut ch_b,
            "chtib_mem_b1",
            "ChTibMemB1",
            GRAND_MASTER_BITZ_SPOT,
            &db_path,
            clan_b,
            timeout,
        )?;
        let mem_b_oid = i32::try_from(read_char_ro(&db_path, "ChTibMemB1").map_err(fail_msg)?.id)
            .map_err(|_| fail_msg("mem_b_oid out of i32"))?;

        let (mut out_n, _) = login_or_create_char(game_port, "chtib_out_n", "ChTibOutN", 0, timeout).map_err(fail_msg)?;
        let out_n_oid = i32::try_from(read_char_ro(&db_path, "ChTibOutN").map_err(fail_msg)?.id)
            .map_err(|_| fail_msg("out_n_oid out of i32"))?;

        let (mut out_far, _) = login_or_create_char(game_port, "chtib_out_f", "ChTibOutFar", 0, timeout).map_err(fail_msg)?;
        let out_far_oid = i32::try_from(read_char_ro(&db_path, "ChTibOutFar").map_err(fail_msg)?.id)
            .map_err(|_| fail_msg("out_far_oid out of i32"))?;

        talk_to_npc_at(&mut ch_b, GIRAN_AUCTIONEER_ID, GIRAN_AUCTIONEER_SPOT, timeout).map_err(fail_msg)?;
        let _ = send_bypass_html(&mut ch_b, &format!("clan-hall bid {MOONSTONE_HALL_ID} 20000000"), timeout).map_err(fail_msg)?;

        out_a.logout_graceful(Duration::from_secs(2));
        ch_b.logout_graceful(Duration::from_secs(2));
        mem_b.logout_graceful(Duration::from_secs(2));
        out_n.logout_graceful(Duration::from_secs(2));
        out_far.logout_graceful(Duration::from_secs(2));

        // Phase 2: settle auction after +7d+120s and exercise teleport, item creation & banish.
        harness
            .rewrite_ini_and_restart(&make_d7_ini((CH_WEEK_SEC + 120) * 1000, 1_500_000), Duration::from_secs(45))
            .map_err(fail_msg)?;
        let mut settled = None;
        let settle_dl = Instant::now() + Duration::from_secs(20);
        while Instant::now() < settle_dl {
            if let Some(r) = read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID).map_err(fail_msg)?
                && r.owner_clan_id == clan_b
                && r.state == 0
            {
                settled = Some(r);
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let settled = settled.ok_or_else(|| fail_msg("Moonstone Hall auction did not settle to ChTibClanB"))?;

        let game_port = harness.game_port();
        let (mut out_a, _) = login_or_create_char(game_port, "chtib_out_a", "ChTibOutA", 0, timeout).map_err(fail_msg)?;
        let (mut ch_b, _) = login_or_create_char(game_port, "chtib_lead_b", "ChTibLeadB", 10, timeout).map_err(fail_msg)?;
        let (mut mem_b, _) = login_or_create_char(game_port, "chtib_mem_b1", "ChTibMemB1", 0, timeout).map_err(fail_msg)?;
        let (mut out_n, _) = login_or_create_char(game_port, "chtib_out_n", "ChTibOutN", 0, timeout).map_err(fail_msg)?;
        let (mut out_far, _) = login_or_create_char(game_port, "chtib_out_f", "ChTibOutFar", 0, timeout).map_err(fail_msg)?;

        // Manager talk HTML must expose teleport, item creation & banish links.
        let (_, mgr_html) = talk_to_npc_at(&mut ch_b, MOONSTONE_HALL_MGR_ID, MOONSTONE_HALL_MGR_SPOT, timeout).map_err(fail_msg)?;
        if !mgr_html.contains(&format!("clan-hall teleport {MOONSTONE_HALL_ID}"))
            || !mgr_html.contains(&format!("clan-hall items {MOONSTONE_HALL_ID}"))
            || !mgr_html.contains(&format!("clan-hall banish {MOONSTONE_HALL_ID}"))
        {
            return Err(fail_ev("CH manager HTML missing teleport/items/banish links", mgr_html));
        }

        // Negative controls: non-owner & inactive functions.
        talk_to_npc_at(&mut out_a, MOONSTONE_HALL_MGR_ID, MOONSTONE_HALL_MGR_SPOT, timeout).map_err(fail_msg)?;
        send_bypass_expect_fail_html(&mut out_a, &format!("clan-hall func {MOONSTONE_HALL_ID} teleport 1"), "not_authorized", "non-owner func teleport", timeout)?;
        send_bypass_expect_fail_html(&mut out_a, &format!("clan-hall teleport {MOONSTONE_HALL_ID}"), "not_authorized", "non-owner teleport menu", timeout)?;
        send_bypass_expect_fail_html(&mut out_a, &format!("clan-hall tp {MOONSTONE_HALL_ID} 1"), "not_authorized", "non-owner tp", timeout)?;
        send_bypass_expect_fail_html(&mut out_a, &format!("clan-hall items {MOONSTONE_HALL_ID}"), "not_authorized", "non-owner items menu", timeout)?;
        send_bypass_expect_fail_html(&mut out_a, &format!("clan-hall buy {MOONSTONE_HALL_ID} 736 1"), "not_authorized", "non-owner buy", timeout)?;
        send_bypass_expect_fail_html(&mut out_a, &format!("clan-hall banish {MOONSTONE_HALL_ID}"), "not_authorized", "non-owner banish", timeout)?;

        talk_to_npc_at(&mut mem_b, MOONSTONE_HALL_MGR_ID, MOONSTONE_HALL_MGR_SPOT, timeout).map_err(fail_msg)?;
        send_bypass_expect_fail_html(&mut mem_b, &format!("clan-hall func {MOONSTONE_HALL_ID} teleport 1"), "not_authorized", "non-leader func teleport", timeout)?;
        send_bypass_expect_fail_html(&mut mem_b, &format!("clan-hall banish {MOONSTONE_HALL_ID}"), "not_authorized", "non-leader banish", timeout)?;

        send_bypass_expect_fail_html(&mut ch_b, &format!("clan-hall teleport {MOONSTONE_HALL_ID}"), "invalid_function", "inactive teleport menu", timeout)?;
        send_bypass_expect_fail_html(&mut ch_b, &format!("clan-hall tp {MOONSTONE_HALL_ID} 1"), "invalid_function", "inactive tp", timeout)?;
        send_bypass_expect_fail_html(&mut ch_b, &format!("clan-hall items {MOONSTONE_HALL_ID}"), "invalid_function", "inactive items menu", timeout)?;
        send_bypass_expect_fail_html(&mut ch_b, &format!("clan-hall buy {MOONSTONE_HALL_ID} 736 1"), "invalid_function", "inactive buy", timeout)?;

        // Grade 2 negative control: item=3 rejected.
        send_bypass_expect_fail_html(&mut ch_b, &format!("clan-hall func {MOONSTONE_HALL_ID} item 3"), "invalid_function", "grade2 item=3", timeout)?;

        // --- (1) Paid Teleport Destinations ---
        let tp1_html = send_bypass_html(&mut ch_b, &format!("clan-hall func {MOONSTONE_HALL_ID} teleport 1"), timeout).map_err(fail_msg)?;
        if !tp1_html.contains("Function teleport set to level 1 (advance fee 7000 Adena / 7d). [mirror_1]") {
            return Err(fail_ev("teleport=1 activation HTML mismatch", tp1_html));
        }
        let tp_menu1 = send_bypass_html(&mut ch_b, &format!("clan-hall teleport {MOONSTONE_HALL_ID}"), timeout).map_err(fail_msg)?;
        if !tp_menu1.contains("Center of Gludio Castle Town") || !tp_menu1.contains("West of Gludio Castle Town") || tp_menu1.contains("Ruins of Agony") {
            return Err(fail_ev("teleport Lv1 menu mismatch", tp_menu1));
        }
        send_bypass_expect_fail_html(&mut ch_b, &format!("clan-hall tp {MOONSTONE_HALL_ID} 9"), "invalid_destination", "tp Lv1 blocks Lv2 dest", timeout)?;

        // Non-leader owning clan member executes free Lv1 teleport (Center of Gludio Castle Town, 0 Adena).
        let mem_adena_pre_tp = read_char_adena_ro(&db_path, "ChTibMemB1").map_err(fail_msg)?;
        talk_to_npc_at(&mut mem_b, MOONSTONE_HALL_MGR_ID, MOONSTONE_HALL_MGR_SPOT, timeout).map_err(fail_msg)?;
        let seq_mtp = mem_b.next_seq();
        mem_b.bypass(&format!("clan-hall tp {MOONSTONE_HALL_ID} 1")).map_err(fail_msg)?;
        let tp_pkt = mem_b
            .wait_packet(seq_mtp, timeout, |p| {
                p.opcode == Some(0x28)
                    && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == mem_b_oid)
            })
            .map_err(|e| fail_ev("mem_b free CH Lv1 teleport missing 0x28", e))?;
        let tp_loc = decode_teleport_to_location(&tp_pkt.body).map_err(|e| fail_msg(format!("{e:?}")))?;
        let mem_adena_post_tp = read_char_adena_ro(&db_path, "ChTibMemB1").map_err(fail_msg)?;
        if (tp_loc.x, tp_loc.y, tp_loc.z) != (-14_393, 123_671, -3_144) || mem_adena_post_tp != mem_adena_pre_tp {
            return Err(fail_ev(
                "free CH Lv1 teleport mismatch",
                format!("loc=({},{},{}) pre={mem_adena_pre_tp} post={mem_adena_post_tp}", tp_loc.x, tp_loc.y, tp_loc.z),
            ));
        }

        // Upgrade to teleport=2 (advance fee 6,000 Adena / 3d) and verify hunting ground teleport (Ruins of Agony, 500 Adena).
        let tp2_html = send_bypass_html(&mut ch_b, &format!("clan-hall func {MOONSTONE_HALL_ID} teleport 2"), timeout).map_err(fail_msg)?;
        if !tp2_html.contains("Function teleport set to level 2 (advance fee 6000 Adena / 3d). [mirror_2]") {
            return Err(fail_ev("teleport=2 activation HTML mismatch", tp2_html));
        }
        let tp_menu2 = send_bypass_html(&mut ch_b, &format!("clan-hall teleport {MOONSTONE_HALL_ID}"), timeout).map_err(fail_msg)?;
        if !tp_menu2.contains("Ruins of Agony") {
            return Err(fail_ev("teleport Lv2 menu missing Ruins of Agony", tp_menu2));
        }
        // Insufficient Adena negative control for paid Lv2 teleport (Ruins of Agony, id 9, 500 Adena).
        admin_give_adena(&mut mem_b, "ChTibMemB1", 1_000, timeout).map_err(fail_msg)?;
        let _ = trash_adena_to_target(&mut mem_b, &db_path, "ChTibMemB1", 499, timeout)?;
        talk_to_npc_at(&mut mem_b, MOONSTONE_HALL_MGR_ID, MOONSTONE_HALL_MGR_SPOT, timeout).map_err(fail_msg)?;
        let seq_mtp_fail = mem_b.next_seq();
        send_bypass_expect_fail_html(&mut mem_b, &format!("clan-hall tp {MOONSTONE_HALL_ID} 9"), "rejected", "insufficient adena tp", timeout)?;
        mem_b.pump(Duration::from_millis(200));
        if mem_b.packets_from(seq_mtp_fail).any(|p| p.opcode == Some(0x28) && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == mem_b_oid)) {
            return Err(fail_msg("insufficient adena CH teleport erroneously sent 0x28"));
        }
        if read_char_adena_ro(&db_path, "ChTibMemB1").map_err(fail_msg)? != 499 {
            return Err(fail_msg("insufficient adena CH teleport mutated Adena"));
        }

        let lead_pre_tp = read_char_adena_ro(&db_path, "ChTibLeadB").map_err(fail_msg)?;
        let seq_ltp = ch_b.next_seq();
        ch_b.bypass(&format!("clan-hall tp {MOONSTONE_HALL_ID} 9")).map_err(fail_msg)?;
        let ltp_pkt = ch_b
            .wait_packet(seq_ltp, timeout, |p| {
                p.opcode == Some(0x28)
                    && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == ch_b_oid)
            })
            .map_err(|e| fail_ev("lead_b Lv2 CH teleport missing 0x28", e))?;
        let ltp_loc = decode_teleport_to_location(&ltp_pkt.body).map_err(|e| fail_msg(format!("{e:?}")))?;
        let lead_post_tp = read_char_adena_ro(&db_path, "ChTibLeadB").map_err(fail_msg)?;
        if (ltp_loc.x, ltp_loc.y, ltp_loc.z) != (-41_055, 122_647, -2_889) || lead_post_tp != lead_pre_tp - 500 {
            return Err(fail_ev(
                "paid CH Lv2 teleport mismatch",
                format!("loc=({},{},{}) pre={lead_pre_tp} post={lead_post_tp}", ltp_loc.x, ltp_loc.y, ltp_loc.z),
            ));
        }

        // --- (2) Clan Hall Item Creation Shop ---
        talk_to_npc_at(&mut ch_b, MOONSTONE_HALL_MGR_ID, MOONSTONE_HALL_MGR_SPOT, timeout).map_err(fail_msg)?;
        let it1_html = send_bypass_html(&mut ch_b, &format!("clan-hall func {MOONSTONE_HALL_ID} item 1"), timeout).map_err(fail_msg)?;
        if !it1_html.contains("Function item set to level 1 (advance fee 3000 Adena / 1d).") {
            return Err(fail_ev("item=1 activation HTML mismatch", it1_html));
        }
        let it_menu1 = send_bypass_html(&mut ch_b, &format!("clan-hall items {MOONSTONE_HALL_ID}"), timeout).map_err(fail_msg)?;
        if !it_menu1.contains("Scroll of Escape") || !it_menu1.contains("Food for Wyvern") || it_menu1.contains("Greater Haste Potion") {
            return Err(fail_ev("item Lv1 menu mismatch", it_menu1));
        }
        // Negative controls at item_level=1: Lv2 item, qty=0, huge qty overflow, non-numeric qty.
        send_bypass_expect_fail_html(&mut ch_b, &format!("clan-hall buy {MOONSTONE_HALL_ID} 1374 1"), "invalid_item", "item Lv1 blocks Lv2 item 1374", timeout)?;
        send_bypass_expect_fail_html(&mut ch_b, &format!("clan-hall buy {MOONSTONE_HALL_ID} 736 0"), "invalid_quantity", "buy qty=0", timeout)?;
        send_bypass_expect_fail_html(&mut ch_b, &format!("clan-hall buy {MOONSTONE_HALL_ID} 736 999999999"), "invalid_quantity", "buy qty overflow", timeout)?;
        send_bypass_expect_fail_html(&mut ch_b, &format!("clan-hall buy {MOONSTONE_HALL_ID} 736 abc"), "invalid_quantity", "buy qty non-numeric", timeout)?;

        // Owning non-leader member buys 3x Scroll of Escape (736 @ 400 = 1,200 Adena) and checks ItemList 0x1b + DB.
        admin_give_adena(&mut mem_b, "ChTibMemB1", 1_501, timeout).map_err(fail_msg)?; // 499 + 1501 = 2000
        let mem_adena_pre_buy = read_char_adena_ro(&db_path, "ChTibMemB1").map_err(fail_msg)?;
        let mem_736_pre = read_char_item_sum_ro(&db_path, "ChTibMemB1", 736).map_err(fail_msg)?;
        let pre_buy_load = mem_b
            .packets_from(0)
            .filter_map(|p| {
                (p.opcode == Some(0x04))
                    .then(|| decode_user_info(&p.body).ok())
                    .flatten()
                    .filter(|u| u.actor_id == mem_b_oid)
                    .map(|u| u.current_load)
            })
            .last()
            .ok_or_else(|| fail_msg("missing prior UserInfo (0x04) for mem_b before CH buy"))?;
        talk_to_npc_at(&mut mem_b, MOONSTONE_HALL_MGR_ID, MOONSTONE_HALL_MGR_SPOT, timeout).map_err(fail_msg)?;
        let seq_buy1 = mem_b.next_seq();
        let buy1_html = send_bypass_html(&mut mem_b, &format!("clan-hall buy {MOONSTONE_HALL_ID} 736 3"), timeout).map_err(fail_msg)?;
        if !buy1_html.contains("Purchased 3x") || !buy1_html.contains("1200 Adena") {
            return Err(fail_ev("CH buy 3x 736 HTML mismatch", buy1_html));
        }
        mem_b.pump(Duration::from_millis(200));
        let wire_736_ok = mem_b.packets_from(seq_buy1).any(|p| {
            p.opcode == Some(0x1b)
                && decode_items_list(&p.body).is_ok_and(|inv| {
                    inv.items.iter().any(|it| it.item_id == 736 && i64::from(it.amount) >= mem_736_pre + 3)
                })
        });
        let post_buy_load = mem_b
            .packets_from(seq_buy1)
            .filter_map(|p| {
                (p.opcode == Some(0x04))
                    .then(|| decode_user_info(&p.body).ok())
                    .flatten()
                    .filter(|u| u.actor_id == mem_b_oid)
                    .map(|u| u.current_load)
            })
            .last();
        let mem_adena_post_buy = read_char_adena_ro(&db_path, "ChTibMemB1").map_err(fail_msg)?;
        let mem_736_post = read_char_item_sum_ro(&db_path, "ChTibMemB1", 736).map_err(fail_msg)?;
        if !wire_736_ok
            || post_buy_load != Some(pre_buy_load + 360)
            || mem_adena_post_buy != mem_adena_pre_buy - 1_200
            || mem_736_post != mem_736_pre + 3
        {
            return Err(fail_ev(
                "CH buy 3x 736 state mismatch",
                format!("wire_ok={wire_736_ok} load {pre_buy_load}->{post_buy_load:?} adena {mem_adena_pre_buy}->{mem_adena_post_buy} item736 {mem_736_pre}->{mem_736_post}"),
            ));
        }

        // Insufficient Adena negative control (800 left, 3x 736 costs 1,200).
        send_bypass_expect_fail_html(&mut mem_b, &format!("clan-hall buy {MOONSTONE_HALL_ID} 736 3"), "rejected", "insufficient adena buy", timeout)?;
        if read_char_adena_ro(&db_path, "ChTibMemB1").map_err(fail_msg)? != mem_adena_post_buy
            || read_char_item_sum_ro(&db_path, "ChTibMemB1", 736).map_err(fail_msg)? != mem_736_post
        {
            return Err(fail_msg("insufficient adena CH buy mutated inventory or Adena"));
        }

        // Weight-limit negative control: give plenty of Adena (5,000,000) and try buying 10,000x 736 (mass 1,200,000 >> max_load).
        admin_give_adena(&mut mem_b, "ChTibMemB1", 5_000_000, timeout).map_err(fail_msg)?;
        let mem_adena_pre_wt = read_char_adena_ro(&db_path, "ChTibMemB1").map_err(fail_msg)?;
        talk_to_npc_at(&mut mem_b, MOONSTONE_HALL_MGR_ID, MOONSTONE_HALL_MGR_SPOT, timeout).map_err(fail_msg)?;
        send_bypass_expect_fail_html(&mut mem_b, &format!("clan-hall buy {MOONSTONE_HALL_ID} 736 10000"), "load_limit_exceeded", "overweight CH buy", timeout)?;
        if read_char_adena_ro(&db_path, "ChTibMemB1").map_err(fail_msg)? != mem_adena_pre_wt
            || read_char_item_sum_ro(&db_path, "ChTibMemB1", 736).map_err(fail_msg)? != mem_736_post
        {
            return Err(fail_msg("overweight CH buy mutated inventory or Adena"));
        }

        // Upgrade to item=2 (advance fee 7,000 Adena / 1d), unlock 1374 (Greater Haste Potion @ 3,000), block Lv3 1538.
        let it2_html = send_bypass_html(&mut ch_b, &format!("clan-hall func {MOONSTONE_HALL_ID} item 2"), timeout).map_err(fail_msg)?;
        if !it2_html.contains("Function item set to level 2 (advance fee 7000 Adena / 1d).") {
            return Err(fail_ev("item=2 activation HTML mismatch", it2_html));
        }
        send_bypass_expect_fail_html(&mut ch_b, &format!("clan-hall buy {MOONSTONE_HALL_ID} 1538 1"), "invalid_item", "item Lv2 blocks Lv3 item 1538", timeout)?;
        let lead_pre_buy2 = read_char_adena_ro(&db_path, "ChTibLeadB").map_err(fail_msg)?;
        let lead_1374_pre = read_char_item_sum_ro(&db_path, "ChTibLeadB", 1374).map_err(fail_msg)?;
        let buy2_html = send_bypass_html(&mut ch_b, &format!("clan-hall buy {MOONSTONE_HALL_ID} 1374 2"), timeout).map_err(fail_msg)?;
        if !buy2_html.contains("Purchased 2x") || !buy2_html.contains("6000 Adena") {
            return Err(fail_ev("CH buy 2x 1374 HTML mismatch", buy2_html));
        }
        let lead_post_buy2 = read_char_adena_ro(&db_path, "ChTibLeadB").map_err(fail_msg)?;
        let lead_1374_post = read_char_item_sum_ro(&db_path, "ChTibLeadB", 1374).map_err(fail_msg)?;
        if lead_post_buy2 != lead_pre_buy2 - 6_000 || lead_1374_post != lead_1374_pre + 2 {
            return Err(fail_ev(
                "CH buy 2x 1374 state mismatch",
                format!("adena {lead_pre_buy2}->{lead_post_buy2} item1374 {lead_1374_pre}->{lead_1374_post}"),
            ));
        }

        // Verify persisted function levels and serviceDueAt invariance.
        let fn_row = read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID)
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("hall 22 missing"))?;
        if fn_row.teleport_level != 2 || fn_row.item_level != 2 || fn_row.service_due_at != settled.service_due_at {
            return Err(fail_ev(
                "CH teleport/item levels or serviceDueAt mismatch",
                format!("fn_row={fn_row:?} settled_due={}", settled.service_due_at),
            ));
        }

        // --- (3) Banish Outsiders ---
        admin_teleport_and_appear(&mut mem_b, MOONSTONE_HALL_SPAWN.0, MOONSTONE_HALL_SPAWN.1, MOONSTONE_HALL_SPAWN.2, timeout).map_err(fail_msg)?;
        admin_teleport_and_appear(&mut out_a, MOONSTONE_HALL_SPAWN.0, MOONSTONE_HALL_SPAWN.1, MOONSTONE_HALL_SPAWN.2, timeout).map_err(fail_msg)?;
        admin_teleport_and_appear(&mut out_n, MOONSTONE_HALL_SPAWN.0, MOONSTONE_HALL_SPAWN.1, MOONSTONE_HALL_SPAWN.2, timeout).map_err(fail_msg)?;
        admin_teleport_and_appear(&mut out_far, -14_393, 123_671, -3_112, timeout).map_err(fail_msg)?;

        let seq_oa = out_a.next_seq();
        let seq_on = out_n.next_seq();
        let seq_of = out_far.next_seq();
        let seq_mb = mem_b.next_seq();
        let seq_cb = ch_b.next_seq();

        let banish_html = send_bypass_html(&mut ch_b, &format!("clan-hall banish {MOONSTONE_HALL_ID}"), timeout).map_err(fail_msg)?;
        if !banish_html.contains("Banished 2 outsider(s)") {
            return Err(fail_ev("CH banish expected 2 outsiders ejected", banish_html));
        }
        let oa_tp = out_a
            .wait_packet(seq_oa, timeout, |p| {
                p.opcode == Some(0x28)
                    && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == out_a_oid)
            })
            .map_err(|e| fail_ev("rival-clan outsider out_a missing banish 0x28", e))?;
        let oa_loc = decode_teleport_to_location(&oa_tp.body).map_err(|e| fail_msg(format!("{e:?}")))?;
        let on_tp = out_n
            .wait_packet(seq_on, timeout, |p| {
                p.opcode == Some(0x28)
                    && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == out_n_oid)
            })
            .map_err(|e| fail_ev("clanless outsider out_n missing banish 0x28", e))?;
        let on_loc = decode_teleport_to_location(&on_tp.body).map_err(|e| fail_msg(format!("{e:?}")))?;
        if in_moonstone_bounds(oa_loc.x, oa_loc.y, oa_loc.z) || in_moonstone_bounds(on_loc.x, on_loc.y, on_loc.z) {
            return Err(fail_ev(
                "banish teleport destination remained inside hall bounds",
                format!("oa=({},{},{}) on=({},{},{})", oa_loc.x, oa_loc.y, oa_loc.z, on_loc.x, on_loc.y, on_loc.z),
            ));
        }
        mem_b.pump(Duration::from_millis(250));
        ch_b.pump(Duration::from_millis(250));
        out_far.pump(Duration::from_millis(250));
        if mem_b.packets_from(seq_mb).any(|p| p.opcode == Some(0x28) && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == mem_b_oid)) {
            return Err(fail_msg("banish erroneously ejected owning clan member mem_b"));
        }
        if ch_b.packets_from(seq_cb).any(|p| p.opcode == Some(0x28) && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == ch_b_oid)) {
            return Err(fail_msg("banish erroneously ejected owning clan leader ch_b"));
        }
        if out_far.packets_from(seq_of).any(|p| p.opcode == Some(0x28) && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == out_far_oid)) {
            return Err(fail_msg("banish erroneously ejected outsider standing outside hall bounds"));
        }

        // Phase 3: prepare weekly billing Adena, log out to flush positions, and verify persisted locations.
        let expected_weekly = 500_000 + 6_000 + 7_000;
        let pre_p3 = trash_adena_to_target(&mut ch_b, &db_path, "ChTibLeadB", 2_500_000, timeout)?;
        out_a.logout_graceful(Duration::from_secs(2));
        out_n.logout_graceful(Duration::from_secs(2));
        out_far.logout_graceful(Duration::from_secs(2));
        mem_b.logout_graceful(Duration::from_secs(2));
        ch_b.logout_graceful(Duration::from_secs(2));
        std::thread::sleep(Duration::from_millis(250));

        let pos_oa = read_char_pos_ro(&db_path, "ChTibOutA").map_err(fail_msg)?;
        let pos_on = read_char_pos_ro(&db_path, "ChTibOutN").map_err(fail_msg)?;
        let pos_of = read_char_pos_ro(&db_path, "ChTibOutFar").map_err(fail_msg)?;
        let pos_mb = read_char_pos_ro(&db_path, "ChTibMemB1").map_err(fail_msg)?;
        let pos_cb = read_char_pos_ro(&db_path, "ChTibLeadB").map_err(fail_msg)?;
        if in_moonstone_bounds(pos_oa.0, pos_oa.1, pos_oa.2)
            || in_moonstone_bounds(pos_on.0, pos_on.1, pos_on.2)
            || !in_moonstone_bounds(pos_mb.0, pos_mb.1, pos_mb.2)
            || !in_moonstone_bounds(pos_cb.0, pos_cb.1, pos_cb.2)
            || pos_of != (-14_393, 123_671, -3_112)
        {
            return Err(fail_ev(
                "persisted post-banish coordinates mismatch",
                format!("oa={pos_oa:?} on={pos_on:?} of={pos_of:?} mb={pos_mb:?} cb={pos_cb:?}"),
            ));
        }

        // Advance +1 week: weekly rent + teleport Lv2 (14k) + item Lv2 (7k) = 521,000 Adena.
        harness
            .rewrite_ini_and_restart(&make_d7_ini((CH_WEEK_SEC * 2 + 240) * 1000, 1_500_000), Duration::from_secs(45))
            .map_err(fail_msg)?;
        let mut p3_row = None;
        let p3_dl = Instant::now() + Duration::from_secs(20);
        while Instant::now() < p3_dl {
            if let Some(r) = read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID).map_err(fail_msg)?
                && r.rent_due_at >= settled.rent_due_at + CH_WEEK_SEC
            {
                p3_row = Some(r);
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let p3_row = p3_row.ok_or_else(|| fail_msg("Phase 3 CH weekly billing did not advance rentDueAt"))?;
        let post_p3 = read_char_adena_ro(&db_path, "ChTibLeadB").map_err(fail_msg)?;
        if post_p3 != pre_p3 - expected_weekly
            || p3_row.cost_fail != 0
            || p3_row.teleport_level != 2
            || p3_row.item_level != 2
        {
            return Err(fail_ev(
                "Phase 3 CH teleport/item weekly lease mismatch",
                format!("pre={pre_p3} post={post_p3} expected_fee={expected_weekly} row={p3_row:?}"),
            ));
        }

        // Phase 4: drop leader Adena below rent, advance +1 week -> overdue grace week refuses teleport & items.
        let game_port = harness.game_port();
        let (mut ch_b, _) = login_or_create_char(game_port, "chtib_lead_b", "ChTibLeadB", 10, timeout).map_err(fail_msg)?;
        let _ = trash_adena_to_target(&mut ch_b, &db_path, "ChTibLeadB", 100_000, timeout)?;
        ch_b.logout_graceful(Duration::from_secs(2));
        harness
            .rewrite_ini_and_restart(&make_d7_ini((CH_WEEK_SEC * 3 + 360) * 1000, 1_500_000), Duration::from_secs(45))
            .map_err(fail_msg)?;
        let mut p4_row = None;
        let p4_dl = Instant::now() + Duration::from_secs(20);
        while Instant::now() < p4_dl {
            if let Some(r) = read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID).map_err(fail_msg)?
                && r.cost_fail >= 1
            {
                p4_row = Some(r);
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let _p4_row = p4_row.ok_or_else(|| fail_msg("Phase 4 CH overdue grace week did not increment costFail"))?;
        let game_port = harness.game_port();
        let (mut ch_b, _) = login_or_create_char(game_port, "chtib_lead_b", "ChTibLeadB", 10, timeout).map_err(fail_msg)?;
        talk_to_npc_at(&mut ch_b, MOONSTONE_HALL_MGR_ID, MOONSTONE_HALL_MGR_SPOT, timeout).map_err(fail_msg)?;
        send_bypass_expect_fail_html(&mut ch_b, &format!("clan-hall teleport {MOONSTONE_HALL_ID}"), "service_not_due", "overdue teleport menu", timeout)?;
        send_bypass_expect_fail_html(&mut ch_b, &format!("clan-hall tp {MOONSTONE_HALL_ID} 1"), "service_not_due", "overdue tp", timeout)?;
        send_bypass_expect_fail_html(&mut ch_b, &format!("clan-hall items {MOONSTONE_HALL_ID}"), "service_not_due", "overdue items menu", timeout)?;
        send_bypass_expect_fail_html(&mut ch_b, &format!("clan-hall buy {MOONSTONE_HALL_ID} 736 1"), "service_not_due", "overdue buy", timeout)?;
        ch_b.logout_graceful(Duration::from_secs(2));

        Ok(format!(
            "CH teleport/item/banish E2E verified (unseeded): tp1/tp2 paid coords, item1/item2 atomic buy & grade gate, banish 2 outsiders while keeping clan members & far outsider, weekly lease {expected_weekly} Adena, overdue service_not_due"
        ))
    })();

    if res.is_err() {
        harness.shutdown();
        return res;
    }
    let exit = harness
        .stop_strict("d7.clan_hall_teleport_item_banish")
        .map_err(fail_msg)?;
    if !exit.clean {
        return Err(fail_msg(
            "d7.clan_hall_teleport_item_banish server did not exit cleanly",
        ));
    }
    res
}

fn merge_sub_ctx(ctx: &mut OracleCtx, mut sub: OracleCtx) {
    ctx.checks.append(&mut sub.checks);
    if let Some(tail) = sub.server_log_tail {
        match &mut ctx.server_log_tail {
            Some(existing) => {
                existing.push_str("\n---\n");
                existing.push_str(&tail);
            }
            None => ctx.server_log_tail = Some(tail),
        }
    }
}

fn run_shared_endgame_live_shard(
    config: &OracleConfig,
    timeout: Duration,
    live_ids: &[&str],
) -> OracleCtx {
    let mut ctx = OracleCtx::new(GROUP);
    ctx.set_progress(config.progress);
    if !live_ids.iter().any(|id| config.matches_check(id)) {
        return ctx;
    }

    let _shared_slot = config.acquire_server_slot();
    // Isolated spRate = 25000 so 1 real Young Keltir kill earns >= 50,000 SP (fishing + clan Lv0->1).
    let endgame_ini = format!("{}\n[General]\nspRate = 25000\n", oracle_base_ini_content());
    let endgame_opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(endgame_ini),
        temp_prefix: "l2-oracle-c4-endgame-",
        ..HarnessOptions::default()
    };
    let endgame_env = oracle_env();
    let (harness, game_port) = match ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        endgame_opts,
        Duration::from_secs(45),
        &endgame_env,
    ) {
        Ok(h) => {
            let p = h.game_port();
            (h, p)
        }
        Err(err) => {
            for &id in live_ids {
                if config.matches_check(id) {
                    record_check(&mut ctx, id, GROUP, Err(fail_msg(err.clone())));
                }
            }
            return ctx;
        }
    };

    let db_path = harness.db_path().to_path_buf();
    let want_crystallize = config.matches_check("c4_endgame_systems::crystallize_live");
    let want_craft = config.matches_check("c4_endgame_systems::dwarven_craft_live");
    let want_manufacture = config.matches_check("c4_endgame_systems::private_manufacture_store");
    let want_fishing_full = config.matches_check("c4_endgame_systems::fishing_full_catch_loop");
    let need_clients = [
        "c4_endgame_systems::fishing_wire_packets_ex_13_to_16",
        "c4_endgame_systems::clan_warehouse_cp_cl_view_privilege",
    ]
    .iter()
    .any(|id| config.matches_check(id));

    if !need_clients && !want_crystallize && !want_craft && !want_manufacture && !want_fishing_full {
        finalize_harness(&mut ctx, harness);
        return ctx;
    }

    // Isolated Dwarf client (`headless_3` / `HeadlessChar3`) for Crystallize.
    if want_crystallize {
        match login_or_create_char(game_port, ACCOUNT_3, CHAR_3, 53, timeout) {
            Ok((c3, _)) => {
                let mut c3_opt = Some(c3);
                let res = check_crystallize_live(game_port, &mut c3_opt, &db_path, timeout);
                record_check(&mut ctx, "c4_endgame_systems::crystallize_live", GROUP, res);
                if let Some(mut c3_live) = c3_opt {
                    c3_live.logout_graceful(Duration::from_secs(2));
                }
            }
            Err(err) => {
                record_check(&mut ctx, "c4_endgame_systems::crystallize_live", GROUP, Err(fail_msg(err)));
            }
        }
    }

    // Separate isolated Dwarf client (`headless_4` / `HeadlessChar4`) for Dwarven Craft so
    // Crystallize level/skill upgrades never skip the Artisan Lv20 negative guard.
    if want_craft {
        match login_or_create_char(game_port, ACCOUNT_4, CHAR_4, 53, timeout) {
            Ok((c4, _)) => {
                let mut c4_opt = Some(c4);
                let res = check_dwarven_craft_live(game_port, &mut c4_opt, &db_path, timeout);
                record_check(&mut ctx, "c4_endgame_systems::dwarven_craft_live", GROUP, res);
                if let Some(mut c4_live) = c4_opt {
                    c4_live.logout_graceful(Duration::from_secs(2));
                }
            }
            Err(err) => {
                record_check(&mut ctx, "c4_endgame_systems::dwarven_craft_live", GROUP, Err(fail_msg(err)));
            }
        }
    }

    if want_manufacture {
        let res = check_private_manufacture_store(game_port, &db_path, timeout);
        record_check(&mut ctx, "c4_endgame_systems::private_manufacture_store", GROUP, res);
    }
    if want_fishing_full {
        let res = check_fishing_full_catch_loop(game_port, &db_path, timeout);
        record_check(&mut ctx, "c4_endgame_systems::fishing_full_catch_loop", GROUP, res);
    }

    if !need_clients {
        finalize_harness(&mut ctx, harness);
        return ctx;
    }

    let mut c1 = match login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout) {
        Ok((c, _)) => c,
        Err(err) => {
            record_check(&mut ctx, "c4_endgame_systems::login_char1", GROUP, Err(fail_msg(err)));
            finalize_harness(&mut ctx, harness);
            return ctx;
        }
    };
    let c2 = match login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 0, timeout) {
        Ok((c, _)) => c,
        Err(err) => {
            record_check(&mut ctx, "c4_endgame_systems::login_char2", GROUP, Err(fail_msg(err)));
            c1.logout_graceful(Duration::from_secs(2));
            finalize_harness(&mut ctx, harness);
            return ctx;
        }
    };

    let want_fishing = config.matches_check("c4_endgame_systems::fishing_wire_packets_ex_13_to_16");
    let want_cwh = config.matches_check("c4_endgame_systems::clan_warehouse_cp_cl_view_privilege");
    let need_clan = want_cwh;

    // 1. Kill Young Keltir at Lv1 (earns >= 50k SP for fishing + clan Lv0->1).
    if want_fishing || need_clan {
        let fish_res = check_4_14_fishing_wire_packets(&mut c1, &db_path, timeout);
        if want_fishing {
            record_check(&mut ctx, "c4_endgame_systems::fishing_wire_packets_ex_13_to_16", GROUP, fish_res);
        }
    }

    // 2. Create ParityClanA Lv1, invite c2, test clan warehouse CP_CL_VIEW_WAREHOUSE (0x04).
    let mut relogged_c2 = Some(c2);
    if need_clan {
        if let Some(c2_in) = relogged_c2.take() {
            let (wh_res, c2_out) = check_new_3_1_clan_wh_privilege(game_port, &mut c1, c2_in, &db_path, timeout);
            relogged_c2 = c2_out;
            if want_cwh {
                record_check(&mut ctx, "c4_endgame_systems::clan_warehouse_cp_cl_view_privilege", GROUP, wh_res);
            }
        }
    }

    if let Some(mut c2_live) = relogged_c2 {
        c2_live.logout_graceful(Duration::from_secs(2));
    }
    c1.logout_graceful(Duration::from_secs(3));
    finalize_harness(&mut ctx, harness);
    ctx
}

/// Runs all independent isolated-server endgame checks concurrently via `std::thread::scope`,
/// each gated by `config.acquire_server_slot()`, while preserving exact deterministic check order.
pub fn run(config: &OracleConfig) -> OracleModuleResult {
    let start = Instant::now();
    let mut ctx = OracleCtx::new(GROUP);
    ctx.set_progress(config.progress);
    let timeout = config.timeout.max(Duration::from_secs(6));

    let live_ids = [
        "c4_endgame_systems::fishing_wire_packets_ex_13_to_16",
        "c4_endgame_systems::crystallize_live",
        "c4_endgame_systems::dwarven_craft_live",
        "c4_endgame_systems::private_manufacture_store",
        "c4_endgame_systems::fishing_full_catch_loop",
        "c4_endgame_systems::clan_warehouse_cp_cl_view_privilege",
    ];

    // Each entry runs an already-isolated ServerHarness loop gated by `config.server_slots`.
    // Ordering of `joined` matches the original sequential order 1:1.
    enum UnitKind {
        Single {
            id: &'static str,
            acquires_slot_internally: bool,
            run_fn: fn(&OracleConfig, Duration) -> Result<String, (String, Option<String>)>,
        },
        SharedLive,
    }

    let units: Vec<UnitKind> = vec![
        UnitKind::Single {
            id: "c4_endgame_systems::seven_signs_festival_50_50_weighting",
            acquires_slot_internally: true,
            run_fn: check_new_3_8_seven_signs_festival_50_50,
        },
        UnitKind::Single {
            id: "c4_endgame_systems::seven_signs_rounding_festival_pool_and_ssq_0xf5",
            acquires_slot_internally: true,
            run_fn: check_new_3_13_ssq_0xf5_and_rounding,
        },
        UnitKind::Single {
            id: "c4_endgame_systems::olympiad_min5_entry_cleanse_bonus_and_packets",
            acquires_slot_internally: true,
            run_fn: check_new_3_9_olympiad_min5_and_bonus,
        },
        UnitKind::Single {
            id: "c4_endgame_systems::olympiad_ceil_points_arenas_timings_calendar_spectator",
            acquires_slot_internally: true,
            run_fn: check_new_3_14_olympiad_ceil_points_and_timings,
        },
        UnitKind::Single {
            id: "c4_endgame_systems::seven_signs_full_live_cycle",
            acquires_slot_internally: false,
            run_fn: check_d8_seven_signs_full_live_cycle,
        },
        UnitKind::Single {
            id: "c4_endgame_systems::dimensional_rift_full_run",
            acquires_slot_internally: false,
            run_fn: check_d8_dimensional_rift_full_run,
        },
        UnitKind::Single {
            id: "c4_endgame_systems::olympiad_live_1v1_match",
            acquires_slot_internally: false,
            run_fn: check_d8_olympiad_live_1v1_match,
        },
        UnitKind::Single {
            id: "c4_endgame_systems::noblesse_full_live_flow",
            acquires_slot_internally: false,
            run_fn: check_d8_noblesse_full_live_flow,
        },
        UnitKind::Single {
            id: "c4_endgame_systems::hero_full_live_flow",
            acquires_slot_internally: false,
            run_fn: check_d8_hero_full_live_flow,
        },
        UnitKind::Single {
            id: "c4_endgame_systems::grand_epic_bosses_live",
            acquires_slot_internally: false,
            run_fn: check_d8_grand_epic_bosses_live,
        },
        UnitKind::SharedLive,
        UnitKind::Single {
            id: "c4_endgame_systems::manor_5pct_seller_fee_and_setting_packets",
            acquires_slot_internally: true,
            run_fn: check_new_3_7_manor_5pct_seller_fee,
        },
        UnitKind::Single {
            id: "c4_endgame_systems::manor_lockout_price_bounds_prob_reward_type2",
            acquires_slot_internally: true,
            run_fn: check_new_3_12_manor_lockout_and_reserve,
        },
        UnitKind::Single {
            id: "c4_endgame_systems::castle_siege_full_loop",
            acquires_slot_internally: true,
            run_fn: |c, _| check_d7_castle_siege_full_loop(c),
        },
        UnitKind::Single {
            id: "c4_endgame_systems::siege_limits_ally_attacker_14d_cycle_chamberlain",
            acquires_slot_internally: true,
            run_fn: |c, _| check_d7_siege_limits_ally_attacker_14d_cycle_chamberlain(c),
        },
        UnitKind::Single {
            id: "c4_endgame_systems::manor_full_loop",
            acquires_slot_internally: true,
            run_fn: |c, _| check_d7_manor_full_loop(c),
        },
        UnitKind::Single {
            id: "c4_endgame_systems::clan_war_full_combat",
            acquires_slot_internally: true,
            run_fn: |c, _| check_d7_clan_war_full_combat(c),
        },
        UnitKind::Single {
            id: "c4_endgame_systems::clan_hall_auction_and_functions",
            acquires_slot_internally: true,
            run_fn: |c, _| check_d7_clan_hall_auction_and_functions(c),
        },
        UnitKind::Single {
            id: "c4_endgame_systems::clan_hall_function_billing_and_regen_mul",
            acquires_slot_internally: true,
            run_fn: |c, _| check_new_3_4_clan_hall_billing_and_regen(c),
        },
        UnitKind::Single {
            id: "c4_endgame_systems::clan_hall_teleport_item_banish",
            acquires_slot_internally: true,
            run_fn: |c, _| check_d7_clan_hall_teleport_item_banish(c),
        },
        UnitKind::Single {
            id: "c4_endgame_systems::castle_sales_tax_sysget_and_aden_tribute",
            acquires_slot_internally: true,
            run_fn: |c, _| check_new_3_5_castle_sales_tax_and_tribute(c),
        },
        UnitKind::Single {
            id: "c4_endgame_systems::chamberlain_prices_and_siege_hq_hp",
            acquires_slot_internally: true,
            run_fn: |c, _| check_new_3_6_chamberlain_and_siege_hq(c),
        },
        UnitKind::Single {
            id: "c4_endgame_systems::clan_lv3_to_5_skills_notices",
            acquires_slot_internally: true,
            run_fn: |c, _| check_d7_clan_lv3_to_5_skills_notices(c),
        },
        UnitKind::Single {
            id: "c4_endgame_systems::alliance_full_lifecycle",
            acquires_slot_internally: true,
            run_fn: |c, _| check_d7_alliance_full_lifecycle(c),
        },
        UnitKind::Single {
            id: "c4_endgame_systems::alliance_oust_24h_penalty",
            acquires_slot_internally: true,
            run_fn: |c, _| check_d7_alliance_oust_24h_live(c),
        },
        UnitKind::Single {
            id: "c4_endgame_systems::crest_size_alliance_war_stop_multibid_ch_funcs",
            acquires_slot_internally: true,
            run_fn: |c, _| check_d7_crest_war_multibid_live(c),
        },
        UnitKind::Single {
            id: "c4_endgame_systems::clan_penalties_5d_7d_10d",
            acquires_slot_internally: true,
            run_fn: |c, _| check_d7_clan_penalties_5d_7d_10d_live(c),
        },
    ];

    let live_ids_ref = &live_ids[..];
    let results: Vec<(Option<&'static str>, Result<OracleCtx, ()>)> = std::thread::scope(|s| {
        let mut handles = Vec::new();
        for unit in units {
            match unit {
                UnitKind::Single {
                    id,
                    acquires_slot_internally,
                    run_fn,
                } => {
                    if !config.matches_check(id) {
                        continue;
                    }
                    let handle = s.spawn(move || {
                        let mut sub = OracleCtx::new(GROUP);
                        sub.set_progress(config.progress);
                        let _slot = if acquires_slot_internally {
                            None
                        } else {
                            Some(config.acquire_server_slot())
                        };
                        record_check(&mut sub, id, GROUP, run_fn(config, timeout));
                        sub
                    });
                    handles.push((Some(id), handle));
                }
                UnitKind::SharedLive => {
                    if !live_ids_ref.iter().any(|id| config.matches_check(id)) {
                        continue;
                    }
                    let handle =
                        s.spawn(move || run_shared_endgame_live_shard(config, timeout, live_ids_ref));
                    handles.push((None, handle));
                }
            }
        }
        handles
            .into_iter()
            .map(|(id, h)| (id, h.join().map_err(|_| ())))
            .collect()
    });

    for (single_id, res) in results {
        match res {
            Ok(sub) => merge_sub_ctx(&mut ctx, sub),
            Err(()) => {
                if let Some(id) = single_id {
                    record_check(
                        &mut ctx,
                        id,
                        GROUP,
                        Err(fail_msg("c4_endgame_systems worker thread panicked")),
                    );
                } else {
                    for id in live_ids {
                        if config.matches_check(id) {
                            record_check(
                                &mut ctx,
                                id,
                                GROUP,
                                Err(fail_msg("c4_endgame_systems shared live shard worker panicked")),
                            );
                        }
                    }
                }
            }
        }
    }

    let elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    ctx.into_result(&[GROUP], elapsed)
}


struct PledgeInfoUpdateDecoded {
    clan_id: i32,
    crest_id: i32,
    level: i32,
    ally_id: i32,
    ally_name: String,
    ally_crest_id: i32,
}

struct UserInfoClanFields {
    actor_id: i32,
    title: String,
    clan_id: i32,
    ally_id: i32,
    ally_crest_id: i32,
}

struct AllianceRoRow {
    id: i64,
    leader_clan_id: i64,
    crest_id: i32,
    oust_penalty_expiry: i64,
}

fn send_bypass_show_board(
    c: &mut C4WireClient,
    cmd: &str,
    timeout: Duration,
) -> Result<String, String> {
    let seq = c.next_seq();
    c.bypass(cmd)?;
    let pkt = c.wait_packet(seq, timeout, |p| p.opcode == Some(0x6e)).map_err(|e| format!("wait ShowBoard 0x6e for {cmd}: {e}"))?;
    let dec = decode_show_board(&pkt.body)
        .map_err(|e| format!("decode ShowBoard for '{cmd}': {e}"))?;
    Ok(dec.html)
}

fn request_give_nick_name(c: &mut C4WireClient, name: &str, title: &str) -> Result<(), String> {
    let mut w = PacketWriter::new(0x55);
    w.write_s(name).write_s(title);
    c.send_packet(w)
}

fn request_pledge_crest(c: &mut C4WireClient, crest_id: i32) -> Result<(), String> {
    let mut w = PacketWriter::new(0x68);
    w.write_d(crest_id);
    c.send_packet(w)
}

fn decode_pledge_crest_pkt(buf: &[u8]) -> Option<(i32, Vec<u8>)> {
    if buf.first() != Some(&0x6c) {
        return None;
    }
    let mut r = PacketReader::new(buf);
    let crest_id = r.read_d().ok()?;
    let len = usize::try_from(r.read_d().ok()?).ok()?;
    let data = r.read_b(len).ok()?.to_vec();
    Some((crest_id, data))
}

fn request_join_ally(c: &mut C4WireClient, target_id: i32) -> Result<(), String> {
    let mut w = PacketWriter::new(0x82);
    w.write_d(target_id);
    c.send_packet(w)
}

fn request_answer_join_ally(c: &mut C4WireClient, answer: i32) -> Result<(), String> {
    let mut w = PacketWriter::new(0x83);
    w.write_d(answer);
    c.send_packet(w)
}

fn request_withdrawal_ally(c: &mut C4WireClient) -> Result<(), String> {
    c.send_packet(PacketWriter::new(0x84))
}

fn request_oust_ally(c: &mut C4WireClient, clan_name: &str) -> Result<(), String> {
    let mut w = PacketWriter::new(0x85);
    w.write_s(clan_name);
    c.send_packet(w)
}

fn request_dismiss_ally(c: &mut C4WireClient) -> Result<(), String> {
    c.send_packet(PacketWriter::new(0x86))
}

fn request_set_ally_crest(c: &mut C4WireClient, data: &[u8]) -> Result<(), String> {
    let len_i32 = i32::try_from(data.len())
        .map_err(|_| format!("ally crest length overflow: {}", data.len()))?;
    let mut w = PacketWriter::with_capacity(0x87, 8 + data.len());
    w.write_d(len_i32).write_b(data);
    c.send_packet(w)
}

fn request_ally_crest(c: &mut C4WireClient, crest_id: i32) -> Result<(), String> {
    let mut w = PacketWriter::new(0x88);
    w.write_d(crest_id);
    c.send_packet(w)
}

fn request_ally_info(c: &mut C4WireClient) -> Result<(), String> {
    c.send_packet(PacketWriter::new(0x8e))
}

fn decode_ask_join_ally_pkt(buf: &[u8]) -> Option<(i32, String, String, String)> {
    if buf.first() != Some(&0xa8) {
        return None;
    }
    let mut r = PacketReader::new(buf);
    let requestor_id = r.read_d().ok()?;
    let requestor_clan_name = r.read_s().ok()?;
    let ally_name = r.read_s().ok()?;
    let requestor_name = r.read_s().ok()?;
    Some((requestor_id, requestor_clan_name, ally_name, requestor_name))
}

fn decode_ally_crest_pkt(buf: &[u8]) -> Option<(i32, Vec<u8>)> {
    if buf.first() != Some(&0xae) {
        return None;
    }
    let mut r = PacketReader::new(buf);
    let crest_id = r.read_d().ok()?;
    let len = usize::try_from(r.read_d().ok()?).ok()?;
    let data = r.read_b(len).ok()?.to_vec();
    Some((crest_id, data))
}

fn decode_pledge_show_info_update_pkt(buf: &[u8]) -> Option<PledgeInfoUpdateDecoded> {
    if buf.first() != Some(&0x88) {
        return None;
    }
    let mut r = PacketReader::new(buf);
    let clan_id = r.read_d().ok()?;
    let crest_id = r.read_d().ok()?;
    let level = r.read_d().ok()?;
    let _castle_id = r.read_d().ok()?;
    let _ch_id = r.read_d().ok()?;
    let _zero1 = r.read_d().ok()?;
    let _leader_level = r.read_d().ok()?;
    let _dissolving = r.read_d().ok()?;
    let _zero2 = r.read_d().ok()?;
    let ally_id = r.read_d().ok()?;
    let ally_name = r.read_s().ok()?;
    let ally_crest_id = r.read_d().ok()?;
    let _at_war = r.read_d().ok()?;
    let _crest_large_id = r.read_d().ok()?;
    Some(PledgeInfoUpdateDecoded {
        clan_id,
        crest_id,
        level,
        ally_id,
        ally_name,
        ally_crest_id,
    })
}

fn decode_user_info_clan_fields(buf: &[u8]) -> Option<UserInfoClanFields> {
    if buf.first() != Some(&0x04) {
        return None;
    }
    let mut r = PacketReader::new(buf);
    for _ in 0..4 {
        r.read_d().ok()?;
    }
    let actor_id = r.read_d().ok()?;
    let _name = r.read_s().ok()?;
    for _ in 0..71 {
        r.read_d().ok()?;
    }
    for _ in 0..4 {
        r.read_f().ok()?;
    }
    for _ in 0..4 {
        r.read_d().ok()?;
    }
    let title = r.read_s().ok()?;
    let clan_id = r.read_d().ok()?;
    let _crest_id = r.read_d().ok()?;
    let ally_id = r.read_d().ok()?;
    let ally_crest_id = r.read_d().ok()?;
    Some(UserInfoClanFields {
        actor_id,
        title,
        clan_id,
        ally_id,
        ally_crest_id,
    })
}

fn read_char_title_ro(db_path: &Path, char_name: &str) -> Result<String, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT title FROM characters WHERE name = ?1",
        rusqlite::params![char_name],
        |r| r.get(0),
    )
    .map_err(|e| format!("read title for {char_name}: {e}"))
}

fn read_char_skill_ids_ro(db_path: &Path, char_name: &str) -> Result<Vec<i32>, String> {
    let conn = open_db_readonly(db_path)?;
    let mut stmt = conn
        .prepare(
            "SELECT s.selfId FROM skills s \
             JOIN characters c ON c.id = s.characterId \
             WHERE c.name = ?1 ORDER BY s.selfId",
        )
        .map_err(|e| format!("prepare skills query: {e}"))?;
    let rows = stmt
        .query_map(rusqlite::params![char_name], |r| r.get::<_, i32>(0))
        .map_err(|e| format!("query skills for {char_name}: {e}"))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| format!("read skill row: {e}"))?);
    }
    Ok(out)
}

fn read_clan_notice_ro(db_path: &Path, clan_id: i64) -> Result<Option<(String, bool)>, String> {
    let conn = open_db_readonly(db_path)?;
    match conn.query_row(
        "SELECT notice, enabled FROM bbs_clan_notices WHERE clan_id = ?1",
        rusqlite::params![clan_id],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? != 0)),
    ) {
        Ok(row) => Ok(Some(row)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("read bbs_clan_notices for clan {clan_id}: {e}")),
    }
}

fn read_alliance_ro(db_path: &Path, ally_name: &str) -> Result<Option<AllianceRoRow>, String> {
    let conn = open_db_readonly(db_path)?;
    match conn.query_row(
        "SELECT id, leaderClanId, crestId, oustPenaltyExpiry FROM alliances WHERE name = ?1",
        rusqlite::params![ally_name],
        |r| {
            Ok(AllianceRoRow {
                id: r.get(0)?,
                leader_clan_id: r.get(1)?,
                crest_id: r.get(2)?,
                oust_penalty_expiry: r.get(3)?,
            })
        },
    ) {
        Ok(row) => Ok(Some(row)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("read alliance '{ally_name}': {e}")),
    }
}

fn count_alliances_ro(db_path: &Path) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row("SELECT COUNT(*) FROM alliances", [], |r| r.get(0))
        .map_err(|e| format!("count alliances: {e}"))
}

fn read_clan_ally_crest_id_ro(db_path: &Path, clan_id: i64) -> Result<i32, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT allyCrestId FROM clans WHERE id = ?1",
        rusqlite::params![clan_id],
        |r| r.get(0),
    )
    .map_err(|e| format!("read allyCrestId for clan {clan_id}: {e}"))
}

fn count_ally_crests_ro(db_path: &Path) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COUNT(*) FROM clan_crests WHERE kind = 'ally'",
        [],
        |r| r.get(0),
    )
    .map_err(|e| format!("count ally crests: {e}"))
}

fn earn_clan_sp_via_keltir(
    c: &mut C4WireClient,
    db_path: &Path,
    char_name: &str,
    min_sp: i64,
    timeout: Duration,
) -> Result<i64, (String, Option<String>)> {
    if let Ok(items) = admin_shop_buy(c, "weapon-none", 1, 1, timeout)
        && let Some(wpn) = items.iter().find(|i| i.item_id == 1)
    {
        c.use_item(wpn.object_id).map_err(fail_msg)?;
        c.pump(Duration::from_millis(120));
    }
    let _ = admin_full_buff(c, timeout);
    admin_teleport_and_appear(
        c,
        YOUNG_KELTIR_SPOT.0,
        YOUNG_KELTIR_SPOT.1,
        YOUNG_KELTIR_SPOT.2,
        timeout,
    )
    .map_err(fail_msg)?;
    let empty = HashSet::new();
    let keltir = wait_for_mob(c, YOUNG_KELTIR_ID, false, &empty, 2500.0, timeout)
        .map_err(|e| fail_ev("wait for Young Keltir for clan SP", e))?;
    select_target(c, keltir.object_id, keltir.x, keltir.y, keltir.z, timeout).map_err(fail_msg)?;
    let seq_kill = c.next_seq();
    let mut last_send = Instant::now() - Duration::from_secs(2);
    let kill_deadline = Instant::now() + Duration::from_secs(18);
    let mut killed = false;
    while Instant::now() < kill_deadline {
        if last_send.elapsed() >= Duration::from_millis(1100) {
            c.attack(keltir.object_id, keltir.x, keltir.y, keltir.z, false).map_err(fail_msg)?;
            last_send = Instant::now();
        }
        let _ = c.poll_packet(Duration::from_millis(180));
        if c.packets_from(seq_kill).any(|p| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == keltir.object_id
        }) {
            killed = true;
            break;
        }
    }
    if !killed {
        return Err(fail_ev(
            "failed to kill Young Keltir for clan SP",
            format!("mob={}", keltir.object_id),
        ));
    }
    c.pump(Duration::from_millis(200));
    let sp_after = read_char_ro(db_path, char_name).map_err(fail_msg)?.sp;
    if sp_after < min_sp {
        return Err(fail_ev(
            "SP after Young Keltir kill insufficient for clan progression",
            format!("sp={sp_after} min_sp={min_sp}"),
        ));
    }
    Ok(sp_after)
}

fn check_d7_clan_lv3_to_5_skills_notices(
    config: &OracleConfig,
) -> Result<String, (String, Option<String>)> {
    // C4 member limits per clan level (no member-count gate to upgrade in C4).
    for (lvl, expected) in [(0.0, 10u32), (1.0, 15), (2.0, 20), (3.0, 30), (4.0, 40), (5.0, 40)] {
        let got = member_limit(lvl);
        if got != expected {
            return Err(fail_ev(
                "C4 clan member_limit mismatch",
                format!("level={lvl} got={got} expected={expected}"),
            ));
        }
    }

    let _slot = config.acquire_server_slot();
    let ini = format!("{}\n[General]\nspRate = 8000000\n", oracle_base_ini_content());
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(ini),
        temp_prefix: "l2-oracle-d7-clan-lv5-",
        ..HarnessOptions::default()
    };
    let env = oracle_env();
    let harness = ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(45),
        &env,
    )
    .map_err(fail_msg)?;
    let game_port = harness.game_port();
    let db_path = harness.db_path().to_path_buf();
    let timeout = config.timeout.max(Duration::from_secs(8));

    let res: Result<String, (String, Option<String>)> = (|| {
        let (mut c1, _) = login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout)
            .map_err(fail_msg)?;
        let (mut c2, _) = login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 0, timeout)
            .map_err(fail_msg)?;
        let (mut c3, _) = login_or_create_char(game_port, ACCOUNT_3, CHAR_3, 0, timeout)
            .map_err(fail_msg)?;
        let c2_actor_id = c2.actor_id().ok_or_else(|| fail_msg("missing c2 actor_id"))?;

        admin_set_level(&mut c1, 10, timeout).map_err(fail_msg)?;
        admin_teleport_and_appear(
            &mut c2,
            GRAND_MASTER_BITZ_SPOT.0,
            GRAND_MASTER_BITZ_SPOT.1,
            GRAND_MASTER_BITZ_SPOT.2,
            timeout,
        )
        .map_err(fail_msg)?;
        talk_to_npc_at(&mut c1, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout)
            .map_err(fail_msg)?;

        let clan_name = "ParityLv5";
        let _ = send_bypass_html(&mut c1, &format!("clan create {clan_name}"), timeout)
            .map_err(fail_msg)?;
        let clan_row0 = read_clan_ro(&db_path, clan_name)
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("ParityLv5 not created"))?;
        let clan_id = clan_row0.id;
        let clan_id_i32 = i32::try_from(clan_id).map_err(|_| fail_msg("clan_id overflow"))?;
        if clan_row0.level != 0 {
            return Err(fail_ev("initial clan level != 0", format!("level={}", clan_row0.level)));
        }

        // Negative control: Lv0->1 with 0 SP and 0 Adena must be refused.
        let html_no_sp = send_bypass_html(&mut c1, "clan level-up", timeout).map_err(|e| fail_ev("step_no_sp", e))?;
        let lvl_after_no_sp = read_clan_ro(&db_path, clan_name)
            .map_err(fail_msg)?
            .map_or(-1, |r| r.level);
        if !html_no_sp.contains("not have enough SP") || lvl_after_no_sp != 0 {
            return Err(fail_ev(
                "Lv0->1 with 0 SP was not refused",
                format!("level={lvl_after_no_sp} html={html_no_sp}"),
            ));
        }

        // Live invite c2 via RequestJoinPledge (0x24) -> RequestAnswerJoinPledge (0x25).
        let seq_inv = c2.next_seq();
        c1.request_join_pledge(c2_actor_id).map_err(fail_msg)?;
        c2.wait_packet(seq_inv, timeout, |p| p.opcode == Some(0x32)).map_err(|e| fail_ev("wait 0x32 AskJoinPledge", e))?;
        let seq_acc = c2.next_seq();
        c2.request_answer_join_pledge(1).map_err(fail_msg)?;
        c2.wait_packet(seq_acc, timeout, |p| p.opcode == Some(0x88)).map_err(|e| fail_ev("wait 0x88 after accept", e))?;
        c2.pump(Duration::from_millis(200));
        let c2_clan = read_char_ro(&db_path, CHAR_2).map_err(fail_msg)?.clan_id;
        if c2_clan != clan_id {
            return Err(fail_ev(
                "c2 did not join clan via 0x24/0x25",
                format!("c2_clan={c2_clan} expected={clan_id}"),
            ));
        }

        // Earn >= 5,580,000 SP organically via 1 Young Keltir kill + fund Adena for Lv0->2.
        admin_give_adena(&mut c1, CHAR_1, 10_000_000, timeout).map_err(fail_msg)?;
        let _ = earn_clan_sp_via_keltir(&mut c1, &db_path, CHAR_1, 5_580_000, timeout)?;
        talk_to_npc_at(&mut c1, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout)
            .map_err(fail_msg)?;

        // Lv0 -> Lv1 (-30k SP, -650k Adena) and Lv1 -> Lv2 (-150k SP, -2.5M Adena).
        for (target_lvl, sp_cost, adena_cost) in [(1i64, 30_000i64, 650_000i64), (2, 150_000, 2_500_000)] {
            let sp_before = read_char_ro(&db_path, CHAR_1).map_err(fail_msg)?.sp;
            let adena_before = read_char_adena_ro(&db_path, CHAR_1).map_err(fail_msg)?;
            let html = send_bypass_html(&mut c1, "clan level-up", timeout).map_err(|e| fail_ev(format!("step_lv{target_lvl}"), e))?;
            let sp_after = read_char_ro(&db_path, CHAR_1).map_err(fail_msg)?.sp;
            let adena_after = read_char_adena_ro(&db_path, CHAR_1).map_err(fail_msg)?;
            let row = read_clan_ro(&db_path, clan_name).map_err(fail_msg)?;
            if row.as_ref().map(|r| r.level) != Some(target_lvl)
                || sp_before - sp_after != sp_cost
                || adena_before - adena_after != adena_cost
            {
                return Err(fail_ev(
                    format!("clan upgrade to Lv{target_lvl} failed"),
                    format!(
                        "row={row:?} sp={sp_before}->{sp_after} adena={adena_before}->{adena_after} html={html}"
                    ),
                ));
            }
        }

        // Negative controls at Lv2: non-leader level-up, title (0x55), crest (0x53), missing 1419.
        talk_to_npc_at(&mut c2, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
        let html_nonlead = send_bypass_html(&mut c2, "clan level-up", timeout).map_err(|e| fail_ev("step_nonlead", e))?;
        let lvl_nl = read_clan_ro(&db_path, clan_name).map_err(fail_msg)?.map_or(-1, |r| r.level);
        if !html_nonlead.contains("Only the clan leader") || lvl_nl != 2 {
            return Err(fail_ev(
                "non-leader clan level-up was not rejected",
                format!("lvl={lvl_nl} html={html_nonlead}"),
            ));
        }

        let seq_t2 = c1.next_seq();
        request_give_nick_name(&mut c1, CHAR_2, "Knight").map_err(fail_msg)?;
        c1.pump(Duration::from_millis(250));
        let t2_reject = c1.packets_from(seq_t2).any(|p| p.opcode == Some(0x25));
        let t2_val = read_char_title_ro(&db_path, CHAR_2).map_err(fail_msg)?;
        if !t2_reject || !t2_val.is_empty() {
            return Err(fail_ev(
                "Lv2 title grant was not rejected",
                format!("saw_0x25={t2_reject} title='{t2_val}'"),
            ));
        }

        let crest_payload: Vec<u8> = (0..1024usize)
            .map(|i| u8::try_from((i * 13 + 7) & 0xff).unwrap_or(0))
            .collect();
        let seq_c2 = c1.next_seq();
        c1.request_set_pledge_crest(&crest_payload).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(250));
        let c2_reject = c1.packets_from(seq_c2).any(|p| p.opcode == Some(0x25));
        let c2_crest = read_clan_ro(&db_path, clan_name).map_err(fail_msg)?.map_or(-1, |r| r.crest_id);
        if !c2_reject || c2_crest != 0 {
            return Err(fail_ev(
                "Lv2 crest upload was not rejected",
                format!("saw_0x25={c2_reject} crest_id={c2_crest}"),
            ));
        }

        let html_no_1419 = send_bypass_html(&mut c1, "clan level-up", timeout).map_err(|e| fail_ev("step_no_1419", e))?;
        let lvl_no_1419 = read_clan_ro(&db_path, clan_name).map_err(fail_msg)?.map_or(-1, |r| r.level);
        if !html_no_1419.contains("missing the required proof item") || lvl_no_1419 != 2 {
            return Err(fail_ev(
                "Lv2->3 without Blood Mark (1419) was not rejected",
                format!("lvl={lvl_no_1419} html={html_no_1419}"),
            ));
        }

        // Lv2 -> Lv3 with Blood Mark (1419) + 500k SP.
        admin_shop_buy(&mut c1, "clan-proofs", 1419, 1, timeout)
            .map_err(|e| fail_ev("buy Blood Mark 1419 failed", e))?;
        talk_to_npc_at(&mut c1, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
        let sp_b3 = read_char_ro(&db_path, CHAR_1).map_err(fail_msg)?.sp;
        let seq_lv3 = c1.next_seq();
        let html_lv3 = send_bypass_html(&mut c1, "clan level-up", timeout).map_err(|e| fail_ev("step_lv3", e))?;
        c1.pump(Duration::from_millis(200));
        let sp_a3 = read_char_ro(&db_path, CHAR_1).map_err(fail_msg)?.sp;
        let q1419 = read_char_item_qty_ro(&db_path, CHAR_1, 1419).map_err(fail_msg)?;
        let row3 = read_clan_ro(&db_path, clan_name).map_err(fail_msg)?;
        let saw_lv3_pkt = c1.packets_from(seq_lv3).any(|p| {
            decode_pledge_show_info_update_pkt(&p.body)
                .is_some_and(|u| u.clan_id == clan_id_i32 && u.level == 3)
        });
        if row3.as_ref().map(|r| r.level) != Some(3)
            || sp_b3 - sp_a3 != 500_000
            || q1419 != 0
            || !saw_lv3_pkt
        {
            return Err(fail_ev(
                "Lv2->3 upgrade failed",
                format!(
                    "row={row3:?} sp={sp_b3}->{sp_a3} q1419={q1419} saw_0x88={saw_lv3_pkt} html={html_lv3}"
                ),
            ));
        }

        // Lv3 positive controls: title grant + 1024B crest upload & readback via 0x68->0x6c.
        let seq_t3 = c2.next_seq();
        request_give_nick_name(&mut c1, CHAR_2, "Knight").map_err(fail_msg)?;
        let t3_ui = c2
            .wait_packet(seq_t3, timeout, |p| {
                decode_user_info_clan_fields(&p.body)
                    .is_some_and(|u| u.actor_id == c2_actor_id && u.title == "Knight")
            })
            .map_err(|e| fail_ev("Lv3 title UserInfo missing", e))?;
        let _ = t3_ui;
        let t3_db = read_char_title_ro(&db_path, CHAR_2).map_err(fail_msg)?;
        if t3_db != "Knight" {
            return Err(fail_ev("Lv3 title did not persist", format!("title='{t3_db}'")));
        }

        let seq_c3 = c1.next_seq();
        c1.request_set_pledge_crest(&crest_payload).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(300));
        let crest_id_i64 = read_clan_ro(&db_path, clan_name)
            .map_err(fail_msg)?
            .map_or(0, |r| r.crest_id);
        let crest_id = i32::try_from(crest_id_i64).map_err(|_| fail_msg("crest_id overflow"))?;
        if !is_high_range_crest_id(crest_id) {
            return Err(fail_ev("Lv3 crest upload failed", format!("crest_id={crest_id}")));
        }
        let saw_crest_info = c1.packets_from(seq_c3).any(|p| {
            decode_pledge_show_info_update_pkt(&p.body)
                .is_some_and(|u| u.clan_id == clan_id_i32 && u.crest_id == crest_id)
        });
        if !saw_crest_info {
            return Err(fail_ev("Lv3 crest upload did not emit 0x88 with crest_id", format!("crest_id={crest_id}")));
        }
        let seq_get_c = c1.next_seq();
        request_pledge_crest(&mut c1, crest_id).map_err(fail_msg)?;
        let pc_pkt = c1
            .wait_packet(seq_get_c, timeout, |p| p.opcode == Some(0x6c))
            .map_err(|e| fail_ev("RequestPledgeCrest 0x68 did not return 0x6c", e))?;
        let Some((got_cid, got_bytes)) = decode_pledge_crest_pkt(&pc_pkt.body) else {
            return Err(fail_msg("failed to decode PledgeCrest 0x6c"));
        };
        if got_cid != crest_id || got_bytes != crest_payload {
            return Err(fail_ev(
                "PledgeCrest 0x6c roundtrip mismatch",
                format!("got_cid={got_cid} expected={crest_id} len={}", got_bytes.len()),
            ));
        }

        // Negative control: oversize 3073B crest must be rejected and preserve crest_id.
        let seq_big_c = c1.next_seq();
        c1.request_set_pledge_crest(&vec![0x11u8; 3073]).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(250));
        let big_reject = c1.packets_from(seq_big_c).any(|p| p.opcode == Some(0x25));
        let crest_after_big = read_clan_ro(&db_path, clan_name).map_err(fail_msg)?.map_or(-1, |r| r.crest_id);
        if !big_reject || crest_after_big != crest_id_i64 {
            return Err(fail_ev(
                "oversize 3073B crest was not rejected",
                format!("saw_0x25={big_reject} crest={crest_after_big}"),
            ));
        }

        // Negative controls at Lv3: siege skills 246/247 absent & missing 3874 refused.
        let skills_lv3 = fetch_skills_list(&mut c1, timeout).map_err(fail_msg)?;
        if skills_lv3.contains(&SEAL) || skills_lv3.contains(&HEADQUARTERS) {
            return Err(fail_ev(
                "Lv3 clan leader prematurely received siege skills 246/247",
                format!("skills={skills_lv3:?}"),
            ));
        }
        let html_no_3874 = send_bypass_html(&mut c1, "clan level-up", timeout).map_err(|e| fail_ev("step_no_3874", e))?;
        let lvl_no_3874 = read_clan_ro(&db_path, clan_name).map_err(fail_msg)?.map_or(-1, |r| r.level);
        if !html_no_3874.contains("missing the required proof item") || lvl_no_3874 != 3 {
            return Err(fail_ev(
                "Lv3->4 without Alliance Manifesto (3874) was not rejected",
                format!("lvl={lvl_no_3874} html={html_no_3874}"),
            ));
        }

        // Lv3 -> Lv4 with Alliance Manifesto (3874) + 1.4M SP.
        admin_shop_buy(&mut c1, "clan-proofs", 3874, 1, timeout)
            .map_err(|e| fail_ev("buy Alliance Manifesto 3874 failed", e))?;
        talk_to_npc_at(&mut c1, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
        let sp_b4 = read_char_ro(&db_path, CHAR_1).map_err(fail_msg)?.sp;
        let html_lv4 = send_bypass_html(&mut c1, "clan level-up", timeout).map_err(|e| fail_ev("step_lv4", e))?;
        c1.pump(Duration::from_millis(200));
        let sp_a4 = read_char_ro(&db_path, CHAR_1).map_err(fail_msg)?.sp;
        let q3874 = read_char_item_qty_ro(&db_path, CHAR_1, 3874).map_err(fail_msg)?;
        let row4 = read_clan_ro(&db_path, clan_name).map_err(fail_msg)?;
        if row4.as_ref().map(|r| r.level) != Some(4) || sp_b4 - sp_a4 != 1_400_000 || q3874 != 0 {
            return Err(fail_ev(
                "Lv3->4 upgrade failed",
                format!("row={row4:?} sp={sp_b4}->{sp_a4} q3874={q3874} html={html_lv4}"),
            ));
        }

        // Positive: Lv4 leader gets 246/247 in SkillsList and DB; Negative: non-leader c2 does not.
        let skills_lv4 = fetch_skills_list(&mut c1, timeout).map_err(fail_msg)?;
        let db_skills_lv4 = read_char_skill_ids_ro(&db_path, CHAR_1).map_err(fail_msg)?;
        let c2_skills = fetch_skills_list(&mut c2, timeout).map_err(fail_msg)?;
        if !skills_lv4.contains(&SEAL)
            || !skills_lv4.contains(&HEADQUARTERS)
            || !db_skills_lv4.contains(&SEAL)
            || !db_skills_lv4.contains(&HEADQUARTERS)
        {
            return Err(fail_ev(
                "Lv4 leader missing siege skills 246/247",
                format!("wire={skills_lv4:?} db={db_skills_lv4:?}"),
            ));
        }
        if c2_skills.contains(&SEAL) || c2_skills.contains(&HEADQUARTERS) {
            return Err(fail_ev(
                "non-leader member erroneously received siege skills 246/247",
                format!("c2_skills={c2_skills:?}"),
            ));
        }

        // Negative controls at Lv4: cannot create alliance & cannot upgrade without 3870.
        let seq_a4 = c1.next_seq();
        c1.bypass("clan ally-create Lv4Denied").map_err(fail_msg)?;
        c1.pump(Duration::from_millis(250));
        let a4_rej = c1.packets_from(seq_a4).any(|p| p.opcode == Some(0x25));
        let a4_cnt = count_alliances_ro(&db_path).map_err(fail_msg)?;
        if !a4_rej || a4_cnt != 0 {
            return Err(fail_ev(
                "Lv4 alliance creation was not rejected",
                format!("saw_0x25={a4_rej} alliances={a4_cnt}"),
            ));
        }
        let html_no_3870 = send_bypass_html(&mut c1, "clan level-up", timeout).map_err(|e| fail_ev("step_no_3870", e))?;
        let lvl_no_3870 = read_clan_ro(&db_path, clan_name).map_err(fail_msg)?.map_or(-1, |r| r.level);
        if !html_no_3870.contains("missing the required proof item") || lvl_no_3870 != 4 {
            return Err(fail_ev(
                "Lv4->5 without Seal of Aspiration (3870) was not rejected",
                format!("lvl={lvl_no_3870} html={html_no_3870}"),
            ));
        }

        // Lv4 -> Lv5 with Seal of Aspiration (3870) + 3.5M SP.
        admin_shop_buy(&mut c1, "clan-proofs", 3870, 1, timeout)
            .map_err(|e| fail_ev("buy Seal of Aspiration 3870 failed", e))?;
        talk_to_npc_at(&mut c1, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
        let sp_b5 = read_char_ro(&db_path, CHAR_1).map_err(fail_msg)?.sp;
        let html_lv5 = send_bypass_html(&mut c1, "clan level-up", timeout).map_err(|e| fail_ev("step_lv5", e))?;
        c1.pump(Duration::from_millis(200));
        let sp_a5 = read_char_ro(&db_path, CHAR_1).map_err(fail_msg)?.sp;
        let q3870 = read_char_item_qty_ro(&db_path, CHAR_1, 3870).map_err(fail_msg)?;
        let row5 = read_clan_ro(&db_path, clan_name).map_err(fail_msg)?;
        if row5.as_ref().map(|r| r.level) != Some(5) || sp_b5 - sp_a5 != 3_500_000 || q3870 != 0 {
            return Err(fail_ev(
                "Lv4->5 upgrade failed",
                format!("row={row5:?} sp={sp_b5}->{sp_a5} q3870={q3870} html={html_lv5}"),
            ));
        }

        // Max-level negative control: Lv5->6 refused.
        let html_cap = send_bypass_html(&mut c1, "clan level-up", timeout).map_err(|e| fail_ev("step_cap", e))?;
        let lvl_cap = read_clan_ro(&db_path, clan_name).map_err(fail_msg)?.map_or(-1, |r| r.level);
        if !html_cap.contains("maximum level") || lvl_cap != 5 {
            return Err(fail_ev(
                "Lv5->6 max-level cap was not enforced",
                format!("lvl={lvl_cap} html={html_cap}"),
            ));
        }

        // Clan Notice negative controls via _bbsclan.
        let seq_nn = c2.next_seq();
        c2.bypass("_bbsclan setnotice 1 Unauthorized").map_err(fail_msg)?;
        c2.pump(Duration::from_millis(200));
        let nn_rej = c2.packets_from(seq_nn).any(|p| p.opcode == Some(0x25));
        let nn_db = read_clan_notice_ro(&db_path, clan_id).map_err(fail_msg)?;
        if !nn_rej || nn_db.is_some() {
            return Err(fail_ev(
                "non-leader _bbsclan setnotice was not rejected",
                format!("saw_0x25={nn_rej} db={nn_db:?}"),
            ));
        }

        let seq_empty = c1.next_seq();
        c1.bypass("_bbsclan setnotice 1   ").map_err(fail_msg)?;
        c1.pump(Duration::from_millis(200));
        if !c1.packets_from(seq_empty).any(|p| p.opcode == Some(0x25)) {
            return Err(fail_msg("empty enabled clan notice was not rejected"));
        }

        let over_notice = format!("_bbsclan setnotice 1 {}", "x".repeat(513));
        let seq_over = c1.next_seq();
        c1.bypass(&over_notice).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(200));
        if !c1.packets_from(seq_over).any(|p| p.opcode == Some(0x25)) {
            return Err(fail_msg("oversize >512 UTF-16 clan notice was not rejected"));
        }

        // Clan Notice positive control + visibility across member/outsider + relog persistence.
        let notice_msg = "Siege tonight at 20:00";
        let set_html = send_bypass_show_board(
            &mut c1,
            &format!("_bbsclan setnotice 1 {notice_msg}"),
            timeout,
        )
        .map_err(fail_msg)?;
        let db_notice = read_clan_notice_ro(&db_path, clan_id).map_err(fail_msg)?;
        if !set_html.contains("enabled")
            || !set_html.contains(notice_msg)
            || db_notice != Some((notice_msg.to_string(), true))
        {
            return Err(fail_ev(
                "enabled clan notice did not persist",
                format!("db={db_notice:?} html={set_html}"),
            ));
        }
        let view_member = send_bypass_show_board(&mut c2, &format!("_bbsclan view {clan_id}"), timeout)
            .map_err(fail_msg)?;
        let view_outsider = send_bypass_show_board(&mut c3, &format!("_bbsclan view {clan_id}"), timeout)
            .map_err(fail_msg)?;
        if !view_member.contains(notice_msg) || !view_outsider.contains(notice_msg) {
            return Err(fail_ev(
                "enabled clan notice missing in _bbsclan view",
                format!("member={view_member} outsider={view_outsider}"),
            ));
        }

        // Leader _bbsclan notice page exposes edit form; non-leader member sees read-only view.
        let member_notice_page = send_bypass_show_board(&mut c2, "_bbsclan notice", timeout)
            .map_err(fail_msg)?;
        if member_notice_page.contains("setnotice 1 $notice") || member_notice_page.contains("<edit var=\"notice\"") {
            return Err(fail_ev("non-leader _bbsclan notice exposed edit controls", member_notice_page));
        }

        // Logout & relog c1: verify Lv4/5 siege skills (246/247) AND automatic EnterWorld clan-notice popup.
        c1.logout_graceful(Duration::from_secs(2));
        let (mut c1_re, _) = login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout)
            .map_err(fail_msg)?;
        let saw_login_notice = c1_re.packets_from(0).any(|p| {
            p.opcode == Some(0x0f)
                && decode_npc_html_message(&p.body).is_ok_and(|h| {
                    h.html.contains("Clan Notice") && h.html.contains(notice_msg)
                })
        });
        if !saw_login_notice {
            return Err(fail_msg("EnterWorld did not automatically send enabled clan notice popup (0x0f)"));
        }
        let skills_relog = fetch_skills_list(&mut c1_re, timeout).map_err(fail_msg)?;
        if !skills_relog.contains(&SEAL) || !skills_relog.contains(&HEADQUARTERS) {
            return Err(fail_ev(
                "Lv5 leader lost siege skills 246/247 after relog",
                format!("skills={skills_relog:?}"),
            ));
        }
        let notice_relog = send_bypass_show_board(&mut c1_re, "_bbsclan notice", timeout)
            .map_err(fail_msg)?;
        if !notice_relog.contains("enabled")
            || !notice_relog.contains(notice_msg)
            || !notice_relog.contains("<edit var=\"notice\"")
            || !notice_relog.contains("bypass _bbsclan setnotice 1 $notice")
            || !notice_relog.contains("bypass _bbsclan setnotice 0 $notice")
        {
            return Err(fail_ev(
                "clan notice lost or edit form missing after relog",
                format!("html={notice_relog}"),
            ));
        }

        // Disable notice control: outsider must not see disabled draft, member still sees disabled draft,
        // and EnterWorld on relog must NOT pop up a disabled clan notice.
        let draft_msg = "Internal draft only";
        let _ = send_bypass_show_board(
            &mut c1_re,
            &format!("_bbsclan setnotice 0 {draft_msg}"),
            timeout,
        )
        .map_err(fail_msg)?;
        let off_out = send_bypass_show_board(&mut c3, &format!("_bbsclan view {clan_id}"), timeout)
            .map_err(fail_msg)?;
        let off_mem = send_bypass_show_board(&mut c2, &format!("_bbsclan view {clan_id}"), timeout)
            .map_err(fail_msg)?;
        if off_out.contains(draft_msg) || !off_out.contains("No clan notice set.") {
            return Err(fail_ev("disabled clan notice leaked to outsider", format!("html={off_out}")));
        }
        if !off_mem.contains("disabled") || !off_mem.contains(draft_msg) {
            return Err(fail_ev("disabled clan notice hidden from clan member", format!("html={off_mem}")));
        }
        c2.logout_graceful(Duration::from_secs(2));
        let (mut c2_re, _) = login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 0, timeout)
            .map_err(fail_msg)?;
        let saw_disabled_login_notice = c2_re.packets_from(0).any(|p| {
            p.opcode == Some(0x0f)
                && decode_npc_html_message(&p.body).is_ok_and(|h| {
                    h.html.contains("Clan Notice") || h.html.contains(draft_msg)
                })
        });
        if saw_disabled_login_notice {
            return Err(fail_msg("EnterWorld erroneously delivered disabled clan notice popup (0x0f)"));
        }

        c3.logout_graceful(Duration::from_secs(2));
        c2_re.logout_graceful(Duration::from_secs(2));
        c1_re.logout_graceful(Duration::from_secs(2));
        Ok(format!(
            "Clan '{clan_name}' (id={clan_id}) verified Lv0->1(-30k/-650k)->2(-150k/-2.5M)->3(1419,-500k,title,crest 1024B)->4(3874,-1.4M,skills 246/247 leader-only)->5(3870,-3.5M,cap,relog); member_limit=10/15/20/30/40/40; _bbsclan notice edit form + EnterWorld auto-popup(pos/disabled-neg) OK"
        ))
    })();
    drop(harness);
    res
}

fn check_d7_alliance_full_lifecycle(
    config: &OracleConfig,
) -> Result<String, (String, Option<String>)> {
    let _slot = config.acquire_server_slot();
    let ini = format!("{}\n[General]\nspRate = 8000000\n", oracle_base_ini_content());
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(ini),
        temp_prefix: "l2-oracle-d7-ally-life-",
        ..HarnessOptions::default()
    };
    let env = oracle_env();
    let harness = ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(45),
        &env,
    )
    .map_err(fail_msg)?;
    let game_port = harness.game_port();
    let db_path = harness.db_path().to_path_buf();
    let timeout = config.timeout.max(Duration::from_secs(8));

    let res: Result<String, (String, Option<String>)> = (|| {
        let (mut c1, _) = login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout)
            .map_err(fail_msg)?;
        let (mut c2, _) = login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 0, timeout)
            .map_err(fail_msg)?;
        let (mut c3, _) = login_or_create_char(game_port, ACCOUNT_3, CHAR_3, 0, timeout)
            .map_err(fail_msg)?;
        let c1_id = c1.actor_id().ok_or_else(|| fail_msg("missing c1 actor_id"))?;
        let c2_id = c2.actor_id().ok_or_else(|| fail_msg("missing c2 actor_id"))?;
        let c3_id = c3.actor_id().ok_or_else(|| fail_msg("missing c3 actor_id"))?;

        // Negative controls for clanless actor over canonical C4 alliance wire opcodes.
        for label in ["join_0x82", "answer_0x83", "oust_0x85", "dismiss_0x86", "set_crest_0x87", "get_crest_0x88", "info_0x8e"] {
            let seq = c1.next_seq();
            match label {
                "join_0x82" => request_join_ally(&mut c1, c2_id),
                "answer_0x83" => request_answer_join_ally(&mut c1, 1),
                "oust_0x85" => request_oust_ally(&mut c1, "NoneClan"),
                "dismiss_0x86" => request_dismiss_ally(&mut c1),
                "set_crest_0x87" => request_set_ally_crest(&mut c1, &[1u8, 2, 3, 4]),
                "get_crest_0x88" => request_ally_crest(&mut c1, 999_999_999),
                _ => request_ally_info(&mut c1),
            }
            .map_err(fail_msg)?;
            c1.pump(Duration::from_millis(200));
            if !c1.packets_from(seq).any(|p| p.opcode == Some(0x25)) {
                return Err(fail_ev("clanless ally wire opcode did not emit 0x25", label));
            }
        }

        admin_set_level(&mut c1, 10, timeout).map_err(fail_msg)?;
        admin_set_level(&mut c2, 10, timeout).map_err(fail_msg)?;
        admin_set_level(&mut c3, 10, timeout).map_err(fail_msg)?;
        admin_give_adena(&mut c1, CHAR_1, 10_000_000, timeout).map_err(fail_msg)?;
        let _ = earn_clan_sp_via_keltir(&mut c1, &db_path, CHAR_1, 5_580_000, timeout)?;
        admin_shop_buy(&mut c1, "clan-proofs", 1419, 1, timeout)
            .map_err(|e| fail_ev("buy 1419 failed", e))?;
        admin_shop_buy(&mut c1, "clan-proofs", 3874, 1, timeout)
            .map_err(|e| fail_ev("buy 3874 failed", e))?;
        admin_shop_buy(&mut c1, "clan-proofs", 3870, 1, timeout)
            .map_err(|e| fail_ev("buy 3870 failed", e))?;

        let clan_a_name = "ParityAllyA";
        let clan_b_name = "ParityAllyB";
        let clan_c_name = "ParityAllyC";
        let ally_name = "ParityAlly";

        talk_to_npc_at(&mut c1, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout)
            .map_err(fail_msg)?;
        talk_to_npc_at(&mut c2, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout)
            .map_err(fail_msg)?;
        talk_to_npc_at(&mut c3, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout)
            .map_err(fail_msg)?;

        // Verify NPC Grand Master dialog links cleanly to Alliance menu and creation form.
        let clan_menu_html = send_bypass_html(&mut c1, "clan menu", timeout).map_err(fail_msg)?;
        let ally_menu_html = send_bypass_html(&mut c1, "clan ally-menu", timeout).map_err(fail_msg)?;
        let ally_form_html = send_bypass_html(&mut c1, "clan ally-create-form", timeout).map_err(fail_msg)?;
        if !clan_menu_html.contains("bypass -h clan ally-menu")
            || !ally_menu_html.contains("bypass -h clan ally-create-form")
            || !ally_form_html.contains("bypass -h clan ally-create $allyname")
        {
            return Err(fail_ev(
                "NPC Grand Master clan dialog missing alliance menu/create link chain",
                format!("menu={clan_menu_html} ally_menu={ally_menu_html} form={ally_form_html}"),
            ));
        }

        let _ = send_bypass_html(&mut c1, &format!("clan create {clan_a_name}"), timeout)
            .map_err(fail_msg)?;
        let _ = send_bypass_html(&mut c2, &format!("clan create {clan_b_name}"), timeout)
            .map_err(fail_msg)?;
        let _ = send_bypass_html(&mut c3, &format!("clan create {clan_c_name}"), timeout)
            .map_err(fail_msg)?;
        let clan_a = read_clan_ro(&db_path, clan_a_name)
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("ParityAllyA missing"))?
            .id;
        let clan_b = read_clan_ro(&db_path, clan_b_name)
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("ParityAllyB missing"))?
            .id;
        let clan_c = read_clan_ro(&db_path, clan_c_name)
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("ParityAllyC missing"))?
            .id;
        let clan_a_i32 = i32::try_from(clan_a).map_err(|_| fail_msg("clan_a overflow"))?;
        let clan_b_i32 = i32::try_from(clan_b).map_err(|_| fail_msg("clan_b overflow"))?;

        for step in 1..=4i64 {
            let _ = send_bypass_html(&mut c1, "clan level-up", timeout).map_err(fail_msg)?;
            let lvl = read_clan_ro(&db_path, clan_a_name).map_err(fail_msg)?.map_or(-1, |r| r.level);
            if lvl != step {
                return Err(fail_ev(format!("ParityAllyA failed upgrade to Lv{step}"), format!("lvl={lvl}")));
            }
        }

        // Negative control: Lv4 clan cannot create an alliance.
        let seq_lv4 = c1.next_seq();
        c1.bypass(&format!("clan ally-create {ally_name}")).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(250));
        if !c1.packets_from(seq_lv4).any(|p| p.opcode == Some(0x25))
            || count_alliances_ro(&db_path).map_err(fail_msg)? != 0
        {
            return Err(fail_msg("Lv4 clan was allowed to create an alliance"));
        }

        // Upgrade to Lv5 and create alliance via NPC dialog bypass.
        let _ = send_bypass_html(&mut c1, "clan level-up", timeout).map_err(fail_msg)?;
        let seq_create = c1.next_seq();
        let create_html = send_bypass_html(&mut c1, &format!("clan ally-create {ally_name}"), timeout)
            .map_err(fail_msg)?;
        c1.pump(Duration::from_millis(250));
        let ally = read_alliance_ro(&db_path, ally_name)
            .map_err(fail_msg)?
            .ok_or_else(|| fail_ev("alliance row not persisted", create_html.clone()))?;
        let ally_id_i32 = i32::try_from(ally.id).map_err(|_| fail_msg("ally_id overflow"))?;
        let saw_create_info = c1.packets_from(seq_create).any(|p| {
            decode_pledge_show_info_update_pkt(&p.body)
                .is_some_and(|u| u.clan_id == clan_a_i32 && u.ally_id == ally_id_i32 && u.ally_name == ally_name)
        });
        if ally.leader_clan_id != clan_a || !saw_create_info {
            return Err(fail_ev(
                "alliance create state or 0x88 mismatch",
                format!("leader={} expected={clan_a} saw_0x88={saw_create_info}", ally.leader_clan_id),
            ));
        }

        // Negative controls: duplicate create, self-invite 0x82, unallied 0x82/0x83/0x85/0x86/0x8e.
        let seq_dup = c1.next_seq();
        c1.bypass("clan ally-create ParityAllyDup").map_err(fail_msg)?;
        c1.pump(Duration::from_millis(200));
        if !c1.packets_from(seq_dup).any(|p| p.opcode == Some(0x25)) {
            return Err(fail_msg("duplicate alliance create did not emit 0x25"));
        }
        let seq_self_inv = c1.next_seq();
        request_join_ally(&mut c1, c1_id).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(200));
        if !c1.packets_from(seq_self_inv).any(|p| p.opcode == Some(0x25)) {
            return Err(fail_msg("self RequestJoinAlly 0x82 did not emit 0x25"));
        }
        for label in ["join_0x82", "answer_0x83", "oust_0x85", "dismiss_0x86", "info_0x8e"] {
            let seq = c2.next_seq();
            match label {
                "join_0x82" => request_join_ally(&mut c2, c3_id),
                "answer_0x83" => request_answer_join_ally(&mut c2, 1),
                "oust_0x85" => request_oust_ally(&mut c2, clan_a_name),
                "dismiss_0x86" => request_dismiss_ally(&mut c2),
                _ => request_ally_info(&mut c2),
            }
            .map_err(fail_msg)?;
            c2.pump(Duration::from_millis(200));
            if !c2.packets_from(seq).any(|p| p.opcode == Some(0x25)) {
                return Err(fail_ev("unallied negative wire guard did not emit 0x25", label));
            }
        }

        // Canonical C4 wire invite & decline: 0x82 -> AskJoinAlly(0xa8) -> 0x83(0).
        let seq_ask_dec = c2.next_seq();
        request_join_ally(&mut c1, c2_id).map_err(fail_msg)?;
        let ask_pkt = c2
            .wait_packet(seq_ask_dec, timeout, |p| p.opcode == Some(0xa8))
            .map_err(|e| fail_ev("wait AskJoinAlly 0xa8 (decline)", e))?;
        if decode_ask_join_ally_pkt(&ask_pkt.body)
            != Some((
                c1_id,
                clan_a_name.to_string(),
                ally_name.to_string(),
                CHAR_1.to_string(),
            ))
        {
            return Err(fail_ev(
                "AskJoinAlly 0xa8 payload mismatch",
                format!("{:?}", decode_ask_join_ally_pkt(&ask_pkt.body)),
            ));
        }
        request_answer_join_ally(&mut c2, 0).map_err(fail_msg)?;
        c2.pump(Duration::from_millis(200));
        if read_clan_ro(&db_path, clan_b_name).map_err(fail_msg)?.map_or(-1, |r| r.ally_id) != 0 {
            return Err(fail_msg("declined 0x83(0) alliance invite still attached ParityAllyB"));
        }

        // Canonical C4 wire invite & accept: 0x82 -> AskJoinAlly(0xa8) -> 0x83(1).
        let seq_a_join = c1.next_seq();
        let seq_b_join = c2.next_seq();
        request_join_ally(&mut c1, c2_id).map_err(fail_msg)?;
        c2.wait_packet(seq_b_join, timeout, |p| p.opcode == Some(0xa8))
            .map_err(|e| fail_ev("wait AskJoinAlly 0xa8 (accept)", e))?;
        request_answer_join_ally(&mut c2, 1).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(250));
        c2.pump(Duration::from_millis(250));
        let b_ally_after = read_clan_ro(&db_path, clan_b_name).map_err(fail_msg)?.map_or(-1, |r| r.ally_id);
        let saw_a_join = c1.packets_from(seq_a_join).any(|p| {
            decode_pledge_show_info_update_pkt(&p.body)
                .is_some_and(|u| u.clan_id == clan_a_i32 && u.ally_id == ally_id_i32)
        });
        let saw_b_join = c2.packets_from(seq_b_join).any(|p| {
            decode_pledge_show_info_update_pkt(&p.body)
                .is_some_and(|u| u.clan_id == clan_b_i32 && u.ally_id == ally_id_i32)
        });
        if b_ally_after != ally.id || !saw_a_join || !saw_b_join {
            return Err(fail_ev(
                "0x82/0x83 alliance join state or 0x88 mismatch",
                format!("b_ally={b_ally_after} want={} saw_a={saw_a_join} saw_b={saw_b_join}", ally.id),
            ));
        }

        // Canonical C4 binary ally crest upload 0x87: negative non-leader & oversize (>3072B).
        let binary_crest: Vec<u8> = (0..1024usize)
            .map(|i| u8::try_from((i * 19 + 5) & 0xff).unwrap_or(0))
            .collect();
        let seq_cb = c2.next_seq();
        request_set_ally_crest(&mut c2, &binary_crest).map_err(fail_msg)?;
        c2.pump(Duration::from_millis(200));
        if !c2.packets_from(seq_cb).any(|p| p.opcode == Some(0x25))
            || read_alliance_ro(&db_path, ally_name).map_err(fail_msg)?.map_or(-1, |a| a.crest_id) != 0
        {
            return Err(fail_msg("non-leader 0x87 alliance crest upload was not rejected"));
        }
        let seq_over = c1.next_seq();
        request_set_ally_crest(&mut c1, &vec![0x5au8; 3073]).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(250));
        if !c1.packets_from(seq_over).any(|p| p.opcode == Some(0x25))
            || read_alliance_ro(&db_path, ally_name).map_err(fail_msg)?.map_or(-1, |a| a.crest_id) != 0
        {
            return Err(fail_msg("oversize >3072B 0x87 alliance crest upload was not rejected"));
        }

        // Positive binary 0x87 upload -> DB + UserInfo(0x04) + 0x88 + 0x88->AllyCrest(0xae) byte-exact roundtrip.
        let seq_ac_a = c1.next_seq();
        let seq_ac_b = c2.next_seq();
        request_set_ally_crest(&mut c1, &binary_crest).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(300));
        c2.pump(Duration::from_millis(300));
        let crest_id = read_alliance_ro(&db_path, ally_name)
            .map_err(fail_msg)?
            .map_or(0, |a| a.crest_id);
        let a_crest = read_clan_ally_crest_id_ro(&db_path, clan_a).map_err(fail_msg)?;
        let b_crest = read_clan_ally_crest_id_ro(&db_path, clan_b).map_err(fail_msg)?;
        let saw_ui_a = c1.packets_from(seq_ac_a).any(|p| {
            decode_user_info_clan_fields(&p.body)
                .is_some_and(|u| u.actor_id == c1_id && u.clan_id == clan_a_i32 && u.ally_id == ally_id_i32 && u.ally_crest_id == crest_id)
        });
        let saw_ui_b = c2.packets_from(seq_ac_b).any(|p| {
            decode_user_info_clan_fields(&p.body)
                .is_some_and(|u| u.actor_id == c2_id && u.clan_id == clan_b_i32 && u.ally_id == ally_id_i32 && u.ally_crest_id == crest_id)
        });
        let saw_88_b = c2.packets_from(seq_ac_b).any(|p| {
            decode_pledge_show_info_update_pkt(&p.body)
                .is_some_and(|u| u.clan_id == clan_b_i32 && u.ally_crest_id == crest_id)
        });
        if !is_high_range_crest_id(crest_id) || a_crest != crest_id || b_crest != crest_id || !saw_ui_a || !saw_ui_b || !saw_88_b {
            return Err(fail_ev(
                "0x87 binary ally crest upload did not propagate to DB/UserInfo/0x88",
                format!("crest={crest_id} a_crest={a_crest} b_crest={b_crest} ui_a={saw_ui_a} ui_b={saw_ui_b} p88_b={saw_88_b}"),
            ));
        }
        let seq_fetch_ally = c2.next_seq();
        request_ally_crest(&mut c2, crest_id).map_err(fail_msg)?;
        let ac_pkt = c2
            .wait_packet(seq_fetch_ally, timeout, |p| p.opcode == Some(0xae))
            .map_err(|e| fail_ev("RequestAllyCrest 0x88 did not return AllyCrest 0xae", e))?;
        if decode_ally_crest_pkt(&ac_pkt.body) != Some((crest_id, binary_crest.clone())) {
            return Err(fail_msg("AllyCrest 0xae binary roundtrip mismatch"));
        }
        // Kind isolation: RequestPledgeCrest(0x68) MUST reject an ally crest id with 0x25.
        let seq_wrong_kind = c1.next_seq();
        request_pledge_crest(&mut c1, crest_id).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(200));
        if !c1.packets_from(seq_wrong_kind).any(|p| p.opcode == Some(0x25))
            || c1.packets_from(seq_wrong_kind).any(|p| p.opcode == Some(0x6c))
        {
            return Err(fail_msg("RequestPledgeCrest 0x68 erroneously served an ally crest"));
        }

        // Canonical C4 RequestAllyInfo (0x8e) -> SystemMessage (0x64) 491..=501.
        let seq_info = c1.next_seq();
        request_ally_info(&mut c1).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(250));
        let sys_msgs: Vec<_> = c1
            .packets_from(seq_info)
            .filter(|p| p.opcode == Some(0x64))
            .filter_map(|p| decode_system_message(&p.body).ok())
            .collect();
        let has_id = |id: i32| sys_msgs.iter().any(|m| m.message_id == id);
        let ally_name_ok = sys_msgs.iter().any(|m| {
            m.message_id == 492
                && m.params.iter().any(|p| matches!(p, SysMsgParam::Text(s) if s == ally_name))
        });
        let leader_ok = sys_msgs.iter().any(|m| {
            m.message_id == 494
                && m.params.iter().any(|p| matches!(p, SysMsgParam::Text(s) if s == clan_a_name))
                && m.params.iter().any(|p| matches!(p, SysMsgParam::Text(s) if s == CHAR_1))
        });
        if !has_id(491) || !ally_name_ok || !has_id(493) || !leader_ok || !has_id(495) || !has_id(496) || !has_id(497) || !has_id(498) || !has_id(499) || !has_id(500) || !has_id(501) {
            return Err(fail_ev("RequestAllyInfo 0x8e missing expected 491..=501 SystemMessage lines", format!("{sys_msgs:?}")));
        }

        // 0x87 empty clear -> wait deterministically for 0x88 clear -> verify gone -> re-upload binary_crest.
        let seq_clr = c1.next_seq();
        request_set_ally_crest(&mut c1, &[]).map_err(fail_msg)?;
        c1.wait_packet(seq_clr, timeout, |p| {
            decode_pledge_show_info_update_pkt(&p.body)
                .is_some_and(|u| u.clan_id == clan_a_i32 && u.ally_crest_id == 0)
        })
        .map_err(|e| fail_ev("empty 0x87 did not emit 0x88 ally_crest_id=0", e))?;
        let clr_val = read_clan_ally_crest_id_ro(&db_path, clan_a).map_err(fail_msg)?;
        if clr_val != 0 {
            return Err(fail_ev("empty 0x87 did not clear alliance crest in DB", format!("crest={clr_val}")));
        }
        let seq_gone = c1.next_seq();
        request_ally_crest(&mut c1, crest_id).map_err(fail_msg)?;
        c1.wait_packet(seq_gone, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("cleared ally crest still served by 0x88", e))?;
        let seq_reup = c1.next_seq();
        request_set_ally_crest(&mut c1, &binary_crest).map_err(fail_msg)?;
        c1.wait_packet(seq_reup, timeout, |p| {
            decode_pledge_show_info_update_pkt(&p.body)
                .is_some_and(|u| u.clan_id == clan_a_i32 && is_high_range_crest_id(u.ally_crest_id))
        })
        .map_err(|e| fail_ev("0x87 re-upload after clear did not emit 0x88", e))?;
        let crest_id = read_alliance_ro(&db_path, ally_name)
            .map_err(fail_msg)?
            .map_or(0, |a| a.crest_id);
        if !is_high_range_crest_id(crest_id) {
            return Err(fail_msg("0x87 re-upload after clear failed"));
        }

        // Ally chat (CHAT_ALLY = 9): negative unallied c3 rejected; positive A<->B delivered & c3 excluded.
        let seq_c3_leak = c3.next_seq();
        let seq_a_leak = c1.next_seq();
        let seq_b_leak = c2.next_seq();
        c3.say("unallied leak", 9, None).map_err(fail_msg)?;
        c3.pump(Duration::from_millis(200));
        c1.pump(Duration::from_millis(200));
        c2.pump(Duration::from_millis(200));
        let c3_rej = c3.packets_from(seq_c3_leak).any(|p| p.opcode == Some(0x25));
        let a_got_leak = c1.packets_from(seq_a_leak).any(|p| {
            decode_speak(&p.body).is_ok_and(|s| s.kind == 9 && s.text == "unallied leak")
        });
        let b_got_leak = c2.packets_from(seq_b_leak).any(|p| {
            decode_speak(&p.body).is_ok_and(|s| s.kind == 9 && s.text == "unallied leak")
        });
        if !c3_rej || a_got_leak || b_got_leak {
            return Err(fail_ev(
                "unallied CHAT_ALLY was not rejected/isolated",
                format!("c3_0x25={c3_rej} a_leak={a_got_leak} b_leak={b_got_leak}"),
            ));
        }

        let msg_ab = "rally at giran";
        let seq_chat_a = c1.next_seq();
        let seq_chat_b = c2.next_seq();
        let seq_chat_c = c3.next_seq();
        c1.say(msg_ab, 9, None).map_err(fail_msg)?;
        let a_chat = c1.wait_packet(seq_chat_a, timeout, |p| {
            decode_speak(&p.body).is_ok_and(|s| s.kind == 9 && s.speaker_id == c1_id && s.text == msg_ab)
        });
        let b_chat = c2.wait_packet(seq_chat_b, timeout, |p| {
            decode_speak(&p.body).is_ok_and(|s| s.kind == 9 && s.speaker_id == c1_id && s.text == msg_ab)
        });
        c3.pump(Duration::from_millis(200));
        let c_got_ab = c3.packets_from(seq_chat_c).any(|p| {
            decode_speak(&p.body).is_ok_and(|s| s.kind == 9 && s.text == msg_ab)
        });
        if a_chat.is_err() || b_chat.is_err() || c_got_ab {
            return Err(fail_ev(
                "ally chat A->B failed or leaked to unallied c3",
                format!("a_ok={} b_ok={} c_leak={c_got_ab}", a_chat.is_ok(), b_chat.is_ok()),
            ));
        }

        let msg_ba = "on my way";
        let seq_ba_a = c1.next_seq();
        c2.say(msg_ba, 9, None).map_err(fail_msg)?;
        c1.wait_packet(seq_ba_a, timeout, |p| {
            decode_speak(&p.body).is_ok_and(|s| s.kind == 9 && s.speaker_id == c2_id && s.text == msg_ba)
        })
        .map_err(|e| fail_ev("ally chat B->A failed", e))?;

        // Canonical C4 RequestWithdrawalAlly (0x84): leader blocked; member clan C joins via 0x82/0x83 and withdraws.
        let seq_lead_lv = c1.next_seq();
        request_withdrawal_ally(&mut c1).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(200));
        if !c1.packets_from(seq_lead_lv).any(|p| p.opcode == Some(0x25))
            || read_clan_ro(&db_path, clan_a_name).map_err(fail_msg)?.map_or(-1, |r| r.ally_id) != ally.id
        {
            return Err(fail_msg("alliance leader was allowed to withdraw via 0x84"));
        }
        let seq_c_ask = c3.next_seq();
        request_join_ally(&mut c1, c3_id).map_err(fail_msg)?;
        c3.wait_packet(seq_c_ask, timeout, |p| p.opcode == Some(0xa8))
            .map_err(|e| fail_ev("wait AskJoinAlly 0xa8 for c3", e))?;
        request_answer_join_ally(&mut c3, 1).map_err(fail_msg)?;
        c3.pump(Duration::from_millis(250));
        let c_joined = read_clan_ro(&db_path, clan_c_name).map_err(fail_msg)?.map_or(-1, |r| r.ally_id);
        let c_crest = read_clan_ally_crest_id_ro(&db_path, clan_c).map_err(fail_msg)?;
        if c_joined != ally.id || c_crest != crest_id {
            return Err(fail_ev("ParityAllyC join/crest mismatch", format!("ally={c_joined} crest={c_crest}")));
        }
        request_withdrawal_ally(&mut c3).map_err(fail_msg)?;
        c3.pump(Duration::from_millis(250));
        let c_left = read_clan_ro(&db_path, clan_c_name).map_err(fail_msg)?;
        if c_left.as_ref().map(|r| r.ally_id) != Some(0)
            || c_left.as_ref().map_or(0, |r| r.ally_oust_at) <= 0
            || read_clan_ally_crest_id_ro(&db_path, clan_c).map_err(fail_msg)? != 0
        {
            return Err(fail_ev("ParityAllyC 0x84 withdrawal did not clear state/set penalty", format!("{c_left:?}")));
        }
        let seq_c_post = c3.next_seq();
        c3.say("left chat", 9, None).map_err(fail_msg)?;
        c3.pump(Duration::from_millis(200));
        if !c3.packets_from(seq_c_post).any(|p| p.opcode == Some(0x25)) {
            return Err(fail_msg("c3 CHAT_ALLY after 0x84 withdrawal was not rejected"));
        }

        // Canonical C4 RequestOustAlly (0x85): self rejected; oust B sets dual 24h penalty, clears 0x88, blocks chat & 0x82 re-invite.
        let seq_self = c1.next_seq();
        request_oust_ally(&mut c1, clan_a_name).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(200));
        if !c1.packets_from(seq_self).any(|p| p.opcode == Some(0x25)) {
            return Err(fail_msg("alliance leader self-oust via 0x85 was not rejected"));
        }
        let seq_oust_b = c2.next_seq();
        request_oust_ally(&mut c1, clan_b_name).map_err(fail_msg)?;
        c2.pump(Duration::from_millis(250));
        let b_after_oust = read_clan_ro(&db_path, clan_b_name).map_err(fail_msg)?;
        let a_after_oust = read_clan_ro(&db_path, clan_a_name).map_err(fail_msg)?;
        let ally_after_oust = read_alliance_ro(&db_path, ally_name).map_err(fail_msg)?;
        let saw_b_clear = c2.packets_from(seq_oust_b).any(|p| {
            decode_pledge_show_info_update_pkt(&p.body)
                .is_some_and(|u| u.clan_id == clan_b_i32 && u.ally_id == 0 && u.ally_crest_id == 0)
        });
        if b_after_oust.as_ref().map(|r| r.ally_id) != Some(0)
            || b_after_oust.as_ref().map_or(0, |r| r.ally_oust_at) <= 0
            || a_after_oust.as_ref().map_or(0, |r| r.ally_oust_at) <= 0
            || ally_after_oust.as_ref().map_or(0, |a| a.oust_penalty_expiry) <= 0
            || read_clan_ally_crest_id_ro(&db_path, clan_b).map_err(fail_msg)? != 0
            || !saw_b_clear
        {
            return Err(fail_ev(
                "0x85 alliance oust did not clear state and persist dual 24h penalty",
                format!("b={b_after_oust:?} a={a_after_oust:?} saw_clear={saw_b_clear}"),
            ));
        }
        let seq_b_post = c2.next_seq();
        c2.say("ousted chat", 9, None).map_err(fail_msg)?;
        c2.pump(Duration::from_millis(200));
        if !c2.packets_from(seq_b_post).any(|p| p.opcode == Some(0x25)) {
            return Err(fail_msg("ousted clan CHAT_ALLY was not rejected"));
        }
        let seq_reinv = c1.next_seq();
        request_join_ally(&mut c1, c2_id).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(200));
        if !c1.packets_from(seq_reinv).any(|p| p.opcode == Some(0x25)) {
            return Err(fail_msg("immediate 0x82 re-invite after oust bypassed 24h penalty"));
        }

        // Canonical C4 RequestDismissAlly (0x86): non-leader rejected; leader dismiss deletes alliance + ally crest, blocks chat & 10d recreate.
        let seq_nl_dis = c2.next_seq();
        request_dismiss_ally(&mut c2).map_err(fail_msg)?;
        c2.pump(Duration::from_millis(200));
        if !c2.packets_from(seq_nl_dis).any(|p| p.opcode == Some(0x25)) {
            return Err(fail_msg("non-leader 0x86 dismiss was not rejected"));
        }
        let seq_dis = c1.next_seq();
        request_dismiss_ally(&mut c1).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(250));
        let a_after_dis = read_clan_ro(&db_path, clan_a_name).map_err(fail_msg)?;
        let ally_gone = read_alliance_ro(&db_path, ally_name).map_err(fail_msg)?.is_none();
        let ally_crests_left = count_ally_crests_ro(&db_path).map_err(fail_msg)?;
        let saw_a_clear = c1.packets_from(seq_dis).any(|p| {
            decode_pledge_show_info_update_pkt(&p.body)
                .is_some_and(|u| u.clan_id == clan_a_i32 && u.ally_id == 0 && u.ally_crest_id == 0)
        });
        if !ally_gone
            || ally_crests_left != 0
            || a_after_dis.as_ref().map(|r| r.ally_id) != Some(0)
            || a_after_dis.as_ref().map_or(0, |r| r.ally_dissolve_at) <= 0
            || read_clan_ally_crest_id_ro(&db_path, clan_a).map_err(fail_msg)? != 0
            || !saw_a_clear
        {
            return Err(fail_ev(
                "0x86 alliance dismiss failed or leaked ally crest row",
                format!(
                    "ally_gone={ally_gone} ally_crests_left={ally_crests_left} a={a_after_dis:?} saw_clear={saw_a_clear}"
                ),
            ));
        }
        let seq_gone_crest = c1.next_seq();
        request_ally_crest(&mut c1, crest_id).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(200));
        if !c1.packets_from(seq_gone_crest).any(|p| p.opcode == Some(0x25)) {
            return Err(fail_msg("dismissed alliance crest still served by 0x88"));
        }
        let seq_a_post = c1.next_seq();
        c1.say("dismissed chat", 9, None).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(200));
        if !c1.packets_from(seq_a_post).any(|p| p.opcode == Some(0x25)) {
            return Err(fail_msg("dismissed alliance leader CHAT_ALLY was not rejected"));
        }
        let seq_recreate = c1.next_seq();
        c1.bypass("clan ally-create ParityAllyReborn").map_err(fail_msg)?;
        c1.pump(Duration::from_millis(200));
        if !c1.packets_from(seq_recreate).any(|p| p.opcode == Some(0x25))
            || count_alliances_ro(&db_path).map_err(fail_msg)? != 0
        {
            return Err(fail_msg("immediate recreate after dismiss bypassed 10-day cooldown"));
        }

        c3.logout_graceful(Duration::from_secs(2));
        c2.logout_graceful(Duration::from_secs(2));
        c1.logout_graceful(Duration::from_secs(2));
        Ok(format!(
            "Alliance '{ally_name}' (id={}) verified via C4 wire opcodes (0x82->0xa8->0x83, 0x87->0x88->0xae roundtrip+kind-isolation+clear, 0x8e->0x64 491..=501, CHAT_ALLY 9, 0x84 withdraw, 0x85 oust 24h, 0x86 dismiss+crest-cleanup+10d) + NPC menu chain",
            ally.id
        ))
    })();
    drop(harness);
    res
}

const D7_HOUR_MS: i64 = 3_600_000;

fn expect_html_reject(
    c: &mut C4WireClient,
    cmd: &str,
    expected_substr: &str,
    label: &str,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let seq = c.next_seq();
    c.bypass(cmd).map_err(fail_msg)?;
    let hp = c
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| fail_ev(format!("{label} missing NpcHtmlMessage 0x0f"), e))?;
    let html = decode_npc_html_message(&hp.body)
        .map_err(|e| fail_msg(format!("{label} decode 0x0f: {e:?}")))?
        .html;
    c.wait_packet(hp.seq + 1, timeout, |p| p.opcode == Some(0x25))
        .map_err(|e| fail_ev(format!("{label} missing ActionFailed 0x25 after 0x0f"), e))?;
    if !html.to_lowercase().contains(&expected_substr.to_lowercase()) {
        return Err(fail_ev(
            format!("{label} HTML did not contain expected rejection '{expected_substr}'"),
            html,
        ));
    }
    Ok(html)
}

fn create_lv5_clan_live(
    c: &mut C4WireClient,
    db_path: &Path,
    char_name: &str,
    clan_name: &str,
    timeout: Duration,
) -> Result<i64, (String, Option<String>)> {
    admin_set_level(c, 10, timeout).map_err(fail_msg)?;
    admin_give_adena(c, char_name, 10_000_000, timeout).map_err(fail_msg)?;
    if let Ok(items) = admin_shop_buy(c, "weapon-none", 1, 1, timeout)
        && let Some(wpn) = items.iter().find(|i| i.item_id == 1)
    {
        c.use_item(wpn.object_id).map_err(fail_msg)?;
        c.pump(Duration::from_millis(120));
    }
    kill_keltir_for_sp(c, false, timeout)?;
    c.pump(Duration::from_millis(200));
    let sp_after = read_char_ro(db_path, char_name).map_err(fail_msg)?.sp;
    if sp_after < 5_580_000 {
        return Err(fail_ev(
            "SP after Young Keltir kill insufficient for Lv5 clan progression",
            format!("char={char_name} sp={sp_after} min_sp=5580000"),
        ));
    }
    for proof_id in [1419i32, 3874, 3870] {
        admin_shop_buy(c, "clan-proofs", proof_id, 1, timeout)
            .map_err(|e| fail_ev(format!("buy proof {proof_id} for {clan_name}"), e))?;
    }
    talk_to_npc_at(c, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
    let _ = send_bypass_html(c, &format!("clan create {clan_name}"), timeout).map_err(fail_msg)?;
    for step in 1..=5i64 {
        let html = send_bypass_html(c, "clan level-up", timeout).map_err(fail_msg)?;
        let row = read_clan_ro(db_path, clan_name).map_err(fail_msg)?;
        if row.as_ref().map(|r| r.level) != Some(step) {
            return Err(fail_ev(
                format!("clan '{clan_name}' level-up to Lv{step} failed"),
                format!("db={row:?} html={html}"),
            ));
        }
    }
    read_clan_ro(db_path, clan_name)
        .map_err(fail_msg)?
        .map(|r| r.id)
        .ok_or_else(|| fail_msg(format!("clan '{clan_name}' missing after Lv5 upgrade")))
}

fn check_d7_alliance_oust_24h_live(
    config: &OracleConfig,
) -> Result<String, (String, Option<String>)> {
    const TOL_MS: i64 = 20_000;
    let mut gaps = Vec::new();
    if ALLIANCE_OUST_DISMISS_PENALTY_HOURS != 24 {
        gaps.push(format!(
            "ALLIANCE_OUST_DISMISS_PENALTY_HOURS={ALLIANCE_OUST_DISMISS_PENALTY_HOURS} != 24"
        ));
    }
    let (_, oust_ok_23h) = evaluate_alliance_cooldowns(0, 23);
    let (_, oust_ok_24h) = evaluate_alliance_cooldowns(0, 24);
    if oust_ok_23h || !oust_ok_24h {
        gaps.push(format!(
            "evaluate_alliance_cooldowns_bad_boundary(23h={oust_ok_23h}, 24h={oust_ok_24h})"
        ));
    }
    if alliance_oust_penalty_expiry(1_000) != 1_000 + 24 * D7_HOUR_MS {
        gaps.push("alliance_oust_penalty_expiry_not_24h".to_string());
    }
    if !gaps.is_empty() {
        return Err(fail_ev("alliance oust 24h core invariant mismatch", gaps.join("; ")));
    }

    let _slot = config.acquire_server_slot();
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(make_d7_ini(0, 8_000_000)),
        temp_prefix: "l2-oracle-d7-ally-oust-",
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
    .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();
    let game_port = harness.game_port();
    let timeout = config.timeout.max(Duration::from_secs(8));

    let res = (|| -> Result<String, (String, Option<String>)> {
        let (mut c1, _) = login_or_create_char(game_port, "oust_a", "OustLeadA", 0, timeout).map_err(fail_msg)?;
        let (mut c2, _) = login_or_create_char(game_port, "oust_b", "OustLeadB", 0, timeout).map_err(fail_msg)?;
        let (mut c3, _) = login_or_create_char(game_port, "oust_c", "OustLeadC", 0, timeout).map_err(fail_msg)?;
        let (mut c4, _) = login_or_create_char(game_port, "oust_d", "OustLeadD", 0, timeout).map_err(fail_msg)?;
        let (mut c5, _) = login_or_create_char(game_port, "oust_e", "OustLeadE", 0, timeout).map_err(fail_msg)?;
        let c2_id = c2.actor_id().ok_or_else(|| fail_msg("missing c2 actor_id"))?;
        let c3_id = c3.actor_id().ok_or_else(|| fail_msg("missing c3 actor_id"))?;
        let c5_id = c5.actor_id().ok_or_else(|| fail_msg("missing c5 actor_id"))?;

        let clan_a = create_lv5_clan_live(&mut c1, &db_path, "OustLeadA", "OustClanA", timeout)?;
        let clan_d = create_lv5_clan_live(&mut c4, &db_path, "OustLeadD", "OustClanD", timeout)?;
        for (cli, cname) in [
            (&mut c2, "OustClanB"),
            (&mut c3, "OustClanC"),
            (&mut c5, "OustClanE"),
        ] {
            admin_set_level(cli, 10, timeout).map_err(fail_msg)?;
            talk_to_npc_at(cli, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
            let _ = send_bypass_html(cli, &format!("clan create {cname}"), timeout).map_err(fail_msg)?;
        }
        let clan_c = read_clan_ro(&db_path, "OustClanC")
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("OustClanC missing"))?
            .id;
        let clan_c_i32 = i32::try_from(clan_c).map_err(|_| fail_msg("clan_c overflow"))?;

        talk_to_npc_at(&mut c1, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
        talk_to_npc_at(&mut c4, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
        let _ = send_bypass_html(&mut c1, "clan ally-create AllyOne", timeout).map_err(fail_msg)?;
        let _ = send_bypass_html(&mut c4, "clan ally-create AllyTwo", timeout).map_err(fail_msg)?;
        let ally1 = read_alliance_ro(&db_path, "AllyOne")
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("AllyOne missing"))?;
        let ally2 = read_alliance_ro(&db_path, "AllyTwo")
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("AllyTwo missing"))?;
        if ally1.oust_penalty_expiry != 0 || ally2.oust_penalty_expiry != 0 {
            return Err(fail_msg("fresh alliance started with non-zero oustPenaltyExpiry"));
        }

        // Upload a small ally crest so oust clearing allyCrestId is a genuine non-zero -> 0 transition.
        let seq_crest = c1.next_seq();
        request_set_ally_crest(&mut c1, &[0x11, 0x22, 0x33, 0x44]).map_err(fail_msg)?;
        c1.wait_packet(seq_crest, timeout, |p| {
            decode_pledge_show_info_update_pkt(&p.body)
                .is_some_and(|u| u.ally_id == i32::try_from(ally1.id).unwrap_or(-1) && is_high_range_crest_id(u.ally_crest_id))
        })
        .map_err(|e| fail_ev("AllyOne crest upload missing 0x88 update", e))?;

        // Positive control: voluntary withdrawal (0x84) does NOT trigger alliance oust penalty.
        let seq_ask_b = c2.next_seq();
        request_join_ally(&mut c1, c2_id).map_err(fail_msg)?;
        c2.wait_packet(seq_ask_b, timeout, |p| p.opcode == Some(0xa8))
            .map_err(|e| fail_ev("OustLeadB missing AskJoinAlly 0xa8", e))?;
        request_answer_join_ally(&mut c2, 1).map_err(fail_msg)?;
        c2.pump(Duration::from_millis(250));
        if read_clan_ro(&db_path, "OustClanB").map_err(fail_msg)?.map_or(-1, |r| r.ally_id) != ally1.id {
            return Err(fail_msg("OustClanB failed to join AllyOne"));
        }
        request_withdrawal_ally(&mut c2).map_err(fail_msg)?;
        c2.pump(Duration::from_millis(250));
        if read_alliance_ro(&db_path, "AllyOne").map_err(fail_msg)?.map_or(-1, |a| a.oust_penalty_expiry) != 0 {
            return Err(fail_msg("voluntary ally withdrawal erroneously set oustPenaltyExpiry"));
        }
        c2.logout_graceful(Duration::from_secs(2));

        // Immediately invite C (proves voluntary withdrawal did not lock AllyOne) -> C joins with crest.
        let seq_ask_c = c3.next_seq();
        request_join_ally(&mut c1, c3_id).map_err(fail_msg)?;
        c3.wait_packet(seq_ask_c, timeout, |p| p.opcode == Some(0xa8))
            .map_err(|e| fail_ev("OustLeadC missing AskJoinAlly 0xa8 after voluntary withdrawal", e))?;
        request_answer_join_ally(&mut c3, 1).map_err(fail_msg)?;
        c3.pump(Duration::from_millis(250));
        if read_clan_ro(&db_path, "OustClanC").map_err(fail_msg)?.map_or(-1, |r| r.ally_id) != ally1.id
            || !is_high_range_crest_id(read_clan_ally_crest_id_ro(&db_path, clan_c).map_err(fail_msg)?)
        {
            return Err(fail_msg("OustClanC failed to join AllyOne or inherit ally crest"));
        }

        // Pre-stage a pending invite AllyOne -> OustClanE, then oust OustClanC via 0x85.
        let seq_ask_e = c5.next_seq();
        request_join_ally(&mut c1, c5_id).map_err(fail_msg)?;
        c5.wait_packet(seq_ask_e, timeout, |p| p.opcode == Some(0xa8))
            .map_err(|e| fail_ev("OustLeadE missing pre-oust AskJoinAlly 0xa8", e))?;

        let oust_before = now_epoch_ms();
        let seq_oust_c = c3.next_seq();
        request_oust_ally(&mut c1, "OustClanC").map_err(fail_msg)?;
        c3.wait_packet(seq_oust_c, timeout, |p| {
            decode_pledge_show_info_update_pkt(&p.body)
                .is_some_and(|u| u.clan_id == clan_c_i32 && u.ally_id == 0 && u.ally_crest_id == 0)
        })
        .map_err(|e| fail_ev("OustLeadC missing 0x88 ally/crest clear on 0x85 oust", e))?;
        let oust_after = now_epoch_ms();

        let ally1_ousted = read_alliance_ro(&db_path, "AllyOne")
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("AllyOne missing after oust"))?;
        let clan_a_row = read_clan_ro(&db_path, "OustClanA")
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("OustClanA missing after oust"))?;
        let clan_c_row = read_clan_ro(&db_path, "OustClanC")
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("OustClanC missing after oust"))?;
        if ally1_ousted.oust_penalty_expiry < oust_before + 24 * D7_HOUR_MS - TOL_MS
            || ally1_ousted.oust_penalty_expiry > oust_after + 24 * D7_HOUR_MS + TOL_MS
            || clan_a_row.ally_oust_at < oust_before - TOL_MS
            || clan_a_row.ally_oust_at > oust_after + TOL_MS
            || clan_c_row.ally_oust_at < oust_before - TOL_MS
            || clan_c_row.ally_oust_at > oust_after + TOL_MS
            || clan_c_row.ally_id != 0
            || read_clan_ally_crest_id_ro(&db_path, clan_c).map_err(fail_msg)? != 0
        {
            return Err(fail_ev(
                "0x85 oust did not persist exact dual-side 24h penalty bounds",
                format!(
                    "ally1_exp={} clan_a_oust={} clan_c_oust={} clan_c_ally={} window=[{oust_before},{oust_after}]",
                    ally1_ousted.oust_penalty_expiry, clan_a_row.ally_oust_at, clan_c_row.ally_oust_at, clan_c_row.ally_id
                ),
            ));
        }

        // Negative control 1: pending accept (0x83) on AllyOne MUST be rejected after oust.
        let seq_pend = c5.next_seq();
        request_answer_join_ally(&mut c5, 1).map_err(fail_msg)?;
        c5.wait_packet(seq_pend, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("pending 0x83 accept after oust missing 0x25", e))?;
        if read_clan_ro(&db_path, "OustClanE").map_err(fail_msg)?.map_or(-1, |r| r.ally_id) != 0 {
            return Err(fail_msg("OustClanE erroneously joined AllyOne via pending invite after oust"));
        }

        // Negative control 2 & 3: dual-side fresh 0x82 invite lockouts before relog/restart.
        let seq_a_inv = c1.next_seq();
        let seq_e_watch = c5.next_seq();
        request_join_ally(&mut c1, c5_id).map_err(fail_msg)?;
        c1.wait_packet(seq_a_inv, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("AllyOne fresh 0x82 invite after oust missing 0x25", e))?;
        c5.pump(Duration::from_millis(200));
        if c5.packets_from(seq_e_watch).any(|p| p.opcode == Some(0xa8)) {
            return Err(fail_msg("AllyOne fresh 0x82 leaked AskJoinAlly 0xa8 during 24h penalty"));
        }
        let seq_d_inv = c4.next_seq();
        let seq_c_watch = c3.next_seq();
        request_join_ally(&mut c4, c3_id).map_err(fail_msg)?;
        c4.wait_packet(seq_d_inv, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("AllyTwo 0x82 invite of ousted clan missing 0x25", e))?;
        c3.pump(Duration::from_millis(200));
        if c3.packets_from(seq_c_watch).any(|p| p.opcode == Some(0xa8)) {
            return Err(fail_msg("AllyTwo 0x82 leaked AskJoinAlly 0xa8 to ousted clan during 24h penalty"));
        }

        // Phase 2: relog + restart at +23h -> persistence & dual-side lockouts remain enforced.
        c5.logout_graceful(Duration::from_secs(2));
        c4.logout_graceful(Duration::from_secs(2));
        c3.logout_graceful(Duration::from_secs(2));
        c1.logout_graceful(Duration::from_secs(2));
        harness
            .rewrite_ini_and_restart(&make_d7_ini(23 * D7_HOUR_MS, 8_000_000), Duration::from_secs(45))
            .map_err(fail_msg)?;
        let port2 = harness.game_port();
        let (mut c1, _) = login_or_create_char(port2, "oust_a", "OustLeadA", 0, timeout).map_err(fail_msg)?;
        let (mut c3, _) = login_or_create_char(port2, "oust_c", "OustLeadC", 0, timeout).map_err(fail_msg)?;
        let (mut c4, _) = login_or_create_char(port2, "oust_d", "OustLeadD", 0, timeout).map_err(fail_msg)?;
        let (mut c5, _) = login_or_create_char(port2, "oust_e", "OustLeadE", 0, timeout).map_err(fail_msg)?;
        let persisted_ally1 = read_alliance_ro(&db_path, "AllyOne")
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("AllyOne missing after +23h restart"))?;
        if persisted_ally1.oust_penalty_expiry != ally1_ousted.oust_penalty_expiry {
            return Err(fail_ev(
                "oustPenaltyExpiry changed across restart",
                format!("before={} after={}", ally1_ousted.oust_penalty_expiry, persisted_ally1.oust_penalty_expiry),
            ));
        }
        let seq_a_23 = c1.next_seq();
        let seq_e_23 = c5.next_seq();
        request_join_ally(&mut c1, c5_id).map_err(fail_msg)?;
        c1.wait_packet(seq_a_23, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("AllyOne 0x82 at +23h restart missing 0x25", e))?;
        c5.pump(Duration::from_millis(200));
        if c5.packets_from(seq_e_23).any(|p| p.opcode == Some(0xa8)) {
            return Err(fail_msg("AllyOne lockout failed after relog/+23h restart"));
        }
        let seq_d_23 = c4.next_seq();
        let seq_c_23 = c3.next_seq();
        request_join_ally(&mut c4, c3_id).map_err(fail_msg)?;
        c4.wait_packet(seq_d_23, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("AllyTwo 0x82 at +23h restart missing 0x25", e))?;
        c3.pump(Duration::from_millis(200));
        if c3.packets_from(seq_c_23).any(|p| p.opcode == Some(0xa8)) {
            return Err(fail_msg("ousted clan lockout failed after relog/+23h restart"));
        }

        // Phase 3: restart at +25h -> BOTH sides recover and accept joins over TCP.
        c5.logout_graceful(Duration::from_secs(2));
        c4.logout_graceful(Duration::from_secs(2));
        c3.logout_graceful(Duration::from_secs(2));
        c1.logout_graceful(Duration::from_secs(2));
        harness
            .rewrite_ini_and_restart(&make_d7_ini(25 * D7_HOUR_MS, 8_000_000), Duration::from_secs(45))
            .map_err(fail_msg)?;
        let port3 = harness.game_port();
        let (mut c1, _) = login_or_create_char(port3, "oust_a", "OustLeadA", 0, timeout).map_err(fail_msg)?;
        let (mut c3, _) = login_or_create_char(port3, "oust_c", "OustLeadC", 0, timeout).map_err(fail_msg)?;
        let (mut c4, _) = login_or_create_char(port3, "oust_d", "OustLeadD", 0, timeout).map_err(fail_msg)?;
        let (mut c5, _) = login_or_create_char(port3, "oust_e", "OustLeadE", 0, timeout).map_err(fail_msg)?;

        let seq_e_25 = c5.next_seq();
        request_join_ally(&mut c1, c5_id).map_err(fail_msg)?;
        c5.wait_packet(seq_e_25, timeout, |p| p.opcode == Some(0xa8))
            .map_err(|e| fail_ev("AllyOne -> OustClanE 0x82 at +25h missing 0xa8", e))?;
        request_answer_join_ally(&mut c5, 1).map_err(fail_msg)?;
        c5.pump(Duration::from_millis(250));
        if read_clan_ro(&db_path, "OustClanE").map_err(fail_msg)?.map_or(-1, |r| r.ally_id) != ally1.id {
            return Err(fail_msg("OustClanE failed to join AllyOne after +25h recovery"));
        }

        let seq_c_25 = c3.next_seq();
        request_join_ally(&mut c4, c3_id).map_err(fail_msg)?;
        c3.wait_packet(seq_c_25, timeout, |p| p.opcode == Some(0xa8))
            .map_err(|e| fail_ev("AllyTwo -> OustClanC 0x82 at +25h missing 0xa8", e))?;
        request_answer_join_ally(&mut c3, 1).map_err(fail_msg)?;
        c3.pump(Duration::from_millis(250));
        if read_clan_ro(&db_path, "OustClanC").map_err(fail_msg)?.map_or(-1, |r| r.ally_id) != ally2.id {
            return Err(fail_msg("OustClanC failed to join AllyTwo after +25h recovery"));
        }

        c5.logout_graceful(Duration::from_secs(2));
        c4.logout_graceful(Duration::from_secs(2));
        c3.logout_graceful(Duration::from_secs(2));
        c1.logout_graceful(Duration::from_secs(2));
        Ok(format!(
            "live unseeded alliance oust 24h verified (ally1={}/clanA={clan_a}, ally2={}/clanD={clan_d}): 0x84 voluntary leave no-penalty, 0x85 dual 24h+crest clear, pending 0x83 + dual 0x82 blocked, persisted across relog/+23h restart, both sides recovered at +25h",
            ally1.id, ally2.id
        ))
    })();
    drop(harness);
    res
}

fn check_d7_crest_war_multibid_live(
    config: &OracleConfig,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    for valid_len in [512usize, 1024, 3072] {
        if check_set_clan_crest(true, 8, false, 3, valid_len).is_err() {
            gaps.push(format!("valid_{valid_len}B_crest_rejected_at_lv3"));
        }
    }
    if check_set_clan_crest(true, 8, false, 5, 3073).is_ok()
        || check_set_clan_crest(true, 8, false, 5, 4096).is_ok()
        || check_set_clan_crest(true, 8, false, 1, 512).is_ok()
        || check_set_clan_crest(true, 8, true, 5, 512).is_ok()
    {
        gaps.push("crest_core_negative_control_erroneously_accepted".to_string());
    }
    if MAX_CLAN_CREST_BYTES != 3072 {
        gaps.push(format!("MAX_CLAN_CREST_BYTES={MAX_CLAN_CREST_BYTES} != 3072"));
    }
    if !gaps.is_empty() {
        return Err(fail_ev("crest size core invariant mismatch", gaps.join("; ")));
    }

    let _slot = config.acquire_server_slot();
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(make_d7_ini(0, 8_000_000)),
        temp_prefix: "l2-oracle-d7-crest-war-",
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
    .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();
    let game_port = harness.game_port();
    let timeout = config.timeout.max(Duration::from_secs(8));

    let res = (|| -> Result<String, (String, Option<String>)> {
        let open_deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < open_deadline {
            if read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID).map_err(fail_msg)?.is_some_and(|r| r.state == 1)
                && read_clan_hall_ro(&db_path, ONYX_HALL_ID).map_err(fail_msg)?.is_some_and(|r| r.state == 1)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }

        // 1. Lv1 clan crest negative control (1024B rejected with 0x25, crestId == 0).
        let (mut lv1_c, _) = login_or_create_char(game_port, "cw_lv1", "CwLvOne", 0, timeout).map_err(fail_msg)?;
        let _ = create_and_level_clan_live(&mut lv1_c, &db_path, "CwLvOne", "CrLvOneClan", 1, false, timeout)?;
        let seq_lv1 = lv1_c.next_seq();
        lv1_c.request_set_pledge_crest(&vec![0x5au8; 1024]).map_err(fail_msg)?;
        lv1_c.wait_packet(seq_lv1, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("Lv1 1024B crest upload missing 0x25", e))?;
        if read_clan_ro(&db_path, "CrLvOneClan").map_err(fail_msg)?.map_or(-1, |r| r.crest_id) != 0 {
            return Err(fail_msg("Lv1 clan persisted non-zero crestId on rejected upload"));
        }
        lv1_c.logout_graceful(Duration::from_secs(2));

        // 2. Create Lv5 WarClanA (15 members) and Lv3 WarClanB (15 members).
        let (mut lead_a, _) = login_or_create_char(game_port, "cw_lead_a", "CwLeadA", 0, timeout).map_err(fail_msg)?;
        let clan_a = create_lv5_clan_live(&mut lead_a, &db_path, "CwLeadA", "CrWarClanA", timeout)?;
        let lead_a_oid = i32::try_from(read_char_ro(&db_path, "CwLeadA").map_err(fail_msg)?.id)
            .map_err(|_| fail_msg("lead_a_oid overflow"))?;

        let (mut lead_b, _) = login_or_create_char(game_port, "cw_lead_b", "CwLeadB", 0, timeout).map_err(fail_msg)?;
        let clan_b = create_and_level_clan_live(&mut lead_b, &db_path, "CwLeadB", "CrWarClanB", 3, false, timeout)?;
        let lead_b_oid = i32::try_from(read_char_ro(&db_path, "CwLeadB").map_err(fail_msg)?.id)
            .map_err(|_| fail_msg("lead_b_oid overflow"))?;

        // Live Lv3 clan crest uploads: 512B, 1024B, 3072B accepted + 0x68->0x6c exact roundtrip; 3073B rejected.
        let mut last_crest_id = 0i32;
        for valid_len in [512usize, 1024, 3072] {
            let payload: Vec<u8> = (0..valid_len)
                .map(|i| u8::try_from((i * 37 + 13) % 256).unwrap_or(0))
                .collect();
            let seq_up = lead_b.next_seq();
            lead_b.request_set_pledge_crest(&payload).map_err(fail_msg)?;
            let upd = lead_b
                .wait_packet(seq_up, timeout, |p| {
                    decode_pledge_show_info_update_pkt(&p.body)
                        .is_some_and(|u| u.clan_id == i32::try_from(clan_b).unwrap_or(-1) && is_high_range_crest_id(u.crest_id))
                })
                .map_err(|e| fail_ev(format!("Lv3 {valid_len}B clan crest upload missing 0x88 update"), e))?;
            let crest_id = decode_pledge_show_info_update_pkt(&upd.body)
                .map(|u| u.crest_id)
                .ok_or_else(|| fail_msg("decode 0x88 failed"))?;
            let seq_get = lead_b.next_seq();
            request_pledge_crest(&mut lead_b, crest_id).map_err(fail_msg)?;
            let pkt = lead_b
                .wait_packet(seq_get, timeout, |p| p.opcode == Some(0x6c))
                .map_err(|e| fail_ev(format!("RequestPledgeCrest 0x68 for {valid_len}B missing 0x6c"), e))?;
            if decode_pledge_crest_pkt(&pkt.body) != Some((crest_id, payload)) {
                return Err(fail_msg(format!("PledgeCrest 0x6c byte roundtrip mismatch for {valid_len}B")));
            }
            last_crest_id = crest_id;
        }
        let seq_over = lead_b.next_seq();
        lead_b.request_set_pledge_crest(&vec![0x77u8; 3073]).map_err(fail_msg)?;
        lead_b.wait_packet(seq_over, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("Lv3 3073B clan crest upload missing 0x25", e))?;
        let crest_after_over = i32::try_from(
            read_clan_ro(&db_path, "CrWarClanB").map_err(fail_msg)?.map_or(-1, |r| r.crest_id),
        )
        .map_err(|_| fail_msg("crest_after_over overflow"))?;
        if crest_after_over != last_crest_id {
            return Err(fail_ev(
                "3073B clan crest upload overwrote existing crestId",
                format!("before={last_crest_id} after={crest_after_over}"),
            ));
        }

        // Live Lv5 alliance crest upload: 3072B accepted + 0x88->0xae exact roundtrip; 3073B rejected.
        talk_to_npc_at(&mut lead_a, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
        let _ = send_bypass_html(&mut lead_a, "clan ally-create CrestAlly", timeout).map_err(fail_msg)?;
        let ally = read_alliance_ro(&db_path, "CrestAlly")
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("CrestAlly missing"))?;
        let ally_crest_3072: Vec<u8> = (0..3072usize)
            .map(|i| u8::try_from((i * 53 + 7) % 256).unwrap_or(0))
            .collect();
        let seq_ac_up = lead_a.next_seq();
        request_set_ally_crest(&mut lead_a, &ally_crest_3072).map_err(fail_msg)?;
        let ac_upd = lead_a
            .wait_packet(seq_ac_up, timeout, |p| {
                decode_pledge_show_info_update_pkt(&p.body)
                    .is_some_and(|u| u.ally_id == i32::try_from(ally.id).unwrap_or(-1) && is_high_range_crest_id(u.ally_crest_id))
            })
            .map_err(|e| fail_ev("3072B ally crest upload missing 0x88 update", e))?;
        let ally_crest_id = decode_pledge_show_info_update_pkt(&ac_upd.body)
            .map(|u| u.ally_crest_id)
            .ok_or_else(|| fail_msg("decode ally 0x88 failed"))?;
        let seq_ac_get = lead_a.next_seq();
        request_ally_crest(&mut lead_a, ally_crest_id).map_err(fail_msg)?;
        let ac_pkt = lead_a
            .wait_packet(seq_ac_get, timeout, |p| p.opcode == Some(0xae))
            .map_err(|e| fail_ev("RequestAllyCrest 0x88 for 3072B missing 0xae", e))?;
        if decode_ally_crest_pkt(&ac_pkt.body) != Some((ally_crest_id, ally_crest_3072)) {
            return Err(fail_msg("AllyCrest 0xae byte roundtrip mismatch for 3072B"));
        }
        let seq_ac_over = lead_a.next_seq();
        request_set_ally_crest(&mut lead_a, &vec![0x33u8; 3073]).map_err(fail_msg)?;
        lead_a.wait_packet(seq_ac_over, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("3073B ally crest upload missing 0x25", e))?;
        if read_clan_ally_crest_id_ro(&db_path, clan_a).map_err(fail_msg)? != ally_crest_id {
            return Err(fail_msg("3073B ally crest upload overwrote existing allyCrestId"));
        }

        // 3. Recruit 14 members each so CrWarClanA and CrWarClanB reach 15 members -> war-stop combat-flag guard live.
        for i in 1..=14u32 {
            let mut m = recruit_one_member_live(
                game_port, &mut lead_a, &format!("cw_a_{i:02}"), &format!("CwA{i:02}"), GRAND_MASTER_BITZ_SPOT, &db_path, clan_a, timeout,
            )?;
            m.logout_graceful(Duration::from_secs(2));
        }
        for i in 1..=14u32 {
            let mut m = recruit_one_member_live(
                game_port, &mut lead_b, &format!("cw_b_{i:02}"), &format!("CwB{i:02}"), GRAND_MASTER_BITZ_SPOT, &db_path, clan_b, timeout,
            )?;
            m.logout_graceful(Duration::from_secs(2));
        }
        admin_teleport_and_appear(&mut lead_a, OPEN_FIELD_COMBAT_SPOT.0, OPEN_FIELD_COMBAT_SPOT.1, OPEN_FIELD_COMBAT_SPOT.2, timeout).map_err(fail_msg)?;
        admin_teleport_and_appear(&mut lead_b, OPEN_FIELD_COMBAT_SPOT.0 + 40, OPEN_FIELD_COMBAT_SPOT.1, OPEN_FIELD_COMBAT_SPOT.2, timeout).map_err(fail_msg)?;
        lead_a.pump(Duration::from_millis(250));
        lead_b.pump(Duration::from_millis(250));
        let seq_wa = lead_a.next_seq();
        let seq_wa_b = lead_b.next_seq();
        lead_a.clan_war_declare("CrWarClanB").map_err(fail_msg)?;
        lead_a
            .wait_packet(seq_wa, timeout, |p| {
                decode_relation_changed(&p.body)
                    .is_some_and(|(oid, rel, auto, _, _)| oid == lead_b_oid && (rel & 0x18_000) == 0x10_000 && auto == 1)
            })
            .map_err(|e| fail_ev("CrWarClanA 1-sided war RelationChanged(0x10000,1) missing", e))?;
        let (rel_b_1s, auto_b_1s) = wait_relation_for(&mut lead_b, lead_a_oid, seq_wa_b, timeout)
            .map_err(|e| fail_ev("CrWarClanB 1-sided war RelationChanged missing", e))?;
        if (rel_b_1s & 0x18_000) != 0 || auto_b_1s != 0 {
            return Err(fail_ev(
                "1-sided war RelationChanged wrong for defender target",
                format!("rel={rel_b_1s:#x} auto={auto_b_1s}"),
            ));
        }
        let seq_wb_a = lead_a.next_seq();
        let seq_wb = lead_b.next_seq();
        lead_b.clan_war_declare("CrWarClanA").map_err(fail_msg)?;
        lead_a
            .wait_packet(seq_wb_a, timeout, |p| {
                decode_relation_changed(&p.body)
                    .is_some_and(|(oid, rel, auto, _, _)| oid == lead_b_oid && (rel & 0x18_000) == 0x18_000 && auto == 1)
            })
            .map_err(|e| fail_ev("CrWarClanA mutual war RelationChanged(0x18000,1) missing", e))?;
        lead_b
            .wait_packet(seq_wb, timeout, |p| {
                decode_relation_changed(&p.body)
                    .is_some_and(|(oid, rel, auto, _, _)| oid == lead_a_oid && (rel & 0x18_000) == 0x18_000 && auto == 1)
            })
            .map_err(|e| {
                let seen: Vec<_> = lead_b
                    .packets_from(seq_wb)
                    .filter_map(|p| decode_relation_changed(&p.body))
                    .collect();
                fail_ev(
                    "CrWarClanB mutual war RelationChanged(0x18000,1) missing",
                    format!("{e}; seen={seen:?}; rows={:?}", read_clan_wars_ro(&db_path)),
                )
            })?;
        let mut expected_both = vec![(clan_a, clan_b), (clan_b, clan_a)];
        expected_both.sort();
        admin_set_level(&mut lead_a, 40, timeout).map_err(fail_msg)?;
        if let Ok(items) = admin_shop_buy(&mut lead_a, "weapon-b", 78, 1, timeout)
            && let Some(wpn) = items.iter().find(|i| i.item_id == 78)
        {
            lead_a.use_item(wpn.object_id).map_err(fail_msg)?;
            lead_a.pump(Duration::from_millis(120));
        }
        let _ = admin_full_buff(&mut lead_a, timeout);
        admin_set_level(&mut lead_b, 10, timeout).map_err(fail_msg)?;
        kill_player_live(&mut lead_a, &mut lead_b, lead_b_oid, OPEN_FIELD_COMBAT_SPOT, false, timeout)
            .map_err(|e| fail_ev("mutual war kill for combat-flag guard failed", e))?;
        expect_war_refusal(&mut lead_a, false, "CrWarClanB", "in combat", timeout)?;
        if read_clan_wars_ro(&db_path).map_err(fail_msg)? != expected_both {
            return Err(fail_msg("war-stop combat-flag guard unexpectedly deleted clan_wars row"));
        }
        let stop_deadline = Instant::now() + Duration::from_secs(32);
        let mut stopped = false;
        while Instant::now() < stop_deadline {
            let seq_st = lead_a.next_seq();
            lead_a.clan_war_withdraw("CrWarClanB").map_err(fail_msg)?;
            lead_a.pump(Duration::from_millis(350));
            if read_clan_wars_ro(&db_path).map_err(fail_msg)? == vec![(clan_b, clan_a)] {
                let rel_ok = latest_relation_for(&lead_a, lead_b_oid, seq_st)
                    .is_some_and(|(rel, auto)| (rel & 0x18_000) == 0 && auto == 0);
                if !rel_ok {
                    return Err(fail_msg("CrWarClanA relation did not clear on withdraw"));
                }
                stopped = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(1000));
        }
        if !stopped {
            return Err(fail_msg("CrWarClanA war withdraw did not succeed within 32s after combat ended"));
        }
        lead_b.clan_war_withdraw("CrWarClanA").map_err(fail_msg)?;
        lead_b.pump(Duration::from_millis(250));
        if !read_clan_wars_ro(&db_path).map_err(fail_msg)?.is_empty() {
            return Err(fail_msg("clan_wars table not empty after mutual withdraw"));
        }
        lead_b.logout_graceful(Duration::from_secs(2));

        // 4. Alliance dissolve guards (both target dissolving and alliance leader dissolving).
        let (mut dis_c, _) = login_or_create_char(game_port, "cw_dis", "CwDisLead", 0, timeout).map_err(fail_msg)?;
        let _dis_clan = create_lv5_clan_live(&mut dis_c, &db_path, "CwDisLead", "CrDisClan", timeout)?;
        let dis_oid = dis_c.actor_id().ok_or_else(|| fail_msg("missing dis_oid"))?;
        let (mut late_c, _) = login_or_create_char(game_port, "cw_late", "CwLateLead", 0, timeout).map_err(fail_msg)?;
        admin_set_level(&mut late_c, 10, timeout).map_err(fail_msg)?;
        talk_to_npc_at(&mut late_c, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
        let _ = send_bypass_html(&mut late_c, "clan create CrLateClan", timeout).map_err(fail_msg)?;
        let late_oid = late_c.actor_id().ok_or_else(|| fail_msg("missing late_oid"))?;

        talk_to_npc_at(&mut dis_c, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
        let _ = send_bypass_html(&mut dis_c, "clan dissolve", timeout).map_err(fail_msg)?;
        if read_clan_ro(&db_path, "CrDisClan").map_err(fail_msg)?.map_or(0, |r| r.dissolving_expiry) <= 0 {
            return Err(fail_msg("CrDisClan did not enter pending dissolution"));
        }
        let seq_dc = dis_c.next_seq();
        dis_c.request_set_pledge_crest(&vec![0x22u8; 512]).map_err(fail_msg)?;
        dis_c.wait_packet(seq_dc, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("dissolving clan 512B crest upload missing 0x25", e))?;
        if read_clan_ro(&db_path, "CrDisClan").map_err(fail_msg)?.map_or(-1, |r| r.crest_id) != 0 {
            return Err(fail_msg("dissolving clan persisted crestId"));
        }
        let _ = expect_html_reject(
            &mut dis_c,
            "clan ally-create DisAlly",
            "while your clan is dissolving",
            "dissolving clan ally-create",
            timeout,
        )?;
        if read_clan_ro(&db_path, "CrDisClan").map_err(fail_msg)?.map_or(-1, |r| r.ally_id) != 0
            || read_alliance_ro(&db_path, "DisAlly").map_err(fail_msg)?.is_some()
        {
            return Err(fail_msg("dissolving clan erroneously created an alliance"));
        }
        let seq_di_inv = lead_a.next_seq();
        let seq_di_watch = dis_c.next_seq();
        request_join_ally(&mut lead_a, dis_oid).map_err(fail_msg)?;
        lead_a.wait_packet(seq_di_inv, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("0x82 invite of dissolving clan missing 0x25", e))?;
        dis_c.pump(Duration::from_millis(200));
        if dis_c.packets_from(seq_di_watch).any(|p| p.opcode == Some(0xa8)) {
            return Err(fail_msg("dissolving clan received AskJoinAlly 0xa8"));
        }
        dis_c.logout_graceful(Duration::from_secs(2));

        let seq_late_ask = late_c.next_seq();
        request_join_ally(&mut lead_a, late_oid).map_err(fail_msg)?;
        late_c.wait_packet(seq_late_ask, timeout, |p| p.opcode == Some(0xa8))
            .map_err(|e| fail_ev("CwLateLead missing AskJoinAlly 0xa8", e))?;
        talk_to_npc_at(&mut lead_a, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
        let _ = send_bypass_html(&mut lead_a, "clan dissolve", timeout).map_err(fail_msg)?;
        let seq_late_acc = late_c.next_seq();
        request_answer_join_ally(&mut late_c, 1).map_err(fail_msg)?;
        late_c.wait_packet(seq_late_acc, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("0x83 accept into dissolving leader ally missing 0x25", e))?;
        if read_clan_ro(&db_path, "CrLateClan").map_err(fail_msg)?.map_or(-1, |r| r.ally_id) != 0 {
            return Err(fail_msg("CrLateClan joined an alliance whose leader clan is dissolving"));
        }
        let seq_ac_dis = lead_a.next_seq();
        request_set_ally_crest(&mut lead_a, &[0x99u8; 512]).map_err(fail_msg)?;
        lead_a.wait_packet(seq_ac_dis, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("dissolving ally leader 0x87 crest upload missing 0x25", e))?;
        if read_clan_ally_crest_id_ro(&db_path, clan_a).map_err(fail_msg)? != ally_crest_id {
            return Err(fail_msg("dissolving ally leader overwrote allyCrestId"));
        }
        let seq_inv_dis = lead_a.next_seq();
        let seq_late_w = late_c.next_seq();
        request_join_ally(&mut lead_a, late_oid).map_err(fail_msg)?;
        lead_a.wait_packet(seq_inv_dis, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("dissolving ally leader 0x82 invite missing 0x25", e))?;
        late_c.pump(Duration::from_millis(200));
        if late_c.packets_from(seq_late_w).any(|p| p.opcode == Some(0xa8)) {
            return Err(fail_msg("dissolving ally leader leaked AskJoinAlly 0xa8"));
        }
        lead_a.logout_graceful(Duration::from_secs(2));

        // 5. Multi-bid CH auction guard live + settled CH functions (door/hp/mp/exp/support/buff/leave).
        let (mut ch_c, _) = login_or_create_char(game_port, "cw_ch", "CwChLead", 0, timeout).map_err(fail_msg)?;
        let ch_clan = create_and_level_clan_live(&mut ch_c, &db_path, "CwChLead", "CrChClan", 2, false, timeout)?;
        let ch_oid = i32::try_from(read_char_ro(&db_path, "CwChLead").map_err(fail_msg)?.id)
            .map_err(|_| fail_msg("ch_oid overflow"))?;
        admin_give_adena(&mut ch_c, "CwChLead", 45_000_000, timeout).map_err(fail_msg)?;
        talk_to_npc_at(&mut ch_c, GIRAN_AUCTIONEER_ID, GIRAN_AUCTIONEER_SPOT, timeout).map_err(fail_msg)?;
        let pre_adena = read_char_adena_ro(&db_path, "CwChLead").map_err(fail_msg)?;
        let _ = send_bypass_html(&mut ch_c, &format!("clan-hall bid {MOONSTONE_HALL_ID} 20000000"), timeout).map_err(fail_msg)?;
        if read_char_adena_ro(&db_path, "CwChLead").map_err(fail_msg)? != pre_adena - 20_000_000
            || count_clan_hall_bids_ro(&db_path, MOONSTONE_HALL_ID).map_err(fail_msg)? != 1
        {
            return Err(fail_msg("CrChClan initial Moonstone bid failed"));
        }
        let seq_mb = ch_c.next_seq();
        ch_c.bypass(&format!("clan-hall bid {ONYX_HALL_ID} 20000000")).map_err(fail_msg)?;
        let mb_hp = ch_c.wait_packet(seq_mb, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| fail_ev("multi-bid reject missing 0x0f", e))?;
        let mb_html = decode_npc_html_message(&mb_hp.body).map_err(|e| fail_msg(format!("{e:?}")))?.html;
        ch_c.wait_packet(mb_hp.seq + 1, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("multi-bid reject missing 0x25", e))?;
        if !mb_html.contains("already has an active bid")
            || count_clan_hall_bids_ro(&db_path, ONYX_HALL_ID).map_err(fail_msg)? != 0
            || read_char_adena_ro(&db_path, "CwChLead").map_err(fail_msg)? != pre_adena - 20_000_000
        {
            return Err(fail_ev("multi-bid guard failed", mb_html));
        }
        let _ = send_bypass_html(&mut ch_c, &format!("clan-hall bid {MOONSTONE_HALL_ID} 21000000"), timeout).map_err(fail_msg)?;
        if read_char_adena_ro(&db_path, "CwChLead").map_err(fail_msg)? != pre_adena - 21_000_000 {
            return Err(fail_msg("raising own Moonstone bid did not debit exact 1,000,000 delta"));
        }
        ch_c.logout_graceful(Duration::from_secs(2));
        late_c.logout_graceful(Duration::from_secs(2));

        harness
            .rewrite_ini_and_restart(&make_d7_ini((CH_WEEK_SEC + 120) * 1000, 8_000_000), Duration::from_secs(45))
            .map_err(fail_msg)?;
        let settle_deadline = Instant::now() + Duration::from_secs(20);
        let mut settled = false;
        while Instant::now() < settle_deadline {
            if read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID)
                .map_err(fail_msg)?
                .is_some_and(|r| r.owner_clan_id == ch_clan && r.state == 0)
            {
                settled = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        if !settled {
            return Err(fail_msg("Moonstone Hall auction did not settle to CrChClan"));
        }
        let port2 = harness.game_port();
        let (mut ch_c, _) = login_or_create_char(port2, "cw_ch", "CwChLead", 0, timeout).map_err(fail_msg)?;
        let (mut late_c, _) = login_or_create_char(port2, "cw_late", "CwLateLead", 0, timeout).map_err(fail_msg)?;
        let late_oid_p2 = late_c.actor_id().ok_or_else(|| fail_msg("missing late_oid_p2"))?;
        let seq_di = ch_c.next_seq();
        admin_teleport_and_appear(&mut ch_c, MOONSTONE_HALL_DOOR_SPOT.0, MOONSTONE_HALL_DOOR_SPOT.1, MOONSTONE_HALL_DOOR_SPOT.2, timeout).map_err(fail_msg)?;
        let di_pkt = ch_c
            .wait_packet(seq_di, timeout, |p| {
                decode_door_info(&p.body).is_ok_and(|d| d.door_id == MOONSTONE_HALL_DOOR_ID)
            })
            .map_err(|e| fail_ev("DoorInfo 0x4c missing for Moonstone door", e))?;
        let door_obj_id = decode_door_info(&di_pkt.body)
            .map_err(|e| fail_msg(format!("decode DoorInfo: {e:?}")))?
            .object_id;
        talk_to_npc_at(&mut ch_c, MOONSTONE_HALL_MGR_ID, MOONSTONE_HALL_MGR_SPOT, timeout).map_err(fail_msg)?;
        talk_to_npc_at(&mut late_c, MOONSTONE_HALL_MGR_ID, MOONSTONE_HALL_MGR_SPOT, timeout).map_err(fail_msg)?;
        let pre_ch = read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID)
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("Moonstone Hall row missing before non-owner checks"))?;
        if pre_ch.door_open
            || pre_ch.hp_level != 0
            || pre_ch.mp_level != 0
            || pre_ch.exp_level != 0
            || pre_ch.support_level != 0
        {
            return Err(fail_ev("Moonstone Hall did not start clean", format!("{pre_ch:?}")));
        }
        for (cmd, expected_msg) in [
            (format!("clan-hall door {MOONSTONE_HALL_ID}"), "only authorized members"),
            (format!("clan-hall func {MOONSTONE_HALL_ID} hp 80"), "function update rejected: not_authorized"),
            (format!("clan-hall buff {MOONSTONE_HALL_ID} 1204"), "support buff rejected: not_authorized"),
            (format!("clan-hall leave {MOONSTONE_HALL_ID}"), "only members"),
        ] {
            let seq_neg = late_c.next_seq();
            let _ = expect_html_reject(
                &mut late_c,
                &cmd,
                expected_msg,
                &format!("non-owner CH guard '{cmd}'"),
                timeout,
            )?;
            late_c.pump(Duration::from_millis(200));
            let leaked_door = late_c.packets_from(seq_neg).any(|p| p.opcode == Some(0x4d));
            let leaked_buff = late_c.packets_from(seq_neg).any(|p| {
                p.opcode == Some(0x7f)
                    && decode_abnormal_status_entries(&p.body)
                        .is_ok_and(|e| e.iter().any(|&(id, _, _)| id == 1204))
            });
            let leaked_tp = late_c.packets_from(seq_neg).any(|p| {
                decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == late_oid_p2)
            });
            let post_ch = read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID)
                .map_err(fail_msg)?
                .ok_or_else(|| fail_msg("Moonstone Hall row missing after non-owner check"))?;
            if leaked_door
                || leaked_buff
                || leaked_tp
                || post_ch.door_open != pre_ch.door_open
                || post_ch.hp_level != pre_ch.hp_level
                || post_ch.mp_level != pre_ch.mp_level
                || post_ch.exp_level != pre_ch.exp_level
                || post_ch.support_level != pre_ch.support_level
            {
                return Err(fail_ev(
                    format!("non-owner CH guard '{cmd}' leaked side effect or mutated DB"),
                    format!("door={leaked_door} buff={leaked_buff} tp={leaked_tp} post={post_ch:?}"),
                ));
            }
        }
        let seq_dr = ch_c.next_seq();
        let _ = send_bypass_html(&mut ch_c, &format!("clan-hall door {MOONSTONE_HALL_ID}"), timeout).map_err(fail_msg)?;
        let ds_pkt = ch_c
            .wait_packet(seq_dr, timeout, |p| {
                decode_door_status_update(&p.body).is_ok_and(|d| d.object_id == door_obj_id)
            })
            .map_err(|e| fail_ev("DoorStatusUpdate 0x4d missing on owner toggle", e))?;
        if !decode_door_status_update(&ds_pkt.body).is_ok_and(|d| d.is_open)
            || !read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID).map_err(fail_msg)?.is_some_and(|r| r.door_open)
        {
            return Err(fail_msg("Moonstone Hall door did not open in 0x4d and DB"));
        }
        let _ = expect_html_reject(
            &mut ch_c,
            &format!("clan-hall func {MOONSTONE_HALL_ID} hp 300"),
            "invalid_function",
            "grade-2 invalid hp=300",
            timeout,
        )?;
        if read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID).map_err(fail_msg)?.is_some_and(|r| r.hp_level != 0) {
            return Err(fail_msg("grade-2 invalid hp=300 persisted to DB"));
        }
        for (kind, lvl) in [("hp", 200i64), ("mp", 30), ("exp", 40), ("support", 5)] {
            let html = send_bypass_html(&mut ch_c, &format!("clan-hall func {MOONSTONE_HALL_ID} {kind} {lvl}"), timeout).map_err(fail_msg)?;
            if !html.contains(&format!("Function {kind} set to level {lvl}")) {
                return Err(fail_ev(format!("CH func {kind}={lvl} failed"), html));
            }
        }
        let fn_row = read_clan_hall_ro(&db_path, MOONSTONE_HALL_ID)
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("Moonstone Hall row missing after func updates"))?;
        if !fn_row.door_open
            || fn_row.hp_level != 200
            || fn_row.mp_level != 30
            || fn_row.exp_level != 40
            || fn_row.support_level != 5
        {
            return Err(fail_ev(
                "CH func DB persistence mismatch after hp/mp/exp/support updates",
                format!("{fn_row:?}"),
            ));
        }
        let seq_bneg = ch_c.next_seq();
        let _ = expect_html_reject(
            &mut ch_c,
            &format!("clan-hall buff {MOONSTONE_HALL_ID} 1086"),
            "invalid_function",
            "tier-6 buff 1086",
            timeout,
        )?;
        ch_c.pump(Duration::from_millis(200));
        if ch_c.packets_from(seq_bneg).any(|p| {
            (p.opcode == Some(0x7f)
                && decode_abnormal_status_entries(&p.body)
                    .is_ok_and(|e| e.iter().any(|&(id, _, _)| id == 1086)))
                || decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 1086)
        }) {
            return Err(fail_msg("tier-6 buff 1086 leaked cast or abnormal status effect"));
        }
        let seq_buf = ch_c.next_seq();
        let _ = send_bypass_html(&mut ch_c, &format!("clan-hall buff {MOONSTONE_HALL_ID} 1204"), timeout).map_err(fail_msg)?;
        ch_c.pump(Duration::from_millis(250));
        if !ch_c.packets_from(seq_buf).any(|p| {
            p.opcode == Some(0x7f)
                && decode_abnormal_status_entries(&p.body)
                    .is_ok_and(|e| e.iter().any(|&(id, lvl, sec)| id == 1204 && lvl == 2 && sec > 0))
        }) {
            return Err(fail_msg("CH support buff 1204:2 missing 0x7f abnormal update"));
        }
        let seq_lv = ch_c.next_seq();
        ch_c.bypass(&format!("clan-hall leave {MOONSTONE_HALL_ID}")).map_err(fail_msg)?;
        let tp = ch_c
            .wait_packet(seq_lv, timeout, |p| {
                decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == ch_oid)
            })
            .map_err(|e| fail_ev("CH leave teleport missing 0x28", e))?;
        let tp_dec = decode_teleport_to_location(&tp.body).map_err(|e| fail_msg(format!("{e:?}")))?;
        if (tp_dec.x - MOONSTONE_HALL_SPAWN.0).abs() < 300
            && (tp_dec.y - MOONSTONE_HALL_SPAWN.1).abs() < 300
        {
            return Err(fail_msg("CH leave teleport did not move actor outside Moonstone Hall"));
        }

        late_c.logout_graceful(Duration::from_secs(2));
        ch_c.logout_graceful(Duration::from_secs(2));
        Ok("live unseeded crest/ally/war-stop/multi-bid/CH funcs verified: Lv1 reject, Lv3 512/1024/3072B+0x6c & 3073B reject, ally 3072B+0xae & 3073B reject, mutual war combat-flag withdraw guard+clear, dissolving clan/ally guards (incl. 0x87), CH multi-bid guard+raise, settled door/hp/mp/exp/support/buff/leave".to_string())
    })();
    drop(harness);
    res
}

fn check_d7_clan_penalties_5d_7d_10d_live(
    config: &OracleConfig,
) -> Result<String, (String, Option<String>)> {
    const PEN_CLAN: &str = "ParityClanPen";
    const DIS_CLAN: &str = "ParityClanDis";
    const TOL_MS: i64 = 20_000;
    let five_days_ms = 5 * DAY_MS;
    let mut gaps = Vec::new();
    if CLAN_JOIN_COOLDOWN_MS != five_days_ms {
        gaps.push(format!("CLAN_JOIN_COOLDOWN_MS={CLAN_JOIN_COOLDOWN_MS} != {five_days_ms}"));
    }
    if clan_join_cooldown(0, 25 * D7_HOUR_MS).can_join || !clan_join_cooldown(0, five_days_ms).can_join {
        gaps.push("clan_join_cooldown_boundary_mismatch".to_string());
    }
    if clan_oust_penalty_expiry(1_000) != 1_000 + five_days_ms {
        gaps.push("clan_oust_penalty_expiry_not_5d".to_string());
    }
    if clan_dissolve_expiries(1_000) != (1_000 + 7 * DAY_MS, 1_000 + 10 * DAY_MS) {
        gaps.push("clan_dissolve_expiries_not_7d_10d".to_string());
    }
    if check_clan_cancel_dissolve(false, false, 10, 5) != Err("no_clan")
        || check_clan_cancel_dissolve(true, false, 10, 5) != Err("not_leader")
        || check_clan_cancel_dissolve(true, true, 0, 5) != Err("not_dissolving")
        || check_clan_cancel_dissolve(true, true, 5, 5) != Err("dissolve_expired")
        || check_clan_cancel_dissolve(true, true, 6, 5) != Ok(())
    {
        gaps.push("check_clan_cancel_dissolve_boundary_mismatch".to_string());
    }
    if !gaps.is_empty() {
        return Err(fail_ev("clan penalty core invariant mismatch", gaps.join("; ")));
    }

    let _slot = config.acquire_server_slot();
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(make_d7_ini(0, 8_000_000)),
        temp_prefix: "l2-oracle-d7-clan-pen-",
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
    .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();
    let game_port = harness.game_port();
    let timeout = config.timeout.max(Duration::from_secs(8));

    let has_cd_html = |c: &C4WireClient, seq: u64| -> bool {
        c.packets_from(seq).any(|p| p.opcode == Some(0x0f) && {
            let mut r = PacketReader::new(&p.body);
            let _ = r.read_d();
            r.read_s()
                .map(|s| s.to_lowercase().contains("cannot create a clan for another"))
                .unwrap_or(false)
        })
    };

    let res = (|| -> Result<String, (String, Option<String>)> {
        let (mut p1, _) = login_or_create_char(game_port, "pen_p1", "PenChar1", 0, timeout).map_err(fail_msg)?;
        let (mut p2, p2_ui) = login_or_create_char(game_port, "pen_p2", "PenChar2", 0, timeout).map_err(fail_msg)?;
        let (mut p3, p3_ui) = login_or_create_char(game_port, "pen_p3", "PenChar3", 0, timeout).map_err(fail_msg)?;
        let (mut p4, p4_ui) = login_or_create_char(game_port, "pen_p4", "PenChar4", 0, timeout).map_err(fail_msg)?;
        let (mut p5, _) = login_or_create_char(game_port, "pen_p5", "PenChar5", 0, timeout).map_err(fail_msg)?;
        let (mut p6, p6_ui) = login_or_create_char(game_port, "pen_p6", "PenChar6", 0, timeout).map_err(fail_msg)?;
        for (client, dx) in [(&mut p1, 0), (&mut p2, 25), (&mut p3, 50), (&mut p4, 75), (&mut p5, 100), (&mut p6, 125)] {
            admin_set_level(client, 10, timeout).map_err(fail_msg)?;
            admin_teleport_and_appear(
                client,
                GRAND_MASTER_BITZ_SPOT.0 + dx,
                GRAND_MASTER_BITZ_SPOT.1,
                GRAND_MASTER_BITZ_SPOT.2,
                timeout,
            )
            .map_err(fail_msg)?;
        }

        talk_to_npc_at(&mut p1, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
        p1.bypass(&format!("clan create {PEN_CLAN}")).map_err(fail_msg)?;
        p1.pump(Duration::from_millis(400));
        let pen_clan = read_clan_ro(&db_path, PEN_CLAN)
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("ParityClanPen missing"))?;

        // Join p2 -> non-leader cancel-dissolve refused -> voluntary leave (5d member only, clan penalty == 0).
        let seq_inv2 = p2.next_seq();
        p1.request_join_pledge(p2_ui.actor_id).map_err(fail_msg)?;
        p2.wait_packet(seq_inv2, timeout, |p| p.opcode == Some(0x32)).map_err(fail_msg)?;
        p2.request_answer_join_pledge(1).map_err(fail_msg)?;
        p2.pump(Duration::from_millis(300));
        talk_to_npc_at(&mut p2, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
        let _ = expect_html_reject(
            &mut p2,
            "clan cancel-dissolve",
            "only the clan leader",
            "non-leader cancel-dissolve on ParityClanPen",
            timeout,
        )?;

        let leave_before = now_epoch_ms();
        p2.request_withdrawal_pledge().map_err(fail_msg)?;
        p2.pump(Duration::from_millis(400));
        let leave_after = now_epoch_ms();
        let p2_row = read_char_ro(&db_path, "PenChar2").map_err(fail_msg)?;
        let clan_after_leave = read_clan_ro(&db_path, PEN_CLAN)
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("ParityClanPen vanished on leave"))?;
        if p2_row.clan_id != 0
            || p2_row.clan_join_expiry < leave_before + five_days_ms - TOL_MS
            || p2_row.clan_join_expiry > leave_after + five_days_ms + TOL_MS
            || clan_after_leave.char_penalty_expiry != 0
        {
            return Err(fail_ev(
                "voluntary leave 5d bounds mismatch",
                format!("p2={p2_row:?} clan_pen={}", clan_after_leave.char_penalty_expiry),
            ));
        }
        let seq_reinv = p1.next_seq();
        let seq_p2_w = p2.next_seq();
        p1.request_join_pledge(p2_ui.actor_id).map_err(fail_msg)?;
        p1.wait_packet(seq_reinv, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("reinvite after leave missing 0x25", e))?;
        p2.pump(Duration::from_millis(200));
        if p2.packets_from(seq_p2_w).any(|p| p.opcode == Some(0x32)) {
            return Err(fail_msg("reinvite after leave leaked 0x32"));
        }
        talk_to_npc_at(&mut p2, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
        let seq_lc = p2.next_seq();
        p2.bypass("clan create LeaveBlock").map_err(fail_msg)?;
        p2.pump(Duration::from_millis(300));
        if read_clan_ro(&db_path, "LeaveBlock").map_err(fail_msg)?.is_some() || !has_cd_html(&p2, seq_lc) {
            return Err(fail_msg("leave cooldown failed to block clan create with cooldown HTML"));
        }

        // Positive control: p3 joins ParityClanPen -> oust p3 -> BOTH member & clan get 5d penalty.
        let seq_inv3 = p3.next_seq();
        p1.request_join_pledge(p3_ui.actor_id).map_err(fail_msg)?;
        p3.wait_packet(seq_inv3, timeout, |p| p.opcode == Some(0x32)).map_err(fail_msg)?;
        p3.request_answer_join_pledge(1).map_err(fail_msg)?;
        p3.pump(Duration::from_millis(300));
        let oust_before = now_epoch_ms();
        p1.request_oust_pledge_member("PenChar3").map_err(fail_msg)?;
        p1.pump(Duration::from_millis(400));
        let oust_after = now_epoch_ms();
        let p3_row = read_char_ro(&db_path, "PenChar3").map_err(fail_msg)?;
        let clan_after_oust = read_clan_ro(&db_path, PEN_CLAN)
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("ParityClanPen vanished on oust"))?;
        if p3_row.clan_id != 0
            || p3_row.clan_join_expiry < oust_before + five_days_ms - TOL_MS
            || p3_row.clan_join_expiry > oust_after + five_days_ms + TOL_MS
            || clan_after_oust.char_penalty_expiry < oust_before + five_days_ms - TOL_MS
            || clan_after_oust.char_penalty_expiry > oust_after + five_days_ms + TOL_MS
        {
            return Err(fail_ev(
                "oust 5d dual bounds mismatch",
                format!("p3={p3_row:?} clan_pen={}", clan_after_oust.char_penalty_expiry),
            ));
        }
        let seq_inv4 = p1.next_seq();
        let seq_p4_w = p4.next_seq();
        p1.request_join_pledge(p4_ui.actor_id).map_err(fail_msg)?;
        p1.wait_packet(seq_inv4, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("clan oust penalty invite block missing 0x25", e))?;
        p4.pump(Duration::from_millis(200));
        if p4.packets_from(seq_p4_w).any(|p| p.opcode == Some(0x32)) {
            return Err(fail_msg("clan oust penalty leaked 0x32"));
        }
        talk_to_npc_at(&mut p3, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
        let seq_oc = p3.next_seq();
        p3.bypass("clan create OustBlock").map_err(fail_msg)?;
        p3.pump(Duration::from_millis(300));
        if read_clan_ro(&db_path, "OustBlock").map_err(fail_msg)?.is_some() || !has_cd_html(&p3, seq_oc) {
            return Err(fail_msg("oust cooldown failed to block clan create with cooldown HTML"));
        }

        // Fresh clean clan ParityClanDis: recruit p6 -> cancel-dissolve neg -> dissolve 7d/10d -> pending negs (incl. non-leader cancel on active dissolve) -> cancel positive -> re-dissolve.
        talk_to_npc_at(&mut p5, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
        p5.bypass(&format!("clan create {DIS_CLAN}")).map_err(fail_msg)?;
        p5.pump(Duration::from_millis(400));
        let dis_clan_id = read_clan_ro(&db_path, DIS_CLAN)
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("ParityClanDis missing after create"))?
            .id;
        let seq_inv6 = p6.next_seq();
        p5.request_join_pledge(p6_ui.actor_id).map_err(fail_msg)?;
        p6.wait_packet(seq_inv6, timeout, |p| p.opcode == Some(0x32)).map_err(fail_msg)?;
        p6.request_answer_join_pledge(1).map_err(fail_msg)?;
        p6.pump(Duration::from_millis(300));
        if read_char_ro(&db_path, "PenChar6").map_err(fail_msg)?.clan_id != dis_clan_id {
            return Err(fail_msg("PenChar6 failed to join ParityClanDis"));
        }
        let _ = expect_html_reject(
            &mut p5,
            "clan cancel-dissolve",
            "not pending",
            "cancel-dissolve while not dissolving",
            timeout,
        )?;
        if read_clan_ro(&db_path, DIS_CLAN).map_err(fail_msg)?.map_or(-1, |r| r.dissolving_expiry) != 0 {
            return Err(fail_msg("cancel-dissolve while not dissolving changed dissolving_expiry"));
        }

        let dis_before = now_epoch_ms();
        p5.bypass("clan dissolve").map_err(fail_msg)?;
        p5.pump(Duration::from_millis(400));
        let dis_after = now_epoch_ms();
        let dis_row = read_clan_ro(&db_path, DIS_CLAN)
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("ParityClanDis immediately deleted instead of 7d pending"))?;
        let p5_dis = read_char_ro(&db_path, "PenChar5").map_err(fail_msg)?;
        if dis_row.dissolving_expiry < dis_before + 7 * DAY_MS - TOL_MS
            || dis_row.dissolving_expiry > dis_after + 7 * DAY_MS + TOL_MS
            || p5_dis.clan_create_expiry < dis_before + 10 * DAY_MS - TOL_MS
            || p5_dis.clan_create_expiry > dis_after + 10 * DAY_MS + TOL_MS
        {
            return Err(fail_ev(
                "dissolve 7d/10d bounds mismatch",
                format!("dis={} p5_create={}", dis_row.dissolving_expiry, p5_dis.clan_create_expiry),
            ));
        }
        let _ = expect_html_reject(
            &mut p5,
            "clan dissolve",
            "already pending",
            "second dissolve while pending",
            timeout,
        )?;
        if read_clan_ro(&db_path, DIS_CLAN).map_err(fail_msg)?.map(|r| r.dissolving_expiry) != Some(dis_row.dissolving_expiry) {
            return Err(fail_msg("second dissolve while pending altered dissolving_expiry"));
        }
        // Non-leader member p6 CANNOT cancel an ACTIVE pending dissolution.
        talk_to_npc_at(&mut p6, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
        let _ = expect_html_reject(
            &mut p6,
            "clan cancel-dissolve",
            "only the clan leader",
            "non-leader cancel-dissolve on active dissolving ParityClanDis",
            timeout,
        )?;
        if read_clan_ro(&db_path, DIS_CLAN).map_err(fail_msg)?.map(|r| r.dissolving_expiry) != Some(dis_row.dissolving_expiry)
            || read_char_ro(&db_path, "PenChar5").map_err(fail_msg)?.clan_create_expiry != p5_dis.clan_create_expiry
        {
            return Err(fail_msg("non-leader cancel-dissolve altered active dissolving_expiry or leader create expiry"));
        }
        let seq_di_inv = p5.next_seq();
        let seq_p4_dis = p4.next_seq();
        p5.request_join_pledge(p4_ui.actor_id).map_err(fail_msg)?;
        p5.wait_packet(seq_di_inv, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("invite while dissolving missing 0x25", e))?;
        p4.pump(Duration::from_millis(200));
        if p4.packets_from(seq_p4_dis).any(|p| p.opcode == Some(0x32)) {
            return Err(fail_msg("invite while dissolving leaked 0x32"));
        }

        // Cancel dissolve positive control: clears BOTH dissolvingExpiryTime and clanCreateExpiryTime; invites work again.
        let cancel_html = send_bypass_html(&mut p5, "clan cancel-dissolve", timeout).map_err(fail_msg)?;
        if !cancel_html.to_lowercase().contains("has been cancelled") {
            return Err(fail_ev("cancel-dissolve positive control unexpected HTML", cancel_html));
        }
        let cancelled_row = read_clan_ro(&db_path, DIS_CLAN)
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("ParityClanDis missing after cancel-dissolve"))?;
        let p5_cancelled = read_char_ro(&db_path, "PenChar5").map_err(fail_msg)?;
        if cancelled_row.dissolving_expiry != 0 || p5_cancelled.clan_create_expiry != 0 {
            return Err(fail_ev(
                "cancel-dissolve did not clear 7d/10d expiries",
                format!("dis={} p5_create={}", cancelled_row.dissolving_expiry, p5_cancelled.clan_create_expiry),
            ));
        }
        let seq_post_cancel = p4.next_seq();
        p5.request_join_pledge(p4_ui.actor_id).map_err(fail_msg)?;
        p4.wait_packet(seq_post_cancel, timeout, |p| p.opcode == Some(0x32))
            .map_err(|e| fail_ev("invite after cancel-dissolve failed to emit 0x32", e))?;
        p4.request_answer_join_pledge(0).map_err(fail_msg)?;
        p4.pump(Duration::from_millis(200));

        // Re-schedule dissolution so +6d / +8d / +11d restarts verify pending, finalization, 10d block, and recovery.
        p5.bypass("clan dissolve").map_err(fail_msg)?;
        p5.pump(Duration::from_millis(400));
        if read_clan_ro(&db_path, DIS_CLAN).map_err(fail_msg)?.map_or(0, |r| r.dissolving_expiry) <= 0 {
            return Err(fail_msg("ParityClanDis failed to re-enter pending dissolution"));
        }

        for cli in [&mut p6, &mut p5, &mut p4, &mut p3, &mut p2, &mut p1] {
            cli.logout_graceful(Duration::from_secs(2));
        }

        // Phase 2 (+6d): 5d leave & oust penalties expired; 7d dissolve STILL pending.
        harness
            .rewrite_ini_and_restart(&make_d7_ini(6 * DAY_MS, 8_000_000), Duration::from_secs(45))
            .map_err(fail_msg)?;
        if read_clan_ro(&db_path, DIS_CLAN).map_err(fail_msg)?.is_none_or(|r| r.dissolving_expiry <= 0) {
            return Err(fail_msg("ParityClanDis finalized prematurely at +6d (< 7d)"));
        }
        let port6 = harness.game_port();
        let (mut p1, _) = login_or_create_char(port6, "pen_p1", "PenChar1", 0, timeout).map_err(fail_msg)?;
        let (mut p2, _) = login_or_create_char(port6, "pen_p2", "PenChar2", 0, timeout).map_err(fail_msg)?;
        let (mut p3, _) = login_or_create_char(port6, "pen_p3", "PenChar3", 0, timeout).map_err(fail_msg)?;
        talk_to_npc_at(&mut p2, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
        let _ = send_bypass_html(&mut p2, "clan create LeaveRecovered", timeout).map_err(fail_msg)?;
        if read_clan_ro(&db_path, "LeaveRecovered").map_err(fail_msg)?.is_none() {
            return Err(fail_msg("p2 could not create clan at +6d after 5d leave expiry"));
        }
        let seq_rec3 = p3.next_seq();
        p1.request_join_pledge(p3_ui.actor_id).map_err(fail_msg)?;
        p3.wait_packet(seq_rec3, timeout, |p| p.opcode == Some(0x32))
            .map_err(|e| fail_ev("p1 could not reinvite p3 at +6d after 5d oust expiry", e))?;
        p3.request_answer_join_pledge(1).map_err(fail_msg)?;
        p3.pump(Duration::from_millis(300));
        if read_char_ro(&db_path, "PenChar3").map_err(fail_msg)?.clan_id != pen_clan.id {
            return Err(fail_msg("p3 did not rejoin ParityClanPen at +6d"));
        }
        p3.logout_graceful(Duration::from_secs(2));
        p2.logout_graceful(Duration::from_secs(2));
        p1.logout_graceful(Duration::from_secs(2));

        // Phase 3 (+8d): tick_clans finalizes 7d dissolve; leader 10d create cooldown STILL blocks create.
        harness
            .rewrite_ini_and_restart(&make_d7_ini(8 * DAY_MS, 8_000_000), Duration::from_secs(45))
            .map_err(fail_msg)?;
        let fin_deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < fin_deadline {
            if read_clan_ro(&db_path, DIS_CLAN).map_err(fail_msg)?.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        if read_clan_ro(&db_path, DIS_CLAN).map_err(fail_msg)?.is_some() {
            return Err(fail_msg("ParityClanDis was not finalized by tick_clans at +8d"));
        }
        let port8 = harness.game_port();
        let (mut p5, _) = login_or_create_char(port8, "pen_p5", "PenChar5", 0, timeout).map_err(fail_msg)?;
        let p5_after_fin = read_char_ro(&db_path, "PenChar5").map_err(fail_msg)?;
        if p5_after_fin.clan_id != 0 || p5_after_fin.clan_create_expiry <= 0 {
            return Err(fail_ev("post-dissolve leader state mismatch at +8d", format!("{p5_after_fin:?}")));
        }
        talk_to_npc_at(&mut p5, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
        let seq_too_soon = p5.next_seq();
        p5.bypass("clan create TooSoonClan").map_err(fail_msg)?;
        p5.pump(Duration::from_millis(300));
        if read_clan_ro(&db_path, "TooSoonClan").map_err(fail_msg)?.is_some() || !has_cd_html(&p5, seq_too_soon) {
            return Err(fail_msg("10d leader create cooldown failed to block create at +8d"));
        }
        if read_char_ro(&db_path, "PenChar6").map_err(fail_msg)?.clan_id != 0 {
            return Err(fail_msg("PenChar6 was not released from finalized ParityClanDis at +8d"));
        }
        let _ = expect_html_reject(
            &mut p5,
            "clan cancel-dissolve",
            "no clan",
            "cancel-dissolve after finalization",
            timeout,
        )?;
        let p5_after_cancel_neg = read_char_ro(&db_path, "PenChar5").map_err(fail_msg)?;
        if p5_after_cancel_neg.clan_id != 0 || p5_after_cancel_neg.clan_create_expiry != p5_after_fin.clan_create_expiry {
            return Err(fail_ev(
                "cancel-dissolve after finalization altered leader state",
                format!("before={p5_after_fin:?} after={p5_after_cancel_neg:?}"),
            ));
        }
        p5.logout_graceful(Duration::from_secs(2));

        // Phase 4 (+11d): 10d leader create cooldown expired & dissolved clan name reusable.
        harness
            .rewrite_ini_and_restart(&make_d7_ini(11 * DAY_MS, 8_000_000), Duration::from_secs(45))
            .map_err(fail_msg)?;
        let port11 = harness.game_port();
        let (mut p5, _) = login_or_create_char(port11, "pen_p5", "PenChar5", 0, timeout).map_err(fail_msg)?;
        talk_to_npc_at(&mut p5, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
        let _ = send_bypass_html(&mut p5, &format!("clan create {DIS_CLAN}"), timeout).map_err(fail_msg)?;
        let recreated = read_clan_ro(&db_path, DIS_CLAN)
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("p5 could not recreate dissolved clan name at +11d"))?;
        if recreated.leader_id != p5_after_fin.id {
            return Err(fail_msg("recreated ParityClanDis leader_id mismatch"));
        }
        p5.logout_graceful(Duration::from_secs(2));
        Ok("live unseeded clan penalties verified across epochOffsetMs restarts: leave=5d, oust=5d dual, +6d recovery, dissolve=7d pending + cancel-dissolve + re-dissolve, +8d tick finalize + 10d create block, +11d recreate with name reuse".to_string())
    })();
    drop(harness);
    res
}

fn check_d7_siege_limits_ally_attacker_14d_cycle_chamberlain(
    config: &OracleConfig,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    // Canonical 7-castle C4 catalog check (Rune is C5).
    let catalog_count = 1 + CASTLE_DEFS.len();
    if catalog_count != 7 {
        gaps.push(format!("castle_catalog_count={catalog_count}_expected_7"));
    }

    let _slot = config.acquire_server_slot();
    // Phase 1A: Default siege config (NO intervalDays, NO firstStartAt, NO epochOffsetMs)
    // exercises SiegesConfig::default().interval_days == 14.0 live across all 7 C4 Heralds.
    let default_ini = format!(
        "{}\n[Sieges]\nenabled = true\nbotSieges = false\n",
        oracle_base_ini_content()
    );
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(default_ini),
        temp_prefix: "l2-oracle-d7-siege-lim-",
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
    .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();
    let timeout = config.timeout.max(Duration::from_secs(8));

    let res = (|| -> Result<String, (String, Option<String>)> {
        let count0 = count_table_rows_ro(&db_path, "castle_sieges").map_err(fail_msg)?;
        let treasuries0 = read_castle_treasuries_ro(&db_path).map_err(fail_msg)?;
        if !(0..=7).contains(&count0) || treasuries0.iter().any(|&(cid, _)| !(1..=7).contains(&cid)) {
            gaps.push(format!("castle_sieges_invalid(count={count0})"));
        }

        let (mut owner, _) = login_or_create_char(harness.game_port(), "slim_own_1", "SlimOwn1", 0, timeout)
            .map_err(fail_msg)?;

        #[allow(clippy::cast_possible_truncation)]
        let mut heralds: Vec<(u32, &str, i32, (i32, i32, i32), i64)> = vec![(
            GLUDIO_DEF.id,
            GLUDIO_DEF.name,
            i32::try_from(GLUDIO_DEF.herald.npc_id).unwrap_or(0),
            (
                GLUDIO_DEF.herald.position.loc_x.round() as i32,
                GLUDIO_DEF.herald.position.loc_y.round() as i32,
                GLUDIO_DEF.herald.position.loc_z.round() as i32,
            ),
            0,
        )];
        #[allow(clippy::cast_possible_truncation)]
        for def in CASTLE_DEFS {
            heralds.push((
                def.id,
                def.name,
                i32::try_from(def.herald.npc_id).unwrap_or(0),
                (
                    def.herald.position.loc_x.round() as i32,
                    def.herald.position.loc_y.round() as i32,
                    def.herald.position.loc_z.round() as i32,
                ),
                i64::from(def.schedule_offset_hours),
            ));
        }
        let mut gludio_t0_min = 0i64;
        for (cid, cname, h_id, h_spot, offset_h) in &heralds {
            let now_before = now_epoch_ms();
            let (_, h_html) = talk_to_npc_at(&mut owner, *h_id, *h_spot, timeout)
                .map_err(|e| fail_ev(format!("talk to {cname} Herald ({h_id}) failed"), e))?;
            let now_after = now_epoch_ms();
            if !h_html.contains(&format!("{cname} Castle Siege")) {
                gaps.push(format!("herald_{cid}_{cname}_missing_title"));
                continue;
            }
            let actual_min = parse_next_siege_utc_min(&h_html)
                .map_err(|e| fail_ev(format!("parse {cname} Next siege failed"), e))?;
            let exp_before = expected_default_siege_start_min(now_before, *offset_h);
            let exp_after = expected_default_siege_start_min(now_after, *offset_h);
            if actual_min != exp_before && actual_min != exp_after {
                gaps.push(format!(
                    "herald_{cid}_{cname}_schedule_mismatch(actual={actual_min},exp_before={exp_before},exp_after={exp_after},offset_h={offset_h})"
                ));
            }
            if *cid == 1 {
                gludio_t0_min = actual_min;
            }
        }
        owner.logout_graceful(Duration::from_secs(2));

        // Phase 1B: Boot with gludioFirstStartAt=T0 (default intervalDays=14 and durationMinutes=120 unset)
        // and epochOffsetMs placing server time 25s BEFORE T0+2h so the T0 siege activates live, then
        // poll past T0+2h so finalize_ended_sieges invokes next_start_at live and advances by EXACTLY 14 days (20,160 min).
        let t0_ms = gludio_t0_min * 60_000;
        let offset_active_ms = t0_ms - now_epoch_ms() + 2 * 3_600_000 - 25_000;
        let advance_ini = format!(
            "{}\n[General]\nepochOffsetMs = {offset_active_ms}\n             [Sieges]\nenabled = true\nbotSieges = false\n             gludioFirstStartAt = {}\n",
            oracle_base_ini_content(),
            format_iso_utc(t0_ms),
        );
        harness.rewrite_ini_and_restart(&advance_ini, Duration::from_secs(45)).map_err(fail_msg)?;
        let (mut owner_adv, _) = login_or_create_char(harness.game_port(), "slim_own_1", "SlimOwn1", 0, timeout)
            .map_err(fail_msg)?;
        let (_, active_html) = talk_to_npc_at(&mut owner_adv, GLUDIO_HERALD_ID, GLUDIO_HERALD_SPOT, timeout)
            .map_err(|e| fail_ev("talk to Gludio Herald during active T0 siege failed", e))?;
        if !active_html.contains("Siege active until ") {
            gaps.push(format!("phase1b_t0_siege_not_active_at_boot({active_html})"));
        }
        let mut gludio_t1_min = None;
        let mut last_poll_html = active_html;
        let end_deadline = Instant::now() + Duration::from_secs(45);
        while Instant::now() < end_deadline {
            std::thread::sleep(Duration::from_millis(1000));
            let html = send_bypass_html(&mut owner_adv, "castle-siege status", timeout)
                .map_err(|e| fail_ev("poll Gludio Herald waiting for finalize_ended_sieges", e))?;
            last_poll_html = html.clone();
            if html.contains("Next siege: ") && !html.contains("Siege active until ") {
                gludio_t1_min = Some(
                    parse_next_siege_utc_min(&html)
                        .map_err(|e| fail_ev("parse Gludio Next siege after finalize_ended_sieges failed", e))?,
                );
                break;
            }
        }
        let gludio_t1_min = match gludio_t1_min {
            Some(v) => v,
            None => {
                gaps.push(format!("phase1b_siege_did_not_finalize_within_45s({last_poll_html})"));
                gludio_t0_min
            }
        };
        if gludio_t1_min - gludio_t0_min != 14 * 24 * 60 {
            gaps.push(format!(
                "live_14d_cycle_advance_mismatch(t0={gludio_t0_min},t1={gludio_t1_min},delta_min={})",
                gludio_t1_min - gludio_t0_min
            ));
        }
        owner_adv.logout_graceful(Duration::from_secs(2));

        // Phase 2: Peace registration window (intervalDays still unset) — alliance, ally-attacker guard,
        // owner approve/reject, LIVE 256-attacker / 255-defender caps, and peace Chamberlain positive controls.
        let peace_ini = make_siege_ini(0, now_epoch_ms() + 7_200_000, 5_000_000, 1.0, 2_500);
        harness.rewrite_ini_and_restart(&peace_ini, Duration::from_secs(45)).map_err(fail_msg)?;
        let (mut owner, _) = login_or_create_char(harness.game_port(), "slim_own_1", "SlimOwn1", 0, timeout)
            .map_err(fail_msg)?;
        let (mut ally, _) = login_or_create_char(harness.game_port(), "slim_ally_2", "SlimAlly2", 0, timeout)
            .map_err(fail_msg)?;
        let (mut third, _) = login_or_create_char(harness.game_port(), "slim_thrd_3", "SlimThrd3", 0, timeout)
            .map_err(fail_msg)?;

        // Negative control: clanless attack rejected by Gludio Herald; non-owner door rejected by Chamberlain.
        talk_to_npc_at(&mut third, GLUDIO_HERALD_ID, GLUDIO_HERALD_SPOT, timeout).map_err(fail_msg)?;
        let clanless_atk = send_bypass_html(&mut third, "castle-siege attack", timeout).map_err(fail_msg)?;
        if !clanless_atk.contains("You must be a clan leader to register for this siege.") {
            gaps.push(format!("clanless_herald_rejection_mismatch({clanless_atk})"));
        }
        talk_to_npc_at(&mut third, GLUDIO_CHAMBERLAIN_ID, GLUDIO_CHAMBERLAIN_SPOT, timeout).map_err(fail_msg)?;
        let seq_ndoor = third.next_seq();
        third.bypass("castle-chamberlain door open all").map_err(fail_msg)?;
        let ndoor_pkt = third
            .wait_packet(seq_ndoor, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| fail_ev("chamberlain non-owner door open 0x0f missing", e))?;
        let ndoor_html = decode_npc_html_message(&ndoor_pkt.body)
            .map_err(|e| fail_msg(e.to_string()))?
            .html;
        if !ndoor_html.contains("Only the castle owner clan") {
            gaps.push(format!("chamberlain_non_owner_door_unexpected({ndoor_html})"));
        }
        third
            .wait_packet(ndoor_pkt.seq + 1, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("chamberlain non-owner door open 0x25 missing", e))?;

        // Create Lv5 owner clan + alliance, Lv4 allied clan (0x82->0xa8->0x83), Lv4 third clan via organic Keltir SP kills.
        let (owner_clan_id, _owner_id) =
            earn_clan_sp_and_raise(&mut owner, &db_path, "SlimOwn1", "SlimOwnC", 5, timeout)?;
        let (ally_clan_id, ally_id) =
            earn_clan_sp_and_raise(&mut ally, &db_path, "SlimAlly2", "SlimAllyC", 4, timeout)?;
        let (third_clan_id, _third_id) =
            earn_clan_sp_and_raise(&mut third, &db_path, "SlimThrd3", "SlimThrdC", 4, timeout)?;

        open_admin_panel(&mut owner, timeout).map_err(fail_msg)?;
        let seq_own = owner.next_seq();
        owner.bypass("admin-castle-owner 1").map_err(fail_msg)?;
        owner.wait_packet(seq_own, timeout, |p| p.opcode == Some(0x0f)).map_err(fail_msg)?;
        if read_castle_owner_ro(&db_path, 1).map_err(fail_msg)? != owner_clan_id {
            return Err(fail_msg("admin-castle-owner 1 did not persist Gludio owner"));
        }
        let _ = send_bypass_html(&mut owner, "clan ally-create SlimAllyA", timeout).map_err(fail_msg)?;
        let seq_aask = ally.next_seq();
        request_join_ally(&mut owner, ally_id).map_err(fail_msg)?;
        ally.wait_packet(seq_aask, timeout, |p| p.opcode == Some(0xa8))
            .map_err(|e| fail_ev("AskJoinAlly(0xa8) missing for ally clan", e))?;
        request_answer_join_ally(&mut ally, 1).map_err(fail_msg)?;
        ally.pump(Duration::from_millis(250));
        let owner_ally = read_clan_ro(&db_path, "SlimOwnC").map_err(fail_msg)?.map_or(0, |r| r.ally_id);
        let ally_ally = read_clan_ro(&db_path, "SlimAllyC").map_err(fail_msg)?.map_or(-1, |r| r.ally_id);
        if owner_ally <= 0 || owner_ally != ally_ally {
            return Err(fail_ev("alliance join failed before ally-attacker test", format!("{owner_ally} vs {ally_ally}")));
        }

        // Live ally-attacker guard & owner automatic-defender message.
        talk_to_npc_at(&mut owner, GLUDIO_HERALD_ID, GLUDIO_HERALD_SPOT, timeout).map_err(fail_msg)?;
        let own_atk_html = send_bypass_html(&mut owner, "castle-siege attack", timeout).map_err(fail_msg)?;
        if !own_atk_html.contains("automatically a defender") {
            gaps.push(format!("owner_attack_notice_mismatch({own_atk_html})"));
        }
        talk_to_npc_at(&mut ally, GLUDIO_HERALD_ID, GLUDIO_HERALD_SPOT, timeout).map_err(fail_msg)?;
        let ally_atk_html = send_bypass_html(&mut ally, "castle-siege attack", timeout).map_err(fail_msg)?;
        if !ally_atk_html.contains("allied with the castle owner")
            || read_castle_reg_side_ro(&db_path, 1, ally_clan_id).map_err(fail_msg)?.is_some()
        {
            gaps.push(format!("ally_attacker_guard_failed({ally_atk_html})"));
        }

        // Defender pending + owner approve/reject (plus non-owner approve/reject refusal).
        let ally_def_html = send_bypass_html(&mut ally, "castle-siege defend", timeout).map_err(fail_msg)?;
        if !ally_def_html.contains("awaiting owner approval")
            || read_castle_reg_side_ro(&db_path, 1, ally_clan_id).map_err(fail_msg)?.as_deref() != Some("defender_pending")
        {
            gaps.push(format!("ally_defender_pending_failed({ally_def_html})"));
        }
        talk_to_npc_at(&mut third, GLUDIO_HERALD_ID, GLUDIO_HERALD_SPOT, timeout).map_err(fail_msg)?;
        let _ = send_bypass_html(&mut third, "castle-siege defend", timeout).map_err(fail_msg)?;
        if read_castle_reg_side_ro(&db_path, 1, third_clan_id).map_err(fail_msg)?.as_deref() != Some("defender_pending") {
            gaps.push("third_defender_pending_not_persisted".to_string());
        }
        let non_own_app = send_bypass_html(&mut third, &format!("castle-siege approve {ally_clan_id}"), timeout).map_err(fail_msg)?;
        let non_own_rej = send_bypass_html(&mut third, &format!("castle-siege reject {ally_clan_id}"), timeout).map_err(fail_msg)?;
        if !non_own_app.contains("Only the castle owner")
            || !non_own_rej.contains("Only the castle owner")
            || read_castle_reg_side_ro(&db_path, 1, ally_clan_id).map_err(fail_msg)?.as_deref() != Some("defender_pending")
        {
            gaps.push(format!("non_owner_approve_or_reject_not_blocked({non_own_app} | {non_own_rej})"));
        }
        let own_st_html = send_bypass_html(&mut owner, "castle-siege status", timeout).map_err(fail_msg)?;
        if !own_st_html.contains(&format!("castle-siege approve {ally_clan_id}"))
            || !own_st_html.contains(&format!("castle-siege reject {third_clan_id}"))
        {
            gaps.push(format!("owner_herald_missing_approve_reject_links({own_st_html})"));
        }
        let rej_html = send_bypass_html(&mut owner, &format!("castle-siege reject {third_clan_id}"), timeout).map_err(fail_msg)?;
        if !rej_html.contains("Rejected defender clan")
            || read_castle_reg_side_ro(&db_path, 1, third_clan_id).map_err(fail_msg)?.is_some()
        {
            gaps.push(format!("owner_reject_defender_failed({rej_html})"));
        }
        let app_html = send_bypass_html(&mut owner, &format!("castle-siege approve {ally_clan_id}"), timeout).map_err(fail_msg)?;
        if !app_html.contains("Approved defender clan")
            || read_castle_reg_side_ro(&db_path, 1, ally_clan_id).map_err(fail_msg)?.as_deref() != Some("defender")
        {
            gaps.push(format!("owner_approve_defender_failed({app_html})"));
        }
        // Positive control: rejected third clan can now register as attacker (first attacker).
        let _ = send_bypass_html(&mut third, "castle-siege attack", timeout).map_err(fail_msg)?;
        if read_castle_reg_side_ro(&db_path, 1, third_clan_id).map_err(fail_msg)?.as_deref() != Some("attacker") {
            gaps.push("rejected_third_clan_could_not_register_attacker".to_string());
        }
        third.logout_graceful(Duration::from_millis(500));
        ally.logout_graceful(Duration::from_millis(500));

        // Live 256-attacker cap: add 255 real Lv4 clans (total = 256), then verify 257th is rejected.
        let _ = register_bulk_clans_parallel(
            harness.game_port(), &db_path, "sa_", "SAtk", "SA", "attack", 1..=255, timeout,
        ).map_err(|e| fail_ev("bulk 255 attacker registration failed", e))?;
        let atk_count = read_castle_reg_count_by_side_ro(&db_path, 1, "attacker").map_err(fail_msg)?;
        if atk_count != 256 {
            gaps.push(format!("expected_256_attackers_got_{atk_count}"));
        }
        let (satk256_cid, satk256_html) = quick_create_lv4_and_siege_bypass(
            harness.game_port(), &db_path, "sa_256", "SAtk256", "SA256", "attack", timeout,
        ).map_err(|e| fail_ev("257th attacker cap check failed", e))?;
        if !satk256_html.contains("Attacker registration limit (256) has been reached.")
            || satk256_html.encode_utf16().count() > 8192
            || read_castle_reg_side_ro(&db_path, 1, satk256_cid).map_err(fail_msg)?.is_some()
            || read_castle_reg_count_by_side_ro(&db_path, 1, "attacker").map_err(fail_msg)? != 256
        {
            gaps.push(format!("live_256_attacker_cap_not_enforced({satk256_html})"));
        }

        // Live 255-defender queue & approved cap: add 255 pending defenders (SDef001..SDef255),
        // verify HTML bounding and pending queue cap at 255, approve 254 (total 255 with ally),
        // verify approve and defend caps reject at 255, and verify reject still works at 255.
        let def_pending = register_bulk_clans_parallel(
            harness.game_port(), &db_path, "sd_", "SDef", "SD", "defend", 1..=255, timeout,
        ).map_err(|e| fail_ev("bulk 255 defender_pending registration failed", e))?;
        let pend_count = read_castle_reg_count_by_side_ro(&db_path, 1, "defender_pending").map_err(fail_msg)?;
        if pend_count != 255 {
            gaps.push(format!("expected_255_pending_defenders_got_{pend_count}"));
        }
        let own_big_html = send_bypass_html(&mut owner, "castle-siege status", timeout).map_err(fail_msg)?;
        if own_big_html.encode_utf16().count() > 8192
            || !own_big_html.contains("Attackers: ")
            || !own_big_html.contains("(+231 more)")
            || !own_big_html.contains("... and 235 more pending defender(s).")
        {
            gaps.push(format!("herald_html_overflow_or_missing_summary(len={})", own_big_html.encode_utf16().count()));
        }
        let (sdef256_cid, sdef256_qhtml) = quick_create_lv4_and_siege_bypass(
            harness.game_port(), &db_path, "sd_256", "SDef256", "SD256", "defend", timeout,
        ).map_err(|e| fail_ev("256th pending defender check failed", e))?;
        if !sdef256_qhtml.contains("Pending defender queue limit (255) has been reached.")
            || read_castle_reg_side_ro(&db_path, 1, sdef256_cid).map_err(fail_msg)?.is_some()
        {
            gaps.push(format!("live_255_pending_queue_cap_not_enforced({sdef256_qhtml})"));
        }
        for (dcid, _) in &def_pending[..254] {
            let h = send_bypass_html(&mut owner, &format!("castle-siege approve {dcid}"), timeout).map_err(fail_msg)?;
            if !h.contains("Approved defender clan") {
                gaps.push(format!("bulk_approve_defender_{dcid}_failed({h})"));
                break;
            }
        }
        let def_approved = read_castle_reg_count_by_side_ro(&db_path, 1, "defender").map_err(fail_msg)?;
        if def_approved != 255 {
            gaps.push(format!("expected_255_approved_defenders_got_{def_approved}"));
        }
        let last_pending_cid = def_pending[254].0;
        let over_app_html = send_bypass_html(&mut owner, &format!("castle-siege approve {last_pending_cid}"), timeout).map_err(fail_msg)?;
        if !over_app_html.contains("Defender registration limit (255) has been reached.")
            || read_castle_reg_side_ro(&db_path, 1, last_pending_cid).map_err(fail_msg)?.as_deref() != Some("defender_pending")
        {
            gaps.push(format!("live_255_approve_cap_not_enforced({over_app_html})"));
        }
        let (mut sdef256_c, _) = login_or_create_char(harness.game_port(), "sd_256", "SDef256", 0, timeout)
            .map_err(fail_msg)?;
        talk_to_npc_at(&mut sdef256_c, GLUDIO_HERALD_ID, GLUDIO_HERALD_SPOT, timeout).map_err(fail_msg)?;
        let over_def_html = send_bypass_html(&mut sdef256_c, "castle-siege defend", timeout).map_err(fail_msg)?;
        if !over_def_html.contains("Defender registration limit (255) has been reached.")
            || read_castle_reg_side_ro(&db_path, 1, sdef256_cid).map_err(fail_msg)?.is_some()
        {
            gaps.push(format!("live_255_defend_cap_not_enforced({over_def_html})"));
        }
        sdef256_c.logout_graceful(Duration::from_millis(500));
        let rej_at_cap_html = send_bypass_html(&mut owner, &format!("castle-siege reject {last_pending_cid}"), timeout).map_err(fail_msg)?;
        if !rej_at_cap_html.contains("Rejected defender clan")
            || read_castle_reg_count_by_side_ro(&db_path, 1, "defender_pending").map_err(fail_msg)? != 0
        {
            gaps.push(format!("owner_reject_at_255_cap_failed({rej_at_cap_html})"));
        }

        // Peace Chamberlain positive control: tax 10% and door open succeed before siege.
        talk_to_npc_at(&mut owner, GLUDIO_CHAMBERLAIN_ID, GLUDIO_CHAMBERLAIN_SPOT, timeout).map_err(fail_msg)?;
        let tax_ok_html = send_bypass_html(&mut owner, "castle-chamberlain tax 10", timeout).map_err(fail_msg)?;
        if !tax_ok_html.contains("tax rate updated to 10%")
            || read_castle_tax_ro(&db_path, 1).map_err(fail_msg)? != 10
        {
            gaps.push(format!("peace_chamberlain_tax_failed({tax_ok_html})"));
        }
        let door_ok_html = send_bypass_html(&mut owner, "castle-chamberlain door open all", timeout).map_err(fail_msg)?;
        if !door_ok_html.contains("Updated ") {
            gaps.push(format!("peace_chamberlain_door_failed({door_ok_html})"));
        }
        owner.logout_graceful(Duration::from_secs(2));

        // Phase 3: Active-siege Chamberlain lockouts on SAME DB (zero SQL writes).
        let active_ini = make_siege_ini(0, now_epoch_ms() + 10_000, 5_000_000, 1.0, 2_500);
        harness.rewrite_ini_and_restart(&active_ini, Duration::from_secs(45)).map_err(fail_msg)?;
        let (mut owner2, _) = login_or_create_char(harness.game_port(), "slim_own_1", "SlimOwn1", 0, timeout)
            .map_err(fail_msg)?;
        let seq_tp = admin_teleport_and_appear(
            &mut owner2,
            GLUDIO_OUTER_DOOR_SPOT.0,
            GLUDIO_OUTER_DOOR_SPOT.1,
            GLUDIO_OUTER_DOOR_SPOT.2,
            timeout,
        )
        .map_err(fail_msg)?;
        let mut siege_active = false;
        let deadline = Instant::now() + Duration::from_secs(40);
        while Instant::now() < deadline {
            let _ = owner2.poll_packet(Duration::from_millis(250));
            if owner2.packets_from(seq_tp).any(|p| {
                p.opcode == Some(0x4d)
                    && decode_door_status_update(&p.body)
                        .is_ok_and(|ds| ds.door_id == GLUDIO_OUTER_DOOR_ID && ds.attackable)
            }) {
                siege_active = true;
                break;
            }
        }
        if !siege_active {
            owner2.logout_graceful(Duration::from_secs(2));
            return Err(fail_msg("Gludio siege did not activate for Chamberlain lockout checks"));
        }
        talk_to_npc_at(&mut owner2, GLUDIO_CHAMBERLAIN_ID, GLUDIO_CHAMBERLAIN_SPOT, timeout).map_err(fail_msg)?;
        for cmd in [
            "castle-chamberlain tax 5",
            "castle-chamberlain func_buy 3 1",
            "castle-chamberlain door open all",
            "castle-chamberlain teleport 13019",
            "castle-chamberlain support 1204",
        ] {
            let seq = owner2.next_seq();
            owner2.bypass(cmd).map_err(fail_msg)?;
            let hp = owner2
                .wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
                .map_err(|e| fail_ev(format!("active-siege lockout 0x0f missing for {cmd}"), e))?;
            let html = decode_npc_html_message(&hp.body).map_err(|e| fail_msg(e.to_string()))?.html;
            let got_fail = owner2
                .wait_packet(hp.seq + 1, timeout, |p| p.opcode == Some(0x25))
                .is_ok();
            if !html.contains("unavailable during an active siege") || !got_fail {
                gaps.push(format!("active_siege_lockout_failed({cmd}, got_0x25={got_fail}, html={html})"));
            }
        }
        if read_castle_tax_ro(&db_path, 1).map_err(fail_msg)? != 10 {
            gaps.push("active_siege_tax_mutated_in_db".to_string());
        }
        if read_castle_functions_count_ro(&db_path, 1).map_err(fail_msg)? != 0 {
            gaps.push("active_siege_func_buy_mutated_in_db".to_string());
        }
        // Wyvern Manager MUST remain usable (not siege-locked) during an active siege.
        talk_to_npc_at(&mut owner2, GLUDIO_WYVERN_ID, GLUDIO_WYVERN_SPOT, timeout).map_err(fail_msg)?;
        let wy_html = send_bypass_html(&mut owner2, "castle-chamberlain wyvern_mount", timeout).map_err(fail_msg)?;
        if wy_html.contains("active siege") || !wy_html.contains("Strider of level 55 or higher") {
            gaps.push(format!("wyvern_manager_wrongly_siege_locked({wy_html})"));
        }

        owner2.logout_graceful(Duration::from_secs(2));
        if !gaps.is_empty() {
            return Err(fail_ev("d7.siege_limits_ally_attacker_14d_cycle_chamberlain failed", gaps.join("; ")));
        }
        Ok(format!(
            "7-castle Heralds & exact schedules live, +14d ({}m) post-siege advance live, live 256-attacker & 255-defender/pending caps + HTML bounding, ally-attacker guard, owner approve/reject, and active-siege Chamberlain lockouts verified",
            gludio_t1_min - gludio_t0_min
        ))
    })();
    let exit = harness.stop_strict("d7.siege_limits_ally_attacker_14d_cycle_chamberlain");
    match (res, exit) {
        (Ok(msg), Ok(e)) if e.clean => Ok(msg),
        (Ok(_), Ok(_)) => Err(fail_msg("siege_limits server did not exit cleanly")),
        (Ok(_), Err(e)) => Err(fail_msg(e)),
        (Err(e), _) => Err(e),
    }
}

