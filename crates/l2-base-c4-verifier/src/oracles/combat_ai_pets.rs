//! Groups 3, 4, 5 live TCP & catalog oracle:
//! - Group 3: `combat_skills_sa_effects`
//! - Group 4: `mob_ai_geodata_doors`
//! - Group 5: `pets_summons_cubics`
//!
//! Zero SQL outcome seeding. Opens SQLite strictly read-only.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use l2_c4_protocol::wire::PacketWriter;
use l2_c4_rules_core::{plan_npc_death_drop, NpcDeathDropCandidate, NpcDeathDropInput};
use l2_geodata_core::{region_x_of, region_y_of, DynamicBarriers, GeodataWorld, LosOutcome, RegionData};
use l2_hot_combat_core::damage_modifiers::{
    race_stat, target_modifier_from_parts, DamageModifierStats, DamageTrait, TargetModifierHit,
};
use l2_hot_combat_core::effects::{residence_regen_rate, EffectStatModifiers};
use l2_hot_combat_core::WeaponKind;
use l2_hot_world_core::npc_ai::{
    decide_npc_combat_action, npc_attack_timed_out, npc_in_attack_range, npc_should_forget_target,
    npc_should_forget_target_3d,
    NpcCombatLoopInput,
};
use l2_siege_core::catalog_data::{CASTLE_DEFS, GLUDIO_DEF};
use l2_stat_core::regen_posture_multiplier;
use l2_world_data::spawn::{decay_failure_policy, effective_corpse_time_ms};
use serde_json::Value;

use crate::oracles::parity_helpers::{admin_restore_mp, admin_spawn_npc, talk_to_npc_at};
use crate::oracles::{
    dir_has_geodata_file, open_db_readonly, oracle_base_ini_content, oracle_env_with_geodata,
    OracleConfig, OracleCtx, OracleModuleResult,
};
use crate::server_harness::{HarnessOptions, ServerHarness};
use crate::smokes::{
    dist_2d, ensure_char, kill_mob, latest_user_info, login_and_read, select_target, wait_for_mob,
};
use crate::wire_client::{
    decode_abnormal_status_entries, decode_door_info, decode_door_status_update, decode_items_list,
    decode_magic_skill_use, decode_npc_info_header, decode_skills_list, decode_speak,
    decode_status_update, decode_system_message, decode_teleport_to_location, decode_user_info,
    C4WireClient, DoorInfoPacket, DoorStatusUpdatePacket,
};

const GROUP_COMBAT: &str = "combat_skills_sa_effects";
const GROUP_AI_GEO: &str = "mob_ai_geodata_doors";
const GROUP_PETS: &str = "pets_summons_cubics";
const ACCOUNT_KILLER: &str = "headless_1";
const CHAR_KILLER: &str = "HeadlessChar1";
const ACCOUNT_IDLE: &str = "headless_2";
const CHAR_IDLE: &str = "HeadlessChar2";
const ACCOUNT_WARLOCK: &str = "headless_3";
const CHAR_WARLOCK: &str = "HeadlessChar3";
const ACCOUNT_REFLECT: &str = "headless_4";
const CHAR_REFLECT: &str = "HeadlessChar4";
const ACCOUNT_SKL_MAGE: &str = "headless_5";
const CHAR_SKL_MAGE: &str = "HeadlessChar5";
const ACCOUNT_SKL_HELPER: &str = "headless_6";
const CHAR_SKL_HELPER: &str = "HeadlessChar6";
const ACCOUNT_SA_ARCHER: &str = "headless_7";
const CHAR_SA_ARCHER: &str = "HeadlessChar7";
const ABNORMAL_MASK_BLEED: u32 = 0x0001;
const WIND_STRIKE_SKILL_ID: i32 = 1177;
const NIGHTMARE_HEAVY_PIECES: [i32; 4] = [374, 2418, 5771, 5783];
const NIGHTMARE_SHIELD_ID: i32 = 2498;
const BLADE_STAKATO_ID: i32 = 794;
// Disjoint from STRONG_MOB_CASES (75_910, 251_361, -8_816) so full-suite checks never contend.
const REFLECT_STAKATO_SPOT: (i32, i32, i32) = (85_271, 245_759, -8_816);
// Disjoint from both STRONG_MOB_CASES and REFLECT_STAKATO_SPOT.
const BLEED_STAKATO_SPOT: (i32, i32, i32) = (76_807, 255_374, -8_816);
const ABYSSAL_JEWEL_ID: i32 = 5165;
const ABYSSAL_JEWEL_SPOT: (i32, i32, i32) = (-81_247, 75_607, -3_360);
const BASE_HOMUNKULUS_ID: i32 = 84;
const SA_HOMUNKULUS_ACUMEN_ID: i32 = 6313;
const BASE_NOBLE_ELVEN_BOW_ID: i32 = 285;
const SA_CHEAP_SHOT_BOW_ID: i32 = 4818;
const BASE_DE_LONG_BOW_ID: i32 = 284;
const SA_MISER_BOW_ID: i32 = 4827;
// Innate on-crit chance: 100 bleed weapon (3005-1); <100% SA trigger gating is covered by oncast 7711->1035 (chance: 50).
const ONCRIT_CURSED_MAINGAUCHE_ID: i32 = 1660;
const C_ARROW_ID: i32 = 1342;
const B_ARROW_ID: i32 = 1343;
const B_SOULSHOT_ID: i32 = 1465;
const GREMLIN_TEMPLATE_ID: i32 = 5198;
const GREMLIN_FRESH_EXP: i64 = 29;
const GREMLIN_FRESH_SP: i64 = 2;
const POWER_STRIKE_SKILL_ID: i32 = 3;
const SOULSHOT_NG_ID: i32 = 1835;
const SOULSHOT_NG_SKILL_ID: i32 = 2039;
const SUMMON_TYPE_SERVITOR: i32 = 1;
const SUMMON_TYPE_PET: i32 = 2;
const CRYSTAL_D_ID: i32 = 1458;
const WOLF_COLLAR_ID: i32 = 2375;
const WOLF_NPC_ID: i32 = 12_077;
const STORM_CUBIC_NPC_ID: i16 = 1;
const SA_CLUB_OF_NATURE_MENTAL_SHIELD_ID: i32 = 7711;
const MENTAL_SHIELD_SKILL_ID: i32 = 1035;
const NG_DAGGER_SWORD_BREAKER_ID: i32 = 219;
const NG_BLUNT_IRON_HAMMER_ID: i32 = 87;
const STONE_GIANT_ID: i32 = 378; // lv 13, 4274:1 bluntWpnVuln=1.1x + 4273:2 daggerWpnVuln=0.7x (ratio ~1.57x)
const STONE_GIANT_SPOT: (i32, i32, i32) = (42_568, 246_887, -6_513);
const RING_IDS: [i32; 3] = [116, 875, 876];
const EARRING_IDS: [i32; 3] = [112, 113, 114];
const HOSTILE_MOB_ID: i32 = 12; // Gora Werewolf lv 16
const HOSTILE_MOB_SPOT: (i32, i32, i32) = (-74_814, 94_702, -3_731);
const STRONG_MOB_CASES: [(i32, &str, (i32, i32, i32), u32); 3] = [
    (927, "0.5x", (-26_437, 97_960, -3_727), 407),
    (794, "2x", (75_910, 251_361, -8_816), 3186),
    (5165, "9x", (-81_247, 75_607, -3_360), 27_486),
];
const ACCOUNT_GEO: &str = "headless_geo";
const CHAR_GEO: &str = "HeadlessGeo";
const ACCOUNT_AI: &str = "headless_ai";
const CHAR_AI: &str = "HeadlessAi";
const GLUDIO_CASTLE_DOOR_ID: i32 = 19_210_001; // GLUDIO_DEF.doors[0]
const GLUDIO_CASTLE_DOOR_2_ID: i32 = 19_210_002; // GLUDIO_DEF.doors[1]
const GLUDIO_CASTLE_DOOR_SPOT: (i32, i32, i32) = (-18_416, 113_065, -2_787);
const GLUDIO_CASTLE_DOOR_2_X: i32 = -18_284;
const GLUDIO_CASTLE_DOOR_MAX_Y: i32 = 113_071;
const GLUDIO_CHAMBERLAIN_ID: i32 = 12_252;
const GLUDIO_CHAMBERLAIN_SPOT: (i32, i32, i32) = (-18_184, 108_816, -2_480);
const GRAND_MASTER_BITZ_ID: i32 = 7026;
const GRAND_MASTER_BITZ_SPOT: (i32, i32, i32) = (-83_326, 242_964, -3_718);
const COLOSSEUM_DOOR_ID: i32 = 24_190_001;
const COLOSSEUM_DOOR_SPOT: (i32, i32, i32) = (147_086, 46_721, -3_289);
const CRUMA_DOOR_ID: i32 = 20_210_001;
const CRUMA_DOOR_SPOT: (i32, i32, i32) = (17_624, 112_427, -6_456);
const SYSMSG_CANT_SEE_TARGET: i32 = 181;
const ANT_CLAN_SPOT: (i32, i32, i32) = (-17_900, 178_500, -5_385);
const ANT_CLAN_IDS: [i32; 3] = [82, 84, 86];
const SKELETON_INFANTRY_ID: i32 = 515; // Skeleton clan, helpRadius=300, passive, Lv16 (all-time)
const RUIN_IMP_ID: i32 = 506; // Demonic clan, helpRadius=300, passive, Lv17 (all-time)
const SHIELD_SKELETON_ID: i32 = 514; // Skeleton clan, helpRadius=300, passive, Lv15 (all-time)
const MIXED_CLAN_SPOT: (i32, i32, i32) = (-17_702, 147_444, -3_752);
const EVIL_EYE_ID: i32 = 426;
const EVIL_EYE_SPOT: (i32, i32, i32) = (-28_800, -102_500, -3_050);
const PAN_DRYAD_RB_ID: i32 = 10_019;
const PAN_DRYAD_SPOT: (i32, i32, i32) = (7_352, 169_433, -3_172);
const SUMMON_KAT_SKILL_ID: i32 = 1111;
const SUMMON_STORM_CUBIC_SKILL_ID: i32 = 10;
const ACTION_SUMMON_FOLLOW_STOP: i32 = 21;
const ACTION_SUMMON_UNSUMMON: i32 = 52;
const ATTR_CUR_HP: i32 = 9;
const ATTR_MAX_HP: i32 = 10;

fn count_infinity_reflect_skill_entries(source: &str) -> usize {
    // Strip // and /* */ comments and #[cfg(test)] tail while preserving string literals
    // ("reflectSkillPhysic" / "reflectSkillMagic").
    let code = source.split("#[cfg(test)]").next().unwrap_or(source);
    let chars: Vec<char> = code.chars().collect();
    let mut cleaned = String::with_capacity(code.len());
    let mut i = 0usize;
    let mut in_str = false;
    while i < chars.len() {
        let ch = chars[i];
        if in_str {
            cleaned.push(ch);
            if ch == '\\' && i + 1 < chars.len() {
                cleaned.push(chars[i + 1]);
                i += 2;
                continue;
            }
            if ch == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            in_str = true;
            cleaned.push('"');
            i += 1;
            continue;
        }
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                if chars[i] == '\n' {
                    cleaned.push('\n');
                }
                i += 1;
            }
            i = (i + 2).min(chars.len());
            continue;
        }
        cleaned.push(ch);
        i += 1;
    }
    cleaned
        .lines()
        .filter(|line| {
            line.contains("SkillData {")
                && (line.contains("\"reflectSkillPhysic\"") || line.contains("\"reflectSkillMagic\""))
        })
        .count()
}

fn read_expected_reflect_count(repo_root: &Path) -> Result<usize, String> {
    let path = repo_root
        .join("verification")
        .join("c4")
        .join("oracle-vectors")
        .join("effects.json");
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
    let val: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("Failed parsing {}: {e}", path.display()))?;
    let vectors = val
        .get("vectors")
        .and_then(Value::as_array)
        .ok_or_else(|| "effects.json missing vectors array".to_string())?;
    for v in vectors {
        if v.get("ruleId").and_then(Value::as_str) == Some("effect.damage_reflection")
            && v.get("inputs")
                .and_then(|i| i.get("audit"))
                .and_then(Value::as_str)
                == Some("reflect stat entries")
        {
            if let Some(n) = v
                .get("expected")
                .and_then(|e| e.get("equipmentReflectSkillEntryCount"))
                .and_then(Value::as_u64)
            {
                return usize::try_from(n)
                    .map_err(|_| format!("equipmentReflectSkillEntryCount overflow: {n}"));
            }
        }
    }
    Err("effect.damage_reflection reflect-source-audit vector not found".to_string())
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

fn send_change_wait_type(
    client: &mut C4WireClient,
    wait_type: i32,
) -> Result<(), String> {
    let mut w = PacketWriter::new(0x1d);
    w.write_d(wait_type);
    client.send_packet(w)
}

fn send_action_use(client: &mut C4WireClient, action_id: i32) -> Result<(), String> {
    let mut w = PacketWriter::new(0x45);
    w.write_d(action_id);
    w.write_d(0);
    w.write_c(0);
    client.send_packet(w)
}

fn send_purchase(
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
        ids.push(i32::from_le_bytes([
            body[off + 6],
            body[off + 7],
            body[off + 8],
            body[off + 9],
        ]));
    }
    Ok((list_id, ids))
}

fn admin_shop_buy(
    client: &mut C4WireClient,
    category: &str,
    self_id: i32,
    amount: i32,
    timeout: Duration,
) -> Result<(), String> {
    let seq_list = client.next_seq();
    client.bypass(&format!("admin-shop {category}"))?;
    let pkt = client.wait_packet(seq_list, timeout, |p| p.opcode == Some(0x11))?;
    let (list_id, ids) = decode_purchase_list_ids(&pkt.body)?;
    if !ids.contains(&self_id) {
        return Err(format!(
            "admin-shop '{category}' did not expose item {self_id} (count={})",
            ids.len()
        ));
    }
    let seq_buy = client.next_seq();
    send_purchase(client, list_id, self_id, amount)?;
    client.wait_packet(seq_buy, timeout, |p| p.opcode == Some(0x1b))?;
    Ok(())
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

fn decode_attack_header(body: &[u8]) -> Option<(i32, i32, i32, u8)> {
    if body.len() < 14 || body[0] != 0x05 {
        return None;
    }
    let src_id = i32::from_le_bytes([body[1], body[2], body[3], body[4]]);
    let dest_id = i32::from_le_bytes([body[5], body[6], body[7], body[8]]);
    let dmg = i32::from_le_bytes([body[9], body[10], body[11], body[12]]);
    let flags = body[13];
    Some((src_id, dest_id, dmg, flags))
}

fn decode_pet_info_header(body: &[u8]) -> Option<(i32, i32, i32)> {
    if body.len() < 13 || body[0] != 0xb1 {
        return None;
    }
    let summon_type = i32::from_le_bytes([body[1], body[2], body[3], body[4]]);
    let object_id = i32::from_le_bytes([body[5], body[6], body[7], body[8]]);
    let npc_id = i32::from_le_bytes([body[9], body[10], body[11], body[12]]).wrapping_sub(1_000_000);
    Some((summon_type, object_id, npc_id))
}

fn decode_delete_object_id(body: &[u8]) -> Option<i32> {
    if body.len() < 5 || body[0] != 0x12 {
        return None;
    }
    Some(i32::from_le_bytes([body[1], body[2], body[3], body[4]]))
}

#[cfg(test)]
fn decode_door_info_id(body: &[u8]) -> Option<(i32, i32)> {
    if body.len() < 9 || body[0] != 0x4c {
        return None;
    }
    let obj_id = i32::from_le_bytes([body[1], body[2], body[3], body[4]]);
    let door_id = i32::from_le_bytes([body[5], body[6], body[7], body[8]]);
    Some((obj_id, door_id))
}

#[cfg(test)]
fn decode_door_info_open(body: &[u8]) -> Option<bool> {
    if body.len() < 21 || body[0] != 0x4c {
        return None;
    }
    Some(i32::from_le_bytes([body[17], body[18], body[19], body[20]]) == 0)
}

fn decode_move_to_location_dest(body: &[u8]) -> Option<(i32, i32, i32, i32)> {
    if body.len() < 17 || body[0] != 0x01 {
        return None;
    }
    let obj_id = i32::from_le_bytes([body[1], body[2], body[3], body[4]]);
    let to_x = i32::from_le_bytes([body[5], body[6], body[7], body[8]]);
    let to_y = i32::from_le_bytes([body[9], body[10], body[11], body[12]]);
    let to_z = i32::from_le_bytes([body[13], body[14], body[15], body[16]]);
    Some((obj_id, to_x, to_y, to_z))
}

fn decode_npc_info_abnormal_mask(body: &[u8]) -> Option<(i32, u32)> {
    if body.first().copied() != Some(0x16) || body.len() < 120 {
        return None;
    }
    let read_i32 = |pos: &mut usize| -> Option<i32> {
        let b = body.get(*pos..*pos + 4)?;
        *pos += 4;
        Some(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let read_utf16_nul = |pos: &mut usize| -> Option<()> {
        while *pos + 1 < body.len() {
            let ch = u16::from_le_bytes([body[*pos], body[*pos + 1]]);
            *pos += 2;
            if ch == 0 {
                return Some(());
            }
        }
        None
    };
    let mut pos = 1usize;
    let obj_id = read_i32(&mut pos)?;
    // Match decode_npc_info: 17 ints + 4 f64 + 3 ints + 5 bytes before name/title.
    pos = pos.checked_add(17 * 4 + 4 * 8 + 3 * 4 + 5)?;
    read_utf16_nul(&mut pos)?; // name
    read_utf16_nul(&mut pos)?; // title
    pos = pos.checked_add(3 * 4)?; // 3 reserved dwords before abnormal_mask
    let mask = u32::from_ne_bytes(read_i32(&mut pos)?.to_ne_bytes());
    Some((obj_id, mask))
}

fn latest_item_count(client: &C4WireClient, self_id: i32) -> Result<i64, String> {
    let pkt = client
        .packet_log()
        .iter()
        .rev()
        .find(|p| p.opcode == Some(0x1b))
        .ok_or_else(|| "missing ItemsList (0x1b)".to_string())?;
    let il = decode_items_list(&pkt.body)
        .map_err(|e| format!("decode ItemsList (0x1b): {e:?}"))?;
    Ok(il
        .items
        .iter()
        .filter(|it| it.item_id == self_id)
        .map(|it| i64::from(it.amount))
        .sum())
}

fn latest_user_cast_spd(client: &C4WireClient) -> Option<i32> {
    client
        .packet_log()
        .iter()
        .rev()
        .find(|p| p.opcode == Some(0x04))
        .and_then(|p| decode_user_info(&p.body).ok())
        .map(|ui| ui.cast_spd)
}

fn latest_status_attr(client: &C4WireClient, from_seq: u64, object_id: i32, attr: i32) -> Option<i32> {
    client
        .packets_from(from_seq)
        .filter(|p| p.opcode == Some(0x0e))
        .filter_map(|p| decode_status_update(&p.body).ok())
        .filter(|su| su.object_id == object_id)
        .filter_map(|su| su.attrs.into_iter().find(|&(k, _)| k == attr).map(|(_, v)| v as i32))
        .last()
}

fn equip_item_by_self_id(
    client: &mut C4WireClient,
    db_path: &Path,
    char_name: &str,
    self_id: i32,
    timeout: Duration,
) -> Result<(), String> {
    let obj_id = query_item_obj_id_ro(db_path, char_name, self_id)?;
    let seq = client.next_seq();
    client.use_item(obj_id)?;
    client.wait_packet(seq, timeout, |p| p.opcode == Some(0x1b))?;
    Ok(())
}

fn count_non_adena_items_ro(db_path: &Path, char_name: &str) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    let char_id: i64 = conn
        .query_row(
            "SELECT id FROM characters WHERE name = ?1",
            rusqlite::params![char_name],
            |r| r.get(0),
        )
        .map_err(|e| format!("read-only lookup char '{char_name}': {e}"))?;
    conn.query_row(
        "SELECT COUNT(*) FROM items WHERE characterId = ?1 AND selfId != 57",
        rusqlite::params![char_id],
        |r| r.get(0),
    )
    .map_err(|e| format!("read-only count non-adena items '{char_name}': {e}"))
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

fn latest_equipped_ids(client: &C4WireClient) -> Result<Vec<i32>, String> {
    let pkt = client
        .packet_log()
        .iter()
        .rev()
        .find(|p| p.opcode == Some(0x1b))
        .ok_or_else(|| "missing ItemsList (0x1b)".to_string())?;
    let il = decode_items_list(&pkt.body)
        .map_err(|e| format!("decode ItemsList (0x1b) failed: {e:?}"))?;
    let mut ids: Vec<i32> = il
        .items
        .iter()
        .filter(|it| it.equipped)
        .map(|it| it.item_id)
        .collect();
    ids.sort_unstable();
    Ok(ids)
}

fn teleport_and_appear(
    client: &mut C4WireClient,
    x: i32,
    y: i32,
    z: i32,
    timeout: Duration,
) -> Result<u64, String> {
    let actor_id = client.actor_id().ok_or_else(|| "missing actor_id() before teleport".to_string())?;
    let seq = client.next_seq();
    client.bypass(&format!("admin-teleport {x} {y} {z}"))?;
    let tp_pkt = client.wait_packet(seq, timeout, |p| {
        p.opcode == Some(0x28)
            && decode_teleport_to_location(&p.body).is_ok_and(|tp| tp.target_id == actor_id)
    })?;
    let tp = decode_teleport_to_location(&tp_pkt.body)
        .map_err(|e| format!("decode TeleportToLocation (0x28): {e:?}"))?;
    if tp.target_id != actor_id {
        return Err(format!(
            "teleport target_id mismatch: got {} expected {actor_id}",
            tp.target_id
        ));
    }
    if dist_2d(tp.x, tp.y, x, y) > 50.0 {
        return Err(format!(
            "teleport destination mismatch: got ({},{},{}) expected ({x},{y},{z})",
            tp.x, tp.y, tp.z
        ));
    }
    let seq_app = client.next_seq().max(tp_pkt.seq.saturating_add(1));
    client.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30))?;
    client
        .wait_packet(seq_app, timeout, |p| p.opcode == Some(0x04))
        .map_err(|e| format!("Appearing(0x30) after teleport did not return UserInfo(0x04): {e}"))?;
    client.pump(Duration::from_millis(450));
    Ok(tp_pkt.seq.saturating_add(1))
}

fn audit_sa_weapon_catalog(config: &OracleConfig) -> Result<String, String> {
    let vec_doc = read_json_file(
        &config
            .repo_root
            .join("verification")
            .join("c4")
            .join("oracle-vectors")
            .join("sa-sets-enchant.json"),
    )?;
    let vec = rule_vectors(&vec_doc, "sa.weapon_procs")?
        .into_iter()
        .find(|v| v.get("id").and_then(Value::as_str) == Some("sa-proc-audit"))
        .ok_or_else(|| "missing sa-proc-audit vector".to_string())?;
    let exp = vec
        .get("expected")
        .ok_or_else(|| "sa-proc-audit missing expected object".to_string())?;
    let exp_procs = usize::try_from(
        exp.get("procCount")
            .and_then(Value::as_u64)
            .ok_or("missing expected.procCount")?,
    )
    .map_err(|_| "procCount overflow")?;
    let exp_oncrit = usize::try_from(
        exp.get("oncritCount")
            .and_then(Value::as_u64)
            .ok_or("missing expected.oncritCount")?,
    )
    .map_err(|_| "oncritCount overflow")?;
    let exp_oncast = usize::try_from(
        exp.get("oncastCount")
            .and_then(Value::as_u64)
            .ok_or("missing expected.oncastCount")?,
    )
    .map_err(|_| "oncastCount overflow")?;
    let exp_cheap = usize::try_from(
        exp.get("cheapShotCount")
            .and_then(Value::as_u64)
            .ok_or("missing expected.cheapShotCount")?,
    )
    .map_err(|_| "cheapShotCount overflow")?;
    let exp_miser = usize::try_from(
        exp.get("miserCount")
            .and_then(Value::as_u64)
            .ok_or("missing expected.miserCount")?,
    )
    .map_err(|_| "miserCount overflow")?;

    let ws_doc = read_json_file(&config.data_dir.join("Items").join("weapon_sa.json"))?;
    let procs_obj = ws_doc
        .get("procs")
        .and_then(Value::as_object)
        .ok_or_else(|| "weapon_sa.json missing 'procs' object".to_string())?;
    let weapons_obj = ws_doc
        .get("weapons")
        .and_then(Value::as_object)
        .ok_or_else(|| "weapon_sa.json missing 'weapons' object".to_string())?;
    if weapons_obj.is_empty() {
        return Err("weapon_sa.json 'weapons' object is empty".to_string());
    }
    let mut oncrit = 0usize;
    let mut oncast = 0usize;
    let mut cheap = 0usize;
    let mut miser = 0usize;
    for w in weapons_obj.values() {
        if w.get("oncrit").is_some_and(|v| !v.is_null()) {
            oncrit += 1;
        }
        if w.get("oncast").is_some_and(|v| !v.is_null()) {
            oncast += 1;
        }
        if w.get("cheapShot").is_some_and(|v| !v.is_null()) {
            cheap += 1;
        }
        if w.get("miser").is_some_and(|v| !v.is_null()) {
            miser += 1;
        }
    }
    if procs_obj.len() < exp_procs
        || oncrit < exp_oncrit
        || oncast < exp_oncast
        || cheap < exp_cheap
        || miser < exp_miser
    {
        return Err(format!(
            "weapon_sa.json drift: procs={}/{exp_procs} oncrit={oncrit}/{exp_oncrit} oncast={oncast}/{exp_oncast} cheap={cheap}/{exp_cheap} miser={miser}/{exp_miser}",
            procs_obj.len()
        ));
    }
    Ok(format!(
        "weapon_sa.json matched sa-proc-audit (procs={} oncrit={oncrit} oncast={oncast} cheap={cheap} miser={miser})",
        procs_obj.len()
    ))
}

fn is_kat_the_cat_npc_id(npc_id: i32) -> bool {
    matches!(
        npc_id,
        12_006 | 12_007 | 12_008 | 12_175 | 12_176 | 12_344..=12_347 | 12_411..=12_417
    )
}

fn collect_clean_melee_hits_on_mob(
    client: &mut C4WireClient,
    kid: i32,
    mob_id: i32,
    spot: (i32, i32, i32),
    killed_ids: &mut HashSet<i32>,
    needed: usize,
    timeout: Duration,
) -> Result<Vec<i32>, String> {
    let mut hits = Vec::with_capacity(needed);
    let mut active_mob: Option<i32> = None;
    // Track exact packet cursor so coalesced TCP bursts (e.g. [Attack, Attack] or [Attack, Die])
    // are never skipped by calling client.next_seq() inside the loop.
    let mut next_seq: u64 = 0;
    for attempt in 0..24 {
        if hits.len() >= needed {
            break;
        }
        let target_oid = match active_mob {
            Some(oid) => oid,
            None => {
                teleport_and_appear(client, spot.0, spot.1, spot.2, timeout)?;
                let mob = wait_for_mob(client, mob_id, false, killed_ids, 2500.0, timeout)
                    .map_err(|e| format!("wait_for_mob({mob_id}) attempt {attempt}: {e}"))?;
                teleport_and_appear(client, mob.x, mob.y, mob.z, timeout)?;
                select_target(client, mob.object_id, mob.x, mob.y, mob.z, timeout)?;
                next_seq = client.next_seq();
                client.attack(mob.object_id, mob.x, mob.y, mob.z, false)?;
                active_mob = Some(mob.object_id);
                mob.object_id
            }
        };
        let pkt = match client.wait_packet(next_seq, Duration::from_secs(6), |p| {
            decode_attack_header(&p.body).is_some_and(|(s, d, _, _)| s == kid && d == target_oid)
                || (p.opcode == Some(0x06)
                    && p.body.len() >= 5
                    && {
                        let dead_id = i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]);
                        dead_id == target_oid || dead_id == kid
                    })
        }) {
            Ok(p) => p,
            Err(_) => {
                active_mob = None;
                continue;
            }
        };
        next_seq = pkt.seq.saturating_add(1);
        if pkt.opcode == Some(0x06) {
            let dead_id = i32::from_le_bytes([pkt.body[1], pkt.body[2], pkt.body[3], pkt.body[4]]);
            if dead_id == kid {
                return Err(format!("player {kid} died while collecting melee hits on mob {mob_id} (attempt {attempt})"));
            }
            killed_ids.insert(target_oid);
            active_mob = None;
            continue;
        }
        if let Some((_, _, dmg, flags)) = decode_attack_header(&pkt.body) {
            if dmg > 0 && (flags & 0xe0) == 0 && (flags & 0x10) == 0 {
                hits.push(dmg);
            }
        }
    }
    if hits.len() < needed {
        return Err(format!(
            "collected only {}/{needed} clean non-crit/non-miss/non-shield hits on mob {mob_id}: {hits:?}",
            hits.len()
        ));
    }
    Ok(hits)
}

fn audit_strong_type_hp_vectors(config: &OracleConfig) -> Result<usize, String> {
    let doc = read_json_file(
        &config
            .repo_root
            .join("verification")
            .join("c4")
            .join("oracle-vectors")
            .join("npc-strong-type-hp.json"),
    )?;
    let vecs = rule_vectors(&doc, "npc.strong_type_max_hp")?;
    if vecs.is_empty() {
        return Err("npc-strong-type-hp.json has 0 vectors".to_string());
    }
    let mut exec_n = 0usize;
    let mut npc_checked = 0usize;
    let mut source_cache: std::collections::BTreeMap<String, Vec<Value>> =
        std::collections::BTreeMap::new();
    let mut skill_source_cache: std::collections::BTreeMap<String, Vec<Value>> =
        std::collections::BTreeMap::new();
    let mut skill_multipliers: std::collections::BTreeMap<i64, f64> =
        std::collections::BTreeMap::new();
    for v in &vecs {
        if v.get("id").and_then(Value::as_str) == Some("data-audit-all-strong-type-npcs") {
            if let Some(map) = v
                .get("expected")
                .and_then(|e| e.get("skillMultipliers"))
                .and_then(Value::as_object)
            {
                for (k, mv) in map {
                    if let (Ok(sid), Some(mul)) = (k.parse::<i64>(), mv.as_f64()) {
                        skill_multipliers.insert(sid, mul);
                    }
                }
            }
        }
    }
    for v in &vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if id == "data-audit-all-strong-type-npcs" {
            let st_ids: HashSet<i64> = inp
                .get("strongTypeSkillIds")
                .and_then(Value::as_array)
                .ok_or_else(|| format!("{id}: missing strongTypeSkillIds"))?
                .iter()
                .filter_map(Value::as_i64)
                .collect();
            if st_ids.is_empty() {
                return Err(format!("{id}: empty strongTypeSkillIds"));
            }
            let skills_dir = config.data_dir.join("Npcs").join("Skills");
            let mut cat_npcs = HashSet::new();
            let mut cat_rows = 0usize;
            let entries = fs::read_dir(&skills_dir)
                .map_err(|e| format!("{id}: read_dir {}: {e}", skills_dir.display()))?;
            for entry in entries.filter_map(Result::ok) {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                let val = read_json_file(&p)?;
                let Some(arr) = val.as_array() else {
                    continue;
                };
                for r in arr {
                    if let (Some(nid), Some(sid)) = (
                        r.get("npcId").and_then(Value::as_i64),
                        r.get("skillId").and_then(Value::as_i64),
                    ) {
                        if st_ids.contains(&sid) {
                            cat_rows += 1;
                            cat_npcs.insert(nid);
                        }
                    }
                }
            }
            let q_doc = read_json_file(&config.data_dir.join("Pets").join("c4-quest-npcs.json"))?;
            let mut q_npcs = HashSet::new();
            let mut q_rows = 0usize;
            if let Some(arr) = q_doc.get("skills").and_then(Value::as_array) {
                for r in arr {
                    if let (Some(nid), Some(sid)) = (
                        r.get("npcId").and_then(Value::as_i64),
                        r.get("skillId").and_then(Value::as_i64),
                    ) {
                        if st_ids.contains(&sid) {
                            q_rows += 1;
                            q_npcs.insert(nid);
                        }
                    }
                }
            }
            let mut all_npcs = cat_npcs.clone();
            all_npcs.extend(q_npcs.iter().copied());
            let total_rows = cat_rows + q_rows;
            let exp_cat = exp
                .get("catalogStrongNpcCount")
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("{id}: missing catalogStrongNpcCount"))?;
            let exp_q = exp
                .get("questStrongNpcCount")
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("{id}: missing questStrongNpcCount"))?;
            let exp_all = exp
                .get("strongNpcCount")
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("{id}: missing strongNpcCount"))?;
            let exp_rows = exp
                .get("strongTypeBindingRowCount")
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("{id}: missing strongTypeBindingRowCount"))?;
            if (cat_npcs.len() as u64) < exp_cat
                || (q_npcs.len() as u64) < exp_q
                || (all_npcs.len() as u64) < exp_all
                || (total_rows as u64) < exp_rows
            {
                return Err(format!(
                    "{id}: strong-type counts mismatch: cat={}/{exp_cat} quest={}/{exp_q} all={}/{exp_all} rows={total_rows}/{exp_rows}",
                    cat_npcs.len(),
                    q_npcs.len(),
                    all_npcs.len()
                ));
            }
            exec_n += 1;
            continue;
        }
        if inp.get("sourceFiles").is_some() || inp.get("audit").is_some() {
            continue;
        }
        let base = inp
            .get("baseMaxHp")
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("{id}: missing baseMaxHp"))?;
        if let Some(self_id) = inp.get("selfId").and_then(Value::as_i64) {
            let src_rel = inp
                .get("npcSourcePath")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("{id}: missing inputs.npcSourcePath"))?;
            if !source_cache.contains_key(src_rel) {
                let src_val = read_json_file(&config.repo_root.join(src_rel))?;
                let arr = src_val
                    .as_array()
                    .or_else(|| src_val.get("npcs").and_then(Value::as_array))
                    .ok_or_else(|| format!("{src_rel} must be a JSON array or object with 'npcs' array"))?
                    .clone();
                source_cache.insert(src_rel.to_string(), arr);
            }
            let found = source_cache
                .get(src_rel)
                .and_then(|arr| arr.iter().find(|m| m.get("selfId").and_then(Value::as_i64) == Some(self_id)))
                .and_then(|m| {
                    m.get("vitals")
                        .and_then(|v| v.get("maxHp"))
                        .or_else(|| m.get("maxHp"))
                        .and_then(Value::as_f64)
                })
                .ok_or_else(|| format!("{id}: NPC {self_id} missing from {src_rel}"))?;
            if (found - base).abs() > 0.5 {
                return Err(format!("{id}: {src_rel} baseMaxHp={found} != vector baseMaxHp={base}"));
            }
            let want_skills: Vec<i64> = inp
                .get("strongTypeSkillIds")
                .and_then(Value::as_array)
                .ok_or_else(|| format!("{id}: missing inputs.strongTypeSkillIds"))?
                .iter()
                .filter_map(Value::as_i64)
                .collect();
            let skill_paths = inp
                .get("skillSourcePaths")
                .and_then(Value::as_array)
                .ok_or_else(|| format!("{id}: missing inputs.skillSourcePaths"))?;
            let mut bound_skills: HashSet<i64> = HashSet::new();
            for sp_val in skill_paths {
                let raw_rel = sp_val
                    .as_str()
                    .ok_or_else(|| format!("{id}: non-string skillSourcePaths entry"))?;
                let sp_rel = raw_rel.split('#').next().unwrap_or(raw_rel);
                if !skill_source_cache.contains_key(sp_rel) {
                    let sv = read_json_file(&config.repo_root.join(sp_rel))?;
                    let arr = sv
                        .as_array()
                        .or_else(|| sv.get("skills").and_then(Value::as_array))
                        .ok_or_else(|| format!("{sp_rel} must be a JSON array or object with 'skills' array"))?
                        .clone();
                    skill_source_cache.insert(sp_rel.to_string(), arr);
                }
                if let Some(arr) = skill_source_cache.get(sp_rel) {
                    for row in arr {
                        if row.get("npcId").and_then(Value::as_i64) == Some(self_id) {
                            if let Some(sid) = row.get("skillId").and_then(Value::as_i64) {
                                if want_skills.contains(&sid) {
                                    bound_skills.insert(sid);
                                }
                            }
                        }
                    }
                }
            }
            for &sid in &want_skills {
                if !bound_skills.contains(&sid) {
                    return Err(format!("{id}: NPC {self_id} missing strong-type skill {sid} in skillSourcePaths"));
                }
            }
            let mul = inp
                .get("maxHpMul")
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("{id}: missing inputs.maxHpMul"))?;
            let expected_mul_from_skills = want_skills
                .iter()
                .filter_map(|sid| skill_multipliers.get(sid).copied())
                .fold(1.0_f64, |acc, m| acc * m);
            if !skill_multipliers.is_empty() && (expected_mul_from_skills - mul).abs() > 1e-6 {
                return Err(format!(
                    "{id}: maxHpMul={mul} != skillMultipliers product {expected_mul_from_skills} for {want_skills:?}"
                ));
            }
            let add = inp
                .get("maxHpAdd")
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("{id}: missing inputs.maxHpAdd"))?;
            let exp_eff = exp
                .get("effectiveMaxHp")
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("{id}: missing expected.effectiveMaxHp"))?;
            let exp_prod = exp
                .get("product")
                .and_then(Value::as_f64)
                .unwrap_or(found * mul);
            if (exp_prod - found * mul).abs() > 0.5 || ((exp_prod + add).round().max(1.0) - exp_eff).abs() > 0.5 {
                return Err(format!(
                    "{id}: data baseMaxHp={found} * mul={mul} + add={add} inconsistent with expected product={exp_prod} effectiveMaxHp={exp_eff}"
                ));
            }
            npc_checked += 1;
            exec_n += 1;
        }
    }
    if exec_n == 0 || npc_checked == 0 {
        return Err(format!("insufficient npc.strong_type_max_hp catalog entries checked (exec_n={exec_n} npc_checked={npc_checked})"));
    }
    Ok(exec_n)
}

