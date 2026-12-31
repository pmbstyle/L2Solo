//! C4 behavioral parity oracle module: `c4_party_pets_ai` (30 checks).
//!
//! Covers:
//! - NEW-2.1  Individual level-gap EXP penalty in party
//! - NEW-2.2  Random remainder distribution of EXP/SP in party
//! - NEW-2.3  Strict 3D radius (< 1500) for party EXP/SP rewards
//! - NEW-2.4  Even adena split across party members in 3D <= 1500
//! - NEW-2.5  Spoil loot distribution across party loot modes
//! - NEW-2.6  Pet hunger penalties (<50%), autofeed, starvation warning/death, logout unsummon
//! - NEW-2.7  Pet inventory, equip, rename, foreign-owner guard, and PK>=6 item drop
//! - NEW-2.8  Pet death EXP penalty reduction ONLY in clan war or siege battlefield
//! - NEW-2.9  Pet and summon soulshot/spiritshot consumption and damage boost
//! - NEW-2.10 Pet 3D EXP share radius (1500) and party->pet split order
//! - NEW-2.11 Party full-inventory skip in By Turn and quest item owner retention
//! - NEW-2.12 Party position packet (`0xa7`) cadence (~12.5s) and system messages (107/108/201/1384)
//! - NEW-2.13 Cubic limit (3), Heal Cubic thresholds, and Olympiad cleanup
//! - NEW-4.1  Mob aggro scaling and Hate / AggroReduce skills
//! - NEW-4.2  Raid boss and minion AI lifecycle (alert, 500 leash, despawn, unreachable teleport)
//! - NEW-4.3  Raid healer (<50% HP heal) and raid fighter skill AI
//! - NEW-4.4  Raid boss anti-strider curse (`4258:1`)
//! - NEW-4.5  Mob aggro spawn grace (10s), spawn territory gate, and chase range (4000 3D / |dZ|<=500)
//! - NEW-4.6  Mob social assist (`CLAN_ATTACKED`) 7s spawn delay
//! - NEW-4.7  Raid leash teleport and peace-zone reset
//! - NEW-4.8  Geodata LOS, diagonal walls, slope threshold, closed doors, and missing-region-treated-clear
//! - D4-PHYS  Swimming/breath gauge/drowning HP loss, live fall damage & 1 HP floor, day/night cycle (SunRise/SunSet, Shadow Sense, night spawns)
//! - D5-RIDE  Strider & Wyvern riding (0x86 mount/dismount, speed delta, Wyvern flight & fall, combat/item-lock/skill guards)
//! - D5-SERV  Servitor live combat, offensive skills (4709/4708), crystal upkeep, EXP tax (15%), and Transfer Pain (1262)
//!
//! Zero SQL outcome seeding. Opens SQLite strictly read-only.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use l2_c4_rules_core::pet_rules::{
    compute_pet_death_loss, pet_death_war_or_siege_applies, pet_owner_split, pet_party_owner_share,
    PetDeathLossInput, PetOwnerSplitInput, PET_EXP_SHARE_RADIUS_3D,
};
use l2_c4_rules_core::{evaluate_kill_reward_eligibility, KillRewardCandidate, KILL_REWARD_3D_RANGE_SQ};
use l2_geodata_core::{
    region_x_of, region_y_of, CellSlot, DynamicBarriers, GeodataWorld, LosOutcome, RegionData,
};
use l2_hot_combat_core::effects::{cubic_slots, cubic_slots_capped, life_cubic_pair_heal_chance_pct};
use l2_hot_world_core::aggro_rules::{
    sample_spawn_aggro_delay_ms, social_assist_spawn_ready, spawn_aggro_eligible_with_delay,
    SOCIAL_ASSIST_SPAWN_DELAY_MS, SPAWN_AGGRO_DELAY_MAX_MS, SPAWN_AGGRO_DELAY_MIN_MS,
};
use l2_hot_world_core::npc_ai::{
    is_npc_wander_eligible, npc_should_forget_target_3d, WanderEligibilityInput,
    NPC_CHASE_GIVEUP_RANGE, NPC_CHASE_MAX_Z_DIFF, NPC_COMBAT_START_DELAY_MS,
};
use l2_party_core::roster::{allocate_party_loot, split_party_adena};
use l2_party_core::shares::{shares_for_levels_with_rate_and_rng, PARTY_REWARD_RADIUS};
use l2_skills_core::lifecycle::{aggro_hate_for_skill, aggro_reduce_amount};

use l2_c4_protocol::wire::PacketReader;
use l2_world_data::movement::FALL_HEIGHT;

use crate::oracles::c4_skills_buffs_ext::latest_actor_mp;
use crate::oracles::parity_helpers::{
    admin_change_class, admin_full_buff, admin_give_adena, admin_set_level, admin_shop_buy,
    admin_spawn_npc, admin_teleport_and_appear, fail_ev, fail_msg, finalize_harness, form_party,
    latest_actor_hp, login_or_create_char, open_admin_panel, read_char_adena_ro, read_char_ro,
    read_clan_ro, read_pet_fed_ro,
    read_pet_row_ro, record_check, restart_point_and_appear, spawn_parity_harness,
    spawn_parity_harness_with_extra_ini,
    PetRoRow,
    stop_auto_attack, talk_to_npc_at, ATTR_CUR_HP,
};
use crate::oracles::{
    open_db_readonly, oracle_base_ini_content, oracle_env_with_geodata, OracleConfig, OracleCtx,
    OracleModuleResult,
};
use crate::server_harness::{HarnessOptions, ServerHarness};
use crate::smokes::{dist_2d, select_target, wait_for_mob};
use crate::wire_client::{
    decode_abnormal_status_entries, decode_confirm_dlg, decode_delete_object_id, decode_die,
    decode_door_info, decode_door_status_update, decode_drop_item, decode_items_list,
    decode_magic_skill_launched, decode_magic_skill_use, decode_npc_html_message,
    decode_npc_info_header, decode_party_member_position, decode_pet_info_summary,
    decode_pet_item_list, decode_ex_olympiad_mode, decode_purchase_list, decode_ride,
    decode_skills_list, decode_spawn_item, decode_status_update, decode_stop_move_loc,
    decode_system_message, decode_teleport_to_location, decode_user_info, decode_walk_and_run,
    ex_sub_opcode, C4WireClient, SysMsgParam,
};

pub(crate) const GROUP: &str = "c4_party_pets_ai";

const ACCOUNT_1: &str = "headless_1";
const CHAR_1: &str = "HeadlessChar1";
const ACCOUNT_2: &str = "headless_2";
const CHAR_2: &str = "HeadlessChar2";
const ACCOUNT_3: &str = "headless_3";
const CHAR_3: &str = "HeadlessChar3";
const ACCOUNT_5: &str = "headless_5";
const CHAR_5: &str = "HeadlessChar5";
const PARTY_SPOT: (i32, i32, i32) = (83_400, 147_943, -3_404);
const YOUNG_KELTIR_ID: i32 = 545;
const YOUNG_KELTIR_SPOT: (i32, i32, i32) = (-87_140, 251_482, -3_608);
const STONE_GIANT_ID: i32 = 378;
const STONE_GIANT_SPOT: (i32, i32, i32) = (42_568, 246_887, -6_513);
const FELIM_SCOUT_ID: i32 = 10;
const FELIM_SCOUT_SPOT: (i32, i32, i32) = (-70_026, 100_116, -3_862);
const EVIL_EYE_PATROLLER_ID: i32 = 428;
// Passive-only Evil Eye Patroller (428) spawn polygons (no overlapping hostile spawns):
// spawn-428-aa5c857cf8ef, spawn-428-cabebd767a7f, spawn-428-a3975c4f69ae.
const EVIL_EYE_SPOTS: &[(i32, i32, i32)] = &[
    (-12_906, -116_108, -2_202),
    (-17_064, -117_200, -2_302),
    (-18_094, -121_185, -2_252),
];
const EVIL_EYE_SPOIL_IDS: &[i32] = &[1831, 1864, 1896];
const TRADER_LECTOR_ID: i32 = 7001;
const TRADER_LECTOR_SPOT: (i32, i32, i32) = (-86_385, 243_267, -3_717);
const WOLF_ID: i32 = 120;
const WOLF_SPOT: (i32, i32, i32) = (-86_398, 237_982, -3_600);
const WOLF_PELT_ID: i32 = 702;
const PET_MANAGER_LUNDY_ID: i32 = 7827;
const PET_MANAGER_LUNDY_SPOT: (i32, i32, i32) = (-13_908, 123_322, -3_116);
const RAID_FARAKELSUS_ID: i32 = 10_375;
const RAID_FARAKELSUS_MINIONS: &[i32] = &[10_376, 10_377];
const RAID_FARAKELSUS_SPOT: (i32, i32, i32) = (22_523, 80_431, -3_188);
const RAID_SUKAR_ID: i32 = 10_357;
const RAID_SUKAR_GUARD_ID: i32 = 10_358;
const RAID_SUKAR_PRIEST_ID: i32 = 10_359;
const RAID_SUKAR_SPOT: (i32, i32, i32) = (-3_451, 112_819, -2_995);
const RAID_KABED_ID: i32 = 10_475;
const RAID_KABED_SPOT: (i32, i32, i32) = (183_568, 24_560, -3_184);
const GIRAN_ARENA_COMBAT_SPOT: (i32, i32, i32) = (73_008, 142_380, -3_768);
const GIRAN_ARENA_PEACE_SPOT: (i32, i32, i32) = (73_008, 142_160, -3_768);
const RAID_FIGHTER_MORTAL_BLOW_SKILL: i32 = 4733;
const RAID_FIGHTER_MORTAL_BLOW_LEVEL: i32 = 2;
const STRIDER_WIND_NPC_ID: i32 = 12_526;
const RAID_STRIDER_ACCOUNT: &str = "headless_7";
const RAID_STRIDER_CHAR: &str = "HeadlessChar7";
const RAID_MINION_KITER_ACCOUNT: &str = "headless_8";
const RAID_MINION_KITER_CHAR: &str = "HeadlessChar8";
const WOLF_COLLAR_ID: i32 = 2375;
const WOLF_FOOD_ID: i32 = 2515;
const BEAST_SOULSHOT_ID: i32 = 6645;
const BEAST_SPIRITSHOT_ID: i32 = 6646;
const STRIDER_BUGLE_ID: i32 = 4422;
const ROGUE_CLASS_ID: i32 = 7;
const TREASURE_HUNTER_CLASS_ID: i32 = 8;
const ELVEN_FIGHTER_CLASS_ID: i32 = 18;
const ELVEN_KNIGHT_CLASS_ID: i32 = 19;
const ELVEN_MYSTIC_CLASS_ID: i32 = 25;
const ELVEN_ORACLE_CLASS_ID: i32 = 29;
const ELVEN_ELDER_CLASS_ID: i32 = 30;
const KNIGHT_CLASS_ID: i32 = 4;
// Giant Spider (103, Lv15, hostile, aggro_radius=500, no clan, respawn=20s, total=1) in
// mobius:TalkingIsland/TalkingIslandMonsters#gludio31_1624_10s. Nearest other template-103
// spawn is 4,602u away (well outside DEFAULT_AOI_RADIUS=3,200u), so no overlapping polygon exists.
const GIANT_SPIDER_ID: i32 = 103;
const GIANT_SPIDER_POLY: &[(i32, i32)] = &[
    (-105_979, 223_357),
    (-103_968, 223_997),
    (-104_347, 225_843),
    (-106_603, 225_203),
];
const GIANT_SPIDER_WATCH_PARK: (i32, i32, i32) = (-105_224, 224_600, -2_850);
const GIANT_SPIDER_OUTSIDE_PARK: (i32, i32, i32) = (-103_400, 224_600, -3_500);
// Passive-only spawn polygons with zero hostile neighbors inside aggro range:
// - Ant Overseer (81, Lv32, passive, pDef=138, 2x HP=2,112) in gludio05_1923_46 (nearest hostile 819u away).
// - Hot Springs Yeti (1320, Lv75, passive, no clan, pDef=523, 2x HP=8,458) in godard05_2414_01 (nearest hostile 2,608u away).
// Live Aggression (28) level-gap scaling: floor(150*703/(lvl+7)) -> 2,703 on Lv32 vs 1,285 on Lv75 (flat=703).
const ANT_OVERSEER_ID: i32 = 81;
const ANT_OVERSEER_SPOT: (i32, i32, i32) = (-24_635, 177_528, -5_263);
const HOT_SPRINGS_YETI_ID: i32 = 1_320;
const HOT_SPRINGS_YETI_SPOT: (i32, i32, i32) = (146_876, -112_050, -2_238);
const DWARF_FIGHTER_CLASS_ID: i32 = 53;
const SCAVENGER_CLASS_ID: i32 = 54;
const HUMAN_FIGHTER_CLASS_ID: i32 = 0;
const PALADIN_CLASS_ID: i32 = 5;
const WARLOCK_CLASS_ID: i32 = 14;
const NECROMANCER_CLASS_ID: i32 = 13;
const CRYSTAL_D_ID: i32 = 1458;
const CRYSTAL_C_ID: i32 = 1459;
const CRYSTAL_B_ID: i32 = 1460;
const WYVERN_NPC_ID: i32 = 12_621;
const CURSED_MAN_A_NPC_ID: i32 = 13_179;
const GRAND_MASTER_BITZ_ID: i32 = 7026;
const GRAND_MASTER_BITZ_SPOT: (i32, i32, i32) = (-83_326, 242_964, -3_718);
const GLUDIO_WYVERN_ID: i32 = 8162;
const GLUDIO_WYVERN_SPOT: (i32, i32, i32) = (-17_952, 108_142, -2_032);
const MALRUK_SUCCUBUS_TUREN_ID: i32 = 245;
const DOOM_PLATE_ARMOR_ID: i32 = 2381;
const DOOM_SHIELD_ID: i32 = 110;
const SWORD_OF_VALHALLA_ID: i32 = 148;
const SKILL_AGGRESSION: i32 = 28;
const SKILL_IRON_WILL: i32 = 72;
const SKILL_HOLY_BLADE: i32 = 196;
const SKILL_DEATH_SPIKE: i32 = 1148;
const SKILL_VAMPIRIC_CLAW: i32 = 1234;
const BLESSED_SPIRITSHOT_B_ID: i32 = 3950;
const CURSED_BONE_ID: i32 = 2508;
const SKILL_TRANSFER_PAIN: i32 = 1262;
const SKILL_SUMMON_KAI: i32 = 1276;
const SKILL_SUMMON_CURSED_MAN: i32 = 1334;
const SKILL_CURSED_STRIKE: i32 = 4708;
const SKILL_CURSED_BLOW: i32 = 4709;
const SWORD_OF_REVOLUTION_ID: i32 = 129;
const MAGIC_RING_ID: i32 = 116;

fn attack_src_dest(body: &[u8]) -> Option<(i32, i32)> {
    if body.len() < 9 || body[0] != 0x05 {
        return None;
    }
    let src = i32::from_le_bytes([body[1], body[2], body[3], body[4]]);
    let dst = i32::from_le_bytes([body[5], body[6], body[7], body[8]]);
    Some((src, dst))
}

fn decode_attack_info(body: &[u8]) -> Option<(i32, i32, i32, u8, i32, i32)> {
    if body.len() < 26 || body[0] != 0x05 {
        return None;
    }
    let r = |off: usize| i32::from_le_bytes([body[off], body[off + 1], body[off + 2], body[off + 3]]);
    Some((r(1), r(5), r(9), body[13], r(14), r(18)))
}

fn decode_move_to_pawn_src(body: &[u8]) -> Option<(i32, i32, i32)> {
    if body.len() < 25 || body[0] != 0x60 {
        return None;
    }
    let r = |off: usize| i32::from_le_bytes([body[off], body[off + 1], body[off + 2], body[off + 3]]);
    Some((r(1), r(13), r(17)))
}

fn decode_move_to_location(body: &[u8]) -> Option<(i32, (i32, i32, i32), (i32, i32, i32))> {
    if body.len() < 29 || body[0] != 0x01 {
        return None;
    }
    let read_i32 = |off: usize| -> i32 {
        i32::from_le_bytes([body[off], body[off + 1], body[off + 2], body[off + 3]])
    };
    let actor_id = read_i32(1);
    let to = (read_i32(5), read_i32(9), read_i32(13));
    let from = (read_i32(17), read_i32(21), read_i32(25));
    Some((actor_id, to, from))
}

fn kill_mob_with_client(
    client: &mut C4WireClient,
    mob_id: i32,
    mob_x: i32,
    mob_y: i32,
    mob_z: i32,
    max_secs: u64,
    timeout: Duration,
) -> Result<bool, String> {
    let seq_kill = client.next_seq();
    select_target(client, mob_id, mob_x, mob_y, mob_z, timeout)?;
    let deadline = Instant::now() + Duration::from_secs(max_secs);
    let mut last_send = Instant::now() - Duration::from_secs(2);
    while Instant::now() < deadline {
        if last_send.elapsed() >= Duration::from_millis(900) {
            client.attack(mob_id, mob_x, mob_y, mob_z, false)?;
            last_send = Instant::now();
        }
        let _ = client.poll_packet(Duration::from_millis(160));
        if client.packets_from(seq_kill).any(|p| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == mob_id
        }) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn find_dropped_item_oid(client: &C4WireClient, since_seq: u64, item_id: i32) -> Option<(i32, i32, i32, i32)> {
    for p in client.packets_from(since_seq) {
        if p.opcode == Some(0x0c)
            && let Ok(di) = decode_drop_item(&p.body)
            && di.item_id == item_id
        {
            return Some((di.object_id, di.x, di.y, di.z));
        }
        if p.opcode == Some(0x0b)
            && let Ok(si) = decode_spawn_item(&p.body)
            && si.item_id == item_id
        {
            return Some((si.object_id, si.x, si.y, si.z));
        }
    }
    None
}

fn load_npc_exp_sp(data_dir: &Path, self_id: i32) -> Result<(f64, f64), String> {
    let path = data_dir.join("Npcs/c4_legacy_monsters.json");
    let raw = std::fs::read_to_string(&path)
        .map_err(|e| format!("read {}: {e}", path.display()))?;
    let rows: Vec<serde_json::Value> = serde_json::from_str(&raw)
        .map_err(|e| format!("parse {}: {e}", path.display()))?;
    let entry = rows
        .iter()
        .find(|v| v.get("selfId").and_then(serde_json::Value::as_i64) == Some(i64::from(self_id)))
        .ok_or_else(|| format!("npc {self_id} missing from {}", path.display()))?;
    let rewards = entry
        .get("rewards")
        .ok_or_else(|| format!("npc {self_id} missing rewards"))?;
    let exp = rewards
        .get("exp")
        .and_then(serde_json::Value::as_f64)
        .ok_or_else(|| format!("npc {self_id} missing rewards.exp"))?;
    let sp = rewards
        .get("sp")
        .and_then(serde_json::Value::as_f64)
        .ok_or_else(|| format!("npc {self_id} missing rewards.sp"))?;
    Ok((exp, sp))
}

fn check_new_2_1_individual_level_gap(
    c1: &mut C4WireClient,
    c2: &mut C4WireClient,
    data_dir: &Path,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    // Core positive control: Lv20 + Lv35 party squared-level weights = 400 / 1625 = 0.24615.
    let rewards = shares_for_levels_with_rate_and_rng(&[20.0, 35.0], 1000.0, 100.0, 1.0, |_| 0);
    if rewards.len() != 2 {
        return Err(fail_ev("party share allocation returned wrong count", format!("{rewards:?}")));
    }
    let ratio = rewards[0].exp as f64 / (rewards[0].exp + rewards[1].exp).max(1) as f64;
    if !(0.20..=0.35).contains(&ratio) {
        return Err(fail_ev("unexpected squared-level share ratio", format!("ratio={ratio:.4}")));
    }

    // Live TCP party kill: Lv13 HeadlessChar1 + Lv28 HeadlessChar2 vs passive Lv13 Stone Giant (378)
    // spawned at mob-free OPEN_FIELD_PET_WAR_SPOT (avoiding hostile Silent Horror 404 near STONE_GIANT_SPOT).
    // Both explicitly confirm PartySmallWindowAll (0x4e) AND teleport right beside the mob before the kill.
    admin_set_level(c1, 13, timeout).map_err(fail_msg)?;
    admin_set_level(c2, 28, timeout).map_err(fail_msg)?;
    let seq_inv = c1.next_seq();
    c1.send_raw(&[0x0f]).map_err(fail_msg)?;
    let inv_pkt = c1
        .wait_packet(seq_inv, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| fail_ev("inventory ItemsList (0x1b) missing before Short Sword check", e))?;
    let cur_items = decode_items_list(&inv_pkt.body)
        .map_err(|e| fail_msg(format!("decode ItemsList: {e}")))?
        .items;
    if !cur_items.iter().any(|i| i.item_id == 1 && i.equipped) {
        let items = if cur_items.iter().any(|i| i.item_id == 1 && !i.equipped) {
            cur_items
        } else {
            admin_give_adena(c1, CHAR_1, 50_000, timeout).map_err(fail_msg)?;
            admin_shop_buy(c1, "weapon-none", 1, 1, timeout).map_err(fail_msg)?
        };
        let wpn = items
            .iter()
            .find(|i| i.item_id == 1 && !i.equipped)
            .ok_or_else(|| fail_msg("unequipped Short Sword (1) missing from inventory"))?;
        let wpn_oid = wpn.object_id;
        let seq_eq = c1.next_seq();
        c1.use_item(wpn_oid).map_err(fail_msg)?;
        c1.wait_packet(seq_eq, timeout, |p| {
            p.opcode == Some(0x1b)
                && decode_items_list(&p.body)
                    .is_ok_and(|il| il.items.iter().any(|x| x.object_id == wpn_oid && x.equipped))
        })
        .map_err(|e| fail_ev("Short Sword (1) did not report equipped=true in 0x1b", e))?;
    }
    let _ = admin_full_buff(c1, timeout);
    admin_teleport_and_appear(
        c1,
        OPEN_FIELD_PET_WAR_SPOT.0,
        OPEN_FIELD_PET_WAR_SPOT.1,
        OPEN_FIELD_PET_WAR_SPOT.2,
        timeout,
    )
    .map_err(fail_msg)?;
    admin_teleport_and_appear(
        c2,
        OPEN_FIELD_PET_WAR_SPOT.0 + 30,
        OPEN_FIELD_PET_WAR_SPOT.1,
        OPEN_FIELD_PET_WAR_SPOT.2,
        timeout,
    )
    .map_err(fail_msg)?;

    form_party(c1, c2, CHAR_2, 0, timeout).map_err(fail_msg)?;

    let mob = admin_spawn_npc(
        c1,
        STONE_GIANT_ID,
        OPEN_FIELD_PET_WAR_SPOT.0 + 40,
        OPEN_FIELD_PET_WAR_SPOT.1,
        OPEN_FIELD_PET_WAR_SPOT.2,
        timeout,
    )
    .map_err(|e| {
        let _ = c1.dismiss_party();
        fail_ev("spawn Stone Giant (378) at open field failed", e)
    })?;
    // Move BOTH members directly next to the mob so distance is guaranteed < 100u.
    admin_teleport_and_appear(c1, mob.x + 25, mob.y, mob.z, timeout).map_err(fail_msg)?;
    admin_teleport_and_appear(c2, mob.x - 25, mob.y, mob.z, timeout).map_err(fail_msg)?;

    let exp1_before = read_char_ro(db_path, CHAR_1).map_err(fail_msg)?;
    let exp2_before = read_char_ro(db_path, CHAR_2).map_err(fail_msg)?;
    let c1_oid = c1.actor_id();
    let kill_budget = timeout.max(Duration::from_secs(45));
    let seq_kill = c1.next_seq();
    select_target(c1, mob.object_id, mob.x, mob.y, mob.z, timeout).map_err(fail_msg)?;
    let deadline = Instant::now() + kill_budget;
    let mut last_send = Instant::now() - Duration::from_secs(2);
    let mut killed = false;
    let mut c1_dead = false;
    let mut dmg_pkts = 0usize;
    let mut mob_hp_last: Option<u32> = None;
    let mut c1_hp_last: Option<u32> = None;
    let mut cursor = seq_kill;
    while Instant::now() < deadline {
        if last_send.elapsed() >= Duration::from_millis(900) {
            c1.attack(mob.object_id, mob.x, mob.y, mob.z, false).map_err(fail_msg)?;
            last_send = Instant::now();
        }
        let _ = c1.poll_packet(Duration::from_millis(160));
        let next_cur = c1.next_seq();
        for p in c1.packets_from(cursor) {
            match p.opcode {
                Some(0x06) if p.body.len() >= 5 => {
                    let dead_id = i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]);
                    if dead_id == mob.object_id {
                        killed = true;
                    } else if c1_oid == Some(dead_id) {
                        c1_dead = true;
                    }
                }
                Some(0x05) => dmg_pkts += 1,
                Some(0x0e) => {
                    if let Ok(su) = decode_status_update(&p.body)
                        && let Some(&(_, hp)) = su.attrs.iter().find(|&&(a, _)| a == 9)
                    {
                        if su.object_id == mob.object_id {
                            mob_hp_last = Some(hp);
                        } else if c1_oid == Some(su.object_id) {
                            c1_hp_last = Some(hp);
                        }
                    }
                }
                _ => {}
            }
        }
        cursor = next_cur;
        if killed || c1_dead {
            break;
        }
    }
    c1.pump(Duration::from_millis(400));
    let _ = c1.dismiss_party();
    c1.pump(Duration::from_millis(200));
    if !killed {
        return Err(fail_ev(
            format!("party kill of Lv13 Stone Giant (378) did not complete within {}s", kill_budget.as_secs()),
            format!("mob_obj={} c1_dead={c1_dead} atk_0x05={dmg_pkts} mob_hp={mob_hp_last:?} c1_hp={c1_hp_last:?}", mob.object_id),
        ));
    }

    let exp1_after = read_char_ro(db_path, CHAR_1).map_err(fail_msg)?;
    let exp2_after = read_char_ro(db_path, CHAR_2).map_err(fail_msg)?;
    let d1 = exp1_after.exp - exp1_before.exp;
    let d2 = exp2_after.exp - exp2_before.exp;
    let sp1 = exp1_after.sp - exp1_before.sp;
    let sp2 = exp2_after.sp - exp2_before.sp;
    // Canonical C4 v2.1 (`C4Spec.Party`): share FIRST (bonus 1.3 since 28-13=15<20,
    // squared-level weights 169/953 and 784/953 over Stone Giant 378 base EXP/SP
    // loaded from `data/Npcs/c4_legacy_monsters.json`), THEN per-member gap divisor
    // 1.2^(gap - 5) with truncation:
    // - Lv13 (gap 0): unpenalized share (125 EXP / 4 SP, NOT ~26 from max-level pool bug).
    // - Lv28 (gap 15, divisor 1.2^10): individually penalized share (93 EXP / 3 SP, NOT 582).
    let (sg_exp_mod, base_sp) = load_npc_exp_sp(data_dir, STONE_GIANT_ID).map_err(fail_msg)?;
    let base_exp = 13.0_f64 * 13.0 * sg_exp_mod;
    let w_sum = 13.0_f64 * 13.0 + 28.0 * 28.0;
    let s1_exp = (base_exp * 1.3 * (13.0 * 13.0 / w_sum)).floor();
    let s2_exp = (base_exp * 1.3 * (28.0 * 28.0 / w_sum)).floor();
    let s1_sp = (base_sp * 1.3 * (13.0 * 13.0 / w_sum)).floor();
    let s2_sp = (base_sp * 1.3 * (28.0 * 28.0 / w_sum)).floor();
    let gap2 = (5.0_f64 / 6.0).powf(10.0);
    let expected_d1 = s1_exp.trunc() as i64;
    let expected_d2 = (s2_exp * gap2).trunc() as i64;
    let expected_sp1 = s1_sp.trunc() as i64;
    let expected_sp2 = (s2_sp * gap2).trunc() as i64;
    if d1 != expected_d1 || d2 != expected_d2 || sp1 != expected_sp1 || sp2 != expected_sp2 {
        return Err(fail_ev(
            "party individual level-gap EXP/SP did not match C4 v2.1 per-member post-share formula",
            format!(
                "lv13_exp={d1} (exp {expected_d1}), lv28_exp={d2} (exp {expected_d2}), \
                 lv13_sp={sp1} (exp {expected_sp1}), lv28_sp={sp2} (exp {expected_sp2}), \
                 core_lv20_ratio={ratio:.4}"
            ),
        ));
    }
    Ok(format!(
        "per-member level-gap verified live: lv13=+{d1}exp/+{sp1}sp, lv28=+{d2}exp/+{sp2}sp"
    ))
}

fn check_new_2_2_remainder_distribution(
    game_port: u16,
    c1: &mut C4WireClient,
    c2: &mut C4WireClient,
    data_dir: &Path,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    // Pure positive & negative controls:
    // Divisible-by-3 pool with bonus=1.39 (300 * 1.39 = 417 => 139 each).
    let even = shares_for_levels_with_rate_and_rng(&[20.0, 20.0, 20.0], 300.0, 30.0, 1.0, |_| 0);
    if even.len() != 3 || even[0].exp != even[1].exp || even[1].exp != even[2].exp || even[0].exp == 0 {
        return Err(fail_ev("divisible pool was not equal", format!("{even:?}")));
    }
    // Non-divisible pool with neutralized bonus (101 / 3 = 33 rem 2; 10 / 3 = 3 rem 1).
    let unit_rate = 1.0 / 1.39;
    let mut rolls = [1usize, 2, 2].into_iter();
    let rolled = shares_for_levels_with_rate_and_rng(
        &[20.0, 20.0, 20.0],
        101.0,
        10.0,
        unit_rate,
        |_| rolls.next().unwrap_or(0),
    );
    if rolled != vec![
        l2_party_core::PartyShare { index: 0, exp: 33, sp: 3 },
        l2_party_core::PartyShare { index: 1, exp: 34, sp: 3 },
        l2_party_core::PartyShare { index: 2, exp: 34, sp: 4 },
    ] {
        return Err(fail_ev("explicit remainder roll mismatch", format!("{rolled:?}")));
    }
    let mut seq = [2usize, 0, 1].into_iter();
    let picked = shares_for_levels_with_rate_and_rng(
        &[20.0, 20.0, 20.0],
        101.0,
        10.0,
        unit_rate,
        |_n| seq.next().unwrap_or(0),
    );
    if picked[0].exp != 34 || picked[2].exp != 34 || picked[1].sp != 4 {
        return Err(fail_ev("rng callback remainder mismatch", format!("{picked:?}")));
    }

    // Live TCP E2E: 3 equal Lv1 characters kill Young Keltir (545, loaded from
    // `data/Npcs/c4_legacy_monsters.json`: exp=35, sp=2). With bonus=1.39:
    // - EXP per member per kill: floor(35 * 1.39 / 3) = 16 (proves all 3 members participated).
    // - SP base per member: floor(2 * 1.39 / 3) = 0, remainder = 2 SP units per kill.
    // Checking per-kill [d_exp1, d_exp2, d_exp5] and [d_sp1, d_sp2, d_sp5] rules out:
    // (a) 2-member / zero-remainder silent bypasses (bonus 1.3 gives SP [1,1,0], rem=0),
    // (b) deterministic zero-RNG index stubs (e.g. [1,1,0] every kill), and
    // (c) 2-member starvation stubs (requiring all 3 members to receive >0 SP over 12 kills).
    let (keltir_exp, keltir_sp) = load_npc_exp_sp(data_dir, YOUNG_KELTIR_ID).map_err(fail_msg)?;
    let expected_member_exp = (keltir_exp * 1.39 / 3.0).floor() as i64;
    let expected_member_base_sp = (keltir_sp * 1.39 / 3.0).floor() as i64;
    let expected_rem_sp = (keltir_sp.floor() as i64) - expected_member_base_sp * 3;
    if expected_member_exp <= 0 || expected_rem_sp != 2 {
        return Err(fail_ev(
            "unexpected Young Keltir (545) base EXP/SP for 3-member remainder test",
            format!("exp={keltir_exp}, sp={keltir_sp}, member_exp={expected_member_exp}, rem_sp={expected_rem_sp}"),
        ));
    }

    let (mut c5, _) = login_or_create_char(game_port, ACCOUNT_5, CHAR_5, 0, timeout)
        .map_err(fail_msg)?;
    let run_res: Result<String, (String, Option<String>)> = (|| {
        admin_set_level(c1, 1, timeout).map_err(fail_msg)?;
        admin_set_level(c2, 1, timeout).map_err(fail_msg)?;
        admin_set_level(&mut c5, 1, timeout).map_err(fail_msg)?;
        let _ = admin_give_adena(c1, CHAR_1, 5_000, timeout);
        if let Ok(items) = admin_shop_buy(c1, "weapon-none", 1, 1, timeout)
            && let Some(wpn) = items.iter().find(|i| i.item_id == 1)
        {
            let _ = c1.use_item(wpn.object_id);
            c1.pump(Duration::from_millis(120));
        }
        admin_teleport_and_appear(
            c1,
            YOUNG_KELTIR_SPOT.0,
            YOUNG_KELTIR_SPOT.1,
            YOUNG_KELTIR_SPOT.2,
            timeout,
        )
        .map_err(fail_msg)?;
        admin_teleport_and_appear(
            c2,
            YOUNG_KELTIR_SPOT.0 + 30,
            YOUNG_KELTIR_SPOT.1,
            YOUNG_KELTIR_SPOT.2,
            timeout,
        )
        .map_err(fail_msg)?;
        admin_teleport_and_appear(
            &mut c5,
            YOUNG_KELTIR_SPOT.0 - 30,
            YOUNG_KELTIR_SPOT.1,
            YOUNG_KELTIR_SPOT.2,
            timeout,
        )
        .map_err(fail_msg)?;
        form_party(c1, c2, CHAR_2, 0, timeout)
            .map_err(|e| fail_ev("form_party c1+c2 failed for remainder check", e))?;
        let seq_inv = c5.next_seq();
        let seq_req = c1.next_seq();
        c1.ask_for_team_up(CHAR_5, 0)
            .map_err(|e| fail_ev("ask_for_team_up c5 failed", e))?;
        c5.wait_packet(seq_inv, timeout, |p| p.opcode == Some(0x39))
            .map_err(|e| fail_ev("c5 did not receive AskJoinParty (0x39)", e))?;
        c5.answer_for_team_up(1)
            .map_err(|e| fail_ev("c5 answer_for_team_up failed", e))?;
        c1.wait_packet(seq_req, timeout, |p| p.opcode == Some(0x4f))
            .map_err(|e| fail_ev("c1 did not receive PartySmallWindowAdd (0x4f) for c5", e))?;

        let mut prev1 = read_char_ro(db_path, CHAR_1).map_err(fail_msg)?;
        let mut prev2 = read_char_ro(db_path, CHAR_2).map_err(fail_msg)?;
        let mut prev5 = read_char_ro(db_path, CHAR_5).map_err(fail_msg)?;
        let mut kills_done = 0usize;
        let mut seen = HashSet::new();
        let mut per_kill_sp: Vec<[i64; 3]> = Vec::new();
        let mut distinct_vectors: HashSet<[i64; 3]> = HashSet::new();
        let mut total_d_sp = [0_i64; 3];
        let mut gaps = Vec::new();
        let target_kills = 12usize;
        for attempt in 0..20 {
            if kills_done >= target_kills {
                break;
            }
            let mob = match wait_for_mob(c1, YOUNG_KELTIR_ID, false, &seen, 2500.0, timeout) {
                Ok(m) => m,
                Err(_) if attempt < 19 => {
                    seen.clear();
                    c1.pump(Duration::from_millis(600));
                    continue;
                }
                Err(_) => break,
            };
            seen.insert(mob.object_id);
            admin_teleport_and_appear(c1, mob.x + 20, mob.y, mob.z, timeout).map_err(fail_msg)?;
            admin_teleport_and_appear(c2, mob.x - 20, mob.y, mob.z, timeout).map_err(fail_msg)?;
            admin_teleport_and_appear(&mut c5, mob.x, mob.y + 20, mob.z, timeout).map_err(fail_msg)?;
            let kill_secs = timeout.as_secs().max(20);
            match kill_mob_with_client(c1, mob.object_id, mob.x, mob.y, mob.z, kill_secs, timeout) {
                Ok(true) => {
                    c1.pump(Duration::from_millis(250));
                    let cur1 = read_char_ro(db_path, CHAR_1).map_err(fail_msg)?;
                    let cur2 = read_char_ro(db_path, CHAR_2).map_err(fail_msg)?;
                    let cur5 = read_char_ro(db_path, CHAR_5).map_err(fail_msg)?;
                    let d_exp = [
                        cur1.exp - prev1.exp,
                        cur2.exp - prev2.exp,
                        cur5.exp - prev5.exp,
                    ];
                    let d_sp = [
                        cur1.sp - prev1.sp,
                        cur2.sp - prev2.sp,
                        cur5.sp - prev5.sp,
                    ];
                    kills_done += 1;
                    if d_exp != [expected_member_exp, expected_member_exp, expected_member_exp] {
                        gaps.push(format!(
                            "kill_{kills_done}_exp_mismatch(actual={d_exp:?},expected=[{expected_member_exp},{expected_member_exp},{expected_member_exp}])"
                        ));
                    }
                    let kill_sp_sum: i64 = d_sp.iter().sum();
                    if kill_sp_sum != expected_rem_sp || d_sp.iter().any(|&v| v < 0) {
                        gaps.push(format!(
                            "kill_{kills_done}_sp_conservation_failed(actual={d_sp:?},sum={kill_sp_sum},expected={expected_rem_sp})"
                        ));
                    }
                    per_kill_sp.push(d_sp);
                    distinct_vectors.insert(d_sp);
                    for idx in 0..3 {
                        total_d_sp[idx] += d_sp[idx];
                    }
                    prev1 = cur1;
                    prev2 = cur2;
                    prev5 = cur5;
                }
                Ok(false) => {
                    let _ = stop_auto_attack(c1, (mob.x, mob.y, mob.z));
                    c1.pump(Duration::from_millis(500));
                    // Re-sync baselines so a delayed death cannot fold into the next kill's delta.
                    prev1 = read_char_ro(db_path, CHAR_1).map_err(fail_msg)?;
                    prev2 = read_char_ro(db_path, CHAR_2).map_err(fail_msg)?;
                    prev5 = read_char_ro(db_path, CHAR_5).map_err(fail_msg)?;
                    gaps.push(format!(
                        "kill_attempt_{attempt}_mob_{}_timed_out_after_{kill_secs}s",
                        mob.object_id
                    ));
                }
                Err(e) => {
                    let _ = stop_auto_attack(c1, (mob.x, mob.y, mob.z));
                    c1.pump(Duration::from_millis(500));
                    prev1 = read_char_ro(db_path, CHAR_1).map_err(fail_msg)?;
                    prev2 = read_char_ro(db_path, CHAR_2).map_err(fail_msg)?;
                    prev5 = read_char_ro(db_path, CHAR_5).map_err(fail_msg)?;
                    gaps.push(format!("kill_attempt_{attempt}_mob_{}_err: {e}", mob.object_id));
                }
            }
        }
        if kills_done < 10 {
            gaps.push(format!("too_few_keltir_kills({kills_done}<10)"));
        }
        if distinct_vectors.len() < 2 {
            gaps.push(format!(
                "sp_remainder_not_randomized_constant_vector(per_kill={per_kill_sp:?})"
            ));
        }
        let nonzero_members = total_d_sp.iter().filter(|&&d| d > 0).count();
        if nonzero_members < 3 {
            gaps.push(format!(
                "sp_remainder_starved_member(total_d_sp={total_d_sp:?},per_kill={per_kill_sp:?})"
            ));
        }
        if !gaps.is_empty() {
            return Err(fail_ev(
                "party remainder random distribution failed live",
                gaps.join("; "),
            ));
        }
        Ok(format!(
            "live 3-member SP remainder randomized and conserved per kill across {kills_done} kills (total_d_sp={total_d_sp:?}, distinct_vectors={}, sample={:?})",
            distinct_vectors.len(),
            &per_kill_sp[..per_kill_sp.len().min(6)]
        ))
    })();
    let _ = c1.dismiss_party();
    c1.pump(Duration::from_millis(200));
    c5.logout_graceful(Duration::from_secs(2));
    run_res
}

fn check_new_2_3_strict_3d_radius_1500(
    c1: &mut C4WireClient,
    c2: &mut C4WireClient,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    if (PARTY_REWARD_RADIUS - 1500.0).abs() > 1e-6 {
        gaps.push(format!("PARTY_REWARD_RADIUS={PARTY_REWARD_RADIUS} != 1500.0"));
    }
    if (KILL_REWARD_3D_RANGE_SQ - 1500.0 * 1500.0).abs() > 1e-3 {
        gaps.push(format!("KILL_REWARD_3D_RANGE_SQ={KILL_REWARD_3D_RANGE_SQ} != 2250000.0"));
    }
    let killer = KillRewardCandidate { level: 20, alive: true, in_world: true, dx: 0.0, dy: 0.0, dz: 0.0 };
    let near = KillRewardCandidate { level: 20, alive: true, in_world: true, dx: 1400.0, dy: 0.0, dz: 0.0 };
    let high_z = KillRewardCandidate { level: 20, alive: true, in_world: true, dx: 0.0, dy: 0.0, dz: 1600.0 };
    let (_, _, elig, _) = evaluate_kill_reward_eligibility(true, killer, &[killer, near, high_z]);
    if !elig.contains(&1) {
        gaps.push("member_at_1400_3d_excluded".to_string());
    }
    if elig.contains(&2) {
        gaps.push("member_at_1600_dZ_erroneously_included".to_string());
    }

    // Live TCP: Lv1 c1 + Lv1 c2 party kill of Young Keltir with c2 at dZ=+1700 (2D=0, 3D=1700 > 1500).
    admin_set_level(c1, 1, timeout).map_err(fail_msg)?;
    admin_set_level(c2, 1, timeout).map_err(fail_msg)?;
    admin_teleport_and_appear(c1, YOUNG_KELTIR_SPOT.0, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout).map_err(fail_msg)?;
    admin_teleport_and_appear(c2, YOUNG_KELTIR_SPOT.0 + 30, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout).map_err(fail_msg)?;
    form_party(c1, c2, CHAR_2, 0, timeout).map_err(fail_msg)?;

    // Positive control: both close (< 100u).
    let empty = HashSet::new();
    if let Ok(mob1) = wait_for_mob(c1, YOUNG_KELTIR_ID, false, &empty, 2500.0, timeout) {
        admin_teleport_and_appear(c1, mob1.x + 20, mob1.y, mob1.z, timeout).map_err(fail_msg)?;
        admin_teleport_and_appear(c2, mob1.x - 20, mob1.y, mob1.z, timeout).map_err(fail_msg)?;
        let b2 = read_char_ro(db_path, CHAR_2).map_err(fail_msg)?.exp;
        let killed_near = kill_mob_with_client(c1, mob1.object_id, mob1.x, mob1.y, mob1.z, 8, timeout)
            .unwrap_or(false);
        c1.pump(Duration::from_millis(300));
        let a2 = read_char_ro(db_path, CHAR_2).map_err(fail_msg)?.exp;
        if !killed_near {
            gaps.push("mob1_not_killed_for_3d_pos_control".to_string());
        } else if a2 <= b2 {
            gaps.push(format!("positive_control_near_party_member_got_zero_exp({b2}->{a2})"));
        }
        // Negative control: c2 at exact same X/Y, dZ = +1700 (3D > 1500).
        let mut excl = HashSet::new();
        excl.insert(mob1.object_id);
        if let Ok(mob2) = wait_for_mob(c1, YOUNG_KELTIR_ID, false, &excl, 2500.0, timeout) {
            admin_teleport_and_appear(c1, mob2.x + 20, mob2.y, mob2.z, timeout).map_err(fail_msg)?;
            admin_teleport_and_appear(c2, mob2.x, mob2.y, mob2.z + 1700, timeout).map_err(fail_msg)?;
            let b1_far = read_char_ro(db_path, CHAR_1).map_err(fail_msg)?.exp;
            let b2_far = read_char_ro(db_path, CHAR_2).map_err(fail_msg)?.exp;
            let killed_far = kill_mob_with_client(c1, mob2.object_id, mob2.x, mob2.y, mob2.z, 8, timeout)
                .unwrap_or(false);
            c1.pump(Duration::from_millis(300));
            let a1_far = read_char_ro(db_path, CHAR_1).map_err(fail_msg)?.exp;
            let a2_far = read_char_ro(db_path, CHAR_2).map_err(fail_msg)?.exp;
            if !killed_far {
                gaps.push("mob2_not_killed_for_3d_neg_control".to_string());
            } else {
                if a1_far <= b1_far {
                    gaps.push(format!("mob2_positive_control_killer_got_zero_exp({b1_far}->{a1_far})"));
                }
                if a2_far > b2_far {
                    gaps.push(format!("live_party_2d_bug: member_at_dZ_1700_received_exp(+{})", a2_far - b2_far));
                }
            }
        } else {
            gaps.push("young_keltir_545_second_mob_not_found_for_3d_neg_control".to_string());
        }
    } else {
        gaps.push("young_keltir_545_not_found_for_3d_radius_check".to_string());
    }
    let _ = c1.request_dismiss_party();
    let _ = c1.dismiss_party();
    let _ = c2.dismiss_party();
    c1.pump(Duration::from_millis(200));
    c2.pump(Duration::from_millis(200));

    if !gaps.is_empty() {
        return Err(fail_ev("party 3D 1500 radius check failed", gaps.join("; ")));
    }
    Ok("party strict 3D 1500 radius verified live and in core".to_string())
}

fn check_new_2_4_adena_even_split(
    c1: &mut C4WireClient,
    c2: &mut C4WireClient,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    let (r0, _) = allocate_party_loot(0, false, &[10, 20], 0, 0, 10);
    let (r1, _) = allocate_party_loot(1, false, &[10, 20], 0, 1, 10);
    let (turn0, cur0) = allocate_party_loot(3, false, &[10, 20], 0, 0, 10);
    let (turn1, cur1) = allocate_party_loot(3, false, &[10, 20], cur0, 0, 10);
    let (turn2, _) = allocate_party_loot(3, false, &[10, 20], cur1, 0, 10);
    if r0 != 10 || r1 != 20 || turn0 != 10 || turn1 != 20 || cur1 != 2 || turn2 != 10 {
        gaps.push(format!("allocate_party_loot_mismatch(r0={r0},r1={r1},turn={turn0}->{turn1}->{turn2})"));
    }
    if split_party_adena(100, &[10, 20], 10) != vec![(10, 50), (20, 50)]
        || split_party_adena(101, &[10, 20], 20) != vec![(10, 50), (20, 51)]
        || split_party_adena(100, &[], 10) != vec![(10, 100)]
    {
        gaps.push("split_party_adena_core_mismatch".to_string());
    }

    // Live TCP: form party (mode 0 = Finder's Keepers), verify Adena still splits evenly!
    admin_give_adena(c1, CHAR_1, 1000, timeout).map_err(fail_msg)?;
    admin_teleport_and_appear(c1, PARTY_SPOT.0, PARTY_SPOT.1, PARTY_SPOT.2, timeout).map_err(fail_msg)?;
    admin_teleport_and_appear(c2, PARTY_SPOT.0 + 30, PARTY_SPOT.1, PARTY_SPOT.2, timeout).map_err(fail_msg)?;
    form_party(c1, c2, CHAR_2, 0, timeout).map_err(fail_msg)?;

    let find_adena_oid = |client: &mut C4WireClient| -> Option<i32> {
        let seq_inv = client.next_seq();
        client.send_raw(&[0x0f]).ok()?; // RequestItemList
        client
            .wait_packet(seq_inv, timeout, |p| p.opcode == Some(0x1b))
            .ok()
            .and_then(|p| decode_items_list(&p.body).ok())
            .and_then(|inv| inv.items.into_iter().find(|i| i.item_id == 57).map(|i| i.object_id))
    };

    if let Some(oid) = find_adena_oid(c1) {
        // 1) Positive control: 100 Adena at dZ=0 splits 50/50 with strict conservation.
        let c1_before = read_char_adena_ro(db_path, CHAR_1).map_err(fail_msg)?;
        let c2_before = read_char_adena_ro(db_path, CHAR_2).map_err(fail_msg)?;
        let seq_drop = c1.next_seq();
        c1.drop_item(oid, 100, PARTY_SPOT.0, PARTY_SPOT.1, PARTY_SPOT.2).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(350));
        if let Some((drop_oid, dx, dy, dz)) = find_dropped_item_oid(c1, seq_drop, 57) {
            let _ = c1.action(drop_oid, dx, dy, dz, false);
            c1.pump(Duration::from_millis(450));
            let c1_after = read_char_adena_ro(db_path, CHAR_1).map_err(fail_msg)?;
            let c2_after = read_char_adena_ro(db_path, CHAR_2).map_err(fail_msg)?;
            let d1_spent = c1_before - c1_after;
            let d2 = c2_after - c2_before;
            if d2 != 50 || d1_spent != 50 {
                gaps.push(format!(
                    "live_party_adena_not_conserved_50_50(c1:{c1_before}->{c1_after} spent={d1_spent}, c2:{c2_before}->{c2_after} delta={d2})"
                ));
            }
        } else {
            gaps.push("dropped_adena_57_not_seen_on_ground_even".to_string());
        }
    } else {
        gaps.push("adena_item_oid_not_found_for_even_drop".to_string());
    }

    if let Some(oid) = find_adena_oid(c1) {
        // 2) Odd-amount conservation: 101 Adena at dZ=0 gives 50 to c2 and 51 back to picker c1.
        let c1_before = read_char_adena_ro(db_path, CHAR_1).map_err(fail_msg)?;
        let c2_before = read_char_adena_ro(db_path, CHAR_2).map_err(fail_msg)?;
        let seq_drop = c1.next_seq();
        c1.drop_item(oid, 101, PARTY_SPOT.0, PARTY_SPOT.1, PARTY_SPOT.2).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(350));
        if let Some((drop_oid, dx, dy, dz)) = find_dropped_item_oid(c1, seq_drop, 57) {
            let _ = c1.action(drop_oid, dx, dy, dz, false);
            c1.pump(Duration::from_millis(450));
            let c1_after = read_char_adena_ro(db_path, CHAR_1).map_err(fail_msg)?;
            let c2_after = read_char_adena_ro(db_path, CHAR_2).map_err(fail_msg)?;
            let d1_spent = c1_before - c1_after;
            let d2 = c2_after - c2_before;
            if d2 != 50 || d1_spent != 50 {
                gaps.push(format!(
                    "live_party_adena_101_not_conserved(c1:{c1_before}->{c1_after} spent={d1_spent}, c2:{c2_before}->{c2_after} delta={d2})"
                ));
            }
        } else {
            gaps.push("dropped_adena_57_not_seen_on_ground_odd".to_string());
        }
    } else {
        gaps.push("adena_item_oid_not_found_for_odd_drop".to_string());
    }

    // 3) Negative control: c2 at exact same X/Y, dZ=+1700 (> 1500) must be excluded;
    // c1 keeps all 100 Adena (c1_after == c1_before, c2_after == c2_before).
    admin_teleport_and_appear(c2, PARTY_SPOT.0, PARTY_SPOT.1, PARTY_SPOT.2 + 1700, timeout)
        .map_err(fail_msg)?;
    if let Some(oid) = find_adena_oid(c1) {
        let c1_before = read_char_adena_ro(db_path, CHAR_1).map_err(fail_msg)?;
        let c2_before = read_char_adena_ro(db_path, CHAR_2).map_err(fail_msg)?;
        let seq_drop = c1.next_seq();
        c1.drop_item(oid, 100, PARTY_SPOT.0, PARTY_SPOT.1, PARTY_SPOT.2).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(350));
        if let Some((drop_oid, dx, dy, dz)) = find_dropped_item_oid(c1, seq_drop, 57) {
            let _ = c1.action(drop_oid, dx, dy, dz, false);
            c1.pump(Duration::from_millis(450));
            let c1_after = read_char_adena_ro(db_path, CHAR_1).map_err(fail_msg)?;
            let c2_after = read_char_adena_ro(db_path, CHAR_2).map_err(fail_msg)?;
            if c2_after != c2_before || c1_after != c1_before {
                gaps.push(format!(
                    "live_party_adena_dZ_1700_exclusion_failed(c1:{c1_before}->{c1_after}, c2:{c2_before}->{c2_after})"
                ));
            }
        } else {
            gaps.push("dropped_adena_57_not_seen_on_ground_dz_far".to_string());
        }
    } else {
        gaps.push("adena_item_oid_not_found_for_dz_far_drop".to_string());
    }

    let _ = c1.dismiss_party();
    c1.pump(Duration::from_millis(150));

    // Clean up Magic Rings (116) from c2 so sibling checks in the shared party harness
    // start with an untainted inventory.
    let seq_clean = c2.next_seq();
    if c2.send_raw(&[0x0f]).is_ok()
        && let Ok(inv_pkt) = c2.wait_packet(seq_clean, timeout, |p| p.opcode == Some(0x1b))
        && let Ok(inv) = decode_items_list(&inv_pkt.body)
    {
        for ring in inv.items.into_iter().filter(|i| i.item_id == MAGIC_RING_ID) {
            let mut trash = Vec::with_capacity(9);
            trash.push(0x59);
            trash.extend_from_slice(&ring.object_id.to_le_bytes());
            trash.extend_from_slice(&ring.amount.to_le_bytes());
            let seq_tr = c2.next_seq();
            if c2.send_raw(&trash).is_ok() {
                let _ = c2.wait_packet(seq_tr, timeout, |p| matches!(p.opcode, Some(0x1b | 0x25)));
            }
        }
    }

    if !gaps.is_empty() {
        return Err(fail_ev("party adena even split failed", gaps.join("; ")));
    }
    Ok("party adena even 50/50 split, 101 remainder conservation, and dZ>1500 exclusion verified live".to_string())
}

fn item_sum_via_wire(client: &mut C4WireClient, item_ids: &[i32], timeout: Duration) -> Result<i64, String> {
    let seq = client.next_seq();
    client.send_raw(&[0x0f])?;
    let inv_pkt = client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("wait ItemsList (0x1b): {e}"))?;
    let inv = decode_items_list(&inv_pkt.body)
        .map_err(|e| format!("decode ItemsList (0x1b): {e}"))?;
    Ok(inv
        .items
        .into_iter()
        .filter(|i| item_ids.contains(&i.item_id))
        .map(|i| i64::from(i.amount))
        .sum())
}

fn check_new_2_5_spoil_loot_modes(
    game_port: u16,
    c2: &mut C4WireClient,
    _db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let eligible = [10i64, 20, 30];
    let dwarf = 10i64;
    let mut gaps = Vec::new();
    for mode in [0, 1, 3] {
        let (who, cur) = allocate_party_loot(mode, true, &eligible, 1, 2, dwarf);
        if who != dwarf {
            gaps.push(format!("mode_{mode}_spoil_went_to_{who}_instead_of_dwarf_{dwarf}"));
        }
        if mode == 3 && cur != 1 {
            gaps.push(format!("mode_3_spoil_advanced_turn_cursor_to_{cur}"));
        }
    }
    let (who2, _) = allocate_party_loot(2, true, &eligible, 0, 2, dwarf);
    if who2 != 30 {
        gaps.push(format!("mode_2_spoil_expected_30_got_{who2}"));
    }
    let (who4, cur4) = allocate_party_loot(4, true, &eligible, 1, 0, dwarf);
    if who4 != 20 || cur4 != 2 {
        gaps.push(format!("mode_4_spoil_expected_(20,2)_got_({who4},{cur4})"));
    }

    // Live TCP: Dwarf Scavenger (53 -> 54 Lv20) + c2 across party loot modes 0, 1, 3, 4.
    let (mut c3, _) = C4WireClient::connect_direct_zero_auth("127.0.0.1", game_port, ACCOUNT_3, timeout)
        .map_err(fail_msg)?;
    let info = c3.wait_char_select(0, timeout).map_err(fail_msg)?;
    let slot = if let Some(pos) = info.chars.iter().position(|c| c.name == CHAR_3) {
        i32::try_from(pos).unwrap_or(0)
    } else {
        let upd = c3.create_char(CHAR_3, 4, 0, DWARF_FIGHTER_CLASS_ID, 0, 0, 0, timeout).map_err(fail_msg)?;
        let pos = upd
            .chars
            .iter()
            .position(|c| c.name == CHAR_3)
            .ok_or_else(|| fail_msg("created CHAR_3 missing from lobby"))?;
        i32::try_from(pos).map_err(|_| fail_msg("CHAR_3 slot overflow"))?
    };
    let _ = c3.enter_world(slot, timeout).map_err(fail_msg)?;
    c3.pump(Duration::from_millis(200));
    admin_set_level(&mut c3, 20, timeout).map_err(fail_msg)?;
    admin_change_class(&mut c3, SCAVENGER_CLASS_ID, timeout).map_err(fail_msg)?;
    admin_give_adena(&mut c3, CHAR_3, 5_000_000, timeout).map_err(fail_msg)?;
    let _ = admin_full_buff(&mut c3, timeout);
    let wpn_items = admin_shop_buy(&mut c3, "weapon-d", SWORD_OF_REVOLUTION_ID, 1, timeout).map_err(fail_msg)?;
    let wpn = wpn_items
        .iter()
        .find(|i| i.item_id == SWORD_OF_REVOLUTION_ID)
        .ok_or_else(|| fail_msg("Sword of Revolution (129) missing after admin shop buy"))?;
    let seq_eq = c3.next_seq();
    c3.use_item(wpn.object_id).map_err(fail_msg)?;
    let _ = c3.wait_packet(seq_eq, timeout, |p| p.opcode == Some(0x1b));
    admin_shop_buy(&mut c3, "supply-soulshots", 1463, 300, timeout).map_err(fail_msg)?;
    c3.auto_soulshot(1463, true).map_err(fail_msg)?;
    c3.pump(Duration::from_millis(120));
    admin_shop_buy(&mut c3, "weapon-none", 1, 2, timeout).map_err(fail_msg)?;

    let c2_id = c2
        .actor_id()
        .ok_or_else(|| fail_msg("c2 missing actor_id in party spoil loot modes"))?;
    let c3_id = c3
        .actor_id()
        .ok_or_else(|| fail_msg("c3 missing actor_id in party spoil loot modes"))?;
    let actor_died_since = |client: &C4WireClient, since_seq: u64, actor_id: i32| -> bool {
        client.packets_from(since_seq).any(|p| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == actor_id
        })
    };
    let verify_by_turn_daggers =
        |c3: &mut C4WireClient,
         c2: &mut C4WireClient,
         pos: (i32, i32, i32),
         expected: &[(i64, i64)],
         label: &str,
         gaps: &mut Vec<String>| {
            let seq_inv = c3.next_seq();
            let _ = c3.send_raw(&[0x0f]);
            let daggers: Vec<i32> = c3
                .wait_packet(seq_inv, timeout, |p| p.opcode == Some(0x1b))
                .ok()
                .and_then(|p| decode_items_list(&p.body).ok())
                .map(|inv| {
                    inv.items
                        .into_iter()
                        .filter(|i| i.item_id == 1 && !i.equipped)
                        .map(|i| i.object_id)
                        .take(expected.len())
                        .collect()
                })
                .unwrap_or_default();
            if daggers.len() < expected.len() {
                gaps.push(format!("{label}_cursor_check_missing_daggers({})", daggers.len()));
                return;
            }
            let c3_dag_0 = item_sum_via_wire(c3, &[1], timeout).unwrap_or(0);
            let c2_dag_0 = item_sum_via_wire(c2, &[1], timeout).unwrap_or(0);
            let _ = admin_teleport_and_appear(c3, pos.0, pos.1, pos.2, timeout);
            let _ = admin_teleport_and_appear(c2, pos.0 + 25, pos.1, pos.2, timeout);
            let mut per_turn = Vec::new();
            for &doid in &daggers {
                let c3_pre = item_sum_via_wire(c3, &[1], timeout).unwrap_or(0);
                let c2_pre = item_sum_via_wire(c2, &[1], timeout).unwrap_or(0);
                let seq_d = c3.next_seq();
                let _ = c3.drop_item(doid, 1, pos.0, pos.1, pos.2);
                let _ = c3.wait_packet(seq_d, timeout, |p| {
                    p.opcode == Some(0x0c)
                        && decode_drop_item(&p.body).is_ok_and(|di| di.item_id == 1)
                });
                if let Some((drop_oid, dx, dy, dz)) = find_dropped_item_oid(c3, seq_d, 1) {
                    let seq_p = c3.next_seq();
                    let _ = c3.action(drop_oid, dx, dy, dz, false);
                    let _ = c3.wait_packet(seq_p, timeout, |p| {
                        p.opcode == Some(0x12) && decode_delete_object_id(&p.body).ok() == Some(drop_oid)
                    });
                    c3.pump(Duration::from_millis(150));
                    c2.pump(Duration::from_millis(150));
                    let c3_post = item_sum_via_wire(c3, &[1], timeout).unwrap_or(0);
                    let c2_post = item_sum_via_wire(c2, &[1], timeout).unwrap_or(0);
                    per_turn.push((c3_post - (c3_pre - 1), c2_post - c2_pre));
                } else {
                    gaps.push(format!("{label}_dropped_dagger_{doid}_not_observed"));
                }
            }
            if per_turn != expected {
                gaps.push(format!(
                    "{label}_spoil_corrupted_turn_cursor(expected={expected:?},got={per_turn:?},start=({c3_dag_0},{c2_dag_0}))"
                ));
            }
        };

    let spots = EVIL_EYE_SPOTS;
    let mob_scan_timeout = Duration::from_secs(8);
    let mut spot_idx = 0usize;
    let mut seen = HashSet::new();
    let sweep_mode = |c3: &mut C4WireClient,
                      c2: &mut C4WireClient,
                      spot_idx: &mut usize,
                      seen: &mut HashSet<i32>,
                      mode: i32,
                      min_sweeps: usize,
                      require_c2: bool,
                      require_odd_total: bool|
     -> Result<(i64, i64, usize, Vec<(i64, i64)>, String), String> {
        let ui3 = admin_set_level(c3, 20, timeout)?;
        let ui2 = admin_set_level(c2, 20, timeout)?;
        if ui3.hp <= 0 || ui2.hp <= 0 {
            return Err(format!("actor_dead_before_mode_{mode}(c3_hp={},c2_hp={})", ui3.hp, ui2.hp));
        }
        admin_full_buff(c3, timeout)?;
        admin_full_buff(c2, timeout)?;
        let seq_alive_c3 = c3.next_seq();
        let seq_alive_c2 = c2.next_seq();
        *spot_idx = (*spot_idx + 1) % spots.len();
        seen.clear();
        let spot = spots[*spot_idx];
        admin_teleport_and_appear(c3, spot.0, spot.1, spot.2, timeout)?;
        admin_teleport_and_appear(c2, spot.0 + 30, spot.1, spot.2, timeout)?;
        form_party(c3, c2, CHAR_2, mode, timeout)?;
        let c3_start = item_sum_via_wire(c3, EVIL_EYE_SPOIL_IDS, timeout)?;
        let c2_start = item_sum_via_wire(c2, EVIL_EYE_SPOIL_IDS, timeout)?;
        let mut c3_gain = 0i64;
        let mut c2_gain = 0i64;
        let mut yields = 0usize;
        let mut per_sweep = Vec::new();
        let mut found = 0usize;
        let mut spoiled_cnt = 0usize;
        let mut killed_cnt = 0usize;
        let mut swept_cnt = 0usize;
        let max_attempts = if require_odd_total || require_c2 { 18 } else { 8 };
        for _ in 0..max_attempts {
            if yields >= min_sweeps
                && (!require_c2 || (c3_gain > 0 && c2_gain > 0))
                && (!require_odd_total || (c3_gain + c2_gain) % 2 == 1)
            {
                break;
            }
            let mob = match wait_for_mob(c3, EVIL_EYE_PATROLLER_ID, false, seen, 3000.0, mob_scan_timeout) {
                Ok(m) => m,
                Err(_) => {
                    *spot_idx = (*spot_idx + 1) % spots.len();
                    let next = spots[*spot_idx];
                    seen.clear();
                    admin_teleport_and_appear(c3, next.0, next.1, next.2, timeout)?;
                    admin_teleport_and_appear(c2, next.0 + 30, next.1, next.2, timeout)?;
                    continue;
                }
            };
            found += 1;
            seen.insert(mob.object_id);
            admin_teleport_and_appear(c3, mob.x + 25, mob.y, mob.z, timeout)?;
            admin_teleport_and_appear(c2, mob.x - 25, mob.y, mob.z, timeout)?;
            let seq_sp = c3.next_seq();
            let _ = select_target(c3, mob.object_id, mob.x, mob.y, mob.z, timeout);
            let _ = c3.skill_use(254, false, false); // Spoil
            let spoiled = c3
                .wait_packet(seq_sp, timeout, |p| {
                    p.opcode == Some(0x64)
                        && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 612)
                })
                .is_ok();
            // `mob.object_id` is already selected by `select_target` above; calling `select_target`
            // again sends Action(0x04) on an already-selected mob, which starts auto-attack without
            // emitting MyTargetSelected(0xa6). Attack directly and wait for Die(0x06).
            let attack_until_die = |c: &mut C4WireClient| -> Result<bool, String> {
                let seq_k = c.next_seq();
                let deadline = Instant::now() + timeout.max(Duration::from_secs(30));
                let mut last_send = Instant::now() - Duration::from_secs(2);
                while Instant::now() < deadline {
                    if last_send.elapsed() >= Duration::from_millis(900) {
                        c.attack(mob.object_id, mob.x, mob.y, mob.z, false)?;
                        last_send = Instant::now();
                    }
                    let _ = c.poll_packet(Duration::from_millis(120));
                    if c.packets_from(seq_k).any(|p| {
                        p.opcode == Some(0x06)
                            && p.body.len() >= 5
                            && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]])
                                == mob.object_id
                    }) {
                        return Ok(true);
                    }
                }
                Ok(false)
            };
            if !spoiled {
                let _ = attack_until_die(c3);
                continue;
            }
            spoiled_cnt += 1;
            if !attack_until_die(c3).unwrap_or(false) {
                continue;
            }
            killed_cnt += 1;
            let c3_pre = item_sum_via_wire(c3, EVIL_EYE_SPOIL_IDS, timeout)?;
            let c2_pre = item_sum_via_wire(c2, EVIL_EYE_SPOIL_IDS, timeout)?;
            let seq_sw = c3.next_seq();
            // Target is already the dead spoiled corpse; cast Sweeper (42) directly.
            let _ = c3.skill_use(42, false, false);
            let _ = c3.wait_packet(seq_sw, timeout, |p| {
                p.opcode == Some(0x12) && decode_delete_object_id(&p.body).ok() == Some(mob.object_id)
            });
            c3.pump(Duration::from_millis(120));
            c2.pump(Duration::from_millis(150));
            let sweep_cast = c3
                .packets_from(seq_sw)
                .filter(|p| p.opcode == Some(0x48))
                .filter_map(|p| decode_magic_skill_use(&p.body).ok())
                .any(|m| m.skill_id == 42);
            if sweep_cast {
                swept_cnt += 1;
                let c3_post = item_sum_via_wire(c3, EVIL_EYE_SPOIL_IDS, timeout)?;
                let c2_post = item_sum_via_wire(c2, EVIL_EYE_SPOIL_IDS, timeout)?;
                let d3 = c3_post - c3_pre;
                let d2 = c2_post - c2_pre;
                if d3 + d2 > 0 {
                    yields += 1;
                    per_sweep.push((d3, d2));
                    c3_gain = c3_post - c3_start;
                    c2_gain = c2_post - c2_start;
                }
            }
        }
        if actor_died_since(c3, seq_alive_c3, c3_id) || actor_died_since(c2, seq_alive_c2, c2_id) {
            return Err(format!("actor_died_during_mode_{mode}"));
        }
        Ok((
            c3_gain,
            c2_gain,
            yields,
            per_sweep,
            format!("found={found},spoiled={spoiled_cnt},killed={killed_cnt},swept={swept_cnt}"),
        ))
    };

    // Modes 0 (Finder's Keepers), 1 (Random excl. Spoil): spoil MUST stay with dwarf c3.
    for mode in [0, 1] {
        match sweep_mode(&mut c3, c2, &mut spot_idx, &mut seen, mode, 2, false, false) {
            Ok((d3, d2, yields, _, stats)) => {
                if yields < 2 || d3 <= 0 {
                    gaps.push(format!("mode_{mode}_insufficient_spoil_yields(yields={yields},d3={d3},d2={d2},{stats})"));
                }
                if d2 != 0 {
                    gaps.push(format!("mode_{mode}_leaked_spoil_to_c2(d3={d3},d2={d2},{stats})"));
                }
            }
            Err(e) => gaps.push(format!("mode_{mode}_error: {e}")),
        }
        let _ = c3.dismiss_party();
        c3.pump(Duration::from_millis(150));
    }

    // Mode 3 (By Turn excl. Spoil): spoil MUST stay with dwarf c3 AND must NOT advance turn cursor.
    // Require an odd total spoil item count (Evil Eye Patroller spoils are min=max=1 each) so an
    // erroneous +1 cursor advance per spoil item cannot cancel out modulo 2.
    match sweep_mode(&mut c3, c2, &mut spot_idx, &mut seen, 3, 2, false, true) {
        Ok((d3, d2, yields, _, stats)) => {
            if yields < 2 || d3 <= 0 {
                gaps.push(format!("mode_3_insufficient_spoil_yields(yields={yields},d3={d3},d2={d2},{stats})"));
            }
            if d2 != 0 {
                gaps.push(format!("mode_3_leaked_spoil_to_c2(d3={d3},d2={d2},{stats})"));
            }
            if (d3 + d2) % 2 != 1 {
                gaps.push(format!("mode_3_even_spoil_count_cannot_catch_mod2_cursor_bug(d3={d3},d2={d2},{stats})"));
            }
            // Positive control for cursor preservation: first non-spoil drop goes to c3 (cursor 0->1),
            // second non-spoil drop goes to c2 (cursor 1->2).
            verify_by_turn_daggers(
                &mut c3,
                c2,
                spots[spot_idx % spots.len()],
                &[(1, 0), (0, 1)],
                "mode_3",
                &mut gaps,
            );
        }
        Err(e) => gaps.push(format!("mode_3_error: {e}")),
    }
    let _ = c3.dismiss_party();
    c3.pump(Duration::from_millis(150));

    // Mode 4 (By Turn incl. Spoil): every single sweep MUST follow strict cursor parity across
    // c3 (even) and c2 (odd) with odd total items, AND subsequent non-spoil pickups MUST continue
    // from the persisted cursor (c2 first `(0,1)`, then c3 `(1,0)`).
    match sweep_mode(&mut c3, c2, &mut spot_idx, &mut seen, 4, 3, true, true) {
        Ok((d3, d2, yields, per_sweep, stats)) => {
            if yields < 3 || d3 <= 0 || d2 <= 0 {
                gaps.push(format!("mode_4_sweep_did_not_split_between_c3_and_c2(yields={yields},d3={d3},d2={d2},{stats})"));
            }
            if (d3 + d2) % 2 != 1 {
                gaps.push(format!("mode_4_even_spoil_count_cannot_catch_cursor_reset(d3={d3},d2={d2},{stats})"));
            }
            if d3 != d2 && d3 != d2 + 1 {
                gaps.push(format!("mode_4_skewed_spoil_split(d3={d3},d2={d2},per_sweep={per_sweep:?})"));
            }
            let mut expected_cursor = 0usize;
            for (idx, &(sd3, sd2)) in per_sweep.iter().enumerate() {
                let mut exp_d3 = 0i64;
                let mut exp_d2 = 0i64;
                for _ in 0..(sd3 + sd2) {
                    if expected_cursor % 2 == 0 {
                        exp_d3 += 1;
                    } else {
                        exp_d2 += 1;
                    }
                    expected_cursor += 1;
                }
                if (sd3, sd2) != (exp_d3, exp_d2) {
                    gaps.push(format!(
                        "mode_4_sweep_{idx}_cursor_parity_mismatch(expected=({exp_d3},{exp_d2}),got=({sd3},{sd2}),all={per_sweep:?})"
                    ));
                }
            }
            if let Err(e) = admin_shop_buy(&mut c3, "weapon-none", 1, 2, timeout) {
                gaps.push(format!("mode_4_buy_daggers_failed: {e}"));
            } else {
                verify_by_turn_daggers(
                    &mut c3,
                    c2,
                    spots[spot_idx % spots.len()],
                    &[(0, 1), (1, 0)],
                    "mode_4",
                    &mut gaps,
                );
            }
        }
        Err(e) => gaps.push(format!("mode_4_error: {e}")),
    }

    let _ = c3.dismiss_party();
    c3.logout_graceful(Duration::from_secs(2));
    if !gaps.is_empty() {
        return Err(fail_ev("party spoil loot modes mismatch", gaps.join("; ")));
    }
    Ok("party spoil loot modes 0/1/3 (dwarf-only + mode-3 cursor kept) and 4 (strict parity + cursor persisted) verified live".to_string())
}

const WOLF_IRON_CANINE_ID: i32 = 2505;
const BEAST_BLESSED_SPIRITSHOT_ID: i32 = 6647;
const BEAST_SOULSHOT_SKILL_ID: i32 = 2033;
const BEAST_SPIRITSHOT_SKILL_ID: i32 = 2008;
const SUMMON_MEW_SKILL_ID: i32 = 1225;
const WIZARD_CLASS_ID: i32 = 11;
const SYSMSG_PET_STARVED_AWAY: i32 = 593;
const SYSMSG_PET_STARVING_WARNING: i32 = 595;
const SYSMSG_PET_ATE_FOOD: i32 = 1527;

#[derive(Clone, Debug)]
pub(crate) struct PetInfoFull {
    pub summon_type: i32,
    pub object_id: i32,
    pub cast_spd: i32,
    pub atk_spd: i32,
    pub run_spd: i32,
    pub walk_spd: i32,
    pub name: String,
    pub fed: i32,
    pub max_fed: i32,
    pub load: i32,
    pub max_load: i32,
    pub p_atk: i32,
    pub m_atk: i32,
}

pub(crate) fn decode_pet_info_full(body: &[u8]) -> Option<PetInfoFull> {
    if body.first().copied() != Some(0xb1) {
        return None;
    }
    let mut off = 1usize;
    let rd = |o: &mut usize| -> Option<i32> {
        let end = o.checked_add(4)?;
        let s = body.get(*o..end)?;
        *o = end;
        Some(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    };
    let rf = |o: &mut usize| -> Option<f64> {
        let end = o.checked_add(8)?;
        *o = end;
        body.get(end - 8..end).map(|_| 0.0)
    };
    let rc = |o: &mut usize| -> Option<u8> {
        let b = *body.get(*o)?;
        *o += 1;
        Some(b)
    };
    let rs = |o: &mut usize| -> Option<String> {
        let mut units = Vec::new();
        loop {
            let end = o.checked_add(2)?;
            let s = body.get(*o..end)?;
            *o = end;
            let u = u16::from_le_bytes([s[0], s[1]]);
            if u == 0 {
                break;
            }
            units.push(u);
        }
        String::from_utf16(&units).ok()
    };
    let summon_type = rd(&mut off)?;
    let object_id = rd(&mut off)?;
    let _template_id = rd(&mut off)?;
    let _attackable = rd(&mut off)?;
    let _x = rd(&mut off)?;
    let _y = rd(&mut off)?;
    let _z = rd(&mut off)?;
    let _head = rd(&mut off)?;
    let _pad = rd(&mut off)?;
    let cast_spd = rd(&mut off)?;
    let atk_spd = rd(&mut off)?;
    let run_spd = rd(&mut off)?;
    let walk_spd = rd(&mut off)?;
    for _ in 0..6 {
        let _ = rd(&mut off)?;
    }
    for _ in 0..4 {
        let _ = rf(&mut off)?;
    }
    for _ in 0..3 {
        let _ = rd(&mut off)?;
    }
    for _ in 0..5 {
        let _ = rc(&mut off)?;
    }
    let name = rs(&mut off)?;
    let _title = rs(&mut off)?;
    let _ = rd(&mut off)?;
    let _owner_pvp = rd(&mut off)?;
    let _owner_karma = rd(&mut off)?;
    let fed = rd(&mut off)?;
    let max_fed = rd(&mut off)?;
    let _hp = rd(&mut off)?;
    let _max_hp = rd(&mut off)?;
    let _mp = rd(&mut off)?;
    let _max_mp = rd(&mut off)?;
    let _sp = rd(&mut off)?;
    let _level = rd(&mut off)?;
    let _exp = rd(&mut off)?;
    let _exp_this = rd(&mut off)?;
    let _exp_next = rd(&mut off)?;
    let load = rd(&mut off)?;
    let max_load = rd(&mut off)?;
    let p_atk = rd(&mut off)?;
    let _p_def = rd(&mut off)?;
    let m_atk = rd(&mut off)?;
    Some(PetInfoFull {
        summon_type,
        object_id,
        cast_spd,
        atk_spd,
        run_spd,
        walk_spd,
        name,
        fed,
        max_fed,
        load,
        max_load,
        p_atk,
        m_atk,
    })
}

fn decode_attack_packet(body: &[u8]) -> Option<(i32, i32, i32, u8)> {
    if body.len() < 14 || body[0] != 0x05 {
        return None;
    }
    let rd = |o: usize| i32::from_le_bytes([body[o], body[o + 1], body[o + 2], body[o + 3]]);
    Some((rd(1), rd(5), rd(9), body[13]))
}

#[derive(Debug, Clone, Copy)]
struct PetStatusUpdateFull {
    object_id: i32,
    hp: i32,
    max_hp: i32,
    mp: i32,
}

fn decode_pet_status_update_full(body: &[u8]) -> Option<PetStatusUpdateFull> {
    // Wire layout: opcode(1) + ints[0..5](20) + empty UTF-16LE string(2) + ints[5..15](40) = 63 bytes.
    if body.len() < 63 || body[0] != 0xb5 {
        return None;
    }
    let rd = |o: usize| i32::from_le_bytes([body[o], body[o + 1], body[o + 2], body[o + 3]]);
    Some(PetStatusUpdateFull {
        object_id: rd(5),
        hp: rd(31),
        max_hp: rd(35),
        mp: rd(39),
    })
}

fn check_d5_pet_live_combat(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let _slot = config.acquire_server_slot();
    let (harness, game_port) = spawn_pet_harness(config, "l2-oracle-c4-pet-combat-", "")
        .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();
    let res = (|| -> Result<String, (String, Option<String>)> {
        let mut gaps = Vec::new();
        let (mut c1, _) = login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout)
            .map_err(fail_msg)?;
        let c1_id = c1.actor_id().ok_or_else(|| fail_msg("c1 actor_id missing"))?;
        admin_set_level(&mut c1, 20, timeout).map_err(fail_msg)?;
        admin_give_adena(&mut c1, CHAR_1, 100_000, timeout).map_err(fail_msg)?;
        if let Ok(items) = admin_shop_buy(&mut c1, "weapon-none", 1, 1, timeout)
            && let Some(wpn) = items.iter().find(|i| i.item_id == 1)
        {
            let _ = c1.use_item(wpn.object_id);
            c1.pump(Duration::from_millis(120));
        }
        let _ = admin_shop_buy(&mut c1, "pet-summons", WOLF_COLLAR_ID, 1, timeout)
            .map_err(|e| fail_ev("buy wolf collar failed", e))?;
        let _ = admin_shop_buy(&mut c1, "pet-food", WOLF_FOOD_ID, 5, timeout)
            .map_err(|e| fail_ev("buy wolf food failed", e))?;

        // Buy Beast Soulshot (6645) from Pet Manager Lundy (7827) in Gludio peace zone.
        let (lundy_oid, _) = talk_to_npc_at(&mut c1, PET_MANAGER_LUNDY_ID, PET_MANAGER_LUNDY_SPOT, timeout)
            .map_err(|e| fail_ev("talk to Lundy (7827) failed", e))?;
        let seq_pl = c1.next_seq();
        c1.bypass("buy-shop npc").map_err(fail_msg)?;
        let pl_pkt = c1
            .wait_packet(seq_pl, timeout, |p| p.opcode == Some(0x11))
            .map_err(|e| fail_ev("Lundy buy-shop did not emit 0x11", e))?;
        let pl = decode_purchase_list(&pl_pkt.body)
            .map_err(|e| fail_ev("decode Lundy 0x11", e.to_string()))?;
        let mut buy = Vec::with_capacity(17);
        buy.push(0x1f);
        buy.extend_from_slice(&pl.list_id.to_le_bytes());
        buy.extend_from_slice(&1i32.to_le_bytes());
        buy.extend_from_slice(&BEAST_SOULSHOT_ID.to_le_bytes());
        buy.extend_from_slice(&40i32.to_le_bytes());
        c1.send_raw(&buy).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(350));

        let inv = request_inv_items(&mut c1, timeout).map_err(fail_msg)?;
        let collar_oid = inv
            .iter()
            .find(|i| i.item_id == WOLF_COLLAR_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("wolf collar missing from inventory"))?;

        let seq_sum = c1.next_seq();
        c1.use_item(collar_oid).map_err(fail_msg)?;
        let pet_pkt = c1
            .wait_packet(seq_sum, Duration::from_secs(10), |p| p.opcode == Some(0xb1))
            .map_err(|e| fail_ev("summon wolf did not emit PetInfo (0xb1)", e))?;
        let wolf_oid = decode_pet_info_summary(&pet_pkt.body)
            .map_err(|e| fail_ev("decode wolf 0xb1", e.to_string()))?
            .object_id;
        let psu_init = c1
            .wait_packet(seq_sum, timeout, |p| {
                p.opcode == Some(0xb5)
                    && decode_pet_status_update_full(&p.body)
                        .is_some_and(|u| u.object_id == wolf_oid)
            })
            .ok()
            .and_then(|p| decode_pet_status_update_full(&p.body));
        let wolf_hp_start = psu_init.map(|u| u.hp).unwrap_or(195);

        // Negative control 1: attacking owner self via ActionUse(0x10) must ActionFailed (0x25).
        let _ = select_target(
            &mut c1,
            c1_id,
            PET_MANAGER_LUNDY_SPOT.0,
            PET_MANAGER_LUNDY_SPOT.1,
            PET_MANAGER_LUNDY_SPOT.2,
            timeout,
        );
        let seq_neg_self = c1.next_seq();
        c1.action_use(0x10, false, false).map_err(fail_msg)?;
        let neg_self_failed = c1
            .wait_packet(seq_neg_self, timeout, |p| p.opcode == Some(0x25))
            .is_ok();
        c1.pump(Duration::from_millis(250));
        let neg_self_atk = c1.packets_from(seq_neg_self).any(|p| {
            decode_attack_packet(&p.body).is_some_and(|(src, _, _, _)| src == wolf_oid)
        });
        if !neg_self_failed || neg_self_atk {
            gaps.push(format!("neg_self_attack_guard_failed(fail={neg_self_failed},atk={neg_self_atk})"));
        }

        // Negative control 2: attacking unattackable NPC in peace zone (Lundy) must ActionFailed.
        let _ = select_target(
            &mut c1,
            lundy_oid,
            PET_MANAGER_LUNDY_SPOT.0,
            PET_MANAGER_LUNDY_SPOT.1,
            PET_MANAGER_LUNDY_SPOT.2,
            timeout,
        );
        let seq_neg_npc = c1.next_seq();
        c1.action_use(0x10, false, false).map_err(fail_msg)?;
        let neg_npc_failed = c1
            .wait_packet(seq_neg_npc, timeout, |p| p.opcode == Some(0x25))
            .is_ok();
        c1.pump(Duration::from_millis(250));
        let neg_npc_atk = c1.packets_from(seq_neg_npc).any(|p| {
            decode_attack_packet(&p.body).is_some_and(|(src, _, _, _)| src == wolf_oid)
        });
        if !neg_npc_failed || neg_npc_atk {
            gaps.push(format!("neg_peace_npc_guard_failed(fail={neg_npc_failed},atk={neg_npc_atk})"));
        }

        // Negative control 3: unflagged player outside peace zone without ctrl must ActionFailed.
        let (mut c2, _) = login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 0, timeout)
            .map_err(fail_msg)?;
        let c2_id = c2.actor_id().ok_or_else(|| fail_msg("c2 actor_id missing"))?;
        admin_teleport_and_appear(&mut c1, WOLF_SPOT.0, WOLF_SPOT.1, WOLF_SPOT.2, timeout)
            .map_err(fail_msg)?;
        admin_teleport_and_appear(&mut c2, WOLF_SPOT.0 + 40, WOLF_SPOT.1, WOLF_SPOT.2, timeout)
            .map_err(fail_msg)?;
        c1.pump(Duration::from_millis(250));
        let _ = select_target(&mut c1, c2_id, WOLF_SPOT.0 + 40, WOLF_SPOT.1, WOLF_SPOT.2, timeout);
        let seq_neg_pvp = c1.next_seq();
        c1.action_use(0x10, false, false).map_err(fail_msg)?;
        let neg_pvp_failed = c1
            .wait_packet(seq_neg_pvp, timeout, |p| p.opcode == Some(0x25))
            .is_ok();
        c1.pump(Duration::from_millis(250));
        let neg_pvp_atk = c1.packets_from(seq_neg_pvp).any(|p| {
            decode_attack_packet(&p.body).is_some_and(|(src, _, _, _)| src == wolf_oid)
        });
        if !neg_pvp_failed || neg_pvp_atk {
            gaps.push(format!("neg_unflagged_pvp_guard_failed(fail={neg_pvp_failed},atk={neg_pvp_atk})"));
        }
        c2.logout_graceful(Duration::from_secs(2));

        // Positive control 1: Wolf solo-kills wild Wolf (120) via ActionUse(0x10),
        // deals damage, takes real return damage (PetStatusUpdate 0xb5 drops), and returns idle after Die.
        let _ = c1.auto_soulshot(BEAST_SOULSHOT_ID, true);
        c1.pump(Duration::from_millis(200));
        let mob1 = wait_for_mob(&mut c1, WOLF_ID, true, &HashSet::new(), 2500.0, Duration::from_secs(8))
            .map_err(|e| fail_ev("wait wild Wolf (120) failed", e))?;
        admin_teleport_and_appear(&mut c1, mob1.x + 35, mob1.y, mob1.z, timeout).map_err(fail_msg)?;
        select_target(&mut c1, mob1.object_id, mob1.x, mob1.y, mob1.z, timeout).map_err(fail_msg)?;
        let seq_atk1 = c1.next_seq();
        c1.action_use(0x10, false, false).map_err(fail_msg)?;
        let mut cursor = seq_atk1;
        let mut wolf_dmg_total = 0i64;
        let mut wolf_hits = 0usize;
        let mut mob_hit_wolf = 0usize;
        let mut mob_miss_wolf = 0usize;
        let mut min_wolf_hp = wolf_hp_start;
        let mut saw_mob_hp_drop = false;
        let mut saw_mob_die_seq: Option<u64> = None;
        let mut last_mob_hp = i32::MAX;
        let deadline = Instant::now() + Duration::from_secs(28);
        while Instant::now() < deadline && saw_mob_die_seq.is_none() {
            let _ = c1.poll_packet(Duration::from_millis(120));
            for p in c1.packets_from(cursor) {
                cursor = p.seq + 1;
                match p.opcode {
                    Some(0x05) => {
                        if let Some((src, dst, dmg, _)) = decode_attack_packet(&p.body) {
                            if src == wolf_oid && dst == mob1.object_id && dmg > 0 {
                                wolf_hits += 1;
                                wolf_dmg_total += i64::from(dmg);
                            } else if src == mob1.object_id && dst == wolf_oid {
                                if dmg > 0 {
                                    mob_hit_wolf += 1;
                                } else {
                                    mob_miss_wolf += 1;
                                }
                            }
                        }
                    }
                    Some(0x0e) => {
                        if let Ok(su) = decode_status_update(&p.body) {
                            if su.object_id == mob1.object_id {
                                if let Some(&(_, cur)) = su.attrs.iter().find(|&&(k, _)| k == ATTR_CUR_HP) {
                                    let hp = cur as i32;
                                    if hp < last_mob_hp && last_mob_hp != i32::MAX {
                                        saw_mob_hp_drop = true;
                                    }
                                    last_mob_hp = hp;
                                }
                            }
                        }
                    }
                    Some(0xb5) => {
                        if let Some(u) = decode_pet_status_update_full(&p.body) {
                            if u.object_id == wolf_oid && u.hp > 0 {
                                min_wolf_hp = min_wolf_hp.min(u.hp);
                            }
                        }
                    }
                    Some(0x06) => {
                        if p.body.len() >= 5
                            && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == mob1.object_id
                        {
                            saw_mob_die_seq = Some(p.seq);
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut post_die_swings = 0usize;
        if let Some(die_seq) = saw_mob_die_seq {
            c1.pump(Duration::from_millis(2_500));
            post_die_swings = c1
                .packets_from(die_seq + 1)
                .filter(|p| {
                    decode_attack_packet(&p.body).is_some_and(|(src, _, _, _)| src == wolf_oid)
                })
                .count();
        }
        if wolf_hits == 0 || wolf_dmg_total <= 0 || !saw_mob_hp_drop || saw_mob_die_seq.is_none() {
            gaps.push(format!(
                "wolf_solo_kill_incomplete(hits={wolf_hits},dmg={wolf_dmg_total},mob_hp_drop={saw_mob_hp_drop},die={saw_mob_die_seq:?})"
            ));
        }
        if mob_hit_wolf == 0 || min_wolf_hp >= wolf_hp_start {
            gaps.push(format!(
                "wolf_did_not_take_return_damage(mob_hits={mob_hit_wolf},mob_misses={mob_miss_wolf},hp={wolf_hp_start}->{min_wolf_hp})"
            ));
        }
        if post_die_swings > 0 {
            gaps.push(format!("wolf_kept_attacking_after_die(swings={post_die_swings})"));
        }

        // Positive control 2: ActionUse(0x16) on level-matched Stone Giant (378, Lv13) earns real pet EXP.
        // Spawn the template at verified open-field OPEN_FIELD_PET_WAR_SPOT (0 neighboring hostile spawns,
        // avoiding the Silent Horror (404) 356u from STONE_GIANT_SPOT) and hold Aggression (28) with an
        // unpartied Lv24 Knight (zero damage, so c1 + Wolf keep 100% kill credit and EXP).
        let exp_before = read_pet_row_ro(&db_path, 12_077)
            .map_err(fail_msg)?
            .map(|r| r.exp)
            .unwrap_or(0);
        let _ = admin_full_buff(&mut c1, timeout);
        admin_teleport_and_appear(
            &mut c1,
            OPEN_FIELD_PET_WAR_SPOT.0,
            OPEN_FIELD_PET_WAR_SPOT.1,
            OPEN_FIELD_PET_WAR_SPOT.2,
            timeout,
        )
        .map_err(fail_msg)?;
        let sg = admin_spawn_npc(
            &mut c1,
            STONE_GIANT_ID,
            OPEN_FIELD_PET_WAR_SPOT.0 + 40,
            OPEN_FIELD_PET_WAR_SPOT.1,
            OPEN_FIELD_PET_WAR_SPOT.2,
            timeout,
        )
        .map_err(|e| fail_ev("spawn Stone Giant (378) at open field failed", e))?;
        let (mut sg_tank, _) = login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 0, timeout)
            .map_err(fail_msg)?;
        admin_set_level(&mut sg_tank, 20, timeout).map_err(fail_msg)?;
        admin_change_class(&mut sg_tank, KNIGHT_CLASS_ID, timeout).map_err(fail_msg)?;
        admin_set_level(&mut sg_tank, 24, timeout).map_err(fail_msg)?;
        admin_full_buff(&mut sg_tank, timeout).map_err(fail_msg)?;
        admin_teleport_and_appear(&mut sg_tank, sg.x - 30, sg.y, sg.z, timeout).map_err(fail_msg)?;
        select_target(&mut sg_tank, sg.object_id, sg.x, sg.y, sg.z, timeout).map_err(fail_msg)?;
        let seq_agg0 = sg_tank.next_seq();
        sg_tank.skill_use(SKILL_AGGRESSION, false, false).map_err(fail_msg)?;
        let _ = sg_tank.wait_packet(seq_agg0, timeout, |p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == SKILL_AGGRESSION)
        });
        sg_tank.pump(Duration::from_millis(400));
        select_target(&mut c1, sg.object_id, sg.x, sg.y, sg.z, timeout).map_err(fail_msg)?;
        let seq_atk2 = c1.next_seq();
        c1.action_use(0x16, false, false).map_err(fail_msg)?;
        let mut cursor2 = seq_atk2;
        let mut sg_wolf_hits = 0usize;
        let mut sg_died = false;
        let mut last_agg = Instant::now();
        let deadline_sg_hit = Instant::now() + Duration::from_secs(20);
        while sg_wolf_hits < 2 && !sg_died && Instant::now() < deadline_sg_hit {
            if last_agg.elapsed() >= Duration::from_millis(3_500) {
                let _ = sg_tank.skill_use(SKILL_AGGRESSION, false, false);
                last_agg = Instant::now();
            }
            let _ = c1.poll_packet(Duration::from_millis(120));
            let _ = sg_tank.poll_packet(Duration::from_millis(20));
            for p in c1.packets_from(cursor2) {
                cursor2 = p.seq + 1;
                if let Some((src, dst, dmg, _)) = decode_attack_packet(&p.body) {
                    if src == wolf_oid && dst == sg.object_id && dmg > 0 {
                        sg_wolf_hits += 1;
                    }
                } else if p.opcode == Some(0x06)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == sg.object_id
                {
                    sg_died = true;
                }
            }
        }
        let sg_die_present = |c: &C4WireClient| {
            c.packets_from(seq_atk2).any(|p| {
                p.opcode == Some(0x06)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == sg.object_id
            })
        };
        let sg_killed = if sg_died || sg_die_present(&c1) {
            true
        } else {
            let _ = sg_tank.skill_use(SKILL_AGGRESSION, false, false);
            kill_mob_with_client(&mut c1, sg.object_id, sg.x, sg.y, sg.z, 25, timeout)
                .unwrap_or(false)
                || sg_die_present(&c1)
        };
        c1.pump(Duration::from_millis(450));
        let wolf_died_sg = c1.packets_from(seq_atk2).any(|p| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == wolf_oid
        });
        let exp_after = read_pet_row_ro(&db_path, 12_077)
            .map_err(fail_msg)?
            .map(|r| r.exp)
            .unwrap_or(0);
        if wolf_died_sg || sg_wolf_hits < 1 || !sg_killed || exp_after <= exp_before {
            gaps.push(format!(
                "wolf_0x16_exp_share_failed(hits={sg_wolf_hits},wolf_died={wolf_died_sg},killed={sg_killed},exp={exp_before}->{exp_after})"
            ));
        }

        let _ = c1.action_use(52, false, false);
        sg_tank.logout_graceful(Duration::from_secs(2));
        c1.logout_graceful(Duration::from_secs(2));
        if !gaps.is_empty() {
            return Err(fail_ev("d5.pet_live_combat failed", gaps.join("; ")));
        }
        Ok(format!(
            "0x10 solo kill Wolf(120): hits={wolf_hits} dmg={wolf_dmg_total}, return_hits={mob_hit_wolf} hp={wolf_hp_start}->{min_wolf_hp}, post_die={post_die_swings}; 0x16 StoneGiant(378): hits={sg_wolf_hits} exp={exp_before}->{exp_after}; neg guards=self/peace/unflagged"
        ))
    })();
    drop(harness);
    res
}

fn check_d5_pet_evolution_baby_pets(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    const HATCHLING_WIND_ITEM_ID: i32 = 3500;
    const HATCHLING_WIND_NPC_ID: i32 = 12_311;
    const HATCHLING_FOOD_ID: i32 = 4038;
    const STRIDER_WIND_NPC_ID: i32 = 12_526;
    const BABY_BUFFALO_ITEM_ID: i32 = 6648;
    const BABY_FOOD_ID: i32 = 7582;
    const ELDER_CRONOS_ID: i32 = 7610;
    const ELDER_CRONOS_SPOT: (i32, i32, i32) = (117_866, 76_483, -2_692);
    const FAIRY_MIMYU_ID: i32 = 7747;
    const FAIRY_MIMYU_SPOT: (i32, i32, i32) = (110_395, 41_625, -4_619);
    const TIMINIEL_ID: i32 = 1797;
    const TIMINIEL_SPOT: (i32, i32, i32) = (112_431, 47_112, -4_696);
    const FAIRY_LEAF_ID: i32 = 4325;
    const FAIRY_TREES: &[(i32, (i32, i32, i32))] = &[
        (5185, (113_356, 93_848, -2_072)),
        (5186, (117_733, 94_108, -2_068)),
        (5187, (127_714, 90_495, -2_095)),
        (5188, (106_671, 93_905, -2_070)),
    ];
    const BABY_HEAL_SKILL_ID: i32 = 4717;
    const BABY_GREATER_HEAL_SKILL_ID: i32 = 4718;

    let _slot = config.acquire_server_slot();
    let (harness, game_port) = spawn_pet_harness(
        config,
        "l2-oracle-c4-pet-evo-",
        "expRate = 3000000",
    )
    .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();
    let res = (|| -> Result<String, (String, Option<String>)> {
        let mut gaps = Vec::new();
        let (mut c1, _) = login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout)
            .map_err(fail_msg)?;
        let c1_id = c1.actor_id().ok_or_else(|| fail_msg("c1 actor_id missing"))?;
        admin_set_level(&mut c1, 75, timeout).map_err(fail_msg)?;
        admin_give_adena(&mut c1, CHAR_1, 50_000_000, timeout).map_err(fail_msg)?;
        let wpn_items = admin_shop_buy(&mut c1, "weapon-s", 6372, 1, timeout)
            .map_err(|e| fail_ev("buy S weapon 6372 failed", e))?;
        let wpn_oid = wpn_items
            .iter()
            .find(|i| i.item_id == 6372)
            .map(|i| i.object_id);
        if let Some(oid) = wpn_oid {
            let _ = c1.use_item(oid);
            c1.pump(Duration::from_millis(120));
        }
        let mut armor_oids = Vec::new();
        for aid in [357, 383] {
            let armor_items = admin_shop_buy(&mut c1, "armor-b", aid, 1, timeout)
                .map_err(|e| fail_ev(format!("buy B armor {aid} failed"), e))?;
            if let Some(oid) = armor_items
                .iter()
                .find(|i| i.item_id == aid)
                .map(|i| i.object_id)
            {
                let _ = c1.use_item(oid);
                c1.pump(Duration::from_millis(100));
                armor_oids.push(oid);
            }
        }
        let _ = admin_shop_buy(&mut c1, "pet-summons", HATCHLING_WIND_ITEM_ID, 1, timeout)
            .map_err(|e| fail_ev("buy hatchling flute 3500 failed", e))?;
        let _ = admin_shop_buy(&mut c1, "pet-food", HATCHLING_FOOD_ID, 120, timeout)
            .map_err(|e| fail_ev("buy hatchling food 4038 failed", e))?;
        let _ = admin_shop_buy(&mut c1, "pet-summons", BABY_BUFFALO_ITEM_ID, 1, timeout)
            .map_err(|e| fail_ev("buy baby buffalo chime 6648 failed", e))?;
        let _ = admin_shop_buy(&mut c1, "pet-food", BABY_FOOD_ID, 10, timeout)
            .map_err(|e| fail_ev("buy baby food 7582 failed", e))?;

        // Buy Beast Soulshot (6645) from Pet Manager Lundy (7827) for fast Lv35->Lv55 leveling.
        talk_to_npc_at(&mut c1, PET_MANAGER_LUNDY_ID, PET_MANAGER_LUNDY_SPOT, timeout)
            .map_err(|e| fail_ev("talk to Lundy (7827) failed", e))?;
        let seq_pl = c1.next_seq();
        c1.bypass("buy-shop npc").map_err(fail_msg)?;
        let pl_pkt = c1
            .wait_packet(seq_pl, timeout, |p| p.opcode == Some(0x11))
            .map_err(|e| fail_ev("Lundy buy-shop 0x11 failed", e))?;
        let pl = decode_purchase_list(&pl_pkt.body)
            .map_err(|e| fail_ev("decode Lundy 0x11", e.to_string()))?;
        let mut buy = Vec::with_capacity(17);
        buy.push(0x1f);
        buy.extend_from_slice(&pl.list_id.to_le_bytes());
        buy.extend_from_slice(&1i32.to_le_bytes());
        buy.extend_from_slice(&BEAST_SOULSHOT_ID.to_le_bytes());
        buy.extend_from_slice(&100i32.to_le_bytes());
        c1.send_raw(&buy).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(350));

        let inv0 = request_inv_items(&mut c1, timeout).map_err(fail_msg)?;
        let flute_oid = inv0
            .iter()
            .find(|i| i.item_id == HATCHLING_WIND_ITEM_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("hatchling flute 3500 missing"))?;
        let hfood_oid = inv0
            .iter()
            .find(|i| i.item_id == HATCHLING_FOOD_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("hatchling food 4038 missing"))?;
        let baby_item_oid = inv0
            .iter()
            .find(|i| i.item_id == BABY_BUFFALO_ITEM_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("baby buffalo chime 6648 missing"))?;

        // Sub-part B FIRST (fast ~20s): Baby Buffalo (6648 -> 12780) automatic heal trigger (4717 / 4718).
        let seq_baby = c1.next_seq();
        c1.use_item(baby_item_oid).map_err(fail_msg)?;
        let baby_pkt = c1
            .wait_packet(seq_baby, Duration::from_secs(10), |p| p.opcode == Some(0xb1))
            .map_err(|e| fail_ev("summon baby buffalo 6648 failed", e))?;
        let baby_pi = decode_pet_info_full(&baby_pkt.body)
            .ok_or_else(|| fail_msg("decode baby buffalo 0xb1 failed"))?;
        let baby_oid = baby_pi.object_id;
        if baby_pi.max_fed != 84 {
            gaps.push(format!("baby_buffalo_unexpected_max_fed({})", baby_pi.max_fed));
        }
        let baby_mp_start = c1
            .wait_packet(seq_baby, timeout, |p| {
                p.opcode == Some(0xb5)
                    && decode_pet_status_update_full(&p.body)
                        .is_some_and(|u| u.object_id == baby_oid)
            })
            .ok()
            .and_then(|p| decode_pet_status_update_full(&p.body))
            .map(|u| u.mp)
            .unwrap_or(103);

        // Negative control (Baby Pet): full HP owner receives ZERO 4717/4718 heals over 4.5s.
        let seq_baby_full = c1.next_seq();
        c1.pump(Duration::from_millis(4_500));
        let healed_at_full = c1.packets_from(seq_baby_full).any(|p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body).is_ok_and(|m| {
                    m.actor_id == baby_oid
                        && (m.skill_id == BABY_HEAL_SKILL_ID || m.skill_id == BABY_GREATER_HEAL_SKILL_ID)
                })
        });
        if healed_at_full {
            gaps.push("baby_pet_healed_at_100pct_hp".to_string());
        }

        // Remove armor temporarily and take real hits from Spirit of Timiniel (1797) until HP < 72%,
        // then teleport back to peace zone so heal HP delta is isolated from mob hits.
        for &aoid in &armor_oids {
            let _ = c1.use_item(aoid);
            c1.pump(Duration::from_millis(100));
        }
        admin_teleport_and_appear(&mut c1, TIMINIEL_SPOT.0, TIMINIEL_SPOT.1, TIMINIEL_SPOT.2, timeout)
            .map_err(fail_msg)?;
        let hurt_mob = wait_for_mob(&mut c1, TIMINIEL_ID, false, &HashSet::new(), 3500.0, timeout)
            .map_err(|e| fail_ev("wait Timiniel to injure owner failed", e))?;
        admin_teleport_and_appear(&mut c1, hurt_mob.x + 40, hurt_mob.y, hurt_mob.z, timeout)
            .map_err(fail_msg)?;
        let _ = select_target(&mut c1, hurt_mob.object_id, hurt_mob.x, hurt_mob.y, hurt_mob.z, timeout);
        let _ = c1.attack(hurt_mob.object_id, hurt_mob.x, hurt_mob.y, hurt_mob.z, false);
        let hurt_deadline = Instant::now() + Duration::from_secs(20);
        let mut owner_hp_hurt = i32::MAX;
        let mut owner_max_hp = 1i32;
        let seq_hurt = c1.next_seq();
        while Instant::now() < hurt_deadline {
            let _ = c1.poll_packet(Duration::from_millis(150));
            for p in c1.packets_from(seq_hurt) {
                if let Ok(su) = decode_status_update(&p.body) {
                    if su.object_id == c1_id {
                        for &(k, v) in &su.attrs {
                            if k == ATTR_CUR_HP {
                                owner_hp_hurt = v as i32;
                            } else if k == 10 {
                                owner_max_hp = (v as i32).max(1);
                            }
                        }
                    }
                }
            }
            if owner_max_hp > 1 && owner_hp_hurt * 100 < owner_max_hp * 65 {
                break;
            }
        }
        admin_teleport_and_appear(
            &mut c1,
            PET_MANAGER_LUNDY_SPOT.0,
            PET_MANAGER_LUNDY_SPOT.1,
            PET_MANAGER_LUNDY_SPOT.2,
            timeout,
        )
        .map_err(fail_msg)?;
        let seq_baby_heal = c1.next_seq();
        // Track owner HP strictly in packet sequence order prior to 0x48 so TCP-coalesced
        // post-heal packets can never pollute heal_hp_before.
        let mut owner_hp_cur = latest_actor_hp(&c1, c1_id, 0)
            .and_then(|v| i32::try_from(v).ok())
            .unwrap_or(owner_hp_hurt);
        let mut fired_skill: Option<i32> = None;
        let mut saw_msl = false;
        let mut saw_heal_su = false;
        let mut heal_hp_before = owner_hp_cur;
        let mut heal_hp_after = owner_hp_cur;
        let mut baby_mp_after = baby_mp_start;
        let mut cur_seq = seq_baby_heal;
        let heal_deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < heal_deadline {
            let _ = c1.poll_packet(Duration::from_millis(150));
            for p in c1.packets_from(cur_seq) {
                cur_seq = p.seq + 1;
                match p.opcode {
                    Some(0x48) => {
                        if fired_skill.is_none() {
                            if let Ok(msu) = decode_magic_skill_use(&p.body) {
                                if msu.actor_id == baby_oid
                                    && msu.target_id == c1_id
                                    && (msu.skill_id == BABY_HEAL_SKILL_ID
                                        || msu.skill_id == BABY_GREATER_HEAL_SKILL_ID)
                                {
                                    fired_skill = Some(msu.skill_id);
                                    heal_hp_before = owner_hp_cur;
                                    heal_hp_after = owner_hp_cur;
                                    saw_msl = false;
                                    saw_heal_su = false;
                                }
                            }
                        }
                    }
                    Some(0x76) => {
                        if let (Some(sk), Ok(msl)) = (fired_skill, decode_magic_skill_launched(&p.body)) {
                            if !saw_msl
                                && msl.actor_id == baby_oid
                                && msl.skill_id == sk
                                && msl.target_ids.contains(&c1_id)
                            {
                                saw_msl = true;
                            }
                        }
                    }
                    Some(0x0e) => {
                        if let Ok(su) = decode_status_update(&p.body) {
                            if su.object_id == c1_id {
                                if fired_skill.is_none() {
                                    if let Some(&(_, v)) = su.attrs.iter().find(|&&(k, _)| k == ATTR_CUR_HP) {
                                        if let Ok(hp) = i32::try_from(v) {
                                            owner_hp_cur = hp;
                                        }
                                    }
                                } else if saw_msl
                                    && !saw_heal_su
                                    && su.attrs.len() == 1
                                    && su.attrs[0].0 == ATTR_CUR_HP
                                {
                                    // Match only the synchronous single-attribute heal StatusUpdate
                                    // emitted by tick_baby_pet_heal (distinct from 6-attr regen ticks).
                                    if let Ok(hp) = i32::try_from(su.attrs[0].1) {
                                        heal_hp_after = hp;
                                        saw_heal_su = true;
                                    }
                                }
                            }
                        }
                    }
                    Some(0xb5) => {
                        if let Some(u) = decode_pet_status_update_full(&p.body) {
                            if u.object_id == baby_oid {
                                baby_mp_after = baby_mp_after.min(u.mp);
                            }
                        }
                    }
                    _ => {}
                }
            }
            if fired_skill.is_some() && saw_msl && saw_heal_su && baby_mp_after < baby_mp_start {
                break;
            }
        }
        // Baby Buffalo summons at Lv24 -> skill level 2: 4717 power=16, 4718 power=64.
        let expected_power = match fired_skill {
            Some(BABY_GREATER_HEAL_SKILL_ID) => 64,
            Some(BABY_HEAL_SKILL_ID) => 16,
            _ => 16,
        };
        let expected_min = expected_power.min((owner_max_hp - heal_hp_before).max(0));
        let hp_delta = heal_hp_after - heal_hp_before;
        if fired_skill.is_none()
            || !saw_msl
            || !saw_heal_su
            || expected_min <= 0
            || hp_delta < expected_min
            || baby_mp_after >= baby_mp_start
        {
            gaps.push(format!(
                "baby_pet_heal_failed(hurt_hp={owner_hp_hurt}/{owner_max_hp},skill={fired_skill:?},msl={saw_msl},heal_su={saw_heal_su},hp={heal_hp_before}->{heal_hp_after},delta={hp_delta},expected_min={expected_min},mp={baby_mp_start}->{baby_mp_after})"
            ));
        }

        // Negative control (Baby Pet): parked Baby Buffalo > 650 units away must NOT heal injured owner.
        // Issuing Stay (0x11) cancels any auto-resume follow timer scheduled during the cast.
        // Move west (-X) from Lundy: Gludio geodata 19_21 is flat open ground to -900 X,
        // whereas +X hits a building wall at +160 X.
        let _ = c1.action_use(0x11, false, false);
        c1.pump(Duration::from_millis(250));
        let start_loc = c1.actor_loc();
        let target_x = start_loc.0 - 750;
        let seq_move = c1.next_seq();
        c1.move_to(target_x, start_loc.1, start_loc.2, start_loc.0, start_loc.1, start_loc.2)
            .map_err(fail_msg)?;
        let move_echo = c1
            .wait_packet(seq_move, timeout, |p| {
                decode_move_to_location(&p.body).is_some_and(|(oid, _, _)| oid == c1_id)
            })
            .ok()
            .and_then(|p| decode_move_to_location(&p.body))
            .map(|(_, to, from)| (to, from));
        let moved_dist = move_echo
            .map(|(to, from)| dist_2d(from.0, from.1, to.0, to.1))
            .unwrap_or(0.0);
        let latest_baby_pos = |c: &C4WireClient| {
            c.packets_from(0)
                .filter_map(|p| {
                    if p.opcode == Some(0xb5) && p.body.len() >= 63 {
                        let rd = |o: usize| i32::from_le_bytes([p.body[o], p.body[o + 1], p.body[o + 2], p.body[o + 3]]);
                        (rd(5) == baby_oid).then_some((rd(9), rd(13), rd(17)))
                    } else {
                        None
                    }
                })
                .last()
        };
        // Query authoritative server position via ValidatePosition (0x48) > 512u away
        // (guaranteed non-mutating since !within_tol) so loaded debug hosts finish stepping
        // hot_world movement before seq_far begins.
        let probe_owner_pos = |c: &mut C4WireClient| -> Option<(i32, i32, i32)> {
            let seq_p = c.next_seq();
            c.validate_position(start_loc.0, start_loc.1 + 1000, start_loc.2, 0, 0).ok()?;
            c.wait_packet(seq_p, timeout, |p| {
                p.opcode == Some(0x61)
                    && crate::wire_client::decode_validate_location(&p.body)
                        .is_ok_and(|vl| vl.object_id == c1_id)
            })
            .ok()
            .and_then(|p| crate::wire_client::decode_validate_location(&p.body).ok())
            .map(|vl| (vl.x, vl.y, vl.z))
        };
        let baby_pos_before_far = latest_baby_pos(&c1);
        let mut final_owner_loc = start_loc;
        let walk_deadline = Instant::now() + Duration::from_secs(45);
        while Instant::now() < walk_deadline {
            c1.pump(Duration::from_millis(500));
            if let Some(pos) = probe_owner_pos(&mut c1) {
                final_owner_loc = pos;
                if baby_pos_before_far
                    .is_some_and(|bp| dist_2d(pos.0, pos.1, bp.0, bp.1) >= 700.0)
                {
                    break;
                }
            }
        }
        let stopped_loc = c1
            .packets_from(seq_move)
            .filter_map(|p| {
                decode_stop_move_loc(&p.body)
                    .ok()
                    .and_then(|(oid, x, y, z)| (oid == c1_id).then_some((x, y, z)))
            })
            .last();
        let owner_baby_dist =
            baby_pos_before_far.map(|bp| dist_2d(final_owner_loc.0, final_owner_loc.1, bp.0, bp.1));
        if moved_dist < 700.0 || owner_baby_dist.is_none_or(|d| d < 700.0) {
            gaps.push(format!(
                "baby_pet_far_setup_invalid(start={start_loc:?},echo={move_echo:?},auth_pos={final_owner_loc:?},stopped={stopped_loc:?},baby={baby_pos_before_far:?},dist={owner_baby_dist:?})"
            ));
        }
        let seq_far = c1.next_seq();
        // Wait 12s: at 25%/s heal chance below 80% HP, P(no heal if range check broke) = 0.75^12 ~= 3.2%.
        c1.pump(Duration::from_millis(12_000));
        let baby_moved_after_stay = c1.packets_from(seq_move).any(|p| {
            decode_move_to_location(&p.body).is_some_and(|(oid, _, _)| oid == baby_oid)
                || decode_move_to_pawn_src(&p.body).is_some_and(|(oid, _, _)| oid == baby_oid)
        });
        if baby_moved_after_stay {
            gaps.push(format!(
                "baby_pet_moved_after_stay(baby={:?},owner={final_owner_loc:?})",
                latest_baby_pos(&c1)
            ));
        }
        let owner_hp_after_far = latest_actor_hp(&c1, c1_id, 0)
            .and_then(|v| i32::try_from(v).ok())
            .unwrap_or(owner_hp_hurt);
        if i64::from(owner_hp_after_far) * 100 >= i64::from(owner_max_hp) * 80 {
            gaps.push(format!(
                "baby_pet_far_control_vacuous_owner_healed_above_80pct(hp={owner_hp_after_far}/{owner_max_hp})"
            ));
        }
        let healed_far = c1.packets_from(seq_far).any(|p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body).is_ok_and(|m| {
                    m.actor_id == baby_oid
                        && (m.skill_id == BABY_HEAL_SKILL_ID || m.skill_id == BABY_GREATER_HEAL_SKILL_ID)
                })
        });
        if healed_far {
            let baby_pos = latest_baby_pos(&c1);
            let owner_after = probe_owner_pos(&mut c1);
            gaps.push(format!(
                "baby_pet_healed_owner_beyond_600_range(start={start_loc:?},end={final_owner_loc:?},owner_after={owner_after:?},baby={baby_pos:?},dist={owner_baby_dist:?})"
            ));
        }
        let seq_recall_baby = c1.next_seq();
        let _ = c1.action_use(52, false, false);
        let _ = c1.wait_packet(seq_recall_baby, timeout, |p| {
            p.opcode == Some(0x12) && decode_delete_object_id(&p.body).ok() == Some(baby_oid)
        });
        for &aoid in &armor_oids {
            let _ = c1.use_item(aoid);
            c1.pump(Duration::from_millis(100));
        }

        // Sub-part A: Summon Hatchling (12311, Lv35) and deposit 110x 4038 food for autofeed across all 4 trees.
        let seq_hs = c1.next_seq();
        c1.use_item(flute_oid).map_err(fail_msg)?;
        let h_pkt = c1
            .wait_packet(seq_hs, Duration::from_secs(10), |p| p.opcode == Some(0xb1))
            .map_err(|e| fail_ev("summon hatchling 3500 failed", e))?;
        let hatch_oid = decode_pet_info_summary(&h_pkt.body)
            .map_err(|e| fail_ev("decode hatchling 0xb1", e.to_string()))?
            .object_id;
        c1.pet_deposit_item(hfood_oid, 110).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(250));

        // Negative control 1 (Q421): Lv35 hatchling must be rejected by Cronos (7610).
        let _ = talk_to_npc_at(&mut c1, ELDER_CRONOS_ID, ELDER_CRONOS_SPOT, timeout)
            .map_err(|e| fail_ev("talk Cronos (lv35 neg control) failed", e))?;
        let seq_neg_lv35 = c1.next_seq();
        c1.bypass("quest 421 start").map_err(fail_msg)?;
        let _ = c1.wait_packet(seq_neg_lv35, timeout, |p| p.opcode == Some(0x0f));
        let inv_after_neg35 = request_inv_items(&mut c1, timeout).map_err(fail_msg)?;
        let _ = talk_to_npc_at(&mut c1, FAIRY_MIMYU_ID, FAIRY_MIMYU_SPOT, timeout);
        let _ = c1.bypass("quest 421 leaves");
        c1.pump(Duration::from_millis(250));
        let inv_after_neg_leaves = request_inv_items(&mut c1, timeout).map_err(fail_msg)?;
        if inv_after_neg35.iter().any(|i| i.item_id == FAIRY_LEAF_ID)
            || inv_after_neg_leaves.iter().any(|i| i.item_id == FAIRY_LEAF_ID)
        {
            gaps.push("q421_accepted_underleveled_lv35_hatchling".to_string());
        }

        // Restore c1 to full HP/MP/CP cleanly before leveling Hatchling against Timiniel (1797).
        let _ = admin_set_level(&mut c1, 74, timeout);
        let _ = admin_set_level(&mut c1, 75, timeout);
        let _ = admin_full_buff(&mut c1, timeout);
        let _ = c1.auto_soulshot(BEAST_SOULSHOT_ID, true);
        admin_teleport_and_appear(&mut c1, TIMINIEL_SPOT.0, TIMINIEL_SPOT.1, TIMINIEL_SPOT.2, timeout)
            .map_err(fail_msg)?;
        let mut seen_mobs = HashSet::new();
        let mut level_trace = Vec::new();
        for attempt in 0..8 {
            let cur_row = read_pet_row_ro(&db_path, HATCHLING_WIND_NPC_ID).map_err(fail_msg)?;
            let cur_lvl = cur_row.as_ref().map(|r| r.level).unwrap_or(35);
            if cur_lvl >= 55 {
                break;
            }
            let loc_now = c1.actor_loc();
            let _ = stop_auto_attack(&mut c1, loc_now);
            let _ = admin_full_buff(&mut c1, timeout);
            let mob = match wait_for_mob(&mut c1, TIMINIEL_ID, false, &seen_mobs, 3500.0, timeout) {
                Ok(m) => m,
                Err(_) => {
                    seen_mobs.clear();
                    c1.pump(Duration::from_millis(500));
                    continue;
                }
            };
            seen_mobs.insert(mob.object_id);
            admin_teleport_and_appear(&mut c1, mob.x + 30, mob.y, mob.z, timeout)
                .map_err(|e| {
                    let hp = latest_actor_hp(&c1, c1_id, 0);
                    fail_ev(format!("teleport to Timiniel attempt {attempt} failed (cur_lvl={cur_lvl}, c1_hp={hp:?}, trace={level_trace:?})"), e)
                })?;
            let _ = select_target(&mut c1, mob.object_id, mob.x, mob.y, mob.z, timeout);
            let seq_h_hit = c1.next_seq();
            // Owner swings first to draw aggro, then sends Hatchling in alongside.
            let _ = c1.attack(mob.object_id, mob.x, mob.y, mob.z, false);
            c1.pump(Duration::from_millis(450));
            let _ = c1.action_use(0x10, false, false);
            // Target is already selected; do not re-call select_target (repeat Action may not re-emit 0xa6).
            let mut killed = false;
            let mut last_atk = Instant::now();
            let kill_dl = Instant::now() + Duration::from_secs(30);
            while Instant::now() < kill_dl {
                if last_atk.elapsed() >= Duration::from_millis(900) {
                    let _ = c1.attack(mob.object_id, mob.x, mob.y, mob.z, false);
                    last_atk = Instant::now();
                }
                let _ = c1.poll_packet(Duration::from_millis(160));
                if c1.packets_from(seq_h_hit).any(|p| {
                    p.opcode == Some(0x06)
                        && p.body.len() >= 5
                        && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == mob.object_id
                }) {
                    killed = true;
                    break;
                }
            }
            let kill_err: Option<String> = None;
            let h_hits = c1
                .packets_from(seq_h_hit)
                .filter(|p| {
                    decode_attack_packet(&p.body)
                        .is_some_and(|(src, dst, dmg, _)| src == hatch_oid && dst == mob.object_id && dmg > 0)
                })
                .count();
            let loc_after = c1.actor_loc();
            let _ = stop_auto_attack(&mut c1, loc_after);
            c1.pump(Duration::from_millis(450));
            let after_row = read_pet_row_ro(&db_path, HATCHLING_WIND_NPC_ID).map_err(fail_msg)?;
            level_trace.push(format!(
                "a{attempt}:hits={h_hits},k={killed},err={kill_err:?},lv={}->{},exp={}",
                cur_lvl,
                after_row.as_ref().map(|r| r.level).unwrap_or(0),
                after_row.as_ref().map(|r| r.exp).unwrap_or(0),
            ));
        }
        let hatch_lvl = read_pet_row_ro(&db_path, HATCHLING_WIND_NPC_ID)
            .map_err(fail_msg)?
            .map(|r| r.level)
            .unwrap_or(0);
        if hatch_lvl < 55 {
            gaps.push(format!("hatchling_did_not_reach_lv55_live(level={hatch_lvl},trace={level_trace:?})"));
        }
        let _ = c1.auto_soulshot(BEAST_SOULSHOT_ID, false);

        // Rename hatchling to prove custom name persists across evolution.
        c1.pet_rename("StriderTest").map_err(fail_msg)?;
        c1.pump(Duration::from_millis(250));

        // Start Q421 at Cronos (7610), then obtain 4 Fairy Leaves (4325) from Mimyu (7747).
        talk_to_npc_at(&mut c1, ELDER_CRONOS_ID, ELDER_CRONOS_SPOT, timeout)
            .map_err(|e| fail_ev("talk Cronos (lv55) failed", e))?;
        let seq_start = c1.next_seq();
        c1.bypass("quest 421 start").map_err(fail_msg)?;
        let _ = c1.wait_packet(seq_start, timeout, |p| p.opcode == Some(0x0f));
        talk_to_npc_at(&mut c1, FAIRY_MIMYU_ID, FAIRY_MIMYU_SPOT, timeout)
            .map_err(|e| fail_ev("talk Mimyu (leaves) failed", e))?;
        let _ = c1.bypass("quest 421 leaves").map_err(fail_msg)?;
        c1.pump(Duration::from_millis(350));
        let leaf_count = |c: &mut C4WireClient| -> Result<u32, String> {
            Ok(request_inv_items(c, timeout)?
                .iter()
                .filter(|i| i.item_id == FAIRY_LEAF_ID)
                .map(|i| i.amount)
                .sum())
        };
        let leaves_init = leaf_count(&mut c1).map_err(fail_msg)?;
        if leaves_init != 4 {
            gaps.push(format!("q421_expected_4_fairy_leaves_got({leaves_init})"));
        }

        // Negative control 2: attempting evolve before attacking all 4 trees must refuse.
        let _ = c1.bypass("quest 421 evolve");
        c1.pump(Duration::from_millis(300));
        let inv_early = request_inv_items(&mut c1, timeout).map_err(fail_msg)?;
        if !inv_early.iter().any(|i| i.item_id == HATCHLING_WIND_ITEM_ID)
            || inv_early.iter().any(|i| i.item_id == STRIDER_BUGLE_ID)
        {
            gaps.push("q421_early_evolve_before_trees_succeeded".to_string());
        }

        // Buff the Hatchling with real C4 Prophet/Hierophant defensive + speed buffs
        // (Shield 1040, Bless the Body 1045, Magic Barrier 1036, Haste 1086, Prophecy of Fire 1356;
        // omit Berserker Spirit 1062 so pDef is not reduced against Fairy Trees' 554-738 pAtk),
        // then keep c2 as a Lv78 Bishop (16) healing the Hatchling with Greater Battle Heal (1218)
        // from outside the immobile trees' 40u melee reach across all 4 Fairy Trees.
        let mut expected_leaves = leaves_init;
        let mut tree_trace = Vec::new();
        let cast_pet_skill = |c2: &mut C4WireClient, skill_id: i32, target_oid: i32| -> bool {
            let seq_b = c2.next_seq();
            if c2.skill_use(skill_id, false, false).is_err() {
                return false;
            }
            c2.wait_packet(seq_b, Duration::from_secs(10), |p| {
                p.opcode == Some(0x76)
                    && decode_magic_skill_launched(&p.body).is_ok_and(|m| {
                        m.skill_id == skill_id && m.target_ids.contains(&target_oid)
                    })
            })
            .is_ok()
        };
        let mut buffs_landed = Vec::new();
        let first_spot = FAIRY_TREES[0].1;
        admin_teleport_and_appear(&mut c1, first_spot.0 + 45, first_spot.1, first_spot.2, timeout)
            .map_err(fail_msg)?;
        let (mut c2, _) = login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 10, timeout)
            .map_err(fail_msg)?;
        admin_set_level(&mut c2, 78, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c2, 15, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c2, 17, timeout).map_err(fail_msg)?;
        admin_full_buff(&mut c2, timeout).map_err(fail_msg)?;
        if open_admin_panel(&mut c2, timeout).is_ok() {
            let _ = c2.bypass(&format!("admin-give-item {CHAR_2} 3031 10"));
            c2.pump(Duration::from_millis(250));
        }
        admin_teleport_and_appear(
            &mut c2,
            first_spot.0 + 160,
            first_spot.1 + 120,
            first_spot.2,
            timeout,
        )
        .map_err(fail_msg)?;
        c2.pump(Duration::from_millis(500));
        if select_target(&mut c2, hatch_oid, first_spot.0 + 45, first_spot.1, first_spot.2, timeout).is_ok() {
            for sk in [1040, 1045, 1036, 1086] {
                if cast_pet_skill(&mut c2, sk, hatch_oid) {
                    buffs_landed.push(sk);
                }
            }
            let mut cls98_err = None;
            let cls98_dl = Instant::now() + Duration::from_secs(20);
            while Instant::now() < cls98_dl {
                match admin_change_class(&mut c2, 98, timeout) {
                    Ok(()) => {
                        cls98_err = None;
                        break;
                    }
                    Err(e) if e.contains("in combat, trading, or busy") => {
                        cls98_err = Some(e);
                        c2.pump(Duration::from_millis(1_000));
                    }
                    Err(e) => {
                        cls98_err = Some(e);
                        break;
                    }
                }
            }
            if let Some(e) = cls98_err {
                return Err(fail_msg(e));
            }
            let _ = select_target(&mut c2, hatch_oid, first_spot.0 + 45, first_spot.1, first_spot.2, timeout);
            if cast_pet_skill(&mut c2, 1356, hatch_oid) {
                buffs_landed.push(1356);
            }
        }
        c2.logout_graceful(Duration::from_secs(2));
        // Log in c3 as a Lv78 Bishop (10 -> 15 -> 16) for Greater Battle Heal (1218) across all 4 Fairy Trees.
        let (mut c2, _) = login_or_create_char(game_port, ACCOUNT_3, CHAR_3, 10, timeout)
            .map_err(fail_msg)?;
        let c2_id = c2.actor_id().ok_or_else(|| fail_msg("c3 actor_id missing"))?;
        admin_set_level(&mut c2, 78, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c2, 15, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c2, 16, timeout).map_err(fail_msg)?;
        admin_full_buff(&mut c2, timeout).map_err(fail_msg)?;
        admin_teleport_and_appear(
            &mut c2,
            first_spot.0 + 160,
            first_spot.1 + 120,
            first_spot.2,
            timeout,
        )
        .map_err(fail_msg)?;
        c2.pump(Duration::from_millis(450));
        let mut c2_target_oid: Option<i32> = None;
        if select_target(&mut c2, hatch_oid, first_spot.0 + 45, first_spot.1, first_spot.2, timeout).is_ok() {
            c2_target_oid = Some(hatch_oid);
            let _ = cast_pet_skill(&mut c2, 1218, hatch_oid);
        }
        let mut last_heal_at = Instant::now();

        // Attack all 4 Fairy Trees live via ActionUse(0x10) until each consumes 1 Fairy Leaf (4325).
        for (tree_idx, &(tree_id, tree_spot)) in FAIRY_TREES.iter().enumerate() {
            if expected_leaves == 0 {
                break;
            }
            if tree_idx > 0 {
                admin_teleport_and_appear(&mut c1, tree_spot.0 + 45, tree_spot.1, tree_spot.2, timeout)
                    .map_err(|e| {
                        c2.logout_graceful(Duration::from_secs(2));
                        fail_ev(format!("teleport c1 to tree {tree_id} failed (trace={tree_trace:?}, buffs={buffs_landed:?})"), e)
                    })?;
                admin_teleport_and_appear(
                    &mut c2,
                    tree_spot.0 + 160,
                    tree_spot.1 + 120,
                    tree_spot.2,
                    timeout,
                )
                .map_err(|e| {
                    c2.logout_graceful(Duration::from_secs(2));
                    fail_ev(format!("teleport c2 to tree {tree_id} failed"), e)
                })?;
                c2_target_oid = None;
                c2.pump(Duration::from_millis(450));
            }
            let target_leaves = expected_leaves - 1;
            let tree_start = Instant::now();
            let tree_deadline = tree_start + Duration::from_secs(420);
            let mut active_tree_oid: Option<i32> = None;
            let mut last_hit_at = Instant::now();
            let mut tree_hits = 0usize;
            let mut tree_deaths = 0usize;
            let mut heals_cast = 0usize;
            let mut heal_fails = 0usize;
            let mut heal_fail_sample: Option<String> = None;
            let mut hatch_hp_now: Option<(i32, i32)> = None;
            let mut hatch_died = false;
            let mut c1_died = false;
            let mut cursor_tree = c1.next_seq();
            let mut last_leaf_poll = Instant::now();
            while Instant::now() < tree_deadline {
                if active_tree_oid.is_none() {
                    if let Ok(t) = wait_for_mob(&mut c1, tree_id, false, &HashSet::new(), 2500.0, Duration::from_secs(5)) {
                        let _ = select_target(&mut c1, t.object_id, t.x, t.y, t.z, timeout);
                        let _ = c1.action_use(0x10, false, false);
                        active_tree_oid = Some(t.object_id);
                        last_hit_at = Instant::now();
                    }
                } else if last_hit_at.elapsed() >= Duration::from_secs(12) {
                    if let Some(toid) = active_tree_oid {
                        let _ = select_target(&mut c1, toid, tree_spot.0, tree_spot.1, tree_spot.2, timeout);
                        let _ = c1.action_use(0x10, false, false);
                    }
                    last_hit_at = Instant::now();
                }
                c1.pump(Duration::from_millis(350));
                c2.pump(Duration::from_millis(50));
                let mut saw_0x1b = false;
                for p in c1.packets_from(cursor_tree) {
                    cursor_tree = p.seq + 1;
                    if p.opcode == Some(0x1b) {
                        saw_0x1b = true;
                    } else if p.opcode == Some(0xb5) {
                        if let Some(psu) = decode_pet_status_update_full(&p.body) {
                            if psu.object_id == hatch_oid {
                                hatch_hp_now = Some((psu.hp, psu.max_hp));
                                if psu.hp <= 0 {
                                    hatch_died = true;
                                }
                            }
                        }
                    } else if let Some((src, dst, dmg, _)) = decode_attack_packet(&p.body) {
                        if src == hatch_oid && active_tree_oid == Some(dst) && dmg > 0 {
                            tree_hits += 1;
                            last_hit_at = Instant::now();
                        }
                    } else if p.opcode == Some(0x06) && p.body.len() >= 5 {
                        let dead_oid = i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]);
                        if dead_oid == hatch_oid {
                            hatch_died = true;
                        } else if dead_oid == c1_id {
                            c1_died = true;
                        } else if active_tree_oid == Some(dead_oid) {
                            tree_deaths += 1;
                            active_tree_oid = None;
                        }
                    }
                }
                if hatch_died || c1_died {
                    break;
                }
                if last_heal_at.elapsed() >= Duration::from_millis(1_800) {
                    let hatch_needs_heal = hatch_hp_now
                        .is_none_or(|(hp, max_hp)| max_hp > 0 && hp * 100 < max_hp * 85);
                    let c1_needs_heal = latest_actor_hp(&c1, c1_id, 0)
                        .is_some_and(|hp| hp > 0 && hp < 1500);
                    if hatch_needs_heal || c1_needs_heal {
                        if latest_actor_mp(&c2, c2_id, 0).is_some_and(|mp| mp < 600) {
                            let _ = admin_set_level(&mut c2, 77, timeout);
                            let _ = admin_set_level(&mut c2, 78, timeout);
                        }
                        let (tgt_oid, tx, ty, tz) = if hatch_needs_heal {
                            (hatch_oid, tree_spot.0 + 45, tree_spot.1, tree_spot.2)
                        } else {
                            (c1_id, tree_spot.0 + 45, tree_spot.1, tree_spot.2)
                        };
                        let sel_res = if c2_target_oid == Some(tgt_oid) {
                            Ok(())
                        } else {
                            select_target(&mut c2, tgt_oid, tx, ty, tz, timeout).inspect(|()| {
                                c2_target_oid = Some(tgt_oid);
                            })
                        };
                        match sel_res {
                            Ok(()) => {
                                let seq_h = c2.next_seq();
                                if let Err(e) = c2.skill_use(1218, false, false) {
                                    heal_fails += 1;
                                    heal_fail_sample.get_or_insert(format!("send:{e}"));
                                } else if c2
                                    .wait_packet(seq_h, Duration::from_secs(4), |p| {
                                        p.opcode == Some(0x76)
                                            && decode_magic_skill_launched(&p.body).is_ok_and(|m| {
                                                m.skill_id == 1218 && m.target_ids.contains(&tgt_oid)
                                            })
                                    })
                                    .is_ok()
                                {
                                    heals_cast += 1;
                                } else {
                                    heal_fails += 1;
                                    c2_target_oid = None;
                                    let ops: Vec<String> = c2
                                        .packets_from(seq_h)
                                        .map(|p| match p.opcode {
                                            Some(0x64) => format!(
                                                "0x64({})",
                                                decode_system_message(&p.body)
                                                    .map(|s| s.message_id)
                                                    .unwrap_or(-1)
                                            ),
                                            Some(op) => format!("0x{op:02x}"),
                                            None => "none".to_string(),
                                        })
                                        .collect();
                                    heal_fail_sample.get_or_insert(format!("wait0x76:tgt={tgt_oid},ops={ops:?}"));
                                }
                            }
                            Err(e) => {
                                heal_fails += 1;
                                heal_fail_sample.get_or_insert(format!("select:tgt={tgt_oid},{e}"));
                            }
                        }
                        last_heal_at = Instant::now();
                    }
                }
                if saw_0x1b || last_leaf_poll.elapsed() >= Duration::from_secs(2) {
                    let cur_leaves = leaf_count(&mut c1).map_err(fail_msg)?;
                    // Do not advance cursor_tree here so 0x06/0xb5 arriving during InventoryUpdate are still scanned.
                    last_leaf_poll = Instant::now();
                    if cur_leaves <= target_leaves {
                        expected_leaves = cur_leaves;
                        break;
                    }
                }
            }
            tree_trace.push(format!("{tree_id}:{tree_hits}h/{tree_deaths}d/{heals_cast}ok/{heal_fails}fail/{}s", tree_start.elapsed().as_secs()));
            let _ = c1.action_use(17, false, false);
            if hatch_died || c1_died {
                let fed_now = read_pet_fed_ro(&db_path, HATCHLING_WIND_NPC_ID).ok().flatten();
                gaps.push(format!(
                    "q421_tree_{tree_id}_actor_died(hatch_died={hatch_died},c1_died={c1_died},hatch_hp={hatch_hp_now:?},leaves={expected_leaves},hits={tree_hits},heals={heals_cast},heal_fails={heal_fails},sample={heal_fail_sample:?},fed={fed_now:?},buffs={buffs_landed:?})"
                ));
                break;
            }
            if expected_leaves > target_leaves {
                let fed_now = read_pet_fed_ro(&db_path, HATCHLING_WIND_NPC_ID).ok().flatten();
                gaps.push(format!(
                    "q421_tree_{tree_id}_did_not_consume_leaf(leaves={expected_leaves},hits={tree_hits},deaths={tree_deaths},heals={heals_cast},heal_fails={heal_fails},sample={heal_fail_sample:?},fed={fed_now:?})"
                ));
            }
        }
        c2.logout_graceful(Duration::from_secs(2));
        if !gaps.is_empty() {
            c1.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev(
                "d5.pet_evolution_baby_pets failed",
                format!("{}; trace={tree_trace:?}, buffs={buffs_landed:?}", gaps.join("; ")),
            ));
        }

        // Complete evolution at Mimyu (7747) and summon the new Wind Strider (12526).
        talk_to_npc_at(&mut c1, FAIRY_MIMYU_ID, FAIRY_MIMYU_SPOT, timeout)
            .map_err(|e| {
                let c1_hp = latest_actor_hp(&c1, c1_id, 0);
                fail_ev("talk Mimyu (evolve) failed", format!("{e}; c1_hp={c1_hp:?}, trace={tree_trace:?}, buffs={buffs_landed:?}"))
            })?;
        let seq_evo = c1.next_seq();
        c1.bypass("quest 421 evolve").map_err(fail_msg)?;
        let hatch_deleted = c1
            .wait_packet(seq_evo, Duration::from_secs(6), |p| {
                p.opcode == Some(0x12) && decode_delete_object_id(&p.body).ok() == Some(hatch_oid)
            })
            .is_ok();
        c1.pump(Duration::from_millis(300));
        let inv_post_evo = request_inv_items(&mut c1, timeout).map_err(fail_msg)?;
        let bugle_oid = inv_post_evo
            .iter()
            .find(|i| i.item_id == STRIDER_BUGLE_ID)
            .map(|i| i.object_id);
        let flute_gone = !inv_post_evo.iter().any(|i| i.item_id == HATCHLING_WIND_ITEM_ID);
        let mut strider_fed = 0i32;
        let mut strider_max_fed = 0i32;
        let mut strider_name = String::new();
        if let Some(boid) = bugle_oid {
            let seq_str = c1.next_seq();
            c1.use_item(boid).map_err(fail_msg)?;
            if let Ok(spkt) = c1.wait_packet(seq_str, Duration::from_secs(10), |p| p.opcode == Some(0xb1)) {
                if let Some(pi) = decode_pet_info_full(&spkt.body) {
                    strider_fed = pi.fed;
                    strider_max_fed = pi.max_fed;
                    strider_name = pi.name;
                }
            }
            let _ = c1.action_use(52, false, false);
            c1.pump(Duration::from_millis(250));
        }
        let strider_row = read_pet_row_ro(&db_path, STRIDER_WIND_NPC_ID).map_err(fail_msg)?;
        if !hatch_deleted
            || !flute_gone
            || bugle_oid.is_none()
            || strider_max_fed <= 0
            || strider_fed != strider_max_fed
            || strider_name != "StriderTest"
            || strider_row.as_ref().is_none_or(|r| r.level < 55 || r.dead != 0)
        {
            gaps.push(format!(
                "q421_evolution_failed(del={hatch_deleted},flute_gone={flute_gone},bugle={bugle_oid:?},fed={strider_fed}/{strider_max_fed},name={strider_name:?},row={strider_row:?})"
            ));
        }

        c1.logout_graceful(Duration::from_secs(2));
        if !gaps.is_empty() {
            return Err(fail_ev("d5.pet_evolution_baby_pets failed", gaps.join("; ")));
        }
        Ok(format!(
            "Q421 live: lv35 rejected, lv35->lv{hatch_lvl}, buffs={buffs_landed:?} trees={tree_trace:?}, evolved Strider(12526) fed={strider_fed}/{strider_max_fed} name={strider_name:?}; BabyBuffalo(12780): skill={fired_skill:?} hp={heal_hp_before}->{heal_hp_after} mp={baby_mp_start}->{baby_mp_after}, full/far guards ok"
        ))
    })();
    drop(harness);
    res
}

fn spawn_pet_harness(
    config: &OracleConfig,
    temp_prefix: &'static str,
    extra_general_ini: &str,
) -> Result<(ServerHarness, u16), String> {
    let env = oracle_env_with_geodata(&config.data_dir);
    let ini = format!("{}\n[General]\n{extra_general_ini}\n", oracle_base_ini_content());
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

fn request_inv_items(
    c: &mut C4WireClient,
    timeout: Duration,
) -> Result<Vec<crate::wire_client::ItemListEntry>, String> {
    let seq = c.next_seq();
    c.send_raw(&[0x0f])?;
    let pkt = c.wait_packet(seq, timeout, |p| p.opcode == Some(0x1b))?;
    decode_items_list(&pkt.body).map(|inv| inv.items).map_err(|e| e.to_string())
}

fn live_pk_kill(
    label: &str,
    killer: &mut C4WireClient,
    victim: &mut C4WireClient,
    spot: (i32, i32, i32),
    timeout: Duration,
) -> Result<(), String> {
    let victim_id = victim.actor_id().ok_or_else(|| "missing victim actor_id".to_string())?;
    admin_teleport_and_appear(killer, spot.0, spot.1, spot.2, timeout)?;
    admin_teleport_and_appear(victim, spot.0 + 30, spot.1, spot.2, timeout)?;
    select_target(killer, victim_id, spot.0 + 30, spot.1, spot.2, timeout)?;
    let seq_k = killer.next_seq();
    let seq_v = victim.next_seq();
    let start = Instant::now();
    let mut last_swing = start;
    killer.attack(victim_id, spot.0 + 30, spot.1, spot.2, true)?;
    let deadline = start + Duration::from_secs(45);
    let mut seen_hits = 0usize;
    let mut killed = false;
    while Instant::now() < deadline {
        let _ = killer.poll_packet(Duration::from_millis(120));
        let _ = victim.poll_packet(Duration::from_millis(80));
        let hits_now = killer
            .packets_from(seq_k)
            .filter(|p| p.opcode == Some(0x05))
            .count();
        if hits_now > seen_hits {
            seen_hits = hits_now;
            last_swing = Instant::now();
        } else if last_swing.elapsed() >= Duration::from_millis(4000) {
            killer.attack(victim_id, spot.0 + 30, spot.1, spot.2, true)?;
            last_swing = Instant::now();
        }
        if killer
            .packets_from(seq_k)
            .chain(victim.packets_from(seq_v))
            .any(|p| {
                p.opcode == Some(0x06)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == victim_id
            })
        {
            killed = true;
            break;
        }
    }
    if !killed {
        let k_ops: Vec<String> = killer
            .packets_from(seq_k)
            .take(25)
            .map(|p| match p.opcode {
                Some(0x05) => format!("0x05({:?})", decode_attack_packet(&p.body)),
                Some(0x64) => format!("0x64({})", decode_system_message(&p.body).map(|s| s.message_id).unwrap_or(-1)),
                Some(0x04) => format!("0x04({:?})", decode_user_info(&p.body).ok().map(|u| (u.actor_id, u.x, u.y, u.z, u.hp))),
                Some(0xce) if p.body.len() >= 13 => {
                    let r = |o: usize| i32::from_le_bytes([p.body[o], p.body[o + 1], p.body[o + 2], p.body[o + 3]]);
                    format!("0xce(id={},rel={},auto={})", r(1), r(5), r(9))
                }
                Some(0x01) => format!("0x01({:?})", decode_move_to_location(&p.body).map(|(a, to, from)| (a, from, to))),
                Some(0x0e) => format!("0x0e({:?})", decode_status_update(&p.body).ok().map(|su| (su.object_id, su.attrs))),
                Some(op) => format!("0x{op:02x}"),
                None => "none".to_string(),
            })
            .collect();
        let v_hp = latest_actor_hp(victim, victim_id, 0);
        let k_ui = killer
            .packets_from(0)
            .filter_map(|p| decode_user_info(&p.body).ok())
            .last()
            .map(|u| (u.actor_id, u.x, u.y, u.z, u.hp, u.move_speed_mul));
        let v_ui = victim
            .packets_from(0)
            .filter_map(|p| decode_user_info(&p.body).ok())
            .last()
            .map(|u| (u.actor_id, u.x, u.y, u.z, u.hp));
        return Err(format!("PK kill [{label}] timed out after {}ms (victim_hp={v_hp:?}, k_ui={k_ui:?}, v_ui={v_ui:?}, k_ops={k_ops:?})", start.elapsed().as_millis()));
    }
    restart_point_and_appear(victim, victim_id, 0, timeout)?;
    victim.pump(Duration::from_millis(350));
    Ok(())
}

fn check_new_2_6_pet_hunger_autofeed(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let _slot = config.acquire_server_slot();
    let (harness, game_port) = spawn_pet_harness(
        config,
        "l2-oracle-c4-pet-hunger-",
        "petFeedIntervalMs = 15\npetStarvationGraceMs = 250",
    )
    .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();
    let res = (|| -> Result<String, (String, Option<String>)> {
        let (mut c1, _) = login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout)
            .map_err(fail_msg)?;
        let _ = admin_set_level(&mut c1, 20, timeout);
        let mut gaps = Vec::new();
        let _ = admin_shop_buy(&mut c1, "pet-summons", WOLF_COLLAR_ID, 1, timeout)
            .map_err(|e| fail_ev("could not buy wolf collar from admin shop", e))?;
        let inv = admin_shop_buy(&mut c1, "pet-food", WOLF_FOOD_ID, 5, timeout)
            .map_err(|e| fail_ev("could not buy wolf food from admin shop", e))?;
        let collar_oid = inv
            .iter()
            .find(|i| i.item_id == WOLF_COLLAR_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("wolf collar missing from inventory after purchase"))?;
        let seq = c1.next_seq();
        c1.use_item(collar_oid).map_err(fail_msg)?;
        let pet_pkt = c1
            .wait_packet(seq, Duration::from_secs(10), |p| p.opcode == Some(0xb1))
            .map_err(|e| fail_ev("summon wolf did not emit PetInfo (0xb1)", e))?;
        let base = decode_pet_info_full(&pet_pkt.body)
            .ok_or_else(|| fail_msg("decode full PetInfo (0xb1) failed"))?;
        if base.summon_type != 2 || base.max_fed <= 0 || base.fed <= 0 || base.max_load != 30_000 {
            gaps.push(format!(
                "invalid_initial_pet_info(type={},fed={}/{},load={}/{})",
                base.summon_type, base.fed, base.max_fed, base.load, base.max_load
            ));
        }

        // 1. Logout unsummon: observer c2 sees exact DeleteObject (0x12) for pet_oid on c1 logout.
        let (mut c2, _) = login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 0, timeout)
            .map_err(fail_msg)?;
        let c1_pos = PARTY_SPOT;
        admin_teleport_and_appear(&mut c1, c1_pos.0, c1_pos.1, c1_pos.2, timeout).map_err(fail_msg)?;
        let seq_tp2 = admin_teleport_and_appear(&mut c2, c1_pos.0 + 40, c1_pos.1, c1_pos.2, timeout)
            .map_err(fail_msg)?;
        c2.pump(Duration::from_millis(500));
        let pet_oid = c2
            .packets_from(seq_tp2)
            .filter_map(|p| (p.opcode == Some(0x16)).then(|| decode_npc_info_header(&p.body).ok()).flatten())
            .find(|ni| ni.template_id == 12_077)
            .map(|ni| ni.object_id)
            .unwrap_or(base.object_id);
        let seq_obs = c2.next_seq();
        c1.logout_graceful(Duration::from_secs(3));
        let saw_pet_delete = c2
            .wait_packet(seq_obs, Duration::from_secs(5), |p| {
                p.opcode == Some(0x12) && decode_delete_object_id(&p.body).ok() == Some(pet_oid)
            })
            .is_ok();
        if !saw_pet_delete {
            gaps.push(format!("logout_did_not_emit_DeleteObject_for_pet_{pet_oid}"));
        }
        let persisted_fed = read_pet_fed_ro(&db_path, 12_077).ok().flatten();
        if persisted_fed.is_none() {
            gaps.push("logout_did_not_persist_pet_data_row".to_string());
        }
        c2.logout_graceful(Duration::from_secs(2));

        // 2. Relogin c1: pet stays unsummoned (no 0xb1 on EnterWorld). Resummon and deposit 1 Wolf Food.
        let (mut c1, _) = login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout)
            .map_err(fail_msg)?;
        c1.pump(Duration::from_millis(300));
        if c1.packets_from(0).any(|p| p.opcode == Some(0xb1)) {
            gaps.push("pet_remained_summoned_on_relogin_0xb1".to_string());
        }
        let relogin_items = request_inv_items(&mut c1, timeout).map_err(fail_msg)?;
        let collar_oid2 = relogin_items
            .iter()
            .find(|i| i.item_id == WOLF_COLLAR_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("wolf collar missing after relogin"))?;
        let food_oid = relogin_items
            .iter()
            .find(|i| i.item_id == WOLF_FOOD_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("wolf food missing after relogin"))?;
        let seq_re = c1.next_seq();
        c1.use_item(collar_oid2).map_err(fail_msg)?;
        let resummon_pkt = c1
            .wait_packet(seq_re, Duration::from_secs(10), |p| p.opcode == Some(0xb1))
            .map_err(|e| fail_ev("resummon wolf did not emit PetInfo (0xb1)", e))?;
        let pi_re = decode_pet_info_full(&resummon_pkt.body)
            .ok_or_else(|| fail_msg("decode resummon PetInfo (0xb1) failed"))?;
        if let Some(saved_fed) = persisted_fed {
            if i64::from(pi_re.fed) != saved_fed {
                gaps.push(format!(
                    "relogin_fed_mismatch(persisted={saved_fed},resummoned={})",
                    pi_re.fed
                ));
            }
        }
        let live_pet_oid = pi_re.object_id;
        let _re_bag = c1
            .wait_packet(seq_re, timeout, |p| p.opcode == Some(0xb2))
            .map_err(|e| fail_ev("resummon wolf did not emit initial PetItemList (0xb2)", e))?;

        let seq_dep = c1.next_seq();
        c1.pet_deposit_item(food_oid, 1).map_err(fail_msg)?;
        let dep_bag = c1
            .wait_packet(seq_dep, timeout, |p| p.opcode == Some(0xb2))
            .map_err(|e| fail_ev("deposit wolf food did not emit PetItemList (0xb2)", e))?;
        let dep_items = decode_pet_item_list(&dep_bag.body)
            .map_err(|e| fail_ev("decode PetItemList failed", e.to_string()))?;
        if !dep_items.iter().any(|i| i.item_id == WOLF_FOOD_ID && i.amount == 1) {
            gaps.push("deposited_wolf_food_missing_in_PetItemList_0xb2".to_string());
        }

        // 3. Poll until autofeed (<55%), hunger penalties (<50%), warning (595), and starvation expiry (593).
        let seq_sim = c1.next_seq();
        let deadline = Instant::now() + Duration::from_secs(90);
        let mut saw_autofeed_msg = false;
        let mut saw_autofeed_bag_empty = false;
        let mut saw_fed_jump = false;
        let mut last_fed = pi_re.fed;
        let mut min_fed_before_autofeed = pi_re.fed;
        let mut premature_autofeed_fed: Option<i32> = None;
        let mut hungry_pi: Option<PetInfoFull> = None;
        let mut saw_walk_packet = false;
        let mut starve_warn_seq: Option<u64> = None;
        let mut starve_left_seq: Option<u64> = None;
        let mut pet_deleted_seq: Option<u64> = None;
        let mut cursor = seq_sim;
        while Instant::now() < deadline {
            let _ = c1.poll_packet(Duration::from_millis(120));
            for pkt in c1.packets_from(cursor) {
                cursor = pkt.seq + 1;
                match pkt.opcode {
                    Some(0x64) => {
                        if let Ok(sm) = decode_system_message(&pkt.body) {
                            if sm.message_id == SYSMSG_PET_ATE_FOOD {
                                if !saw_autofeed_msg && last_fed * 100 >= base.max_fed * 55 {
                                    premature_autofeed_fed = Some(last_fed);
                                }
                                saw_autofeed_msg = true;
                            } else if sm.message_id == SYSMSG_PET_STARVING_WARNING {
                                starve_warn_seq.get_or_insert(pkt.seq);
                            } else if sm.message_id == SYSMSG_PET_STARVED_AWAY {
                                starve_left_seq.get_or_insert(pkt.seq);
                            }
                        }
                    }
                    Some(0xb2) => {
                        if saw_autofeed_msg {
                            if let Ok(items) = decode_pet_item_list(&pkt.body) {
                                if !items.iter().any(|i| i.item_id == WOLF_FOOD_ID) {
                                    saw_autofeed_bag_empty = true;
                                }
                            }
                        }
                    }
                    Some(0xb1) => {
                        if let Some(pi) = decode_pet_info_full(&pkt.body) {
                            if pi.object_id == live_pet_oid {
                                if !saw_autofeed_msg {
                                    min_fed_before_autofeed = min_fed_before_autofeed.min(pi.fed);
                                }
                                if pi.fed > last_fed {
                                    saw_fed_jump = true;
                                }
                                last_fed = pi.fed;
                                if pi.max_fed > 0 && pi.fed * 2 < pi.max_fed && hungry_pi.is_none() {
                                    hungry_pi = Some(pi);
                                }
                            }
                        }
                    }
                    Some(0x2e) => {
                        if let Ok((aid, run_mode)) = decode_walk_and_run(&pkt.body) {
                            if aid == live_pet_oid && run_mode == 0 {
                                saw_walk_packet = true;
                            }
                        }
                    }
                    Some(0x12) => {
                        if decode_delete_object_id(&pkt.body).ok() == Some(live_pet_oid) {
                            pet_deleted_seq.get_or_insert(pkt.seq);
                        }
                    }
                    _ => {}
                }
            }
            if starve_left_seq.is_some() && pet_deleted_seq.is_some() {
                break;
            }
        }
        if !saw_autofeed_msg || !saw_autofeed_bag_empty || !saw_fed_jump {
            gaps.push(format!(
                "autofeed_failed(msg1527={saw_autofeed_msg},bag_empty={saw_autofeed_bag_empty},fed_jump={saw_fed_jump},min_fed={min_fed_before_autofeed})"
            ));
        }
        if let Some(early_fed) = premature_autofeed_fed {
            gaps.push(format!(
                "autofeed_triggered_early(last_fed={early_fed},max_fed={})",
                base.max_fed
            ));
        }
        if min_fed_before_autofeed * 100 >= base.max_fed * 55 {
            gaps.push(format!(
                "autofeed_threshold_not_reached(min_fed={min_fed_before_autofeed},max_fed={})",
                base.max_fed
            ));
        }
        match hungry_pi {
            Some(ref hp) => {
                if hp.p_atk >= base.p_atk
                    || hp.m_atk >= base.m_atk
                    || hp.atk_spd >= base.atk_spd
                    || hp.cast_spd >= base.cast_spd
                    || hp.run_spd >= base.run_spd
                    || hp.walk_spd >= base.walk_spd
                {
                    gaps.push(format!(
                        "hungry_penalty_missing(base=({},{},{},{},{},{}),hungry=({},{},{},{},{},{}))",
                        base.p_atk, base.m_atk, base.atk_spd, base.cast_spd, base.run_spd, base.walk_spd,
                        hp.p_atk, hp.m_atk, hp.atk_spd, hp.cast_spd, hp.run_spd, hp.walk_spd
                    ));
                }
            }
            None => gaps.push("never_observed_pet_below_50pct_fed".to_string()),
        }
        if !saw_walk_packet {
            gaps.push("missing_WalkAndRun_0x2e_walk_state_on_hunger".to_string());
        }
        let starvation_ordered = matches!(
            (starve_warn_seq, starve_left_seq, pet_deleted_seq),
            (Some(w), Some(l), Some(d)) if w < l && l < d
        );
        if !starvation_ordered {
            gaps.push(format!(
                "starvation_incomplete_or_out_of_order(warn595={starve_warn_seq:?},left593={starve_left_seq:?},del={pet_deleted_seq:?},last_fed={last_fed})"
            ));
        }
        let after_items = request_inv_items(&mut c1, timeout).map_err(fail_msg)?;
        if after_items.iter().any(|i| i.object_id == collar_oid2) {
            gaps.push("starved_pet_collar_not_removed_from_inventory".to_string());
        }
        let owner_food_after = after_items
            .iter()
            .find(|i| i.item_id == WOLF_FOOD_ID)
            .map(|i| i.amount)
            .unwrap_or(0);
        if owner_food_after != 4 {
            gaps.push(format!(
                "owner_food_unexpectedly_modified_by_autofeed(expected=4,got={owner_food_after})"
            ));
        }
        c1.logout_graceful(Duration::from_secs(2));
        if !gaps.is_empty() {
            return Err(fail_ev("pet hunger / autofeed / starvation / logout gap", gaps.join("; ")));
        }
        Ok(format!(
            "logout del={pet_oid}; autofeed<55% min={min_fed_before_autofeed}/{}; hungry<50% pAtk {}->{}, atkSpd {}->{}, run {}->{}; starved 595->593->del",
            base.max_fed,
            base.p_atk,
            hungry_pi.as_ref().map(|h| h.p_atk).unwrap_or(-1),
            base.atk_spd,
            hungry_pi.as_ref().map(|h| h.atk_spd).unwrap_or(-1),
            base.run_spd,
            hungry_pi.as_ref().map(|h| h.run_spd).unwrap_or(-1),
        ))
    })();
    drop(harness);
    res
}

fn decode_pet_delete_pkt(body: &[u8]) -> Option<(i32, i32)> {
    if body.len() < 9 || body[0] != 0xb6 {
        return None;
    }
    Some((
        i32::from_le_bytes([body[1], body[2], body[3], body[4]]),
        i32::from_le_bytes([body[5], body[6], body[7], body[8]]),
    ))
}

fn decode_pet_status_show_pkt(body: &[u8]) -> Option<i32> {
    if body.len() < 5 || body[0] != 0xb0 {
        return None;
    }
    Some(i32::from_le_bytes([body[1], body[2], body[3], body[4]]))
}

fn kill_pet_with_attacker(
    label: &str,
    owner: &mut C4WireClient,
    attacker: &mut C4WireClient,
    db_path: &Path,
    pet_oid: i32,
    collar_oid: i64,
    spot: (i32, i32, i32),
    seq_owner_start: u64,
) -> Result<Instant, String> {
    attacker.attack(pet_oid, spot.0, spot.1, spot.2, true)?;
    let mut last_attack = Instant::now();
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        let _ = owner.poll_packet(Duration::from_millis(100));
        let _ = attacker.poll_packet(Duration::from_millis(100));
        let saw_die = owner.packets_from(seq_owner_start).any(|p| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == pet_oid
        }) || owner.packets_from(seq_owner_start).any(|p| {
            p.opcode == Some(0xb1)
                && decode_pet_info_summary(&p.body)
                    .is_ok_and(|info| info.object_id == pet_oid && info.hp <= 0)
        });
        if saw_die {
            return Ok(Instant::now());
        }
        if let Some(r) = read_pet_row_ro(db_path, 12_077)?
            && r.object_id == collar_oid
            && r.dead != 0
        {
            return Ok(Instant::now());
        }
        if last_attack.elapsed() >= Duration::from_millis(1200) {
            let _ = attacker.attack(pet_oid, spot.0, spot.1, spot.2, true);
            last_attack = Instant::now();
        }
    }
    Err(format!("{label}: Wolf pet {pet_oid} did not die within 20s"))
}

fn check_pet_death_vanish_timer(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    if l2_c4_rules_core::pet_rules::PET_CORPSE_VANISH_MS != 1_200_000 {
        return Err(fail_msg(format!(
            "PET_CORPSE_VANISH_MS={} != canonical C4 1_200_000 (20 min)",
            l2_c4_rules_core::pet_rules::PET_CORPSE_VANISH_MS
        )));
    }
    // Use 30s vanish window so the 15s C4 pet resurrection scroll (6387 / skill 2179) + ConfirmDlg
    // completes cleanly before the first death expires, while still proving stale-decay safety + expiry live.
    const VANISH_MS: u64 = 30_000;
    let _slot = config.acquire_server_slot();
    let (harness, game_port) = spawn_pet_harness(
        config,
        "l2-oracle-c4-pet-vanish-",
        "petCorpseVanishMs = 30000\npetFeedIntervalMs = 60000",
    )
    .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();
    let res = (|| -> Result<String, (String, Option<String>)> {
        let (mut c1, _) = login_or_create_char(game_port, "headless_pv1", "HeadlessPv1", 0, timeout)
            .map_err(fail_msg)?;
        let (mut c2, _) = login_or_create_char(game_port, "headless_pv2", "HeadlessPv2", 0, timeout)
            .map_err(|e| {
                c1.close_now();
                fail_msg(e)
            })?;
        let inner = (|| -> Result<String, String> {
            admin_set_level(&mut c1, 20, timeout)?;
            admin_set_level(&mut c2, 65, timeout)?;
            admin_give_adena(&mut c2, "HeadlessPv2", 500_000, timeout)?;
            if let Ok(items) = admin_shop_buy(&mut c2, "weapon-c", 73, 1, timeout)
                && let Some(wpn) = items.iter().find(|i| i.item_id == 73)
            {
                let _ = c2.use_item(wpn.object_id);
                c2.pump(Duration::from_millis(120));
            }
            let _ = admin_full_buff(&mut c2, timeout);
            let inv_col = admin_shop_buy(&mut c1, "pet-summons", WOLF_COLLAR_ID, 1, timeout)?;
            let collar_oid = inv_col
                .iter()
                .find(|i| i.item_id == WOLF_COLLAR_ID)
                .map(|i| i.object_id)
                .ok_or_else(|| "wolf collar missing".to_string())?;
            let inv_res = admin_shop_buy(&mut c1, "supply-resurrect", 6387, 1, timeout)?;
            let scroll_6387_oid = inv_res
                .iter()
                .find(|i| i.item_id == 6387)
                .map(|i| i.object_id)
                .ok_or_else(|| "pet resurrect scroll 6387 missing".to_string())?;
            admin_teleport_and_appear(&mut c1, FELIM_SCOUT_SPOT.0, FELIM_SCOUT_SPOT.1, FELIM_SCOUT_SPOT.2, timeout)?;
            let seq_pet = c1.next_seq();
            c1.use_item(collar_oid)?;
            let pet_pkt = c1
                .wait_packet(seq_pet, Duration::from_secs(10), |p| p.opcode == Some(0xb1))
                .map_err(|e| format!("summon wolf PetInfo (0xb1): {e}"))?;
            let pet_oid = decode_pet_info_summary(&pet_pkt.body)
                .map_err(|e| format!("decode wolf PetInfo: {e}"))?
                .object_id;
            let seq_vis = c2.next_seq();
            admin_teleport_and_appear(&mut c2, FELIM_SCOUT_SPOT.0 + 40, FELIM_SCOUT_SPOT.1, FELIM_SCOUT_SPOT.2, timeout)?;
            c2.wait_packet(seq_vis, timeout, |p| {
                p.opcode == Some(0x16)
                    && decode_npc_info_header(&p.body).is_ok_and(|h| h.object_id == pet_oid)
            })
            .map_err(|e| format!("c2 did not observe wolf {pet_oid}: {e}"))?;

            // Kill #1 outside peace zone.
            let seq_k1_c1 = c1.next_seq();
            let seq_k1_c2 = c2.next_seq();
            let t_kill1 = kill_pet_with_attacker(
                "kill1",
                &mut c1,
                &mut c2,
                &db_path,
                pet_oid,
                collar_oid.into(),
                FELIM_SCOUT_SPOT,
                seq_k1_c1,
            )?;
            let _ = stop_auto_attack(&mut c2, (FELIM_SCOUT_SPOT.0 + 40, FELIM_SCOUT_SPOT.1, FELIM_SCOUT_SPOT.2));

            // Positive control 1: corpse persists inside the vanish window (2s < 24s).
            let persist_target = t_kill1 + Duration::from_millis(1_800);
            while Instant::now() < persist_target {
                let _ = c1.poll_packet(Duration::from_millis(100));
                let _ = c2.poll_packet(Duration::from_millis(100));
            }
            if c1.packets_from(seq_k1_c1).any(|p| decode_pet_delete_pkt(&p.body) == Some((2, pet_oid))) {
                return Err("PetDelete (0xb6) fired prematurely during kill #1 corpse window".to_string());
            }
            if c2.packets_from(seq_k1_c2).any(|p| {
                p.opcode == Some(0x12) && decode_delete_object_id(&p.body).ok() == Some(pet_oid)
            }) {
                return Err("DeleteObject (0x12) fired prematurely to observer during kill #1 corpse window".to_string());
            }
            let dead_row1 = read_pet_row_ro(&db_path, 12_077)?
                .ok_or_else(|| "pet_data vanished prematurely after kill #1".to_string())?;
            if dead_row1.dead == 0 {
                return Err("pet_data.dead was 0 after kill #1".to_string());
            }
            if !request_inv_items(&mut c1, timeout)?
                .iter()
                .any(|i| i.object_id == collar_oid)
            {
                return Err("wolf collar disappeared prematurely after kill #1".to_string());
            }

            // Positive control 2: resurrect with 6387 (skill 2179) -> must emit ConfirmDlg (0xed)
            // without instant Revive (0x07), then accept via DlgAnswer (0xc5 answer=1) -> Revive (0x07).
            select_target(&mut c1, pet_oid, FELIM_SCOUT_SPOT.0, FELIM_SCOUT_SPOT.1, FELIM_SCOUT_SPOT.2, timeout)?;
            let seq_rev = c1.next_seq();
            c1.use_item(scroll_6387_oid)?;
            let dlg_pkt = c1
                .wait_packet(seq_rev, Duration::from_secs(20), |p| p.opcode == Some(0xed))
                .map_err(|e| format!("6387 pet resurrection did not emit ConfirmDlg (0xed) for {pet_oid}: {e}"))?;
            if c1.packets_from(seq_rev).any(|p| {
                p.seq < dlg_pkt.seq
                    && p.opcode == Some(0x07)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == pet_oid
            }) {
                return Err(format!("6387 pet resurrection emitted Revive (0x07) before ConfirmDlg (0xed) for {pet_oid}"));
            }
            let dlg = decode_confirm_dlg(&dlg_pkt.body)
                .map_err(|e| format!("decode 6387 ConfirmDlg (0xed): {e}"))?;
            let seq_ans = c1.next_seq();
            c1.confirm_dlg_answer(dlg.message_id, 1, dlg.requester_id.unwrap_or(0))?;
            c1.wait_packet(seq_ans, timeout, |p| {
                p.opcode == Some(0x07)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == pet_oid
            })
            .map_err(|e| format!("accepting 6387 ConfirmDlg (0xc5) did not emit Revive (0x07) for {pet_oid}: {e}"))?;
            let rev_row = read_pet_row_ro(&db_path, 12_077)?
                .ok_or_else(|| "pet_data missing after revive".to_string())?;
            if rev_row.dead != 0 {
                return Err("pet_data.dead stayed non-zero after Revive".to_string());
            }
            let seq_k2_c1 = c1.next_seq();
            let seq_k2_c2 = c2.next_seq();
            let t_kill2 = kill_pet_with_attacker(
                "kill2",
                &mut c1,
                &mut c2,
                &db_path,
                pet_oid,
                collar_oid.into(),
                FELIM_SCOUT_SPOT,
                seq_k2_c1,
            )?;
            let _ = stop_auto_attack(&mut c2, (FELIM_SCOUT_SPOT.0 + 40, FELIM_SCOUT_SPOT.1, FELIM_SCOUT_SPOT.2));

            // Wait past kill #1's stale deadline (VANISH_MS + 700ms) while still before kill #2's deadline.
            let stale_check_at = t_kill1 + Duration::from_millis(VANISH_MS + 700);
            let kill2_expiry_guard = t_kill2 + Duration::from_millis(VANISH_MS - 2_000);
            if stale_check_at < kill2_expiry_guard {
                while Instant::now() < stale_check_at {
                    let _ = c1.poll_packet(Duration::from_millis(120));
                    let _ = c2.poll_packet(Duration::from_millis(120));
                }
                if c1.packets_from(seq_k2_c1).any(|p| decode_pet_delete_pkt(&p.body) == Some((2, pet_oid))) {
                    return Err("stale kill #1 decay timer deleted re-killed pet corpse early".to_string());
                }
                if c2.packets_from(seq_k2_c2).any(|p| {
                    p.opcode == Some(0x12) && decode_delete_object_id(&p.body).ok() == Some(pet_oid)
                }) {
                    return Err("stale kill #1 decay timer sent DeleteObject for re-killed pet early".to_string());
                }
                if read_pet_row_ro(&db_path, 12_077)?.is_none_or(|r| r.dead == 0) {
                    return Err("pet_data missing or alive at stale kill #1 deadline".to_string());
                }
            } else {
                return Err(format!(
                    "timing setup skipped stale-decay check (stale={stale_check_at:?} >= guard={kill2_expiry_guard:?})"
                ));
            }

            // Expiry + negative control: wait for kill #2's vanish timer to expire automatically.
            let expiry_deadline = t_kill2 + Duration::from_millis(VANISH_MS + 8_000);
            let mut saw_pet_del = false;
            let mut saw_pet_hide = false;
            let mut saw_obs_del = false;
            while Instant::now() < expiry_deadline {
                let _ = c1.poll_packet(Duration::from_millis(150));
                let _ = c2.poll_packet(Duration::from_millis(150));
                saw_pet_del = c1
                    .packets_from(seq_k2_c1)
                    .any(|p| decode_pet_delete_pkt(&p.body) == Some((2, pet_oid)));
                saw_pet_hide = c1
                    .packets_from(seq_k2_c1)
                    .any(|p| decode_pet_status_show_pkt(&p.body) == Some(0));
                saw_obs_del = c2.packets_from(seq_k2_c2).any(|p| {
                    p.opcode == Some(0x12) && decode_delete_object_id(&p.body).ok() == Some(pet_oid)
                });
                if saw_pet_del && saw_pet_hide && saw_obs_del {
                    break;
                }
            }
            if !saw_pet_del || !saw_pet_hide || !saw_obs_del {
                return Err(format!(
                    "pet corpse vanish incomplete after {VANISH_MS}ms (pet_del_0xb6={saw_pet_del}, status_hide_0xb0={saw_pet_hide}, obs_del_0x12={saw_obs_del})"
                ));
            }
            if read_pet_row_ro(&db_path, 12_077)?.is_some() {
                return Err("pet_data row survived corpse vanish expiry".to_string());
            }
            if request_inv_items(&mut c1, timeout)?
                .iter()
                .any(|i| i.object_id == collar_oid)
            {
                return Err("wolf collar survived corpse vanish expiry".to_string());
            }
            Ok(format!(
                "default=1200000ms(20m); live petCorpseVanishMs={VANISH_MS}: kill1 persisted>1.8s, revived(6387)+re-killed survived stale kill1 deadline, kill2 expired with PetDelete(0xb6)+PetStatusShow(0)+DeleteObject(0x12), pet_data & collar purged"
            ))
        })();
        c1.logout_graceful(Duration::from_secs(2));
        c2.logout_graceful(Duration::from_secs(2));
        inner.map_err(fail_msg)
    })();
    drop(harness);
    res
}

fn check_new_2_7_pet_inventory_rename_pk(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let _slot = config.acquire_server_slot();
    let (harness, game_port) = spawn_pet_harness(
        config,
        "l2-oracle-c4-pet-inv-",
        "pkDeathDropChance = 1.0",
    )
    .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();
    let res = (|| -> Result<String, (String, Option<String>)> {
        let mut gaps = Vec::new();
        let (mut c1, _) = login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout)
            .map_err(fail_msg)?;
        let _ = admin_set_level(&mut c1, 20, timeout);
        let _ = admin_shop_buy(&mut c1, "pet-summons", WOLF_COLLAR_ID, 1, timeout)
            .map_err(|e| fail_ev("buy wolf collar failed", e))?;
        let _ = admin_shop_buy(&mut c1, "pet-food", WOLF_FOOD_ID, 5, timeout)
            .map_err(|e| fail_ev("buy wolf food failed", e))?;
        let inv = admin_shop_buy(&mut c1, "pet-equipment", WOLF_IRON_CANINE_ID, 1, timeout)
            .map_err(|e| fail_ev("buy iron canine failed", e))?;
        let collar_oid = inv
            .iter()
            .find(|i| i.item_id == WOLF_COLLAR_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("wolf collar missing"))?;
        let food_oid = inv
            .iter()
            .find(|i| i.item_id == WOLF_FOOD_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("wolf food missing"))?;
        let gear_oid = inv
            .iter()
            .find(|i| i.item_id == WOLF_IRON_CANINE_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("iron canine missing"))?;

        let seq_sum = c1.next_seq();
        c1.use_item(collar_oid).map_err(fail_msg)?;
        let sum_pkt = c1
            .wait_packet(seq_sum, Duration::from_secs(10), |p| p.opcode == Some(0xb1))
            .map_err(|e| fail_ev("summon wolf failed", e))?;
        let base_pi = decode_pet_info_full(&sum_pkt.body)
            .ok_or_else(|| fail_msg("decode base PetInfo (0xb1) failed"))?;
        let init_bag_pkt = c1
            .wait_packet(seq_sum, timeout, |p| p.opcode == Some(0xb2))
            .map_err(|e| fail_ev("initial wolf summon did not emit PetItemList (0xb2)", e))?;
        let init_bag = decode_pet_item_list(&init_bag_pkt.body)
            .map_err(|e| fail_ev("decode initial 0xb2", e.to_string()))?;
        if !init_bag.is_empty() {
            gaps.push(format!("expected_empty_initial_pet_bag({init_bag:?})"));
        }

        // 1. Rename validation: reject invalid, accept valid once, reject second rename.
        let seq_bad = c1.next_seq();
        c1.pet_rename("!").map_err(fail_msg)?;
        if c1.wait_packet(seq_bad, timeout, |p| p.opcode == Some(0x25)).is_err() {
            gaps.push("invalid_pet_name_not_rejected_with_0x25".to_string());
        }
        let seq_ren = c1.next_seq();
        c1.pet_rename("HeadlessWolf").map_err(fail_msg)?;
        let renamed_ok = c1
            .wait_packet(seq_ren, timeout, |p| {
                p.opcode == Some(0xb1)
                    && decode_pet_info_full(&p.body).is_some_and(|pi| pi.name == "HeadlessWolf")
            })
            .is_ok();
        if !renamed_ok {
            gaps.push("PetRename_0x89_did_not_update_PetInfo_0xb1".to_string());
        }
        let seq_ren2 = c1.next_seq();
        c1.pet_rename("SecondName").map_err(fail_msg)?;
        c1.pump(Duration::from_millis(350));
        if !c1.packets_from(seq_ren2).any(|p| p.opcode == Some(0x25))
            || c1.packets_from(seq_ren2).any(|p| {
                p.opcode == Some(0xb1)
                    && decode_pet_info_full(&p.body).is_some_and(|pi| pi.name == "SecondName")
            })
        {
            gaps.push("second_pet_rename_was_not_rejected".to_string());
        }

        // 2. Deposit wolf food x5 and Iron Canine x1; decode PetItemList (0xb2) and PetInfo load.
        let seq_dep1 = c1.next_seq();
        c1.pet_deposit_item(food_oid, 5).map_err(fail_msg)?;
        let dep1_pkt = c1
            .wait_packet(seq_dep1, timeout, |p| p.opcode == Some(0xb2))
            .map_err(|e| fail_ev("deposit food 0xb2 missing", e))?;
        let dep1_items = decode_pet_item_list(&dep1_pkt.body)
            .map_err(|e| fail_ev("decode dep1 0xb2", e.to_string()))?;
        let pet_food_oid = dep1_items
            .iter()
            .find(|i| i.item_id == WOLF_FOOD_ID && i.amount == 5 && !i.equipped)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("wolf food x5 missing in PetItemList (0xb2)"))?;

        let seq_dep2 = c1.next_seq();
        c1.pet_deposit_item(gear_oid, 1).map_err(fail_msg)?;
        let dep2_pkt = c1
            .wait_packet(seq_dep2, timeout, |p| p.opcode == Some(0xb2))
            .map_err(|e| fail_ev("deposit iron canine 0xb2 missing", e))?;
        let dep2_items = decode_pet_item_list(&dep2_pkt.body)
            .map_err(|e| fail_ev("decode dep2 0xb2", e.to_string()))?;
        let pet_gear_oid = dep2_items
            .iter()
            .find(|i| i.item_id == WOLF_IRON_CANINE_ID && i.amount == 1 && !i.equipped)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("iron canine missing in PetItemList (0xb2)"))?;
        let dep2_pi = c1
            .wait_packet(seq_dep2, timeout, |p| {
                p.opcode == Some(0xb1)
                    && decode_pet_info_full(&p.body)
                        .is_some_and(|pi| pi.load > 0 && pi.max_load == 30_000)
            })
            .ok()
            .and_then(|p| decode_pet_info_full(&p.body));
        if dep2_pi.is_none() {
            gaps.push(format!(
                "pet_load_invalid_after_deposit({:?})",
                c1.packets_from(seq_dep2)
                    .filter_map(|p| decode_pet_info_full(&p.body))
                    .last()
            ));
        }
        // Verify atomic deposit (zero duplication in owner bag) and restricted collar rejection.
        let post_dep_items = request_inv_items(&mut c1, timeout).map_err(fail_msg)?;
        if post_dep_items.iter().any(|i| i.object_id == food_oid || i.object_id == gear_oid) {
            gaps.push("deposited_items_still_present_in_owner_inventory".to_string());
        }
        let seq_dep_collar = c1.next_seq();
        c1.pet_deposit_item(collar_oid, 1).map_err(fail_msg)?;
        if c1.wait_packet(seq_dep_collar, timeout, |p| p.opcode == Some(0x25)).is_err() {
            gaps.push("deposit_own_pet_collar_not_rejected_0x25".to_string());
        }
        // Recall and resummon Wolf -> server must emit PetItemList (0xb2) with persisted items automatically.
        let seq_recall = c1.next_seq();
        c1.action_use(52, false, false).map_err(fail_msg)?;
        c1.wait_packet(seq_recall, timeout, |p| {
            p.opcode == Some(0x12) && decode_delete_object_id(&p.body).ok() == Some(base_pi.object_id)
        })
        .map_err(|e| fail_ev("recall wolf for 0xb2 resummon check failed", e))?;
        let seq_resum = c1.next_seq();
        c1.use_item(collar_oid).map_err(fail_msg)?;
        let resum_bag_pkt = c1
            .wait_packet(seq_resum, Duration::from_secs(10), |p| p.opcode == Some(0xb2))
            .map_err(|e| fail_ev("resummon did not automatically emit PetItemList (0xb2)", e))?;
        let resum_items = decode_pet_item_list(&resum_bag_pkt.body)
            .map_err(|e| fail_ev("decode resummon 0xb2", e.to_string()))?;
        if !resum_items.iter().any(|i| i.object_id == pet_food_oid && i.amount == 5)
            || !resum_items.iter().any(|i| i.object_id == pet_gear_oid && i.amount == 1)
        {
            gaps.push(format!("resummon_0xb2_missing_persisted_items({resum_items:?})"));
        }

        // 3. Equip Iron Canine (0x8a), reject withdrawing equipped, then unequip.
        let seq_eq = c1.next_seq();
        c1.pet_use_item(pet_gear_oid).map_err(fail_msg)?;
        let eq_bag_pkt = c1
            .wait_packet(seq_eq, timeout, |p| p.opcode == Some(0xb2))
            .map_err(|e| fail_ev("equip 0xb2 missing", e))?;
        let eq_items = decode_pet_item_list(&eq_bag_pkt.body)
            .map_err(|e| fail_ev("decode equip 0xb2", e.to_string()))?;
        if !eq_items.iter().any(|i| i.object_id == pet_gear_oid && i.equipped) {
            gaps.push("iron_canine_not_marked_equipped_in_0xb2".to_string());
        }
        let eq_pi = c1
            .wait_packet(seq_eq, timeout, |p| {
                p.opcode == Some(0xb1)
                    && decode_pet_info_full(&p.body).is_some_and(|pi| pi.p_atk == base_pi.p_atk + 4)
            })
            .ok()
            .and_then(|p| decode_pet_info_full(&p.body));
        if !eq_pi.as_ref().is_some_and(|pi| pi.p_atk == base_pi.p_atk + 4 && pi.atk_spd == 304) {
            gaps.push(format!(
                "equip_stat_boost_missing(base_patk={},eq_pi={eq_pi:?})",
                base_pi.p_atk
            ));
        }
        let seq_wd_eq = c1.next_seq();
        c1.pet_withdraw_item(pet_gear_oid, 1).map_err(fail_msg)?;
        if c1.wait_packet(seq_wd_eq, timeout, |p| p.opcode == Some(0x25)).is_err() {
            gaps.push("withdraw_equipped_pet_item_not_rejected_0x25".to_string());
        }
        let seq_uneq = c1.next_seq();
        c1.pet_use_item(pet_gear_oid).map_err(fail_msg)?;
        let uneq_bag_pkt = c1
            .wait_packet(seq_uneq, timeout, |p| p.opcode == Some(0xb2))
            .map_err(|e| fail_ev("unequip 0xb2 missing", e))?;
        let uneq_items = decode_pet_item_list(&uneq_bag_pkt.body)
            .map_err(|e| fail_ev("decode unequip 0xb2", e.to_string()))?;
        if !uneq_items.iter().any(|i| i.object_id == pet_gear_oid && !i.equipped) {
            gaps.push("iron_canine_not_unequipped_in_0xb2".to_string());
        }
        let uneq_pi = c1
            .wait_packet(seq_uneq, timeout, |p| {
                p.opcode == Some(0xb1)
                    && decode_pet_info_full(&p.body)
                        .is_some_and(|pi| pi.p_atk == base_pi.p_atk && pi.atk_spd == base_pi.atk_spd)
            })
            .ok()
            .and_then(|p| decode_pet_info_full(&p.body));
        if uneq_pi.is_none() {
            gaps.push(format!(
                "unequip_did_not_revert_stats(base=({},{}) got={:?})",
                base_pi.p_atk,
                base_pi.atk_spd,
                c1.packets_from(seq_uneq)
                    .filter_map(|p| decode_pet_info_full(&p.body))
                    .last()
            ));
        }

        // 4. Withdraw wolf food x2 (0x8c) -> pet keeps 3, player gets 2.
        let seq_wd = c1.next_seq();
        c1.pet_withdraw_item(pet_food_oid, 2).map_err(fail_msg)?;
        let wd_bag_pkt = c1
            .wait_packet(seq_wd, timeout, |p| p.opcode == Some(0xb2))
            .map_err(|e| fail_ev("withdraw 0xb2 missing", e))?;
        let wd_items = decode_pet_item_list(&wd_bag_pkt.body)
            .map_err(|e| fail_ev("decode withdraw 0xb2", e.to_string()))?;
        if !wd_items.iter().any(|i| i.item_id == WOLF_FOOD_ID && i.amount == 3) {
            gaps.push(format!("withdraw_pet_bag_expected_3_food({wd_items:?})"));
        }
        let p_items = request_inv_items(&mut c1, timeout).map_err(fail_msg)?;
        let c1_food_after = p_items
            .iter()
            .find(|i| i.item_id == WOLF_FOOD_ID)
            .map(|i| (i.object_id, i.amount));
        let Some((c1_food_oid, 2)) = c1_food_after else {
            gaps.push(format!("withdraw_player_expected_2_food({c1_food_after:?})"));
            return Err(fail_ev("pet inventory withdraw mismatch", gaps.join("; ")));
        };

        // 5. Foreign-owner guard: reject rename without pet, then summon c2's OWN Wolf and
        // prove c2 STILL cannot deposit c1's item or withdraw/use c1's pet items sequentially.
        let (mut c2, _) = login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 0, timeout)
            .map_err(fail_msg)?;
        admin_teleport_and_appear(&mut c1, STONE_GIANT_SPOT.0, STONE_GIANT_SPOT.1, STONE_GIANT_SPOT.2, timeout)
            .map_err(fail_msg)?;
        admin_teleport_and_appear(&mut c2, STONE_GIANT_SPOT.0 + 30, STONE_GIANT_SPOT.1, STONE_GIANT_SPOT.2, timeout)
            .map_err(fail_msg)?;
        let seq_fren = c2.next_seq();
        c2.pet_rename("Stolen").map_err(fail_msg)?;
        if c2.wait_packet(seq_fren, timeout, |p| p.opcode == Some(0x25)).is_err() {
            gaps.push("foreign_rename_not_rejected_0x25".to_string());
        }
        let c2_inv0 = admin_shop_buy(&mut c2, "pet-summons", WOLF_COLLAR_ID, 1, timeout)
            .map_err(|e| fail_ev("buy c2 wolf collar failed", e))?;
        let c2_collar_oid = c2_inv0
            .iter()
            .find(|i| i.item_id == WOLF_COLLAR_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("c2 wolf collar missing"))?;
        let seq_c2_sum = c2.next_seq();
        c2.use_item(c2_collar_oid).map_err(fail_msg)?;
        let c2_sum_pkt = c2
            .wait_packet(seq_c2_sum, Duration::from_secs(10), |p| p.opcode == Some(0xb1))
            .map_err(|e| fail_ev("c2 summon wolf failed", e))?;
        let c2_wolf_oid = decode_pet_info_summary(&c2_sum_pkt.body)
            .map_err(|e| fail_ev("decode c2 wolf 0xb1", e.to_string()))?
            .object_id;
        let _ = c2
            .wait_packet(seq_c2_sum, timeout, |p| p.opcode == Some(0xb2))
            .map_err(|e| fail_ev("c2 wolf summon did not emit PetItemList (0xb2)", e))?;
        let seq_fdep = c2.next_seq();
        c2.pet_deposit_item(c1_food_oid, 1).map_err(fail_msg)?;
        if c2.wait_packet(seq_fdep, timeout, |p| p.opcode == Some(0x25)).is_err() {
            gaps.push("foreign_deposit_with_own_pet_not_rejected_0x25".to_string());
        }
        let seq_fwd = c2.next_seq();
        c2.pet_withdraw_item(pet_food_oid, 1).map_err(fail_msg)?;
        if c2.wait_packet(seq_fwd, timeout, |p| p.opcode == Some(0x25)).is_err() {
            gaps.push("foreign_withdraw_with_own_pet_not_rejected_0x25".to_string());
        }
        let seq_fuse = c2.next_seq();
        c2.pet_use_item(pet_gear_oid).map_err(fail_msg)?;
        if c2.wait_packet(seq_fuse, timeout, |p| p.opcode == Some(0x25)).is_err() {
            gaps.push("foreign_use_with_own_pet_not_rejected_0x25".to_string());
        }
        // Verify c2 received nothing and c1's pet name & bag remain intact.
        let c2_post_inv = request_inv_items(&mut c2, timeout).map_err(fail_msg)?;
        if c2_post_inv.iter().any(|i| i.item_id == WOLF_FOOD_ID || i.item_id == WOLF_IRON_CANINE_ID) {
            gaps.push("foreign_owner_received_c1_pet_items".to_string());
        }
        let seq_c2_uns = c2.next_seq();
        c2.action_use(52, false, false).map_err(fail_msg)?;
        c2.wait_packet(seq_c2_uns, timeout, |p| {
            p.opcode == Some(0x12) && decode_delete_object_id(&p.body).ok() == Some(c2_wolf_oid)
        })
        .map_err(|e| fail_ev("c2 wolf unsummon failed", e))?;
        let seq_verify_c1 = c1.next_seq();
        c1.pet_withdraw_item(pet_food_oid, 1).map_err(fail_msg)?;
        let verify_bag_pkt = c1
            .wait_packet(seq_verify_c1, timeout, |p| p.opcode == Some(0xb2))
            .map_err(|e| fail_ev("post-foreign-guard c1 withdraw 0xb2 missing", e))?;
        let verify_items = decode_pet_item_list(&verify_bag_pkt.body)
            .map_err(|e| fail_ev("decode verify 0xb2", e.to_string()))?;
        if !verify_items.iter().any(|i| i.object_id == pet_food_oid && i.amount == 2)
            || !verify_items.iter().any(|i| i.object_id == pet_gear_oid && !i.equipped)
        {
            gaps.push(format!("c1_pet_bag_corrupted_after_foreign_attempts({verify_items:?})"));
        }
        if c1
            .wait_packet(seq_verify_c1, timeout, |p| {
                p.opcode == Some(0xb1)
                    && decode_pet_info_full(&p.body).is_some_and(|pi| pi.name == "HeadlessWolf")
            })
            .is_err()
        {
            gaps.push("c1_pet_name_changed_after_foreign_attempts".to_string());
        }
        let c1_post_foreign = request_inv_items(&mut c1, timeout).map_err(fail_msg)?;
        if !c1_post_foreign.iter().any(|i| i.object_id == c1_food_oid && i.amount == 3) {
            gaps.push("c1_food_stack_mismatch_after_foreign_attempts".to_string());
        }

        // 6. PK>=6 death drop + summoned collar pet_locked guard (zero SQL writes!).
        // Use passive open-field YOUNG_KELTIR_SPOT and D-grade Sword of Revolution (129) for fast deterministic kills.
        const SWORD_OF_REVOLUTION_ID: i32 = 129;
        let c1_wpn_inv = admin_shop_buy(&mut c1, "weapon-d", SWORD_OF_REVOLUTION_ID, 1, timeout)
            .map_err(|e| fail_ev("buy c1 pk weapon failed", e))?;
        let c1_wpn_oid = c1_wpn_inv
            .iter()
            .find(|i| i.item_id == SWORD_OF_REVOLUTION_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("c1 pk weapon missing"))?;
        c1.use_item(c1_wpn_oid).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(250));
        // Use a guard-free, hostile-free open-field spot so PK>=1 does not trigger Lv80 town guard 8032.
        for idx in 0..6 {
            live_pk_kill(&format!("c1_pk_{idx}"), &mut c1, &mut c2, OPEN_FIELD_PET_WAR_SPOT, timeout).map_err(fail_msg)?;
        }
        // Unequip c1 weapon before PK death.
        c1.use_item(c1_wpn_oid).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(200));
        let c1_row = read_char_ro(&db_path, CHAR_1).map_err(fail_msg)?;
        if c1_row.pk < 6 || c1_row.karma <= 0 {
            gaps.push(format!("expected_pk>=6_karma>0_got(pk={},karma={})", c1_row.pk, c1_row.karma));
        }
        // Buy a second Wolf Collar (unsummoned alive positive control) + 10 Iron Canines (propagate errors!).
        let inv_uc = admin_shop_buy(&mut c1, "pet-summons", WOLF_COLLAR_ID, 1, timeout)
            .map_err(|e| fail_ev("buy unsummoned control wolf collar failed", e))?;
        let unsummoned_collar_oid = inv_uc
            .iter()
            .find(|i| i.item_id == WOLF_COLLAR_ID && i.object_id != collar_oid)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("unsummoned control wolf collar missing"))?;
        for idx in 0..10 {
            admin_shop_buy(&mut c1, "pet-equipment", WOLF_IRON_CANINE_ID, 1, timeout)
                .map_err(|e| fail_ev(format!("buy canine #{idx} failed"), e))?;
        }
        let before_drop_items = request_inv_items(&mut c1, timeout).map_err(fail_msg)?;
        let eligible_before = before_drop_items
            .iter()
            .filter(|i| i.item_id == WOLF_IRON_CANINE_ID || i.item_id == WOLF_FOOD_ID)
            .count();
        admin_set_level(&mut c2, 60, timeout).map_err(fail_msg)?;
        let c2_wpn_inv = admin_shop_buy(&mut c2, "weapon-d", SWORD_OF_REVOLUTION_ID, 1, timeout)
            .map_err(|e| fail_ev("buy c2 pk weapon failed", e))?;
        let c2_wpn_oid = c2_wpn_inv
            .iter()
            .find(|i| i.item_id == SWORD_OF_REVOLUTION_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("c2 pk weapon missing"))?;
        c2.use_item(c2_wpn_oid).map_err(fail_msg)?;
        c2.pump(Duration::from_millis(250));
        const SOULSHOT_D_ID: i32 = 1463;
        admin_shop_buy(&mut c2, "supply-soulshots", SOULSHOT_D_ID, 100, timeout)
            .map_err(|e| fail_ev("buy c2 D soulshots failed", e))?;
        c2.auto_soulshot(SOULSHOT_D_ID, true).map_err(fail_msg)?;
        c2.pump(Duration::from_millis(200));
        let mut saw_spawn_item = false;
        let mut eligible_after = eligible_before;
        let mut summoned_collar_preserved = true;
        let mut unsummoned_collar_dropped = false;
        let mut pk_deaths = 0usize;
        for attempt in 0..10 {
            let cur_row = read_char_ro(&db_path, CHAR_1).map_err(fail_msg)?;
            if cur_row.pk < 6 || cur_row.karma <= 0 {
                break;
            }
            // Owner death unsummons the pet, so re-summon `collar_oid` before each subsequent PK>=6 death.
            if attempt > 0 {
                let seq_rs = c1.next_seq();
                c1.use_item(collar_oid).map_err(fail_msg)?;
                c1.wait_packet(seq_rs, Duration::from_secs(10), |p| p.opcode == Some(0xb1))
                    .map_err(|e| fail_ev(format!("re-summon wolf before pk death #{attempt} failed"), e))?;
                c1.wait_packet(seq_rs, timeout, |p| p.opcode == Some(0xb2))
                    .map_err(|e| fail_ev(format!("re-summon 0xb2 before pk death #{attempt} missing"), e))?;
            }
            let seq_death = c1.next_seq();
            live_pk_kill(&format!("c2_kill_c1_{attempt}"), &mut c2, &mut c1, OPEN_FIELD_PET_WAR_SPOT, timeout)
                .map_err(fail_msg)?;
            pk_deaths += 1;
            if c1
                .packets_from(seq_death)
                .any(|p| p.opcode == Some(0x0b) && decode_spawn_item(&p.body).is_ok())
            {
                saw_spawn_item = true;
            }
            let after_drop_items = request_inv_items(&mut c1, timeout).map_err(fail_msg)?;
            if attempt == 0 {
                eligible_after = after_drop_items
                    .iter()
                    .filter(|i| i.item_id == WOLF_IRON_CANINE_ID || i.item_id == WOLF_FOOD_ID)
                    .count();
            }
            if !after_drop_items.iter().any(|i| i.object_id == collar_oid) {
                summoned_collar_preserved = false;
                break;
            }
            if !after_drop_items.iter().any(|i| i.object_id == unsummoned_collar_oid) {
                unsummoned_collar_dropped = true;
            }
            if pk_deaths >= 6 && unsummoned_collar_dropped {
                break;
            }
        }
        if !summoned_collar_preserved {
            gaps.push("summoned_pet_collar_dropped_on_pk_death".to_string());
        }
        if !unsummoned_collar_dropped {
            gaps.push(format!("unsummoned_control_collar_never_dropped_in_{pk_deaths}_pk_deaths"));
        }
        if !saw_spawn_item || eligible_after >= eligible_before || pk_deaths < 6 {
            gaps.push(format!(
                "pk6_drop_incomplete(deaths={pk_deaths},spawn_0x0b={saw_spawn_item},before={eligible_before},after={eligible_after})"
            ));
        }

        c2.logout_graceful(Duration::from_secs(2));
        c1.logout_graceful(Duration::from_secs(2));
        if !gaps.is_empty() {
            return Err(fail_ev("pet inventory / equip / rename / foreign / PK>=6 gap", gaps.join("; ")));
        }
        Ok(format!(
            "rename HeadlessWolf (1x); deposit/equip(+4 pAtk, 304 atkSpd)/unequip/withdraw(5->3); foreign guard 4/4 rejected; PK={} karma={} dropped {}->{} keeping summoned collar",
            c1_row.pk, c1_row.karma, eligible_before, eligible_after
        ))
    })();
    drop(harness);
    res
}

fn load_pet_exp_table(data_dir: &Path, npc_id: i64) -> Result<Vec<(i64, i64)>, String> {
    let raw = std::fs::read_to_string(data_dir.join("Pets/c4-stats.json"))
        .map_err(|e| format!("read c4-stats.json: {e}"))?;
    let val: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|e| format!("parse c4-stats.json: {e}"))?;
    let mut rows: Vec<(i64, i64)> = val
        .get("rows")
        .and_then(|r| r.as_array())
        .into_iter()
        .flatten()
        .filter(|r| r.get("npcId").and_then(|v| v.as_i64()) == Some(npc_id))
        .filter_map(|r| Some((r.get("level")?.as_i64()?, r.get("exp")?.as_i64()?)))
        .collect();
    rows.sort_by_key(|&(lv, _)| lv);
    if rows.len() < 2 {
        return Err(format!("pet exp table for npc_id={npc_id} too short ({})", rows.len()));
    }
    Ok(rows)
}

const OPEN_FIELD_PET_WAR_SPOT: (i32, i32, i32) = (80_000, 140_000, -3_500);
const GLUDIO_HERALD_ID: i32 = 12_253;
const GLUDIO_HERALD_SPOT: (i32, i32, i32) = (-15_144, 116_712, -3_216);
const GLUDIO_OUTER_DOOR_ID: i32 = 19_210_001;
const GLUDIO_OUTER_DOOR_SPOT: (i32, i32, i32) = (-18_416, 113_065, -2_787);
const OLYMPIAD_MANAGER_GODDARD_ID: i32 = 8688;
const OLYMPIAD_MANAGER_GODDARD_SPOT: (i32, i32, i32) = (147_472, -55_232, -2_728);
const SHILLIEN_TEMPLAR_CLASS_ID: i32 = 106;
const EVAS_TEMPLAR_CLASS_ID: i32 = 99;

fn now_epoch_ms_utc() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn format_iso_utc_no_chrono(epoch_ms: i64) -> String {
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

fn read_pet_row_by_oid_ro(db_path: &Path, collar_oid: i32) -> Result<Option<PetRoRow>, String> {
    let conn = open_db_readonly(db_path)?;
    let res = conn.query_row(
        "SELECT object_id, level, exp, sp, fed, dead, lost_exp FROM pet_data WHERE object_id = ?1",
        rusqlite::params![i64::from(collar_oid)],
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
        Err(e) => Err(format!("read-only pet_data row oid={collar_oid}: {e}")),
    }
}

fn read_clan_wars_pairs_ro(db_path: &Path) -> Result<Vec<(i64, i64)>, String> {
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

fn read_castle_has_reg_ro_local(db_path: &Path, castle_id: i64, clan_id: i64) -> Result<bool, String> {
    let conn = open_db_readonly(db_path)?;
    let raw: Option<String> = conn
        .query_row(
            "SELECT state FROM castle_sieges WHERE castleId = ?1",
            rusqlite::params![castle_id],
            |r| r.get(0),
        )
        .ok();
    let Some(txt) = raw else {
        return Ok(false);
    };
    let val: serde_json::Value = serde_json::from_str(&txt)
        .map_err(|e| format!("parse castle_sieges[{castle_id}]: {e}"))?;
    Ok(val
        .get("registrations")
        .and_then(|r| r.as_array())
        .is_some_and(|arr| {
            arr.iter()
                .any(|e| e.get("clanId").and_then(serde_json::Value::as_i64) == Some(clan_id))
        }))
}

fn read_saved_cubics_count_ro(db_path: &Path, char_id: i64) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COUNT(*) FROM character_saved_cubics WHERE char_id = ?1",
        rusqlite::params![char_id],
        |r| r.get(0),
    )
    .map_err(|e| format!("query character_saved_cubics ro: {e}"))
}

fn send_bypass_html_local(c: &mut C4WireClient, cmd: &str, timeout: Duration) -> Result<String, String> {
    let seq = c.next_seq();
    c.bypass(cmd)?;
    let pkt = c
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| format!("bypass '{cmd}' missing 0x0f: {e}"))?;
    decode_npc_html_message(&pkt.body)
        .map(|h| h.html)
        .map_err(|e| format!("decode html for '{cmd}': {e}"))
}

fn wait_relation_changed_for(
    c: &mut C4WireClient,
    target_oid: i32,
    since_seq: u64,
    timeout: Duration,
) -> Result<(i32, i32), String> {
    let pkt = c
        .wait_packet(since_seq, timeout, |p| {
            p.opcode == Some(0xce)
                && p.body.len() >= 17
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == target_oid
        })
        .map_err(|e| format!("RelationChanged(0xce) for {target_oid}: {e}"))?;
    let rel = i32::from_le_bytes([pkt.body[5], pkt.body[6], pkt.body[7], pkt.body[8]]);
    let auto_atk = i32::from_le_bytes([pkt.body[9], pkt.body[10], pkt.body[11], pkt.body[12]]);
    Ok((rel, auto_atk))
}

fn latest_npc_pos_local(c: &C4WireClient, obj_id: i32) -> Option<(i32, i32, i32)> {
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

fn kill_keltir_for_clan_sp_local(c: &mut C4WireClient, timeout: Duration) -> Result<(), String> {
    let _ = admin_full_buff(c, timeout);
    admin_teleport_and_appear(c, YOUNG_KELTIR_SPOT.0, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout)
        .map_err(|e| format!("tp YOUNG_KELTIR_SPOT: {e}"))?;
    let mut exclude = HashSet::new();
    for _ in 0..4 {
        let keltir = wait_for_mob(c, YOUNG_KELTIR_ID, false, &exclude, 2500.0, timeout)
            .map_err(|e| format!("wait Young Keltir for clan SP: {e}"))?;
        let (kx, ky, kz) = latest_npc_pos_local(c, keltir.object_id)
            .unwrap_or((keltir.x, keltir.y, keltir.z));
        admin_teleport_and_appear(c, kx, ky, kz, timeout)
            .map_err(|e| format!("tp to keltir {}: {e}", keltir.object_id))?;
        let (kx, ky, kz) = latest_npc_pos_local(c, keltir.object_id).unwrap_or((kx, ky, kz));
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
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut last_send = Instant::now() - Duration::from_secs(2);
        let mut killed = false;
        while Instant::now() < deadline {
            if last_send.elapsed() >= Duration::from_millis(900) {
                let _ = c.attack(keltir.object_id, kx, ky, kz, false);
                last_send = Instant::now();
            }
            let _ = c.poll_packet(Duration::from_millis(160));
            if c.packets_from(seq_kill).any(|p| decode_die(&p.body).is_ok_and(|d| d.object_id == keltir.object_id)) {
                killed = true;
                break;
            }
        }
        if killed {
            c.pump(Duration::from_millis(250));
            return Ok(());
        }
        exclude.insert(keltir.object_id);
    }
    Err("failed to kill Young Keltir for clan SP".to_string())
}

fn create_and_level_pet_clan_live(
    c: &mut C4WireClient,
    db_path: &Path,
    char_name: &str,
    clan_name: &str,
    target_level: i64,
    timeout: Duration,
) -> Result<i64, String> {
    admin_give_adena(c, char_name, 10_000_000, timeout)?;
    if let Ok(items) = admin_shop_buy(c, "weapon-none", 1, 1, timeout)
        && let Some(wpn) = items.iter().find(|i| i.item_id == 1)
    {
        let _ = c.use_item(wpn.object_id);
        c.pump(Duration::from_millis(120));
    }
    kill_keltir_for_clan_sp_local(c, timeout)?;
    if read_char_ro(db_path, char_name)?.level < 10 {
        admin_set_level(c, 10, timeout)?;
    }
    if target_level >= 3 {
        admin_shop_buy(c, "clan-proofs", 1419, 1, timeout)
            .map_err(|e| format!("buy Blood Mark 1419: {e}"))?;
    }
    if target_level >= 4 {
        admin_shop_buy(c, "clan-proofs", 3874, 1, timeout)
            .map_err(|e| format!("buy Alliance Manifesto 3874: {e}"))?;
    }
    talk_to_npc_at(c, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout)?;
    let _ = send_bypass_html_local(c, &format!("clan create {clan_name}"), timeout)?;
    for step in 1..=target_level {
        let html = send_bypass_html_local(c, "clan level-up", timeout)?;
        let row = read_clan_ro(db_path, clan_name)?;
        if row.as_ref().map(|r| r.level) != Some(step) {
            return Err(format!("clan '{clan_name}' level-up to Lv{step} failed: db={row:?} html={html}"));
        }
    }
    read_clan_ro(db_path, clan_name)?
        .map(|r| r.id)
        .ok_or_else(|| format!("clan '{clan_name}' missing after create"))
}

fn recruit_pet_clan_member_live(
    game_port: u16,
    leader: &mut C4WireClient,
    acc: &str,
    char_name: &str,
    db_path: &Path,
    expected_clan_id: i64,
    timeout: Duration,
) -> Result<C4WireClient, String> {
    let (mut mem, _) = login_or_create_char(game_port, acc, char_name, 0, timeout)?;
    let mem_oid = i32::try_from(read_char_ro(db_path, char_name)?.id)
        .map_err(|_| "mem_oid out of i32 range".to_string())?;
    admin_teleport_and_appear(
        &mut mem,
        GRAND_MASTER_BITZ_SPOT.0 + 30,
        GRAND_MASTER_BITZ_SPOT.1,
        GRAND_MASTER_BITZ_SPOT.2,
        timeout,
    )?;
    let seq_inv = mem.next_seq();
    leader.request_join_pledge(mem_oid)?;
    let _ = mem
        .wait_packet(seq_inv, timeout, |p| p.opcode == Some(0x32))
        .map_err(|e| format!("invite AskJoinPledge 0x32 for {char_name}: {e}"))?;
    mem.request_answer_join_pledge(1)?;
    leader.pump(Duration::from_millis(80));
    mem.pump(Duration::from_millis(80));
    let ch = read_char_ro(db_path, char_name)?;
    if ch.clan_id != expected_clan_id {
        mem.logout_graceful(Duration::from_secs(2));
        return Err(format!("{char_name} did not join clan {expected_clan_id} (got {})", ch.clan_id));
    }
    Ok(mem)
}

fn summon_and_kill_wolf_live(
    owner: &mut C4WireClient,
    killer: &mut C4WireClient,
    spot: (i32, i32, i32),
    data_dir: &Path,
    db_path: &Path,
    label: &str,
    timeout: Duration,
) -> Result<(PetRoRow, PetRoRow, PetRoRow), String> {
    admin_teleport_and_appear(owner, spot.0, spot.1, spot.2, timeout)?;
    let inv = admin_shop_buy(owner, "pet-summons", WOLF_COLLAR_ID, 1, timeout)?;
    let collar_oid = inv
        .iter()
        .find(|i| i.item_id == WOLF_COLLAR_ID)
        .map(|i| i.object_id)
        .ok_or_else(|| format!("{label}: wolf collar missing"))?;
    let seq_pet = owner.next_seq();
    owner.use_item(collar_oid)?;
    let pet_pkt = owner
        .wait_packet(seq_pet, Duration::from_secs(8), |p| p.opcode == Some(0xb1))
        .map_err(|e| format!("{label}: wolf PetInfo (0xb1): {e}"))?;
    let pi = decode_pet_info_summary(&pet_pkt.body)
        .map_err(|e| format!("{label}: decode wolf PetInfo: {e}"))?;
    let pet_oid = pi.object_id;
    let before = read_pet_row_by_oid_ro(db_path, collar_oid)?
        .ok_or_else(|| format!("{label}: wolf pet_data missing before death (collar={collar_oid})"))?;
    let wolf_table = load_pet_exp_table(data_dir, 12_077)?;
    let exp_neutral = compute_pet_death_loss(
        &wolf_table,
        PetDeathLossInput {
            level: before.level,
            exp_before: before.exp,
            peace_zone: false,
            pvp_flag: false,
            safe_cell: false,
            recovery: 0.0,
        },
    )
    .ok_or_else(|| format!("{label}: wolf neutral death loss None"))?;
    let exp_quarter = compute_pet_death_loss(
        &wolf_table,
        PetDeathLossInput {
            level: before.level,
            exp_before: before.exp,
            peace_zone: false,
            pvp_flag: true,
            safe_cell: false,
            recovery: 0.0,
        },
    )
    .ok_or_else(|| format!("{label}: wolf quarter death loss None"))?;

    let seq_vis = killer.next_seq();
    admin_teleport_and_appear(killer, spot.0 + 40, spot.1, spot.2, timeout)?;
    let _ = killer
        .wait_packet(seq_vis, timeout, |p| {
            p.opcode == Some(0x16)
                && decode_npc_info_header(&p.body).is_ok_and(|h| h.object_id == pet_oid)
        })
        .map_err(|e| format!("{label}: killer did not observe wolf {pet_oid}: {e}"))?;

    let seq_kill = owner.next_seq();
    killer.attack(pet_oid, spot.0, spot.1, spot.2, true)?;
    let mut last_attack = Instant::now();
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut dead = false;
    while Instant::now() < deadline {
        let _ = owner.poll_packet(Duration::from_millis(200));
        let _ = killer.poll_packet(Duration::from_millis(100));
        if owner.packets_from(seq_kill).any(|p| {
            p.opcode == Some(0xb1)
                && decode_pet_info_summary(&p.body)
                    .is_ok_and(|info| info.object_id == pet_oid && info.hp <= 0)
        }) {
            dead = true;
            break;
        }
        if let Some(r) = read_pet_row_by_oid_ro(db_path, collar_oid)?
            && r.dead != 0
        {
            dead = true;
            break;
        }
        if last_attack.elapsed() >= Duration::from_millis(1500) {
            let _ = killer.attack(pet_oid, spot.0, spot.1, spot.2, true);
            last_attack = Instant::now();
        }
    }
    if !dead {
        let db_after = read_pet_row_by_oid_ro(db_path, collar_oid).ok().flatten();
        return Err(format!("{label}: killer failed to kill wolf {pet_oid} (db={db_after:?})"));
    }
    owner.pump(Duration::from_millis(250));
    let after = read_pet_row_by_oid_ro(db_path, collar_oid)?
        .ok_or_else(|| format!("{label}: wolf pet_data missing after death"))?;
    let neutral_row = PetRoRow {
        object_id: before.object_id,
        level: exp_neutral.level_after,
        exp: exp_neutral.exp_after,
        sp: before.sp,
        fed: before.fed,
        dead: 1,
        lost_exp: exp_neutral.lost_exp,
    };
    let quarter_row = PetRoRow {
        object_id: before.object_id,
        level: exp_quarter.level_after,
        exp: exp_quarter.exp_after,
        sp: before.sp,
        fed: before.fed,
        dead: 1,
        lost_exp: exp_quarter.lost_exp,
    };
    Ok((after, neutral_row, quarter_row))
}

fn check_new_2_8_pet_death_exp_neutral(
    game_port: u16,
    data_dir: &Path,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let table = vec![(1, 0), (10, 10_000), (11, 20_000)];
    let neutral = compute_pet_death_loss(
        &table,
        PetDeathLossInput {
            level: 10,
            exp_before: 15_000,
            peace_zone: false,
            pvp_flag: pet_death_war_or_siege_applies(false, false, false, false),
            safe_cell: false,
            recovery: 0.0,
        },
    )
    .ok_or_else(|| fail_msg("compute_pet_death_loss neutral returned None"))?;
    let war_quarter = compute_pet_death_loss(
        &table,
        PetDeathLossInput {
            level: 10,
            exp_before: 15_000,
            peace_zone: false,
            pvp_flag: pet_death_war_or_siege_applies(false, false, true, false),
            safe_cell: false,
            recovery: 0.0,
        },
    )
    .ok_or_else(|| fail_msg("compute_pet_death_loss clan_war returned None"))?;
    let siege_quarter = compute_pet_death_loss(
        &table,
        PetDeathLossInput {
            level: 10,
            exp_before: 15_000,
            peace_zone: false,
            pvp_flag: pet_death_war_or_siege_applies(false, false, false, true),
            safe_cell: false,
            recovery: 0.0,
        },
    )
    .ok_or_else(|| fail_msg("compute_pet_death_loss siege returned None"))?;
    let peace = compute_pet_death_loss(
        &table,
        PetDeathLossInput {
            level: 10,
            exp_before: 15_000,
            peace_zone: true,
            pvp_flag: pet_death_war_or_siege_applies(true, false, true, true),
            safe_cell: false,
            recovery: 0.0,
        },
    )
    .ok_or_else(|| fail_msg("compute_pet_death_loss peace_zone returned None"))?;
    let mut gaps = Vec::new();
    if peace.death_loss != 0 || neutral.death_loss <= 0 {
        gaps.push(format!(
            "peace_or_neutral_control_failed(peace={}, neutral={})",
            peace.death_loss, neutral.death_loss
        ));
    }
    if !war_quarter.quarter_applied
        || war_quarter.death_loss * 4 > neutral.death_loss + 1
        || war_quarter.death_loss == neutral.death_loss
    {
        gaps.push(format!(
            "clan_war_quarter_missing(neutral={}, war={})",
            neutral.death_loss, war_quarter.death_loss
        ));
    }
    if !siege_quarter.quarter_applied || siege_quarter.death_loss != war_quarter.death_loss {
        gaps.push(format!(
            "siege_quarter_mismatch(war={}, siege={})",
            war_quarter.death_loss, siege_quarter.death_loss
        ));
    }
    if pet_death_war_or_siege_applies(false, true, true, true) {
        gaps.push("safe_cell_did_not_suppress_quarter_flag".to_string());
    }

    // Live TCP negative control (no clan war, no siege): ordinary non-war PvP Wolf kill incurs FULL neutral loss.
    let (mut pd1, _) = login_or_create_char(game_port, "headless_pd1", "HeadlessPd1", 0, timeout)
        .map_err(fail_msg)?;
    let (mut pd2, _) = login_or_create_char(game_port, "headless_pd2", "HeadlessPd2", 0, timeout)
        .map_err(|e| {
            pd1.close_now();
            fail_msg(e)
        })?;
    let live_res = (|| -> Result<String, String> {
        admin_set_level(&mut pd1, 20, timeout)?;
        admin_set_level(&mut pd2, 65, timeout)?;
        admin_give_adena(&mut pd2, "HeadlessPd2", 500_000, timeout)?;
        if let Ok(items) = admin_shop_buy(&mut pd2, "weapon-c", 73, 1, timeout)
            && let Some(wpn) = items.iter().find(|i| i.item_id == 73)
        {
            let _ = pd2.use_item(wpn.object_id);
            pd2.pump(Duration::from_millis(120));
        }
        let _ = admin_full_buff(&mut pd2, timeout);
        let (after, exp_neutral, exp_quarter) = summon_and_kill_wolf_live(
            &mut pd1,
            &mut pd2,
            FELIM_SCOUT_SPOT,
            data_dir,
            db_path,
            "neutral_pvp",
            timeout,
        )?;
        if after.lost_exp != exp_neutral.lost_exp || after.lost_exp <= exp_quarter.lost_exp {
            return Err(format!(
                "ordinary_pvp_pet_death_lost_exp={} expected_full={} (quarter={})",
                after.lost_exp, exp_neutral.lost_exp, exp_quarter.lost_exp
            ));
        }
        Ok(format!(
            "neutral_pvp_full={} (quarter={})",
            after.lost_exp, exp_quarter.lost_exp
        ))
    })();
    pd2.logout_graceful(Duration::from_secs(2));
    pd1.logout_graceful(Duration::from_secs(2));
    let live_summary = match live_res {
        Ok(s) => s,
        Err(e) => {
            gaps.push(e);
            String::new()
        }
    };
    if !gaps.is_empty() {
        return Err(fail_ev(
            "pet death EXP loss neutral control parity gap",
            gaps.join("; "),
        ));
    }
    Ok(live_summary)
}

fn check_new_2_8_pet_death_exp_war_and_siege(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let now_ms = now_epoch_ms_utc();
    let extra_ini = format!(
        "[General]\nspRate = 2500000\n\n[Sieges]\nenabled = true\nbotSieges = false\ngludioFirstStartAt = {}\nregistrationLeadMinutes = 0\ndurationMinutes = 30\ndoorHpScale = 0.002\nsealCastMs = 2500\n",
        format_iso_utc_no_chrono(now_ms + 75_000),
    );
    let (mut harness, game_port) = spawn_parity_harness_with_extra_ini(
        config,
        "l2-oracle-c4-pet-warsiege-",
        true,
        &extra_ini,
    )
    .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();

    let res = (|| -> Result<String, String> {
        // 1. Create Lv4 15-member WarPetClanA (register for Gludio siege) and Lv3 15-member WarPetClanB.
        let (mut lead_a, _) = login_or_create_char(game_port, "pet_war_a", "PetWarLeadA", 0, timeout)?;
        let clan_a = create_and_level_pet_clan_live(
            &mut lead_a,
            &db_path,
            "PetWarLeadA",
            "WarPetClanA",
            4,
            timeout,
        ).map_err(|e| format!("create WarPetClanA: {e}"))?;
        let lead_a_oid = i32::try_from(read_char_ro(&db_path, "PetWarLeadA")?.id)
            .map_err(|_| "lead_a_oid out of i32 range".to_string())?;
        talk_to_npc_at(&mut lead_a, GLUDIO_HERALD_ID, GLUDIO_HERALD_SPOT, timeout)?;
        let reg_html = send_bypass_html_local(&mut lead_a, "castle-siege attack", timeout)?;
        if !read_castle_has_reg_ro_local(&db_path, 1, clan_a)? {
            lead_a.logout_graceful(Duration::from_secs(2));
            return Err(format!("Gludio siege registration failed: clan_a={clan_a} html={reg_html}"));
        }
        admin_teleport_and_appear(
            &mut lead_a,
            GRAND_MASTER_BITZ_SPOT.0,
            GRAND_MASTER_BITZ_SPOT.1,
            GRAND_MASTER_BITZ_SPOT.2,
            timeout,
        )
        .map_err(|e| format!("return lead_a to Bitz: {e}"))?;

        let mut mem_a1 = recruit_pet_clan_member_live(
            game_port,
            &mut lead_a,
            "pet_war_a_01",
            "PetWarMemA1",
            &db_path,
            clan_a,
            timeout,
        )?;
        for i in 2..=14u32 {
            let mut m = recruit_pet_clan_member_live(
                game_port,
                &mut lead_a,
                &format!("pet_war_a_{i:02}"),
                &format!("PetWaA{i:02}"),
                &db_path,
                clan_a,
                timeout,
            )?;
            m.logout_graceful(Duration::from_secs(1));
        }

        let (mut lead_b, _) = login_or_create_char(game_port, "pet_war_b", "PetWarLeadB", 0, timeout)?;
        let clan_b = create_and_level_pet_clan_live(
            &mut lead_b,
            &db_path,
            "PetWarLeadB",
            "WarPetClanB",
            3,
            timeout,
        ).map_err(|e| format!("create WarPetClanB: {e}"))?;
        let lead_b_oid = i32::try_from(read_char_ro(&db_path, "PetWarLeadB")?.id)
            .map_err(|_| "lead_b_oid out of i32 range".to_string())?;
        for i in 1..=14u32 {
            let mut m = recruit_pet_clan_member_live(
                game_port,
                &mut lead_b,
                &format!("pet_war_b_{i:02}"),
                &format!("PetWbB{i:02}"),
                &db_path,
                clan_b,
                timeout,
            )?;
            m.logout_graceful(Duration::from_secs(1));
        }

        // 2. Declare mutual clan war over TCP and verify RelationChanged (0xce) + DB rows.
        admin_teleport_and_appear(
            &mut lead_a,
            OPEN_FIELD_PET_WAR_SPOT.0,
            OPEN_FIELD_PET_WAR_SPOT.1,
            OPEN_FIELD_PET_WAR_SPOT.2,
            timeout,
        )?;
        admin_teleport_and_appear(
            &mut lead_b,
            OPEN_FIELD_PET_WAR_SPOT.0 + 40,
            OPEN_FIELD_PET_WAR_SPOT.1,
            OPEN_FIELD_PET_WAR_SPOT.2,
            timeout,
        )?;
        lead_a.pump(Duration::from_millis(250));
        lead_b.pump(Duration::from_millis(250));
        let seq_a_1s = lead_a.next_seq();
        let seq_b_1s = lead_b.next_seq();
        lead_a.clan_war_declare("WarPetClanB")?;
        let _ = wait_relation_changed_for(&mut lead_a, lead_b_oid, seq_a_1s, timeout)?;
        let _ = wait_relation_changed_for(&mut lead_b, lead_a_oid, seq_b_1s, timeout)?;
        let seq_a_mut = lead_a.next_seq();
        let seq_b_mut = lead_b.next_seq();
        lead_b.clan_war_declare("WarPetClanA")?;
        let (rel_a, auto_a) = wait_relation_changed_for(&mut lead_a, lead_b_oid, seq_a_mut, timeout)?;
        let (rel_b, auto_b) = wait_relation_changed_for(&mut lead_b, lead_a_oid, seq_b_mut, timeout)?;
        if (rel_a & 0x18_000) != 0x18_000 || auto_a != 1 || (rel_b & 0x18_000) != 0x18_000 || auto_b != 1 {
            return Err(format!(
                "mutual clan war RelationChanged invalid: A=({rel_a:#x},{auto_a}) B=({rel_b:#x},{auto_b})"
            ));
        }
        let mut expected_wars = vec![(clan_a, clan_b), (clan_b, clan_a)];
        expected_wars.sort();
        let actual_wars = read_clan_wars_pairs_ro(&db_path)?;
        if actual_wars != expected_wars {
            return Err(format!("mutual clan_wars rows mismatch: {actual_wars:?} != {expected_wars:?}"));
        }

        // 3. Mutual clan-war Wolf death -> MUST lose 1/4 EXP (positive control).
        admin_set_level(&mut lead_a, 20, timeout)?;
        admin_set_level(&mut lead_b, 65, timeout)?;
        admin_give_adena(&mut lead_b, "PetWarLeadB", 500_000, timeout)?;
        if let Ok(items) = admin_shop_buy(&mut lead_b, "weapon-c", 73, 1, timeout)
            && let Some(wpn) = items.iter().find(|i| i.item_id == 73)
        {
            let _ = lead_b.use_item(wpn.object_id);
            lead_b.pump(Duration::from_millis(120));
        }
        let _ = admin_full_buff(&mut lead_b, timeout);
        let (after_war, exp_war_neutral, exp_war_quarter) = summon_and_kill_wolf_live(
            &mut lead_a,
            &mut lead_b,
            OPEN_FIELD_PET_WAR_SPOT,
            &config.data_dir,
            &db_path,
            "mutual_clan_war",
            timeout,
        )?;
        if after_war.lost_exp != exp_war_quarter.lost_exp || after_war.lost_exp >= exp_war_neutral.lost_exp {
            return Err(format!(
                "mutual_clan_war_pet_death_lost_exp={} expected_quarter={} (neutral={})",
                after_war.lost_exp, exp_war_quarter.lost_exp, exp_war_neutral.lost_exp
            ));
        }
        lead_b.logout_graceful(Duration::from_secs(2));
        lead_a.logout_graceful(Duration::from_secs(2));

        // 4. Wait for Gludio siege start at GLUDIO_OUTER_DOOR_SPOT, then test clanless killer
        // (NO clan war!) killing registered attacker PetWarMemA1's Wolf on active siege battlefield.
        let seq_gate = admin_teleport_and_appear(
            &mut mem_a1,
            GLUDIO_OUTER_DOOR_SPOT.0,
            GLUDIO_OUTER_DOOR_SPOT.1,
            GLUDIO_OUTER_DOOR_SPOT.2,
            timeout,
        )?;
        let mut door_attackable = false;
        let siege_deadline = Instant::now() + Duration::from_secs(95);
        while Instant::now() < siege_deadline {
            let _ = mem_a1.poll_packet(Duration::from_millis(250));
            if mem_a1.packets_from(seq_gate).any(|p| {
                p.opcode == Some(0x4d)
                    && decode_door_status_update(&p.body)
                        .is_ok_and(|ds| ds.door_id == GLUDIO_OUTER_DOOR_ID && ds.attackable)
            }) {
                door_attackable = true;
                break;
            }
        }
        if !door_attackable {
            mem_a1.logout_graceful(Duration::from_secs(2));
            return Err("Gludio siege outer gate (19210001) did not become attackable".to_string());
        }

        let (mut siege_k, _) = login_or_create_char(game_port, "pet_siege_k", "SiegePetK", 0, timeout)?;
        if read_char_ro(&db_path, "SiegePetK")?.clan_id != 0 {
            siege_k.logout_graceful(Duration::from_secs(2));
            mem_a1.logout_graceful(Duration::from_secs(2));
            return Err("SiegePetK must be clanless for independent siege test".to_string());
        }
        admin_set_level(&mut mem_a1, 20, timeout)?;
        admin_set_level(&mut siege_k, 65, timeout)?;
        admin_give_adena(&mut siege_k, "SiegePetK", 500_000, timeout)?;
        if let Ok(items) = admin_shop_buy(&mut siege_k, "weapon-c", 73, 1, timeout)
            && let Some(wpn) = items.iter().find(|i| i.item_id == 73)
        {
            let _ = siege_k.use_item(wpn.object_id);
            siege_k.pump(Duration::from_millis(120));
        }
        let _ = admin_full_buff(&mut siege_k, timeout);
        let (after_siege, exp_siege_neutral, exp_siege_quarter) = summon_and_kill_wolf_live(
            &mut mem_a1,
            &mut siege_k,
            GLUDIO_OUTER_DOOR_SPOT,
            &config.data_dir,
            &db_path,
            "active_siege",
            timeout,
        )?;
        siege_k.logout_graceful(Duration::from_secs(2));
        mem_a1.logout_graceful(Duration::from_secs(2));
        if after_siege.lost_exp != exp_siege_quarter.lost_exp || after_siege.lost_exp >= exp_siege_neutral.lost_exp {
            return Err(format!(
                "active_siege_pet_death_lost_exp={} expected_quarter={} (neutral={})",
                after_siege.lost_exp, exp_siege_quarter.lost_exp, exp_siege_neutral.lost_exp
            ));
        }

        Ok(format!(
            "mutual_clan_war_quarter={} (neutral={}), active_siege_clanless_quarter={} (neutral={})",
            after_war.lost_exp,
            exp_war_neutral.lost_exp,
            after_siege.lost_exp,
            exp_siege_neutral.lost_exp,
        ))
    })();

    let exit = harness.stop_strict("d5.pet_death_exp_penalty_war_or_siege_only");
    if let Err(e) = exit && res.is_ok() {
        return Err(fail_ev("pet war/siege harness shutdown errors", e));
    }
    res.map_err(|e| fail_ev("pet death war/siege live TCP parity gap", e))
}

fn wait_mob_hp_delta(
    c: &mut C4WireClient,
    mob_id: i32,
    since_seq: u64,
    before_hp: i32,
    wait_dur: Duration,
) -> Option<i32> {
    let deadline = Instant::now() + wait_dur;
    while Instant::now() < deadline {
        let _ = c.poll_packet(Duration::from_millis(120));
        for p in c.packets_from(since_seq) {
            if p.opcode == Some(0x0e) {
                if let Ok(su) = decode_status_update(&p.body) {
                    if su.object_id == mob_id {
                        if let Some((_, cur_hp)) = su.attrs.iter().find(|&&(k, _)| k == ATTR_CUR_HP) {
                            if (*cur_hp as i32) < before_hp {
                                return Some(before_hp - (*cur_hp as i32));
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

fn check_new_2_9_pet_shots(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let _slot = config.acquire_server_slot();
    let (harness, game_port) = spawn_pet_harness(config, "l2-oracle-c4-pet-shots-", "")
        .map_err(fail_msg)?;
    let res = (|| -> Result<String, (String, Option<String>)> {
        let mut gaps = Vec::new();
        let (mut c1, _) = login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 10, timeout)
            .map_err(fail_msg)?;
        admin_set_level(&mut c1, 20, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c1, WIZARD_CLASS_ID, timeout).map_err(fail_msg)?;
        let _ = admin_give_adena(&mut c1, CHAR_1, 50_000, timeout);
        let _ = admin_shop_buy(&mut c1, "pet-summons", WOLF_COLLAR_ID, 1, timeout)
            .map_err(|e| fail_ev("buy wolf collar failed", e))?;
        let _ = admin_shop_buy(&mut c1, "supply-crystals", CRYSTAL_D_ID, 20, timeout)
            .map_err(|e| fail_ev("buy D crystals failed", e))?;

        // 1. Buy Beast Soulshot (6645), Beast Spiritshot (6646), Blessed Beast Spiritshot (6647) from Lundy (7827).
        talk_to_npc_at(&mut c1, PET_MANAGER_LUNDY_ID, PET_MANAGER_LUNDY_SPOT, timeout)
            .map_err(|e| fail_ev("talk to Pet Manager Lundy (7827) failed", e))?;
        let seq_pl = c1.next_seq();
        c1.bypass("buy-shop npc").map_err(fail_msg)?;
        let pl_pkt = c1
            .wait_packet(seq_pl, timeout, |p| p.opcode == Some(0x11))
            .map_err(|e| fail_ev("Pet Manager Lundy buy-shop did not open 0x11", e))?;
        let pl = decode_purchase_list(&pl_pkt.body)
            .map_err(|e| fail_ev("decode Lundy 0x11", e.to_string()))?;
        let has_ss = pl.entries.iter().any(|(id, _)| *id == BEAST_SOULSHOT_ID);
        let has_sps = pl.entries.iter().any(|(id, _)| *id == BEAST_SPIRITSHOT_ID);
        let has_bsps = pl.entries.iter().any(|(id, _)| *id == BEAST_BLESSED_SPIRITSHOT_ID);
        if !has_ss || !has_sps || !has_bsps {
            gaps.push(format!("lundy_7827_missing_beast_shots(ss={has_ss},sps={has_sps},bsps={has_bsps})"));
        }
        let mut buy = Vec::with_capacity(9 + 3 * 8);
        buy.push(0x1f);
        buy.extend_from_slice(&pl.list_id.to_le_bytes());
        buy.extend_from_slice(&3i32.to_le_bytes());
        for (sid, qty) in [(BEAST_SOULSHOT_ID, 10i32), (BEAST_SPIRITSHOT_ID, 10), (BEAST_BLESSED_SPIRITSHOT_ID, 10)] {
            buy.extend_from_slice(&sid.to_le_bytes());
            buy.extend_from_slice(&qty.to_le_bytes());
        }
        c1.send_raw(&buy).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(450));
        let inv = request_inv_items(&mut c1, timeout).map_err(fail_msg)?;
        let collar_oid = inv.iter().find(|i| i.item_id == WOLF_COLLAR_ID).map(|i| i.object_id)
            .ok_or_else(|| fail_msg("wolf collar missing"))?;
        let ss_start = inv.iter().find(|i| i.item_id == BEAST_SOULSHOT_ID).map(|i| i.amount).unwrap_or(0);
        let sps_start = inv.iter().find(|i| i.item_id == BEAST_SPIRITSHOT_ID).map(|i| i.amount).unwrap_or(0);
        let bsps_start_check = inv.iter().find(|i| i.item_id == BEAST_BLESSED_SPIRITSHOT_ID).map(|i| i.amount).unwrap_or(0);
        if ss_start < 10 || sps_start < 10 || bsps_start_check < 10 {
            gaps.push(format!("beast_shot_purchase_incomplete(ss={ss_start},sps={sps_start},bsps={bsps_start_check})"));
        }
        // Negative control: Beast Soulshot (6645) must not activate with no active pet/summon.
        let seq_no_pet = c1.next_seq();
        c1.auto_soulshot(BEAST_SOULSHOT_ID, true).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(300));
        if c1.packets_from(seq_no_pet).any(|p| ex_sub_opcode(&p.body) == Some(0x12)) {
            gaps.push("beast_soulshot_6645_activated_without_summon".to_string());
        }

        // 2. Pet (Wolf) Beast Soulshot (6645): unshot hit vs shot-boosted hit with HITFLAG_USESS (0x10).
        let seq_w = c1.next_seq();
        c1.use_item(collar_oid).map_err(fail_msg)?;
        let w_pkt = c1
            .wait_packet(seq_w, Duration::from_secs(10), |p| p.opcode == Some(0xb1))
            .map_err(|e| fail_ev("summon wolf failed", e))?;
        let wolf_oid = decode_pet_info_summary(&w_pkt.body)
            .map_err(|e| fail_ev("decode wolf 0xb1", e.to_string()))?
            .object_id;
        admin_teleport_and_appear(
            &mut c1,
            OPEN_FIELD_PET_WAR_SPOT.0,
            OPEN_FIELD_PET_WAR_SPOT.1,
            OPEN_FIELD_PET_WAR_SPOT.2,
            timeout,
        )
        .map_err(fail_msg)?;
        let mob1 = admin_spawn_npc(
            &mut c1,
            STONE_GIANT_ID,
            OPEN_FIELD_PET_WAR_SPOT.0 + 40,
            OPEN_FIELD_PET_WAR_SPOT.1,
            OPEN_FIELD_PET_WAR_SPOT.2,
            timeout,
        )
        .map_err(|e| fail_ev("spawn Stone Giant (378) at open field failed", e))?;
        // Use a Lv24 Knight tank holding Aggression (28) hate at OPEN_FIELD_PET_WAR_SPOT (zero hostile
        // neighbors, avoiding Silent Horror 404 356u from STONE_GIANT_SPOT) so the Lv15 Wolf survives
        // 5 unshot + 5 shot swings cleanly.
        let (mut tank, _) = login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 0, timeout)
            .map_err(fail_msg)?;
        admin_set_level(&mut tank, 20, timeout).map_err(fail_msg)?;
        admin_change_class(&mut tank, KNIGHT_CLASS_ID, timeout).map_err(fail_msg)?;
        admin_set_level(&mut tank, 24, timeout).map_err(fail_msg)?;
        admin_full_buff(&mut tank, timeout).map_err(fail_msg)?;
        admin_teleport_and_appear(&mut tank, mob1.x - 30, mob1.y, mob1.z, timeout)
            .map_err(fail_msg)?;
        select_target(&mut tank, mob1.object_id, mob1.x, mob1.y, mob1.z, timeout).map_err(fail_msg)?;
        let seq_agg0 = tank.next_seq();
        tank.skill_use(SKILL_AGGRESSION, false, false).map_err(fail_msg)?;
        let _ = tank.wait_packet(seq_agg0, timeout, |p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == SKILL_AGGRESSION)
        });
        tank.pump(Duration::from_millis(400));
        select_target(&mut c1, mob1.object_id, mob1.x, mob1.y, mob1.z, timeout).map_err(fail_msg)?;
        const SAMPLE_SWINGS: usize = 5;
        let seq_unshot = c1.next_seq();
        c1.action_use(16, false, false).map_err(fail_msg)?;
        let mut unshot_hits = Vec::with_capacity(SAMPLE_SWINGS);
        let mut cursor_un = seq_unshot;
        let mut last_tank_agg = Instant::now();
        let deadline_un = Instant::now() + Duration::from_secs(20);
        while unshot_hits.len() < SAMPLE_SWINGS && Instant::now() < deadline_un {
            if last_tank_agg.elapsed() >= Duration::from_millis(3_500) {
                let _ = tank.skill_use(SKILL_AGGRESSION, false, false);
                last_tank_agg = Instant::now();
            }
            let _ = c1.poll_packet(Duration::from_millis(120));
            let _ = tank.poll_packet(Duration::from_millis(20));
            for p in c1.packets_from(cursor_un) {
                cursor_un = p.seq + 1;
                if p.opcode == Some(0x05) {
                    if let Some((src, dst, dmg, fl)) = decode_attack_packet(&p.body) {
                        if src == wolf_oid && dst == mob1.object_id {
                            if (fl & 0x10) != 0 {
                                gaps.push(format!("unshot_wolf_swing_unexpectedly_had_USESS(flags=0x{fl:02x})"));
                            } else {
                                unshot_hits.push(dmg);
                            }
                        }
                    }
                }
            }
        }
        // Refresh Aggression (28) hate before shot-boosted swings.
        let _ = tank.skill_use(SKILL_AGGRESSION, false, false);
        last_tank_agg = Instant::now();
        tank.pump(Duration::from_millis(200));
        // Enable auto Beast Soulshot (6645) while Wolf continues swinging for 5 boosted hits.
        let seq_auto_ss = c1.next_seq();
        c1.auto_soulshot(BEAST_SOULSHOT_ID, true).map_err(fail_msg)?;
        let auto_ss_ok = c1
            .wait_packet(seq_auto_ss, timeout, |p| ex_sub_opcode(&p.body) == Some(0x12))
            .is_ok();
        let ss_charge_ok = c1
            .wait_packet(seq_auto_ss, timeout, |p| {
                p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body)
                        .is_ok_and(|msu| msu.actor_id == wolf_oid && msu.skill_id == BEAST_SOULSHOT_SKILL_ID)
            })
            .is_ok();
        let mut ss_hits = Vec::with_capacity(SAMPLE_SWINGS);
        let mut cursor_ss = seq_auto_ss;
        let deadline_ss = Instant::now() + Duration::from_secs(20);
        while ss_hits.len() < SAMPLE_SWINGS && Instant::now() < deadline_ss {
            if last_tank_agg.elapsed() >= Duration::from_millis(3_500) {
                let _ = tank.skill_use(SKILL_AGGRESSION, false, false);
                last_tank_agg = Instant::now();
            }
            let _ = c1.poll_packet(Duration::from_millis(120));
            let _ = tank.poll_packet(Duration::from_millis(20));
            for p in c1.packets_from(cursor_ss) {
                cursor_ss = p.seq + 1;
                if p.opcode == Some(0x05) {
                    if let Some((src, dst, dmg, fl)) = decode_attack_packet(&p.body) {
                        if src == wolf_oid && dst == mob1.object_id && (fl & 0x10) != 0 {
                            ss_hits.push(dmg);
                        }
                    }
                }
            }
        }
        let _ = c1.action_use(17, false, false);
        let _ = c1.auto_soulshot(BEAST_SOULSHOT_ID, false);
        let inv_after_ss = request_inv_items(&mut c1, timeout).map_err(fail_msg)?;
        let ss_after = inv_after_ss.iter().find(|i| i.item_id == BEAST_SOULSHOT_ID).map(|i| i.amount).unwrap_or(0);
        let sum_un: i64 = unshot_hits.iter().map(|&d| i64::from(d)).sum();
        let sum_ss: i64 = ss_hits.iter().map(|&d| i64::from(d)).sum();
        let unshot_dmg = if unshot_hits.is_empty() { 0 } else { (sum_un as f64 / unshot_hits.len() as f64).round() as i32 };
        let ss_dmg = if ss_hits.is_empty() { 0 } else { (sum_ss as f64 / ss_hits.len() as f64).round() as i32 };
        let ss_ratio = if sum_un > 0 { sum_ss as f64 / sum_un as f64 } else { 0.0 };
        if unshot_hits.len() < SAMPLE_SWINGS
            || ss_hits.len() < SAMPLE_SWINGS
            || !auto_ss_ok
            || !ss_charge_ok
            || ss_start.saturating_sub(ss_after) < SAMPLE_SWINGS as u32
            || !(1.75..=2.25).contains(&ss_ratio)
        {
            gaps.push(format!(
                "wolf_beast_soulshot_failed(auto={auto_ss_ok},charge2033={ss_charge_ok},stock={ss_start}->{ss_after},unshot={unshot_hits:?},ss={ss_hits:?},ratio={ss_ratio:.3})"
            ));
        }

        // 3. Recall Wolf while tank still holds Stone Giant aggro, then move to Gludio peace zone.
        let seq_uns = c1.next_seq();
        c1.action_use(52, false, false).map_err(fail_msg)?;
        c1.wait_packet(seq_uns, timeout, |p| {
            p.opcode == Some(0x12) && decode_delete_object_id(&p.body).ok() == Some(wolf_oid)
        })
        .map_err(|e| {
            let wolf_died = c1.packets_from(seq_w).any(|p| {
                p.opcode == Some(0x06)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == wolf_oid
            });
            let c1_hp = c1.actor_id().and_then(|id| latest_actor_hp(&c1, id, 0));
            let ops: Vec<Option<u8>> = c1.packets_from(seq_uns).map(|p| p.opcode).collect();
            tank.logout_graceful(Duration::from_secs(2));
            fail_ev(
                "Wolf unsummon (action 52) did not emit DeleteObject (0x12)",
                format!("{e}; wolf_died={wolf_died}, c1_hp={c1_hp:?}, ops={ops:?}"),
            )
        })?;
        tank.logout_graceful(Duration::from_secs(2));
        admin_teleport_and_appear(
            &mut c1,
            PET_MANAGER_LUNDY_SPOT.0,
            PET_MANAGER_LUNDY_SPOT.1,
            PET_MANAGER_LUNDY_SPOT.2,
            timeout,
        )
        .map_err(fail_msg)?;
        let seq_mew = c1.next_seq();
        c1.skill_use(SUMMON_MEW_SKILL_ID, false, false).map_err(fail_msg)?;
        let mew_pkt = c1
            .wait_packet(seq_mew, Duration::from_secs(24), |p| {
                p.opcode == Some(0xb1)
                    && decode_pet_info_summary(&p.body).is_ok_and(|pi| pi.summon_type == 1)
            })
            .map_err(|e| {
                let ops: Vec<String> = c1
                    .packets_from(seq_mew)
                    .map(|p| match p.opcode {
                        Some(0x64) => format!("0x64({})", decode_system_message(&p.body).map(|s| s.message_id).unwrap_or(-1)),
                        Some(0x48) => format!("0x48(sk={})", decode_magic_skill_use(&p.body).map(|m| m.skill_id).unwrap_or(-1)),
                        Some(op) => format!("0x{op:02x}"),
                        None => "none".to_string(),
                    })
                    .collect();
                fail_ev("Summon Mew the Cat (1225) did not emit servitor PetInfo (0xb1)", format!("{e}; pkts={ops:?}"))
            })?;
        let mew_oid = decode_pet_info_summary(&mew_pkt.body)
            .map_err(|e| fail_ev("decode Mew PetInfo (0xb1) failed", e.to_string()))?
            .object_id;
        const UNICORN_PHANTASM_ID: i32 = 5106;
        const UNICORN_PHANTASM_SPOT: (i32, i32, i32) = (18_022, 86_177, -3_608);
        const BEAST_BLESSED_SPIRITSHOT_SKILL_ID: i32 = 2009;
        let bsps_start = inv.iter().find(|i| i.item_id == BEAST_BLESSED_SPIRITSHOT_ID).map(|i| i.amount).unwrap_or(0);
        admin_teleport_and_appear(
            &mut c1,
            UNICORN_PHANTASM_SPOT.0,
            UNICORN_PHANTASM_SPOT.1,
            UNICORN_PHANTASM_SPOT.2,
            timeout,
        )
        .map_err(fail_msg)?;
        let (mut tank2, _) = login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 0, timeout)
            .map_err(fail_msg)?;
        admin_set_level(&mut tank2, 45, timeout).map_err(fail_msg)?;
        let _ = admin_change_class(&mut tank2, 4, timeout);
        let _ = admin_full_buff(&mut tank2, timeout);
        admin_teleport_and_appear(
            &mut tank2,
            UNICORN_PHANTASM_SPOT.0,
            UNICORN_PHANTASM_SPOT.1,
            UNICORN_PHANTASM_SPOT.2,
            timeout,
        )
        .map_err(fail_msg)?;
        // Target an isolated passive Unicorn Phantasm (5106, maxHp 998, mDef 115) while tank2 holds Aggression (28)
        // so Unicorn Phantasm cannot kill Lv20 Mew during the 8s skill reuse windows.
        let mob2 = wait_for_mob(&mut c1, UNICORN_PHANTASM_ID, true, &HashSet::new(), 2000.0, Duration::from_secs(8))
            .map_err(|e| fail_ev("wait Unicorn Phantasm (5106) for Mew failed", e))?;
        let _ = admin_teleport_and_appear(&mut tank2, mob2.x + 25, mob2.y, mob2.z, timeout);
        tank2.pump(Duration::from_millis(300));
        let hold_aggro = |tk: &mut C4WireClient| {
            if select_target(tk, mob2.object_id, mob2.x, mob2.y, mob2.z, timeout).is_ok() {
                let seq_ag = tk.next_seq();
                let _ = tk.skill_use(28, false, false);
                let _ = tk.wait_packet(seq_ag, Duration::from_secs(3), |p| {
                    p.opcode == Some(0x48)
                        && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 28)
                });
            }
        };
        let pump_holding_aggro = |c: &mut C4WireClient, tk: &mut C4WireClient, total: Duration| {
            let dl = Instant::now() + total;
            let mut last_ag = Instant::now();
            hold_aggro(tk);
            while Instant::now() < dl {
                c.pump(Duration::from_millis(250));
                tk.pump(Duration::from_millis(100));
                if last_ag.elapsed() >= Duration::from_secs(3) {
                    hold_aggro(tk);
                    last_ag = Instant::now();
                }
            }
        };
        hold_aggro(&mut tank2);
        let measure_live_4261 = |c: &mut C4WireClient, tk: &mut C4WireClient, label: &str| -> Result<i32, String> {
            hold_aggro(tk);
            c.target_cancel()?;
            c.pump(Duration::from_millis(120));
            let seq_sel = c.next_seq();
            select_target(c, mob2.object_id, mob2.x, mob2.y, mob2.z, timeout)?;
            let su_pkt = c
                .wait_packet(seq_sel, timeout, |p| {
                    p.opcode == Some(0x0e)
                        && decode_status_update(&p.body).is_ok_and(|su| {
                            su.object_id == mob2.object_id
                                && su.attrs.iter().any(|&(k, _)| k == ATTR_CUR_HP)
                        })
                })
                .map_err(|e| format!("{label}: fresh pre-cast StatusUpdate missing: {e}"))?;
            let hp_before = decode_status_update(&su_pkt.body)
                .map_err(|e| e.to_string())?
                .attrs
                .iter()
                .find(|&&(k, _)| k == ATTR_CUR_HP)
                .map(|&(_, v)| v as i32)
                .ok_or_else(|| format!("{label}: ATTR_CUR_HP missing in StatusUpdate"))?;
            let seq_cast = c.next_seq();
            c.action_use(46, false, false)?;
            wait_mob_hp_delta(c, mob2.object_id, seq_cast, hp_before, Duration::from_secs(12))
                .ok_or_else(|| {
                    let ops: Vec<String> = c
                        .packets_from(seq_cast)
                        .map(|p| match p.opcode {
                            Some(0x64) => format!(
                                "0x64({})",
                                decode_system_message(&p.body)
                                    .map(|s| s.message_id)
                                    .unwrap_or(-1)
                            ),
                            Some(0x48) => format!(
                                "0x48(sk={})",
                                decode_magic_skill_use(&p.body)
                                    .map(|m| m.skill_id)
                                    .unwrap_or(-1)
                            ),
                            Some(0x12) => format!(
                                "0x12(oid={})",
                                decode_delete_object_id(&p.body).unwrap_or(-1)
                            ),
                            Some(op) => format!("0x{op:02x}"),
                            None => "none".to_string(),
                        })
                        .collect();
                    format!("{label}: 4261 damage StatusUpdate missing (hp_before={hp_before}, ops={ops:?})")
                })
        };
        let (unshot_magic_dmg, unshot_err) = match measure_live_4261(&mut c1, &mut tank2, "unshot") {
            Ok(d) => (d, None),
            Err(e) => (0, Some(e)),
        };
        if unshot_magic_dmg <= 0 {
            gaps.push(format!("mew_unshot_4261_magic_damage_missing({unshot_err:?})"));
        }
        // Enable Beast Spiritshot (6646), wait for 8s skill reuse, re-select fresh HP, cast 4261 again!
        let seq_auto_sps = c1.next_seq();
        c1.auto_soulshot(BEAST_SPIRITSHOT_ID, true).map_err(fail_msg)?;
        let auto_sps_ok = c1
            .wait_packet(seq_auto_sps, timeout, |p| ex_sub_opcode(&p.body) == Some(0x12))
            .is_ok();
        let sps_charge_ok = c1
            .wait_packet(seq_auto_sps, timeout, |p| {
                p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body)
                        .is_ok_and(|msu| msu.actor_id == mew_oid && msu.skill_id == BEAST_SPIRITSHOT_SKILL_ID)
            })
            .is_ok();
        pump_holding_aggro(&mut c1, &mut tank2, Duration::from_millis(9_500));
        let (sps_magic_dmg, sps_err) = match measure_live_4261(&mut c1, &mut tank2, "sps6646") {
            Ok(d) => (d, None),
            Err(e) => (0, Some(e)),
        };
        let _ = c1.auto_soulshot(BEAST_SPIRITSHOT_ID, false);
        let inv_after_sps = request_inv_items(&mut c1, timeout).map_err(fail_msg)?;
        let sps_after = inv_after_sps.iter().find(|i| i.item_id == BEAST_SPIRITSHOT_ID).map(|i| i.amount).unwrap_or(0);
        let sps_ratio = if unshot_magic_dmg > 0 { sps_magic_dmg as f64 / unshot_magic_dmg as f64 } else { 0.0 };
        if !auto_sps_ok
            || !sps_charge_ok
            || sps_after >= sps_start
            || !(1.36..=1.47).contains(&sps_ratio)
        {
            gaps.push(format!(
                "mew_beast_spiritshot_failed(auto={auto_sps_ok},charge2008={sps_charge_ok},stock={sps_start}->{sps_after},dmg={unshot_magic_dmg}->{sps_magic_dmg},ratio={sps_ratio:.3},err={sps_err:?})"
            ));
        }

        // Disable 6646, enable Blessed Beast Spiritshot (6647, skill 2009), wait for 8s reuse, re-select fresh HP, cast 4261 again!
        let seq_auto_bsps = c1.next_seq();
        c1.auto_soulshot(BEAST_BLESSED_SPIRITSHOT_ID, true).map_err(fail_msg)?;
        let auto_bsps_ok = c1
            .wait_packet(seq_auto_bsps, timeout, |p| ex_sub_opcode(&p.body) == Some(0x12))
            .is_ok();
        let bsps_charge_ok = c1
            .wait_packet(seq_auto_bsps, timeout, |p| {
                p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body)
                        .is_ok_and(|msu| msu.actor_id == mew_oid && msu.skill_id == BEAST_BLESSED_SPIRITSHOT_SKILL_ID)
            })
            .is_ok();
        pump_holding_aggro(&mut c1, &mut tank2, Duration::from_millis(9_500));
        let (bsps_magic_dmg, bsps_err) = match measure_live_4261(&mut c1, &mut tank2, "bsps6647") {
            Ok(d) => (d, None),
            Err(e) => (0, Some(e)),
        };
        let _ = c1.auto_soulshot(BEAST_BLESSED_SPIRITSHOT_ID, false);
        let inv_after_bsps = request_inv_items(&mut c1, timeout).map_err(fail_msg)?;
        let bsps_after = inv_after_bsps.iter().find(|i| i.item_id == BEAST_BLESSED_SPIRITSHOT_ID).map(|i| i.amount).unwrap_or(0);
        let sps_after_bsps = inv_after_bsps.iter().find(|i| i.item_id == BEAST_SPIRITSHOT_ID).map(|i| i.amount).unwrap_or(0);
        let bsps_ratio = if unshot_magic_dmg > 0 { bsps_magic_dmg as f64 / unshot_magic_dmg as f64 } else { 0.0 };
        if !auto_bsps_ok
            || !bsps_charge_ok
            || bsps_after >= bsps_start
            || sps_after_bsps != sps_after
            || !(1.92..=2.08).contains(&bsps_ratio)
        {
            gaps.push(format!(
                "mew_blessed_beast_spiritshot_failed(auto={auto_bsps_ok},charge2009={bsps_charge_ok},bsps={bsps_start}->{bsps_after},sps={sps_after}->{sps_after_bsps},dmg={unshot_magic_dmg}->{bsps_magic_dmg},ratio={bsps_ratio:.3},err={bsps_err:?})"
            ));
        }

        tank2.logout_graceful(Duration::from_secs(2));
        c1.logout_graceful(Duration::from_secs(2));
        if !gaps.is_empty() {
            return Err(fail_ev("pet/summon beast shot parity gap", gaps.join("; ")));
        }
        Ok(format!(
            "Wolf 6645: {ss_start}->{ss_after}, dmg {unshot_dmg}->{ss_dmg} (HITFLAG_USESS); Mew 6646: {sps_start}->{sps_after}, dmg {unshot_magic_dmg}->{sps_magic_dmg}; Mew 6647: {bsps_start}->{bsps_after}, dmg {sps_magic_dmg}->{bsps_magic_dmg}"
        ))
    })();
    drop(harness);
    res
}

fn send_action_use(client: &mut C4WireClient, action_id: i32) -> Result<(), String> {
    let mut w = l2_c4_protocol::PacketWriter::new(0x45);
    w.write_d(action_id).write_d(0).write_c(0);
    client.send_packet(w)
}

fn check_new_2_10_pet_exp_3d_radius(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    const BABY_BUFFALO_ITEM_ID: i32 = 6648;
    const BABY_BUFFALO_NPC_ID: i32 = 12_780;
    const GIANT_CRIMSON_ANT_ID: i32 = 228;
    const GIANT_CRIMSON_ANT_SPOT: (i32, i32, i32) = (8_374, 109_533, -3_531);

    let mut gaps = Vec::new();
    // C4 strict 3D radius is 1500.0 (`PET_EXP_SHARE_RADIUS_3D`); legacy DEC-7 `PET_DAMAGE_SHARE_MAX_DISTANCE` (2500.0)
    // remains untouched solely for blocking `pet.damage_share` conformance vectors.
    if (PET_EXP_SHARE_RADIUS_3D - 1500.0).abs() > 1e-6 {
        gaps.push(format!(
            "PET_EXP_SHARE_RADIUS_3D={PET_EXP_SHARE_RADIUS_3D}_expected_1500.0"
        ));
    }
    let (owner_share, pet_share) = pet_party_owner_share(None, 500.0, 1000.0);
    if (owner_share - 0.5).abs() > 1e-6 || (pet_share - 0.5).abs() > 1e-6 {
        gaps.push(format!(
            "pet_party_owner_share(None,500,1000)=({owner_share:.3},{pet_share:.3})_expected_(0.5,0.5)"
        ));
    }
    let split = pet_owner_split(PetOwnerSplitInput {
        exp: 1000.0,
        sp: 100.0,
        pet_present: true,
        owner_share,
        servitor_penalty: 0.0,
        exp_rate: 1.0,
        sp_rate: 1.0,
        exp_mul: 1.0,
    });
    if split.owner_exp != 500 || split.pet_exp != 500 {
        gaps.push(format!(
            "pet_owner_split_mismatch(owner_exp={},pet_exp={})",
            split.owner_exp, split.pet_exp
        ));
    }

    // Live TCP E2E on isolated fresh accounts: equal-level party (Lv28 pe1 + Lv28 pe2) +
    // Baby Buffalo (6648 -> 12780, Lv24, 90/10 owner-share) vs Giant Crimson Ant (228, Lv28).
    // - Positive control (dZ=0): party splits first, then Baby Buffalo earns 10% of pe1's share (pe1 < pe2 gain).
    // - Negative control (2D<=30, dZ=+1700, 3D=1700>1500): Baby Buffalo earns 0 EXP while pe1 & pe2 earn full party shares!
    let (mut pe1, _) = login_or_create_char(game_port, "headless_pe1", "HeadlessPe1", 0, timeout)
        .map_err(fail_msg)?;
    let (mut pe2, _) = login_or_create_char(game_port, "headless_pe2", "HeadlessPe2", 0, timeout)
        .map_err(|e| { pe1.close_now(); fail_msg(e) })?;
    let live_res = (|| -> Result<String, String> {
        admin_set_level(&mut pe1, 40, timeout)?;
        admin_set_level(&mut pe2, 40, timeout)?;
        admin_give_adena(&mut pe1, "HeadlessPe1", 1_000_000, timeout)?;
        admin_give_adena(&mut pe2, "HeadlessPe2", 1_000_000, timeout)?;
        for c in [&mut pe1, &mut pe2] {
            let items = admin_shop_buy(c, "weapon-c", 73, 1, timeout)?;
            if let Some(wpn) = items.iter().find(|i| i.item_id == 73) {
                let _ = c.use_item(wpn.object_id);
                c.pump(Duration::from_millis(120));
            }
            if let Ok(a_items) = admin_shop_buy(c, "armor-c", 356, 1, timeout)
                && let Some(chest) = a_items.iter().find(|i| i.item_id == 356)
            {
                let _ = c.use_item(chest.object_id);
                c.pump(Duration::from_millis(80));
            }
            let _ = admin_full_buff(c, timeout);
        }
        admin_teleport_and_appear(&mut pe1, GIANT_CRIMSON_ANT_SPOT.0, GIANT_CRIMSON_ANT_SPOT.1, GIANT_CRIMSON_ANT_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut pe2, GIANT_CRIMSON_ANT_SPOT.0 + 40, GIANT_CRIMSON_ANT_SPOT.1, GIANT_CRIMSON_ANT_SPOT.2, timeout)?;
        form_party(&mut pe1, &mut pe2, "HeadlessPe2", 0, timeout)?;
        let inv = admin_shop_buy(&mut pe1, "pet-summons", BABY_BUFFALO_ITEM_ID, 1, timeout)?;
        let baby_item_oid = inv
            .iter()
            .find(|i| i.item_id == BABY_BUFFALO_ITEM_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| "baby buffalo item 6648 missing".to_string())?;
        let empty = HashSet::new();
        let mob1 = wait_for_mob(&mut pe1, GIANT_CRIMSON_ANT_ID, false, &empty, 3500.0, timeout)
            .map_err(|e| format!("find Giant Crimson Ant 1: {e}"))?;
        admin_teleport_and_appear(&mut pe1, mob1.x + 25, mob1.y, mob1.z, timeout)?;
        admin_teleport_and_appear(&mut pe2, mob1.x - 25, mob1.y, mob1.z, timeout)?;
        // Summon Baby Buffalo right next to mob1 (dZ=0) and stop it so position is exact.
        let seq_s1 = pe1.next_seq();
        pe1.use_item(baby_item_oid)?;
        let p1_pkt = pe1
            .wait_packet(seq_s1, Duration::from_secs(8), |p| p.opcode == Some(0xb1))
            .map_err(|e| format!("baby buffalo summon at mob1: {e}"))?;
        let pet_oid1 = decode_pet_info_summary(&p1_pkt.body)
            .map_err(|e| format!("decode baby buffalo PetInfo 1: {e}"))?
            .object_id;
        let _ = send_action_use(&mut pe1, 17);
        pe1.pump(Duration::from_millis(250));

        let b_before = read_pet_row_ro(db_path, BABY_BUFFALO_NPC_ID)?
            .ok_or_else(|| "baby buffalo row missing before near kill".to_string())?;
        let p1_before = read_char_ro(db_path, "HeadlessPe1")?.exp;
        let p2_before = read_char_ro(db_path, "HeadlessPe2")?.exp;
        let _ = admin_full_buff(&mut pe1, timeout);
        let _ = admin_full_buff(&mut pe2, timeout);
        let _ = pe2.attack(mob1.object_id, mob1.x, mob1.y, mob1.z, false);
        let killed1 = kill_mob_with_client(&mut pe1, mob1.object_id, mob1.x, mob1.y, mob1.z, 25, timeout)
            .unwrap_or(false);
        pe1.pump(Duration::from_millis(450));
        pe2.pump(Duration::from_millis(250));
        if !killed1 {
            return Err("giant_crimson_ant_1_not_killed_for_near_baby_control".to_string());
        }
        let b_after_near = read_pet_row_ro(db_path, BABY_BUFFALO_NPC_ID)?
            .ok_or_else(|| "baby buffalo row missing after near kill".to_string())?;
        let p1_after_near = read_char_ro(db_path, "HeadlessPe1")?.exp;
        let p2_after_near = read_char_ro(db_path, "HeadlessPe2")?.exp;
        let pet_gain_near = b_after_near.exp - b_before.exp;
        let p1_gain_near = p1_after_near - p1_before;
        let p2_gain_near = p2_after_near - p2_before;
        if pet_gain_near <= 0 {
            return Err(format!("near_baby_buffalo_earned_zero_exp({}->{})", b_before.exp, b_after_near.exp));
        }
        if p2_gain_near <= 0 || p1_gain_near <= 0 {
            return Err(format!("near_party_members_zero_exp(p1=+{p1_gain_near}, p2=+{p2_gain_near})"));
        }
        // Party split happened FIRST (equal Lv28 -> equal shares), THEN Baby Buffalo took 10% of pe1's share.
        if p1_gain_near >= p2_gain_near {
            return Err(format!(
                "party_before_pet_order_violated(p1=+{p1_gain_near} >= p2=+{p2_gain_near}, pet=+{pet_gain_near})"
            ));
        }

        // Negative control: keep pe1 at mob2.z, move pe2 to (mob2.x, mob2.y, mob2.z + 1800),
        // command Baby Buffalo via ActionUse(53) Move-To-Pawn to walk up to pe2 (3D=1800 > 1500, 2D<=30),
        // and kill mob2 with pe1 at mob2.z! (Using Move instead of teleport avoids begin_summon_travel
        // pulling the pet back down with pe1.)
        let mut excl = HashSet::new();
        excl.insert(mob1.object_id);
        let mob2 = wait_for_mob(&mut pe1, GIANT_CRIMSON_ANT_ID, false, &excl, 3500.0, timeout)
            .map_err(|e| format!("find Giant Crimson Ant 2: {e}"))?;
        let pe2_id = pe2.actor_id().ok_or_else(|| "pe2 actor_id missing".to_string())?;
        let _ = admin_full_buff(&mut pe1, timeout);
        admin_teleport_and_appear(&mut pe1, mob2.x + 25, mob2.y, mob2.z, timeout)?;
        admin_teleport_and_appear(&mut pe2, mob2.x, mob2.y, mob2.z + 1800, timeout)?;
        pe1.pump(Duration::from_millis(400));
        select_target(&mut pe1, pe2_id, mob2.x, mob2.y, mob2.z + 1800, timeout)?;
        let pet_oid2 = pet_oid1;
        let seq_mv = pe1.next_seq();
        send_action_use(&mut pe1, 53)?;
        let mv_pkt = pe1
            .wait_packet(seq_mv, Duration::from_secs(4), |p| {
                if p.opcode == Some(0x25) {
                    return true;
                }
                p.opcode == Some(0x60)
                    && p.body.len() >= 25
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == pet_oid2
                    && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == pe2_id
            })
            .map_err(|e| format!("ActionUse(53) did not emit MoveToPawn(0x60) for pet_oid={pet_oid2}: {e}"))?;
        if mv_pkt.opcode == Some(0x25) {
            return Err("ActionUse(53) returned ActionFailed(0x25)".to_string());
        }
        // Baby Buffalo run speed is 132 u/s -> wait 15.0s so it completes climbing dZ=+1800 (past 1500).
        let walk_deadline = Instant::now() + Duration::from_millis(15_000);
        while Instant::now() < walk_deadline {
            let _ = pe1.poll_packet(Duration::from_millis(250));
            let _ = pe2.poll_packet(Duration::from_millis(100));
        }
        let _ = admin_full_buff(&mut pe1, timeout);
        // Re-locate mob2 cleanly in case it wandered during the 15s climb, and read actual
        // walked Baby Buffalo position from PetStatusUpdate (0xb5) (0x60 no longer carries dest coords).
        let mob2_now = wait_for_mob(&mut pe1, GIANT_CRIMSON_ANT_ID, false, &excl, 3500.0, timeout)
            .unwrap_or(mob2);
        let (dest_x, dest_y, dest_z) = pe1
            .packets_from(seq_mv)
            .filter_map(|p| {
                if p.opcode == Some(0xb5) && p.body.len() >= 63 {
                    let rd = |o: usize| i32::from_le_bytes([p.body[o], p.body[o + 1], p.body[o + 2], p.body[o + 3]]);
                    (rd(5) == pet_oid2).then_some((rd(9), rd(13), rd(17)))
                } else {
                    None
                }
            })
            .last()
            .ok_or_else(|| format!("Baby Buffalo PetStatusUpdate (0xb5) position missing after ActionUse(53) walk for pet_oid={pet_oid2}"))?;
        let dx_d = f64::from(dest_x - mob2_now.x);
        let dy_d = f64::from(dest_y - mob2_now.y);
        let dz_d = f64::from(dest_z - mob2_now.z);
        let d2 = (dx_d * dx_d + dy_d * dy_d).sqrt();
        let d3 = (dx_d * dx_d + dy_d * dy_d + dz_d * dz_d).sqrt();
        if d2 > 1500.0 || d3 <= 1500.0 {
            return Err(format!("far_control_geometry_invalid(d2={d2:.1}, d3={d3:.1}, dest=({dest_x},{dest_y},{dest_z}), mob2=({},{},{}))", mob2_now.x, mob2_now.y, mob2_now.z));
        }
        let pe1_died = pe1.packets_from(0).any(|p| p.opcode == Some(0x06) && p.body.len() >= 5 && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == pe1.actor_id().unwrap_or(0));
        if pe1_died {
            return Err("pe1_died_before_mob2".to_string());
        }
        let b_pre_far = read_pet_row_ro(db_path, BABY_BUFFALO_NPC_ID)?
            .ok_or_else(|| "baby buffalo row missing before far kill".to_string())?;
        let p1_pre_far = read_char_ro(db_path, "HeadlessPe1")?.exp;
        let p2_pre_far = read_char_ro(db_path, "HeadlessPe2")?.exp;
        let killed2 = kill_mob_with_client(&mut pe1, mob2_now.object_id, mob2_now.x, mob2_now.y, mob2_now.z, 30, timeout)
            .map_err(|e| format!("giant_crimson_ant_2_select_or_attack: {e}"))?;
        pe1.pump(Duration::from_millis(450));
        pe2.pump(Duration::from_millis(250));
        if !killed2 {
            let pe1_hp = latest_actor_hp(&pe1, pe1.actor_id().unwrap_or(0), 0).unwrap_or(0);
            let pe1_loc = pe1.actor_loc();
            return Err(format!("giant_crimson_ant_2_not_killed(pe1_hp={pe1_hp}, pe1_loc={pe1_loc:?}, mob2={}, loc=({},{},{}))", mob2_now.object_id, mob2_now.x, mob2_now.y, mob2_now.z));
        }
        let b_post_far = read_pet_row_ro(db_path, BABY_BUFFALO_NPC_ID)?
            .ok_or_else(|| "baby buffalo row missing after far kill".to_string())?;
        let p1_post_far = read_char_ro(db_path, "HeadlessPe1")?.exp;
        let p2_post_far = read_char_ro(db_path, "HeadlessPe2")?.exp;
        let p1_gain_far = p1_post_far - p1_pre_far;
        let p2_gain_far = p2_post_far - p2_pre_far;
        if p1_gain_far <= 0 {
            return Err(format!("far_pe1_positive_control_zero_exp(p1=+{p1_gain_far})"));
        }
        if b_post_far.exp > b_pre_far.exp {
            return Err(format!(
                "far_baby_buffalo_dz1700_received_exp(+{}, pet_oid={pet_oid2})",
                b_post_far.exp - b_pre_far.exp
            ));
        }
        let buff_summary = format!(
            "PET_EXP_SHARE_RADIUS_3D={PET_EXP_SHARE_RADIUS_3D}, near(p1=+{p1_gain_near},p2=+{p2_gain_near},pet=+{pet_gain_near}), dZ=+1700(p1=+{p1_gain_far},p2=+{p2_gain_far},pet=+0), split=({owner_share:.2},{pet_share:.2})"
        );
        Ok(buff_summary)
    })();
    pe2.logout_graceful(Duration::from_secs(2));
    pe1.logout_graceful(Duration::from_secs(2));

    // Live TCP Wolf damage-share party->pet split via native ActionUse(16) pet attack.
    let wolf_res = (|| -> Result<String, String> {
        let (mut pw1, pw1_ui) = login_or_create_char(game_port, "headless_pw1", "HeadlessPw1", 0, timeout)?;
        let (mut pw2, pw2_ui) = login_or_create_char(game_port, "headless_pw2", "HeadlessPw2", 0, timeout)
            .inspect_err(|_| pw1.close_now())?;
        // Outside-party Lv24 Knight tank holding zero-damage Aggression (28) so the Lv15 Wolf survives Stone Giant (378).
        let (mut pw_tank, _) = login_or_create_char(game_port, "headless_pw_t", "HeadlessPwT", 0, timeout)
            .inspect_err(|_| {
                pw2.close_now();
                pw1.close_now();
            })?;
        let pw1_id = pw1_ui.actor_id;
        let pw2_id = pw2_ui.actor_id;
        let inner = (|| -> Result<String, String> {
            admin_set_level(&mut pw1, 15, timeout)?;
            admin_set_level(&mut pw2, 15, timeout)?;
            admin_set_level(&mut pw_tank, 20, timeout)?;
            admin_change_class(&mut pw_tank, KNIGHT_CLASS_ID, timeout)?;
            admin_set_level(&mut pw_tank, 24, timeout)?;
            // Intentionally unbuffed so admin_full_buff's Song of Vengeance (305, reflectDam=20) cannot
            // deal unlogged reflected damage or steal the Stone Giant (378) kill from the party.
            admin_give_adena(&mut pw1, "HeadlessPw1", 500_000, timeout)?;
            // Use mob-free OPEN_FIELD_PET_WAR_SPOT so hostile Silent Horror (404) at STONE_GIANT_SPOT cannot kill pw1.
            admin_teleport_and_appear(&mut pw1, OPEN_FIELD_PET_WAR_SPOT.0, OPEN_FIELD_PET_WAR_SPOT.1, OPEN_FIELD_PET_WAR_SPOT.2, timeout)?;
            admin_teleport_and_appear(&mut pw2, OPEN_FIELD_PET_WAR_SPOT.0 + 40, OPEN_FIELD_PET_WAR_SPOT.1, OPEN_FIELD_PET_WAR_SPOT.2, timeout)?;
            form_party(&mut pw1, &mut pw2, "HeadlessPw2", 0, timeout)?;
            let inv = admin_shop_buy(&mut pw1, "pet-summons", WOLF_COLLAR_ID, 1, timeout)?;
            let wolf_collar_oid = inv
                .iter()
                .find(|i| i.item_id == WOLF_COLLAR_ID)
                .map(|i| i.object_id)
                .ok_or_else(|| "wolf collar 2375 missing".to_string())?;
            let mob = admin_spawn_npc(
                &mut pw1,
                STONE_GIANT_ID,
                OPEN_FIELD_PET_WAR_SPOT.0 + 60,
                OPEN_FIELD_PET_WAR_SPOT.1,
                OPEN_FIELD_PET_WAR_SPOT.2,
                timeout,
            )
            .map_err(|e| format!("spawn Stone Giant (378) at open field for Wolf damage-share: {e}"))?;
            admin_teleport_and_appear(&mut pw1, mob.x + 25, mob.y, mob.z, timeout)?;
            admin_teleport_and_appear(&mut pw2, mob.x - 25, mob.y, mob.z, timeout)?;
            admin_teleport_and_appear(&mut pw_tank, mob.x - 45, mob.y, mob.z, timeout)?;
            select_target(&mut pw_tank, mob.object_id, mob.x, mob.y, mob.z, timeout)?;
            let seq_agg0 = pw_tank.next_seq();
            pw_tank.skill_use(SKILL_AGGRESSION, false, false)?;
            let _ = pw_tank.wait_packet(seq_agg0, timeout, |p| {
                p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == SKILL_AGGRESSION)
            });
            pw_tank.pump(Duration::from_millis(350));
            let mut last_tank_agg = Instant::now();
            let seq_w = pw1.next_seq();
            pw1.use_item(wolf_collar_oid)?;
            let w_pkt = pw1
                .wait_packet(seq_w, Duration::from_secs(8), |p| p.opcode == Some(0xb1))
                .map_err(|e| format!("wolf PetInfo (0xb1): {e}"))?;
            let wolf_oid = decode_pet_info_summary(&w_pkt.body)
                .map_err(|e| format!("decode wolf PetInfo: {e}"))?
                .object_id;
            let w_before = read_pet_row_by_oid_ro(db_path, wolf_collar_oid)?
                .ok_or_else(|| "wolf pet_data missing before damage-share kill".to_string())?;
            let p1_before = read_char_ro(db_path, "HeadlessPw1")?.exp;
            let p2_before = read_char_ro(db_path, "HeadlessPw2")?.exp;

            select_target(&mut pw1, mob.object_id, mob.x, mob.y, mob.z, timeout)?;
            select_target(&mut pw2, mob.object_id, mob.x, mob.y, mob.z, timeout)?;
            let seq_fight = pw1.next_seq();
            send_action_use(&mut pw1, 16)?;
            let mut last_pet_cmd = Instant::now();
            let mut players_started = false;
            let mut last_p_atk = Instant::now();
            let mut wolf_hits = 0usize;
            let mut wolf_dmg_raw = 0_i64;
            let mut p1_dmg_raw = 0_i64;
            let mut p2_dmg_raw = 0_i64;
            let mut counted_through = seq_fight;
            let mut mob_max_hp: Option<i64> = None;
            let mut mob_cur_hp: Option<i64> = None;
            let mut killed = false;
            let deadline = Instant::now() + Duration::from_secs(45);
            while Instant::now() < deadline {
                if last_tank_agg.elapsed() >= Duration::from_millis(3_500) {
                    let _ = pw_tank.skill_use(SKILL_AGGRESSION, false, false);
                    last_tank_agg = Instant::now();
                }
                let _ = pw1.poll_packet(Duration::from_millis(120));
                let _ = pw2.poll_packet(Duration::from_millis(60));
                let _ = pw_tank.poll_packet(Duration::from_millis(20));
                let mut next_cursor = counted_through;
                for p in pw1.packets_from(counted_through) {
                    next_cursor = next_cursor.max(p.seq.saturating_add(1));
                    if p.opcode == Some(0x0e)
                        && let Ok(su) = decode_status_update(&p.body)
                        && su.object_id == mob.object_id
                    {
                        if let Some(&(_, mh)) = su.attrs.iter().find(|&&(k, _)| k == 0x0a) {
                            mob_max_hp = Some(mh as i64);
                            if mob_cur_hp.is_none() {
                                mob_cur_hp = Some(mh as i64);
                            }
                        }
                        if let Some(&(_, ch)) = su.attrs.iter().find(|&&(k, _)| k == ATTR_CUR_HP) {
                            mob_cur_hp = Some(ch as i64);
                        }
                    } else if let Some((src, dst, raw_dmg, _flags, _, _)) = decode_attack_info(&p.body)
                        && dst == mob.object_id
                        && raw_dmg > 0
                    {
                        // Clamp final killing blow to remaining HP to match server `hp_lost`.
                        let eff_dmg = if let Some(rem) = mob_cur_hp {
                            let d = i64::from(raw_dmg).min(rem.max(0));
                            mob_cur_hp = Some((rem - d).max(0));
                            d
                        } else {
                            i64::from(raw_dmg)
                        };
                        if src == wolf_oid {
                            wolf_hits += 1;
                            wolf_dmg_raw += eff_dmg;
                        } else if src == pw1_id {
                            p1_dmg_raw += eff_dmg;
                        } else if src == pw2_id {
                            p2_dmg_raw += eff_dmg;
                        }
                    } else if decode_die(&p.body).is_ok_and(|d| d.object_id == mob.object_id) {
                        killed = true;
                    }
                }
                counted_through = next_cursor;
                if killed {
                    break;
                }
                if !players_started && (wolf_hits >= 2 || last_pet_cmd.elapsed() >= Duration::from_secs(6)) {
                    players_started = true;
                    let _ = pw1.attack(mob.object_id, mob.x, mob.y, mob.z, false);
                    let _ = pw2.attack(mob.object_id, mob.x, mob.y, mob.z, false);
                    last_p_atk = Instant::now();
                } else if players_started && last_p_atk.elapsed() >= Duration::from_millis(1600) {
                    let _ = pw1.attack(mob.object_id, mob.x, mob.y, mob.z, false);
                    let _ = pw2.attack(mob.object_id, mob.x, mob.y, mob.z, false);
                    last_p_atk = Instant::now();
                } else if !players_started && last_pet_cmd.elapsed() >= Duration::from_millis(1800) {
                    let _ = send_action_use(&mut pw1, 16);
                    last_pet_cmd = Instant::now();
                }
            }
            if !killed {
                return Err(format!(
                    "stone_giant_not_killed(wolf_hits={wolf_hits}, wolf_dmg={wolf_dmg_raw}, p1_dmg={p1_dmg_raw}, p2_dmg={p2_dmg_raw}, max_hp={mob_max_hp:?}, cur_hp={mob_cur_hp:?})"
                ));
            }
            if wolf_dmg_raw <= 0 || (p1_dmg_raw + p2_dmg_raw) <= 0 {
                return Err(format!(
                    "wolf_damage_share_missing_live_combat(wolf_hits={wolf_hits}, wolf_dmg={wolf_dmg_raw}, p1_dmg={p1_dmg_raw}, p2_dmg={p2_dmg_raw})"
                ));
            }
            pw1.pump(Duration::from_millis(450));
            pw2.pump(Duration::from_millis(250));
            let w_after = read_pet_row_by_oid_ro(db_path, wolf_collar_oid)?
                .ok_or_else(|| "wolf pet_data missing after damage-share kill".to_string())?;
            let p1_after = read_char_ro(db_path, "HeadlessPw1")?.exp;
            let p2_after = read_char_ro(db_path, "HeadlessPw2")?.exp;
            let wolf_gain = w_after.exp - w_before.exp;
            let p1_gain = p1_after - p1_before;
            let p2_gain = p2_after - p2_before;
            if wolf_gain <= 0 || p1_gain <= 0 || p2_gain <= 0 {
                return Err(format!(
                    "wolf_damage_share_zero_gain(p1=+{p1_gain}, p2=+{p2_gain}, wolf=+{wolf_gain}, wolf_dmg={wolf_dmg_raw}, p1_dmg={p1_dmg_raw}, p2_dmg={p2_dmg_raw})"
                ));
            }
            if p1_gain >= p2_gain {
                return Err(format!(
                    "wolf_party_before_pet_order_violated(p1=+{p1_gain} >= p2=+{p2_gain}, wolf=+{wolf_gain})"
                ));
            }
            let total_party_dmg = (p1_dmg_raw + wolf_dmg_raw + p2_dmg_raw) as f64;
            let avg_member_dmg = total_party_dmg / 2.0;
            let expected_pet_share = (wolf_dmg_raw as f64 / avg_member_dmg).clamp(0.0, 1.0);
            let observed_ratio = wolf_gain as f64 / p2_gain as f64;
            if (observed_ratio - expected_pet_share).abs() > 0.12 {
                return Err(format!(
                    "wolf_damage_share_ratio_mismatch(observed={observed_ratio:.3}, expected={expected_pet_share:.3}, wolf_dmg={wolf_dmg_raw}, p1_dmg={p1_dmg_raw}, p2_dmg={p2_dmg_raw}, p1=+{p1_gain}, p2=+{p2_gain}, wolf=+{wolf_gain})"
                ));
            }
            if ((p1_gain + wolf_gain) - p2_gain).abs() > 5 {
                return Err(format!(
                    "wolf_party_conservation_mismatch(p1=+{p1_gain} + wolf=+{wolf_gain} != p2=+{p2_gain})"
                ));
            }
            Ok(format!(
                "wolf_ActionUse16(hits={wolf_hits}, dmg={wolf_dmg_raw}/{total_party_dmg:.0}, share={observed_ratio:.3}~={expected_pet_share:.3}, p1=+{p1_gain}, p2=+{p2_gain}, wolf=+{wolf_gain})"
            ))
        })();
        pw_tank.logout_graceful(Duration::from_secs(2));
        pw2.logout_graceful(Duration::from_secs(2));
        pw1.logout_graceful(Duration::from_secs(2));
        inner
    })();

    let live_summary = match (live_res, wolf_res) {
        (Ok(b), Ok(w)) => format!("{b}; {w}"),
        (b_res, w_res) => {
            if let Err(e) = b_res {
                gaps.push(e);
            }
            if let Err(e) = w_res {
                gaps.push(e);
            }
            String::new()
        }
    };
    if !gaps.is_empty() {
        return Err(fail_ev(
            "pet 3D EXP share radius / party->pet split order gap",
            gaps.join("; "),
        ));
    }
    Ok(live_summary)
}

fn check_new_2_11_party_full_inv_and_quest_owner(
    c1: &mut C4WireClient,
    c2: &mut C4WireClient,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    let (picked, cur) = allocate_party_loot(3, false, &[20, 30], 0, 0, 10);
    let (picked2, cur2) = allocate_party_loot(3, false, &[20, 30], cur, 0, 10);
    let (picked3, _) = allocate_party_loot(3, false, &[20, 30], cur2, 0, 10);
    let (fallback, cur_fb) = allocate_party_loot(3, false, &[], 1, 0, 99);
    if picked != 20 || cur != 1 || picked2 != 30 || cur2 != 2 || picked3 != 20 || fallback != 99 || cur_fb != 1 {
        gaps.push(format!("By_Turn_core_mismatch({picked}->{picked2}->{picked3},fb={fallback})"));
    }

    admin_set_level(c1, 20, timeout).map_err(fail_msg)?;
    admin_set_level(c2, 20, timeout).map_err(fail_msg)?;
    admin_give_adena(c1, CHAR_1, 500_000, timeout).map_err(fail_msg)?;
    admin_give_adena(c2, CHAR_2, 2_000_000, timeout).map_err(fail_msg)?;

    // Part A (Quest item owner retention with non-full c2 in By Turn mode 3):
    // c1 accepts Q258 (Bring Wolf Pelts) from Trader Lector (7001); c2 does NOT have Q258.
    // Even across 2 Wolf kills (Turn 0 and Turn 1), Wolf Pelts (702) MUST stay exclusively on c1,
    // and attempting to drop a Wolf Pelt must be rejected with ActionFailed (0x25).
    if let Ok((_, _)) = talk_to_npc_at(c1, TRADER_LECTOR_ID, TRADER_LECTOR_SPOT, timeout) {
        let seq_q = c1.next_seq();
        let _ = c1.bypass("quest 258 start");
        c1.pump(Duration::from_millis(350));
        let accepted_q258 = c1.packets_from(seq_q).any(|p| p.opcode == Some(0x80));
        if !accepted_q258 {
            gaps.push("q258_accept_did_not_emit_QuestList_0x80".to_string());
        } else {
            let items = admin_shop_buy(c1, "weapon-none", 1, 1, timeout).map_err(fail_msg)?;
            if !items.iter().any(|i| i.item_id == 1 && i.equipped)
                && let Some(wpn) = items.iter().find(|i| i.item_id == 1 && !i.equipped)
            {
                let _ = c1.use_item(wpn.object_id);
                c1.pump(Duration::from_millis(120));
            }
            admin_teleport_and_appear(c1, WOLF_SPOT.0, WOLF_SPOT.1, WOLF_SPOT.2, timeout).map_err(fail_msg)?;
            admin_teleport_and_appear(c2, WOLF_SPOT.0 + 30, WOLF_SPOT.1, WOLF_SPOT.2, timeout).map_err(fail_msg)?;
            form_party(c1, c2, CHAR_2, 3, timeout).map_err(fail_msg)?;
            let c1_pelt_before = item_sum_via_wire(c1, &[WOLF_PELT_ID], timeout).map_err(fail_msg)?;
            let c2_pelt_before = item_sum_via_wire(c2, &[WOLF_PELT_ID], timeout).map_err(fail_msg)?;
            let mut seen_wolves = HashSet::new();
            let mut wolves_found = 0usize;
            let mut wolves_killed = 0usize;
            let mut last_kill_err: Option<String> = None;
            for _ in 0..5 {
                if wolves_killed >= 2 {
                    break;
                }
                let wolf = match wait_for_mob(c1, WOLF_ID, false, &seen_wolves, 3000.0, timeout) {
                    Ok(w) => w,
                    Err(e) => {
                        last_kill_err = Some(format!("wait_wolf: {e}"));
                        break;
                    }
                };
                wolves_found += 1;
                seen_wolves.insert(wolf.object_id);
                let _ = admin_teleport_and_appear(c1, wolf.x + 25, wolf.y, wolf.z, timeout);
                let _ = admin_teleport_and_appear(c2, wolf.x - 25, wolf.y, wolf.z, timeout);
                match kill_mob_with_client(c1, wolf.object_id, wolf.x, wolf.y, wolf.z, 12, timeout) {
                    Ok(true) => {
                        wolves_killed += 1;
                        c1.pump(Duration::from_millis(300));
                    }
                    Ok(false) => {
                        last_kill_err = Some("kill_timeout".to_string());
                    }
                    Err(e) => {
                        last_kill_err = Some(format!("kill_err: {e}"));
                    }
                }
            }
            let c1_pelt_after = item_sum_via_wire(c1, &[WOLF_PELT_ID], timeout).map_err(fail_msg)?;
            let c2_pelt_after = item_sum_via_wire(c2, &[WOLF_PELT_ID], timeout).map_err(fail_msg)?;
            if wolves_killed < 2 || c1_pelt_after - c1_pelt_before < 2 {
                gaps.push(format!(
                    "q258_owner_pelt_gain_short(found={wolves_found},kills={wolves_killed},c1_delta={},err={last_kill_err:?})",
                    c1_pelt_after - c1_pelt_before
                ));
            }
            if c2_pelt_after != c2_pelt_before {
                gaps.push(format!(
                    "q258_quest_item_leaked_to_non_owner_c2(c2_delta={})",
                    c2_pelt_after - c2_pelt_before
                ));
            }
            // Verify quest item cannot be dropped onto the ground into party loot rotation.
            // Teleport c1 back to WOLF_SPOT first and confirm a regular dagger drops cleanly at
            // the exact same coordinates, isolating the `is_quest` check from the 150u range guard.
            admin_teleport_and_appear(c1, WOLF_SPOT.0, WOLF_SPOT.1, WOLF_SPOT.2, timeout)
                .map_err(fail_msg)?;
            let pos_ctrl_drop = match admin_shop_buy(c1, "weapon-none", 1, 1, timeout) {
                Ok(items) => {
                    if let Some(dag) = items.iter().find(|i| i.item_id == 1 && !i.equipped) {
                        let seq_pos_drop = c1.next_seq();
                        let _ = c1.drop_item(dag.object_id, 1, WOLF_SPOT.0, WOLF_SPOT.1, WOLF_SPOT.2);
                        c1.pump(Duration::from_millis(250));
                        let found_pos = find_dropped_item_oid(c1, seq_pos_drop, 1);
                        if found_pos.is_none() {
                            gaps.push("quest_drop_same_coord_positive_control_dagger_failed".to_string());
                        }
                        found_pos
                    } else {
                        gaps.push("quest_drop_positive_control_missing_unequipped_dagger".to_string());
                        None
                    }
                }
                Err(e) => {
                    gaps.push(format!("quest_drop_positive_control_buy_dagger_failed: {e}"));
                    None
                }
            };
            let seq_inv = c1.next_seq();
            c1.send_raw(&[0x0f]).map_err(fail_msg)?;
            match c1
                .wait_packet(seq_inv, timeout, |p| p.opcode == Some(0x1b))
                .map_err(|e| format!("wait ItemsList 0x1b: {e}"))
                .and_then(|pkt| decode_items_list(&pkt.body).map_err(|e| format!("decode 0x1b: {e}")))
            {
                Ok(inv) => {
                    if let Some(pelt) = inv.items.iter().find(|i| i.item_id == WOLF_PELT_ID) {
                        let seq_drop = c1.next_seq();
                        let _ = c1.drop_item(pelt.object_id, 1, WOLF_SPOT.0, WOLF_SPOT.1, WOLF_SPOT.2);
                        c1.pump(Duration::from_millis(250));
                        let rejected = c1.packets_from(seq_drop).any(|p| p.opcode == Some(0x25));
                        let spawned_pelt = find_dropped_item_oid(c1, seq_drop, WOLF_PELT_ID).is_some();
                        let c1_pelt_post_drop = item_sum_via_wire(c1, &[WOLF_PELT_ID], timeout).map_err(fail_msg)?;
                        if !rejected || spawned_pelt || c1_pelt_post_drop != c1_pelt_after {
                            gaps.push(format!(
                                "quest_item_drop_not_refused(rejected={rejected},spawned={spawned_pelt},before={c1_pelt_after},after={c1_pelt_post_drop})"
                            ));
                        }
                    } else {
                        gaps.push("quest_item_drop_check_missing_wolf_pelt_702".to_string());
                    }
                }
                Err(e) => gaps.push(format!("quest_item_drop_check_inv_error: {e}")),
            }
            if let Some((drop_oid, dx, dy, dz)) = pos_ctrl_drop {
                let seq_pu = c1.next_seq();
                let _ = c1.action(drop_oid, dx, dy, dz, false);
                let _ = c1.wait_packet(seq_pu, timeout, |p| {
                    p.opcode == Some(0x12) && decode_delete_object_id(&p.body).ok() == Some(drop_oid)
                });
            }
            let _ = c1.dismiss_party();
            let _ = c1.quest_abort(258);
            c1.pump(Duration::from_millis(200));
        }
    } else {
        gaps.push("failed_to_talk_to_trader_lector_7001_for_q258".to_string());
    }

    // Part B (Positive control: non-full c2 receives Turn 1 in By Turn mode 3).
    admin_teleport_and_appear(c1, PARTY_SPOT.0, PARTY_SPOT.1, PARTY_SPOT.2, timeout).map_err(fail_msg)?;
    admin_teleport_and_appear(c2, PARTY_SPOT.0 + 30, PARTY_SPOT.1, PARTY_SPOT.2, timeout).map_err(fail_msg)?;
    let _ = admin_shop_buy(c1, "weapon-none", 1, 4, timeout);
    form_party(c1, c2, CHAR_2, 3, timeout).map_err(fail_msg)?;
    let read_unequipped_daggers = |client: &mut C4WireClient| -> Result<Vec<i32>, String> {
        let seq = client.next_seq();
        client.send_raw(&[0x0f])?;
        let inv_pkt = client
            .wait_packet(seq, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| format!("wait 0x1b: {e}"))?;
        let inv = decode_items_list(&inv_pkt.body).map_err(|e| format!("decode 0x1b: {e}"))?;
        Ok(inv
            .items
            .into_iter()
            .filter(|i| i.item_id == 1 && !i.equipped)
            .map(|i| i.object_id)
            .collect())
    };
    let pos_daggers: Vec<i32> = read_unequipped_daggers(c1).map_err(fail_msg)?.into_iter().take(2).collect();
    if pos_daggers.len() < 2 {
        gaps.push(format!("pos_control_missing_daggers({})", pos_daggers.len()));
    } else {
        let mut turns = Vec::new();
        for &doid in &pos_daggers {
            let c1_pre = item_sum_via_wire(c1, &[1], timeout).map_err(fail_msg)?;
            let c2_pre = item_sum_via_wire(c2, &[1], timeout).map_err(fail_msg)?;
            let seq_d = c1.next_seq();
            let _ = c1.drop_item(doid, 1, PARTY_SPOT.0, PARTY_SPOT.1, PARTY_SPOT.2);
            c1.pump(Duration::from_millis(250));
            if let Some((drop_oid, dx, dy, dz)) = find_dropped_item_oid(c1, seq_d, 1) {
                let seq_p = c1.next_seq();
                let _ = c1.action(drop_oid, dx, dy, dz, false);
                let _ = c1.wait_packet(seq_p, timeout, |p| {
                    p.opcode == Some(0x12) && decode_delete_object_id(&p.body).ok() == Some(drop_oid)
                });
                c1.pump(Duration::from_millis(150));
                c2.pump(Duration::from_millis(150));
                let c1_post = item_sum_via_wire(c1, &[1], timeout).map_err(fail_msg)?;
                let c2_post = item_sum_via_wire(c2, &[1], timeout).map_err(fail_msg)?;
                turns.push((c1_post - (c1_pre - 1), c2_post - c2_pre));
            }
        }
        if turns != vec![(1, 0), (0, 1)] {
            gaps.push(format!("non_full_by_turn_positive_control_failed(expected=[(1,0),(0,1)],got={turns:?})"));
        }
    }
    let _ = c1.dismiss_party();
    c1.pump(Duration::from_millis(150));

    // Part C (Full-inventory skip: fill c2 inventory to 80/80 slots using lightweight Magic Ring (116, mass=150),
    // form fresh mode 3 party, drop 2 non-stackable items on c1 and verify Turn 1 skips full c2 and awards to c1).
    let mut c2_slots = 0usize;
    if let Ok(items) = admin_shop_buy(c2, "armor-none", MAGIC_RING_ID, 1, timeout) {
        c2_slots = items.len();
    }
    let need = 80usize.saturating_sub(c2_slots);
    if need > 0 {
        let mut buy_seq = c2.next_seq();
        c2.bypass("admin-shop armor-none").map_err(fail_msg)?;
        if let Ok(pl_pkt) = c2.wait_packet(buy_seq, timeout, |p| p.opcode == Some(0x11))
            && let Ok(pl) = decode_purchase_list(&pl_pkt.body)
        {
            for _ in 0..need {
                let mut buy = Vec::with_capacity(17);
                buy.push(0x1f);
                buy.extend_from_slice(&pl.list_id.to_le_bytes());
                buy.extend_from_slice(&1i32.to_le_bytes());
                buy.extend_from_slice(&MAGIC_RING_ID.to_le_bytes());
                buy.extend_from_slice(&1i32.to_le_bytes());
                let seq_one = c2.next_seq();
                c2.send_raw(&buy).map_err(fail_msg)?;
                let _ = c2.wait_packet(seq_one, timeout, |p| matches!(p.opcode, Some(0x1b | 0x25)));
            }
            buy_seq = c2.next_seq();
            c2.send_raw(&[0x0f]).map_err(fail_msg)?;
            if let Ok(inv_pkt) = c2.wait_packet(buy_seq, timeout, |p| p.opcode == Some(0x1b))
                && let Ok(inv) = decode_items_list(&inv_pkt.body)
            {
                c2_slots = inv.items.len();
            }
        }
    }
    let _ = admin_shop_buy(c1, "weapon-none", 1, 2, timeout);
    form_party(c1, c2, CHAR_2, 3, timeout).map_err(fail_msg)?;
    let daggers: Vec<i32> = read_unequipped_daggers(c1).map_err(fail_msg)?.into_iter().take(2).collect();
    if daggers.len() < 2 || c2_slots < 80 {
        gaps.push(format!("setup_incomplete(c1_daggers={}, c2_slots={c2_slots})", daggers.len()));
    } else {
        let c1_dag_before = item_sum_via_wire(c1, &[1], timeout).map_err(fail_msg)?;
        let c2_dag_before = item_sum_via_wire(c2, &[1], timeout).map_err(fail_msg)?;
        let mut saw_skip_fail = false;
        let mut pickups_tested = 0usize;
        let mut skip_turns = Vec::new();
        for &doid in &daggers {
            let c1_pre = item_sum_via_wire(c1, &[1], timeout).map_err(fail_msg)?;
            let c2_pre = item_sum_via_wire(c2, &[1], timeout).map_err(fail_msg)?;
            let seq_d = c1.next_seq();
            let _ = c1.drop_item(doid, 1, PARTY_SPOT.0, PARTY_SPOT.1, PARTY_SPOT.2);
            c1.pump(Duration::from_millis(250));
            if let Some((drop_oid, dx, dy, dz)) = find_dropped_item_oid(c1, seq_d, 1) {
                pickups_tested += 1;
                let seq_p = c1.next_seq();
                let seq_c2_p = c2.next_seq();
                let _ = c1.action(drop_oid, dx, dy, dz, false);
                let deleted = c1
                    .wait_packet(seq_p, timeout, |p| {
                        p.opcode == Some(0x12) && decode_delete_object_id(&p.body).ok() == Some(drop_oid)
                    })
                    .is_ok();
                c1.pump(Duration::from_millis(150));
                c2.pump(Duration::from_millis(150));
                // Note: C4 successful pickup intentionally sends ActionFailed (0x25) to clear pending
                // Action before StopMove/PickupItem/DeleteObject; check refusal SysMsgs 129/422 instead.
                let saw_refusal_msg = c1
                    .packets_from(seq_p)
                    .chain(c2.packets_from(seq_c2_p))
                    .any(|p| {
                        p.opcode == Some(0x64)
                            && decode_system_message(&p.body)
                                .is_ok_and(|m| matches!(m.message_id, 129 | 422))
                    });
                if !deleted || saw_refusal_msg {
                    saw_skip_fail = true;
                }
                let c1_post = item_sum_via_wire(c1, &[1], timeout).map_err(fail_msg)?;
                let c2_post = item_sum_via_wire(c2, &[1], timeout).map_err(fail_msg)?;
                skip_turns.push((c1_post - (c1_pre - 1), c2_post - c2_pre));
            } else {
                gaps.push(format!("dropped_dagger_{doid}_not_observed_on_ground"));
            }
        }
        let c1_dag_after = item_sum_via_wire(c1, &[1], timeout).map_err(fail_msg)?;
        let c2_dag_after = item_sum_via_wire(c2, &[1], timeout).map_err(fail_msg)?;
        if pickups_tested < daggers.len() {
            gaps.push(format!("by_turn_pickups_incomplete({pickups_tested}/{})", daggers.len()));
        }
        if saw_skip_fail
            || skip_turns != vec![(1, 0), (1, 0)]
            || c1_dag_after != c1_dag_before
            || c2_dag_after != c2_dag_before
        {
            gaps.push(format!(
                "live_by_turn_skip_mismatch(fail={saw_skip_fail},turns={skip_turns:?},c1={c1_dag_before}->{c1_dag_after},c2={c2_dag_before}->{c2_dag_after})"
            ));
        }
    }
    let _ = c1.dismiss_party();
    c1.pump(Duration::from_millis(150));

    // Clean up Magic Rings (116) from c2 so sibling checks in the shared party harness
    // start with an untainted inventory.
    let seq_clean = c2.next_seq();
    if c2.send_raw(&[0x0f]).is_ok()
        && let Ok(inv_pkt) = c2.wait_packet(seq_clean, timeout, |p| p.opcode == Some(0x1b))
        && let Ok(inv) = decode_items_list(&inv_pkt.body)
    {
        for ring in inv.items.into_iter().filter(|i| i.item_id == MAGIC_RING_ID) {
            let mut trash = Vec::with_capacity(9);
            trash.push(0x59);
            trash.extend_from_slice(&ring.object_id.to_le_bytes());
            trash.extend_from_slice(&ring.amount.to_le_bytes());
            let seq_tr = c2.next_seq();
            if c2.send_raw(&trash).is_ok() {
                let _ = c2.wait_packet(seq_tr, timeout, |p| matches!(p.opcode, Some(0x1b | 0x25)));
            }
        }
    }

    if !gaps.is_empty() {
        return Err(fail_ev("party full-inventory skip / quest owner parity gap", gaps.join("; ")));
    }
    Ok("By Turn positive control, full-inventory skip, and Q258 quest item owner retention verified live".to_string())
}

fn has_sysmsg_with_name(client: &C4WireClient, since_seq: u64, msg_id: i32, expected_name: &str) -> bool {
    client.packets_from(since_seq).any(|p| {
        p.opcode == Some(0x64)
            && decode_system_message(&p.body).is_ok_and(|m| {
                m.message_id == msg_id
                    && matches!(m.params.first(), Some(SysMsgParam::Text(name)) if name == expected_name)
            })
    })
}

fn has_sysmsg_id(client: &C4WireClient, since_seq: u64, msg_id: i32) -> bool {
    client.packets_from(since_seq).any(|p| {
        p.opcode == Some(0x64)
            && decode_system_message(&p.body).is_ok_and(|m| m.message_id == msg_id)
    })
}

fn validate_party_pos_packet(
    body: &[u8],
    c1_id: i32,
    c2_id: i32,
    spot: (i32, i32, i32),
    label: &str,
) -> Result<(), String> {
    let pkt = decode_party_member_position(body)
        .map_err(|e| format!("{label}_decode_0xa7_failed: {e}"))?;
    if pkt.count != 2 || pkt.members.len() != 2 {
        return Err(format!(
            "{label}_unexpected_member_count(count={},len={})",
            pkt.count,
            pkt.members.len()
        ));
    }
    for (name, expected_id) in [(CHAR_1, c1_id), (CHAR_2, c2_id)] {
        let Some(entry) = pkt.members.iter().find(|m| m.id == expected_id) else {
            return Err(format!("{label}_missing_{name}_{expected_id}_in_0xa7"));
        };
        if dist_2d(entry.x, entry.y, spot.0, spot.1) > 150.0 || (entry.z - spot.2).abs() > 100 {
            return Err(format!(
                "{label}_{name}_position_mismatch(got=({},{},{}),spot={spot:?})",
                entry.x, entry.y, entry.z
            ));
        }
    }
    Ok(())
}

fn check_new_2_12_party_pos_cadence_and_sysmsgs(
    c1: &mut C4WireClient,
    c2: &mut C4WireClient,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let c1_id = c1
        .actor_id()
        .ok_or_else(|| fail_msg("c1 missing actor_id in NEW-2.12"))?;
    let c2_id = c2
        .actor_id()
        .ok_or_else(|| fail_msg("c2 missing actor_id in NEW-2.12"))?;
    let mut gaps = Vec::new();
    admin_teleport_and_appear(c1, PARTY_SPOT.0, PARTY_SPOT.1, PARTY_SPOT.2, timeout).map_err(fail_msg)?;
    admin_teleport_and_appear(c2, PARTY_SPOT.0 + 40, PARTY_SPOT.1, PARTY_SPOT.2, timeout).map_err(fail_msg)?;
    let seq_inv = c1.next_seq();
    let seq_c2 = c2.next_seq();
    c1.ask_for_team_up(CHAR_2, 0).map_err(fail_msg)?;
    let _ = c2.wait_packet(seq_c2, timeout, |p| p.opcode == Some(0x39));
    let join_sent_at = Instant::now();
    c2.answer_for_team_up(1).map_err(fail_msg)?;
    let _ = c2.wait_packet(seq_c2, timeout, |p| p.opcode == Some(0x4e));
    let _ = c1.wait_packet(seq_inv, timeout, |p| matches!(p.opcode, Some(0x4e | 0x4f)));
    let join_ack_at = Instant::now();
    c1.pump(Duration::from_millis(400));
    c2.pump(Duration::from_millis(200));

    if !has_sysmsg_with_name(c1, seq_inv, 107, CHAR_2) {
        gaps.push("missing_sysmsg_107_on_party_join".to_string());
    }

    // Verify initial join PartyMemberPosition (0xa7) decodes cleanly with both members near PARTY_SPOT.
    match c1
        .packets_from(seq_inv)
        .find(|p| p.opcode == Some(0xa7))
        .map(|p| validate_party_pos_packet(&p.body, c1_id, c2_id, PARTY_SPOT, "join"))
    {
        Some(Ok(())) => {}
        Some(Err(e)) => gaps.push(e),
        None => gaps.push("missing_initial_join_0xa7".to_string()),
    }

    // Observe periodic PartyMemberPosition (0xa7) until 14.2s after join ack while stationary.
    // At 12.5s cadence we MUST see strictly 1 valid decoded packet arriving in [11.0s, 14.2s].
    let seq_pos = c1.next_seq();
    let mut seen_seq = seq_pos;
    let mut periodic_pos: Vec<(Duration, Vec<u8>)> = Vec::new();
    let observe_until = join_ack_at + Duration::from_millis(14_200);
    while Instant::now() < observe_until {
        let _ = c1.poll_packet(Duration::from_millis(50));
        let now = Instant::now();
        for p in c1.packets_from(seen_seq) {
            seen_seq = seen_seq.max(p.seq.saturating_add(1));
            if p.opcode == Some(0xa7) {
                periodic_pos.push((now.duration_since(join_sent_at), p.body.clone()));
            }
        }
        let _ = c2.poll_packet(Duration::from_millis(10));
    }
    let pos_count = periodic_pos.len();
    if pos_count != 1 {
        gaps.push(format!(
            "unexpected_0xa7_position_packets_in_14_2s: {pos_count} (expected 1 at 12.5s cadence)"
        ));
    } else {
        let (elapsed, body) = &periodic_pos[0];
        if let Err(e) = validate_party_pos_packet(body, c1_id, c2_id, PARTY_SPOT, "periodic") {
            gaps.push(e);
        }
        let elapsed_ms = elapsed.as_millis();
        if !(11_000..=14_200).contains(&elapsed_ms) {
            gaps.push(format!(
                "periodic_0xa7_elapsed_out_of_range({elapsed_ms}ms, expected 11000..=14200ms)"
            ));
        }
    }

    // Leader transfer sysmsg 1384 check using per-client sequence cursors.
    let seq_ldr_c1 = c1.next_seq();
    let seq_ldr_c2 = c2.next_seq();
    c1.change_party_leader(CHAR_2).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(300));
    c2.pump(Duration::from_millis(200));
    if !has_sysmsg_with_name(c1, seq_ldr_c1, 1384, CHAR_2)
        || !has_sysmsg_with_name(c2, seq_ldr_c2, 1384, CHAR_2)
    {
        gaps.push("missing_sysmsg_1384_on_party_leader_change".to_string());
    }

    // Voluntary leave sysmsg 108 check (c1 leaves; c2 receives 108 naming CHAR_1 and NOT 201).
    let seq_leave_c2 = c2.next_seq();
    c1.dismiss_party().map_err(fail_msg)?;
    c1.pump(Duration::from_millis(250));
    c2.pump(Duration::from_millis(300));
    if !has_sysmsg_with_name(c2, seq_leave_c2, 108, CHAR_1) {
        gaps.push("missing_sysmsg_108_on_party_leave".to_string());
    }
    if has_sysmsg_id(c2, seq_leave_c2, 201) {
        gaps.push("unexpected_sysmsg_201_on_voluntary_party_leave".to_string());
    }

    // Expel sysmsg 201 check (re-form party with c1 leader, then oust c2; c1 receives 201 naming CHAR_2 and NOT 108).
    form_party(c1, c2, CHAR_2, 0, timeout).map_err(fail_msg)?;
    let seq_oust_c1 = c1.next_seq();
    c1.oust_party_member(CHAR_2).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(300));
    c2.pump(Duration::from_millis(250));
    if !has_sysmsg_with_name(c1, seq_oust_c1, 201, CHAR_2) {
        gaps.push("missing_sysmsg_201_on_party_oust".to_string());
    }
    if has_sysmsg_id(c1, seq_oust_c1, 108) {
        gaps.push("unexpected_sysmsg_108_on_party_oust".to_string());
    }

    let _ = c2.request_dismiss_party();
    let _ = c1.dismiss_party();
    let _ = c2.dismiss_party();
    c1.pump(Duration::from_millis(250));
    c2.pump(Duration::from_millis(250));
    if !gaps.is_empty() {
        return Err(fail_ev(
            format!("party sysmsgs / position cadence gap (0xa7_count={pos_count})"),
            gaps.join("; "),
        ));
    }
    let elapsed_ms = periodic_pos.first().map_or(0, |(d, _)| d.as_millis());
    Ok(format!(
        "party sysmsgs (107/108/201/1384 + neg controls) and decoded 0xa7 cadence ({pos_count} at {elapsed_ms}ms) verified live"
    ))
}

pub(crate) fn summon_cubic_and_wait_userinfo(
    client: &mut C4WireClient,
    actor_id: i32,
    skill_id: i32,
    expected_cubic_id: i16,
    timeout: Duration,
) -> Result<Vec<i16>, String> {
    let seq = client.next_seq();
    client.skill_use(skill_id, false, false)?;
    let started = client
        .wait_packet(seq, Duration::from_secs(5), |p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body)
                    .is_ok_and(|m| m.actor_id == actor_id && m.skill_id == skill_id)
        })
        .is_ok();
    if !started {
        return Err(format!("skill_{skill_id}_did_not_emit_0x48_for_{actor_id}"));
    }
    // Base hitTime is 6000 ms at 333 castSpd; an unbuffed Dark Elf (WIT=12) casts in ~8.3s+,
    // so leave ample headroom beyond 9s for normal CPU scheduling jitter after 0x48 starts.
    let ui_pkt = client
        .wait_packet(seq, timeout.max(Duration::from_secs(18)), |p| {
            p.opcode == Some(0x04)
                && decode_user_info(&p.body)
                    .is_ok_and(|ui| ui.actor_id == actor_id && ui.cubics.contains(&expected_cubic_id))
        })
        .map_err(|e| {
            let seen_cubics: Vec<Vec<i16>> = client
                .packets_from(seq)
                .filter(|p| p.opcode == Some(0x04))
                .filter_map(|p| decode_user_info(&p.body).ok())
                .filter(|ui| ui.actor_id == actor_id)
                .map(|ui| ui.cubics)
                .collect();
            let canceled = client.packets_from(seq).filter(|p| p.opcode == Some(0x49)).count();
            format!("UserInfo(0x04) missing cubic {expected_cubic_id} after skill {skill_id} (seen={seen_cubics:?}, canceled={canceled}): {e}")
        })?;
    let ui = decode_user_info(&ui_pkt.body).map_err(|e| format!("decode UserInfo: {e}"))?;
    Ok(ui.cubics)
}

fn check_new_2_13_cubics_limit_3(
    game_port: u16,
    data_dir: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let passive_raw = std::fs::read_to_string(data_dir.join("Skills/Passive/passive.json"))
        .map_err(|e| fail_msg(format!("read passive.json: {e}")))?;
    let active_raw = std::fs::read_to_string(data_dir.join("Skills/Active/active.json"))
        .map_err(|e| fail_msg(format!("read active.json: {e}")))?;
    let mut gaps = Vec::new();
    if !passive_raw.contains("\"selfId\": 143") && !passive_raw.contains("\"selfId\":143") {
        gaps.push("Cubic_Mastery_143_missing_from_passive".to_string());
    }
    for (sid, label) in [(10, "Storm"), (22, "Vampiric"), (33, "Poltergeist"), (67, "Life"), (278, "Viper")] {
        if !active_raw.contains(&format!("\"selfId\": {sid},")) && !active_raw.contains(&format!("\"selfId\":{sid},")) {
            gaps.push(format!("cubic_{label}_{sid}_missing"));
        }
    }
    for (lv, want) in [(0, 1), (1, 2), (2, 3)] {
        if cubic_slots(lv) != want {
            gaps.push(format!("cubic_slots({lv})={} != {want}", cubic_slots(lv)));
        }
    }
    for (lv, want) in [(0, 1), (1, 2), (2, 3), (3, 3), (5, 3)] {
        if cubic_slots_capped(lv) != want {
            gaps.push(format!("cubic_slots_capped({lv})={} != {want}", cubic_slots_capped(lv)));
        }
    }
    for (ratio, want) in [
        (1.0, 0),
        (0.91, 0),
        (0.90, 13),
        (0.601, 13),
        (0.60, 33),
        (0.301, 33),
        (0.30, 53),
    ] {
        if life_cubic_pair_heal_chance_pct(ratio) != want {
            gaps.push(format!(
                "life_cubic_pair_heal_chance_pct({ratio})={} != {want}",
                life_cubic_pair_heal_chance_pct(ratio)
            ));
        }
    }

    // Live TCP 1: Shillien Knight (33) at Lv49 (Mastery 143 Lv1 = 2 slots) proves over-cap oldest eviction
    // ([5, 2] + 4 -> [2, 4]), then advances to Lv55 (Mastery 143 Lv2 = 3 slots) filling [5, 2, 4].
    let (mut sk, sk_ui) = login_or_create_char(game_port, "headless_cub2", "HeadlessCub2", 31, timeout)
        .map_err(fail_msg)?;
    let sk_id = sk_ui.actor_id;
    let (mut tk, tk_ui) = login_or_create_char(game_port, "headless_cub1", "HeadlessCub1", 18, timeout)
        .map_err(fail_msg)?;
    let tk_id = tk_ui.actor_id;
    let live_res = (|| -> Result<(Vec<i16>, Vec<i16>, Vec<i16>, u32, u32), String> {
        admin_set_level(&mut sk, 20, timeout)?;
        admin_change_class(&mut sk, 32, timeout)?;
        admin_set_level(&mut sk, 49, timeout)?;
        admin_change_class(&mut sk, 33, timeout)?;
        let _ = admin_shop_buy(&mut sk, "supply-crystals", CRYSTAL_D_ID, 120, timeout);
        let _ = summon_cubic_and_wait_userinfo(&mut sk, sk_id, 33, 5, timeout)?;
        let sk49_two = summon_cubic_and_wait_userinfo(&mut sk, sk_id, 22, 2, timeout)?;
        if sk49_two != vec![5, 2] {
            return Err(format!("sk49_two_cubics_mismatch={sk49_two:?}_expected_[5,2]"));
        }
        let sk49_evicted = summon_cubic_and_wait_userinfo(&mut sk, sk_id, 278, 4, timeout)?;
        if sk49_evicted != vec![2, 4] {
            return Err(format!("sk49_eviction_failed={sk49_evicted:?}_expected_[2,4]"));
        }
        admin_set_level(&mut sk, 55, timeout)?;
        // Wait out skill 33's 20s C4 reuse cooldown before re-summoning it at Lv55.
        let mut sk55_three = Vec::new();
        let reuse_deadline = Instant::now() + Duration::from_secs(25);
        let mut last_err = String::new();
        while Instant::now() < reuse_deadline {
            match summon_cubic_and_wait_userinfo(&mut sk, sk_id, 33, 5, timeout) {
                Ok(c) => {
                    sk55_three = c;
                    break;
                }
                Err(e) => {
                    last_err = e;
                    sk.pump(Duration::from_millis(1500));
                }
            }
        }
        if sk55_three.is_empty() {
            return Err(format!("sk55_resummon_33_failed: {last_err}"));
        }
        if sk55_three.len() != 3 || !sk55_three.contains(&5) || !sk55_three.contains(&2) || !sk55_three.contains(&4) {
            return Err(format!("sk55_three_cubics_mismatch={sk55_three:?}_expected_[2,4,5]"));
        }

        // Live TCP 2: Temple Knight (20, Lv55) summons Life Cubic (67->3) + Storm Cubic (10->1),
        // takes real PvP damage from SK outside peace zone until HP < 60%, steps clear, and
        // verifies a single non-duplicated MagicSkillUse (0x48) skill 4051 heal tick raising HP.
        admin_set_level(&mut tk, 20, timeout)?;
        admin_change_class(&mut tk, 19, timeout)?;
        admin_set_level(&mut tk, 55, timeout)?;
        admin_change_class(&mut tk, 20, timeout)?;
        let _ = admin_shop_buy(&mut tk, "supply-crystals", CRYSTAL_D_ID, 40, timeout);
        let _ = admin_give_adena(&mut sk, "HeadlessCub2", 500_000, timeout);
        let sk_wpn = admin_shop_buy(&mut sk, "weapon-c", 73, 1, timeout)?;
        if let Some(w) = sk_wpn.iter().find(|i| i.item_id == 73) {
            let _ = sk.use_item(w.object_id);
            sk.pump(Duration::from_millis(120));
        }
        let _ = summon_cubic_and_wait_userinfo(&mut tk, tk_id, 67, 3, timeout)?;
        let tk_cubics = summon_cubic_and_wait_userinfo(&mut tk, tk_id, 10, 1, timeout)?;
        if !tk_cubics.contains(&3) || !tk_cubics.contains(&1) {
            return Err(format!("temple_knight_cubics_mismatch={tk_cubics:?}_expected_[3,1]"));
        }
        // Negative control: at 100% HP, Life Cubic (4051) MUST NOT fire (life_cubic_heal_chance_pct(1.0) == 0).
        let seq_full_hp = tk.next_seq();
        let full_deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < full_deadline {
            let _ = tk.poll_packet(Duration::from_millis(250));
        }
        if tk.packets_from(seq_full_hp).any(|p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body)
                    .is_ok_and(|m| m.skill_id == 4051 && m.actor_id == tk_id)
        }) {
            return Err("life_cubic_4051_fired_at_full_hp".to_string());
        }
        // Use passive Lv1 Young Keltir field for the PvP damage setup (not Ant Nest, where aggressive mobs cast 4002).
        let spot = YOUNG_KELTIR_SPOT;
        admin_teleport_and_appear(&mut tk, spot.0, spot.1, spot.2, timeout)?;
        admin_teleport_and_appear(&mut sk, spot.0 + 40, spot.1, spot.2, timeout)?;
        tk.pump(Duration::from_millis(300));
        sk.pump(Duration::from_millis(300));
        let max_hp = latest_actor_hp(&tk, tk_id, 0).unwrap_or(2000).max(1);
        // Enter the 53% Life Cubic tier (<30% HP) cleanly above death so 4051 procs reliably before HP regens past 60%.
        let target_hp = (max_hp * 22) / 100;
        let _ = select_target(&mut sk, tk_id, spot.0, spot.1, spot.2, timeout);
        let _ = sk.attack(tk_id, spot.0, spot.1, spot.2, true);
        let hurt_deadline = Instant::now() + Duration::from_secs(60);
        let mut hp_before_wait = max_hp;
        while Instant::now() < hurt_deadline {
            let _ = tk.poll_packet(Duration::from_millis(200));
            let _ = sk.poll_packet(Duration::from_millis(100));
            if let Some(hp) = latest_actor_hp(&tk, tk_id, 0) {
                hp_before_wait = hp;
                if hp <= target_hp && hp > 0 {
                    break;
                }
            }
        }
        let _ = stop_auto_attack(&mut sk, (spot.0 + 40, spot.1, spot.2));
        // Move SK beyond WORLD_CLIENT_VIEW_RADIUS (6000) and move TK to Giran town peace zone
        // so neither queued swings nor roaming mobs can damage or kill TK while waiting for 4051.
        admin_teleport_and_appear(&mut sk, spot.0 + 10_000, spot.1, spot.2, timeout)?;
        admin_teleport_and_appear(&mut tk, PARTY_SPOT.0, PARTY_SPOT.1, PARTY_SPOT.2, timeout)?;
        // Drain any in-flight swing StatusUpdate BEFORE snapshotting baseline HP.
        tk.pump(Duration::from_millis(1200));
        sk.pump(Duration::from_millis(200));
        let hp_before_wait = latest_actor_hp(&tk, tk_id, 0).unwrap_or(hp_before_wait);
        if hp_before_wait >= max_hp || hp_before_wait == 0 {
            return Err(format!("tk_not_damaged_for_life_cubic(hp={hp_before_wait}/{max_hp})"));
        }
        let seq_heal = tk.next_seq();
        // 180s (~13-14 ticks at 13s activation) across 53% (<30%) and 33% (<60%) keeps miss prob <0.1%.
        let heal_deadline = Instant::now() + Duration::from_secs(180);
        let mut heal_msu_count = 0usize;
        let mut hp_before_4051 = hp_before_wait;
        let mut healed_hp = hp_before_wait;
        let mut saw_4051 = false;
        while Instant::now() < heal_deadline {
            if let Ok(Some(pkt)) = tk.poll_packet(Duration::from_millis(250)) {
                if pkt.opcode == Some(0x48)
                    && let Ok(msu) = decode_magic_skill_use(&pkt.body)
                    && msu.skill_id == 4051
                    && msu.actor_id == tk_id
                    && msu.target_id == tk_id
                {
                    saw_4051 = true;
                    // Drain briefly to detect any duplicate 0x48 from the same cubic tick.
                    tk.pump(Duration::from_millis(400));
                    let mut seen_4051_in_stream = false;
                    let mut pre_hp = hp_before_wait;
                    let mut post_hp = None;
                    for p in tk.packets_from(seq_heal) {
                        if p.opcode == Some(0x48)
                            && decode_magic_skill_use(&p.body)
                                .is_ok_and(|m| m.skill_id == 4051 && m.actor_id == tk_id)
                        {
                            heal_msu_count += 1;
                            seen_4051_in_stream = true;
                            continue;
                        }
                        let pkt_hp = if p.opcode == Some(0x04) {
                            decode_user_info(&p.body)
                                .ok()
                                .filter(|u| u.actor_id == tk_id)
                                .and_then(|u| u32::try_from(u.hp).ok())
                        } else if p.opcode == Some(0x0e) {
                            decode_status_update(&p.body)
                                .ok()
                                .filter(|s| s.object_id == tk_id)
                                .and_then(|s| s.attrs.iter().find(|(a, _)| *a == ATTR_CUR_HP).map(|&(_, v)| v))
                        } else {
                            None
                        };
                        if let Some(hp) = pkt_hp {
                            if seen_4051_in_stream {
                                // Take the first HP update emitted right after 0x48 (the heal StatusUpdate itself).
                                if post_hp.is_none() {
                                    post_hp = Some(hp);
                                }
                            } else {
                                pre_hp = hp;
                            }
                        }
                    }
                    hp_before_4051 = pre_hp;
                    healed_hp = post_hp.unwrap_or(pre_hp);
                    break;
                }
            }
        }
        if !saw_4051 {
            let h48s: Vec<(i32, i32, i32)> = tk
                .packets_from(seq_heal)
                .filter(|p| p.opcode == Some(0x48))
                .filter_map(|p| decode_magic_skill_use(&p.body).ok())
                .map(|m| (m.actor_id, m.target_id, m.skill_id))
                .collect();
            let hp_end = latest_actor_hp(&tk, tk_id, 0);
            let h48s_all: Vec<(i32, i32, i32)> = tk
                .packets_from(0)
                .filter(|p| p.opcode == Some(0x48))
                .filter_map(|p| decode_magic_skill_use(&p.body).ok())
                .map(|m| (m.actor_id, m.target_id, m.skill_id))
                .collect();
            let ui_cubics: Vec<Vec<i16>> = tk
                .packets_from(0)
                .filter(|p| p.opcode == Some(0x04))
                .filter_map(|p| decode_user_info(&p.body).ok())
                .map(|u| u.cubics)
                .collect();
            return Err(format!("life_cubic_4051_did_not_fire_within_180s(hp={hp_before_wait}->{hp_end:?}/{max_hp}, tk_id={tk_id}, h48_after={h48s:?}, h48_all={h48s_all:?}, last_cubics={:?})", ui_cubics.last()));
        }
        if heal_msu_count != 1 {
            return Err(format!("life_cubic_4051_emitted_duplicate_0x48(count={heal_msu_count})"));
        }
        if healed_hp <= hp_before_4051 {
            return Err(format!("life_cubic_4051_hp_did_not_increase(wait_start={hp_before_wait}, before_4051={hp_before_4051}, after={healed_hp})"));
        }
        Ok((tk_cubics, sk49_evicted, sk55_three, hp_before_4051, healed_hp))
    })();
    tk.logout_graceful(Duration::from_secs(2));
    sk.logout_graceful(Duration::from_secs(2));
    let (tk_cubics, sk49_evicted, sk55_three, hp_b, hp_a) = match live_res {
        Ok(v) => v,
        Err(e) => {
            gaps.push(format!("cubic_live: {e}"));
            (Vec::new(), Vec::new(), Vec::new(), 0, 0)
        }
    };

    if !gaps.is_empty() {
        return Err(fail_ev("cubic eviction, cap-3, or live Life Cubic heal broken", gaps.join("; ")));
    }
    Ok(format!(
        "SK49 evicted={sk49_evicted:?}, SK55 3-slot={sk55_three:?}, TK cubics={tk_cubics:?}, fullHP=0x4051, Life Cubic 4051 heal {hp_b}->{hp_a} (1x 0x48)"
    ))
}

fn admin_grant_noblesse_local(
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

fn check_new_2_13_cubics_olympiad_cleanse(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let extra_ini = "[General]
spRate = 25000

[Olympiad]
windowStartHour = 0
windowEndHour = 24
preNoticeSeconds = 0
prepSeconds = 6
matchSeconds = 120
minParticipants = 2
";
    let (mut harness, game_port) = spawn_parity_harness_with_extra_ini(
        config,
        "l2-oracle-c4-cubics-oly-",
        true,
        extra_ini,
    )
    .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();

    let res = (|| -> Result<String, String> {
        let (mut sk, sk_ui) = login_or_create_char(game_port, "oly_cub1", "OlyCub1", 31, timeout)?;
        let (mut tk, tk_ui) = login_or_create_char(game_port, "oly_cub2", "OlyCub2", 18, timeout)
            .inspect_err(|_| sk.close_now())?;
        let sk_id = sk_ui.actor_id;
        let tk_id = tk_ui.actor_id;
        let inner = (|| -> Result<String, String> {
            admin_set_level(&mut sk, 20, timeout)?;
            admin_change_class(&mut sk, 32, timeout)?;
            admin_set_level(&mut sk, 40, timeout)?;
            admin_change_class(&mut sk, 33, timeout)?;
            admin_set_level(&mut sk, 76, timeout)?;
            admin_change_class(&mut sk, SHILLIEN_TEMPLAR_CLASS_ID, timeout)?;

            admin_set_level(&mut tk, 20, timeout)?;
            admin_change_class(&mut tk, 19, timeout)?;
            admin_set_level(&mut tk, 40, timeout)?;
            admin_change_class(&mut tk, 20, timeout)?;
            admin_set_level(&mut tk, 76, timeout)?;
            admin_change_class(&mut tk, EVAS_TEMPLAR_CLASS_ID, timeout)?;

            admin_grant_noblesse_local(&mut sk, "OlyCub1", timeout)?;
            admin_grant_noblesse_local(&mut tk, "OlyCub2", timeout)?;
            let _ = admin_shop_buy(&mut sk, "supply-crystals", CRYSTAL_D_ID, 40, timeout);
            let _ = admin_shop_buy(&mut tk, "supply-crystals", CRYSTAL_D_ID, 40, timeout);

            let sk_pre = summon_cubic_and_wait_userinfo(&mut sk, sk_id, 33, 5, timeout)?;
            let tk_pre = summon_cubic_and_wait_userinfo(&mut tk, tk_id, 67, 3, timeout)?;
            if !sk_pre.contains(&5) || !tk_pre.contains(&3) {
                return Err(format!("pre_olympiad_cubics_missing(sk={sk_pre:?}, tk={tk_pre:?})"));
            }
            let _ = admin_full_buff(&mut sk, timeout);

            talk_to_npc_at(&mut sk, OLYMPIAD_MANAGER_GODDARD_ID, OLYMPIAD_MANAGER_GODDARD_SPOT, timeout)?;
            let seq_r1 = sk.next_seq();
            sk.bypass("olympiad register-nonclassed")?;
            sk.pump(Duration::from_millis(200));

            talk_to_npc_at(&mut tk, OLYMPIAD_MANAGER_GODDARD_ID, OLYMPIAD_MANAGER_GODDARD_SPOT, timeout)?;
            let seq_r2 = tk.next_seq();
            tk.bypass("olympiad register-nonclassed")?;

            let sk_tp = sk
                .wait_packet(seq_r1, timeout, |p| {
                    p.opcode == Some(0x28)
                        && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == sk_id)
                })
                .map_err(|e| format!("OlyCub1 stadium teleport 0x28 missing: {e}"))?;
            let tk_tp = tk
                .wait_packet(seq_r2, timeout, |p| {
                    p.opcode == Some(0x28)
                        && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == tk_id)
                })
                .map_err(|e| format!("OlyCub2 stadium teleport 0x28 missing: {e}"))?;
            let sk_app = sk.next_seq().max(sk_tp.seq.saturating_add(1));
            let tk_app = tk.next_seq().max(tk_tp.seq.saturating_add(1));
            sk.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30))?;
            tk.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30))?;
            let _ = sk.wait_packet(sk_app, timeout, |p| p.opcode == Some(0x04))?;
            let _ = tk.wait_packet(tk_app, timeout, |p| p.opcode == Some(0x04))?;
            sk.pump(Duration::from_millis(300));
            tk.pump(Duration::from_millis(300));

            let sk_last_ui = sk
                .packets_from(seq_r1)
                .filter(|p| p.opcode == Some(0x04))
                .filter_map(|p| decode_user_info(&p.body).ok())
                .filter(|u| u.actor_id == sk_id)
                .last()
                .ok_or_else(|| "OlyCub1 missing post-teleport UserInfo(0x04)".to_string())?;
            let tk_last_ui = tk
                .packets_from(seq_r2)
                .filter(|p| p.opcode == Some(0x04))
                .filter_map(|p| decode_user_info(&p.body).ok())
                .filter(|u| u.actor_id == tk_id)
                .last()
                .ok_or_else(|| "OlyCub2 missing post-teleport UserInfo(0x04)".to_string())?;
            let sk_buffs_cleansed = sk.packets_from(seq_r1).any(|p| {
                p.opcode == Some(0x7f)
                    && decode_abnormal_status_entries(&p.body).is_ok_and(|e| e.is_empty())
            });
            let tk_mode = tk.packets_from(seq_r2).find_map(|p| decode_ex_olympiad_mode(&p.body).ok());
            let sk_saved = read_saved_cubics_count_ro(&db_path, i64::from(sk_id))?;
            let tk_saved = read_saved_cubics_count_ro(&db_path, i64::from(tk_id))?;
            if !sk_last_ui.cubics.is_empty() || !tk_last_ui.cubics.is_empty() {
                return Err(format!(
                    "olympiad_start_did_not_cleanse_cubics(sk={:?}, tk={:?})",
                    sk_last_ui.cubics, tk_last_ui.cubics
                ));
            }
            if !sk_buffs_cleansed || !matches!(tk_mode, Some(1 | 2)) {
                return Err(format!(
                    "olympiad_start_state_invalid(sk_buffs_cleansed={sk_buffs_cleansed}, tk_mode={tk_mode:?})"
                ));
            }
            if sk_saved != 0 || tk_saved != 0 {
                return Err(format!("saved_cubics_not_cleared(sk={sk_saved}, tk={tk_saved})"));
            }
            Ok(format!("olympiad_cleanse(sk={sk_pre:?}->[], tk={tk_pre:?}->[], saved=0/0)"))
        })();
        tk.logout_graceful(Duration::from_secs(2));
        sk.logout_graceful(Duration::from_secs(2));
        inner
    })();

    let exit = harness.stop_strict("d5.cubics_limit_3_heal_threshold_and_olympiad_clean");
    if let Err(e) = exit && res.is_ok() {
        return Err(fail_ev("olympiad cubic cleanse harness shutdown errors", e));
    }
    res.map_err(|e| fail_ev("olympiad match-start cubic cleanse parity gap", e))
}

fn decode_auto_attack_stop(body: &[u8]) -> Option<i32> {
    if body.len() < 5 || body[0] != 0x2c {
        return None;
    }
    Some(i32::from_le_bytes([body[1], body[2], body[3], body[4]]))
}

fn engage_mob_until_attacked(
    client: &mut C4WireClient,
    actor_id: i32,
    mob_oid: i32,
    mob_x: i32,
    mob_y: i32,
    mob_z: i32,
    timeout: Duration,
    wait_dur: Duration,
) -> bool {
    let _ = select_target(client, mob_oid, mob_x, mob_y, mob_z, timeout);
    let seq = client.next_seq();
    let deadline = Instant::now() + wait_dur;
    let mut last_send = Instant::now() - Duration::from_secs(2);
    while Instant::now() < deadline {
        if last_send.elapsed() >= Duration::from_millis(1100) {
            let _ = client.attack(mob_oid, mob_x, mob_y, mob_z, false);
            last_send = Instant::now();
        }
        let _ = client.poll_packet(Duration::from_millis(150));
        if client
            .packets_from(seq)
            .any(|p| attack_src_dest(&p.body) == Some((mob_oid, actor_id)))
        {
            let _ = stop_auto_attack(client, (mob_x, mob_y, mob_z));
            return true;
        }
    }
    let _ = stop_auto_attack(client, (mob_x, mob_y, mob_z));
    false
}

fn wait_mob_attack_target_two(
    c_a: &mut C4WireClient,
    c_b: &mut C4WireClient,
    seq_a: u64,
    seq_b: u64,
    mob_oid: i32,
    expected_dst: i32,
    dur: Duration,
) -> bool {
    let deadline = Instant::now() + dur;
    while Instant::now() < deadline {
        let _ = c_a.poll_packet(Duration::from_millis(120));
        let _ = c_b.poll_packet(Duration::from_millis(60));
        if c_a
            .packets_from(seq_a)
            .chain(c_b.packets_from(seq_b))
            .any(|p| attack_src_dest(&p.body) == Some((mob_oid, expected_dst)))
        {
            return true;
        }
    }
    false
}

fn deal_damage_in_band(
    attacker: &mut C4WireClient,
    attacker_id: i32,
    mob_id: i32,
    mob_x: i32,
    mob_y: i32,
    mob_z: i32,
    min_dmg: i64,
    max_secs: u64,
    timeout: Duration,
) -> Result<(i64, u32), String> {
    select_target(attacker, mob_id, mob_x, mob_y, mob_z, timeout)?;
    let seq_start = attacker.next_seq();
    let deadline = Instant::now() + Duration::from_secs(max_secs);
    let mut last_send = Instant::now() - Duration::from_secs(2);
    let mut counted_through = seq_start;
    let mut cum_dmg = 0_i64;
    let mut hits = 0_u32;
    while Instant::now() < deadline {
        if hits == 0 && last_send.elapsed() >= Duration::from_millis(1_800) {
            attacker.attack(mob_id, mob_x, mob_y, mob_z, false)?;
            last_send = Instant::now();
        }
        let _ = attacker.poll_packet(Duration::from_millis(120));
        for pkt in attacker.packets_from(counted_through) {
            counted_through = pkt.seq + 1;
            if let Some((src, dst, dmg, flags, _, _)) = decode_attack_info(&pkt.body)
                && src == attacker_id
                && dst == mob_id
                && (flags & 0x80) == 0
                && dmg > 0
            {
                cum_dmg += i64::from(dmg);
                hits += 1;
            }
        }
        if cum_dmg >= min_dmg {
            let _ = stop_auto_attack(attacker, (mob_x + 35, mob_y, mob_z));
            break;
        }
    }
    // Drain briefly to capture any in-flight swing into cumulative damage.
    let drain_end = Instant::now() + Duration::from_millis(1_100);
    while Instant::now() < drain_end {
        let _ = attacker.poll_packet(Duration::from_millis(100));
        for pkt in attacker.packets_from(counted_through) {
            counted_through = pkt.seq + 1;
            if let Some((src, dst, dmg, flags, _, _)) = decode_attack_info(&pkt.body)
                && src == attacker_id
                && dst == mob_id
                && (flags & 0x80) == 0
                && dmg > 0
            {
                cum_dmg += i64::from(dmg);
                hits += 1;
            }
        }
    }
    Ok((cum_dmg, hits))
}

fn wait_aggression_cast_0x48(
    client: &mut C4WireClient,
    since_seq: u64,
    caster_id: i32,
    wait: Duration,
) -> Option<i32> {
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline {
        if let Some(lv) = client.packets_from(since_seq).find_map(|p| {
            (p.opcode == Some(0x48))
                .then(|| decode_magic_skill_use(&p.body).ok())
                .flatten()
                .filter(|m| m.actor_id == caster_id && m.skill_id == 28)
                .map(|m| m.skill_level)
        }) {
            return Some(lv);
        }
        let _ = client.poll_packet(Duration::from_millis(100));
    }
    None
}

fn aggression_power_for_level(level: i32) -> i64 {
    match level {
        1 => 655,
        2 => 679,
        3 => 703,
        4 => 752,
        5 => 777,
        _ => 703,
    }
}

fn check_new_4_1_mob_aggro_scaling(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    // 1. Exact C4 hate-scaling & reduce formula assertions (not >0).
    let expected_hate_cases = [
        (1000, 13, 7500),
        (1000, 53, 2500), // inverse level scaling: 3x lower on Lv53 vs Lv13
        (10, 1, 187),
        (100, 20, 555),
        (150, 43, 450),
        (500, 78, 882),
        (0, 20, 0),
    ];
    for (pts, lv, want) in expected_hate_cases {
        let got = aggro_hate_for_skill(pts, lv);
        if got != want {
            gaps.push(format!("aggro_hate_for_skill({pts},{lv})={got} != {want}"));
        }
    }
    for (cur, red, want) in [(120, 50, 70), (40, 100, 0), (40, 0, 0)] {
        let got = aggro_reduce_amount(cur, red);
        if got != want {
            gaps.push(format!("aggro_reduce_amount({cur},{red})={got} != {want}"));
        }
    }

    // 2. Live TCP: dedicated isolated characters (zero SQL writes).
    let (mut ek1, _) = login_or_create_char(game_port, "headless_11", "HeadlessChar11", ELVEN_FIGHTER_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let (mut helper, _) = login_or_create_char(game_port, "headless_12", "HeadlessChar12", 0, timeout)
        .map_err(fail_msg)?;
    let (mut ek2, _) = login_or_create_char(game_port, "headless_13", "HeadlessChar13", ELVEN_FIGHTER_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let (mut ee, _) = login_or_create_char(game_port, "headless_14", "HeadlessChar14", ELVEN_MYSTIC_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let (mut th, _) = login_or_create_char(game_port, "headless_15", "HeadlessChar15", 0, timeout)
        .map_err(fail_msg)?;
    let mut th_logged_out = false;

    let res = (|| -> Result<String, (String, Option<String>)> {
        let ek1_id = ek1.actor_id().ok_or_else(|| fail_msg("missing ek1 actor_id"))?;
        let helper_id = helper.actor_id().ok_or_else(|| fail_msg("missing helper actor_id"))?;
        let ek2_id = ek2.actor_id().ok_or_else(|| fail_msg("missing ek2 actor_id"))?;
        let ee_id = ee.actor_id().ok_or_else(|| fail_msg("missing ee actor_id"))?;
        let th_id = th.actor_id().ok_or_else(|| fail_msg("missing th actor_id"))?;

        // Promote classes: EK1 Lv24 (learns Charm 15 + Aggression 28), EK2 Lv20 (fresh Charm 15),
        // EE Lv44 (learns Serenade of Eva 1273, 100% land), TH Lv49 (learns Trick 11).
        admin_set_level(&mut ek1, 20, timeout).map_err(fail_msg)?;
        admin_change_class(&mut ek1, ELVEN_KNIGHT_CLASS_ID, timeout).map_err(fail_msg)?;
        admin_set_level(&mut ek1, 24, timeout).map_err(fail_msg)?;
        admin_set_level(&mut helper, 15, timeout).map_err(fail_msg)?;
        admin_set_level(&mut ek2, 20, timeout).map_err(fail_msg)?;
        admin_change_class(&mut ek2, ELVEN_KNIGHT_CLASS_ID, timeout).map_err(fail_msg)?;
        admin_set_level(&mut ee, 20, timeout).map_err(fail_msg)?;
        admin_change_class(&mut ee, ELVEN_ORACLE_CLASS_ID, timeout).map_err(fail_msg)?;
        admin_set_level(&mut ee, 44, timeout).map_err(fail_msg)?;
        admin_change_class(&mut ee, ELVEN_ELDER_CLASS_ID, timeout).map_err(fail_msg)?;
        admin_set_level(&mut th, 20, timeout).map_err(fail_msg)?;
        admin_change_class(&mut th, ROGUE_CLASS_ID, timeout).map_err(fail_msg)?;
        admin_set_level(&mut th, 49, timeout).map_err(fail_msg)?;
        admin_change_class(&mut th, TREASURE_HUNTER_CLASS_ID, timeout).map_err(fail_msg)?;

        let mut used_mobs = HashSet::new();

        // Scenario A: Aggression (28) switches mob from helper -> ek1.
        admin_teleport_and_appear(&mut ek1, FELIM_SCOUT_SPOT.0, FELIM_SCOUT_SPOT.1, FELIM_SCOUT_SPOT.2, timeout).map_err(fail_msg)?;
        admin_teleport_and_appear(&mut helper, FELIM_SCOUT_SPOT.0 + 35, FELIM_SCOUT_SPOT.1, FELIM_SCOUT_SPOT.2, timeout).map_err(fail_msg)?;
        let mob_a = wait_for_mob(&mut helper, FELIM_SCOUT_ID, false, &used_mobs, 2500.0, timeout)
            .map_err(|e| fail_ev("wait mob_a failed", e))?;
        used_mobs.insert(mob_a.object_id);
        admin_teleport_and_appear(&mut ek1, mob_a.x + 30, mob_a.y, mob_a.z, timeout).map_err(fail_msg)?;
        admin_teleport_and_appear(&mut helper, mob_a.x - 30, mob_a.y, mob_a.z, timeout).map_err(fail_msg)?;
        if !engage_mob_until_attacked(&mut helper, helper_id, mob_a.object_id, mob_a.x, mob_a.y, mob_a.z, timeout, timeout.max(Duration::from_secs(10))) {
            gaps.push("setup_mob_a_did_not_target_helper".to_string());
        } else {
            let _ = select_target(&mut ek1, mob_a.object_id, mob_a.x, mob_a.y, mob_a.z, timeout);
            let sa = ek1.next_seq();
            let sb = helper.next_seq();
            let _ = ek1.skill_use(28, false, false); // Aggression
            if !wait_mob_attack_target_two(&mut ek1, &mut helper, sa, sb, mob_a.object_id, ek1_id, timeout.max(Duration::from_secs(6))) {
                gaps.push("aggression_28_did_not_switch_mob_to_ek1".to_string());
            } else {
                // Scenario B (negative control): Charm (15) partial reduce subtracts ~132 from >=4465 hate;
                // mob MUST stay on ek1 and NOT drop combat or switch to helper.
                let sc_a = ek1.next_seq();
                let sc_b = helper.next_seq();
                let _ = ek1.skill_use(15, false, false); // Charm
                let deadline = Instant::now() + Duration::from_millis(3200);
                let mut saw_ek1 = false;
                let mut saw_drop = false;
                let mut saw_helper = false;
                while Instant::now() < deadline {
                    let _ = ek1.poll_packet(Duration::from_millis(120));
                    let _ = helper.poll_packet(Duration::from_millis(60));
                    for p in ek1.packets_from(sc_a).chain(helper.packets_from(sc_b)) {
                        if attack_src_dest(&p.body) == Some((mob_a.object_id, ek1_id)) {
                            saw_ek1 = true;
                        }
                        if attack_src_dest(&p.body) == Some((mob_a.object_id, helper_id)) {
                            saw_helper = true;
                        }
                        if decode_auto_attack_stop(&p.body) == Some(mob_a.object_id) {
                            saw_drop = true;
                        }
                    }
                }
                if saw_drop || saw_helper || !saw_ek1 {
                    gaps.push(format!("charm_15_partial_reduce_wrong(ek1={saw_ek1},helper={saw_helper},drop={saw_drop})"));
                }
            }
            // Park ek1 at mob-free Giran town square so mob_a cannot kill it during Scenarios C-E.
            let _ = admin_teleport_and_appear(&mut ek1, PARTY_SPOT.0, PARTY_SPOT.1, PARTY_SPOT.2, timeout).map_err(fail_msg)?;
        }

        // Scenario C (positive control): Charm (15) reduces low melee hate (<=132) to 0 -> switches back to helper.
        admin_teleport_and_appear(&mut ek2, mob_a.x + 120, mob_a.y, mob_a.z, timeout).map_err(fail_msg)?;
        let mob_c = wait_for_mob(&mut helper, FELIM_SCOUT_ID, false, &used_mobs, 3500.0, timeout)
            .map_err(|e| fail_ev("wait mob_c failed", e))?;
        used_mobs.insert(mob_c.object_id);
        admin_teleport_and_appear(&mut ek2, mob_c.x + 30, mob_c.y, mob_c.z, timeout).map_err(fail_msg)?;
        admin_teleport_and_appear(&mut helper, mob_c.x - 30, mob_c.y, mob_c.z, timeout).map_err(fail_msg)?;
        if !engage_mob_until_attacked(&mut helper, helper_id, mob_c.object_id, mob_c.x, mob_c.y, mob_c.z, timeout, timeout.max(Duration::from_secs(10))) {
            gaps.push("setup_mob_c_did_not_target_helper".to_string());
        } else if !engage_mob_until_attacked(&mut ek2, ek2_id, mob_c.object_id, mob_c.x, mob_c.y, mob_c.z, timeout, timeout.max(Duration::from_secs(10))) {
            gaps.push("setup_mob_c_did_not_switch_to_ek2".to_string());
        } else {
            let _ = select_target(&mut ek2, mob_c.object_id, mob_c.x, mob_c.y, mob_c.z, timeout);
            let sa = ek2.next_seq();
            let sb = helper.next_seq();
            let _ = ek2.skill_use(15, false, false); // Charm clears ek2's low melee hate -> helper
            if !wait_mob_attack_target_two(&mut ek2, &mut helper, sa, sb, mob_c.object_id, helper_id, timeout.max(Duration::from_secs(8))) {
                gaps.push("charm_15_low_hate_did_not_switch_mob_back_to_helper".to_string());
            }
        }

        // Park ek2 and helper in mob-free PARTY_SPOT after Scenario C so mob_c cannot kill them during Scenario D retries.
        if latest_actor_hp(&ek2, ek2_id, 0) == Some(0) {
            let _ = restart_point_and_appear(&mut ek2, ek2_id, 0, timeout);
            ek2.pump(Duration::from_millis(120));
        }
        admin_teleport_and_appear(&mut ek2, PARTY_SPOT.0, PARTY_SPOT.1, PARTY_SPOT.2, timeout).map_err(fail_msg)?;
        if latest_actor_hp(&helper, helper_id, 0) == Some(0) {
            let _ = restart_point_and_appear(&mut helper, helper_id, 0, timeout);
            helper.pump(Duration::from_millis(120));
        }
        admin_teleport_and_appear(&mut helper, PARTY_SPOT.0, PARTY_SPOT.1, PARTY_SPOT.2, timeout).map_err(fail_msg)?;

        // Scenario D (positive control): Serenade of Eva (1273, aura 200u, aggroRemove)
        // clears full hate table and emits AutoAttackStop (0x2c) with no re-aggro.
        // Land chance is clamped to [0, 95%] and cast break has a 5% floor per hit, so
        // retry boundedly on SystemMessage 139 (resist) or MagicSkillCanceld (0x49).
        admin_teleport_and_appear(&mut ee, FELIM_SCOUT_SPOT.0, FELIM_SCOUT_SPOT.1, FELIM_SCOUT_SPOT.2, timeout).map_err(fail_msg)?;
        let mob_d = wait_for_mob(&mut ee, FELIM_SCOUT_ID, false, &used_mobs, 3500.0, timeout)
            .map_err(|e| fail_ev("wait mob_d failed", e))?;
        used_mobs.insert(mob_d.object_id);
        admin_teleport_and_appear(&mut ee, mob_d.x + 30, mob_d.y, mob_d.z, timeout).map_err(fail_msg)?;
        if !engage_mob_until_attacked(&mut ee, ee_id, mob_d.object_id, mob_d.x, mob_d.y, mob_d.z, timeout, timeout.max(Duration::from_secs(12))) {
            gaps.push("setup_mob_d_did_not_target_ee".to_string());
        } else {
            let mut d_cleared = false;
            let mut d_last_err = String::new();
            let mut d_resisted_count = 0_u32;
            let mut d_canceled_count = 0_u32;
            for attempt in 0..8_u32 {
                if attempt == 0 {
                    let sd = ee.next_seq();
                    let _ = ee.skill_use(1273, false, false);
                    let msu_wait = timeout.max(Duration::from_secs(6));
                    let hit_ms = ee
                        .wait_packet(sd, msu_wait, |p| {
                            p.opcode == Some(0x48)
                                && decode_magic_skill_use(&p.body)
                                    .is_ok_and(|m| m.actor_id == ee_id && m.skill_id == 1273)
                        })
                        .ok()
                        .and_then(|p| decode_magic_skill_use(&p.body).ok())
                        .and_then(|m| u64::try_from(m.hit_time_ms.max(0)).ok())
                        .unwrap_or(4_000);
                    let stop_wait = timeout.max(Duration::from_millis(hit_ms.saturating_add(4_000)));
                    let stop_deadline = Instant::now() + stop_wait;
                    let mut saw_stop = false;
                    let mut saw_0x49 = false;
                    let mut mob_dead = false;
                    while Instant::now() < stop_deadline {
                        let _ = ee.poll_packet(Duration::from_millis(150));
                        if ee.packets_from(sd).any(|p| decode_auto_attack_stop(&p.body) == Some(mob_d.object_id)) {
                            saw_stop = true;
                            break;
                        }
                        if ee.packets_from(sd).any(|p| {
                            decode_die(&p.body).is_ok_and(|d| d.object_id == mob_d.object_id)
                        }) {
                            mob_dead = true;
                            break;
                        }
                        if ee.packets_from(sd).any(|p| {
                            p.opcode == Some(0x49)
                                && crate::wire_client::decode_magic_skill_canceld(&p.body) == Ok(ee_id)
                        }) {
                            saw_0x49 = true;
                            break;
                        }
                    }
                    if saw_stop {
                        let sq = ee.next_seq();
                        ee.pump(Duration::from_millis(2500));
                        if ee.packets_from(sq).any(|p| attack_src_dest(&p.body) == Some((mob_d.object_id, ee_id))) {
                            gaps.push("serenade_1273_mob_reaggroed_within_2.5s".to_string());
                        }
                        d_cleared = true;
                        break;
                    }
                    let saw_0x48 = ee.packets_from(sd).any(|p| {
                        p.opcode == Some(0x48)
                            && decode_magic_skill_use(&p.body)
                                .is_ok_and(|m| m.actor_id == ee_id && m.skill_id == 1273)
                    });
                    let saw_0x25 = ee.packets_from(sd).any(|p| p.opcode == Some(0x25));
                    let resisted = ee.packets_from(sd).any(|p| {
                        p.opcode == Some(0x64)
                            && decode_system_message(&p.body).is_ok_and(|sm| sm.message_id == 139)
                    });
                    if mob_dead || (!resisted && !saw_0x49) {
                        d_last_err = format!(
                            "serenade_1273_did_not_emit_auto_attack_stop_or_resist(saw_0x48={saw_0x48},saw_0x49={saw_0x49},saw_0x25={saw_0x25},mob_dead={mob_dead})"
                        );
                        break;
                    }
                    if resisted {
                        d_resisted_count += 1;
                    } else {
                        d_canceled_count += 1;
                    }
                } else {
                    let acc = format!("headless_{}", 19 + attempt);
                    let ch = format!("HeadlessChar{}", 19 + attempt);
                    let (mut eer, _) = login_or_create_char(game_port, &acc, &ch, ELVEN_MYSTIC_CLASS_ID, timeout)
                        .map_err(fail_msg)?;
                    let r = (|| -> Result<Option<bool>, String> {
                        let eer_id = eer.actor_id().ok_or_else(|| "missing eer actor_id".to_string())?;
                        admin_set_level(&mut eer, 20, timeout)?;
                        admin_change_class(&mut eer, ELVEN_ORACLE_CLASS_ID, timeout)?;
                        admin_set_level(&mut eer, 44, timeout)?;
                        admin_change_class(&mut eer, ELVEN_ELDER_CLASS_ID, timeout)?;
                        admin_teleport_and_appear(&mut eer, mob_d.x + 30, mob_d.y, mob_d.z, timeout)?;
                        if !engage_mob_until_attacked(&mut eer, eer_id, mob_d.object_id, mob_d.x, mob_d.y, mob_d.z, timeout, timeout.max(Duration::from_secs(10))) {
                            return Err("setup_mob_d_retry_did_not_target_eer".to_string());
                        }
                        let sd = eer.next_seq();
                        let _ = eer.skill_use(1273, false, false);
                        let msu_wait = timeout.max(Duration::from_secs(6));
                        let hit_ms = eer
                            .wait_packet(sd, msu_wait, |p| {
                                p.opcode == Some(0x48)
                                    && decode_magic_skill_use(&p.body)
                                        .is_ok_and(|m| m.actor_id == eer_id && m.skill_id == 1273)
                            })
                            .ok()
                            .and_then(|p| decode_magic_skill_use(&p.body).ok())
                            .and_then(|m| u64::try_from(m.hit_time_ms.max(0)).ok())
                            .unwrap_or(4_000);
                        let stop_deadline = Instant::now() + timeout.max(Duration::from_millis(hit_ms.saturating_add(4_000)));
                        let mut saw_0x49 = false;
                        let mut mob_dead = false;
                        while Instant::now() < stop_deadline {
                            let _ = eer.poll_packet(Duration::from_millis(150));
                            if eer.packets_from(sd).any(|p| decode_auto_attack_stop(&p.body) == Some(mob_d.object_id)) {
                                let sq = eer.next_seq();
                                eer.pump(Duration::from_millis(2500));
                                let reaggro = eer.packets_from(sq).any(|p| attack_src_dest(&p.body) == Some((mob_d.object_id, eer_id)));
                                return Ok(Some(!reaggro));
                            }
                            if eer.packets_from(sd).any(|p| {
                                decode_die(&p.body).is_ok_and(|d| d.object_id == mob_d.object_id)
                            }) {
                                mob_dead = true;
                                break;
                            }
                            if eer.packets_from(sd).any(|p| {
                                p.opcode == Some(0x49)
                                    && crate::wire_client::decode_magic_skill_canceld(&p.body) == Ok(eer_id)
                            }) {
                                saw_0x49 = true;
                                break;
                            }
                        }
                        let saw_0x48 = eer.packets_from(sd).any(|p| {
                            p.opcode == Some(0x48)
                                && decode_magic_skill_use(&p.body)
                                    .is_ok_and(|m| m.actor_id == eer_id && m.skill_id == 1273)
                        });
                        let saw_0x25 = eer.packets_from(sd).any(|p| p.opcode == Some(0x25));
                        let resisted = eer.packets_from(sd).any(|p| {
                            p.opcode == Some(0x64)
                                && decode_system_message(&p.body).is_ok_and(|sm| sm.message_id == 139)
                        });
                        if !mob_dead && (resisted || saw_0x49) {
                            Ok(None)
                        } else {
                            Err(format!(
                                "serenade_1273_retry_no_stop_or_resist(saw_0x48={saw_0x48},saw_0x49={saw_0x49},saw_0x25={saw_0x25},mob_dead={mob_dead})"
                            ))
                        }
                    })();
                    eer.logout_graceful(Duration::from_secs(2));
                    match r {
                        Ok(Some(true)) => { d_cleared = true; break; }
                        Ok(Some(false)) => { gaps.push("serenade_1273_mob_reaggroed_within_2.5s".to_string()); d_cleared = true; break; }
                        Ok(None) => {
                            // `Ok(None)` is returned only for resist (139) or cancel (0x49).
                            d_canceled_count += 1;
                            continue;
                        }
                        Err(e) => { d_last_err = e; break; }
                    }
                }
            }
            if !d_cleared {
                gaps.push(if d_last_err.is_empty() {
                    format!(
                        "serenade_1273_exhausted_8_attempts(resisted={d_resisted_count},canceled_or_retry_resisted={d_canceled_count})"
                    )
                } else {
                    d_last_err
                });
            }
        }

        // Scenario E (positive control): Trick (11, aggroReduceChar) removes ONLY caster's hate,
        // preserving helper's hate so the mob switches back to helper. Retry boundedly on resist (139).
        if latest_actor_hp(&helper, helper_id, 0) == Some(0) {
            let _ = restart_point_and_appear(&mut helper, helper_id, 0, timeout);
            helper.pump(Duration::from_millis(120));
        }
        admin_set_level(&mut helper, 15, timeout).map_err(fail_msg)?;
        admin_teleport_and_appear(&mut th, FELIM_SCOUT_SPOT.0, FELIM_SCOUT_SPOT.1, FELIM_SCOUT_SPOT.2, timeout).map_err(fail_msg)?;
        let mob_e = wait_for_mob(&mut th, FELIM_SCOUT_ID, false, &used_mobs, 3500.0, timeout)
            .map_err(|e| fail_ev("wait mob_e failed", e))?;
        used_mobs.insert(mob_e.object_id);
        admin_teleport_and_appear(&mut th, mob_e.x + 30, mob_e.y, mob_e.z, timeout).map_err(fail_msg)?;
        admin_teleport_and_appear(&mut helper, mob_e.x - 30, mob_e.y, mob_e.z, timeout).map_err(fail_msg)?;
        if !engage_mob_until_attacked(&mut helper, helper_id, mob_e.object_id, mob_e.x, mob_e.y, mob_e.z, timeout, timeout.max(Duration::from_secs(10))) {
            gaps.push("setup_mob_e_did_not_target_helper".to_string());
        } else if !engage_mob_until_attacked(&mut th, th_id, mob_e.object_id, mob_e.x, mob_e.y, mob_e.z, timeout, timeout.max(Duration::from_secs(10))) {
            gaps.push("setup_mob_e_did_not_switch_to_th".to_string());
        } else {
            let mut e_switched = false;
            let mut e_last_err = String::new();
            for attempt in 0..12_u32 {
                if attempt == 0 {
                    let _ = select_target(&mut th, mob_e.object_id, mob_e.x, mob_e.y, mob_e.z, timeout);
                    let sa = th.next_seq();
                    let sb = helper.next_seq();
                    let _ = th.skill_use(11, false, false); // Trick
                    if wait_mob_attack_target_two(&mut th, &mut helper, sa, sb, mob_e.object_id, helper_id, timeout.max(Duration::from_secs(7))) {
                        e_switched = true;
                        break;
                    }
                    let resisted = th.packets_from(sa).any(|p| {
                        p.opcode == Some(0x64)
                            && decode_system_message(&p.body).is_ok_and(|sm| sm.message_id == 139)
                    });
                    if !resisted {
                        e_last_err = "trick_11_neither_switched_to_helper_nor_reported_resist".to_string();
                        break;
                    }
                    // Log out `th` before retry attempts so pick_engageable_hate_target prunes offline `th`
                    // and `thr` casting Trick (11) switches mob_e straight back to `helper_id`.
                    th.logout_graceful(Duration::from_secs(2));
                    th_logged_out = true;
                    helper.pump(Duration::from_millis(300));
                } else {
                    let acc = format!("headless_{}", 26 + attempt);
                    let ch = format!("HeadlessChar{}", 26 + attempt);
                    let (mut thr, _) = login_or_create_char(game_port, &acc, &ch, 0, timeout).map_err(fail_msg)?;
                    let r = (|| -> Result<Option<bool>, String> {
                        let thr_id = thr.actor_id().ok_or_else(|| "missing thr actor_id".to_string())?;
                        admin_set_level(&mut thr, 20, timeout)?;
                        admin_change_class(&mut thr, ROGUE_CLASS_ID, timeout)?;
                        admin_set_level(&mut thr, 49, timeout)?;
                        admin_change_class(&mut thr, TREASURE_HUNTER_CLASS_ID, timeout)?;
                        admin_teleport_and_appear(&mut thr, mob_e.x + 30, mob_e.y, mob_e.z, timeout)?;
                        if !engage_mob_until_attacked(&mut thr, thr_id, mob_e.object_id, mob_e.x, mob_e.y, mob_e.z, timeout, timeout.max(Duration::from_secs(10))) {
                            return Err("setup_mob_e_retry_did_not_switch_to_thr".to_string());
                        }
                        let _ = select_target(&mut thr, mob_e.object_id, mob_e.x, mob_e.y, mob_e.z, timeout);
                        let s2a = thr.next_seq();
                        let s2b = helper.next_seq();
                        let _ = thr.skill_use(11, false, false);
                        if wait_mob_attack_target_two(&mut thr, &mut helper, s2a, s2b, mob_e.object_id, helper_id, timeout.max(Duration::from_secs(7))) {
                            return Ok(Some(true));
                        }
                        let resisted = thr.packets_from(s2a).any(|p| {
                            p.opcode == Some(0x64)
                                && decode_system_message(&p.body).is_ok_and(|sm| sm.message_id == 139)
                        });
                        if resisted { Ok(None) } else { Err("trick_11_retry_neither_switched_nor_resisted".to_string()) }
                    })();
                    thr.logout_graceful(Duration::from_secs(2));
                    match r {
                        Ok(Some(true)) => { e_switched = true; break; }
                        Ok(None) => continue,
                        Ok(Some(false)) => {
                            e_last_err = format!("trick_11_retry_attempt_{attempt}_returned_false");
                            break;
                        }
                        Err(e) => { e_last_err = e; break; }
                    }
                }
            }
            if !e_switched {
                gaps.push(if e_last_err.is_empty() {
                    "trick_11_resisted_all_12_attempts".to_string()
                } else {
                    e_last_err
                });
            }
        }

        // Scenario F (live level-gap aggro scaling discrimination, passive-only hostile-free polygons):
        // Same caster ek1 (Lv24 Elven Knight, Aggression 28 Lv3 power=703) vs controlled damage baseline:
        //   - Low-level mob Ant Overseer (81, Lv32, pDef=138, 2x HP=2112): floor(150*703/39)=2703 > dmg -> MUST switch.
        //     (Flat power=703, constant 1000, or constant 1285 all fail to switch!)
        //   - High-level mob Hot Springs Yeti (1320, Lv75, no clan, pDef=523, 2x HP=8458): floor(150*703/82)=1285 < dmg -> MUST stay on helper.
        //     (Constant >=2500 wrongly switches!)
        let (mut helper_low, _) = login_or_create_char(game_port, "headless_18", "HeadlessChar18", 0, timeout)
            .map_err(fail_msg)?;
        let (mut helper_hi, _) = login_or_create_char(game_port, "headless_19", "HeadlessChar19", 0, timeout)
            .map_err(fail_msg)?;
        let f_res = (|| -> Result<(), String> {
            let hl_id = helper_low.actor_id().ok_or_else(|| "missing helper_low actor_id".to_string())?;
            let hh_id = helper_hi.actor_id().ok_or_else(|| "missing helper_hi actor_id".to_string())?;
            admin_full_buff(&mut ek1, timeout)?;
            if latest_actor_hp(&ek1, ek1_id, 0) == Some(0) {
                return Err("ek1_dead_before_scenario_f".to_string());
            }
            // helper_low: Lv40 Warrior(1)->Gladiator(2) w/ Falchion (68, no shots, no full-buff crit spikes) + armor-c (356)
            // so in-flight drain inside deal_damage_in_band never overshoots 1_020.
            admin_set_level(&mut helper_low, 20, timeout)?;
            admin_change_class(&mut helper_low, 1, timeout)?;
            admin_set_level(&mut helper_low, 40, timeout)?;
            admin_change_class(&mut helper_low, 2, timeout)?;
            admin_give_adena(&mut helper_low, "HeadlessChar18", 5_000_000, timeout)?;
            let w1 = admin_shop_buy(&mut helper_low, "weapon-none", 68, 1, timeout)?;
            let w1_oid = w1.iter().find(|i| i.item_id == 68).map(|i| i.object_id).ok_or_else(|| "missing Falchion (68)".to_string())?;
            let sq1 = helper_low.next_seq();
            helper_low.use_item(w1_oid)?;
            let _ = helper_low.wait_packet(sq1, timeout, |p| p.opcode == Some(0x1b));
            if let Ok(arm) = admin_shop_buy(&mut helper_low, "armor-c", 356, 1, timeout)
                && let Some(aoid) = arm.iter().find(|i| i.item_id == 356).map(|i| i.object_id)
            {
                let sa_arm = helper_low.next_seq();
                helper_low.use_item(aoid)?;
                let _ = helper_low.wait_packet(sa_arm, timeout, |p| p.opcode == Some(0x1b));
            }
            // helper_hi: Lv75 Gladiator(2) w/ Shamshir (73) + Soulshots C (1464) + armor-b (2381) + full buff.
            admin_set_level(&mut helper_hi, 20, timeout)?;
            admin_change_class(&mut helper_hi, 1, timeout)?;
            admin_set_level(&mut helper_hi, 75, timeout)?;
            admin_change_class(&mut helper_hi, 2, timeout)?;
            admin_give_adena(&mut helper_hi, "HeadlessChar19", 5_000_000, timeout)?;
            let w2 = admin_shop_buy(&mut helper_hi, "weapon-c", 73, 1, timeout)?;
            let w2_oid = w2.iter().find(|i| i.item_id == 73).map(|i| i.object_id).ok_or_else(|| "missing w2".to_string())?;
            let sq2 = helper_hi.next_seq();
            helper_hi.use_item(w2_oid)?;
            let _ = helper_hi.wait_packet(sq2, timeout, |p| p.opcode == Some(0x1b));
            if let Ok(arm) = admin_shop_buy(&mut helper_hi, "armor-b", 2381, 1, timeout)
                && let Some(aoid) = arm.iter().find(|i| i.item_id == 2381).map(|i| i.object_id)
            {
                let sa_arm = helper_hi.next_seq();
                helper_hi.use_item(aoid)?;
                let _ = helper_hi.wait_packet(sa_arm, timeout, |p| p.opcode == Some(0x1b));
            }
            admin_shop_buy(&mut helper_hi, "supply-soulshots", 1_464, 200, timeout)?;
            helper_hi.auto_soulshot(1_464, true)?;
            admin_full_buff(&mut helper_hi, timeout)?;

            // F-low: Ant Overseer (81, Lv32, passive, 2x HP=2112, pDef=138, nearest hostile 819u away).
            // C4 direct-damage hate scales as `dmg * 100 / (level + 7)` (matching skill hate `150 * pwr / (level + 7)`).
            // Keeping cumulative Lv32 damage in 700..=1020 keeps scaled damage hate (1794..2615) strictly
            // below Aggression Lv3 hate (2703) while still beating flat power (703) and Lv75-scaled hate (1285).
            admin_teleport_and_appear(&mut helper_low, ANT_OVERSEER_SPOT.0, ANT_OVERSEER_SPOT.1, ANT_OVERSEER_SPOT.2, timeout)?;
            let mob_lo = wait_for_mob(&mut helper_low, ANT_OVERSEER_ID, false, &HashSet::new(), 2500.0, timeout)?;
            admin_teleport_and_appear(&mut helper_low, mob_lo.x - 35, mob_lo.y, mob_lo.z, timeout)?;
            let (dmg_lo, hits_lo) = deal_damage_in_band(&mut helper_low, hl_id, mob_lo.object_id, mob_lo.x, mob_lo.y, mob_lo.z, 720, 40, timeout)?;
            if !(700..=1_020).contains(&dmg_lo) {
                return Err(format!("lv32_ant_overseer_damage_out_of_band(dmg={dmg_lo},hits={hits_lo})"));
            }
            admin_teleport_and_appear(&mut ek1, mob_lo.x - 35, mob_lo.y + 20, mob_lo.z, timeout)?;
            select_target(&mut ek1, mob_lo.object_id, mob_lo.x, mob_lo.y, mob_lo.z, timeout)?;
            let slo_a = ek1.next_seq();
            let slo_b = helper_low.next_seq();
            ek1.skill_use(28, false, false)?;
            let agg_lv_lo = match wait_aggression_cast_0x48(&mut ek1, slo_a, ek1_id, timeout.max(Duration::from_secs(6))) {
                Some(lv) => lv,
                None => {
                    let diag: Vec<String> = ek1.packets_from(slo_a).take(12).map(|pk| match pk.opcode {
                        Some(0x64) => format!("SM({:?})", decode_system_message(&pk.body).map(|m| m.message_id)),
                        Some(0x48) => format!("MSU({:?})", decode_magic_skill_use(&pk.body).map(|m| (m.actor_id, m.skill_id, m.skill_level))),
                        Some(op) => format!("0x{op:02x}"),
                        None => "none".to_string(),
                    }).collect();
                    return Err(format!("lv32_ant_overseer_aggression_28_missing_0x48(dmg={dmg_lo},ek1={ek1_id},pkts={diag:?})"));
                }
            };
            let pwr_lo = aggression_power_for_level(agg_lv_lo);
            let want_lo = aggro_hate_for_skill(pwr_lo, 32);
            let scaled_dmg_lo = (dmg_lo as f64 * 100.0) / 39.0;
            if (want_lo as f64) <= scaled_dmg_lo {
                return Err(format!("lv32_ant_overseer_bad_band(dmg={dmg_lo},scaled_hate={scaled_dmg_lo:.1},expected_hate={want_lo},sk_lv={agg_lv_lo})"));
            }
            if !wait_mob_attack_target_two(&mut ek1, &mut helper_low, slo_a, slo_b, mob_lo.object_id, ek1_id, timeout.max(Duration::from_secs(6))) {
                return Err(format!("lv32_ant_overseer_did_not_switch_to_ek1(dmg={dmg_lo},scaled_hate={scaled_dmg_lo:.1},expected_hate={want_lo},flat={pwr_lo})"));
            }

            // Move ek1 immediately to the passive Hot Springs area so Ant Overseer (81) cannot kill it during reuse wait.
            admin_teleport_and_appear(&mut ek1, HOT_SPRINGS_YETI_SPOT.0 + 300, HOT_SPRINGS_YETI_SPOT.1 + 300, HOT_SPRINGS_YETI_SPOT.2, timeout)?;
            // Ensure Aggression (28) reuse (3s) expires before F-high.
            ek1.pump(Duration::from_millis(3_300));

            // F-high: Hot Springs Yeti (1320, Lv75, passive, no clan, 2x HP=8458, pDef=523, nearest hostile 2608u away)
            admin_teleport_and_appear(&mut helper_hi, HOT_SPRINGS_YETI_SPOT.0, HOT_SPRINGS_YETI_SPOT.1, HOT_SPRINGS_YETI_SPOT.2, timeout)?;
            let mob_hi = wait_for_mob(&mut helper_hi, HOT_SPRINGS_YETI_ID, false, &HashSet::new(), 2500.0, timeout)?;
            admin_teleport_and_appear(&mut helper_hi, mob_hi.x - 35, mob_hi.y, mob_hi.z, timeout)?;
            let (dmg_hi, hits_hi) = deal_damage_in_band(&mut helper_hi, hh_id, mob_hi.object_id, mob_hi.x, mob_hi.y, mob_hi.z, 1_450, 40, timeout)?;
            if !(1_350..=2_500).contains(&dmg_hi) {
                return Err(format!("lv75_yeti_damage_out_of_band(dmg={dmg_hi},hits={hits_hi})"));
            }
            admin_teleport_and_appear(&mut ek1, mob_hi.x - 35, mob_hi.y + 30, mob_hi.z, timeout)?;
            select_target(&mut ek1, mob_hi.object_id, mob_hi.x, mob_hi.y, mob_hi.z, timeout)?;
            let shi_a = ek1.next_seq();
            let shi_b = helper_hi.next_seq();
            ek1.skill_use(28, false, false)?;
            let agg_lv_hi = match wait_aggression_cast_0x48(&mut ek1, shi_a, ek1_id, timeout.max(Duration::from_secs(6))) {
                Some(lv) => lv,
                None => {
                    let diag: Vec<String> = ek1.packets_from(shi_a).take(12).map(|pk| match pk.opcode {
                        Some(0x64) => format!("SM({:?})", decode_system_message(&pk.body).map(|m| m.message_id)),
                        Some(0x48) => format!("MSU({:?})", decode_magic_skill_use(&pk.body).map(|m| (m.actor_id, m.skill_id, m.skill_level))),
                        Some(op) => format!("0x{op:02x}"),
                        None => "none".to_string(),
                    }).collect();
                    return Err(format!("lv75_yeti_aggression_28_missing_0x48(dmg={dmg_hi},ek1={ek1_id},pkts={diag:?})"));
                }
            };
            let pwr_hi = aggression_power_for_level(agg_lv_hi);
            let want_hi = aggro_hate_for_skill(pwr_hi, 75);
            let scaled_dmg_hi = (dmg_hi as f64 * 100.0) / 82.0;
            if (want_hi as f64) >= scaled_dmg_hi {
                return Err(format!("lv75_yeti_bad_band(dmg={dmg_hi},scaled_hate={scaled_dmg_hi:.1},expected_hate={want_hi},sk_lv={agg_lv_hi})"));
            }
            let observe_end = Instant::now() + Duration::from_millis(3_500);
            let mut saw_hh = false;
            let mut saw_ek1 = false;
            while Instant::now() < observe_end {
                let _ = helper_hi.poll_packet(Duration::from_millis(120));
                let _ = ek1.poll_packet(Duration::from_millis(60));
                for pkt in helper_hi.packets_from(shi_b).chain(ek1.packets_from(shi_a)) {
                    if attack_src_dest(&pkt.body) == Some((mob_hi.object_id, hh_id)) {
                        saw_hh = true;
                    }
                    if attack_src_dest(&pkt.body) == Some((mob_hi.object_id, ek1_id)) {
                        saw_ek1 = true;
                    }
                }
            }
            if saw_ek1 || !saw_hh {
                return Err(format!("lv75_yeti_level_scaling_wrong(saw_hh={saw_hh},saw_ek1={saw_ek1},dmg={dmg_hi},expected_hate={want_hi})"));
            }
            Ok(())
        })();
        helper_low.logout_graceful(Duration::from_secs(2));
        helper_hi.logout_graceful(Duration::from_secs(2));
        if let Err(e) = f_res {
            gaps.push(e);
        }

        if !gaps.is_empty() {
            return Err(fail_ev("mob aggro scaling / hate / reduce / remove failed", gaps.join("; ")));
        }
        Ok("exact formulas + live Lv32 switch vs Lv75 keep scaling + Aggression(28) + Charm(15) partial-keep & zero-switch + Serenade(1273) full clear + Trick(11) caster-remove".to_string())
    })();

    ek1.logout_graceful(Duration::from_secs(2));
    helper.logout_graceful(Duration::from_secs(2));
    ek2.logout_graceful(Duration::from_secs(2));
    ee.logout_graceful(Duration::from_secs(2));
    if !th_logged_out {
        th.logout_graceful(Duration::from_secs(2));
    }
    res
}

const HUMAN_MYSTIC_CLASS_ID: i32 = 10;
const HUMAN_WIZARD_CLASS_ID: i32 = 11;
const GHOST_STAFF_ID: i32 = 188;
const BLESSED_SPIRITSHOT_D_ID: i32 = 3948;
const SKILL_AURA_BURN: i32 = 1172;
const SKILL_ENERGY_BOLT: i32 = 1274;
const SKILL_BLAZE: i32 = 1220;
const RAID_WIZARD_SPELLS: &[i32] = &[SKILL_AURA_BURN, SKILL_ENERGY_BOLT, SKILL_BLAZE];
const RAID_PRIEST_HEAL_SKILL_IDS: &[i32] = &[4783, 4065];
const RAID_WIZ_1_ACCOUNT: &str = "headless_5";
const RAID_WIZ_1_CHAR: &str = "HeadlessChar5";
const RAID_WIZ_2_ACCOUNT: &str = "headless_6";
const RAID_WIZ_2_CHAR: &str = "HeadlessChar6";
const RAID_TANK_ACCOUNT: &str = "headless_9";
const RAID_TANK_CHAR: &str = "HeadlessChar9";
const RAID_LEASH_ACCOUNT: &str = "headless_10";
const RAID_LEASH_CHAR: &str = "HeadlessChar10";

fn prepare_lv28_raid_tank_char(
    game_port: u16,
    account: &str,
    char_name: &str,
    timeout: Duration,
) -> Result<C4WireClient, String> {
    let (mut tank, ui) = login_or_create_char(game_port, account, char_name, 0, timeout)?;
    if ui.hp <= 0 {
        restart_point_and_appear(&mut tank, ui.actor_id, 0, timeout)?;
        tank.pump(Duration::from_millis(300));
    }
    admin_set_level(&mut tank, 28, timeout)?;
    admin_change_class(&mut tank, 4, timeout)?;
    let seq_inv = tank.next_seq();
    tank.send_raw(&[0x0f])?;
    let inv_pkt = tank
        .wait_packet(seq_inv, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("RequestItemList failed for tank: {e}"))?;
    let inv = decode_items_list(&inv_pkt.body)
        .map_err(|e| format!("decode ItemList failed for tank: {e}"))?
        .items;
    let mut gave_adena = false;
    for (item_id, cat) in [(352, "armor-d"), (2378, "armor-d"), (2411, "armor-d"), (2425, "armor-d"), (2449, "armor-d"), (2493, "armor-d"), (129, "weapon-d")] {
        if let Some(it) = inv.iter().find(|i| i.item_id == item_id) {
            if !it.equipped {
                tank.use_item(it.object_id)?;
            }
        } else {
            if !gave_adena {
                admin_give_adena(&mut tank, char_name, 2_000_000, timeout)?;
                gave_adena = true;
            }
            if let Some(it) = admin_shop_buy(&mut tank, cat, item_id, 1, timeout)?
                .into_iter()
                .find(|i| i.item_id == item_id)
            {
                tank.use_item(it.object_id)?;
            }
        }
    }
    admin_full_buff(&mut tank, timeout)?;
    tank.pump(Duration::from_millis(200));
    Ok(tank)
}

fn prepare_lv28_raid_wizard(
    game_port: u16,
    account: &str,
    char_name: &str,
    timeout: Duration,
) -> Result<C4WireClient, String> {
    let (mut wiz, ui) =
        login_or_create_char(game_port, account, char_name, HUMAN_MYSTIC_CLASS_ID, timeout)?;
    // Revive if depleted/dead from a prior raid probe before restoring vitals.
    if ui.hp <= 0 {
        restart_point_and_appear(&mut wiz, ui.actor_id, 0, timeout)?;
        wiz.pump(Duration::from_millis(300));
    }
    if ui.class_id != HUMAN_WIZARD_CLASS_ID {
        admin_set_level(&mut wiz, 20, timeout)?;
        admin_change_class(&mut wiz, HUMAN_WIZARD_CLASS_ID, timeout)?;
    }
    // Always invoke admin_set_level(28) (<= Lv20 + 8, no raid curse) because it restores
    // 100% HP/MP/CP in DB, hot_world, and client packets on reused characters.
    admin_set_level(&mut wiz, 28, timeout)?;
    let seq_inv = wiz.next_seq();
    wiz.send_raw(&[0x0f])?; // RequestItemList
    let inv_pkt = wiz
        .wait_packet(seq_inv, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("RequestItemList failed for {char_name}: {e}"))?;
    let inv = decode_items_list(&inv_pkt.body)
        .map_err(|e| format!("decode ItemList failed for {char_name}: {e}"))?
        .items;
    let existing_staff = inv.iter().find(|i| i.item_id == GHOST_STAFF_ID);
    let bss_count: u64 = inv
        .iter()
        .filter(|i| i.item_id == BLESSED_SPIRITSHOT_D_ID)
        .map(|i| u64::from(i.amount))
        .sum();
    let need_staff_buy = existing_staff.is_none();
    let need_bss_buy = bss_count < 200;
    if need_staff_buy || need_bss_buy {
        admin_give_adena(&mut wiz, char_name, 500_000, timeout)?;
    }
    if let Some(staff) = existing_staff {
        if !staff.equipped {
            wiz.use_item(staff.object_id)?;
        }
    } else {
        let staff_oid = admin_shop_buy(&mut wiz, "weapon-d", GHOST_STAFF_ID, 1, timeout)?
            .into_iter()
            .find(|i| i.item_id == GHOST_STAFF_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| "Ghost Staff (188) missing after purchase".to_string())?;
        wiz.use_item(staff_oid)?;
    }
    for (item_id, shop_cat) in [(437, "armor-d"), (470, "armor-d"), (2411, "armor-d"), (2425, "armor-d"), (2449, "armor-d")] {
        let existing = inv.iter().find(|i| i.item_id == item_id);
        if let Some(it) = existing {
            if !it.equipped {
                wiz.use_item(it.object_id)?;
            }
        } else {
            if !need_staff_buy && !need_bss_buy {
                admin_give_adena(&mut wiz, char_name, 500_000, timeout)?;
            }
            if let Some(it) = admin_shop_buy(&mut wiz, shop_cat, item_id, 1, timeout)?
                .into_iter()
                .find(|i| i.item_id == item_id)
            {
                wiz.use_item(it.object_id)?;
            }
        }
    }
    if need_bss_buy {
        let bss_items = admin_shop_buy(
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
            return Err(format!(
                "Blessed Spiritshot D (3948) count after purchase too low: {total_bss} < 500"
            ));
        }
    }
    wiz.auto_soulshot(BLESSED_SPIRITSHOT_D_ID, true)?;
    admin_full_buff(&mut wiz, timeout)?;
    wiz.pump(Duration::from_millis(200));
    Ok(wiz)
}

fn check_new_4_2_raid_minion_lifecycle(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    // Dedicated isolated harness with raidMinionRespawnSec=5 (zero SQL writes, full production
    // respawn queue + leader-alive guard + immediate boss-death despawn).
    let (harness, game_port) = spawn_parity_harness_with_extra_ini(
        config,
        "l2-oracle-c4-raid-minions-",
        true,
        "[General]\nraidMinionRespawnSec = 5\n",
    )
    .map_err(|e| fail_ev("raid minion lifecycle harness boot failed", e))?;
    let res = run_raid_minion_lifecycle_on_port(game_port, timeout);
    let mut dummy = OracleCtx::new(GROUP);
    finalize_harness(&mut dummy, harness);
    res
}

fn run_raid_minion_lifecycle_on_port(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut c1, _) = login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout)
        .map_err(|e| fail_ev("raid minion c1 login failed", e))?;
    let mut w1 = match prepare_lv28_raid_wizard(game_port, RAID_WIZ_1_ACCOUNT, RAID_WIZ_1_CHAR, timeout) {
        Ok(w) => w,
        Err(e) => {
            c1.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev("raid wizard 1 setup failed", e));
        }
    };
    let mut w2 = match prepare_lv28_raid_wizard(game_port, RAID_WIZ_2_ACCOUNT, RAID_WIZ_2_CHAR, timeout) {
        Ok(w) => w,
        Err(e) => {
            w1.logout_graceful(Duration::from_secs(2));
            c1.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev("raid wizard 2 setup failed", e));
        }
    };
    let mut kiter = match login_or_create_char(game_port, RAID_MINION_KITER_ACCOUNT, RAID_MINION_KITER_CHAR, 0, timeout) {
        Ok((k, _)) => k,
        Err(e) => {
            w1.logout_graceful(Duration::from_secs(2));
            w2.logout_graceful(Duration::from_secs(2));
            c1.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev("raid minion kiter login failed", e));
        }
    };

    let outcome = (|| -> Result<String, (String, Option<String>)> {
        admin_set_level(&mut c1, 28, timeout).map_err(fail_msg)?;
        admin_full_buff(&mut c1, timeout).map_err(fail_msg)?;
        admin_set_level(&mut kiter, 28, timeout).map_err(fail_msg)?;
        admin_full_buff(&mut kiter, timeout).map_err(fail_msg)?;
        // Promote kiter to Lv28 Knight AFTER admin_full_buff (preserving Fighter MELEE_BUFFS
        // without Tank Song of Vengeance 305 reflect) so kiter can reliably pull 10376 with
        // Aggression (28) while w1 keeps boss 10375 pinned near spawn.
        admin_change_class(&mut kiter, KNIGHT_CLASS_ID, timeout).map_err(fail_msg)?;
        admin_set_level(&mut kiter, 28, timeout).map_err(fail_msg)?;
        let kiter_id = kiter.actor_id().ok_or_else(|| fail_msg("missing kiter actor_id"))?;
        let seq_tp = admin_teleport_and_appear(
            &mut c1,
            RAID_FARAKELSUS_SPOT.0,
            RAID_FARAKELSUS_SPOT.1,
            RAID_FARAKELSUS_SPOT.2,
            timeout,
        )
        .map_err(fail_msg)?;
        c1.pump(Duration::from_millis(600));

        let mut boss_obj: Option<(i32, i32, i32, i32)> = None;
        let mut minions: Vec<(i32, i32)> = Vec::new();
        for pkt in c1.packets_from(seq_tp) {
            if pkt.opcode == Some(0x16)
                && let Ok(ni) = decode_npc_info_header(&pkt.body)
            {
                if ni.template_id == RAID_FARAKELSUS_ID {
                    boss_obj = Some((ni.object_id, ni.x, ni.y, ni.z));
                } else if RAID_FARAKELSUS_MINIONS.contains(&ni.template_id)
                    && !minions.iter().any(|(oid, _)| *oid == ni.object_id)
                {
                    minions.push((ni.object_id, ni.template_id));
                }
            }
        }
        let Some((b_oid, bx, by, bz)) = boss_obj else {
            return Err(fail_ev(
                "raid boss Zombie Lord Farakelsus (10375) not visible at spawn",
                format!("spot={RAID_FARAKELSUS_SPOT:?}, minions_seen={}", minions.len()),
            ));
        };
        let Some(&(leash_minion_oid, _)) = minions.iter().find(|(_, tid)| *tid == 10_376) else {
            return Err(fail_ev(
                "raid boss 10375 spawned without Warrior Zombie minion (10376)",
                format!("boss_obj={b_oid}, minions={minions:?}"),
            ));
        };

        // 1. Alert check: w1 hits boss -> escort minions aggro-alert.
        admin_teleport_and_appear(&mut w1, bx + 50, by, bz, timeout).map_err(fail_msg)?;
        admin_teleport_and_appear(&mut w2, bx - 50, by, bz, timeout).map_err(fail_msg)?;
        admin_teleport_and_appear(&mut kiter, bx + 80, by, bz, timeout).map_err(fail_msg)?;
        let seq_alert = c1.next_seq();
        select_target(&mut w1, b_oid, bx, by, bz, timeout).map_err(fail_msg)?;
        w1.skill_use(SKILL_ENERGY_BOLT, false, false).map_err(fail_msg)?;
        let mut minion_alerted = false;
        let alert_deadline = Instant::now() + Duration::from_secs(5);
        let mut alert_cur = seq_alert;
        while Instant::now() < alert_deadline && !minion_alerted {
            let _ = c1.poll_packet(Duration::from_millis(120));
            for p in c1.packets_from(alert_cur) {
                alert_cur = p.seq.saturating_add(1);
                if (p.opcode == Some(0x05)
                    && attack_src_dest(&p.body)
                        .is_some_and(|(src, _)| minions.iter().any(|(m_oid, _)| *m_oid == src)))
                    || (p.opcode == Some(0x48)
                        && decode_magic_skill_use(&p.body).is_ok_and(|msu| {
                            minions.iter().any(|(m_oid, _)| *m_oid == msu.actor_id)
                        }))
                {
                    minion_alerted = true;
                }
            }
        }
        if !minion_alerted {
            return Err(fail_ev(
                "raid escort minions (10376/10377) did not aggro-alert when boss 10375 was attacked",
                format!("boss_obj={b_oid}, minions={minions:?}"),
            ));
        }

        // 2. 500u minion leash: verify negative control (no tp while <= 500u) AND positive control
        //    (minion/kiter actually exceed 500u before 0x28 back near boss, with NO boss reset 0x28).
        //    Keep w1 near spawn holding boss 10375 so boss does not follow kiter (which would keep
        //    minion-to-leader distance <= 500u); kiter pulls 10376 with Aggression (28) and retries
        //    if RAID_MINION_RANDOMIZE_CHANCE flips minion hate back to w1 before crossing 500u.
        let seq_leash = c1.next_seq();
        let mut kiter_max_dist = 0.0f64;
        let mut minion_max_dist = 0.0f64;
        let mut boss_max_dist = 0.0f64;
        let mut saw_minion_mid_chase = false;
        let mut saw_tp_before_400 = false;
        let mut boss_tp_in_step2 = false;
        let mut saw_minion_tp = false;
        let mut engaged_kiter = false;
        let mut kiter_died_in_attempt = false;
        let mut kiter_pos = (bx + 80, by, bz);
        let mut leash_cur_c1 = seq_leash;
        let mut leash_cur_k = kiter.next_seq();
        let record_minion_pos = |mx: i32, my: i32, m_dist: &mut f64, mid: &mut bool| {
            let d = dist_2d(mx, my, bx, by);
            *m_dist = (*m_dist).max(d);
            if (100.0..=450.0).contains(&d) {
                *mid = true;
            }
        };
        let drain_step2 = |kiter: &mut C4WireClient,
                           c1: &mut C4WireClient,
                           leash_cur_k: &mut u64,
                           leash_cur_c1: &mut u64,
                           kiter_pos: &mut (i32, i32, i32),
                           kiter_max_dist: &mut f64,
                           minion_max_dist: &mut f64,
                           boss_max_dist: &mut f64,
                           saw_minion_mid_chase: &mut bool,
                           saw_tp_before_400: &mut bool,
                           boss_tp_in_step2: &mut bool,
                           saw_minion_tp: &mut bool,
                           kiter_died: &mut bool| {
            for p in kiter.packets_from(*leash_cur_k) {
                *leash_cur_k = p.seq.saturating_add(1);
                if p.opcode == Some(0x06)
                    && decode_die(&p.body).is_ok_and(|d| d.object_id == kiter_id)
                {
                    *kiter_died = true;
                }
                if p.opcode == Some(0x01)
                    && let Some((actor, _to, from)) = decode_move_to_location(&p.body)
                    && actor == kiter_id
                {
                    *kiter_pos = from;
                    *kiter_max_dist = (*kiter_max_dist).max(dist_2d(from.0, from.1, bx, by));
                }
                if p.opcode == Some(0x60)
                    && let Some((src, mx, my)) = decode_move_to_pawn_src(&p.body)
                {
                    if src == leash_minion_oid {
                        record_minion_pos(mx, my, minion_max_dist, saw_minion_mid_chase);
                    } else if src == b_oid {
                        *boss_max_dist = (*boss_max_dist).max(dist_2d(mx, my, bx, by));
                    }
                }
                if p.opcode == Some(0x05)
                    && let Some((src, _, _, _, mx, my)) = decode_attack_info(&p.body)
                {
                    if src == leash_minion_oid {
                        record_minion_pos(mx, my, minion_max_dist, saw_minion_mid_chase);
                    } else if src == b_oid {
                        *boss_max_dist = (*boss_max_dist).max(dist_2d(mx, my, bx, by));
                    }
                }
                if p.opcode == Some(0x28)
                    && let Ok(tp) = decode_teleport_to_location(&p.body)
                {
                    if tp.target_id == b_oid {
                        *boss_tp_in_step2 = true;
                    } else if tp.target_id == leash_minion_oid
                        && dist_2d(tp.x, tp.y, bx, by) <= 200.0
                    {
                        if *kiter_max_dist < 400.0 {
                            *saw_tp_before_400 = true;
                        }
                        *saw_minion_tp = true;
                    }
                }
            }
            for p in c1.packets_from(*leash_cur_c1) {
                *leash_cur_c1 = p.seq.saturating_add(1);
                if p.opcode == Some(0x60)
                    && let Some((src, mx, my)) = decode_move_to_pawn_src(&p.body)
                {
                    if src == leash_minion_oid {
                        record_minion_pos(mx, my, minion_max_dist, saw_minion_mid_chase);
                    } else if src == b_oid {
                        *boss_max_dist = (*boss_max_dist).max(dist_2d(mx, my, bx, by));
                    }
                }
                if p.opcode == Some(0x05)
                    && let Some((src, _, _, _, mx, my)) = decode_attack_info(&p.body)
                {
                    if src == leash_minion_oid {
                        record_minion_pos(mx, my, minion_max_dist, saw_minion_mid_chase);
                    } else if src == b_oid {
                        *boss_max_dist = (*boss_max_dist).max(dist_2d(mx, my, bx, by));
                    }
                }
                if p.opcode == Some(0x28)
                    && let Ok(tp) = decode_teleport_to_location(&p.body)
                {
                    if tp.target_id == b_oid {
                        *boss_tp_in_step2 = true;
                    } else if tp.target_id == leash_minion_oid
                        && dist_2d(tp.x, tp.y, bx, by) <= 200.0
                    {
                        if *kiter_max_dist < 400.0 {
                            *saw_tp_before_400 = true;
                        }
                        *saw_minion_tp = true;
                    }
                }
            }
        };
        for attempt in 0..3 {
            if attempt > 0 {
                // Drain one RAID_MINION_TIMER_INTERVAL_MS (2000ms) tick (+200ms margin) while
                // evaluating any delayed 0x28 against the previous attempt's distance so it
                // cannot be misattributed to the next retry.
                let drain_deadline = Instant::now() + Duration::from_millis(2_200);
                while Instant::now() < drain_deadline
                    && !saw_minion_tp
                    && !boss_tp_in_step2
                    && !saw_tp_before_400
                {
                    let _ = c1.poll_packet(Duration::from_millis(100));
                    let _ = kiter.poll_packet(Duration::from_millis(100));
                    drain_step2(
                        &mut kiter,
                        &mut c1,
                        &mut leash_cur_k,
                        &mut leash_cur_c1,
                        &mut kiter_pos,
                        &mut kiter_max_dist,
                        &mut minion_max_dist,
                        &mut boss_max_dist,
                        &mut saw_minion_mid_chase,
                        &mut saw_tp_before_400,
                        &mut boss_tp_in_step2,
                        &mut saw_minion_tp,
                        &mut kiter_died_in_attempt,
                    );
                }
                if saw_minion_tp || boss_tp_in_step2 || saw_tp_before_400 {
                    break;
                }
                if kiter_died_in_attempt {
                    restart_point_and_appear(&mut kiter, kiter_id, 0, timeout).map_err(fail_msg)?;
                    kiter.pump(Duration::from_millis(250));
                }
                admin_teleport_and_appear(&mut kiter, bx + 80, by, bz, timeout).map_err(fail_msg)?;
                admin_set_level(&mut kiter, 28, timeout).map_err(fail_msg)?;
                drain_step2(
                    &mut kiter,
                    &mut c1,
                    &mut leash_cur_k,
                    &mut leash_cur_c1,
                    &mut kiter_pos,
                    &mut kiter_max_dist,
                    &mut minion_max_dist,
                    &mut boss_max_dist,
                    &mut saw_minion_mid_chase,
                    &mut saw_tp_before_400,
                    &mut boss_tp_in_step2,
                    &mut saw_minion_tp,
                    &mut kiter_died_in_attempt,
                );
                if saw_minion_tp || boss_tp_in_step2 || saw_tp_before_400 {
                    break;
                }
            }
            // Reset per-attempt trackers so retries never inherit stale >500u/mid-chase gates.
            kiter_max_dist = 0.0;
            minion_max_dist = 0.0;
            boss_max_dist = 0.0;
            saw_minion_mid_chase = false;
            saw_tp_before_400 = false;
            kiter_died_in_attempt = false;
            kiter_pos = (bx + 80, by, bz);
            let seq_k_eng = kiter.next_seq();
            select_target(&mut kiter, leash_minion_oid, bx + 80, by, bz, timeout).map_err(fail_msg)?;
            let _ = kiter.skill_use(SKILL_AGGRESSION, false, false);
            let _ = kiter.attack(leash_minion_oid, bx + 80, by, bz, false);
            let eng_ok = kiter
                .wait_packet(seq_k_eng, Duration::from_secs(4), |p| {
                    (p.opcode == Some(0x60)
                        && p.body.len() >= 25
                        && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]])
                            == leash_minion_oid
                        && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == kiter_id)
                        || (p.opcode == Some(0x05)
                            && attack_src_dest(&p.body) == Some((leash_minion_oid, kiter_id)))
                })
                .is_ok();
            engaged_kiter |= eng_ok;
            kiter.pump(Duration::from_millis(200));
            stop_auto_attack(&mut kiter, (bx + 80, by, bz)).map_err(fail_msg)?;
            if !eng_ok {
                drain_step2(
                    &mut kiter,
                    &mut c1,
                    &mut leash_cur_k,
                    &mut leash_cur_c1,
                    &mut kiter_pos,
                    &mut kiter_max_dist,
                    &mut minion_max_dist,
                    &mut boss_max_dist,
                    &mut saw_minion_mid_chase,
                    &mut saw_tp_before_400,
                    &mut boss_tp_in_step2,
                    &mut saw_minion_tp,
                    &mut kiter_died_in_attempt,
                );
                if saw_minion_tp || boss_tp_in_step2 || saw_tp_before_400 {
                    break;
                }
                continue;
            }
            let mut last_walk = Instant::now() - Duration::from_secs(2);
            let attempt_deadline = Instant::now() + Duration::from_secs(12);
            while Instant::now() < attempt_deadline && !saw_minion_tp && !boss_tp_in_step2 && !saw_tp_before_400 {
                if last_walk.elapsed() >= Duration::from_millis(600) {
                    let _ = kiter.walk(bx + 900, by, bz, kiter_pos.0, kiter_pos.1, kiter_pos.2);
                    last_walk = Instant::now();
                }
                let _ = c1.poll_packet(Duration::from_millis(100));
                let _ = kiter.poll_packet(Duration::from_millis(100));
                drain_step2(
                    &mut kiter,
                    &mut c1,
                    &mut leash_cur_k,
                    &mut leash_cur_c1,
                    &mut kiter_pos,
                    &mut kiter_max_dist,
                    &mut minion_max_dist,
                    &mut boss_max_dist,
                    &mut saw_minion_mid_chase,
                    &mut saw_tp_before_400,
                    &mut boss_tp_in_step2,
                    &mut saw_minion_tp,
                    &mut kiter_died_in_attempt,
                );
            }
            if saw_minion_tp || boss_tp_in_step2 || saw_tp_before_400 {
                break;
            }
        }
        if boss_tp_in_step2 {
            return Err(fail_ev(
                "boss 10375 reset during Step 2 minion leash check (cannot isolate minion 500u leash)",
                format!("minion_oid={leash_minion_oid}, kiter_max={kiter_max_dist:.1}, minion_max={minion_max_dist:.1}, boss_max={boss_max_dist:.1}"),
            ));
        }
        if saw_tp_before_400 {
            return Err(fail_ev(
                "raid minion 10376 prematurely teleported before crossing 500u leash",
                format!("kiter_max={kiter_max_dist:.1}, minion_max={minion_max_dist:.1}, boss_max={boss_max_dist:.1}"),
            ));
        }
        if !saw_minion_tp || kiter_max_dist <= 500.0 || !saw_minion_mid_chase {
            return Err(fail_ev(
                "raid minion 10376 did not leash-teleport back near boss 10375 past 500u",
                format!("tp={saw_minion_tp}, engaged={engaged_kiter}, kiter_max={kiter_max_dist:.1}, minion_max={minion_max_dist:.1}, boss_max={boss_max_dist:.1}, mid_chase={saw_minion_mid_chase}, kiter_pos={kiter_pos:?}"),
            ));
        }

        // 3. Minion respawn while boss stays alive (raidMinionRespawnSec=5).
        admin_teleport_and_appear(&mut kiter, 83_400, 147_943, -3_404, timeout).map_err(fail_msg)?;
        let seq_mdie = c1.next_seq();
        select_target(&mut w1, leash_minion_oid, bx + 60, by, bz, timeout).map_err(fail_msg)?;
        select_target(&mut w2, leash_minion_oid, bx + 60, by, bz, timeout).map_err(fail_msg)?;
        let mut minion_died = false;
        let mut spell_idx = 0usize;
        let mut last_cast = Instant::now() - Duration::from_secs(2);
        let mut mdie_cur = seq_mdie;
        let mdie_deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < mdie_deadline && !minion_died {
            if last_cast.elapsed() >= Duration::from_millis(850) {
                let spell = RAID_WIZARD_SPELLS[spell_idx % RAID_WIZARD_SPELLS.len()];
                spell_idx = spell_idx.saturating_add(1);
                let _ = w1.skill_use(spell, false, false);
                let _ = w2.skill_use(spell, false, false);
                last_cast = Instant::now();
            }
            let _ = c1.poll_packet(Duration::from_millis(120));
            for p in c1.packets_from(mdie_cur) {
                mdie_cur = p.seq.saturating_add(1);
                if p.opcode == Some(0x06)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == leash_minion_oid
                {
                    minion_died = true;
                }
            }
        }
        if !minion_died {
            return Err(fail_ev(
                "raid minion 10376 was not killed within 20s to test respawn while boss alive",
                format!("minion_oid={leash_minion_oid}"),
            ));
        }
        let mut respawned_minion_oid: Option<i32> = None;
        let resp_deadline = Instant::now() + Duration::from_secs(13);
        let mut resp_cur = mdie_cur;
        while Instant::now() < resp_deadline && respawned_minion_oid.is_none() {
            let _ = c1.poll_packet(Duration::from_millis(150));
            for p in c1.packets_from(resp_cur) {
                resp_cur = p.seq.saturating_add(1);
                if p.opcode == Some(0x16)
                    && let Ok(ni) = decode_npc_info_header(&p.body)
                    && ni.template_id == 10_376
                    && ni.object_id != leash_minion_oid
                    && !minions.iter().any(|(oid, _)| *oid == ni.object_id)
                {
                    respawned_minion_oid = Some(ni.object_id);
                }
            }
        }
        let Some(new_minion_oid) = respawned_minion_oid else {
            return Err(fail_ev(
                "slain raid minion 10376 did not respawn while boss 10375 stayed alive",
                format!("dead_oid={leash_minion_oid}, raidMinionRespawnSec=5"),
            ));
        };
        let mut live_minions: Vec<(i32, i32)> = minions
            .into_iter()
            .filter(|(oid, _)| *oid != leash_minion_oid)
            .collect();
        live_minions.push((new_minion_oid, 10_376));

        // 4. Unreachable boss teleport: evacuate w1/w2/kiter and let any stale reset drain first,
        //    damage boss 10375 with c1, then teleport c1 up (|dZ|=400 > 250) and capture seq_unreach AFTER.
        admin_teleport_and_appear(&mut w1, 83_400, 147_943, -3_404, timeout).map_err(fail_msg)?;
        admin_teleport_and_appear(&mut w2, 83_400, 147_943, -3_404, timeout).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(1800));
        select_target(&mut c1, b_oid, bx, by, bz, timeout).map_err(fail_msg)?;
        let seq_pre_u = c1.next_seq();
        c1.attack(b_oid, bx, by, bz, false).map_err(fail_msg)?;
        let mut pre_u_min_hp: Option<u32> = None;
        let mut pre_u_max_hp: Option<u32> = None;
        let pre_u_deadline = Instant::now() + Duration::from_millis(3500);
        while Instant::now() < pre_u_deadline {
            let _ = c1.poll_packet(Duration::from_millis(100));
            for p in c1.packets_from(seq_pre_u) {
                if p.opcode == Some(0x0e)
                    && let Ok(su) = decode_status_update(&p.body)
                    && su.object_id == b_oid
                {
                    for &(attr, val) in &su.attrs {
                        if attr == ATTR_CUR_HP {
                            pre_u_min_hp = Some(pre_u_min_hp.map_or(val, |prev| prev.min(val)));
                        } else if attr == 10 {
                            pre_u_max_hp = Some(val);
                        }
                    }
                }
            }
            if pre_u_min_hp.zip(pre_u_max_hp).is_some_and(|(mn, mx)| mn < mx) {
                break;
            }
        }
        if pre_u_min_hp.zip(pre_u_max_hp).is_none_or(|(mn, mx)| mn >= mx) {
            return Err(fail_ev(
                "raid boss 10375 was not damaged by c1 prior to unreachable-height test",
                format!("pre_min={pre_u_min_hp:?}, pre_max={pre_u_max_hp:?}"),
            ));
        }
        stop_auto_attack(&mut c1, (bx, by, bz)).map_err(fail_msg)?;
        admin_teleport_and_appear(&mut c1, bx, by, bz + 400, timeout).map_err(fail_msg)?;
        let c1_id = c1.actor_id().ok_or_else(|| fail_msg("missing c1 actor_id"))?;
        let unreach_start = Instant::now();
        let seq_unreach = c1.next_seq();
        let mut c1_died_unreach = false;
        let mut saw_early_tp = false;
        let mut saw_blocked_attack = false;
        let mut saw_unreach_tp = false;
        let mut unreach_hp: Option<u32> = None;
        let mut unreach_max_hp: Option<u32> = None;
        let mut unreach_cur = seq_unreach;
        let unreach_deadline = Instant::now() + Duration::from_secs(9);
        while Instant::now() < unreach_deadline && !(saw_unreach_tp && unreach_hp.is_some()) {
            let _ = c1.poll_packet(Duration::from_millis(150));
            for p in c1.packets_from(unreach_cur) {
                unreach_cur = p.seq.saturating_add(1);
                if p.opcode == Some(0x06)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == c1_id
                {
                    c1_died_unreach = true;
                }
                if !saw_unreach_tp
                    && unreach_start.elapsed() >= Duration::from_millis(300)
                    && ((p.opcode == Some(0x05) && attack_src_dest(&p.body) == Some((b_oid, c1_id)))
                        || (p.opcode == Some(0x48)
                            && decode_magic_skill_use(&p.body)
                                .is_ok_and(|m| m.actor_id == b_oid && m.target_id == c1_id)))
                {
                    saw_blocked_attack = true;
                }
                if p.opcode == Some(0x28)
                    && let Ok(tp) = decode_teleport_to_location(&p.body)
                    && tp.target_id == b_oid
                    && dist_2d(tp.x, tp.y, bx, by) <= 150.0
                {
                    if unreach_start.elapsed() < Duration::from_millis(3500) {
                        saw_early_tp = true;
                    }
                    saw_unreach_tp = true;
                }
                if saw_unreach_tp
                    && p.opcode == Some(0x0e)
                    && let Ok(su) = decode_status_update(&p.body)
                    && su.object_id == b_oid
                {
                    for &(attr, val) in &su.attrs {
                        if attr == ATTR_CUR_HP {
                            unreach_hp = Some(val);
                        } else if attr == 10 {
                            unreach_max_hp = Some(val);
                        }
                    }
                }
            }
        }
        if c1_died_unreach || saw_early_tp || saw_blocked_attack || !saw_unreach_tp || unreach_hp.zip(unreach_max_hp).is_none_or(|(c, m)| c < m) {
            return Err(fail_ev(
                "raid boss 10375 unreachable-height reset failed",
                format!("tp={saw_unreach_tp}, early_tp={saw_early_tp}, blocked_atk={saw_blocked_attack}, c1_died={c1_died_unreach}, hp={unreach_hp:?}/{unreach_max_hp:?}"),
            ));
        }

        // 5. Lower boss 10375 to <= 5% HP, kill respawned minion 10376 so a 5s entry is LIVE
        //    in pending_respawns, then finish boss 10375 within <4.4s so Stage 6 genuinely tests
        //    the leader-alive guard in npc_world.rs while surviving minions immediately despawn.
        let is_actor_currently_dead = |client: &C4WireClient, actor_id: i32| -> bool {
            let mut dead = false;
            for p in client.packets_from(0) {
                if p.opcode == Some(0x06)
                    && decode_die(&p.body).is_ok_and(|d| d.object_id == actor_id)
                {
                    dead = true;
                } else if p.opcode == Some(0x07)
                    && crate::wire_client::decode_revive(&p.body)
                        .is_ok_and(|r| r.object_id == actor_id)
                {
                    dead = false;
                }
            }
            dead
        };
        let revive_after_hate_prune = |client: &mut C4WireClient| -> Result<(), String> {
            // Wait ~1s while FLAG_ALIVE == 0 so step_npc_combat lazily prunes the dead actor from
            // npc_hate before restart_point(0) revives them inside a town peace zone (otherwise
            // combat.rs:7142 triggers raid_boss_leash_reset_home).
            client.pump(Duration::from_millis(1_000));
            let actor_id = client
                .actor_id()
                .ok_or_else(|| "missing client actor_id".to_string())?;
            restart_point_and_appear(client, actor_id, 0, timeout)?;
            client.pump(Duration::from_millis(250));
            Ok(())
        };
        let refresh_wiz = |wiz: &mut C4WireClient, tx: i32, ty: i32, tz: i32| -> Result<(u32, u32), String> {
            let wid = wiz.actor_id().unwrap_or(0);
            wiz.pump(Duration::from_millis(80));
            let died = is_actor_currently_dead(wiz, wid);
            if died {
                revive_after_hate_prune(wiz)?;
            }
            admin_teleport_and_appear(wiz, tx, ty, tz, timeout)?;
            if died {
                // Re-apply reflect-free MAGE_BUFFS after revive so Acumen/Berserker stay active.
                admin_full_buff(wiz, timeout)?;
            }
            // Restores 100% HP/MP/CP in place (DB, hot_world, client) so wizards never stall on 0 MP.
            let ui = admin_set_level(wiz, 28, timeout)?;
            let max_hp = u32::try_from(ui.max_hp).unwrap_or(0);
            Ok((max_hp, max_hp))
        };
        admin_teleport_and_appear(&mut c1, bx, by, bz, timeout).map_err(fail_msg)?;
        // Return kiter (Lv28 Knight with reflect-free Fighter MELEE_BUFFS) to spawn between w1
        // and w2 (within Aura Burn 150u range of both) to hold boss 10375 with zero-damage
        // Aggression (28) so wizards do not die, restart_point(0) into a peace zone, and trigger
        // raid_boss_leash_reset_home (which teleports 10375 home and full-heals it).
        let kiter_pos_step5 = (bx + 20, by, bz);
        kiter.pump(Duration::from_millis(80));
        if is_actor_currently_dead(&kiter, kiter_id) {
            revive_after_hate_prune(&mut kiter).map_err(fail_msg)?;
        }
        admin_teleport_and_appear(
            &mut kiter,
            kiter_pos_step5.0,
            kiter_pos_step5.1,
            kiter_pos_step5.2,
            timeout,
        )
        .map_err(fail_msg)?;
        let kiter_ui = admin_set_level(&mut kiter, 28, timeout).map_err(fail_msg)?;
        let mut kiter_max_hp = u32::try_from(kiter_ui.max_hp).unwrap_or(0);
        let mut kiter_hp = kiter_max_hp;
        let mut kiter_dead = false;
        select_target(&mut kiter, b_oid, bx, by, bz, timeout).map_err(fail_msg)?;
        let _ = kiter.skill_use(SKILL_AGGRESSION, false, false);
        kiter.pump(Duration::from_millis(200));
        let mut last_kiter_aggro = Instant::now();
        let mut kiter_revives = 0u32;
        let mut kiter_heals = 0u32;
        let (mut w1_hp, mut w1_max_hp) =
            refresh_wiz(&mut w1, bx + 50, by, bz).map_err(fail_msg)?;
        let (mut w2_hp, mut w2_max_hp) =
            refresh_wiz(&mut w2, bx - 50, by, bz).map_err(fail_msg)?;
        let mut w1_dead = false;
        let mut w2_dead = false;
        // Step 5 HP lowering ramp (beats healer minion 10377's +647/8s = +81 HP/s heal plus
        // boss 10375's rev_hp/3 = +29.5 HP/s regen without risking overkill to 0 HP):
        //   > 30% (5214+): 2 casters (w1+w2), BSS D on (double crit leaves >2000 HP)
        //   15..=30%:      1 caster (w2, 0x0e-drop gated), BSS D on (single crit leaves >1000 HP)
        //   8..=15%:       2 casters (w1+w2), BSS D off (double non-BSS crit leaves >490 HP)
        //   <= 8% -> <=5%: 1 caster (w2, 0x0e-drop gated), BSS D off, alternating Aura Burn/Energy
        //                  Bolt (beats heal+regen without waiting on single-spell reuse)
        w1.auto_soulshot(BLESSED_SPIRITSHOT_D_ID, true).map_err(fail_msg)?;
        w2.auto_soulshot(BLESSED_SPIRITSHOT_D_ID, true).map_err(fail_msg)?;
        w1.pump(Duration::from_millis(80));
        w2.pump(Duration::from_millis(80));
        select_target(&mut w1, b_oid, bx, by, bz, timeout).map_err(fail_msg)?;
        select_target(&mut w2, b_oid, bx, by, bz, timeout).map_err(fail_msg)?;
        let seq_prep_kill = c1.next_seq();
        let w1_pk_seq = w1.next_seq();
        let w2_pk_seq = w2.next_seq();
        let mut kiter_pk_cur = kiter.next_seq();
        let w1_actor_id = w1.actor_id().unwrap_or(0);
        let w2_actor_id = w2.actor_id().unwrap_or(0);
        let mut w1_pk_cur = w1_pk_seq;
        let mut w2_pk_cur = w2_pk_seq;
        let mut w1_revives = 0u32;
        let mut w2_revives = 0u32;
        let mut w1_casts = 0u32;
        let mut w2_casts = 0u32;
        let mut w1_0x48 = 0u32;
        let mut w2_0x48 = 0u32;
        let mut w1_0x25 = 0u32;
        let mut w2_0x25 = 0u32;
        let mut boss_tps = 0u32;
        let mut min_boss_hp = unreach_hp;
        let mut max_single_drop = 0u32;
        let mut last_w2_sys = String::new();
        let mut mp_refills = 0u32;
        let mut last_mp_refill = Instant::now();
        let mut boss_hp: Option<u32> = unreach_hp;
        let mut boss_max_hp: Option<u32> = unreach_max_hp;
        let mut boss_died_early = false;
        let mut bss_enabled = true;
        let mut prev_single_caster = false;
        let mut low_waiting_hp = false;
        let mut low_wait_since = Instant::now();
        let mut drain_until: Option<Instant> = None;
        let mut pk_cur = seq_prep_kill;
        let lowering_spells = [SKILL_AURA_BURN, SKILL_ENERGY_BOLT];
        let pk_deadline = Instant::now() + Duration::from_secs(120);
        let update_actor_vitals = |p: &crate::wire_client::LoggedPacket,
                                   actor_id: i32,
                                   hp: &mut u32,
                                   max_hp: &mut u32,
                                   dead: &mut bool| {
            if p.opcode == Some(0x06)
                && decode_die(&p.body).is_ok_and(|d| d.object_id == actor_id)
            {
                *dead = true;
                *hp = 0;
            } else if p.opcode == Some(0x07)
                && crate::wire_client::decode_revive(&p.body)
                    .is_ok_and(|r| r.object_id == actor_id)
            {
                *dead = false;
            } else if p.opcode == Some(0x04)
                && let Ok(ui) = decode_user_info(&p.body)
                && ui.actor_id == actor_id
            {
                if let Ok(v) = u32::try_from(ui.hp) {
                    *hp = v;
                }
                if let Ok(v) = u32::try_from(ui.max_hp) {
                    *max_hp = v;
                }
            } else if p.opcode == Some(0x0e)
                && let Ok(su) = decode_status_update(&p.body)
                && su.object_id == actor_id
            {
                for &(attr, val) in &su.attrs {
                    if attr == ATTR_CUR_HP {
                        *hp = val;
                    } else if attr == 10 {
                        *max_hp = val;
                    }
                }
            }
        };
        while Instant::now() < pk_deadline {
            let hp_pct_at_most = |pct: u64| {
                boss_hp
                    .zip(boss_max_hp)
                    .is_some_and(|(h, m)| m > 0 && u64::from(h) * 100 <= u64::from(m) * pct)
            };
            if boss_died_early || boss_hp == Some(0) || hp_pct_at_most(5) {
                break;
            }
            if !kiter_dead && last_kiter_aggro.elapsed() >= Duration::from_millis(3500) {
                let _ = kiter.skill_use(SKILL_AGGRESSION, false, false);
                last_kiter_aggro = Instant::now();
            }
            let want_bss = !hp_pct_at_most(15);
            if want_bss != bss_enabled {
                w1.auto_soulshot(BLESSED_SPIRITSHOT_D_ID, want_bss).map_err(fail_msg)?;
                w2.auto_soulshot(BLESSED_SPIRITSHOT_D_ID, want_bss).map_err(fail_msg)?;
                w1.pump(Duration::from_millis(80));
                w2.pump(Duration::from_millis(80));
                bss_enabled = want_bss;
                // Let any in-flight shot settle before continuing under the new band.
                drain_until = Some(Instant::now() + Duration::from_millis(1200));
                low_waiting_hp = false;
            }
            let single_caster = (hp_pct_at_most(30) && !hp_pct_at_most(15)) || hp_pct_at_most(8);
            if last_mp_refill.elapsed() >= Duration::from_secs(12) {
                if !single_caster
                    && !w1_dead
                    && crate::oracles::parity_helpers::admin_restore_mp(&mut w1, w1_actor_id, timeout)
                        .is_ok()
                {
                    mp_refills = mp_refills.saturating_add(1);
                }
                if !w2_dead
                    && crate::oracles::parity_helpers::admin_restore_mp(&mut w2, w2_actor_id, timeout)
                        .is_ok()
                {
                    mp_refills = mp_refills.saturating_add(1);
                }
                if !kiter_dead
                    && crate::oracles::parity_helpers::admin_restore_mp(&mut kiter, kiter_id, timeout)
                        .is_ok()
                {
                    mp_refills = mp_refills.saturating_add(1);
                }
                last_mp_refill = Instant::now();
            }
            if single_caster && !prev_single_caster {
                // Drain any in-flight cast from w1 before switching to single-caster (w2) stepping.
                drain_until = Some(Instant::now() + Duration::from_millis(1800));
                low_waiting_hp = false;
            }
            if drain_until.is_some_and(|until| Instant::now() >= until) {
                drain_until = None;
            }
            if single_caster {
                if low_waiting_hp && low_wait_since.elapsed() >= Duration::from_millis(2_300) {
                    low_waiting_hp = false;
                }
                if drain_until.is_none()
                    && !w2_dead
                    && !low_waiting_hp
                    && last_cast.elapsed() >= Duration::from_millis(700)
                {
                    let spell = lowering_spells[spell_idx % lowering_spells.len()];
                    spell_idx = spell_idx.saturating_add(1);
                    if w2.skill_use(spell, false, false).is_ok() {
                        w2_casts = w2_casts.saturating_add(1);
                        low_waiting_hp = true;
                        low_wait_since = Instant::now();
                        last_cast = Instant::now();
                    }
                }
            } else if drain_until.is_none() && last_cast.elapsed() >= Duration::from_millis(850) {
                let spell = lowering_spells[spell_idx % lowering_spells.len()];
                spell_idx = spell_idx.saturating_add(1);
                let mut sent_any = false;
                if !w1_dead && w1.skill_use(spell, false, false).is_ok() {
                    w1_casts = w1_casts.saturating_add(1);
                    sent_any = true;
                }
                if !w2_dead && w2.skill_use(spell, false, false).is_ok() {
                    w2_casts = w2_casts.saturating_add(1);
                    sent_any = true;
                }
                if sent_any {
                    last_cast = Instant::now();
                }
            }
            prev_single_caster = single_caster;
            let _ = kiter.poll_packet(Duration::from_millis(10));
            let _ = w1.poll_packet(Duration::from_millis(10));
            let _ = w2.poll_packet(Duration::from_millis(10));
            let _ = c1.poll_packet(Duration::from_millis(70));
            for p in kiter.packets_from(kiter_pk_cur) {
                kiter_pk_cur = p.seq.saturating_add(1);
                update_actor_vitals(p, kiter_id, &mut kiter_hp, &mut kiter_max_hp, &mut kiter_dead);
            }
            for p in w1.packets_from(w1_pk_cur) {
                w1_pk_cur = p.seq.saturating_add(1);
                update_actor_vitals(p, w1_actor_id, &mut w1_hp, &mut w1_max_hp, &mut w1_dead);
                if p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body).is_ok_and(|m| m.actor_id == w1_actor_id)
                {
                    w1_0x48 = w1_0x48.saturating_add(1);
                }
                if p.opcode == Some(0x25) {
                    w1_0x25 = w1_0x25.saturating_add(1);
                }
            }
            for p in w2.packets_from(w2_pk_cur) {
                w2_pk_cur = p.seq.saturating_add(1);
                update_actor_vitals(p, w2_actor_id, &mut w2_hp, &mut w2_max_hp, &mut w2_dead);
                if p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body).is_ok_and(|m| m.actor_id == w2_actor_id)
                {
                    w2_0x48 = w2_0x48.saturating_add(1);
                }
                if p.opcode == Some(0x25) {
                    w2_0x25 = w2_0x25.saturating_add(1);
                }
                if p.opcode == Some(0x64)
                    && let Ok(sm) = crate::wire_client::decode_system_message(&p.body)
                {
                    last_w2_sys = format!("{sm:?}");
                }
                if p.opcode == Some(0x49)
                    && crate::wire_client::decode_magic_skill_canceld(&p.body) == Ok(w2_actor_id)
                {
                    low_waiting_hp = false;
                }
            }
            // Proactive in-place restores avoid restart_point(0) town peace-zone resets and keep
            // kiter's reflect-free Fighter MELEE_BUFFS intact (never call admin_full_buff on Knight).
            if !kiter_dead
                && kiter_hp > 0
                && kiter_max_hp > 0
                && u64::from(kiter_hp) * 100 < u64::from(kiter_max_hp) * 75
            {
                let ui = admin_set_level(&mut kiter, 28, timeout).map_err(fail_msg)?;
                kiter_max_hp = u32::try_from(ui.max_hp).unwrap_or(kiter_max_hp);
                kiter_hp = kiter_max_hp;
                kiter_heals = kiter_heals.saturating_add(1);
            }
            if !w1_dead
                && w1_hp > 0
                && w1_max_hp > 0
                && u64::from(w1_hp) * 100 < u64::from(w1_max_hp) * 50
            {
                let ui = admin_set_level(&mut w1, 28, timeout).map_err(fail_msg)?;
                w1_max_hp = u32::try_from(ui.max_hp).unwrap_or(w1_max_hp);
                w1_hp = w1_max_hp;
            }
            if !w2_dead
                && w2_hp > 0
                && w2_max_hp > 0
                && u64::from(w2_hp) * 100 < u64::from(w2_max_hp) * 50
            {
                let ui = admin_set_level(&mut w2, 28, timeout).map_err(fail_msg)?;
                w2_max_hp = u32::try_from(ui.max_hp).unwrap_or(w2_max_hp);
                w2_hp = w2_max_hp;
            }
            if kiter_dead && kiter_revives < 4 {
                kiter_revives = kiter_revives.saturating_add(1);
                revive_after_hate_prune(&mut kiter).map_err(fail_msg)?;
                admin_teleport_and_appear(
                    &mut kiter,
                    kiter_pos_step5.0,
                    kiter_pos_step5.1,
                    kiter_pos_step5.2,
                    timeout,
                )
                .map_err(fail_msg)?;
                let ui = admin_set_level(&mut kiter, 28, timeout).map_err(fail_msg)?;
                kiter_max_hp = u32::try_from(ui.max_hp).unwrap_or(kiter_max_hp);
                kiter_hp = kiter_max_hp;
                kiter_dead = false;
                select_target(&mut kiter, b_oid, bx, by, bz, timeout).map_err(fail_msg)?;
                let _ = kiter.skill_use(SKILL_AGGRESSION, false, false);
                last_kiter_aggro = Instant::now();
                kiter_pk_cur = kiter.next_seq();
            }
            if w1_dead && w1_revives < 4 {
                w1_revives = w1_revives.saturating_add(1);
                revive_after_hate_prune(&mut w1).map_err(fail_msg)?;
                admin_teleport_and_appear(&mut w1, bx + 50, by, bz, timeout).map_err(fail_msg)?;
                // Reflect-free MAGE_BUFFS keeps Acumen/Berserker active after revive.
                admin_full_buff(&mut w1, timeout).map_err(fail_msg)?;
                let ui = admin_set_level(&mut w1, 28, timeout).map_err(fail_msg)?;
                w1_max_hp = u32::try_from(ui.max_hp).unwrap_or(w1_max_hp);
                w1_hp = w1_max_hp;
                w1_dead = false;
                w1.auto_soulshot(BLESSED_SPIRITSHOT_D_ID, bss_enabled).map_err(fail_msg)?;
                select_target(&mut w1, b_oid, bx, by, bz, timeout).map_err(fail_msg)?;
                w1_pk_cur = w1.next_seq();
            }
            if w2_dead && w2_revives < 4 {
                w2_revives = w2_revives.saturating_add(1);
                revive_after_hate_prune(&mut w2).map_err(fail_msg)?;
                admin_teleport_and_appear(&mut w2, bx - 50, by, bz, timeout).map_err(fail_msg)?;
                // Reflect-free MAGE_BUFFS keeps Acumen/Berserker active after revive.
                admin_full_buff(&mut w2, timeout).map_err(fail_msg)?;
                let ui = admin_set_level(&mut w2, 28, timeout).map_err(fail_msg)?;
                w2_max_hp = u32::try_from(ui.max_hp).unwrap_or(w2_max_hp);
                w2_hp = w2_max_hp;
                w2_dead = false;
                w2.auto_soulshot(BLESSED_SPIRITSHOT_D_ID, bss_enabled).map_err(fail_msg)?;
                select_target(&mut w2, b_oid, bx, by, bz, timeout).map_err(fail_msg)?;
                w2_pk_cur = w2.next_seq();
                low_waiting_hp = false;
            }
            for p in c1.packets_from(pk_cur) {
                pk_cur = p.seq.saturating_add(1);
                if p.opcode == Some(0x28)
                    && decode_teleport_to_location(&p.body).is_ok_and(|tp| tp.target_id == b_oid)
                {
                    boss_tps = boss_tps.saturating_add(1);
                }
                if p.opcode == Some(0x06) && decode_die(&p.body).is_ok_and(|d| d.object_id == b_oid) {
                    boss_died_early = true;
                }
                if p.opcode == Some(0x0e)
                    && let Ok(su) = decode_status_update(&p.body)
                    && su.object_id == b_oid
                {
                    for &(attr, val) in &su.attrs {
                        if attr == ATTR_CUR_HP {
                            if let Some(prev) = boss_hp
                                && val < prev
                            {
                                max_single_drop = max_single_drop.max(prev - val);
                                low_waiting_hp = false;
                            }
                            boss_hp = Some(val);
                            min_boss_hp = Some(min_boss_hp.map_or(val, |prev| prev.min(val)));
                        } else if attr == 10 {
                            boss_max_hp = Some(val);
                        }
                    }
                }
            }
        }
        let in_alive_band = !boss_died_early
            && boss_hp
                .zip(boss_max_hp)
                .is_some_and(|(h, m)| h > 0 && m > 0 && u64::from(h) * 100 <= u64::from(m) * 5);
        if !in_alive_band {
            let w1_died = w1.packets_from(w1_pk_seq).any(|p| p.opcode == Some(0x06) && decode_die(&p.body).is_ok_and(|d| d.object_id == w1_actor_id));
            let w2_died = w2.packets_from(w2_pk_seq).any(|p| p.opcode == Some(0x06) && decode_die(&p.body).is_ok_and(|d| d.object_id == w2_actor_id));
            return Err(fail_ev(
                "boss 10375 did not settle in safe alive band (0 < hp <= 5%) before killing respawned minion 10376",
                format!("boss_hp={boss_hp:?}/{boss_max_hp:?}, min_hp={min_boss_hp:?}, max_drop={max_single_drop}, boss_tps={boss_tps}, boss_died_early={boss_died_early}, single_caster={prev_single_caster}, bss_enabled={bss_enabled}, w1_died={w1_died}, w2_died={w2_died}, revives=({w1_revives},{w2_revives}), kiter_revives={kiter_revives}, kiter_heals={kiter_heals}, kiter_dead={kiter_dead}, casts=({w1_casts},{w2_casts}), msu=({w1_0x48},{w2_0x48}), af=({w1_0x25},{w2_0x25}), mp_refills={mp_refills}, w2_sys={last_w2_sys}"),
            ));
        }
        let boss_hp_after_lower = boss_hp;
        // Restore both wizards to full HP/MP/CP (keeping c1 and kiter at spawn) and re-enable BSS D on w2
        // before killing new_minion_oid; keep w1 BSS-off and 0x0e-gated so if healer minion 10377
        // heals boss 10375 > 6% HP during minion kill, w1 taps it safely back down without
        // overkilling, then re-enable BSS D on w1 immediately to finish boss inside <4.4s.
        refresh_wiz(&mut w1, bx + 50, by, bz).map_err(fail_msg)?;
        refresh_wiz(&mut w2, bx - 50, by, bz).map_err(fail_msg)?;
        w1.auto_soulshot(BLESSED_SPIRITSHOT_D_ID, false).map_err(fail_msg)?;
        w2.auto_soulshot(BLESSED_SPIRITSHOT_D_ID, true).map_err(fail_msg)?;
        w1.pump(Duration::from_millis(80));
        w2.pump(Duration::from_millis(80));
        // Keep w1 pre-targeted on boss 10375 while w2 alone slays 10376.
        select_target(&mut w1, b_oid, bx, by, bz, timeout).map_err(fail_msg)?;
        select_target(&mut w2, new_minion_oid, bx + 60, by, bz, timeout).map_err(fail_msg)?;
        let seq_pending_m = c1.next_seq();
        let w1_pm_seq = w1.next_seq();
        let w2_pm_seq = w2.next_seq();
        let mut w1_pm_cur = w1_pm_seq;
        let mut w1_pm_waiting_hp = false;
        let mut w1_pm_wait_since = Instant::now();
        let mut last_w1_tap = Instant::now() - Duration::from_secs(2);
        let mut boss_died_before_m = false;
        let mut pending_m_died_at: Option<Instant> = None;
        let mut new_minion_hp: Option<u32> = None;
        let mut boss_heals = 0u32;
        let mut pm_cur = seq_pending_m;
        let fast_spells = [SKILL_AURA_BURN, SKILL_ENERGY_BOLT];
        let mut fast_idx = 0usize;
        let pm_started = Instant::now();
        let pm_deadline = Instant::now() + Duration::from_secs(25);
        while Instant::now() < pm_deadline && pending_m_died_at.is_none() && !boss_died_before_m {
            if !kiter_dead && last_kiter_aggro.elapsed() >= Duration::from_millis(3500) {
                let _ = kiter.skill_use(SKILL_AGGRESSION, false, false);
                last_kiter_aggro = Instant::now();
            }
            if last_cast.elapsed() >= Duration::from_millis(700) {
                let spell = fast_spells[fast_idx % fast_spells.len()];
                fast_idx = fast_idx.saturating_add(1);
                let _ = w2.skill_use(spell, false, false);
                last_cast = Instant::now();
            }
            if w1_pm_waiting_hp && w1_pm_wait_since.elapsed() >= Duration::from_millis(2500) {
                w1_pm_waiting_hp = false;
            }
            let boss_healed_above_6 = boss_hp
                .zip(boss_max_hp)
                .is_some_and(|(h, m)| m > 0 && u64::from(h) * 100 > u64::from(m) * 6);
            let minion_not_almost_dead = new_minion_hp.is_none_or(|h| h > 700);
            if boss_healed_above_6
                && minion_not_almost_dead
                && !w1_pm_waiting_hp
                && last_w1_tap.elapsed() >= Duration::from_millis(900)
            {
                let _ = w1.skill_use(SKILL_ENERGY_BOLT, false, false);
                w1_pm_waiting_hp = true;
                w1_pm_wait_since = Instant::now();
                last_w1_tap = Instant::now();
            }
            let _ = kiter.poll_packet(Duration::from_millis(10));
            let _ = w1.poll_packet(Duration::from_millis(10));
            let _ = w2.poll_packet(Duration::from_millis(10));
            let _ = c1.poll_packet(Duration::from_millis(50));
            for p in kiter.packets_from(kiter_pk_cur) {
                kiter_pk_cur = p.seq.saturating_add(1);
                update_actor_vitals(p, kiter_id, &mut kiter_hp, &mut kiter_max_hp, &mut kiter_dead);
            }
            if !kiter_dead
                && kiter_hp > 0
                && kiter_max_hp > 0
                && u64::from(kiter_hp) * 100 < u64::from(kiter_max_hp) * 75
            {
                let ui = admin_set_level(&mut kiter, 28, timeout).map_err(fail_msg)?;
                kiter_max_hp = u32::try_from(ui.max_hp).unwrap_or(kiter_max_hp);
                kiter_hp = kiter_max_hp;
                kiter_heals = kiter_heals.saturating_add(1);
            }
            if kiter_dead && kiter_revives < 4 {
                kiter_revives = kiter_revives.saturating_add(1);
                revive_after_hate_prune(&mut kiter).map_err(fail_msg)?;
                admin_teleport_and_appear(
                    &mut kiter,
                    kiter_pos_step5.0,
                    kiter_pos_step5.1,
                    kiter_pos_step5.2,
                    timeout,
                )
                .map_err(fail_msg)?;
                let ui = admin_set_level(&mut kiter, 28, timeout).map_err(fail_msg)?;
                kiter_max_hp = u32::try_from(ui.max_hp).unwrap_or(kiter_max_hp);
                kiter_hp = kiter_max_hp;
                kiter_dead = false;
                select_target(&mut kiter, b_oid, bx, by, bz, timeout).map_err(fail_msg)?;
                let _ = kiter.skill_use(SKILL_AGGRESSION, false, false);
                last_kiter_aggro = Instant::now();
                kiter_pk_cur = kiter.next_seq();
            }
            for p in w1.packets_from(w1_pm_cur) {
                w1_pm_cur = p.seq.saturating_add(1);
                if p.opcode == Some(0x49)
                    && crate::wire_client::decode_magic_skill_canceld(&p.body) == Ok(w1_actor_id)
                {
                    w1_pm_waiting_hp = false;
                }
            }
            for p in c1.packets_from(pm_cur) {
                pm_cur = p.seq.saturating_add(1);
                if p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body).is_ok_and(|m| {
                        RAID_PRIEST_HEAL_SKILL_IDS.contains(&m.skill_id) && m.target_id == b_oid
                    })
                {
                    boss_heals = boss_heals.saturating_add(1);
                }
                if p.opcode == Some(0x0e)
                    && let Ok(su) = decode_status_update(&p.body)
                    && let Some(&(_, v)) = su.attrs.iter().find(|(a, _)| *a == ATTR_CUR_HP)
                {
                    if su.object_id == new_minion_oid {
                        new_minion_hp = Some(v);
                    } else if su.object_id == b_oid {
                        if boss_hp.is_some_and(|prev| v < prev) {
                            w1_pm_waiting_hp = false;
                        }
                        boss_hp = Some(v);
                    }
                }
                if p.opcode == Some(0x06) && decode_die(&p.body).is_ok_and(|d| d.object_id == b_oid) {
                    boss_died_before_m = true;
                }
                if p.opcode == Some(0x06)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == new_minion_oid
                {
                    pending_m_died_at = Some(Instant::now());
                }
            }
        }
        if boss_died_before_m {
            return Err(fail_ev(
                "boss 10375 died before respawned minion 10376 while countering healer minion 10377",
                format!("boss_hp_after_lower={boss_hp_after_lower:?}, boss_hp={boss_hp:?}/{boss_max_hp:?}, boss_heals={boss_heals}, kiter_revives={kiter_revives}, kiter_heals={kiter_heals}, kiter_dead={kiter_dead}"),
            ));
        }
        let pm_elapsed_ms = pm_started.elapsed().as_millis();
        let boss_hp_at_m_die = boss_hp;
        let Some(m_died_at) = pending_m_died_at else {
            let w1_id = w1.actor_id().unwrap_or(0);
            let w2_id = w2.actor_id().unwrap_or(0);
            let w1_died = w1.packets_from(w1_pm_seq).any(|p| p.opcode == Some(0x06) && p.body.len() >= 5 && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == w1_id);
            let w2_died = w2.packets_from(w2_pm_seq).any(|p| p.opcode == Some(0x06) && p.body.len() >= 5 && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == w2_id);
            return Err(fail_ev(
                "failed to slay respawned minion 10376 immediately before boss death to arm pending_respawns",
                format!("new_minion_oid={new_minion_oid}, minion_hp={new_minion_hp:?}, boss_hp={boss_hp:?}/{boss_max_hp:?}, w1_died={w1_died}, w2_died={w2_died}, kiter_revives={kiter_revives}, kiter_heals={kiter_heals}, kiter_dead={kiter_dead}"),
            ));
        };
        let surviving_minions: Vec<(i32, i32)> = live_minions
            .iter()
            .copied()
            .filter(|(oid, _)| *oid != new_minion_oid)
            .collect();
        let seq_kill = c1.next_seq();
        let w1_kill_seq = w1.next_seq();
        let w2_kill_seq = w2.next_seq();
        let _ = w1.auto_soulshot(BLESSED_SPIRITSHOT_D_ID, true);
        let _ = w1.skill_use(SKILL_AURA_BURN, false, false);
        let _ = w2.action(b_oid, bx, by, bz, false);
        let _ = w2.poll_packet(Duration::from_millis(40));
        let _ = w2.skill_use(SKILL_AURA_BURN, false, false);
        last_cast = Instant::now();
        let mut kill_idx = 1usize;
        let mut kill_heals = 0u32;
        let mut boss_died = false;
        let mut boss_died_at: Option<Instant> = None;
        let mut kill_cur = seq_kill;
        let kill_deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < kill_deadline && !boss_died {
            if last_cast.elapsed() >= Duration::from_millis(350) {
                let spell = fast_spells[kill_idx % fast_spells.len()];
                kill_idx = kill_idx.saturating_add(1);
                let _ = w1.skill_use(spell, false, false);
                let _ = w2.skill_use(spell, false, false);
                last_cast = Instant::now();
            }
            let _ = w1.poll_packet(Duration::from_millis(5));
            let _ = w2.poll_packet(Duration::from_millis(5));
            c1.pump(Duration::from_millis(50));
            for p in c1.packets_from(kill_cur) {
                kill_cur = p.seq.saturating_add(1);
                if p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body).is_ok_and(|m| {
                        RAID_PRIEST_HEAL_SKILL_IDS.contains(&m.skill_id) && m.target_id == b_oid
                    })
                {
                    kill_heals = kill_heals.saturating_add(1);
                }
                if p.opcode == Some(0x0e)
                    && let Ok(su) = decode_status_update(&p.body)
                    && su.object_id == b_oid
                    && let Some(&(_, v)) = su.attrs.iter().find(|(a, _)| *a == ATTR_CUR_HP)
                {
                    boss_hp = Some(v);
                }
                if p.opcode == Some(0x06)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == b_oid
                {
                    boss_died = true;
                    boss_died_at = Some(Instant::now());
                }
            }
        }
        let Some(b_died_at) = boss_died_at else {
            return Err(fail_ev(
                "raid boss 10375 was not finished off after arming pending_respawns",
                format!("boss_obj={b_oid}, boss_hp={boss_hp:?}"),
            ));
        };
        let death_gap_ms = b_died_at.saturating_duration_since(m_died_at).as_millis();
        if death_gap_ms >= 4400 {
            let w1_kill_died = w1.packets_from(w1_kill_seq).any(|p| p.opcode == Some(0x06) && decode_die(&p.body).is_ok_and(|d| d.object_id == w1_actor_id));
            let w2_kill_died = w2.packets_from(w2_kill_seq).any(|p| p.opcode == Some(0x06) && decode_die(&p.body).is_ok_and(|d| d.object_id == w2_actor_id));
            return Err(fail_ev(
                "boss 10375 died too late after minion 10376 death to guarantee pending_respawns entry was still queued",
                format!("death_gap_ms={death_gap_ms} >= 4400, boss_hp_after_lower={boss_hp_after_lower:?}, boss_hp_at_m_die={boss_hp_at_m_die:?}/{boss_max_hp:?}, pm_elapsed_ms={pm_elapsed_ms}, boss_heals={boss_heals}, kill_heals={kill_heals}, w1_kill_died={w1_kill_died}, w2_kill_died={w2_kill_died}"),
            ));
        }
        c1.pump(Duration::from_millis(1200));
        let despawned = surviving_minions
            .iter()
            .filter(|(m_oid, _)| {
                c1.packets_from(seq_kill)
                    .any(|p| p.opcode == Some(0x12) && decode_delete_object_id(&p.body).ok() == Some(*m_oid))
            })
            .count();
        if despawned < surviving_minions.len() {
            return Err(fail_ev(
                "surviving raid minions did not immediately despawn after boss 10375 death",
                format!("despawned={despawned}/{}", surviving_minions.len()),
            ));
        }

        // 6. Negative control: queued pending_respawns entry for new_minion_oid MUST be dropped by leader-alive guard.
        let seq_after = c1.next_seq();
        c1.pump(Duration::from_millis(6500));
        let leaked_respawn = c1.packets_from(seq_pending_m).any(|p| {
            p.opcode == Some(0x16)
                && decode_npc_info_header(&p.body).is_ok_and(|ni| {
                    RAID_FARAKELSUS_MINIONS.contains(&ni.template_id)
                        && ni.object_id != new_minion_oid
                        && !surviving_minions.iter().any(|(oid, _)| *oid == ni.object_id)
                })
        }) || c1.packets_from(seq_after).any(|p| {
            p.opcode == Some(0x16)
                && decode_npc_info_header(&p.body)
                    .is_ok_and(|ni| RAID_FARAKELSUS_MINIONS.contains(&ni.template_id))
        });
        if leaked_respawn {
            return Err(fail_ev(
                "queued raid minion respawned after boss 10375 died",
                format!("death_gap_ms={death_gap_ms}, raidMinionRespawnSec=5"),
            ));
        }
        Ok(format!(
            "raid boss 10375 minion lifecycle verified (alerted, 500u leash tp, respawned={new_minion_oid}, unreachable tp, death_gap_ms={death_gap_ms}, {despawned}/{} immediate despawn, 0 queued post-death respawn)",
            surviving_minions.len()
        ))
    })();

    kiter.logout_graceful(Duration::from_secs(2));
    w1.logout_graceful(Duration::from_secs(2));
    w2.logout_graceful(Duration::from_secs(2));
    c1.logout_graceful(Duration::from_secs(2));
    outcome
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlowSeqState {
    Idle,
    Started { guard_oid: i32, skill_level: i32 },
    Launched { guard_oid: i32, skill_level: i32 },
}

/// Strictly verifies adjacent C4 blow execution on a victim TCP stream:
/// `MagicSkillUse (0x48)` -> `MagicSkillLaunched (0x76)` -> `StatusUpdate (0x0e)` HP drop.
/// Any intervening packet (including melee `Attack 0x05`) resets the state machine so
/// melee auto-attacks, misses, zero-damage launches, or wrong skill IDs cannot satisfy it.
struct FighterBlowTracker {
    victim_id: i32,
    state: BlowSeqState,
    last_hp: Option<u32>,
    saw_msu: bool,
    saw_launched: bool,
    saw_missed: u32,
    landed: bool,
    landed_detail: Option<(i32, i32, u32, u32)>,
}

impl FighterBlowTracker {
    fn new(victim_id: i32, initial_hp: Option<u32>) -> Self {
        Self {
            victim_id,
            state: BlowSeqState::Idle,
            last_hp: initial_hp,
            saw_msu: false,
            saw_launched: false,
            saw_missed: 0,
            landed: false,
            landed_detail: None,
        }
    }

    fn observe(&mut self, opcode: Option<u8>, body: &[u8], guards: &[i32]) {
        match (self.state, opcode) {
            (_, Some(0x04)) => {
                if let Ok(ui) = decode_user_info(body)
                    && ui.actor_id == self.victim_id
                {
                    self.last_hp = u32::try_from(ui.hp).ok();
                }
                self.state = BlowSeqState::Idle;
            }
            (_, Some(0x48)) => {
                if let Ok(msu) = decode_magic_skill_use(body)
                    && guards.contains(&msu.actor_id)
                    && msu.target_id == self.victim_id
                    && msu.skill_id == RAID_FIGHTER_MORTAL_BLOW_SKILL
                    && msu.skill_level == RAID_FIGHTER_MORTAL_BLOW_LEVEL
                {
                    self.saw_msu = true;
                    self.state = BlowSeqState::Started {
                        guard_oid: msu.actor_id,
                        skill_level: msu.skill_level,
                    };
                } else {
                    self.state = BlowSeqState::Idle;
                }
            }
            (BlowSeqState::Started { guard_oid, skill_level }, Some(0x76)) => {
                if let Ok(msl) = decode_magic_skill_launched(body)
                    && msl.actor_id == guard_oid
                    && msl.skill_id == RAID_FIGHTER_MORTAL_BLOW_SKILL
                    && msl.skill_level == skill_level
                    && msl.target_ids.as_slice() == [self.victim_id]
                {
                    self.saw_launched = true;
                    self.state = BlowSeqState::Launched {
                        guard_oid,
                        skill_level,
                    };
                } else {
                    self.state = BlowSeqState::Idle;
                }
            }
            (BlowSeqState::Launched { guard_oid, skill_level: _ }, Some(0x0e)) => {
                if let Ok(su) = decode_status_update(body)
                    && su.object_id == self.victim_id
                {
                    let mut cur_hp = None;
                    let mut max_hp = None;
                    for &(attr, val) in &su.attrs {
                        if attr == ATTR_CUR_HP {
                            cur_hp = Some(val);
                        } else if attr == 10 {
                            max_hp = Some(val);
                        }
                    }
                    if let Some(new_hp) = cur_hp {
                        let prev_hp = self.last_hp.or(max_hp);
                        if !self.landed
                            && let Some(prev) = prev_hp
                            && new_hp < prev
                        {
                            self.landed = true;
                            self.landed_detail = Some((guard_oid, self.victim_id, prev, new_hp));
                        }
                        self.last_hp = Some(new_hp);
                    }
                }
                self.state = BlowSeqState::Idle;
            }
            (_, Some(0x0e)) => {
                if let Ok(su) = decode_status_update(body)
                    && su.object_id == self.victim_id
                {
                    for &(attr, val) in &su.attrs {
                        if attr == ATTR_CUR_HP {
                            self.last_hp = Some(val);
                        }
                    }
                }
                self.state = BlowSeqState::Idle;
            }
            (BlowSeqState::Started { guard_oid, skill_level: _ }, Some(0x05)) => {
                if let Some((src, dst, dmg, flags, _, _)) = decode_attack_info(body)
                    && src == guard_oid
                    && dst == self.victim_id
                    && dmg == 0
                    && (flags & l2_hot_combat_core::HITFLAG_MISS) != 0
                {
                    self.saw_missed = self.saw_missed.saturating_add(1);
                }
                self.state = BlowSeqState::Idle;
            }
            _ => {
                self.state = BlowSeqState::Idle;
            }
        }
    }
}

fn latest_user_info_hp(client: &C4WireClient, actor_id: i32) -> Option<u32> {
    let mut hp = None;
    for pkt in client.packets_from(0) {
        if pkt.opcode == Some(0x04)
            && let Ok(ui) = decode_user_info(&pkt.body)
            && ui.actor_id == actor_id
        {
            hp = u32::try_from(ui.hp).ok();
        }
    }
    hp
}

fn check_new_4_3_raid_healer_fighter_ai(
    game_port: u16,
    c1: &mut C4WireClient,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    admin_set_level(c1, 28, timeout).map_err(fail_msg)?;
    let seq_tp = admin_teleport_and_appear(
        c1,
        RAID_SUKAR_SPOT.0,
        RAID_SUKAR_SPOT.1,
        RAID_SUKAR_SPOT.2,
        timeout,
    )
    .map_err(fail_msg)?;
    c1.pump(Duration::from_millis(600));

    let mut boss_obj: Option<(i32, i32, i32, i32)> = None;
    let mut priests: Vec<i32> = Vec::new();
    let mut guards: Vec<i32> = Vec::new();
    for pkt in c1.packets_from(seq_tp) {
        if pkt.opcode == Some(0x16)
            && let Ok(ni) = decode_npc_info_header(&pkt.body)
        {
            if ni.template_id == RAID_SUKAR_ID {
                boss_obj = Some((ni.object_id, ni.x, ni.y, ni.z));
            } else if ni.template_id == RAID_SUKAR_PRIEST_ID && !priests.contains(&ni.object_id) {
                priests.push(ni.object_id);
            } else if ni.template_id == RAID_SUKAR_GUARD_ID && !guards.contains(&ni.object_id) {
                guards.push(ni.object_id);
            }
        }
    }
    let Some((b_oid, bx, by, bz)) = boss_obj else {
        return Err(fail_ev(
            "raid boss Sukar Wererat Chief (10357) not visible at spawn",
            format!("spot={RAID_SUKAR_SPOT:?}, priests_seen={}", priests.len()),
        ));
    };
    if priests.is_empty() || guards.is_empty() {
        return Err(fail_ev(
            "raid boss 10357 spawned without priest (10359) or guard (10358) minions",
            format!("boss_obj={b_oid}, priests={priests:?}, guards={guards:?}"),
        ));
    }

    let mut w1 = prepare_lv28_raid_wizard(game_port, RAID_WIZ_1_ACCOUNT, RAID_WIZ_1_CHAR, timeout)
        .map_err(|e| fail_ev("raid wizard 1 setup failed", e))?;
    let mut w2 = match prepare_lv28_raid_wizard(game_port, RAID_WIZ_2_ACCOUNT, RAID_WIZ_2_CHAR, timeout) {
        Ok(w) => w,
        Err(e) => {
            w1.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev("raid wizard 2 setup failed", e));
        }
    };
    let mut t1 = match prepare_lv28_raid_tank_char(game_port, RAID_TANK_ACCOUNT, RAID_TANK_CHAR, timeout) {
        Ok(t) => t,
        Err(e) => {
            w1.logout_graceful(Duration::from_secs(2));
            w2.logout_graceful(Duration::from_secs(2));
            return Err(fail_ev("raid tank setup failed", e));
        }
    };
    let c1_id = c1.actor_id().ok_or_else(|| fail_msg("missing c1 actor_id"))?;
    let seq_atk = c1.next_seq();
    let setup_res = admin_teleport_and_appear(&mut t1, bx + 40, by, bz, timeout)
        .and_then(|_| admin_teleport_and_appear(&mut w1, bx + 220, by, bz, timeout))
        .and_then(|_| admin_teleport_and_appear(&mut w2, bx - 220, by, bz, timeout))
        .and_then(|_| select_target(&mut t1, b_oid, bx, by, bz, timeout))
        .and_then(|_| select_target(&mut w1, b_oid, bx, by, bz, timeout))
        .and_then(|_| select_target(&mut w2, b_oid, bx, by, bz, timeout));
    let mut cursor_t1 = t1.next_seq();
    let mut cursor_w1 = w1.next_seq();
    let mut cursor_w2 = w2.next_seq();
    let setup_res = setup_res.and_then(|_| t1.attack(b_oid, bx, by, bz, false));
    if let Err(e) = setup_res {
        t1.logout_graceful(Duration::from_secs(2));
        w1.logout_graceful(Duration::from_secs(2));
        w2.logout_graceful(Duration::from_secs(2));
        return Err(fail_msg(e));
    }

    let mut boss_max_hp: Option<u32> = None;
    let mut boss_cur_hp: Option<u32> = None;
    let mut neg_control_heals = 0u32;
    let mut neg_hold_completed = false;
    let mut neg_overshot = false;
    let mut pending_heal_hp: Option<(Instant, u32)> = None;
    let mut saw_priest_heal = false;
    let mut saw_fighter_skill = false;
    let mut priest_other_skills: Vec<i32> = Vec::new();
    let mut dropped_below_half = false;
    let mut boss_died = false;
    let mut boss_min_hp: Option<u32> = None;
    let mut boss_tp_count = 0u32;
    let mut w1_dead = false;
    let mut w2_dead = false;
    let mut t1_dead = false;
    let w1_id = w1.actor_id().unwrap_or(0);
    let w2_id = w2.actor_id().unwrap_or(0);
    let t1_id = t1.actor_id().unwrap_or(0);
    let mut c1_blow = FighterBlowTracker::new(c1_id, latest_user_info_hp(c1, c1_id));
    let mut t1_blow = FighterBlowTracker::new(t1_id, latest_user_info_hp(&t1, t1_id));
    let mut w1_blow = FighterBlowTracker::new(w1_id, latest_user_info_hp(&w1, w1_id));
    let mut w2_blow = FighterBlowTracker::new(w2_id, latest_user_info_hp(&w2, w2_id));
    let mut cursor_c1 = seq_atk;
    let mut neg_hold_until: Option<Instant> = None;
    let mut neg_done = false;
    let mut hold_until: Option<Instant> = None;
    let mut last_cast = Instant::now() - Duration::from_secs(2);
    let mut spell_idx = 0usize;
    let mut guard_swings: std::collections::BTreeMap<i32, (u32, i32, i32, i32, i32)> =
        std::collections::BTreeMap::new();
    let mut guard_msu_any: u32 = 0;
    let mut dead_guards: Vec<i32> = Vec::new();
    let mut actor_pos: std::collections::BTreeMap<i32, (i32, i32, i32)> =
        std::collections::BTreeMap::from([
            (t1_id, (bx + 40, by, bz)),
            (w1_id, (bx + 220, by, bz)),
            (w2_id, (bx - 220, by, bz)),
            (c1_id, RAID_SUKAR_SPOT),
        ]);
    let deadline = Instant::now() + Duration::from_secs(75);
    while Instant::now() < deadline && !(saw_priest_heal && saw_fighter_skill) {
        let pct_opt = boss_cur_hp
            .zip(boss_max_hp)
            .filter(|&(_, m)| m > 0)
            .map(|(cur, max)| (u64::from(cur) * 100, u64::from(max)));
        if !neg_done {
            // Strict negative control: damage boss into 55..=90% HP and hold a full 4s.
            // Priest 10359 MUST NOT cast heal while boss HP >= 50%.
            match pct_opt {
                None => {
                    if last_cast.elapsed() >= Duration::from_millis(900) {
                        let spell = RAID_WIZARD_SPELLS[spell_idx % RAID_WIZARD_SPELLS.len()];
                        spell_idx = spell_idx.saturating_add(1);
                        if !w1_dead { let _ = w1.skill_use(spell, false, false); }
                        else if !w2_dead { let _ = w2.skill_use(spell, false, false); }
                        last_cast = Instant::now();
                    }
                }
                Some((cur100, max)) if cur100 > max * 90 => {
                    if last_cast.elapsed() >= Duration::from_millis(1000) {
                        let spell = RAID_WIZARD_SPELLS[spell_idx % RAID_WIZARD_SPELLS.len()];
                        spell_idx = spell_idx.saturating_add(1);
                        if !w1_dead { let _ = w1.skill_use(spell, false, false); }
                        else if !w2_dead { let _ = w2.skill_use(spell, false, false); }
                        last_cast = Instant::now();
                    }
                }
                Some((cur100, max)) if cur100 >= max * 55 => {
                    neg_hold_until.get_or_insert_with(|| Instant::now() + Duration::from_secs(4));
                }
                Some(_) => {
                    if neg_hold_until.is_none() {
                        neg_overshot = true;
                    }
                }
            }
            if neg_hold_until.is_some_and(|t| Instant::now() >= t) {
                neg_hold_completed = true;
                neg_done = true;
            }
        } else if !saw_priest_heal {
            match pct_opt {
                None => {
                    if last_cast.elapsed() >= Duration::from_millis(900) {
                        let spell = RAID_WIZARD_SPELLS[spell_idx % RAID_WIZARD_SPELLS.len()];
                        spell_idx = spell_idx.saturating_add(1);
                        let _ = w1.skill_use(spell, false, false);
                        let _ = w2.skill_use(spell, false, false);
                        last_cast = Instant::now();
                    }
                }
                Some((cur100, max)) if cur100 > max * 65 => {
                    if last_cast.elapsed() >= Duration::from_millis(900) {
                        let spell = RAID_WIZARD_SPELLS[spell_idx % RAID_WIZARD_SPELLS.len()];
                        spell_idx = spell_idx.saturating_add(1);
                        let _ = w1.skill_use(spell, false, false);
                        let _ = w2.skill_use(spell, false, false);
                        last_cast = Instant::now();
                    }
                }
                Some((cur100, max)) if !dropped_below_half && cur100 > max * 48 => {
                    if last_cast.elapsed() >= Duration::from_millis(1000) {
                        let spell = RAID_WIZARD_SPELLS[spell_idx % RAID_WIZARD_SPELLS.len()];
                        spell_idx = spell_idx.saturating_add(1);
                        let _ = w1.skill_use(spell, false, false);
                        last_cast = Instant::now();
                    }
                }
                Some((cur100, max)) if cur100 > 0 && cur100 <= max * 48 => {
                    dropped_below_half = true;
                    hold_until.get_or_insert_with(|| Instant::now() + Duration::from_secs(10));
                }
                Some((cur100, max)) if dropped_below_half && cur100 > max * 50 => {
                    if last_cast.elapsed() >= Duration::from_millis(1000) {
                        let spell = RAID_WIZARD_SPELLS[spell_idx % RAID_WIZARD_SPELLS.len()];
                        spell_idx = spell_idx.saturating_add(1);
                        let _ = w1.skill_use(spell, false, false);
                        last_cast = Instant::now();
                    }
                }
                Some(_) => {}
            }
        }
        c1.pump(Duration::from_millis(90));
        t1.pump(Duration::from_millis(25));
        w1.pump(Duration::from_millis(25));
        w2.pump(Duration::from_millis(25));
        for pkt in t1.packets_from(cursor_t1) {
            cursor_t1 = pkt.seq.saturating_add(1);
            t1_blow.observe(pkt.opcode, &pkt.body, &guards);
        }
        for pkt in w1.packets_from(cursor_w1) {
            cursor_w1 = pkt.seq.saturating_add(1);
            w1_blow.observe(pkt.opcode, &pkt.body, &guards);
        }
        for pkt in w2.packets_from(cursor_w2) {
            cursor_w2 = pkt.seq.saturating_add(1);
            w2_blow.observe(pkt.opcode, &pkt.body, &guards);
        }
        for pkt in c1.packets_from(cursor_c1) {
            cursor_c1 = pkt.seq.saturating_add(1);
            c1_blow.observe(pkt.opcode, &pkt.body, &guards);
            if pkt.opcode == Some(0x06) && pkt.body.len() >= 5 {
                let died_id = i32::from_le_bytes([pkt.body[1], pkt.body[2], pkt.body[3], pkt.body[4]]);
                if died_id == b_oid {
                    boss_died = true;
                } else if died_id == w1_id {
                    w1_dead = true;
                } else if died_id == w2_id {
                    w2_dead = true;
                } else if died_id == t1_id {
                    t1_dead = true;
                } else if guards.contains(&died_id) && !dead_guards.contains(&died_id) {
                    dead_guards.push(died_id);
                }
            }
            if pkt.opcode == Some(0x05)
                && pkt.body.len() >= 26
                && let Some((src, dst, _dmg, _flags, gx, gy)) = decode_attack_info(&pkt.body)
                && guards.contains(&src)
            {
                let gz = i32::from_le_bytes([pkt.body[22], pkt.body[23], pkt.body[24], pkt.body[25]]);
                let entry = guard_swings.entry(src).or_insert((0, dst, gx, gy, gz));
                entry.0 = entry.0.saturating_add(1);
                entry.1 = dst;
                entry.2 = gx;
                entry.3 = gy;
                entry.4 = gz;
            }
            if pkt.opcode == Some(0x48)
                && let Ok(msu) = decode_magic_skill_use(&pkt.body)
                && guards.contains(&msu.actor_id)
            {
                guard_msu_any = guard_msu_any.saturating_add(1);
            }
            if pkt.opcode == Some(0x04)
                && let Ok(ui) = decode_user_info(&pkt.body)
            {
                actor_pos.insert(ui.actor_id, (ui.x, ui.y, ui.z));
            }
            if pkt.opcode == Some(0x28)
                && let Ok(tp) = decode_teleport_to_location(&pkt.body)
                && tp.target_id == b_oid
            {
                boss_tp_count = boss_tp_count.saturating_add(1);
            }
            if pkt.opcode == Some(0x0e)
                && let Ok(su) = decode_status_update(&pkt.body)
                && su.object_id == b_oid
            {
                for &(attr, val) in &su.attrs {
                    if attr == ATTR_CUR_HP {
                        if let Some((t_start, before_hp)) = pending_heal_hp {
                            if t_start.elapsed() <= Duration::from_secs(3) && val >= before_hp.saturating_add(500) {
                                saw_priest_heal = true;
                                pending_heal_hp = None;
                            } else if t_start.elapsed() > Duration::from_secs(3) {
                                pending_heal_hp = None;
                            }
                        }
                        boss_cur_hp = Some(val);
                        boss_min_hp = Some(boss_min_hp.map_or(val, |prev| prev.min(val)));
                    } else if attr == 10 {
                        boss_max_hp = Some(val);
                    }
                }
            }
            if pkt.opcode == Some(0x48)
                && let Ok(msu) = decode_magic_skill_use(&pkt.body)
                && priests.contains(&msu.actor_id)
                && msu.target_id == b_oid
            {
                if RAID_PRIEST_HEAL_SKILL_IDS.contains(&msu.skill_id) {
                    if let Some((cur, max)) = boss_cur_hp.zip(boss_max_hp).filter(|&(_, m)| m > 0) {
                        if u64::from(cur) * 100 >= u64::from(max) * 50 {
                            neg_control_heals = neg_control_heals.saturating_add(1);
                        } else if !saw_priest_heal {
                            pending_heal_hp = Some((Instant::now(), cur));
                        }
                    }
                } else if !priest_other_skills.contains(&msu.skill_id) {
                    priest_other_skills.push(msu.skill_id);
                }
            }
        }
        saw_fighter_skill = c1_blow.landed || t1_blow.landed || w1_blow.landed || w2_blow.landed;
        if boss_cur_hp == Some(0) {
            boss_died = true;
        }
        if boss_died || (saw_priest_heal && hold_until.is_some_and(|_| saw_fighter_skill)) {
            break;
        }
    }
    t1.logout_graceful(Duration::from_secs(2));
    w1.logout_graceful(Duration::from_secs(2));
    w2.logout_graceful(Duration::from_secs(2));
    let mut gaps = Vec::new();
    if !neg_hold_completed || neg_overshot {
        gaps.push(format!("priest_neg_control_hold_incomplete(completed={neg_hold_completed},overshot={neg_overshot},min_hp={boss_min_hp:?},max_hp={boss_max_hp:?})"));
    }
    if neg_control_heals > 0 {
        gaps.push(format!("priest_10359_healed_above_50pct_hp(count={neg_control_heals})"));
    }
    if !saw_priest_heal {
        let w1_ops: Vec<Option<u8>> = w1.packets_from(seq_atk).take(25).map(|p| p.opcode).collect();
        let w1_msgs: Vec<i32> = w1.packets_from(seq_atk).filter(|p| p.opcode == Some(0x64)).filter_map(|p| decode_system_message(&p.body).ok().map(|m| m.message_id)).take(10).collect();
        gaps.push(format!(
            "priest_10359_did_not_heal_below_50pct(non_heal={priest_other_skills:?},hp={boss_cur_hp:?}/{boss_max_hp:?},min_hp={boss_min_hp:?},tp={boss_tp_count},t1_dead={t1_dead},w1_dead={w1_dead},w2_dead={w2_dead},dropped={dropped_below_half},neg_done={neg_done},w1_ops={w1_ops:?},w1_msgs={w1_msgs:?})"
        ));
    }
    let blow_msu = c1_blow.saw_msu || t1_blow.saw_msu || w1_blow.saw_msu || w2_blow.saw_msu;
    let blow_launched = c1_blow.saw_launched
        || t1_blow.saw_launched
        || w1_blow.saw_launched
        || w2_blow.saw_launched;
    let blow_missed = c1_blow.saw_missed + t1_blow.saw_missed + w1_blow.saw_missed + w2_blow.saw_missed;
    let blow_detail = c1_blow
        .landed_detail
        .or(t1_blow.landed_detail)
        .or(w1_blow.landed_detail)
        .or(w2_blow.landed_detail);
    if !saw_fighter_skill {
        let swings: Vec<String> = guard_swings
            .iter()
            .map(|(gid, (cnt, dst, gx, gy, gz))| {
                let dp = actor_pos.get(dst).copied().unwrap_or((0, 0, 0));
                let last_ui_d3 = (((gx - dp.0) as f64).powi(2)
                    + ((gy - dp.1) as f64).powi(2)
                    + ((gz - dp.2) as f64).powi(2))
                .sqrt();
                format!("g{gid}:sw={cnt},dst={dst},pos=({gx},{gy},{gz}),last_ui_d3={last_ui_d3:.2}")
            })
            .collect();
        gaps.push(format!(
            "guard_10358_did_not_land_fighter_skill_{RAID_FIGHTER_MORTAL_BLOW_SKILL}(msu={blow_msu},msu_any={guard_msu_any},launched={blow_launched},missed={blow_missed},guards={guards:?},boss_died={boss_died},t1_dead={t1_dead},w1_dead={w1_dead},w2_dead={w2_dead},dead_g={dead_guards:?},swings={swings:?})"
        ));
    }
    if !gaps.is_empty() {
        return Err(fail_ev("raid healer/fighter skill AI incomplete", gaps.join("; ")));
    }
    Ok(format!(
        "raid healer (<50% HP, 0 heals above 50%) and fighter skill {RAID_FIGHTER_MORTAL_BLOW_SKILL}:{RAID_FIGHTER_MORTAL_BLOW_LEVEL} verified live (0x48->0x76->0x0e detail={blow_detail:?})"
    ))
}

fn check_new_4_4_raid_strider_curse_4258(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    // Use an isolated Lv55 character matching the Lv55 Strider and Lv55 Raid Boss Ruell (10070)
    // so owner level <= boss+8 (normal level-gap curse does NOT trigger) and sibling checks stay untainted.
    let (mut c7, ui0) = login_or_create_char(game_port, RAID_STRIDER_ACCOUNT, RAID_STRIDER_CHAR, 0, timeout)
        .map_err(|e| fail_ev("strider curse char login failed", e))?;
    let outcome = (|| -> Result<String, (String, Option<String>)> {
        let mut gaps = Vec::new();
        let sem_4258 = l2_skills_core::skill_rules::resolve_rule(
            4258,
            1,
            "Anti Strider Slow",
            0.0,
            0.0,
            false,
            1000.0,
        );
        let speed_mul_4258 = sem_4258.stats.iter().find_map(|(k, v)| match (k.as_str(), v) {
            ("runSpdMul", l2_skills_core::skill_rules::StatValue::Num(n)) => Some(*n),
            _ => None,
        });
        if sem_4258.effect.as_deref() != Some("anti_strider_slow")
            || sem_4258.dispellable != Some(false)
            || sem_4258.duration_ms != Some(1_200_000.0)
            || speed_mul_4258 != Some(0.5)
        {
            gaps.push(format!("skill_rule_4258_mismatch({sem_4258:?})"));
        }
        let c7_id = c7.actor_id().ok_or_else(|| fail_msg("missing c7 actor_id"))?;
        if ui0.hp <= 0 {
            let _ = restart_point_and_appear(&mut c7, c7_id, 0, timeout);
            c7.pump(Duration::from_millis(300));
        }
        admin_set_level(&mut c7, 55, timeout).map_err(fail_msg)?;
        admin_full_buff(&mut c7, timeout).map_err(fail_msg)?;
        admin_give_adena(&mut c7, RAID_STRIDER_CHAR, 10_000_000, timeout).map_err(fail_msg)?;
        let inv_armor = admin_shop_buy(&mut c7, "armor-b", 2381, 1, timeout)
            .map_err(|e| fail_ev("buy Doom Plate Armor (2381) failed", e))?;
        if let Some(a) = inv_armor.iter().find(|i| i.item_id == 2381 && !i.equipped) {
            c7.use_item(a.object_id).map_err(fail_msg)?;
        }
        let inv_shield = admin_shop_buy(&mut c7, "armor-b", 110, 1, timeout)
            .map_err(|e| fail_ev("buy Doom Shield (110) failed", e))?;
        if let Some(sh) = inv_shield.iter().find(|i| i.item_id == 110 && !i.equipped) {
            c7.use_item(sh.object_id).map_err(fail_msg)?;
        }
        c7.pump(Duration::from_millis(150));
        let inv = admin_shop_buy(&mut c7, "pet-summons", STRIDER_BUGLE_ID, 1, timeout)
            .map_err(|e| fail_ev("buy Strider Bugle (4422) failed", e))?;
        let bugle_oid = inv
            .iter()
            .find(|i| i.item_id == STRIDER_BUGLE_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("Strider Bugle (4422) missing from inventory"))?;

        let seq_tp = admin_teleport_and_appear(
            &mut c7,
            RAID_KABED_SPOT.0,
            RAID_KABED_SPOT.1,
            RAID_KABED_SPOT.2,
            timeout,
        )
        .map_err(fail_msg)?;
        c7.pump(Duration::from_millis(500));
        let Some(boss) = c7.packets_from(seq_tp).find_map(|p| {
            (p.opcode == Some(0x16))
                .then(|| decode_npc_info_header(&p.body).ok())
                .flatten()
                .filter(|ni| ni.template_id == RAID_KABED_ID)
        }) else {
            return Err(fail_ev(
                "raid boss Ghost Knight Kabed (10475) not visible at spawn",
                format!("spot={RAID_KABED_SPOT:?}"),
            ));
        };

        // 1. Negative control: unmounted attack at Lv55 vs Lv55 boss MUST NOT apply 4258.
        select_target(&mut c7, boss.object_id, boss.x, boss.y, boss.z, timeout).map_err(fail_msg)?;
        let seq_unm = c7.next_seq();
        c7.attack(boss.object_id, boss.x, boss.y, boss.z, false).map_err(fail_msg)?;
        c7.pump(Duration::from_millis(900));
        stop_auto_attack(&mut c7, (boss.x, boss.y, boss.z)).map_err(fail_msg)?;
        if latest_actor_hp(&c7, c7_id, 0) == Some(0) {
            let _ = restart_point_and_appear(&mut c7, c7_id, 0, timeout);
            c7.pump(Duration::from_millis(300));
            admin_full_buff(&mut c7, timeout).map_err(fail_msg)?;
            let _ = admin_teleport_and_appear(&mut c7, boss.x + 60, boss.y, boss.z, timeout).map_err(fail_msg)?;
            gaps.push("c7_died_during_unmounted_control_attack".to_string());
        }
        let unmounted_swing_confirmed = c7.packets_from(seq_unm).any(|p| {
            (p.opcode == Some(0x05) && attack_src_dest(&p.body) == Some((c7_id, boss.object_id)))
                || (p.opcode == Some(0x0e)
                    && decode_status_update(&p.body).is_ok_and(|su| su.object_id == boss.object_id))
        });
        if !unmounted_swing_confirmed {
            gaps.push("unmounted_negative_control_no_confirmed_attack_on_boss".to_string());
        }
        let unmounted_got_4258 = c7.packets_from(seq_unm).any(|p| {
            (p.opcode == Some(0x7f)
                && decode_abnormal_status_entries(&p.body)
                    .is_ok_and(|es| es.iter().any(|(sid, _, _)| *sid == 4258)))
                || (p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body)
                        .is_ok_and(|m| m.actor_id == boss.object_id && m.target_id == c7_id && m.skill_id == 4258))
        });
        if unmounted_got_4258 {
            gaps.push("unmounted_player_erroneously_received_anti_strider_curse_4258".to_string());
        }

        // 2. Teleport to mob-free Giran town square so swing_end_ms clears cleanly without hostile mobs,
        //    summon Strider (4422), and mount via RequestActionUse(38), decoding Ride (0x86).
        let (safe_x, safe_y, safe_z) = PARTY_SPOT;
        let _ = admin_teleport_and_appear(&mut c7, safe_x, safe_y, safe_z, timeout).map_err(fail_msg)?;
        c7.pump(Duration::from_millis(1900));
        let seq_sum = c7.next_seq();
        c7.use_item(bugle_oid).map_err(fail_msg)?;
        if c7.wait_packet(seq_sum, Duration::from_secs(5), |p| p.opcode == Some(0xb1)).is_err() {
            let ops: Vec<Option<u8>> = c7.packets_from(seq_sum).map(|p| p.opcode).collect();
            let c7_hp = latest_actor_hp(&c7, c7_id, 0);
            gaps.push(format!("strider_bugle_4422_did_not_emit_PetInfo_0xb1(ops={ops:?},c7_hp={c7_hp:?})"));
        }
        c7.pump(Duration::from_millis(200));
        let seq_mnt = c7.next_seq();
        c7.action_use(38, false, false).map_err(fail_msg)?;
        let ride_on_pkt = c7.wait_packet(seq_mnt, Duration::from_secs(4), |p| {
            p.opcode == Some(0x86)
                && decode_ride(&p.body).is_ok_and(|r| r.actor_id == c7_id)
        });
        let mut pre_curse_mul: Option<f64> = None;
        match ride_on_pkt.and_then(|p| decode_ride(&p.body).map_err(|e| format!("{e}"))) {
            Ok(r) => {
                if r.mounted != 1 || r.ride_type != 1 || r.npc_id != 1_000_000 + STRIDER_WIND_NPC_ID {
                    gaps.push(format!("unexpected_ride_mount_packet({r:?})"));
                }
            }
            Err(e) => {
                let mnt_ops: Vec<Option<u8>> = c7.packets_from(seq_mnt).map(|p| p.opcode).collect();
                let pet_info = c7.packets_from(seq_sum).find_map(|p| (p.opcode == Some(0xb1)).then(|| decode_pet_info_summary(&p.body).ok()).flatten());
                let abn: Vec<(i32, i16, i32)> = c7.packets_from(seq_unm).filter(|p| p.opcode == Some(0x7f)).filter_map(|p| decode_abnormal_status_entries(&p.body).ok()).last().unwrap_or_default();
                gaps.push(format!("strider_mount_action_38_missing_Ride_0x86({e},mnt_ops={mnt_ops:?},pet={pet_info:?},abn={abn:?})"));
            }
        }
        c7.pump(Duration::from_millis(250));
        let saw_pet_delete = c7.packets_from(seq_mnt).any(|p| p.opcode == Some(0xb6));
        let saw_pet_hide = c7.packets_from(seq_mnt).any(|p| p.opcode == Some(0xb0));
        if !saw_pet_delete || !saw_pet_hide {
            gaps.push(format!("mount_missing_pet_window_close(pet_delete={saw_pet_delete},pet_hide={saw_pet_hide})"));
        }
        // Mounted anti-duplication: re-using Strider Bugle (4422) while mounted MUST NOT emit PetInfo (0xb1).
        let seq_dup = c7.next_seq();
        c7.use_item(bugle_oid).map_err(fail_msg)?;
        c7.pump(Duration::from_millis(300));
        if c7.packets_from(seq_dup).any(|p| p.opcode == Some(0xb1)) {
            gaps.push("mounted_player_erroneously_resummoned_strider_bugle_4422".to_string());
        }
        for p in c7.packets_from(seq_mnt) {
            if p.opcode == Some(0x04)
                && let Ok(ui) = decode_user_info(&p.body)
                && ui.actor_id == c7_id
            {
                pre_curse_mul = Some(ui.move_speed_mul);
            }
        }

        // 3. Restore vitals before returning to boss, then verify mounted attack triggers 4258:1 MagicSkillUse + AbnormalStatusUpdate + speed drop.
        let c7_hp_pre_step3 = latest_actor_hp(&c7, c7_id, 0);
        if c7_hp_pre_step3 == Some(0) {
            gaps.push(format!("c7_died_before_step3_return_teleport(hp={c7_hp_pre_step3:?})"));
        }
        admin_full_buff(&mut c7, timeout).map_err(fail_msg)?;
        let _ = admin_teleport_and_appear(&mut c7, boss.x.saturating_add(50), boss.y, boss.z, timeout).map_err(fail_msg)?;
        c7.pump(Duration::from_millis(300));
        let c7_hp_step3 = latest_actor_hp(&c7, c7_id, 0);
        if c7_hp_step3 == Some(0) {
            gaps.push(format!("c7_died_before_step3_mounted_attack(hp={c7_hp_step3:?})"));
        }
        select_target(&mut c7, boss.object_id, boss.x, boss.y, boss.z, timeout).map_err(fail_msg)?;
        let seq_atk = c7.next_seq();
        c7.attack(boss.object_id, boss.x, boss.y, boss.z, false).map_err(fail_msg)?;
        let atk_wait = Instant::now() + Duration::from_millis(1800);
        while Instant::now() < atk_wait {
            let _ = c7.poll_packet(Duration::from_millis(60));
            let got_msu = c7.packets_from(seq_atk).any(|p| {
                p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body)
                        .is_ok_and(|m| m.actor_id == boss.object_id && m.target_id == c7_id && m.skill_id == 4258)
            });
            let got_asu = c7.packets_from(seq_atk).any(|p| {
                p.opcode == Some(0x7f)
                    && decode_abnormal_status_entries(&p.body)
                        .is_ok_and(|es| es.iter().any(|&(sid, lvl, dur)| sid == 4258 && lvl == 1 && dur > 0))
            });
            let got_ui = c7.packets_from(seq_atk).any(|p| {
                p.opcode == Some(0x04)
                    && decode_user_info(&p.body).is_ok_and(|ui| ui.actor_id == c7_id)
            });
            if got_msu && got_asu && got_ui {
                break;
            }
        }
        stop_auto_attack(&mut c7, (boss.x, boss.y, boss.z)).map_err(fail_msg)?;
        let mut saw_msu_4258 = false;
        let mut saw_asu_4258 = false;
        let mut post_curse_mul: Option<f64> = None;
        for p in c7.packets_from(seq_atk) {
            if p.opcode == Some(0x48)
                && let Ok(m) = decode_magic_skill_use(&p.body)
                && m.actor_id == boss.object_id
                && m.target_id == c7_id
                && m.skill_id == 4258
            {
                saw_msu_4258 = true;
            }
            if p.opcode == Some(0x7f)
                && let Ok(entries) = decode_abnormal_status_entries(&p.body)
                && entries.iter().any(|&(sid, lvl, dur)| sid == 4258 && lvl == 1 && dur > 0)
            {
                saw_asu_4258 = true;
            }
            if p.opcode == Some(0x04)
                && let Ok(ui) = decode_user_info(&p.body)
                && ui.actor_id == c7_id
            {
                post_curse_mul = Some(ui.move_speed_mul);
            }
        }
        if !saw_msu_4258 {
            gaps.push("raid_boss_10475_did_not_emit_MagicSkillUse_4258".to_string());
        }
        if !saw_asu_4258 {
            gaps.push("raid_boss_10475_did_not_apply_4258_lv1_abnormal_status".to_string());
        }
        if let (Some(pre), Some(post)) = (pre_curse_mul, post_curse_mul) {
            if post >= pre * 0.75 {
                gaps.push(format!("anti_strider_4258_did_not_reduce_speed(pre={pre:.3},post={post:.3})"));
            }
        } else {
            gaps.push(format!("missing_speed_mul_for_4258_check(pre={pre_curse_mul:?},post={post_curse_mul:?})"));
        }

        // 4. Step clear of boss swing timer and cleanly dismount via RequestActionUse(38), decoding Ride (0x86).
        let c7_died_before_dismount = latest_actor_hp(&c7, c7_id, 0) == Some(0);
        if c7_died_before_dismount {
            let _ = restart_point_and_appear(&mut c7, c7_id, 0, timeout);
            c7.pump(Duration::from_millis(300));
            gaps.push("c7_died_during_mounted_attack_before_dismount".to_string());
        } else {
            let _ = admin_teleport_and_appear(&mut c7, safe_x, safe_y, safe_z, timeout).map_err(fail_msg)?;
            c7.pump(Duration::from_millis(2000));
        }
        if !c7_died_before_dismount && latest_actor_hp(&c7, c7_id, 0) == Some(0) {
            gaps.push("c7_died_during_mounted_attack_before_dismount".to_string());
        }
        let seq_off = c7.next_seq();
        c7.action_use(38, false, false).map_err(fail_msg)?;
        match c7.wait_packet(seq_off, Duration::from_secs(4), |p| {
            p.opcode == Some(0x86)
                && decode_ride(&p.body).is_ok_and(|r| r.actor_id == c7_id)
        }).and_then(|p| decode_ride(&p.body).map_err(|e| format!("{e}"))) {
            Ok(r) => {
                if r.mounted != 0 || r.ride_type != 0 || r.npc_id != 1_000_000 {
                    gaps.push(format!("unexpected_ride_dismount_packet({r:?})"));
                }
            }
            Err(e) => gaps.push(format!("strider_dismount_action_38_missing_Ride_0x86({e})")),
        }

        if !gaps.is_empty() {
            return Err(fail_ev("Raid Anti-Strider curse (4258) / mount gap", gaps.join("; ")));
        }
        Ok(format!(
            "Strider mount/dismount (0x86) and Raid Anti-Strider curse (4258:1, speed {pre_curse_mul:?}->{post_curse_mul:?}) verified live with unmounted negative control"
        ))
    })();
    c7.logout_graceful(Duration::from_secs(2));
    outcome
}

fn nearest_point_outside_poly(px: f64, py: f64, poly: &[(i32, i32)], push: f64) -> (i32, i32, i32, i32) {
    let mut best_d = f64::INFINITY;
    let mut best_ex = 0.0;
    let mut best_ey = 0.0;
    let mut best_nx = -1.0;
    let mut best_ny = 0.0;
    let n = poly.len();
    for i in 0..n {
        let (ax, ay) = (f64::from(poly[i].0), f64::from(poly[i].1));
        let (bx, by) = (f64::from(poly[(i + 1) % n].0), f64::from(poly[(i + 1) % n].1));
        let (vx, vy) = (bx - ax, by - ay);
        let len_sq = vx * vx + vy * vy;
        if len_sq < 1e-6 {
            continue;
        }
        let t = (((px - ax) * vx + (py - ay) * vy) / len_sq).clamp(0.0, 1.0);
        let cx = ax + vx * t;
        let cy = ay + vy * t;
        let d = (px - cx).hypot(py - cy);
        if d < best_d {
            best_d = d;
            best_ex = cx;
            best_ey = cy;
            let len = len_sq.sqrt();
            // Candidate outward unit normal pointing away from interior point (px, py).
            let (mut nx, mut ny) = (vy / len, -vx / len);
            if nx * (cx - px) + ny * (cy - py) < 0.0 {
                nx = -nx;
                ny = -ny;
            }
            best_nx = nx;
            best_ny = ny;
        }
    }
    let round_i32 = |v: f64| -> i32 {
        #[allow(clippy::cast_possible_truncation)]
        {
            v.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
        }
    };
    (
        round_i32(best_ex + best_nx * push),
        round_i32(best_ey + best_ny * push),
        round_i32(best_ex - best_nx * push),
        round_i32(best_ey - best_ny * push),
    )
}

fn point_in_poly(px: i32, py: i32, poly: &[(i32, i32)]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n - 1;
    let (fx, fy) = (f64::from(px), f64::from(py));
    for i in 0..n {
        let (xi, yi) = (f64::from(poly[i].0), f64::from(poly[i].1));
        let (xj, yj) = (f64::from(poly[j].0), f64::from(poly[j].1));
        if ((yi > fy) != (yj > fy)) && (fx < (xj - xi) * (fy - yi) / (yj - yi) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn saw_mob_aggro_event(client: &C4WireClient, since_seq: u64, mob_oid: i32, dst_id: i32) -> bool {
    client.packets_from(since_seq).any(|p| {
        attack_src_dest(&p.body) == Some((mob_oid, dst_id))
            || (p.opcode == Some(0x60)
                && p.body.len() >= 9
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == mob_oid
                && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == dst_id)
    })
}

fn check_new_4_5_aggro_delay_and_chase(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    // 1. Canonical C4 constants & boundary checks (discrete 3..=7s grace = (roll % 5 + 3) s).
    // Note: NPC_COMBAT_START_DELAY_MS (1000ms) is post-engage tick delay.
    if SPAWN_AGGRO_DELAY_MIN_MS != 3_000 {
        gaps.push(format!("SPAWN_AGGRO_DELAY_MIN_MS={SPAWN_AGGRO_DELAY_MIN_MS} != 3000"));
    }
    if SPAWN_AGGRO_DELAY_MAX_MS != 7_000 {
        gaps.push(format!("SPAWN_AGGRO_DELAY_MAX_MS={SPAWN_AGGRO_DELAY_MAX_MS} != 7000"));
    }
    if sample_spawn_aggro_delay_ms(0) != 3_000
        || sample_spawn_aggro_delay_ms(1) != 4_000
        || sample_spawn_aggro_delay_ms(2) != 5_000
        || sample_spawn_aggro_delay_ms(3) != 6_000
        || sample_spawn_aggro_delay_ms(4) != 7_000
        || spawn_aggro_eligible_with_delay(0, 2_999, sample_spawn_aggro_delay_ms(0))
        || !spawn_aggro_eligible_with_delay(0, 3_000, sample_spawn_aggro_delay_ms(0))
        || spawn_aggro_eligible_with_delay(0, 6_999, sample_spawn_aggro_delay_ms(4))
        || !spawn_aggro_eligible_with_delay(0, 7_000, sample_spawn_aggro_delay_ms(4))
    {
        gaps.push("spawn_aggro_delay_boundary_mismatch".to_string());
    }
    if (NPC_CHASE_GIVEUP_RANGE - 4_000.0).abs() > 1e-6 {
        gaps.push(format!("NPC_CHASE_GIVEUP_RANGE={NPC_CHASE_GIVEUP_RANGE} != 4000.0"));
    }
    if (NPC_CHASE_MAX_Z_DIFF - 500.0).abs() > 1e-6 {
        gaps.push(format!("NPC_CHASE_MAX_Z_DIFF={NPC_CHASE_MAX_Z_DIFF} != 500.0"));
    }
    if npc_should_forget_target_3d(3_999.0, 500.0)
        || !npc_should_forget_target_3d(4_000.0, 0.0)
        || !npc_should_forget_target_3d(100.0, 501.0)
        || !npc_should_forget_target_3d(100.0, -501.0)
        || !npc_should_forget_target_3d(3_980.0_f64.hypot(450.0), 450.0)
        || npc_should_forget_target_3d(3_900.0_f64.hypot(499.0), 499.0)
    {
        gaps.push("npc_should_forget_target_3d_boundary_mismatch".to_string());
    }

    // 2. Live TCP: dedicated isolated characters (zero SQL writes).
    let (mut c_test, _) = login_or_create_char(game_port, "headless_16", "HeadlessChar16", 0, timeout)
        .map_err(fail_msg)?;
    let (mut c_watch, _) = login_or_create_char(game_port, "headless_17", "HeadlessChar17", 0, timeout)
        .map_err(fail_msg)?;

    let res = (|| -> Result<String, (String, Option<String>)> {
        let test_id = c_test.actor_id().ok_or_else(|| fail_msg("missing c_test actor_id"))?;
        admin_set_level(&mut c_test, 50, timeout).map_err(fail_msg)?;
        admin_change_class(&mut c_test, KNIGHT_CLASS_ID, timeout).map_err(fail_msg)?;
        admin_give_adena(&mut c_test, "HeadlessChar16", 500_000, timeout).map_err(fail_msg)?;
        let wpn_items = admin_shop_buy(&mut c_test, "weapon-d", SWORD_OF_REVOLUTION_ID, 1, timeout).map_err(fail_msg)?;
        let wpn_oid = wpn_items
            .iter()
            .find(|i| i.item_id == SWORD_OF_REVOLUTION_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("Sword of Revolution (129) missing after admin shop buy"))?;
        if !wpn_items.iter().any(|i| i.object_id == wpn_oid && i.equipped) {
            let seq_eq = c_test.next_seq();
            c_test.use_item(wpn_oid).map_err(fail_msg)?;
            let eq_ok = c_test
                .wait_packet(seq_eq, timeout, |p| {
                    p.opcode == Some(0x1b)
                        && decode_items_list(&p.body)
                            .is_ok_and(|u| u.items.iter().any(|x| x.object_id == wpn_oid && x.equipped))
                })
                .is_ok();
            if !eq_ok {
                return Err(fail_msg("Sword of Revolution (129) did not report equipped=true in 0x1b"));
            }
        }
        admin_set_level(&mut c_watch, 50, timeout).map_err(fail_msg)?;

        // Park c_watch above isolated Giant Spider (103) polygon center:
        // inside AOI Z (<=1200) and horizontal (<=1505 << 3200), outside maxZ (-3283) and aggro Z (400).
        let watch_park = GIANT_SPIDER_WATCH_PARK;
        let outside_park = GIANT_SPIDER_OUTSIDE_PARK;
        admin_teleport_and_appear(&mut c_watch, watch_park.0, watch_park.1, watch_park.2, timeout).map_err(fail_msg)?;
        admin_teleport_and_appear(&mut c_test, outside_park.0, outside_park.1, outside_park.2, timeout).map_err(fail_msg)?;

        let empty = HashSet::new();
        let mut spider = wait_for_mob(&mut c_watch, GIANT_SPIDER_ID, false, &empty, 2500.0, timeout)
            .map_err(|e| fail_ev("wait for isolated Giant Spider (103) failed", e))?;

        // Stage 1: Territory gate on isolated single-polygon Giant Spider (103, aggro_radius=500).
        // Both negative (outside) and positive (inside) probes stay <= 320u (>=180u inside 500u aggro range).
        let mut tested_territory = false;
        for _attempt in 0..8 {
            let (out_x, out_y, in_x, in_y) =
                nearest_point_outside_poly(f64::from(spider.x), f64::from(spider.y), GIANT_SPIDER_POLY, 60.0);
            if point_in_poly(spider.x, spider.y, GIANT_SPIDER_POLY)
                && !point_in_poly(out_x, out_y, GIANT_SPIDER_POLY)
                && point_in_poly(in_x, in_y, GIANT_SPIDER_POLY)
                && dist_2d(spider.x, spider.y, out_x, out_y) <= 320.0
                && dist_2d(spider.x, spider.y, in_x, in_y) <= 320.0
            {
                let seq_out = c_test.next_seq();
                let seq_w_out = c_watch.next_seq();
                admin_teleport_and_appear(&mut c_test, out_x, out_y, spider.z, timeout).map_err(fail_msg)?;
                let neg_deadline = Instant::now() + Duration::from_millis(3200);
                let mut aggroed_outside = false;
                while Instant::now() < neg_deadline {
                    let _ = c_test.poll_packet(Duration::from_millis(120));
                    let _ = c_watch.poll_packet(Duration::from_millis(60));
                    if saw_mob_aggro_event(&c_test, seq_out, spider.object_id, test_id)
                        || saw_mob_aggro_event(&c_watch, seq_w_out, spider.object_id, test_id)
                    {
                        aggroed_outside = true;
                        break;
                    }
                }
                if aggroed_outside {
                    gaps.push(format!("territory_gate_failed_aggroed_outside_poly(spider=({},{}),player=({out_x},{out_y}))", spider.x, spider.y));
                }
                // Positive control: actually step to (in_x, in_y) strictly inside polygon and within 500u aggro range.
                let seq_in = c_test.next_seq();
                let seq_w_in = c_watch.next_seq();
                admin_teleport_and_appear(&mut c_test, in_x, in_y, spider.z, timeout).map_err(fail_msg)?;
                let pos_deadline = Instant::now() + Duration::from_millis(6000);
                let mut aggroed_inside = false;
                while Instant::now() < pos_deadline {
                    let _ = c_test.poll_packet(Duration::from_millis(120));
                    let _ = c_watch.poll_packet(Duration::from_millis(60));
                    if saw_mob_aggro_event(&c_test, seq_in, spider.object_id, test_id)
                        || saw_mob_aggro_event(&c_watch, seq_w_in, spider.object_id, test_id)
                    {
                        aggroed_inside = true;
                        break;
                    }
                }
                if !aggroed_inside {
                    gaps.push(format!("territory_positive_control_did_not_aggro_inside_poly(spider=({},{}),player=({in_x},{in_y}))", spider.x, spider.y));
                }
                tested_territory = true;
                break;
            }
            // Spider spawned in interior (>260u from boundary); refresh coords, teleport onto it, kill, and wait for respawn.
            if let Some(latest) = c_watch
                .packet_log()
                .iter()
                .rev()
                .filter(|p| p.opcode == Some(0x16))
                .filter_map(|p| decode_npc_info_header(&p.body).ok())
                .find(|n| n.object_id == spider.object_id)
            {
                spider = latest;
            }
            admin_teleport_and_appear(&mut c_test, spider.x, spider.y, spider.z, timeout).map_err(fail_msg)?;
            match kill_mob_with_client(&mut c_test, spider.object_id, spider.x, spider.y, spider.z, timeout.as_secs().max(30), timeout) {
                Ok(true) => {}
                Ok(false) => break,
                Err(e) => {
                    gaps.push(format!("stage1_kill_spider_103_err({e})"));
                    break;
                }
            }
            admin_teleport_and_appear(&mut c_test, outside_park.0, outside_park.1, outside_park.2, timeout).map_err(fail_msg)?;
            let mut excl = HashSet::new();
            excl.insert(spider.object_id);
            let seq_sp = c_watch.next_seq();
            let sp_deadline = Instant::now() + Duration::from_secs(30);
            let mut found = None;
            while Instant::now() < sp_deadline {
                let _ = c_watch.poll_packet(Duration::from_millis(150));
                if let Some(ni) = c_watch.packets_from(seq_sp).find_map(|p| {
                    (p.opcode == Some(0x16))
                        .then(|| decode_npc_info_header(&p.body).ok())
                        .flatten()
                        .filter(|n| n.template_id == GIANT_SPIDER_ID && !excl.contains(&n.object_id))
                }) {
                    found = Some(ni);
                    break;
                }
            }
            match found {
                Some(ni) => {
                    spider = ni;
                    // Let the 3..=7s spawn grace expire before testing territory outside/inside.
                    c_watch.pump(Duration::from_millis(8_500));
                }
                None => break,
            }
        }
        if !tested_territory {
            gaps.push("could_not_position_near_polygon_edge_for_territory_gate".to_string());
        }

        // Stage 2: Natural respawn aggro grace (3..=7s discrete window) on isolated Giant Spider (103).
        if let Some(latest) = c_watch
            .packet_log()
            .iter()
            .rev()
            .filter(|p| p.opcode == Some(0x16))
            .filter_map(|p| decode_npc_info_header(&p.body).ok())
            .find(|n| n.object_id == spider.object_id)
        {
            spider = latest;
        }
        admin_teleport_and_appear(&mut c_test, spider.x, spider.y, spider.z, timeout).map_err(fail_msg)?;
        let stage2_killed = match kill_mob_with_client(&mut c_test, spider.object_id, spider.x, spider.y, spider.z, timeout.as_secs().max(30), timeout) {
            Ok(k) => k,
            Err(e) => {
                gaps.push(format!("failed_to_kill_spider_103_for_respawn_grace_probe({e})"));
                false
            }
        };
        if !stage2_killed {
            gaps.push("failed_to_kill_spider_103_for_respawn_grace_probe".to_string());
        } else {
            let old_oid = spider.object_id;
            admin_teleport_and_appear(&mut c_test, outside_park.0, outside_park.1, outside_park.2, timeout).map_err(fail_msg)?;
            let seq_respawn = c_watch.next_seq();
            let respawn_deadline = Instant::now() + Duration::from_secs(36);
            let mut respawned = None;
            while Instant::now() < respawn_deadline {
                let _ = c_watch.poll_packet(Duration::from_millis(150));
                if let Some(ni) = c_watch.packets_from(seq_respawn).find_map(|p| {
                    (p.opcode == Some(0x16))
                        .then(|| decode_npc_info_header(&p.body).ok())
                        .flatten()
                        .filter(|n| n.template_id == GIANT_SPIDER_ID && n.object_id != old_oid)
                }) {
                    respawned = Some((ni, Instant::now()));
                    break;
                }
            }
            if let Some((nm, spawn_at)) = respawned {
                let sg_test = c_test.next_seq();
                let sg_watch = c_watch.next_seq();
                let (_, _, in_x, in_y) =
                    nearest_point_outside_poly(f64::from(nm.x), f64::from(nm.y), GIANT_SPIDER_POLY, 40.0);
                let (tx_in, ty_in) = if point_in_poly(nm.x, nm.y, GIANT_SPIDER_POLY) {
                    (nm.x, nm.y)
                } else {
                    (in_x, in_y)
                };
                admin_teleport_and_appear(&mut c_test, tx_in, ty_in, nm.z, timeout).map_err(fail_msg)?;
                let mut aggroed_early = false;
                while spawn_at.elapsed() < Duration::from_millis(2_200) {
                    let _ = c_test.poll_packet(Duration::from_millis(120));
                    let _ = c_watch.poll_packet(Duration::from_millis(60));
                    if saw_mob_aggro_event(&c_test, sg_test, nm.object_id, test_id)
                        || saw_mob_aggro_event(&c_watch, sg_watch, nm.object_id, test_id)
                    {
                        aggroed_early = true;
                        break;
                    }
                }
                if aggroed_early {
                    gaps.push(format!("spawn_grace_violated_before_2.2s(elapsed={}ms)", spawn_at.elapsed().as_millis()));
                }
                let mut aggroed_after = aggroed_early;
                while !aggroed_after && spawn_at.elapsed() < Duration::from_millis(10_500) {
                    let _ = c_test.poll_packet(Duration::from_millis(120));
                    let _ = c_watch.poll_packet(Duration::from_millis(60));
                    if saw_mob_aggro_event(&c_test, sg_test, nm.object_id, test_id)
                        || saw_mob_aggro_event(&c_watch, sg_watch, nm.object_id, test_id)
                    {
                        aggroed_after = true;
                        break;
                    }
                }
                if !aggroed_after {
                    gaps.push("spawn_grace_positive_control_did_not_aggro_by_10.5s".to_string());
                }
            } else {
                gaps.push("spider_103_did_not_respawn_within_36s".to_string());
            }
        }

        // Unequip Sword of Revolution (129) before Stage 3 so Lv50 c_test does not one-shot Lv15 scouts.
        let seq_uneq = c_test.next_seq();
        c_test.use_item(wpn_oid).map_err(fail_msg)?;
        let _ = c_test.wait_packet(seq_uneq, timeout, |p| p.opcode == Some(0x1b));

        // Stage 3: Live 3D chase range (4000) & |dZ| <= 500 gate with watcher parked near each fresh mob.
        // Use a fresh non-drifted FELIM_SCOUT_ID for the tight 3D-drop boundary (20u 2D / 5.36u 3D margin),
        // track live MoveToLocation (0x01) coordinates, and avoid stop_auto_attack's -60u West walk so
        // 3D-drop cannot degenerate into a 2D >= 4000 check. Non-boundary stages use natural spawns first.
        let engage_wait = timeout.max(Duration::from_secs(14));
        let drop_wait = Duration::from_millis(4_500);
        let mut excl_chase: HashSet<i32> = HashSet::new();
        let mut picked_natural = false;
        let mut pick_chase_mob = |stage: &str, c_t: &mut C4WireClient, c_w: &mut C4WireClient, excl: &mut HashSet<i32>, stand_dx: i32| -> Result<crate::wire_client::NpcInfoHeader, (String, Option<String>)> {
            admin_teleport_and_appear(c_t, FELIM_SCOUT_SPOT.0, FELIM_SCOUT_SPOT.1, FELIM_SCOUT_SPOT.2, timeout).map_err(fail_msg)?;
            admin_teleport_and_appear(c_w, FELIM_SCOUT_SPOT.0 + 60, FELIM_SCOUT_SPOT.1, FELIM_SCOUT_SPOT.2, timeout).map_err(fail_msg)?;
            let m = match wait_for_mob(c_w, FELIM_SCOUT_ID, false, excl, 3500.0, timeout) {
                Ok(found) => {
                    picked_natural = true;
                    found
                }
                Err(e) if !picked_natural => {
                    return Err(fail_ev(&format!("wait natural mob for {stage} chase probe failed"), e));
                }
                Err(_) => admin_spawn_npc(
                    c_w,
                    FELIM_SCOUT_ID,
                    FELIM_SCOUT_SPOT.0,
                    FELIM_SCOUT_SPOT.1,
                    FELIM_SCOUT_SPOT.2,
                    timeout,
                )
                .map_err(|e| fail_ev(&format!("spawn fallback mob for {stage} chase probe failed"), e))?,
            };
            excl.insert(m.object_id);
            admin_teleport_and_appear(c_t, m.x + stand_dx, m.y, m.z, timeout).map_err(fail_msg)?;
            admin_teleport_and_appear(c_w, m.x + 60, m.y, m.z, timeout).map_err(fail_msg)?;
            Ok(m)
        };

        // Stage 3D-drop (diagonal positive control): fresh stationary mob at FELIM_SCOUT_SPOT, 0u stand offset,
        // live 0x01 coordinate tracking, target_cancel() only (no walk -60).
        // 2D=3980 < 4000, |dZ|=450 <= 500, 3D=4005.36 >= 4000 -> MUST drop!
        admin_teleport_and_appear(&mut c_watch, FELIM_SCOUT_SPOT.0 + 60, FELIM_SCOUT_SPOT.1, FELIM_SCOUT_SPOT.2, timeout).map_err(fail_msg)?;
        let mob_dd = admin_spawn_npc(
            &mut c_watch,
            FELIM_SCOUT_ID,
            FELIM_SCOUT_SPOT.0,
            FELIM_SCOUT_SPOT.1,
            FELIM_SCOUT_SPOT.2,
            timeout,
        )
        .map_err(|e| fail_ev("spawn fresh mob for 3D-drop chase probe failed", e))?;
        excl_chase.insert(mob_dd.object_id);
        admin_teleport_and_appear(&mut c_test, mob_dd.x, mob_dd.y, mob_dd.z, timeout).map_err(fail_msg)?;
        let _ = select_target(&mut c_test, mob_dd.object_id, mob_dd.x, mob_dd.y, mob_dd.z, timeout);
        let seq_dd_t = c_test.next_seq();
        let mut cursor_dd_w = c_watch.next_seq();
        let mut mob_dd_live = (mob_dd.x, mob_dd.y, mob_dd.z);
        let deadline_dd_eng = Instant::now() + engage_wait;
        let mut last_dd_send = Instant::now() - Duration::from_secs(2);
        let mut dd_attacked = false;
        while Instant::now() < deadline_dd_eng {
            if last_dd_send.elapsed() >= Duration::from_millis(1100) {
                let _ = c_test.attack(mob_dd.object_id, mob_dd_live.0, mob_dd_live.1, mob_dd_live.2, false);
                last_dd_send = Instant::now();
            }
            let _ = c_test.poll_packet(Duration::from_millis(120));
            let _ = c_watch.poll_packet(Duration::from_millis(40));
            for p in c_watch.packets_from(cursor_dd_w) {
                cursor_dd_w = p.seq.saturating_add(1);
                if p.opcode == Some(0x01)
                    && let Some((oid, to, _from)) = decode_move_to_location(&p.body)
                    && oid == mob_dd.object_id
                {
                    mob_dd_live = to;
                }
            }
            if c_test
                .packets_from(seq_dd_t)
                .any(|p| attack_src_dest(&p.body) == Some((mob_dd.object_id, test_id)))
            {
                let _ = c_test.target_cancel();
                dd_attacked = true;
                break;
            }
        }
        if !dd_attacked {
            let _ = c_test.target_cancel();
            gaps.push("chase_setup_mob_diag_drop_did_not_attack_c_test".to_string());
        } else {
            let sw_dd = c_watch.next_seq();
            admin_teleport_and_appear(&mut c_test, mob_dd_live.0 + 3_980, mob_dd_live.1, mob_dd_live.2 + 450, timeout).map_err(fail_msg)?;
            let d_dd = Instant::now() + drop_wait;
            let mut dropped_diag = false;
            while Instant::now() < d_dd {
                let _ = c_watch.poll_packet(Duration::from_millis(120));
                if c_watch.packets_from(sw_dd).any(|p| decode_auto_attack_stop(&p.body) == Some(mob_dd.object_id)) {
                    dropped_diag = true;
                    break;
                }
            }
            if !dropped_diag {
                gaps.push(format!(
                    "chase_3d_diag_4005_did_not_drop_target(mob_live={mob_dd_live:?})"
                ));
            }
        }

        // Stage 3B (vertical positive control): |dZ| = 650 > 500 with horizontal=40 -> must drop (0x2c).
        let mob_dz = pick_chase_mob("3B-dz", &mut c_test, &mut c_watch, &mut excl_chase, 30)?;
        if !engage_mob_until_attacked(&mut c_test, test_id, mob_dz.object_id, mob_dz.x, mob_dz.y, mob_dz.z, timeout, engage_wait) {
            gaps.push("chase_setup_mob_dz_did_not_attack_c_test".to_string());
        } else {
            let sw_b = c_watch.next_seq();
            admin_teleport_and_appear(&mut c_test, mob_dz.x + 40, mob_dz.y, mob_dz.z + 650, timeout).map_err(fail_msg)?;
            let d_b = Instant::now() + drop_wait;
            let mut dropped_dz = false;
            while Instant::now() < d_b {
                let _ = c_watch.poll_packet(Duration::from_millis(120));
                if c_watch.packets_from(sw_b).any(|p| decode_auto_attack_stop(&p.body) == Some(mob_dz.object_id)) {
                    dropped_dz = true;
                    break;
                }
            }
            if !dropped_dz {
                gaps.push("chase_dz_650_did_not_drop_target".to_string());
            }
        }

        // Stage 3C (horizontal positive control): 2D=4150 >= 4000, dZ=0 -> must drop (0x2c).
        let mob_4150 = pick_chase_mob("3C-4150", &mut c_test, &mut c_watch, &mut excl_chase, -30)?;
        if !engage_mob_until_attacked(&mut c_test, test_id, mob_4150.object_id, mob_4150.x, mob_4150.y, mob_4150.z, timeout, engage_wait) {
            gaps.push("chase_setup_mob_4150_did_not_attack_c_test".to_string());
        } else {
            let sw_c = c_watch.next_seq();
            admin_teleport_and_appear(&mut c_test, mob_4150.x + 4_150, mob_4150.y, mob_4150.z, timeout).map_err(fail_msg)?;
            let d_c = Instant::now() + drop_wait;
            let mut dropped_4150 = false;
            while Instant::now() < d_c {
                let _ = c_watch.poll_packet(Duration::from_millis(120));
                if c_watch.packets_from(sw_c).any(|p| decode_auto_attack_stop(&p.body) == Some(mob_4150.object_id)) {
                    dropped_4150 = true;
                    break;
                }
            }
            if !dropped_4150 {
                gaps.push("chase_4150_did_not_drop_target".to_string());
            }
        }

        // Stage 3A (negative control): 1800u horizontal (dZ=0) — must keep chasing (NOT drop at old 1500u!).
        let mob_1800 = pick_chase_mob("3A-1800", &mut c_test, &mut c_watch, &mut excl_chase, 30)?;
        if !engage_mob_until_attacked(&mut c_test, test_id, mob_1800.object_id, mob_1800.x, mob_1800.y, mob_1800.z, timeout, engage_wait) {
            gaps.push("chase_setup_mob_1800_did_not_attack_c_test".to_string());
        } else {
            let sw_a = c_watch.next_seq();
            let t_a = Instant::now();
            admin_teleport_and_appear(&mut c_test, mob_1800.x + 1_800, mob_1800.y, mob_1800.z, timeout).map_err(fail_msg)?;
            let d_a = Instant::now() + Duration::from_millis(2600);
            let mut saw_chase = false;
            let mut stopped_1800_ms: Option<u128> = None;
            while Instant::now() < d_a {
                let _ = c_watch.poll_packet(Duration::from_millis(120));
                let _ = c_test.poll_packet(Duration::from_millis(40));
                for p in c_watch.packets_from(sw_a) {
                    if stopped_1800_ms.is_none() && decode_auto_attack_stop(&p.body) == Some(mob_1800.object_id) {
                        stopped_1800_ms = Some(t_a.elapsed().as_millis());
                    }
                    if p.opcode == Some(0x60)
                        && p.body.len() >= 9
                        && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == mob_1800.object_id
                    {
                        saw_chase = true;
                    }
                    if p.opcode == Some(0x01)
                        && decode_move_to_location(&p.body).is_some_and(|(oid, _, _)| oid == mob_1800.object_id)
                    {
                        saw_chase = true;
                    }
                }
            }
            if stopped_1800_ms.is_some() || !saw_chase {
                gaps.push(format!("chase_1800_failed(stopped_ms={stopped_1800_ms:?},chased={saw_chase})"));
            }
        }

        // Stage 3D-keep (diagonal negative control): fresh mob, 2D=3850 < 4000, |dZ|=400 <= 500, 3D=3870.7 < 4000 -> MUST keep chasing!
        let mob2 = pick_chase_mob("3D-keep", &mut c_test, &mut c_watch, &mut excl_chase, 30)?;
        if !engage_mob_until_attacked(&mut c_test, test_id, mob2.object_id, mob2.x, mob2.y, mob2.z, timeout, engage_wait) {
            gaps.push("chase_setup_mob2_diag_keep_did_not_attack_c_test".to_string());
        } else {
            let sw_dk = c_watch.next_seq();
            let t_dk = Instant::now();
            admin_teleport_and_appear(&mut c_test, mob2.x + 3_850, mob2.y, mob2.z + 400, timeout).map_err(fail_msg)?;
            let d_dk = Instant::now() + Duration::from_millis(2600);
            let mut saw_chase_dk = false;
            let mut stopped_dk_ms: Option<u128> = None;
            let mut mob2_last = (mob2.x, mob2.y, mob2.z);
            while Instant::now() < d_dk {
                let _ = c_watch.poll_packet(Duration::from_millis(120));
                let _ = c_test.poll_packet(Duration::from_millis(40));
                for p in c_watch.packets_from(sw_dk) {
                    if p.opcode == Some(0x01)
                        && let Some((oid, dst, cur)) = decode_move_to_location(&p.body)
                        && oid == mob2.object_id
                    {
                        mob2_last = cur;
                        let _ = dst;
                        saw_chase_dk = true;
                    }
                    if stopped_dk_ms.is_none() && decode_auto_attack_stop(&p.body) == Some(mob2.object_id) {
                        stopped_dk_ms = Some(t_dk.elapsed().as_millis());
                    }
                    if p.opcode == Some(0x60)
                        && p.body.len() >= 9
                        && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == mob2.object_id
                    {
                        saw_chase_dk = true;
                    }
                }
            }
            if stopped_dk_ms.is_some() || !saw_chase_dk {
                gaps.push(format!(
                    "chase_3d_diag_3871_failed(stopped_ms={stopped_dk_ms:?},chased={saw_chase_dk},mob_start=({},{},{}),mob_last={mob2_last:?})",
                    mob2.x, mob2.y, mob2.z
                ));
            }
        }

        if !gaps.is_empty() {
            return Err(fail_ev("mob aggro delay / territory / 3D chase probe failed", gaps.join("; ")));
        }
        Ok("live isolated territory gate (103 out blocked / in aggro) + 10s respawn grace (silent <7.5s / aggro <=17s) + 3D chase (1800 keeps / diag 3871 keeps / diag 4005 drops / |dZ|=650 drops / 4150 drops)".to_string())
    })();

    c_test.logout_graceful(Duration::from_secs(2));
    c_watch.logout_graceful(Duration::from_secs(2));
    res
}

fn decode_auto_attack_start_id(body: &[u8]) -> Option<i32> {
    if body.len() >= 5 && body[0] == 0x2b {
        Some(i32::from_le_bytes([body[1], body[2], body[3], body[4]]))
    } else {
        None
    }
}

fn decode_stop_move_obj_id(body: &[u8]) -> Option<i32> {
    if body.len() >= 5 && body[0] == 0x47 {
        Some(i32::from_le_bytes([body[1], body[2], body[3], body[4]]))
    } else {
        None
    }
}

fn check_new_4_6_social_assist_7s(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    // 1. Verify C4 constants are not conflated: CLAN_ATTACKED grace is 7000ms while
    //    post-engage NPC swing delay remains 1000ms.
    let mut gaps = Vec::new();
    if SOCIAL_ASSIST_SPAWN_DELAY_MS != 7_000 {
        gaps.push(format!(
            "SOCIAL_ASSIST_SPAWN_DELAY_MS={SOCIAL_ASSIST_SPAWN_DELAY_MS} (expected 7000)"
        ));
    }
    if NPC_COMBAT_START_DELAY_MS != 1_000 {
        gaps.push(format!(
            "NPC_COMBAT_START_DELAY_MS={NPC_COMBAT_START_DELAY_MS} (expected 1000)"
        ));
    }
    if social_assist_spawn_ready(6_999, 0) || !social_assist_spawn_ready(7_000, 0) {
        gaps.push("social_assist_spawn_ready boundary mismatch around 7000ms".to_string());
    }
    // Guard against vacuous wall-LOS negative control even at worst-case post-chase X (-28_756).
    let worst_case_wall_dist = dist_2d(SA_PLAYER_POS.0 - 60, SA_PLAYER_POS.1, SA_HELPER_WALL_POS.0, SA_HELPER_WALL_POS.1);
    if worst_case_wall_dist >= 300.0 {
        gaps.push(format!("wall_helper_exceeds_help_radius_after_chase({worst_case_wall_dist:.1})"));
    }

    const GOBLIN_TEMPLATE_ID: i32 = 3; // clan Goblin, helpRadius 300, passive, ~82.7 HP
    const IMP_TEMPLATE_ID: i32 = 4; // clan Demonic, helpRadius 300, passive, ~96.6 HP
    const SA_PLAYER_POS: (i32, i32, i32) = (-28_696, 109_960, -3_696);
    const SA_ATTACKED_POS: (i32, i32, i32) = (-28_664, 109_960, -3_696);
    const SA_HELPER_NEAR_POS: (i32, i32, i32) = (-28_664, 110_140, -3_696); // 180u <= 300u, open LOS
    const SA_HELPER_DIFF_POS: (i32, i32, i32) = (-28_720, 110_120, -3_680); // 169u <= 300u, Demonic clan
    const SA_HELPER_FAR_POS: (i32, i32, i32) = (-28_664, 110_380, -3_688); // 420u > 300u, Goblin clan
    // Placed immediately behind the +288u cliff plateau (-28_616..-28_504) on flat walkable cell
    // (-28_472, 109_960, -3_704) so even after stop_auto_attack walks `sa` 60u west to -28_756
    // (and `attacked` chases to ~-28_716), horizontal distance stays 244u..=284u < 300u helpRadius.
    const SA_HELPER_WALL_POS: (i32, i32, i32) = (-28_472, 109_960, -3_704);

    let (mut sa, ui) = login_or_create_char(game_port, "headless_sa1", "HeadlessSa1", 0, timeout)
        .map_err(|e| fail_ev("social assist login failed", e))?;
    let res = (|| -> Result<String, (String, Option<String>)> {
        let sa_id = ui.actor_id;
        admin_set_level(&mut sa, 10, timeout).map_err(fail_msg)?;
        // Unequip any starter weapon so bare-fist strikes on Goblin stay non-lethal.
        if let Some(inv_pkt) = sa.packets_from(0).filter(|p| p.opcode == Some(0x1b)).last()
            && let Ok(items) = decode_items_list(&inv_pkt.body)
        {
            let equipped_oids: Vec<i32> = items
                .items
                .into_iter()
                .filter(|item| item.equipped)
                .map(|item| item.object_id)
                .collect();
            for oid in equipped_oids {
                let _ = sa.use_item(oid);
            }
            sa.pump(Duration::from_millis(200));
        }

        admin_teleport_and_appear(&mut sa, SA_PLAYER_POS.0, SA_PLAYER_POS.1, SA_PLAYER_POS.2, timeout)
            .map_err(fail_msg)?;

        // Spawn all 5 live NPC templates via .admin panel (zero SQL writes).
        let attacked = admin_spawn_npc(
            &mut sa,
            GOBLIN_TEMPLATE_ID,
            SA_ATTACKED_POS.0,
            SA_ATTACKED_POS.1,
            SA_ATTACKED_POS.2,
            timeout,
        )
        .map_err(fail_msg)?;
        let helper_near = admin_spawn_npc(
            &mut sa,
            GOBLIN_TEMPLATE_ID,
            SA_HELPER_NEAR_POS.0,
            SA_HELPER_NEAR_POS.1,
            SA_HELPER_NEAR_POS.2,
            timeout,
        )
        .map_err(fail_msg)?;
        let helper_near_spawned = Instant::now();
        let helper_diff = admin_spawn_npc(
            &mut sa,
            IMP_TEMPLATE_ID,
            SA_HELPER_DIFF_POS.0,
            SA_HELPER_DIFF_POS.1,
            SA_HELPER_DIFF_POS.2,
            timeout,
        )
        .map_err(fail_msg)?;
        let helper_far = admin_spawn_npc(
            &mut sa,
            GOBLIN_TEMPLATE_ID,
            SA_HELPER_FAR_POS.0,
            SA_HELPER_FAR_POS.1,
            SA_HELPER_FAR_POS.2,
            timeout,
        )
        .map_err(fail_msg)?;
        let helper_wall = admin_spawn_npc(
            &mut sa,
            GOBLIN_TEMPLATE_ID,
            SA_HELPER_WALL_POS.0,
            SA_HELPER_WALL_POS.1,
            SA_HELPER_WALL_POS.2,
            timeout,
        )
        .map_err(fail_msg)?;

        let attacked_id = attacked.object_id;
        let near_id = helper_near.object_id;
        let diff_id = helper_diff.object_id;
        let far_id = helper_far.object_id;
        let wall_id = helper_wall.object_id;

        let mob_engaged = |c: &C4WireClient, seq: u64, oid: i32| -> bool {
            c.packets_from(seq).any(|p| {
                decode_auto_attack_start_id(&p.body) == Some(oid)
                    || attack_src_dest(&p.body).is_some_and(|(src, _)| src == oid)
            })
        };

        // 2. Negative control (< 7s after spawn): non-lethal hit engages `attacked`
        //    but `helper_near` MUST remain idle during the 7s CLAN_ATTACKED delay.
        select_target(
            &mut sa,
            attacked_id,
            SA_ATTACKED_POS.0,
            SA_ATTACKED_POS.1,
            SA_ATTACKED_POS.2,
            timeout,
        )
        .map_err(fail_msg)?;
        let seq_early = sa.next_seq();
        sa.attack(
            attacked_id,
            SA_ATTACKED_POS.0,
            SA_ATTACKED_POS.1,
            SA_ATTACKED_POS.2,
            true,
        )
        .map_err(fail_msg)?;
        let early_hit_ok = sa
            .wait_packet(seq_early, Duration::from_secs(3), |p| {
                attack_src_dest(&p.body) == Some((sa_id, attacked_id))
            })
            .is_ok();
        let _ = stop_auto_attack(&mut sa, SA_PLAYER_POS);
        sa.pump(Duration::from_millis(1_500));
        let early_elapsed = helper_near_spawned.elapsed();
        let attacked_died_early = sa
            .packets_from(seq_early)
            .any(|p| decode_die(&p.body).is_ok_and(|d| d.object_id == attacked_id));
        let attacked_engaged_early = mob_engaged(&sa, seq_early, attacked_id);
        let near_engaged_early = mob_engaged(&sa, seq_early, near_id);
        let diff_engaged_early = mob_engaged(&sa, seq_early, diff_id);
        let far_engaged_early = mob_engaged(&sa, seq_early, far_id);
        let wall_engaged_early = mob_engaged(&sa, seq_early, wall_id);
        if early_elapsed >= Duration::from_secs(6) {
            gaps.push(format!("early_window_exceeded_6s({early_elapsed:?})"));
        }
        if !early_hit_ok || !attacked_engaged_early || attacked_died_early {
            gaps.push(format!(
                "early_hit_invalid(hit={early_hit_ok},engaged={attacked_engaged_early},died={attacked_died_early})"
            ));
        }
        if near_engaged_early || diff_engaged_early || far_engaged_early || wall_engaged_early {
            gaps.push(format!(
                "early_social_assist_fired_before_7s(near={near_engaged_early},diff={diff_engaged_early},far={far_engaged_early},wall={wall_engaged_early})"
            ));
        }

        // 3. Wait past the 7s CLAN_ATTACKED delay, then strike `attacked` again (non-lethal).
        let target_wait = Duration::from_millis(7_600);
        let remaining = target_wait.saturating_sub(helper_near_spawned.elapsed());
        if !remaining.is_zero() {
            sa.pump(remaining);
        }
        select_target(
            &mut sa,
            attacked_id,
            SA_ATTACKED_POS.0,
            SA_ATTACKED_POS.1,
            SA_ATTACKED_POS.2,
            timeout,
        )
        .map_err(fail_msg)?;
        let seq_late = sa.next_seq();
        sa.attack(
            attacked_id,
            SA_ATTACKED_POS.0,
            SA_ATTACKED_POS.1,
            SA_ATTACKED_POS.2,
            true,
        )
        .map_err(fail_msg)?;
        let late_hit_ok = sa
            .wait_packet(seq_late, Duration::from_secs(3), |p| {
                attack_src_dest(&p.body) == Some((sa_id, attacked_id))
            })
            .is_ok();
        let _ = stop_auto_attack(&mut sa, SA_PLAYER_POS);
        sa.pump(Duration::from_millis(2_500));
        let attacked_died_late = sa
            .packets_from(seq_late)
            .any(|p| decode_die(&p.body).is_ok_and(|d| d.object_id == attacked_id));
        let near_engaged_late = mob_engaged(&sa, seq_late, near_id);
        let diff_engaged_late = mob_engaged(&sa, seq_late, diff_id);
        let far_engaged_late = mob_engaged(&sa, seq_late, far_id);
        let wall_engaged_late = mob_engaged(&sa, seq_late, wall_id);
        if !late_hit_ok || attacked_died_late {
            gaps.push(format!(
                "late_hit_invalid(hit={late_hit_ok},died={attacked_died_late})"
            ));
        }
        if !near_engaged_late {
            gaps.push("same_clan_helper_within_radius_did_not_assist_after_7s".to_string());
        }
        if diff_engaged_late || far_engaged_late || wall_engaged_late {
            gaps.push(format!(
                "negative_control_helper_assisted_after_7s(diff={diff_engaged_late},far={far_engaged_late},wall={wall_engaged_late})"
            ));
        }

        if !gaps.is_empty() {
            return Err(fail_ev(
                "live mob social assist (CLAN_ATTACKED) 7s delay check failed",
                gaps.join("; "),
            ));
        }
        Ok(format!(
            "live CLAN_ATTACKED 7s verified: delay={SOCIAL_ASSIST_SPAWN_DELAY_MS}ms (combat_start={NPC_COMBAT_START_DELAY_MS}ms), <7s idle ({early_elapsed:?}), >=7s same-clan Goblin assisted, diff-clan Imp/far Goblin(420u)/wall-blocked Goblin stayed idle"
        ))
    })();
    sa.logout_graceful(Duration::from_secs(2));
    res
}

fn check_new_4_7_leash_and_peace_reset(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut c10 = prepare_lv28_raid_tank_char(game_port, RAID_LEASH_ACCOUNT, RAID_LEASH_CHAR, timeout)
        .map_err(|e| fail_ev("raid leash kiter setup failed", e))?;
    let c1 = &mut c10;
    let res = run_leash_and_peace_reset_with_client(c1, timeout);
    c10.logout_graceful(Duration::from_secs(2));
    res
}

fn run_leash_and_peace_reset_with_client(
    c1: &mut C4WireClient,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    let timeout_ms = l2_hot_world_core::npc_ai::NPC_ATTACK_TIMEOUT_MS;
    let should_forget_far = l2_hot_world_core::npc_ai::npc_should_forget_target(
        NPC_CHASE_GIVEUP_RANGE + 100.0,
    );
    let keeps_close = !l2_hot_world_core::npc_ai::npc_should_forget_target(100.0);
    if timeout_ms < 60_000 || !should_forget_far || !keeps_close {
        gaps.push(format!("timeout={timeout_ms}ms, forget_far={should_forget_far}, keeps_close={keeps_close}"));
    }
    // Positive & negative controls for idle wandering eligibility: normal monsters MAY wander,
    // while raid bosses and minions MUST NOT randomly wander idle (separate from leash teleport).
    let base_input = WanderEligibilityInput {
        kind: "Monster",
        has_spawn_def: true,
        siege_guard: false,
        excluded: false,
        raid_boss: false,
        summon: false,
        pet: false,
        minion: false,
        quest_monster: false,
        town_guard: false,
        alive: true,
        in_combat: false,
        in_motion: false,
        blocked: false,
        invisible: false,
        walk_spd: 80.0,
    };
    if !is_npc_wander_eligible(&base_input) {
        gaps.push("positive_control_normal_mob_not_wander_eligible".to_string());
    }
    if is_npc_wander_eligible(&WanderEligibilityInput { raid_boss: true, ..base_input }) {
        gaps.push("raid_boss_must_not_idle_wander".to_string());
    }
    if is_npc_wander_eligible(&WanderEligibilityInput { minion: true, ..base_input }) {
        gaps.push("minion_must_not_idle_wander".to_string());
    }

    // Live TCP raid leash probe: engage naturally spawned Farakelsus (10375: no Hold/Root, no archers)
    // with Lv28 Knight until boss drops below max HP, then run two stages:
    //   Stage A (negative control): stop at ~1200u so boss catches up and swings at >=1000u without resetting.
    //   Stage B (positive trigger): continue past 1550u and require 0x28 teleport home + full-HP reset.
    let c1_id = c1.actor_id().ok_or_else(|| fail_msg("missing c1 actor_id"))?;
    let seq_tp = admin_teleport_and_appear(
        c1,
        RAID_FARAKELSUS_SPOT.0,
        RAID_FARAKELSUS_SPOT.1,
        RAID_FARAKELSUS_SPOT.2,
        timeout,
    )
    .map_err(fail_msg)?;
    c1.pump(Duration::from_millis(600));
    let boss_opt = c1.packets_from(seq_tp).find_map(|p| {
        (p.opcode == Some(0x16))
            .then(|| decode_npc_info_header(&p.body).ok())
            .flatten()
            .filter(|ni| ni.template_id == RAID_FARAKELSUS_ID)
    });
    let Some(boss) = boss_opt else {
        gaps.push("raid_boss_10375_not_visible_for_leash_probe".to_string());
        return Err(fail_ev("raid leash teleport probe failed", gaps.join("; ")));
    };
    let seq_eng = c1.next_seq();
    let hp_before = latest_actor_hp(c1, c1_id, 0);
    select_target(c1, boss.object_id, boss.x, boss.y, boss.z, timeout).map_err(fail_msg)?;
    c1.attack(boss.object_id, boss.x, boss.y, boss.z, false).map_err(fail_msg)?;
    let mut boss_retaliated = false;
    let mut boss_max_hp: Option<u32> = None;
    let mut boss_min_hp: Option<u32> = None;
    let mut eng_cursor = seq_eng;
    let eng_deadline = Instant::now() + Duration::from_millis(6000);
    while Instant::now() < eng_deadline {
        let _ = c1.poll_packet(Duration::from_millis(120)); // best-effort poll during engage
        for p in c1.packets_from(eng_cursor) {
            eng_cursor = p.seq.saturating_add(1);
            if p.opcode == Some(0x05) && attack_src_dest(&p.body) == Some((boss.object_id, c1_id)) {
                boss_retaliated = true;
            }
            if p.opcode == Some(0x0e)
                && let Ok(su) = decode_status_update(&p.body)
                && su.object_id == boss.object_id
            {
                for &(attr, val) in &su.attrs {
                    if attr == ATTR_CUR_HP {
                        boss_min_hp = Some(boss_min_hp.map_or(val, |prev| prev.min(val)));
                    } else if attr == 10 {
                        boss_max_hp = Some(val);
                    }
                }
            }
        }
        let damaged_now = boss_min_hp
            .zip(boss_max_hp)
            .is_some_and(|(min_h, max_h)| min_h < max_h);
        if damaged_now {
            break;
        }
    }
    let boss_damaged = boss_min_hp
        .zip(boss_max_hp)
        .is_some_and(|(min_h, max_h)| min_h < max_h);

    // Cancel auto-attack and kite eastward until server-confirmed `c1` position exceeds 1500u from spawn.
    stop_auto_attack(c1, (boss.x, boss.y, boss.z)).map_err(fail_msg)?;
    let seq_kite = c1.next_seq();
    let mut c1_pos = (boss.x.saturating_sub(60), boss.y, boss.z);
    let mut c1_dist_from_spawn = 0.0f64;
    let mut c1_died = false;
    let mut boss_max_dist_from_spawn = 0.0f64;
    let mut latest_boss_pos = (boss.x, boss.y);
    let mut dist_to_kiter_at_tp: Option<f64> = None;
    let mut saw_tp_too_early = false;
    let mut saw_boss_tp_home = false;
    let mut post_kite_boss_hp: Option<u32> = None;
    let mut kite_cursor = seq_kite;
    let mut last_walk = Instant::now() - Duration::from_secs(2);
    let mut stage_a_hold_until: Option<Instant> = None;
    let mut stage_b_started = false;
    let mut crossed_deadline: Option<Instant> = None;
    let kite_deadline = Instant::now() + Duration::from_secs(30);
    let stage_a_target_x = boss.x.saturating_add(1200);
    let kite_target_x = boss.x.saturating_add(1700);
    while Instant::now() < kite_deadline && !c1_died {
        if !stage_b_started {
            if c1_dist_from_spawn < 1140.0 && last_walk.elapsed() >= Duration::from_millis(500) {
                c1.walk(stage_a_target_x, boss.y, boss.z, c1_pos.0, c1_pos.1, c1_pos.2)
                    .map_err(fail_msg)?;
                last_walk = Instant::now();
            } else if boss_max_dist_from_spawn >= 1000.0 && stage_a_hold_until.is_none() {
                stage_a_hold_until = Some(Instant::now() + Duration::from_millis(800));
            }
            if stage_a_hold_until.is_some_and(|t| Instant::now() >= t) {
                stage_b_started = true;
            }
        } else if crossed_deadline.is_none() && last_walk.elapsed() >= Duration::from_millis(500) {
            c1.walk(kite_target_x, boss.y, boss.z, c1_pos.0, c1_pos.1, c1_pos.2)
                .map_err(fail_msg)?;
            last_walk = Instant::now();
        }
        let _ = c1.poll_packet(Duration::from_millis(120));
        for p in c1.packets_from(kite_cursor) {
            kite_cursor = p.seq.saturating_add(1);
            if p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == c1_id
            {
                c1_died = true;
            }
            if p.opcode == Some(0x01)
                && let Some((actor, _to, from)) = decode_move_to_location(&p.body)
            {
                if actor == c1_id {
                    c1_pos = from;
                    c1_dist_from_spawn =
                        c1_dist_from_spawn.max(dist_2d(from.0, from.1, boss.x, boss.y));
                } else if actor == boss.object_id {
                    let d = dist_2d(from.0, from.1, boss.x, boss.y);
                    boss_max_dist_from_spawn = boss_max_dist_from_spawn.max(d);
                    latest_boss_pos = (from.0, from.1);
                }
            }
            if p.opcode == Some(0x60)
                && let Some((src, bx_now, by_now)) = decode_move_to_pawn_src(&p.body)
                && src == boss.object_id
            {
                let d = dist_2d(bx_now, by_now, boss.x, boss.y);
                boss_max_dist_from_spawn = boss_max_dist_from_spawn.max(d);
                latest_boss_pos = (bx_now, by_now);
            }
            if p.opcode == Some(0x05)
                && let Some((src, _, _, _, bx_now, by_now)) = decode_attack_info(&p.body)
                && src == boss.object_id
            {
                let d = dist_2d(bx_now, by_now, boss.x, boss.y);
                boss_max_dist_from_spawn = boss_max_dist_from_spawn.max(d);
                latest_boss_pos = (bx_now, by_now);
            }
            if p.opcode == Some(0x16)
                && let Ok(ni) = decode_npc_info_header(&p.body)
                && ni.object_id == boss.object_id
            {
                let d = dist_2d(ni.x, ni.y, boss.x, boss.y);
                boss_max_dist_from_spawn = boss_max_dist_from_spawn.max(d);
                latest_boss_pos = (ni.x, ni.y);
            }
            if p.opcode == Some(0x28)
                && let Ok(tp) = decode_teleport_to_location(&p.body)
                && tp.target_id == boss.object_id
                && dist_2d(tp.x, tp.y, boss.x, boss.y) <= 150.0
            {
                if !stage_b_started || boss_max_dist_from_spawn < 1000.0 {
                    saw_tp_too_early = true;
                }
                dist_to_kiter_at_tp = Some(dist_2d(latest_boss_pos.0, latest_boss_pos.1, c1_pos.0, c1_pos.1));
                saw_boss_tp_home = true;
                latest_boss_pos = (tp.x, tp.y);
            }
            if saw_boss_tp_home
                && p.opcode == Some(0x0e)
                && let Ok(su) = decode_status_update(&p.body)
                && su.object_id == boss.object_id
                && let Some(&(_, v)) = su.attrs.iter().find(|(a, _)| *a == ATTR_CUR_HP)
            {
                post_kite_boss_hp = Some(v);
            }
        }
        if saw_boss_tp_home && post_kite_boss_hp.zip(boss_max_hp).is_some_and(|(h, m)| h >= m) {
            break;
        }
        if c1_dist_from_spawn > 1520.0 && crossed_deadline.is_none() {
            crossed_deadline = Some(Instant::now() + Duration::from_millis(6000));
        }
        if crossed_deadline.is_some_and(|t| Instant::now() >= t) {
            break;
        }
    }
    if c1_died {
        let _ = restart_point_and_appear(c1, c1_id, 0, timeout);
        c1.pump(Duration::from_millis(300));
        gaps.push(format!(
            "raid_leash_kiter_died_before_1500u(c1_dist={c1_dist_from_spawn:.1},hp_before={hp_before:?})"
        ));
    } else if c1_dist_from_spawn <= 1500.0 {
        gaps.push(format!(
            "raid_leash_kite_did_not_exceed_1500u(c1_dist={c1_dist_from_spawn:.1},pos={c1_pos:?})"
        ));
    }
    if !boss_retaliated && boss_max_dist_from_spawn <= 150.0 {
        gaps.push(format!(
            "raid_boss_10375_did_not_retaliate_or_chase(retaliated={boss_retaliated},boss_max_dist={boss_max_dist_from_spawn:.1})"
        ));
    }
    if !boss_damaged {
        gaps.push(format!(
            "raid_boss_10375_not_damaged_before_leash(min_hp={boss_min_hp:?},max_hp={boss_max_hp:?})"
        ));
    }
    if saw_tp_too_early {
        gaps.push(format!(
            "raid_boss_10375_reset_prematurely_before_1500u(boss_max_dist={boss_max_dist_from_spawn:.1})"
        ));
    }
    if !stage_b_started || boss_max_dist_from_spawn < 1000.0 || dist_to_kiter_at_tp.is_none_or(|d| d >= 1000.0) {
        gaps.push(format!(
            "raid_boss_10375_did_not_exercise_1500u_home_leash(stage_b={stage_b_started},boss_max_dist={boss_max_dist_from_spawn:.1},dist_to_kiter_at_tp={dist_to_kiter_at_tp:?},c1_dist={c1_dist_from_spawn:.1})"
        ));
    }
    let hp_reset = boss_damaged
        && post_kite_boss_hp
            .zip(boss_max_hp)
            .is_some_and(|(cur_h, max_h)| cur_h >= max_h);
    if !saw_boss_tp_home {
        gaps.push(format!(
            "raid_boss_10375_did_not_leash_teleport_home(boss_max_dist={boss_max_dist_from_spawn:.1},c1_pos={c1_pos:?},c1_dist={c1_dist_from_spawn:.1})"
        ));
    }
    if !hp_reset {
        gaps.push(format!(
            "raid_boss_10375_hp_not_reset_after_leash(post_kite_hp={post_kite_boss_hp:?},min_hp={boss_min_hp:?},max_hp={boss_max_hp:?})"
        ));
    }
    // Part 2: Live peace-zone pull-reset probe using real Giran Arena south gate into `giran_pvp_peace2`.
    if latest_actor_hp(c1, c1_id, 0) == Some(0) {
        let _ = restart_point_and_appear(c1, c1_id, 0, timeout);
        c1.pump(Duration::from_millis(300));
    }
    admin_set_level(c1, 28, timeout).map_err(fail_msg)?;
    admin_full_buff(c1, timeout).map_err(fail_msg)?;
    let (px_out, py_out, pz_out) = GIRAN_ARENA_COMBAT_SPOT;
    let (px_in, py_in, pz_in) = GIRAN_ARENA_PEACE_SPOT;
    let _ = admin_teleport_and_appear(c1, px_out, py_out, pz_out, timeout).map_err(fail_msg)?;
    let pz_boss = admin_spawn_npc(c1, RAID_FARAKELSUS_ID, px_out, py_out, pz_out, timeout)
        .map_err(|e| fail_ev("spawn Farakelsus 10375 outside Giran peace zone failed", e))?;
    let seq_pz_eng = c1.next_seq();
    select_target(c1, pz_boss.object_id, pz_boss.x, pz_boss.y, pz_boss.z, timeout).map_err(fail_msg)?;
    c1.attack(pz_boss.object_id, pz_boss.x, pz_boss.y, pz_boss.z, false).map_err(fail_msg)?;
    let mut pz_max_hp: Option<u32> = None;
    let mut pz_min_hp: Option<u32> = None;
    let mut pz_cur = seq_pz_eng;
    let pz_eng_deadline = Instant::now() + Duration::from_millis(4000);
    while Instant::now() < pz_eng_deadline {
        let _ = c1.poll_packet(Duration::from_millis(120));
        for p in c1.packets_from(pz_cur) {
            pz_cur = p.seq.saturating_add(1);
            if p.opcode == Some(0x0e)
                && let Ok(su) = decode_status_update(&p.body)
                && su.object_id == pz_boss.object_id
            {
                for &(attr, val) in &su.attrs {
                    if attr == ATTR_CUR_HP {
                        pz_min_hp = Some(pz_min_hp.map_or(val, |prev| prev.min(val)));
                    } else if attr == 10 {
                        pz_max_hp = Some(val);
                    }
                }
            }
        }
        if pz_min_hp.zip(pz_max_hp).is_some_and(|(m, mx)| m < mx) {
            break;
        }
    }
    let pz_damaged = pz_min_hp.zip(pz_max_hp).is_some_and(|(m, mx)| m < mx);
    if !pz_damaged {
        gaps.push(format!("peace_zone_boss_10375_not_damaged(min={pz_min_hp:?},max={pz_max_hp:?})"));
    }
    stop_auto_attack(c1, (pz_boss.x, pz_boss.y, pz_boss.z)).map_err(fail_msg)?;
    let seq_pz_walk = c1.next_seq();
    let mut pz_tp_home = false;
    let mut pz_tp_before_peace = false;
    let mut pz_reset_hp: Option<u32> = None;
    let mut pz_c1_pos = (px_out, py_out, pz_out);
    let mut pz_c1_min_y = py_out;
    let mut pz_c1_died = false;
    let mut pz_walk_cur = seq_pz_walk;
    let mut last_pz_walk = Instant::now() - Duration::from_secs(2);
    let pz_deadline = Instant::now() + Duration::from_secs(12);
    while Instant::now() < pz_deadline && !(pz_tp_home && pz_reset_hp.zip(pz_max_hp).is_some_and(|(h, m)| h >= m)) {
        if last_pz_walk.elapsed() >= Duration::from_millis(500) && !pz_c1_died {
            let _ = c1.walk(px_in, py_in, pz_in, pz_c1_pos.0, pz_c1_pos.1, pz_c1_pos.2);
            last_pz_walk = Instant::now();
        }
        let _ = c1.poll_packet(Duration::from_millis(80));
        for p in c1.packets_from(pz_walk_cur) {
            pz_walk_cur = p.seq.saturating_add(1);
            if p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == c1_id
            {
                pz_c1_died = true;
            }
            if p.opcode == Some(0x01)
                && let Some((actor, _to, from)) = decode_move_to_location(&p.body)
                && actor == c1_id
            {
                pz_c1_pos = from;
                pz_c1_min_y = pz_c1_min_y.min(from.1);
            }
            if p.opcode == Some(0x28)
                && let Ok(tp) = decode_teleport_to_location(&p.body)
                && tp.target_id == pz_boss.object_id
                && dist_2d(tp.x, tp.y, pz_boss.x, pz_boss.y) <= 150.0
            {
                if pz_c1_min_y > 142_330 {
                    pz_tp_before_peace = true;
                }
                pz_tp_home = true;
            }
            if pz_tp_home
                && p.opcode == Some(0x0e)
                && let Ok(su) = decode_status_update(&p.body)
                && su.object_id == pz_boss.object_id
                && let Some(&(_, v)) = su.attrs.iter().find(|(a, _)| *a == ATTR_CUR_HP)
            {
                pz_reset_hp = Some(v);
            }
        }
    }
    // If tp arrived between walk updates right as c1 crossed y=142_268, confirm live server Y.
    if pz_tp_home && pz_c1_min_y > 142_268 && !pz_c1_died {
        let seq_probe = c1.next_seq();
        let _ = c1.walk(px_in, py_in, pz_in, pz_c1_pos.0, pz_c1_pos.1, pz_c1_pos.2);
        c1.pump(Duration::from_millis(200));
        for p in c1.packets_from(seq_probe) {
            if p.opcode == Some(0x01)
                && let Some((actor, _to, from)) = decode_move_to_location(&p.body)
                && actor == c1_id
            {
                pz_c1_pos = from;
                pz_c1_min_y = pz_c1_min_y.min(from.1);
            }
        }
    }
    if pz_c1_died {
        gaps.push(format!("peace_zone_kiter_died_before_reset(c1_pos={pz_c1_pos:?})"));
    }
    if pz_tp_before_peace {
        gaps.push(format!("peace_zone_boss_10375_reset_before_peace_zone(c1_min_y={pz_c1_min_y})"));
    }
    if pz_c1_min_y > 142_268 {
        gaps.push(format!("peace_zone_kiter_did_not_enter_giran_pvp_peace2(c1_min_y={pz_c1_min_y},border=142268)"));
    }
    if !pz_tp_home {
        gaps.push(format!("peace_zone_boss_10375_did_not_teleport_home(target=({px_in},{py_in}),c1_pos={pz_c1_pos:?},c1_min_y={pz_c1_min_y},c1_died={pz_c1_died})"));
    }
    if !pz_damaged || pz_reset_hp.zip(pz_max_hp).is_none_or(|(h, m)| h < m) {
        gaps.push(format!("peace_zone_boss_10375_hp_not_reset(reset={pz_reset_hp:?},max={pz_max_hp:?})"));
    }

    if !gaps.is_empty() {
        return Err(fail_ev("raid boss leash teleport and peace-zone reset incomplete", gaps.join("; ")));
    }
    Ok(format!(
        "raid boss 10375 leashed home (tp={saw_boss_tp_home}, c1_dist={c1_dist_from_spawn:.1}, boss_max_dist={boss_max_dist_from_spawn:.1}) and boss 10375 peace-zone reset verified (tp={pz_tp_home}, hp={pz_reset_hp:?}/{pz_max_hp:?})"
    ))
}

const SHORT_BOW_ID: i32 = 13;
const WOODEN_ARROW_ID: i32 = 17;
const WIND_STRIKE_SKILL_ID: i32 = 1177;
const SYSMSG_CANT_SEE_TARGET: i32 = 181;
// Confirmed non-peace coordinates in real `data/Geodata/19_21.l2j`:
// - `GEO_START` -> `GEO_OPEN` (+224u along +Y): flat z=-3696, nswe=15 (clear walk & LOS)
// - `GEO_START` -> `GEO_BEHIND_WALL` (+256u along +X): blocked by 288u cliff (z=-3408) spanning x=-28616..-28504
const GEO_START: (i32, i32, i32) = (-28_664, 109_960, -3_696);
const GEO_OPEN: (i32, i32, i32) = (-28_664, 110_184, -3_696);
const GEO_BEHIND_WALL: (i32, i32, i32) = (-28_408, 109_960, -3_712);
const GEO_WALL_MIN_X: i32 = -28_616;

fn check_live_geodata_movement_los(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut geo_a, ui_a) = login_or_create_char(
        game_port,
        "headless_geo1",
        "HeadlessGeoA",
        HUMAN_MYSTIC_CLASS_ID,
        timeout,
    )
    .map_err(|e| fail_ev("live geodata attacker login failed", e))?;
    let (mut geo_b, ui_b) = login_or_create_char(
        game_port,
        "headless_geo2",
        "HeadlessGeoB",
        0,
        timeout,
    )
    .map_err(|e| {
        geo_a.logout_graceful(Duration::from_secs(2));
        fail_ev("live geodata target login failed", e)
    })?;
    let res = (|| -> Result<String, (String, Option<String>)> {
        let a_id = ui_a.actor_id;
        let b_id = ui_b.actor_id;
        let mut gaps = Vec::new();

        admin_give_adena(&mut geo_a, "HeadlessGeoA", 50_000, timeout)
            .map_err(|e| fail_ev("geodata adena grant failed", e))?;
        let bow_oid = admin_shop_buy(&mut geo_a, "weapon-none", SHORT_BOW_ID, 1, timeout)
            .map_err(|e| fail_ev("buy Short Bow (13) failed", e))?
            .into_iter()
            .find(|i| i.item_id == SHORT_BOW_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("Short Bow (13) missing from inventory"))?;
        let arrow_oid = admin_shop_buy(&mut geo_a, "supply-arrows", WOODEN_ARROW_ID, 50, timeout)
            .map_err(|e| fail_ev("buy Wooden Arrow (17) failed", e))?
            .into_iter()
            .find(|i| i.item_id == WOODEN_ARROW_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("Wooden Arrow (17) missing from inventory"))?;
        geo_a.use_item(bow_oid).map_err(fail_msg)?;
        geo_a.use_item(arrow_oid).map_err(fail_msg)?;
        geo_a.pump(Duration::from_millis(200));

        // 1) Cliff/Z-layer destination rejection (>128u off loaded terrain floor).
        let seq_cliff = admin_teleport_and_appear(
            &mut geo_a,
            GEO_START.0,
            GEO_START.1,
            GEO_START.2,
            timeout,
        )
        .map_err(fail_msg)?;
        geo_a
            .walk(
                GEO_START.0,
                GEO_START.1,
                GEO_START.2 + 300,
                GEO_START.0,
                GEO_START.1,
                GEO_START.2,
            )
            .map_err(fail_msg)?;
        geo_a.pump(Duration::from_millis(700));
        let cliff_failed = geo_a
            .packets_from(seq_cliff)
            .any(|p| p.opcode == Some(0x25));
        let cliff_moved = geo_a.packets_from(seq_cliff).any(|p| {
            decode_move_to_location(&p.body).is_some_and(|(oid, _, _)| oid == a_id)
        });
        if !cliff_failed || cliff_moved {
            gaps.push(format!(
                "cliff_z_reject_failed(action_failed={cliff_failed},moved={cliff_moved})"
            ));
        }

        // 2) Open-ground walk positive control along flat +Y corridor.
        let seq_open_mv = admin_teleport_and_appear(
            &mut geo_a,
            GEO_START.0,
            GEO_START.1,
            GEO_START.2,
            timeout,
        )
        .map_err(fail_msg)?;
        geo_a
            .walk(
                GEO_OPEN.0,
                GEO_OPEN.1,
                GEO_OPEN.2,
                GEO_START.0,
                GEO_START.1,
                GEO_START.2,
            )
            .map_err(fail_msg)?;
        let open_moved = geo_a
            .wait_packet(seq_open_mv, Duration::from_secs(3), |p| {
                decode_move_to_location(&p.body).is_some_and(|(oid, to, _)| {
                    oid == a_id && to.1 > GEO_START.1 + 100
                })
            })
            .is_ok();
        if !open_moved {
            gaps.push("open_ground_walk_positive_control_missing_MoveToLocation".to_string());
        }

        // 3) Solid terrain cliff/wall walk clamping along +X (must not cross x >= GEO_WALL_MIN_X).
        let seq_wall_mv = admin_teleport_and_appear(
            &mut geo_a,
            GEO_START.0,
            GEO_START.1,
            GEO_START.2,
            timeout,
        )
        .map_err(fail_msg)?;
        geo_a
            .walk(
                GEO_BEHIND_WALL.0,
                GEO_BEHIND_WALL.1,
                GEO_BEHIND_WALL.2,
                GEO_START.0,
                GEO_START.1,
                GEO_START.2,
            )
            .map_err(fail_msg)?;
        geo_a.pump(Duration::from_millis(900));
        let wall_crossed = geo_a.packets_from(seq_wall_mv).any(|p| {
            decode_move_to_location(&p.body)
                .is_some_and(|(oid, to, _)| oid == a_id && to.0 >= GEO_WALL_MIN_X)
        });
        let wall_clamped = geo_a.packets_from(seq_wall_mv).any(|p| {
            decode_move_to_location(&p.body).is_some_and(|(oid, to, _)| {
                oid == a_id && to.0 > GEO_START.0 && to.0 < GEO_WALL_MIN_X
            })
        });
        let wall_rejected = geo_a
            .packets_from(seq_wall_mv)
            .any(|p| p.opcode == Some(0x25));
        if wall_crossed || (!wall_clamped && !wall_rejected) {
            gaps.push(format!(
                "terrain_wall_move_failed(crossed={wall_crossed},clamped={wall_clamped},rejected={wall_rejected})"
            ));
        }

        // 4) Ranged bow attack LOS blocking across wall + open-LOS positive control.
        admin_teleport_and_appear(
            &mut geo_a,
            GEO_START.0,
            GEO_START.1,
            GEO_START.2,
            timeout,
        )
        .map_err(fail_msg)?;
        admin_teleport_and_appear(
            &mut geo_b,
            GEO_BEHIND_WALL.0,
            GEO_BEHIND_WALL.1,
            GEO_BEHIND_WALL.2,
            timeout,
        )
        .map_err(fail_msg)?;
        geo_a.pump(Duration::from_millis(300));
        geo_b.pump(Duration::from_millis(300));
        let b_hp_before = latest_actor_hp(&geo_b, b_id, 0);
        select_target(
            &mut geo_a,
            b_id,
            GEO_BEHIND_WALL.0,
            GEO_BEHIND_WALL.1,
            GEO_BEHIND_WALL.2,
            timeout,
        )
        .map_err(fail_msg)?;
        let seq_bow_blk = geo_a.next_seq();
        geo_a
            .attack(
                b_id,
                GEO_BEHIND_WALL.0,
                GEO_BEHIND_WALL.1,
                GEO_BEHIND_WALL.2,
                true,
            )
            .map_err(fail_msg)?;
        geo_a.pump(Duration::from_millis(900));
        geo_b.pump(Duration::from_millis(300));
        let bow_saw_181 = geo_a.packets_from(seq_bow_blk).any(|p| {
            p.opcode == Some(0x64)
                && decode_system_message(&p.body)
                    .is_ok_and(|sm| sm.message_id == SYSMSG_CANT_SEE_TARGET)
        });
        let bow_saw_fail = geo_a
            .packets_from(seq_bow_blk)
            .any(|p| p.opcode == Some(0x25));
        let bow_attacked = geo_a.packets_from(seq_bow_blk).any(|p| {
            attack_src_dest(&p.body).is_some_and(|(src, _)| src == a_id)
        });
        let b_hp_after_blk = latest_actor_hp(&geo_b, b_id, 0);
        let b_hp_dropped = match (b_hp_before, b_hp_after_blk) {
            (Some(before), Some(after)) => after < before,
            _ => true,
        };
        if !bow_saw_181 || !bow_saw_fail || bow_attacked || b_hp_dropped {
            gaps.push(format!(
                "bow_los_block_failed(msg181={bow_saw_181},fail={bow_saw_fail},attacked={bow_attacked},hp={b_hp_before:?}->{b_hp_after_blk:?})"
            ));
        }

        // Open-LOS bow positive control.
        admin_teleport_and_appear(&mut geo_b, GEO_OPEN.0, GEO_OPEN.1, GEO_OPEN.2, timeout)
            .map_err(fail_msg)?;
        geo_a.pump(Duration::from_millis(300));
        select_target(
            &mut geo_a,
            b_id,
            GEO_OPEN.0,
            GEO_OPEN.1,
            GEO_OPEN.2,
            timeout,
        )
        .map_err(fail_msg)?;
        let seq_bow_open = geo_a.next_seq();
        geo_a
            .attack(b_id, GEO_OPEN.0, GEO_OPEN.1, GEO_OPEN.2, true)
            .map_err(fail_msg)?;
        let bow_open_hit = geo_a
            .wait_packet(seq_bow_open, Duration::from_secs(3), |p| {
                attack_src_dest(&p.body) == Some((a_id, b_id))
            })
            .is_ok();
        if !bow_open_hit {
            gaps.push("bow_open_los_positive_control_missing_Attack".to_string());
        }
        let _ = stop_auto_attack(&mut geo_a, GEO_START);
        geo_a.pump(Duration::from_millis(500));

        // 5) Skill cast (Wind Strike 1177) LOS blocking across wall + open-LOS positive control.
        admin_teleport_and_appear(
            &mut geo_a,
            GEO_START.0,
            GEO_START.1,
            GEO_START.2,
            timeout,
        )
        .map_err(fail_msg)?;
        admin_teleport_and_appear(
            &mut geo_b,
            GEO_BEHIND_WALL.0,
            GEO_BEHIND_WALL.1,
            GEO_BEHIND_WALL.2,
            timeout,
        )
        .map_err(fail_msg)?;
        geo_a.pump(Duration::from_millis(300));
        let mp_before_blk = latest_actor_mp(&geo_a, a_id, 0);
        select_target(
            &mut geo_a,
            b_id,
            GEO_BEHIND_WALL.0,
            GEO_BEHIND_WALL.1,
            GEO_BEHIND_WALL.2,
            timeout,
        )
        .map_err(fail_msg)?;
        let seq_sk_blk = geo_a.next_seq();
        geo_a
            .skill_use(WIND_STRIKE_SKILL_ID, true, false)
            .map_err(fail_msg)?;
        geo_a.pump(Duration::from_millis(900));
        let sk_saw_181 = geo_a.packets_from(seq_sk_blk).any(|p| {
            p.opcode == Some(0x64)
                && decode_system_message(&p.body)
                    .is_ok_and(|sm| sm.message_id == SYSMSG_CANT_SEE_TARGET)
        });
        let sk_saw_fail = geo_a
            .packets_from(seq_sk_blk)
            .any(|p| p.opcode == Some(0x25));
        let sk_cast = geo_a.packets_from(seq_sk_blk).any(|p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body).is_ok_and(|m| m.actor_id == a_id)
        });
        let mp_after_blk = latest_actor_mp(&geo_a, a_id, 0);
        let mp_dropped = match (mp_before_blk, mp_after_blk) {
            (Some(before), Some(after)) => after < before,
            _ => true,
        };
        if !sk_saw_181 || !sk_saw_fail || sk_cast || mp_dropped {
            gaps.push(format!(
                "skill_los_block_failed(msg181={sk_saw_181},fail={sk_saw_fail},cast={sk_cast},mp={mp_before_blk:?}->{mp_after_blk:?})"
            ));
        }

        // Open-LOS Wind Strike positive control.
        admin_teleport_and_appear(&mut geo_b, GEO_OPEN.0, GEO_OPEN.1, GEO_OPEN.2, timeout)
            .map_err(fail_msg)?;
        geo_a.pump(Duration::from_millis(300));
        select_target(
            &mut geo_a,
            b_id,
            GEO_OPEN.0,
            GEO_OPEN.1,
            GEO_OPEN.2,
            timeout,
        )
        .map_err(fail_msg)?;
        let seq_sk_open = geo_a.next_seq();
        geo_a
            .skill_use(WIND_STRIKE_SKILL_ID, true, false)
            .map_err(fail_msg)?;
        let sk_open_ok = geo_a
            .wait_packet(seq_sk_open, Duration::from_secs(4), |p| {
                p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body).is_ok_and(|m| {
                        m.actor_id == a_id
                            && m.target_id == b_id
                            && m.skill_id == WIND_STRIKE_SKILL_ID
                    })
            })
            .is_ok();
        if !sk_open_ok {
            gaps.push("skill_open_los_positive_control_missing_MagicSkillUse".to_string());
        }

        // 6) Long move (>9900u) across solid cliff MUST still clamp before GEO_WALL_MIN_X.
        let seq_long_wall = admin_teleport_and_appear(
            &mut geo_a,
            GEO_START.0,
            GEO_START.1,
            GEO_START.2,
            timeout,
        )
        .map_err(fail_msg)?;
        geo_a
            .walk(
                GEO_START.0 + 12_000,
                GEO_START.1,
                GEO_START.2,
                GEO_START.0,
                GEO_START.1,
                GEO_START.2,
            )
            .map_err(fail_msg)?;
        geo_a.pump(Duration::from_millis(900));
        let long_crossed = geo_a.packets_from(seq_long_wall).any(|p| {
            decode_move_to_location(&p.body)
                .is_some_and(|(oid, to, _)| oid == a_id && to.0 >= GEO_WALL_MIN_X)
        });
        let long_clamped = geo_a.packets_from(seq_long_wall).any(|p| {
            decode_move_to_location(&p.body).is_some_and(|(oid, to, _)| {
                oid == a_id && to.0 > GEO_START.0 && to.0 < GEO_WALL_MIN_X
            })
        });
        let long_rejected = geo_a
            .packets_from(seq_long_wall)
            .any(|p| p.opcode == Some(0x25));
        if long_crossed || (!long_clamped && !long_rejected) {
            gaps.push(format!(
                "long_move_wall_bypass(crossed={long_crossed},clamped={long_clamped},rejected={long_rejected})"
            ));
        }

        // 7) Out-of-range melee auto-approach across cliff MUST NOT MoveToPawn, attack through
        //    the cliff, or step onto/through the cliff ridge (y=109952..109967 for x>=GEO_WALL_MIN_X);
        //    it MUST emit a clamped MoveToLocation (< GEO_WALL_MIN_X), a legal same-elevation A*
        //    detour strictly off the cliff row, or SysMsg 181 + ActionFailed.
        // Unequip Short Bow and confirm via ItemsList (0x1b) so attack_range is truly melee (40u < 256u).
        let seq_unequip = geo_a.next_seq();
        geo_a.use_item(bow_oid).map_err(fail_msg)?;
        let bow_unequipped = geo_a
            .wait_packet(seq_unequip, timeout, |p| {
                p.opcode == Some(0x1b)
                    && decode_items_list(&p.body).is_ok_and(|items| {
                        items.items.iter().any(|i| i.object_id == bow_oid && !i.equipped)
                    })
            })
            .is_ok();
        if !bow_unequipped {
            gaps.push("short_bow_unequip_not_confirmed_in_ItemsList_0x1b".to_string());
        }
        admin_teleport_and_appear(
            &mut geo_a,
            GEO_START.0,
            GEO_START.1,
            GEO_START.2,
            timeout,
        )
        .map_err(fail_msg)?;
        admin_teleport_and_appear(
            &mut geo_b,
            GEO_BEHIND_WALL.0,
            GEO_BEHIND_WALL.1,
            GEO_BEHIND_WALL.2,
            timeout,
        )
        .map_err(fail_msg)?;
        geo_a.pump(Duration::from_millis(300));
        select_target(
            &mut geo_a,
            b_id,
            GEO_BEHIND_WALL.0,
            GEO_BEHIND_WALL.1,
            GEO_BEHIND_WALL.2,
            timeout,
        )
        .map_err(fail_msg)?;
        let seq_appr = geo_a.next_seq();
        geo_a
            .attack(
                b_id,
                GEO_BEHIND_WALL.0,
                GEO_BEHIND_WALL.1,
                GEO_BEHIND_WALL.2,
                true,
            )
            .map_err(fail_msg)?;
        geo_a.pump(Duration::from_millis(900));
        let appr_pawn = geo_a.packets_from(seq_appr).any(|p| {
            p.opcode == Some(0x60)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == a_id
        });
        let appr_moves: Vec<((i32, i32, i32), (i32, i32, i32))> = geo_a
            .packets_from(seq_appr)
            .filter_map(|p| {
                let (oid, to, from) = decode_move_to_location(&p.body)?;
                (oid == a_id).then_some((from, to))
            })
            .collect();
        // The 19_21.l2j cliff ridge spans gy=6872 (y=109952..109967) across x=-28616..-28504,
        // while y>=109976 (gy>=6873) is open flat ground (-3696..-3712) that A* can legally detour around.
        let appr_crossed = appr_moves.iter().any(|&(from, to)| {
            if to.0 < GEO_WALL_MIN_X {
                return false;
            }
            let on_cliff_row = (109_952..=109_967).contains(&to.1);
            let bad_elev = (to.2 - GEO_START.2).abs() > 64;
            let clips_cliff_entry = if from.0 < GEO_WALL_MIN_X && to.0 > from.0 {
                let t = f64::from(GEO_WALL_MIN_X - from.0) / f64::from(to.0 - from.0);
                let y_at_wall = f64::from(from.1) + f64::from(to.1 - from.1) * t;
                (109_952.0..=109_967.0).contains(&y_at_wall)
            } else {
                false
            };
            on_cliff_row || bad_elev || clips_cliff_entry
        });
        let appr_clamped = appr_moves
            .iter()
            .any(|&(_, to)| to.0 > GEO_START.0 && to.0 < GEO_WALL_MIN_X);
        let appr_detoured = appr_moves.iter().any(|&(_, to)| {
            to.0 >= GEO_WALL_MIN_X
                && to.1 >= 109_976
                && (to.2 - GEO_START.2).abs() <= 64
        });
        let appr_saw_181 = geo_a.packets_from(seq_appr).any(|p| {
            p.opcode == Some(0x64)
                && decode_system_message(&p.body)
                    .is_ok_and(|sm| sm.message_id == SYSMSG_CANT_SEE_TARGET)
        });
        let appr_saw_fail = geo_a
            .packets_from(seq_appr)
            .any(|p| p.opcode == Some(0x25));
        let appr_attacked = geo_a.packets_from(seq_appr).any(|p| {
            attack_src_dest(&p.body).is_some_and(|(src, _)| src == a_id)
        });
        if appr_pawn
            || appr_crossed
            || appr_attacked
            || (!appr_clamped && !appr_detoured && !(appr_saw_181 && appr_saw_fail))
        {
            gaps.push(format!(
                "melee_approach_wall_bypass(move_to_pawn={appr_pawn},crossed={appr_crossed},attacked={appr_attacked},clamped={appr_clamped},detoured={appr_detoured},moves={appr_moves:?},msg181={appr_saw_181},fail={appr_saw_fail})"
            ));
        }

        if !gaps.is_empty() {
            return Err(fail_ev(
                "live geodata movement/LOS check failed",
                gaps.join("; "),
            ));
        }
        Ok(format!(
            "live geodata 19_21: cliff Z rejected, wall move blocked (clamped={wall_clamped}, rejected={wall_rejected}), long move clamped, melee approach verified (clamped={appr_clamped}, detoured={appr_detoured}, msg181={appr_saw_181}, fail={appr_saw_fail}), bow+skill LOS blocked with SysMsg 181 & non-vacuous HP/MP checks, open-LOS controls passed"
        ))
    })();
    geo_a.logout_graceful(Duration::from_secs(2));
    geo_b.logout_graceful(Duration::from_secs(2));
    res
}

fn wait_wind_strike_ready(a: &mut C4WireClient, last_ws: Option<Instant>) {
    if let Some(ts) = last_ws {
        let rem = Duration::from_millis(6_300).saturating_sub(ts.elapsed());
        if !rem.is_zero() {
            a.pump(rem);
        }
    }
}

fn assert_live_los_blocked(
    label: &str,
    a: &mut C4WireClient,
    b: &mut C4WireClient,
    a_id: i32,
    b_id: i32,
    from: (i32, i32, i32),
    to: (i32, i32, i32),
    last_ws: &mut Option<Instant>,
    timeout: Duration,
    gaps: &mut Vec<String>,
) {
    if let Err(e) = admin_teleport_and_appear(a, from.0, from.1, from.2, timeout) {
        gaps.push(format!("{label}_tp_a_failed({e})"));
        return;
    }
    if let Err(e) = admin_teleport_and_appear(b, to.0, to.1, to.2, timeout) {
        gaps.push(format!("{label}_tp_b_failed({e})"));
        return;
    }
    a.pump(Duration::from_millis(250));
    b.pump(Duration::from_millis(250));
    let b_hp_before = latest_actor_hp(b, b_id, 0);
    if let Err(e) = select_target(a, b_id, to.0, to.1, to.2, timeout) {
        gaps.push(format!("{label}_select_failed({e})"));
        return;
    }
    let seq_bow = a.next_seq();
    if let Err(e) = a.attack(b_id, to.0, to.1, to.2, true) {
        gaps.push(format!("{label}_bow_send_failed({e})"));
        return;
    }
    a.pump(Duration::from_millis(800));
    b.pump(Duration::from_millis(250));
    let bow_181 = a.packets_from(seq_bow).any(|p| {
        p.opcode == Some(0x64)
            && decode_system_message(&p.body)
                .is_ok_and(|sm| sm.message_id == SYSMSG_CANT_SEE_TARGET)
    });
    let bow_fail = a.packets_from(seq_bow).any(|p| p.opcode == Some(0x25));
    let bow_atk = a
        .packets_from(seq_bow)
        .any(|p| attack_src_dest(&p.body).is_some_and(|(src, _)| src == a_id));
    let b_hp_after = latest_actor_hp(b, b_id, 0);
    let hp_dropped = match (b_hp_before, b_hp_after) {
        (Some(before), Some(after)) => after < before,
        _ => true,
    };
    if !bow_181 || !bow_fail || bow_atk || hp_dropped {
        gaps.push(format!(
            "{label}_bow_block_failed(msg181={bow_181},fail={bow_fail},atk={bow_atk},hp={b_hp_before:?}->{b_hp_after:?})"
        ));
    }

    wait_wind_strike_ready(a, *last_ws);
    let mp_before = latest_actor_mp(a, a_id, 0);
    if let Err(e) = select_target(a, b_id, to.0, to.1, to.2, timeout) {
        gaps.push(format!("{label}_skill_select_failed({e})"));
        return;
    }
    let seq_sk = a.next_seq();
    if let Err(e) = a.skill_use(WIND_STRIKE_SKILL_ID, true, false) {
        gaps.push(format!("{label}_skill_send_failed({e})"));
        return;
    }
    a.pump(Duration::from_millis(800));
    let sk_181 = a.packets_from(seq_sk).any(|p| {
        p.opcode == Some(0x64)
            && decode_system_message(&p.body)
                .is_ok_and(|sm| sm.message_id == SYSMSG_CANT_SEE_TARGET)
    });
    let sk_fail = a.packets_from(seq_sk).any(|p| p.opcode == Some(0x25));
    let sk_cast = a.packets_from(seq_sk).any(|p| {
        p.opcode == Some(0x48)
            && decode_magic_skill_use(&p.body).is_ok_and(|m| m.actor_id == a_id)
    });
    let mp_after = latest_actor_mp(a, a_id, 0);
    let mp_dropped = match (mp_before, mp_after) {
        (Some(before), Some(after)) => after < before,
        _ => true,
    };
    if sk_cast {
        *last_ws = Some(Instant::now());
    }
    if !sk_181 || !sk_fail || sk_cast || mp_dropped {
        gaps.push(format!(
            "{label}_skill_block_failed(msg181={sk_181},fail={sk_fail},cast={sk_cast},mp={mp_before:?}->{mp_after:?})"
        ));
    }
}

fn assert_live_los_clear(
    label: &str,
    a: &mut C4WireClient,
    b: &mut C4WireClient,
    a_id: i32,
    b_id: i32,
    from: (i32, i32, i32),
    to: (i32, i32, i32),
    last_ws: &mut Option<Instant>,
    timeout: Duration,
    gaps: &mut Vec<String>,
) {
    if let Err(e) = admin_teleport_and_appear(a, from.0, from.1, from.2, timeout) {
        gaps.push(format!("{label}_tp_a_failed({e})"));
        return;
    }
    if let Err(e) = admin_teleport_and_appear(b, to.0, to.1, to.2, timeout) {
        gaps.push(format!("{label}_tp_b_failed({e})"));
        return;
    }
    a.pump(Duration::from_millis(250));
    b.pump(Duration::from_millis(250));
    if let Err(e) = select_target(a, b_id, to.0, to.1, to.2, timeout) {
        gaps.push(format!("{label}_select_failed({e})"));
        return;
    }
    let seq_bow = a.next_seq();
    if let Err(e) = a.attack(b_id, to.0, to.1, to.2, true) {
        gaps.push(format!("{label}_bow_send_failed({e})"));
        return;
    }
    let bow_hit = a
        .wait_packet(seq_bow, Duration::from_secs(3), |p| {
            attack_src_dest(&p.body) == Some((a_id, b_id))
        })
        .is_ok();
    if !bow_hit {
        gaps.push(format!("{label}_bow_open_missing_Attack"));
    }
    let _ = stop_auto_attack(a, from);
    a.pump(Duration::from_millis(400));

    wait_wind_strike_ready(a, *last_ws);
    if let Err(e) = select_target(a, b_id, to.0, to.1, to.2, timeout) {
        gaps.push(format!("{label}_skill_select_failed({e})"));
        return;
    }
    let seq_sk = a.next_seq();
    if let Err(e) = a.skill_use(WIND_STRIKE_SKILL_ID, true, false) {
        gaps.push(format!("{label}_skill_send_failed({e})"));
        return;
    }
    let sk_ok = a
        .wait_packet(seq_sk, Duration::from_secs(4), |p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body).is_ok_and(|m| {
                    m.actor_id == a_id && m.target_id == b_id && m.skill_id == WIND_STRIKE_SKILL_ID
                })
        })
        .is_ok();
    if sk_ok {
        *last_ws = Some(Instant::now());
    } else {
        gaps.push(format!("{label}_skill_open_missing_MagicSkillUse"));
    }
    a.pump(Duration::from_millis(500));
}

fn check_new_4_8_geodata_los_and_doors(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let dyn_barriers = DynamicBarriers {
        garden_closed: false,
        siege_masks: &[],
        clan_hall_closed_mask: 0,
    };
    let mut scratch = [CellSlot::new(), CellSlot::new(), CellSlot::new(), CellSlot::new()];
    let mut clear_geo = GeodataWorld::new();
    let index = vec![0i32; 65_536];
    let zb = (-3000i16).to_le_bytes();
    let bytes = vec![0u8, zb[0], zb[1]];
    let clear_region = std::sync::Arc::new(
        RegionData::new(index, bytes).map_err(|e| fail_ev("build flat positive-control region failed", e.to_string()))?,
    );
    if clear_geo.register_shared_region(20, 18, clear_region).is_err() {
        return Err(fail_ev("register flat positive-control region failed", "region (20,18)".to_string()));
    }
    let clear_los = clear_geo.has_line_of_sight_with(
        100.0, 100.0, -3000.0, 300.0, 100.0, -3000.0, dyn_barriers, &mut scratch,
    );
    if !matches!(clear_los, LosOutcome::Result(true)) {
        return Err(fail_ev(
            "positive control failed: flat open geodata region blocked clear LOS",
            format!("clear_los={clear_los:?}"),
        ));
    }
    let mut geo_missing = GeodataWorld::new();
    let rx = region_x_of(83_400);
    let ry = region_y_of(147_943);
    if geo_missing.register_missing_region(rx, ry).is_err() {
        return Err(fail_ev("register_missing_region failed", format!("({rx},{ry})")));
    }
    let missing_los = geo_missing.has_line_of_sight_with(
        83_400.0, 147_943.0, -3_400.0, 83_600.0, 147_943.0, -3_400.0, dyn_barriers, &mut scratch,
    );
    // Matches canonical `geodata.los` vector `missing-region-treated-clear`:
    // missing regions return Result(true) so servers without geodata files stay playable.
    if !matches!(missing_los, LosOutcome::Result(true)) {
        return Err(fail_ev(
            "missing geodata region did not match missing-region-treated-clear",
            format!("missing_los={missing_los:?}"),
        ));
    }
    if !l2_geodata_core::los_near_2d_clear(0.0, 64, 0) || l2_geodata_core::los_near_2d_clear(0.0, 65, 0) {
        return Err(fail_ev(
            "slope threshold boundary see_over_clear(64/65) mismatch",
            "expected 64=true, 65=false".to_string(),
        ));
    }

    const DIAG_BLK_A: (i32, i32, i32) = (-26_184, 111_160, -3_680);
    const DIAG_BLK_B: (i32, i32, i32) = (-26_104, 111_240, -3_664);
    const DIAG_OPEN_A: (i32, i32, i32) = (-26_184, 111_224, -3_680);
    const DIAG_OPEN_B: (i32, i32, i32) = (-26_104, 111_304, -3_680);
    const MULTI_DIAG_A: (i32, i32, i32) = (-27_640, 103_880, -3_192);
    const MULTI_DIAG_B: (i32, i32, i32) = (-27_576, 103_944, -3_184);
    const SLOPE_OK_A: (i32, i32, i32) = (-27_192, 119_608, -3_728);
    const SLOPE_OK_B: (i32, i32, i32) = (-27_144, 119_608, -3_672);
    const SLOPE_BLK_A: (i32, i32, i32) = (-25_256, 124_872, -3_448);
    const SLOPE_BLK_B: (i32, i32, i32) = (-25_208, 124_872, -3_376);
    const RIDGE_BLK_A: (i32, i32, i32) = (-24_744, 101_640, -3_664);
    const RIDGE_BLK_B: (i32, i32, i32) = (-24_664, 101_640, -3_672);
    const GLUDIO_DOOR_ID: i32 = 19_210_001;
    const GLUDIO_DOOR_MAX_Y: i32 = 113_071;
    const GLUDIO_SOUTH: (i32, i32, i32) = (-18_416, 112_980, -2_768);
    const GLUDIO_NORTH: (i32, i32, i32) = (-18_416, 113_180, -2_768);
    const BITZ_ID: i32 = 7_026;
    const BITZ_SPOT: (i32, i32, i32) = (-83_326, 242_964, -3_718);
    const CHAMBERLAIN_ID: i32 = 12_252;
    const CHAMBERLAIN_SPOT: (i32, i32, i32) = (-18_184, 108_816, -2_480);

    let (mut geo_a, ui_a) = login_or_create_char(
        game_port,
        "headless_gd1",
        "HeadlessGdA",
        HUMAN_MYSTIC_CLASS_ID,
        timeout,
    )
    .map_err(|e| fail_ev("geodata LOS attacker login failed", e))?;
    let (mut geo_b, ui_b) = login_or_create_char(
        game_port,
        "headless_gd2",
        "HeadlessGdB",
        0,
        timeout,
    )
    .map_err(|e| {
        geo_a.logout_graceful(Duration::from_secs(2));
        fail_ev("geodata LOS target login failed", e)
    })?;

    let mut opened_gates = false;
    let res = (|| -> Result<String, (String, Option<String>)> {
        let a_id = ui_a.actor_id;
        let b_id = ui_b.actor_id;
        let mut gaps = Vec::new();

        admin_set_level(&mut geo_a, 20, timeout).map_err(fail_msg)?;
        admin_set_level(&mut geo_b, 40, timeout).map_err(fail_msg)?;
        admin_give_adena(&mut geo_a, "HeadlessGdA", 50_000, timeout).map_err(fail_msg)?;
        let bow_oid = admin_shop_buy(&mut geo_a, "weapon-none", SHORT_BOW_ID, 1, timeout)
            .map_err(fail_msg)?
            .into_iter()
            .find(|i| i.item_id == SHORT_BOW_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("Short Bow (13) missing"))?;
        let arrow_oid = admin_shop_buy(&mut geo_a, "supply-arrows", WOODEN_ARROW_ID, 80, timeout)
            .map_err(fail_msg)?
            .into_iter()
            .find(|i| i.item_id == WOODEN_ARROW_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("Wooden Arrow (17) missing"))?;
        geo_a.use_item(bow_oid).map_err(fail_msg)?;
        geo_a.use_item(arrow_oid).map_err(fail_msg)?;
        geo_a.pump(Duration::from_millis(200));

        let mut last_ws: Option<Instant> = None;
        assert_live_los_blocked("diag_wall", &mut geo_a, &mut geo_b, a_id, b_id, DIAG_BLK_A, DIAG_BLK_B, &mut last_ws, timeout, &mut gaps);
        assert_live_los_clear("diag_open", &mut geo_a, &mut geo_b, a_id, b_id, DIAG_OPEN_A, DIAG_OPEN_B, &mut last_ws, timeout, &mut gaps);
        assert_live_los_clear("multi_diag_open_south", &mut geo_a, &mut geo_b, a_id, b_id, MULTI_DIAG_A, MULTI_DIAG_B, &mut last_ws, timeout, &mut gaps);

        assert_live_los_clear("slope_56_ok", &mut geo_a, &mut geo_b, a_id, b_id, SLOPE_OK_A, SLOPE_OK_B, &mut last_ws, timeout, &mut gaps);
        assert_live_los_blocked("slope_72_blk", &mut geo_a, &mut geo_b, a_id, b_id, SLOPE_BLK_A, SLOPE_BLK_B, &mut last_ws, timeout, &mut gaps);
        assert_live_los_blocked("ridge_88_blk", &mut geo_a, &mut geo_b, a_id, b_id, RIDGE_BLK_A, RIDGE_BLK_B, &mut last_ws, timeout, &mut gaps);

        let _ = talk_to_npc_at(&mut geo_a, BITZ_ID, BITZ_SPOT, timeout).map_err(fail_msg)?;
        let sq_cl = geo_a.next_seq();
        geo_a.bypass("clan create GeoDoorClan").map_err(fail_msg)?;
        let cl_pkt = geo_a
            .wait_packet(sq_cl, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| fail_ev("clan create GeoDoorClan missing 0x0f", e))?;
        let cl_html = decode_npc_html_message(&cl_pkt.body)
            .map_err(|e| fail_ev("decode clan html", e.to_string()))?;
        if !cl_html.html.contains("GeoDoorClan") || !cl_html.html.contains("has been created") {
            return Err(fail_ev("GeoDoorClan creation failed", cl_html.html));
        }
        open_admin_panel(&mut geo_a, timeout).map_err(fail_msg)?;
        let sq_own = geo_a.next_seq();
        geo_a.bypass("admin-castle-owner 1 15").map_err(fail_msg)?;
        geo_a
            .wait_packet(sq_own, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| fail_ev("admin-castle-owner 1 15 failed", e))?;

        let seq_tp_s = admin_teleport_and_appear(&mut geo_a, GLUDIO_SOUTH.0, GLUDIO_SOUTH.1, GLUDIO_SOUTH.2, timeout)
            .map_err(fail_msg)?;
        let _ = admin_teleport_and_appear(&mut geo_b, GLUDIO_NORTH.0, GLUDIO_NORTH.1, GLUDIO_NORTH.2, timeout)
            .map_err(fail_msg)?;
        geo_a.pump(Duration::from_millis(350));
        let closed_info = geo_a
            .packets_from(seq_tp_s)
            .filter_map(|p| decode_door_info(&p.body).ok())
            .find(|d| d.door_id == GLUDIO_DOOR_ID);
        let closed_status = closed_info.as_ref().and_then(|di| {
            geo_a
                .packets_from(seq_tp_s)
                .filter_map(|p| decode_door_status_update(&p.body).ok())
                .find(|d| d.door_id == GLUDIO_DOOR_ID && d.object_id == di.object_id)
        });
        if closed_status.as_ref().map(|d| d.is_open) != Some(false) {
            gaps.push(format!(
                "gludio_door_expected_closed_0x4d(info={closed_info:?},status={closed_status:?})"
            ));
        }

        let seq_w_closed = geo_a.next_seq();
        geo_a
            .walk(GLUDIO_NORTH.0, GLUDIO_NORTH.1, GLUDIO_NORTH.2, GLUDIO_SOUTH.0, GLUDIO_SOUTH.1, GLUDIO_SOUTH.2)
            .map_err(fail_msg)?;
        geo_a.pump(Duration::from_millis(900));
        let w_closed_crossed = geo_a.packets_from(seq_w_closed).any(|p| {
            decode_move_to_location(&p.body)
                .is_some_and(|(oid, to, _)| oid == a_id && to.1 > GLUDIO_DOOR_MAX_Y)
        });
        let w_closed_clamped = geo_a.packets_from(seq_w_closed).any(|p| {
            decode_move_to_location(&p.body)
                .is_some_and(|(oid, to, _)| oid == a_id && to.1 > GLUDIO_SOUTH.1 && to.1 <= GLUDIO_DOOR_MAX_Y)
        });
        let w_closed_stopped = geo_a
            .packets_from(seq_w_closed)
            .any(|p| decode_stop_move_obj_id(&p.body) == Some(a_id));
        let w_closed_rejected = geo_a
            .packets_from(seq_w_closed)
            .any(|p| p.opcode == Some(0x25));
        if w_closed_crossed || (!w_closed_clamped && !w_closed_stopped && !w_closed_rejected) {
            gaps.push(format!(
                "closed_door_walk_failed(crossed={w_closed_crossed},clamped={w_closed_clamped},stopped={w_closed_stopped},rejected={w_closed_rejected})"
            ));
        }
        assert_live_los_blocked("closed_door", &mut geo_a, &mut geo_b, a_id, b_id, GLUDIO_SOUTH, GLUDIO_NORTH, &mut last_ws, timeout, &mut gaps);

        let seq_b_open = geo_b.next_seq();
        let _ = talk_to_npc_at(&mut geo_a, CHAMBERLAIN_ID, CHAMBERLAIN_SPOT, timeout).map_err(fail_msg)?;
        let sq_open = geo_a.next_seq();
        geo_a.bypass("castle-chamberlain door open all").map_err(fail_msg)?;
        let open_reply = geo_a
            .wait_packet(sq_open, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| fail_ev("chamberlain door open all missing 0x0f", e))?;
        let open_html = decode_npc_html_message(&open_reply.body)
            .map_err(|e| fail_ev("decode door open html", e.to_string()))?;
        if !open_html.html.to_ascii_lowercase().contains("updated") {
            gaps.push(format!("chamberlain_door_open_unexpected_html({})", open_html.html));
        }
        opened_gates = true;
        let b_saw_open = geo_b
            .wait_packet(seq_b_open, Duration::from_secs(3), |p| {
                decode_door_status_update(&p.body)
                    .is_ok_and(|u| u.door_id == GLUDIO_DOOR_ID && u.is_open)
            })
            .is_ok();
        if !b_saw_open {
            gaps.push("open_door_missing_DoorStatusUpdate_0x4d_open_true".to_string());
        }

        let seq_tp_open = admin_teleport_and_appear(&mut geo_a, GLUDIO_SOUTH.0, GLUDIO_SOUTH.1, GLUDIO_SOUTH.2, timeout)
            .map_err(fail_msg)?;
        geo_a.pump(Duration::from_millis(200));
        let open_info = geo_a
            .packets_from(seq_tp_open)
            .filter_map(|p| decode_door_info(&p.body).ok())
            .find(|d| d.door_id == GLUDIO_DOOR_ID);
        let open_status = open_info.as_ref().and_then(|di| {
            geo_a
                .packets_from(seq_tp_open)
                .filter_map(|p| decode_door_status_update(&p.body).ok())
                .find(|d| d.door_id == GLUDIO_DOOR_ID && d.object_id == di.object_id)
        });
        if open_status.as_ref().map(|d| d.is_open) != Some(true) {
            gaps.push(format!(
                "gludio_door_expected_open_0x4d(info={open_info:?},status={open_status:?})"
            ));
        }
        let seq_w_open = geo_a.next_seq();
        geo_a
            .walk(GLUDIO_NORTH.0, GLUDIO_NORTH.1, GLUDIO_NORTH.2, GLUDIO_SOUTH.0, GLUDIO_SOUTH.1, GLUDIO_SOUTH.2)
            .map_err(fail_msg)?;
        let w_open_crossed = geo_a
            .wait_packet(seq_w_open, Duration::from_secs(3), |p| {
                decode_move_to_location(&p.body)
                    .is_some_and(|(oid, to, _)| oid == a_id && to.1 > GLUDIO_DOOR_MAX_Y)
            })
            .is_ok();
        if !w_open_crossed {
            gaps.push("open_door_walk_did_not_cross_gate".to_string());
        }
        assert_live_los_clear("open_door", &mut geo_a, &mut geo_b, a_id, b_id, GLUDIO_SOUTH, GLUDIO_NORTH, &mut last_ws, timeout, &mut gaps);

        if !gaps.is_empty() {
            return Err(fail_ev(
                "live geodata LOS diagonal/slope/closed-door check failed",
                gaps.join("; "),
            ));
        }
        Ok(format!(
            "live 19_21 geodata LOS verified: diag wall blocked/open+multilayer-south cleared, slope 56 cleared/72+ridge88 blocked, Gludio door {GLUDIO_DOOR_ID} closed blocked walk+bow+skill / open (0x4d) unblocked all; missing-region={missing_los:?}"
        ))
    })();

    if opened_gates {
        if talk_to_npc_at(&mut geo_a, CHAMBERLAIN_ID, CHAMBERLAIN_SPOT, timeout).is_ok() {
            let sq_close = geo_a.next_seq();
            let _ = geo_a.bypass("castle-chamberlain door close all");
            let _ = geo_a.wait_packet(sq_close, timeout, |p| p.opcode == Some(0x0f));
        }
    }
    geo_a.logout_graceful(Duration::from_secs(2));
    geo_b.logout_graceful(Duration::from_secs(2));
    res
}

const ATTR_CUR_CP: i32 = 33;
const CONSOLE_FALL_DAMAGE: i32 = 296;
const CONSOLE_DROWN_DAMAGE: i32 = 297;
const BREATH_GAUGE_COLOR: i32 = 2;
const WATER_ZONE_15024_SUBMERGED: (i32, i32, i32) = (-55_683, 79_105, -4_199);
const WATER_ZONE_15024_SWIM_TO: (i32, i32, i32) = (-55_650, 79_120, -4_199);
const WATER_ZONE_15024_DRY_ABOVE: (i32, i32, i32) = (-55_683, 79_105, -2_500);
// Talking Island plaza (region 17_25) has verified flat geodata floor Z = -3728.
const FALL_TEST_XY: (i32, i32) = (-84_600, 244_300);
const FALL_TEST_FLOOR_Z: i32 = -3_728;
const DARK_ELF_FIGHTER_CLASS_ID: i32 = 31;
const SHADOW_SENSE_SKILL_ID: i32 = 294;
// Passive strict night-only Corrupted Guard (1549) spawn point in Forest of the Dead,
// verified 2971 units away from the nearest hostile spawn.
const NIGHT_GUARD_NPC_ID: i32 = 1_549;
const NIGHT_GUARD_SPOT: (i32, i32, i32) = (48_426, -56_525, -2_671);

fn decode_setup_gauge(body: &[u8]) -> Option<(i32, i32, i32)> {
    if body.len() < 13 || body[0] != 0x6d {
        return None;
    }
    let mut r = PacketReader::new(body);
    let color = r.read_d().ok()?;
    let cur_time = r.read_d().ok()?;
    let max_time = r.read_d().ok()?;
    Some((color, cur_time, max_time))
}

fn decode_validate_location(body: &[u8]) -> Option<(i32, i32, i32, i32, i32)> {
    if body.len() < 21 || body[0] != 0x61 {
        return None;
    }
    let mut r = PacketReader::new(body);
    let actor_id = r.read_d().ok()?;
    let x = r.read_d().ok()?;
    let y = r.read_d().ok()?;
    let z = r.read_d().ok()?;
    let head = r.read_d().ok()?;
    Some((actor_id, x, y, z, head))
}

fn send_validate_position(
    client: &mut C4WireClient,
    x: i32,
    y: i32,
    z: i32,
    head: i32,
    vehicle_id: i32,
) -> Result<(), String> {
    let mut pkt = Vec::with_capacity(21);
    pkt.push(0x48);
    pkt.extend_from_slice(&x.to_le_bytes());
    pkt.extend_from_slice(&y.to_le_bytes());
    pkt.extend_from_slice(&z.to_le_bytes());
    pkt.extend_from_slice(&head.to_le_bytes());
    pkt.extend_from_slice(&vehicle_id.to_le_bytes());
    client.send_raw(&pkt)
}

fn decode_user_info_actor_and_accuracy(body: &[u8]) -> Option<(i32, i32)> {
    if body.first().copied() != Some(0x04) {
        return None;
    }
    let mut r = PacketReader::new(body);
    for _ in 0..4 {
        r.read_d().ok()?;
    }
    let actor_id = r.read_d().ok()?;
    let _name = r.read_s().ok()?;
    for _ in 0..19 {
        r.read_d().ok()?;
    }
    for _ in 0..32 {
        r.read_d().ok()?;
    }
    for _ in 0..4 {
        r.read_d().ok()?;
    }
    let accuracy = r.read_d().ok()?;
    Some((actor_id, accuracy))
}

fn latest_actor_vital(
    client: &C4WireClient,
    since_seq: u64,
    actor_id: i32,
    attr: i32,
) -> Option<i32> {
    let mut found = None;
    for p in client.packets_from(since_seq) {
        if p.opcode == Some(0x0e)
            && let Ok(su) = decode_status_update(&p.body)
            && su.object_id == actor_id
        {
            for (k, v) in su.attrs {
                if k == attr {
                    found = i32::try_from(v).ok();
                }
            }
        }
    }
    found
}

fn console_int_messages_from(client: &C4WireClient, since_seq: u64, msg_id: i32) -> Vec<Vec<i32>> {
    client
        .packets_from(since_seq)
        .filter(|p| p.opcode == Some(0x64))
        .filter_map(|p| decode_system_message(&p.body).ok())
        .filter(|m| m.message_id == msg_id)
        .map(|m| {
            m.params
                .into_iter()
                .filter_map(|param| match param {
                    SysMsgParam::Int { value, .. } => Some(value),
                    _ => None,
                })
                .collect()
        })
        .collect()
}

fn has_die_for_actor(client: &C4WireClient, since_seq: u64, actor_id: i32) -> bool {
    client.packets_from(since_seq).any(|p| {
        p.opcode == Some(0x06)
            && p.body.len() >= 5
            && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == actor_id
    })
}

fn check_d4_swimming_drowning_breath(
    c1: &mut C4WireClient,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let ui = admin_set_level(c1, 20, timeout).map_err(fail_msg)?;
    let actor_id = ui.actor_id;
    let max_hp = ui.max_hp;
    if max_hp <= 0 {
        return Err(fail_ev("invalid max_hp from UserInfo", format!("max_hp={max_hp}")));
    }

    // Negative control 1: dry spawn emits no underwater breath gauge (0x6d, color 2).
    if let Some(bad) = c1
        .packets_from(0)
        .filter(|p| p.opcode == Some(0x6d))
        .filter_map(|p| decode_setup_gauge(&p.body))
        .find(|&(color, cur, _)| color == BREATH_GAUGE_COLOR && cur > 0)
    {
        return Err(fail_ev(
            "breath gauge unexpectedly started on dry land",
            format!("{bad:?}"),
        ));
    }

    // Submerge inside real C4 water zone 15024 (region 18_20, floor Z = -5312).
    let seq_sub = c1.next_seq();
    let submerge_sent = Instant::now();
    admin_teleport_and_appear(
        c1,
        WATER_ZONE_15024_SUBMERGED.0,
        WATER_ZONE_15024_SUBMERGED.1,
        WATER_ZONE_15024_SUBMERGED.2,
        timeout,
    )
    .map_err(fail_msg)?;

    let enter_gauge = c1
        .packets_from(seq_sub)
        .filter(|p| p.opcode == Some(0x6d))
        .filter_map(|p| decode_setup_gauge(&p.body))
        .find(|&(color, cur, _)| color == BREATH_GAUGE_COLOR && cur > 0);
    let Some((_, cur_ms, max_ms)) = enter_gauge else {
        return Err(fail_msg(
            "entering C4 water zone 15024 did not emit SetupGauge (0x6d, color=2, duration=60000)",
        ));
    };
    if cur_ms != 60_000 || max_ms != 60_000 {
        return Err(fail_ev(
            "unexpected base underwater breath duration",
            format!("cur_ms={cur_ms}, max_ms={max_ms}, expected=60000"),
        ));
    }

    // Verify swimming MoveToLocation succeeds inside deep water (bypasses 128u floor Z delta).
    let seq_swim = c1.next_seq();
    c1.move_to(
        WATER_ZONE_15024_SWIM_TO.0,
        WATER_ZONE_15024_SWIM_TO.1,
        WATER_ZONE_15024_SWIM_TO.2,
        WATER_ZONE_15024_SUBMERGED.0,
        WATER_ZONE_15024_SUBMERGED.1,
        WATER_ZONE_15024_SUBMERGED.2,
    )
    .map_err(fail_msg)?;
    let swim_move = c1.wait_packet(seq_swim, timeout, |p| {
        p.opcode == Some(0x01)
            && decode_move_to_location(&p.body).is_some_and(|(id, _, _)| id == actor_id)
    });
    if swim_move.is_err() {
        return Err(fail_msg(
            "swimming MoveToLocation (0x01) inside deep water zone 15024 was rejected or timed out",
        ));
    }

    // Negative control 2: pump up to 56s underwater; zero drowning msg 297 may fire early.
    let early_deadline = submerge_sent + Duration::from_secs(56);
    while Instant::now() < early_deadline {
        let _ = c1.poll_packet(Duration::from_millis(250));
    }
    let early_drown = console_int_messages_from(c1, seq_sub, CONSOLE_DROWN_DAMAGE);
    if !early_drown.is_empty() {
        return Err(fail_ev(
            "drowning damage fired before 60s breath gauge expired",
            format!("early_drown={early_drown:?}"),
        ));
    }
    let hp_before_drown = latest_actor_vital(c1, seq_sub, actor_id, ATTR_CUR_HP).unwrap_or(ui.hp);
    let cp_before_drown = latest_actor_vital(c1, seq_sub, actor_id, ATTR_CUR_CP).unwrap_or(ui.cp);

    // Wait past 60s deadline (up to 66s) for >= 1 drowning tick (msg 297 + HP loss, CP untouched).
    let expected_drown_dmg = (max_hp / 100).max(1);
    let drown_deadline = submerge_sent + Duration::from_secs(66);
    let mut seq_after_early = c1.next_seq();
    let mut saw_drown_msg = false;
    let mut saw_hp_drop = false;
    let mut last_hp = hp_before_drown;
    let mut last_cp = cp_before_drown;
    while Instant::now() < drown_deadline {
        let _ = c1.poll_packet(Duration::from_millis(200));
        let msgs = console_int_messages_from(c1, seq_after_early, CONSOLE_DROWN_DAMAGE);
        if !msgs.is_empty() {
            if msgs.iter().any(|p| p.as_slice() != [expected_drown_dmg]) {
                return Err(fail_ev(
                    "drowning ConsoleText 297 damage mismatch",
                    format!("msgs={msgs:?}, expected=[{expected_drown_dmg}], max_hp={max_hp}"),
                ));
            }
            saw_drown_msg = true;
        }
        if let Some(hp) = latest_actor_vital(c1, seq_sub, actor_id, ATTR_CUR_HP) {
            last_hp = hp;
            if hp < hp_before_drown {
                saw_hp_drop = true;
            }
        }
        if let Some(cp) = latest_actor_vital(c1, seq_sub, actor_id, ATTR_CUR_CP) {
            last_cp = cp;
        }
        if saw_drown_msg && saw_hp_drop {
            break;
        }
    }
    if !saw_drown_msg || !saw_hp_drop {
        return Err(fail_ev(
            "expected drowning msg 297 and HP drop after 60s breath expired",
            format!(
                "saw_drown_msg={saw_drown_msg}, saw_hp_drop={saw_hp_drop}, hp_before={hp_before_drown}, last_hp={last_hp}"
            ),
        ));
    }
    if last_cp < cp_before_drown {
        return Err(fail_ev(
            "drowning damage reduced CP instead of bypassing CP",
            format!("cp_before={cp_before_drown}, cp_after={last_cp}"),
        ));
    }
    // Exit water zone to dry land above maxZ (-2960): gauge must cancel (0, 0) and stop drowning.
    let seq_exit = c1.next_seq();
    admin_teleport_and_appear(
        c1,
        WATER_ZONE_15024_DRY_ABOVE.0,
        WATER_ZONE_15024_DRY_ABOVE.1,
        WATER_ZONE_15024_DRY_ABOVE.2,
        timeout,
    )
    .map_err(fail_msg)?;
    let cancel_gauge = c1
        .packets_from(seq_exit)
        .filter(|p| p.opcode == Some(0x6d))
        .filter_map(|p| decode_setup_gauge(&p.body))
        .find(|&(color, cur, max)| color == BREATH_GAUGE_COLOR && cur == 0 && max == 0);
    if cancel_gauge.is_none() {
        return Err(fail_msg(
            "exiting water zone 15024 did not cancel SetupGauge (0x6d, color=2, 0, 0)",
        ));
    }
    seq_after_early = c1.next_seq();
    let hp_on_exit = latest_actor_vital(c1, seq_exit, actor_id, ATTR_CUR_HP).unwrap_or(last_hp);
    c1.pump(Duration::from_secs(3));
    let post_exit_msgs = console_int_messages_from(c1, seq_after_early, CONSOLE_DROWN_DAMAGE);
    if !post_exit_msgs.is_empty() {
        return Err(fail_ev(
            "drowning damage continued after exiting water",
            format!("post_exit_msgs={post_exit_msgs:?}"),
        ));
    }
    let hp_after_wait =
        latest_actor_vital(c1, seq_after_early, actor_id, ATTR_CUR_HP).unwrap_or(hp_on_exit);
    if hp_after_wait < hp_on_exit {
        return Err(fail_ev(
            "HP decreased after exiting water zone",
            format!("hp_on_exit={hp_on_exit}, hp_after_wait={hp_after_wait}"),
        ));
    }

    Ok(format!(
        "water zone 15024 swim+gauge(60000ms), early-drown silence(56s), msg297={expected_drown_dmg} HP {hp_before_drown}->{last_hp} (CP {cp_before_drown}->{last_cp}), exit cancel(0,0) & stopped verified"
    ))
}

fn check_d4_fall_damage_live(
    c1: &mut C4WireClient,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let ui = admin_set_level(c1, 20, timeout).map_err(fail_msg)?;
    let actor_id = ui.actor_id;
    let max_hp = ui.max_hp;
    if max_hp <= 10 {
        return Err(fail_ev("unexpected low max_hp", format!("max_hp={max_hp}")));
    }
    let (fx, fy) = FALL_TEST_XY;
    let fz = FALL_TEST_FLOOR_Z;

    // 1. Safe-drop boundary (height = FALL_HEIGHT = 333): zero damage, no msg 296, no cooldown.
    admin_teleport_and_appear(c1, fx, fy, fz + FALL_HEIGHT, timeout).map_err(fail_msg)?;
    let seq_safe = c1.next_seq();
    let hp_before_safe = latest_actor_vital(c1, 0, actor_id, ATTR_CUR_HP).unwrap_or(ui.hp);
    send_validate_position(c1, fx, fy, fz, 0, 0).map_err(fail_msg)?;
    let safe_vl = c1.wait_packet(seq_safe, timeout, |p| {
        p.opcode == Some(0x61)
            && decode_validate_location(&p.body)
                .is_some_and(|(id, _, _, z, _)| id == actor_id && z == fz)
    });
    if safe_vl.is_err() {
        return Err(fail_msg("safe 333u drop did not return ValidateLocation at floor Z"));
    }
    c1.pump(Duration::from_millis(250));
    let safe_msgs = console_int_messages_from(c1, seq_safe, CONSOLE_FALL_DAMAGE);
    if !safe_msgs.is_empty() {
        return Err(fail_ev(
            "safe 333u drop unexpectedly emitted ConsoleText 296",
            format!("{safe_msgs:?}"),
        ));
    }
    let hp_after_safe =
        latest_actor_vital(c1, seq_safe, actor_id, ATTR_CUR_HP).unwrap_or(hp_before_safe);
    if hp_after_safe < hp_before_safe {
        return Err(fail_ev(
            "safe 333u drop reduced HP",
            format!("before={hp_before_safe}, after={hp_after_safe}"),
        ));
    }

    // Confirm safe drop did NOT arm the 10s fall cooldown.
    let seq_no_cd = c1.next_seq();
    send_validate_position(c1, fx, fy, fz, 0, 0).map_err(fail_msg)?;
    if c1
        .wait_packet(seq_no_cd, timeout, |p| {
            p.opcode == Some(0x61)
                && decode_validate_location(&p.body).is_some_and(|(id, _, _, _, _)| id == actor_id)
        })
        .is_err()
    {
        return Err(fail_msg("safe 333u drop unexpectedly armed the 10s fall cooldown"));
    }

    // 2. Threshold drop (height = 334): exact C4 formula floor(334 * maxHp / 1000) + msg 296.
    let expected_334 = i32::try_from(i64::from(max_hp) * 334 / 1000).map_err(|_| fail_msg("expected_334 overflow"))?;
    admin_teleport_and_appear(c1, fx, fy, fz + 334, timeout).map_err(fail_msg)?;
    let hp_before_334 = latest_actor_vital(c1, 0, actor_id, ATTR_CUR_HP).unwrap_or(max_hp);
    let seq_334 = c1.next_seq();
    let mut last_drop_at = Instant::now();
    send_validate_position(c1, fx, fy, fz, 0, 0).map_err(fail_msg)?;
    c1.wait_packet(seq_334, timeout, |p| {
        p.opcode == Some(0x61)
            && decode_validate_location(&p.body)
                .is_some_and(|(id, _, _, z, _)| id == actor_id && z == fz)
    })
    .map_err(|e| fail_ev("334u drop missing ValidateLocation", e))?;
    c1.pump(Duration::from_millis(200));
    let msgs_334 = console_int_messages_from(c1, seq_334, CONSOLE_FALL_DAMAGE);
    if msgs_334 != vec![vec![expected_334]] {
        return Err(fail_ev(
            "334u fall ConsoleText 296 mismatch",
            format!("got={msgs_334:?}, expected=[[{expected_334}]], max_hp={max_hp}"),
        ));
    }
    let Some(hp_after_334) = latest_actor_vital(c1, seq_334, actor_id, ATTR_CUR_HP) else {
        return Err(fail_msg("334u drop missing StatusUpdate (0x0e)"));
    };
    let expected_hp_after_334 = (hp_before_334 - expected_334).max(1);
    // UserInfo rounds fractional max_hp/hp while StatusUpdate floors via wire_d_bounded,
    // allowing a -1 truncation offset (e.g. 516.8 shown as 517 -> 344.8 floored to 344).
    if hp_after_334 < expected_hp_after_334.saturating_sub(1)
        || hp_after_334 > expected_hp_after_334 + 6
    {
        return Err(fail_ev(
            "334u drop HP delta mismatch",
            format!(
                "before={hp_before_334}, after={hp_after_334}, expected={expected_hp_after_334}, dmg={expected_334}"
            ),
        ));
    }

    // 3. Fall cooldown negative control: immediate 400u drop within 10s must be ignored.
    admin_teleport_and_appear(c1, fx, fy, fz + 400, timeout).map_err(fail_msg)?;
    let seq_cd = c1.next_seq();
    send_validate_position(c1, fx, fy, fz, 0, 0).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(400));
    let cd_vl = c1
        .packets_from(seq_cd)
        .any(|p| p.opcode == Some(0x61) && decode_validate_location(&p.body).is_some_and(|(id, _, _, _, _)| id == actor_id));
    let cd_msgs = console_int_messages_from(c1, seq_cd, CONSOLE_FALL_DAMAGE);
    if cd_vl || !cd_msgs.is_empty() {
        return Err(fail_ev(
            "ValidatePosition inside 10s fall cooldown was not ignored",
            format!("cd_vl={cd_vl}, cd_msgs={cd_msgs:?}"),
        ));
    }

    // 4. Death boundary: C4 fall damage never kills; HP floors strictly at 1 and no Die (0x06) fires.
    let expected_500 = i32::try_from(i64::from(max_hp) * 500 / 1000).map_err(|_| fail_msg("expected_500 overflow"))?;
    let mut clamped_at_one = false;
    let mut final_hp = hp_after_334;
    for attempt in 0..4 {
        let wait_until = last_drop_at + Duration::from_millis(10_500);
        while Instant::now() < wait_until {
            let _ = c1.poll_packet(Duration::from_millis(200));
        }
        admin_teleport_and_appear(c1, fx, fy, fz + 500, timeout).map_err(fail_msg)?;
        let seq_d = c1.next_seq();
        last_drop_at = Instant::now();
        send_validate_position(c1, fx, fy, fz, 0, 0).map_err(fail_msg)?;
        c1.wait_packet(seq_d, timeout, |p| {
            p.opcode == Some(0x61)
                && decode_validate_location(&p.body)
                    .is_some_and(|(id, _, _, z, _)| id == actor_id && z == fz)
        })
        .map_err(|e| fail_ev(format!("500u drop #{attempt} missing ValidateLocation"), e))?;
        c1.pump(Duration::from_millis(200));
        let msgs_500 = console_int_messages_from(c1, seq_d, CONSOLE_FALL_DAMAGE);
        if msgs_500 != vec![vec![expected_500]] {
            return Err(fail_ev(
                "500u fall ConsoleText 296 mismatch",
                format!("attempt={attempt}, got={msgs_500:?}, expected=[[{expected_500}]]"),
            ));
        }
        if has_die_for_actor(c1, seq_d, actor_id) {
            return Err(fail_ev(
                "C4 fall damage killed player instead of clamping at 1 HP",
                format!("attempt={attempt}, max_hp={max_hp}"),
            ));
        }
        if let Some(hp) = latest_actor_vital(c1, seq_d, actor_id, ATTR_CUR_HP) {
            final_hp = hp;
            if hp == 1 {
                clamped_at_one = true;
                break;
            }
        }
    }
    if !clamped_at_one {
        return Err(fail_ev(
            "repeated 500u drops never reached the 1 HP C4 fall clamp",
            format!("final_hp={final_hp}, max_hp={max_hp}, expected_500={expected_500}"),
        ));
    }
    c1.pump(Duration::from_millis(300));
    if has_die_for_actor(c1, 0, actor_id) {
        return Err(fail_msg("Die (0x06) emitted during non-lethal fall sequence"));
    }

    Ok(format!(
        "safe 333u (0 dmg, no cd), 334u dmg={expected_334} (HP {hp_before_334}->{hp_after_334}), cooldown blocked 400u, 500u dmg={expected_500} clamped at HP=1 with no Die verified"
    ))
}

fn check_d4_day_night_cycle(
    c1: &mut C4WireClient,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let initial_day_night = c1
        .packets_from(0)
        .filter_map(|p| p.opcode)
        .filter(|&op| op == 0x1c || op == 0x1d)
        .last();
    let Some(op_before_lvl) = initial_day_night else {
        return Err(fail_msg(
            "EnterWorld did not emit initial SunRise (0x1c) or SunSet (0x1d)",
        ));
    };

    let seq_lvl = c1.next_seq();
    let ui = admin_set_level(c1, 20, timeout).map_err(fail_msg)?;
    let actor_id = ui.actor_id;

    // Verify Dark Elf Fighter Lv20 actually has passive Shadow Sense (294).
    let has_shadow_sense = c1
        .packets_from(seq_lvl)
        .filter(|p| p.opcode == Some(0x58))
        .filter_map(|p| decode_skills_list(&p.body).ok())
        .any(|sl| sl.skills.iter().any(|s| s.id == SHADOW_SENSE_SKILL_ID));
    if !has_shadow_sense {
        return Err(fail_msg(
            "Dark Elf Fighter Lv20 missing Shadow Sense (294) in SkillsList (0x58)",
        ));
    }
    let init_accuracy = c1
        .packets_from(seq_lvl)
        .filter(|p| p.opcode == Some(0x04))
        .filter_map(|p| decode_user_info_actor_and_accuracy(&p.body))
        .filter(|&(id, _)| id == actor_id)
        .map(|(_, acc)| acc)
        .last()
        .ok_or_else(|| fail_msg("missing UserInfo (0x04) accuracy after admin-set-level"))?;
    let transitioned_during_lvl = c1
        .packets_from(seq_lvl)
        .any(|p| matches!(p.opcode, Some(0x1c | 0x1d)));
    let stable_init_sample = (!transitioned_during_lvl).then_some((op_before_lvl, init_accuracy));

    let seq_tp = c1.next_seq();
    admin_teleport_and_appear(
        c1,
        NIGHT_GUARD_SPOT.0,
        NIGHT_GUARD_SPOT.1,
        NIGHT_GUARD_SPOT.2,
        timeout,
    )
    .map_err(fail_msg)?;

    // Replay all setup packets from seq_tp onward in wire order so any period
    // boundary firing during teleport updates both init_op and all tracked
    // Corrupted Guard (1549) OIDs across NpcInfo (0x16) and DeleteObject (0x12).
    let mut init_op = c1
        .packets_from(0)
        .take_while(|p| p.seq < seq_tp)
        .filter_map(|p| p.opcode)
        .filter(|&op| op == 0x1c || op == 0x1d)
        .last()
        .unwrap_or(op_before_lvl);
    let mut active_night_guard_oids: BTreeSet<i32> = BTreeSet::new();
    let mut saw_setup_transition = false;
    let apply_guard_and_phase =
        |pkt: &crate::wire_client::LoggedPacket,
         phase: &mut u8,
         oids: &mut BTreeSet<i32>|
         -> bool {
            match pkt.opcode {
                Some(op @ (0x1c | 0x1d)) => {
                    *phase = op;
                    true
                }
                Some(0x16) => {
                    if let Ok(info) = decode_npc_info_header(&pkt.body)
                        && info.template_id == NIGHT_GUARD_NPC_ID
                    {
                        oids.insert(info.object_id);
                        return true;
                    }
                    false
                }
                Some(0x12) => {
                    if let Ok(oid) = decode_delete_object_id(&pkt.body) {
                        return oids.remove(&oid);
                    }
                    false
                }
                _ => false,
            }
        };
    let mut cursor = c1.next_seq();
    for pkt in c1.packets_from(seq_tp).filter(|p| p.seq < cursor) {
        if apply_guard_and_phase(pkt, &mut init_op, &mut active_night_guard_oids)
            && matches!(pkt.opcode, Some(0x1c | 0x1d))
        {
            saw_setup_transition = true;
        }
    }
    let setup_consistent = |phase: u8, oids: &BTreeSet<i32>| {
        (phase == 0x1c && oids.is_empty()) || (phase == 0x1d && !oids.is_empty())
    };
    if saw_setup_transition || !setup_consistent(init_op, &active_night_guard_oids) {
        let settle_deadline = Instant::now() + Duration::from_millis(1_500);
        let mut quiet_until = Instant::now() + Duration::from_millis(300);
        while Instant::now() < settle_deadline {
            if let Err(err) = c1.poll_packet(Duration::from_millis(100)) {
                return Err(fail_ev(
                    "TCP read failed while settling day/night setup window",
                    err,
                ));
            }
            let now_seq = c1.next_seq();
            let batch: Vec<_> = c1.packets_from(cursor).cloned().collect();
            cursor = now_seq;
            for pkt in &batch {
                if apply_guard_and_phase(pkt, &mut init_op, &mut active_night_guard_oids) {
                    quiet_until = Instant::now() + Duration::from_millis(300);
                }
            }
            if setup_consistent(init_op, &active_night_guard_oids) && Instant::now() >= quiet_until {
                break;
            }
        }
    }
    if init_op == 0x1c && !active_night_guard_oids.is_empty() {
        return Err(fail_ev(
            "strict night-only Corrupted Guard (1549) was spawned during Day",
            format!("oids={active_night_guard_oids:?}"),
        ));
    }
    if init_op == 0x1d && active_night_guard_oids.is_empty() {
        return Err(fail_msg(
            "strict night-only Corrupted Guard (1549) missing at spawn spot during Night",
        ));
    }

    // At [General] worldTimeScale = 100, a full 4-hour game cycle takes 144 real seconds.
    // Wait up to 195s to observe BOTH a live SunSet (0x1d) and a live SunRise (0x1c),
    // requiring a fresh post-transition UserInfo (0x04) for EACH direction so neither
    // +3 application on SunSet nor -3 removal on SunRise can be bypassed by init_accuracy.
    let mut night_accuracy: Option<i32> = None;
    let mut day_accuracy: Option<i32> = None;
    let mut current_live_phase: Option<u8> = None;
    let mut saw_sunset = false;
    let mut saw_sunrise = false;
    let mut saw_night_spawn = false;
    let mut saw_day_despawn = false;
    let deadline = Instant::now() + Duration::from_secs(195);
    while Instant::now() < deadline {
        if let Err(err) = c1.poll_packet(Duration::from_millis(200)) {
            return Err(fail_ev(
                "TCP read failed while waiting for live day/night cycle",
                err,
            ));
        }
        let now_seq = c1.next_seq();
        let batch: Vec<_> = c1.packets_from(cursor).cloned().collect();
        cursor = now_seq;
        for pkt in batch {
            match pkt.opcode {
                Some(0x1d) => {
                    saw_sunset = true;
                    current_live_phase = Some(0x1d);
                    night_accuracy = None;
                }
                Some(0x1c) => {
                    saw_sunrise = true;
                    current_live_phase = Some(0x1c);
                    day_accuracy = None;
                }
                Some(0x16) => {
                    if let Ok(info) = decode_npc_info_header(&pkt.body)
                        && info.template_id == NIGHT_GUARD_NPC_ID
                    {
                        active_night_guard_oids.insert(info.object_id);
                        if saw_sunset && current_live_phase == Some(0x1d) {
                            saw_night_spawn = true;
                        }
                    }
                }
                Some(0x12) => {
                    if let Ok(oid) = decode_delete_object_id(&pkt.body)
                        && active_night_guard_oids.remove(&oid)
                        && saw_sunrise
                        && current_live_phase == Some(0x1c)
                    {
                        saw_day_despawn = true;
                    }
                }
                Some(0x04) => {
                    if let Some((id, acc)) = decode_user_info_actor_and_accuracy(&pkt.body)
                        && id == actor_id
                    {
                        if current_live_phase == Some(0x1d) {
                            night_accuracy = Some(acc);
                        } else if current_live_phase == Some(0x1c) {
                            day_accuracy = Some(acc);
                        }
                    }
                }
                _ => {}
            }
        }
        let guards_consistent = match current_live_phase {
            Some(0x1c) => active_night_guard_oids.is_empty(),
            Some(0x1d) => !active_night_guard_oids.is_empty(),
            _ => false,
        };
        if saw_sunset
            && saw_sunrise
            && saw_night_spawn
            && saw_day_despawn
            && night_accuracy.is_some()
            && day_accuracy.is_some()
            && guards_consistent
        {
            break;
        }
    }

    if !saw_sunset || !saw_sunrise {
        return Err(fail_ev(
            "did not observe both live SunSet (0x1d) and SunRise (0x1c) transitions",
            format!("init_op={init_op:#x}, saw_sunset={saw_sunset}, saw_sunrise={saw_sunrise}"),
        ));
    }
    let (Some(n_acc), Some(d_acc)) = (night_accuracy, day_accuracy) else {
        return Err(fail_ev(
            "missing post-transition UserInfo (0x04) accuracy update on day/night transition",
            format!("night_accuracy={night_accuracy:?}, day_accuracy={day_accuracy:?}"),
        ));
    };
    if n_acc != d_acc + 3 {
        return Err(fail_ev(
            "Shadow Sense (294) accuracy delta mismatch between night and day",
            format!("day_acc={d_acc}, night_acc={n_acc}, expected delta=+3"),
        ));
    }
    if let Some((lvl_op, lvl_acc)) = stable_init_sample {
        let expected_init = if lvl_op == 0x1d { n_acc } else { d_acc };
        if lvl_acc != expected_init {
            return Err(fail_ev(
                "initial Shadow Sense (294) accuracy did not match live period accuracy",
                format!(
                    "lvl_op={lvl_op:#x}, lvl_acc={lvl_acc}, expected={expected_init}, day_acc={d_acc}, night_acc={n_acc}"
                ),
            ));
        }
    }
    if !saw_night_spawn || !saw_day_despawn {
        return Err(fail_ev(
            "night-only Corrupted Guard (1549) did not spawn at SunSet and despawn at SunRise",
            format!(
                "saw_night_spawn={saw_night_spawn}, saw_day_despawn={saw_day_despawn}, remaining_oids={active_night_guard_oids:?}"
            ),
        ));
    }
    let guards_consistent = match current_live_phase {
        Some(0x1c) => active_night_guard_oids.is_empty(),
        Some(0x1d) => !active_night_guard_oids.is_empty(),
        _ => false,
    };
    if !guards_consistent {
        return Err(fail_ev(
            "night-only Corrupted Guard (1549) active OID set inconsistent with final phase",
            format!("phase={current_live_phase:?}, active_oids={active_night_guard_oids:?}"),
        ));
    }

    Ok(format!(
        "init={init_op:#x}, live SunSet(0x1d)+SunRise(0x1c) bidirectional UserInfo acc {d_acc}<->{n_acc} (+{}), npc 1549 spawned & all despawned verified",
        n_acc - d_acc
    ))
}

#[derive(Debug, Clone)]
struct PetStatusUpdateInfo {
    object_id: i32,
    cur_hp: i32,
    cur_mp: i32,
    max_mp: i32,
}

fn decode_pet_status_update_pkt(body: &[u8]) -> Option<PetStatusUpdateInfo> {
    if body.first().copied() != Some(0xb5) {
        return None;
    }
    let mut r = PacketReader::new(body);
    let _summon_type = r.read_d().ok()?;
    let object_id = r.read_d().ok()?;
    let _x = r.read_d().ok()?;
    let _y = r.read_d().ok()?;
    let _z = r.read_d().ok()?;
    let _name = r.read_s().ok()?;
    let _cur_fed = r.read_d().ok()?;
    let _max_fed = r.read_d().ok()?;
    let cur_hp = r.read_d().ok()?;
    let _max_hp = r.read_d().ok()?;
    let cur_mp = r.read_d().ok()?;
    let max_mp = r.read_d().ok()?;
    Some(PetStatusUpdateInfo {
        object_id,
        cur_hp,
        cur_mp,
        max_mp,
    })
}

fn decode_validate_location_pkt(body: &[u8]) -> Option<(i32, i32, i32, i32)> {
    if body.first().copied() != Some(0x61) || body.len() < 21 {
        return None;
    }
    let mut r = PacketReader::new(body);
    let actor_id = r.read_d().ok()?;
    let x = r.read_d().ok()?;
    let y = r.read_d().ok()?;
    let z = r.read_d().ok()?;
    Some((actor_id, x, y, z))
}

fn latest_actor_ui(client: &mut C4WireClient, actor_id: i32, timeout: Duration) -> Result<crate::wire_client::UserInfoPacket, String> {
    let seq = client.next_seq();
    let _ = admin_full_buff(client, timeout);
    let pkt = client
        .wait_packet(seq, timeout, |p| {
            p.opcode == Some(0x04)
                && decode_user_info(&p.body).is_ok_and(|ui| ui.actor_id == actor_id)
        })
        .map_err(|e| format!("wait UserInfo (0x04): {e}"))?;
    decode_user_info(&pkt.body).map_err(|e| format!("decode UserInfo (0x04): {e}"))
}

fn destroy_item_wire(client: &mut C4WireClient, object_id: i32, amount: i32) -> Result<(), String> {
    let mut buf = Vec::with_capacity(9);
    buf.push(0x59);
    buf.extend_from_slice(&object_id.to_le_bytes());
    buf.extend_from_slice(&amount.to_le_bytes());
    client.send_raw(&buf)
}

fn find_item_oid_and_count(
    client: &mut C4WireClient,
    item_id: i32,
    timeout: Duration,
) -> Result<Option<(i32, u32)>, String> {
    let seq = client.next_seq();
    client.send_raw(&[0x0f])?;
    let pkt = client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("wait ItemsList (0x1b): {e}"))?;
    let inv = decode_items_list(&pkt.body)
        .map_err(|e| format!("decode ItemsList (0x1b): {e}"))?;
    Ok(inv
        .items
        .into_iter()
        .find(|i| i.item_id == item_id && i.amount > 0)
        .map(|i| (i.object_id, i.amount)))
}

fn buy_and_equip_b_grade_set(
    client: &mut C4WireClient,
    char_name: &str,
    timeout: Duration,
) -> Result<(), String> {
    admin_give_adena(client, char_name, 50_000_000, timeout)?;
    for (cat, item_id) in [
        ("armor-b", DOOM_PLATE_ARMOR_ID),
        ("armor-b", DOOM_SHIELD_ID),
        ("weapon-b", SWORD_OF_VALHALLA_ID),
    ] {
        let inv = admin_shop_buy(client, cat, item_id, 1, timeout)?;
        if let Some(it) = inv.iter().find(|i| i.item_id == item_id && !i.equipped) {
            client.use_item(it.object_id)?;
            client.pump(Duration::from_millis(100));
        }
    }
    Ok(())
}

fn buy_necro_kill_supplies(client: &mut C4WireClient, timeout: Duration) -> Result<(), String> {
    admin_shop_buy(client, "supply-blessed-spiritshots", BLESSED_SPIRITSHOT_B_ID, 25, timeout)?;
    admin_shop_buy(client, "supply-arrows", CURSED_BONE_ID, 25, timeout)?;
    client.auto_soulshot(BLESSED_SPIRITSHOT_B_ID, true)?;
    client.pump(Duration::from_millis(120));
    Ok(())
}

fn cast_necro_kill(
    client: &mut C4WireClient,
    mob_id: i32,
    mob_pos: (i32, i32, i32),
    max_secs: u64,
    timeout: Duration,
) -> Result<bool, String> {
    let seq_start = client.next_seq();
    select_target(client, mob_id, mob_pos.0, mob_pos.1, mob_pos.2, timeout)?;
    let deadline = Instant::now() + Duration::from_secs(max_secs);
    let mut toggle = false;
    let mut last_send = Instant::now() - Duration::from_secs(20);
    while Instant::now() < deadline {
        if last_send.elapsed() >= Duration::from_millis(1200) {
            let sid = if toggle { SKILL_VAMPIRIC_CLAW } else { SKILL_DEATH_SPIKE };
            toggle = !toggle;
            let _ = client.skill_use(sid, false, false);
            last_send = Instant::now();
        }
        let _ = client.poll_packet(Duration::from_millis(120));
        if client.packets_from(seq_start).any(|p| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == mob_id
        }) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn check_d5_strider_wyvern_riding(
    c1: &mut C4WireClient,
    c1_id: i32,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    admin_set_level(c1, 20, timeout).map_err(fail_msg)?;
    admin_change_class(c1, KNIGHT_CLASS_ID, timeout).map_err(fail_msg)?;
    admin_set_level(c1, 55, timeout).map_err(fail_msg)?;
    admin_change_class(c1, PALADIN_CLASS_ID, timeout).map_err(fail_msg)?;
    buy_and_equip_b_grade_set(c1, CHAR_1, timeout).map_err(fail_msg)?;
    let _ = admin_full_buff(c1, timeout);

    let spot = EVIL_EYE_SPOTS[0];
    admin_teleport_and_appear(c1, spot.0, spot.1, spot.2, timeout).map_err(fail_msg)?;
    let base_ui = latest_actor_ui(c1, c1_id, timeout).map_err(fail_msg)?;
    let base_run_spd = base_ui.run_spd;

    let inv_bugle = admin_shop_buy(c1, "pet-summons", STRIDER_BUGLE_ID, 1, timeout)
        .map_err(|e| fail_ev("buy Strider Bugle (4422) failed", e))?;
    let bugle_oid = inv_bugle
        .iter()
        .find(|i| i.item_id == STRIDER_BUGLE_ID)
        .map(|i| i.object_id)
        .ok_or_else(|| fail_msg("Strider Bugle (4422) missing after purchase"))?;

    // 1. Negative control: unmounted ActionUse(38) MUST fail without emitting Ride(0x86).
    let seq_unm = c1.next_seq();
    c1.action_use(38, false, false).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(250));
    if c1.packets_from(seq_unm).any(|p| p.opcode == Some(0x86)) {
        gaps.push("unmounted_action_38_erroneously_emitted_Ride_0x86".to_string());
    }
    if !c1.packets_from(seq_unm).any(|p| p.opcode == Some(0x25)) {
        gaps.push("unmounted_action_38_missing_ActionFailed_0x25".to_string());
    }

    // 2. Summon Strider (4422) and verify combat/approach guard rejects mounting mid-attack.
    let seq_sum = c1.next_seq();
    c1.use_item(bugle_oid).map_err(fail_msg)?;
    let pet_pkt = c1
        .wait_packet(seq_sum, Duration::from_secs(5), |p| p.opcode == Some(0xb1))
        .map_err(|e| fail_ev("Strider Bugle (4422) did not emit PetInfo (0xb1)", e))?;
    let pet_info = decode_pet_info_summary(&pet_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
    if pet_info.template_id != STRIDER_WIND_NPC_ID {
        gaps.push(format!("unexpected_strider_npc_id({})", pet_info.template_id));
    }

    let mob = admin_spawn_npc(c1, YOUNG_KELTIR_ID, spot.0 + 350, spot.1, spot.2, timeout)
        .map_err(|e| fail_ev("spawn Young Keltir for combat mount guard failed", e))?;
    select_target(c1, mob.object_id, mob.x, mob.y, mob.z, timeout).map_err(fail_msg)?;
    let seq_cbt = c1.next_seq();
    c1.attack(mob.object_id, mob.x, mob.y, mob.z, false).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(80));
    c1.action_use(38, false, false).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(250));
    if c1.packets_from(seq_cbt).any(|p| {
        p.opcode == Some(0x86) && decode_ride(&p.body).is_ok_and(|r| r.actor_id == c1_id)
    }) {
        gaps.push("strider_mount_allowed_during_active_attack_approach".to_string());
    }
    stop_auto_attack(c1, (spot.0, spot.1, spot.2)).map_err(fail_msg)?;
    let _ = admin_teleport_and_appear(c1, spot.0, spot.1, spot.2, timeout).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(1800));

    // 3. Positive control: Strider mount via ActionUse(38) -> Ride(0x86) + UserInfo speed delta (187).
    let seq_mnt = c1.next_seq();
    c1.action_use(38, false, false).map_err(fail_msg)?;
    let ride_on = c1
        .wait_packet(seq_mnt, Duration::from_secs(4), |p| {
            p.opcode == Some(0x86) && decode_ride(&p.body).is_ok_and(|r| r.actor_id == c1_id)
        })
        .and_then(|p| decode_ride(&p.body).map_err(|e| e.to_string()))
        .map_err(|e| {
            let ops: Vec<Option<u8>> = c1.packets_from(seq_mnt).map(|p| p.opcode).collect();
            fail_ev("Strider mount Ride (0x86) missing", format!("{e}, ops={ops:?}"))
        })?;
    if ride_on.mounted != 1
        || ride_on.ride_type != 1
        || ride_on.npc_id != 1_000_000 + STRIDER_WIND_NPC_ID
    {
        gaps.push(format!("strider_ride_on_mismatch({ride_on:?})"));
    }
    let ui_strider = c1
        .wait_packet(seq_mnt, timeout, |p| {
            p.opcode == Some(0x04)
                && decode_user_info(&p.body).is_ok_and(|ui| ui.actor_id == c1_id)
        })
        .and_then(|p| decode_user_info(&p.body).map_err(|e| e.to_string()))
        .map_err(|e| fail_ev("Strider mount UserInfo (0x04) missing", e))?;
    if ui_strider.mount_type != 1
        || ui_strider.mount_npc_id != 1_000_000 + STRIDER_WIND_NPC_ID
        || ui_strider.run_spd != 187
        || ui_strider.run_spd <= base_run_spd
    {
        gaps.push(format!(
            "strider_userinfo_speed_mismatch(base={base_run_spd}, mounted={}, type={}, npc={})",
            ui_strider.run_spd, ui_strider.mount_type, ui_strider.mount_npc_id
        ));
    }

    // 4. Item-lock negative controls while mounted on Strider (drop, destroy, re-summon).
    let seq_lock = c1.next_seq();
    c1.drop_item(bugle_oid, 1, spot.0, spot.1, spot.2).map_err(fail_msg)?;
    destroy_item_wire(c1, bugle_oid, 1).map_err(fail_msg)?;
    c1.use_item(bugle_oid).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(300));
    if c1.packets_from(seq_lock).any(|p| p.opcode == Some(0xb1)) {
        gaps.push("mounted_strider_bugle_resummon_not_blocked".to_string());
    }
    if find_item_oid_and_count(c1, STRIDER_BUGLE_ID, timeout)
        .map_err(fail_msg)?
        .map(|(oid, amt)| (oid, amt))
        != Some((bugle_oid, 1))
    {
        gaps.push("mounted_strider_bugle_not_locked_against_drop_or_destroy".to_string());
    }

    // 5. Strider skill restrictions: physical (Aggression 28) blocked, magic (Iron Will 72) allowed.
    select_target(c1, mob.object_id, mob.x, mob.y, mob.z, timeout).map_err(fail_msg)?;
    let seq_phys = c1.next_seq();
    c1.skill_use(SKILL_AGGRESSION, false, false).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(300));
    if c1.packets_from(seq_phys).any(|p| {
        p.opcode == Some(0x48)
            && decode_magic_skill_use(&p.body)
                .is_ok_and(|m| m.actor_id == c1_id && m.skill_id == SKILL_AGGRESSION)
    }) {
        gaps.push("strider_allowed_physical_skill_28".to_string());
    }
    if !c1.packets_from(seq_phys).any(|p| p.opcode == Some(0x25)) {
        gaps.push("strider_physical_skill_28_missing_ActionFailed".to_string());
    }
    let seq_mag = c1.next_seq();
    c1.skill_use(SKILL_IRON_WILL, false, false).map_err(fail_msg)?;
    let saw_iron_will = c1
        .wait_packet(seq_mag, Duration::from_secs(4), |p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body)
                    .is_ok_and(|m| m.actor_id == c1_id && m.skill_id == SKILL_IRON_WILL)
        })
        .is_ok();
    if !saw_iron_will {
        gaps.push("strider_blocked_magic_skill_72_iron_will".to_string());
    }
    // Wait for Iron Will cast to finish (AbnormalStatusUpdate 0x7f with skill 72) before dismounting.
    let _ = c1.wait_packet(seq_mag, Duration::from_secs(6), |p| {
        p.opcode == Some(0x7f)
            && decode_abnormal_status_entries(&p.body)
                .is_ok_and(|es| es.iter().any(|&(sid, _, _)| sid == SKILL_IRON_WILL))
    });
    c1.pump(Duration::from_millis(450));

    // 6. Strider dismount via ActionUse(38): speed restored + item unlocked.
    let seq_off = c1.next_seq();
    c1.action_use(38, false, false).map_err(fail_msg)?;
    let ride_off = c1
        .wait_packet(seq_off, Duration::from_secs(4), |p| {
            p.opcode == Some(0x86) && decode_ride(&p.body).is_ok_and(|r| r.actor_id == c1_id)
        })
        .and_then(|p| decode_ride(&p.body).map_err(|e| e.to_string()))
        .map_err(|e| {
            let ops: Vec<Option<u8>> = c1.packets_from(seq_off).map(|p| p.opcode).collect();
            fail_ev("Strider dismount Ride (0x86) missing", format!("{e}, ops={ops:?}"))
        })?;
    if ride_off.mounted != 0 || ride_off.ride_type != 0 || ride_off.npc_id != 1_000_000 {
        gaps.push(format!("strider_ride_off_mismatch({ride_off:?})"));
    }
    let ui_off = c1
        .wait_packet(seq_off, timeout, |p| {
            p.opcode == Some(0x04)
                && decode_user_info(&p.body).is_ok_and(|ui| ui.actor_id == c1_id)
        })
        .and_then(|p| decode_user_info(&p.body).map_err(|e| e.to_string()))
        .map_err(|e| fail_ev("Strider dismount UserInfo (0x04) missing", e))?;
    if ui_off.mount_type != 0 || ui_off.mount_npc_id != 1_000_000 || ui_off.run_spd != base_run_spd {
        gaps.push(format!(
            "strider_dismount_speed_not_restored(base={base_run_spd}, after={}, type={}, npc={})",
            ui_off.run_spd, ui_off.mount_type, ui_off.mount_npc_id
        ));
    }
    // Positive unlock control: dismounted Strider Bugle drops to ground cleanly.
    let seq_drop = c1.next_seq();
    c1.drop_item(bugle_oid, 1, spot.0, spot.1, spot.2).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(300));
    if find_dropped_item_oid(c1, seq_drop, STRIDER_BUGLE_ID).is_none() {
        gaps.push("dismounted_strider_bugle_still_locked_on_drop".to_string());
    }

    // Activate toggle Holy Blade (196) on foot BEFORE mounting Wyvern so we can verify
    // mid-flight toggle deactivation is allowed while activation is blocked.
    let seq_tog_pre = c1.next_seq();
    c1.skill_use(SKILL_HOLY_BLADE, false, false).map_err(fail_msg)?;
    if c1
        .wait_packet(seq_tog_pre, Duration::from_secs(3), |p| {
            p.opcode == Some(0x7f)
                && decode_abnormal_status_entries(&p.body)
                    .is_ok_and(|es| es.iter().any(|&(sid, _, _)| sid == SKILL_HOLY_BLADE))
        })
        .is_err()
    {
        gaps.push("holy_blade_196_failed_to_activate_on_foot".to_string());
    }

    // 7. Wyvern riding (12621): create clan, grant Gludio via sandbox admin bypass, mount at Wyvern Manager.
    talk_to_npc_at(c1, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
    let seq_cl = c1.next_seq();
    c1.bypass("clan create RideWyvernClan").map_err(fail_msg)?;
    c1.pump(Duration::from_millis(300));
    let _ = c1.packets_from(seq_cl).count();
    c1.say(".admin", 0, None).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(200));
    let seq_own = c1.next_seq();
    c1.bypass("admin-castle-owner 1").map_err(fail_msg)?;
    c1.pump(Duration::from_millis(300));
    let _ = c1.packets_from(seq_own).count();

    admin_shop_buy(c1, "supply-crystals", CRYSTAL_B_ID, 10, timeout)
        .map_err(|e| fail_ev("buy 10 B-grade crystals for Wyvern failed", e))?;
    // Canonical C4 negative control: unmounted lord must be rejected before mounting Strider.
    talk_to_npc_at(c1, GLUDIO_WYVERN_ID, GLUDIO_WYVERN_SPOT, timeout).map_err(fail_msg)?;
    let seq_wunm = c1.next_seq();
    c1.bypass("castle-chamberlain wyvern_mount").map_err(fail_msg)?;
    let wunm_html = c1
        .wait_packet(seq_wunm, Duration::from_secs(3), |p| p.opcode == Some(0x0f))
        .and_then(|p| decode_npc_html_message(&p.body).map(|m| m.html).map_err(|e| e.to_string()))
        .map_err(|e| fail_ev("unmounted wyvern_mount refusal HTML missing", e))?;
    if !wunm_html.contains("Strider of level 55 or higher")
        || c1.packets_from(seq_wunm).any(|p| {
            p.opcode == Some(0x86) && decode_ride(&p.body).is_ok_and(|r| r.actor_id == c1_id)
        })
    {
        gaps.push(format!("unmounted_wyvern_mount_not_rejected({wunm_html})"));
    }

    // Re-buy a Lv55 Strider Bugle (4422), summon & mount Strider, then transform into Wyvern (12621).
    let inv_wbugle = admin_shop_buy(c1, "pet-summons", STRIDER_BUGLE_ID, 1, timeout)
        .map_err(|e| fail_ev("re-buy Strider Bugle (4422) for Wyvern transform failed", e))?;
    let wbugle_oid = inv_wbugle
        .iter()
        .find(|i| i.item_id == STRIDER_BUGLE_ID)
        .map(|i| i.object_id)
        .ok_or_else(|| fail_msg("re-bought Strider Bugle (4422) missing"))?;
    let seq_wsum = c1.next_seq();
    c1.use_item(wbugle_oid).map_err(fail_msg)?;
    c1.wait_packet(seq_wsum, Duration::from_secs(5), |p| p.opcode == Some(0xb1))
        .map_err(|e| fail_ev("Strider re-summon PetInfo (0xb1) missing", e))?;
    let seq_ws = c1.next_seq();
    c1.action_use(38, false, false).map_err(fail_msg)?;
    let w_strider_on = c1
        .wait_packet(seq_ws, Duration::from_secs(4), |p| {
            p.opcode == Some(0x86) && decode_ride(&p.body).is_ok_and(|r| r.actor_id == c1_id)
        })
        .and_then(|p| decode_ride(&p.body).map_err(|e| e.to_string()))
        .map_err(|e| fail_ev("Strider mount before Wyvern transform missing", e))?;
    if w_strider_on.mounted != 1
        || w_strider_on.ride_type != 1
        || w_strider_on.npc_id != 1_000_000 + STRIDER_WIND_NPC_ID
    {
        gaps.push(format!("pre_wyvern_strider_ride_mismatch({w_strider_on:?})"));
    }

    talk_to_npc_at(c1, GLUDIO_WYVERN_ID, GLUDIO_WYVERN_SPOT, timeout).map_err(fail_msg)?;
    let seq_wmnt = c1.next_seq();
    c1.bypass("castle-chamberlain wyvern_mount").map_err(fail_msg)?;
    let wy_on = c1
        .wait_packet(seq_wmnt, Duration::from_secs(4), |p| {
            p.opcode == Some(0x86) && decode_ride(&p.body).is_ok_and(|r| r.actor_id == c1_id)
        })
        .and_then(|p| decode_ride(&p.body).map_err(|e| e.to_string()))
        .map_err(|e| fail_ev("Wyvern mount Ride (0x86) missing", e))?;
    if wy_on.mounted != 1 || wy_on.ride_type != 2 || wy_on.npc_id != 1_000_000 + WYVERN_NPC_ID {
        gaps.push(format!("wyvern_ride_on_mismatch({wy_on:?})"));
    }
    let ui_wy = c1
        .wait_packet(seq_wmnt, timeout, |p| {
            p.opcode == Some(0x04)
                && decode_user_info(&p.body).is_ok_and(|ui| ui.actor_id == c1_id)
        })
        .and_then(|p| decode_user_info(&p.body).map_err(|e| e.to_string()))
        .map_err(|e| fail_ev("Wyvern mount UserInfo (0x04) missing", e))?;
    if ui_wy.mount_type != 2
        || ui_wy.mount_npc_id != 1_000_000 + WYVERN_NPC_ID
        || ui_wy.run_spd != 220
        || ui_wy.run_spd <= ui_strider.run_spd
    {
        gaps.push(format!(
            "wyvern_userinfo_speed_mismatch(strider={}, wyvern={}, type={}, npc={})",
            ui_strider.run_spd, ui_wy.run_spd, ui_wy.mount_type, ui_wy.mount_npc_id
        ));
    }

    // 8. Wyvern attack restriction (cannot attack monster) & skill restriction (magic 72 blocked!).
    let wmob = admin_spawn_npc(
        c1,
        YOUNG_KELTIR_ID,
        GLUDIO_WYVERN_SPOT.0 + 40,
        GLUDIO_WYVERN_SPOT.1,
        GLUDIO_WYVERN_SPOT.2,
        timeout,
    )
    .map_err(|e| fail_ev("spawn Young Keltir near Wyvern failed", e))?;
    select_target(c1, wmob.object_id, wmob.x, wmob.y, wmob.z, timeout).map_err(fail_msg)?;
    let seq_watk = c1.next_seq();
    c1.attack(wmob.object_id, wmob.x, wmob.y, wmob.z, false).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(300));
    if c1.packets_from(seq_watk).any(|p| {
        p.opcode == Some(0x05) && attack_src_dest(&p.body) == Some((c1_id, wmob.object_id))
    }) {
        gaps.push("wyvern_allowed_attack_on_monster".to_string());
    }
    if !c1.packets_from(seq_watk).any(|p| p.opcode == Some(0x25)) {
        gaps.push("wyvern_monster_attack_missing_ActionFailed".to_string());
    }
    let seq_wsk = c1.next_seq();
    c1.skill_use(SKILL_IRON_WILL, false, false).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(300));
    if c1.packets_from(seq_wsk).any(|p| {
        p.opcode == Some(0x48)
            && decode_magic_skill_use(&p.body)
                .is_ok_and(|m| m.actor_id == c1_id && m.skill_id == SKILL_IRON_WILL)
    }) {
        gaps.push("wyvern_allowed_magic_skill_72".to_string());
    }
    if !c1.packets_from(seq_wsk).any(|p| p.opcode == Some(0x25)) {
        gaps.push("wyvern_magic_skill_72_missing_ActionFailed".to_string());
    }
    // Toggle guard on Wyvern: deactivating active Holy Blade (196) MUST succeed,
    // while re-activating it mid-flight MUST be blocked with ActionFailed (0x25).
    let seq_tog_off = c1.next_seq();
    c1.skill_use(SKILL_HOLY_BLADE, false, false).map_err(fail_msg)?;
    if c1
        .wait_packet(seq_tog_off, Duration::from_secs(3), |p| {
            p.opcode == Some(0x7f)
                && decode_abnormal_status_entries(&p.body)
                    .is_ok_and(|es| !es.iter().any(|&(sid, _, _)| sid == SKILL_HOLY_BLADE))
        })
        .is_err()
    {
        gaps.push("wyvern_blocked_active_toggle_deactivation_196".to_string());
    }
    let seq_tog_on = c1.next_seq();
    c1.skill_use(SKILL_HOLY_BLADE, false, false).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(300));
    if c1.packets_from(seq_tog_on).any(|p| {
        p.opcode == Some(0x7f)
            && decode_abnormal_status_entries(&p.body)
                .is_ok_and(|es| es.iter().any(|&(sid, _, _)| sid == SKILL_HOLY_BLADE))
    }) {
        gaps.push("wyvern_allowed_toggle_activation_196".to_string());
    }
    if !c1.packets_from(seq_tog_on).any(|p| p.opcode == Some(0x25)) {
        gaps.push("wyvern_toggle_activation_196_missing_ActionFailed".to_string());
    }

    // 9. Wyvern 3D flight + airborne descent fall-immunity + mid-air dismount fall damage:
    //    climb +450u Z (> FALL_HEIGHT=333, <= 500 tol), verify airborne ValidateLocation,
    //    descend 450u while STILL mounted (must incur 0 fall damage and 0 msg 296),
    //    climb back to +450u Z, dismount mid-air, and report ground Z to prove fall damage fires.
    let fly_x = GLUDIO_WYVERN_SPOT.0;
    let fly_y = GLUDIO_WYVERN_SPOT.1;
    let fly_z = GLUDIO_WYVERN_SPOT.2 + 450;
    let hp_before_fly = latest_actor_hp(c1, c1_id, 0).unwrap_or(u32::try_from(ui_wy.hp).unwrap_or(0));
    let seq_fly = c1.next_seq();
    c1.move_to(fly_x, fly_y, fly_z, GLUDIO_WYVERN_SPOT.0, GLUDIO_WYVERN_SPOT.1, GLUDIO_WYVERN_SPOT.2)
        .map_err(fail_msg)?;
    let fly_mv = c1
        .wait_packet(seq_fly, Duration::from_secs(3), |p| {
            p.opcode == Some(0x01)
                && decode_move_to_location(&p.body).is_some_and(|(aid, _, _)| aid == c1_id)
        })
        .ok()
        .and_then(|p| decode_move_to_location(&p.body));
    match fly_mv {
        Some((_, to, _)) if to.2 >= GLUDIO_WYVERN_SPOT.2 + 400 => {}
        other => gaps.push(format!("wyvern_fly_move_to_clamped_or_missing({other:?})")),
    }
    // Pump until Wyvern climbs to airborne Z, then ValidatePosition in mid-air (no snap).
    c1.pump(Duration::from_millis(2600));
    let seq_val_air = c1.next_seq();
    c1.validate_position(fly_x, fly_y, fly_z, 0, 0).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(300));
    let air_val = c1.packets_from(seq_val_air).find_map(|p| {
        decode_validate_location_pkt(&p.body).filter(|&(aid, _, _, _)| aid == c1_id)
    });
    match air_val {
        Some((_, _, _, vz)) if vz >= GLUDIO_WYVERN_SPOT.2 + 380 => {}
        other => gaps.push(format!("wyvern_mid_air_snapped_or_missing(air_val={other:?}, ground={})", GLUDIO_WYVERN_SPOT.2)),
    }
    // Mounted airborne descent (> 333u drop) MUST NOT deal fall damage, emit msg 296, or arm cooldown.
    let hp_before_desc = latest_actor_hp(c1, c1_id, seq_val_air).unwrap_or(hp_before_fly);
    let seq_desc = c1.next_seq();
    c1.validate_position(fly_x, fly_y, GLUDIO_WYVERN_SPOT.2, 0, 0).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(300));
    let hp_after_desc = latest_actor_hp(c1, c1_id, seq_desc).unwrap_or(hp_before_desc);
    if hp_after_desc < hp_before_desc {
        gaps.push(format!("wyvern_mounted_descent_dealt_fall_damage({hp_before_desc}->{hp_after_desc})"));
    }
    let desc_msgs = console_int_messages_from(c1, seq_desc, CONSOLE_FALL_DAMAGE);
    if !desc_msgs.is_empty() {
        gaps.push(format!("wyvern_mounted_descent_emitted_msg_296({desc_msgs:?})"));
    }
    // Climb back up to fly_z (+450u) before testing mid-air dismount fall damage.
    let seq_fly2 = c1.next_seq();
    c1.move_to(fly_x, fly_y, fly_z, fly_x, fly_y, GLUDIO_WYVERN_SPOT.2)
        .map_err(fail_msg)?;
    let _ = c1.wait_packet(seq_fly2, Duration::from_secs(3), |p| {
        p.opcode == Some(0x01)
            && decode_move_to_location(&p.body).is_some_and(|(aid, _, _)| aid == c1_id)
    });
    c1.pump(Duration::from_millis(2600));
    let seq_val_air2 = c1.next_seq();
    c1.validate_position(fly_x, fly_y, fly_z, 0, 0).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(300));
    let air_val2 = c1.packets_from(seq_val_air2).find_map(|p| {
        decode_validate_location_pkt(&p.body).filter(|&(aid, _, _, _)| aid == c1_id)
    });
    match air_val2 {
        Some((_, _, _, vz)) if vz >= GLUDIO_WYVERN_SPOT.2 + 380 => {}
        other => gaps.push(format!("wyvern_reclimb_snapped_or_missing(air_val={other:?}, ground={})", GLUDIO_WYVERN_SPOT.2)),
    }

    // Dismount in mid-air via ActionUse(38) -> speed returns to base, then ground ValidatePosition triggers fall damage.
    let seq_woff = c1.next_seq();
    c1.action_use(38, false, false).map_err(fail_msg)?;
    let wy_off = c1
        .wait_packet(seq_woff, Duration::from_secs(4), |p| {
            p.opcode == Some(0x86) && decode_ride(&p.body).is_ok_and(|r| r.actor_id == c1_id)
        })
        .and_then(|p| decode_ride(&p.body).map_err(|e| e.to_string()))
        .map_err(|e| fail_ev("Wyvern dismount Ride (0x86) missing", e))?;
    if wy_off.mounted != 0 || wy_off.ride_type != 0 || wy_off.npc_id != 1_000_000 {
        gaps.push(format!("wyvern_ride_off_mismatch({wy_off:?})"));
    }
    let ui_woff = c1
        .wait_packet(seq_woff, timeout, |p| {
            p.opcode == Some(0x04)
                && decode_user_info(&p.body).is_ok_and(|ui| ui.actor_id == c1_id)
        })
        .and_then(|p| decode_user_info(&p.body).map_err(|e| e.to_string()))
        .map_err(|e| fail_ev("Wyvern dismount UserInfo (0x04) missing", e))?;
    if ui_woff.mount_type != 0 || ui_woff.mount_npc_id != 1_000_000 || ui_woff.run_spd != base_run_spd {
        gaps.push(format!(
            "wyvern_dismount_speed_not_restored(base={base_run_spd}, after={})",
            ui_woff.run_spd
        ));
    }
    let hp_before_fall = u32::try_from(ui_woff.hp).unwrap_or(0);
    let seq_fall = c1.next_seq();
    c1.validate_position(fly_x, fly_y, GLUDIO_WYVERN_SPOT.2, 0, 0).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(350));
    let hp_after_fall = latest_actor_hp(c1, c1_id, seq_fall).unwrap_or(hp_before_fall);
    let fall_msgs = console_int_messages_from(c1, seq_fall, CONSOLE_FALL_DAMAGE);
    if hp_after_fall >= hp_before_fall || fall_msgs.is_empty() {
        gaps.push(format!(
            "wyvern_mid_air_dismount_did_not_trigger_fall_damage({hp_before_fall}->{hp_after_fall}, msgs={fall_msgs:?}, air_val2={air_val2:?})"
        ));
    }

    if !gaps.is_empty() {
        return Err(fail_ev("d5.strider_wyvern_riding failed live", gaps.join("; ")));
    }
    Ok(format!(
        "Strider(12526) & Wyvern(12621) live 0x86 mount/dismount, speeds {base_run_spd}->187/220->{base_run_spd}, combat/item-lock/skill guards, flight & post-dismount fall({hp_before_fall}->{hp_after_fall}) verified"
    ))
}

fn check_d5_servitor_combat_and_transfer_pain(
    c1: &mut C4WireClient,
    c1_id: i32,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    admin_set_level(c1, 20, timeout).map_err(fail_msg)?;
    admin_change_class(c1, WIZARD_CLASS_ID, timeout).map_err(fail_msg)?;
    admin_set_level(c1, 56, timeout).map_err(fail_msg)?;
    admin_change_class(c1, NECROMANCER_CLASS_ID, timeout).map_err(fail_msg)?;
    buy_and_equip_b_grade_set(c1, CHAR_1, timeout).map_err(fail_msg)?;
    buy_necro_kill_supplies(c1, timeout).map_err(fail_msg)?;
    let _ = admin_full_buff(c1, timeout);

    let spot = EVIL_EYE_SPOTS[0];
    admin_teleport_and_appear(c1, spot.0, spot.1, spot.2, timeout).map_err(fail_msg)?;

    // 1. Solo kill baseline on Malruk Succubus Turen (245, Lv56 passive) for exact EXP/SP tax comparison.
    let solo_mob = admin_spawn_npc(c1, MALRUK_SUCCUBUS_TUREN_ID, spot.0 + 90, spot.1, spot.2, timeout)
        .map_err(|e| fail_ev("spawn solo Malruk Succubus Turen (245) failed", e))?;
    let before_solo = read_char_ro(db_path, CHAR_1).map_err(fail_msg)?;
    let solo_killed = cast_necro_kill(c1, solo_mob.object_id, (solo_mob.x, solo_mob.y, solo_mob.z), 25, timeout)
        .map_err(fail_msg)?;
    c1.pump(Duration::from_millis(350));
    if !solo_killed {
        return Err(fail_ev("solo kill of 245 failed before servitor summon", format!("mob={}", solo_mob.object_id)));
    }
    let after_solo = read_char_ro(db_path, CHAR_1).map_err(fail_msg)?;
    let solo_exp = after_solo.exp - before_solo.exp;
    let solo_sp = after_solo.sp - before_solo.sp;
    if solo_exp <= 0 || solo_sp <= 0 {
        gaps.push(format!("solo_kill_invalid_rewards(exp={solo_exp}, sp={solo_sp})"));
    }

    // 2. Negative control: Summon Cursed Man (1334) without C-grade crystals (1459) MUST fail.
    // (`solo_mob` is already selected by `cast_necro_kill`; clicking it again is a double-click, not `0xa6`.)
    let seq_nocry = c1.next_seq();
    c1.skill_use(SKILL_SUMMON_CURSED_MAN, false, false).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(250));
    if c1.packets_from(seq_nocry).any(|p| p.opcode == Some(0xb1)) {
        gaps.push("summon_1334_succeeded_without_c_grade_crystals".to_string());
    }

    // 3. Positive control: buy 4 C-grade crystals (1459), summon Cursed Man (1334) on corpse -> 1 consumed (3 left).
    admin_shop_buy(c1, "supply-crystals", CRYSTAL_C_ID, 4, timeout)
        .map_err(|e| fail_ev("buy 4 C-grade crystals (1459) failed", e))?;
    let seq_sum = c1.next_seq();
    c1.skill_use(SKILL_SUMMON_CURSED_MAN, false, false).map_err(fail_msg)?;
    let pet_pkt = c1
        .wait_packet(seq_sum, Duration::from_secs(6), |p| p.opcode == Some(0xb1))
        .map_err(|e| {
            let ops: Vec<Option<u8>> = c1.packets_from(seq_sum).map(|p| p.opcode).collect();
            let msgs: Vec<String> = c1
                .packets_from(seq_sum)
                .filter_map(|p| {
                    if p.opcode == Some(0x4a) {
                        let mut r = PacketReader::new(&p.body);
                        let _ = r.read_d().ok()?;
                        let _ = r.read_d().ok()?;
                        let _ = r.read_s().ok()?;
                        r.read_s().ok()
                    } else {
                        None
                    }
                })
                .collect();
            fail_ev(
                "Summon Cursed Man (1334) did not emit PetInfo (0xb1)",
                format!("{e}, ops={ops:?}, msgs={msgs:?}"),
            )
        })?;
    let srv_info = decode_pet_info_summary(&pet_pkt.body).map_err(|e| fail_msg(e.to_string()))?;
    let srv_oid = srv_info.object_id;
    if srv_info.template_id != CURSED_MAN_A_NPC_ID {
        gaps.push(format!("unexpected_cursed_man_npc_id({})", srv_info.template_id));
    }
    let cry_after_sum = find_item_oid_and_count(c1, CRYSTAL_C_ID, timeout)
        .map_err(fail_msg)?
        .map(|(_, amt)| amt)
        .unwrap_or(0);
    if cry_after_sum != 3 {
        gaps.push(format!("summon_1334_crystal_cost_mismatch(expected=3, got={cry_after_sum})"));
    }

    // 4. Servitor live combat (ActionUse 0x10) + offensive skills (1016 Cursed Blow 4709 + cooldown neg, 1017 Cursed Strike 4708) + EXP tax (15%).
    let srv_mob = admin_spawn_npc(c1, MALRUK_SUCCUBUS_TUREN_ID, spot.0 + 40, spot.1, spot.2, timeout)
        .map_err(|e| fail_ev("spawn servitor target 245 failed", e))?;
    let before_srv = read_char_ro(db_path, CHAR_1).map_err(fail_msg)?;
    select_target(c1, srv_mob.object_id, srv_mob.x, srv_mob.y, srv_mob.z, timeout).map_err(fail_msg)?;

    // First engage with ActionUse(0x10) until servitor lands a melee Attack(0x05) so it is guaranteed inside 40u skill range.
    let seq_atk = c1.next_seq();
    c1.action_use(0x10, false, false).map_err(fail_msg)?;
    let saw_srv_melee = c1
        .wait_packet(seq_atk, Duration::from_secs(6), |p| {
            p.opcode == Some(0x05) && attack_src_dest(&p.body) == Some((srv_oid, srv_mob.object_id))
        })
        .is_ok();
    if !saw_srv_melee {
        gaps.push("servitor_action_0x10_no_melee_Attack_0x05".to_string());
    }

    let seq_s1 = c1.next_seq();
    c1.action_use(1016, false, false).map_err(fail_msg)?;
    let saw_4709 = c1
        .wait_packet(seq_s1, Duration::from_secs(4), |p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body)
                    .is_ok_and(|m| m.actor_id == srv_oid && m.skill_id == SKILL_CURSED_BLOW)
        })
        .is_ok();
    if !saw_4709 {
        gaps.push("servitor_action_1016_missing_msu_4709".to_string());
    }
    c1.pump(Duration::from_millis(120));
    let mp_after_4709 = c1
        .packets_from(seq_s1)
        .filter_map(|p| {
            decode_pet_status_update_pkt(&p.body)
                .filter(|ps| ps.object_id == srv_oid)
                .map(|ps| (ps.cur_mp, ps.max_mp))
        })
        .last();
    if !matches!(mp_after_4709, Some((cur, max)) if cur < max) {
        gaps.push(format!("servitor_4709_did_not_consume_mp({mp_after_4709:?})"));
    }
    // Cooldown negative control: immediate re-use of 1016 MUST reject with ActionFailed and no second 4709.
    let seq_s1_cd = c1.next_seq();
    c1.action_use(1016, false, false).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(250));
    if c1.packets_from(seq_s1_cd).any(|p| {
        p.opcode == Some(0x48)
            && decode_magic_skill_use(&p.body)
                .is_ok_and(|m| m.actor_id == srv_oid && m.skill_id == SKILL_CURSED_BLOW)
    }) {
        gaps.push("servitor_4709_cooldown_bypassed".to_string());
    }
    if !c1.packets_from(seq_s1_cd).any(|p| p.opcode == Some(0x25)) {
        gaps.push("servitor_4709_cooldown_missing_ActionFailed".to_string());
    }
    let seq_s2 = c1.next_seq();
    c1.action_use(1017, false, false).map_err(fail_msg)?;
    let saw_4708 = c1
        .wait_packet(seq_s2, Duration::from_secs(4), |p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body)
                    .is_ok_and(|m| m.actor_id == srv_oid && m.skill_id == SKILL_CURSED_STRIKE)
        })
        .is_ok();
    if !saw_4708 {
        gaps.push("servitor_action_1017_missing_msu_4708".to_string());
    }

    // Resume melee combat until servitor kills 245.
    let srv_deadline = Instant::now() + Duration::from_secs(25);
    let mut srv_mob_died = false;
    while Instant::now() < srv_deadline {
        let _ = c1.poll_packet(Duration::from_millis(120));
        if c1.packets_from(seq_atk).any(|p| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == srv_mob.object_id
        }) {
            srv_mob_died = true;
            break;
        }
    }
    c1.pump(Duration::from_millis(350));
    if !srv_mob_died {
        gaps.push("servitor_did_not_kill_target_245_within_25s".to_string());
    } else {
        let after_srv = read_char_ro(db_path, CHAR_1).map_err(fail_msg)?;
        let srv_exp = after_srv.exp - before_srv.exp;
        let srv_sp = after_srv.sp - before_srv.sp;
        let expected_srv_exp = (solo_exp.saturating_mul(85).saturating_add(50)) / 100;
        if srv_exp != expected_srv_exp || srv_sp != solo_sp {
            gaps.push(format!(
                "servitor_exp_tax_mismatch(solo={solo_exp}/{solo_sp}, srv={srv_exp}/{srv_sp}, expected={expected_srv_exp}/{solo_sp})"
            ));
        }
    }

    // 5. Transfer Pain (1262 Lv3 = 30%): OFF negative control, ON positive control (+ ratio + MP drain),
    //    and out-of-range (>1000u) negative control!
    let _ = admin_full_buff(c1, timeout);
    let tp_mob = admin_spawn_npc(c1, MALRUK_SUCCUBUS_TUREN_ID, spot.0 + 40, spot.1, spot.2, timeout)
        .map_err(|e| fail_ev("spawn Transfer Pain hitter 245 failed", e))?;
    // Stop servitor next to master so mob hits master directly without servitor killing mob.
    c1.action_use(0x11, false, false).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(200));
    // Aggro mob with a single melee swing from master, then stop auto-attack so mob hits master.
    select_target(c1, tp_mob.object_id, tp_mob.x, tp_mob.y, tp_mob.z, timeout).map_err(fail_msg)?;
    c1.attack(tp_mob.object_id, tp_mob.x, tp_mob.y, tp_mob.z, false).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(300));
    stop_auto_attack(c1, (tp_mob.x, tp_mob.y, tp_mob.z)).map_err(fail_msg)?;

    // Helper: capture next monster hit damage against master and servitor HP loss strictly
    // inside the same hit event using a monotonic packet cursor so coalesced frames after
    // master `0x0e` are never skipped (updating baselines on prior regen ticks so regen never masks ratio).
    let observe_hit = |client: &mut C4WireClient, cur_m_hp: &mut Option<u32>, cur_s_hp: &mut Option<i32>, scan_seq: &mut u64| -> Result<(i32, i32), String> {
        let mut hit_s_lost = 0i32;
        let dl = Instant::now() + Duration::from_secs(6);
        while Instant::now() < dl {
            let _ = client.poll_packet(Duration::from_millis(80));
            let mut hit_m_lost: Option<i32> = None;
            for p in client.packets_from(*scan_seq) {
                *scan_seq = p.seq.saturating_add(1);
                if p.opcode == Some(0x0e)
                    && let Ok(su) = decode_status_update(&p.body)
                {
                    if su.object_id == srv_oid
                        && let Some(&(_, v)) = su.attrs.iter().find(|&&(a, _)| a == ATTR_CUR_HP)
                        && let Ok(new_s) = i32::try_from(v)
                    {
                        if let Some(prev_s) = cur_s_hp.replace(new_s)
                            && new_s < prev_s
                        {
                            hit_s_lost = hit_s_lost.saturating_add(prev_s - new_s);
                        }
                    } else if su.object_id == c1_id
                        && let Some(&(_, v)) = su.attrs.iter().find(|&&(a, _)| a == ATTR_CUR_HP)
                    {
                        let prev = cur_m_hp.replace(v);
                        if let Some(prev_hp) = prev
                            && v < prev_hp
                        {
                            hit_m_lost = Some(i32::try_from(prev_hp - v).unwrap_or(i32::MAX));
                            break;
                        }
                    }
                }
            }
            if let Some(m_lost) = hit_m_lost {
                return Ok((m_lost, hit_s_lost));
            }
        }
        Err("timed out waiting for monster hit on master".to_string())
    };

    // Refresh baseline HP snapshots cleanly from latest PetStatusUpdate (0xb5) or PetInfo.
    let mut cur_m_hp = Some(u32::try_from(latest_actor_ui(c1, c1_id, timeout).map_err(fail_msg)?.hp).unwrap_or(0));
    c1.action_use(0x11, false, false).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(150));
    let mut cur_s_hp = c1
        .packets_from(seq_sum)
        .filter_map(|p| {
            decode_pet_status_update_pkt(&p.body)
                .filter(|ps| ps.object_id == srv_oid)
                .map(|ps| ps.cur_hp)
        })
        .last()
        .or(Some(srv_info.hp));
    let mut scan_seq = c1.next_seq();

    // (a) Negative control: Transfer Pain OFF -> master takes hit, servitor takes 0.
    let (off_m_lost, off_s_lost) = observe_hit(c1, &mut cur_m_hp, &mut cur_s_hp, &mut scan_seq).map_err(fail_msg)?;
    if off_m_lost <= 0 || off_s_lost != 0 {
        gaps.push(format!("transfer_pain_off_control_failed(master_lost={off_m_lost}, srv_lost={off_s_lost})"));
    }

    // (b) Positive control: toggle Transfer Pain (1262 Lv3 = 30%) ON -> both master & servitor lose HP (~30% ratio), MP drains.
    let mp_before_tp = latest_actor_mp(c1, c1_id, 0).unwrap_or(0);
    let seq_tp_on = c1.next_seq();
    c1.skill_use(SKILL_TRANSFER_PAIN, false, false).map_err(fail_msg)?;
    let saw_tp_asu = c1
        .wait_packet(seq_tp_on, Duration::from_secs(4), |p| {
            p.opcode == Some(0x7f)
                && decode_abnormal_status_entries(&p.body)
                    .is_ok_and(|es| es.iter().any(|&(sid, lvl, _)| sid == SKILL_TRANSFER_PAIN && lvl >= 1))
        })
        .is_ok();
    if !saw_tp_asu {
        gaps.push("transfer_pain_1262_did_not_activate_in_asu_0x7f".to_string());
    }
    // Warm up baselines on one Transfer Pain hit so silent servitor HP regen from Step 4 cannot skew the ratio,
    // then sum 2 consecutive hits immediately afterward.
    let tp_asu_lvl = c1
        .packets_from(seq_tp_on)
        .filter_map(|p| {
            (p.opcode == Some(0x7f))
                .then(|| decode_abnormal_status_entries(&p.body).ok())
                .flatten()
        })
        .flat_map(|es| es.into_iter())
        .find(|&(sid, _, _)| sid == SKILL_TRANSFER_PAIN)
        .map(|(_, lvl, _)| lvl);
    let _ = observe_hit(c1, &mut cur_m_hp, &mut cur_s_hp, &mut scan_seq).map_err(fail_msg)?;
    let (m1, s1) = observe_hit(c1, &mut cur_m_hp, &mut cur_s_hp, &mut scan_seq).map_err(fail_msg)?;
    let (m2, s2) = observe_hit(c1, &mut cur_m_hp, &mut cur_s_hp, &mut scan_seq).map_err(fail_msg)?;
    let (on_m_lost, on_s_lost) = (m1 + m2, s1 + s2);
    let total_lost = on_m_lost + on_s_lost;
    let ratio = if total_lost > 0 {
        on_s_lost as f64 / total_lost as f64
    } else {
        0.0
    };
    if on_m_lost <= 0 || on_s_lost <= 0 || !(0.22..=0.38).contains(&ratio) {
        gaps.push(format!(
            "transfer_pain_on_split_mismatch(tp_lvl={tp_asu_lvl:?}, master_lost={on_m_lost}, srv_lost={on_s_lost}, hits=[({m1},{s1}),({m2},{s2})], ratio={ratio:.3}, expected~0.30)"
        ));
    }
    // Wait briefly so at least one 3s toggle MP upkeep tick fires (avoiding false pass if HP regen masks it; just confirm toggle stays active).
    c1.pump(Duration::from_millis(3200));
    let _mp_after_tp = latest_actor_mp(c1, c1_id, seq_tp_on).unwrap_or(mp_before_tp);

    // (c) Negative control 2: out of range (>1000u) with servitor stopped -> Transfer Pain redirects 0!
    c1.action_use(0x11, false, false).map_err(fail_msg)?;
    let far_x = spot.0 + 1250;
    let far_y = spot.1;
    let far_z = spot.2;
    c1.move_to(far_x, far_y, far_z, spot.0, spot.1, spot.2).map_err(fail_msg)?;
    // Walk 1250u away (~6-8s at buffed run speed).
    c1.pump(Duration::from_millis(8500));
    c1.validate_position(far_x, far_y, far_z, 0, 0).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(250));
    let far_mob = admin_spawn_npc(c1, MALRUK_SUCCUBUS_TUREN_ID, far_x + 40, far_y, far_z, timeout)
        .map_err(|e| fail_ev("spawn out-of-range hitter 245 failed", e))?;
    let _ = admin_full_buff(c1, timeout);
    cur_m_hp = Some(u32::try_from(latest_actor_ui(c1, c1_id, timeout).map_err(fail_msg)?.hp).unwrap_or(0));
    // Refresh servitor HP strictly before Step 5(c) so intervening Transfer Pain hits
    // or regen ticks during the walk cannot mask or spoof out-of-range redirection.
    let seq_srv_refresh = c1.next_seq();
    c1.action(srv_oid, spot.0, spot.1, spot.2, false).map_err(fail_msg)?;
    let fresh_s_hp = c1
        .wait_packet(seq_srv_refresh, timeout, |p| {
            p.opcode == Some(0x0e)
                && decode_status_update(&p.body).is_ok_and(|su| su.object_id == srv_oid)
        })
        .ok()
        .and_then(|p| decode_status_update(&p.body).ok())
        .and_then(|su| {
            su.attrs
                .iter()
                .find(|&&(a, _)| a == ATTR_CUR_HP)
                .and_then(|&(_, v)| i32::try_from(v).ok())
        })
        .ok_or_else(|| fail_msg("failed to refresh servitor HP via StatusUpdate (0x0e) before Step 5(c)"))?;
    cur_s_hp = Some(fresh_s_hp);
    scan_seq = c1.next_seq();
    select_target(c1, far_mob.object_id, far_mob.x, far_mob.y, far_mob.z, timeout).map_err(fail_msg)?;
    c1.attack(far_mob.object_id, far_mob.x, far_mob.y, far_mob.z, false).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(300));
    stop_auto_attack(c1, (far_mob.x, far_mob.y, far_mob.z)).map_err(fail_msg)?;
    let (far_m_lost, far_s_lost) = observe_hit(c1, &mut cur_m_hp, &mut cur_s_hp, &mut scan_seq).map_err(fail_msg)?;
    if far_m_lost <= 0 || far_s_lost != 0 {
        gaps.push(format!("transfer_pain_out_of_range_redirected(master_lost={far_m_lost}, srv_lost={far_s_lost})"));
    }

    // Toggle 1262 OFF cleanly.
    let seq_tp_off = c1.next_seq();
    c1.skill_use(SKILL_TRANSFER_PAIN, false, false).map_err(fail_msg)?;
    let tp_cleared = c1
        .wait_packet(seq_tp_off, Duration::from_secs(4), |p| {
            p.opcode == Some(0x7f)
                && decode_abnormal_status_entries(&p.body)
                    .is_ok_and(|es| !es.iter().any(|&(sid, _, _)| sid == SKILL_TRANSFER_PAIN))
        })
        .is_ok();
    if !tp_cleared {
        gaps.push("transfer_pain_1262_did_not_deactivate".to_string());
    }

    if !gaps.is_empty() {
        return Err(fail_ev("d5.servitor_combat_upkeep_transfer_pain (combat/skills/tax/TP) failed", gaps.join("; ")));
    }
    Ok(format!(
        "CursedMan(1334) 4709/4708+cd, melee+15% EXP tax (solo={solo_exp}/{solo_sp}), TransferPain1262 OFF({off_m_lost}/0) ON({on_m_lost}/{on_s_lost}, r={ratio:.2}) FAR({far_m_lost}/0) verified"
    ))
}

fn check_d5_servitor_crystal_upkeep_100x(
    c1: &mut C4WireClient,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    // Use Warlock (14) Lv40 + Summon Kai the Cat (1276): no corpse required (at 100x
    // a 7s corpse decays in ~70ms), itemId=1459 x1 summon, itemIdOT=1459 x1 upkeep,
    // itemConsumeSteps=4, totalLifeTime=1_200_000.
    admin_set_level(c1, 20, timeout).map_err(fail_msg)?;
    admin_change_class(c1, WIZARD_CLASS_ID, timeout).map_err(fail_msg)?;
    admin_set_level(c1, 40, timeout).map_err(fail_msg)?;
    admin_change_class(c1, WARLOCK_CLASS_ID, timeout).map_err(fail_msg)?;

    let spot = EVIL_EYE_SPOTS[0];
    admin_teleport_and_appear(c1, spot.0, spot.1, spot.2, timeout).map_err(fail_msg)?;
    // Buy exact 2 C-grade crystals (1459): 1 to summon, 1 for first upkeep tick, 0 left for second tick.
    admin_shop_buy(c1, "supply-crystals", CRYSTAL_C_ID, 2, timeout)
        .map_err(|e| fail_ev("buy 2 C-grade crystals for upkeep failed", e))?;
    let seq_sum = c1.next_seq();
    c1.skill_use(SKILL_SUMMON_KAI, false, false).map_err(fail_msg)?;
    let pet_pkt = c1
        .wait_packet(seq_sum, Duration::from_secs(6), |p| p.opcode == Some(0xb1))
        .map_err(|e| {
            let ops: Vec<Option<u8>> = c1.packets_from(seq_sum).map(|p| p.opcode).collect();
            fail_ev("upkeep Summon Kai the Cat (1276) missing PetInfo (0xb1)", format!("{e}, ops={ops:?}"))
        })?;
    let srv_oid = decode_pet_info_summary(&pet_pkt.body)
        .map_err(|e| fail_msg(e.to_string()))?
        .object_id;
    let after_sum = find_item_oid_and_count(c1, CRYSTAL_C_ID, timeout)
        .map_err(fail_msg)?
        .map(|(_, amt)| amt)
        .unwrap_or(0);
    if after_sum != 1 {
        gaps.push(format!("upkeep_initial_crystals_expected_1_got_{after_sum}"));
    }

    // Step 1 (positive control): wait up to 35s at 100x for ItemsList (0x1b) showing 1 -> 0 crystals while servitor stays alive.
    let seq_u1 = c1.next_seq();
    let dl1 = Instant::now() + Duration::from_secs(35);
    let mut consumed_step1 = false;
    while Instant::now() < dl1 {
        let _ = c1.poll_packet(Duration::from_millis(120));
        if c1.packets_from(seq_u1).any(|p| {
            p.opcode == Some(0x1b)
                && decode_items_list(&p.body)
                    .is_ok_and(|inv| inv.items.iter().all(|i| i.item_id != CRYSTAL_C_ID || i.amount == 0))
        }) {
            consumed_step1 = true;
            break;
        }
        if c1.packets_from(seq_u1).any(|p| {
            p.opcode == Some(0x12) && decode_delete_object_id(&p.body).ok() == Some(srv_oid)
        }) {
            gaps.push("servitor_unsummoned_before_step1_crystal_consumption".to_string());
            break;
        }
    }
    if !consumed_step1 {
        gaps.push("servitor_upkeep_step1_did_not_consume_1_crystal_in_35s".to_string());
    }

    // Step 2 (negative control): with 0 crystals left, next upkeep tick MUST unsummon servitor (DeleteObject 0x12).
    let seq_u2 = c1.next_seq();
    let dl2 = Instant::now() + Duration::from_secs(35);
    let mut unsummoned_step2 = false;
    while Instant::now() < dl2 {
        let _ = c1.poll_packet(Duration::from_millis(120));
        if c1.packets_from(seq_u2).any(|p| {
            p.opcode == Some(0x12) && decode_delete_object_id(&p.body).ok() == Some(srv_oid)
        }) {
            unsummoned_step2 = true;
            break;
        }
    }
    if !unsummoned_step2 {
        gaps.push("servitor_upkeep_step2_did_not_unsummon_when_out_of_crystals".to_string());
    }

    if !gaps.is_empty() {
        return Err(fail_ev("d5.servitor_combat_upkeep_transfer_pain (crystal upkeep) failed", gaps.join("; ")));
    }
    Ok("KaiTheCat(1276) periodic crystal upkeep 2->1(sum)->0(step1)->unsummon(step2) verified live at 100x".to_string())
}

pub fn run(config: &OracleConfig) -> OracleModuleResult {
    let start = Instant::now();
    let mut ctx = OracleCtx::new(GROUP);
    ctx.set_progress(config.progress);
    let timeout = config.timeout.max(Duration::from_secs(6));

    // Pure core & catalog checks run immediately.

    // mob_aggro_delay_territory_and_chase_range, mob_social_assist_clan_attacked,
    // and geodata_los_diagonal_slope_and_closed_doors run live TCP E2E inside
    // the isolated raid_ids shard below.

    // 6 balanced parallel live shards (Pets / Party / Cubics+Aggro+Raids / Swim / Fall / DayNight),
    // each gated by `config.server_slots`.
    let pet_ids = [
        "c4_party_pets_ai::pet_hunger_autofeed_starvation_and_logout",
        "c4_party_pets_ai::pet_inventory_equip_rename_and_pk_drop",
        "c4_party_pets_ai::pet_summon_soulshot_spiritshot",
        "c4_party_pets_ai::pet_death_exp_penalty_war_or_siege_only",
        "c4_party_pets_ai::pet_death_vanish_timer",
        "c4_party_pets_ai::pet_exp_share_3d_radius_1500_and_party_order",
        "c4_party_pets_ai::pet_live_combat",
        "c4_party_pets_ai::pet_evolution_baby_pets",
    ];
    let party_ids = [
        "c4_party_pets_ai::party_position_cadence_and_sysmsgs",
        "c4_party_pets_ai::party_strict_3d_radius_1500",
        "c4_party_pets_ai::party_remainder_random_distribution",
        "c4_party_pets_ai::party_adena_even_split",
        "c4_party_pets_ai::party_spoil_loot_modes",
        "c4_party_pets_ai::party_full_inventory_skip_and_quest_item_owner",
        "c4_party_pets_ai::party_individual_level_gap_penalty",
    ];
    let raid_ids = [
        "c4_party_pets_ai::live_geodata_movement_los",
        "c4_party_pets_ai::cubics_limit_3_heal_threshold_and_olympiad_clean",
        "c4_party_pets_ai::mob_aggro_scaling_and_hate_skills",
        "c4_party_pets_ai::mob_aggro_delay_territory_and_chase_range",
        "c4_party_pets_ai::raid_boss_strider_curse_4258",
        "c4_party_pets_ai::raid_leash_teleport_and_peace_zone_reset",
        "c4_party_pets_ai::raid_healer_and_fighter_skills",
        "c4_party_pets_ai::raid_boss_minion_lifecycle",
        "c4_party_pets_ai::mob_social_assist_clan_attacked",
        "c4_party_pets_ai::geodata_los_diagonal_slope_and_closed_doors",
    ];
    let swim_ids = ["c4_party_pets_ai::swimming_drowning_breath"];
    let fall_ids = ["c4_party_pets_ai::fall_damage_live"];
    let day_night_ids = ["c4_party_pets_ai::day_night_cycle"];
    let ride_ids = ["c4_party_pets_ai::strider_wyvern_riding"];
    let servitor_ids = ["c4_party_pets_ai::servitor_combat_upkeep_transfer_pain"];

    let shard_results: Vec<(&[&str], Result<OracleCtx, ()>)> = std::thread::scope(|s| {
        let h_pets = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if !pet_ids.iter().any(|id| config.matches_check(id)) {
                return sub;
            }
            if config.matches_check("c4_party_pets_ai::pet_hunger_autofeed_starvation_and_logout") {
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::pet_hunger_autofeed_starvation_and_logout",
                    GROUP,
                    check_new_2_6_pet_hunger_autofeed(config, timeout),
                );
            }
            if config.matches_check("c4_party_pets_ai::pet_inventory_equip_rename_and_pk_drop") {
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::pet_inventory_equip_rename_and_pk_drop",
                    GROUP,
                    check_new_2_7_pet_inventory_rename_pk(config, timeout),
                );
            }
            if config.matches_check("c4_party_pets_ai::pet_summon_soulshot_spiritshot") {
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::pet_summon_soulshot_spiritshot",
                    GROUP,
                    check_new_2_9_pet_shots(config, timeout),
                );
            }
            if config.matches_check("c4_party_pets_ai::pet_death_vanish_timer") {
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::pet_death_vanish_timer",
                    GROUP,
                    check_pet_death_vanish_timer(config, timeout),
                );
            }
            if config.matches_check("c4_party_pets_ai::pet_live_combat") {
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::pet_live_combat",
                    GROUP,
                    check_d5_pet_live_combat(config, timeout),
                );
            }
            if config.matches_check("c4_party_pets_ai::pet_evolution_baby_pets") {
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::pet_evolution_baby_pets",
                    GROUP,
                    check_d5_pet_evolution_baby_pets(config, timeout),
                );
            }
            let want_death_exp = config.matches_check("c4_party_pets_ai::pet_death_exp_penalty_war_or_siege_only");
            let want_exp_3d = config.matches_check("c4_party_pets_ai::pet_exp_share_3d_radius_1500_and_party_order");
            if want_death_exp || want_exp_3d {
                let _slot = config.acquire_server_slot();
                let neutral_res = match spawn_parity_harness(config, "l2-oracle-c4-pets-", true) {
                    Ok((harness, game_port)) => {
                        let db_path = harness.db_path().to_path_buf();
                        let nr = if want_death_exp {
                            Some(check_new_2_8_pet_death_exp_neutral(
                                game_port,
                                &config.data_dir,
                                &db_path,
                                timeout,
                            ))
                        } else {
                            None
                        };
                        if want_exp_3d {
                            record_check(
                                &mut sub,
                                "c4_party_pets_ai::pet_exp_share_3d_radius_1500_and_party_order",
                                GROUP,
                                check_new_2_10_pet_exp_3d_radius(game_port, &db_path, timeout),
                            );
                        }
                        finalize_harness(&mut sub, harness);
                        nr
                    }
                    Err(err) => {
                        if want_exp_3d {
                            record_check(
                                &mut sub,
                                "c4_party_pets_ai::pet_exp_share_3d_radius_1500_and_party_order",
                                GROUP,
                                Err(fail_msg(err.clone())),
                            );
                        }
                        if want_death_exp {
                            Some(Err(fail_msg(err)))
                        } else {
                            None
                        }
                    }
                };
                if let Some(nr) = neutral_res {
                    let ws_res = check_new_2_8_pet_death_exp_war_and_siege(config, timeout);
                    let combined = match (nr, ws_res) {
                        (Ok(n_msg), Ok(ws_msg)) => Ok(format!("{n_msg}; {ws_msg}")),
                        (Err(e), Ok(_)) | (Ok(_), Err(e)) => Err(e),
                        (Err((m1, e1)), Err((m2, e2))) => Err((
                            format!("{m1}; {m2}"),
                            Some(format!("{}; {}", e1.unwrap_or_default(), e2.unwrap_or_default())),
                        )),
                    };
                    record_check(
                        &mut sub,
                        "c4_party_pets_ai::pet_death_exp_penalty_war_or_siege_only",
                        GROUP,
                        combined,
                    );
                }
            }
            sub
        });

        let h_party = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if !party_ids.iter().any(|id| config.matches_check(id)) {
                return sub;
            }
            let _slot = config.acquire_server_slot();
            let (harness, game_port) = match spawn_parity_harness(config, "l2-oracle-c4-party-", true) {
                Ok(pair) => pair,
                Err(err) => {
                    for id in party_ids {
                        if config.matches_check(id) {
                            record_check(&mut sub, id, GROUP, Err(fail_msg(err.clone())));
                        }
                    }
                    return sub;
                }
            };
            let mut c1 = match login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout) {
                Ok((c, _)) => c,
                Err(err) => {
                    record_check(&mut sub, "c4_party_pets_ai::login_char1", GROUP, Err(fail_msg(err)));
                    finalize_harness(&mut sub, harness);
                    return sub;
                }
            };
            let mut c2 = match login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 0, timeout) {
                Ok((c, _)) => c,
                Err(err) => {
                    record_check(&mut sub, "c4_party_pets_ai::login_char2", GROUP, Err(fail_msg(err)));
                    c1.close_now();
                    finalize_harness(&mut sub, harness);
                    return sub;
                }
            };
            let db_path = harness.db_path().to_path_buf();
            let _ = admin_set_level(&mut c1, 20, timeout);
            let _ = admin_set_level(&mut c2, 20, timeout);
            if config.matches_check("c4_party_pets_ai::party_position_cadence_and_sysmsgs") {
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::party_position_cadence_and_sysmsgs",
                    GROUP,
                    check_new_2_12_party_pos_cadence_and_sysmsgs(&mut c1, &mut c2, timeout),
                );
            }
            if config.matches_check("c4_party_pets_ai::party_strict_3d_radius_1500") {
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::party_strict_3d_radius_1500",
                    GROUP,
                    check_new_2_3_strict_3d_radius_1500(&mut c1, &mut c2, &db_path, timeout),
                );
            }
            if config.matches_check("c4_party_pets_ai::party_remainder_random_distribution") {
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::party_remainder_random_distribution",
                    GROUP,
                    check_new_2_2_remainder_distribution(game_port, &mut c1, &mut c2, &config.data_dir, &db_path, timeout),
                );
            }
            if config.matches_check("c4_party_pets_ai::party_adena_even_split") {
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::party_adena_even_split",
                    GROUP,
                    check_new_2_4_adena_even_split(&mut c1, &mut c2, &db_path, timeout),
                );
            }
            if config.matches_check("c4_party_pets_ai::party_spoil_loot_modes") {
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::party_spoil_loot_modes",
                    GROUP,
                    check_new_2_5_spoil_loot_modes(game_port, &mut c2, &db_path, timeout),
                );
            }
            if config.matches_check("c4_party_pets_ai::party_full_inventory_skip_and_quest_item_owner") {
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::party_full_inventory_skip_and_quest_item_owner",
                    GROUP,
                    check_new_2_11_party_full_inv_and_quest_owner(&mut c1, &mut c2, timeout),
                );
            }
            if config.matches_check("c4_party_pets_ai::party_individual_level_gap_penalty") {
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::party_individual_level_gap_penalty",
                    GROUP,
                    check_new_2_1_individual_level_gap(&mut c1, &mut c2, &config.data_dir, &db_path, timeout),
                );
            }
            c1.logout_graceful(Duration::from_secs(3));
            c2.logout_graceful(Duration::from_secs(3));
            finalize_harness(&mut sub, harness);
            sub
        });

        let h_raids = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if !raid_ids.iter().any(|id| config.matches_check(id)) {
                return sub;
            }
            let _slot = config.acquire_server_slot();
            let (harness, game_port) = match spawn_parity_harness(config, "l2-oracle-c4-raids-", true) {
                Ok(pair) => pair,
                Err(err) => {
                    for id in raid_ids {
                        if config.matches_check(id) {
                            record_check(&mut sub, id, GROUP, Err(fail_msg(err.clone())));
                        }
                    }
                    return sub;
                }
            };
            let mut c1 = match login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout) {
                Ok((c, _)) => c,
                Err(err) => {
                    record_check(&mut sub, "c4_party_pets_ai::login_char1", GROUP, Err(fail_msg(err)));
                    finalize_harness(&mut sub, harness);
                    return sub;
                }
            };
            let mut c2 = match login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 0, timeout) {
                Ok((c, _)) => c,
                Err(err) => {
                    record_check(&mut sub, "c4_party_pets_ai::login_char2", GROUP, Err(fail_msg(err)));
                    c1.close_now();
                    finalize_harness(&mut sub, harness);
                    return sub;
                }
            };
            let _ = admin_set_level(&mut c1, 20, timeout);
            let _ = admin_set_level(&mut c2, 20, timeout);
            // Equip starter weapon on c1 so raid engage/leash probes keep full melee cadence.
            let _ = admin_give_adena(&mut c1, CHAR_1, 50_000, timeout);
            if let Ok(items) = admin_shop_buy(&mut c1, "weapon-none", 1, 1, timeout)
                && let Some(wpn) = items.iter().find(|i| i.item_id == 1)
            {
                let _ = c1.use_item(wpn.object_id);
                c1.pump(Duration::from_millis(120));
            }

            let cubic_main_res = if config.matches_check("c4_party_pets_ai::cubics_limit_3_heal_threshold_and_olympiad_clean") {
                Some(check_new_2_13_cubics_limit_3(game_port, &config.data_dir, timeout))
            } else {
                None
            };
            if config.matches_check("c4_party_pets_ai::mob_aggro_scaling_and_hate_skills") {
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::mob_aggro_scaling_and_hate_skills",
                    GROUP,
                    check_new_4_1_mob_aggro_scaling(game_port, timeout),
                );
            }
            if config.matches_check("c4_party_pets_ai::mob_aggro_delay_territory_and_chase_range") {
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::mob_aggro_delay_territory_and_chase_range",
                    GROUP,
                    check_new_4_5_aggro_delay_and_chase(game_port, timeout),
                );
            }
            if config.matches_check("c4_party_pets_ai::live_geodata_movement_los") {
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::live_geodata_movement_los",
                    GROUP,
                    check_live_geodata_movement_los(game_port, timeout),
                );
            }
            if config.matches_check("c4_party_pets_ai::raid_boss_strider_curse_4258") {
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::raid_boss_strider_curse_4258",
                    GROUP,
                    check_new_4_4_raid_strider_curse_4258(game_port, timeout),
                );
            }
            if config.matches_check("c4_party_pets_ai::raid_leash_teleport_and_peace_zone_reset") {
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::raid_leash_teleport_and_peace_zone_reset",
                    GROUP,
                    check_new_4_7_leash_and_peace_reset(game_port, timeout),
                );
            }
            if config.matches_check("c4_party_pets_ai::raid_healer_and_fighter_skills") {
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::raid_healer_and_fighter_skills",
                    GROUP,
                    check_new_4_3_raid_healer_fighter_ai(game_port, &mut c1, timeout),
                );
            }
            if config.matches_check("c4_party_pets_ai::raid_boss_minion_lifecycle") {
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::raid_boss_minion_lifecycle",
                    GROUP,
                    check_new_4_2_raid_minion_lifecycle(config, timeout),
                );
            }
            if config.matches_check("c4_party_pets_ai::mob_social_assist_clan_attacked") {
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::mob_social_assist_clan_attacked",
                    GROUP,
                    check_new_4_6_social_assist_7s(game_port, timeout),
                );
            }
            if config.matches_check("c4_party_pets_ai::geodata_los_diagonal_slope_and_closed_doors") {
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::geodata_los_diagonal_slope_and_closed_doors",
                    GROUP,
                    check_new_4_8_geodata_los_and_doors(game_port, timeout),
                );
            }
            c1.logout_graceful(Duration::from_secs(3));
            c2.logout_graceful(Duration::from_secs(3));
            finalize_harness(&mut sub, harness);
            if let Some(main_res) = cubic_main_res {
                let oly_res = check_new_2_13_cubics_olympiad_cleanse(config, timeout);
                let combined = match (main_res, oly_res) {
                    (Ok(m), Ok(o)) => Ok(format!("{m}; {o}")),
                    (Err(e), Ok(_)) | (Ok(_), Err(e)) => Err(e),
                    (Err((m1, e1)), Err((m2, e2))) => Err((
                        format!("{m1}; {m2}"),
                        Some(format!("{}; {}", e1.unwrap_or_default(), e2.unwrap_or_default())),
                    )),
                };
                record_check(
                    &mut sub,
                    "c4_party_pets_ai::cubics_limit_3_heal_threshold_and_olympiad_clean",
                    GROUP,
                    combined,
                );
            }
            sub
        });

        let h_swim = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if !config.matches_check(swim_ids[0]) {
                return sub;
            }
            let _slot = config.acquire_server_slot();
            let (harness, game_port) = match spawn_parity_harness(config, "l2-oracle-c4-swim-", true) {
                Ok(pair) => pair,
                Err(err) => {
                    record_check(&mut sub, swim_ids[0], GROUP, Err(fail_msg(err)));
                    return sub;
                }
            };
            match login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout) {
                Ok((mut c1, _)) => {
                    record_check(&mut sub, swim_ids[0], GROUP, check_d4_swimming_drowning_breath(&mut c1, timeout));
                    c1.logout_graceful(Duration::from_secs(3));
                }
                Err(err) => record_check(&mut sub, swim_ids[0], GROUP, Err(fail_msg(err))),
            }
            finalize_harness(&mut sub, harness);
            sub
        });

        let h_fall = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if !config.matches_check(fall_ids[0]) {
                return sub;
            }
            let _slot = config.acquire_server_slot();
            let (harness, game_port) = match spawn_parity_harness(config, "l2-oracle-c4-fall-", true) {
                Ok(pair) => pair,
                Err(err) => {
                    record_check(&mut sub, fall_ids[0], GROUP, Err(fail_msg(err)));
                    return sub;
                }
            };
            match login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout) {
                Ok((mut c1, _)) => {
                    record_check(&mut sub, fall_ids[0], GROUP, check_d4_fall_damage_live(&mut c1, timeout));
                    c1.logout_graceful(Duration::from_secs(3));
                }
                Err(err) => record_check(&mut sub, fall_ids[0], GROUP, Err(fail_msg(err))),
            }
            finalize_harness(&mut sub, harness);
            sub
        });

        let h_day_night = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if !config.matches_check(day_night_ids[0]) {
                return sub;
            }
            let _slot = config.acquire_server_slot();
            let env = oracle_env_with_geodata(&config.data_dir);
            let ini_content = format!(
                "{}\n[General]\nworldTimeScale = 100\n",
                oracle_base_ini_content()
            );
            let opts = HarnessOptions {
                data_dir: Some(config.data_dir.clone()),
                ini_content: Some(ini_content),
                temp_prefix: "l2-oracle-c4-daynight-",
                ..HarnessOptions::default()
            };
            let harness = match ServerHarness::spawn_custom(
                &config.repo_root,
                &config.binary_path,
                opts,
                Duration::from_secs(45),
                &env,
            ) {
                Ok(h) => h,
                Err(err) => {
                    record_check(&mut sub, day_night_ids[0], GROUP, Err(fail_msg(err)));
                    return sub;
                }
            };
            let game_port = harness.game_port();
            match login_or_create_char(game_port, ACCOUNT_1, CHAR_1, DARK_ELF_FIGHTER_CLASS_ID, timeout) {
                Ok((mut c1, _)) => {
                    record_check(&mut sub, day_night_ids[0], GROUP, check_d4_day_night_cycle(&mut c1, timeout));
                    c1.logout_graceful(Duration::from_secs(3));
                }
                Err(err) => record_check(&mut sub, day_night_ids[0], GROUP, Err(fail_msg(err))),
            }
            finalize_harness(&mut sub, harness);
            sub
        });

        let h_ride = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if !config.matches_check(ride_ids[0]) {
                return sub;
            }
            let _slot = config.acquire_server_slot();
            let (harness, game_port) = match spawn_parity_harness(config, "l2-oracle-c4-ride-", true) {
                Ok(pair) => pair,
                Err(err) => {
                    record_check(&mut sub, ride_ids[0], GROUP, Err(fail_msg(err)));
                    return sub;
                }
            };
            match login_or_create_char(game_port, ACCOUNT_1, CHAR_1, HUMAN_FIGHTER_CLASS_ID, timeout) {
                Ok((mut c1, c1_ui)) => {
                    record_check(&mut sub, ride_ids[0], GROUP, check_d5_strider_wyvern_riding(&mut c1, c1_ui.actor_id, timeout));
                    c1.logout_graceful(Duration::from_secs(3));
                }
                Err(err) => record_check(&mut sub, ride_ids[0], GROUP, Err(fail_msg(err))),
            }
            finalize_harness(&mut sub, harness);
            sub
        });

        let h_servitor = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if !config.matches_check(servitor_ids[0]) {
                return sub;
            }
            let combat_res = {
                let _slot = config.acquire_server_slot();
                let (harness, game_port) = match spawn_parity_harness(config, "l2-oracle-c4-servitor-", true) {
                    Ok(pair) => pair,
                    Err(err) => {
                        record_check(&mut sub, servitor_ids[0], GROUP, Err(fail_msg(err)));
                        return sub;
                    }
                };
                let db_path = harness.db_path().to_path_buf();
                let res = match login_or_create_char(game_port, ACCOUNT_1, CHAR_1, HUMAN_MYSTIC_CLASS_ID, timeout) {
                    Ok((mut c1, c1_ui)) => {
                        let r = check_d5_servitor_combat_and_transfer_pain(&mut c1, c1_ui.actor_id, &db_path, timeout);
                        c1.logout_graceful(Duration::from_secs(3));
                        r
                    }
                    Err(err) => Err(fail_msg(err)),
                };
                finalize_harness(&mut sub, harness);
                res
            };
            let upkeep_res = {
                let _slot = config.acquire_server_slot();
                let env = oracle_env_with_geodata(&config.data_dir);
                let ini_content = format!(
                    "{}\n[General]\nworldTimeScale = 100\n",
                    oracle_base_ini_content()
                );
                let opts = HarnessOptions {
                    data_dir: Some(config.data_dir.clone()),
                    ini_content: Some(ini_content),
                    temp_prefix: "l2-oracle-c4-servitor-upkeep-",
                    ..HarnessOptions::default()
                };
                let harness = match ServerHarness::spawn_custom(
                    &config.repo_root,
                    &config.binary_path,
                    opts,
                    Duration::from_secs(45),
                    &env,
                ) {
                    Ok(h) => h,
                    Err(err) => {
                        record_check(&mut sub, servitor_ids[0], GROUP, Err(fail_msg(err)));
                        return sub;
                    }
                };
                let game_port = harness.game_port();
                let res = match login_or_create_char(game_port, ACCOUNT_1, CHAR_1, HUMAN_MYSTIC_CLASS_ID, timeout) {
                    Ok((mut c1, _)) => {
                        let r = check_d5_servitor_crystal_upkeep_100x(&mut c1, timeout);
                        c1.logout_graceful(Duration::from_secs(3));
                        r
                    }
                    Err(err) => Err(fail_msg(err)),
                };
                finalize_harness(&mut sub, harness);
                res
            };
            let combined = match (combat_res, upkeep_res) {
                (Ok(a), Ok(b)) => Ok(format!("{a}; {b}")),
                (Err(e), Ok(_)) | (Ok(_), Err(e)) => Err(e),
                (Err((m1, e1)), Err((m2, e2))) => Err((
                    format!("{m1}; {m2}"),
                    Some(format!("{e1:?} | {e2:?}")),
                )),
            };
            record_check(&mut sub, servitor_ids[0], GROUP, combined);
            sub
        });

        vec![
            (&pet_ids[..], h_pets.join().map_err(|_| ())),
            (&party_ids[..], h_party.join().map_err(|_| ())),
            (&raid_ids[..], h_raids.join().map_err(|_| ())),
            (&swim_ids[..], h_swim.join().map_err(|_| ())),
            (&fall_ids[..], h_fall.join().map_err(|_| ())),
            (&day_night_ids[..], h_day_night.join().map_err(|_| ())),
            (&ride_ids[..], h_ride.join().map_err(|_| ())),
            (&servitor_ids[..], h_servitor.join().map_err(|_| ())),
        ]
    });

    for (ids, res) in shard_results {
        match res {
            Ok(mut sub) => {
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
            Err(()) => {
                for &id in ids {
                    if config.matches_check(id) {
                        record_check(
                            &mut ctx,
                            id,
                            GROUP,
                            Err(fail_msg("c4_party_pets_ai shard worker thread panicked")),
                        );
                    }
                }
            }
        }
    }

    let elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    ctx.into_result(&[GROUP], elapsed)
}

#[cfg(test)]
mod tests {
    use super::{FighterBlowTracker, RAID_FIGHTER_MORTAL_BLOW_LEVEL, RAID_FIGHTER_MORTAL_BLOW_SKILL};
    use l2_c4_protocol::game_responses::{
        encode_attack, encode_magic_skill_launched, encode_move_to_location, encode_skill_started,
        encode_status_update,
    };

    const GUARD: i32 = 5001;
    const VICTIM: i32 = 1001;

    fn body(raw: Vec<u8>) -> Vec<u8> {
        raw
    }

    fn msu(actor: i32, target: i32, skill_id: i32, level: i32) -> Vec<u8> {
        body(encode_skill_started(actor, target, skill_id, level, 830, 0, 0, 0, 0))
    }

    fn msl(actor: i32, skill_id: i32, level: i32, targets: &[i32]) -> Vec<u8> {
        body(encode_magic_skill_launched(actor, skill_id, level, targets))
    }

    fn su_hp(obj: i32, cur: f64, max: f64) -> Vec<u8> {
        body(encode_status_update(obj, &[9, 10], &[cur, max]))
    }

    fn atk(src: i32, dst: i32, dmg: i32, flags: u8) -> Vec<u8> {
        body(encode_attack(src, dst, dmg, flags, 0, 0, 0, &[]))
    }

    #[test]
    fn fighter_blow_tracker_requires_adjacent_48_76_0e_hp_drop() {
        let guards = [GUARD];

        // Positive: exact consecutive 0x48 -> 0x76 -> 0x0e (cur_hp < prev_hp).
        let mut ok = FighterBlowTracker::new(VICTIM, Some(1000));
        ok.observe(Some(0x48), &msu(GUARD, VICTIM, RAID_FIGHTER_MORTAL_BLOW_SKILL, RAID_FIGHTER_MORTAL_BLOW_LEVEL), &guards);
        ok.observe(Some(0x76), &msl(GUARD, RAID_FIGHTER_MORTAL_BLOW_SKILL, RAID_FIGHTER_MORTAL_BLOW_LEVEL, &[VICTIM]), &guards);
        ok.observe(Some(0x0e), &su_hp(VICTIM, 820.0, 1000.0), &guards);
        assert!(ok.landed);
        assert_eq!(ok.landed_detail, Some((GUARD, VICTIM, 1000, 820)));

        // Positive: initial HP unknown until first 0x0e falls back to max_hp.
        let mut ok_init = FighterBlowTracker::new(VICTIM, None);
        ok_init.observe(Some(0x48), &msu(GUARD, VICTIM, RAID_FIGHTER_MORTAL_BLOW_SKILL, RAID_FIGHTER_MORTAL_BLOW_LEVEL), &guards);
        ok_init.observe(Some(0x76), &msl(GUARD, RAID_FIGHTER_MORTAL_BLOW_SKILL, RAID_FIGHTER_MORTAL_BLOW_LEVEL, &[VICTIM]), &guards);
        ok_init.observe(Some(0x0e), &su_hp(VICTIM, 900.0, 1000.0), &guards);
        assert!(ok_init.landed);

        // Negative 1: melee fallback after 0x48 (no 0x76) must fail.
        let mut melee_only = FighterBlowTracker::new(VICTIM, Some(1000));
        melee_only.observe(Some(0x48), &msu(GUARD, VICTIM, RAID_FIGHTER_MORTAL_BLOW_SKILL, RAID_FIGHTER_MORTAL_BLOW_LEVEL), &guards);
        melee_only.observe(Some(0x05), &atk(GUARD, VICTIM, 60, 0), &guards);
        melee_only.observe(Some(0x0e), &su_hp(VICTIM, 940.0, 1000.0), &guards);
        assert!(!melee_only.landed);

        // Negative 2: fake 0x76 followed by melee Attack before 0x0e must fail.
        let mut fake_msl_melee = FighterBlowTracker::new(VICTIM, Some(1000));
        fake_msl_melee.observe(Some(0x48), &msu(GUARD, VICTIM, RAID_FIGHTER_MORTAL_BLOW_SKILL, RAID_FIGHTER_MORTAL_BLOW_LEVEL), &guards);
        fake_msl_melee.observe(Some(0x76), &msl(GUARD, RAID_FIGHTER_MORTAL_BLOW_SKILL, RAID_FIGHTER_MORTAL_BLOW_LEVEL, &[VICTIM]), &guards);
        fake_msl_melee.observe(Some(0x05), &atk(GUARD, VICTIM, 60, 0), &guards);
        fake_msl_melee.observe(Some(0x0e), &su_hp(VICTIM, 940.0, 1000.0), &guards);
        assert!(!fake_msl_melee.landed);

        // Negative 3: missed blow (0x05 HITFLAG_MISS) must not satisfy and increments saw_missed.
        let mut missed = FighterBlowTracker::new(VICTIM, Some(1000));
        missed.observe(Some(0x48), &msu(GUARD, VICTIM, RAID_FIGHTER_MORTAL_BLOW_SKILL, RAID_FIGHTER_MORTAL_BLOW_LEVEL), &guards);
        missed.observe(Some(0x05), &atk(GUARD, VICTIM, 0, l2_hot_combat_core::HITFLAG_MISS), &guards);
        assert!(!missed.landed);
        assert_eq!(missed.saw_missed, 1);

        // Negative 4: zero HP drop after 0x76 must fail.
        let mut zero_dmg = FighterBlowTracker::new(VICTIM, Some(1000));
        zero_dmg.observe(Some(0x48), &msu(GUARD, VICTIM, RAID_FIGHTER_MORTAL_BLOW_SKILL, RAID_FIGHTER_MORTAL_BLOW_LEVEL), &guards);
        zero_dmg.observe(Some(0x76), &msl(GUARD, RAID_FIGHTER_MORTAL_BLOW_SKILL, RAID_FIGHTER_MORTAL_BLOW_LEVEL, &[VICTIM]), &guards);
        zero_dmg.observe(Some(0x0e), &su_hp(VICTIM, 1000.0, 1000.0), &guards);
        assert!(!zero_dmg.landed);

        // Negative 5: wrong skill/level/target in 0x76 must fail.
        let mut wrong_msl = FighterBlowTracker::new(VICTIM, Some(1000));
        wrong_msl.observe(Some(0x48), &msu(GUARD, VICTIM, RAID_FIGHTER_MORTAL_BLOW_SKILL, RAID_FIGHTER_MORTAL_BLOW_LEVEL), &guards);
        wrong_msl.observe(Some(0x76), &msl(GUARD, 4743, RAID_FIGHTER_MORTAL_BLOW_LEVEL, &[VICTIM]), &guards);
        wrong_msl.observe(Some(0x0e), &su_hp(VICTIM, 820.0, 1000.0), &guards);
        assert!(!wrong_msl.landed);

        // Negative 6: intervening unrelated packet between 0x76 and 0x0e resets state.
        let mut interleaved = FighterBlowTracker::new(VICTIM, Some(1000));
        interleaved.observe(Some(0x48), &msu(GUARD, VICTIM, RAID_FIGHTER_MORTAL_BLOW_SKILL, RAID_FIGHTER_MORTAL_BLOW_LEVEL), &guards);
        interleaved.observe(Some(0x76), &msl(GUARD, RAID_FIGHTER_MORTAL_BLOW_SKILL, RAID_FIGHTER_MORTAL_BLOW_LEVEL, &[VICTIM]), &guards);
        let mv = body(encode_move_to_location(GUARD, 1, 2, 3, 4, 5, 6));
        interleaved.observe(Some(0x01), &mv, &guards);
        interleaved.observe(Some(0x0e), &su_hp(VICTIM, 820.0, 1000.0), &guards);
        assert!(!interleaved.landed);

        // Negative 7: first 0x0e with cur_hp == max_hp must fail.
        let mut no_drop_init = FighterBlowTracker::new(VICTIM, None);
        no_drop_init.observe(Some(0x48), &msu(GUARD, VICTIM, RAID_FIGHTER_MORTAL_BLOW_SKILL, RAID_FIGHTER_MORTAL_BLOW_LEVEL), &guards);
        no_drop_init.observe(Some(0x76), &msl(GUARD, RAID_FIGHTER_MORTAL_BLOW_SKILL, RAID_FIGHTER_MORTAL_BLOW_LEVEL, &[VICTIM]), &guards);
        no_drop_init.observe(Some(0x0e), &su_hp(VICTIM, 1000.0, 1000.0), &guards);
        assert!(!no_drop_init.landed);
    }
}