fn damage_mods_from_json(val: &Value) -> Result<DamageModifierStats, String> {
    let obj = val
        .as_object()
        .ok_or_else(|| "damage modifier stats must be an object".to_string())?;
    let mut mods = EffectStatModifiers::default();
    for (k, v) in obj {
        let num = v
            .as_f64()
            .filter(|n| n.is_finite())
            .ok_or_else(|| format!("non-numeric modifier stat {k}={v}"))?;
        mods.apply_stat(k, num);
    }
    Ok(DamageModifierStats::from_modifiers(&mods))
}

fn audit_damage_modifier_vectors(vectors_dir: &Path) -> Result<usize, String> {
    let doc = read_json_file(&vectors_dir.join("damage-modifiers.json"))?;
    let vecs = rule_vectors(&doc, "damage.target_modifiers")?;
    if vecs.is_empty() {
        return Err("0 damage.target_modifiers vectors".to_string());
    }
    let mut exec_n = 0usize;
    for v in &vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if inp.get("audit").is_some() {
            continue;
        }
        let hit_v = inp.get("hit").ok_or_else(|| format!("{id}: missing inputs.hit"))?;
        let exp_mod = exp
            .get("modifier")
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("{id}: missing expected.modifier"))?;
        let target = match inp.get("targetStats") {
            Some(tv) => damage_mods_from_json(tv)?,
            None => DamageModifierStats::default(),
        };
        let attacker = match inp.get("attackerStats") {
            Some(av) => damage_mods_from_json(av)?,
            None => DamageModifierStats::default(),
        };
        let hit = TargetModifierHit {
            magic: hit_v.get("magic").and_then(Value::as_bool).unwrap_or(false),
            skill: hit_v.get("skill").and_then(Value::as_bool).unwrap_or(false),
            trait_name: hit_v.get("trait").and_then(Value::as_str).unwrap_or(""),
            weapon_kind: WeaponKind::from_kind_str(
                hit_v.get("weaponKind").and_then(Value::as_str).unwrap_or(""),
            ),
            race: hit_v.get("race").and_then(Value::as_str).unwrap_or(""),
            undead: hit_v.get("undead").and_then(Value::as_bool).unwrap_or(false),
        };
        let actual = target_modifier_from_parts(
            hit.magic,
            hit.skill,
            DamageTrait::from_trait_name(hit.trait_name),
            hit.weapon_kind,
            race_stat(hit.race),
            hit.undead,
            &target,
            &attacker,
        );
        if (actual - exp_mod).abs() > 1e-6 {
            return Err(format!("{id}: target_modifier={actual} != expected {exp_mod}"));
        }
        exec_n += 1;
    }
    if exec_n == 0 {
        return Err("0 executable damage.target_modifiers vectors".to_string());
    }
    Ok(exec_n)
}

fn audit_regen_vectors(vectors_dir: &Path) -> Result<(usize, f64), String> {
    let doc = read_json_file(&vectors_dir.join("regen.json"))?;
    let vecs = rule_vectors(&doc, "regen.posture_residence")?;
    if vecs.is_empty() {
        return Err("0 regen.posture_residence vectors".to_string());
    }
    let mut seated_mul = None;
    let mut exec_n = 0usize;
    for v in &vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if let Some(want) = exp.get("multiplier").and_then(Value::as_f64) {
            let seated = inp.get("seated").and_then(Value::as_bool).unwrap_or(false);
            let moving = inp.get("moving").and_then(Value::as_bool).unwrap_or(false);
            let walking = inp.get("walking").and_then(Value::as_bool).unwrap_or(false);
            let got = regen_posture_multiplier(seated, moving, walking);
            if (got - want).abs() > 1e-6 {
                return Err(format!("{id}: regen_posture_multiplier={got} != {want}"));
            }
            if id == "posture-seated" {
                seated_mul = Some(got);
            }
            exec_n += 1;
        } else if let Some(want) = exp.get("newHp").and_then(Value::as_f64) {
            let hp = inp.get("hp").and_then(Value::as_f64).ok_or_else(|| format!("{id}: missing hp"))?;
            let max_hp = inp.get("maxHp").and_then(Value::as_f64).ok_or_else(|| format!("{id}: missing maxHp"))?;
            let base_rate = inp.get("baseRate").and_then(Value::as_f64).ok_or_else(|| format!("{id}: missing baseRate"))?;
            let dt = inp.get("dt").and_then(Value::as_f64).ok_or_else(|| format!("{id}: missing dt"))?;
            let seated = inp.get("seated").and_then(Value::as_bool).unwrap_or(false);
            let moving = inp.get("moving").and_then(Value::as_bool).unwrap_or(false);
            let walking = inp.get("walking").and_then(Value::as_bool).unwrap_or(false);
            let got = (hp + base_rate * regen_posture_multiplier(seated, moving, walking) * dt).min(max_hp);
            if (got - want).abs() > 1e-6 {
                return Err(format!("{id}: newHp={got} != {want}"));
            }
            exec_n += 1;
        } else if let Some(want) = exp.get("rate").and_then(Value::as_f64) {
            let base_rate = inp.get("baseRate").and_then(Value::as_f64).ok_or_else(|| format!("{id}: missing baseRate"))?;
            let hall_pct = inp.get("hallPct").and_then(Value::as_f64).ok_or_else(|| format!("{id}: missing hallPct"))?;
            let castle_pct = inp.get("castlePct").and_then(Value::as_f64).ok_or_else(|| format!("{id}: missing castlePct"))?;
            let got = residence_regen_rate(base_rate, hall_pct, castle_pct);
            if (got - want).abs() > 1e-6 {
                return Err(format!("{id}: residence_regen_rate={got} != {want}"));
            }
            exec_n += 1;
        } else if exp.get("value").is_some() || inp.get("audit").is_some() {
            // Revitalize curve / NPC unscaled runtime-absence audit vectors are handled outside pure posture math.
        } else {
            return Err(format!("{id}: unhandled regen.posture_residence vector shape"));
        }
    }
    let mul = seated_mul.ok_or_else(|| "missing posture-seated multiplier vector".to_string())?;
    Ok((exec_n, mul))
}

fn audit_npc_ai_vectors(vectors_dir: &Path) -> Result<usize, String> {
    let doc = read_json_file(&vectors_dir.join("npc-ai.json"))?;
    let vecs = rule_vectors(&doc, "npc.ai.combat_loop")?;
    if vecs.is_empty() {
        return Err("0 npc.ai.combat_loop vectors".to_string());
    }
    let mut exec_n = 0usize;
    for v in &vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if inp.get("source").is_some() {
            continue;
        }
        if let Some(want) = exp.get("forgetTarget").and_then(Value::as_bool) {
            let got = if let (Some(d3), Some(dz)) = (
                inp.get("distance3d").and_then(Value::as_f64),
                inp.get("dz").and_then(Value::as_f64),
            ) {
                npc_should_forget_target_3d(d3, dz)
            } else {
                let dist = inp.get("distance2d").and_then(Value::as_f64).ok_or_else(|| format!("{id}: missing distance2d"))?;
                npc_should_forget_target(dist)
            };
            if got != want {
                return Err(format!("{id}: forgetTarget={got} != {want}"));
            }
            exec_n += 1;
        } else if let Some(want) = exp.get("timeout").and_then(Value::as_bool) {
            let elapsed = inp.get("elapsedMs").and_then(Value::as_u64).ok_or_else(|| format!("{id}: missing elapsedMs"))?;
            let got = npc_attack_timed_out(elapsed);
            if got != want {
                return Err(format!("{id}: npc_attack_timed_out({elapsed})={got} != {want}"));
            }
            exec_n += 1;
        } else if let Some(want) = exp.get("inAttackRange").and_then(Value::as_bool) {
            let d3 = inp.get("dist3d").and_then(Value::as_f64).ok_or_else(|| format!("{id}: missing dist3d"))?;
            let rng = inp.get("atkRange").and_then(Value::as_f64).ok_or_else(|| format!("{id}: missing atkRange"))?;
            let got = npc_in_attack_range(d3, rng);
            if got != want {
                return Err(format!("{id}: npc_in_attack_range({d3},{rng})={got} != {want}"));
            }
            exec_n += 1;
        } else if let Some(want_act) = exp.get("action").and_then(Value::as_str) {
            let in_range = match (
                inp.get("inRange").and_then(Value::as_bool),
                inp.get("dist3d").and_then(Value::as_f64),
                inp.get("atkRange").and_then(Value::as_f64),
            ) {
                (Some(b), _, _) => Some(b),
                (None, Some(d3), Some(r)) => Some(npc_in_attack_range(d3, r)),
                _ => None,
            };
            let loop_in = NpcCombatLoopInput {
                target_valid: inp.get("targetValid").and_then(Value::as_bool).unwrap_or(true),
                target_dead: inp.get("targetDead").and_then(Value::as_bool).unwrap_or(false),
                target_fake_dead: inp.get("targetFakeDead").and_then(Value::as_bool).unwrap_or(false),
                distance_2d: inp.get("distance2d").and_then(Value::as_f64),
                elapsed_ms: inp.get("elapsedMs").and_then(Value::as_u64),
                impaired: inp.get("impaired").and_then(Value::as_bool).unwrap_or(false),
                sees: inp.get("sees").and_then(Value::as_bool),
                in_range,
                straight_walk: inp.get("straightWalk").and_then(Value::as_bool),
            };
            let (got_act, got_nat) = decide_npc_combat_action(&loop_in);
            if got_act != want_act {
                return Err(format!("{id}: decide_npc_combat_action={got_act} != {want_act}"));
            }
            if let Some(want_nat) = exp.get("nativeAction").and_then(Value::as_str) {
                if got_nat != Some(want_nat) {
                    return Err(format!("{id}: nativeAction={got_nat:?} != Some({want_nat})"));
                }
            }
            exec_n += 1;
        } else {
            return Err(format!("{id}: unhandled npc.ai.combat_loop vector shape"));
        }
    }
    if exec_n == 0 {
        return Err("0 executable npc.ai.combat_loop vectors".to_string());
    }
    Ok(exec_n)
}

fn audit_npc_death_drop_vectors(vectors_dir: &Path) -> Result<usize, String> {
    let doc = read_json_file(&vectors_dir.join("npc-death-drop.json"))?;
    let vecs = rule_vectors(&doc, "death.npc_kill_item_drop")?;
    if vecs.is_empty() {
        return Err("0 death.npc_kill_item_drop vectors".to_string());
    }
    let mut exec_n = 0usize;
    for v in &vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if id == "lisvus-config-defaults" {
            // Probe plan_npc_death_drop's internal hardcoded constants (min level, item/equip/weapon drop %).
            let min_excl = exp
                .get("minLevelExclusive")
                .and_then(Value::as_i64)
                .ok_or_else(|| format!("{id}: missing minLevelExclusive"))?;
            let item_pct = exp
                .get("playerRateDropItemPct")
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("{id}: missing playerRateDropItemPct"))?;
            let equip_pct = exp
                .get("playerRateDropEquipPct")
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("{id}: missing playerRateDropEquipPct"))?;
            let weapon_pct = exp
                .get("playerRateDropEquipWeaponPct")
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("{id}: missing playerRateDropEquipWeaponPct"))?;
            let cand_item = [NpcDeathDropCandidate {
                item_id: 1864,
                eligible: true,
                equipped: false,
                is_weapon: false,
            }];
            let cand_equip = [NpcDeathDropCandidate {
                item_id: 875,
                eligible: true,
                equipped: true,
                is_weapon: false,
            }];
            let cand_weapon = [NpcDeathDropCandidate {
                item_id: 87,
                eligible: true,
                equipped: true,
                is_weapon: true,
            }];
            // 1. Level exemption boundary (fixed 100% gate rate to isolate internal min-level constant).
            let lv_exempt = plan_npc_death_drop(&NpcDeathDropInput {
                killer_kind: "npc",
                level: min_excl,
                gm: false,
                mutual_clan_war: false,
                pvp_zone_playable_killer: false,
                festival: false,
                lucky_vs_raid: false,
                player_rate_drop_pct: 100.0,
                player_drop_limit: 3,
                candidates: &cand_item,
                rolls: &[0.0, 0.0],
            });
            if lv_exempt.drop_roll_hit || !lv_exempt.dropped.is_empty() {
                return Err(format!("{id}: internal min-level constant did not exempt level {min_excl}: {lv_exempt:?}"));
            }
            // 2. Internal per-slot drop percentages (probe just below and just above each threshold).
            let cases: [(&str, &[NpcDeathDropCandidate], f64); 3] = [
                ("item", &cand_item, item_pct),
                ("equip", &cand_equip, equip_pct),
                ("weapon", &cand_weapon, weapon_pct),
            ];
            for (label, cands, pct) in cases {
                let below = plan_npc_death_drop(&NpcDeathDropInput {
                    killer_kind: "npc",
                    level: min_excl + 1,
                    gm: false,
                    mutual_clan_war: false,
                    pvp_zone_playable_killer: false,
                    festival: false,
                    lucky_vs_raid: false,
                    player_rate_drop_pct: 100.0,
                    player_drop_limit: 3,
                    candidates: cands,
                    rolls: &[0.0, (pct - 0.01) / 100.0],
                });
                let above = plan_npc_death_drop(&NpcDeathDropInput {
                    killer_kind: "npc",
                    level: min_excl + 1,
                    gm: false,
                    mutual_clan_war: false,
                    pvp_zone_playable_killer: false,
                    festival: false,
                    lucky_vs_raid: false,
                    player_rate_drop_pct: 100.0,
                    player_drop_limit: 3,
                    candidates: cands,
                    rolls: &[0.0, (pct + 0.01) / 100.0],
                });
                if below.dropped.len() != 1 || !above.dropped.is_empty() {
                    return Err(format!(
                        "{id}: internal {label} drop pct drifted from {pct}% (below={:?} above={:?})",
                        below.dropped, above.dropped
                    ));
                }
            }
            exec_n += 1;
            continue;
        }
        let killer_kind = inp
            .get("killerKind")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{id}: missing killerKind"))?;
        let level = inp
            .get("level")
            .and_then(Value::as_i64)
            .ok_or_else(|| format!("{id}: missing level"))?;
        let mut cands = Vec::new();
        if let Some(arr) = inp.get("candidates").and_then(Value::as_array) {
            for c in arr {
                cands.push(NpcDeathDropCandidate {
                    item_id: c.get("itemId").and_then(Value::as_i64).ok_or_else(|| format!("{id}: candidate missing itemId"))?,
                    eligible: c.get("eligible").and_then(Value::as_bool).unwrap_or(true),
                    equipped: c.get("equipped").and_then(Value::as_bool).unwrap_or(false),
                    is_weapon: c.get("isWeapon").and_then(Value::as_bool).unwrap_or(false),
                });
            }
        }
        let mut rolls = Vec::new();
        if let Some(arr) = inp.get("rolls").and_then(Value::as_array) {
            for r in arr {
                rolls.push(r.as_f64().ok_or_else(|| format!("{id}: non-numeric roll {r}"))?);
            }
        }
        let out = plan_npc_death_drop(&NpcDeathDropInput {
            killer_kind,
            level,
            gm: inp.get("gm").and_then(Value::as_bool).unwrap_or(false),
            mutual_clan_war: inp.get("mutualClanWar").and_then(Value::as_bool).unwrap_or(false),
            pvp_zone_playable_killer: inp.get("pvpZonePlayableKiller").and_then(Value::as_bool).unwrap_or(false),
            festival: inp.get("festival").and_then(Value::as_bool).unwrap_or(false),
            lucky_vs_raid: inp.get("luckyVsRaid").and_then(Value::as_bool).unwrap_or(false),
            player_rate_drop_pct: inp
                .get("playerRateDrop")
                .and_then(Value::as_f64)
                .unwrap_or(l2_c4_rules_core::DEFAULT_PLAYER_RATE_DROP_PCT),
            player_drop_limit: usize::try_from(
                inp.get("playerDropLimit")
                    .and_then(Value::as_i64)
                    .unwrap_or(l2_c4_rules_core::DEFAULT_PLAYER_DROP_LIMIT as i64),
            )
                .map_err(|_| format!("{id}: invalid playerDropLimit"))?,
            candidates: &cands,
            rolls: &rolls,
        });
        if exp.get("branch").and_then(Value::as_str) != Some(out.branch)
            || exp.get("dropRollHit").and_then(Value::as_bool) != Some(out.drop_roll_hit)
            || exp.get("rngDraws").and_then(Value::as_u64) != Some(u64::try_from(out.rng_draws).unwrap_or(u64::MAX))
        {
            return Err(format!(
                "{id}: plan_npc_death_drop=({},{},{}) != {exp}",
                out.branch, out.drop_roll_hit, out.rng_draws
            ));
        }
        if let Some(exp_dropped) = exp.get("dropped").and_then(Value::as_array) {
            let mut want_ids: Vec<i64> = Vec::with_capacity(exp_dropped.len());
            for entry in exp_dropped {
                want_ids.push(
                    entry
                        .as_i64()
                        .ok_or_else(|| format!("{id}: non-integer dropped entry {entry}"))?,
                );
            }
            if out.dropped != want_ids {
                return Err(format!("{id}: dropped={:?} != {want_ids:?}", out.dropped));
            }
        }
        exec_n += 1;
    }
    Ok(exec_n)
}

fn decode_move_to_pawn_ids(body: &[u8]) -> Option<(i32, i32)> {
    if body.len() < 9 || body[0] != 0x60 {
        return None;
    }
    Some((
        i32::from_le_bytes([body[1], body[2], body[3], body[4]]),
        i32::from_le_bytes([body[5], body[6], body[7], body[8]]),
    ))
}

fn decode_pet_delete(body: &[u8]) -> Option<(i32, i32)> {
    if body.len() < 9 || body[0] != 0xb6 {
        return None;
    }
    Some((
        i32::from_le_bytes([body[1], body[2], body[3], body[4]]),
        i32::from_le_bytes([body[5], body[6], body[7], body[8]]),
    ))
}

fn decode_skill_started_header(body: &[u8]) -> Option<(i32, i32)> {
    if body.len() < 13 || body[0] != 0x48 {
        return None;
    }
    Some((
        i32::from_le_bytes([body[1], body[2], body[3], body[4]]),
        i32::from_le_bytes([body[9], body[10], body[11], body[12]]),
    ))
}

fn decode_stop_move_id(body: &[u8]) -> Option<i32> {
    if body.len() < 5 || body[0] != 0x47 {
        return None;
    }
    Some(i32::from_le_bytes([body[1], body[2], body[3], body[4]]))
}

fn audit_corpse_decay_vectors(vectors_dir: &Path) -> Result<usize, String> {
    let doc = read_json_file(&vectors_dir.join("spawn-respawn.json"))?;
    let vecs = rule_vectors(&doc, "spawn.corpse_decay")?;
    if vecs.is_empty() {
        return Err("0 spawn.corpse_decay vectors".to_string());
    }
    let mut exec_n = 0usize;
    for v in &vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if let Some(want_ms) = exp.get("corpseTimeMs").and_then(Value::as_u64) {
            let tmpl_ms = inp
                .get("templateMs")
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("{id}: missing templateMs"))?;
            let sweepable = inp
                .get("sweepable")
                .and_then(Value::as_bool)
                .ok_or_else(|| format!("{id}: missing sweepable"))?;
            let got = effective_corpse_time_ms(tmpl_ms, sweepable);
            if got != want_ms {
                return Err(format!("{id}: effective_corpse_time_ms={got} != {want_ms}"));
            }
            exec_n += 1;
        } else if let Some(want_act) = exp.get("action").and_then(Value::as_str) {
            let failures = inp
                .get("failures")
                .and_then(Value::as_i64)
                .ok_or_else(|| format!("{id}: missing failures"))?;
            let want_delay = exp
                .get("retryDelayMs")
                .and_then(Value::as_i64)
                .ok_or_else(|| format!("{id}: missing retryDelayMs"))?;
            let (got_act, got_delay) = decay_failure_policy(failures);
            if got_act != want_act || got_delay != want_delay {
                return Err(format!(
                    "{id}: decay_failure_policy({failures})=({got_act},{got_delay}) != ({want_act},{want_delay})"
                ));
            }
            exec_n += 1;
        } else if inp.get("source").is_some() {
            let want_retry = exp
                .get("retryDelayMs")
                .and_then(Value::as_i64)
                .ok_or_else(|| format!("{id}: missing retryDelayMs"))?;
            let want_max = exp
                .get("maxDecayFailures")
                .and_then(Value::as_i64)
                .ok_or_else(|| format!("{id}: missing maxDecayFailures"))?;
            if decay_failure_policy(want_max.saturating_sub(1)).1 != want_retry
                || decay_failure_policy(want_max).0 != "discard"
            {
                return Err(format!("{id}: decay policy constants mismatch"));
            }
            exec_n += 1;
        } else {
            return Err(format!("{id}: unhandled spawn.corpse_decay vector shape"));
        }
    }
    if exec_n == 0 {
        return Err("0 executable spawn.corpse_decay vectors".to_string());
    }
    Ok(exec_n)
}

fn audit_goe_barrier_vectors(vectors_dir: &Path, data_dir: &Path) -> Result<usize, String> {
    let doors_doc = read_json_file(&data_dir.join("World").join("garden_of_eva_doors.json"))?;
    let doors_arr = doors_doc
        .get("doors")
        .and_then(Value::as_array)
        .ok_or_else(|| "garden_of_eva_doors.json missing doors[]".to_string())?;
    let mut doors = Vec::with_capacity(doors_arr.len());
    for d in doors_arr {
        let bd = d.get("bounds").and_then(Value::as_object).ok_or_else(|| "door missing bounds".to_string())?;
        let get = |k: &str| bd.get(k).and_then(Value::as_f64).ok_or_else(|| format!("door bounds missing {k}"));
        doors.push([get("minX")?, get("minY")?, get("minZ")?, get("maxX")?, get("maxY")?, get("maxZ")?]);
    }
    let doc = read_json_file(&vectors_dir.join("geodata-barriers.json"))?;
    let vecs = rule_vectors(&doc, "geodata.barrier_garden_of_eva")?;
    let mut exec_n = 0usize;
    for v in &vecs {
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inp = v.get("inputs").ok_or_else(|| format!("{id}: missing inputs"))?;
        let exp = v.get("expected").ok_or_else(|| format!("{id}: missing expected"))?;
        if inp.get("source").is_some() {
            continue;
        }
        let state = inp.get("state").and_then(Value::as_i64).ok_or_else(|| format!("{id}: missing state"))?;
        let pt = |k: &str| -> Result<(f64, f64, f64), String> {
            let p = inp.get(k).ok_or_else(|| format!("{id}: missing {k}"))?;
            Ok((
                p.get("x").and_then(Value::as_f64).ok_or_else(|| format!("{id}: {k}.x"))?,
                p.get("y").and_then(Value::as_f64).ok_or_else(|| format!("{id}: {k}.y"))?,
                p.get("z").and_then(Value::as_f64).ok_or_else(|| format!("{id}: {k}.z"))?,
            ))
        };
        let from = pt("from")?;
        let to = pt("to")?;
        let z_str = format!("{:.0}", from.2);
        let z = z_str.parse::<i16>().map_err(|_| format!("{id}: z out of i16: {}", from.2))?;
        let zb = z.to_le_bytes();
        let mut world = GeodataWorld::new();
        for (px, py) in [(from.0, from.1), (to.0, to.1)] {
            let rx = region_x_of(format!("{px:.0}").parse::<i32>().map_err(|_| format!("{id}: px"))?);
            let ry = region_y_of(format!("{py:.0}").parse::<i32>().map_err(|_| format!("{id}: py"))?);
            let region = std::sync::Arc::new(
                RegionData::new(vec![0i32; 65536], vec![0u8, zb[0], zb[1]])
                    .map_err(|e| format!("{id}: RegionData({rx},{ry}): {e}"))?,
            );
            world
                .register_shared_region(rx, ry, region)
                .map_err(|e| format!("{id}: register_shared_region({rx},{ry}): {e}"))?;
        }
        world
            .set_garden_of_eva_doors(doors.clone())
            .map_err(|e| format!("set_garden_of_eva_doors: {e}"))?;
        let barriers = DynamicBarriers {
            garden_closed: state == 1,
            siege_masks: &[],
            clan_hall_closed_mask: 0,
        };
        match world.has_line_of_sight(from.0, from.1, from.2, to.0, to.1, to.2, barriers) {
            LosOutcome::Result(clear) => {
                let want_blocked = exp.get("blocked").and_then(Value::as_bool).ok_or_else(|| format!("{id}: missing expected.blocked"))?;
                if (!clear) != want_blocked {
                    return Err(format!("{id}: blocked={} != {want_blocked}", !clear));
                }
                exec_n += 1;
            }
            LosOutcome::NeedRegion(rx, ry) => return Err(format!("{id}: LOS needed region {rx}_{ry}")),
        }
    }
    if exec_n == 0 {
        return Err("0 executable geodata.barrier_garden_of_eva vectors".to_string());
    }
    Ok(exec_n)
}

fn ensure_char_with_class(
    game_port: u16,
    account: &str,
    name: &str,
    race: i32,
    class_id: i32,
    timeout: Duration,
) -> Result<(), String> {
    let (mut client, info) =
        C4WireClient::connect_direct_zero_auth("127.0.0.1", game_port, account, timeout)?;
    if info.chars.is_empty() {
        let _ = client.create_char(name, race, 0, class_id, 0, 0, 0, timeout)?;
    }
    client.close_now();
    Ok(())
}

fn open_admin_panel(client: &mut C4WireClient, timeout: Duration) -> Result<(), String> {
    let seq = client.next_seq();
    client.say(".admin", 0, None)?;
    let html_pkt = client.wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))?;
    client.wait_packet(html_pkt.seq.saturating_add(1), timeout, |p| p.opcode == Some(0x25))?;
    Ok(())
}

fn latest_user_p_atk(client: &C4WireClient) -> Option<i32> {
    client
        .packet_log()
        .iter()
        .rev()
        .find(|p| p.opcode == Some(0x04))
        .and_then(|p| decode_user_info(&p.body).ok())
        .map(|ui| ui.p_atk)
}

fn query_item_amount_ro(db_path: &Path, char_name: &str, self_id: i32) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COALESCE(SUM(i.amount), 0) FROM items i \
         JOIN characters c ON c.id = i.characterId \
         WHERE c.name = ?1 AND i.selfId = ?2 AND i.equipped = 0",
        rusqlite::params![char_name, self_id],
        |r| r.get(0),
    )
    .map_err(|e| format!("read-only item sum '{char_name}' selfId={self_id}: {e}"))
}

fn decode_pet_status_show_id(body: &[u8]) -> Option<i32> {
    if body.len() < 5 || body[0] != 0xb0 {
        return None;
    }
    Some(i32::from_le_bytes([body[1], body[2], body[3], body[4]]))
}

fn lookup_summon_skill_crystal_cost(
    data_dir: &Path,
    skill_id: i32,
    skill_level: i32,
) -> Result<i64, String> {
    let path = data_dir.join("Skills").join("Active").join("active.json");
    let raw = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let skills: Vec<Value> =
        serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", path.display()))?;
    let skill = skills
        .iter()
        .find(|s| s.get("selfId").and_then(Value::as_i64) == Some(i64::from(skill_id)))
        .ok_or_else(|| format!("skill {skill_id} not found in active.json"))?;
    let levels = skill
        .get("levels")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("skill {skill_id} missing levels array"))?;
    let lv = levels
        .iter()
        .find(|l| l.get("level").and_then(Value::as_i64) == Some(i64::from(skill_level)))
        .ok_or_else(|| format!("skill {skill_id} level {skill_level} not found in active.json"))?;
    let item_count = lv
        .get("itemCount")
        .and_then(Value::as_i64)
        .ok_or_else(|| format!("skill {skill_id} lv {skill_level} missing itemCount"))?;
    Ok(item_count)
}

fn wait_for_servitor_spawn(
    client: &mut C4WireClient,
    seq: u64,
    skill_id: i32,
) -> Result<(i32, i32), String> {
    let deadline = Instant::now() + Duration::from_secs(22);
    let mut pet_info: Option<(i32, i32)> = None;
    let mut npc_info: Option<(i32, i32)> = None;
    let mut saw_show = false;
    while Instant::now() < deadline {
        let _ = client.poll_packet(Duration::from_millis(150));
        if pet_info.is_none() {
            pet_info = client.packets_from(seq).find_map(|p| {
                decode_pet_info_header(&p.body)
                    .filter(|&(t, _, _)| t == SUMMON_TYPE_SERVITOR)
                    .map(|(_, oid, nid)| (oid, nid))
            });
        }
        if npc_info.is_none() {
            npc_info = client.packets_from(seq).find_map(|p| {
                (p.opcode == Some(0x16))
                    .then(|| decode_npc_info_header(&p.body).ok())
                    .flatten()
                    .filter(|n| is_kat_the_cat_npc_id(n.template_id))
                    .map(|n| (n.object_id, n.template_id))
            });
        }
        if !saw_show {
            saw_show = client
                .packets_from(seq)
                .any(|p| decode_pet_status_show_id(&p.body) == Some(SUMMON_TYPE_SERVITOR));
        }
        if pet_info.is_some() && npc_info.is_some() && saw_show {
            break;
        }
    }
    let (p_oid, p_nid) = pet_info.ok_or_else(|| {
        let ops: Vec<Option<u8>> = client.packets_from(seq).map(|p| p.opcode).collect();
        format!("skill {skill_id} missing PetInfo(0xb1, type=1) (ops={ops:02x?})")
    })?;
    let (n_oid, n_nid) = npc_info.ok_or_else(|| {
        let ops: Vec<Option<u8>> = client.packets_from(seq).map(|p| p.opcode).collect();
        format!("skill {skill_id} missing Kat NpcInfo(0x16) (ops={ops:02x?})")
    })?;
    if p_oid != n_oid || p_nid != n_nid || !is_kat_the_cat_npc_id(p_nid) {
        return Err(format!(
            "skill {skill_id} PetInfo/NpcInfo mismatch: pet=({p_oid},{p_nid}) npc=({n_oid},{n_nid})"
        ));
    }
    if !saw_show {
        return Err(format!("skill {skill_id} missing PetStatusShow(0xb0, 1)"));
    }
    Ok((p_oid, p_nid))
}

fn assert_servitor_action_failed(
    client: &mut C4WireClient,
    action_id: i32,
    label: &str,
    timeout: Duration,
) -> Result<(), String> {
    client.pump(Duration::from_millis(80));
    let seq = client.next_seq();
    send_action_use(client, action_id)?;
    client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x25))
        .map_err(|e| format!("{label}: ActionUse({action_id}) did not emit ActionFailed (0x25): {e}"))?;
    Ok(())
}

fn run_servitor_lifecycle(
    config: &OracleConfig,
    game_port: u16,
    db_path: &Path,
    wl: &mut C4WireClient,
    warlock_id: i32,
    timeout: Duration,
) -> Result<String, String> {
    const ACCOUNT_SOBS: &str = "headless_sneg";
    const CHAR_SOBS: &str = "HeadlessSneg";
    const SUMMON_MEW_SKILL_ID: i32 = 1225;
    const ACTION_SUMMON_ATTACK: i32 = 22;
    const ACTION_SUMMON_STOP: i32 = 23;
    const YOUNG_KELTIR_ID: i32 = 545;
    const YOUNG_KELTIR_SPOT: (i32, i32, i32) = (-87_140, 251_482, -3_608);
    const GIRAN_SPOT: (i32, i32, i32) = (83_400, 147_943, -3_404);

    // Prepare fresh Lv40 Warlock with 0 D-crystals; serves for negative controls AND as world observer.
    ensure_char_with_class(game_port, ACCOUNT_SOBS, CHAR_SOBS, 0, 10, timeout)?;
    let (obs_init, _) = login_and_read(game_port, ACCOUNT_SOBS, true, 250, timeout)?;
    let mut obs_slot = Some(obs_init);
    let res = (|| -> Result<String, String> {
        let obs = obs_slot
            .as_mut()
            .ok_or_else(|| "missing servitor observer client".to_string())?;
        open_admin_panel(obs, timeout)?;
        let lvl_seq = obs.next_seq();
        obs.bypass("admin-set-level 40")?;
        obs.wait_packet(lvl_seq, timeout, |p| p.opcode == Some(0x58))?;
        let cc1_seq = obs.next_seq();
        obs.bypass("change-class 11 Wizard")?;
        obs.wait_packet(cc1_seq, timeout, |p| p.opcode == Some(0x58))?;
        let cc2_seq = obs.next_seq();
        obs.bypass("change-class 14 Warlock")?;
        obs.wait_packet(cc2_seq, timeout, |p| p.opcode == Some(0x58))?;
        crate::oracles::parity_helpers::admin_teleport_and_appear(
            obs, GIRAN_SPOT.0, GIRAN_SPOT.1, GIRAN_SPOT.2, timeout,
        )?;
        crate::oracles::parity_helpers::admin_teleport_and_appear(
            wl, GIRAN_SPOT.0, GIRAN_SPOT.1, GIRAN_SPOT.2, timeout,
        )?;

        // 1. Negative controls without an active servitor
        assert_servitor_action_failed(obs, ACTION_SUMMON_FOLLOW_STOP, "no-summon follow/stop", timeout)?;
        assert_servitor_action_failed(obs, ACTION_SUMMON_ATTACK, "no-summon attack", timeout)?;
        assert_servitor_action_failed(obs, ACTION_SUMMON_STOP, "no-summon stop", timeout)?;
        assert_servitor_action_failed(obs, ACTION_SUMMON_UNSUMMON, "no-summon unsummon", timeout)?;

        // 2. Missing D-crystal negative control (0 crystals on obs)
        let obs_crys0 = query_item_amount_ro(db_path, CHAR_SOBS, CRYSTAL_D_ID)?;
        if obs_crys0 != 0 {
            return Err(format!("expected 0 D-crystals on {CHAR_SOBS}, found {obs_crys0}"));
        }
        let seq_nocrys = obs.next_seq();
        obs.skill_use(SUMMON_KAT_SKILL_ID, false, false)?;
        obs.wait_packet(seq_nocrys, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("missing-crystal summon did not return ActionFailed (0x25): {e}"))?;
        obs.pump(Duration::from_millis(150));
        let saw_nocrys_msg = obs.packets_from(seq_nocrys).any(|p| {
            p.opcode == Some(0x4a)
                && decode_speak(&p.body)
                    .is_ok_and(|sp| sp.text.contains("Not enough required items."))
        });
        if !saw_nocrys_msg {
            return Err("missing-crystal summon did not emit 'Not enough required items.' Speak(0x4a)".to_string());
        }
        if obs
            .packets_from(seq_nocrys)
            .any(|p| matches!(p.opcode, Some(0x48 | 0xb1)))
        {
            return Err("missing-crystal summon unexpectedly started cast or emitted PetInfo".to_string());
        }

        // 3. Determine exact Kat crystal cost for Warlock's learned level and summon Kat (1111)
        let wl_sl_pkt = wl
            .packet_log()
            .iter()
            .rev()
            .find(|p| p.opcode == Some(0x58))
            .ok_or_else(|| "missing Warlock SkillsList (0x58)".to_string())?;
        let wl_sl = decode_skills_list(&wl_sl_pkt.body)
            .map_err(|e| format!("decode Warlock SkillsList: {e:?}"))?;
        let kat_level = wl_sl
            .skills
            .iter()
            .find(|s| s.id == SUMMON_KAT_SKILL_ID)
            .map(|s| s.level)
            .ok_or_else(|| format!("Warlock missing skill {SUMMON_KAT_SKILL_ID}"))?;
        if !wl_sl.skills.iter().any(|s| s.id == SUMMON_MEW_SKILL_ID) {
            return Err(format!("Warlock missing skill {SUMMON_MEW_SKILL_ID} for double-summon guard"));
        }
        let expected_crystals =
            lookup_summon_skill_crystal_cost(&config.data_dir, SUMMON_KAT_SKILL_ID, kat_level)?;
        let crys0 = query_item_amount_ro(db_path, CHAR_WARLOCK, CRYSTAL_D_ID)?;

        let seq_sum = wl.next_seq();
        let seq_obs_sum = obs.next_seq();
        wl.skill_use(SUMMON_KAT_SKILL_ID, false, false)?;
        let (srv_obj_id, srv_npc_id) = wait_for_servitor_spawn(wl, seq_sum, SUMMON_KAT_SKILL_ID)?;
        obs.wait_packet(seq_obs_sum, Duration::from_secs(22), |p| {
            p.opcode == Some(0x16)
                && decode_npc_info_header(&p.body)
                    .is_ok_and(|n| n.object_id == srv_obj_id && n.template_id == srv_npc_id)
        })
        .map_err(|e| format!("observer did not receive NpcInfo(0x16) for servitor {srv_obj_id}: {e}"))?;
        let crys1 = query_item_amount_ro(db_path, CHAR_WARLOCK, CRYSTAL_D_ID)?;
        if crys0 - crys1 != expected_crystals {
            return Err(format!(
                "Kat lv{kat_level} D-crystal cost mismatch: {crys0}->{crys1} (expected -{expected_crystals})"
            ));
        }

        // 4. Double-summon negative control (1225 Summon Mew while Kat is active) + invalid attack targets
        let seq_dup = wl.next_seq();
        wl.skill_use(SUMMON_MEW_SKILL_ID, false, false)?;
        wl.wait_packet(seq_dup, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("double-summon 1225 did not emit ActionFailed (0x25): {e}"))?;
        wl.pump(Duration::from_millis(150));
        let saw_dup_msg = wl.packets_from(seq_dup).any(|p| {
            p.opcode == Some(0x4a)
                && decode_speak(&p.body)
                    .is_ok_and(|sp| sp.text.contains("You already have a servitor."))
        });
        if !saw_dup_msg {
            return Err("double-summon 1225 missing 'You already have a servitor.' message".to_string());
        }
        if wl
            .packets_from(seq_dup)
            .any(|p| matches!(p.opcode, Some(0x48 | 0xb1)))
        {
            return Err("double-summon 1225 unexpectedly started cast or emitted PetInfo".to_string());
        }
        let crys_after_dup = query_item_amount_ro(db_path, CHAR_WARLOCK, CRYSTAL_D_ID)?;
        if crys_after_dup != crys1 {
            return Err(format!("double-summon 1225 mutated crystals: {crys1}->{crys_after_dup}"));
        }

        let (wx, wy, wz) = wl.actor_loc();
        select_target(wl, warlock_id, wx, wy, wz, timeout)?;
        assert_servitor_action_failed(wl, ACTION_SUMMON_ATTACK, "attack owner", timeout)?;
        select_target(wl, srv_obj_id, wx, wy, wz, timeout)?;
        assert_servitor_action_failed(wl, ACTION_SUMMON_ATTACK, "attack self", timeout)?;

        // 5. Follow -> Stop toggle emits StopMove (0x47) carrying srv_obj_id
        let seq_stop1 = wl.next_seq();
        send_action_use(wl, ACTION_SUMMON_FOLLOW_STOP)?;
        wl.wait_packet(seq_stop1, timeout, |p| {
            decode_stop_move_id(&p.body) == Some(srv_obj_id)
        })
        .map_err(|e| format!("ACTION_SUMMON_FOLLOW_STOP (21) did not emit StopMove (0x47) for servitor {srv_obj_id}: {e}"))?;

        // 6. Stop -> Follow toggle + owner walk triggers MoveToPawn (0x60) for (srv_obj_id, warlock_id)
        crate::oracles::parity_helpers::admin_teleport_and_appear(
            wl, YOUNG_KELTIR_SPOT.0, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout,
        )?;
        wl.pump(Duration::from_millis(150));
        send_action_use(wl, ACTION_SUMMON_FOLLOW_STOP)?;
        let (fx, fy, fz) = wl.actor_loc();
        let seq_fol = wl.next_seq();
        wl.walk(fx + 220, fy, fz, fx, fy, fz)?;
        wl.wait_packet(seq_fol, Duration::from_secs(5), |p| {
            decode_move_to_pawn_ids(&p.body) == Some((srv_obj_id, warlock_id))
        })
        .map_err(|e| format!("owner walk did not trigger servitor MoveToPawn(0x60, {srv_obj_id}->{warlock_id}): {e}"))?;

        // 7. Live servitor attack (ActionUse 22 = 0x16) on passive Young Keltir (545) + Stop (23 = 0x17)
        let empty_seen = HashSet::new();
        let keltir = wait_for_mob(wl, YOUNG_KELTIR_ID, false, &empty_seen, 2500.0, timeout)?;
        let seq_sel_k = wl.next_seq();
        select_target(wl, keltir.object_id, keltir.x, keltir.y, keltir.z, timeout)?;
        wl.pump(Duration::from_millis(150));
        let baseline_hp: u32 = wl
            .packets_from(seq_sel_k)
            .filter(|p| p.opcode == Some(0x0e))
            .filter_map(|p| decode_status_update(&p.body).ok())
            .filter(|su| su.object_id == keltir.object_id)
            .flat_map(|su| su.attrs)
            .find_map(|(a, v)| (a == ATTR_CUR_HP || a == ATTR_MAX_HP).then_some(v))
            .ok_or_else(|| {
                format!("missing pre-attack StatusUpdate (0x0e) HP baseline for Young Keltir {}", keltir.object_id)
            })?;
        if baseline_hp == 0 {
            return Err(format!("Young Keltir {} already at 0 HP before servitor attack", keltir.object_id));
        }
        let seq_atk = wl.next_seq();
        send_action_use(wl, ACTION_SUMMON_ATTACK)?;
        let atk_deadline = Instant::now() + Duration::from_secs(15);
        let mut srv_atk_dmg: Option<i32> = None;
        let mut observed_hp: Option<u32> = None;
        let mut saw_mob_die = false;
        while Instant::now() < atk_deadline {
            let _ = wl.poll_packet(Duration::from_millis(150));
            if srv_atk_dmg.is_none() {
                srv_atk_dmg = wl.packets_from(seq_atk).find_map(|p| {
                    decode_attack_header(&p.body)
                        .filter(|&(att, tgt, dmg, _)| {
                            att == srv_obj_id && tgt == keltir.object_id && dmg > 0
                        })
                        .map(|(_, _, dmg, _)| dmg)
                });
            }
            if !saw_mob_die {
                saw_mob_die = wl.packets_from(seq_atk).any(|p| {
                    p.opcode == Some(0x06)
                        && p.body.len() >= 5
                        && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]])
                            == keltir.object_id
                });
            }
            if observed_hp.is_none() {
                observed_hp = wl.packets_from(seq_atk).find_map(|p| {
                    (p.opcode == Some(0x0e))
                        .then(|| decode_status_update(&p.body).ok())
                        .flatten()
                        .filter(|su| su.object_id == keltir.object_id)
                        .and_then(|su| {
                            let cur = su
                                .attrs
                                .iter()
                                .find(|&&(a, _)| a == ATTR_CUR_HP)
                                .map(|&(_, v)| v)?;
                            let max = su
                                .attrs
                                .iter()
                                .find(|&&(a, _)| a == ATTR_MAX_HP)
                                .map(|&(_, v)| v);
                            (cur < baseline_hp && max.is_none_or(|m| cur < m)).then_some(cur)
                        })
                });
            }
            if srv_atk_dmg.is_some() && (saw_mob_die || observed_hp.is_some()) {
                break;
            }
        }
        if srv_atk_dmg.is_none() || (!saw_mob_die && observed_hp.is_none()) {
            return Err(format!(
                "servitor combat failed (dmg={srv_atk_dmg:?}, hp={baseline_hp}->{observed_hp:?}, died={saw_mob_die}, srv={srv_obj_id}, mob={})",
                keltir.object_id
            ));
        }
        let seq_stop2 = wl.next_seq();
        send_action_use(wl, ACTION_SUMMON_STOP)?;
        wl.wait_packet(seq_stop2, timeout, |p| {
            decode_stop_move_id(&p.body) == Some(srv_obj_id)
        })
        .map_err(|e| format!("ACTION_SUMMON_STOP (23) did not emit StopMove (0x47) for servitor {srv_obj_id}: {e}"))?;

        // 8. Return to Giran beside obs; verify exact unsummon emits DeleteObject + PetDelete(1, oid) + PetStatusShow(0) + observer DeleteObject
        let seq_obs_ret = obs.next_seq();
        crate::oracles::parity_helpers::admin_teleport_and_appear(
            wl, GIRAN_SPOT.0, GIRAN_SPOT.1, GIRAN_SPOT.2, timeout,
        )?;
        obs.wait_packet(seq_obs_ret, timeout, |p| {
            p.opcode == Some(0x16)
                && decode_npc_info_header(&p.body).is_ok_and(|n| n.object_id == srv_obj_id)
        })
        .map_err(|e| format!("observer did not see servitor {srv_obj_id} return to Giran: {e}"))?;

        let seq_uns = wl.next_seq();
        let seq_obs_uns = obs.next_seq();
        send_action_use(wl, ACTION_SUMMON_UNSUMMON)?;
        wl.wait_packet(seq_uns, timeout, |p| {
            decode_delete_object_id(&p.body) == Some(srv_obj_id)
        })
        .map_err(|e| format!("unsummon missing DeleteObject(0x12) for servitor {srv_obj_id}: {e}"))?;
        wl.wait_packet(seq_uns, timeout, |p| {
            decode_pet_delete(&p.body) == Some((SUMMON_TYPE_SERVITOR, srv_obj_id))
        })
        .map_err(|e| format!("unsummon missing PetDelete(0xb6, type=1, oid={srv_obj_id}): {e}"))?;
        wl.wait_packet(seq_uns, timeout, |p| decode_pet_status_show_id(&p.body) == Some(0))
            .map_err(|e| format!("unsummon missing PetStatusShow(0xb0, 0): {e}"))?;
        obs.wait_packet(seq_obs_uns, timeout, |p| {
            decode_delete_object_id(&p.body) == Some(srv_obj_id)
        })
        .map_err(|e| format!("observer missing DeleteObject(0x12) for unsummoned servitor {srv_obj_id}: {e}"))?;
        assert_servitor_action_failed(wl, ACTION_SUMMON_UNSUMMON, "post-unsummon double unsummon", timeout)?;

        // 9. Same-fixture positive crystal unblock + logout/relog despawn verification on obs (wl observes world)
        admin_shop_buy(obs, "supply-crystals", CRYSTAL_D_ID, 50, timeout)?;
        let seq_obs2 = obs.next_seq();
        let seq_wl_obs2 = wl.next_seq();
        obs.skill_use(SUMMON_KAT_SKILL_ID, false, false)?;
        let (srv2_obj_id, srv2_npc_id) =
            wait_for_servitor_spawn(obs, seq_obs2, SUMMON_KAT_SKILL_ID)?;
        wl.wait_packet(seq_wl_obs2, Duration::from_secs(22), |p| {
            p.opcode == Some(0x16)
                && decode_npc_info_header(&p.body)
                    .is_ok_and(|n| n.object_id == srv2_obj_id && n.template_id == srv2_npc_id)
        })
        .map_err(|e| format!("wl did not observe obs servitor {srv2_obj_id} spawn: {e}"))?;

        let seq_wl_lo = wl.next_seq();
        let old_obs = obs_slot
            .take()
            .ok_or_else(|| "missing obs handle for logout test".to_string())?;
        old_obs.logout_and_close_ack(timeout)?;
        wl.wait_packet(seq_wl_lo, timeout, |p| {
            decode_delete_object_id(&p.body) == Some(srv2_obj_id)
        })
        .map_err(|e| format!("wl missing DeleteObject(0x12) for obs servitor {srv2_obj_id} after owner logout: {e}"))?;

        let (mut relog_obs, _) = login_and_read(game_port, ACCOUNT_SOBS, false, 250, timeout)?;
        let saw_stale = relog_obs.packet_log().iter().any(|p| {
            decode_pet_info_header(&p.body)
                .is_some_and(|(t, oid, _)| t == SUMMON_TYPE_SERVITOR && oid == srv2_obj_id)
                || (p.opcode == Some(0x16)
                    && decode_npc_info_header(&p.body).is_ok_and(|n| n.object_id == srv2_obj_id))
        });
        let post_relog_res = if saw_stale {
            Err(format!("relogged {CHAR_SOBS} unexpectedly saw stale servitor {srv2_obj_id}"))
        } else {
            assert_servitor_action_failed(
                &mut relog_obs,
                ACTION_SUMMON_UNSUMMON,
                "post-relog unsummon",
                timeout,
            )
        };
        let _ = relog_obs.logout_and_close_ack(timeout);
        post_relog_res?;

        Ok(format!(
            "Servitor Kat (npc={srv_npc_id}, obj={srv_obj_id}, crys=-{expected_crystals}) verified no-summon/no-crystal/dup/self/owner neg guards, follow/stop/walk MoveToPawn(0x60), live Keltir attack (dmg={srv_atk_dmg:?}, hp={baseline_hp}->{observed_hp:?}, died={saw_mob_die})+stop(0x47), unsummon (0x12/0xb6/0xb0+observer), and logout/relog despawn (obj2={srv2_obj_id})"
        ))
    })();
    if let Some(obs) = obs_slot.take() {
        let _ = obs.logout_and_close_ack(timeout);
    }
    res
}

fn audit_all_door_catalogs(data_dir: &Path) -> Result<(usize, usize, usize, usize), String> {
    let mut global_ids = HashSet::<i64>::new();
    let ch_cat = read_json_file(&data_dir.join("ClanHalls").join("catalog.json"))?;
    let valid_halls: HashSet<i64> = ch_cat
        .get("halls")
        .and_then(Value::as_array)
        .ok_or_else(|| "ClanHalls/catalog.json missing halls[]".to_string())?
        .iter()
        .filter_map(|h| h.get("id").and_then(Value::as_i64))
        .collect();
    let ch_val = read_json_file(&data_dir.join("ClanHalls").join("doors.json"))?;
    let ch_arr = ch_val
        .as_array()
        .ok_or_else(|| "data/ClanHalls/doors.json must be a JSON array".to_string())?;
    if ch_arr.is_empty() {
        return Err("data/ClanHalls/doors.json is empty".to_string());
    }
    for (idx, d) in ch_arr.iter().enumerate() {
        let id = d.get("id").and_then(Value::as_i64).ok_or_else(|| format!("ClanHalls/doors.json[{idx}] missing id"))?;
        if id <= 0 || !global_ids.insert(id) {
            return Err(format!("ClanHalls/doors.json[{idx}] invalid/duplicate id {id}"));
        }
        let hall_id = d.get("hallId").and_then(Value::as_i64).ok_or_else(|| format!("ClanHalls/doors.json[{idx}] missing hallId"))?;
        if !valid_halls.contains(&hall_id) {
            return Err(format!("ClanHalls/doors.json[{idx}] references unknown hallId {hall_id}"));
        }
        for field in ["locX", "locY", "locZ", "maxHp"] {
            let v = d.get(field).and_then(Value::as_i64).ok_or_else(|| format!("ClanHalls/doors.json[{idx}] missing integer '{field}'"))?;
            if field == "maxHp" && v <= 0 {
                return Err(format!("ClanHalls/doors.json[{idx}] maxHp must be > 0"));
            }
        }
    }
    let check_bounds_obj = |label: &str, d: &Value| -> Result<(), String> {
        let bd = d.get("bounds").and_then(Value::as_object).ok_or_else(|| format!("{label} missing bounds"))?;
        let get = |k: &str| bd.get(k).and_then(Value::as_f64).ok_or_else(|| format!("{label} bounds missing {k}"));
        let (min_x, max_x) = (get("minX")?, get("maxX")?);
        let (min_y, max_y) = (get("minY")?, get("maxY")?);
        let (min_z, max_z) = (get("minZ")?, get("maxZ")?);
        if min_x > max_x || min_y > max_y || min_z > max_z {
            return Err(format!("{label} inverted bounds"));
        }
        Ok(())
    };
    let check_world_file = |fname: &str, require_open_flag: bool, seen: &mut HashSet<i64>| -> Result<usize, String> {
        let val = read_json_file(&data_dir.join("World").join(fname))?;
        let arr = val.get("doors").and_then(Value::as_array).ok_or_else(|| format!("World/{fname} missing doors[]"))?;
        if arr.is_empty() {
            return Err(format!("World/{fname} doors[] is empty"));
        }
        for (idx, d) in arr.iter().enumerate() {
            let label = format!("World/{fname}[{idx}]");
            let id = d.get("id").and_then(Value::as_i64).ok_or_else(|| format!("{label} missing id"))?;
            if id <= 0 || !seen.insert(id) {
                return Err(format!("{label} invalid/duplicate id {id}"));
            }
            for field in ["locX", "locY", "locZ", "maxHp"] {
                let v = d.get(field).and_then(Value::as_i64).ok_or_else(|| format!("{label} missing integer '{field}'"))?;
                if field == "maxHp" && v <= 0 {
                    return Err(format!("{label} maxHp must be > 0"));
                }
            }
            if require_open_flag && d.get("openByDefault").and_then(Value::as_bool).is_none() {
                return Err(format!("{label} missing boolean openByDefault"));
            }
            check_bounds_obj(&label, d)?;
        }
        Ok(arr.len())
    };
    let goe_n = check_world_file("garden_of_eva_doors.json", false, &mut global_ids)?;
    let mut world_n = 0usize;
    for fname in [
        "cruma_doors.json",
        "sepulcher_doors.json",
        "colosseum_doors.json",
        "valakas_doors.json",
        "world_doors.json",
    ] {
        world_n += check_world_file(fname, true, &mut global_ids)?;
    }
    let mut castle_n = 0usize;
    for doors in std::iter::once(GLUDIO_DEF.doors).chain(CASTLE_DEFS.iter().map(|c| c.doors)) {
        for def in doors {
            let id = i64::from(def.id);
            if def.id == 0 || !global_ids.insert(id) {
                return Err(format!("castle door invalid/duplicate id {}", def.id));
            }
            if def.hp <= 0 {
                return Err(format!("castle door {} hp must be > 0", def.id));
            }
            if def.bounds[0] > def.bounds[3] || def.bounds[1] > def.bounds[4] || def.bounds[2] > def.bounds[5] {
                return Err(format!("castle door {} inverted bounds", def.id));
            }
            castle_n += 1;
        }
    }
    Ok((ch_arr.len(), goe_n, world_n, castle_n))
}

fn validate_l2j_region_file(geo_dir: &Path, world_x: i32, world_y: i32) -> Result<String, String> {
    let rx = region_x_of(world_x);
    let ry = region_y_of(world_y);
    let fname = format!("{rx}_{ry}.l2j");
    let rf = geo_dir.join(&fname);
    if !rf.is_file() {
        return Err(format!("missing geodata region file {fname}"));
    }
    let bytes = fs::read(&rf).map_err(|e| format!("read {fname}: {e}"))?;
    if bytes.is_empty() {
        return Err(format!("empty geodata region file {fname}"));
    }
    let mut index = vec![0i32; 256 * 256];
    let mut offset = 0usize;
    for slot in &mut index {
        *slot = i32::try_from(offset).map_err(|_| format!("{fname}: offset overflow"))?;
        let &kind = bytes.get(offset).ok_or_else(|| format!("{fname}: truncated block header"))?;
        offset += 1;
        match kind {
            0 => {
                offset = offset.checked_add(2).filter(|&n| n <= bytes.len()).ok_or_else(|| format!("{fname}: truncated flat block"))?;
            }
            1 => {
                offset = offset.checked_add(128).filter(|&n| n <= bytes.len()).ok_or_else(|| format!("{fname}: truncated complex block"))?;
            }
            2 => {
                for _ in 0..64 {
                    let &layers = bytes.get(offset).ok_or_else(|| format!("{fname}: truncated multilayer cell"))?;
                    let step = 1usize.saturating_add(usize::from(layers) * 2);
                    offset = offset.checked_add(step).filter(|&n| n <= bytes.len()).ok_or_else(|| format!("{fname}: truncated multilayer payload"))?;
                }
            }
            other => return Err(format!("{fname}: unknown block type {other}")),
        }
    }
    if offset != bytes.len() {
        return Err(format!("{fname}: trailing bytes ({offset} != {})", bytes.len()));
    }
    let mut gw = GeodataWorld::new();
    let region = std::sync::Arc::new(
        RegionData::new(index, bytes).map_err(|e| format!("{fname}: RegionData failed: {e}"))?,
    );
    gw.register_shared_region(rx, ry, region)
        .map_err(|e| format!("{fname}: register_shared_region failed: {e}"))?;
    if !gw.has_loaded_region(world_x, world_y) {
        return Err(format!("{fname}: has_loaded_region({world_x},{world_y}) returned false"));
    }
    Ok(fname)
}

fn wait_door_info(
    client: &mut C4WireClient,
    since_seq: u64,
    door_id: i32,
    timeout: Duration,
) -> Result<DoorInfoPacket, String> {
    let pkt = client.wait_packet(since_seq, timeout, |p| {
        p.opcode == Some(0x4c) && decode_door_info(&p.body).is_ok_and(|di| di.door_id == door_id)
    })?;
    decode_door_info(&pkt.body).map_err(|e| format!("decode DoorInfo(0x4c) {door_id}: {e:?}"))
}

fn wait_door_status(
    client: &mut C4WireClient,
    since_seq: u64,
    door_id: i32,
    expected_open: bool,
    timeout: Duration,
) -> Result<DoorStatusUpdatePacket, String> {
    let pkt = client.wait_packet(since_seq, timeout, |p| {
        p.opcode == Some(0x4d)
            && decode_door_status_update(&p.body)
                .is_ok_and(|ds| ds.door_id == door_id && ds.is_open == expected_open)
    })?;
    decode_door_status_update(&pkt.body)
        .map_err(|e| format!("decode DoorStatusUpdate(0x4d) {door_id}: {e:?}"))
}

fn assert_walk_blocked_y(
    client: &mut C4WireClient,
    actor_id: i32,
    from: (i32, i32, i32),
    to: (i32, i32, i32),
    max_y: i32,
    label: &str,
    timeout: Duration,
) -> Result<(bool, bool, bool), String> {
    let seq = teleport_and_appear(client, from.0, from.1, from.2, timeout)?;
    client.walk(to.0, to.1, to.2, from.0, from.1, from.2)?;
    client.pump(Duration::from_millis(900));
    let crossed = client.packets_from(seq).any(|p| {
        decode_move_to_location_dest(&p.body).is_some_and(|(oid, _, to_y, _)| oid == actor_id && to_y > max_y)
    });
    let clamped = client.packets_from(seq).any(|p| {
        decode_move_to_location_dest(&p.body).is_some_and(|(oid, _, to_y, _)| oid == actor_id && to_y > from.1 && to_y <= max_y)
    });
    let stopped = client.packets_from(seq).any(|p| decode_stop_move_id(&p.body) == Some(actor_id));
    let failed = client.packets_from(seq).any(|p| p.opcode == Some(0x25));
    if crossed {
        return Err(format!("{label}: allowed MoveToLocation(0x01) past y={max_y} (stopped={stopped}, clamped={clamped}, failed={failed})"));
    }
    if !stopped && !clamped && !failed {
        return Err(format!("{label}: received neither ActionFailed(0x25), StopMove(0x47), nor clamped MoveToLocation(0x01)"));
    }
    Ok((stopped, clamped, failed))
}

fn assert_walk_blocked_min_y(
    client: &mut C4WireClient,
    actor_id: i32,
    from: (i32, i32, i32),
    to: (i32, i32, i32),
    min_y: i32,
    label: &str,
    timeout: Duration,
) -> Result<(bool, bool, bool), String> {
    let seq = teleport_and_appear(client, from.0, from.1, from.2, timeout)?;
    client.walk(to.0, to.1, to.2, from.0, from.1, from.2)?;
    client.pump(Duration::from_millis(900));
    let crossed = client.packets_from(seq).any(|p| {
        decode_move_to_location_dest(&p.body).is_some_and(|(oid, _, to_y, _)| oid == actor_id && to_y <= min_y)
    });
    let clamped = client.packets_from(seq).any(|p| {
        decode_move_to_location_dest(&p.body).is_some_and(|(oid, _, to_y, _)| oid == actor_id && to_y < from.1 && to_y > min_y)
    });
    let stopped = client.packets_from(seq).any(|p| decode_stop_move_id(&p.body) == Some(actor_id));
    let failed = client.packets_from(seq).any(|p| p.opcode == Some(0x25));
    if crossed {
        return Err(format!("{label}: allowed MoveToLocation(0x01) into y<={min_y} (stopped={stopped}, clamped={clamped}, failed={failed})"));
    }
    if !stopped && !clamped && !failed {
        return Err(format!("{label}: received neither ActionFailed(0x25), StopMove(0x47), nor clamped MoveToLocation(0x01)"));
    }
    Ok((stopped, clamped, failed))
}

fn assert_walk_blocked_min_x(
    client: &mut C4WireClient,
    actor_id: i32,
    from: (i32, i32, i32),
    to: (i32, i32, i32),
    min_x: i32,
    label: &str,
    timeout: Duration,
) -> Result<(bool, bool, bool), String> {
    let seq = teleport_and_appear(client, from.0, from.1, from.2, timeout)?;
    client.walk(to.0, to.1, to.2, from.0, from.1, from.2)?;
    client.pump(Duration::from_millis(900));
    let crossed = client.packets_from(seq).any(|p| {
        decode_move_to_location_dest(&p.body).is_some_and(|(oid, to_x, _, _)| oid == actor_id && to_x <= min_x)
    });
    let clamped = client.packets_from(seq).any(|p| {
        decode_move_to_location_dest(&p.body).is_some_and(|(oid, to_x, _, _)| oid == actor_id && to_x < from.0 && to_x > min_x)
    });
    let stopped = client.packets_from(seq).any(|p| decode_stop_move_id(&p.body) == Some(actor_id));
    let failed = client.packets_from(seq).any(|p| p.opcode == Some(0x25));
    if crossed {
        return Err(format!("{label}: allowed MoveToLocation(0x01) into x<={min_x} (stopped={stopped}, clamped={clamped}, failed={failed})"));
    }
    if !stopped && !clamped && !failed {
        return Err(format!("{label}: received neither ActionFailed(0x25), StopMove(0x47), nor clamped MoveToLocation(0x01)"));
    }
    Ok((stopped, clamped, failed))
}

#[derive(Clone, Copy, Debug)]
struct SeenNpc {
    object_id: i32,
    npc_id: i32,
    x: i32,
    y: i32,
    z: i32,
}

fn collect_visible_npcs(
    client: &mut C4WireClient,
    since_seq: u64,
    template_ids: &[i32],
    center_z: i32,
    max_dz: i32,
    window: Duration,
) -> Vec<SeenNpc> {
    client.pump(window);
    let mut by_oid = std::collections::BTreeMap::<i32, SeenNpc>::new();
    for pkt in client.packets_from(since_seq) {
        if pkt.opcode != Some(0x16) {
            continue;
        }
        let Ok(info) = decode_npc_info_header(&pkt.body) else {
            continue;
        };
        if !template_ids.contains(&info.template_id) || (info.z - center_z).abs() > max_dz {
            continue;
        }
        by_oid.insert(
            info.object_id,
            SeenNpc {
                object_id: info.object_id,
                npc_id: info.template_id,
                x: info.x,
                y: info.y,
                z: info.z,
            },
        );
    }
    by_oid.into_values().collect()
}

fn admin_set_level_wait(client: &mut C4WireClient, level: i32, timeout: Duration) -> Result<(), String> {
    open_admin_panel(client, timeout)?;
    let seq = client.next_seq();
    client.bypass(&format!("admin-set-level {level}"))?;
    client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x58))
        .map(|_| ())
        .map_err(|e| format!("admin-set-level {level} wait 0x58: {e}"))
}

fn has_sysmsg(client: &C4WireClient, since_seq: u64, msg_id: i32) -> bool {
    client.packets_from(since_seq).any(|p| {
        p.opcode == Some(0x64)
            && decode_system_message(&p.body).is_ok_and(|m| m.message_id == msg_id)
    })
}

pub fn run(config: &OracleConfig) -> OracleModuleResult {
    let start = Instant::now();
    let mut ctx = OracleCtx::new("combat_ai_pets");
    ctx.set_progress(config.progress);

    let want_reflect = config.matches_check("combat_ai_pets::equipment_reflect_catalog_audit");
    let want_doors = config.matches_check("combat_ai_pets::doors_catalog_audit");
    let want_posture = config.matches_check("combat_ai_pets::posture_toggle");
    let want_melee = config.matches_check("combat_ai_pets::melee_kill_and_bystander_control");
    let want_skill = config.matches_check("combat_ai_pets::skill_dispatch_controls");
    let want_decay = config.matches_check("combat_ai_pets::spawn_corpse_decay");
    let want_regen = config.matches_check("combat_ai_pets::posture_regen_check");
    let want_ai = config.matches_check("combat_ai_pets::mob_ai_combat_loop");
    let want_dmg = config.matches_check("combat_ai_pets::damage_target_modifiers");
    let want_swap = config.matches_check("combat_ai_pets::paired_accessory_slot_swap");
    let want_geo = config.matches_check("combat_ai_pets::geodata_los_and_doors");
    let want_strong = config.matches_check("combat_ai_pets::strong_type_hp_mul_audit");
    let want_drop = config.matches_check("combat_ai_pets::npc_kill_item_drop");
    let want_pet = config.matches_check("combat_ai_pets::pet_cubic_lifecycle");
    let want_servitor = config.matches_check("combat_ai_pets::servitor_lifecycle");
    let want_sa = config.matches_check("combat_ai_pets::sa_weapon_procs");
    let need_killer = want_doors
        || want_posture
        || want_melee
        || want_skill
        || want_decay
        || want_regen
        || want_ai
        || want_dmg
        || want_swap
        || want_geo
        || want_strong
        || want_drop;
    let need_wl = want_pet || want_servitor || want_sa;

    // 1. Data audit: effect.damage_reflection (combined with live Nightmare Heavy Shield reflection below)
    let equip_path = config
        .repo_root
        .join("crates")
        .join("l2-items-core")
        .join("src")
        .join("equipment_skills_data.rs");
    let armor_sets_path = config
        .repo_root
        .join("crates")
        .join("l2-items-core")
        .join("src")
        .join("armor_sets.rs");
    let reflect_catalog_res: Result<String, String> = (|| {
        let src = fs::read_to_string(&equip_path)
            .map_err(|e| format!("read equipment_skills_data.rs: {e}"))?;
        let expected = read_expected_reflect_count(&config.repo_root)?;
        let actual = count_infinity_reflect_skill_entries(&src);
        if actual != expected {
            return Err(format!(
                "equipment_skills_data.rs exposes {actual} reflectSkillPhysic/reflectSkillMagic entries vs effects.json expected {expected}"
            ));
        }
        let armor_src = fs::read_to_string(&armor_sets_path)
            .map_err(|e| format!("read armor_sets.rs: {e}"))?;
        if !armor_src.contains("skill_id: 3551") || !armor_src.contains("reflectDam") {
            return Err("armor_sets.rs missing Nightmare Heavy Shield skill 3551 reflectDam".to_string());
        }
        Ok(format!(
            "catalog ok (reflectSkill entries={actual}/{expected}, armor_set 3551 reflectDam=5%)"
        ))
    })();

    // 2. Multi-catalog doors integrity check (paired with live multi-door state/LOS checks below)
    let doors_catalog_res = audit_all_door_catalogs(&config.data_dir);

    // 3. Live TCP combat, posture, Gremlin exact EXP/SP + bystander control, paired skill positive/negative control
    let env = oracle_env_with_geodata(&config.data_dir);
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        // Set [General] playerRateDrop = 100 on the isolated oracle server so non-karma NPC-kill drops
        // trigger deterministically once the server wires [General] playerRateDrop.
        // oracle_base_ini_content() ends inside [SevenSigns], so an explicit [General] header is required.
        ini_content: Some(format!("{}\n[General]\nplayerRateDrop = 100\n", oracle_base_ini_content())),
        require_observer: false,
        temp_prefix: "l2-oracle-combat-",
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
                "combat_ai_pets::doors_catalog_audit",
                GROUP_AI_GEO,
                None,
                None,
                "Server failed to boot before live multi-door state/LOS checks",
                Some(err.clone()),
            );
            ctx.fail(
                "combat_ai_pets::server_boot",
                GROUP_COMBAT,
                None,
                None,
                "Failed to spawn isolated base-game l2-server",
                Some(err),
            );
            return ctx.into_result(
                &[GROUP_COMBAT, GROUP_AI_GEO, GROUP_PETS],
                u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
            );
        }
    };

    let game_port = harness.game_port();
    let db_path = harness.db_path().to_path_buf();
    let timeout = config.timeout;

    if need_killer {
    if let Err(err) = ensure_char(game_port, ACCOUNT_KILLER, CHAR_KILLER, timeout)
        .and_then(|()| ensure_char(game_port, ACCOUNT_IDLE, CHAR_IDLE, timeout))
    {
        ctx.fail(
            "combat_ai_pets::doors_catalog_audit",
            GROUP_AI_GEO,
            None,
            None,
            "Character setup failed before live multi-door state/LOS checks",
            Some(err.clone()),
        );
        ctx.fail(
            "combat_ai_pets::char_setup",
            GROUP_COMBAT,
            None,
            None,
            "Failed creating killer/bystander characters",
            Some(err),
        );
        ctx.server_log_tail = Some(harness.log_tail());
        harness.shutdown();
        return ctx.into_result(
            &[GROUP_COMBAT, GROUP_AI_GEO, GROUP_PETS],
            u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        );
    }

    match (
        login_and_read(game_port, ACCOUNT_KILLER, true, 400, timeout),
        login_and_read(game_port, ACCOUNT_IDLE, false, 300, timeout),
    ) {
        (Ok((mut killer, k_ui)), Ok((mut idle, i_ui))) => {
            let gremlin_spawn = killer
                .packet_log()
                .iter()
                .rev()
                .find(|p| p.opcode == Some(0x04))
                .and_then(|p| decode_user_info(&p.body).ok())
                .map(|ui| (ui.x, ui.y, ui.z))
                .unwrap_or((-71_338, 258_271, -3_104));
            let (k_exp0, k_sp0, i_exp0, i_sp0) = match (k_ui.exp, k_ui.sp, i_ui.exp, i_ui.sp) {
                (Some(ke), Some(ks), Some(ie), Some(is)) => (i64::from(ke), i64::from(ks), i64::from(ie), i64::from(is)),
                other => {
                    ctx.fail(
                        "combat_ai_pets::doors_catalog_audit",
                        GROUP_AI_GEO,
                        None,
                        None,
                        "Initial login lacked exp/sp fields before live multi-door state/LOS checks",
                        Some(format!("{other:?}")),
                    );
                    ctx.fail(
                        "combat_ai_pets::login",
                        GROUP_COMBAT,
                        None,
                        None,
                        "Initial UserInfo lacked exp/sp fields",
                        Some(format!("{other:?}")),
                    );
                    let _ = killer.logout_and_close_ack(timeout);
                    let _ = idle.logout_and_close_ack(timeout);
                    ctx.server_log_tail = Some(harness.log_tail());
                    harness.shutdown();
                    return ctx.into_result(
                        &[GROUP_COMBAT, GROUP_AI_GEO, GROUP_PETS],
                        u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
                    );
                }
            };

            // Double-Lock posture toggle: sit (0x2f=0), reject double-sit (0x25, no dup 0x2f),
            // reject walk while seated (0x25, no 0x01), reject attack while seated (0x25, no 0x05),
            // stand (0x2f=1), then verify walk succeeds (0x01).
            let killer_id = killer.actor_id();
            if want_posture {
            let posture_res: Result<(), String> = (|| {
                let kid = killer_id.ok_or_else(|| "missing killer actor_id".to_string())?;
                let pos_mob = wait_for_mob(&mut killer, GREMLIN_TEMPLATE_ID, true, &HashSet::new(), 1500.0, timeout)
                    .map_err(|e| format!("posture target mob lookup: {e}"))?;
                let seq_sit = killer.next_seq();
                send_change_wait_type(&mut killer, 0)?;
                killer.wait_packet(seq_sit, Duration::from_secs(3), |p| {
                    p.opcode == Some(0x2f)
                        && p.body.len() >= 9
                        && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == kid
                        && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == 0
                })?;
                // Negative 1: duplicate sit while already seated -> ActionFailed (0x25), no duplicate 0x2f.
                let seq_dup = killer.next_seq();
                send_change_wait_type(&mut killer, 0)?;
                killer.wait_packet(seq_dup, Duration::from_secs(3), |p| p.opcode == Some(0x25))?;
                killer.pump(Duration::from_millis(120));
                if killer.packets_from(seq_dup).any(|p| p.opcode == Some(0x2f)) {
                    return Err("duplicate sit emitted ChangeWaitType (0x2f)".to_string());
                }
                // Negative 2: walk while seated -> ActionFailed (0x25), zero MoveToLocation (0x01).
                let seq_w = killer.next_seq();
                let (px, py, pz) = killer.actor_loc();
                killer.walk(px + 80, py, pz, px, py, pz)?;
                killer.wait_packet(seq_w, Duration::from_secs(3), |p| p.opcode == Some(0x25))?;
                killer.pump(Duration::from_millis(150));
                if killer.packets_from(seq_w).any(|p| decode_move_to_location_dest(&p.body).is_some_and(|(oid, _, _, _)| oid == kid)) {
                    return Err("walk while seated emitted MoveToLocation (0x01)".to_string());
                }
                // Negative 3: attack while seated -> ActionFailed (0x25), zero Attack (0x05).
                let seq_a = killer.next_seq();
                killer.attack(pos_mob.object_id, pos_mob.x, pos_mob.y, pos_mob.z, false)?;
                killer.wait_packet(seq_a, Duration::from_secs(3), |p| p.opcode == Some(0x25))?;
                killer.pump(Duration::from_millis(200));
                if killer.packets_from(seq_a).any(|p| decode_attack_header(&p.body).is_some_and(|(s, _, _, _)| s == kid)) {
                    return Err("attack while seated emitted Attack (0x05)".to_string());
                }
                // Stand up and confirm walk (0x01) positive control on Lv1 Fighter `killer`.
                let seq_stand = killer.next_seq();
                send_change_wait_type(&mut killer, 1)?;
                killer.wait_packet(seq_stand, Duration::from_secs(3), |p| {
                    p.opcode == Some(0x2f)
                        && p.body.len() >= 9
                        && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == kid
                        && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == 1
                })?;
                let seq_walk_ok = killer.next_seq();
                killer.walk(px + 60, py, pz, px, py, pz)?;
                killer.wait_packet(seq_walk_ok, Duration::from_secs(3), |p| {
                    decode_move_to_location_dest(&p.body).is_some_and(|(oid, _, _, _)| oid == kid)
                })?;
                // Return to spawn position cleanly.
                let seq_back = killer.next_seq();
                killer.walk(px, py, pz, px + 60, py, pz)?;
                let _ = killer.wait_packet(seq_back, Duration::from_secs(2), |p| p.opcode == Some(0x01));
                killer.pump(Duration::from_millis(250));
                // Verify seated cast guard (0x25, zero 0x48) + standing cast positive control (0x48)
                // on a fresh Lv1 Human Mystic (class 10) which starts with Self Heal (1216).
                ensure_char_with_class(game_port, "headless_post", "HeadlessPost", 0, 10, timeout)?;
                let (mut mystic, _mui) = login_and_read(game_port, "headless_post", true, 250, timeout)?;
                let mid = mystic.actor_id().ok_or_else(|| "missing mystic actor_id".to_string())?;
                let seq_msit = mystic.next_seq();
                send_change_wait_type(&mut mystic, 0)?;
                mystic.wait_packet(seq_msit, Duration::from_secs(3), |p| {
                    p.opcode == Some(0x2f)
                        && p.body.len() >= 9
                        && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == mid
                        && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == 0
                })?;
                let seq_msk_neg = mystic.next_seq();
                mystic.skill_use(1216, false, false)?;
                mystic.wait_packet(seq_msk_neg, Duration::from_secs(3), |p| p.opcode == Some(0x25))?;
                mystic.pump(Duration::from_millis(150));
                if mystic.packets_from(seq_msk_neg).any(|p| p.opcode == Some(0x48)) {
                    return Err("mystic skill cast while seated emitted MagicSkillUse (0x48)".to_string());
                }
                let seq_mstand = mystic.next_seq();
                send_change_wait_type(&mut mystic, 1)?;
                mystic.wait_packet(seq_mstand, Duration::from_secs(3), |p| {
                    p.opcode == Some(0x2f)
                        && p.body.len() >= 9
                        && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == mid
                        && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == 1
                })?;
                let seq_msk_ok = mystic.next_seq();
                mystic.skill_use(1216, false, false)?;
                mystic.wait_packet(seq_msk_ok, Duration::from_secs(3), |p| p.opcode == Some(0x48))?;
                mystic.logout_graceful(Duration::from_secs(2));
                Ok(())
            })();
            match posture_res {
                Ok(()) => ctx.pass(
                    "combat_ai_pets::posture_toggle",
                    GROUP_COMBAT,
                    "ChangeWaitType sit/stand (0x2f) + double-sit/walk/attack guards (0x25) + stand-walk positive control verified over TCP",
                ),
                Err(err) => ctx.fail(
                    "combat_ai_pets::posture_toggle",
                    GROUP_COMBAT,
                    Some("TON14/L2Solo#297"),
                    Some("regen.posture_residence"),
                    "Posture toggle Double-Lock check failed",
                    Some(err),
                ),
            }

            }

            // Real melee combat at level 1: kill Gremlin (5198), assert exact 29 EXP / 2 SP delta & DB match, bystander 0/0
            let mut killed_ids = HashSet::new();
            if want_melee {
            match wait_for_mob(&mut killer, GREMLIN_TEMPLATE_ID, true, &killed_ids, 1500.0, timeout) {
                Ok(mob) => {
                    killed_ids.insert(mob.object_id);
                    match kill_mob(&mut killer, &mob, Duration::from_secs(30), 600) {
                        Ok((_kill_seq, _die)) => {
                            idle.pump(Duration::from_millis(300));
                            let k_hdr = latest_user_info(killer.packet_log()).map(|(_, h)| h);
                            let i_hdr = latest_user_info(idle.packet_log()).map(|(_, h)| h);
                            let k_exp1 = i64::from(k_hdr.as_ref().and_then(|h| h.exp).unwrap_or(-1));
                            let k_sp1 = i64::from(k_hdr.as_ref().and_then(|h| h.sp).unwrap_or(-1));
                            let i_exp1 = i64::from(i_hdr.as_ref().and_then(|h| h.exp).unwrap_or(-1));
                            let i_sp1 = i64::from(i_hdr.as_ref().and_then(|h| h.sp).unwrap_or(-1));
                            let db_k = read_char_exp_sp_ro(&db_path, CHAR_KILLER);
                            let db_i = read_char_exp_sp_ro(&db_path, CHAR_IDLE);
                            match (db_k, db_i) {
                                (Ok((dk_exp, dk_sp)), Ok((di_exp, di_sp)))
                                    if k_exp1 - k_exp0 == GREMLIN_FRESH_EXP
                                        && k_sp1 - k_sp0 == GREMLIN_FRESH_SP
                                        && dk_exp == k_exp1
                                        && dk_sp == k_sp1
                                        && i_exp1 == i_exp0
                                        && i_sp1 == i_sp0
                                        && di_exp == i_exp0
                                        && di_sp == i_sp0 =>
                                {
                                    ctx.pass(
                                        "combat_ai_pets::melee_kill_and_bystander_control",
                                        GROUP_COMBAT,
                                        format!(
                                            "Gremlin (5198) kill granted exact +{GREMLIN_FRESH_EXP} EXP / +{GREMLIN_FRESH_SP} SP (wire & DB {dk_exp}/{dk_sp}); idle bystander stayed {di_exp}/{di_sp}"
                                        ),
                                    );
                                }
                                (dk, di) => {
                                    ctx.fail(
                                        "combat_ai_pets::melee_kill_and_bystander_control",
                                        GROUP_COMBAT,
                                        None,
                                        None,
                                        "Unexpected EXP/SP delta on Gremlin (5198) kill or bystander",
                                        Some(format!(
                                            "killer wire={k_exp0}/{k_sp0}->{k_exp1}/{k_sp1} db={dk:?}; idle wire={i_exp0}/{i_sp0}->{i_exp1}/{i_sp1} db={di:?}"
                                        )),
                                    );
                                }
                            }
                        }
                        Err(err) => {
                            ctx.fail(
                                "combat_ai_pets::melee_kill_and_bystander_control",
                                GROUP_COMBAT,
                                None,
                                None,
                                "Failed killing Gremlin (5198) over TCP",
                                Some(err),
                            );
                        }
                    }
                }
                Err(err) => {
                    ctx.fail(
                        "combat_ai_pets::melee_kill_and_bystander_control",
                        GROUP_COMBAT,
                        None,
                        None,
                        "No live Gremlin (5198) found near Talking Island spawn",
                        Some(err),
                    );
                }
            }

            }

            // Paired skill negative + positive control on the SAME level-5 + live-target fixture:
            // - Setup: `.admin` -> `admin-set-level 5` learns Power Strike (3), select live Gremlin mob2
            // - Negative: unknown skill ID 99999 right before positive Power Strike (3) (FIFO barrier, no blind sleep!)
            // - Positive: Power Strike (3) emits MagicSkillUse (0x48) with caster_id == killer_id and skill_id == 3
            if want_skill {
            let setup_res = open_admin_panel(&mut killer, timeout).and_then(|()| {
                let s_lvl = killer.next_seq();
                killer.bypass("admin-set-level 5")?;
                killer.wait_packet(s_lvl, timeout, |p| p.opcode == Some(0x58)).map(|_| ())
            });
            let mob2_res = wait_for_mob(
                &mut killer,
                GREMLIN_TEMPLATE_ID,
                true,
                &killed_ids,
                1500.0,
                timeout,
            );
            let skill_res = setup_res.and_then(|()| {
                let mob2 = mob2_res.as_ref().map_err(Clone::clone)?;
                // Move right next to mob2 using strict TeleportToLocation (0x28) barrier.
                teleport_and_appear(&mut killer, mob2.x, mob2.y, mob2.z, timeout)?;
                select_target(&mut killer, mob2.object_id, mob2.x, mob2.y, mob2.z, timeout)?;
                let seq_neg = killer.next_seq();
                killer.skill_use(99_999, false, false)?;
                killer.skill_use(POWER_STRIKE_SKILL_ID, false, false)?;
                let skill_wait = timeout.max(Duration::from_secs(18));
                let decode_started_timing = |body: &[u8]| -> Option<(i32, i32, u64, u64)> {
                    if body.len() < 25 || body[0] != 0x48 {
                        return None;
                    }
                    let actor = i32::from_le_bytes([body[1], body[2], body[3], body[4]]);
                    let skill = i32::from_le_bytes([body[9], body[10], body[11], body[12]]);
                    let hit_ms = u64::try_from(i32::from_le_bytes([body[17], body[18], body[19], body[20]]).max(0)).unwrap_or(0);
                    let reuse_ms = u64::try_from(i32::from_le_bytes([body[21], body[22], body[23], body[24]]).max(0)).unwrap_or(0);
                    Some((actor, skill, hit_ms, reuse_ms))
                };
                let is_skill_launched = |body: &[u8], actor: i32, skill: i32| -> bool {
                    body.len() >= 9
                        && body[0] == 0x76
                        && i32::from_le_bytes([body[1], body[2], body[3], body[4]]) == actor
                        && i32::from_le_bytes([body[5], body[6], body[7], body[8]]) == skill
                };
                let decode_die_object_id = |body: &[u8]| -> Option<i32> {
                    (body.len() >= 5 && body[0] == 0x06)
                        .then(|| i32::from_le_bytes([body[1], body[2], body[3], body[4]]))
                };
                let is_skill_canceled = |body: &[u8], actor: i32| -> bool {
                    body.len() >= 5
                        && body[0] == 0x49
                        && i32::from_le_bytes([body[1], body[2], body[3], body[4]]) == actor
                };
                let pos_pkt = killer.wait_packet(seq_neg, skill_wait, |p| {
                    p.opcode == Some(0x48)
                        && p.body.len() >= 25
                        && killer_id.is_some_and(|id| {
                            i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == id
                        })
                        && i32::from_le_bytes([p.body[9], p.body[10], p.body[11], p.body[12]])
                            == POWER_STRIKE_SKILL_ID
                })?;
                let ps_started_at = Instant::now();
                let kid = killer_id.ok_or_else(|| "missing killer actor_id".to_string())?;
                let (_, _, ps_hit_ms, ps_reuse_ms) = decode_started_timing(&pos_pkt.body)
                    .ok_or_else(|| "failed decoding Power Strike 0x48 hit/reuse timings".to_string())?;
                if ps_reuse_ms <= ps_hit_ms.saturating_add(1_500) {
                    return Err(format!("Power Strike (3) wire reuse too short to test post-cast window: hit={ps_hit_ms} reuse={ps_reuse_ms}"));
                }
                let bogus_casts: Vec<i32> = killer
                    .packets_from(seq_neg)
                    .filter(|p| {
                        p.opcode == Some(0x48)
                            && p.body.len() >= 13
                            && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == kid
                    })
                    .map(|p| i32::from_le_bytes([p.body[9], p.body[10], p.body[11], p.body[12]]))
                    .filter(|&sid| sid == 99_999)
                    .collect();
                if !bogus_casts.is_empty() {
                    return Err(format!("unknown skill 99999 unexpectedly emitted 0x48: {bogus_casts:?}"));
                }
                // Physical skills (magic_skill == false) do not emit MagicSkillLaunched (0x76) in C4;
                // verify Power Strike lands via target StatusUpdate(0x0e) or Die(0x06) with no 0x49 cancel.
                killer
                    .wait_packet(pos_pkt.seq.saturating_add(1), skill_wait, |p| {
                        decode_die_object_id(&p.body) == Some(mob2.object_id)
                            || (p.opcode == Some(0x0e)
                                && decode_status_update(&p.body).is_ok_and(|su| {
                                    su.object_id == mob2.object_id
                                        && su.attrs.iter().any(|&(k, _)| k == ATTR_CUR_HP)
                                }))
                    })
                    .map_err(|e| format!("Power Strike (3) did not land HP/Die update on target {}: {e}", mob2.object_id))?;
                if killer.packets_from(seq_neg).any(|p| is_skill_canceled(&p.body, kid)) {
                    return Err("Power Strike (3) unexpectedly canceled (0x49)".to_string());
                }
                if killer.packets_from(seq_neg).any(|p| is_skill_launched(&p.body, kid, POWER_STRIKE_SKILL_ID)) {
                    return Err("physical Power Strike (3) unexpectedly emitted magic-only MagicSkillLaunched (0x76)".to_string());
                }
                let ps_mob2_died = killer
                    .packets_from(seq_neg)
                    .any(|p| decode_die_object_id(&p.body) == Some(mob2.object_id));
                let mut skl_touched_ids: Vec<i32> = Vec::new();
                if ps_mob2_died {
                    let mut exc = killed_ids.clone();
                    exc.insert(mob2.object_id);
                    let mob2_b = wait_for_mob(&mut killer, GREMLIN_TEMPLATE_ID, true, &exc, 1500.0, timeout)?;
                    skl_touched_ids.push(mob2_b.object_id);
                    teleport_and_appear(&mut killer, mob2_b.x, mob2_b.y, mob2_b.z, timeout)?;
                    select_target(&mut killer, mob2_b.object_id, mob2_b.x, mob2_b.y, mob2_b.z, timeout)?;
                }
                let ps_post_cast = Duration::from_millis(ps_hit_ms.saturating_add(900));
                if let Some(rem) = ps_post_cast.checked_sub(ps_started_at.elapsed()) {
                    killer.pump(rem);
                }
                if ps_started_at.elapsed() >= Duration::from_millis(ps_reuse_ms.saturating_sub(500)) {
                    return Err(format!(
                        "Power Strike (3) post-cast probe missed reuse window: elapsed={}ms reuse={ps_reuse_ms}ms",
                        ps_started_at.elapsed().as_millis()
                    ));
                }
                let seq_reuse = killer.next_seq();
                killer.skill_use(POWER_STRIKE_SKILL_ID, false, false)?;
                killer
                    .wait_packet(seq_reuse, timeout, |p| p.opcode == Some(0x25))
                    .map_err(|e| format!("Power Strike (3) post-cast reuse did not emit ActionFailed (0x25): {e}"))?;
                killer.pump(Duration::from_millis(400));
                if killer.packets_from(seq_reuse).any(|p| {
                    decode_skill_started_header(&p.body) == Some((kid, POWER_STRIKE_SKILL_ID))
                }) {
                    return Err("Power Strike (3) post-cast reuse unexpectedly started a second 0x48".to_string());
                }
                let ps_reuse_deadline = ps_started_at + Duration::from_millis(ps_reuse_ms.saturating_add(600));
                // Isolated magic fixture (headless_5 Human Mystic lvl 10 + headless_6 Human Fighter lvl 5)
                // tests seated cast rejection, magic cast + reuse gating, and mid-cast target-loss cancel (0x49).
                ensure_char_with_class(game_port, ACCOUNT_SKL_MAGE, CHAR_SKL_MAGE, 0, 10, timeout)?;
                ensure_char(game_port, ACCOUNT_SKL_HELPER, CHAR_SKL_HELPER, timeout)?;
                let (mut mage, _) = login_and_read(game_port, ACCOUNT_SKL_MAGE, false, 400, timeout)?;
                let mage_id = mage.actor_id().ok_or_else(|| "missing mage actor_id".to_string())?;
                open_admin_panel(&mut mage, timeout)?;
                let seq_ml = mage.next_seq();
                mage.bypass("admin-set-level 10")?;
                mage.wait_packet(seq_ml, timeout, |p| p.opcode == Some(0x58))?;
                let (mut helper, _) = login_and_read(game_port, ACCOUNT_SKL_HELPER, false, 400, timeout)?;
                open_admin_panel(&mut helper, timeout)?;
                let seq_hl = helper.next_seq();
                helper.bypass("admin-set-level 40")?;
                helper.wait_packet(seq_hl, timeout, |p| p.opcode == Some(0x58))?;
                let seq_hc1 = helper.next_seq();
                helper.bypass("change-class 1 Warrior")?;
                helper.wait_packet(seq_hc1, timeout, |p| p.opcode == Some(0x58))?;
                let seq_hc2 = helper.next_seq();
                helper.bypass("change-class 2 Gladiator")?;
                helper.wait_packet(seq_hc2, timeout, |p| p.opcode == Some(0x58))?;
                admin_shop_buy(&mut helper, "supply-arrows", C_ARROW_ID, 20, timeout)?;
                admin_shop_buy(&mut helper, "weapon-c", BASE_NOBLE_ELVEN_BOW_ID, 1, timeout)?;
                equip_item_by_self_id(&mut helper, &db_path, CHAR_SKL_HELPER, BASE_NOBLE_ELVEN_BOW_ID, timeout)?;

                let mage_res: Result<(), String> = (|| {
                    // Spawn a passive high-HP Stone Giant (378, Lv13, maxHp=429, no clan) at mob-free
                    // open field (80_000, 140_000, -3_500) so target death never forces respawn/teleport
                    // inside the 2s reuse window and no hostile neighbors (e.g. Silent Horror 404) interfere.
                    const WIND_STRIKE_OPEN_SPOT: (i32, i32, i32) = (80_000, 140_000, -3_500);
                    teleport_and_appear(&mut mage, WIND_STRIKE_OPEN_SPOT.0, WIND_STRIKE_OPEN_SPOT.1, WIND_STRIKE_OPEN_SPOT.2, timeout)?;
                    let t_mob = admin_spawn_npc(
                        &mut mage,
                        STONE_GIANT_ID,
                        WIND_STRIKE_OPEN_SPOT.0,
                        WIND_STRIKE_OPEN_SPOT.1,
                        WIND_STRIKE_OPEN_SPOT.2,
                        timeout,
                    )?;
                    skl_touched_ids.push(t_mob.object_id);
                    select_target(&mut mage, t_mob.object_id, t_mob.x, t_mob.y, t_mob.z, timeout)?;
                    // Seated cast rejection
                    let seq_sit = mage.next_seq();
                    send_action_use(&mut mage, 0)?;
                    mage.wait_packet(seq_sit, timeout, |p| {
                        p.opcode == Some(0x2f)
                            && p.body.len() >= 9
                            && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == mage_id
                    })?;
                    let seq_seated = mage.next_seq();
                    mage.skill_use(WIND_STRIKE_SKILL_ID, false, false)?;
                    mage.wait_packet(seq_seated, timeout, |p| p.opcode == Some(0x25))
                        .map_err(|e| format!("seated Wind Strike (1177) did not emit 0x25: {e}"))?;
                    if mage.packets_from(seq_seated).any(|p| {
                        decode_skill_started_header(&p.body) == Some((mage_id, WIND_STRIKE_SKILL_ID))
                    }) {
                        return Err("seated Wind Strike (1177) unexpectedly emitted 0x48".to_string());
                    }
                    let seq_stand = mage.next_seq();
                    send_action_use(&mut mage, 0)?;
                    mage.wait_packet(seq_stand, timeout, |p| {
                        p.opcode == Some(0x2f)
                            && p.body.len() >= 9
                            && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == mage_id
                    })?;
                    // Magic cast start -> verified completion (0x76, no 0x49) -> post-cast reuse rejection -> recovery recast
                    let seq_mc = mage.next_seq();
                    mage.skill_use(WIND_STRIKE_SKILL_ID, false, false)?;
                    let ws_start_pkt = mage.wait_packet(seq_mc, skill_wait, |p| {
                        decode_skill_started_header(&p.body) == Some((mage_id, WIND_STRIKE_SKILL_ID))
                    })?;
                    let ws_started_at = Instant::now();
                    let (_, _, ws_hit_ms, ws_reuse_ms) = decode_started_timing(&ws_start_pkt.body)
                        .ok_or_else(|| "failed decoding Wind Strike 0x48 hit/reuse timings".to_string())?;
                    mage.wait_packet(ws_start_pkt.seq.saturating_add(1), skill_wait, |p| {
                        is_skill_launched(&p.body, mage_id, WIND_STRIKE_SKILL_ID)
                            || is_skill_canceled(&p.body, mage_id)
                            || decode_die_object_id(&p.body) == Some(mage_id)
                    })
                    .map_err(|e| {
                        let ops: Vec<u8> = mage.packets_from(seq_mc).filter_map(|p| p.opcode).collect();
                        format!("Wind Strike (1177) normal cast did not emit MagicSkillLaunched (0x76): {e} (ops={ops:02x?})")
                    })?;
                    if mage.packets_from(seq_mc).any(|p| decode_die_object_id(&p.body) == Some(mage_id)) {
                        return Err("Wind Strike (1177) normal cast failed: mage died".to_string());
                    }
                    if mage.packets_from(seq_mc).any(|p| is_skill_canceled(&p.body, mage_id)) {
                        return Err("Wind Strike (1177) normal cast unexpectedly emitted MagicSkillCanceled (0x49)".to_string());
                    }
                    if !mage.packets_from(seq_mc).any(|p| is_skill_launched(&p.body, mage_id, WIND_STRIKE_SKILL_ID)) {
                        let ops: Vec<u8> = mage.packets_from(seq_mc).filter_map(|p| p.opcode).collect();
                        return Err(format!("Wind Strike (1177) normal cast missing MagicSkillLaunched (0x76) (ops={ops:02x?})"));
                    }
                    // Ensure an alive target is selected before probing post-cast reuse while keeping inside reuse window.
                    let ws_mob_died = mage
                        .packets_from(seq_mc)
                        .any(|p| decode_die_object_id(&p.body) == Some(t_mob.object_id));
                    let mut exclude = killed_ids.clone();
                    exclude.insert(t_mob.object_id);
                    if ws_mob_died {
                        let t_mob2 = admin_spawn_npc(
                            &mut mage,
                            STONE_GIANT_ID,
                            WIND_STRIKE_OPEN_SPOT.0,
                            WIND_STRIKE_OPEN_SPOT.1,
                            WIND_STRIKE_OPEN_SPOT.2,
                            timeout,
                        )?;
                        skl_touched_ids.push(t_mob2.object_id);
                        exclude.insert(t_mob2.object_id);
                        select_target(&mut mage, t_mob2.object_id, t_mob2.x, t_mob2.y, t_mob2.z, timeout)?;
                    }
                    let ws_post_cast = Duration::from_millis(ws_hit_ms.saturating_add(500));
                    if let Some(rem) = ws_post_cast.checked_sub(ws_started_at.elapsed()) {
                        mage.pump(rem);
                    }
                    if ws_started_at.elapsed() >= Duration::from_millis(ws_reuse_ms.saturating_sub(300)) {
                        return Err(format!(
                            "Wind Strike (1177) post-cast probe missed reuse window: elapsed={}ms reuse={ws_reuse_ms}ms",
                            ws_started_at.elapsed().as_millis()
                        ));
                    }
                    let seq_mreuse = mage.next_seq();
                    mage.skill_use(WIND_STRIKE_SKILL_ID, false, false)?;
                    mage.wait_packet(seq_mreuse, timeout, |p| p.opcode == Some(0x25))
                        .map_err(|e| format!("magic Wind Strike (1177) post-cast reuse did not emit 0x25: {e}"))?;
                    // Pump past reuse expiration to prove no queued_skill fired either!
                    let ws_reuse_end = ws_started_at + Duration::from_millis(ws_reuse_ms.saturating_add(500));
                    if let Some(rem) = ws_reuse_end.checked_duration_since(Instant::now()) {
                        mage.pump(rem);
                    }
                    if mage.packets_from(seq_mreuse).any(|p| {
                        decode_skill_started_header(&p.body) == Some((mage_id, WIND_STRIKE_SKILL_ID))
                    }) {
                        return Err("magic Wind Strike (1177) post-cast reuse unexpectedly emitted or queued a second 0x48".to_string());
                    }
                    // Positive recovery after reuse expired: teleport back to Talking Island (>100k away
                    // so the aggroed Stone Giant drops target) and cast on a fresh passive Gremlin.
                    teleport_and_appear(&mut mage, mob2.x, mob2.y, mob2.z, timeout)?;
                    let rec_mob = wait_for_mob(&mut mage, GREMLIN_TEMPLATE_ID, true, &exclude, 2000.0, timeout)?;
                    skl_touched_ids.push(rec_mob.object_id);
                    exclude.insert(rec_mob.object_id);
                    teleport_and_appear(&mut mage, rec_mob.x, rec_mob.y, rec_mob.z, timeout)?;
                    select_target(&mut mage, rec_mob.object_id, rec_mob.x, rec_mob.y, rec_mob.z, timeout)?;
                    let seq_wrec = mage.next_seq();
                    mage.skill_use(WIND_STRIKE_SKILL_ID, false, false)?;
                    let wrec_start = mage
                        .wait_packet(seq_wrec, skill_wait, |p| {
                            decode_skill_started_header(&p.body) == Some((mage_id, WIND_STRIKE_SKILL_ID))
                        })
                        .map_err(|e| format!("Wind Strike (1177) recovery after reuse expired did not start (0x48): {e}"))?;
                    mage.wait_packet(wrec_start.seq.saturating_add(1), skill_wait, |p| {
                        is_skill_launched(&p.body, mage_id, WIND_STRIKE_SKILL_ID)
                            || is_skill_canceled(&p.body, mage_id)
                            || decode_die_object_id(&p.body) == Some(mage_id)
                    })
                    .map_err(|e| {
                        let ops: Vec<u8> = mage.packets_from(seq_wrec).filter_map(|p| p.opcode).collect();
                        format!("Wind Strike (1177) recovery cast did not launch (0x76): {e} (ops={ops:02x?})")
                    })?;
                    if mage.packets_from(seq_wrec).any(|p| decode_die_object_id(&p.body) == Some(mage_id)) {
                        return Err("Wind Strike (1177) recovery cast failed: mage died".to_string());
                    }
                    if mage.packets_from(seq_wrec).any(|p| is_skill_canceled(&p.body, mage_id)) {
                        let ops: Vec<u8> = mage.packets_from(seq_wrec).filter_map(|p| p.opcode).collect();
                        return Err(format!("Wind Strike (1177) recovery cast unexpectedly canceled (0x49) (ops={ops:02x?})"));
                    }
                    if !mage.packets_from(seq_wrec).any(|p| is_skill_launched(&p.body, mage_id, WIND_STRIKE_SKILL_ID)) {
                        let ops: Vec<u8> = mage.packets_from(seq_wrec).filter_map(|p| p.opcode).collect();
                        return Err(format!("Wind Strike (1177) recovery cast missing MagicSkillLaunched (0x76) (ops={ops:02x?})"));
                    }
                    mage.pump(Duration::from_millis(ws_reuse_ms.saturating_add(600)));
                    // Mid-cast target loss: helper kills Gremlin while mage is casting Wind Strike (1177)
                    let victim = wait_for_mob(&mut mage, GREMLIN_TEMPLATE_ID, true, &exclude, 2000.0, timeout)?;
                    skl_touched_ids.push(victim.object_id);
                    teleport_and_appear(&mut mage, victim.x, victim.y, victim.z, timeout)?;
                    teleport_and_appear(&mut helper, victim.x, victim.y, victim.z, timeout)?;
                    select_target(&mut mage, victim.object_id, victim.x, victim.y, victim.z, timeout)?;
                    select_target(&mut helper, victim.object_id, victim.x, victim.y, victim.z, timeout)?;
                    let seq_tl = mage.next_seq();
                    mage.skill_use(WIND_STRIKE_SKILL_ID, false, false)?;
                    let _ = mage.wait_packet(seq_tl, skill_wait, |p| {
                        decode_skill_started_header(&p.body) == Some((mage_id, WIND_STRIKE_SKILL_ID))
                    })
                    .map_err(|e| format!("target-loss Wind Strike (1177) did not start: {e}"))?;
                    helper.attack(victim.object_id, victim.x, victim.y, victim.z, false)?;
                    let _cancel_pkt = mage
                        .wait_packet(seq_tl, skill_wait, |p| is_skill_canceled(&p.body, mage_id))
                        .map_err(|e| {
                            let ops: Vec<u8> = mage.packets_from(seq_tl).filter_map(|p| p.opcode).collect();
                            format!("target loss mid-cast did not emit MagicSkillCanceled (0x49) for mage {mage_id}: {e} (ops={ops:02x?})")
                        })?;
                    let victim_died = mage
                        .packets_from(seq_tl)
                        .any(|p| decode_die_object_id(&p.body) == Some(victim.object_id))
                        || mage
                            .wait_packet(seq_tl, timeout.max(Duration::from_secs(4)), |p| decode_die_object_id(&p.body) == Some(victim.object_id))
                            .is_ok();
                    if !victim_died {
                        return Err(format!("target loss check missing Die (0x06) for victim {}", victim.object_id));
                    }
                    if mage.packets_from(seq_tl).any(|p| is_skill_launched(&p.body, mage_id, WIND_STRIKE_SKILL_ID)) {
                        return Err("target loss check unexpectedly emitted MagicSkillLaunched (0x76) on dead target".to_string());
                    }
                    Ok(())
                })();
                let _ = mage.logout_and_close_ack(timeout);
                let _ = helper.logout_and_close_ack(timeout);
                // Positive recovery for Power Strike (3) after its 13s reuse expired during the Wind Strike checks.
                let ps_rec_res: Result<(), String> = (|| {
                    if let Some(rem) = ps_reuse_deadline.checked_duration_since(Instant::now()) {
                        killer.pump(rem);
                    }
                    let mut ps_exc = killed_ids.clone();
                    ps_exc.extend(skl_touched_ids.iter().copied());
                    ps_exc.insert(mob2.object_id);
                    let ps_mob_rec = wait_for_mob(&mut killer, GREMLIN_TEMPLATE_ID, true, &ps_exc, 1500.0, timeout)?;
                    skl_touched_ids.push(ps_mob_rec.object_id);
                    teleport_and_appear(&mut killer, ps_mob_rec.x, ps_mob_rec.y, ps_mob_rec.z, timeout)?;
                    select_target(&mut killer, ps_mob_rec.object_id, ps_mob_rec.x, ps_mob_rec.y, ps_mob_rec.z, timeout)?;
                    let seq_psrec = killer.next_seq();
                    killer.skill_use(POWER_STRIKE_SKILL_ID, false, false)?;
                    let psrec_start = killer
                        .wait_packet(seq_psrec, skill_wait, |p| {
                            decode_skill_started_header(&p.body) == Some((kid, POWER_STRIKE_SKILL_ID))
                        })
                        .map_err(|e| format!("Power Strike (3) recovery after reuse expired did not start (0x48): {e}"))?;
                    killer
                        .wait_packet(psrec_start.seq.saturating_add(1), skill_wait, |p| {
                            decode_die_object_id(&p.body) == Some(ps_mob_rec.object_id)
                                || (p.opcode == Some(0x0e)
                                    && decode_status_update(&p.body).is_ok_and(|su| {
                                        su.object_id == ps_mob_rec.object_id
                                            && su.attrs.iter().any(|&(k, _)| k == ATTR_CUR_HP)
                                    }))
                        })
                        .map_err(|e| format!("Power Strike (3) recovery cast did not land HP/Die update on target {}: {e}", ps_mob_rec.object_id))?;
                    if killer.packets_from(seq_psrec).any(|p| is_skill_canceled(&p.body, kid)) {
                        return Err("Power Strike (3) recovery cast unexpectedly canceled (0x49)".to_string());
                    }
                    Ok(())
                })();
                killed_ids.extend(skl_touched_ids);
                killed_ids.insert(mob2.object_id);
                mage_res.and(ps_rec_res)
            });
            match skill_res {
                Ok(()) => ctx.pass(
                    "combat_ai_pets::skill_dispatch_controls",
                    GROUP_COMBAT,
                    "Unknown skill 99999 rejected, Power Strike (3) start+reuse(0x25) verified, seated Wind Strike (1177) rejected, magic cast+reuse(0x25) verified, and mid-cast target-loss emitted MagicSkillCanceled (0x49)",
                ),
                Err(err) => ctx.fail(
                    "combat_ai_pets::skill_dispatch_controls",
                    GROUP_COMBAT,
                    None,
                    None,
                    "Skill dispatch control suite failed",
                    Some(err),
                ),
            }

            }

            if let Err(err) = idle.logout_and_close_ack(timeout) {
                ctx.fail(
                    "combat_ai_pets::idle_logout_ack",
                    GROUP_COMBAT,
                    None,
                    None,
                    "Idle combat oracle client failed LogoutSuccess (0x7e) acknowledgment",
                    Some(err),
                );
            }

            // 4. Executable checks replacing all 11 former ctx.gap stubs across Groups 3, 4, 5
            let vectors_dir = config.repo_root.join("verification").join("c4").join("oracle-vectors");

            // 4a. spawn.corpse_decay (all vectors via l2-world-data + dedicated live Gremlin DeleteObject timer)
            if want_decay {
            let decay_res: Result<String, String> = (|| {
                let vec_n = audit_corpse_decay_vectors(&vectors_dir)?;
                let d_mob = wait_for_mob(&mut killer, GREMLIN_TEMPLATE_ID, true, &killed_ids, 2000.0, timeout)
                    .map_err(|e| format!("wait_for_mob: {e}"))?;
                killed_ids.insert(d_mob.object_id);
                teleport_and_appear(&mut killer, d_mob.x, d_mob.y, d_mob.z, timeout)
                    .map_err(|e| format!("teleport to d_mob {}: {e}", d_mob.object_id))?;
                let (kill_seq, _die) = kill_mob(&mut killer, &d_mob, Duration::from_secs(20), 0)
                    .map_err(|e| format!("kill_mob {}: {e}", d_mob.object_id))?;
                let die_at = Instant::now();
                let already_gone = killer
                    .packets_from(kill_seq)
                    .any(|p| decode_delete_object_id(&p.body) == Some(d_mob.object_id));
                if !already_gone {
                    killer
                        .wait_packet(kill_seq, Duration::from_secs(15), |p| {
                            decode_delete_object_id(&p.body) == Some(d_mob.object_id)
                        })
                        .map_err(|e| format!("wait DeleteObject(0x12) for {}: {e}", d_mob.object_id))?;
                }
                let elapsed_ms = u64::try_from(die_at.elapsed().as_millis()).unwrap_or(u64::MAX);
                // Gremlin (5198) has vitals.corpseTime = 7000ms; guard both too-early (<3000ms) and too-late (>15000ms).
                if !(3_000..=15_000).contains(&elapsed_ms) {
                    return Err(format!(
                        "corpse {} decayed outside expected window [3000..=15000]ms (actual={elapsed_ms}ms, vecs={vec_n})",
                        d_mob.object_id
                    ));
                }
                Ok(format!(
                    "Corpse {} decayed via DeleteObject (0x12) in {elapsed_ms}ms (l2-world-data vecs={vec_n})",
                    d_mob.object_id
                ))
            })();
            match decay_res {
                Ok(msg) => ctx.pass_with_rule(
                    "combat_ai_pets::spawn_corpse_decay",
                    GROUP_AI_GEO,
                    "spawn.corpse_decay",
                    msg,
                ),
                Err(err) => ctx.fail(
                    "combat_ai_pets::spawn_corpse_decay",
                    GROUP_AI_GEO,
                    None,
                    Some("spawn.corpse_decay"),
                    "Killed Gremlin corpse did not decay via DeleteObject (0x12) within expected window",
                    Some(err),
                ),
            }

            }

            // Ensure admin panel is open with exact [0x0f, 0x25] barrier for subsequent checks.
            let admin_ok = if want_dmg || want_swap || want_drop {
                open_admin_panel(&mut killer, timeout)
            } else {
                Ok(())
            };

            // 4c. regen.posture_residence (real l2-stat-core/l2-hot-combat-core vectors + live 12s standing vs seated HP delta)
            // Runs at level 5 BEFORE raising level to 13 and BEFORE killing sole Gora Werewolf (12).
            if want_regen {
            let regen_res: Result<String, String> = (|| {
                let (exec_n, seated_mul) = audit_regen_vectors(&vectors_dir)?;
                let kid = killer_id.ok_or_else(|| "missing killer actor_id".to_string())?;
                if !want_skill {
                    open_admin_panel(&mut killer, timeout)?;
                    let s_lv = killer.next_seq();
                    killer.bypass("admin-set-level 5")?;
                    killer.wait_packet(s_lv, timeout, |p| p.opcode == Some(0x58))?;
                }
                teleport_and_appear(&mut killer, HOSTILE_MOB_SPOT.0, HOSTILE_MOB_SPOT.1, HOSTILE_MOB_SPOT.2, timeout)?;
                let mob = wait_for_mob(&mut killer, HOSTILE_MOB_ID, true, &killed_ids, 2500.0, timeout)?;
                teleport_and_appear(&mut killer, mob.x, mob.y, mob.z, timeout)?;
                let seq_dmg = killer.next_seq();
                // Wait until hostile Gora Werewolf (12) drops actual HP <= 65% of maxHP so neither 12s window caps.
                let max_hp_i32 = latest_user_info(killer.packet_log())
                    .and_then(|(_, h)| h.max_hp)
                    .ok_or_else(|| "missing maxHP in UserInfo before regen check".to_string())?;
                let max_hp = u32::try_from(max_hp_i32)
                    .map_err(|_| format!("negative maxHP in UserInfo: {max_hp_i32}"))?;
                let hp_target = max_hp.saturating_mul(65) / 100;
                killer
                    .wait_packet(seq_dmg, Duration::from_secs(24), |p| {
                        p.opcode == Some(0x0e)
                            && decode_status_update(&p.body).is_ok_and(|su| {
                                su.object_id == kid
                                    && su.attrs.iter().any(|&(k, v)| k == ATTR_CUR_HP && v > 0 && v <= hp_target)
                            })
                    })
                    .map_err(|e| format!("did not take HP damage <= {hp_target}/{max_hp} from hostile mob {HOSTILE_MOB_ID}: {e}"))?;
                // Disengage away and read post-teleport UserInfo (0x04) emitted after TeleportToLocation (0x28).
                let seq_dis = teleport_and_appear(&mut killer, -84_108, 244_604, -3_729, timeout)?;
                let base_ui_pkt = killer
                    .packets_from(seq_dis)
                    .filter(|p| p.opcode == Some(0x04))
                    .last()
                    .ok_or_else(|| "missing post-teleport UserInfo (0x04) before regen check".to_string())?;
                let base_hp_i32 = decode_user_info(&base_ui_pkt.body)
                    .map_err(|e| format!("decode post-teleport UserInfo: {e:?}"))?
                    .hp;
                let base_hp = u32::try_from(base_hp_i32)
                    .map_err(|_| format!("negative post-teleport HP: {base_hp_i32}"))?;
                if base_hp == 0 || base_hp >= max_hp {
                    return Err(format!(
                        "killer HP invalid for regen check ({base_hp}/{max_hp}) after hostile mob hit"
                    ));
                }
                // Align both windows to discrete 0x0e HP regen tick boundaries (4 complete ~3s ticks each)
                // so unaligned walls can never pit 5 standing ticks against 3 seated ticks.
                let wait_next_hp_tick = |c: &mut C4WireClient, min_hp: u32, wait: Duration| -> Result<(u32, Instant), String> {
                    let seq_t = c.next_seq();
                    let pkt = c.wait_packet(seq_t, wait, |p| {
                        p.opcode == Some(0x0e)
                            && decode_status_update(&p.body).is_ok_and(|su| {
                                su.object_id == kid
                                    && su.attrs.iter().any(|&(k, v)| k == ATTR_CUR_HP && v > min_hp)
                            })
                    })?;
                    let hp = decode_status_update(&pkt.body)
                        .ok()
                        .and_then(|su| su.attrs.into_iter().find_map(|(k, v)| (k == ATTR_CUR_HP).then_some(v)))
                        .ok_or_else(|| "missing ATTR_CUR_HP in regen StatusUpdate (0x0e)".to_string())?;
                    Ok((hp, Instant::now()))
                };
                let tick_wait = timeout.max(Duration::from_secs(8));
                let (stand_start_hp, t_stand_start) = wait_next_hp_tick(&mut killer, base_hp, tick_wait)
                    .map_err(|e| format!("missing standing regen start 0x0e tick: {e}"))?;
                let mut stand_hp_u32 = stand_start_hp;
                let mut t_stand_end = t_stand_start;
                for tick in 1..=4 {
                    let (next_hp, ts) = wait_next_hp_tick(&mut killer, stand_hp_u32, tick_wait)
                        .map_err(|e| format!("missing standing regen 0x0e tick {tick}/4: {e}"))?;
                    stand_hp_u32 = next_hp;
                    t_stand_end = ts;
                }
                let stand_secs = t_stand_end.duration_since(t_stand_start).as_secs_f64().max(1.0);
                let stand_hp = i32::try_from(stand_hp_u32)
                    .map_err(|_| format!("standing HP overflowed i32: {stand_hp_u32}"))?;
                let stand_gain = i64::from(stand_hp_u32) - i64::from(stand_start_hp);
                let seq_sit = killer.next_seq();
                send_change_wait_type(&mut killer, 0)?;
                let _sit_toggle = killer.wait_packet(seq_sit, timeout.max(Duration::from_secs(3)), |p| {
                    p.opcode == Some(0x2f)
                        && p.body.len() >= 9
                        && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == kid
                        && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == 0
                })?;
                // Exclude the partial tick straddling the stand->sit transition.
                let (sit_start_hp, t_sit_start) = wait_next_hp_tick(&mut killer, stand_hp_u32, tick_wait)
                    .map_err(|e| format!("missing seated regen start 0x0e tick: {e}"))?;
                let mut sit_hp_u32 = sit_start_hp;
                let mut t_sit_end = t_sit_start;
                for tick in 1..=4 {
                    let (next_hp, ts) = wait_next_hp_tick(&mut killer, sit_hp_u32, tick_wait)
                        .map_err(|e| format!("missing seated regen 0x0e tick {tick}/4: {e}"))?;
                    sit_hp_u32 = next_hp;
                    t_sit_end = ts;
                }
                let sit_secs = t_sit_end.duration_since(t_sit_start).as_secs_f64().max(1.0);
                let seq_stand = killer.next_seq();
                send_change_wait_type(&mut killer, 1)?;
                let _stand_toggle = killer.wait_packet(seq_stand, timeout.max(Duration::from_secs(3)), |p| {
                    p.opcode == Some(0x2f)
                        && p.body.len() >= 9
                        && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == kid
                        && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == 1
                })?;
                let sit_hp = i32::try_from(sit_hp_u32)
                    .map_err(|_| format!("seated HP overflowed i32: {sit_hp_u32}"))?;
                let sit_gain = i64::from(sit_hp_u32) - i64::from(sit_start_hp);
                if sit_hp >= max_hp_i32 {
                    return Err(format!(
                        "seated regen window capped at maxHP ({sit_hp}/{max_hp_i32}); cannot compare uncapped rates"
                    ));
                }
                let stand_rate = (stand_gain as f64) / stand_secs;
                let sit_rate = (sit_gain as f64) / sit_secs;
                if stand_gain <= 0 || sit_gain <= 0 || sit_rate <= stand_rate {
                    return Err(format!(
                        "seated HP regen rate ({sit_rate:.2}/s, +{sit_gain} in {sit_secs:.1}s) did not exceed standing rate ({stand_rate:.2}/s, +{stand_gain} in {stand_secs:.1}s): hp {stand_start_hp}->{stand_hp}->{sit_start_hp}->{sit_hp}/{max_hp}"
                    ));
                }
                Ok(format!(
                    "regen core_vecs={exec_n} (seated_mul={seated_mul}); hp {stand_start_hp}->{stand_hp}(+{stand_gain}, {stand_rate:.2}/s) / {sit_start_hp}->{sit_hp}(+{sit_gain}, {sit_rate:.2}/s)/{max_hp}"
                ))
            })();
            match regen_res {
                Ok(msg) => ctx.pass_with_rule(
                    "combat_ai_pets::posture_regen_check",
                    GROUP_COMBAT,
                    "regen.posture_residence",
                    msg,
                ),
                Err(err) => ctx.fail(
                    "combat_ai_pets::posture_regen_check",
                    GROUP_COMBAT,
                    Some("TON14/L2Solo#297"),
                    Some("regen.posture_residence"),
                    "Posture regen vector or live check failed",
                    Some(err),
                ),
            }

            }

            // 4d. npc.ai.combat_loop (17 core vectors + live aggro radius neg/pos, chase leash,
            // social assist pos/neg, NPC active skill casting, and raid-boss spawn-home territory leash)
            if want_ai {
            let ai_res: Result<String, String> = (|| {
                let exec_n = audit_npc_ai_vectors(&vectors_dir)?;
                let kid = killer_id.ok_or_else(|| "missing killer actor_id".to_string())?;
                if !want_skill && !want_regen {
                    open_admin_panel(&mut killer, timeout)?;
                    let s_lv = killer.next_seq();
                    killer.bypass("admin-set-level 5")?;
                    killer.wait_packet(s_lv, timeout, |p| p.opcode == Some(0x58))?;
                }
                // Reset any leftover engagement from posture_regen_check by kiting well past NPC_CHASE_GIVEUP_RANGE (4000u) first.
                teleport_and_appear(&mut killer, HOSTILE_MOB_SPOT.0, HOSTILE_MOB_SPOT.1, HOSTILE_MOB_SPOT.2, timeout)?;
                let mob = wait_for_mob(&mut killer, HOSTILE_MOB_ID, true, &killed_ids, 2500.0, timeout)?;
                let kite_x = mob.x.saturating_add(4_700);
                let _ = teleport_and_appear(&mut killer, kite_x, mob.y, mob.z, timeout)?;
                killer.pump(Duration::from_millis(1_000));

                // (a) Aggro radius (Gora Werewolf 12, aggro_radius = 500):
                // Negative control: standing 750u away (> 500u) must NOT trigger autonomous aggro.
                let seq_far = teleport_and_appear(&mut killer, mob.x.saturating_add(750), mob.y, mob.z, timeout)?;
                killer.pump(Duration::from_millis(2_500));
                let aggro_far = killer.packets_from(seq_far).any(|p| {
                    decode_move_to_pawn_ids(&p.body) == Some((mob.object_id, kid))
                        || decode_attack_header(&p.body).is_some_and(|(s, d, _, _)| s == mob.object_id && d == kid)
                });
                if aggro_far {
                    return Err(format!("mob {HOSTILE_MOB_ID} (obj={}, aggro=500) auto-aggroed player at 750u", mob.object_id));
                }
                // Positive control: stepping to 250u (< 500u) WITHOUT attacking must trigger autonomous aggro.
                let seq_near = teleport_and_appear(&mut killer, mob.x.saturating_add(250), mob.y, mob.z, timeout)?;
                let auto_aggroed = killer
                    .wait_packet(seq_near, Duration::from_secs(5), |p| {
                        decode_move_to_pawn_ids(&p.body) == Some((mob.object_id, kid))
                            || decode_attack_header(&p.body).is_some_and(|(s, d, _, _)| s == mob.object_id && d == kid)
                    })
                    .is_ok();
                if !auto_aggroed {
                    return Err(format!("mob {HOSTILE_MOB_ID} (obj={}, aggro=500) did not auto-aggro player at 250u", mob.object_id));
                }
                // Chase-range leash: kite 4700u (> NPC_CHASE_GIVEUP_RANGE 4000 with wander/chase margin, < view radius 6000) and confirm disengage.
                let seq_kite = teleport_and_appear(&mut killer, kite_x, mob.y, mob.z, timeout)?;
                killer.pump(Duration::from_millis(2_500));
                let still_engaged = killer.packets_from(seq_kite).any(|p| {
                    decode_attack_header(&p.body).is_some_and(|(s, d, _, _)| s == mob.object_id && d == kid)
                        || decode_move_to_pawn_ids(&p.body) == Some((mob.object_id, kid))
                });
                if still_engaged {
                    return Err(format!("hostile mob {HOSTILE_MOB_ID} stayed engaged beyond leash distance (4700)"));
                }

                // Dedicated isolated client for social assist, casting, and raid-boss territory leash.
                ensure_char_with_class(game_port, ACCOUNT_AI, CHAR_AI, 0, 0, timeout)?;
                let (mut ai_cli, _ai_ui) = login_and_read(game_port, ACCOUNT_AI, true, 300, timeout)?;
                let ai_id = ai_cli.actor_id().ok_or_else(|| "missing ai_cli actor_id".to_string())?;
                let ai_sub_res: Result<String, String> = (|| {
                    // (b) Social assist positive control: passive Ant clan pack (helpRadius=300) at Wasteland Ant Nest.
                    admin_set_level_wait(&mut ai_cli, 50, timeout)?;
                    let seq_ant = teleport_and_appear(&mut ai_cli, ANT_CLAN_SPOT.0, ANT_CLAN_SPOT.1, ANT_CLAN_SPOT.2, timeout)?;
                    let ants = collect_visible_npcs(&mut ai_cli, seq_ant, &ANT_CLAN_IDS, ANT_CLAN_SPOT.2, 220, Duration::from_millis(1_800));
                    let mut pair = None;
                    for i in 0..ants.len() {
                        for j in (i + 1)..ants.len() {
                            let d = dist_2d(ants[i].x, ants[i].y, ants[j].x, ants[j].y);
                            if d <= 280.0 && (ants[i].z - ants[j].z).abs() <= 120 {
                                pair = Some((ants[i], ants[j], d));
                                break;
                            }
                        }
                        if pair.is_some() {
                            break;
                        }
                    }
                    let (ant_a, ant_b, ant_dist) = pair.ok_or_else(|| {
                        format!("could not find two passive Ant clan mobs within 280u at {ANT_CLAN_SPOT:?} (saw {} ants)", ants.len())
                    })?;
                    teleport_and_appear(&mut ai_cli, ant_a.x, ant_a.y, ant_a.z, timeout)?;
                    let seq_soc = ai_cli.next_seq();
                    ai_cli.attack(ant_a.object_id, ant_a.x, ant_a.y, ant_a.z, false)?;
                    let assisted = ai_cli
                        .wait_packet(seq_soc, Duration::from_secs(6), |p| {
                            decode_move_to_pawn_ids(&p.body) == Some((ant_b.object_id, ai_id))
                                || decode_attack_header(&p.body).is_some_and(|(s, d, _, _)| s == ant_b.object_id && d == ai_id)
                        })
                        .is_ok();
                    if !assisted {
                        return Err(format!(
                            "social assist failed: attacking Ant {} (obj={}) did not pull same-clan Ant {} (obj={}) at {ant_dist:.0}u (helpRadius=300)",
                            ant_a.npc_id, ant_a.object_id, ant_b.npc_id, ant_b.object_id
                        ));
                    }
                    // Disengage Ant pack cleanly (> NPC_CHASE_GIVEUP_RANGE 4000u with wander/chase margin).
                    teleport_and_appear(&mut ai_cli, ant_a.x.saturating_add(4_700), ant_a.y, ant_a.z, timeout)?;
                    ai_cli.pump(Duration::from_millis(600));

                    // (b2) Mandatory all-time clanned social-assist negative controls at Ruins of Despair (-17702, 147444, -3752):
                    // Attacking Skeleton Infantryman (515, Skeleton clan, helpRadius=300) exercises can_social_assist and must NOT pull:
                    //   1. Ruin Imp (506, Demonic clan, ~202u <= 300u — different clan inside helpRadius), nor
                    //   2. Shield Skeleton (514, Skeleton clan, ~534u > 300u — same clan outside helpRadius).
                    admin_set_level_wait(&mut ai_cli, 25, timeout)?;
                    let seq_mix = teleport_and_appear(&mut ai_cli, MIXED_CLAN_SPOT.0, MIXED_CLAN_SPOT.1, MIXED_CLAN_SPOT.2, timeout)?;
                    let skels = collect_visible_npcs(&mut ai_cli, seq_mix, &[SKELETON_INFANTRY_ID], MIXED_CLAN_SPOT.2, 250, Duration::from_millis(1_800));
                    let imps = collect_visible_npcs(&mut ai_cli, seq_mix, &[RUIN_IMP_ID], MIXED_CLAN_SPOT.2, 250, Duration::from_millis(400));
                    let shields = collect_visible_npcs(&mut ai_cli, seq_mix, &[SHIELD_SKELETON_ID], MIXED_CLAN_SPOT.2, 250, Duration::from_millis(400));
                    let skel_near = skels
                        .iter()
                        .copied()
                        .find(|m| dist_2d(m.x, m.y, MIXED_CLAN_SPOT.0, MIXED_CLAN_SPOT.1) <= 250.0)
                        .ok_or_else(|| format!("Skeleton Infantryman ({SKELETON_INFANTRY_ID}) not found at {MIXED_CLAN_SPOT:?} (saw {})", skels.len()))?;
                    let imp_near = imps
                        .iter()
                        .copied()
                        .find(|v| dist_2d(v.x, v.y, skel_near.x, skel_near.y) <= 300.0 && (v.z - skel_near.z).abs() <= 120)
                        .ok_or_else(|| format!("Ruin Imp ({RUIN_IMP_ID}) not found within 300u of Skeleton obj={} (saw {} imps)", skel_near.object_id, imps.len()))?;
                    let shield_far = shields
                        .iter()
                        .copied()
                        .find(|s| dist_2d(s.x, s.y, skel_near.x, skel_near.y) > 350.0)
                        .ok_or_else(|| format!("out-of-radius Shield Skeleton ({SHIELD_SKELETON_ID}) >350u not found near {MIXED_CLAN_SPOT:?} (saw {} shields)", shields.len()))?;
                    let imp_dist = dist_2d(imp_near.x, imp_near.y, skel_near.x, skel_near.y);
                    let far_dist = dist_2d(shield_far.x, shield_far.y, skel_near.x, skel_near.y);
                    let seq_neg_soc = ai_cli.next_seq();
                    ai_cli.attack(skel_near.object_id, skel_near.x, skel_near.y, skel_near.z, false)?;
                    ai_cli
                        .wait_packet(seq_neg_soc, Duration::from_secs(5), |p| {
                            decode_move_to_pawn_ids(&p.body) == Some((skel_near.object_id, ai_id))
                                || decode_attack_header(&p.body).is_some_and(|(s, d, _, _)| s == skel_near.object_id && d == ai_id)
                        })
                        .map_err(|e| format!("Skeleton Infantryman ({SKELETON_INFANTRY_ID}, obj={}) did not engage: {e}", skel_near.object_id))?;
                    ai_cli.pump(Duration::from_millis(2_500));
                    let diff_clan_assisted = ai_cli.packets_from(seq_neg_soc).any(|p| {
                        decode_move_to_pawn_ids(&p.body) == Some((imp_near.object_id, ai_id))
                            || decode_attack_header(&p.body).is_some_and(|(s, d, _, _)| s == imp_near.object_id && d == ai_id)
                    });
                    if diff_clan_assisted {
                        return Err(format!("different-clan Ruin Imp ({RUIN_IMP_ID}, obj={}) at {imp_dist:.0}u falsely assisted Skeleton clan Infantryman ({SKELETON_INFANTRY_ID}, obj={})", imp_near.object_id, skel_near.object_id));
                    }
                    let far_clan_assisted = ai_cli.packets_from(seq_neg_soc).any(|p| {
                        decode_move_to_pawn_ids(&p.body) == Some((shield_far.object_id, ai_id))
                            || decode_attack_header(&p.body).is_some_and(|(s, d, _, _)| s == shield_far.object_id && d == ai_id)
                    });
                    if far_clan_assisted {
                        return Err(format!("out-of-radius same-clan Shield Skeleton ({SHIELD_SKELETON_ID}, obj={}) at {far_dist:.0}u (>300u) falsely assisted obj={}", shield_far.object_id, skel_near.object_id));
                    }
                    teleport_and_appear(&mut ai_cli, skel_near.x.saturating_add(4_700), skel_near.y, skel_near.z, timeout)?;
                    ai_cli.pump(Duration::from_millis(600));

                    // (c) Mob active skill casting: Evil Eye (426, skills 4151/4160).
                    admin_set_level_wait(&mut ai_cli, 12, timeout)?;
                    let seq_ee = teleport_and_appear(&mut ai_cli, EVIL_EYE_SPOT.0, EVIL_EYE_SPOT.1, EVIL_EYE_SPOT.2, timeout)?;
                    let eyes = collect_visible_npcs(&mut ai_cli, seq_ee, &[EVIL_EYE_ID], EVIL_EYE_SPOT.2, 400, Duration::from_millis(1_800));
                    let eye = eyes.first().copied().ok_or_else(|| format!("Evil Eye ({EVIL_EYE_ID}) not found near {EVIL_EYE_SPOT:?}"))?;
                    // Unequip starter weapon (from login ItemsList 0x1b) so single hit leaves Evil Eye alive to cast.
                    let equipped_oids: Vec<i32> = ai_cli
                        .packet_log()
                        .iter()
                        .rev()
                        .find(|p| p.opcode == Some(0x1b))
                        .and_then(|p| decode_items_list(&p.body).ok())
                        .map(|list| list.items.into_iter().filter(|i| i.equipped).map(|i| i.object_id).collect())
                        .unwrap_or_default();
                    for oid in equipped_oids {
                        let _ = ai_cli.use_item(oid);
                    }
                    ai_cli.pump(Duration::from_millis(250));
                    teleport_and_appear(&mut ai_cli, eye.x.saturating_add(30), eye.y, eye.z, timeout)?;
                    let seq_cast = ai_cli.next_seq();
                    ai_cli.attack(eye.object_id, eye.x, eye.y, eye.z, false)?;
                    // Wait for Evil Eye to start retaliating, then step back 200u so we stop swinging while staying inside 600u spell range.
                    let _ = ai_cli.wait_packet(seq_cast, Duration::from_secs(4), |p| {
                        decode_move_to_pawn_ids(&p.body) == Some((eye.object_id, ai_id))
                            || decode_attack_header(&p.body).is_some_and(|(s, d, _, _)| s == eye.object_id && d == ai_id)
                    });
                    let _ = ai_cli.walk(eye.x.saturating_add(220), eye.y, eye.z, eye.x.saturating_add(30), eye.y, eye.z);
                    // BALANCED AI (Evil Eye 426) has 5% range / 12% close-range cast chance per tick;
                    // allow up to 36s so RNG variance does not flake while still proving live casting.
                    let cast_pkt = ai_cli
                        .wait_packet(seq_cast, Duration::from_secs(36), |p| {
                            p.opcode == Some(0x48)
                                && decode_magic_skill_use(&p.body).is_ok_and(|m| m.actor_id == eye.object_id && m.target_id == ai_id)
                        })
                        .map_err(|e| {
                            let eye_atks = ai_cli.packets_from(seq_cast).filter(|p| decode_attack_header(&p.body).is_some_and(|(s, _, _, _)| s == eye.object_id)).count();
                            let ai_atks = ai_cli.packets_from(seq_cast).filter(|p| decode_attack_header(&p.body).is_some_and(|(s, _, _, _)| s == ai_id)).count();
                            let eye_casts: Vec<_> = ai_cli.packets_from(seq_cast).filter(|p| p.opcode == Some(0x48)).filter_map(|p| decode_magic_skill_use(&p.body).ok()).map(|m| (m.actor_id, m.target_id, m.skill_id)).collect();
                            let eye_died = ai_cli.packets_from(seq_cast).any(|p| p.opcode == Some(0x06) && p.body.len() >= 5 && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == eye.object_id);
                            let ai_hp = crate::oracles::parity_helpers::latest_actor_hp(&ai_cli, ai_id, seq_cast);
                            format!("Evil Eye ({EVIL_EYE_ID}, obj={}) did not cast active magic skill (4151/4160) on player {ai_id}: {e} (eye_atks={eye_atks}, ai_atks={ai_atks}, eye_died={eye_died}, ai_hp={ai_hp:?}, casts={eye_casts:?}, loc={:?}, eye=({},{},{}))", eye.object_id, ai_cli.actor_loc(), eye.x, eye.y, eye.z)
                        })?;
                    let cast = decode_magic_skill_use(&cast_pkt.body).map_err(|e| format!("decode mob 0x48: {e:?}"))?;

                    // (d) Spawn-home territory leash: pull regular Raid Boss Pan Dryad (10019, Lv25) > 1500u from home
                    // in two <1500u hops along the unobstructed north corridor (20_23.l2j: x=7288..7480 open,
                    // y=169433..167433; x=7224 has blocked nswe=0xd/0x9 at y=167545, 167513, and straight west
                    // crosses a blocked ridge at x=5912..5848) so it exceeds RAID_BOSS_LEASH_RANGE (1500u)
                    // and teleports home (0x28). Gear Lv25 bait with D-grade armor + Fighter MELEE_BUFFS (no reflect 305).
                    admin_set_level_wait(&mut ai_cli, 25, timeout)?;
                    crate::oracles::parity_helpers::admin_give_adena(&mut ai_cli, CHAR_AI, 2_000_000, timeout)?;
                    for armor_id in [352, 2378, 2411, 2425, 2449, 2493] {
                        if let Some(it) = crate::oracles::parity_helpers::admin_shop_buy(
                            &mut ai_cli,
                            "armor-d",
                            armor_id,
                            1,
                            timeout,
                        )?
                        .into_iter()
                        .find(|i| i.item_id == armor_id)
                        {
                            ai_cli.use_item(it.object_id)?;
                        }
                    }
                    crate::oracles::parity_helpers::admin_full_buff(&mut ai_cli, timeout)?;
                    ai_cli.pump(Duration::from_millis(200));
                    teleport_and_appear(&mut ai_cli, PAN_DRYAD_SPOT.0, PAN_DRYAD_SPOT.1, PAN_DRYAD_SPOT.2, timeout)?;
                    let boss = wait_for_mob(&mut ai_cli, PAN_DRYAD_RB_ID, false, &killed_ids, 2500.0, timeout)?;
                    let home = (boss.x, boss.y, boss.z);
                    teleport_and_appear(&mut ai_cli, home.0, home.1.saturating_sub(80), home.2, timeout)?;
                    let seq_rb = ai_cli.next_seq();
                    ai_cli.attack(boss.object_id, home.0, home.1, home.2, false)?;
                    ai_cli
                        .wait_packet(seq_rb, Duration::from_secs(6), |p| {
                            decode_move_to_pawn_ids(&p.body) == Some((boss.object_id, ai_id))
                                || decode_attack_header(&p.body).is_some_and(|(s, d, _, _)| s == boss.object_id && d == ai_id)
                        })
                        .map_err(|e| format!("Pan Dryad ({PAN_DRYAD_RB_ID}, obj={}) did not engage: {e}", boss.object_id))?;
                    let hop1_y = home.1.saturating_sub(900);
                    teleport_and_appear(&mut ai_cli, home.0, hop1_y, home.2, timeout)?;
                    // Within-leash negative control: boss must NOT prematurely reset home at 900u (< 1500u leash).
                    ai_cli.pump(Duration::from_millis(3_500));
                    let seq_before_hop2 = ai_cli.next_seq();
                    let ai_died_before_hop2 = ai_cli.packets_from(seq_rb).any(|p| {
                        p.opcode == Some(0x06)
                            && crate::wire_client::decode_die(&p.body)
                                .is_ok_and(|d| d.object_id == ai_id)
                    });
                    if ai_died_before_hop2 {
                        let ai_hp = crate::oracles::parity_helpers::latest_actor_hp(&ai_cli, ai_id, seq_rb);
                        return Err(format!(
                            "Pan Dryad ({PAN_DRYAD_RB_ID}, obj={}) killed ai_cli ({ai_id}) before hop2 (hp={ai_hp:?}, loc={:?})",
                            boss.object_id,
                            ai_cli.actor_loc()
                        ));
                    }
                    let premature_reset = ai_cli.packets_from(seq_rb).any(|p| {
                        p.seq < seq_before_hop2
                            && p.opcode == Some(0x28)
                            && decode_teleport_to_location(&p.body).is_ok_and(|tp| {
                                tp.target_id == boss.object_id && dist_2d(tp.x, tp.y, home.0, home.1) <= 100.0
                            })
                    });
                    if premature_reset {
                        return Err(format!("Pan Dryad ({PAN_DRYAD_RB_ID}, obj={}) prematurely reset home while within 900u (<1500u leash)", boss.object_id));
                    }
                    let hop2_y = home.1.saturating_sub(1_900);
                    teleport_and_appear(&mut ai_cli, home.0, hop2_y, home.2, timeout)?;
                    let reset_wait = timeout.max(Duration::from_secs(12));
                    let rb_reset = ai_cli
                        .wait_packet(seq_before_hop2, reset_wait, |p| {
                            p.opcode == Some(0x28)
                                && decode_teleport_to_location(&p.body).is_ok_and(|tp| {
                                    tp.target_id == boss.object_id && dist_2d(tp.x, tp.y, home.0, home.1) <= 100.0
                                })
                        })
                        .is_ok();
                    if !rb_reset {
                        let ai_died = ai_cli.packets_from(seq_rb).any(|p| {
                            p.opcode == Some(0x06)
                                && crate::wire_client::decode_die(&p.body)
                                    .is_ok_and(|d| d.object_id == ai_id)
                        });
                        let ai_hp = crate::oracles::parity_helpers::latest_actor_hp(&ai_cli, ai_id, seq_rb);
                        let boss_pkts: Vec<String> = ai_cli
                            .packets_from(seq_rb)
                            .filter_map(|p| match p.opcode {
                                Some(0x60) => decode_move_to_pawn_ids(&p.body)
                                    .filter(|(s, _)| *s == boss.object_id)
                                    .map(|(_, d)| format!("0x60(to={d})")),
                                Some(0x01) => decode_move_to_location_dest(&p.body)
                                    .filter(|(s, _, _, _)| *s == boss.object_id)
                                    .map(|(_, x, y, z)| format!("0x01({x},{y},{z})")),
                                Some(0x05) => decode_attack_header(&p.body)
                                    .filter(|(s, _, _, _)| *s == boss.object_id)
                                    .map(|(_, d, dmg, _)| format!("0x05(to={d},dmg={dmg})")),
                                Some(0x48) => decode_magic_skill_use(&p.body)
                                    .ok()
                                    .filter(|m| m.actor_id == boss.object_id)
                                    .map(|m| format!("0x48(skill={},to={})", m.skill_id, m.target_id)),
                                Some(0x28) => decode_teleport_to_location(&p.body)
                                    .ok()
                                    .filter(|tp| tp.target_id == boss.object_id)
                                    .map(|tp| format!("0x28({},{},{})", tp.x, tp.y, tp.z)),
                                _ => None,
                            })
                            .collect();
                        return Err(format!(
                            "Pan Dryad ({PAN_DRYAD_RB_ID}, obj={}) did not emit TeleportToLocation(0x28) home reset strictly after crossing 1500u leash within {}ms (ai_died={ai_died}, ai_hp={ai_hp:?}, home={home:?}, loc={:?}, boss_pkts={boss_pkts:?})",
                            boss.object_id,
                            reset_wait.as_millis(),
                            ai_cli.actor_loc()
                        ));
                    }
                    Ok(format!(
                        "social_assist={}/{}@{ant_dist:.0}u(neg_diffclan={RUIN_IMP_ID}@{imp_dist:.0}u,neg_far={SHIELD_SKELETON_ID}@{far_dist:.0}u), mob_cast=426->skill_{}, rb_leash={PAN_DRYAD_RB_ID}(900u=stay,1900u=reset)",
                        ant_a.npc_id, ant_b.npc_id, cast.skill_id
                    ))
                })();
                let _ = ai_cli.logout_and_close_ack(timeout);
                let sub_msg = ai_sub_res?;
                Ok(format!(
                    "npc_ai core_vecs={exec_n}; mob {HOSTILE_MOB_ID} aggro(750u=none,250u=auto)+leash(4700u); {sub_msg}"
                ))
            })();
            match ai_res {
                Ok(msg) => ctx.pass_with_rule(
                    "combat_ai_pets::mob_ai_combat_loop",
                    GROUP_AI_GEO,
                    "npc.ai.combat_loop",
                    msg,
                ),
                Err(err) => ctx.fail(
                    "combat_ai_pets::mob_ai_combat_loop",
                    GROUP_AI_GEO,
                    None,
                    Some("npc.ai.combat_loop"),
                    "Live mob AI aggro/leash loop failed",
                    Some(err),
                ),
            }

            }

            // 4b. damage.target_modifiers (53 l2-hot-combat-core vectors + live Soulshot NG vs bare hit
            // + live Stone Giant 378 Blunt-Weak 1.2x vs Dagger-Resist 0.8x normalized ratio >= 1.20x)
            if want_dmg {
            let dmg_res: Result<String, String> = (|| {
                let exec_n = audit_damage_modifier_vectors(&vectors_dir)?;
                admin_ok.as_ref().map_err(Clone::clone)?;
                let kid = killer_id.ok_or_else(|| "missing killer actor_id".to_string())?;
                // Part 1: Soulshot NG (1835) vs bare hit on Gremlin (5198) at Talking Island starter spawn.
                teleport_and_appear(&mut killer, gremlin_spawn.0, gremlin_spawn.1, gremlin_spawn.2, timeout)?;
                admin_shop_buy(&mut killer, "supply-soulshots", SOULSHOT_NG_ID, 20, timeout)?;
                let shot_obj_id = query_item_obj_id_ro(&db_path, CHAR_KILLER, SOULSHOT_NG_ID)?;
                let mut bare_hit = None;
                for attempt in 0..5 {
                    let mob = wait_for_mob(&mut killer, GREMLIN_TEMPLATE_ID, true, &killed_ids, 2500.0, timeout)?;
                    killed_ids.insert(mob.object_id);
                    teleport_and_appear(&mut killer, mob.x, mob.y, mob.z, timeout)?;
                    select_target(&mut killer, mob.object_id, mob.x, mob.y, mob.z, timeout)?;
                    let seq_bare = killer.next_seq();
                    killer.attack(mob.object_id, mob.x, mob.y, mob.z, false)?;
                    let pkt = killer.wait_packet(seq_bare, timeout, |p| {
                        decode_attack_header(&p.body).is_some_and(|(s, d, _, _)| s == kid && d == mob.object_id)
                    })?;
                    let (_, _, dmg, flags) = decode_attack_header(&pkt.body)
                        .ok_or_else(|| "failed decoding bare Attack (0x05)".to_string())?;
                    killer
                        .wait_packet(seq_bare, Duration::from_secs(12), |p| {
                            p.opcode == Some(0x06)
                                && p.body.len() >= 5
                                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == mob.object_id
                        })
                        .map_err(|e| format!("finish bare Gremlin {} (attempt {attempt}): {e}", mob.object_id))?;
                    killer.pump(Duration::from_millis(120));
                    if dmg > 0 && (flags & 0xe0) == 0 && (flags & 0x10) == 0 {
                        bare_hit = Some((dmg, flags));
                        break;
                    }
                }
                let (bare_dmg, bare_flags) = bare_hit.ok_or_else(|| {
                    "could not observe a clean non-crit/non-miss/non-shield bare hit on Gremlin".to_string()
                })?;
                let mut ss_hit = None;
                for attempt in 0..5 {
                    let seq_charge = killer.next_seq();
                    killer.use_item(shot_obj_id)?;
                    killer
                        .wait_packet(seq_charge, timeout, |p| {
                            decode_skill_started_header(&p.body) == Some((kid, SOULSHOT_NG_SKILL_ID))
                        })
                        .map_err(|e| format!("Soulshot NG ({SOULSHOT_NG_ID}) did not emit SkillStarted (0x48, skill={SOULSHOT_NG_SKILL_ID}): {e}"))?;
                    let mob_ss = wait_for_mob(&mut killer, GREMLIN_TEMPLATE_ID, true, &killed_ids, 2500.0, timeout)?;
                    killed_ids.insert(mob_ss.object_id);
                    teleport_and_appear(&mut killer, mob_ss.x, mob_ss.y, mob_ss.z, timeout)?;
                    select_target(&mut killer, mob_ss.object_id, mob_ss.x, mob_ss.y, mob_ss.z, timeout)?;
                    let seq_ss = killer.next_seq();
                    killer.attack(mob_ss.object_id, mob_ss.x, mob_ss.y, mob_ss.z, false)?;
                    let ss_pkt = killer.wait_packet(seq_ss, timeout, |p| {
                        decode_attack_header(&p.body).is_some_and(|(s, d, _, _)| s == kid && d == mob_ss.object_id)
                    })?;
                    let (_, _, dmg, flags) = decode_attack_header(&ss_pkt.body)
                        .ok_or_else(|| "failed decoding soulshot Attack (0x05)".to_string())?;
                    killer
                        .wait_packet(seq_ss, Duration::from_secs(12), |p| {
                            p.opcode == Some(0x06)
                                && p.body.len() >= 5
                                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == mob_ss.object_id
                        })
                        .map_err(|e| format!("finish ss Gremlin {} (attempt {attempt}): {e}", mob_ss.object_id))?;
                    killer.pump(Duration::from_millis(120));
                    if (flags & 0x80) != 0 {
                        continue;
                    }
                    if (flags & 0x10) == 0 {
                        return Err(format!(
                            "soulshot ({SOULSHOT_NG_ID}) hit lacked flag 0x10: bare={bare_dmg}(0x{bare_flags:02x}) ss={dmg}(0x{flags:02x})"
                        ));
                    }
                    if (flags & 0x60) == 0 && dmg > 0 {
                        ss_hit = Some((dmg, flags));
                        break;
                    }
                }
                let (ss_dmg, ss_flags) = ss_hit.ok_or_else(|| {
                    "could not observe a clean non-crit/non-miss/non-shield soulshot hit in 5 attempts".to_string()
                })?;
                if ss_dmg <= bare_dmg {
                    return Err(format!(
                        "soulshot ({SOULSHOT_NG_ID}) did not increase damage over bare hit: bare_dmg={bare_dmg}(0x{bare_flags:02x}) ss_dmg={ss_dmg}(0x{ss_flags:02x})"
                    ));
                }

                // Part 2: Live target-modifier check against Stone Giant (378, lv 13) carrying
                // 4274:1 bluntWpnVuln=1.1x + 4273:2 daggerWpnVuln=0.7x => expected ratio ~1.57x.
                let lvl13_seq = killer.next_seq();
                killer.bypass("admin-set-level 13")?;
                killer
                    .wait_packet(lvl13_seq, timeout, |p| p.opcode == Some(0x58))
                    .map_err(|e| format!("admin-set-level 13 wait 0x58: {e}"))?;
                admin_shop_buy(&mut killer, "weapon-none", NG_DAGGER_SWORD_BREAKER_ID, 1, timeout)?;
                admin_shop_buy(&mut killer, "weapon-none", NG_BLUNT_IRON_HAMMER_ID, 1, timeout)?;
                let dagger_obj_id = query_item_obj_id_ro(&db_path, CHAR_KILLER, NG_DAGGER_SWORD_BREAKER_ID)?;
                let blunt_obj_id = query_item_obj_id_ro(&db_path, CHAR_KILLER, NG_BLUNT_IRON_HAMMER_ID)?;

                let seq_dag = killer.next_seq();
                killer.use_item(dagger_obj_id)?;
                killer.wait_packet(seq_dag, timeout, |p| p.opcode == Some(0x1b))?;
                let ui_dag = killer
                    .packets_from(seq_dag)
                    .filter(|p| p.opcode == Some(0x04))
                    .last()
                    .ok_or_else(|| "missing UserInfo (0x04) after equipping dagger 219".to_string())?;
                let dagger_patk = decode_user_info(&ui_dag.body)
                    .map_err(|e| format!("decode dagger UserInfo: {e:?}"))?
                    .p_atk;
                if dagger_patk <= 0 {
                    return Err(format!("invalid dagger pAtk={dagger_patk}"));
                }
                let dagger_hits = collect_clean_melee_hits_on_mob(
                    &mut killer,
                    kid,
                    STONE_GIANT_ID,
                    STONE_GIANT_SPOT,
                    &mut killed_ids,
                    3,
                    timeout,
                )?;

                let seq_bl = killer.next_seq();
                killer.use_item(blunt_obj_id)?;
                killer.wait_packet(seq_bl, timeout, |p| p.opcode == Some(0x1b))?;
                let ui_bl = killer
                    .packets_from(seq_bl)
                    .filter(|p| p.opcode == Some(0x04))
                    .last()
                    .ok_or_else(|| "missing UserInfo (0x04) after equipping blunt 87".to_string())?;
                let blunt_patk = decode_user_info(&ui_bl.body)
                    .map_err(|e| format!("decode blunt UserInfo: {e:?}"))?
                    .p_atk;
                if blunt_patk <= 0 {
                    return Err(format!("invalid blunt pAtk={blunt_patk}"));
                }
                let blunt_hits = collect_clean_melee_hits_on_mob(
                    &mut killer,
                    kid,
                    STONE_GIANT_ID,
                    STONE_GIANT_SPOT,
                    &mut killed_ids,
                    3,
                    timeout,
                )?;
                let avg_dag = dagger_hits.iter().copied().map(f64::from).sum::<f64>() / dagger_hits.len() as f64;
                let avg_bl = blunt_hits.iter().copied().map(f64::from).sum::<f64>() / blunt_hits.len() as f64;
                let dag_norm = avg_dag / f64::from(dagger_patk);
                let bl_norm = avg_bl / f64::from(blunt_patk);
                let ratio = bl_norm / dag_norm;
                if ratio < 1.20 {
                    return Err(format!(
                        "Stone Giant ({STONE_GIANT_ID}) Blunt/Dagger normalized damage ratio={ratio:.2}x < 1.20x (expected ~1.57x from 4274:1/4273:2): dagger={dagger_hits:?}@{dagger_patk} blunt={blunt_hits:?}@{blunt_patk}"
                    ));
                }
                Ok(format!(
                    "target_modifier core_vecs={exec_n}; Soulshot bare={bare_dmg}(0x{bare_flags:02x}) < ss={ss_dmg}(0x{ss_flags:02x}); Stone Giant ({STONE_GIANT_ID}) Blunt/Dagger norm_ratio={ratio:.2}x (dagger={dagger_hits:?}@{dagger_patk}, blunt={blunt_hits:?}@{blunt_patk})"
                ))
            })();
            match dmg_res {
                Ok(msg) => ctx.pass_with_rule(
                    "combat_ai_pets::damage_target_modifiers",
                    GROUP_COMBAT,
                    "damage.target_modifiers",
                    msg,
                ),
                Err(err) => ctx.fail(
                    "combat_ai_pets::damage_target_modifiers",
                    GROUP_COMBAT,
                    Some("TON14/L2Solo#293"),
                    Some("damage.target_modifiers"),
                    "Live damage modifier / soulshot check failed",
                    Some(err),
                ),
            }

            }

            // 4g. paired_accessory_slot_swap (TON14/L2Solo#36): 3 rings (116, 875, 876) + 3 earrings (112, 113, 114).
            if want_swap {
            let swap_res: Result<String, String> = (|| {
                admin_ok.as_ref().map_err(Clone::clone)?;
                let mut test_pair = |ids: [i32; 3], label: &str| -> Result<String, String> {
                    let mut obj_ids = Vec::with_capacity(3);
                    for aid in ids {
                        admin_shop_buy(&mut killer, "armor-none", aid, 1, timeout)?;
                        obj_ids.push(query_item_obj_id_ro(&db_path, CHAR_KILLER, aid)?);
                    }
                    for (idx, &oid) in obj_ids.iter().enumerate() {
                        let seq_eq = killer.next_seq();
                        killer.use_item(oid)?;
                        killer.wait_packet(seq_eq, timeout, |p| p.opcode == Some(0x1b))?;
                        let eq_now: Vec<i32> = latest_equipped_ids(&killer)?
                            .into_iter()
                            .filter(|id| ids.contains(id))
                            .collect();
                        if idx == 0 && eq_now != vec![ids[0]] {
                            return Err(format!("after {label} 1 equip expected [{}], got {eq_now:?}", ids[0]));
                        }
                        let mut want_2 = vec![ids[0], ids[1]];
                        want_2.sort_unstable();
                        if idx == 1 && eq_now != want_2 {
                            return Err(format!("after {label} 2 equip expected {want_2:?}, got {eq_now:?}"));
                        }
                        if idx == 2 {
                            if eq_now.len() != 2 || !eq_now.contains(&ids[2]) {
                                return Err(format!("after {label} 3 equip expected 2 {label}s incl. {}, got {eq_now:?}", ids[2]));
                            }
                            let replaced = if eq_now.contains(&ids[0]) { ids[1] } else { ids[0] };
                            let stayed = if replaced == ids[0] { ids[1] } else { ids[0] };
                            let rep_oid = if replaced == ids[0] { obj_ids[0] } else { obj_ids[1] };
                            let seq_re = killer.next_seq();
                            killer.use_item(rep_oid)?;
                            killer.wait_packet(seq_re, timeout, |p| p.opcode == Some(0x1b))?;
                            let eq_after: Vec<i32> = latest_equipped_ids(&killer)?
                                .into_iter()
                                .filter(|id| ids.contains(id))
                                .collect();
                            if eq_after.len() != 2 || !eq_after.contains(&replaced) || !eq_after.contains(&ids[2]) {
                                return Err(format!(
                                    "paired {label} swap stuck on same slot: after_3={eq_now:?}, re_equip_{replaced} expected [{replaced}, {}] (displacing {stayed}), got {eq_after:?}",
                                    ids[2]
                                ));
                            }
                            return Ok(format!("{label}: {eq_now:?}->{eq_after:?}"));
                        }
                    }
                    Err(format!("unreachable {label} swap state"))
                };
                let ring_msg = test_pair(RING_IDS, "ring")?;
                let ear_msg = test_pair(EARRING_IDS, "earring")?;
                Ok(format!("paired accessory slot swap alternated cleanly ({ring_msg}; {ear_msg})"))
            })();
            match swap_res {
                Ok(msg) => ctx.pass("combat_ai_pets::paired_accessory_slot_swap", GROUP_COMBAT, msg),
                Err(err) => ctx.fail(
                    "combat_ai_pets::paired_accessory_slot_swap",
                    GROUP_COMBAT,
                    Some("TON14/L2Solo#36"),
                    None,
                    "Paired ring/earring slot swap check failed",
                    Some(err),
                ),
            }

            }

            // 4h. Live multi-door catalog & state/LOS transitions (`d4.doors_catalog_audit`)
            // + live geodata terrain movement, virtual obstacle, double-gate movement, and ranged skill/attack LOS (`geodata.los`).
            if want_doors || want_geo {
            let (doors_res, geo_res): (Result<String, String>, Result<String, String>) = (|| {
                let (ch_n, goe_doors_n, world_doors_n, castle_doors_n) = match &doors_catalog_res {
                    Ok(counts) => *counts,
                    Err(err) => return (Err(err.clone()), Err(format!("door catalog audit failed: {err}"))),
                };
                let goe_vecs = match audit_goe_barrier_vectors(&vectors_dir, &config.data_dir) {
                    Ok(n) => n,
                    Err(err) => return (Err(format!("GoE barrier vector check failed: {err}")), Err(err)),
                };
                let geo_dir = env
                    .iter()
                    .find(|(k, _)| k.as_str() == "L2NODE_GEODATA_DIR")
                    .map(|(_, v)| std::path::PathBuf::from(v));
                let Some(geo_path) = geo_dir.as_deref().filter(|p| p.is_dir() && dir_has_geodata_file(p)) else {
                    let e = "L2NODE_GEODATA_DIR missing or contains no .l2j files".to_string();
                    return (Err(e.clone()), Err(e));
                };
                let gludio_file = match validate_l2j_region_file(geo_path, GLUDIO_CASTLE_DOOR_SPOT.0, GLUDIO_CASTLE_DOOR_SPOT.1) {
                    Ok(f) => f,
                    Err(e) => return (Err(e.clone()), Err(e)),
                };
                let ti_file = match validate_l2j_region_file(geo_path, -84_600, 244_300) {
                    Ok(f) => f,
                    Err(e) => return (Err(e.clone()), Err(e)),
                };
                let Some(kid) = killer_id else {
                    let e = "missing killer actor_id".to_string();
                    return (Err(e.clone()), Err(e));
                };
                // target client logged in fresh since ACCOUNT_IDLE already logged out after bystander control.

                // Terrain movement checks with paired local open-ground positive controls and explicit
                // rejection/clamp assertions (ActionFailed 0x25, StopMove 0x47, or clamped MoveToLocation 0x01).
                let terrain_res: Result<(), String> = (|| {
                    let seq_plaza = teleport_and_appear(&mut killer, -84_600, 244_300, -3_728, timeout)?;
                    killer.walk(-84_520, 244_300, -3_728, -84_600, 244_300, -3_728)?;
                    killer
                        .wait_packet(seq_plaza, Duration::from_secs(3), |p| {
                            decode_move_to_location_dest(&p.body)
                                .is_some_and(|(oid, to_x, _, _)| oid == kid && to_x > -84_600)
                        })
                        .map_err(|e| format!("TI open-plaza walk positive control failed: {e}"))?;

                    let seq_ob_pos = teleport_and_appear(&mut killer, -84_260, 243_300, -3_728, timeout)?;
                    killer.walk(-84_260, 243_380, -3_728, -84_260, 243_300, -3_728)?;
                    killer
                        .wait_packet(seq_ob_pos, Duration::from_secs(3), |p| {
                            decode_move_to_location_dest(&p.body)
                                .is_some_and(|(oid, _, to_y, _)| oid == kid && to_y > 243_300)
                        })
                        .map_err(|e| format!("TI obelisk local open-ground positive control failed: {e}"))?;
                    let _ = assert_walk_blocked_min_y(
                        &mut killer,
                        kid,
                        (-84_260, 243_300, -3_728),
                        (-84_260, 242_980, -3_728),
                        243_187,
                        "TI Center Obelisk virtual obstacle",
                        timeout,
                    )?;

                    let seq_wall_pos = teleport_and_appear(&mut killer, -18_416, 113_020, -2_768, timeout)?;
                    killer.walk(-18_416, 112_976, -2_768, -18_416, 113_020, -2_768)?;
                    killer
                        .wait_packet(seq_wall_pos, Duration::from_secs(3), |p| {
                            decode_move_to_location_dest(&p.body)
                                .is_some_and(|(oid, _, to_y, _)| oid == kid && to_y < 113_020)
                        })
                        .map_err(|e| format!("Gludio wall local open-ground positive control failed: {e}"))?;
                    let _ = assert_walk_blocked_min_x(
                        &mut killer,
                        kid,
                        (-18_416, 113_020, -2_768),
                        (-18_496, 113_020, -2_768),
                        -18_481,
                        "Gludio 19_21 stone wall west of outer gate (-18496,113020)",
                        timeout,
                    )?;
                    Ok(())
                })();
                if let Err(e) = terrain_res {
                    return (Err(format!("skipped/blocked by terrain failure: {e}")), Err(e));
                }

                // Multi-door & ranged skill LOS checks using dedicated Human Mystic `headless_geo` (class 10)
                // and idle target `HeadlessChar2` (bumped to Lv40 so Wind Strike never kills it).
                if let Err(e) = ensure_char_with_class(game_port, ACCOUNT_GEO, CHAR_GEO, 0, 10, timeout) {
                    return (Err(e.clone()), Err(e));
                }
                let (mut mage, _m_ui) = match login_and_read(game_port, ACCOUNT_GEO, true, 300, timeout) {
                    Ok(v) => v,
                    Err(e) => return (Err(e.clone()), Err(e)),
                };
                let (mut target_cli, _t_ui) = match login_and_read(game_port, ACCOUNT_IDLE, true, 250, timeout) {
                    Ok(v) => v,
                    Err(e) => {
                        mage.logout_graceful(Duration::from_secs(2));
                        return (Err(e.clone()), Err(e));
                    }
                };
                let (Some(mid), Some(tid)) = (mage.actor_id(), target_cli.actor_id()) else {
                    mage.logout_graceful(Duration::from_secs(2));
                    target_cli.logout_graceful(Duration::from_secs(2));
                    let e = "missing mage or target actor_id".to_string();
                    return (Err(e.clone()), Err(e));
                };
                let live_res: Result<(String, String), String> = (|| {
                    admin_set_level_wait(&mut mage, 20, timeout)?;
                    admin_set_level_wait(&mut target_cli, 40, timeout)?;

                    // 1) Multi-zone DoorInfo(0x4c) + DoorStatusUpdate(0x4d) catalog-vs-live open state check (Colosseum=open, Cruma=closed, Gludio=closed x2).
                    let seq_col = teleport_and_appear(&mut mage, COLOSSEUM_DOOR_SPOT.0, COLOSSEUM_DOOR_SPOT.1, COLOSSEUM_DOOR_SPOT.2, timeout)?;
                    let col_di = wait_door_info(&mut mage, seq_col, COLOSSEUM_DOOR_ID, timeout)?;
                    let col_ds = wait_door_status(&mut mage, seq_col, COLOSSEUM_DOOR_ID, true, timeout)?;
                    if col_ds.object_id != col_di.object_id {
                        return Err(format!("Colosseum door {COLOSSEUM_DOOR_ID} oid mismatch: di={} ds={}", col_di.object_id, col_ds.object_id));
                    }
                    let seq_cru = teleport_and_appear(&mut mage, CRUMA_DOOR_SPOT.0, CRUMA_DOOR_SPOT.1, CRUMA_DOOR_SPOT.2, timeout)?;
                    let cru_di = wait_door_info(&mut mage, seq_cru, CRUMA_DOOR_ID, timeout)?;
                    let cru_ds = wait_door_status(&mut mage, seq_cru, CRUMA_DOOR_ID, false, timeout)?;
                    if cru_ds.object_id != cru_di.object_id {
                        return Err(format!("Cruma door {CRUMA_DOOR_ID} oid mismatch: di={} ds={}", cru_di.object_id, cru_ds.object_id));
                    }
                    let seq_gl = teleport_and_appear(&mut mage, GLUDIO_CASTLE_DOOR_SPOT.0, GLUDIO_CASTLE_DOOR_SPOT.1, GLUDIO_CASTLE_DOOR_SPOT.2, timeout)?;
                    let g1_di = wait_door_info(&mut mage, seq_gl, GLUDIO_CASTLE_DOOR_ID, timeout)?;
                    let g2_di = wait_door_info(&mut mage, seq_gl, GLUDIO_CASTLE_DOOR_2_ID, timeout)?;
                    let g1_ds = wait_door_status(&mut mage, seq_gl, GLUDIO_CASTLE_DOOR_ID, false, timeout)?;
                    let g2_ds = wait_door_status(&mut mage, seq_gl, GLUDIO_CASTLE_DOOR_2_ID, false, timeout)?;
                    if g1_ds.object_id != g1_di.object_id || g2_ds.object_id != g2_di.object_id {
                        return Err(format!(
                            "Gludio outer gate oid mismatch: g1=({},{}) g2=({},{})",
                            g1_di.object_id, g1_ds.object_id, g2_di.object_id, g2_ds.object_id
                        ));
                    }

                    // 2) Non-owner negative control on Gludio Chamberlain (12252).
                    let _ = talk_to_npc_at(&mut mage, GLUDIO_CHAMBERLAIN_ID, GLUDIO_CHAMBERLAIN_SPOT, timeout)?;
                    let seq_deny = mage.next_seq();
                    mage.bypass(&format!("castle-chamberlain door open {GLUDIO_CASTLE_DOOR_ID}"))?;
                    mage.pump(Duration::from_millis(500));
                    if mage.packets_from(seq_deny).any(|p| p.opcode == Some(0x4d)) {
                        return Err("non-owner Chamberlain door open emitted DoorStatusUpdate(0x4d)".to_string());
                    }

                    // 3) Closed-door movement blocking on BOTH outer leaves + open-ground south positive controls.
                    for (did, x) in [(GLUDIO_CASTLE_DOOR_ID, GLUDIO_CASTLE_DOOR_SPOT.0), (GLUDIO_CASTLE_DOOR_2_ID, GLUDIO_CASTLE_DOOR_2_X)] {
                        let start_pos = (x, 112_980, GLUDIO_CASTLE_DOOR_SPOT.2);
                        let open_pos = (x, 113_020, GLUDIO_CASTLE_DOOR_SPOT.2);
                        let target_pos = (x, 113_180, GLUDIO_CASTLE_DOOR_SPOT.2);
                        let seq_pos = teleport_and_appear(&mut mage, start_pos.0, start_pos.1, start_pos.2, timeout)?;
                        mage.walk(open_pos.0, open_pos.1, open_pos.2, start_pos.0, start_pos.1, start_pos.2)?;
                        mage.wait_packet(seq_pos, Duration::from_secs(3), |p| {
                            decode_move_to_location_dest(&p.body)
                                .is_some_and(|(oid, _, to_y, _)| oid == mid && to_y > start_pos.1)
                        })
                        .map_err(|e| format!("open-ground walk south of door {did} failed: {e}"))?;
                        let _ = assert_walk_blocked_y(&mut mage, mid, start_pos, target_pos, GLUDIO_CASTLE_DOOR_MAX_Y, &format!("closed door {did}"), timeout)?;
                    }

                    // 4) Closed-door ranged skill (Wind Strike 1177) & attack LOS blocking.
                    let south = (GLUDIO_CASTLE_DOOR_SPOT.0, 112_980, -2_761);
                    let north = (GLUDIO_CASTLE_DOOR_SPOT.0, 113_150, -2_761);
                    teleport_and_appear(&mut target_cli, north.0, north.1, north.2, timeout)?;
                    teleport_and_appear(&mut mage, south.0, south.1, south.2, timeout)?;
                    select_target(&mut mage, tid, north.0, north.1, north.2, timeout)?;
                    let seq_sk_blk = mage.next_seq();
                    mage.skill_use(WIND_STRIKE_SKILL_ID, true, false)?;
                    mage.wait_packet(seq_sk_blk, Duration::from_secs(3), |p| p.opcode == Some(0x25))
                        .map_err(|e| format!("closed-gate Wind Strike missing ActionFailed(0x25): {e}"))?;
                    mage.pump(Duration::from_millis(250));
                    if !has_sysmsg(&mage, seq_sk_blk, SYSMSG_CANT_SEE_TARGET) {
                        return Err("closed-gate Wind Strike did not emit SYSMSG_CANT_SEE_TARGET (181)".to_string());
                    }
                    if mage.packets_from(seq_sk_blk).any(|p| p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.actor_id == mid)) {
                        return Err("closed-gate Wind Strike emitted MagicSkillUse(0x48)".to_string());
                    }
                    // Melee attack LOS check directly across the closed gate plane (32u apart, within melee range)
                    // so we validate the closed-gate LOS denial rather than relying on A* node-budget exhaustion
                    // when a valid rampart-stairs + one-way parapet-drop detour exists in rebuilt geodata.
                    let atk_south = (GLUDIO_CASTLE_DOOR_SPOT.0, 113_048, -2_761);
                    let atk_north = (GLUDIO_CASTLE_DOOR_SPOT.0, 113_080, -2_761);
                    teleport_and_appear(&mut target_cli, atk_north.0, atk_north.1, atk_north.2, timeout)?;
                    teleport_and_appear(&mut mage, atk_south.0, atk_south.1, atk_south.2, timeout)?;
                    select_target(&mut mage, tid, atk_north.0, atk_north.1, atk_north.2, timeout)?;
                    let seq_atk_blk = mage.next_seq();
                    mage.attack(tid, atk_north.0, atk_north.1, atk_north.2, true)?;
                    mage.wait_packet(seq_atk_blk, Duration::from_secs(3), |p| p.opcode == Some(0x25))
                        .map_err(|e| format!("closed-gate attack missing ActionFailed(0x25): {e}"))?;
                    mage.pump(Duration::from_millis(250));
                    if !has_sysmsg(&mage, seq_atk_blk, SYSMSG_CANT_SEE_TARGET) {
                        return Err("closed-gate attack did not emit SYSMSG_CANT_SEE_TARGET (181)".to_string());
                    }
                    if mage.packets_from(seq_atk_blk).any(|p| decode_attack_header(&p.body).is_some_and(|(s, _, _, _)| s == mid)) {
                        return Err("closed-gate attack emitted Attack(0x05)".to_string());
                    }
                    teleport_and_appear(&mut target_cli, north.0, north.1, north.2, timeout)?;

                    // 5) Legitimately create clan at Grand Master Bitz (7026), assign Gludio owner via .admin,
                    // then open BOTH outer gates via Chamberlain (12252) and prove DoorStatusUpdate(0x4d), walk, & LOS clear.
                    let _ = talk_to_npc_at(&mut mage, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout)?;
                    let seq_cc = mage.next_seq();
                    mage.bypass("clan create GeoDoorClan")?;
                    mage.wait_packet(seq_cc, timeout, |p| p.opcode == Some(0x0f))?;
                    open_admin_panel(&mut mage, timeout)?;
                    let seq_own = mage.next_seq();
                    mage.bypass("admin-castle-owner 1 15")?;
                    mage.wait_packet(seq_own, timeout, |p| p.opcode == Some(0x0f))?;

                    let _ = talk_to_npc_at(&mut mage, GLUDIO_CHAMBERLAIN_ID, GLUDIO_CHAMBERLAIN_SPOT, timeout)?;
                    let seq_open = mage.next_seq();
                    mage.bypass(&format!("castle-chamberlain door open {GLUDIO_CASTLE_DOOR_ID}"))?;
                    let ds1_open = wait_door_status(&mut mage, seq_open, GLUDIO_CASTLE_DOOR_ID, true, timeout)?;
                    let seq_open2 = mage.next_seq();
                    mage.bypass(&format!("castle-chamberlain door open {GLUDIO_CASTLE_DOOR_2_ID}"))?;
                    let ds2_open = wait_door_status(&mut mage, seq_open2, GLUDIO_CASTLE_DOOR_2_ID, true, timeout)?;
                    let _ = (ds1_open, ds2_open);

                    // Open-gate positive controls: walk past y=113071 AND cast Wind Strike (1177) through open gate.
                    let seq_owalk = teleport_and_appear(&mut mage, south.0, south.1, south.2, timeout)?;
                    mage.walk(south.0, 113_180, south.2, south.0, south.1, south.2)?;
                    mage.wait_packet(seq_owalk, Duration::from_secs(3), |p| {
                        decode_move_to_location_dest(&p.body)
                            .is_some_and(|(oid, _, to_y, _)| oid == mid && to_y > GLUDIO_CASTLE_DOOR_MAX_Y)
                    })
                    .map_err(|e| format!("open Gludio gate {GLUDIO_CASTLE_DOOR_ID} blocked MoveToLocation past y={GLUDIO_CASTLE_DOOR_MAX_Y}: {e}"))?;

                    teleport_and_appear(&mut mage, south.0, south.1, south.2, timeout)?;
                    select_target(&mut mage, tid, north.0, north.1, north.2, timeout)?;
                    let seq_oskill = mage.next_seq();
                    mage.skill_use(WIND_STRIKE_SKILL_ID, true, false)?;
                    let oskill_pkt = mage
                        .wait_packet(seq_oskill, Duration::from_secs(3), |p| {
                            p.opcode == Some(0x48)
                                && decode_magic_skill_use(&p.body).is_ok_and(|m| {
                                    m.actor_id == mid && m.target_id == tid && m.skill_id == WIND_STRIKE_SKILL_ID
                                })
                        })
                        .map_err(|e| format!("open Gludio gate {GLUDIO_CASTLE_DOOR_ID} blocked Wind Strike(1177): {e}"))?;
                    let oskill = decode_magic_skill_use(&oskill_pkt.body)
                        .map_err(|e| format!("decode open-gate 0x48: {e:?}"))?;
                    let oskill_at = Instant::now();
                    let oskill_ready_after = Duration::from_millis(
                        u64::try_from(oskill.hit_time_ms.max(0))
                            .unwrap_or(4_000)
                            .saturating_add(u64::try_from(oskill.reuse_ms.max(0)).unwrap_or(6_000))
                            .saturating_add(500),
                    );

                    // 6) Re-close BOTH gates via Chamberlain (12252) and prove walk & LOS block again.
                    let _ = talk_to_npc_at(&mut mage, GLUDIO_CHAMBERLAIN_ID, GLUDIO_CHAMBERLAIN_SPOT, timeout)?;
                    let seq_close = mage.next_seq();
                    mage.bypass(&format!("castle-chamberlain door close {GLUDIO_CASTLE_DOOR_ID}"))?;
                    let _ = wait_door_status(&mut mage, seq_close, GLUDIO_CASTLE_DOOR_ID, false, timeout)?;
                    let seq_close2 = mage.next_seq();
                    mage.bypass(&format!("castle-chamberlain door close {GLUDIO_CASTLE_DOOR_2_ID}"))?;
                    let _ = wait_door_status(&mut mage, seq_close2, GLUDIO_CASTLE_DOOR_2_ID, false, timeout)?;

                    let (stopped, clamped, failed) = assert_walk_blocked_y(
                        &mut mage,
                        mid,
                        south,
                        (south.0, 113_180, south.2),
                        GLUDIO_CASTLE_DOOR_MAX_Y,
                        "re-closed Gludio outer gate 19210001",
                        timeout,
                    )?;
                    let _ = assert_walk_blocked_y(
                        &mut mage,
                        mid,
                        (GLUDIO_CASTLE_DOOR_2_X, 112_980, -2_761),
                        (GLUDIO_CASTLE_DOOR_2_X, 113_180, -2_761),
                        GLUDIO_CASTLE_DOOR_MAX_Y,
                        "re-closed Gludio outer gate 19210002",
                        timeout,
                    )?;
                    teleport_and_appear(&mut mage, south.0, south.1, south.2, timeout)?;
                    // Wait out Wind Strike cast + reuse from Step 5 so 0x25 proves LOS denial, not cooldown.
                    if let Some(rem) = oskill_ready_after.checked_sub(oskill_at.elapsed()) {
                        mage.pump(rem);
                    }
                    select_target(&mut mage, tid, north.0, north.1, north.2, timeout)?;
                    let seq_rblk = mage.next_seq();
                    mage.skill_use(WIND_STRIKE_SKILL_ID, true, false)?;
                    mage.wait_packet(seq_rblk, Duration::from_secs(3), |p| p.opcode == Some(0x25))?;
                    mage.pump(Duration::from_millis(250));
                    if !has_sysmsg(&mage, seq_rblk, SYSMSG_CANT_SEE_TARGET) {
                        let ops: Vec<String> = mage.packets_from(seq_rblk).filter_map(|p| p.opcode.map(|o| format!("{o:02x}"))).collect();
                        let msgs: Vec<i32> = mage.packets_from(seq_rblk).filter(|p| p.opcode == Some(0x64)).filter_map(|p| decode_system_message(&p.body).ok().map(|m| m.message_id)).collect();
                        return Err(format!("re-closed gate Wind Strike missing SYSMSG_CANT_SEE_TARGET (181) (ops={ops:?}, sysmsgs={msgs:?})"));
                    }
                    if mage.packets_from(seq_rblk).any(|p| p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.actor_id == mid)) {
                        return Err("re-closed gate Wind Strike emitted MagicSkillUse(0x48)".to_string());
                    }

                    let doors_msg = format!(
                        "catalogs(ch={ch_n}, goe={goe_doors_n}, world={world_doors_n}, castle={castle_doors_n}); live 0x4c(colosseum=open, cruma=closed, gludio=closed x2); non-owner denied; owner 0x4d open->close verified on {GLUDIO_CASTLE_DOOR_ID}&{GLUDIO_CASTLE_DOOR_2_ID} with walk+LOS transitions"
                    );
                    let geo_msg = format!(
                        "regions=({gludio_file},{ti_file}) valid; terrain(TI_plaza=ok, TI_obelisk=blocked, gludio_wall_-18496=blocked); closed 19210001&19210002 blocked walk(stopped={stopped},clamped={clamped},fail={failed})+skill/atk(181); open cleared walk+1177; re-closed blocked; goe_core_vecs={goe_vecs}"
                    );
                    Ok((doors_msg, geo_msg))
                })();
                let _ = mage.logout_and_close_ack(timeout);
                let _ = target_cli.logout_and_close_ack(timeout);
                match live_res {
                    Ok((dm, gm)) => (Ok(dm), Ok(gm)),
                    Err(e) => (Err(e.clone()), Err(e)),
                }
            })();
            if want_doors {
            match doors_res {
                Ok(msg) => ctx.pass("combat_ai_pets::doors_catalog_audit", GROUP_AI_GEO, msg),
                Err(err) => ctx.fail(
                    "combat_ai_pets::doors_catalog_audit",
                    GROUP_AI_GEO,
                    None,
                    None,
                    "Doors catalog audit or live multi-door state/LOS transition check failed",
                    Some(err),
                ),
            }
            }
            if want_geo {
            match geo_res {
                Ok(msg) => ctx.pass_with_rule(
                    "combat_ai_pets::geodata_los_and_doors",
                    GROUP_AI_GEO,
                    "geodata.los",
                    msg,
                ),
                Err(err) => ctx.fail(
                    "combat_ai_pets::geodata_los_and_doors",
                    GROUP_AI_GEO,
                    None,
                    Some("geodata.los"),
                    "Live geodata terrain/door movement or ranged LOS barrier check failed",
                    Some(err),
                ),
            }
            }

            }

            // 4i. npc.strong_type_max_hp_mul (catalog cross-check + 3 live spawned strong-type mobs across 0.5x, 2x, 9x)
            if want_strong {
            let strong_res: Result<String, String> = (|| {
                let vec_n = audit_strong_type_hp_vectors(config)?;
                let mut verified = Vec::with_capacity(STRONG_MOB_CASES.len());
                for (mob_id, mul_label, spot, expected_max_hp) in STRONG_MOB_CASES {
                    teleport_and_appear(&mut killer, spot.0, spot.1, spot.2, timeout)?;
                    let mob = wait_for_mob(&mut killer, mob_id, false, &killed_ids, 2500.0, timeout)
                        .map_err(|e| format!("strong-type mob {mob_id} ({mul_label}) not seen at {spot:?}: {e}"))?;
                    teleport_and_appear(&mut killer, mob.x, mob.y, mob.z, timeout)?;
                    let seq_sel = killer.next_seq();
                    // Action/select_target emits StatusUpdate (0x0e) containing ATTR_MAX_HP without engaging high-level mobs.
                    select_target(&mut killer, mob.object_id, mob.x, mob.y, mob.z, timeout)?;
                    let su_pkt = killer.wait_packet(seq_sel, timeout, |p| {
                        p.opcode == Some(0x0e)
                            && decode_status_update(&p.body).is_ok_and(|su| {
                                su.object_id == mob.object_id && su.attrs.iter().any(|&(k, _)| k == ATTR_MAX_HP)
                            })
                    })?;
                    let su = decode_status_update(&su_pkt.body)
                        .map_err(|e| format!("decode StatusUpdate (0x0e) for mob {mob_id}: {e:?}"))?;
                    let live_max_hp = su
                        .attrs
                        .into_iter()
                        .find(|&(k, _)| k == ATTR_MAX_HP)
                        .map(|(_, v)| v);
                    if live_max_hp != Some(expected_max_hp) {
                        return Err(format!(
                            "strong-type mob {mob_id} ({mul_label}) live maxHp={live_max_hp:?} != expected {expected_max_hp} (catalog_entries={vec_n})"
                        ));
                    }
                    verified.push(format!("{mob_id}({mul_label})={expected_max_hp}"));
                }
                Ok(format!(
                    "strong-type catalog_entries={vec_n}; live {}",
                    verified.join(", ")
                ))
            })();
            match strong_res {
                Ok(msg) => ctx.pass_with_rule(
                    "combat_ai_pets::strong_type_hp_mul_audit",
                    GROUP_AI_GEO,
                    "npc.strong_type_max_hp_mul",
                    msg,
                ),
                Err(err) => ctx.fail(
                    "combat_ai_pets::strong_type_hp_mul_audit",
                    GROUP_AI_GEO,
                    None,
                    Some("npc.strong_type_max_hp_mul"),
                    "Strong-type maxHp vector or live mob audit failed",
                    Some(err),
                ),
            }

            }

            // 4e. death.npc_kill_item_drop (19 l2-c4-rules-core vectors + live NPC kills level-5 non-karma player
            // with playerRateDrop=100; asserts BOTH SpawnItem 0x0b AND read-only DB non-adena item count decrease)
            if want_drop {
            let drop_res: Result<String, String> = (|| {
                let exec_n = audit_npc_death_drop_vectors(&vectors_dir)?;
                admin_ok.as_ref().map_err(Clone::clone)?;
                let kid = killer_id.ok_or_else(|| "missing killer actor_id".to_string())?;
                let lvl_seq = killer.next_seq();
                killer.bypass("admin-set-level 5")?;
                killer
                    .wait_packet(lvl_seq, timeout, |p| p.opcode == Some(0x58))
                    .map_err(|e| format!("admin-set-level 5 wait 0x58: {e}"))?;
                let eligible_before = count_non_adena_items_ro(&db_path, CHAR_KILLER)?;
                if eligible_before <= 0 {
                    return Err(format!("killer '{CHAR_KILLER}' has no non-adena items before NPC-kill drop check"));
                }
                teleport_and_appear(&mut killer, HOSTILE_MOB_SPOT.0, HOSTILE_MOB_SPOT.1, HOSTILE_MOB_SPOT.2, timeout)
                    .map_err(|e| format!("teleport to mob {HOSTILE_MOB_ID}: {e}"))?;
                let h_mob = wait_for_mob(&mut killer, HOSTILE_MOB_ID, true, &killed_ids, 2500.0, timeout)?;
                let seq_die = killer.next_seq();
                // Teleport directly onto hostile mob 12 (distance 0 < aggro range 500) without attacking,
                // so the equipped NG Iron Hammer never kills the mob before the player dies.
                teleport_and_appear(&mut killer, h_mob.x, h_mob.y, h_mob.z, timeout)
                    .map_err(|e| format!("teleport to h_mob {}: {e}", h_mob.object_id))?;
                // Wait for hostile NPC (12) to actually kill our level-5 non-karma player (Die 0x06 on kid).
                killer
                    .wait_packet(seq_die, Duration::from_secs(30), |p| {
                        p.opcode == Some(0x06)
                            && p.body.len() >= 5
                            && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == kid
                    })
                    .map_err(|e| format!("hostile mob {HOSTILE_MOB_ID} (obj={}) did not kill level-5 player {kid}: {e}", h_mob.object_id))?;
                killer.pump(Duration::from_millis(250));
                // Server ground item drops always emit SpawnItem (0x0b), never 0x0c.
                let dropped = killer.packets_from(seq_die).any(|p| p.opcode == Some(0x0b));
                let eligible_after = count_non_adena_items_ro(&db_path, CHAR_KILLER)?;
                if !dropped || eligible_after >= eligible_before {
                    return Err(format!(
                        "plan_npc_death_drop core_vecs={exec_n} passed; level-5 non-karma player {kid} killed by NPC {HOSTILE_MOB_ID} with playerRateDrop=100, but drop_0x0b={dropped} items={eligible_before}->{eligible_after}"
                    ));
                }
                Ok(format!(
                    "death.npc_kill_item_drop core_vecs={exec_n}; level-5 non-karma player {kid} killed by NPC {HOSTILE_MOB_ID}: drop_0x0b=true items={eligible_before}->{eligible_after}"
                ))
            })();
            match drop_res {
                Ok(msg) => ctx.pass_with_rule(
                    "combat_ai_pets::npc_kill_item_drop",
                    GROUP_COMBAT,
                    "death.npc_kill_item_drop",
                    msg,
                ),
                Err(err) => ctx.fail(
                    "combat_ai_pets::npc_kill_item_drop",
                    GROUP_COMBAT,
                    None,
                    Some("death.npc_kill_item_drop"),
                    "Non-karma NPC-kill item drop runtime check failed",
                    Some(err),
                ),
            }

            }

            if let Err(err) = killer.logout_and_close_ack(timeout) {
                ctx.fail(
                    "combat_ai_pets::killer_logout_ack",
                    GROUP_COMBAT,
                    None,
                    None,
                    "Killer combat oracle client failed LogoutSuccess (0x7e) acknowledgment",
                    Some(err),
                );
            }
        }
        (Err(e), _) | (_, Err(e)) => {
            ctx.fail(
                "combat_ai_pets::login",
                GROUP_COMBAT,
                None,
                None,
                "Failed logging in combat oracle clients",
                Some(e),
            );
        }
    }
    }

    // 4j, 4k & 4f. Pets, Cubics, Servitors, and live active SA procs on fresh Human Mystic (10) -> Warlock (14) lvl 40
    if need_wl {
            let sa_catalog_res = audit_sa_weapon_catalog(config);
            let mut wl_client: Option<C4WireClient> = None;
            let summon_setup: Result<(), String> = (|| {
                ensure_char_with_class(game_port, ACCOUNT_WARLOCK, CHAR_WARLOCK, 0, 10, timeout)?;
                let (wl, _ui) = login_and_read(game_port, ACCOUNT_WARLOCK, true, 250, timeout)?;
                wl_client = Some(wl);
                let wl_ref = wl_client.as_mut().ok_or_else(|| "missing warlock client".to_string())?;
                open_admin_panel(wl_ref, timeout)?;
                let lvl_seq = wl_ref.next_seq();
                wl_ref.bypass("admin-set-level 40")?;
                wl_ref.wait_packet(lvl_seq, timeout, |p| p.opcode == Some(0x58))?;
                let cc1_seq = wl_ref.next_seq();
                wl_ref.bypass("change-class 11 Wizard")?;
                wl_ref.wait_packet(cc1_seq, timeout, |p| p.opcode == Some(0x58))?;
                let cc2_seq = wl_ref.next_seq();
                wl_ref.bypass("change-class 14 Warlock")?;
                wl_ref.wait_packet(cc2_seq, timeout, |p| p.opcode == Some(0x58))?;
                admin_shop_buy(wl_ref, "pet-summons", WOLF_COLLAR_ID, 1, timeout)?;
                admin_shop_buy(wl_ref, "supply-crystals", CRYSTAL_D_ID, 20, timeout)?;
                Ok(())
            })();
            match (summon_setup, wl_client) {
                (Err(err), maybe_wl) => {
                    if let Some(wl) = maybe_wl {
                        let _ = wl.logout_and_close_ack(timeout);
                    }
                    if want_pet {
                        ctx.fail(
                            "combat_ai_pets::pet_cubic_lifecycle",
                            GROUP_PETS,
                            Some("TON14/L2Solo#344"),
                            Some("summon.pet_cubic"),
                            "Failed setting up Warlock fixture for pet/cubic check",
                            Some(err.clone()),
                        );
                    }
                    if want_servitor {
                        ctx.fail(
                            "combat_ai_pets::servitor_lifecycle",
                            GROUP_PETS,
                            Some("TON14/L2Solo#344"),
                            Some("summon.servitor_lifecycle"),
                            "Failed setting up Warlock fixture for servitor check",
                            Some(err.clone()),
                        );
                    }
                    if want_sa {
                        ctx.fail(
                            "combat_ai_pets::sa_weapon_procs",
                            GROUP_COMBAT,
                            Some("TON14/L2Solo#293"),
                            Some("sa.weapon_procs"),
                            "Failed setting up Warlock fixture for live SA oncast check",
                            Some(err),
                        );
                    }
                }
                (Ok(()), None) => {
                    let msg = "Warlock login succeeded without returning client handle".to_string();
                    if want_pet {
                        ctx.fail(
                            "combat_ai_pets::pet_cubic_lifecycle",
                            GROUP_PETS,
                            Some("TON14/L2Solo#344"),
                            Some("summon.pet_cubic"),
                            &msg,
                            None,
                        );
                    }
                    if want_servitor {
                        ctx.fail(
                            "combat_ai_pets::servitor_lifecycle",
                            GROUP_PETS,
                            Some("TON14/L2Solo#344"),
                            Some("summon.servitor_lifecycle"),
                            &msg,
                            None,
                        );
                    }
                    if want_sa {
                        ctx.fail(
                            "combat_ai_pets::sa_weapon_procs",
                            GROUP_COMBAT,
                            Some("TON14/L2Solo#293"),
                            Some("sa.weapon_procs"),
                            &msg,
                            None,
                        );
                    }
                }
                (Ok(()), Some(mut wl)) => {
                    let warlock_id = wl.actor_id();
                    // 4j. summon.pet_cubic:
                    // (a) Wolf summon, invalid-target ActionUse(0x16) negative control, live pet combat
                    //     against passive Young Keltir (545), ActionUse(0x17) stop, and unsummon (0x34);
                    // (b) Warlock Summon Storm Cubic (10 -> 1) in UserInfo.cubics;
                    // (c) Isolated fast-feed sub-harness: hunger <50% WalkAndRun(0x2e, 0) penalty, invalid-food
                    //     rejection, and Wolf Food (2515) recovery restoring WalkAndRun(0x2e, 1);
                    // (d) Fresh Shillien Knight (33): Lv49 2-slot eviction ([5,2]->[2,4]), Lv55 3-slot cap
                    //     ([2,4,5]), out-of-combat negative control (0 procs), and live offensive cubic proc
                    //     (4050/4052/4053/4054/4055) against passive Vanor Silenos Chieftain (686).
                    if want_pet {
                    let pet_cubic_res: Result<String, String> = (|| {
                        const ACTION_PET_ATTACK: i32 = 0x16;
                        const ACTION_PET_STOP: i32 = 0x17;
                        const YOUNG_KELTIR_ID: i32 = 545;
                        const YOUNG_KELTIR_SPOT: (i32, i32, i32) = (-87_140, 251_482, -3_608);
                        const WOLF_FOOD_ID: i32 = 2515;
                        const VANOR_CHIEFTAIN_ID: i32 = 686;
                        const VANOR_SPOT: (i32, i32, i32) = (136_386, 10_908, -4_062);
                        const GIRAN_SPOT: (i32, i32, i32) = (83_400, 147_943, -3_404);
                        const OFFENSIVE_CUBIC_SKILLS: &[i32] = &[4050, 4052, 4053, 4054, 4055];

                        let wid = warlock_id.ok_or_else(|| "missing warlock actor_id".to_string())?;
                        let collar_obj = query_item_obj_id_ro(&db_path, CHAR_WARLOCK, WOLF_COLLAR_ID)?;
                        let seq_pet = wl.next_seq();
                        wl.use_item(collar_obj)?;
                        let pet_pkt = wl.wait_packet(seq_pet, Duration::from_secs(10), |p| {
                            decode_pet_info_header(&p.body).is_some_and(|(t, _, _)| t == SUMMON_TYPE_PET)
                        })?;
                        let (_, pet_obj_id, pet_npc_id) = decode_pet_info_header(&pet_pkt.body)
                            .ok_or_else(|| "failed decoding PetInfo (0xb1)".to_string())?;
                        if pet_npc_id != WOLF_NPC_ID {
                            let seq_uns_bad = wl.next_seq();
                            let _ = send_action_use(&mut wl, ACTION_SUMMON_UNSUMMON);
                            let _ = wl.wait_packet(seq_uns_bad, Duration::from_secs(3), |p| {
                                decode_delete_object_id(&p.body) == Some(pet_obj_id)
                                    || decode_pet_delete(&p.body) == Some((SUMMON_TYPE_PET, pet_obj_id))
                            });
                            return Err(format!(
                                "Wolf collar ({WOLF_COLLAR_ID}) spawned unexpected pet npc_id={pet_npc_id} (expected {WOLF_NPC_ID})"
                            ));
                        }

                        // (a1) Negative controls: commanding Wolf to attack owner or itself must return ActionFailed (0x25).
                        let (wx, wy, wz) = wl.actor_loc();
                        select_target(&mut wl, wid, wx, wy, wz, timeout)?;
                        let seq_neg_owner = wl.next_seq();
                        send_action_use(&mut wl, ACTION_PET_ATTACK)?;
                        wl.wait_packet(seq_neg_owner, timeout, |p| p.opcode == Some(0x25))
                            .map_err(|e| format!("pet attack on owner did not emit ActionFailed (0x25): {e}"))?;
                        select_target(&mut wl, pet_obj_id, wx, wy, wz, timeout)?;
                        let seq_neg_self = wl.next_seq();
                        send_action_use(&mut wl, ACTION_PET_ATTACK)?;
                        wl.wait_packet(seq_neg_self, timeout, |p| p.opcode == Some(0x25))
                            .map_err(|e| format!("pet attack on self did not emit ActionFailed (0x25): {e}"))?;

                        // (a2) Positive control: live Wolf combat against passive Young Keltir (545).
                        crate::oracles::parity_helpers::admin_teleport_and_appear(
                            &mut wl,
                            YOUNG_KELTIR_SPOT.0,
                            YOUNG_KELTIR_SPOT.1,
                            YOUNG_KELTIR_SPOT.2,
                            timeout,
                        )?;
                        let empty_seen = HashSet::new();
                        let keltir = wait_for_mob(&mut wl, YOUNG_KELTIR_ID, false, &empty_seen, 2500.0, timeout)?;
                        let seq_sel_keltir = wl.next_seq();
                        select_target(&mut wl, keltir.object_id, keltir.x, keltir.y, keltir.z, timeout)?;
                        // Drain target-selection's trailing full-HP StatusUpdate (0x0e) before snapshotting seq_atk.
                        wl.pump(Duration::from_millis(150));
                        let baseline_hp: u32 = wl
                            .packets_from(seq_sel_keltir)
                            .filter(|p| p.opcode == Some(0x0e))
                            .filter_map(|p| decode_status_update(&p.body).ok())
                            .filter(|su| su.object_id == keltir.object_id)
                            .flat_map(|su| su.attrs)
                            .find_map(|(a, v)| (a == ATTR_CUR_HP || a == ATTR_MAX_HP).then_some(v))
                            .ok_or_else(|| {
                                format!(
                                    "missing pre-attack StatusUpdate (0x0e) HP baseline for Young Keltir {}",
                                    keltir.object_id
                                )
                            })?;
                        if baseline_hp == 0 {
                            return Err(format!(
                                "Young Keltir {} already at 0 HP before Wolf attack",
                                keltir.object_id
                            ));
                        }
                        let seq_atk = wl.next_seq();
                        send_action_use(&mut wl, ACTION_PET_ATTACK)?;
                        let atk_deadline = Instant::now() + Duration::from_secs(15);
                        let mut pet_atk_dmg: Option<i32> = None;
                        let mut observed_hp: Option<u32> = None;
                        let mut saw_mob_die = false;
                        while Instant::now() < atk_deadline {
                            let _ = wl.poll_packet(Duration::from_millis(150));
                            if pet_atk_dmg.is_none() {
                                pet_atk_dmg = wl.packets_from(seq_atk).find_map(|p| {
                                    (p.opcode == Some(0x05)
                                        && p.body.len() >= 14
                                        && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == pet_obj_id
                                        && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == keltir.object_id)
                                        .then(|| i32::from_le_bytes([p.body[9], p.body[10], p.body[11], p.body[12]]))
                                        .filter(|&dmg| dmg > 0)
                                });
                            }
                            if !saw_mob_die {
                                saw_mob_die = wl.packets_from(seq_atk).any(|p| {
                                    p.opcode == Some(0x06)
                                        && p.body.len() >= 5
                                        && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == keltir.object_id
                                });
                            }
                            if observed_hp.is_none() {
                                observed_hp = wl.packets_from(seq_atk).find_map(|p| {
                                    (p.opcode == Some(0x0e))
                                        .then(|| decode_status_update(&p.body).ok())
                                        .flatten()
                                        .filter(|su| su.object_id == keltir.object_id)
                                        .and_then(|su| {
                                            let cur = su.attrs.iter().find(|&&(a, _)| a == ATTR_CUR_HP).map(|&(_, v)| v)?;
                                            let max = su.attrs.iter().find(|&&(a, _)| a == ATTR_MAX_HP).map(|&(_, v)| v);
                                            (cur < baseline_hp && max.is_none_or(|m| cur < m)).then_some(cur)
                                        })
                                });
                            }
                            if pet_atk_dmg.is_some() && (saw_mob_die || observed_hp.is_some()) {
                                break;
                            }
                        }
                        if pet_atk_dmg.is_none() || (!saw_mob_die && observed_hp.is_none()) {
                            return Err(format!(
                                "Wolf combat failed (attack_dmg={pet_atk_dmg:?}, mob_hp={baseline_hp}->{observed_hp:?}, died={saw_mob_die}, pet={pet_obj_id}, mob={})",
                                keltir.object_id
                            ));
                        }
                        let seq_stop = wl.next_seq();
                        send_action_use(&mut wl, ACTION_PET_STOP)?;
                        wl.wait_packet(seq_stop, timeout, |p| decode_stop_move_id(&p.body) == Some(pet_obj_id))
                            .map_err(|e| format!("ACTION_PET_STOP (0x17) did not emit StopMove (0x47) for wolf {pet_obj_id}: {e}"))?;
                        let seq_uns = wl.next_seq();
                        send_action_use(&mut wl, ACTION_SUMMON_UNSUMMON)?;
                        wl.wait_packet(seq_uns, timeout, |p| {
                            decode_delete_object_id(&p.body) == Some(pet_obj_id)
                                || decode_pet_delete(&p.body) == Some((SUMMON_TYPE_PET, pet_obj_id))
                        })?;
                        // Return Warlock to Giran town so subsequent checks stay isolated from roaming mobs.
                        crate::oracles::parity_helpers::admin_teleport_and_appear(
                            &mut wl, GIRAN_SPOT.0, GIRAN_SPOT.1, GIRAN_SPOT.2, timeout,
                        )?;

                        // (b) Warlock Storm Cubic (10 -> 1) summon verified in UserInfo.cubics.
                        let seq_cub = wl.next_seq();
                        wl.skill_use(SUMMON_STORM_CUBIC_SKILL_ID, false, false)?;
                        let cub_started = wl
                            .wait_packet(seq_cub, Duration::from_secs(4), |p| {
                                decode_skill_started_header(&p.body)
                                    == Some((wid, SUMMON_STORM_CUBIC_SKILL_ID))
                            })
                            .is_ok();
                        if !cub_started {
                            return Err(format!(
                                "Summon Storm Cubic ({SUMMON_STORM_CUBIC_SKILL_ID}) did not emit SkillStarted (0x48) for caster {wid}"
                            ));
                        }
                        wl.wait_packet(seq_cub, Duration::from_secs(9), |p| {
                            p.opcode == Some(0x04)
                                && decode_user_info(&p.body)
                                    .is_ok_and(|ui| ui.actor_id == wid && ui.cubics.contains(&STORM_CUBIC_NPC_ID))
                        })
                        .map_err(|e| {
                            wl.pump(Duration::from_millis(6_500));
                            format!("Summon Storm Cubic ({SUMMON_STORM_CUBIC_SKILL_ID}) started but UserInfo.cubics never contained {STORM_CUBIC_NPC_ID}: {e}")
                        })?;

                        // (c) Live feeding penalty (<50% WalkAndRun=0 + stat drop) & recovery (Wolf Food 2515 -> WalkAndRun=1).
                        let feed_res = (|| -> Result<String, String> {
                            // Caller already holds a module-level server slot; do not re-acquire recursively.
                            let (feed_harness, feed_port) = crate::oracles::parity_helpers::spawn_parity_harness_with_extra_ini(
                                config,
                                "l2-oracle-pet-feed-",
                                true,
                                "[General]\npetFeedIntervalMs = 15\npetStarvationGraceMs = 60000",
                            )?;
                            let (mut fc, _) = crate::oracles::parity_helpers::login_or_create_char(
                                feed_port, "headless_pf1", "HeadlessPf1", 0, timeout,
                            )?;
                            let feed_inner = (|| -> Result<String, String> {
                                crate::oracles::parity_helpers::admin_set_level(&mut fc, 20, timeout)?;
                                let col_items = crate::oracles::parity_helpers::admin_shop_buy(&mut fc, "pet-summons", WOLF_COLLAR_ID, 1, timeout)?;
                                let food_items = crate::oracles::parity_helpers::admin_shop_buy(&mut fc, "pet-food", WOLF_FOOD_ID, 5, timeout)?;
                                let f_collar_oid = col_items.iter().find(|i| i.item_id == WOLF_COLLAR_ID).map(|i| i.object_id).ok_or_else(|| "collar missing".to_string())?;
                                let f_food_oid = food_items.iter().find(|i| i.item_id == WOLF_FOOD_ID).map(|i| i.object_id).ok_or_else(|| "wolf food missing".to_string())?;
                                let f_seq = fc.next_seq();
                                fc.use_item(f_collar_oid)?;
                                let f_pkt = fc.wait_packet(f_seq, Duration::from_secs(10), |p| p.opcode == Some(0xb1))?;
                                let base_pi = crate::oracles::c4_party_pets_ai::decode_pet_info_full(&f_pkt.body)
                                    .ok_or_else(|| "decode initial PetInfo failed".to_string())?;
                                let f_pet_oid = base_pi.object_id;
                                // Negative control: feeding a non-food item (collar itself) must be rejected without raising fed.
                                let seq_bad_food = fc.next_seq();
                                fc.pet_deposit_item(f_collar_oid, 1)?;
                                fc.wait_packet(seq_bad_food, timeout, |p| p.opcode == Some(0x25))
                                    .map_err(|e| format!("depositing collar into pet bag did not emit ActionFailed (0x25): {e}"))?;
                                // Wait until Wolf drops below 50% fed and emits WalkAndRun(0x2e, 0) + reduced stats.
                                let h_deadline = Instant::now() + Duration::from_secs(18);
                                let mut hungry_pi = None;
                                let mut saw_walk = false;
                                while Instant::now() < h_deadline && (hungry_pi.is_none() || !saw_walk) {
                                    if let Ok(Some(pkt)) = fc.poll_packet(Duration::from_millis(120)) {
                                        if pkt.opcode == Some(0xb1)
                                            && let Some(pi) = crate::oracles::c4_party_pets_ai::decode_pet_info_full(&pkt.body)
                                            && pi.object_id == f_pet_oid
                                            && pi.max_fed > 0
                                            && pi.fed * 2 < pi.max_fed
                                        {
                                            hungry_pi = Some(pi);
                                        } else if pkt.opcode == Some(0x2e)
                                            && crate::wire_client::decode_walk_and_run(&pkt.body)
                                                .is_ok_and(|(aid, mode)| aid == f_pet_oid && mode == 0)
                                        {
                                            saw_walk = true;
                                        }
                                    }
                                }
                                let hpi = hungry_pi.ok_or_else(|| "never observed pet fed < 50%".to_string())?;
                                if !saw_walk || hpi.p_atk >= base_pi.p_atk || hpi.run_spd >= base_pi.run_spd {
                                    return Err(format!(
                                        "hunger penalty missing (walk={saw_walk}, pAtk={}->{}, run={}->{})",
                                        base_pi.p_atk, hpi.p_atk, base_pi.run_spd, hpi.run_spd
                                    ));
                                }
                                // Positive control: deposit Wolf Food (2515) so autofeed consumes it, raises fed, and restores run mode (WalkAndRun 0x2e, 1).
                                let seq_feed = fc.next_seq();
                                fc.pet_deposit_item(f_food_oid, 5)?;
                                let rec_deadline = Instant::now() + Duration::from_secs(6);
                                let mut saw_run_restore = false;
                                let mut saw_fed_rise = false;
                                while Instant::now() < rec_deadline && (!saw_run_restore || !saw_fed_rise) {
                                    if let Ok(Some(pkt)) = fc.poll_packet(Duration::from_millis(100)) {
                                        if pkt.opcode == Some(0x2e)
                                            && crate::wire_client::decode_walk_and_run(&pkt.body)
                                                .is_ok_and(|(aid, mode)| aid == f_pet_oid && mode == 1)
                                        {
                                            saw_run_restore = true;
                                        } else if pkt.opcode == Some(0xb1)
                                            && let Some(pi) = crate::oracles::c4_party_pets_ai::decode_pet_info_full(&pkt.body)
                                            && pi.object_id == f_pet_oid
                                            && pi.fed > hpi.fed
                                        {
                                            saw_fed_rise = true;
                                        }
                                    }
                                }
                                let _ = fc.packets_from(seq_feed).count();
                                if !saw_run_restore || !saw_fed_rise {
                                    return Err(format!(
                                        "feeding recovery incomplete (run_restore={saw_run_restore}, fed_rise={saw_fed_rise})"
                                    ));
                                }
                                Ok(format!(
                                    "hunger<50% walk+pAtk({}->{})+run({}->{}), invalid_deposit=0x25, food_recovery=run",
                                    base_pi.p_atk, hpi.p_atk, base_pi.run_spd, hpi.run_spd
                                ))
                            })();
                            fc.logout_graceful(Duration::from_secs(2));
                            drop(feed_harness);
                            feed_inner
                        })()?;

                        // (d) Fresh Shillien Knight (33): cubic cap enforcement (Lv49 [5,2]->[2,4], Lv55 [2,4,5])
                        //     + out-of-combat negative control (0 offensive procs over 9s)
                        //     + live offensive cubic proc tick against passive Vanor Silenos Chieftain (686).
                        let (mut sk, sk_ui) = crate::oracles::parity_helpers::login_or_create_char(
                            game_port, "headless_pcc1", "HeadlessPcc1", 31, timeout,
                        )?;
                        let sk_id = sk_ui.actor_id;
                        let sk_res = (|| -> Result<String, String> {
                            crate::oracles::parity_helpers::admin_set_level(&mut sk, 20, timeout)?;
                            crate::oracles::parity_helpers::admin_change_class(&mut sk, 32, timeout)?;
                            crate::oracles::parity_helpers::admin_set_level(&mut sk, 49, timeout)?;
                            crate::oracles::parity_helpers::admin_change_class(&mut sk, 33, timeout)?;
                            let _ = crate::oracles::parity_helpers::admin_shop_buy(&mut sk, "supply-crystals", CRYSTAL_D_ID, 120, timeout)?;
                            let _ = crate::oracles::c4_party_pets_ai::summon_cubic_and_wait_userinfo(&mut sk, sk_id, 33, 5, timeout)?;
                            let sk49_two = crate::oracles::c4_party_pets_ai::summon_cubic_and_wait_userinfo(&mut sk, sk_id, 22, 2, timeout)?;
                            if sk49_two != vec![5, 2] {
                                return Err(format!("SK Lv49 expected [5,2], got {sk49_two:?}"));
                            }
                            let sk49_evicted = crate::oracles::c4_party_pets_ai::summon_cubic_and_wait_userinfo(&mut sk, sk_id, 278, 4, timeout)?;
                            if sk49_evicted != vec![2, 4] {
                                return Err(format!("SK Lv49 eviction expected [2,4], got {sk49_evicted:?}"));
                            }
                            crate::oracles::parity_helpers::admin_set_level(&mut sk, 55, timeout)?;
                            let mut sk55_three = Vec::new();
                            let reuse_deadline = Instant::now() + Duration::from_secs(25);
                            let mut last_err = String::new();
                            while Instant::now() < reuse_deadline {
                                match crate::oracles::c4_party_pets_ai::summon_cubic_and_wait_userinfo(&mut sk, sk_id, 33, 5, timeout) {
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
                            if sk55_three.len() != 3 || !sk55_three.contains(&2) || !sk55_three.contains(&4) || !sk55_three.contains(&5) {
                                return Err(format!("SK Lv55 3-slot cap failed: {sk55_three:?} ({last_err})"));
                            }
                            // Negative control: out of combat in peace zone, 0 offensive cubic procs over 9s (> 8s Phantom cycle).
                            let seq_ooc = sk.next_seq();
                            sk.pump(Duration::from_secs(9));
                            if let Some(leaked) = sk.packets_from(seq_ooc).find(|p| {
                                p.opcode == Some(0x48)
                                    && crate::wire_client::decode_magic_skill_use(&p.body)
                                        .is_ok_and(|m| m.actor_id == sk_id && OFFENSIVE_CUBIC_SKILLS.contains(&m.skill_id))
                            }) {
                                return Err(format!("offensive cubic fired out of combat: {:?}", crate::wire_client::decode_magic_skill_use(&leaked.body)));
                            }
                            // Positive control: engage passive Vanor Silenos Chieftain (686) bare-handed (buffed so nearby mobs cannot kill SK) until an offensive cubic procs.
                            let _ = crate::oracles::parity_helpers::admin_full_buff(&mut sk, timeout);
                            crate::oracles::parity_helpers::admin_teleport_and_appear(
                                &mut sk, VANOR_SPOT.0, VANOR_SPOT.1, VANOR_SPOT.2, timeout,
                            )?;
                            let empty_seen = HashSet::new();
                            let target = wait_for_mob(&mut sk, VANOR_CHIEFTAIN_ID, false, &empty_seen, 2500.0, timeout)?;
                            let mut cur_target = target;
                            let mut seen_mobs = HashSet::new();
                            seen_mobs.insert(cur_target.object_id);
                            let proc_deadline = Instant::now() + Duration::from_secs(90);
                            let seq_proc = sk.next_seq();
                            select_target(&mut sk, cur_target.object_id, cur_target.x, cur_target.y, cur_target.z, timeout)?;
                            sk.attack(cur_target.object_id, cur_target.x, cur_target.y, cur_target.z, false)?;
                            let mut matched_proc: Option<(i32, i32)> = None;
                            let mut last_atk = Instant::now();
                            while Instant::now() < proc_deadline {
                                if let Ok(Some(pkt)) = sk.poll_packet(Duration::from_millis(200))
                                    && pkt.opcode == Some(0x48)
                                    && let Ok(m) = crate::wire_client::decode_magic_skill_use(&pkt.body)
                                    && m.actor_id == sk_id
                                    && (m.target_id == cur_target.object_id || seen_mobs.contains(&m.target_id))
                                    && OFFENSIVE_CUBIC_SKILLS.contains(&m.skill_id)
                                {
                                    matched_proc = Some((m.skill_id, m.target_id));
                                    break;
                                }
                                let sk_died = sk.packets_from(seq_proc).any(|p| {
                                    p.opcode == Some(0x06)
                                        && p.body.len() >= 5
                                        && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == sk_id
                                });
                                if sk_died {
                                    return Err("SK died fighting Vanor Silenos Chieftain before cubic could proc".to_string());
                                }
                                let dead = sk.packets_from(seq_proc).any(|p| {
                                    p.opcode == Some(0x06)
                                        && p.body.len() >= 5
                                        && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == cur_target.object_id
                                });
                                if dead {
                                    if let Ok(next_mob) = wait_for_mob(&mut sk, VANOR_CHIEFTAIN_ID, false, &seen_mobs, 2500.0, timeout) {
                                        seen_mobs.insert(next_mob.object_id);
                                        cur_target = next_mob;
                                        let _ = select_target(&mut sk, cur_target.object_id, cur_target.x, cur_target.y, cur_target.z, timeout);
                                        let _ = sk.attack(cur_target.object_id, cur_target.x, cur_target.y, cur_target.z, false);
                                        last_atk = Instant::now();
                                    }
                                } else if last_atk.elapsed() >= Duration::from_secs(4) {
                                    let _ = sk.attack(cur_target.object_id, cur_target.x, cur_target.y, cur_target.z, false);
                                    last_atk = Instant::now();
                                }
                            }
                            let _ = crate::oracles::parity_helpers::stop_auto_attack(&mut sk, (cur_target.x, cur_target.y, cur_target.z));
                            let (proc_sid, proc_tid) = matched_proc.ok_or_else(|| {
                                let attacks = sk.packets_from(seq_proc).filter(|p| p.opcode == Some(0x05)).count();
                                let skills: Vec<(i32, i32, i32)> = sk
                                    .packets_from(seq_proc)
                                    .filter(|p| p.opcode == Some(0x48))
                                    .filter_map(|p| crate::wire_client::decode_magic_skill_use(&p.body).ok())
                                    .map(|m| (m.actor_id, m.target_id, m.skill_id))
                                    .collect();
                                let sk_hp = crate::oracles::parity_helpers::latest_actor_hp(&sk, sk_id, 0);
                                format!(
                                    "SK offensive cubics [2,4,5] did not proc within 90s (attacks={attacks}, sk_hp={sk_hp:?}, kills={}, skills={skills:?})",
                                    seen_mobs.len().saturating_sub(1)
                                )
                            })?;
                            Ok(format!(
                                "SK Lv49 [5,2]->[2,4] evicted 5; Lv55 {sk55_three:?}; ooc_proc=0/9s; combat_proc=skill_{proc_sid}->mob_{proc_tid}"
                            ))
                        })();
                        sk.logout_graceful(Duration::from_secs(2));
                        let sk_msg = sk_res?;
                        Ok(format!(
                            "Wolf(npc={pet_npc_id},obj={pet_obj_id}) combat(0x16->0x05+dmg,owner/self=0x25,stop=0x47,unsummon); StormCubic(10->1); {feed_res}; {sk_msg}"
                        ))
                    })();
                    match pet_cubic_res {
                        Ok(msg) => ctx.pass_with_rule(
                            "combat_ai_pets::pet_cubic_lifecycle",
                            GROUP_PETS,
                            "summon.pet_cubic",
                            msg,
                        ),
                        Err(err) => ctx.fail(
                            "combat_ai_pets::pet_cubic_lifecycle",
                            GROUP_PETS,
                            Some("TON14/L2Solo#344"),
                            Some("summon.pet_cubic"),
                            "Pet or cubic summoning lifecycle failed live over TCP",
                            Some(err),
                        ),
                    }

                    }

                    // 4k. summon.servitor_lifecycle (full live E2E: neg guards, crystal cost, follow/stop/walk, combat, unsummon, relog despawn)
                    if want_servitor {
                    let servitor_res: Result<String, String> = (|| {
                        let wid = warlock_id.ok_or_else(|| "missing warlock actor_id".to_string())?;
                        run_servitor_lifecycle(config, game_port, &db_path, &mut wl, wid, timeout)
                    })();
                    match servitor_res {
                        Ok(msg) => ctx.pass_with_rule(
                            "combat_ai_pets::servitor_lifecycle",
                            GROUP_PETS,
                            "summon.servitor_lifecycle",
                            msg,
                        ),
                        Err(err) => ctx.fail(
                            "combat_ai_pets::servitor_lifecycle",
                            GROUP_PETS,
                            Some("TON14/L2Solo#344"),
                            Some("summon.servitor_lifecycle"),
                            "Servitor lifecycle failed live over TCP",
                            Some(err),
                        ),
                    }

                    }

                    // 4f. sa.weapon_procs (weapon_sa.json exact counts + live active oncast proc using
                    // C-grade Club of Nature - Magic Mental Shield 7711: 50% oncast -> Mental Shield 1035)
                    if want_sa {
                    let sa_res: Result<String, String> = (|| {
                        let audit_msg = sa_catalog_res.as_ref().map_err(Clone::clone)?;
                        let wid = warlock_id.ok_or_else(|| "missing warlock actor_id".to_string())?;
                        let before_patk = latest_user_p_atk(&wl)
                            .ok_or_else(|| "missing Warlock UserInfo pAtk before equipping SA weapon 7711".to_string())?;
                        admin_shop_buy(&mut wl, "weapon-c", SA_CLUB_OF_NATURE_MENTAL_SHIELD_ID, 1, timeout)?;
                        let sa_obj_id = query_item_obj_id_ro(&db_path, CHAR_WARLOCK, SA_CLUB_OF_NATURE_MENTAL_SHIELD_ID)?;
                        let seq_eq = wl.next_seq();
                        wl.use_item(sa_obj_id)?;
                        wl.wait_packet(seq_eq, timeout, |p| p.opcode == Some(0x1b))?;
                        let ui_sa_pkt = wl
                            .packets_from(seq_eq)
                            .filter(|p| p.opcode == Some(0x04))
                            .last()
                            .ok_or_else(|| "missing post-equip UserInfo (0x04) after equipping 7711".to_string())?;
                        let eq_ids = latest_equipped_ids(&wl)?;
                        let patk_now = decode_user_info(&ui_sa_pkt.body)
                            .map_err(|e| format!("decode post-equip UserInfo: {e:?}"))?
                            .p_atk;
                        if !eq_ids.contains(&SA_CLUB_OF_NATURE_MENTAL_SHIELD_ID) || patk_now <= before_patk {
                            return Err(format!(
                                "SA weapon {SA_CLUB_OF_NATURE_MENTAL_SHIELD_ID} equip failed: eq_ids={eq_ids:?} pAtk={before_patk}->{patk_now}"
                            ));
                        }
                        // Negative control: Mental Shield (1035) must not already be active before equipping 7711.
                        if let Some(abn_pkt) = wl.packet_log().iter().rev().find(|p| p.opcode == Some(0x7f)) {
                            let entries = decode_abnormal_status_entries(&abn_pkt.body)
                                .map_err(|e| format!("decode pre-cast AbnormalStatusUpdate (0x7f): {e:?}"))?;
                            if entries.iter().any(|&(eid, _, _)| eid == MENTAL_SHIELD_SKILL_ID) {
                                return Err(format!(
                                    "pre-cast negative control failed: Mental Shield ({MENTAL_SHIELD_SKILL_ID}) already active before equipping {SA_CLUB_OF_NATURE_MENTAL_SHIELD_ID}"
                                ));
                            }
                        }
                        // Select self and cast 10 completed friendly magic spells (50% chance each => 99.902% trigger chance).
                        let wl_ui_pkt = wl
                            .packet_log()
                            .iter()
                            .rev()
                            .find(|p| p.opcode == Some(0x04))
                            .ok_or_else(|| "missing Warlock UserInfo (0x04) before self-target".to_string())?;
                        let wl_ui = decode_user_info(&wl_ui_pkt.body)
                            .map_err(|e| format!("decode Warlock UserInfo (0x04): {e:?}"))?;
                        let sl_pkt = wl
                            .packet_log()
                            .iter()
                            .rev()
                            .find(|p| p.opcode == Some(0x58))
                            .ok_or_else(|| "missing Warlock SkillsList (0x58) before SA cast check".to_string())?;
                        let sl = decode_skills_list(&sl_pkt.body)
                            .map_err(|e| format!("decode Warlock SkillsList (0x58): {e:?}"))?;
                        let known_ids: HashSet<i32> = sl
                            .skills
                            .into_iter()
                            .filter(|s| s.passive == 0)
                            .map(|s| s.id)
                            .collect();
                        let cast_cycle: Vec<i32> = [1040, 1068, 1015]
                            .into_iter()
                            .filter(|sid| known_ids.contains(sid))
                            .collect();
                        if cast_cycle.is_empty() {
                            return Err(format!(
                                "{audit_msg}; equipped {SA_CLUB_OF_NATURE_MENTAL_SHIELD_ID} (pAtk={before_patk}->{patk_now}), but Warlock learned no self-cast magic spell from [1040,1068,1015]; active_skills={known_ids:?}"
                            ));
                        }
                        select_target(&mut wl, wid, wl_ui.x, wl_ui.y, wl_ui.z, timeout)?;
                        let mut completed = 0usize;
                        let mut triggered = false;
                        let mut last_ops: Vec<u8> = Vec::new();
                        for idx in 0..10 {
                            let sid = cast_cycle[idx % cast_cycle.len()];
                            let seq_cast = wl.next_seq();
                            wl.skill_use(sid, false, false)?;
                            if wl
                                .wait_packet(seq_cast, Duration::from_secs(4), |p| {
                                    decode_skill_started_header(&p.body) == Some((wid, sid))
                                })
                                .is_err()
                            {
                                last_ops = wl.packets_from(seq_cast).filter_map(|p| p.opcode).collect();
                                continue;
                            }
                            if sid == 1015 {
                                // Battle Heal (1015) has hitTime=2000ms; pump 2600ms after SkillStarted (0x48).
                                wl.pump(Duration::from_millis(2_600));
                                completed += 1;
                            } else {
                                match wl.wait_packet(seq_cast, Duration::from_secs(6), |p| {
                                    p.opcode == Some(0x7f)
                                        && decode_abnormal_status_entries(&p.body)
                                            .is_ok_and(|es| es.iter().any(|&(e, _, _)| e == sid))
                                }) {
                                    Ok(_) => {
                                        completed += 1;
                                    }
                                    Err(_) => {
                                        last_ops = wl.packets_from(seq_cast).filter_map(|p| p.opcode).collect();
                                        continue;
                                    }
                                }
                            }
                            if wl.packets_from(seq_cast).any(|p| {
                                p.opcode == Some(0x7f)
                                    && decode_abnormal_status_entries(&p.body)
                                        .is_ok_and(|es| es.iter().any(|&(e, _, _)| e == MENTAL_SHIELD_SKILL_ID))
                            }) {
                                triggered = true;
                                break;
                            }
                        }
                        if !triggered {
                            return Err(format!(
                                "{audit_msg}; equipped {SA_CLUB_OF_NATURE_MENTAL_SHIELD_ID} (pAtk={before_patk}->{patk_now}), cycle={cast_cycle:?}, completed {completed}/10 friendly magic casts (last_fail_ops={last_ops:02x?}), but oncast Mental Shield ({MENTAL_SHIELD_SKILL_ID}, 50%/cast) never appeared in AbnormalStatusUpdate (0x7f)"
                            ));
                        }
                        // Stat SA live check: paired 84 Homunkulus's Sword (base) vs 6313 Homunkulus's Sword - Acumen (+15% castSpd).
                        admin_shop_buy(&mut wl, "weapon-c", BASE_HOMUNKULUS_ID, 1, timeout)?;
                        admin_shop_buy(&mut wl, "weapon-c", SA_HOMUNKULUS_ACUMEN_ID, 1, timeout)?;
                        equip_item_by_self_id(&mut wl, &db_path, CHAR_WARLOCK, BASE_HOMUNKULUS_ID, timeout)?;
                        let base_cspd = latest_user_cast_spd(&wl)
                            .ok_or_else(|| "missing UserInfo castSpd with base Homunkulus 84".to_string())?;
                        equip_item_by_self_id(&mut wl, &db_path, CHAR_WARLOCK, SA_HOMUNKULUS_ACUMEN_ID, timeout)?;
                        let sa_cspd = latest_user_cast_spd(&wl)
                            .ok_or_else(|| "missing UserInfo castSpd with SA Homunkulus Acumen 6313".to_string())?;
                        if sa_cspd <= base_cspd || (sa_cspd as f64) < (base_cspd as f64) * 1.10 {
                            return Err(format!(
                                "stat SA Acumen (6313) did not boost castSpd by ~15%: base={base_cspd} sa={sa_cspd}"
                            ));
                        }

                        // Dedicated fresh archer/dagger fixture (headless_7, lvl 61 Treasure Hunter)
                        // for Cheap Shot, Miser, and On-Crit Bleed with zero state taint.
                        ensure_char(game_port, ACCOUNT_SA_ARCHER, CHAR_SA_ARCHER, timeout)?;
                        let (mut ar, _) = login_and_read(game_port, ACCOUNT_SA_ARCHER, false, 400, timeout)?;
                        let ar_id = ar.actor_id().ok_or_else(|| "missing SA archer actor_id".to_string())?;
                        let sub_res: Result<String, String> = (|| {
                            open_admin_panel(&mut ar, timeout)?;
                            let s_lv = ar.next_seq();
                            ar.bypass("admin-set-level 61")?;
                            ar.wait_packet(s_lv, timeout, |p| p.opcode == Some(0x58))
                                .map_err(|e| format!("SA archer admin-set-level 61 missing 0x58: {e}"))?;
                            let s_c1 = ar.next_seq();
                            ar.bypass("change-class 7 Rogue")?;
                            ar.wait_packet(s_c1, timeout, |p| p.opcode == Some(0x58))
                                .map_err(|e| format!("SA archer change-class 7 missing 0x58: {e}"))?;
                            let s_c2 = ar.next_seq();
                            ar.bypass("change-class 8 Treasure Hunter")?;
                            ar.wait_packet(s_c2, timeout, |p| p.opcode == Some(0x58))
                                .map_err(|e| format!("SA archer change-class 8 missing 0x58: {e}"))?;
                            admin_shop_buy(&mut ar, "supply-arrows", C_ARROW_ID, 120, timeout)?;
                            admin_shop_buy(&mut ar, "supply-arrows", B_ARROW_ID, 120, timeout)?;
                            admin_shop_buy(&mut ar, "supply-soulshots", B_SOULSHOT_ID, 200, timeout)?;
                            admin_shop_buy(&mut ar, "weapon-c", BASE_NOBLE_ELVEN_BOW_ID, 1, timeout)?;
                            admin_shop_buy(&mut ar, "weapon-c", SA_CHEAP_SHOT_BOW_ID, 1, timeout)?;
                            admin_shop_buy(&mut ar, "weapon-b", BASE_DE_LONG_BOW_ID, 1, timeout)?;
                            admin_shop_buy(&mut ar, "weapon-b", SA_MISER_BOW_ID, 1, timeout)?;
                            admin_shop_buy(&mut ar, "weapon-d", ONCRIT_CURSED_MAINGAUCHE_ID, 1, timeout)?;
                            for pid in NIGHTMARE_HEAVY_PIECES {
                                admin_shop_buy(&mut ar, "armor-a", pid, 1, timeout)?;
                                equip_item_by_self_id(&mut ar, &db_path, CHAR_SA_ARCHER, pid, timeout)?;
                            }
                            admin_shop_buy(&mut ar, "supply-potions", 1061, 20, timeout)?;
                            let hp_pot_obj = query_item_obj_id_ro(&db_path, CHAR_SA_ARCHER, 1061)?;
                            if latest_status_attr(&ar, 0, ar_id, 0x0b).unwrap_or(500) < 200 {
                                let _ = admin_restore_mp(&mut ar, ar_id, timeout)?;
                            }

                            // Cheap Shot: stand at bow range (300u) from immobile Abyssal Jewel 1 (5165: run=0, atkRadius=40, 27486 HP).
                            teleport_and_appear(&mut ar, ABYSSAL_JEWEL_SPOT.0, ABYSSAL_JEWEL_SPOT.1, ABYSSAL_JEWEL_SPOT.2, timeout)?;
                            let jewel = wait_for_mob(&mut ar, ABYSSAL_JEWEL_ID, true, &HashSet::new(), 2500.0, timeout)?;
                            teleport_and_appear(&mut ar, jewel.x + 300, jewel.y, jewel.z, timeout)?;
                            select_target(&mut ar, jewel.object_id, jewel.x, jewel.y, jewel.z, timeout)?;
                            // Helper: fire one bow shot immediately after a passive regen 0x0e MP increase (which resets
                            // last_regen_broadcast_ms), ensuring dt <= 500ms so silent regen + fractional remainder is < 1.8 MP.
                            // Even a full 7 MP stub yields delta >= 5 and can never spoof Cheap Shot's 1..=2 MP drop.
                            let mut step_dir: i32 = 2;
                            let mut fire_regen_synced_shot = |client: &mut C4WireClient| -> Result<Option<(i32, u64)>, String> {
                                let read_mp = |c: &C4WireClient| {
                                    latest_status_attr(c, 0, ar_id, 0x0b).or_else(|| {
                                        c.packet_log().iter().rev()
                                            .find(|p| p.opcode == Some(0x04))
                                            .and_then(|p| decode_user_info(&p.body).ok())
                                            .map(|ui| ui.mp)
                                    })
                                };
                                let mut prev_mp = read_mp(client)
                                    .ok_or_else(|| "missing archer MP before regen sync".to_string())?;
                                let max_mp = latest_status_attr(client, 0, ar_id, 0x0c)
                                    .or_else(|| {
                                        client.packet_log().iter().rev()
                                            .find(|p| p.opcode == Some(0x04))
                                            .and_then(|p| decode_user_info(&p.body).ok())
                                            .map(|ui| ui.max_mp)
                                    })
                                    .unwrap_or(i32::MAX);
                                if let (Some(hp), Some(max_hp)) = (
                                    latest_status_attr(client, 0, ar_id, ATTR_CUR_HP),
                                    latest_status_attr(client, 0, ar_id, ATTR_MAX_HP),
                                ) {
                                    if hp > 0 && hp < (max_hp * 2) / 3 {
                                        let _ = client.use_item(hp_pot_obj);
                                    }
                                }
                                if prev_mp.saturating_add(15) >= max_mp {
                                    // Fire one throwaway arrow so MP stays strictly below max_mp for passive regen 0x0e.
                                    let s_drop = client.next_seq();
                                    client.attack(jewel.object_id, jewel.x, jewel.y, jewel.z, false)?;
                                    let _ = client.wait_packet(s_drop, Duration::from_secs(4), |p| {
                                        p.opcode == Some(0x0e)
                                            && decode_status_update(&p.body).is_ok_and(|su| {
                                                su.object_id == ar_id
                                                    && su.attrs.iter().any(|&(k, v)| k == 0x0b && (v as i32) < prev_mp)
                                            })
                                    });
                                    if let Some(ui) = client.packet_log().iter().rev().find(|p| p.opcode == Some(0x04)).and_then(|p| decode_user_info(&p.body).ok()) {
                                        let _ = client.move_to(ui.x + step_dir, ui.y, ui.z, ui.x, ui.y, ui.z);
                                        step_dir = -step_dir;
                                    }
                                    client.pump(Duration::from_millis(3_600));
                                    if let Some(mp_now) = read_mp(client) {
                                        prev_mp = mp_now;
                                    }
                                    if prev_mp.saturating_add(12) >= max_mp {
                                        return Ok(None);
                                    }
                                }
                                let regen_deadline = Instant::now() + Duration::from_secs(7);
                                let (t_regen, mp_before) = loop {
                                    let s_w = client.next_seq();
                                    let rem = regen_deadline.saturating_duration_since(Instant::now());
                                    if rem.is_zero() {
                                        return Err(format!("timed out waiting for passive regen 0x0e MP increase above {prev_mp}/{max_mp}"));
                                    }
                                    let pkt = client.wait_packet(s_w, rem, |p| {
                                        p.opcode == Some(0x0e)
                                            && decode_status_update(&p.body).is_ok_and(|su| {
                                                su.object_id == ar_id && su.attrs.iter().any(|&(k, _)| k == 0x0b)
                                            })
                                    });
                                    let pkt = match pkt {
                                        Ok(p) => p,
                                        Err(e) => {
                                            if prev_mp.saturating_add(15) >= max_mp {
                                                return Ok(None);
                                            }
                                            let ops: Vec<u8> = client.packets_from(s_w).filter_map(|p| p.opcode).collect();
                                            let hp_now = latest_status_attr(client, 0, ar_id, ATTR_CUR_HP);
                                            return Err(format!("waiting for passive regen 0x0e above {prev_mp}/{max_mp} (hp={hp_now:?}): {e} (ops={ops:02x?})"));
                                        }
                                    };
                                    if let Some(v) = decode_status_update(&pkt.body)
                                        .ok()
                                        .and_then(|su| su.attrs.into_iter().find(|&(k, _)| k == 0x0b).map(|(_, v)| v as i32))
                                    {
                                        if v > prev_mp {
                                            break (Instant::now(), v);
                                        }
                                        if v >= max_mp {
                                            return Ok(None);
                                        }
                                        prev_mp = v;
                                    }
                                };
                                let seq_shot = client.next_seq();
                                client.attack(jewel.object_id, jewel.x, jewel.y, jewel.z, false)?;
                                let mp_pkt = client.wait_packet(seq_shot, Duration::from_secs(4), |p| {
                                    p.opcode == Some(0x0e)
                                        && decode_status_update(&p.body).is_ok_and(|su| {
                                            su.object_id == ar_id
                                                && su.attrs.iter().any(|&(k, v)| k == 0x0b && (v as i32) < mp_before)
                                        })
                                }).map_err(|e| {
                                    let ops: Vec<u8> = client.packets_from(seq_shot).filter_map(|p| p.opcode).collect();
                                    format!("waiting for bow shot MP drop below {mp_before}/{max_mp}: {e} (ops={ops:02x?})")
                                })?;
                                let t_shot = Instant::now();
                                let dt_ms = u64::try_from(t_shot.duration_since(t_regen).as_millis()).unwrap_or(u64::MAX);
                                let mp_after = decode_status_update(&mp_pkt.body)
                                    .ok()
                                    .and_then(|su| su.attrs.into_iter().find(|&(k, _)| k == 0x0b).map(|(_, v)| v as i32))
                                    .ok_or_else(|| "missing MP after regen-synced shot".to_string())?;
                                // Immediately queue a tiny move to stop auto-attack after this single arrow, then wait out cycle_ms.
                                if let Some(ui) = client.packet_log().iter().rev().find(|p| p.opcode == Some(0x04)).and_then(|p| decode_user_info(&p.body).ok()) {
                                    let _ = client.move_to(ui.x + step_dir, ui.y, ui.z, ui.x, ui.y, ui.z);
                                    step_dir = -step_dir;
                                }
                                let _ = client.wait_packet(seq_shot, Duration::from_secs(4), |p| {
                                    decode_attack_header(&p.body).is_some_and(|(src, dst, _, _)| src == ar_id && dst == jewel.object_id)
                                });
                                client.pump(Duration::from_millis(3_600));
                                if dt_ms > 500 {
                                    return Ok(None);
                                }
                                Ok(Some((mp_before - mp_after, dt_ms)))
                            };
                            // Negative control: base Noble Elven Bow (285) deducts 6..=7 MP (full 7 MP) when regen-synced within 500ms.
                            equip_item_by_self_id(&mut ar, &db_path, CHAR_SA_ARCHER, BASE_NOBLE_ELVEN_BOW_ID, timeout)?;
                            // Create ~90 MP headroom below max_mp in < 3s via Lv61 TH self-casts (Dash 4, Ultimate Evasion 111)
                            // so passive regen 0x0e ticks continuously without ever capping at max_mp.
                            let init_max_mp = latest_status_attr(&ar, 0, ar_id, 0x0c)
                                .or_else(|| ar.packet_log().iter().rev().find(|p| p.opcode == Some(0x04)).and_then(|p| decode_user_info(&p.body).ok()).map(|ui| ui.max_mp))
                                .unwrap_or(1000);
                            let mut init_mp = latest_status_attr(&ar, 0, ar_id, 0x0b).unwrap_or(init_max_mp);
                            for drain_sid in [4, 111, 11, 12] {
                                if init_mp.saturating_add(80) < init_max_mp {
                                    break;
                                }
                                let s_d = ar.next_seq();
                                let _ = ar.skill_use(drain_sid, false, false);
                                if ar.wait_packet(s_d, Duration::from_secs(3), |p| {
                                    decode_skill_started_header(&p.body) == Some((ar_id, drain_sid))
                                }).is_ok() {
                                    ar.pump(Duration::from_millis(1_500));
                                    if let Some(mp_now) = latest_status_attr(&ar, s_d, ar_id, 0x0b) {
                                        init_mp = mp_now;
                                    }
                                }
                            }
                            ar.pump(Duration::from_millis(3_600));
                            let mut base_sample = None;
                            for _ in 0..5 {
                                if let Some(sample) = fire_regen_synced_shot(&mut ar)? {
                                    base_sample = Some(sample);
                                    break;
                                }
                            }
                            let (base_mp_cost, base_dt) = base_sample
                                .ok_or_else(|| "could not capture regen-synced base bow (285) shot within 500ms".to_string())?;
                            if !(6..=7).contains(&base_mp_cost) {
                                return Err(format!("base Noble Elven Bow (285) MP cost={base_mp_cost} (dt={base_dt}ms), expected 6..=7"));
                            }
                            // Positive control: SA Elven Bow of Nobility - Cheap Shot (4818, mp=2, chance=46%)
                            equip_item_by_self_id(&mut ar, &db_path, CHAR_SA_ARCHER, SA_CHEAP_SHOT_BOW_ID, timeout)?;
                            ar.pump(Duration::from_millis(3_600));
                            let mut cheap_shot_hit = false;
                            let mut cs_deltas: Vec<(i32, u64)> = Vec::new();
                            for _ in 0..32 {
                                let Some((delta, dt_ms)) = fire_regen_synced_shot(&mut ar)? else {
                                    continue;
                                };
                                cs_deltas.push((delta, dt_ms));
                                if matches!(delta, 1..=2) {
                                    cheap_shot_hit = true;
                                    break;
                                }
                                if cs_deltas.len() >= 20 {
                                    break;
                                }
                            }
                            if !cheap_shot_hit {
                                return Err(format!("Cheap Shot bow (4818, mp=2, 46%) never deducted 1..=2 MP within 500ms of regen broadcast across {} synced shots (deltas={cs_deltas:?})", cs_deltas.len()));
                            }

                            // Miser: negative control base Dark Elven Long Bow (284) spends 3 B-SS per load
                            equip_item_by_self_id(&mut ar, &db_path, CHAR_SA_ARCHER, BASE_DE_LONG_BOW_ID, timeout)?;
                            let ss_obj_id = query_item_obj_id_ro(&db_path, CHAR_SA_ARCHER, B_SOULSHOT_ID)?;
                            let ss0 = latest_item_count(&ar, B_SOULSHOT_ID)?;
                            let seq_ss_base = ar.next_seq();
                            ar.use_item(ss_obj_id)?;
                            ar.wait_packet(seq_ss_base, timeout, |p| p.opcode == Some(0x1b))?;
                            let ss1 = latest_item_count(&ar, B_SOULSHOT_ID)?;
                            if ss0 - ss1 != 3 {
                                return Err(format!("base DE Long Bow (284) soulshot delta={} (expected 3)", ss0 - ss1));
                            }
                            let seq_clr = ar.next_seq();
                            ar.attack(jewel.object_id, jewel.x, jewel.y, jewel.z, false)?;
                            let _ = ar.wait_packet(seq_clr, timeout, |p| {
                                decode_attack_header(&p.body).is_some_and(|(src, dst, _, _)| src == ar_id && dst == jewel.object_id)
                            });
                            ar.pump(Duration::from_millis(2_500));
                            equip_item_by_self_id(&mut ar, &db_path, CHAR_SA_ARCHER, SA_MISER_BOW_ID, timeout)?;
                            let mut miser_hit = false;
                            let mut prev_ss = latest_item_count(&ar, B_SOULSHOT_ID)?;
                            let mut loads: Vec<i64> = Vec::new();
                            while loads.len() < 25 {
                                if let (Some(hp), Some(max_hp)) = (
                                    latest_status_attr(&ar, 0, ar_id, ATTR_CUR_HP),
                                    latest_status_attr(&ar, 0, ar_id, ATTR_MAX_HP),
                                ) {
                                    if hp == 0 {
                                        return Err("SA archer died during Miser bow check against Abyssal Jewel (5165)".to_string());
                                    }
                                    if hp < (max_hp * 2) / 3 {
                                        let _ = ar.use_item(hp_pot_obj);
                                    }
                                }
                                let mut loaded_now = false;
                                let load_deadline = Instant::now() + Duration::from_secs(6);
                                while Instant::now() < load_deadline {
                                    let seq_m = ar.next_seq();
                                    ar.use_item(ss_obj_id)?;
                                    if ar.wait_packet(seq_m, Duration::from_millis(1_500), |p| p.opcode == Some(0x1b)).is_ok() {
                                        let now_ss = latest_item_count(&ar, B_SOULSHOT_ID)?;
                                        let used = prev_ss - now_ss;
                                        prev_ss = now_ss;
                                        if used > 0 {
                                            loads.push(used);
                                            loaded_now = true;
                                            if used == 2 {
                                                miser_hit = true;
                                            }
                                            break;
                                        }
                                    }
                                    ar.pump(Duration::from_millis(400));
                                }
                                if miser_hit {
                                    break;
                                }
                                if !loaded_now {
                                    // Force clear stuck swing/shot state by firing once and waiting out bow cycle.
                                    ar.pump(Duration::from_millis(1_000));
                                }
                                let seq_sw = ar.next_seq();
                                ar.attack(jewel.object_id, jewel.x, jewel.y, jewel.z, false)?;
                                let _ = ar.wait_packet(seq_sw, Duration::from_secs(5), |p| {
                                    decode_attack_header(&p.body).is_some_and(|(src, dst, _, _)| src == ar_id && dst == jewel.object_id)
                                });
                                ar.pump(Duration::from_millis(4_500));
                            }
                            if !miser_hit {
                                return Err(format!(
                                    "Miser bow (4827, count=2, 30%) never consumed 2 soulshots across {} loads (used={loads:?})",
                                    loads.len()
                                ));
                            }

                            // On-Crit Bleed: Cursed Maingauche (1660, innate on-crit chance: 100 -> 3005 lv1 Bloody Weapon Bleed,
                            // baseLandRate=50, magicLevel=40; <100% SA trigger gating is covered by oncast 7711->1035 at chance: 50).
                            // Under C4 calc_skill_effect_success_rate (base + 30 - CON), Bloody Orchid (5616 -> 3054 lv1,
                            // baseLandRate=12) evaluates to 0% against all CON>=42 mobs; Blade Stakato (794, lv 41, CON=43, 3186 HP)
                            // gives lv_diff=0 and 37% land rate per crit. Two fixed 794 spawns sit within 2500u of BLEED_STAKATO_SPOT.
                            equip_item_by_self_id(&mut ar, &db_path, CHAR_SA_ARCHER, ONCRIT_CURSED_MAINGAUCHE_ID, timeout)?;
                            let mut bleed_hit = false;
                            let mut oc_attacks = 0usize;
                            let mut oc_crits = 0usize;
                            let mut last_pot_at = Instant::now() - Duration::from_secs(16);
                            let mut bleed_killed: HashSet<i32> = HashSet::new();
                            let deadline = Instant::now() + Duration::from_secs(90);
                            'bleed_outer: while Instant::now() < deadline && bleed_killed.len() < 2 {
                                teleport_and_appear(&mut ar, BLEED_STAKATO_SPOT.0, BLEED_STAKATO_SPOT.1, BLEED_STAKATO_SPOT.2, timeout)?;
                                let target_mob = wait_for_mob(&mut ar, BLADE_STAKATO_ID, true, &bleed_killed, 2500.0, timeout)?;
                                if ar.packet_log().iter().rev().any(|p| {
                                    decode_npc_info_abnormal_mask(&p.body)
                                        .is_some_and(|(oid, mask)| oid == target_mob.object_id && (mask & ABNORMAL_MASK_BLEED) != 0)
                                }) {
                                    return Err(format!("pre-bleed negative control failed: Blade Stakato (794, obj={}) already had ABNORMAL_MASK_BLEED", target_mob.object_id));
                                }
                                teleport_and_appear(&mut ar, target_mob.x + 35, target_mob.y, target_mob.z, timeout)?;
                                select_target(&mut ar, target_mob.object_id, target_mob.x, target_mob.y, target_mob.z, timeout)?;
                                let seq_oc = ar.next_seq();
                                ar.attack(target_mob.object_id, target_mob.x, target_mob.y, target_mob.z, false)?;
                                while Instant::now() < deadline {
                                    ar.pump(Duration::from_millis(250));
                                    if let (Some(hp), Some(max_hp)) = (
                                        latest_status_attr(&ar, 0, ar_id, ATTR_CUR_HP),
                                        latest_status_attr(&ar, 0, ar_id, ATTR_MAX_HP),
                                    ) {
                                        if hp == 0 {
                                            return Err(format!("SA archer died during on-crit Bleed check on Blade Stakato (794) after {oc_attacks} swings ({oc_crits} crits)"));
                                        }
                                        if hp < (max_hp * 2) / 3 && last_pot_at.elapsed() >= Duration::from_secs(15) {
                                            let _ = ar.use_item(hp_pot_obj);
                                            last_pot_at = Instant::now();
                                        }
                                    }
                                    if ar.packets_from(seq_oc).any(|p| {
                                        decode_npc_info_abnormal_mask(&p.body)
                                            .is_some_and(|(oid, mask)| oid == target_mob.object_id && (mask & ABNORMAL_MASK_BLEED) != 0)
                                    }) {
                                        bleed_hit = true;
                                        break;
                                    }
                                    if ar.packets_from(seq_oc).any(|p| {
                                        p.opcode == Some(0x06)
                                            && p.body.len() >= 5
                                            && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == target_mob.object_id
                                    }) {
                                        bleed_killed.insert(target_mob.object_id);
                                        break;
                                    }
                                }
                                for p in ar.packets_from(seq_oc) {
                                    if let Some((src, dst, _, flags)) = decode_attack_header(&p.body) {
                                        if src == ar_id && dst == target_mob.object_id {
                                            oc_attacks += 1;
                                            if (flags & 0x20) != 0 {
                                                oc_crits += 1;
                                            }
                                        }
                                    }
                                }
                                if bleed_hit {
                                    break 'bleed_outer;
                                }
                            }
                            if !bleed_hit {
                                return Err(format!("on-crit Cursed Maingauche (1660, 100% -> 3005 lv1 Bleed) never set ABNORMAL_MASK_BLEED in NpcInfo (0x16) on Blade Stakato (794) (swings={oc_attacks}, crits={oc_crits}, kills={})", bleed_killed.len()));
                            }
                            Ok("cheapShot(4818 mp=7->2), miser(4827 ss=3->2), oncrit(1660->3005 Bleed 0x0001)".to_string())
                        })();
                        let _ = ar.logout_and_close_ack(timeout);
                        let sub_msg = sub_res?;

                        Ok(format!(
                            "{audit_msg}; oncast 7711->1035 ({completed} casts); stat 84->6313 castSpd={base_cspd}->{sa_cspd}; {sub_msg}"
                        ))
                    })();
                    match sa_res {
                        Ok(msg) => ctx.pass_with_rule(
                            "combat_ai_pets::sa_weapon_procs",
                            GROUP_COMBAT,
                            "sa.weapon_procs",
                            msg,
                        ),
                        Err(err) => ctx.fail(
                            "combat_ai_pets::sa_weapon_procs",
                            GROUP_COMBAT,
                            Some("TON14/L2Solo#293"),
                            Some("sa.weapon_procs"),
                            "SA weapon catalog audit or live oncast proc check failed",
                            Some(err),
                        ),
                    }
                    }
                    if let Err(err) = wl.logout_and_close_ack(timeout) {
                        ctx.fail(
                            "combat_ai_pets::warlock_logout_ack",
                            GROUP_PETS,
                            None,
                            None,
                            "Warlock summon oracle client failed LogoutSuccess (0x7e) acknowledgment",
                            Some(err),
                        );
                    }
                }
            }
    }

    // 1b. Live equipment reflection (Nightmare Heavy Set + Shield 2498 -> skill 3551 reflectDam=5%)
    if want_reflect {
                    let refl_live_res: Result<String, String> = (|| {
                        let cat_msg = reflect_catalog_res.as_ref().map_err(Clone::clone)?;
                        ensure_char(game_port, ACCOUNT_REFLECT, CHAR_REFLECT, timeout)?;
                        let (mut rf, _) = login_and_read(game_port, ACCOUNT_REFLECT, false, 400, timeout)?;
                        let rf_id = rf.actor_id().ok_or_else(|| "missing reflect actor_id".to_string())?;
                        let inner: Result<String, String> = (|| {
                            open_admin_panel(&mut rf, timeout)?;
                            let s_lv = rf.next_seq();
                            rf.bypass("admin-set-level 52")?;
                            rf.wait_packet(s_lv, timeout, |p| p.opcode == Some(0x58))?;
                            let s_c1 = rf.next_seq();
                            rf.bypass("change-class 4 Knight")?;
                            rf.wait_packet(s_c1, timeout, |p| p.opcode == Some(0x58))?;
                            let s_c2 = rf.next_seq();
                            rf.bypass("change-class 5 Paladin")?;
                            rf.wait_packet(s_c2, timeout, |p| p.opcode == Some(0x58))?;
                            for pid in NIGHTMARE_HEAVY_PIECES {
                                admin_shop_buy(&mut rf, "armor-a", pid, 1, timeout)?;
                                equip_item_by_self_id(&mut rf, &db_path, CHAR_REFLECT, pid, timeout)?;
                            }
                            admin_shop_buy(&mut rf, "armor-a", NIGHTMARE_SHIELD_ID, 1, timeout)?;
                            teleport_and_appear(&mut rf, REFLECT_STAKATO_SPOT.0, REFLECT_STAKATO_SPOT.1, REFLECT_STAKATO_SPOT.2, timeout)?;
                            let mob = wait_for_mob(&mut rf, BLADE_STAKATO_ID, true, &HashSet::new(), 2500.0, timeout)?;
                            select_target(&mut rf, mob.object_id, mob.x, mob.y, mob.z, timeout)?;

                            // Pull Blade Stakato (794) with Paladin's zero-damage Aggression (28) so its HP
                            // stays at exact max_hp (avoiding silent regen drift after a hard barehanded crit).
                            let seq_pull = rf.next_seq();
                            rf.skill_use(28, false, false)?;
                            rf.wait_packet(seq_pull, timeout, |p| {
                                decode_skill_started_header(&p.body) == Some((rf_id, 28))
                            })
                            .map_err(|e| format!("Paladin Aggression (28) pull did not start: {e}"))?;
                            rf.pump(Duration::from_millis(1_200));
                            // Negative control: capture exact pre-hit mob HP baseline BEFORE seq_neg_r,
                            // wait for one mob->player hit, pump 1200ms (covering draw_ms), and fail on ANY drop below baseline.
                            let max_hp = latest_status_attr(&rf, 0, mob.object_id, ATTR_MAX_HP)
                                .ok_or_else(|| "missing mob max HP before reflect negative control".to_string())?;
                            let mut neg_hp_before = latest_status_attr(&rf, 0, mob.object_id, ATTR_CUR_HP)
                                .ok_or_else(|| "missing pre-hit mob HP baseline before reflect negative control".to_string())?;
                            let seq_neg_r = rf.next_seq();
                            let atk_neg_pkt = rf.wait_packet(seq_neg_r, Duration::from_secs(12), |p| {
                                decode_attack_header(&p.body).is_some_and(|(src, dst, dmg, _)| src == mob.object_id && dst == rf_id && dmg >= 20)
                            })?;
                            for p in rf.packets_from(seq_neg_r).filter(|p| p.seq < atk_neg_pkt.seq && p.opcode == Some(0x0e)) {
                                if let Ok(su) = decode_status_update(&p.body) {
                                    if su.object_id == mob.object_id {
                                        if let Some((_, v)) = su.attrs.into_iter().find(|&(k, _)| k == ATTR_CUR_HP) {
                                            neg_hp_before = v as i32;
                                        }
                                    }
                                }
                            }
                            rf.pump(Duration::from_millis(1_200));
                            let rf_swings_in_neg = rf
                                .packets_from(seq_neg_r)
                                .any(|p| decode_attack_header(&p.body).is_some_and(|(src, dst, _, _)| src == rf_id && dst == mob.object_id));
                            if rf_swings_in_neg {
                                return Err("negative control tainted: reflect fixture swung back at mob".to_string());
                            }
                            let neg_mob_hp_after: Vec<i32> = rf
                                .packets_from(atk_neg_pkt.seq.saturating_add(1))
                                .filter(|p| p.opcode == Some(0x0e))
                                .filter_map(|p| decode_status_update(&p.body).ok())
                                .filter(|su| su.object_id == mob.object_id)
                                .filter_map(|su| su.attrs.into_iter().find(|&(k, _)| k == ATTR_CUR_HP).map(|(_, v)| v as i32))
                                .collect();
                            if neg_mob_hp_after.iter().any(|&hp| hp < neg_hp_before || (max_hp - neg_hp_before <= 15 && hp < max_hp)) {
                                return Err(format!(
                                    "negative control failed: mob HP dropped without shield 2498 (before={neg_hp_before}, max={max_hp}, after={neg_mob_hp_after:?})"
                                ));
                            }
                            // Positive control: equip Nightmare Shield 2498 completing set 3551 (reflectDam=5%).
                            // Blade Stakato (794) starts at exact max_hp (3186) after zero-damage Aggression (28).
                            let mut last_mob_hp = neg_mob_hp_after.last().copied().unwrap_or(neg_hp_before);
                            equip_item_by_self_id(&mut rf, &db_path, CHAR_REFLECT, NIGHTMARE_SHIELD_ID, timeout)?;
                            let mut pos_reflected: Option<(i32, i32)> = None;
                            let mut seen_refl: Vec<(i32, i32, i32, i32, Option<i32>)> = Vec::new();
                            let deadline = Instant::now() + Duration::from_secs(35);
                            while Instant::now() < deadline {
                                let seq_hit = rf.next_seq();
                                if let Ok(atk_pkt) = rf.wait_packet(seq_hit, Duration::from_secs(5), |p| {
                                    decode_attack_header(&p.body).is_some_and(|(src, dst, dmg, _)| src == mob.object_id && dst == rf_id && dmg >= 20)
                                }) {
                                    let Some((_, _, mob_dmg, _)) = decode_attack_header(&atk_pkt.body) else { continue; };
                                    let expected_refl = mob_dmg.max(0).saturating_mul(5) / 100;
                                    let mut prev_hp = last_mob_hp;
                                    for p in rf.packets_from(seq_hit).filter(|p| p.seq < atk_pkt.seq && p.opcode == Some(0x0e)) {
                                        if let Ok(su) = decode_status_update(&p.body) {
                                            if su.object_id == mob.object_id {
                                                if let Some((_, v)) = su.attrs.into_iter().find(|&(k, _)| k == ATTR_CUR_HP) {
                                                    prev_hp = v as i32;
                                                }
                                            }
                                        }
                                    }
                                    let hp_now = rf
                                        .wait_packet(atk_pkt.seq.saturating_add(1), Duration::from_secs(3), |p| {
                                            p.opcode == Some(0x0e)
                                                && decode_status_update(&p.body).is_ok_and(|su| {
                                                    su.object_id == mob.object_id
                                                        && su.attrs.iter().any(|&(k, _)| k == ATTR_CUR_HP)
                                                })
                                        })
                                        .ok()
                                        .and_then(|p| decode_status_update(&p.body).ok())
                                        .and_then(|su| su.attrs.into_iter().find(|&(k, _)| k == ATTR_CUR_HP).map(|(_, v)| v as i32));
                                    seen_refl.push((mob_dmg, expected_refl, max_hp, prev_hp, hp_now));
                                    if let Some(now) = hp_now {
                                        last_mob_hp = now;
                                    }
                                    let rf_swung = rf
                                        .packets_from(seq_hit)
                                        .any(|p| decode_attack_header(&p.body).is_some_and(|(src, dst, _, _)| src == rf_id && dst == mob.object_id));
                                    if !rf_swung {
                                        if let Some(now) = hp_now {
                                            if expected_refl > 0
                                                && ((now < prev_hp && prev_hp - now == expected_refl)
                                                    || (max_hp - prev_hp <= 15
                                                        && now != prev_hp
                                                        && max_hp - now == expected_refl))
                                            {
                                                pos_reflected = Some((mob_dmg, expected_refl));
                                                break;
                                            }
                                        }
                                    }
                                }
                            }

                            let (dmg, refl) = pos_reflected.ok_or_else(|| {
                                format!(
                                    "Nightmare Heavy Shield (3551, reflectDam=5%) did not reflect exact floor(dmg*5/100) on Blade Stakato (794) hit (seen={seen_refl:?})"
                                )
                            })?;
                            Ok(format!("{cat_msg}; live reflectDam=5% mob_dmg={dmg} -> reflected={refl} (no-shield negative ok)"))
                        })();
                        let _ = rf.logout_and_close_ack(timeout);
                        inner
                    })();
                    match refl_live_res {
                        Ok(msg) => ctx.pass_with_rule(
                            "combat_ai_pets::equipment_reflect_catalog_audit",
                            GROUP_COMBAT,
                            "effect.damage_reflection",
                            msg,
                        ),
                        Err(err) => ctx.fail(
                            "combat_ai_pets::equipment_reflect_catalog_audit",
                            GROUP_COMBAT,
                            Some("TON14/L2Solo#486"),
                            Some("effect.damage_reflection"),
                            "Equipment reflect catalog audit or live Nightmare Heavy Shield reflection failed",
                            Some(err),
                        ),
                    }
    }

    let stop = harness.stop_keep_db();
    if !stop.clean || stop.first_error_line.is_some() {
        ctx.fail(
            "combat_ai_pets::clean_shutdown",
            GROUP_COMBAT,
            None,
            None,
            "Server shutdown was not clean after combat oracle",
            Some(format!(
                "exit={:?} err={:?}",
                stop.exit_code, stop.first_error_line
            )),
        );
        ctx.server_log_tail = Some(harness.log_tail());
    } else {
        ctx.pass(
            "combat_ai_pets::clean_shutdown",
            GROUP_COMBAT,
            "Isolated server shut down cleanly (exit 0)",
        );
    }
    harness.shutdown();

    ctx.into_result(
        &[GROUP_COMBAT, GROUP_AI_GEO, GROUP_PETS],
        u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_combat_pet_and_door_headers_validate_bounds() {
        let mut atk = vec![0x05];
        atk.extend_from_slice(&10i32.to_le_bytes());
        atk.extend_from_slice(&20i32.to_le_bytes());
        atk.extend_from_slice(&123i32.to_le_bytes());
        atk.push(0x10);
        assert_eq!(decode_attack_header(&atk), Some((10, 20, 123, 0x10)));
        assert_eq!(decode_attack_header(&atk[..8]), None);

        let mut pet = vec![0xb1];
        pet.extend_from_slice(&2i32.to_le_bytes());
        pet.extend_from_slice(&777i32.to_le_bytes());
        pet.extend_from_slice(&1_012_077i32.to_le_bytes());
        assert_eq!(decode_pet_info_header(&pet), Some((2, 777, 12_077)));
        assert_eq!(decode_pet_info_header(&pet[..5]), None);

        let mut door = vec![0x4c];
        door.extend_from_slice(&90i32.to_le_bytes());
        door.extend_from_slice(&GLUDIO_CASTLE_DOOR_ID.to_le_bytes());
        assert_eq!(decode_door_info_id(&door), Some((90, GLUDIO_CASTLE_DOOR_ID)));
        assert_eq!(decode_door_info_id(&door[..4]), None);
        assert_eq!(decode_door_info_open(&door), None);
        door.extend_from_slice(&1i32.to_le_bytes()); // static
        door.extend_from_slice(&1i32.to_le_bytes()); // show
        door.extend_from_slice(&1i32.to_le_bytes()); // closed (0 = open, 1 = closed)
        assert_eq!(decode_door_info_open(&door), Some(false));
        door[17..21].copy_from_slice(&0i32.to_le_bytes());
        assert_eq!(decode_door_info_open(&door), Some(true));

        let mut mtl = vec![0x01];
        mtl.extend_from_slice(&55i32.to_le_bytes());
        mtl.extend_from_slice(&(-18_416i32).to_le_bytes());
        mtl.extend_from_slice(&113_180i32.to_le_bytes());
        mtl.extend_from_slice(&(-2_787i32).to_le_bytes());
        assert_eq!(
            decode_move_to_location_dest(&mtl),
            Some((55, -18_416, 113_180, -2_787))
        );
        assert_eq!(decode_move_to_location_dest(&mtl[..10]), None);

        let sample_src = r#"
SkillData { key: "reflectSkillPhysic" },
// SkillData { key: "reflectSkillMagic" },
/* SkillData { key: "reflectSkillPhysic" }, */
#[cfg(test)]
SkillData { key: "reflectSkillMagic" },
"#;
        assert_eq!(count_infinity_reflect_skill_entries(sample_src), 1);

        let mut del = vec![0x12];
        del.extend_from_slice(&777i32.to_le_bytes());
        assert_eq!(decode_delete_object_id(&del), Some(777));
        assert_eq!(decode_delete_object_id(&del[..3]), None);

        let mut mtp = vec![0x60];
        mtp.extend_from_slice(&55i32.to_le_bytes());
        mtp.extend_from_slice(&99i32.to_le_bytes());
        assert_eq!(decode_move_to_pawn_ids(&mtp), Some((55, 99)));
        assert_eq!(decode_move_to_pawn_ids(&mtp[..5]), None);

        let mut pd = vec![0xb6];
        pd.extend_from_slice(&SUMMON_TYPE_PET.to_le_bytes());
        pd.extend_from_slice(&777i32.to_le_bytes());
        assert_eq!(decode_pet_delete(&pd), Some((SUMMON_TYPE_PET, 777)));
        assert_eq!(decode_pet_delete(&pd[..5]), None);

        let mut sk = vec![0x48];
        sk.extend_from_slice(&42i32.to_le_bytes());
        sk.extend_from_slice(&77i32.to_le_bytes());
        sk.extend_from_slice(&SOULSHOT_NG_SKILL_ID.to_le_bytes());
        assert_eq!(decode_skill_started_header(&sk), Some((42, SOULSHOT_NG_SKILL_ID)));
        assert_eq!(decode_skill_started_header(&sk[..9]), None);

        let mut st = vec![0x47];
        st.extend_from_slice(&888i32.to_le_bytes());
        assert_eq!(decode_stop_move_id(&st), Some(888));
        assert_eq!(decode_stop_move_id(&st[..4]), None);
    }

    #[test]
    fn pure_core_vector_audits_pass_against_repo_vectors() {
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
            external_endpoints: None,
        };
        assert_eq!(audit_corpse_decay_vectors(&vectors_dir).unwrap(), 11);
        assert!(audit_damage_modifier_vectors(&vectors_dir).unwrap() >= 50);
        let (regen_n, seated_mul) = audit_regen_vectors(&vectors_dir).unwrap();
        assert!(regen_n >= 10);
        assert!((seated_mul - 1.5).abs() < 1e-6);
        assert!(audit_npc_ai_vectors(&vectors_dir).unwrap() >= 15);
        assert_eq!(audit_npc_death_drop_vectors(&vectors_dir).unwrap(), 19);
        assert!(audit_goe_barrier_vectors(&vectors_dir, &cfg.data_dir).unwrap() >= 6);
        assert!(audit_strong_type_hp_vectors(&cfg).unwrap() >= 5);
        audit_sa_weapon_catalog(&cfg).expect("weapon_sa.json should match sa-proc-audit");
    }

    #[test]
    #[ignore = "requires built --no-default-features l2-server binary (set L2_ORACLE_BINARY)"]
    fn live_combat_ai_pets_oracle() {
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
            external_endpoints: None,
        };
        let res = run(&cfg);
        println!("COMBAT_AI_PETS: pass={} fail={}", res.pass_count, res.fail_count);
        for c in &res.checks {
            println!("  [{:?}] {} — {} | {:?}", c.status, c.id, c.message, c.evidence);
        }
        assert!(res.pass_count > 0);
        assert!(
            res.checks
                .iter()
                .any(|c| c.id == "combat_ai_pets::clean_shutdown" && c.status == crate::oracles::OracleStatus::Pass)
        );
        let allowed_fails = [
            "combat_ai_pets::npc_kill_item_drop",
            "combat_ai_pets::paired_accessory_slot_swap",
            "combat_ai_pets::geodata_los_and_doors",
            "combat_ai_pets::pet_cubic_lifecycle",
        ];
        for c in &res.checks {
            if c.status == crate::oracles::OracleStatus::Fail {
                assert!(
                    allowed_fails.contains(&c.id.as_str()),
                    "unexpected combat_ai_pets FAIL: {} ({}) {:?}",
                    c.id,
                    c.message,
                    c.evidence
                );
            }
        }
    }
}
